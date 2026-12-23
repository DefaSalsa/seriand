//! Backend DRM/KMS + libinput + libseat untuk kompositor native DSWM (TAHAP 2): sesi nyata di TTY, tanpa host Wayland/X11.
//!
//! STATUS: DRAF. Belum pernah dikompilasi (sandbox pembuat tanpa Rust dan tanpa akses crates.io) dan belum pernah dijalankan
//! di GPU nyata. Ditulis mengikuti pola contoh `anvil` smithay 0.7; perkirakan beberapa error API kecil saat build pertama
//! (paling rawan: `GbmFramebufferExporter::new`, `DrmCompositor::new`, `reset_state`). Kirim log job CI `backend`.
//!
//! Alur:
//!   libseat (logind/seatd) -> buka /dev/dri/card* tanpa root -> DrmDevice + GBM + EGL (GlesRenderer)
//!   -> satu DrmCompositor per monitor terhubung pertama -> gambar adegan bersama (`native::scene_elements`) + kursor
//!   libinput (via udev + libseat) -> `State::on_input` (sama dengan backend winit)
//!   VBlank mengatur irama gambar: hanya menggambar bila ada perubahan (`state.redraw`) atau animasi (`wm.is_animating`).
//!
//! GPU: urutan kandidat = `DSWM_DRM_DEVICES`/`WLR_DRM_DEVICES` (dipisah ':', diisi rencana GPU DSWM), lalu GPU primer seat, lalu sisanya.
//! Dipakai GPU kandidat pertama yang punya monitor terhubung, dan render + scanout di GPU yang sama (tanpa multi-GPU copy):
//! pada laptop hybrid, monitor yang tersambung ke Nvidia dirender oleh Nvidia. Nvidia proprietary butuh `nvidia-drm.modeset=1`
//! dan libnvidia-egl-gbm; tanpa itu pembukaan perangkat gagal dan DSWM turun ke anak tangga fallback berikutnya.
//!
//! Multi-monitor: semua konektor terhubung di GPU terpilih dipakai, disusun kiri ke kanan (monitor pertama = utama: panel/dock,
//! area kerja WM, snap). Hotplug (udev): monitor baru ditambah, yang dicabut dibuang, tata letak dihitung ulang.
//! Renderer software (VM / GPU bermasalah): lihat `drm_soft.rs` (Part 2); `run` memilihnya otomatis bila GL gagal dibuka.
//! BELUM ada: monitor di beberapa GPU sekaligus, tata letak/rotasi/skala per monitor, panel per monitor, DPMS/idle blank,
//! pengaturan libinput dari konfigurasi (saat ini: tap-to-click dinyalakan), tema kursor xcursor (panah bawaan).
use crate::native::*;
use smithay::desktop::layer_map_for_output;
use seriand_core::{gpu::{parse_renderer, NativeRenderer}, Config};
use smithay::{
    backend::{
        allocator::{
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc,
        },
        drm::{
            compositor::{DrmCompositor, FrameFlags},
            exporter::gbm::GbmFramebufferExporter,
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
        },
        egl::{EGLContext, EGLDisplay},
        input::InputEvent as SmInput,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            element::{memory::MemoryRenderBuffer, utils::{Relocate, RelocateRenderElement}},
            gles::GlesRenderer,
        },
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::EventLoop,
        drm::control::{connector, crtc, Device as ControlDevice, Mode as DrmMode, ModeTypeFlags},
        input::Libinput,
        rustix::fs::OFlags,
        wayland_server::{backend::GlobalId, Display, DisplayHandle},
    },
    utils::{DeviceFd, Physical, Point, Transform},
};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc, time::{Duration, Instant}};

type Comp = DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;
pub(crate) type Res<T> = Result<T, Box<dyn std::error::Error>>;

const COLOR_FORMATS: [Fourcc; 4] = [Fourcc::Xrgb8888, Fourcc::Argb8888, Fourcc::Xbgr8888, Fourcc::Abgr8888];
pub(crate) const CLEAR: [f32; 4] = [0.10, 0.11, 0.13, 1.0];

