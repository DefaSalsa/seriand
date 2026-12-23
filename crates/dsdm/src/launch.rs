//! Menyusun perintah + lingkungan untuk memulai sesi pengguna. Hanya menyusun; tidak mengeksekusi.
//! Pergantian hak akses memakai `setpriv` (util-linux): DSDM (root) -> user, lengkap dengan grup tambahan.
use crate::session::{Session, SessionKind};
use crate::user::PwEntry;

#[derive(Debug, PartialEq, Eq)]
pub struct Launch { pub program: String, pub args: Vec<String>, pub env: Vec<(String, String)> }

/// Nama user Linux yang aman: [a-z_][a-z0-9_-]*, maks 32 karakter.
pub fn is_valid_username(u: &str) -> bool {
    let mut c = u.chars();
    match c.next() { Some(f) if f.is_ascii_lowercase() || f == '_' => {}, _ => return false }
    u.len() <= 32 && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_' || x == '-')
}

/// `pam_env` = variabel dari PAM (XDG_RUNTIME_DIR, XDG_SESSION_ID, ... dari pam_systemd).
pub fn launch(u: &PwEntry, s: &Session, vt: u32, pam_env: &[(String, String)]) -> Option<Launch> {
    if !is_valid_username(&u.name) { return None; }
    let t = match s.kind { SessionKind::Wayland => "wayland", SessionKind::X11 => "x11" };
    // Exec berasal dari file .desktop milik root (dipercaya).
    let script = match s.kind {
        SessionKind::Wayland => format!("exec {}", s.exec),
        SessionKind::X11 => format!("exec startx {} -- vt{vt} -keeptty", s.exec),
    };
    let mut env: Vec<(String, String)> = vec![
        ("HOME".into(), u.home.clone()), ("USER".into(), u.name.clone()), ("LOGNAME".into(), u.name.clone()),
        ("SHELL".into(), u.shell.clone()),
        ("PATH".into(), "/usr/local/bin:/usr/bin:/bin:/usr/local/games:/usr/games".into()),
        ("LANG".into(), std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into())),
        ("XDG_SESSION_TYPE".into(), t.into()), ("XDG_SESSION_CLASS".into(), "user".into()),
        ("XDG_SESSION_DESKTOP".into(), "seriand".into()), ("XDG_CURRENT_DESKTOP".into(), "Seriand".into()),
        ("XDG_SEAT".into(), "seat0".into()), ("XDG_VTNR".into(), vt.to_string()),
    ];
    for (k, v) in pam_env { env.retain(|(a, _)| a != k); env.push((k.clone(), v.clone())); }
    let args = vec!["--reuid".into(), u.uid.to_string(), "--regid".into(), u.gid.to_string(), "--init-groups".into(),
                    "--".into(), "/bin/sh".into(), "-l".into(), "-c".into(), script];
    Some(Launch { program: "setpriv".into(), args, env })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(kind: SessionKind, exec: &str) -> Session { Session { id: "dswm".into(), name: "Seriand".into(), exec: exec.into(), kind } }
    fn u(n: &str) -> PwEntry { PwEntry { name: n.into(), uid: 1000, gid: 1000, home: "/home/ani".into(), shell: "/bin/bash".into() } }
    #[test] fn usernames() {
        assert!(is_valid_username("ani") && is_valid_username("_svc-1"));
        for bad in ["", "A", "1abc", "a;b", "a b", "a$(x)", &"a".repeat(33)] { assert!(!is_valid_username(bad), "{bad}"); }
    }
    #[test] fn wayland_launch() {
        let pe = vec![("XDG_RUNTIME_DIR".to_string(), "/run/user/1000".to_string())];
        let l = launch(&u("ani"), &s(SessionKind::Wayland, "/usr/bin/dswm"), 1, &pe).unwrap();
        assert_eq!(l.program, "setpriv");
        assert_eq!(&l.args[..5], &["--reuid", "1000", "--regid", "1000", "--init-groups"]);
        assert_eq!(l.args.last().unwrap(), "exec /usr/bin/dswm");
        assert!(l.env.contains(&("XDG_SESSION_TYPE".into(), "wayland".into())));
        assert!(l.env.contains(&("XDG_RUNTIME_DIR".into(), "/run/user/1000".into())));
    }
    #[test] fn x11_and_invalid_user() {
        let l = launch(&u("ani"), &s(SessionKind::X11, "/usr/bin/dswm --x11"), 2, &[]).unwrap();
        assert_eq!(l.args.last().unwrap(), "exec startx /usr/bin/dswm --x11 -- vt2 -keeptty");
        assert!(l.env.contains(&("XDG_VTNR".into(), "2".into())));
        assert!(launch(&u("a;rm -rf /"), &s(SessionKind::Wayland, "x"), 1, &[]).is_none());
    }
    #[test] fn pam_env_overrides() {
        let l = launch(&u("ani"), &s(SessionKind::Wayland, "x"), 1, &[("XDG_VTNR".into(), "7".into())]).unwrap();
        assert_eq!(l.env.iter().filter(|(k, _)| k == "XDG_VTNR").count(), 1);
    }
}
