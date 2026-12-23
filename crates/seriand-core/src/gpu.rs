//! Deteksi GPU, penilaian driver, dan tangga fallback (penuh -> ... -> software).
//!
//! Semua fungsi penilaian murni (data masuk -> keputusan keluar) agar bisa diuji tanpa GPU.
//! Hanya `scan_cards`, `pci_gpus`, dan `nvidia_modeset` yang membaca /sys.
//!
//! Alur keputusan:
//!   1. `scan_cards` membaca kartu DRM (/sys/class/drm/cardN) beserta driver yang terikat.
//!   2. `make_plan` memilih perangkat DRM yang layak, mengurutkannya (iGPU dulu, Nvidia proprietary terakhir),
//!      dan menentukan apakah rendering GL layak (`gl`).
//!   3. `build_ladder` menyusun anak tangga fallback; DSWM turun satu anak tangga bila kompositor gagal cepat.
use crate::runtime::{parse_vendor, Caps, VENDOR_NVIDIA};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuCard {
    /// "card0" untuk kartu DRM, atau alamat PCI ("0000:01:00.0") untuk `pci_gpus`.
    pub node: String,
    pub vendor: u16,
    pub device: u16,
    /// Nama driver kernel yang terikat ke perangkat (None = belum ada driver).
    pub driver: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Intel, Amd, Nouveau, NvidiaProp, Virtual, Framebuffer, Unbound, Other }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuMode { Auto, Igpu, Software }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto { Wayland, X11 }

pub fn kind(c: &GpuCard) -> Kind {
    match c.driver.as_deref() {
        None => Kind::Unbound,
        Some("nvidia") => Kind::NvidiaProp,
        Some("nouveau") => Kind::Nouveau,
        Some("i915") | Some("xe") => Kind::Intel,
        Some("amdgpu") | Some("radeon") => Kind::Amd,
        Some("virtio_gpu") | Some("virtio-pci") | Some("vmwgfx") | Some("bochs") | Some("bochs-drm")
        | Some("qxl") | Some("vboxvideo") => Kind::Virtual,
        Some("simple-framebuffer") | Some("simpledrm") | Some("efi-framebuffer") | Some("vesa-framebuffer") => Kind::Framebuffer,
        Some(_) => Kind::Other,
    }
}

/// (layak dipakai sebagai output KMS, mendukung render GL berakselerasi)
fn judge(c: &GpuCard, proto: Proto, modeset: Option<bool>) -> (bool, bool) {
    match kind(c) {
        Kind::Intel | Kind::Amd | Kind::Nouveau => (true, true),
        // Wayland di driver proprietary Nvidia wajib nvidia-drm.modeset=1; X11 tidak.
        Kind::NvidiaProp => { let ok = proto == Proto::X11 || modeset == Some(true); (ok, ok) }
        // VM: KMS layak; GL "asli" hanya di virtio-gpu / vmware (bochs & virtualbox -> software).
        Kind::Virtual => (true, c.vendor == 0x1af4 || c.vendor == 0x15ad),
        // Driver lain (mis. ast/mgag200 di server) & simpledrm: layar jalan, tapi GL tak bisa diandalkan.
        Kind::Framebuffer | Kind::Other => (true, false),
        Kind::Unbound => (false, false),
    }
}