/// Satu monitor: output Wayland + compositor DRM-nya.
struct Mon {
    output: Output,
    global: GlobalId,
    comp: Comp,
    conn: connector::Handle,
    crtc: crtc::Handle,
    size: (i32, i32),
    /// Posisi x di ruang global (kiri ke kanan).
    x: i32,
    /// Frame sudah diantrikan dan menunggu VBlank.
    pending: bool,
    /// Perlu digambar ulang.
    dirty: bool,
}

/// GPU terpilih + semua monitornya. Dibagi lewat `Rc<RefCell<..>>` antara callback calloop (satu thread).
struct Dev {
    renderer: GlesRenderer,
    drm: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    fd: DrmDeviceFd,
    path: PathBuf,
    arrow: MemoryRenderBuffer,
    mons: Vec<Mon>,
    /// Sesi aktif (false saat pindah VT).
    active: bool,
}

pub(crate) type Found = (connector::Info, crtc::Handle, DrmMode);

struct Pick {
    drm: DrmDevice,
    notifier: smithay::backend::drm::DrmDeviceNotifier,
    fd: DrmDeviceFd,
    gbm: GbmDevice<DrmDeviceFd>,
    renderer: GlesRenderer,
    path: PathBuf,
    first: Found,
}

/// Daftar kandidat perangkat DRM: env (rencana GPU DSWM) -> GPU primer -> sisanya, tanpa duplikat.
pub(crate) fn candidate_devices(seat: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| if !v.contains(&p) { v.push(p) };
    let env = std::env::var("DSWM_DRM_DEVICES").or_else(|_| std::env::var("WLR_DRM_DEVICES")).unwrap_or_default();
    for p in env.split(':').filter(|s| !s.is_empty()) { push(PathBuf::from(p)); }
    if let Ok(Some(p)) = primary_gpu(seat) { push(p); }
    if let Ok(all) = all_gpus(seat) { for p in all { push(p); } }
    v
}

/// Pilih mode: `DSWM_MODE=WxH` bila ada yang cocok, lalu mode "preferred" EDID, lalu mode pertama.
pub(crate) fn choose_mode(modes: &[DrmMode]) -> Option<DrmMode> {
    if let Ok(want) = std::env::var("DSWM_MODE") {
        if let Some((w, h)) = want.split_once('x').and_then(|(w, h)| Some((w.parse::<u16>().ok()?, h.parse::<u16>().ok()?))) {
            if let Some(m) = modes.iter().find(|m| m.size() == (w, h)) { return Some(*m); }
        }
    }
    modes.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).or_else(|| modes.first()).copied()
}

/// Semua konektor terhubung yang belum dipakai (`skip`), masing-masing dengan CRTC unik (tidak ada di `used`) dan mode-nya.
pub(crate) fn find_connected(fd: &DrmDeviceFd, skip: &[connector::Handle], used: &mut Vec<crtc::Handle>) -> Vec<Found> {
    let mut out = Vec::new();
    let Ok(res) = fd.resource_handles() else { return out };
    for &ch in res.connectors() {
        if skip.contains(&ch) { continue; }
        let Ok(info) = fd.get_connector(ch, true) else { continue };
        if info.state() != connector::State::Connected { continue; }
        let Some(mode) = choose_mode(info.modes()) else { continue };
        // CRTC: yang sudah terpasang di encoder saat ini dulu (tanpa modeset berlebih), lalu yang mungkin; tak boleh dipakai ganda.
        let mut crtc_h = info.current_encoder().and_then(|e| fd.get_encoder(e).ok()).and_then(|e| e.crtc()).filter(|c| !used.contains(c));
        if crtc_h.is_none() {
            for &eh in info.encoders() {
                let Ok(enc) = fd.get_encoder(eh) else { continue };
                if let Some(c) = res.filter_crtcs(enc.possible_crtcs()).into_iter().find(|c| !used.contains(c)) { crtc_h = Some(c); break; }
            }
        }
        if let Some(c) = crtc_h { used.push(c); out.push((info, c, mode)); }
    }
    out
}

