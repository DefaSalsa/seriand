//! Jembatan konfigurasi Seriand -> kompositor (Wayfire) + panel (wf-shell) + env sesi.
//!
//! Semua fungsi di sini murni (teks masuk -> teks keluar) sehingga bisa diuji tanpa GPU.
//! Nama opsi mengikuti dokumentasi Wayfire/wf-shell 0.7+; opsi yang tidak dikenali versi lama
//! hanya diabaikan Wayfire (dicatat di log), bukan fatal.
use crate::*;

/// Kemampuan mesin yang terdeteksi saat sesi dimulai.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps { pub gpu_ok: bool, pub low_ram: bool }

/// Efek yang benar-benar dinyalakan setelah menimbang pilihan user, tampilan, GPU, dan RAM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effective { pub animations: bool, pub wobbly: bool, pub blur: bool, pub open_close: bool, pub minimize: bool, pub workspace: bool, pub snap: bool }

pub fn effective(cfg: &Config, caps: Caps) -> Effective {
    let p = cfg.anim();
    Effective {
        animations: cfg.animations,
        open_close: cfg.anim_enabled(AnimKind::OpenClose), minimize: cfg.anim_enabled(AnimKind::Minimize),
        workspace: cfg.anim_enabled(AnimKind::Workspace), snap: cfg.anim_enabled(AnimKind::Snap),
        wobbly: cfg.animations && cfg.wobbly && p.wobbly_on && caps.gpu_ok,
        blur: cfg.translucency && p.blur_radius > 0 && caps.gpu_ok && !caps.low_ram,
    }
}

// ---------- Deteksi GPU ----------
pub const VENDOR_NVIDIA: u16 = 0x10de;
const VM_VENDORS: [u16; 4] = [0x15ad, 0x1af4, 0x1234, 0x80ee]; // vmware, virtio, bochs/qemu, virtualbox

/// Isi file /sys/class/drm/cardN/device/vendor, mis. "0x10de\n".
pub fn parse_vendor(text: &str) -> Option<u16> {
    u16::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()
}

pub fn gpu_vendors() -> Vec<u16> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("card") && n[4..].chars().all(|c| c.is_ascii_digit()) {
                if let Ok(t) = std::fs::read_to_string(e.path().join("device/vendor")) {
                    if let Some(x) = parse_vendor(&t) { if !v.contains(&x) { v.push(x); } }
                }
            }
        }
    }
    v
}

/// Apakah baris perintah kernel memuat kata `key` (mis. "seriand.safe")?
pub fn cmdline_has(cmdline: &str, key: &str) -> bool { cmdline.split_whitespace().any(|w| w == key || w.starts_with(&format!("{key}="))) }

/// RAM sempit? `seriand.lowram` di baris boot memaksa; selain itu MemAvailable < 700 MB saat sesi dimulai.
pub fn low_ram_now() -> bool {
    cmdline_has(&read_cmdline(), "seriand.lowram") || mem_available_mb().map(|m| m < 700).unwrap_or(false)
}

fn read_cmdline() -> String { std::fs::read_to_string("/proc/cmdline").unwrap_or_default() }

fn caps_for(proto: crate::gpu::Proto) -> Caps {
    use crate::gpu::*;
    let cmd = read_cmdline();
    // Mode aman: `seriand.safe` di baris boot (atau DSWM_FORCE_SOFTWARE=1) = renderer software.
    let forced = cmdline_has(&cmd, "seriand.safe") || std::env::var_os("DSWM_FORCE_SOFTWARE").is_some();
    let envv = std::env::var("DSWM_GPU").ok();
    let (mode, _) = parse_mode(&cmd, envv.as_deref(), forced);
    let p = make_plan(&scan_cards(), mode, proto, nvidia_modeset());
    Caps { gpu_ok: p.gl, low_ram: low_ram_now() }
}