fn rank(c: &GpuCard) -> u8 {
    match kind(c) {
        Kind::Intel | Kind::Amd => 0,
        Kind::Nouveau | Kind::Virtual => 1,
        Kind::NvidiaProp => 2,
        Kind::Other => 3,
        Kind::Framebuffer => 4,
        Kind::Unbound => 5,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Perangkat DRM yang layak, berurutan (yang pertama = primer/kompositor), mis. "/dev/dri/card0".
    pub devices: Vec<String>,
    /// Rendering GL berakselerasi layak di perangkat primer.
    pub gl: bool,
    /// Lebih dari satu perangkat (laptop Optimus/hybrid).
    pub hybrid: bool,
}

pub fn make_plan(cards: &[GpuCard], mode: GpuMode, proto: Proto, modeset: Option<bool>) -> Plan {
    let mut v: Vec<(u8, bool, &GpuCard)> = cards.iter().filter_map(|c| {
        let (usable, accel) = judge(c, proto, modeset);
        if usable { Some((rank(c), accel, c)) } else { None }
    }).collect();
    // simpledrm hanya dipakai bila tak ada GPU sungguhan.
    if v.iter().any(|x| kind(x.2) != Kind::Framebuffer) { v.retain(|x| kind(x.2) != Kind::Framebuffer); }
    // Mode igpu: abaikan Nvidia proprietary selama ada GPU lain (laptop hybrid bermasalah).
    if mode == GpuMode::Igpu && v.iter().any(|x| kind(x.2) != Kind::NvidiaProp) { v.retain(|x| kind(x.2) != Kind::NvidiaProp); }
    v.sort_by(|a, b| (a.0, &a.2.node).cmp(&(b.0, &b.2.node)));
    let gl = mode != GpuMode::Software && v.first().map(|x| x.1).unwrap_or(false);
    Plan {
        devices: v.iter().map(|x| format!("/dev/dri/{}", x.2.node)).collect(),
        gl,
        hybrid: v.len() > 1,
    }
}

// ---------- Tangga fallback ----------
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rung {
    pub name: &'static str,
    pub caps: Caps,
    pub devices: Vec<String>,
    /// false = paksa matikan animasi (jaring pengaman terakhir).
    pub animations: bool,
}

pub fn build_ladder(p: &Plan, low_ram: bool) -> Vec<Rung> {
    let mut l = Vec::new();
    let first: Vec<String> = p.devices.iter().take(1).cloned().collect();
    if p.gl {
        l.push(Rung { name: "penuh", caps: Caps { gpu_ok: true, low_ram }, devices: p.devices.clone(), animations: true });
        if !low_ram {
            l.push(Rung { name: "GPU tanpa blur", caps: Caps { gpu_ok: true, low_ram: true }, devices: p.devices.clone(), animations: true });
        }
        if p.devices.len() > 1 {
            l.push(Rung { name: "GPU utama saja", caps: Caps { gpu_ok: true, low_ram: true }, devices: first.clone(), animations: true });
        }
    }
    l.push(Rung { name: "software", caps: Caps { gpu_ok: false, low_ram: true }, devices: first.clone(), animations: true });
    l.push(Rung { name: "software minimal", caps: Caps { gpu_ok: false, low_ram: true }, devices: first, animations: false });
    l
}

// ---------- Ingatan tangga (disimpan di ~/.cache/seriand/gpu-state) ----------
/// (nomor anak tangga, stabil?). stabil=false berarti percobaan terakhir belum terbukti (gagal cepat / macet / mesin dimatikan).
pub fn parse_state(t: &str) -> Option<(usize, bool)> {
    let (mut r, mut s) = (None, None);
    for l in t.lines() {
        if let Some(v) = l.strip_prefix("rung=") { r = v.trim().parse().ok(); }
        else if let Some(v) = l.strip_prefix("stable=") { s = Some(v.trim() == "1"); }
    }
    Some((r?, s?))
}
pub fn fmt_state(rung: usize, stable: bool) -> String { format!("rung={rung}\nstable={}\n", stable as u8) }

/// Mulai dari anak tangga terakhir yang terbukti stabil; bila percobaan terakhir tak terbukti, turun satu.
pub fn start_rung(state: Option<(usize, bool)>, last: usize) -> usize {
    match state { None => 0, Some((n, true)) => n.min(last), Some((n, false)) => (n + 1).min(last) }
}

// ---------- Opsi baris perintah kernel / env ----------
pub fn cmdline_value<'a>(cmdline: &'a str, key: &str) -> Option<&'a str> {
    cmdline.split_whitespace().find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
}

/// `seriand.gpu=auto|igpu|software|reset` (atau env DSWM_GPU). `force_sw` = seriand.safe / DSWM_FORCE_SOFTWARE.
/// Mengembalikan (mode, hapus_ingatan).
pub fn parse_mode(cmdline: &str, env_val: Option<&str>, force_sw: bool) -> (GpuMode, bool) {
    let v = env_val.or_else(|| cmdline_value(cmdline, "seriand.gpu"));
    let reset = v == Some("reset");
    let mode = if force_sw { GpuMode::Software } else {
        match v { Some("software") | Some("sw") => GpuMode::Software, Some("igpu") => GpuMode::Igpu, _ => GpuMode::Auto }
    };
    (mode, reset)
}

