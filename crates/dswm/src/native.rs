//! Kompositor native DSWM (smithay 0.7). TAHAP 1: protokol Wayland + klien sungguhan di backend winit (bersarang).
//!
//! STATUS: DRAF, belum pernah dikompilasi (sandbox pembuat tidak punya akses crates.io). Perkirakan beberapa error
//! API kecil saat pertama build; perbaiki dengan log CI. Yang SUDAH dirancang di sini:
//!   - xdg-shell (toplevel + popup), shm, seat (keyboard/pointer), data device (clipboard), output + xdg-output
//!   - penempatan, drag, resize, snap, maximize, workspace, fokus, animasi buka/tutup: semuanya dari `WindowManager` (wm.rs)
//!   - wobbly: 4 sudut pegas -> jendela diregangkan/diskalakan ke kotak pembatas keempat sudut (pendekatan; mesh
//!     bilinear sejati menunggu TAHAP 2 karena butuh shader/GL kustom)
//! TAHAP 1.5 (DRAF, belum dikompilasi): wlr-layer-shell (panel/dock/wallpaper, zona eksklusif -> work_area WM).
//! TAHAP 2 (DRAF): backend DRM/libinput lihat drm_backend.rs; XWayland (aplikasi X11) di bagian bawah file ini.
//! BELUM ada:
//!   dekorasi sisi-server, blur. Karena itu sesi nyata masih memakai Wayfire (lihat main.rs).
//!
//! Jalankan (di dalam desktop Wayland/X11 yang sudah ada):  dswm --native-nested
//!   Super+Enter = ds-termul | Super+I = Pengaturan | Super+Q / Alt+F4 = tutup | Alt/Super+drag = pindah | Alt+Tab = ganti
use crate::input::*;
use crate::wm::*;
use seriand_core::Config;
use smithay::wayland::seat::WaylandFocus;
use smithay::{
    backend::{
        allocator::Fourcc,
        input::{AbsolutePositionEvent, Axis, AxisSource, ButtonState, InputBackend, InputEvent as SmInput, KeyState,
                KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent, TouchEvent, TouchSlot},
        renderer::{
            damage::OutputDamageTracker,
            element::{
                render_elements,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement},
                utils::{Relocate, RelocateRenderElement, RescaleRenderElement},
                AsRenderElements, Kind,
            },
            gles::GlesRenderer,
            ImportAll, ImportMem, Renderer, Texture,
        },
        winit::{self, WinitEvent},
    },
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm, delegate_xdg_shell,
    delegate_layer_shell, delegate_primary_selection, delegate_xwayland_shell,
    delegate_input_method_manager, delegate_text_input_manager,
    desktop::{layer_map_for_output, LayerSurface as DLayer, PopupKind, PopupManager, Window, WindowSurfaceType},
    input::{
        keyboard::FilterResult,
        pointer::{AxisFrame, ButtonEvent, CursorImageAttributes, CursorImageStatus, MotionEvent},
        touch::{DownEvent, MotionEvent as TouchMotion, UpEvent},
        Seat, SeatHandler, SeatState,
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{
        calloop::{generic::Generic, EventLoop, Interest, LoopHandle, LoopSignal, Mode as CMode, PostAction},
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{wl_buffer, wl_output::WlOutput, wl_seat, wl_surface::WlSurface},
            Client, Display, DisplayHandle, Resource,
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Scale, Serial, Transform, SERIAL_COUNTER},
    xwayland::{
        xwm::{Reorder, ResizeEdge as XResizeEdge, XwmId},
        X11Surface, X11Wm, XWayland, XWaylandClientData, XWaylandEvent, XwmHandler,
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{with_states, CompositorClientState, CompositorHandler, CompositorState},
        input_method::{InputMethodHandler, InputMethodManagerState, PopupSurface as ImPopupSurface},
        text_input::TextInputManagerState,
        output::{OutputHandler, OutputManagerState},
        selection::{
            data_device::{
                clear_data_device_selection, current_data_device_selection_userdata, request_data_device_client_selection,
                set_data_device_focus, set_data_device_selection, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState,
                ServerDndGrabHandler,
            },
            primary_selection::{
                clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection,
                set_primary_focus, set_primary_selection, PrimarySelectionHandler, PrimarySelectionState,
            },
            SelectionHandler, SelectionSource, SelectionTarget,
        },
        shell::wlr_layer::{Layer, LayerSurface, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState},
        shell::xdg::{PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState},
        shm::{ShmHandler, ShmState},
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
        socket::ListeningSocketSource,
    },
};
use std::{ffi::OsString, os::fd::OwnedFd, sync::Arc, time::{Duration, Instant}};

render_elements! {
    pub Elem<R> where R: ImportAll + ImportMem;
    Surface = RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<R>>>,
    Plain = WaylandSurfaceRenderElement<R>,
    Cursor = MemoryRenderBufferRenderElement<R>,
}

#[derive(Default)]
pub struct ClientState { pub compositor_state: CompositorClientState }
impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