/// Kemampuan perangkat keras untuk sesi Wayland (mengabaikan caps sesi yang sedang berjalan).
pub fn detect_caps_hw() -> Caps { caps_for(crate::gpu::Proto::Wayland) }
/// Sama, untuk sesi X11 (driver proprietary Nvidia tidak butuh modeset di X11).
pub fn detect_caps_x11() -> Caps { caps_for(crate::gpu::Proto::X11) }
/// Caps yang berlaku sekarang: bila DSWM sedang menjalankan sesi (mungkin di anak tangga fallback), pakai caps itu
/// supaya aplikasi Pengaturan tidak menyalakan lagi blur/wobbly yang sengaja dimatikan; jika tidak, deteksi perangkat keras.
pub fn detect_caps() -> Caps { read_active_caps().unwrap_or_else(detect_caps_hw) }

// ---------- Caps sesi aktif ($XDG_RUNTIME_DIR/seriand-caps) ----------
fn active_caps_path() -> Option<String> { Some(format!("{}/seriand-caps", std::env::var("XDG_RUNTIME_DIR").ok()?)) }
pub fn parse_caps(t: &str) -> Option<Caps> {
    let (mut g, mut l) = (None, None);
    for line in t.lines() {
        if let Some(v) = line.strip_prefix("gpu_ok=") { g = Some(v.trim() == "1"); }
        else if let Some(v) = line.strip_prefix("low_ram=") { l = Some(v.trim() == "1"); }
    }
    Some(Caps { gpu_ok: g?, low_ram: l? })
}
pub fn write_active_caps(c: Caps) {
    if let Some(p) = active_caps_path() { let _ = std::fs::write(p, format!("gpu_ok={}\nlow_ram={}\n", c.gpu_ok as u8, c.low_ram as u8)); }
}
fn read_active_caps() -> Option<Caps> { parse_caps(&std::fs::read_to_string(active_caps_path()?).ok()?) }

/// Variabel input method (fcitx5): membuat pemilih emoji (Super+; / Super+` / Super+.) tersedia di aplikasi non-GTK
/// (Qt, X11/XWayland, SDL, terminal) selain Ctrl+. bawaan GTK. Dipakai sesi Wayland dan X11.
pub const IME_ENV: [(&str, &str); 4] = [
    ("XMODIFIERS", "@im=fcitx"), ("QT_IM_MODULE", "fcitx"), ("GTK_IM_MODULE", "fcitx"), ("SDL_IM_MODULE", "fcitx"),
];

/// Variabel lingkungan untuk sesi Wayland Seriand.
pub fn session_env(vendors: &[u16], caps: Caps) -> Vec<(String, String)> {
    let mut e: Vec<(&str, &str)> = vec![
        ("XDG_SESSION_TYPE", "wayland"), ("XDG_CURRENT_DESKTOP", "Seriand"), ("XDG_SESSION_DESKTOP", "seriand"),
        ("MOZ_ENABLE_WAYLAND", "1"), ("QT_QPA_PLATFORM", "wayland;xcb"), ("GDK_BACKEND", "wayland,x11"),
        ("SDL_VIDEODRIVER", "wayland,x11"), ("_JAVA_AWT_WM_NONREPARENTING", "1"),
        ("MALLOC_ARENA_MAX", "2"), // glibc: kurangi arena per-thread; menekan RSS proses GTK/Wayfire berutas banyak
        ("WLR_RENDERER_ALLOW_SOFTWARE", "1"), // VM / GPU tak didukung: tetap boleh jalan dengan llvmpipe
    ];
    e.extend(IME_ENV);
    if vendors.contains(&VENDOR_NVIDIA) || vendors.iter().any(|v| VM_VENDORS.contains(v)) {
        e.push(("WLR_NO_HARDWARE_CURSORS", "1")); // kursor hardware sering bermasalah di Nvidia & VM
    }
    if !caps.gpu_ok {
        e.extend([("WLR_RENDERER", "pixman"), ("LIBGL_ALWAYS_SOFTWARE", "1")]);
    }
    e.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// `session_env` + pilihan perangkat DRM (WLR_DRM_DEVICES: primer dulu) + renderer GTK aman bila tanpa GPU.
pub fn session_env_for(devices: &[String], vendors: &[u16], caps: Caps) -> Vec<(String, String)> {
    let mut e = session_env(vendors, caps);
    if !devices.is_empty() { e.push(("WLR_DRM_DEVICES".into(), devices.join(":"))); }
    if !caps.gpu_ok { e.push(("GSK_RENDERER".into(), "cairo".into())); } // GTK4 tanpa GL saat GPU bermasalah
    e
}

/// Kurva easing wf-config untuk opsi durasi ("<ms>ms <kurva>"): linear | circle | sigmoid.
fn curve_name(e: Easing) -> &'static str {
    match e { Easing::Linear => "linear", Easing::EaseOut | Easing::CubicBezier(..) => "circle", Easing::Spring(_) => "sigmoid" }
}