/// Bangun DrmCompositor untuk satu konektor/CRTC (dipakai saat start dan saat hotplug).
fn make_comp(drm: &mut DrmDevice, gbm: &GbmDevice<DrmDeviceFd>, renderer: &GlesRenderer, path: &Path, output: &Output,
             conn: connector::Handle, crtc: crtc::Handle, mode: DrmMode) -> Res<Comp> {
    let surface = drm.create_surface(crtc, mode, &[conn]).map_err(|e| format!("create_surface: {e}"))?;
    let planes = surface.planes().clone();
    let allocator = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
    let render_node = DrmNode::from_path(path).ok().and_then(|n| n.node_with_type(NodeType::Render)).and_then(|r| r.ok());
    let exporter = GbmFramebufferExporter::new(gbm.clone(), render_node.into());
    let formats: Vec<_> = renderer.egl_context().dmabuf_render_formats().iter().copied().collect();
    Ok(DrmCompositor::new(output, surface, Some(planes), allocator, exporter, COLOR_FORMATS, formats, drm.cursor_size(), Some(gbm.clone()))
        .map_err(|e| format!("DrmCompositor: {e}"))?)
}

/// Buat output Wayland + compositor untuk satu monitor (posisi diatur `relayout`).
fn make_mon(drm: &mut DrmDevice, gbm: &GbmDevice<DrmDeviceFd>, renderer: &GlesRenderer, path: &Path, dh: &DisplayHandle, f: &Found) -> Res<Mon> {
    let (info, crtc, mode) = f;
    let (w, h) = mode.size();
    let m = Mode { size: (w as i32, h as i32).into(), refresh: mode.vrefresh() as i32 * 1000 };
    let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
    let (pw, ph) = info.size().unwrap_or((0, 0));
    let output = Output::new(name.clone(), PhysicalProperties { size: (pw as i32, ph as i32).into(), subpixel: Subpixel::Unknown, make: "Seriand".into(), model: name.clone() });
    let global = output.create_global::<State>(dh);
    output.change_current_state(Some(m), Some(Transform::Normal), None, Some((0, 0).into()));
    output.set_preferred(m);
    let comp = make_comp(drm, gbm, renderer, path, &output, info.handle(), *crtc, *mode)?;
    eprintln!("DSWM drm: monitor {name} {w}x{h} @ {}Hz", mode.vrefresh());
    Ok(Mon { output, global, comp, conn: info.handle(), crtc: *crtc, size: (w as i32, h as i32), x: 0, pending: false, dirty: true })
}

/// Susun monitor kiri ke kanan; monitor pertama = utama (area kerja WM, panel/dock, snap).
fn relayout(d: &mut Dev, state: &mut State) {
    let (mut x, mut h) = (0, 0);
    for m in d.mons.iter_mut() {
        m.x = x;
        m.output.change_current_state(None, None, None, Some((x, 0).into()));
        x += m.size.0;
        h = h.max(m.size.1);
        m.dirty = true;
    }
    state.outputs = d.mons.iter().map(|m| m.output.clone()).collect();
    if let Some(p) = d.mons.first() {
        state.output = p.output.clone();
    }
    // Area kerja per monitor (maximize/snap berlaku di monitor mana pun); hotplug menyusun ulang jendela.
    state.update_work_area();
    state.screen = (x.max(1), h.max(1));
    state.pointer.x = state.pointer.x.clamp(0.0, (state.screen.0 - 1) as f64);
    state.pointer.y = state.pointer.y.clamp(0.0, (state.screen.1 - 1) as f64);
    state.redraw = true;
}