pub struct State {
    pub start: Instant,
    pub dh: DisplayHandle,
    pub loop_signal: LoopSignal,
    /// Dibutuhkan XWM untuk menyalurkan data clipboard X11 <-> Wayland (pipa dibaca/ditulis lewat event loop).
    pub loop_handle: LoopHandle<'static, State>,
    pub socket: OsString,
    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    /// Daftar jendela untuk panel (wlr-foreign-toplevel).
    pub foreign: crate::foreign::Foreign,
    pub layer_shell_state: WlrLayerShellState,
    /// Monitor utama (area kerja WM, snap).
    pub output: Output,
    /// Semua monitor (urutan = tata letak kiri ke kanan); diisi backend. Layer-shell dipetakan per monitor.
    pub outputs: Vec<Output>,
    pub shm_state: ShmState,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<State>,
    pub data_device_state: DataDeviceState,
    /// Seleksi primer (tempel dengan klik tengah); dijembatani ke X11 PRIMARY.
    pub primary_selection_state: PrimarySelectionState,
    /// text-input-v3 (klien) + input-method-v2 (fcitx5): pemilih emoji/IME di aplikasi Wayland. Fokusnya mengikuti fokus keyboard (smithay).
    pub text_input_state: TextInputManagerState,
    pub input_method_state: InputMethodManagerState,
    pub popups: PopupManager,
    pub seat: Seat<State>,
    pub wm: WindowManager,
    pub input: InputState,
    /// Jari mana menggerakkan jendela dan mana milik klien.
    pub touches: TouchRouter<TouchSlot>,
    pub windows: Vec<(WindowId, Window)>,
    pub sent_size: Vec<(WindowId, (i32, i32))>,
    pub pointer: Point<f64, Logical>,
    pub mods: Mods,
    pub opened: u32,
    /// Status kursor yang diminta klien (permukaan kursor, tersembunyi, atau bawaan).
    pub cursor: CursorImageStatus,
    /// Ada perubahan yang perlu digambar ulang (backend DRM hanya menggambar bila true atau ada animasi).
    pub redraw: bool,
    /// Diisi backend DRM: pindah VT (Ctrl+Alt+F1..F12). Winit mengabaikannya.
    pub vt_request: Option<i32>,
    /// Ukuran layar logis (dipakai membatasi kursor relatif).
    pub screen: (i32, i32),
    /// Permintaan berhenti (mis. dari sinyal); dibaca loop utama backend DRM.
    pub quit: bool,
    /// XWayland (aplikasi X11 di sesi Wayland). None sampai XWayland siap atau bila dimatikan (DSWM_XWAYLAND=0).
    pub xwm: Option<X11Wm>,
    pub xwayland_shell_state: XWaylandShellState,
    /// Jendela override-redirect (menu, tooltip): digambar di atas, di posisi yang diminta klien, tanpa dikelola WM.
    pub x11_or: Vec<Window>,
    /// Konfigurasi X11 terakhir yang dikirim (id, x, y, w, h) agar tak berulang.
    pub sent_x11: Vec<(WindowId, (i32, i32, i32, i32))>,
}

pub fn bbox(q: &[[f32; 2]; 4]) -> (f32, f32, f32, f32) {
    let xs = q.iter().map(|c| c[0]);
    let ys = q.iter().map(|c| c[1]);
    (xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max))
}

impl State {
    pub fn loop_signal_stopped(&self) -> bool { self.quit }

    pub fn win_id(&self, s: &WlSurface) -> Option<WindowId> {
        self.windows.iter().find(|(_, w)| w.wl_surface().map(|x| &*x == s).unwrap_or(false)).map(|(i, _)| *i)
    }
    pub fn win(&self, id: WindowId) -> Option<&Window> { self.windows.iter().find(|(i, _)| *i == id).map(|(_, w)| w) }

    /// Fokus keyboard + status Activated sesuai fokus WindowManager.
    pub fn sync_focus(&mut self) {
        let focused = self.wm.focused();
        for (id, w) in &self.windows {
            if let Some(t) = w.toplevel() {
                let on = Some(*id) == focused;
                t.with_pending_state(|s| { if on { s.states.set(xdg_toplevel::State::Activated); } else { s.states.unset(xdg_toplevel::State::Activated); } });
                if t.is_initial_configure_sent() { t.send_pending_configure(); }
            } else if let Some(x) = w.x11_surface() {
                let on = Some(*id) == focused;
                let _ = x.set_activated(on);
                if on { if let Some(xwm) = self.xwm.as_mut() { let _ = xwm.raise_window(x); } }
            }
        }
        let surf = focused.and_then(|id| self.win(id)).and_then(|w| w.wl_surface()).map(|c| c.into_owned());
        if let Some(kb) = self.seat.get_keyboard() { kb.set_focus(self, surf, SERIAL_COUNTER.next_serial()); }
    }

    /// Kirim configure bila ukuran di WindowManager berubah (resize/maximize/snap).
    /// Kirim posisi + ukuran ke jendela X11 bila berubah (X11 butuh koordinat global).
    pub fn sync_x11(&mut self) {
        for (id, w) in &self.windows {
            let (Some(x), Some(r)) = (w.x11_surface(), self.wm.rect_of(*id)) else { continue };
            let g = (r.x.round() as i32, r.y.round() as i32, r.w.round() as i32, r.h.round() as i32);
            if self.sent_x11.iter().find(|(i, _)| i == id).map(|(_, v)| *v) == Some(g) { continue; }
            let _ = x.configure(Rectangle::new((g.0, g.1).into(), (g.2, g.3).into()));
            self.sent_x11.retain(|(i, _)| i != id);
            self.sent_x11.push((*id, g));
        }
    }

    pub fn sync_sizes(&mut self) {
        self.sync_x11();
        for (id, w) in &self.windows {
            let Some(r) = self.wm.rect_of(*id) else { continue };
            let sz = (r.w.round() as i32, r.h.round() as i32);
            if self.sent_size.iter().find(|(i, _)| i == id).map(|(_, s)| *s) == Some(sz) { continue; }
            if let Some(t) = w.toplevel() {
                t.with_pending_state(|s| s.size = Some(sz.into()));
                if t.is_initial_configure_sent() { t.send_pending_configure(); }
            }
            self.sent_size.retain(|(i, _)| i != id);
            self.sent_size.push((*id, sz));
        }
    }

    /// Jendela override-redirect X11 (menu, tooltip, dropdown) di bawah kursor: permukaan + titik asalnya di ruang global.
    /// Jendela ini tidak dikelola WM, jadi tidak ada di `wm.window_at`; tanpa ini klik pada menu X11 jatuh ke jendela di bawahnya.
    fn or_target(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        let geos: Vec<(i32, i32, i32, i32)> = self.x11_or.iter()
            .map(|w| w.x11_surface().map(|x| { let g = x.geometry(); (g.loc.x, g.loc.y, g.size.w, g.size.h) }).unwrap_or((0, 0, 0, 0)))
            .collect();
        let i = topmost_hit(&geos, self.pointer.x, self.pointer.y)?;
        let w = &self.x11_or[i];
        let g = w.x11_surface()?.geometry();
        Some((w.wl_surface()?.into_owned(), Point::from((g.loc.x as f64, g.loc.y as f64))))
    }

