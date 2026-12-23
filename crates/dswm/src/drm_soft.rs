//! Renderer software untuk kompositor native DSWM (Part 2): menggambar di CPU lewat pixman, tampil lewat dumb buffer DRM/KMS.
//!
//! Untuk apa: VM tanpa akselerasi 3D (bochs, vboxvideo, QXL, simpledrm), GPU yang EGL/GBM-nya bermasalah, driver tanpa Mesa,
//! dan Nvidia yang GBM/EGL-nya tidak bisa dipakai (mis. `libnvidia-egl-gbm` hilang). Tidak butuh EGL, GBM, maupun OpenGL sama sekali:
//! hanya KMS (`/dev/dri/card*`) + memori biasa, sehingga satu jalur kode yang sama berjalan di semua GPU yang bisa mengeluarkan gambar.
//!
//! STATUS: DRAF. Belum pernah dikompilasi (sandbox pembuat tanpa Rust/crates.io) dan belum pernah dijalankan di layar nyata.
//! Ditulis mengikuti `drm_backend.rs` (jalur GL) dengan tiga perbedaan:
//!   1. renderer = `PixmanRenderer` (bukan `GlesRenderer`); tanpa EGL/GBM,
//!   2. alokator = `DumbAllocator`, ekspor framebuffer = `DrmDeviceFd` (buffer dumb, linear, XRGB/ARGB8888),
//!   3. wobbly dimatikan kecuali `DSWM_SOFT_FX=1` (menskalakan jendela tiap frame di CPU mahal); animasi lain tetap jalan.
//! Adegan (`native::scene_elements`) dan kursor (`native::cursor_elements`) dipakai bersama dengan jalur GL karena sudah generik.
//!
//! Kapan dipilih (lihat `drm_backend::run` dan `seriand_core::gpu::parse_renderer`):
//!   - otomatis bila GL gagal dibuka (mode `auto`), atau langsung bila rencana GPU bilang GL tak layak (`seriand.safe`, VM, dsb.),
//!   - paksa: `DSWM_RENDERER=soft` atau `seriand.renderer=soft` di baris boot; paksa GL saja: `=gl`.
//!
//! Pengaman: bila render/queue_frame gagal `RENDER_FAIL_LIMIT` kali beruntun (mis. driver menolak dumb buffer -> layar hitam),
//! `run` mengembalikan galat sehingga DSWM keluar cepat dan tangga fallback turun ke Wayfire (pixman) lalu sesi X11.
//!
//! Biaya: dua dumb buffer per monitor (1920x1080 ~ 16 MB), tanpa tekstur GPU. Menggambar hanya saat ada perubahan/animasi,
//! dan hanya area yang rusak (damage) yang dikomposit ulang oleh `DrmCompositor`. Kursor memakai plane kursor bila driver punya.
use crate::drm_backend::{candidate_devices, find_connected, Found, Res, CLEAR};
use crate::native::*;
use seriand_core::{
    gpu::{soft_config, FailCounter},
    Config,
};
use smithay::desktop::layer_map_for_output;
use smithay::{
    backend::{
        allocator::{
            dumb::DumbAllocator,
            gbm::GbmDevice,
            Format, Fourcc, Modifier,
        },
        drm::{
            compositor::{DrmCompositor, FrameFlags},
            DrmDevice, DrmDeviceFd, DrmEvent,
        },
        input::InputEvent as SmInput,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{
            element::{
                memory::MemoryRenderBuffer,
                utils::{Relocate, RelocateRenderElement},
            },
            pixman::PixmanRenderer,
        },
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{UdevBackend, UdevEvent},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::EventLoop,
        drm::control::{connector, crtc, Device as ControlDevice},
        input::Libinput,
        rustix::fs::OFlags,
        wayland_server::{backend::GlobalId, Display, DisplayHandle},
    },
    utils::{DeviceFd, Physical, Point, Transform},
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

/// Compositor DRM berbasis dumb buffer. Parameter ketiga `()` = data pengguna per frame (sama dengan jalur GL).
type SoftComp = DrmCompositor<DumbAllocator, DrmDeviceFd, (), DrmDeviceFd>;

/// Format yang bisa ditampilkan dumb buffer (32 bpp, linear): XRGB dulu (tanpa alpha = lebih murah), lalu ARGB.
const SOFT_FORMATS: [Fourcc; 2] = [Fourcc::Xrgb8888, Fourcc::Argb8888];

/// Format renderer untuk pixman: semua format di atas dengan modifier Linear (dumb buffer tidak mengenal modifier lain).
fn soft_renderer_formats() -> Vec<Format> {
    SOFT_FORMATS.iter().map(|&code| Format { code, modifier: Modifier::Linear }).collect()
}

/// Satu monitor: output Wayland + compositor DRM-nya.
struct Mon {
    output: Output,
    global: GlobalId,
    comp: SoftComp,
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

/// GPU terpilih + semua monitornya (dibagi lewat `Rc<RefCell<..>>` antar callback calloop; satu thread).
struct Dev {
    renderer: PixmanRenderer,
    drm: DrmDevice,
    fd: DrmDeviceFd,
    path: PathBuf,
    arrow: MemoryRenderBuffer,
    mons: Vec<Mon>,
    /// Sesi aktif (false saat pindah VT).
    active: bool,
    /// Kegagalan render beruntun; terlalu banyak = menyerah agar fallback turun.
    fails: FailCounter,
}

struct Pick {
    drm: DrmDevice,
    notifier: smithay::backend::drm::DrmDeviceNotifier,
    fd: DrmDeviceFd,
    renderer: PixmanRenderer,
    path: PathBuf,
    first: Found,
}

/// Bangun DrmCompositor dumb-buffer untuk satu konektor/CRTC (dipakai saat start dan saat hotplug).
fn make_comp(drm: &mut DrmDevice, fd: &DrmDeviceFd, output: &Output, conn: connector::Handle, crtc: crtc::Handle,
             mode: smithay::reexports::drm::control::Mode) -> Res<SoftComp> {
    let surface = drm.create_surface(crtc, mode, &[conn]).map_err(|e| format!("create_surface: {e}"))?;
    let planes = surface.planes().clone();
    let allocator = DumbAllocator::new(fd.clone());
    let exporter = fd.clone(); // smithay 0.7: DrmDeviceFd sendiri yang mengekspor framebuffer dumb buffer
    Ok(DrmCompositor::new(
        output,
        surface,
        Some(planes),
        allocator,
        exporter,
        SOFT_FORMATS,
        soft_renderer_formats(),
        drm.cursor_size(),
        None::<GbmDevice<DrmDeviceFd>>, // tanpa GBM: tidak ada yang perlu dialokasikan lewat GPU
    ).map_err(|e| format!("DrmCompositor (dumb): {e}"))?)
}

/// Buat output Wayland + compositor untuk satu monitor (posisi diatur `relayout`).
fn make_mon(drm: &mut DrmDevice, fd: &DrmDeviceFd, dh: &DisplayHandle, f: &Found) -> Res<Mon> {
    let (info, crtc, mode) = f;
    let (w, h) = mode.size();
    let m = Mode { size: (w as i32, h as i32).into(), refresh: mode.vrefresh() as i32 * 1000 };
    let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
    let (pw, ph) = info.size().unwrap_or((0, 0));
    let output = Output::new(name.clone(), PhysicalProperties { size: (pw as i32, ph as i32).into(), subpixel: Subpixel::Unknown, make: "Seriand".into(), model: name.clone() });
    let global = output.create_global::<State>(dh);
    output.change_current_state(Some(m), Some(Transform::Normal), None, Some((0, 0).into()));
    output.set_preferred(m);
    let comp = make_comp(drm, fd, &output, info.handle(), *crtc, *mode)?;
    eprintln!("DSWM soft: monitor {name} {w}x{h} @ {}Hz (CPU/dumb buffer)", mode.vrefresh());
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
    state.update_work_area();
    state.screen = (x.max(1), h.max(1));
    state.pointer.x = state.pointer.x.clamp(0.0, (state.screen.0 - 1) as f64);
    state.pointer.y = state.pointer.y.clamp(0.0, (state.screen.1 - 1) as f64);
    state.redraw = true;
}

/// Samakan daftar monitor dengan keadaan DRM: buang yang dicabut, tambah yang baru, lalu susun ulang.
fn sync_monitors(d: &mut Dev, state: &mut State) {
    let before = d.mons.len();
    let fd = d.fd.clone();
    let dh = state.dh.clone();
    d.mons.retain(|m| {
        let keep = fd.get_connector(m.conn, true).map(|i| i.state() == connector::State::Connected).unwrap_or(false);
        if !keep {
            for l in layer_map_for_output(&m.output).layers() { l.layer_surface().send_close(); }
            dh.remove_global::<State>(m.global.clone());
            eprintln!("DSWM soft: monitor {} dicabut", m.output.name());
        }
        keep
    });
    let mut used: Vec<crtc::Handle> = d.mons.iter().map(|m| m.crtc).collect();
    let have: Vec<connector::Handle> = d.mons.iter().map(|m| m.conn).collect();
    let mut added = false;
    for f in find_connected(&d.fd, &have, &mut used) {
        let Dev { drm, fd, .. } = &mut *d;
        match make_mon(drm, fd, &dh, &f) {
            Ok(m) => { d.mons.push(m); added = true; }
            Err(e) => eprintln!("DSWM soft: monitor baru gagal: {e}"),
        }
    }
    if added || d.mons.len() != before { relayout(d, state); }
}

/// Buka satu perangkat DRM lewat sesi (tanpa root) dan cari monitor terhubung pertama. None bila tak ada monitor.
/// Berbeda dengan jalur GL: tidak ada GBM/EGL; yang dibuat hanya `PixmanRenderer` (murni memori).
fn try_open(session: &mut LibSeatSession, path: &Path) -> Res<Option<Pick>> {
    let owned = session.open(path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)
        .map_err(|e| format!("buka {} gagal: {e:?}", path.display()))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(owned));
    let (drm, notifier) = DrmDevice::new(fd.clone(), true).map_err(|e| format!("DrmDevice {}: {e}", path.display()))?;
    let Some(first) = find_connected(&fd, &[], &mut Vec::new()).into_iter().next() else { return Ok(None) };
    let renderer = PixmanRenderer::new().map_err(|e| format!("PixmanRenderer: {e:?}"))?;
    Ok(Some(Pick { drm, notifier, fd, renderer, path: path.to_path_buf(), first }))
}

/// Gambar semua monitor yang kotor dan tidak sedang menunggu VBlank. true = terlalu banyak kegagalan beruntun (menyerah).
fn render(state: &mut State, d: &mut Dev, last: &mut Instant) -> bool {
    let now = Instant::now();
    let dt = (now - *last).as_secs_f32().min(0.05);
    *last = now;
    state.wm.tick(dt);
    state.sync_sizes();

    let mut give_up = false;
    let Dev { renderer, mons, arrow, fails, .. } = d;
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
                Ok(()) => { m.pending = true; fails.ok(); }
                Err(e) => { eprintln!("DSWM soft: queue_frame gagal: {e}"); give_up |= fails.fail(); m.dirty = true; }
            },
            Ok(_) => fails.ok(), // tak ada yang berubah
            Err(e) => { eprintln!("DSWM soft: render_frame gagal: {e}"); give_up |= fails.fail(); m.dirty = true; }
        }
    }
    after_frame(state);
    give_up
}

