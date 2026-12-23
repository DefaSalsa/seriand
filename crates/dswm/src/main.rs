//! DSWM: window manager Seriand (floating, Wayland + XWayland, atau sesi X11).
//!
//! Mode:
//!   dswm            sesi Wayland: tulis konfigurasi dari ~/.config/seriand/config lalu jalankan kompositor.
//!   dswm --x11      sesi X11 (dalam startx): KWin X11 (wobbly) + tint2; cadangan Openbox + picom.
//!   dswm --print    cetak wayfire.ini hasil konversi (untuk debug).
//!   dswm --gpu-info    cetak hasil deteksi GPU, rencana perangkat DRM, dan tangga fallback (untuk laporan bug).
//!   dswm --gpu-prepare dipanggil systemd saat boot (root): Nvidia tanpa driver proprietary -> muat nouveau.
//!   dswm --ram-info    cetak pemakaian RAM tumpukan Seriand per proses terhadap anggaran 512 MB (pakai sudo agar PSS terbaca semua).
//!   dswm --gpu-reset   hapus ingatan tangga fallback (~/.cache/seriand/gpu-state).
//!   dswm --demo     simulasi inti wm.rs tanpa kompositor.
//!   dswm --native-nested  (fitur `native`) kompositor native smithay bersarang, klien sungguhan (tahap 1, draf).
//!   dswm --native-drm  (fitur `drm`) kompositor native di TTY: DRM/KMS + libinput + libseat (tahap 2, draf).
//!   dswm --native-soft (fitur `soft`) kompositor native dengan renderer CPU (pixman + dumb buffer), tanpa EGL/GBM (Part 2, draf).
//!   dswm --winit-demo  (fitur `backend`) kompositor smithay bersarang; belum menampilkan klien nyata.
//!
//! Kompositor yang dipakai saat ini: Wayfire (paket Debian) yang dikendalikan penuh oleh konfigurasi
//! yang dibuat seriand-core. Kompositor native smithay (wm.rs/input.rs) belum bisa menampilkan klien.
use dswm::wm::*;
use seriand_core::gpu::*;
use seriand_core::mem::*;
use seriand_core::runtime::*;
use seriand_core::*;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn config_home() -> String {
    std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{}/.config", std::env::var("HOME").unwrap_or_default()))
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let cfg = Config::load();
    match arg.as_str() {
        "--demo" => demo(cfg),
        "--print" => print!("{}", wayfire_ini(&cfg, detect_caps(), true)),
        "--x11" => std::process::exit(run_x11(cfg)),
        "--gpu-info" => gpu_info(),
        "--ram-info" => ram_info(),
        "--gpu-prepare" => std::process::exit(gpu_prepare()),
        "--gpu-reset" => { let _ = std::fs::remove_file(state_path()); println!("Ingatan fallback GPU dihapus."); }
        #[cfg(feature = "native")]
        "--native-nested" => { if let Err(e) = dswm::native::run_nested(cfg) { eprintln!("DSWM native gagal: {e}"); std::process::exit(1); } }
        #[cfg(feature = "soft")]
        "--native-soft" => { std::env::set_var("DSWM_RENDERER", "soft"); if let Err(e) = dswm::drm_backend::run(cfg) { eprintln!("DSWM soft gagal: {e}"); std::process::exit(1); } }
        #[cfg(feature = "drm")]
        "--native-drm" => { if let Err(e) = dswm::drm_backend::run(cfg) { eprintln!("DSWM drm gagal: {e}"); std::process::exit(1); } }
        #[cfg(feature = "backend")]
        "--winit-demo" => { if let Err(e) = dswm::backend_winit::run(cfg) { eprintln!("DSWM demo gagal: {e}"); } }
        _ => std::process::exit(run_wayland(cfg)),
    }
}

fn cache_home() -> String {
    std::env::var("XDG_CACHE_HOME").unwrap_or_else(|_| format!("{}/.cache", std::env::var("HOME").unwrap_or_default()))
}
fn state_path() -> String { format!("{}/seriand/gpu-state", cache_home()) }
fn read_state() -> Option<(usize, bool)> { parse_state(&std::fs::read_to_string(state_path()).ok()?) }
fn save_state(rung: usize, stable: bool) {
    let p = state_path();
    if let Some(d) = std::path::Path::new(&p).parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(p, fmt_state(rung, stable));
}

/// Mode GPU dari baris perintah kernel / env. (mode, hapus_ingatan)
fn gpu_mode() -> (GpuMode, bool) {
    let cmd = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let forced = cmdline_has(&cmd, "seriand.safe") || std::env::var_os("DSWM_FORCE_SOFTWARE").is_some();
    let envv = std::env::var("DSWM_GPU").ok();
    parse_mode(&cmd, envv.as_deref(), forced)
}