// ---------- wayfire.ini ----------
fn rgba(hex: &str, a: f32) -> String {
    let h = hex.trim_start_matches('#');
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
    format!("{:.3} {:.3} {:.3} {:.2}", c(0), c(2), c(4), a)
}

fn is_dark(cfg: &Config, dark_now: bool) -> bool {
    match cfg.theme { ThemeMode::Dark => true, ThemeMode::Light => false, ThemeMode::Auto => dark_now }
}

pub fn wayfire_ini(cfg: &Config, caps: Caps, dark_now: bool) -> String {
    let p = cfg.anim();
    let ef = effective(cfg, caps);
    let mut plugins = vec!["alpha", "autostart", "command", "decoration", "expo", "fast-switcher", "foreign-toplevel",
        "grid", "gtk-shell", "idle", "move", "oswitch", "place", "resize", "scale", "switcher", "vswitch", "window-rules", "wm-actions"];
    if ef.open_close || ef.minimize { plugins.push("animate"); }
    if ef.wobbly { plugins.push("wobbly"); }
    if ef.blur { plugins.push("blur"); }

    let (open, close) = if ef.open_close {
        let s = match p.open_style { OpenStyle::FadeScale { from } if from >= 0.95 => "fade", _ => "zoom" };
        (s, s)
    } else { ("none", "none") };

    let dark = is_dark(cfg, dark_now);
    let base = if dark { "#202124" } else { "#f3f3f3" };
    let inactive = if dark { "#2b2d31" } else { "#e4e4e4" };
    let alpha = if ef.blur { p.chrome_alpha } else { 1.0 };
    // Win10 mewarnai bilah judul dengan aksen; tampilan lain netral.
    let active = if cfg.look == Look::Windows10 { rgba(&cfg.accent.hex(), 1.0) } else { rgba(base, alpha) };
    let (border, title) = { let l = cfg.layout(); (l.border, l.title_height) };

    let mut s = String::new();
    s += &format!("# Dibuat otomatis oleh DSWM dari ~/.config/seriand/config. Jangan edit; ubah lewat Pengaturan Seriand.\n[core]\nplugins = {}\n", plugins.join(" "));
    s += "vwidth = 4\nvheight = 1\npreferred_decoration_mode = server\nclose_top_view = <alt> KEY_F4 | <super> KEY_Q\n\n";
    s += &format!("[decoration]\nborder_size = {border}\ntitle_height = {title}\nactive_color = {active}\ninactive_color = {}\nfont = Noto Sans 10\n\n", rgba(inactive, alpha));
    let ms_if = |on: bool, n: u32| if on { format!("{n}ms {}", curve_name(p.easing)) } else { "0ms linear".to_string() };
    let d = ms_if(ef.open_close, p.open_ms);
    s += &format!("[animate]\nopen_animation = {open}\nclose_animation = {close}\nduration = {d}\nzoom_duration = {d}\nfade_duration = {d}\n");
    if ef.open_close || ef.minimize {
        // Minimize: genie ("squeezimize") ala macOS, selain itu zoom. Opsi ini baru ada di Wayfire >= 0.8; versi lama mengabaikannya.
        let genie = matches!(p.open_style, OpenStyle::GenieToDock);
        let m = ms_if(ef.minimize, p.minimize_ms); // dimatikan = durasi 0 (animate tetap dimuat untuk buka/tutup)
        s += &format!("minimize_animation = {}\nminimize_duration = {m}\nsqueezimize_duration = {m}\n", if genie { "squeezimize" } else { "zoom" });
    }
    s += "\n";
    if ef.wobbly {
        let k = (p.wobbly.stiffness / 22.5).clamp(2.0, 15.0);
        let f = (p.wobbly.damping / 6.0).clamp(1.0, 10.0);
        s += &format!("[wobbly]\nspring_k = {k:.1}\nfriction = {f:.1}\ngrid_resolution = 6\n\n");
    }
    if ef.blur {
        let it = if p.blur_radius >= 30 { 3 } else { 2 };
        s += &format!("[blur]\nmethod = kawase\nkawase_offset = {}\nkawase_iterations = {it}\nkawase_degrade = 3\n\n", (p.blur_radius / 8).max(1));
    }
    // Gerak per tampilan: pindah workspace, expo, dan snap jendela (grid) -- wobbly bila efeknya aktif.
    {
        let w = ms_if(ef.workspace, p.workspace_ms); // 0ms bila mati: bawaan Wayfire akan beranimasi bila tidak ditimpa
        s += &format!("[vswitch]\nduration = {w}\n\n[expo]\nduration = {w}\n\n");
        if ef.snap { s += &format!("[grid]\ntype = {}\nduration = {d}\n\n", if ef.wobbly { "wobbly" } else { "crossfade" }); }
        else { s += "[grid]\ntype = none\n\n"; }
    }
    s += "[command]\nbinding_terminal = <super> KEY_ENTER\ncommand_terminal = ds-termul\n\
          binding_settings = <super> KEY_I\ncommand_settings = dsde-settings\n\
          binding_files = <super> KEY_E\ncommand_files = ds-files\n\n";
    s += "[switcher]\nnext_view = <alt> KEY_TAB\nprev_view = <alt> <shift> KEY_TAB\n\n";
    let scale_dur = format!("duration = {}\n", ms_if(ef.workspace, p.workspace_ms));
    s += &format!("[scale]\ntoggle = <super> KEY_TAB\n{scale_dur}\n");
    s += &autostart_section(cfg.layout().dock, has_dsde_panel());
        s
}

