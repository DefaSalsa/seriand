//! Penerjemah input: event pointer/keyboard dari backend -> aksi WindowManager.
//! Backend (smithay) cukup menerjemahkan event aslinya ke `InputEvent`, memanggil `handle`,
//! lalu meneruskan event ke klien hanya jika hasilnya `Response::Forward`.
use crate::wm::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton { Left, Right, Middle }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mods { pub logo: bool, pub alt: bool, pub ctrl: bool, pub shift: bool }

/// Tombol yang dikenali pintasan; sisanya `Other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key { Q, Up, Down, Left, Right, M, F4, Tab, Num(u8), Other }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    PointerMotion { x: f32, y: f32 },
    Button { button: MouseButton, pressed: bool },
    Key { key: Key, pressed: bool },
    ModsChanged(Mods),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Response { Consumed, Forward }

pub struct InputState {
    pub pointer: (f32, f32),
    pub mods: Mods,
    /// Tinggi title bar yang digambar kompositor (0 jika klien memakai dekorasi sendiri).
    pub titlebar_h: f32,
    dragging: bool,
    resizing: bool,
    consumed: Vec<Key>,
    /// Klik judul terakhir (waktu, jendela, apakah saat itu maximize) untuk klik-ganda.
    last_click: Option<(std::time::Instant, WindowId, bool)>,
}

impl InputState {
    pub fn new(titlebar_h: f32) -> Self { InputState { pointer: (0.0, 0.0), mods: Mods::default(), titlebar_h, dragging: false, resizing: false, consumed: Vec::new(), last_click: None } }
    pub fn is_dragging(&self) -> bool { self.dragging }
    pub fn is_resizing(&self) -> bool { self.resizing }

    pub fn handle(&mut self, wm: &mut WindowManager, ev: InputEvent) -> Response {
        match ev {
            InputEvent::ModsChanged(m) => { self.mods = m; Response::Forward }
            InputEvent::PointerMotion { x, y } => {
                self.pointer = (x, y);
                if self.dragging { wm.drag_to(x, y); Response::Consumed }
                else if self.resizing { wm.resize_to(x, y); Response::Consumed }
                else { Response::Forward }
            }
            InputEvent::Button { button, pressed } => self.button(wm, button, pressed),
            InputEvent::Key { key, pressed } => self.key(wm, key, pressed),
        }
    }

    fn button(&mut self, wm: &mut WindowManager, b: MouseButton, pressed: bool) -> Response {
        let (px, py) = self.pointer;
        if !pressed {
            if self.dragging && b == MouseButton::Left { self.dragging = false; wm.end_drag_at(px, py); return Response::Consumed; }
            if self.resizing { self.resizing = false; wm.end_resize(); return Response::Consumed; }
            return Response::Forward;
        }
        let modded = self.mods.logo || self.mods.alt;
        match b {
            MouseButton::Left => {
                if !modded {
                    if let Some((id, e)) = wm.edges_at(px, py) {
                        wm.begin_resize(id, e, px, py);
                        self.resizing = true;
                        return Response::Consumed;
                    }
                }
                let Some(id) = wm.window_at(px, py) else { return Response::Forward };
                let in_title = wm.rect_of(id).map(|r| py < r.y + self.titlebar_h).unwrap_or(false);
                if in_title && !modded {
                    // Klik ganda bilah judul: maximize/restore. (Klik pertama sudah melepas jendela maximize, jadi cukup diam.)
                    let now = std::time::Instant::now();
                    if let Some((t0, lid, was_max)) = self.last_click {
                        if lid == id && now.duration_since(t0).as_millis() < 400 {
                            self.last_click = None;
                            if !was_max { wm.toggle_maximize(id); }
                            wm.focus(id);
                            return Response::Consumed;
                        }
                    }
                    self.last_click = Some((now, id, wm.is_maximized(id)));
                }
                if modded || in_title {
                    wm.begin_drag(id, px, py);
                    self.dragging = true;
                    Response::Consumed
                } else {
                    wm.focus(id);
                    Response::Forward
                }
            }
            // Alt/Super + klik kanan: resize dari sudut terdekat.
            MouseButton::Right => {
                if !modded { return Response::Forward; }
                let Some(id) = wm.window_at(px, py) else { return Response::Forward };
                if wm.is_maximized(id) { return Response::Consumed; }
                let Some(r) = wm.rect_of(id) else { return Response::Forward };
                wm.begin_resize(id, Edges::quadrant(&r, px, py), px, py);
                self.resizing = true;
                Response::Consumed
            }
            MouseButton::Middle => Response::Forward,
        }
    }