/// Samakan daftar monitor dengan keadaan DRM: buang yang dicabut, tambah yang baru, lalu susun ulang.
fn sync_monitors(d: &mut Dev, state: &mut State) {
    // Buang yang tak lagi terhubung.
    let before = d.mons.len();
    let fd = d.fd.clone();
    let dh = state.dh.clone();
    d.mons.retain(|m| {
        let keep = fd.get_connector(m.conn, true).map(|i| i.state() == connector::State::Connected).unwrap_or(false);
        if !keep {
            // Protokol: tutup layer surface di output yang hilang; klien (wf-panel/wf-dock) melepas panel monitor itu sendiri.
            for l in layer_map_for_output(&m.output).layers() { l.layer_surface().send_close(); }
            dh.remove_global::<State>(m.global.clone());
            eprintln!("DSWM drm: monitor {} dicabut", m.output.name());
        }
        keep
    });
    // Tambah yang baru.
    let mut used: Vec<crtc::Handle> = d.mons.iter().map(|m| m.crtc).collect();
    let have: Vec<connector::Handle> = d.mons.iter().map(|m| m.conn).collect();
    let mut added = false;
    for f in find_connected(&d.fd, &have, &mut used) {
        let Dev { renderer, drm, gbm, path, .. } = &mut *d;
        match make_mon(drm, gbm, renderer, path, &dh, &f) {
            Ok(m) => { d.mons.push(m); added = true; }
            Err(e) => eprintln!("DSWM drm: monitor baru gagal: {e}"),
        }
    }
    if added || d.mons.len() != before { relayout(d, state); }
}

/// Buka satu perangkat DRM lewat sesi (tanpa root) dan cari monitor terhubung pertama. None bila tak ada monitor.
fn try_open(session: &mut LibSeatSession, path: &Path) -> Res<Option<Pick>> {
    let owned = session.open(path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)
        .map_err(|e| format!("buka {} gagal: {e:?}", path.display()))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(owned));
    let (drm, notifier) = DrmDevice::new(fd.clone(), true).map_err(|e| format!("DrmDevice {}: {e}", path.display()))?;

    let Some(first) = find_connected(&fd, &[], &mut Vec::new()).into_iter().next() else { return Ok(None) };

    let gbm = GbmDevice::new(fd.clone()).map_err(|e| format!("GBM {}: {e}", path.display()))?;
    // SAFETY: perangkat GBM hidup selama EGLDisplay/renderer (keduanya disimpan di `Dev` bersama `drm`).
    let egl = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|e| format!("EGLDisplay {}: {e}", path.display()))?;
    let ctx = EGLContext::new(&egl).map_err(|e| format!("EGLContext {}: {e}", path.display()))?;
    let renderer = unsafe { GlesRenderer::new(ctx) }.map_err(|e| format!("GlesRenderer {}: {e}", path.display()))?;
    Ok(Some(Pick { drm, notifier, fd, gbm, renderer, path: path.to_path_buf(), first }))
}

/// Gambar semua monitor yang kotor dan tidak sedang menunggu VBlank.
fn render(state: &mut State, d: &mut Dev, last: &mut Instant) {
    let now = Instant::now();
    let dt = (now - *last).as_secs_f32().min(0.05);
    *last = now;
    state.wm.tick(dt);
    state.sync_sizes();

    let Dev { renderer, mons, arrow, .. } = d;
    for m in mons.iter_mut().filter(|m| m.dirty && !m.pending) {
        m.dirty = false;
        let mut els = cursor_elements(state, renderer, arrow); // kursor paling atas
        els.extend(scene_elements(state, renderer));
        // Adegan memakai koordinat global; geser agar monitor ini berawal di (0,0).
        let rel: Vec<_> = els.into_iter()
            .map(|e| RelocateRenderElement::from_element(e, Point::<i32, Physical>::from((-m.x, 0)), Relocate::Relative))
            .collect();
        match m.comp.render_frame(renderer, &rel, CLEAR, FrameFlags::DEFAULT) {
            Ok(r) if !r.is_empty => match m.comp.queue_frame(()) {
                Ok(()) => m.pending = true,
                Err(e) => eprintln!("DSWM drm: queue_frame gagal: {e}"),
            },
            Ok(_) => {} // tak ada yang berubah
            Err(e) => eprintln!("DSWM drm: render_frame gagal: {e}"),
        }
    }
    after_frame(state);
}

/// GPU tak bisa dibuka lewat GBM/EGL (driver tak mendukung, libnvidia-egl-gbm hilang, VM tanpa 3D, dsb.).
/// Dilempar `run_gl` SEBELUM State/soket Wayland dibuat, jadi aman untuk mengulang dengan renderer software.
#[derive(Debug)]
pub struct NoGl(pub String);
impl std::fmt::Display for NoGl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for NoGl {}