// ---------- Nvidia tanpa driver proprietary ----------
/// Kartu Nvidia di PCI yang belum punya driver sama sekali (GPU terlalu lama untuk driver Debian, modul DKMS
/// gagal/ditolak Secure Boot, atau driver baru belum mendukungnya): coba nouveau agar tetap dapat KMS + OpenGL.
pub fn needs_nouveau(c: &GpuCard) -> bool { c.vendor == VENDOR_NVIDIA && c.driver.is_none() }

// ---------- Baca /sys ----------
fn driver_of(dev: &Path) -> Option<String> {
    std::fs::read_link(dev.join("driver")).ok()?.file_name().map(|n| n.to_string_lossy().to_string())
}
fn hex16(p: &Path) -> u16 { std::fs::read_to_string(p).ok().and_then(|t| parse_vendor(&t)).unwrap_or(0) }

/// Kartu DRM (cardN). Kartu tanpa file vendor (simpledrm) tetap dicatat dengan vendor 0.
pub fn scan_cards() -> Vec<GpuCard> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !(n.starts_with("card") && n.len() > 4 && n[4..].chars().all(|c| c.is_ascii_digit())) { continue; }
            let dev = e.path().join("device");
            v.push(GpuCard { node: n, vendor: hex16(&dev.join("vendor")), device: hex16(&dev.join("device")), driver: driver_of(&dev) });
        }
    }
    v.sort_by(|a, b| a.node.cmp(&b.node));
    v
}

/// Semua GPU di bus PCI (kelas 0x03xxxx), termasuk yang belum punya driver (tidak muncul di /sys/class/drm).
pub fn pci_gpus() -> Vec<GpuCard> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/sys/bus/pci/devices") {
        for e in rd.flatten() {
            let p = e.path();
            let class = std::fs::read_to_string(p.join("class")).ok()
                .and_then(|t| u32::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok()).unwrap_or(0);
            if class >> 16 != 0x03 { continue; }
            v.push(GpuCard { node: e.file_name().to_string_lossy().to_string(), vendor: hex16(&p.join("vendor")), device: hex16(&p.join("device")), driver: driver_of(&p) });
        }
    }
    v.sort_by(|a, b| a.node.cmp(&b.node));
    v
}

/// nvidia-drm.modeset aktif? None = modul nvidia_drm tidak dimuat.
pub fn nvidia_modeset() -> Option<bool> {
    Some(std::fs::read_to_string("/sys/module/nvidia_drm/parameters/modeset").ok()?.trim() == "Y")
}

// ---------- Renderer kompositor native (GL atau software/CPU) ----------
/// Renderer yang dipakai kompositor native DSWM di TTY.
/// `Gl` = hanya GLES (gagal = berhenti), `Soft` = hanya CPU (pixman + dumb buffer), `Auto` = coba GL, bila gagal membuka GPU turun ke CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeRenderer { Gl, Soft, Auto }

/// Pilihan eksplisit: env `DSWM_RENDERER` lalu `seriand.renderer=` di baris perintah kernel (gl | soft/software/pixman/cpu | auto).
/// Tanpa pilihan eksplisit: rencana GPU yang menentukan (`plan_gl` false = langsung CPU, tanpa mencoba EGL yang pasti gagal/tak stabil).
pub fn parse_renderer(env_val: Option<&str>, cmdline: &str, plan_gl: bool) -> NativeRenderer {
    let v = env_val.or_else(|| cmdline_value(cmdline, "seriand.renderer"));
    match v.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("gl") | Some("gles") | Some("egl") => NativeRenderer::Gl,
        Some("soft") | Some("software") | Some("pixman") | Some("cpu") => NativeRenderer::Soft,
        Some("auto") => NativeRenderer::Auto,
        _ => if plan_gl { NativeRenderer::Auto } else { NativeRenderer::Soft },
    }
}

/// Renderer CPU lambat bila efek berat: wobbly (jendela diskalakan tiap frame) dimatikan kecuali diminta (`keep_fx`, env DSWM_SOFT_FX=1).
/// Animasi buka/tutup/minimize/workspace dan translucency tetap jalan.
pub fn soft_config(cfg: &crate::Config, keep_fx: bool) -> crate::Config {
    let mut c = cfg.clone();
    if !keep_fx { c.wobbly = false; }
    c
}