    /// Permukaan layer-shell (panel, dock, menu) di bawah kursor pada lapisan yang diberikan.
    /// Menghormati input region: bagian transparan panel tidak menelan klik.
    fn layer_target(&self, levels: &[Layer]) -> Option<(WlSurface, Point<f64, Logical>)> {
        for o in &self.outputs {
            let Some(m) = monitor_of_output(o) else { continue };
            let origin = Point::<f64, Logical>::from((m.full.x as f64, m.full.y as f64));
            let local = self.pointer - origin;
            if local.x < 0.0 || local.y < 0.0 || local.x >= m.full.w as f64 || local.y >= m.full.h as f64 { continue; }
            let map = layer_map_for_output(o);
            for level in levels {
                for l in map.layers_on(*level).rev() {
                    let Some(geo) = map.layer_geometry(l) else { continue };
                    let loc = geo.loc.to_f64();
                    if let Some((s, p)) = l.surface_under(local - loc, WindowSurfaceType::ALL) {
                        return Some((s, origin + loc + p.to_f64()));
                    }
                }
            }
        }
        None
    }

    /// Menu X11 atau lapisan atas: menerima klik langsung, tanpa lewat fokus/drag WM.
    fn above_target(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.layer_target(&[Layer::Overlay]).or_else(|| self.or_target()).or_else(|| self.layer_target(&[Layer::Top]))
    }

    fn pointer_target(&self) -> Option<(WlSurface, Point<f64, Logical>)> {
        if let Some(t) = self.above_target() { return Some(t); }
        if self.wm.window_at(self.pointer.x as f32, self.pointer.y as f32).is_none() {
            return self.layer_target(&[Layer::Bottom, Layer::Background]);
        }
        let id = self.wm.window_at(self.pointer.x as f32, self.pointer.y as f32)?;
        let w = self.win(id)?;
        let v = self.wm.visuals().into_iter().find(|v| v.id == id)?;
        let (x0, y0, _, _) = bbox(&v.quad);
        let origin = Point::<f64, Logical>::from((x0 as f64, y0 as f64)) - w.geometry().loc.to_f64();
        Some((w.wl_surface()?.into_owned(), origin))
    }

    fn spawn(&self, prog: &str) {
        let _ = std::process::Command::new(prog).env("WAYLAND_DISPLAY", &self.socket).spawn();
    }

    /// Pindahkan kursor ke `p` (koordinat logis): perbarui WM, lalu teruskan ke klien bila tidak dikonsumsi.
    fn pointer_to(&mut self, p: Point<f64, Logical>, time: u32) {
        self.pointer = p;
        let r = self.input.handle(&mut self.wm, InputEvent::PointerMotion { x: p.x as f32, y: p.y as f32 });
        let over_or = self.above_target().is_some() && !self.input.is_dragging() && !self.input.is_resizing();
        if r == Response::Forward || over_or {
            let target = self.pointer_target();
            if let Some(ptr) = self.seat.get_pointer() {
                ptr.motion(self, target, &MotionEvent { location: p, serial: SERIAL_COUNTER.next_serial(), time });
                ptr.frame(self);
            }
        }
    }

    pub fn on_input<B: InputBackend>(&mut self, ev: SmInput<B>, size: (i32, i32)) {
        let time = self.start.elapsed().as_millis() as u32;
        self.redraw = true;
        match ev {
            SmInput::PointerMotion { event } => {
                // Mouse/touchpad nyata (libinput) memberi delta relatif; batasi ke layar.
                let p = Point::<f64, Logical>::from((
                    (self.pointer.x + event.delta_x()).clamp(0.0, (size.0 - 1).max(0) as f64),
                    (self.pointer.y + event.delta_y()).clamp(0.0, (size.1 - 1).max(0) as f64),
                ));
                self.pointer_to(p, time);
            }
            SmInput::PointerMotionAbsolute { event } => {
                let p = Point::<f64, Logical>::from((event.x_transformed(size.0), event.y_transformed(size.1)));
                self.pointer_to(p, time);
            }
            SmInput::PointerButton { event } => {
                let pressed = event.state() == ButtonState::Pressed;
                let button = match event.button_code() { 0x110 => MouseButton::Left, 0x111 => MouseButton::Right, _ => MouseButton::Middle };
                // Tekan pada panel/menu (layer-shell, override-redirect X11): langsung ke klien, tanpa fokus/drag/bilah judul WM.
                let over_or = pressed && self.above_target().is_some();
                let r = if over_or { Response::Forward } else { self.input.handle(&mut self.wm, InputEvent::Button { button, pressed }) };
                if pressed && !over_or { self.sync_focus(); }
                if r == Response::Forward {
                    if let Some(ptr) = self.seat.get_pointer() {
                        ptr.button(self, &ButtonEvent { button: event.button_code(), state: event.state(), serial: SERIAL_COUNTER.next_serial(), time });
                        ptr.frame(self);
                    }
                }
            }
            SmInput::PointerAxis { event } => {
                let src = event.source();
                let amt = |a: Axis| event.amount(a).unwrap_or_else(|| event.amount_v120(a).unwrap_or(0.0) * 15.0 / 120.0);
                let (h, v) = (amt(Axis::Horizontal), amt(Axis::Vertical));
                let mut f = AxisFrame::new(time).source(src);
                if h != 0.0 { f = f.value(Axis::Horizontal, h); }
                if v != 0.0 { f = f.value(Axis::Vertical, v); }
                if src == AxisSource::Finger { if event.amount(Axis::Horizontal) == Some(0.0) { f = f.stop(Axis::Horizontal); } if event.amount(Axis::Vertical) == Some(0.0) { f = f.stop(Axis::Vertical); } }
                if let Some(ptr) = self.seat.get_pointer() { ptr.axis(self, f); ptr.frame(self); }
            }
            SmInput::Keyboard { event } => {
                let pressed = event.state() == KeyState::Pressed;
                let code = event.key_code().raw().saturating_sub(8); // xkb = evdev + 8
                let mut mods = self.mods;
                let mut forward = true;
                if apply_modifier(code, pressed, &mut mods) {
                    self.mods = mods;
                    self.input.handle(&mut self.wm, InputEvent::ModsChanged(mods));
                } else if pressed && mods.ctrl && mods.alt && code == KEY_BACKSPACE {
                    self.quit = true; // Ctrl+Alt+Backspace: akhiri sesi (loop DRM berhenti; winit lewat loop_signal)
                    self.loop_signal.stop();
                    forward = false;
                } else if pressed && mods.ctrl && mods.alt && vt_from_evdev(code).is_some() {
                    self.vt_request = vt_from_evdev(code); // Ctrl+Alt+F1..F12: ditangani backend DRM
                    forward = false;
                } else if pressed && (mods.logo || mods.alt) {
                    match (code, mods.logo, mods.alt) {
                        (28, true, _) => { self.spawn("ds-termul"); forward = false; }          // Super+Enter
                        (23, true, _) => { self.spawn("dsde-settings"); forward = false; } // Super+I
                        (16, true, _) | (62, _, true) => {                                  // Super+Q / Alt+F4: minta klien menutup
                            if let Some(w) = self.wm.focused().and_then(|id| self.win(id)) {
                                if let Some(t) = w.toplevel() { t.send_close(); } else if let Some(x) = w.x11_surface() { let _ = x.close(); }
                            }
                            forward = false;
                        }
                        _ => { if self.input.handle(&mut self.wm, InputEvent::Key { key: evdev_key(code), pressed }) == Response::Consumed { forward = false; self.sync_focus(); } }
                    }
                } else if !pressed {
                    // rilis tombol pintasan yang dikonsumsi tidak diteruskan
                    if self.input.handle(&mut self.wm, InputEvent::Key { key: evdev_key(code), pressed }) == Response::Consumed { forward = false; }
                }
                if let Some(kb) = self.seat.get_keyboard() {
                    kb.input::<(), _>(self, event.key_code(), event.state(), SERIAL_COUNTER.next_serial(), time, |_, _, _| {
                        if forward { FilterResult::Forward } else { FilterResult::Intercept(()) }
                    });
                }
            }
            // Layar sentuh dipetakan ke monitor utama (laptop/tablet: layar bawaan).
            SmInput::TouchDown { event } => {
                let p = self.touch_point(&event, size);
                self.pointer = p;
                let above = self.above_target().is_some();
                let dest = self.touches.down(&mut self.input, &mut self.wm, event.slot(), p.x as f32, p.y as f32, above);
                if dest != TouchDest::Ignore && !above { self.sync_focus(); }
                if dest == TouchDest::Client {
                    let focus = self.pointer_target();
                    if let Some(t) = self.seat.get_touch() {
                        t.down(self, focus, &DownEvent { slot: event.slot(), location: p, serial: SERIAL_COUNTER.next_serial(), time });
                    }
                }
            }
            SmInput::TouchMotion { event } => {
                let p = self.touch_point(&event, size);
                if self.touches.motion(&mut self.input, &mut self.wm, event.slot(), p.x as f32, p.y as f32) == TouchDest::Client {
                    self.pointer = p;
                    let focus = self.pointer_target();
                    if let Some(t) = self.seat.get_touch() { t.motion(self, focus, &TouchMotion { slot: event.slot(), location: p, time }); }
                }
            }
            SmInput::TouchUp { event } => {
                if self.touches.up(&mut self.input, &mut self.wm, event.slot()) == TouchDest::Client {
                    if let Some(t) = self.seat.get_touch() { t.up(self, &UpEvent { slot: event.slot(), serial: SERIAL_COUNTER.next_serial(), time }); }
                }
            }
            SmInput::TouchFrame { .. } => { if let Some(t) = self.seat.get_touch() { t.frame(self); } }
            SmInput::TouchCancel { .. } => {
                self.touches.cancel(&mut self.input, &mut self.wm);
                if let Some(t) = self.seat.get_touch() { t.cancel(self); }
            }
            _ => {}
        }
    }

