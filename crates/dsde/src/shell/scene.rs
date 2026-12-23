//! Adegan panel: murni (tanpa Wayland/cairo). Menentukan permukaan, isi gambar, area klik, dan animasi.
use crate::{apps::App, panel::{self, Item}};
use seriand_core::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
}

pub type Rgba = (f32, f32, f32, f32);

#[derive(Clone, Debug)]
pub enum Draw {
    Round { r: Rect, radius: f32, color: Rgba },
    Text { x: f32, y: f32, size: f32, text: String, color: Rgba, center: bool, max_w: f32 },
    /// Ikon aplikasi; bila berkas PNG tak ada, petak warna berhuruf awal.
    Icon { r: Rect, icon: String, label: String },
}

/// Glif tombol pemilih emoji (font Noto Color Emoji; bila tak ada, kotak kosong, tombol tetap bisa diklik).
pub const EMOJI_GLYPH: &str = "\u{1F642}";

#[derive(Clone, Debug, PartialEq)]
pub enum Action { ToggleMenu, Launch(String), Task(u32), Settings, Emoji, CloseMenu }

#[derive(Clone, Debug, Default)]
pub struct Scene { pub draws: Vec<Draw>, pub hits: Vec<(Rect, Action)> }
impl Scene {
    pub fn hit(&self, x: f32, y: f32) -> Option<&Action> { self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| a) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task { pub id: u32, pub app_id: String, pub title: String, pub active: bool }

pub struct Data<'a> { pub apps: &'a [App], pub pinned: &'a [String], pub tasks: &'a [Task], pub clock: &'a str, pub status: &'a str, pub dark: bool }

pub struct Palette { pub bar: Rgba, pub menu: Rgba, pub fg: Rgba, pub hover: Rgba, pub accent: Rgba }

/// Opasitas mengikuti saklar translucency dan `chrome_alpha` tampilan.
pub fn palette(cfg: &Config, dark: bool) -> Palette {
    let a = if cfg.translucency { cfg.anim().chrome_alpha } else { 1.0 };
    let ac = cfg.accent;
    let accent = (ac.0 as f32 / 255.0, ac.1 as f32 / 255.0, ac.2 as f32 / 255.0, 1.0);
    let dark = match cfg.theme { ThemeMode::Dark => true, ThemeMode::Light => false, ThemeMode::Auto => dark };
    if dark { Palette { bar: (0.125, 0.129, 0.141, a), menu: (0.17, 0.176, 0.19, a.max(0.92)), fg: (0.95, 0.95, 0.96, 1.0), hover: (1.0, 1.0, 1.0, 0.12), accent } }
    else { Palette { bar: (0.95, 0.95, 0.95, a), menu: (0.98, 0.98, 0.98, a.max(0.92)), fg: (0.10, 0.10, 0.10, 1.0), hover: (0.0, 0.0, 0.0, 0.08), accent } }
}

/// Geometri satu bilah (satu layer surface).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarGeom { pub top: bool, pub height: u32, pub main: bool }

/// Ruang di atas ikon dock untuk pembesaran ala macOS.
pub const MAGNIFY_ROOM: u32 = 24;

fn magnifies(cfg: &Config) -> bool { cfg.look == Look::MacOs && cfg.layout().dock && cfg.animations }

pub fn bars(cfg: &Config) -> Vec<BarGeom> {
    let l = cfg.layout();
    let m = panel::build_cfg(cfg, 1920.0, &[], &[]);
    let mut v = Vec::new();
    if l.top_bar { v.push(BarGeom { top: true, height: l.panel_height.max(20), main: false }); }
    let mut h = match cfg.ovr().panel_height { Some(p) if !l.top_bar => p, _ => m.height as u32 };
    if matches!(l.panel, PanelPos::BottomFloating) { h += 8; }
    if magnifies(cfg) { h += MAGNIFY_ROOM; }
    // Bila sudah ada bilah atas, bilah utama (dock) selalu di bawah.
    v.push(BarGeom { top: l.panel_top && !l.top_bar, height: h, main: true });
    v
}