    fn key(&mut self, wm: &mut WindowManager, key: Key, pressed: bool) -> Response {
        if !pressed {
            // Lepas tombol dari pintasan yang tadi dikonsumsi juga tidak diteruskan ke klien.
            if let Some(i) = self.consumed.iter().position(|k| *k == key) { self.consumed.remove(i); return Response::Consumed; }
            return Response::Forward;
        }
        let m = self.mods;
        let handled = if m.logo {
            match key {
                Key::Q => { if let Some(id) = wm.focused() { wm.close(id); } true }
                Key::Up => { if let Some(id) = wm.focused() { if !wm.is_maximized(id) { wm.toggle_maximize(id); } } true }
                Key::Down => { if let Some(id) = wm.focused() { if wm.is_maximized(id) { wm.toggle_maximize(id); } } true }
                Key::Left if m.shift => { if let Some(id) = wm.focused() { wm.move_to_monitor(id, -1); } true }
                Key::Right if m.shift => { if let Some(id) = wm.focused() { wm.move_to_monitor(id, 1); } true }
                Key::Left => { if let Some(id) = wm.focused() { wm.snap_to(id, SnapZone::Left); } true }
                Key::Right => { if let Some(id) = wm.focused() { wm.snap_to(id, SnapZone::Right); } true }
                Key::M if m.shift => { wm.restore_last_minimized(); true }
                Key::M => { if let Some(id) = wm.focused() { wm.set_minimized(id, true); } true }
                Key::Num(n) if (1..=9).contains(&n) && m.shift => { if let Some(id) = wm.focused() { wm.move_to_workspace(id, n as usize - 1); } true }
                Key::Num(n) if (1..=9).contains(&n) => { wm.switch_workspace(n as usize - 1); true }
                _ => false,
            }
        } else if m.alt {
            match key {
                Key::F4 => { if let Some(id) = wm.focused() { wm.close(id); } true }
                Key::Tab if m.shift => { wm.cycle_focus_back(); true }
                Key::Tab => { wm.cycle_focus(); true }
                _ => false,
            }
        } else { false };
        if handled { self.consumed.push(key); Response::Consumed } else { Response::Forward }
    }
}

/// Indeks persegi teratas (urutan dari bawah ke atas: yang terakhir paling atas) yang memuat titik (x, y).
/// Persegi = (x, y, lebar, tinggi) dalam koordinat global. Dipakai klik pada jendela override-redirect X11 (menu/tooltip).
pub fn topmost_hit(rects: &[(i32, i32, i32, i32)], x: f64, y: f64) -> Option<usize> {
    rects.iter().rposition(|&(rx, ry, rw, rh)| rw > 0 && rh > 0 && x >= rx as f64 && y >= ry as f64 && x < (rx + rw) as f64 && y < (ry + rh) as f64)
}

/// Ke mana event sentuh harus pergi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchDest { Wm, Client, Ignore }

/// Membagi jari antara WM (bilah judul: pindah/snap/ketuk ganda; tepi: resize) dan klien (wl_touch).
/// Hanya satu jari yang boleh menggerakkan jendela; jari lain tetap bisa dipakai di klien.
pub struct TouchRouter<S> { wm_slot: Option<S>, clients: Vec<S> }

impl<S: Copy + PartialEq> Default for TouchRouter<S> { fn default() -> Self { TouchRouter { wm_slot: None, clients: Vec::new() } } }