    fn touch_point<B: InputBackend>(&self, ev: &impl AbsolutePositionEvent<B>, size: (i32, i32)) -> Point<f64, Logical> {
        let (x, y, w, h) = monitor_of_output(&self.output).map(|m| (m.full.x, m.full.y, m.full.w as i32, m.full.h as i32)).unwrap_or((0.0, 0.0, size.0, size.1));
        Point::from((x as f64 + ev.x_transformed(w), y as f64 + ev.y_transformed(h)))
    }
}

// ---------- handler protokol ----------
impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState { &mut self.compositor_state }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        // Klien XWayland memakai data miliknya sendiri, bukan ClientState (unwrap di sini membuat kompositor panik).
        if let Some(x) = client.get_data::<XWaylandClientData>() { return &x.compositor_state; }
        &client.get_data::<ClientState>().expect("klien tanpa ClientState").compositor_state
    }
    fn commit(&mut self, surface: &WlSurface) {
        smithay::backend::renderer::utils::on_commit_buffer_handler::<Self>(surface);
        self.redraw = true;
        // Panel/dock mengubah ukuran (zona eksklusif) lewat commit: susun ulang dan hitung area kerja tiap monitor.
        let mut layer_changed = false;
        for o in self.outputs.clone() {
            let mut map = layer_map_for_output(&o);
            if map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_none() { continue; }
            let sent = with_states(surface, |s| s.data_map.get::<LayerSurfaceData>()
                .and_then(|d| d.lock().ok().map(|a| a.initial_configure_sent))).unwrap_or(false);
            map.arrange(); // dulu, supaya ukuran yang diminta klien ikut terkirim
            layer_changed = true;
            // arrange() tidak pernah mengirim configure PERTAMA; tanpa ini panel/latar tak pernah tampil.
            if !sent {
                if let Some(l) = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL) { l.layer_surface().send_configure(); }
            }
        }
        if layer_changed { self.update_work_area(); }
        self.popups.commit(surface);
        // configure awal wajib dikirim setelah commit pertama tanpa buffer
        if let Some((_, w)) = self.windows.iter().find(|(_, w)| w.wl_surface().map(|x| &*x == surface).unwrap_or(false)) {
            w.on_commit();
            if let Some(t) = w.toplevel() { if !t.is_initial_configure_sent() { t.send_configure(); } }
        }
        if let Some(PopupKind::Xdg(p)) = self.popups.find_popup(surface) {
            if !p.is_initial_configure_sent() { let _ = p.send_configure(); }
        }
    }
}
impl BufferHandler for State { fn buffer_destroyed(&mut self, _: &wl_buffer::WlBuffer) {} }
impl ShmHandler for State { fn shm_state(&self) -> &ShmState { &self.shm_state } }
impl OutputHandler for State {}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState { &mut self.xdg_shell_state }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let off = (self.opened % 8) as f32 * 36.0;
        self.opened += 1;
        let (w, h) = (800, 520);
        // Jendela baru muncul di monitor tempat kursor berada.
        let wa = self.wm.work_area_at(self.pointer.x as f32, self.pointer.y as f32);
        let id = self.wm.open(Rect { x: wa.x + 80.0 + off, y: wa.y + 80.0 + off, w: w as f32, h: h as f32 });
        surface.with_pending_state(|s| s.size = Some((w, h).into()));
        self.sent_size.push((id, (w, h)));
        self.windows.push((id, Window::new_wayland_window(surface)));
        self.sync_focus();
    }
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(id) = self.win_id(surface.wl_surface()) {
            self.windows.retain(|(i, _)| *i != id);
            self.sent_size.retain(|(i, _)| *i != id);
            self.wm.close(id);
            self.sync_focus();
        }
    }
    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|s| s.geometry = positioner.get_geometry());
        let _ = self.popups.track_popup(PopupKind::Xdg(surface));
    }
    fn grab(&mut self, _: PopupSurface, _: wl_seat::WlSeat, _: Serial) {}
    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|s| { s.geometry = positioner.get_geometry(); s.positioner = positioner; });
        surface.send_repositioned(token);
    }
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<State> { &mut self.seat_state }
    /// Pindahkan fokus clipboard (data device + seleksi primer) ke klien pemilik permukaan yang fokus.
    /// Tanpa ini klien tidak pernah menerima seleksi, jadi tempel (Ctrl+V) tidak jalan, termasuk antar klien Wayland.
    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.dh.get_client(s.id()).ok());
        set_data_device_focus(&self.dh, seat, client.clone());
        set_primary_focus(&self.dh, seat, client);
    }
    fn cursor_image(&mut self, _: &Seat<Self>, image: CursorImageStatus) { self.cursor = image; self.redraw = true; }
}
/// Jembatan clipboard Wayland -> X11: seleksi baru dari klien Wayland diumumkan ke XWM; permintaan data dari aplikasi X11 disalurkan lewat `send_selection`.
impl SelectionHandler for State {
    type SelectionUserData = ();
    fn new_selection(&mut self, ty: SelectionTarget, source: Option<SelectionSource>, _seat: Seat<Self>) {
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.new_selection(ty, source.map(|s| s.mime_types())) { eprintln!("DSWM: clipboard -> X11 gagal: {e}"); }
        }
    }
    fn send_selection(&mut self, ty: SelectionTarget, mime_type: String, fd: OwnedFd, _seat: Seat<Self>, _: &()) {
        let handle = self.loop_handle.clone();
        if let Some(xwm) = self.xwm.as_mut() {
            if let Err(e) = xwm.send_selection(ty, mime_type, fd, handle) { eprintln!("DSWM: kirim clipboard ke X11 gagal: {e}"); }
        }
    }
}
impl PrimarySelectionHandler for State { fn primary_selection_state(&self) -> &PrimarySelectionState { &self.primary_selection_state } }
impl DataDeviceHandler for State { fn data_device_state(&self) -> &DataDeviceState { &self.data_device_state } }
impl ClientDndGrabHandler for State {}
impl ServerDndGrabHandler for State {}