/// Pintu masuk `dswm --native-drm`. Pilihan renderer: `DSWM_RENDERER` / `seriand.renderer=` (gl | soft | auto, bawaan auto).
/// auto = coba GL (GBM + EGL); bila GPU tak bisa dibuka, turun ke renderer software (pixman + dumb buffer, `drm_soft.rs`).
pub fn run(cfg: Config) -> Res<()> {
    let cmd = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let want = parse_renderer(std::env::var("DSWM_RENDERER").ok().as_deref(), &cmd, true);
    match want {
        NativeRenderer::Gl => run_gl(cfg),
        NativeRenderer::Soft => run_soft(cfg),
        NativeRenderer::Auto => match run_gl(cfg.clone()) {
            Err(e) if e.downcast_ref::<NoGl>().is_some() => {
                eprintln!("DSWM drm: GL tidak bisa dipakai ({e}); beralih ke renderer software (CPU)");
                run_soft(cfg)
            }
            r => r,
        },
    }
}

#[cfg(feature = "soft")]
fn run_soft(cfg: Config) -> Res<()> { crate::drm_soft::run(cfg) }
#[cfg(not(feature = "soft"))]
fn run_soft(_: Config) -> Res<()> {
    Err("renderer software tidak ikut dibangun (fitur `soft`, butuh libpixman-1-dev); jalankan ulang build dengan pixman terpasang".into())
}

