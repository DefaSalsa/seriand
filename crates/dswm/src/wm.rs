//! Inti manajemen jendela DSWM, bebas dari backend (tanpa smithay/GL).
//! Backend memanggil: open/close/focus/window_at/begin_drag/drag_to/end_drag saat ada event,
//! lalu tiap frame: tick(dt) dan visuals() -> gambar tiap quad (4 sudut, mesh bilinear) + opacity + blur.

use seriand_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool { px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h }
    pub fn corners(&self) -> [[f32; 2]; 4] { [[self.x, self.y], [self.x + self.w, self.y], [self.x, self.y + self.h], [self.x + self.w, self.y + self.h]] }
    pub fn center(&self) -> (f32, f32) { (self.x + self.w / 2.0, self.y + self.h / 2.0) }
}

/// Satu monitor di ruang global: `full` = seluruh layar, `work` = area bebas panel/dock monitor itu.
/// Maximize dan snap memakai `work` dari monitor tempat jendela/kursor berada, jadi berlaku di monitor mana pun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor { pub full: Rect, pub work: Rect }

impl Monitor {
    /// Monitor tunggal tanpa panel (area kerja = seluruh layar).
    pub fn single(r: Rect) -> Self { Monitor { full: r, work: r } }
}

/// Jarak kuadrat titik ke persegi (0 bila di dalam).
fn dist2(r: &Rect, x: f32, y: f32) -> f32 {
    let dx = (r.x - x).max(0.0).max(x - (r.x + r.w));
    let dy = (r.y - y).max(0.0).max(y - (r.y + r.h));
    dx * dx + dy * dy
}

/// Masukkan `r` ke dalam `area` (ukuran dikecilkan bila perlu, posisi dijepit).
fn fit_into(r: Rect, area: Rect) -> Rect {
    let w = r.w.min(area.w);
    let h = r.h.min(area.h);
    Rect { x: r.x.clamp(area.x, (area.x + area.w - w).max(area.x)), y: r.y.clamp(area.y, (area.y + area.h - h).max(area.y)), w, h }
}