delegate_compositor!(State);
delegate_shm!(State);
delegate_xdg_shell!(State);
delegate_seat!(State);
delegate_data_device!(State);
delegate_primary_selection!(State);
delegate_output!(State);
delegate_layer_shell!(State);
delegate_xwayland_shell!(State);
delegate_text_input_manager!(State);
delegate_input_method_manager!(State);

/// input-method-v2: popup kandidat milik IME (fcitx5) dilacak `PopupManager` sebagai anak jendela yang sedang mengetik,
/// sehingga `scene_elements` menggambarnya bersama popup xdg (ikut posisi/animasi jendela). Papan ketik IME (grab) ditangani smithay
/// lewat `KeyboardHandle::input`, jadi jalur kunci di `on_input` tidak berubah.
impl InputMethodHandler for State {
    fn new_popup(&mut self, surface: ImPopupSurface) {
        if let Err(e) = self.popups.track_popup(PopupKind::from(surface)) { eprintln!("DSWM: popup input-method gagal dilacak: {e}"); }
        self.redraw = true;
    }
    fn popup_repositioned(&mut self, _: ImPopupSurface) { self.redraw = true; }
    fn dismiss_popup(&mut self, surface: ImPopupSurface) {
        if let Some(parent) = surface.get_parent().map(|p| p.surface.clone()) {
            let _ = PopupManager::dismiss_popup(&parent, &PopupKind::from(surface));
        }
        self.redraw = true;
    }
    /// Kotak jendela induk (koordinat permukaan) untuk menempatkan popup relatif terhadap kursor teks.
    fn parent_geometry(&self, parent: &WlSurface) -> Rectangle<i32, Logical> {
        self.win_id(parent).and_then(|id| self.win(id)).map(|w| w.geometry()).unwrap_or_default()
    }
}

// ---------- layer-shell (panel/dock/wallpaper) ----------
impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState { &mut self.layer_shell_state }
    fn new_layer_surface(&mut self, surface: LayerSurface, output: Option<WlOutput>, _layer: Layer, namespace: String) {
        // Hormati monitor yang diminta klien (mis. wf-panel membuat satu panel per monitor); bila tak ada, monitor utama.
        let out = output.as_ref().and_then(Output::from_resource).filter(|o| self.outputs.contains(o)).unwrap_or_else(|| self.output.clone());
        {
            let mut map = layer_map_for_output(&out);
            let _ = map.map_layer(&DLayer::new(surface, namespace));
            map.arrange();
        }
        self.update_work_area();
    }
    fn layer_destroyed(&mut self, surface: LayerSurface) {
        for o in &self.outputs {
            let mut map = layer_map_for_output(o);
            let dead = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            if let Some(l) = dead { map.unmap_layer(&l); }
            map.arrange();
        }
        self.update_work_area();
    }
}

impl State {
    /// Area kerja WM per monitor = zona tak-eksklusif tiap output (setelah dikurangi panel/dock di monitor itu).
    /// Maximize/snap memakai area kerja monitor tempat jendela/kursor berada.
    pub fn update_work_area(&mut self) {
        let mons: Vec<Monitor> = self.outputs.iter().filter_map(monitor_of_output).collect();
        self.wm.set_monitors(mons); // daftar kosong diabaikan
        self.redraw = true;
    }
}