impl<S: Copy + PartialEq> TouchRouter<S> {
    /// `above`: jari menyentuh panel/menu (layer-shell atas, menu X11), jadi WM dilewati.
    pub fn down(&mut self, input: &mut InputState, wm: &mut WindowManager, slot: S, x: f32, y: f32, above: bool) -> TouchDest {
        if !above && wm.window_at(x, y).is_some() {
            if self.wm_slot.is_some() {
                // Sedang menggeser jendela: jari kedua tidak boleh memulai geser lain.
                if input.is_dragging() || input.is_resizing() { return TouchDest::Ignore; }
            }
            // Sentuhan diperlakukan sebagai tekan tombol kiri untuk dekorasi WM.
            input.handle(wm, InputEvent::PointerMotion { x, y });
            if input.handle(wm, InputEvent::Button { button: MouseButton::Left, pressed: true }) == Response::Consumed {
                if input.is_dragging() || input.is_resizing() { self.wm_slot = Some(slot); }
                return TouchDest::Wm;
            }
        }
        self.clients.push(slot);
        TouchDest::Client
    }

    pub fn motion(&mut self, input: &mut InputState, wm: &mut WindowManager, slot: S, x: f32, y: f32) -> TouchDest {
        if self.wm_slot == Some(slot) { input.handle(wm, InputEvent::PointerMotion { x, y }); TouchDest::Wm }
        else if self.clients.contains(&slot) { TouchDest::Client }
        else { TouchDest::Ignore }
    }

    /// Jari diangkat (atau dibatalkan): geser/resize diakhiri di posisi terakhir, termasuk snap.
    pub fn up(&mut self, input: &mut InputState, wm: &mut WindowManager, slot: S) -> TouchDest {
        if self.wm_slot == Some(slot) {
            self.wm_slot = None;
            input.handle(wm, InputEvent::Button { button: MouseButton::Left, pressed: false });
            return TouchDest::Wm;
        }
        match self.clients.iter().position(|s| *s == slot) {
            Some(i) => { self.clients.remove(i); TouchDest::Client }
            None => TouchDest::Ignore,
        }
    }

    /// Semua sentuhan dibatalkan (mis. perangkat hilang atau pindah VT).
    pub fn cancel(&mut self, input: &mut InputState, wm: &mut WindowManager) {
        if let Some(s) = self.wm_slot { self.up(input, wm, s); }
        self.clients.clear();
    }
}

/// Kode tombol evdev (Linux) -> tombol pintasan yang dikenali.
pub fn evdev_key(code: u32) -> Key {
    match code {
        16 => Key::Q, 50 => Key::M, 103 => Key::Up, 108 => Key::Down, 105 => Key::Left, 106 => Key::Right, 62 => Key::F4, 15 => Key::Tab,
        2..=10 => Key::Num((code - 1) as u8), // 2 = tombol "1" ... 10 = tombol "9"
        _ => Key::Other,
    }
}

/// Kode evdev Backspace (untuk Ctrl+Alt+Backspace = keluar sesi).
pub const KEY_BACKSPACE: u32 = 14;

/// Kode evdev F1..F12 -> nomor VT (1..12), untuk Ctrl+Alt+F<n>.
pub fn vt_from_evdev(code: u32) -> Option<i32> {
    match code { 59..=68 => Some((code - 58) as i32), 87 => Some(11), 88 => Some(12), _ => None }
}