/// Penghitung kegagalan render beruntun. Satu frame berhasil mengosongkan hitungan; terlalu banyak gagal beruntun = backend tak bisa
/// dipakai (mis. dumb buffer ditolak driver, layar hitam) sehingga DSWM harus keluar agar tangga fallback turun (Wayfire -> X11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FailCounter { run: u32 }
pub const RENDER_FAIL_LIMIT: u32 = 30;
impl FailCounter {
    pub fn ok(&mut self) { self.run = 0; }
    /// Catat satu kegagalan; true bila batas terlampaui (menyerah).
    pub fn fail(&mut self) -> bool { self.run += 1; self.run >= RENDER_FAIL_LIMIT }
    pub fn count(&self) -> u32 { self.run }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(n: &str, vendor: u16, drv: Option<&str>) -> GpuCard { GpuCard { node: n.into(), vendor, device: 0x1b80, driver: drv.map(|d| d.into()) } }
    fn intel() -> GpuCard { card("card0", 0x8086, Some("i915")) }
    fn nv() -> GpuCard { card("card1", VENDOR_NVIDIA, Some("nvidia")) }

    #[test] fn kinds() {
        assert_eq!(kind(&nv()), Kind::NvidiaProp);
        assert_eq!(kind(&card("card0", VENDOR_NVIDIA, Some("nouveau"))), Kind::Nouveau);
        assert_eq!(kind(&card("card0", 0, Some("simple-framebuffer"))), Kind::Framebuffer);
        assert_eq!(kind(&card("card0", 0x1002, None)), Kind::Unbound);
        assert_eq!(kind(&card("card0", 0x102b, Some("mgag200"))), Kind::Other);
    }
    #[test] fn nvidia_only_needs_modeset_on_wayland() {
        let c = [card("card0", VENDOR_NVIDIA, Some("nvidia"))];
        let p = make_plan(&c, GpuMode::Auto, Proto::Wayland, Some(true));
        assert!(p.gl && p.devices == vec!["/dev/dri/card0".to_string()] && !p.hybrid);
        let p = make_plan(&c, GpuMode::Auto, Proto::Wayland, Some(false));
        assert!(!p.gl && p.devices.is_empty());
        assert!(make_plan(&c, GpuMode::Auto, Proto::Wayland, None).devices.is_empty());
        // X11 tidak butuh modeset
        assert!(make_plan(&c, GpuMode::Auto, Proto::X11, None).gl);
    }
    #[test] fn hybrid_igpu_first() {
        let c = [nv().clone(), intel()]; // card1 = nvidia, card0 = intel (urutan input sengaja dibalik)
        let p = make_plan(&c, GpuMode::Auto, Proto::Wayland, Some(true));
        assert_eq!(p.devices, vec!["/dev/dri/card0".to_string(), "/dev/dri/card1".to_string()]);
        assert!(p.gl && p.hybrid);
        let p = make_plan(&c, GpuMode::Igpu, Proto::Wayland, Some(true));
        assert_eq!(p.devices, vec!["/dev/dri/card0".to_string()]);
        // Igpu tetap memakai Nvidia bila itu satu-satunya GPU
        let p = make_plan(&[nv()], GpuMode::Igpu, Proto::Wayland, Some(true));
        assert_eq!(p.devices.len(), 1);
    }
    #[test] fn software_mode_and_framebuffer() {
        let c = [intel()];
        assert!(!make_plan(&c, GpuMode::Software, Proto::Wayland, None).gl);
        let fb = [card("card0", 0, Some("simple-framebuffer"))];
        let p = make_plan(&fb, GpuMode::Auto, Proto::Wayland, None);
        assert!(!p.gl && p.devices == vec!["/dev/dri/card0".to_string()]);
        // simpledrm dibuang bila ada GPU sungguhan
        let both = [fb[0].clone(), card("card1", 0x1002, Some("amdgpu"))];
        assert_eq!(make_plan(&both, GpuMode::Auto, Proto::Wayland, None).devices, vec!["/dev/dri/card1".to_string()]);
    }
    #[test] fn vm_gpu() {
        assert!(make_plan(&[card("card0", 0x1af4, Some("virtio_gpu"))], GpuMode::Auto, Proto::Wayland, None).gl);
        assert!(!make_plan(&[card("card0", 0x80ee, Some("vboxvideo"))], GpuMode::Auto, Proto::Wayland, None).gl);
    }
    #[test] fn ladder_shapes() {
        let hy = make_plan(&[intel(), nv()], GpuMode::Auto, Proto::Wayland, Some(true));
        let names: Vec<_> = build_ladder(&hy, false).iter().map(|r| r.name).collect();
        assert_eq!(names, ["penuh", "GPU tanpa blur", "GPU utama saja", "software", "software minimal"]);
        let single = make_plan(&[intel()], GpuMode::Auto, Proto::Wayland, None);
        let names: Vec<_> = build_ladder(&single, true).iter().map(|r| r.name).collect();
        assert_eq!(names, ["penuh", "software", "software minimal"]); // RAM sempit: tak ada anak tangga "tanpa blur"
        let sw = make_plan(&[intel()], GpuMode::Software, Proto::Wayland, None);
        let l = build_ladder(&sw, false);
        assert_eq!(l.len(), 2);
        assert!(!l[0].caps.gpu_ok && l[0].animations && !l[1].animations);
        let hy_l = build_ladder(&hy, false);
        assert_eq!(hy_l[2].devices.len(), 1); // "GPU utama saja" = hanya iGPU
    }
    #[test] fn state_roundtrip_and_start() {
        assert_eq!(parse_state(&fmt_state(2, false)), Some((2, false)));
        assert_eq!(parse_state("sampah"), None);
        assert_eq!(start_rung(None, 4), 0);
        assert_eq!(start_rung(Some((1, true)), 4), 1);
        assert_eq!(start_rung(Some((1, false)), 4), 2);
        assert_eq!(start_rung(Some((4, false)), 4), 4); // tak melewati anak tangga terakhir
    }
    #[test] fn modes() {
        assert_eq!(parse_mode("quiet seriand.gpu=igpu", None, false), (GpuMode::Igpu, false));
        assert_eq!(parse_mode("quiet seriand.gpu=reset", None, false), (GpuMode::Auto, true));
        assert_eq!(parse_mode("quiet", Some("software"), false), (GpuMode::Software, false));
        assert_eq!(parse_mode("seriand.gpu=igpu", None, true).0, GpuMode::Software);
        assert_eq!(cmdline_value("a seriand.gpu=x b", "seriand.gpu"), Some("x"));
        assert_eq!(cmdline_value("seriand.gpuz=x", "seriand.gpu"), None);
    }
    #[test] fn nouveau_rule() {
        assert!(needs_nouveau(&card("0000:01:00.0", VENDOR_NVIDIA, None)));
        assert!(!needs_nouveau(&card("0000:01:00.0", VENDOR_NVIDIA, Some("nvidia"))));
        assert!(!needs_nouveau(&card("0000:00:02.0", 0x8086, None)));
    }
    #[test] fn renderer_choice() {
        assert_eq!(parse_renderer(None, "quiet", true), NativeRenderer::Auto);
        assert_eq!(parse_renderer(None, "quiet", false), NativeRenderer::Soft);
        assert_eq!(parse_renderer(Some("gl"), "", false), NativeRenderer::Gl);
        assert_eq!(parse_renderer(Some("PIXMAN"), "", true), NativeRenderer::Soft);
        assert_eq!(parse_renderer(None, "a seriand.renderer=cpu b", true), NativeRenderer::Soft);
        assert_eq!(parse_renderer(Some("auto"), "", false), NativeRenderer::Auto);
        assert_eq!(parse_renderer(Some("ngawur"), "", true), NativeRenderer::Auto); // nilai tak dikenal = abaikan
        assert_eq!(parse_renderer(Some("soft"), "seriand.renderer=gl", true), NativeRenderer::Soft); // env menang atas cmdline
    }
    #[test] fn soft_config_drops_wobbly_only() {
        let c = crate::Config::default();
        assert!(c.wobbly);
        let s = soft_config(&c, false);
        assert!(!s.wobbly && s.animations && s.translucency && s.look == c.look);
        assert!(soft_config(&c, true).wobbly);
    }
    #[test] fn fail_counter_gives_up_and_resets() {
        let mut f = FailCounter::default();
        for _ in 0..RENDER_FAIL_LIMIT - 1 { assert!(!f.fail()); }
        f.ok();
        assert_eq!(f.count(), 0);
        for _ in 0..RENDER_FAIL_LIMIT - 1 { assert!(!f.fail()); }
        assert!(f.fail());
    }
}