const STABLE_AFTER: Duration = Duration::from_secs(20);
const SAMPLE_EVERY: Duration = Duration::from_secs(30);

fn run_wayland(cfg: Config) -> i32 {
    let (mode, reset) = gpu_mode();
    if reset { let _ = std::fs::remove_file(state_path()); }
    let cards = scan_cards();
    let plan = make_plan(&cards, mode, Proto::Wayland, nvidia_modeset());
    eprintln!("DSWM: GPU: {} kartu DRM, perangkat layak={:?}, gl={}, hybrid={}", cards.len(), plan.devices, plan.gl, plan.hybrid);
    if plan.devices.is_empty() {
        eprintln!("DSWM: tidak ada perangkat DRM yang bisa dipakai Wayland (mis. Nvidia tanpa nvidia-drm.modeset=1); beralih ke sesi X11");
        return fallback_x11();
    }
    // Kompositor native Rust (opt-in, belum teruji): `seriand.native` di baris boot atau DSWM_NATIVE=1.
    // Bila gagal cepat atau tidak terpasang, lanjut ke tangga Wayfire di bawah.
    if wants_native() {
        if let Some(code) = try_native(&cards, &plan, low_ram_now()) { return code; }
    }
    let vendors: Vec<u16> = cards.iter().map(|c| c.vendor).filter(|v| *v != 0).collect();
    let low_ram = low_ram_now();
    // Tangga fallback demi stabilitas di semua GPU: penuh -> GPU tanpa blur -> GPU utama saja (hybrid) -> software -> software minimal -> X11.
    let ladder = build_ladder(&plan, low_ram);
    let start = start_rung(read_state(), ladder.len() - 1);
    for (i, rung) in ladder.iter().enumerate().skip(start) {
        let mut c = cfg.clone();
        if !rung.animations { c.animations = false; }
        write_active_caps(rung.caps);
        if let Err(e) = write_session_files(&c, rung.caps, dark_by_clock(), &config_home()) { eprintln!("DSWM: gagal menulis konfigurasi: {e}"); return 1; }
        eprintln!("DSWM: mode {} (anak tangga {i}): look={} gpu_ok={} efek={:?} perangkat={:?}",
            rung.name, c.look.id(), rung.caps.gpu_ok, effective(&c, rung.caps), rung.devices);
        // Tandai "belum terbukti": bila mesin macet/mati sebelum stabil, boot berikutnya mulai satu anak tangga lebih rendah.
        save_state(i, false);
        let started = Instant::now();
        let mut cmd = Command::new("wayfire");
        cmd.arg("-c").arg(format!("{}/wayfire.ini", config_home()));
        for (k, v) in session_env_for(&rung.devices, &vendors, rung.caps) { cmd.env(k, v); }
        let mut child = match cmd.spawn() {
            Ok(ch) => ch,
            Err(e) => { eprintln!("DSWM: tidak bisa menjalankan 'wayfire' ({e}). Pasang paket wayfire."); return 127; }
        };
        let mut marked = false;
        let mut stage = Stage::Normal;
        let mut last_sample = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) => {
                    if !marked && started.elapsed() >= STABLE_AFTER { save_state(i, true); marked = true; }
                    // Pantau RAM tiap 30 dtk; bila sempit, matikan blur (lalu wobbly). Wayfire memuat ulang wayfire.ini otomatis.
                    if last_sample.elapsed() >= SAMPLE_EVERY {
                        last_sample = Instant::now();
                        let avail = mem_available_mb().unwrap_or(u64::MAX);
                        let st = next_stage(stage, avail, stack_mb(&scan_stack()));
                        if st > stage {
                            stage = st;
                            let caps = Caps { gpu_ok: rung.caps.gpu_ok, low_ram: rung.caps.low_ram || stage_low_ram(stage) };
                            eprintln!("DSWM: RAM sempit (tersedia {avail} MB); tahap {}", stage.name());
                            write_active_caps(caps);
                            let _ = write_session_files(&stage_config(&c, stage), caps, dark_by_clock(), &config_home());
                        }
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(_) => break None,
            }
        };
        match status {
            Some(s) if s.success() => { save_state(i, true); return 0; }
            Some(s) if started.elapsed() < STABLE_AFTER => {
                // Gagal cepat = kemungkinan besar masalah driver/GPU: turun satu anak tangga.
                eprintln!("DSWM: kompositor keluar ({s}) setelah {:?}; turun ke mode berikutnya", started.elapsed());
            }
            Some(s) => return s.code().unwrap_or(1), // sempat stabil lalu keluar/crash: jangan ulang otomatis
            None => return 1,
        }
    }
    eprintln!("DSWM: semua mode Wayland gagal; mencoba sesi X11");
    fallback_x11()
}