/// Persegi zona snap `z` di dalam area kerja `a`.
fn zone_in(a: Rect, z: SnapZone) -> Rect {
    let (hw, hh) = (a.w / 2.0, a.h / 2.0);
    match z {
        SnapZone::Maximize => a,
        SnapZone::Left => Rect { x: a.x, y: a.y, w: hw, h: a.h },
        SnapZone::Right => Rect { x: a.x + hw, y: a.y, w: hw, h: a.h },
        SnapZone::TopLeft => Rect { x: a.x, y: a.y, w: hw, h: hh },
        SnapZone::TopRight => Rect { x: a.x + hw, y: a.y, w: hw, h: hh },
        SnapZone::BottomLeft => Rect { x: a.x, y: a.y + hh, w: hw, h: hh },
        SnapZone::BottomRight => Rect { x: a.x + hw, y: a.y + hh, w: hw, h: hh },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase { Opening, Idle, Closing }

pub struct Window {
    pub id: WindowId,
    pub rect: Rect,
    pub workspace: usize,
    pub maximized: bool,
    pub minimized: bool,
    /// Zona snap/maximize yang sedang dipakai (dihitung ulang saat monitor atau panel berubah).
    pub snap: Option<SnapZone>,
    restore: Option<Rect>,
    phase: Phase,
    t: f32, // ms sejak fase dimulai
    wobbly: Option<Wobbly>,
    /// Animasi minimize/restore berjalan: (menuju minimize?, ms berlalu).
    mini_anim: Option<(bool, f32)>,
}

impl Window { pub fn is_wobbling(&self) -> bool { self.wobbly.is_some() } }

/// Satu jendela siap gambar: 4 sudut (kiri-atas, kanan-atas, kiri-bawah, kanan-bawah).
#[derive(Clone, Debug)]
pub struct Visual { pub id: WindowId, pub quad: [[f32; 2]; 4], pub opacity: f32, pub blur: u32 }

/// Zona snap jendela (mouse di tepi/sudut layar, atau pintasan keyboard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapZone { Maximize, Left, Right, TopLeft, TopRight, BottomLeft, BottomRight }

/// Transisi pindah workspace (geser horizontal).
struct WsAnim { from: usize, to: usize, t: f32 }

struct Drag { id: WindowId, grab_dx: f32, grab_dy: f32 }

/// Sisi/sudut jendela yang sedang ditarik saat resize.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges { pub left: bool, pub right: bool, pub top: bool, pub bottom: bool }

impl Edges {
    pub fn any(&self) -> bool { self.left || self.right || self.top || self.bottom }
    /// Sudut terdekat dari titik (untuk resize dengan Super+klik kanan).
    pub fn quadrant(r: &Rect, px: f32, py: f32) -> Edges {
        let (cx, cy) = r.center();
        Edges { left: px < cx, right: px >= cx, top: py < cy, bottom: py >= cy }
    }
}

struct Resize { id: WindowId, edges: Edges, start: Rect, px0: f32, py0: f32 }

pub const MIN_W: f32 = 120.0;
pub const MIN_H: f32 = 80.0;
/// Lebar area tarik di tepi jendela (px) dan jarak snap ke tepi layar.
pub const BORDER: f32 = 6.0;
pub const SNAP_EDGE: f32 = 8.0;

pub struct WindowManager {
    windows: Vec<Window>, // urutan z: terakhir = paling atas
    focus: Option<WindowId>,
    pub workspace: usize,
    /// Monitor (urutan = tata letak kiri ke kanan); indeks 0 = utama. Tiap monitor punya area kerja sendiri.
    monitors: Vec<Monitor>,
    cfg: Config,
    anim: AnimationProfile,
    next: u64,
    drag: Option<Drag>,
    resize: Option<Resize>,
    ws_anim: Option<WsAnim>,
}

impl WindowManager {
    /// `work_area` = monitor tunggal awal; backend memanggil `set_monitors` bila ada lebih dari satu.
    pub fn new(cfg: Config, work_area: Rect) -> Self {
        let anim = cfg.anim();
        WindowManager { windows: Vec::new(), focus: None, workspace: 0, monitors: vec![Monitor::single(work_area)], cfg, anim, next: 1, drag: None, resize: None, ws_anim: None }
    }

    /// Ganti konfigurasi (mis. user ganti look): animasi langsung mengikuti.
    pub fn set_config(&mut self, cfg: Config) { self.anim = cfg.anim(); self.cfg = cfg; }
    pub fn windows(&self) -> &[Window] { &self.windows }

    // ---------- multi-monitor ----------
    /// Area kerja monitor utama (kompatibilitas).
    pub fn work_area(&self) -> Rect { self.monitors[0].work }
    pub fn monitors(&self) -> &[Monitor] { &self.monitors }

    /// Indeks monitor yang berisi titik; di luar semua monitor -> yang terdekat.
    pub fn monitor_index_at(&self, x: f32, y: f32) -> usize {
        if let Some(i) = self.monitors.iter().position(|m| m.full.contains(x, y)) { return i; }
        let mut best = (0usize, f32::MAX);
        for (i, m) in self.monitors.iter().enumerate() {
            let d = dist2(&m.full, x, y);
            if d < best.1 { best = (i, d); }
        }
        best.0
    }
    fn monitor_of_rect(&self, r: &Rect) -> usize { let (cx, cy) = r.center(); self.monitor_index_at(cx, cy) }
    /// Area kerja monitor di bawah titik.
    pub fn work_area_at(&self, x: f32, y: f32) -> Rect { self.monitors[self.monitor_index_at(x, y)].work }
    /// Indeks monitor tempat jendela berada.
    pub fn monitor_of(&self, id: WindowId) -> Option<usize> { self.windows.iter().find(|w| w.id == id).map(|w| self.monitor_of_rect(&w.rect)) }

    /// Sisi monitor `i` yang berbatasan dengan monitor lain (di sana tidak ada snap tepi, supaya kursor bisa lewat).
    fn neighbors(&self, i: usize) -> Edges {
        let a = self.monitors[i].full;
        let mut e = Edges::default();
        let ov_y = |b: &Rect| b.y < a.y + a.h && b.y + b.h > a.y;
        let ov_x = |b: &Rect| b.x < a.x + a.w && b.x + b.w > a.x;
        for (j, m) in self.monitors.iter().enumerate() {
            if j == i { continue; }
            let b = m.full;
            if ov_y(&b) && (b.x + b.w - a.x).abs() <= 2.0 { e.left = true; }
            if ov_y(&b) && (b.x - (a.x + a.w)).abs() <= 2.0 { e.right = true; }
            if ov_x(&b) && (b.y + b.h - a.y).abs() <= 2.0 { e.top = true; }
            if ov_x(&b) && (b.y - (a.y + a.h)).abs() <= 2.0 { e.bottom = true; }
        }
        e
    }

    /// Ganti daftar monitor (hotplug, panel berubah). Jendela yang ter-snap/maximize dihitung ulang pada monitornya,
    /// jendela yang monitornya hilang dipindah ke monitor terdekat. Daftar kosong diabaikan.
    pub fn set_monitors(&mut self, mons: Vec<Monitor>) {
        if mons.is_empty() { return; }
        self.monitors = mons.clone();
        let inside = |r: &Rect| { let (cx, cy) = r.center(); mons.iter().any(|m| m.full.contains(cx, cy)) };
        let nearest = |r: &Rect| -> usize {
            let (cx, cy) = r.center();
            let mut best = (0usize, f32::MAX);
            for (i, m) in mons.iter().enumerate() { let d = dist2(&m.full, cx, cy); if d < best.1 { best = (i, d); } }
            best.0
        };
        for w in self.windows.iter_mut() {
            let mi = if inside(&w.rect) { let (cx, cy) = w.rect.center(); mons.iter().position(|m| m.full.contains(cx, cy)).unwrap_or(0) } else { nearest(&w.rect) };
            let area = mons[mi].work;
            if let Some(z) = w.snap { w.rect = zone_in(area, z); }
            else if !inside(&w.rect) { w.rect = fit_into(w.rect, area); }
            if let Some(r) = w.restore { if !inside(&r) { w.restore = Some(fit_into(r, area)); } }
        }
    }

    /// Pindahkan jendela ke monitor sebelah (`dir` = -1 kiri, +1 kanan). Zona snap/maximize dipertahankan di monitor baru.
    pub fn move_to_monitor(&mut self, id: WindowId, dir: i32) -> bool {
        let Some(cur) = self.monitor_of(id) else { return false };
        let n = self.monitors.len() as i32;
        let to = cur as i32 + dir;
        if to < 0 || to >= n { return false; }
        let (from_area, to_area) = (self.monitors[cur].work, self.monitors[to as usize].work);
        let wob = self.wobbly_enabled();
        let spring = self.anim.wobbly;
        let Some(w) = self.windows.iter_mut().find(|w| w.id == id) else { return false };
        let old = w.rect;
        match w.snap {
            Some(z) => {
                w.rect = zone_in(to_area, z);
                if let Some(r) = w.restore { w.restore = Some(fit_into(Rect { x: r.x - from_area.x + to_area.x, y: r.y - from_area.y + to_area.y, ..r }, to_area)); }
            }
            None => w.rect = fit_into(Rect { x: old.x - from_area.x + to_area.x, y: old.y - from_area.y + to_area.y, ..old }, to_area),
        }
        if wob && w.wobbly.is_none() { w.wobbly = Some(Wobbly::new(old.x, old.y, old.w, old.h, spring)); }
        true
    }
    pub fn focused(&self) -> Option<WindowId> { self.focus }

    /// (id, maximized, minimized) semua jendela di semua workspace, urut pembuatan (ikon panel tidak melompat saat fokus pindah).
    pub fn task_list(&self) -> Vec<(WindowId, bool, bool)> {
        let mut v: Vec<_> = self.windows.iter().filter(|w| w.phase != Phase::Closing).map(|w| (w.id, w.maximized, w.minimized)).collect();
        v.sort_by_key(|(id, _, _)| id.0);
        v
    }

    /// Klik di panel: pindah ke workspace jendela itu, pulihkan, angkat, dan fokuskan.
    pub fn activate(&mut self, id: WindowId) {
        let Some(ws) = self.windows.iter().find(|w| w.id == id && w.phase != Phase::Closing).map(|w| w.workspace) else { return };
        self.switch_workspace(ws);
        self.set_minimized(id, false);
        self.focus(id);
    }

    /// Ada animasi yang masih berjalan (buka/tutup, wobbly, minimize, geser workspace): backend DRM terus menggambar selama true.
    pub fn is_animating(&self) -> bool {
        self.ws_anim.is_some() || self.windows.iter().any(|w| w.phase != Phase::Idle || w.wobbly.is_some() || w.mini_anim.is_some())
    }

    fn wobbly_enabled(&self) -> bool { self.cfg.animations && self.cfg.wobbly && self.anim.wobbly_on }

    pub fn open(&mut self, rect: Rect) -> WindowId {
        let id = WindowId(self.next);
        self.next += 1;
        self.windows.push(Window { id, rect, workspace: self.workspace, maximized: false, minimized: false, snap: None, restore: None, phase: Phase::Opening, t: 0.0, wobbly: None, mini_anim: None });
        self.focus = Some(id);
        // Mode tablet: jendela baru langsung memenuhi area kerja (bisa di-restore lewat maximize/snap seperti biasa).
        if self.cfg.layout().auto_maximize { self.toggle_maximize(id); }
        id
    }

    pub fn close(&mut self, id: WindowId) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            if w.phase != Phase::Closing { w.phase = Phase::Closing; w.t = 0.0; }
        }
    }

    pub fn focus(&mut self, id: WindowId) {
        if let Some(i) = self.windows.iter().position(|w| w.id == id) {
            let w = self.windows.remove(i);
            self.windows.push(w);
            self.focus = Some(id);
        }
    }

    pub fn window_at(&self, x: f32, y: f32) -> Option<WindowId> {
        self.windows.iter().rev()
            .find(|w| w.workspace == self.workspace && !w.minimized && w.phase != Phase::Closing && w.rect.contains(x, y))
            .map(|w| w.id)
    }

    /// Minimize/restore. Beranimasi (menyusut ke panel/dock) bila animasi Minimize aktif; selain itu langsung.
    pub fn set_minimized(&mut self, id: WindowId, m: bool) {
        let on = self.cfg.anim_enabled(AnimKind::Minimize) && self.anim.minimize_ms > 0;
        match self.windows.iter_mut().find(|w| w.id == id) {
            Some(w) => {
                if w.minimized == m { return; }
                w.minimized = m;
                w.mini_anim = if on { Some((m, 0.0)) } else { None };
            }
            None => return,
        }
        if m {
            if self.focus == Some(id) { self.focus = self.next_focus_candidate(id); }
        } else { self.focus(id); }
    }

    fn next_focus_candidate(&self, except: WindowId) -> Option<WindowId> {
        self.windows.iter().rev()
            .find(|w| w.id != except && w.workspace == self.workspace && !w.minimized && w.phase != Phase::Closing)
            .map(|w| w.id)
    }

    /// Pulihkan jendela yang terakhir di-minimize di workspace aktif.
    pub fn restore_last_minimized(&mut self) {
        let ws = self.workspace;
        let id = self.windows.iter().rev().find(|w| w.workspace == ws && w.minimized && w.phase != Phase::Closing).map(|w| w.id);
        if let Some(id) = id { self.set_minimized(id, false); }
    }

    /// Pindahkan jendela ke workspace `n` (jendela hilang dari tampilan bila bukan workspace aktif).
    pub fn move_to_workspace(&mut self, id: WindowId, n: usize) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) { w.workspace = n; }
        if n != self.workspace && self.focus == Some(id) { self.focus = self.next_focus_candidate(id); }
    }

    pub fn toggle_maximize(&mut self, id: WindowId) {
        let wob = self.wobbly_enabled();
        let spring = self.anim.wobbly;
        let Some(mi) = self.monitor_of(id) else { return };
        let area = self.monitors[mi].work;
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            let old = w.rect;
            if w.maximized { w.rect = w.restore.take().unwrap_or(old); w.maximized = false; w.snap = None; }
            else { w.restore = Some(old); w.rect = area; w.maximized = true; w.snap = Some(SnapZone::Maximize); }
            if wob && w.wobbly.is_none() { w.wobbly = Some(Wobbly::new(old.x, old.y, old.w, old.h, spring)); }
        }
    }

    /// Mulai memindahkan jendela. Jika jendela sedang maximize/snap, ia dikembalikan ke ukuran
    /// semula dan menempel ke kursor (seperti Windows/DeX).
    pub fn begin_drag(&mut self, id: WindowId, px: f32, py: f32) {
        self.focus(id);
        let wob = self.wobbly_enabled();
        let spring = self.anim.wobbly;
        let mut grab = None;
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            if w.maximized {
                let old = w.rect;
                let r = w.restore.take().unwrap_or(Rect { x: old.x, y: old.y, w: old.w * 0.6, h: old.h * 0.6 });
                let frac = ((px - old.x) / old.w).clamp(0.0, 1.0);
                w.rect = Rect { x: px - r.w * frac, y: py - 10.0, w: r.w, h: r.h };
                w.maximized = false;
                w.snap = None;
                if wob && w.wobbly.is_none() { w.wobbly = Some(Wobbly::new(old.x, old.y, old.w, old.h, spring)); }
            }
            grab = Some((px - w.rect.x, py - w.rect.y));
        }
        if let Some((dx, dy)) = grab { self.drag = Some(Drag { id, grab_dx: dx, grab_dy: dy }); }
    }

    pub fn drag_to(&mut self, px: f32, py: f32) {
        let wob = self.wobbly_enabled();
        let spring = self.anim.wobbly;
        let Some(d) = &self.drag else { return };
        let (id, dx, dy) = (d.id, d.grab_dx, d.grab_dy);
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            if wob && w.wobbly.is_none() { w.wobbly = Some(Wobbly::new(w.rect.x, w.rect.y, w.rect.w, w.rect.h, spring)); }
            w.rect.x = px - dx;
            w.rect.y = py - dy;
        }
    }

    pub fn end_drag(&mut self) { self.drag = None; }

    /// Akhiri drag; bila kursor di tepi layar, jendela di-snap (atas = maximize, kiri/kanan = setengah layar).
    pub fn end_drag_at(&mut self, px: f32, py: f32) {
        if let Some(id) = self.drag.as_ref().map(|d| d.id) { self.snap_at(id, px, py); }
        self.drag = None;
    }

    /// Monitor + zona snap di bawah kursor (tepi atas = maximize, kiri/kanan = setengah, sudut = seperempat).
    /// Tepi yang berbatasan dengan monitor lain tidak memicu snap, jadi menyeberang antar monitor tidak ter-snap.
    pub fn zone_at_monitor(&self, px: f32, py: f32) -> Option<(usize, SnapZone)> {
        let inside = |m: &Monitor| px >= m.work.x && px < m.work.x + m.work.w && py >= m.work.y && py < m.work.y + m.work.h;
        // Prioritas: setengah-terbuka (tepat satu monitor); cadangan: batas kanan/bawah inklusif (kursor terjepit di tepi layar).
        let mi = self.monitors.iter().position(inside).or_else(|| {
            self.monitors.iter().position(|m| px >= m.work.x && px <= m.work.x + m.work.w && py >= m.work.y && py <= m.work.y + m.work.h)
        })?;
        let a = self.monitors[mi].work;
        let nb = self.neighbors(mi);
        let l = px <= a.x + SNAP_EDGE && !nb.left; let r = px >= a.x + a.w - SNAP_EDGE && !nb.right;
        let t = py <= a.y + SNAP_EDGE && !nb.top; let b = py >= a.y + a.h - SNAP_EDGE && !nb.bottom;
        let z = match (t, b, l, r) {
            (true, _, true, _) => SnapZone::TopLeft,
            (true, _, _, true) => SnapZone::TopRight,
            (_, true, true, _) => SnapZone::BottomLeft,
            (_, true, _, true) => SnapZone::BottomRight,
            (true, _, _, _) => SnapZone::Maximize,
            (_, _, true, _) => SnapZone::Left,
            (_, _, _, true) => SnapZone::Right,
            _ => return None,
        };
        Some((mi, z))
    }

    /// Zona snap di bawah kursor (tanpa indeks monitor).
    pub fn zone_at(&self, px: f32, py: f32) -> Option<SnapZone> { self.zone_at_monitor(px, py).map(|(_, z)| z) }

    /// Persegi zona pada monitor `mi`.
    pub fn zone_rect_on(&self, mi: usize, z: SnapZone) -> Rect { zone_in(self.monitors[mi.min(self.monitors.len() - 1)].work, z) }
    /// Persegi zona pada monitor utama (kompatibilitas).
    pub fn zone_rect(&self, z: SnapZone) -> Rect { self.zone_rect_on(0, z) }

    /// Snap ke zona di bawah kursor, pada monitor tempat kursor berada.
    pub fn snap_at(&mut self, id: WindowId, px: f32, py: f32) -> bool {
        match self.zone_at_monitor(px, py) { Some((mi, z)) => self.snap_on(id, mi, z), None => false }
    }

    /// Tempelkan jendela ke zona pada monitor tempat jendela berada (pintasan keyboard).
    pub fn snap_to(&mut self, id: WindowId, z: SnapZone) -> bool {
        match self.monitor_of(id) { Some(mi) => self.snap_on(id, mi, z), None => false }
    }

    /// Tempelkan jendela ke zona `z` pada monitor `mi`. Wobbly saat snap hanya bila animasi Snap aktif.
    pub fn snap_on(&mut self, id: WindowId, mi: usize, z: SnapZone) -> bool {
        let t = self.zone_rect_on(mi, z);
        let wob = self.wobbly_enabled() && self.cfg.anim_enabled(AnimKind::Snap);
        let spring = self.anim.wobbly;
        match self.windows.iter_mut().find(|w| w.id == id) {
            Some(w) => {
                let old = w.rect;
                if !w.maximized { w.restore = Some(old); }
                w.rect = t;
                w.maximized = true;
                w.snap = Some(z);
                if wob && w.wobbly.is_none() { w.wobbly = Some(Wobbly::new(old.x, old.y, old.w, old.h, spring)); }
                true
            }
            None => false,
        }
    }

    /// Jendela teratas yang tepinya (pita BORDER) berada di bawah titik; juga menangkap tepi luar jendela.
    pub fn edges_at(&self, px: f32, py: f32) -> Option<(WindowId, Edges)> {
        for w in self.windows.iter().rev().filter(|w| w.workspace == self.workspace && !w.minimized && w.phase != Phase::Closing) {
            let r = w.rect;
            let outer = Rect { x: r.x - BORDER, y: r.y - BORDER, w: r.w + 2.0 * BORDER, h: r.h + 2.0 * BORDER };
            if !outer.contains(px, py) { continue; }
            if w.maximized { return None; }
            let e = Edges { left: px < r.x + BORDER, right: px >= r.x + r.w - BORDER, top: py < r.y + BORDER, bottom: py >= r.y + r.h - BORDER };
            return if e.any() { Some((w.id, e)) } else { None };
        }
        None
    }

    pub fn begin_resize(&mut self, id: WindowId, edges: Edges, px: f32, py: f32) {
        self.focus(id);
        if let Some(w) = self.windows.iter().find(|w| w.id == id) {
            if !w.maximized { self.resize = Some(Resize { id, edges, start: w.rect, px0: px, py0: py }); }
        }
    }

    pub fn resize_to(&mut self, px: f32, py: f32) {
        let Some(r) = &self.resize else { return };
        let (id, e, s) = (r.id, r.edges, r.start);
        let (dx, dy) = (px - r.px0, py - r.py0);
        let (mut x, mut y, mut w, mut h) = (s.x, s.y, s.w, s.h);
        if e.right { w = s.w + dx; }
        if e.left { w = s.w - dx; x = s.x + dx; }
        if e.bottom { h = s.h + dy; }
        if e.top { h = s.h - dy; y = s.y + dy; }
        if w < MIN_W { if e.left { x = s.x + s.w - MIN_W; } w = MIN_W; }
        if h < MIN_H { if e.top { y = s.y + s.h - MIN_H; } h = MIN_H; }
        if let Some(win) = self.windows.iter_mut().find(|win| win.id == id) { win.rect = Rect { x, y, w, h }; }
    }

    pub fn end_resize(&mut self) { self.resize = None; }

    /// Pindah workspace; bila animasi Workspace aktif, isi workspace bergeser horizontal.
    pub fn switch_workspace(&mut self, n: usize) {
        if n == self.workspace { return; }
        let on = self.cfg.anim_enabled(AnimKind::Workspace) && self.anim.workspace_ms > 0;
        self.ws_anim = if on { Some(WsAnim { from: self.workspace, to: n, t: 0.0 }) } else { None };
        self.workspace = n;
    }

    pub fn rect_of(&self, id: WindowId) -> Option<Rect> { self.windows.iter().find(|w| w.id == id).map(|w| w.rect) }
    pub fn is_maximized(&self, id: WindowId) -> bool { self.windows.iter().find(|w| w.id == id).map(|w| w.maximized).unwrap_or(false) }

    /// Alt+Tab: jendela paling bawah di workspace aktif naik ke atas dan difokuskan.
    pub fn cycle_focus(&mut self) {
        let ws = self.workspace;
        let first = self.windows.iter().find(|w| w.workspace == ws && !w.minimized && w.phase != Phase::Closing).map(|w| w.id);
        if let Some(id) = first { self.focus(id); }
    }

    /// Alt+Shift+Tab: kebalikan `cycle_focus` (jendela teratas turun ke paling bawah).
    pub fn cycle_focus_back(&mut self) {
        let ws = self.workspace;
        let ok = |w: &Window| w.workspace == ws && !w.minimized && w.phase != Phase::Closing;
        let idxs: Vec<usize> = self.windows.iter().enumerate().filter(|(_, w)| ok(w)).map(|(i, _)| i).collect();
        if idxs.len() < 2 { return; }
        let (first, top) = (idxs[0], idxs[idxs.len() - 1]);
        let w = self.windows.remove(top);
        self.windows.insert(first, w);
        if let Some(id) = self.windows.iter().rev().find(|w| ok(w)).map(|w| w.id) { self.focus = Some(id); }
    }

    /// Majukan animasi. dt dalam detik.
    pub fn tick(&mut self, dt: f32) {
        let animations = self.cfg.anim_enabled(AnimKind::OpenClose);
        let open_ms = if animations { self.anim.open_ms as f32 } else { 0.0 };
        let close_ms = if animations { self.anim.close_ms as f32 } else { 0.0 };
        let mini_ms = self.anim.minimize_ms as f32;
        for w in self.windows.iter_mut() {
            if let Some((to_min, t)) = w.mini_anim {
                let t2 = t + dt * 1000.0;
                w.mini_anim = if t2 >= mini_ms { None } else { Some((to_min, t2)) };
            }
            w.t += dt * 1000.0;
            if w.phase == Phase::Opening && w.t >= open_ms { w.phase = Phase::Idle; w.t = 0.0; }
            let target = w.rect.corners();
            if let Some(wb) = w.wobbly.as_mut() {
                wb.step(target, dt);
                if wb.settled(target) { w.wobbly = None; }
            }
        }
        self.windows.retain(|w| !(w.phase == Phase::Closing && w.t >= close_ms));
        if let Some(a) = self.ws_anim.as_mut() { a.t += dt * 1000.0; }
        if self.ws_anim.as_ref().map(|a| a.t >= self.anim.workspace_ms as f32).unwrap_or(false) { self.ws_anim = None; }
        if let Some(f) = self.focus {
            if !self.windows.iter().any(|w| w.id == f) { self.focus = self.windows.last().map(|w| w.id); }
        }
    }

    /// Daftar jendela yang harus digambar (dari bawah ke atas): workspace aktif, ditambah workspace asal selama geser,
    /// dan jendela yang sedang beranimasi minimize/restore.
    pub fn visuals(&self) -> Vec<Visual> {
        let a = &self.anim;
        let lay = self.cfg.layout();
        let slide: Option<(usize, usize, f32)> = self.ws_anim.as_ref().map(|sl| {
            let raw = (sl.t / a.workspace_ms.max(1) as f32).clamp(0.0, 1.0);
            (sl.from, sl.to, a.easing.apply(raw).clamp(0.0, 1.0))
        });
        self.windows.iter()
            .filter(|w| match slide { Some((f, t, _)) => w.workspace == f || w.workspace == t, None => w.workspace == self.workspace })
            .filter(|w| !w.minimized || w.mini_anim.is_some())
            .map(|w| {
                // Tiap jendela memakai monitor tempat ia berada: titik minimize (panel/dock monitor itu), genie, dan lebar geser workspace.
                let out = self.monitors[self.monitor_of_rect(&w.rect)].work;
                // Titik tujuan minimize: panel/dock (bawah layar; atas bila panel di atas tanpa dock).
                let (tx, ty) = (out.x + out.w / 2.0, if lay.panel_top && !lay.dock { out.y } else { out.y + out.h });
                let dur = match w.phase { Phase::Opening => a.open_ms, Phase::Closing => a.close_ms, Phase::Idle => 0 } as f32;
                let raw = if !self.cfg.anim_enabled(AnimKind::OpenClose) || dur <= 0.0 { 1.0 } else { (w.t / dur).clamp(0.0, 1.0) };
                let p = match w.phase { Phase::Idle => 1.0, Phase::Opening => a.easing.apply(raw), Phase::Closing => 1.0 - a.easing.apply(raw) };
                let (from, genie) = match a.open_style {
                    OpenStyle::FadeScale { from } | OpenStyle::PopFromCenter { from } => (from, false),
                    OpenStyle::GenieToDock => (0.2, true),
                };
                let scale = from + (1.0 - from) * p;
                let mut opacity = p.clamp(0.0, 1.0);
                if w.phase == Phase::Idle && self.focus != Some(w.id) { opacity *= a.opacity_inactive; }
                let base = match &w.wobbly { Some(wb) => wb.pos, None => w.rect.corners() };
                let (ax, ay) = if genie { (out.x + out.w / 2.0, out.y + out.h) } else { w.rect.center() };
                let mut quad = base.map(|c| [ax + (c[0] - ax) * scale, ay + (c[1] - ay) * scale]);
                // Minimize/restore: sudut menyusut ke titik panel dan memudar (0 = normal, 1 = habis).
                let mp = match w.mini_anim {
                    Some((to_min, t)) => {
                        let e = a.easing.apply((t / a.minimize_ms.max(1) as f32).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                        if to_min { e } else { 1.0 - e }
                    }
                    None => 0.0,
                };
                if mp > 0.0 {
                    quad = quad.map(|c| [c[0] + (tx - c[0]) * mp * 0.92, c[1] + (ty - c[1]) * mp * 0.92]);
                    opacity *= 1.0 - mp;
                }
                // Pindah workspace: workspace tujuan masuk dari sisi, workspace asal keluar ke sisi sebaliknya.
                if let Some((f, t, e)) = slide {
                    let dir = if t > f { 1.0 } else { -1.0 };
                    let dx = if w.workspace == t { dir * out.w * (1.0 - e) } else { -dir * out.w * e };
                    quad = quad.map(|c| [c[0] + dx, c[1]]);
                }
                Visual { id: w.id, quad, opacity, blur: if self.cfg.translucency { a.blur_radius } else { 0 } }
            }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wm() -> WindowManager { WindowManager::new(Config::default(), Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 }) }
    fn r(x: f32, y: f32) -> Rect { Rect { x, y, w: 200.0, h: 100.0 } }

    #[test] fn panel_list_and_activate_across_workspaces() {
        let mut m = wm(); let a = m.open(r(0.0, 0.0)); let b = m.open(r(50.0, 10.0));
        m.focus(a);
        assert_eq!(m.task_list().iter().map(|t| t.0).collect::<Vec<_>>(), vec![a, b], "urutan tidak ikut fokus");
        m.set_minimized(a, true);
        assert!(m.task_list()[0].2);
        m.switch_workspace(2);
        m.activate(a);
        assert_eq!(m.focused(), Some(a));
        assert!(!m.task_list()[0].2);
        assert_eq!(m.window_at(10.0, 10.0), Some(a));
        m.close(a);
        assert_eq!(m.task_list().len(), 1);
    }
    #[test] fn open_animates_then_idle() {
        let mut m = wm(); m.open(r(0.0, 0.0));
        assert!(m.visuals()[0].opacity < 0.1);
        for _ in 0..60 { m.tick(1.0 / 60.0); }
        assert!((m.visuals()[0].opacity - 1.0).abs() < 0.001);
    }
    #[test] fn close_removes_window() {
        let mut m = wm(); let id = m.open(r(0.0, 0.0));
        for _ in 0..60 { m.tick(1.0 / 60.0); }
        m.close(id);
        for _ in 0..60 { m.tick(1.0 / 60.0); }
        assert!(m.windows().is_empty() && m.focused().is_none());
    }
    #[test] fn topmost_hit() {
        let mut m = wm(); let a = m.open(r(0.0, 0.0)); let b = m.open(r(50.0, 10.0));
        assert_eq!(m.window_at(60.0, 20.0), Some(b));
        m.focus(a);
        assert_eq!(m.window_at(60.0, 20.0), Some(a));
    }
    #[test] fn drag_wobbles_then_settles() {
        let mut m = wm(); let id = m.open(r(0.0, 0.0));
        for _ in 0..60 { m.tick(1.0 / 60.0); }
        m.begin_drag(id, 10.0, 10.0); m.drag_to(110.0, 60.0); m.end_drag();
        assert!(m.windows()[0].is_wobbling());
        assert!(m.visuals()[0].quad[0][0] < 100.0); // masih tertinggal
        for _ in 0..600 { m.tick(1.0 / 60.0); }
        assert!(!m.windows()[0].is_wobbling());
        let q = m.visuals()[0].quad;
        assert!((q[0][0] - 100.0).abs() < 0.5 && (q[0][1] - 50.0).abs() < 0.5);
    }
    #[test] fn no_wobbly_on_win10() {
        let mut c = Config::default(); c.look = Look::Windows10;
        let mut m = WindowManager::new(c, Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 });
        let id = m.open(r(0.0, 0.0)); m.begin_drag(id, 5.0, 5.0); m.drag_to(50.0, 50.0);
        assert!(!m.windows()[0].is_wobbling());
    }
    #[test] fn tablet_opens_windows_maximized_and_restores() {
        let mut c = Config::default(); c.look = Look::Tablet;
        let mut m = WindowManager::new(c, Rect { x: 0.0, y: 0.0, w: 1280.0, h: 680.0 });
        let id = m.open(r(30.0, 40.0));
        assert!(m.is_maximized(id));
        assert_eq!(m.windows()[0].rect.w, 1280.0);
        m.toggle_maximize(id);
        assert!(!m.is_maximized(id) && m.windows()[0].rect.x == 30.0);
        let mut w = wm(); let id = w.open(r(30.0, 40.0)); // tampilan lain: tidak otomatis maximize
        assert!(!w.is_maximized(id));
    }
    #[test] fn maximize_restore() {
        let mut m = wm(); let id = m.open(r(30.0, 40.0));
        m.toggle_maximize(id); assert_eq!(m.windows()[0].rect.w, 1280.0);
        m.toggle_maximize(id); assert_eq!(m.windows()[0].rect.x, 30.0);
    }
    #[test] fn animations_off_is_instant() {
        let mut c = Config::default(); c.animations = false;
        let mut m = WindowManager::new(c, Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 });
        let id = m.open(r(0.0, 0.0)); m.tick(0.001);
        assert!((m.visuals()[0].opacity - 1.0).abs() < 0.001);
        m.close(id); m.tick(0.001); assert!(m.windows().is_empty());
    }

    #[test] fn snap_left_then_drag_out_restores() {
        let mut m = wm(); let id = m.open(r(300.0, 200.0));
        m.begin_drag(id, 310.0, 210.0); m.drag_to(2.0, 300.0); m.end_drag_at(2.0, 300.0);
        assert!(m.is_maximized(id));
        let rc = m.rect_of(id).unwrap();
        assert_eq!((rc.x, rc.w, rc.h), (0.0, 640.0, 720.0));
        m.begin_drag(id, 100.0, 50.0);
        assert!(!m.is_maximized(id));
        assert_eq!(m.rect_of(id).unwrap().w, 200.0); // ukuran semula
    }
    #[test] fn snap_top_maximizes_right_half() {
        let mut m = wm(); let id = m.open(r(300.0, 200.0));
        assert!(m.snap_at(id, 500.0, 0.0)); assert_eq!(m.rect_of(id).unwrap().w, 1280.0);
        let mut m = wm(); let id = m.open(r(300.0, 200.0));
        assert!(m.snap_at(id, 1279.0, 300.0)); assert_eq!(m.rect_of(id).unwrap().x, 640.0);
        assert!(!m.snap_at(id, 500.0, 300.0));
    }
    #[test] fn resize_corner_and_min_size() {
        let mut m = wm(); let id = m.open(Rect { x: 100.0, y: 100.0, w: 200.0, h: 100.0 });
        let e = Edges { right: true, bottom: true, ..Edges::default() };
        m.begin_resize(id, e, 300.0, 200.0); m.resize_to(350.0, 230.0);
        let rc = m.rect_of(id).unwrap(); assert_eq!((rc.w, rc.h), (250.0, 130.0));
        m.resize_to(0.0, 0.0);
        let rc = m.rect_of(id).unwrap(); assert_eq!((rc.w, rc.h), (MIN_W, MIN_H));
        m.end_resize();
        // sisi kiri: kanan tetap di tempat
        let e = Edges { left: true, ..Edges::default() };
        m.begin_resize(id, e, 100.0, 150.0); m.resize_to(50.0, 150.0);
        let rc = m.rect_of(id).unwrap(); assert_eq!((rc.x, rc.x + rc.w), (50.0, 100.0 + MIN_W));
    }
    #[test] fn edges_detection() {
        let mut m = wm(); m.open(Rect { x: 100.0, y: 100.0, w: 200.0, h: 100.0 });
        assert!(m.edges_at(200.0, 150.0).is_none());                 // tengah
        let (_, e) = m.edges_at(299.0, 199.0).unwrap(); assert!(e.right && e.bottom && !e.left);
        let (_, e) = m.edges_at(97.0, 150.0).unwrap(); assert!(e.left);   // tepi luar
        assert!(m.edges_at(50.0, 50.0).is_none());
    }
    #[test] fn minimize_animates_then_hides_and_restores() {
        let mut m = wm(); let id = m.open(r(100.0, 100.0)); m.tick(1.0);
        m.set_minimized(id, true);
        assert_eq!(m.visuals().len(), 1);
        m.tick(0.1);
        let op = m.visuals()[0].opacity; assert!(op < 1.0, "memudar saat menyusut");
        m.tick(1.0); assert!(m.visuals().is_empty());
        m.set_minimized(id, false); m.tick(0.05);
        assert_eq!(m.visuals().len(), 1); assert_eq!(m.focused(), Some(id));
        m.tick(1.0); assert!((m.visuals()[0].opacity - 1.0).abs() < 0.001);
    }
    #[test] fn minimize_instant_when_item_animation_off() {
        let mut c = Config::default(); c.set_anim_on(AnimKind::Minimize, false);
        let mut m = WindowManager::new(c, Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 });
        let id = m.open(r(100.0, 100.0)); m.tick(1.0);
        m.set_minimized(id, true); assert!(m.visuals().is_empty());
    }
    #[test] fn minimize_moves_focus_to_next_window() {
        let mut m = wm(); let a = m.open(r(0.0, 0.0)); let b = m.open(r(300.0, 0.0));
        m.set_minimized(b, true); assert_eq!(m.focused(), Some(a));
        m.restore_last_minimized(); assert_eq!(m.focused(), Some(b));
    }
    #[test] fn workspace_switch_slides() {
        let mut m = wm(); let _id = m.open(r(0.0, 0.0)); m.tick(1.0);
        m.switch_workspace(1); m.tick(0.1);
        assert!(m.visuals()[0].quad[0][0] < 0.0, "jendela workspace lama keluar ke kiri");
        m.tick(1.0); assert!(m.visuals().is_empty());
        let mut c = Config::default(); c.set_anim_on(AnimKind::Workspace, false);
        let mut m = WindowManager::new(c, Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 });
        m.open(r(0.0, 0.0)); m.tick(1.0); m.switch_workspace(1); assert!(m.visuals().is_empty(), "tanpa animasi: langsung");
    }
    #[test] fn move_window_to_workspace() {
        let mut m = wm(); let id = m.open(r(0.0, 0.0));
        m.move_to_workspace(id, 1);
        assert!(m.window_at(10.0, 10.0).is_none() && m.focused() != Some(id));
        m.switch_workspace(1); m.tick(1.0);
        assert_eq!(m.window_at(10.0, 10.0), Some(id));
    }
    #[test] fn snap_corners_and_keyboard_zones() {
        let mut m = wm(); let id = m.open(r(300.0, 200.0));
        assert!(m.snap_at(id, 1.0, 1.0)); let rc = m.rect_of(id).unwrap(); assert_eq!((rc.x, rc.y, rc.w, rc.h), (0.0, 0.0, 640.0, 360.0));
        assert!(m.snap_at(id, 1279.0, 719.0)); let rc = m.rect_of(id).unwrap(); assert_eq!((rc.x, rc.y), (640.0, 360.0));
        assert!(m.snap_to(id, SnapZone::Left)); assert_eq!(m.rect_of(id).unwrap().w, 640.0);
        assert!(m.is_maximized(id));
    }
    #[test] fn cycle_focus_back_reverses_cycle() {
        let mut m = wm(); let a = m.open(r(0.0, 0.0)); let _b = m.open(r(300.0, 0.0)); let c = m.open(r(600.0, 0.0));
        m.cycle_focus(); assert_eq!(m.focused(), Some(a));
        m.cycle_focus_back(); assert_eq!(m.focused(), Some(c));
    }
    #[test] fn is_animating_follows_open_and_settles() {
        let mut m = wm();
        assert!(!m.is_animating());
        m.open(r(10.0, 10.0));
        assert!(m.is_animating()); // animasi buka berjalan
        for _ in 0..120 { m.tick(1.0 / 60.0); }
        assert!(!m.is_animating());
    }
    #[test] fn no_snap_outside_work_area() {
        let m = wm();
        assert!(m.zone_at(1300.0, 300.0).is_none()); // monitor kedua di kanan
        assert!(m.zone_at(1279.0, 300.0).is_some());
    }

    // ---------- multi-monitor ----------
    /// Dua monitor: kiri 1920x1080 (panel 40px di bawah), kanan 1280x720 di x=1920 (panel 30px di atas).
    fn wm2() -> WindowManager {
        let mut m = WindowManager::new(Config::default(), Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 });
        m.set_monitors(vec![
            Monitor { full: Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 }, work: Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1040.0 } },
            Monitor { full: Rect { x: 1920.0, y: 0.0, w: 1280.0, h: 720.0 }, work: Rect { x: 1920.0, y: 30.0, w: 1280.0, h: 690.0 } },
        ]);
        m
    }
    #[test] fn maximize_uses_monitor_under_window() {
        let mut m = wm2();
        let a = m.open(r(100.0, 100.0)); m.toggle_maximize(a);
        assert_eq!(m.rect_of(a).unwrap(), Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1040.0 });
        let b = m.open(r(2100.0, 200.0)); m.toggle_maximize(b);
        assert_eq!(m.rect_of(b).unwrap(), Rect { x: 1920.0, y: 30.0, w: 1280.0, h: 690.0 });
        m.toggle_maximize(b);
        assert_eq!(m.rect_of(b).unwrap().x, 2100.0); // restore ke posisi semula di monitor kedua
        assert!(m.snap_to(b, SnapZone::Left));
        assert_eq!(m.rect_of(b).unwrap(), Rect { x: 1920.0, y: 30.0, w: 640.0, h: 690.0 });
    }
    #[test] fn snap_by_mouse_on_second_monitor() {
        let mut m = wm2(); let id = m.open(r(2100.0, 200.0));
        assert!(m.snap_at(id, 3199.0, 300.0)); // tepi kanan luar monitor 2
        assert_eq!(m.rect_of(id).unwrap(), Rect { x: 2560.0, y: 30.0, w: 640.0, h: 690.0 });
        assert!(m.snap_at(id, 2500.0, 31.0)); // tepi atas area kerja monitor 2 = maximize
        assert_eq!(m.rect_of(id).unwrap().w, 1280.0);
        assert!(m.snap_at(id, 3199.0, 719.0)); // sudut kanan-bawah
        assert_eq!(m.rect_of(id).unwrap(), Rect { x: 2560.0, y: 375.0, w: 640.0, h: 345.0 });
    }
    #[test] fn no_snap_on_shared_monitor_boundary() {
        let m = wm2();
        assert!(m.zone_at(1919.0, 500.0).is_none(), "tepi kanan monitor 1 berbatasan dengan monitor 2");
        assert!(m.zone_at(1921.0, 500.0).is_none(), "tepi kiri monitor 2 berbatasan dengan monitor 1");
        assert_eq!(m.zone_at(1.0, 500.0), Some(SnapZone::Left));
        assert_eq!(m.zone_at(3199.0, 500.0), Some(SnapZone::Right));
        assert!(m.zone_at(1000.0, 1045.0).is_none(), "di atas panel: bukan area kerja");
    }
    #[test] fn drag_across_monitors_keeps_size() {
        let mut m = wm2(); let id = m.open(r(1800.0, 200.0));
        m.begin_drag(id, 1850.0, 210.0); m.drag_to(2300.0, 260.0); m.end_drag_at(2300.0, 260.0);
        assert_eq!(m.monitor_of(id), Some(1));
        assert!(!m.is_maximized(id));
        assert_eq!(m.rect_of(id).unwrap().w, 200.0);
    }
    #[test] fn unplugging_monitor_moves_windows_and_refits_snaps() {
        let mut m = wm2();
        let free = m.open(r(2800.0, 400.0));
        let snapped = m.open(r(2100.0, 200.0)); m.snap_to(snapped, SnapZone::Right);
        m.set_monitors(vec![Monitor::single(Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 })]);
        let f = m.rect_of(free).unwrap();
        assert!(f.x >= 0.0 && f.x + f.w <= 1920.0 && f.y + f.h <= 1080.0, "jendela bebas harus pulih ke layar sisa: {f:?}");
        assert_eq!(m.rect_of(snapped).unwrap(), Rect { x: 960.0, y: 0.0, w: 960.0, h: 1080.0 });
        let restore_back = m.work_area(); assert_eq!(restore_back.w, 1920.0);
    }
    #[test] fn panel_change_refits_maximized_window() {
        let mut m = wm();
        let id = m.open(r(50.0, 50.0)); m.toggle_maximize(id);
        m.set_monitors(vec![Monitor { full: Rect { x: 0.0, y: 0.0, w: 1280.0, h: 720.0 }, work: Rect { x: 0.0, y: 0.0, w: 1280.0, h: 680.0 } }]);
        assert_eq!(m.rect_of(id).unwrap().h, 680.0);
        m.toggle_maximize(id);
        assert_eq!(m.rect_of(id).unwrap().x, 50.0);
    }
    #[test] fn move_to_monitor_keeps_zone() {
        let mut m = wm2(); let id = m.open(r(100.0, 100.0));
        m.snap_to(id, SnapZone::Left);
        assert!(m.move_to_monitor(id, 1));
        assert_eq!(m.monitor_of(id), Some(1));
        assert_eq!(m.rect_of(id).unwrap(), Rect { x: 1920.0, y: 30.0, w: 640.0, h: 690.0 });
        assert!(!m.move_to_monitor(id, 1), "tidak ada monitor lagi di kanan");
        assert!(m.move_to_monitor(id, -1));
        assert_eq!(m.rect_of(id).unwrap(), Rect { x: 0.0, y: 0.0, w: 960.0, h: 1040.0 });
        // jendela bebas: posisi relatif dijaga, tetap di dalam monitor
        let f = m.open(r(1700.0, 900.0));
        assert!(m.move_to_monitor(f, 1));
        let rc = m.rect_of(f).unwrap();
        assert!(rc.x >= 1920.0 && rc.y + rc.h <= 720.0 && rc.x + rc.w <= 3200.0, "{rc:?}");
    }
    #[test] fn minimize_target_follows_monitor_panel() {
        let mut m = wm2(); let id = m.open(r(2400.0, 300.0)); m.tick(1.0);
        m.set_minimized(id, true); m.tick(0.05);
        let q = m.visuals()[0].quad;
        // jendela monitor 2 menyusut menuju x tengah monitor 2, bukan monitor 1
        assert!(q[0][0] > 1920.0, "{q:?}");
    }
}