/// Persegi penuh + area kerja sebuah output di ruang global (skala 1). None bila output belum punya mode.
pub fn monitor_of_output(o: &Output) -> Option<Monitor> {
    let loc = o.current_location();
    let mode = o.current_mode()?;
    let full = Rect { x: loc.x as f32, y: loc.y as f32, w: mode.size.w as f32, h: mode.size.h as f32 };
    // non_exclusive_zone() berkoordinat lokal output; geser ke ruang global.
    let z = layer_map_for_output(o).non_exclusive_zone();
    let work = if z.size.w > 0 && z.size.h > 0 {
        Rect { x: full.x + z.loc.x as f32, y: full.y + z.loc.y as f32, w: z.size.w as f32, h: z.size.h as f32 }
    } else { full };
    Some(Monitor { full, work })
}

pub fn layer_elems<R>(output: &Output, renderer: &mut R, layers: &[Layer]) -> Vec<Elem<R>>
where R: Renderer + ImportAll + ImportMem, R::TextureId: Texture + Clone + 'static {
    let map = layer_map_for_output(output);
    let mut v = Vec::new();
    for l in layers {
        for ls in map.layers_on(*l).rev() {
            let Some(geo) = map.layer_geometry(ls) else { continue };
            for e in AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(ls, renderer, (geo.loc + output.current_location()).to_physical(1), Scale::from(1.0), 1.0) {
                v.push(Elem::from(e));
            }
        }
    }
    v
}

// ---------- backend winit ----------
// ---------- bagian yang dipakai bersama backend winit (bersarang) dan DRM (TTY) ----------

/// Buat `State` lengkap: seat (keyboard+pointer), soket Wayland, sumber event display. Output sudah dibuat pemanggil.
pub fn new_state(event_loop: &mut EventLoop<'static, State>, display: Display<State>, output: Output, size: (i32, i32), cfg: Config)
    -> Result<State, Box<dyn std::error::Error>>
{
    let dh = display.handle();
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "seat0");
    seat.add_keyboard(Default::default(), 200, 25)?;
    seat.add_pointer();
    seat.add_touch();

    let socket = ListeningSocketSource::new_auto()?;
    let socket_name = socket.socket_name().to_os_string();
    event_loop.handle().insert_source(socket, |stream, _, state| {
        let _ = state.dh.insert_client(stream, Arc::new(ClientState::default()));
    })?;
    event_loop.handle().insert_source(Generic::new(display, Interest::READ, CMode::Level), |_, display, state| {
        // SAFETY: display tidak di-drop selama loop berjalan.
        unsafe { display.get_mut().dispatch_clients(state).unwrap(); }
        state.redraw = true;
        Ok(PostAction::Continue)
    })?;

    crate::foreign::init(&dh);
    let state = State {
        start: Instant::now(), dh: dh.clone(), loop_signal: event_loop.get_signal(), loop_handle: event_loop.handle(), socket: socket_name.clone(),
        compositor_state: CompositorState::new::<State>(&dh),
        xdg_shell_state: XdgShellState::new::<State>(&dh),
        foreign: Default::default(),
        layer_shell_state: WlrLayerShellState::new::<State>(&dh),
        outputs: vec![output.clone()],
        output,
        shm_state: ShmState::new::<State>(&dh, vec![]),
        output_manager_state: OutputManagerState::new_with_xdg_output::<State>(&dh),
        seat_state, data_device_state: DataDeviceState::new::<State>(&dh), primary_selection_state: PrimarySelectionState::new::<State>(&dh),
        text_input_state: TextInputManagerState::new::<State>(&dh),
        input_method_state: InputMethodManagerState::new::<State, _>(&dh, |_client| true),
        popups: PopupManager::default(), seat,
        wm: WindowManager::new(cfg, Rect { x: 0.0, y: 0.0, w: size.0 as f32, h: size.1 as f32 }),
        input: InputState::new(32.0),
        touches: Default::default(),
        windows: Vec::new(), sent_size: Vec::new(),
        pointer: ((size.0 / 2) as f64, (size.1 / 2) as f64).into(), mods: Mods::default(), opened: 0,
        cursor: CursorImageStatus::default_named(), redraw: true, vt_request: None, screen: size, quit: false,
        xwm: None, xwayland_shell_state: XWaylandShellState::new::<State>(&dh), x11_or: Vec::new(), sent_x11: Vec::new(),
    };
    std::env::set_var("WAYLAND_DISPLAY", &socket_name);
    start_xwayland(event_loop, &dh);
    Ok(state)
}

/// Seluruh adegan kecuali kursor, urut atas -> bawah (kebutuhan `render_output`/`DrmCompositor`):
/// layer Overlay+Top, jendela (dengan wobbly/animasi dari WM), lalu layer Bottom+Background.
pub fn scene_elements<R>(state: &State, renderer: &mut R) -> Vec<Elem<R>>
where R: Renderer + ImportAll + ImportMem, R::TextureId: Texture + Clone + 'static {
    let mut elements: Vec<Elem<R>> = Vec::new();
    for w in state.x11_or.iter().rev() {
        let Some(x) = w.x11_surface() else { continue };
        let g = x.geometry();
        let loc: Point<i32, Physical> = (g.loc.x, g.loc.y).into();
        for e in AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(w, renderer, loc, Scale::from(1.0), 1.0) {
            elements.push(Elem::from(e));
        }
    }
    for o in &state.outputs { elements.extend(layer_elems(o, renderer, &[Layer::Overlay, Layer::Top])); }
    // visuals(): bawah -> atas; render butuh atas -> bawah.
    for v in state.wm.visuals().iter().rev() {
        let Some(win) = state.win(v.id) else { continue };
        let geo = win.geometry();
        let (x0, y0, x1, y1) = bbox(&v.quad);
        // Wobbly (tahap 1): regangkan jendela ke kotak pembatas 4 sudut pegas.
        let sx = ((x1 - x0) / geo.size.w.max(1) as f32) as f64;
        let sy = ((y1 - y0) / geo.size.h.max(1) as f32) as f64;
        let origin: Point<i32, Physical> = (-geo.loc.x, -geo.loc.y).into();
        let mut els: Vec<WaylandSurfaceRenderElement<R>> = Vec::new();
        if let Some(t) = win.toplevel() {
            for (popup, off) in PopupManager::popups_for_surface(t.wl_surface()) {
                let loc = origin + (off - popup.geometry().loc).to_physical(1);
                els.extend(render_elements_from_surface_tree(renderer, popup.wl_surface(), loc, 1.0, v.opacity, Kind::Unspecified));
            }
        }
        els.extend(AsRenderElements::<R>::render_elements(win, renderer, origin, Scale::from(1.0), v.opacity));
        for e in els {
            let scaled = RescaleRenderElement::from_element(e, Point::from((0, 0)), Scale::from((sx, sy)));
            elements.push(Elem::from(RelocateRenderElement::from_element(scaled, Point::from((x0 as i32, y0 as i32)), Relocate::Relative)));
        }
    }
    for o in &state.outputs { elements.extend(layer_elems(o, renderer, &[Layer::Bottom, Layer::Background])); }
    elements
}

