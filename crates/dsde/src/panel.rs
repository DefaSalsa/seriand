//! Model panel/taskbar/dock per tampilan. Kembalian berupa posisi item; GTK4 hanya menggambar.
use seriand_core::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Item { Start, Pinned(String), Task(String), Emoji, Tray, Clock, AppMenu }

#[derive(Clone, Debug)]
pub struct Placed { pub item: Item, pub x: f32, pub w: f32 }

#[derive(Clone, Debug)]
pub struct PanelModel { pub look: Look, pub height: f32, pub margin: f32, pub bar: Vec<Placed>, pub top_bar: Option<Vec<Placed>> }

fn icon_size(look: Look) -> f32 { match look { Look::Windows10 => 40.0, Look::Windows11 => 44.0, Look::MacOs => 56.0, Look::SamsungDex => 44.0, Look::Tablet => 64.0 } }
fn bar_height(look: Look) -> f32 { match look { Look::Windows10 => 40.0, Look::Windows11 => 48.0, Look::MacOs => 68.0, Look::SamsungDex => 52.0, Look::Tablet => 88.0 } }

pub fn build(look: Look, screen_w: f32, pinned: &[String], tasks: &[String]) -> PanelModel { build_with(look, look.layout(), screen_w, pinned, tasks) }

/// Seperti `build`, tetapi dengan tata letak eksplisit (preset + kustomisasi: `Config::layout()`).
pub fn build_with(look: Look, l: Layout, screen_w: f32, pinned: &[String], tasks: &[String]) -> PanelModel {
    let icon = icon_size(look);
    let margin = match l.panel { PanelPos::BottomFloating => 8.0, PanelPos::BottomFull => 0.0 };

    let mut left: Vec<Item> = Vec::new();
    if l.start_menu { left.push(Item::Start); }
    left.extend(pinned.iter().cloned().map(Item::Pinned));
    for t in tasks { if !pinned.contains(t) { left.push(Item::Task(t.clone())); } }

    let total = icon * left.len() as f32;
    let mut x = if l.centered_icons { (screen_w - total) / 2.0 } else { margin };
    let mut bar = Vec::new();
    for it in left { bar.push(Placed { item: it, x, w: icon }); x += icon; }

    if !l.dock { // dock macOS tidak punya tray/jam di bar bawah
        let mut right = vec![(Item::Emoji, icon * 0.9), (Item::Tray, icon * 1.5)];
        if !l.top_bar { right.push((Item::Clock, icon * 2.0)); }
        let mut rx = screen_w - margin;
        for (it, w) in right.into_iter().rev() { rx -= w; bar.push(Placed { item: it, x: rx, w }); }
    }

    let top_bar = if l.top_bar {
        let mut t = vec![Placed { item: Item::AppMenu, x: 16.0, w: 200.0 }];
        let mut rx = screen_w - 8.0;
        for (it, w) in [(Item::Clock, 90.0), (Item::Tray, 120.0), (Item::Emoji, 36.0)] { rx -= w; t.push(Placed { item: it, x: rx, w }); }
        Some(t)
    } else { None };

    PanelModel { look, height: bar_height(look), margin, bar, top_bar }
}