/// Tinggi yang dipesan dari jendela (ruang pembesaran dock tidak ikut).
pub fn exclusive_zone(cfg: &Config, g: BarGeom) -> i32 { (g.height - if g.main && magnifies(cfg) { MAGNIFY_ROOM } else { 0 }) as i32 }

fn app<'a>(d: &Data<'a>, id: &str) -> Option<&'a App> {
    let l = id.to_lowercase();
    d.apps.iter().find(|a| a.id == id).or_else(|| d.apps.iter().find(|a| a.id.to_lowercase().ends_with(&l)))
}

fn same_app(pin: &str, app_id: &str) -> bool {
    let (p, a) = (pin.to_lowercase(), app_id.to_lowercase());
    !a.is_empty() && (p == a || p.ends_with(&format!(".{a}")))
}

/// Isi bilah. `hover` = posisi penunjuk di permukaan ini; `zoom` 0..1 = kemajuan pembesaran dock.
pub fn bar_scene(cfg: &Config, d: &Data, g: BarGeom, width: f32, hover: Option<(f32, f32)>, zoom: f32) -> (Scene, Rect) {
    let pal = palette(cfg, d.dark);
    let l = cfg.layout();
    let mut s = Scene::default();
    let radius = l.corner_radius as f32;
    if !g.main {
        let r = Rect { x: 0.0, y: 0.0, w: width, h: g.height as f32 };
        s.draws.push(Draw::Round { r, radius: 0.0, color: pal.bar });
        let ty = r.h / 2.0;
        let menu = Rect { x: 8.0, y: 0.0, w: 110.0, h: r.h };
        if hover.is_some_and(|(x, y)| menu.contains(x, y)) { s.draws.push(Draw::Round { r: menu, radius: 6.0, color: pal.hover }); }
        s.draws.push(Draw::Text { x: 20.0, y: ty, size: 14.0, text: "Seriand".into(), color: pal.fg, center: false, max_w: 100.0 });
        s.hits.push((menu, Action::ToggleMenu));
        s.draws.push(Draw::Text { x: width - 52.0, y: ty, size: 14.0, text: d.clock.into(), color: pal.fg, center: true, max_w: 80.0 });
        s.draws.push(Draw::Text { x: width - 160.0, y: ty, size: 12.0, text: d.status.into(), color: pal.fg, center: true, max_w: 120.0 });
        let emoji = Rect { x: width - 262.0, y: 0.0, w: 36.0, h: r.h };
        if hover.is_some_and(|(x, y)| emoji.contains(x, y)) { s.draws.push(Draw::Round { r: emoji, radius: 6.0, color: pal.hover }); }
        s.draws.push(Draw::Text { x: emoji.x + 18.0, y: ty, size: 16.0, text: EMOJI_GLYPH.into(), color: pal.fg, center: true, max_w: 32.0 });
        s.hits.push((emoji, Action::Emoji));
        s.hits.push((Rect { x: width - 220.0, y: 0.0, w: 120.0, h: r.h }, Action::Settings));
        return (s, r);
    }
    // Jendela yang punya ikon tersemat menyatu dengan ikonnya.
    let loose: Vec<String> = d.tasks.iter().filter(|t| !d.pinned.iter().any(|p| same_app(p, &t.app_id))).map(|t| format!("#{}", t.id)).collect();
    let m = panel::build_cfg(cfg, width, d.pinned, &loose);
    let floating = matches!(l.panel, PanelPos::BottomFloating);
    let room = if magnifies(cfg) { MAGNIFY_ROOM as f32 } else { 0.0 };
    let gap = if floating { 8.0 } else { 0.0 };
    let h = g.height as f32 - room - gap;
    let y = if g.top { gap } else { room };
    let bg = if l.dock && !m.bar.is_empty() {
        let lo = m.bar.iter().map(|p| p.x).fold(f32::MAX, f32::min);
        let hi = m.bar.iter().map(|p| p.x + p.w).fold(0.0, f32::max);
        Rect { x: (lo - 10.0).max(0.0), y, w: (hi - lo + 20.0).min(width), h }
    } else { Rect { x: gap, y, w: width - gap * 2.0, h } };
    s.draws.push(Draw::Round { r: bg, radius: if floating { radius.max(8.0) } else { 0.0 }, color: pal.bar });

    for p in &m.bar {
        let cell = Rect { x: p.x, y, w: p.w, h };
        let hot = hover.is_some_and(|(x, hy)| cell.contains(x, hy));
        let mut side = (p.w.min(h) * 0.72).round();
        // Pembesaran dock: makin dekat penunjuk, makin besar (maks +35%).
        if magnifies(cfg) && !matches!(p.item, Item::Emoji | Item::Tray | Item::Clock) {
            if let Some((hx, _)) = hover {
                let near = (1.0 - (hx - (p.x + p.w / 2.0)).abs() / (p.w * 2.0)).max(0.0);
                side *= 1.0 + 0.35 * near * zoom;
            }
        } else if hot && !matches!(p.item, Item::Clock) {
            s.draws.push(Draw::Round { r: Rect { x: cell.x + 2.0, y: y + 3.0, w: p.w - 4.0, h: h - 6.0 }, radius: radius.min(10.0), color: pal.hover });
        }
        let bottom = y + h - (h - (p.w.min(h) * 0.72).round()) / 2.0;
        let ir = Rect { x: p.x + (p.w - side) / 2.0, y: bottom - side, w: side, h: side };
        match &p.item {
            Item::Start => {
                let q = side * 0.26;
                for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    s.draws.push(Draw::Round { r: Rect { x: ir.x + side * 0.22 + dx * (q + 2.0), y: ir.y + side * 0.22 + dy * (q + 2.0), w: q, h: q }, radius: 2.0, color: pal.accent });
                }
                s.hits.push((cell, Action::ToggleMenu));
            }
            Item::Pinned(id) | Item::Task(id) => {
                let task = match id.strip_prefix('#').and_then(|n| n.parse::<u32>().ok()) {
                    Some(n) => d.tasks.iter().find(|t| t.id == n),
                    None => d.tasks.iter().find(|t| same_app(id, &t.app_id)),
                };
                let key = if id.starts_with('#') { task.map(|t| t.app_id.clone()).unwrap_or_default() } else { id.clone() };
                let a = app(d, &key);
                let label = a.map(|a| a.name.clone()).or_else(|| task.map(|t| t.title.clone())).unwrap_or(key.clone());
                s.draws.push(Draw::Icon { r: ir, icon: a.map(|a| a.icon.clone()).unwrap_or(key.clone()), label });
                if let Some(t) = task {
                    let w = if t.active { side * 0.6 } else { 6.0 };
                    let uy = if g.top { y + 1.0 } else { y + h - 4.0 };
                    s.draws.push(Draw::Round { r: Rect { x: p.x + (p.w - w) / 2.0, y: uy, w, h: 3.0 }, radius: 1.5, color: pal.accent });
                }
                match (task, a) {
                    (Some(t), _) => s.hits.push((cell, Action::Task(t.id))),
                    (None, Some(a)) => s.hits.push((cell, Action::Launch(a.exec.clone()))),
                    _ => {}
                }
            }
            Item::Emoji => { s.draws.push(Draw::Text { x: p.x + p.w / 2.0, y: y + h / 2.0, size: 18.0, text: EMOJI_GLYPH.into(), color: pal.fg, center: true, max_w: p.w }); s.hits.push((cell, Action::Emoji)); }
            Item::Tray => { s.draws.push(Draw::Text { x: p.x + p.w / 2.0, y: y + h / 2.0, size: 11.0, text: d.status.into(), color: pal.fg, center: true, max_w: p.w }); s.hits.push((cell, Action::Settings)); }
            Item::Clock => s.draws.push(Draw::Text { x: p.x + p.w / 2.0, y: y + h / 2.0, size: 14.0, text: d.clock.into(), color: pal.fg, center: true, max_w: p.w }),
            Item::AppMenu => {}
        }
    }
    (s, bg)
}