fn wants_native() -> bool {
    let cmd = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    cmdline_has(&cmd, "seriand.native") || std::env::var("DSWM_NATIVE").map(|v| v == "1").unwrap_or(false)
}

/// Jalankan `dswm --native-drm` sebagai anak. Some(kode) = sesi selesai (jangan turun ke Wayfire);
/// None = gagal cepat / tak ada fiturnya -> pemanggil memakai Wayfire.
fn try_native(cards: &[GpuCard], plan: &Plan, low_ram: bool) -> Option<i32> {
    let vendors: Vec<u16> = cards.iter().map(|c| c.vendor).filter(|v| *v != 0).collect();
    let caps = Caps { gpu_ok: plan.gl, low_ram };
    let c = Config::load();
    if let Err(e) = write_session_files(&c, caps, dark_by_clock(), &config_home()) { eprintln!("DSWM: gagal menulis konfigurasi: {e}"); return None; }
    let exe = std::env::current_exe().ok()?;
    let mut cmd = Command::new(exe);
    cmd.arg("--native-drm");
    for (k, v) in session_env_for(&plan.devices, &vendors, caps) { cmd.env(k, v); }
    if !plan.devices.is_empty() { cmd.env("DSWM_DRM_DEVICES", plan.devices.join(":")); }
    // Renderer: rencana GPU bilang GL tak layak (seriand.safe, VM tanpa 3D, simpledrm, ...) -> langsung CPU (tanpa mencoba EGL).
    // Selain itu "auto": coba GL, dan bila GPU gagal dibuka turun sendiri ke CPU. Pilihan eksplisit user (DSWM_RENDERER / seriand.renderer=) menang.
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let rend = parse_renderer(std::env::var("DSWM_RENDERER").ok().as_deref(), &cmdline, plan.gl);
    cmd.env("DSWM_RENDERER", match rend { NativeRenderer::Gl => "gl", NativeRenderer::Soft => "soft", NativeRenderer::Auto => "auto" });
    eprintln!("DSWM: mencoba kompositor native (DRM/libinput), perangkat={:?}", plan.devices);
    let started = Instant::now();
    let status = cmd.status().ok()?;
    if status.success() { return Some(0); }
    if started.elapsed() < STABLE_AFTER {
        eprintln!("DSWM: kompositor native keluar ({status}) setelah {:?}; memakai Wayfire", started.elapsed());
        return None;
    }
    Some(status.code().unwrap_or(1)) // sempat stabil lalu keluar: jangan ulang otomatis
}

/// Jaring pengaman terakhir: sesi X11 (driver proprietary Nvidia berjalan tanpa modeset di X11).
fn fallback_x11() -> i32 {
    let vt = std::env::var("XDG_VTNR").unwrap_or_else(|_| "1".into());
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "/usr/bin/dswm".into());
    eprintln!("DSWM: memulai sesi X11 cadangan di vt{vt}");
    match Command::new("startx").arg(&exe).arg("--x11").arg("--").arg(format!("vt{vt}")).arg("-keeptty").env("XDG_SESSION_TYPE", "x11").status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => { eprintln!("DSWM: 'startx' gagal ({e}). Pasang paket xinit."); 127 }
    }
}

/// Dipanggil systemd (root) sebelum DSDM: GPU Nvidia tanpa driver -> coba nouveau supaya tetap ada KMS + OpenGL.
fn gpu_prepare() -> i32 {
    let _ = Command::new("udevadm").args(["settle", "--timeout=10"]).status();
    let gpus = pci_gpus();
    if gpus.iter().any(needs_nouveau) {
        eprintln!("DSWM: GPU Nvidia tanpa driver proprietary terdeteksi; memuat nouveau");
        let _ = Command::new("modprobe").args(["nouveau", "modeset=1"]).status();
    }
    0
}

fn ram_info() {
    match std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| parse_meminfo(&t)) {
        Some(m) => println!("RAM: total {} MB, tersedia {} MB, terpakai {} MB", m.total_mb, m.avail_mb, m.total_mb.saturating_sub(m.avail_mb)),
        None => println!("RAM: /proc/meminfo tidak terbaca"),
    }
    let procs = scan_stack();
    println!("Tumpukan Seriand (PSS; \"(RSS)\" = hitungan kasar yang menghitung ganda memori bersama):");
    for p in &procs { println!("  {:>7.1} MB  {:<16} pid {} {}", p.mb, p.name, p.pid, if p.pss { "" } else { "(RSS)" }); }
    println!("Jumlah: {:.0} MB dari anggaran {RAM_BUDGET_MB} MB", stack_mb(&procs));
    if procs.iter().any(|p| !p.pss) { println!("Jalankan dengan sudo agar PSS semua proses terbaca."); }
}