/// Model panel dari konfigurasi: susunan kustom (jika ada) menentukan wilayah dan urutan item; selain itu bawaan tampilan.
pub fn build_cfg(cfg: &Config, screen_w: f32, pinned: &[String], tasks: &[String]) -> PanelModel {
    let l = cfg.layout();
    let mut m = build_with(cfg.look, l, screen_w, pinned, tasks);
    if !cfg.panel_is_custom() { return m; }
    let plan = cfg.panel_plan();
    let icon = icon_size(cfg.look);
    let margin = match l.panel { PanelPos::BottomFloating => 8.0, PanelPos::BottomFull => 0.0 };
    // (item, lebar) per ikon, per wilayah
    let expand = |it: PanelItem| -> Vec<(Item, f32)> {
        match it {
            PanelItem::Start => vec![(Item::Start, icon)],
            PanelItem::Pinned => pinned.iter().cloned().map(|a| (Item::Pinned(a), icon)).collect(),
            PanelItem::Tasks => tasks.iter().filter(|t| !pinned.contains(t)).cloned().map(|t| (Item::Task(t), icon)).collect(),
            PanelItem::Emoji => vec![(Item::Emoji, icon * 0.9)],
            PanelItem::Tray => vec![(Item::Tray, icon * 1.5)],
            PanelItem::Clock => vec![(Item::Clock, icon * 2.0)],
        }
    };
    let mut bar = Vec::new();
    for r in Region::ALL {
        let group: Vec<(Item, f32)> = plan.list(r).into_iter().flat_map(|i| expand(i)).collect();
        let total: f32 = group.iter().map(|(_, w)| *w).sum();
        let mut x = match r { Region::Left => margin, Region::Center => (screen_w - total) / 2.0, Region::Right => screen_w - margin - total };
        for (item, w) in group { bar.push(Placed { item, x, w }); x += w; }
    }
    m.bar = bar;
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pins() -> Vec<String> { vec!["a".into(), "b".into(), "c".into()] }
    fn find(m: &PanelModel, it: Item) -> Option<&Placed> { m.bar.iter().find(|p| p.item == it) }
    #[test] fn win10_start_left() {
        let m = build(Look::Windows10, 1000.0, &pins(), &[]);
        assert_eq!(m.bar[0].item, Item::Start); assert_eq!(m.bar[0].x, 0.0);
    }
    #[test] fn win11_centered_and_clock_right() {
        let m = build(Look::Windows11, 1000.0, &pins(), &[]);
        let s = find(&m, Item::Start).unwrap();
        let total = 44.0 * 4.0;
        assert!((s.x - (1000.0 - (s.x + total))).abs() < 0.01);
        let c = find(&m, Item::Clock).unwrap();
        assert!((c.x + c.w - 992.0).abs() < 0.01);
    }
    #[test] fn macos_dock_and_top_bar() {
        let m = build(Look::MacOs, 1000.0, &pins(), &["x".into()]);
        assert!(find(&m, Item::Start).is_none() && find(&m, Item::Tray).is_none());
        let t = m.top_bar.unwrap();
        let clock = t.iter().find(|p| p.item == Item::Clock).unwrap();
        assert!((clock.x + clock.w - 992.0).abs() < 0.01);
    }
    #[test] fn tablet_dock_with_drawer_button_and_status_bar() {
        let m = build(Look::Tablet, 1000.0, &pins(), &[]);
        assert_eq!(m.bar.iter().filter(|p| matches!(p.item, Item::Start | Item::Pinned(_))).count(), 4); // drawer + 3 tersemat
        assert!(find(&m, Item::Tray).is_none() && find(&m, Item::Clock).is_none(), "dock tanpa tray/jam");
        let s = find(&m, Item::Start).unwrap();
        let total = 64.0 * 4.0;
        assert!((s.x - (1000.0 - (s.x + total))).abs() < 0.01, "dock di tengah");
        assert!(m.height > 80.0);
        let t = m.top_bar.unwrap();
        assert!(t.iter().any(|p| p.item == Item::Clock) && t.iter().any(|p| p.item == Item::Tray));
    }
    #[test] fn emoji_button_left_of_tray_and_in_top_bar() {
        let m = build(Look::Windows10, 1000.0, &pins(), &[]);
        let (e, t) = (find(&m, Item::Emoji).unwrap(), find(&m, Item::Tray).unwrap());
        assert!(e.x + e.w <= t.x + 0.01, "tombol emoji di kiri tray");
        assert!(build(Look::MacOs, 1000.0, &pins(), &[]).top_bar.unwrap().iter().any(|p| p.item == Item::Emoji));
        let mut c = Config::default(); c.ovr_mut().panel = Some(PanelPlan::from_lists(&[], &[], &[PanelItem::Emoji]));
        assert!(find(&build_cfg(&c, 1000.0, &pins(), &[]), Item::Emoji).is_some());
    }
    #[test] fn pinned_not_duplicated() {
        let m = build(Look::SamsungDex, 1000.0, &pins(), &["a".into(), "z".into()]);
        assert_eq!(m.bar.iter().filter(|p| matches!(p.item, Item::Pinned(_) | Item::Task(_))).count(), 4);
    }
    #[test] fn custom_plan_places_items_freely() {
        let mut c = Config::default(); c.look = Look::Windows11;
        c.ovr_mut().panel = Some(PanelPlan::from_lists(&[PanelItem::Clock, PanelItem::Start], &[], &[PanelItem::Pinned]));
        let m = build_cfg(&c, 1000.0, &pins(), &[]);
        let clock = find(&m, Item::Clock).unwrap(); let start = find(&m, Item::Start).unwrap();
        assert_eq!(clock.x, 8.0); assert!((start.x - (8.0 + 44.0 * 2.0)).abs() < 0.01, "jam dulu, lalu Start");
        assert!(find(&m, Item::Tray).is_none(), "item yang tak ditempatkan disembunyikan");
        let last = m.bar.iter().filter(|p| matches!(p.item, Item::Pinned(_))).last().unwrap();
        assert!((last.x + last.w - 992.0).abs() < 0.01, "tersemat rata kanan");
    }
}