/// Panah kursor bawaan (piksel, tanpa tema xcursor): '#' hitam, '.' putih. Dipakai backend DRM, yang tidak punya kursor dari host.
const ARROW: [&str; 19] = [
    "#...........", "##..........", "#.#.........", "#..#........", "#...#.......", "#....#......", "#.....#.....",
    "#......#....", "#.......#...", "#........#..", "#.........#.", "#..........#", "#......#####", "#...#..#....",
    "#..#.#..#...", "#.#..#..#...", "##....#..#..", "#.....#..#..", "       ##   ",
];

pub fn arrow_buffer() -> MemoryRenderBuffer {
    let (w, h) = (12usize, 19usize);
    let mut px = vec![0u8; w * h * 4];
    for (y, row) in ARROW.iter().enumerate() {
        for (x, c) in row.chars().take(w).enumerate() {
            let (b, a) = match c { '#' => (0u8, 255u8), '.' => (255u8, 255u8), _ => (0, 0) };
            let i = (y * w + x) * 4;
            px[i..i + 4].copy_from_slice(&[b, b, b, a]); // Argb8888 little-endian: B G R A
        }
    }
    MemoryRenderBuffer::from_slice(&px, Fourcc::Argb8888, (w as i32, h as i32), 1, Transform::Normal, None)
}

/// Elemen kursor (paling atas): permukaan dari klien, atau panah bawaan; kosong bila disembunyikan klien.
pub fn cursor_elements<R>(state: &State, renderer: &mut R, arrow: &MemoryRenderBuffer) -> Vec<Elem<R>>
where R: Renderer + ImportAll + ImportMem, R::TextureId: Texture + Clone + Send + 'static {
    let pos = state.pointer;
    match &state.cursor {
        CursorImageStatus::Hidden => Vec::new(),
        CursorImageStatus::Surface(surf) => {
            let hot = with_states(surf, |st| {
                st.data_map.get::<std::sync::Mutex<CursorImageAttributes>>().map(|m| m.lock().unwrap().hotspot).unwrap_or_default()
            });
            let loc: Point<i32, Physical> = Point::from(((pos.x as i32) - hot.x, (pos.y as i32) - hot.y));
            let v: Vec<WaylandSurfaceRenderElement<R>> = render_elements_from_surface_tree(renderer, surf, loc, 1.0, 1.0, Kind::Cursor);
            v.into_iter().map(Elem::from).collect()
        }
        _ => MemoryRenderBufferRenderElement::from_buffer(renderer, Point::<f64, Physical>::from((pos.x, pos.y)), arrow, None, None, None, Kind::Cursor)
            .map(|e| vec![Elem::from(e)]).unwrap_or_default(),
    }
}

/// Kirim frame callback ke semua jendela + layer, bersihkan popup, flush klien.
pub fn after_frame(state: &mut State) {
    let out = state.output.clone();
    let t = state.start.elapsed();
    for (_, w) in &state.windows { w.send_frame(&out, t, Some(Duration::ZERO), |_, _| Some(out.clone())); }
    for o in state.outputs.clone() {
        for l in layer_map_for_output(&o).layers() { l.send_frame(&o, t, Some(Duration::ZERO), |_, _| Some(o.clone())); }
    }
    state.popups.cleanup();
    crate::foreign::sync(state);
    let _ = state.dh.flush_clients();
}

// ---------- backend winit ----------
pub fn run_nested(cfg: Config) -> Result<(), Box<dyn std::error::Error>> {
    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let dh = display.handle();

    let (mut backend, winit_events) = winit::init::<GlesRenderer>().map_err(|e| format!("winit: {e:?}"))?;
    let size = backend.window_size();
    let mode = Mode { size, refresh: 60_000 };
    let output = Output::new("dswm-nested".into(), PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Seriand".into(), model: "Nested".into() });
    let _global = output.create_global::<State>(&dh);
    output.change_current_state(Some(mode), Some(Transform::Flipped180), None, Some((0, 0).into()));
    output.set_preferred(mode);

    let mut state = new_state(&mut event_loop, display, output.clone(), (size.w, size.h), cfg)?;
    eprintln!("DSWM native (nested): WAYLAND_DISPLAY={}", state.socket.to_string_lossy());

    let mut damage_tracker = OutputDamageTracker::from_output(&output);
    let mut last = Instant::now();
    event_loop.handle().insert_source(winit_events, move |event, _, state| match event {
        WinitEvent::Resized { size, .. } => {
            output.change_current_state(Some(Mode { size, refresh: 60_000 }), None, None, None);
            state.screen = (size.w, size.h);
            state.update_work_area();
        }
        WinitEvent::Input(ev) => { let s = backend.window_size(); state.on_input(ev, (s.w, s.h)); }
        WinitEvent::Redraw => {
            let now = Instant::now();
            let dt = (now - last).as_secs_f32().min(0.05);
            last = now;
            state.wm.tick(dt);
            state.sync_sizes();

            let size = backend.window_size();
            let damage = Rectangle::from_size(size);
            {
                let (renderer, mut fb) = backend.bind().unwrap();
                let elements = scene_elements(state, renderer);
                let _ = damage_tracker.render_output(renderer, &mut fb, 0, &elements, [0.10, 0.11, 0.13, 1.0]);
            }
            backend.submit(Some(&[damage])).unwrap();
            after_frame(state);
            backend.window().request_redraw();
        }
        WinitEvent::CloseRequested => state.loop_signal.stop(),
        _ => {}
    })?;

    event_loop.run(None, &mut state, |_| {})?;
    Ok(())
}

// ---------- XWayland (aplikasi X11) ----------
impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState { &mut self.xwayland_shell_state }
    fn surface_associated(&mut self, _: XwmId, _: WlSurface, _: X11Surface) { self.redraw = true; }
}

impl State {
    fn x11_id(&self, s: &X11Surface) -> Option<WindowId> {
        self.windows.iter().find(|(_, w)| w.x11_surface() == Some(s)).map(|(i, _)| *i)
    }
}