/// Kotak menu aplikasi pada layar `sw` x `sh` (bentuk berbeda per tampilan).
pub fn menu_rect(cfg: &Config, sw: f32, sh: f32) -> Rect {
    let l = cfg.layout();
    let bs = bars(cfg);
    let top: f32 = bs.iter().filter(|b| b.top).map(|b| exclusive_zone(cfg, *b) as f32).sum();
    let bot: f32 = bs.iter().filter(|b| !b.top).map(|b| exclusive_zone(cfg, *b) as f32).sum();
    let at_bottom = |x: f32, w: f32, h: f32, gap: f32| {
        let h = h.min(sh - top - bot - gap * 2.0);
        let y = if l.panel_top && !l.top_bar { top + gap } else { sh - bot - h - gap };
        Rect { x: x.max(0.0), y, w: w.min(sw), h }
    };
    match cfg.look {
        Look::Windows10 => at_bottom(0.0, 320.0, 520.0, 0.0),
        Look::Windows11 => at_bottom((sw - 580.0) / 2.0, 580.0, 600.0, 8.0),
        Look::SamsungDex => at_bottom(8.0, 520.0, 480.0, 8.0),
        Look::MacOs => Rect { x: 8.0, y: top + 4.0, w: 280.0f32.min(sw), h: 440.0f32.min(sh - top - bot - 8.0) },
        Look::Tablet => Rect { x: 0.0, y: top, w: sw, h: sh - top - bot },
    }
}