/// Perbarui `mods` bila `code` adalah tombol modifier (Super/Alt/Ctrl/Shift). true jika modifier.
pub fn apply_modifier(code: u32, pressed: bool, mods: &mut Mods) -> bool {
    match code {
        125 | 126 => mods.logo = pressed,
        56 | 100 => mods.alt = pressed,
        29 | 97 => mods.ctrl = pressed,
        42 | 54 => mods.shift = pressed,
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use seriand_core::Config;
    fn wm() -> WindowManager { WindowManager::new(Config::default(), Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 }) }
    fn r(x: f32, y: f32) -> Rect { Rect { x, y, w: 200.0, h: 100.0 } }
    fn mv(i: &mut InputState, m: &mut WindowManager, x: f32, y: f32) -> Response { i.handle(m, InputEvent::PointerMotion { x, y }) }
    fn click(i: &mut InputState, m: &mut WindowManager, pressed: bool) -> Response { i.handle(m, InputEvent::Button { button: MouseButton::Left, pressed }) }
    fn key(i: &mut InputState, m: &mut WindowManager, k: Key, pressed: bool) -> Response { i.handle(m, InputEvent::Key { key: k, pressed }) }
    fn mods_full(logo: bool, alt: bool, shift: bool) -> InputEvent { InputEvent::ModsChanged(Mods { logo, alt, shift, ..Mods::default() }) }
    fn mods(logo: bool, alt: bool) -> InputEvent { InputEvent::ModsChanged(Mods { logo, alt, ..Mods::default() }) }

    #[test] fn touch_drags_titlebar_and_forwards_content() {
        let (mut w, mut i, mut t) = (wm(), InputState::new(32.0), TouchRouter::<u32>::default());
        let a = w.open(Rect { x: 100.0, y: 100.0, w: 400.0, h: 300.0 });
        assert_eq!(t.down(&mut i, &mut w, 1, 300.0, 250.0, false), TouchDest::Client);
        assert_eq!(t.up(&mut i, &mut w, 1), TouchDest::Client);
        assert_eq!(t.down(&mut i, &mut w, 2, 300.0, 110.0, false), TouchDest::Wm);
        assert_eq!(t.down(&mut i, &mut w, 3, 300.0, 250.0, false), TouchDest::Ignore, "jari kedua saat menggeser");
        assert_eq!(t.motion(&mut i, &mut w, 2, 350.0, 160.0), TouchDest::Wm);
        assert_eq!(t.up(&mut i, &mut w, 2), TouchDest::Wm);
        assert!(!i.is_dragging());
        let r = w.rect_of(a).unwrap();
        assert!((r.x - 150.0).abs() < 1.0 && (r.y - 150.0).abs() < 1.0, "{r:?}");
    }
    #[test] fn touch_on_panel_skips_wm_and_cancel_ends_drag() {
        let (mut w, mut i, mut t) = (wm(), InputState::new(32.0), TouchRouter::<u32>::default());
        w.open(Rect { x: 0.0, y: 0.0, w: 400.0, h: 300.0 });
        assert_eq!(t.down(&mut i, &mut w, 1, 50.0, 10.0, true), TouchDest::Client);
        assert!(!i.is_dragging());
        assert_eq!(t.down(&mut i, &mut w, 2, 200.0, 10.0, false), TouchDest::Wm);
        t.cancel(&mut i, &mut w);
        assert!(!i.is_dragging());
        assert_eq!(t.motion(&mut i, &mut w, 1, 0.0, 0.0), TouchDest::Ignore);
    }
    #[test] fn click_focuses_and_forwards() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let a = w.open(r(0.0, 0.0)); let _b = w.open(r(500.0, 500.0));
        mv(&mut i, &mut w, 10.0, 10.0);
        assert_eq!(click(&mut i, &mut w, true), Response::Forward);
        assert_eq!(w.focused(), Some(a));
    }
    #[test] fn alt_drag_moves_window() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(r(0.0, 0.0));
        i.handle(&mut w, mods(false, true));
        mv(&mut i, &mut w, 50.0, 50.0);
        assert_eq!(click(&mut i, &mut w, true), Response::Consumed);
        mv(&mut i, &mut w, 80.0, 70.0);
        let rc = w.rect_of(id).unwrap();
        assert_eq!((rc.x, rc.y), (30.0, 20.0));
        assert_eq!(click(&mut i, &mut w, false), Response::Consumed);
        assert!(!i.is_dragging());
    }
    #[test] fn titlebar_drag_only_in_title() {
        let (mut w, mut i) = (wm(), InputState::new(30.0));
        w.open(r(0.0, 0.0));
        mv(&mut i, &mut w, 10.0, 50.0);
        assert_eq!(click(&mut i, &mut w, true), Response::Forward);
        assert!(!i.is_dragging());
        click(&mut i, &mut w, false);
        mv(&mut i, &mut w, 10.0, 10.0);
        assert_eq!(click(&mut i, &mut w, true), Response::Consumed);
        assert!(i.is_dragging());
    }
    #[test] fn super_q_closes_and_release_consumed() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        w.open(r(0.0, 0.0));
        for _ in 0..60 { w.tick(1.0 / 60.0); }
        i.handle(&mut w, mods(true, false));
        assert_eq!(key(&mut i, &mut w, Key::Q, true), Response::Consumed);
        i.handle(&mut w, mods(false, false));
        assert_eq!(key(&mut i, &mut w, Key::Q, false), Response::Consumed);
        for _ in 0..60 { w.tick(1.0 / 60.0); }
        assert!(w.windows().is_empty());
        assert_eq!(key(&mut i, &mut w, Key::Q, true), Response::Forward); // tanpa Super: diteruskan
    }
    #[test] fn workspace_and_maximize_keys() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(r(10.0, 10.0));
        i.handle(&mut w, mods(true, false));
        key(&mut i, &mut w, Key::Num(2), true);
        assert_eq!(w.workspace, 1);
        key(&mut i, &mut w, Key::Num(1), true);
        key(&mut i, &mut w, Key::Up, true);
        assert!(w.is_maximized(id));
        key(&mut i, &mut w, Key::Down, true);
        assert!(!w.is_maximized(id));
    }
    #[test] fn alt_tab_cycles() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let a = w.open(r(0.0, 0.0)); let b = w.open(r(300.0, 0.0));
        assert_eq!(w.focused(), Some(b));
        i.handle(&mut w, mods(false, true));
        key(&mut i, &mut w, Key::Tab, true);
        assert_eq!(w.focused(), Some(a));
    }

    #[test] fn evdev_mapping() {
        assert_eq!(evdev_key(16), Key::Q);
        assert_eq!(evdev_key(2), Key::Num(1));
        assert_eq!(evdev_key(10), Key::Num(9));
        assert_eq!(evdev_key(11), Key::Other); // tombol "0"
        let mut m = Mods::default();
        assert!(apply_modifier(125, true, &mut m) && m.logo);
        assert!(apply_modifier(56, true, &mut m) && m.alt);
        assert!(apply_modifier(125, false, &mut m) && !m.logo);
        assert!(!apply_modifier(16, true, &mut m));
    }

    #[test] fn border_drag_resizes() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(Rect { x: 100.0, y: 100.0, w: 200.0, h: 100.0 });
        mv(&mut i, &mut w, 299.0, 150.0);
        assert_eq!(click(&mut i, &mut w, true), Response::Consumed);
        assert!(i.is_resizing());
        mv(&mut i, &mut w, 349.0, 150.0);
        assert_eq!(w.rect_of(id).unwrap().w, 250.0);
        assert_eq!(click(&mut i, &mut w, false), Response::Consumed);
        assert!(!i.is_resizing());
    }
    #[test] fn super_right_drag_resizes_nearest_corner() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(r(0.0, 0.0));
        i.handle(&mut w, mods(true, false));
        mv(&mut i, &mut w, 190.0, 90.0);
        assert_eq!(i.handle(&mut w, InputEvent::Button { button: MouseButton::Right, pressed: true }), Response::Consumed);
        mv(&mut i, &mut w, 230.0, 110.0);
        let rc = w.rect_of(id).unwrap(); assert_eq!((rc.w, rc.h), (240.0, 120.0));
    }
    #[test] fn alt_drag_to_edge_snaps() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(r(300.0, 300.0));
        i.handle(&mut w, mods(false, true));
        mv(&mut i, &mut w, 310.0, 310.0); click(&mut i, &mut w, true);
        mv(&mut i, &mut w, 2.0, 400.0); click(&mut i, &mut w, false);
        assert!(w.is_maximized(id));
        assert_eq!(w.rect_of(id).unwrap().w, 640.0);
    }
    #[test] fn super_arrows_snap_and_super_m_minimizes() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(r(10.0, 10.0));
        i.handle(&mut w, mods(true, false));
        assert_eq!(key(&mut i, &mut w, Key::Left, true), Response::Consumed);
        assert_eq!(w.rect_of(id).unwrap().w, 640.0);
        key(&mut i, &mut w, Key::Right, true); assert_eq!(w.rect_of(id).unwrap().x, 640.0);
        key(&mut i, &mut w, Key::M, true); w.tick(1.0); assert!(w.visuals().is_empty());
        i.handle(&mut w, InputEvent::ModsChanged(Mods { logo: true, shift: true, ..Mods::default() }));
        key(&mut i, &mut w, Key::M, true); assert_eq!(w.focused(), Some(id));
    }
    #[test] fn super_shift_number_moves_window() {
        let (mut w, mut i) = (wm(), InputState::new(0.0));
        let id = w.open(r(10.0, 10.0));
        i.handle(&mut w, InputEvent::ModsChanged(Mods { logo: true, shift: true, ..Mods::default() }));
        key(&mut i, &mut w, Key::Num(2), true);
        assert_eq!(w.workspace, 0); assert!(w.window_at(20.0, 20.0).is_none());
        w.switch_workspace(1); w.tick(1.0); assert_eq!(w.window_at(20.0, 20.0), Some(id));
    }
    #[test] fn double_click_titlebar_maximizes() {
        let (mut w, mut i) = (wm(), InputState::new(30.0));
        let id = w.open(r(0.0, 0.0));
        mv(&mut i, &mut w, 50.0, 20.0);
        click(&mut i, &mut w, true); click(&mut i, &mut w, false);
        assert!(!w.is_maximized(id));
        assert_eq!(click(&mut i, &mut w, true), Response::Consumed);
        assert!(w.is_maximized(id));
    }
    #[test] fn vt_keys_map_f1_to_f12() {
        assert_eq!(vt_from_evdev(59), Some(1));   // F1
        assert_eq!(vt_from_evdev(68), Some(10));  // F10
        assert_eq!(vt_from_evdev(87), Some(11));  // F11
        assert_eq!(vt_from_evdev(88), Some(12));  // F12
        assert_eq!(vt_from_evdev(69), None);      // NumLock
        assert_eq!(vt_from_evdev(16), None);
        assert_eq!(KEY_BACKSPACE, 14);
    }
    #[test] fn super_shift_arrows_move_between_monitors() {
        let mut m = WindowManager::new(Config::default(), Rect { x: 0.0, y: 0.0, w: 1000.0, h: 600.0 });
        m.set_monitors(vec![Monitor::single(Rect { x: 0.0, y: 0.0, w: 1000.0, h: 600.0 }), Monitor::single(Rect { x: 1000.0, y: 0.0, w: 800.0, h: 600.0 })]);
        let id = m.open(r(100.0, 100.0));
        let mut i = InputState::new(30.0);
        i.handle(&mut m, mods_full(true, false, true));
        assert_eq!(key(&mut i, &mut m, Key::Right, true), Response::Consumed);
        assert_eq!(m.monitor_of(id), Some(1));
        key(&mut i, &mut m, Key::Right, false);
        key(&mut i, &mut m, Key::Left, true);
        assert_eq!(m.monitor_of(id), Some(0));
    }
    #[test] fn evdev_new_keys() { assert_eq!(evdev_key(50), Key::M); assert_eq!(evdev_key(105), Key::Left); assert_eq!(evdev_key(106), Key::Right); }
    #[test] fn topmost_hit_picks_last_and_respects_edges() {
        let r = [(0, 0, 100, 100), (50, 50, 100, 100), (0, 0, 0, 0)];
        assert_eq!(topmost_hit(&r, 60.0, 60.0), Some(1)); // tumpang tindih: yang terakhir (teratas)
        assert_eq!(topmost_hit(&r, 10.0, 10.0), Some(0));
        assert_eq!(topmost_hit(&r, 149.9, 149.9), Some(1));
        assert_eq!(topmost_hit(&r, 150.0, 150.0), None); // tepi kanan/bawah eksklusif
        assert_eq!(topmost_hit(&r, -1.0, 5.0), None);
        assert_eq!(topmost_hit(&[], 1.0, 1.0), None);
    }
}