impl XwmHandler for State {
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm { self.xwm.as_mut().expect("XWM belum siap") }
    fn new_window(&mut self, _: XwmId, _: X11Surface) {}
    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}
    fn map_window_request(&mut self, _: XwmId, window: X11Surface) {
        let _ = window.set_mapped(true);
        let g = window.geometry();
        let off = (self.opened % 8) as f32 * 36.0;
        self.opened += 1;
        let (w, h) = (g.size.w.max(160) as f32, g.size.h.max(100) as f32);
        let wa = self.wm.work_area_at(self.pointer.x as f32, self.pointer.y as f32);
        let id = self.wm.open(Rect { x: wa.x + 80.0 + off, y: wa.y + 80.0 + off, w, h });
        self.windows.push((id, Window::new_x11_window(window)));
        self.sync_focus();
        self.redraw = true;
    }
    fn mapped_override_redirect_window(&mut self, _: XwmId, window: X11Surface) {
        self.x11_or.push(Window::new_x11_window(window));
        self.redraw = true;
    }
    fn unmapped_window(&mut self, _: XwmId, window: X11Surface) {
        self.x11_or.retain(|w| w.x11_surface() != Some(&window));
        if let Some(id) = self.x11_id(&window) {
            self.windows.retain(|(i, _)| *i != id);
            self.sent_x11.retain(|(i, _)| *i != id);
            self.wm.close(id);
            self.sync_focus();
        }
        if !window.is_override_redirect() { let _ = window.set_mapped(false); }
        self.redraw = true;
    }
    fn destroyed_window(&mut self, xwm: XwmId, window: X11Surface) { self.unmapped_window(xwm, window); }
    fn configure_request(&mut self, _: XwmId, window: X11Surface, x: Option<i32>, y: Option<i32>, w: Option<u32>, h: Option<u32>, _: Option<Reorder>) {
        // Jendela yang dikelola WM: WM yang menentukan geometri (sync_x11). Selain itu: kabulkan permintaan.
        if self.x11_id(&window).is_some() { return; }
        let mut g = window.geometry();
        if let Some(x) = x { g.loc.x = x; }
        if let Some(y) = y { g.loc.y = y; }
        if let Some(w) = w { g.size.w = w as i32; }
        if let Some(h) = h { g.size.h = h as i32; }
        let _ = window.configure(g);
    }
    fn configure_notify(&mut self, _: XwmId, _: X11Surface, _: Rectangle<i32, Logical>, _: Option<u32>) { self.redraw = true; }
    fn resize_request(&mut self, _: XwmId, _: X11Surface, _: u32, _: XResizeEdge) {}
    fn move_request(&mut self, _: XwmId, _: X11Surface, _: u32) {}

    // ---- clipboard X11 -> Wayland ----
    /// Aplikasi X11 hanya boleh membaca/menulis clipboard saat jendela X11 (atau menu override-redirect) yang fokus:
    /// mencegah aplikasi X11 di latar mengintip clipboard (mis. kata sandi) dari aplikasi Wayland.
    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        self.wm.focused().and_then(|id| self.win(id)).map(|w| w.x11_surface().is_some()).unwrap_or(false) || !self.x11_or.is_empty()
    }
    /// Aplikasi X11 meminta isi seleksi milik klien Wayland (paste di aplikasi X11).
    fn send_selection(&mut self, _: XwmId, target: SelectionTarget, mime_type: String, fd: OwnedFd) {
        let r = match target {
            SelectionTarget::Clipboard => request_data_device_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime_type, fd).map_err(|e| e.to_string()),
        };
        if let Err(e) = r { eprintln!("DSWM: baca clipboard Wayland untuk X11 gagal: {e}"); }
    }
    /// Aplikasi X11 menyalin sesuatu: umumkan ke klien Wayland.
    fn new_selection(&mut self, _: XwmId, target: SelectionTarget, mime_types: Vec<String>) {
        match target {
            SelectionTarget::Clipboard => set_data_device_selection(&self.dh, &self.seat, mime_types, ()),
            SelectionTarget::Primary => set_primary_selection(&self.dh, &self.seat, mime_types, ()),
        }
    }
    /// Pemilik X11 melepas seleksi: bersihkan hanya bila seleksi aktif memang berasal dari X11 (userdata `()` terisi).
    fn cleared_selection(&mut self, _: XwmId, target: SelectionTarget) {
        match target {
            SelectionTarget::Clipboard => { if current_data_device_selection_userdata(&self.seat).is_some() { clear_data_device_selection(&self.dh, &self.seat); } }
            SelectionTarget::Primary => { if current_primary_selection_userdata(&self.seat).is_some() { clear_primary_selection(&self.dh, &self.seat); } }
        }
    }
}

/// Jalankan XWayland dan WM X11-nya. Tidak fatal bila gagal (mis. paket xwayland tak ada). Matikan: DSWM_XWAYLAND=0.
pub fn start_xwayland(event_loop: &EventLoop<'static, State>, dh: &DisplayHandle) {
    if std::env::var("DSWM_XWAYLAND").map(|v| v == "0").unwrap_or(false) { return; }
    let spawned = XWayland::spawn(dh, None, std::iter::empty::<(String, String)>(), true, std::process::Stdio::null(), std::process::Stdio::null(), |_| ());
    let (xwayland, client) = match spawned {
        Ok(v) => v,
        Err(e) => { eprintln!("DSWM: XWayland tidak bisa dijalankan ({e}); aplikasi X11 tidak tersedia"); return; }
    };
    let handle = event_loop.handle();
    let h2 = handle.clone();
    let res = handle.insert_source(xwayland, move |event, _, state| match event {
        XWaylandEvent::Ready { x11_socket, display_number } => {
            match X11Wm::start_wm(h2.clone(), x11_socket, client.clone()) {
                Ok(wm) => {
                    state.xwm = Some(wm);
                    std::env::set_var("DISPLAY", format!(":{display_number}"));
                    eprintln!("DSWM: XWayland siap (DISPLAY=:{display_number})");
                }
                Err(e) => eprintln!("DSWM: WM X11 gagal start: {e}"),
            }
        }
        XWaylandEvent::Error => eprintln!("DSWM: XWayland berhenti dengan galat"),
    });
    if let Err(e) = res { eprintln!("DSWM: sumber event XWayland gagal: {e}"); }
}