/// Jumlah kolom, lebar sel, tinggi sel. 1 kolom = daftar.
fn grid(look: Look, w: f32) -> (usize, f32, f32) {
    let inner = w - 16.0;
    match look {
        Look::Windows10 | Look::MacOs => (1, inner, 40.0),
        Look::Windows11 => (5, inner / 5.0, 96.0),
        Look::SamsungDex => (4, inner / 4.0, 100.0),
        Look::Tablet => { let c = ((inner / 160.0) as usize).clamp(3, 8); (c, inner / c as f32, 140.0) }
    }
}

/// Baris gulir terbesar yang masih berguna.
pub fn max_scroll(cfg: &Config, napps: usize, r: Rect) -> usize {
    let (cols, _, ch) = grid(cfg.look, r.w);
    let visible = (((r.h - 16.0) / ch) as usize).max(1);
    napps.div_ceil(cols).saturating_sub(visible)
}

pub struct MenuAnim { pub dy: f32, pub scale: f32, pub alpha: f32 }

/// Gerak buka/tutup menu pada kemajuan `t` (0 = tertutup, 1 = terbuka), berbeda per tampilan.
pub fn menu_anim(cfg: &Config, t: f32) -> MenuAnim {
    let p = cfg.anim();
    let e = p.easing.apply(t);
    let a = t.clamp(0.0, 1.0);
    match (cfg.look, p.open_style) {
        (Look::Windows10, _) => MenuAnim { dy: (1.0 - e) * 48.0, scale: 1.0, alpha: a },
        (Look::Windows11, _) => MenuAnim { dy: (1.0 - e) * 120.0, scale: 1.0, alpha: a },
        (Look::Tablet, _) => MenuAnim { dy: (1.0 - e) * 200.0, scale: 1.0, alpha: a },
        (_, OpenStyle::PopFromCenter { from }) => MenuAnim { dy: 0.0, scale: from + (1.0 - from) * e, alpha: a },
        _ => MenuAnim { dy: (e - 1.0) * 24.0, scale: 0.9 + 0.1 * e, alpha: a },
    }
}