fn run_gl(cfg: Config) -> Res<()> {
    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let dh = display.handle();

    // 1. Sesi (logind lewat DSDM/PAM, atau seatd). Gagal di sini = bukan sesi lokal yang sah.
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| format!("libseat gagal ({e:?}); butuh sesi logind aktif atau seatd"))?;
    let seat_name = session.seat();

    // 2. GPU + monitor pertama.
    let candidates = candidate_devices(&seat_name);
    if candidates.is_empty() { return Err("tidak ada perangkat DRM untuk seat ini".into()); }
    let mut pick: Option<Pick> = None;
    let mut errors = Vec::new();
    for path in &candidates {
        match try_open(&mut session, path) {
            Ok(Some(p)) => { pick = Some(p); break; }
            Ok(None) => eprintln!("DSWM drm: {} tidak punya monitor terhubung", path.display()),
            Err(e) => { eprintln!("DSWM drm: {e}"); errors.push(e.to_string()); }
        }
    }
    let Pick { mut drm, notifier: drm_notifier, fd, gbm, renderer, path, first } =
        pick.ok_or_else(|| NoGl(format!("tidak ada GPU dengan monitor yang bisa dipakai ({})", errors.join("; "))))?;
    eprintln!("DSWM drm: GPU {}", path.display());

    // 3. Monitor utama dulu (State butuh satu output), sisanya lewat sync_monitors.
    let mon0 = make_mon(&mut drm, &gbm, &renderer, &path, &dh, &first)?;
    let size = mon0.size;
    let mut state = new_state(&mut event_loop, display, mon0.output.clone(), size, cfg)?;
    std::env::set_var("XDG_SESSION_TYPE", "wayland");
    std::env::set_var("XDG_CURRENT_DESKTOP", "DSWM");
    let dev = Rc::new(RefCell::new(Dev { renderer, drm, gbm, fd, path, arrow: arrow_buffer(), mons: vec![mon0], active: true }));
    {
        let mut d = dev.borrow_mut();
        relayout(&mut d, &mut state);
        sync_monitors(&mut d, &mut state); // monitor tambahan yang sudah tersambung
    }

    // 4. libinput.
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput.udev_assign_seat(&seat_name).map_err(|_| "libinput: udev_assign_seat gagal")?;
    let input_backend = LibinputInputBackend::new(libinput.clone());
    event_loop.handle().insert_source(input_backend, |event, _, state| {
        if let SmInput::DeviceAdded { device } = &event {
            let mut d = device.clone();
            if d.config_tap_finger_count() > 0 { let _ = d.config_tap_set_enabled(true); } // touchpad: ketuk = klik
        }
        let s = state.screen;
        state.on_input(event, s);
    })?;

    // 5. VBlank per monitor (dikenali dari CRTC): frame selesai -> boleh gambar lagi.
    let d2 = dev.clone();
    event_loop.handle().insert_source(drm_notifier, move |event, _, state| match event {
        DrmEvent::VBlank(crtc) => {
            let mut d = d2.borrow_mut();
            let animating = state.wm.is_animating();
            if let Some(m) = d.mons.iter_mut().find(|m| m.crtc == crtc) {
                if let Err(e) = m.comp.frame_submitted() { eprintln!("DSWM drm: frame_submitted: {e}"); }
                m.pending = false;
                if animating { m.dirty = true; }
            }
        }
        DrmEvent::Error(e) => eprintln!("DSWM drm: kesalahan perangkat: {e}"),
    })?;

    // 6. Sesi: pindah VT (Ctrl+Alt+F<n>) menjeda DRM + libinput, kembali memulihkannya.
    let (d3, mut li) = (dev.clone(), libinput.clone());
    event_loop.handle().insert_source(notifier, move |event, _, state| {
        let mut d = d3.borrow_mut();
        match event {
            SessionEvent::PauseSession => { li.suspend(); d.drm.pause(); d.active = false; }
            SessionEvent::ActivateSession => {
                if li.resume().is_err() { eprintln!("DSWM drm: libinput gagal dilanjutkan"); }
                if let Err(e) = d.drm.activate(true) { eprintln!("DSWM drm: aktivasi DRM gagal: {e}"); }
                for m in d.mons.iter_mut() { let _ = m.comp.reset_state(); m.pending = false; m.dirty = true; }
                d.active = true;
                state.redraw = true;
                sync_monitors(&mut d, state); // monitor bisa berganti selama di VT lain
            }
        }
    })?;

    // 7. Hotplug monitor (udev).
    let udev = UdevBackend::new(&seat_name).map_err(|e| format!("udev: {e}"))?;
    let d4 = dev.clone();
    event_loop.handle().insert_source(udev, move |event, _, state| {
        if !matches!(event, UdevEvent::Changed { .. }) { return; }
        let mut d = d4.borrow_mut();
        if d.active { sync_monitors(&mut d, state); }
    })?;

    // 8. Klien shell (panel/latar/dock wf-shell) memakai layer-shell. Ganti lewat DSWM_AUTOSTART="a,b,c" (kosong = tak ada).
    let auto = std::env::var("DSWM_AUTOSTART").unwrap_or_else(|_| seriand_core::runtime::shell_autostart(seriand_core::runtime::has_dsde_panel()).into());
    for prog in auto.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match std::process::Command::new(prog).env("WAYLAND_DISPLAY", &state.socket).spawn() {
            Ok(_) => {}
            Err(e) => eprintln!("DSWM drm: autostart '{prog}' dilewati ({e})"),
        }
    }
    eprintln!("DSWM drm: siap, {} monitor. WAYLAND_DISPLAY={}  (Ctrl+Alt+F1..F12 = pindah VT, Super+Enter = ds-termul)",
        dev.borrow().mons.len(), state.socket.to_string_lossy());

    // 9. Loop utama. Tidur sampai ada event; saat animasi, bangun tiap ~8 ms agar frame berikutnya tidak terlambat.
    let mut last = Instant::now();
    let mut vt_session = session.clone();
    while !state.loop_signal_stopped() {
        let timeout = if state.wm.is_animating() { Some(Duration::from_millis(8)) } else { None };
        event_loop.dispatch(timeout, &mut state)?;
        if let Some(vt) = state.vt_request.take() {
            if let Err(e) = vt_session.change_vt(vt) { eprintln!("DSWM drm: pindah ke VT{vt} gagal: {e:?}"); }
        }
        let mut d = dev.borrow_mut();
        if d.active {
            if state.redraw || state.wm.is_animating() {
                state.redraw = false;
                for m in d.mons.iter_mut() { m.dirty = true; }
            }
            // Bila semua monitor sedang menunggu VBlank, `dirty` tetap menyala dan VBlank membangunkan loop.
            if d.mons.iter().any(|m| m.dirty && !m.pending) { render(&mut state, &mut d, &mut last); }
        }
    }
    Ok(())
}