/// Panel buatan sendiri (`dsde-panel`) terpasang?
pub fn has_dsde_panel() -> bool { std::path::Path::new("/usr/bin/dsde-panel").is_file() }

/// dsde-panel sudah mencakup panel, bilah atas, dan dock; wf-shell tinggal dipakai untuk latar.
fn autostart_section(dock: bool, own_panel: bool) -> String {
    let mut s = String::from("[autostart]\nautostart_wf_shell = false\nbackground = wf-background\n");
    if own_panel { s += "panel = dsde-panel\n"; }
    else { s += "panel = wf-panel\n"; if dock { s += "dock = wf-dock\n"; } }
    s += "ime = fcitx5\n"; // input method + pemilih emoji untuk aplikasi non-GTK
    s
}

/// Daftar klien shell bawaan untuk kompositor native.
pub fn shell_autostart(own_panel: bool) -> &'static str {
    if own_panel { "wf-background,dsde-panel,fcitx5" } else { "wf-background,wf-panel,wf-dock,fcitx5" }
}

// ---------- wf-shell.ini (panel/dock/background) ----------
pub fn wf_shell_ini(cfg: &Config, caps: Caps, dark_now: bool) -> String {
    let l = cfg.layout();
    let ef = effective(cfg, caps);
    let dark = is_dark(cfg, dark_now);
    let bg = rgba(if dark { "#202124" } else { "#f3f3f3" }, if ef.blur { cfg.anim().chrome_alpha } else { 1.0 });
    let pos = if l.panel_top { "top" } else { "bottom" };
    let h = l.panel_height;
    let mut right = "tray volume network battery clock".to_string();
    let (mut left, mut center) = match (l.start_menu, l.centered_icons) {
        (true, true) => (String::new(), "menu window-list".to_string()),
        (true, false) => ("menu window-list".to_string(), String::new()),
        (false, _) => ((if l.top_bar { "menu" } else { "" }).to_string(), String::new()),
    };
    if cfg.panel_is_custom() {
        // Susunan buatan pengguna: tiap wilayah = daftar widget wf-panel sesuai urutan.
        let plan = cfg.panel_plan();
        let join = |r: Region| plan.list(r).iter().map(|i| i.widgets()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        left = join(Region::Left); center = join(Region::Center); right = join(Region::Right);
    }
    let mut s = String::from("# Dibuat otomatis oleh DSWM. Ubah lewat Pengaturan Seriand.\n");
    s += &format!("[panel]\nposition = {pos}\nminimal_height = {h}\nbackground_color = {bg}\nwidgets_left = {left}\nwidgets_center = {center}\nwidgets_right = {right}\nautohide = false\n\n");
    if l.dock { s += &format!("[dock]\nposition = bottom\nicon_height = 56\nbackground_color = {bg}\n\n"); }
    s += "[background]\nimage = /usr/share/seriand/wallpaper.png\n";
    s
}

// ---------- pengaturan GTK ----------
pub fn gtk_settings_ini(cfg: &Config, dark_now: bool) -> String {
    format!("[Settings]\ngtk-application-prefer-dark-theme={}\ngtk-theme-name=Adwaita\ngtk-icon-theme-name=Adwaita\n\
             gtk-font-name=Noto Sans 10\ngtk-enable-animations={}\n",
            is_dark(cfg, dark_now) as u8, cfg.animations)
}

// ---------- picom (compositor sesi X11) ----------
/// Sesi X11 memakai Openbox + picom: translucency, blur, bayangan, fade, sudut membulat.
/// Wobbly window TIDAK tersedia di X11 (satu-satunya implementasi, Compiz, sudah tidak dirawat di Debian).
pub fn picom_conf(cfg: &Config, caps: Caps) -> String {
    let p = cfg.anim();
    let ef = effective(cfg, caps);
    let fade = if ef.open_close { 1000.0 / p.open_ms.max(1) as f32 * 0.016 } else { 1.0 };
    let mut s = format!("backend = \"{}\";\nvsync = true;\nshadow = true;\nshadow-radius = 14;\nshadow-opacity = 0.35;\n\
                         corner-radius = {};\nfading = {};\nfade-in-step = {fade:.3};\nfade-out-step = {fade:.3};\n",
        if caps.gpu_ok { "glx" } else { "xrender" }, cfg.layout().corner_radius, ef.open_close);
    if cfg.translucency { s += &format!("inactive-opacity = {:.2};\nframe-opacity = {:.2};\n", p.opacity_inactive, p.chrome_alpha); }
    if ef.blur { s += &format!("blur-method = \"dual_kawase\";\nblur-strength = {};\nblur-background-exclude = [\"window_type = 'dock'\"];\n", (p.blur_radius / 5).clamp(1, 9)); }
    s
}

// ---------- kwinrc (sesi X11 dengan KWin: wobbly, blur, translucency, genie) ----------
/// Sesi X11 memakai KWin X11, yang punya efek wobbly/blur/translucency/magic lamp (genie ala macOS).
pub fn kwinrc(cfg: &Config, caps: Caps) -> String {
    let p = cfg.anim();
    let ef = effective(cfg, caps);
    let b = |x: bool| if x { "true" } else { "false" };
    let genie = matches!(p.open_style, OpenStyle::GenieToDock);
    let (left, right) = if cfg.layout().titlebar_buttons_left { ("XIA", "") } else { ("M", "IAX") };
    // Stiffness/Drag/MoveFactor efek wobbly KWin (bawaan 8/85/10): pegas lebih kaku = stiffness lebih tinggi.
    let stiff = (p.wobbly.stiffness / 22.5).round().clamp(2.0, 15.0) as u32;
    let drag = (100.0 - p.wobbly.damping * 1.5).round().clamp(50.0, 95.0) as u32;
    format!(
        "[Compositing]\nEnabled=true\nBackend=OpenGL\n\n[Plugins]\nwobblywindowsEnabled={}\nblurEnabled={}\ntranslucencyEnabled={}\n\
         magiclampEnabled={}\nsquashEnabled={}\nslidingpopupsEnabled={}\nfadeEnabled={}\nslideEnabled={}\n\n\
         [Effect-wobblywindows]\nStiffness={stiff}\nDrag={drag}\nMoveFactor=10\n\n\
         [Effect-blur]\nBlurStrength={}\n\n[org.kde.kdecoration2]\nButtonsOnLeft={left}\nButtonsOnRight={right}\n",
        b(ef.wobbly), b(ef.blur), b(cfg.translucency && caps.gpu_ok), b(genie && ef.minimize),
        b(!genie && ef.minimize), b(ef.open_close), b(ef.open_close), b(ef.workspace), (p.blur_radius / 6).clamp(1, 15))
}

// ---------- kdeglobals (kecepatan animasi KWin di sesi X11) ----------
/// KWin membaca pengali durasi animasi dari kdeglobals: 1.0 normal, <1 lebih cepat, 0 = tanpa animasi.
pub fn kdeglobals(cfg: &Config) -> String {
    let f = if cfg.animations { cfg.anim_speed.factor() } else { 0.0 };
    format!("[KDE]\nAnimationDurationFactor={f:.2}\n")
}

// ---------- tulis file ke ~/.config ----------
/// Menulis wayfire.ini, wf-shell.ini, picom.conf, dan settings.ini GTK. Wayfire memuat ulang wayfire.ini
/// otomatis saat file berubah, jadi pergantian tampilan/aksen dari Pengaturan langsung terasa.
pub fn write_session_files(cfg: &Config, caps: Caps, dark_now: bool, config_home: &str) -> std::io::Result<()> {
    use std::fs::{create_dir_all, write};
    create_dir_all(config_home)?;
    write(format!("{config_home}/wayfire.ini"), wayfire_ini(cfg, caps, dark_now))?;
    write(format!("{config_home}/wf-shell.ini"), wf_shell_ini(cfg, caps, dark_now))?;
    write(format!("{config_home}/picom.conf"), picom_conf(cfg, caps))?;
    write(format!("{config_home}/kwinrc"), kwinrc(cfg, caps))?;
    write(format!("{config_home}/kdeglobals"), kdeglobals(cfg))?;
    for v in ["gtk-3.0", "gtk-4.0"] {
        create_dir_all(format!("{config_home}/{v}"))?;
        write(format!("{config_home}/{v}/settings.ini"), gtk_settings_ini(cfg, dark_now))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const OK: Caps = Caps { gpu_ok: true, low_ram: false };
    fn cfg(l: Look) -> Config { let mut c = Config::default(); c.look = l; c }

    #[test] fn own_panel_replaces_wf_panel_and_dock() {
        let a = autostart_section(true, true);
        assert!(a.contains("panel = dsde-panel") && !a.contains("wf-panel") && !a.contains("wf-dock") && a.contains("wf-background"));
        assert!(autostart_section(true, false).contains("dock = wf-dock"));
        assert_eq!(shell_autostart(true), "wf-background,dsde-panel,fcitx5");
        assert_eq!(shell_autostart(false), "wf-background,wf-panel,wf-dock,fcitx5");
    }
    #[test] fn ime_started_and_exported_for_emoji_picker() {
        assert!(autostart_section(true, true).contains("ime = fcitx5") && autostart_section(true, false).contains("ime = fcitx5"));
        let e = session_env(&[], OK);
        for (k, v) in IME_ENV { assert!(e.contains(&(k.to_string(), v.to_string())), "{k} hilang dari session_env"); }
        assert!(IME_ENV.contains(&("XMODIFIERS", "@im=fcitx")) && IME_ENV.contains(&("QT_IM_MODULE", "fcitx")));
    }
    #[test] fn cmdline() {
        assert!(cmdline_has("quiet seriand.safe splash", "seriand.safe") && cmdline_has("a seriand.safe=1", "seriand.safe"));
        assert!(!cmdline_has("quiet seriand.safely", "seriand.safe"));
    }
    #[test] fn vendor_parse() { assert_eq!(parse_vendor("0x10de\n"), Some(VENDOR_NVIDIA)); assert_eq!(parse_vendor("xyz"), None); }
    #[test] fn effective_rules() {
        let e = effective(&cfg(Look::Windows10), OK); assert!(e.animations && !e.wobbly && !e.blur && e.open_close && e.minimize && e.workspace && e.snap);
        assert!(effective(&cfg(Look::MacOs), OK).wobbly && effective(&cfg(Look::MacOs), OK).blur);
        let sw = Caps { gpu_ok: false, low_ram: false };
        assert!(!effective(&cfg(Look::MacOs), sw).blur && !effective(&cfg(Look::MacOs), sw).wobbly);
        assert!(!effective(&cfg(Look::Windows11), Caps { gpu_ok: true, low_ram: true }).blur);
        let mut c = cfg(Look::MacOs); c.animations = false; assert!(!effective(&c, OK).wobbly);
    }
    #[test] fn ini_per_look_differs() {
        let a = wayfire_ini(&cfg(Look::Windows10), OK, true);
        let b = wayfire_ini(&cfg(Look::MacOs), OK, true);
        assert!(!a.contains("wobbly") && !a.contains("[blur]"));
        assert!(b.contains("[wobbly]") && b.contains("[blur]") && b.contains("dock = wf-dock"));
        assert!(a.contains("open_animation = fade") && b.contains("open_animation = zoom"));
        assert!(a.contains("duration = 150ms") && b.contains("duration = 300ms"));
    }
    #[test] fn ini_motion_per_look() {
        let (w10, w11, mac) = (wayfire_ini(&cfg(Look::Windows10), OK, true), wayfire_ini(&cfg(Look::Windows11), OK, true), wayfire_ini(&cfg(Look::MacOs), OK, true));
        assert!(mac.contains("minimize_animation = squeezimize") && w10.contains("minimize_animation = zoom") && w11.contains("minimize_animation = zoom"));
        assert!(mac.contains("300ms sigmoid") && w11.contains("220ms circle") && w10.contains("150ms circle"));
        assert!(mac.contains("[vswitch]\nduration = 350ms") && mac.contains("[grid]\ntype = wobbly"));
        assert!(w10.contains("[grid]\ntype = crossfade"));
        assert_eq!(mac.matches("[scale]").count(), 1); // tidak boleh ada seksi ganda
        assert!(mac.contains("active_color = 0.125 0.129 0.141 0.70")); // translucency macOS lebih tinggi dari Win11 (0.82)
        assert!(w11.contains(" 0.82"));
    }
    #[test] fn speed_changes_ini_and_kdeglobals() {
        let mut c = cfg(Look::MacOs); c.anim_speed = Speed::Fast;
        assert!(wayfire_ini(&c, OK, true).contains("195ms sigmoid")); // 300 * 0.65
        assert!(kdeglobals(&c).contains("AnimationDurationFactor=0.65"));
        c.animations = false;
        assert!(kdeglobals(&c).contains("AnimationDurationFactor=0.00"));
        assert!(!wayfire_ini(&c, OK, true).contains("squeezimize"));
    }
    #[test] fn per_animation_switches_reach_every_backend() {
        let mut c = cfg(Look::MacOs);
        c.set_anim_on(AnimKind::Minimize, false); c.set_anim_on(AnimKind::Workspace, false); c.set_anim_on(AnimKind::Snap, false);
        c.set_anim_ms(AnimKind::OpenClose, 500);
        let w = wayfire_ini(&c, OK, true);
        assert!(w.contains("duration = 500ms sigmoid") && w.contains("open_animation = zoom"), "buka/tutup tetap hidup dengan durasi sendiri");
        assert!(w.contains("minimize_duration = 0ms linear"));
        assert!(w.contains("[vswitch]\nduration = 0ms linear") && w.contains("[grid]\ntype = none"));
        assert!(w.contains("animate") && w.contains("wobbly"), "wobbly saat drag tetap ikut saklar Wobbly, bukan Snap");
        let k = kwinrc(&c, OK);
        assert!(k.contains("magiclampEnabled=false") && k.contains("slideEnabled=false") && k.contains("fadeEnabled=true"));
        assert!(picom_conf(&c, OK).contains("fading = true"));
        // semua dimatikan lewat item -> plugin animate tak dimuat, fade mati
        c.set_anim_on(AnimKind::OpenClose, false);
        let w = wayfire_ini(&c, OK, true);
        assert!(w.contains("open_animation = none") && !w.contains(" animate"));
        assert!(picom_conf(&c, OK).contains("fading = false") && kwinrc(&c, OK).contains("fadeEnabled=false"));
        // global mati: workspace juga 0ms (sebelumnya bawaan Wayfire tetap beranimasi)
        let mut g = cfg(Look::Windows11); g.animations = false;
        assert!(wayfire_ini(&g, OK, true).contains("[vswitch]\nduration = 0ms linear"));
    }
    #[test] fn ini_no_animation_and_software() {
        let mut c = cfg(Look::Windows11); c.animations = false;
        let t = wayfire_ini(&c, Caps { gpu_ok: false, low_ram: false }, false);
        assert!(t.contains("open_animation = none") && !t.contains("blur") && !t.contains("wobbly"));
        assert!(t.contains("plugins = ") && !t.contains("animate move"));
    }
    #[test] fn win10_uses_accent_titlebar() {
        let mut c = cfg(Look::Windows10); c.accent = Accent(255, 0, 0);
        assert!(wayfire_ini(&c, OK, true).contains("active_color = 1.000 0.000 0.000 1.00"));
    }
    #[test] fn panel_positions() {
        assert!(wf_shell_ini(&cfg(Look::MacOs), OK, true).contains("position = top"));
        assert!(wf_shell_ini(&cfg(Look::MacOs), OK, true).contains("[dock]"));
        assert!(wf_shell_ini(&cfg(Look::Windows11), OK, true).contains("widgets_center = menu window-list"));
        assert!(!wf_shell_ini(&cfg(Look::Windows10), OK, true).contains("[dock]"));
    }
    #[test] fn env_nvidia_and_software() {
        let e = session_env(&[VENDOR_NVIDIA], OK);
        assert!(e.iter().any(|(k, _)| k == "WLR_NO_HARDWARE_CURSORS"));
        assert!(!e.iter().any(|(k, _)| k == "WLR_RENDERER"));
        let e = session_env(&[], Caps { gpu_ok: false, low_ram: false });
        assert!(e.contains(&("WLR_RENDERER".into(), "pixman".into())));
    }
    #[test] fn env_devices_and_gtk_fallback() {
        let dev = vec!["/dev/dri/card0".to_string(), "/dev/dri/card1".to_string()];
        let e = session_env_for(&dev, &[VENDOR_NVIDIA], OK);
        assert!(e.contains(&("WLR_DRM_DEVICES".into(), "/dev/dri/card0:/dev/dri/card1".into())));
        assert!(!e.iter().any(|(k, _)| k == "GSK_RENDERER"));
        let e = session_env_for(&[], &[], Caps { gpu_ok: false, low_ram: true });
        assert!(!e.iter().any(|(k, _)| k == "WLR_DRM_DEVICES") && e.contains(&("GSK_RENDERER".into(), "cairo".into())));
    }
    #[test] fn env_limits_malloc_arenas() {
        assert!(session_env(&[], OK).contains(&("MALLOC_ARENA_MAX".into(), "2".into())));
    }
    #[test] fn caps_file_roundtrip() {
        assert_eq!(parse_caps("gpu_ok=0\nlow_ram=1\n"), Some(Caps { gpu_ok: false, low_ram: true }));
        assert_eq!(parse_caps("gpu_ok=1\n"), None);
    }
    #[test] fn gtk_ini_dark() {
        let mut c = Config::default(); c.theme = ThemeMode::Dark;
        assert!(gtk_settings_ini(&c, false).contains("prefer-dark-theme=1"));
    }
    #[test] fn kwin_wobbly_x11() {
        let m = kwinrc(&cfg(Look::MacOs), OK);
        assert!(m.contains("wobblywindowsEnabled=true") && m.contains("magiclampEnabled=true") && m.contains("ButtonsOnLeft=XIA"));
        let w = kwinrc(&cfg(Look::Windows10), OK);
        assert!(w.contains("wobblywindowsEnabled=false") && w.contains("ButtonsOnRight=IAX") && w.contains("magiclampEnabled=false"));
        assert!(kwinrc(&cfg(Look::MacOs), Caps { gpu_ok: false, low_ram: false }).contains("wobblywindowsEnabled=false"));
    }
    #[test] fn picom_and_files() {
        let t = picom_conf(&cfg(Look::MacOs), OK);
        assert!(t.contains("glx") && t.contains("dual_kawase") && t.contains("corner-radius = 10"));
        assert!(picom_conf(&cfg(Look::MacOs), Caps { gpu_ok: false, low_ram: false }).contains("xrender"));
        let d = std::env::temp_dir().join(format!("seriand-test-{}", std::process::id()));
        let d = d.to_str().unwrap();
        write_session_files(&cfg(Look::Windows11), OK, true, d).unwrap();
        for f in ["wayfire.ini", "wf-shell.ini", "picom.conf", "kwinrc", "gtk-4.0/settings.ini"] { assert!(std::path::Path::new(&format!("{d}/{f}")).exists(), "{f}"); }
        std::fs::remove_dir_all(d).ok();
    }
}