fn gpu_info() {
    let (mode, _) = gpu_mode();
    let ms = nvidia_modeset();
    println!("GPU di bus PCI:");
    for c in pci_gpus() { println!("  {} vendor={:04x} device={:04x} driver={}", c.node, c.vendor, c.device, c.driver.as_deref().unwrap_or("(tidak ada)")); }
    let cards = scan_cards();
    println!("Kartu DRM:");
    for c in &cards { println!("  {} vendor={:04x} driver={} jenis={:?}", c.node, c.vendor, c.driver.as_deref().unwrap_or("(tidak ada)"), kind(c)); }
    println!("nvidia_drm.modeset: {}", match ms { Some(true) => "Y", Some(false) => "N", None => "(modul tidak dimuat)" });
    println!("mode: {mode:?}");
    for (name, proto) in [("Wayland", Proto::Wayland), ("X11", Proto::X11)] {
        let p = make_plan(&cards, mode, proto, ms);
        println!("{name}: gl={} hybrid={} perangkat={:?}", p.gl, p.hybrid, p.devices);
    }
    let low_ram = low_ram_now();
    let p = make_plan(&cards, mode, Proto::Wayland, ms);
    println!("Tangga Wayland (RAM sempit: {low_ram}):");
    for (i, r) in build_ladder(&p, low_ram).iter().enumerate() {
        println!("  {i}: {:<17} gpu_ok={} low_ram={} animasi={} perangkat={:?}", r.name, r.caps.gpu_ok, r.caps.low_ram, r.animations, r.devices);
    }
    println!("Ingatan: {:?}  (hapus: dswm --gpu-reset)", read_state());
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let rend = parse_renderer(std::env::var("DSWM_RENDERER").ok().as_deref(), &cmdline, p.gl);
    println!("Renderer kompositor native: {rend:?}  (soft dibangun: {})", cfg!(feature = "soft"));
}

fn run_x11(cfg: Config) -> i32 {
    std::env::set_var("MALLOC_ARENA_MAX", "2");
    for (k, v) in seriand_core::runtime::IME_ENV { std::env::set_var(k, v); } // pemilih emoji fcitx5 di aplikasi X11/Qt
    let caps = detect_caps_x11();
    write_active_caps(caps);
    if let Err(e) = write_session_files(&cfg, caps, dark_by_clock(), &config_home()) { eprintln!("DSWM: gagal menulis konfigurasi: {e}"); return 1; }
    let bg = |prog: &str, args: &[&str]| { let _ = Command::new(prog).args(args).stdin(Stdio::null()).spawn(); };
    bg("tint2", &[]);
    bg("fcitx5", &[]); // input method (pemilih emoji Super+;); diabaikan bila tak terpasang
    // KWin X11: wobbly + blur + translucency + genie. Cadangan: Openbox + picom (tanpa wobbly).
    if caps.low_ram {
        eprintln!("DSWM: RAM sempit; KWin dilewati, memakai Openbox + picom (tanpa wobbly, jauh lebih hemat)");
    } else {
        match Command::new("kwin_x11").status() {
            Ok(s) => return s.code().unwrap_or(1),
            Err(_) => eprintln!("DSWM: kwin_x11 tidak ada; memakai Openbox + picom (tanpa wobbly)"),
        }
    }
    bg("picom", &["--config", &format!("{}/picom.conf", config_home())]);
    match Command::new("openbox").status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => { eprintln!("DSWM: tidak bisa menjalankan 'openbox' ({e})"); 127 }
    }
}

fn demo(cfg: Config) {
    let caps = detect_caps();
    println!("DSWM: look={} renderer={:?} efek={:?}", cfg.look.id(), pick_renderer(caps.gpu_ok), effective(&cfg, caps));
    let mut wm = WindowManager::new(cfg, Rect { x: 0.0, y: 0.0, w: 1280.0, h: 680.0 });
    let id = wm.open(Rect { x: 100.0, y: 100.0, w: 400.0, h: 300.0 });
    for _ in 0..30 { wm.tick(1.0 / 60.0); }
    wm.begin_drag(id, 120.0, 110.0);
    wm.drag_to(420.0, 250.0);
    for f in 0..5 {
        wm.tick(1.0 / 60.0);
        let v = &wm.visuals()[0];
        println!("frame {f}: sudut kiri-atas=({:.1},{:.1}) opacity={:.2}", v.quad[0][0], v.quad[0][1], v.opacity);
    }
}