pub fn run(cfg: Config) -> Res<()> {
    // Wobbly mahal di CPU: matikan kecuali diminta (DSWM_SOFT_FX=1).
    let keep_fx = std::env::var("DSWM_SOFT_FX").map(|v| v == "1").unwrap_or(false);
    let cfg = soft_config(&cfg, keep_fx);

    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let dh = display.handle();

    // 1. Sesi (logind lewat DSDM/PAM, atau seatd).
    let (mut session, notifier) = LibSeatSession::new().map_err(|e| format!("libseat gagal ({e:?}); butuh sesi logind aktif atau seatd"))?;
    let seat_name = session.seat();

    // 2. GPU + monitor pertama (perangkat apa pun yang bisa mengeluarkan gambar: KMS saja cukup).
    let candidates = candidate_devices(&seat_name);
    if candidates.is_empty() { return Err("tidak ada perangkat DRM untuk seat ini".into()); }
    let mut pick: Option<Pick> = None;
    let mut errors = Vec::new();
    for path in &candidates {
        match try_open(&mut session, path) {
            Ok(Some(p)) => { pick = Some(p); break; }
            Ok(None) => eprintln!("DSWM soft: {} tidak punya monitor terhubung", path.display()),
            Err(e) => { eprintln!("DSWM soft: {e}"); errors.push(e.to_string()); }
        }
    }
    let Pick { mut drm, notifier: drm_notifier, fd, renderer, path, first } =
        pick.ok_or_else(|| format!("tidak ada perangkat KMS dengan monitor yang bisa dipakai ({})", errors.join("; ")))?;
    eprintln!("DSWM soft: perangkat {} (renderer CPU: pixman + dumb buffer)", path.display());

    // 3. Monitor utama dulu (State butuh satu output), sisanya lewat sync_monitors.
    let mon0 = make_mon(&mut drm, &fd, &dh, &first)?;
    let size = mon0.size;
    let mut state = new_state(&mut event_loop, display, mon0.output.clone(), size, cfg)?;
    std::env::set_var("XDG_SESSION_TYPE", "wayland");
    std::env::set_var("XDG_CURRENT_DESKTOP", "DSWM");
    let dev = Rc::new(RefCell::new(Dev {
        renderer, drm, fd, path, arrow: arrow_buffer(), mons: vec![mon0], active: true, fails: FailCounter::default(),
    }));
    {
        let mut d = dev.borrow_mut();
        relayout(&mut d, &mut state);
        sync_monitors(&mut d, &mut state);
    }

    // 4. libinput (sama dengan jalur GL).
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput.udev_assign_seat(&seat_name).map_err(|_| "libinput: udev_assign_seat gagal")?;
    let input_backend = LibinputInputBackend::new(libinput.clone());
    event_loop.handle().insert_source(input_backend, |event, _, state| {
        if let SmInput::DeviceAdded { device } = &event {
            let mut d = device.clone();
            if d.config_tap_finger_count() > 0 { let _ = d.config_tap_set_enabled(true); }
        }
        let s = state.screen;
        state.on_input(event, s);
    })?;

    // 5. VBlank per monitor: frame selesai -> boleh gambar lagi.
    let d2 = dev.clone();
    event_loop.handle().insert_source(drm_notifier, move |event, _, state| match event {
        DrmEvent::VBlank(crtc) => {
            let mut d = d2.borrow_mut();
            let animating = state.wm.is_animating();
            if let Some(m) = d.mons.iter_mut().find(|m| m.crtc == crtc) {
                if let Err(e) = m.comp.frame_submitted() { eprintln!("DSWM soft: frame_submitted: {e}"); }
                m.pending = false;
                if animating { m.dirty = true; }
            }
        }
        DrmEvent::Error(e) => eprintln!("DSWM soft: kesalahan perangkat: {e}"),
    })?;

    // 6. Sesi: pindah VT menjeda DRM + libinput, kembali memulihkannya.
    let (d3, mut li) = (dev.clone(), libinput.clone());
    event_loop.handle().insert_source(notifier, move |event, _, state| {
        let mut d = d3.borrow_mut();
        match event {
            SessionEvent::PauseSession => { li.suspend(); d.drm.pause(); d.active = false; }
            SessionEvent::ActivateSession => {
                if li.resume().is_err() { eprintln!("DSWM soft: libinput gagal dilanjutkan"); }
                if let Err(e) = d.drm.activate(true) { eprintln!("DSWM soft: aktivasi DRM gagal: {e}"); }
                for m in d.mons.iter_mut() { let _ = m.comp.reset_state(); m.pending = false; m.dirty = true; }
                d.active = true;
                state.redraw = true;
                sync_monitors(&mut d, state);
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

    // 8. Klien shell (panel/latar/dock). Tanpa GL: paksa renderer cairo/llvmpipe agar GTK tidak mencoba EGL yang tak ada.
    let auto = std::env::var("DSWM_AUTOSTART").unwrap_or_else(|_| seriand_core::runtime::shell_autostart(seriand_core::runtime::has_dsde_panel()).into());
    for prog in auto.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let r = std::process::Command::new(prog)
            .env("WAYLAND_DISPLAY", &state.socket)
            .env("GSK_RENDERER", "cairo")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .spawn();
        if let Err(e) = r { eprintln!("DSWM soft: autostart '{prog}' dilewati ({e})"); }
    }
    eprintln!("DSWM soft: siap, {} monitor. WAYLAND_DISPLAY={}  (Ctrl+Alt+F1..F12 = pindah VT, Super+Enter = ds-termul)",
        dev.borrow().mons.len(), state.socket.to_string_lossy());

    // 9. Loop utama (sama dengan jalur GL), ditambah pengaman kegagalan render beruntun.
    let mut last = Instant::now();
    let mut vt_session = session.clone();
    while !state.loop_signal_stopped() {
        let timeout = if state.wm.is_animating() { Some(Duration::from_millis(8)) } else { None };
        event_loop.dispatch(timeout, &mut state)?;
        if let Some(vt) = state.vt_request.take() {
            if let Err(e) = vt_session.change_vt(vt) { eprintln!("DSWM soft: pindah ke VT{vt} gagal: {e:?}"); }
        }
        let mut d = dev.borrow_mut();
        if d.active {
            if state.redraw || state.wm.is_animating() {
                state.redraw = false;
                for m in d.mons.iter_mut() { m.dirty = true; }
            }
            if d.mons.iter().any(|m| m.dirty && !m.pending) && render(&mut state, &mut d, &mut last) {
                return Err("renderer software gagal terus-menerus (driver menolak dumb buffer?); keluar agar fallback turun".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_are_linear_32bit() {
        let f = soft_renderer_formats();
        assert_eq!(f.len(), SOFT_FORMATS.len());
        assert!(f.iter().all(|x| x.modifier == Modifier::Linear));
        assert!(f.iter().any(|x| x.code == Fourcc::Xrgb8888));
    }
}