pub fn menu_scene(cfg: &Config, d: &Data, r: Rect, scroll: usize, hover: Option<(f32, f32)>) -> Scene {
    let pal = palette(cfg, d.dark);
    let mut s = Scene::default();
    let radius = if cfg.look == Look::Tablet { 0.0 } else { cfg.layout().corner_radius as f32 };
    s.draws.push(Draw::Round { r, radius, color: pal.menu });
    let (cols, cw, ch) = grid(cfg.look, r.w);
    for (i, a) in d.apps.iter().skip(scroll * cols).enumerate() {
        let c = Rect { x: r.x + 8.0 + (i % cols) as f32 * cw, y: r.y + 8.0 + (i / cols) as f32 * ch, w: cw, h: ch };
        if c.y + c.h > r.y + r.h - 4.0 { break; }
        if hover.is_some_and(|(x, y)| c.contains(x, y)) { s.draws.push(Draw::Round { r: c, radius: 6.0, color: pal.hover }); }
        if cols == 1 {
            s.draws.push(Draw::Icon { r: Rect { x: c.x + 8.0, y: c.y + 6.0, w: 28.0, h: 28.0 }, icon: a.icon.clone(), label: a.name.clone() });
            s.draws.push(Draw::Text { x: c.x + 48.0, y: c.y + ch / 2.0, size: 14.0, text: a.name.clone(), color: pal.fg, center: false, max_w: cw - 56.0 });
        } else {
            let side = if cfg.look == Look::Tablet { 72.0 } else { 48.0 };
            s.draws.push(Draw::Icon { r: Rect { x: c.x + (cw - side) / 2.0, y: c.y + 10.0, w: side, h: side }, icon: a.icon.clone(), label: a.name.clone() });
            s.draws.push(Draw::Text { x: c.x + cw / 2.0, y: c.y + side + 24.0, size: 12.0, text: a.name.clone(), color: pal.fg, center: true, max_w: cw - 8.0 });
        }
        s.hits.push((c, Action::Launch(a.exec.clone())));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apps() -> Vec<App> { (0..30).map(|i| App { id: format!("org.x.app{i}"), name: format!("App {i}"), exec: format!("app{i}"), icon: String::new(), categories: vec![] }).collect() }
    fn cfg(l: Look) -> Config { let mut c = Config::default(); c.look = l; c }
    fn data<'a>(a: &'a [App], p: &'a [String], t: &'a [Task]) -> Data<'a> { Data { apps: a, pinned: p, tasks: t, clock: "19:23", status: "LAN", dark: true } }

    #[test] fn bar_count_per_look() {
        for l in Look::ALL { assert_eq!(bars(&cfg(l)).len(), if l.layout().top_bar { 2 } else { 1 }, "{l:?}"); }
    }
    #[test] fn pinned_click_launches_then_focuses_running_window() {
        let a = apps(); let p = vec!["org.x.app1".to_string()];
        let c = cfg(Look::Windows10); let g = bars(&c)[0];
        let click = |t: &[Task]| { let (s, _) = bar_scene(&c, &data(&a, &p, t), g, 1280.0, None, 0.0); s.hit(60.0, 20.0).cloned() };
        assert_eq!(click(&[]), Some(Action::Launch("app1".into())));
        let t = [Task { id: 9, app_id: "app1".into(), title: "A".into(), active: true }];
        assert_eq!(click(&t), Some(Action::Task(9)));
    }
    #[test] fn dock_zone_excludes_magnify_room_and_respects_animation_switch() {
        let mut c = cfg(Look::MacOs);
        let g = *bars(&c).last().unwrap();
        assert_eq!(exclusive_zone(&c, g), g.height as i32 - MAGNIFY_ROOM as i32);
        c.animations = false;
        let g = *bars(&c).last().unwrap();
        assert_eq!(exclusive_zone(&c, g), g.height as i32);
    }
    #[test] fn menu_fits_screen_and_scrolls() {
        let a = apps();
        for l in Look::ALL {
            let c = cfg(l); let r = menu_rect(&c, 1024.0, 600.0);
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 1024.0 && r.y + r.h <= 600.0, "{l:?} {r:?}");
            let n = menu_scene(&c, &data(&a, &[], &[]), r, 0, None).hits.len();
            assert!(n > 0 && (n == a.len() || max_scroll(&c, a.len(), r) > 0), "{l:?}");
        }
    }
    #[test] fn menu_animation_ends_at_rest() {
        for l in Look::ALL { let m = menu_anim(&cfg(l), 1.0); assert!(m.dy.abs() < 1.5 && (m.scale - 1.0).abs() < 0.02 && m.alpha == 1.0, "{l:?}"); }
    }
    #[test] fn translucency_switch() {
        let mut c = cfg(Look::MacOs); assert!(palette(&c, true).bar.3 < 1.0);
        c.translucency = false; assert_eq!(palette(&c, true).bar.3, 1.0);
    }
}
