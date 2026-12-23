//! DSDM: display manager Seriand. Layar login berbasis terminal (VT) -> PAM -> sesi logind -> DSWM.
//! Tanpa greeter grafis supaya stabil di semua GPU dan hemat RAM (tidak butuh kompositor untuk login).
//! Konfigurasi: /etc/seriand/dsdm.conf  (autologin=<user>, vt=<n>, session=<id>).
use dsdm::{conf::DmConf, greeter::*, session::*, user};

#[cfg(feature = "pam")]
fn main() {
    use dsdm::{launch::launch, pam::PamAuth};
    use std::io::{BufRead, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    extern "C" { fn setsid() -> i32; fn ioctl(fd: i32, req: u64, arg: i32) -> i32; fn fork() -> i32; fn waitpid(pid: i32, st: *mut i32, opt: i32) -> i32; fn _exit(c: i32) -> !; }
    const TIOCSCTTY: u64 = 0x540E;

    fn echo(on: bool) { let _ = Command::new("stty").arg(if on { "echo" } else { "-echo" }).stdin(Stdio::inherit()).status(); }
    fn read_line() -> Option<String> {
        let mut s = String::new();
        match std::io::stdin().lock().read_line(&mut s) { Ok(0) | Err(_) => None, Ok(_) => Some(s.trim().to_string()) }
    }
    fn ask(prompt: &str) -> Option<String> { print!("{prompt}"); let _ = std::io::stdout().flush(); read_line() }

    let conf = DmConf::parse(&std::fs::read_to_string("/etc/seriand/dsdm.conf").unwrap_or_default());
    let mut first = true;
    loop {
        let sessions = discover(&DEFAULT_DIRS);
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let mut g = Greeter::new(parse_passwd(&passwd), sessions);
        if let Ok(t) = std::fs::read_to_string("/var/lib/dsdm/last") { g.restore(&t); }
        if let Some(id) = &conf.session { if let Some(i) = g.sessions.iter().position(|s| &s.id == id) { g.session = i; } }
        if g.sessions.is_empty() { eprintln!("DSDM: tidak ada sesi di /usr/share/{{wayland-sessions,xsessions}}"); std::thread::sleep(std::time::Duration::from_secs(5)); continue; }

        let mut auth = PamAuth::new(conf.vt);
        let mut logged = false;

        // Autologin (hanya sekali per boot; setelah logout tampil layar login).
        if first {
            if let Some(u) = &conf.autologin {
                if let Some(i) = g.users.iter().position(|x| x == u) {
                    g.select_user(i);
                    auth.session_type = if g.selected_session().map(|s| s.kind) == Some(SessionKind::X11) { "x11".into() } else { "wayland".into() };
                    logged = auth.autologin(u).is_ok();
                }
            }
        }
        first = false;

        while !logged {
            print!("\x1b[2J\x1b[H\x1b[1mSeriand\x1b[0m  —  masuk\n\n");
            if g.users.is_empty() { println!("Belum ada pengguna biasa (uid >= 1000)."); std::thread::sleep(std::time::Duration::from_secs(5)); break; }
            for (i, u) in g.users.iter().enumerate() { println!("  [{}] {}", i + 1, u); }
            let Some(a) = ask(&format!("\nPengguna [{}]: ", g.selected_user().unwrap_or("?"))) else { std::thread::sleep(std::time::Duration::from_secs(1)); continue };
            if !a.is_empty() {
                if let Some(i) = a.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|&i| i < g.users.len()).or_else(|| g.users.iter().position(|x| *x == a)) { if i != g.user { g.select_user(i); } } else { println!("Pengguna tidak dikenal."); std::thread::sleep(std::time::Duration::from_secs(1)); continue; }
            }
            if g.sessions.len() > 1 {
                for (i, s) in g.sessions.iter().enumerate() { println!("  ({}) {}{}", i + 1, s.name, if i == g.session { "  <- terpilih" } else { "" }); }
                if let Some(a) = ask("Sesi (Enter = terpilih): ") { if let Some(i) = a.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) { g.select_session(i); } }
            }
            auth.session_type = if g.selected_session().map(|s| s.kind) == Some(SessionKind::X11) { "x11".into() } else { "wayland".into() };
            if let State::LockedFor { secs } = g.state() {
                println!("Terlalu banyak percobaan. Tunggu {secs} detik.");
                std::thread::sleep(std::time::Duration::from_secs(secs as u64)); g.tick(secs); continue;
            }
            echo(false);
            let pw = ask("Sandi: ").unwrap_or_default();
            echo(true);
            println!();
            match g.attempt(&mut auth, &pw) {
                State::Success => logged = true,
                State::LockedFor { secs } => { println!("Sandi salah. Terkunci {secs} detik."); std::thread::sleep(std::time::Duration::from_secs(secs as u64)); g.tick(secs); }
                _ => { println!("Sandi salah."); std::thread::sleep(std::time::Duration::from_secs(2)); }
            }
        }
        if !logged { continue; }

        let (Some(uname), Some(sess)) = (g.selected_user().map(String::from), g.selected_session().cloned()) else { continue };
        let Some(entry) = user::lookup(&passwd, &uname) else { continue };
        let Some(mut pam) = auth.active.take() else { continue };
        let _ = std::fs::create_dir_all("/var/lib/dsdm");
        let _ = std::fs::write("/var/lib/dsdm/last", encode_last(&uname, &sess.id));

        // Seluruh sesi berjalan di proses anak: pam_systemd memindahkan pemanggil open_session ke scope sesi logind,
        // jadi DSDM sendiri tidak boleh yang membukanya.
        let pid = unsafe { fork() };
        if pid == 0 {
            let code = match pam.open() {
                Err(e) => { eprintln!("DSDM: {e}"); 1 }
                Ok(()) => match launch(&entry, &sess, conf.vt, &pam.env()) {
                    None => 1,
                    Some(l) => {
                        let mut cmd = Command::new(&l.program);
                        cmd.args(&l.args).env_clear().envs(l.env.iter().map(|(k, v)| (k, v))).current_dir(&entry.home);
                        // VT ini jadi controlling tty sesi (dibutuhkan startx/Xorg); berjalan sebagai root sebelum setpriv.
                        unsafe { cmd.pre_exec(|| { setsid(); ioctl(0, TIOCSCTTY, 1); Ok(()) }); }
                        match cmd.status() {
                            Ok(s) => { eprintln!("DSDM: sesi {uname} selesai ({s})"); 0 }
                            Err(e) => { eprintln!("DSDM: gagal memulai sesi: {e}"); 1 }
                        }
                    }
                },
            };
            drop(pam); // tutup sesi logind
            unsafe { _exit(code) }
        } else if pid > 0 {
            std::mem::forget(pam); // handle PAM milik anak; jangan pam_end di sini
            let mut st = 0;
            unsafe { waitpid(pid, &mut st, 0); }
        } else {
            eprintln!("DSDM: fork gagal");
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        let _ = Command::new("stty").arg("sane").stdin(Stdio::inherit()).status();
        print!("\x1b[0m\x1b[?25h");
    }
}

#[cfg(not(feature = "pam"))]
fn main() {
    let _ = (DmConf::default(), user::lookup("", ""));
    eprintln!("DSDM dibangun tanpa PAM (fitur `pam`). Bangun ulang dengan libpam0g-dev: cargo build --release -p dsdm --features pam");
    std::thread::sleep(std::time::Duration::from_secs(30));
    std::process::exit(1);
}
