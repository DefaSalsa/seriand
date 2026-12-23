//! Seriand core: tampilan (look), animasi per-tampilan, wobbly window, tema, aksen, konfigurasi.
//! Hanya memakai std supaya ringan dan mudah dibangun.

use std::fmt;
pub mod gpu;
pub mod ime;
pub mod mem;
pub mod runtime;

// ---------- Tampilan ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look { Windows10, Windows11, MacOs, SamsungDex, Tablet }

impl Look {
    pub const ALL: [Look; 5] = [Look::Windows10, Look::Windows11, Look::MacOs, Look::SamsungDex, Look::Tablet];
    pub fn id(self) -> &'static str {
        match self { Look::Windows10 => "win10", Look::Windows11 => "win11", Look::MacOs => "macos", Look::SamsungDex => "dex", Look::Tablet => "tablet" }
    }
    pub fn from_id(s: &str) -> Option<Look> { Look::ALL.into_iter().find(|l| l.id() == s) }
    pub fn idx(self) -> usize { self as usize }

    pub fn layout(self) -> Layout {
        match self {
            Look::Windows10 => Layout { panel: PanelPos::BottomFull, centered_icons: false, start_menu: true, dock: false, corner_radius: 0, titlebar_buttons_left: false, top_bar: false, panel_top: false, panel_height: 40, title_height: 30, border: 1, auto_maximize: false },
            Look::Windows11 => Layout { panel: PanelPos::BottomFloating, centered_icons: true, start_menu: true, dock: false, corner_radius: 8, titlebar_buttons_left: false, top_bar: false, panel_top: false, panel_height: 48, title_height: 32, border: 1, auto_maximize: false },
            Look::MacOs => Layout { panel: PanelPos::BottomFloating, centered_icons: true, start_menu: false, dock: true, corner_radius: 10, titlebar_buttons_left: true, top_bar: true, panel_top: true, panel_height: 28, title_height: 28, border: 0, auto_maximize: false },
            Look::SamsungDex => Layout { panel: PanelPos::BottomFull, centered_icons: false, start_menu: true, dock: false, corner_radius: 12, titlebar_buttons_left: false, top_bar: false, panel_top: false, panel_height: 52, title_height: 34, border: 1, auto_maximize: false },
            // Tablet: bilah status tipis di atas, dock melayang besar di bawah (tombol drawer + ikon tersemat), sudut sangat bulat, bilah judul setinggi target sentuh.
            Look::Tablet => Layout { panel: PanelPos::BottomFloating, centered_icons: true, start_menu: true, dock: true, corner_radius: 20, titlebar_buttons_left: false, top_bar: true, panel_top: true, panel_height: 36, title_height: 44, border: 0, auto_maximize: true },
        }
    }

    /// Animasi berbeda untuk tiap tampilan.
    pub fn animations(self) -> AnimationProfile {
        match self {
            Look::Windows10 => AnimationProfile { open_ms: 150, close_ms: 120, minimize_ms: 180, workspace_ms: 200, easing: Easing::EaseOut, open_style: OpenStyle::FadeScale { from: 0.96 }, wobbly: Spring { stiffness: 220.0, damping: 22.0 }, wobbly_on: false, blur_radius: 0, opacity_inactive: 1.0, chrome_alpha: 1.0 },
            Look::Windows11 => AnimationProfile { open_ms: 220, close_ms: 160, minimize_ms: 260, workspace_ms: 280, easing: Easing::CubicBezier(0.16, 1.0, 0.3, 1.0), open_style: OpenStyle::FadeScale { from: 0.90 }, wobbly: Spring { stiffness: 180.0, damping: 20.0 }, wobbly_on: true, blur_radius: 24, opacity_inactive: 0.96, chrome_alpha: 0.82 },
            Look::MacOs => AnimationProfile { open_ms: 300, close_ms: 220, minimize_ms: 420, workspace_ms: 350, easing: Easing::Spring(Spring { stiffness: 170.0, damping: 18.0 }), open_style: OpenStyle::GenieToDock, wobbly: Spring { stiffness: 150.0, damping: 14.0 }, wobbly_on: true, blur_radius: 30, opacity_inactive: 0.94, chrome_alpha: 0.70 },
            Look::SamsungDex => AnimationProfile { open_ms: 240, close_ms: 180, minimize_ms: 240, workspace_ms: 260, easing: Easing::CubicBezier(0.25, 0.8, 0.25, 1.0), open_style: OpenStyle::PopFromCenter { from: 0.85 }, wobbly: Spring { stiffness: 200.0, damping: 19.0 }, wobbly_on: true, blur_radius: 18, opacity_inactive: 0.97, chrome_alpha: 0.86 },
            // Tablet: gerak panjang dan lembut ala geser jari; efek buka = muncul dari tengah; panel paling tembus pandang setelah macOS.
            Look::Tablet => AnimationProfile { open_ms: 280, close_ms: 200, minimize_ms: 320, workspace_ms: 320, easing: Easing::CubicBezier(0.2, 0.9, 0.2, 1.0), open_style: OpenStyle::PopFromCenter { from: 0.88 }, wobbly: Spring { stiffness: 150.0, damping: 18.0 }, wobbly_on: true, blur_radius: 28, opacity_inactive: 1.0, chrome_alpha: 0.78 },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum PanelPos { BottomFull, BottomFloating }

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub panel: PanelPos, pub centered_icons: bool, pub start_menu: bool, pub dock: bool,
    pub corner_radius: u32, pub titlebar_buttons_left: bool, pub top_bar: bool,
    pub panel_top: bool, pub panel_height: u32, pub title_height: u32, pub border: u32,
    /// Mode tablet: jendela baru langsung maximize (satu aplikasi satu layar). Bukan bagian timpaan pengguna.
    pub auto_maximize: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum OpenStyle { FadeScale { from: f32 }, PopFromCenter { from: f32 }, GenieToDock }

#[derive(Clone, Copy, Debug)]
pub struct AnimationProfile {
    pub open_ms: u32, pub close_ms: u32, pub minimize_ms: u32, pub workspace_ms: u32,
    pub easing: Easing, pub open_style: OpenStyle,
    pub wobbly: Spring, pub wobbly_on: bool,
    pub blur_radius: u32, pub opacity_inactive: f32,
    /// Opasitas bilah judul/panel saat translucency+blur aktif (1.0 = buram penuh). Beda tiap tampilan.
    pub chrome_alpha: f32,
}

impl AnimationProfile {
    /// Skala durasi dengan pengali `f` (<1 = lebih cepat). Pegas wobbly ikut mengencang/mengendur.
    pub fn scaled(mut self, f: f32) -> Self {
        let f = f.max(0.1);
        let ms = |n: u32| ((n as f32 * f).round() as u32).max(1);
        self.open_ms = ms(self.open_ms); self.close_ms = ms(self.close_ms);
        self.minimize_ms = ms(self.minimize_ms); self.workspace_ms = ms(self.workspace_ms);
        let k = 1.0 / f;
        self.wobbly.stiffness *= k;
        self.wobbly.damping *= k.sqrt();
        self
    }
}

/// Kecepatan animasi (pilihan di Pengaturan).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed { Fast, Normal, Slow }

impl Speed {
    pub const ALL: [Speed; 3] = [Speed::Fast, Speed::Normal, Speed::Slow];
    pub fn id(self) -> &'static str { match self { Speed::Fast => "cepat", Speed::Normal => "normal", Speed::Slow => "lambat" } }
    pub fn from_id(s: &str) -> Option<Speed> { Speed::ALL.into_iter().find(|x| x.id() == s) }
    /// Pengali durasi (lebih kecil = lebih cepat).
    pub fn factor(self) -> f32 { match self { Speed::Fast => 0.65, Speed::Normal => 1.0, Speed::Slow => 1.5 } }
}

// ---------- Easing & spring ----------
#[derive(Clone, Copy, Debug)]
pub struct Spring { pub stiffness: f32, pub damping: f32 }

#[derive(Clone, Copy, Debug)]
pub enum Easing { Linear, EaseOut, CubicBezier(f32, f32, f32, f32), Spring(Spring) }

impl Easing {
    /// t di [0,1] -> progres (spring boleh overshoot).
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseOut => 1.0 - (1.0 - t).powi(3),
            Easing::CubicBezier(x1, y1, x2, y2) => bezier(x1, y1, x2, y2, t),
            Easing::Spring(s) => {
                // respons spring analitik (underdamped), dinormalisasi ke durasi 1.0
                let w = s.stiffness.sqrt();
                let z = (s.damping / (2.0 * w)).min(0.999);
                let wd = w * (1.0 - z * z).sqrt();
                let tt = t * 1.0;
                1.0 - (-z * w * tt).exp() * ((wd * tt).cos() + (z * w / wd) * (wd * tt).sin())
            }
        }
    }
}

fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let f = |a: f32, b: f32, t: f32| 3.0 * (1.0 - t).powi(2) * t * a + 3.0 * (1.0 - t) * t * t * b + t.powi(3);
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if f(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    f(y1, y2, (lo + hi) / 2.0)
}

// ---------- Wobbly window ----------
/// Model wobbly sederhana: 4 sudut jendela dihubungkan pegas ke posisi target
/// (yang bergerak mengikuti kursor saat drag). Kompositor menginterpolasi mesh
/// dari 4 sudut ini (bilinear) saat merender.
#[derive(Clone, Debug)]
pub struct Wobbly { pub pos: [[f32; 2]; 4], vel: [[f32; 2]; 4], pub spring: Spring }

impl Wobbly {
    pub fn new(x: f32, y: f32, w: f32, h: f32, spring: Spring) -> Self {
        Wobbly { pos: [[x, y], [x + w, y], [x, y + h], [x + w, y + h]], vel: [[0.0; 2]; 4], spring }
    }
    /// target: posisi sudut yang diinginkan; dt dalam detik (sub-step otomatis demi stabilitas).
    pub fn step(&mut self, target: [[f32; 2]; 4], dt: f32) {
        let n = (dt / 0.004).ceil().max(1.0) as u32;
        let h = dt / n as f32;
        for _ in 0..n {
            for i in 0..4 { for a in 0..2 {
                let f = self.spring.stiffness * (target[i][a] - self.pos[i][a]) - self.spring.damping * self.vel[i][a];
                self.vel[i][a] += f * h;
                self.pos[i][a] += self.vel[i][a] * h;
            }}
        }
    }
    pub fn settled(&self, target: [[f32; 2]; 4]) -> bool {
        (0..4).all(|i| (0..2).all(|a| (target[i][a] - self.pos[i][a]).abs() < 0.1 && self.vel[i][a].abs() < 0.5))
    }
}

// ---------- Tema & aksen ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode { Light, Dark, Auto }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accent(pub u8, pub u8, pub u8);

impl Accent {
    pub const BLUE: Accent = Accent(0x00, 0x78, 0xD4);
    pub const PRESETS: [(&'static str, Accent); 6] = [
        ("biru", Accent(0x00, 0x78, 0xD4)), ("ungu", Accent(0x88, 0x4D, 0xD7)), ("hijau", Accent(0x10, 0x9E, 0x5B)),
        ("oranye", Accent(0xF2, 0x7F, 0x1B)), ("merah", Accent(0xD8, 0x3B, 0x3B)), ("merah-muda", Accent(0xE5, 0x4B, 0x9A)),
    ];
    pub fn parse(s: &str) -> Option<Accent> {
        if let Some((_, a)) = Accent::PRESETS.iter().find(|(n, _)| *n == s) { return Some(*a); }
        let h = s.strip_prefix('#')?;
        if h.len() != 6 { return None; }
        let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Accent(p(0)?, p(2)?, p(4)?))
    }
    pub fn hex(self) -> String { format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2) }
}

/// Menghasilkan CSS GTK (dipakai GTK3/GTK4 lewat gtk.css) untuk look + tema + aksen.
pub fn gtk_css(look: Look, mode: ThemeMode, dark_now: bool, accent: Accent) -> String { gtk_css_r(look.layout().corner_radius, mode, dark_now, accent) }

/// Sama seperti `gtk_css`, tetapi dengan radius sudut eksplisit (mis. hasil kustomisasi pengguna).
pub fn gtk_css_r(r: u32, mode: ThemeMode, dark_now: bool, accent: Accent) -> String {
    let dark = match mode { ThemeMode::Dark => true, ThemeMode::Light => false, ThemeMode::Auto => dark_now };
    let (bg, fg, surface) = if dark { ("#202124", "#f1f3f4", "#2b2d31") } else { ("#f3f3f3", "#1b1b1b", "#ffffff") };
    format!(
        "@define-color accent_color {a};\n@define-color theme_bg_color {bg};\n@define-color theme_fg_color {fg};\n@define-color theme_surface {surface};\n\
         window, .background {{ background-color: @theme_bg_color; color: @theme_fg_color; border-radius: {r}px; }}\n\
         button:checked, selection, progressbar progress {{ background-color: @accent_color; }}\n",
        a = accent.hex(), bg = bg, fg = fg, surface = surface, r = r
    )
}

// ---------- Susunan item panel (bebas) ----------
/// Item yang bisa diletakkan di panel. `Pinned` = ikon aplikasi tersemat, `Tasks` = jendela berjalan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelItem { Start, Pinned, Tasks, Emoji, Tray, Clock }
impl PanelItem {
    pub const ALL: [PanelItem; 6] = [PanelItem::Start, PanelItem::Pinned, PanelItem::Tasks, PanelItem::Emoji, PanelItem::Tray, PanelItem::Clock];
    pub fn id(self) -> &'static str { match self { PanelItem::Start => "start", PanelItem::Pinned => "pinned", PanelItem::Tasks => "tasks", PanelItem::Emoji => "emoji", PanelItem::Tray => "tray", PanelItem::Clock => "clock" } }
    pub fn label(self) -> &'static str { match self { PanelItem::Start => "Menu Start", PanelItem::Pinned => "Aplikasi tersemat", PanelItem::Tasks => "Jendela berjalan", PanelItem::Emoji => "Pemilih emoji", PanelItem::Tray => "Tray & status", PanelItem::Clock => "Jam" } }
    pub fn from_id(s: &str) -> Option<PanelItem> { PanelItem::ALL.into_iter().find(|i| i.id() == s) }
    /// Widget wf-panel padanan item ini (Tray memuat volume/jaringan/baterai). Kosong = wf-panel tak punya padanan (Emoji hanya ada di dsde-panel).
    pub fn widgets(self) -> &'static str {
        match self { PanelItem::Start => "menu", PanelItem::Pinned => "launchers", PanelItem::Tasks => "window-list", PanelItem::Emoji => "", PanelItem::Tray => "tray volume network battery", PanelItem::Clock => "clock" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region { Left, Center, Right }
impl Region {
    pub const ALL: [Region; 3] = [Region::Left, Region::Center, Region::Right];
    pub fn id(self) -> &'static str { match self { Region::Left => "left", Region::Center => "center", Region::Right => "right" } }
    pub fn label(self) -> &'static str { match self { Region::Left => "Kiri", Region::Center => "Tengah", Region::Right => "Kanan" } }
    pub fn from_id(s: &str) -> Option<Region> { Region::ALL.into_iter().find(|r| r.id() == s) }
    fn idx(self) -> usize { self as usize }
}

/// Susunan panel: tiap wilayah (kiri/tengah/kanan) berisi urutan item. Item yang tidak muncul = disembunyikan.
/// Teks: `left:start,pinned;center:tasks;right:tray,clock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PanelPlan { slots: [[Option<PanelItem>; 6]; 3] }

impl PanelPlan {
    pub fn from_lists(left: &[PanelItem], center: &[PanelItem], right: &[PanelItem]) -> PanelPlan {
        let mut p = PanelPlan::default();
        let mut seen: Vec<PanelItem> = Vec::new();
        for (r, list) in [(Region::Left, left), (Region::Center, center), (Region::Right, right)] {
            let mut n = 0;
            for it in list {
                if seen.contains(it) { continue; } // tiap item hanya sekali
                seen.push(*it);
                p.slots[r.idx()][n] = Some(*it);
                n += 1;
            }
        }
        p
    }
    pub fn list(&self, r: Region) -> Vec<PanelItem> { self.slots[r.idx()].iter().flatten().copied().collect() }
    /// (wilayah, urutan mulai 0) bila item tampil.
    pub fn place_of(&self, it: PanelItem) -> Option<(Region, usize)> {
        for r in Region::ALL { if let Some(i) = self.list(r).iter().position(|x| *x == it) { return Some((r, i)); } }
        None
    }
    /// Salinan dengan `it` dipindah ke `region` pada urutan `order` (None = sembunyikan).
    pub fn with(&self, it: PanelItem, to: Option<(Region, usize)>) -> PanelPlan {
        let mut l = [self.list(Region::Left), self.list(Region::Center), self.list(Region::Right)];
        for v in l.iter_mut() { v.retain(|x| *x != it); }
        if let Some((r, order)) = to { let v = &mut l[r.idx()]; let at = order.min(v.len()); v.insert(at, it); }
        PanelPlan::from_lists(&l[0], &l[1], &l[2])
    }
    pub fn parse(t: &str) -> Option<PanelPlan> {
        let mut lists: [Vec<PanelItem>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        for part in t.split(';') {
            let part = part.trim();
            if part.is_empty() { continue; }
            let (r, items) = part.split_once(':')?;
            let r = Region::from_id(r.trim())?;
            for i in items.split(',') { let i = i.trim(); if !i.is_empty() { lists[r.idx()].push(PanelItem::from_id(i)?); } }
        }
        Some(PanelPlan::from_lists(&lists[0], &lists[1], &lists[2]))
    }
    pub fn to_text(&self) -> String {
        Region::ALL.iter().map(|r| format!("{}:{}", r.id(), self.list(*r).iter().map(|i| i.id()).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(";")
    }
}

// ---------- Kustomisasi (menimpa preset tampilan) ----------
/// Gaya kurva gerak yang bisa dipilih pengguna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EaseId { Linear, EaseOut, Smooth, Spring }
impl EaseId {
    pub const ALL: [EaseId; 4] = [EaseId::Linear, EaseId::EaseOut, EaseId::Smooth, EaseId::Spring];
    pub fn id(self) -> &'static str { match self { EaseId::Linear => "linear", EaseId::EaseOut => "easeout", EaseId::Smooth => "smooth", EaseId::Spring => "spring" } }
    pub fn label(self) -> &'static str { match self { EaseId::Linear => "Linear", EaseId::EaseOut => "Melambat", EaseId::Smooth => "Halus", EaseId::Spring => "Pegas" } }
    pub fn from_id(s: &str) -> Option<EaseId> { EaseId::ALL.into_iter().find(|e| e.id() == s) }
    pub fn easing(self) -> Easing {
        match self {
            EaseId::Linear => Easing::Linear, EaseId::EaseOut => Easing::EaseOut,
            EaseId::Smooth => Easing::CubicBezier(0.16, 1.0, 0.3, 1.0), EaseId::Spring => Easing::Spring(Spring { stiffness: 170.0, damping: 18.0 }),
        }
    }
}

/// Efek buka/minimize yang bisa dipilih pengguna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleId { Fade, Pop, Genie }
impl StyleId {
    pub const ALL: [StyleId; 3] = [StyleId::Fade, StyleId::Pop, StyleId::Genie];
    pub fn id(self) -> &'static str { match self { StyleId::Fade => "fade", StyleId::Pop => "pop", StyleId::Genie => "genie" } }
    pub fn label(self) -> &'static str { match self { StyleId::Fade => "Fade + zoom", StyleId::Pop => "Muncul dari tengah", StyleId::Genie => "Genie (ke dock)" } }
    pub fn from_id(s: &str) -> Option<StyleId> { StyleId::ALL.into_iter().find(|e| e.id() == s) }
    pub fn style(self) -> OpenStyle {
        match self { StyleId::Fade => OpenStyle::FadeScale { from: 0.92 }, StyleId::Pop => OpenStyle::PopFromCenter { from: 0.85 }, StyleId::Genie => OpenStyle::GenieToDock }
    }
}

/// Timpaan per tampilan. `None` = pakai nilai preset. Disimpan sebagai `<id-tampilan>.<kunci>=<nilai>`,
/// mis. `macos.corner_radius=14`. Tiap tampilan punya timpaan sendiri.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Overrides {
    // tata letak
    pub panel_top: Option<bool>, pub panel_floating: Option<bool>, pub panel_height: Option<u32>,
    pub centered_icons: Option<bool>, pub start_menu: Option<bool>, pub dock: Option<bool>, pub top_bar: Option<bool>,
    pub buttons_left: Option<bool>, pub corner_radius: Option<u32>, pub title_height: Option<u32>, pub border: Option<u32>,
    // gerak & efek
    pub easing: Option<EaseId>, pub open_style: Option<StyleId>,
    pub wobbly_on: Option<bool>, pub wobbly_stiffness: Option<f32>, pub wobbly_damping: Option<f32>,
    pub blur_radius: Option<u32>, pub chrome_alpha: Option<f32>, pub opacity_inactive: Option<f32>,
    /// Saklar dan durasi tiap jenis animasi, khusus tampilan ini (None = ikut nilai global/bawaan).
    pub anim_on: [Option<bool>; 4], pub anim_ms: [Option<u32>; 4],
    /// Susunan item panel kustom (None = bawaan tampilan).
    pub panel: Option<PanelPlan>,
}

const ANIM_ON_KEYS: [&str; 4] = ["anim_open", "anim_minimize", "anim_workspace", "anim_snap"];
const ANIM_MS_KEYS: [&str; 4] = ["anim_open_ms", "anim_minimize_ms", "anim_workspace_ms", "anim_snap_ms"];

impl Overrides {
    /// Atur satu kunci dari teks. false bila kunci/nilai tidak valid (nilai di luar rentang dijepit).
    pub fn set(&mut self, key: &str, v: &str) -> bool {
        let b = || match v { "true" => Some(true), "false" => Some(false), _ => None };
        let n = |lo: u32, hi: u32| v.parse::<u32>().ok().map(|x| x.clamp(lo, hi));
        let f = |lo: f32, hi: f32| v.parse::<f32>().ok().filter(|x| x.is_finite()).map(|x| x.clamp(lo, hi));
        if key == "panel" { return match PanelPlan::parse(v) { Some(p) => { self.panel = Some(p); true } None => false }; }
        for k in AnimKind::ALL {
            if key == ANIM_ON_KEYS[k.idx()] { self.anim_on[k.idx()] = b(); return true; }
            if key == ANIM_MS_KEYS[k.idx()] { if k.has_duration() { self.anim_ms[k.idx()] = n(0, MAX_ANIM_MS); return true; } return false; }
        }
        // Nilai tak valid ditolak tanpa mengubah timpaan yang sudah ada.
        macro_rules! put { ($f:ident, $v:expr) => { match $v { Some(x) => self.$f = Some(x), None => return false } } }
        match key {
            "panel_top" => put!(panel_top, b()), "panel_floating" => put!(panel_floating, b()),
            "panel_height" => put!(panel_height, n(24, 96)), "centered_icons" => put!(centered_icons, b()),
            "start_menu" => put!(start_menu, b()), "dock" => put!(dock, b()), "top_bar" => put!(top_bar, b()),
            "buttons_left" => put!(buttons_left, b()), "corner_radius" => put!(corner_radius, n(0, 32)),
            "title_height" => put!(title_height, n(20, 48)), "border" => put!(border, n(0, 4)),
            "easing" => put!(easing, EaseId::from_id(v)), "open_style" => put!(open_style, StyleId::from_id(v)),
            "wobbly_on" => put!(wobbly_on, b()), "wobbly_stiffness" => put!(wobbly_stiffness, f(20.0, 600.0)),
            "wobbly_damping" => put!(wobbly_damping, f(2.0, 80.0)), "blur_radius" => put!(blur_radius, n(0, 60)),
            "chrome_alpha" => put!(chrome_alpha, f(0.3, 1.0)), "opacity_inactive" => put!(opacity_inactive, f(0.5, 1.0)),
            _ => return false,
        }
        true
    }
    /// Hapus satu kunci (kembali ke preset).
    pub fn clear(&mut self, key: &str) {
        match key {
            "panel_top" => self.panel_top = None, "panel_floating" => self.panel_floating = None, "panel_height" => self.panel_height = None,
            "centered_icons" => self.centered_icons = None, "start_menu" => self.start_menu = None, "dock" => self.dock = None,
            "top_bar" => self.top_bar = None, "buttons_left" => self.buttons_left = None, "corner_radius" => self.corner_radius = None,
            "title_height" => self.title_height = None, "border" => self.border = None, "easing" => self.easing = None,
            "open_style" => self.open_style = None, "wobbly_on" => self.wobbly_on = None, "wobbly_stiffness" => self.wobbly_stiffness = None,
            "wobbly_damping" => self.wobbly_damping = None, "blur_radius" => self.blur_radius = None, "chrome_alpha" => self.chrome_alpha = None,
            "opacity_inactive" => self.opacity_inactive = None, "panel" => self.panel = None,
            k => for a in AnimKind::ALL {
                if k == ANIM_ON_KEYS[a.idx()] { self.anim_on[a.idx()] = None; }
                if k == ANIM_MS_KEYS[a.idx()] { self.anim_ms[a.idx()] = None; }
            }
        }
    }
    /// Pasangan (kunci, nilai) untuk semua timpaan yang terisi.
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let mut v: Vec<(&'static str, String)> = Vec::new();
        macro_rules! put { ($k:literal, $o:expr) => { if let Some(x) = $o { v.push(($k, x.to_string())); } }; }
        put!("panel_top", self.panel_top); put!("panel_floating", self.panel_floating); put!("panel_height", self.panel_height);
        put!("centered_icons", self.centered_icons); put!("start_menu", self.start_menu); put!("dock", self.dock); put!("top_bar", self.top_bar);
        put!("buttons_left", self.buttons_left); put!("corner_radius", self.corner_radius); put!("title_height", self.title_height); put!("border", self.border);
        if let Some(x) = self.easing { v.push(("easing", x.id().to_string())); }
        if let Some(x) = self.open_style { v.push(("open_style", x.id().to_string())); }
        put!("wobbly_on", self.wobbly_on); put!("wobbly_stiffness", self.wobbly_stiffness); put!("wobbly_damping", self.wobbly_damping);
        for k in AnimKind::ALL {
            if let Some(x) = self.anim_on[k.idx()] { v.push((ANIM_ON_KEYS[k.idx()], x.to_string())); }
            if let Some(x) = self.anim_ms[k.idx()] { v.push((ANIM_MS_KEYS[k.idx()], x.to_string())); }
        }
        if let Some(p) = self.panel { v.push(("panel", p.to_text())); }
        put!("blur_radius", self.blur_radius); put!("chrome_alpha", self.chrome_alpha); put!("opacity_inactive", self.opacity_inactive);
        v
    }
    pub fn is_empty(&self) -> bool { *self == Overrides::default() }
}

// ---------- Animasi per item ----------
/// Animasi yang bisa diatur satu per satu (aktif/mati + durasi sendiri).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimKind { OpenClose, Minimize, Workspace, Snap }

impl AnimKind {
    pub const ALL: [AnimKind; 4] = [AnimKind::OpenClose, AnimKind::Minimize, AnimKind::Workspace, AnimKind::Snap];
    pub fn idx(self) -> usize { self as usize }
    pub fn id(self) -> &'static str {
        match self { AnimKind::OpenClose => "open", AnimKind::Minimize => "minimize", AnimKind::Workspace => "workspace", AnimKind::Snap => "snap" }
    }
    pub fn label(self) -> &'static str {
        match self { AnimKind::OpenClose => "Buka/tutup jendela", AnimKind::Minimize => "Minimize", AnimKind::Workspace => "Pindah workspace", AnimKind::Snap => "Snap jendela" }
    }
    /// Snap memakai efek (wobbly/crossfade), bukan durasi yang bisa diatur.
    pub fn has_duration(self) -> bool { self != AnimKind::Snap }
}

/// Batas durasi buatan pengguna (ms). 0 = pakai bawaan tampilan.
pub const MAX_ANIM_MS: u32 = 2000;

/// Mode gelap untuk tema "Otomatis": gelap dari 18:00 sampai 05:59.
pub fn dark_for_hour(h: u32) -> bool { !(6..18).contains(&h) }
/// Jam lokal lewat `date +%H` (tanpa dependensi); gagal -> terang.
pub fn dark_by_clock() -> bool {
    std::process::Command::new("date").arg("+%H").output().ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|t| t.trim().parse::<u32>().ok())
        .map(dark_for_hour).unwrap_or(false)
}

// ---------- Konfigurasi (key=value) ----------
#[derive(Clone, Debug)]
pub struct Config {
    pub look: Look, pub theme: ThemeMode, pub accent: Accent,
    pub animations: bool, pub wobbly: bool, pub translucency: bool, pub anim_speed: Speed,
    /// Per animasi (indeks `AnimKind::idx`): aktif? dan durasi ms buatan pengguna (0 = bawaan tampilan).
    pub anim_on: [bool; 4], pub anim_ms: [u32; 4],
    /// Timpaan per tampilan (indeks `Look::idx`).
    pub ov: [Overrides; 5],
}

impl Default for Config {
    fn default() -> Self { Config { look: Look::Windows11, theme: ThemeMode::Auto, accent: Accent::BLUE, animations: true, wobbly: true, translucency: true, anim_speed: Speed::Normal, anim_on: [true; 4], anim_ms: [0; 4], ov: [Overrides::default(); 5] } }
}

impl Config {
    /// Profil animasi yang berlaku: profil tampilan yang diskalakan oleh pilihan kecepatan.
    pub fn anim(&self) -> AnimationProfile {
        let mut base = self.look.animations();
        let o = &self.ov[self.look.idx()];
        if let Some(e) = o.easing { base.easing = e.easing(); }
        if let Some(st) = o.open_style { base.open_style = st.style(); }
        if let Some(w) = o.wobbly_on { base.wobbly_on = w; }
        if let Some(k) = o.wobbly_stiffness { base.wobbly.stiffness = k; }
        if let Some(d) = o.wobbly_damping { base.wobbly.damping = d; }
        if let Some(b) = o.blur_radius { base.blur_radius = b; }
        if let Some(a) = o.chrome_alpha { base.chrome_alpha = a; }
        if let Some(a) = o.opacity_inactive { base.opacity_inactive = a; }
        let mut p = base.scaled(self.anim_speed.factor());
        // Durasi buatan pengguna bersifat final (tidak ikut diskalakan kecepatan).
        let o = self.item_ms(AnimKind::OpenClose);
        if o > 0 {
            p.open_ms = o;
            p.close_ms = ((o as f32 * base.close_ms as f32 / base.open_ms.max(1) as f32).round() as u32).max(1);
        }
        let m = self.item_ms(AnimKind::Minimize); if m > 0 { p.minimize_ms = m; }
        let w = self.item_ms(AnimKind::Workspace); if w > 0 { p.workspace_ms = w; }
        p
    }
    /// Timpaan untuk tampilan yang sedang aktif.
    pub fn ovr(&self) -> &Overrides { &self.ov[self.look.idx()] }
    pub fn ovr_mut(&mut self) -> &mut Overrides { &mut self.ov[self.look.idx()] }
    /// Tata letak yang berlaku: preset tampilan + timpaan pengguna.
    pub fn layout(&self) -> Layout {
        let mut l = self.look.layout();
        let o = self.ovr();
        if let Some(f) = o.panel_floating { l.panel = if f { PanelPos::BottomFloating } else { PanelPos::BottomFull }; }
        if let Some(v) = o.panel_top { l.panel_top = v; }
        if let Some(v) = o.panel_height { l.panel_height = v; }
        if let Some(v) = o.centered_icons { l.centered_icons = v; }
        if let Some(v) = o.start_menu { l.start_menu = v; }
        if let Some(v) = o.dock { l.dock = v; }
        if let Some(v) = o.top_bar { l.top_bar = v; }
        if let Some(v) = o.buttons_left { l.titlebar_buttons_left = v; }
        if let Some(v) = o.corner_radius { l.corner_radius = v; }
        if let Some(v) = o.title_height { l.title_height = v; }
        if let Some(v) = o.border { l.border = v; }
        l
    }
    /// Animasi `k` menyala: saklar global dan saklar itemnya sama-sama aktif.
    /// Saklar item `k` pada tampilan aktif (tanpa saklar global): timpaan tampilan, atau nilai global lama.
    pub fn item_on(&self, k: AnimKind) -> bool { self.ovr().anim_on[k.idx()].unwrap_or(self.anim_on[k.idx()]) }
    /// Durasi buatan pengguna (ms) item `k` pada tampilan aktif; 0 = bawaan tampilan.
    pub fn item_ms(&self, k: AnimKind) -> u32 { self.ovr().anim_ms[k.idx()].unwrap_or(self.anim_ms[k.idx()]) }
    pub fn anim_enabled(&self, k: AnimKind) -> bool { self.animations && self.item_on(k) }
    /// Mengatur tampilan yang sedang aktif saja; tampilan lain tidak ikut berubah.
    pub fn set_anim_on(&mut self, k: AnimKind, on: bool) { self.ovr_mut().anim_on[k.idx()] = Some(on); }
    pub fn set_anim_ms(&mut self, k: AnimKind, ms: u32) { if k.has_duration() { self.ovr_mut().anim_ms[k.idx()] = Some(ms.min(MAX_ANIM_MS)); } }
    /// Susunan panel yang berlaku: kustom bila ada, selain itu turunan dari tata letak (sama dengan perilaku bawaan).
    pub fn panel_plan(&self) -> PanelPlan {
        if let Some(p) = self.ovr().panel { return p; }
        let l = self.layout();
        let mut main: Vec<PanelItem> = Vec::new();
        if l.start_menu { main.push(PanelItem::Start); }
        main.push(PanelItem::Pinned); main.push(PanelItem::Tasks);
        let right: Vec<PanelItem> = if l.dock { vec![] } else if l.top_bar { vec![PanelItem::Emoji, PanelItem::Tray] } else { vec![PanelItem::Emoji, PanelItem::Tray, PanelItem::Clock] };
        if l.centered_icons { PanelPlan::from_lists(&[], &main, &right) } else { PanelPlan::from_lists(&main, &[], &right) }
    }
    /// True bila pengguna sudah menyusun panel sendiri.
    pub fn panel_is_custom(&self) -> bool { self.ovr().panel.is_some() }
    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "look" => if let Some(l) = Look::from_id(v) { c.look = l },
                "theme" => c.theme = match v { "light" => ThemeMode::Light, "dark" => ThemeMode::Dark, _ => ThemeMode::Auto },
                "accent" => if let Some(a) = Accent::parse(v) { c.accent = a },
                "animations" => c.animations = v == "true",
                "wobbly" => c.wobbly = v == "true",
                "translucency" => c.translucency = v == "true",
                "animation_speed" => if let Some(x) = Speed::from_id(v) { c.anim_speed = x },
                _ => {
                    // <id-tampilan>.<kunci>=<nilai>  (timpaan kustom)
                    if let Some((lid, field)) = k.split_once('.') {
                        if let Some(l) = Look::from_id(lid) { c.ov[l.idx()].set(field, v); }
                        continue;
                    }
                    // anim_<id>=true|false  dan  anim_<id>_ms=<angka>
                    if let Some(rest) = k.strip_prefix("anim_") {
                        for kind in AnimKind::ALL {
                            if rest == kind.id() { c.anim_on[kind.idx()] = v == "true"; }
                            else if rest.strip_suffix("_ms") == Some(kind.id()) { if let Ok(n) = v.parse::<u32>() { if kind.has_duration() { c.anim_ms[kind.idx()] = n.min(MAX_ANIM_MS); } } }
                        }
                    }
                }
            }
        }
        c
    }
    pub fn path() -> String {
        let home = std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{}/.config", std::env::var("HOME").unwrap_or_default()));
        format!("{home}/seriand/config")
    }
    pub fn load() -> Config {
        std::fs::read_to_string(Config::path()).map(|t| Config::parse(&t))
            .or_else(|_| std::fs::read_to_string("/etc/seriand/config").map(|t| Config::parse(&t)))
            .unwrap_or_default()
    }
    pub fn save(&self) -> std::io::Result<()> {
        let p = Config::path();
        if let Some(d) = std::path::Path::new(&p).parent() { std::fs::create_dir_all(d)?; }
        std::fs::write(p, self.to_string())
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let t = match self.theme { ThemeMode::Light => "light", ThemeMode::Dark => "dark", ThemeMode::Auto => "auto" };
        writeln!(f, "look={}\ntheme={}\naccent={}\nanimations={}\nwobbly={}\ntranslucency={}\nanimation_speed={}",
            self.look.id(), t, self.accent.hex(), self.animations, self.wobbly, self.translucency, self.anim_speed.id())?;
        for k in AnimKind::ALL {
            writeln!(f, "anim_{}={}", k.id(), self.anim_on[k.idx()])?;
            if k.has_duration() { writeln!(f, "anim_{}_ms={}", k.id(), self.anim_ms[k.idx()])?; }
        }
        for l in Look::ALL {
            for (key, val) in self.ov[l.idx()].entries() { writeln!(f, "{}.{}={}", l.id(), key, val)?; }
        }
        Ok(())
    }
}

// ---------- Anggaran RAM & pemilihan renderer ----------
pub const RAM_BUDGET_MB: u64 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer { Gles, Pixman }

/// Renderer GLES (EGL/GBM) bila ada GPU yang sehat; jika tidak, fallback software (pixman).
/// Blur/translucency otomatis dimatikan saat fallback atau RAM sangat sempit.
pub fn pick_renderer(gpu_ok: bool) -> Renderer { if gpu_ok { Renderer::Gles } else { Renderer::Pixman } }

pub fn mem_available_mb() -> Option<u64> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let l = t.lines().find(|l| l.starts_with("MemAvailable:"))?;
    Some(l.split_whitespace().nth(1)?.parse::<u64>().ok()? / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn speed_scales_profile() {
        let base = Look::MacOs.animations();
        let fast = base.scaled(Speed::Fast.factor());
        let slow = base.scaled(Speed::Slow.factor());
        assert!(fast.open_ms < base.open_ms && base.open_ms < slow.open_ms);
        assert!(fast.wobbly.stiffness > base.wobbly.stiffness && slow.wobbly.stiffness < base.wobbly.stiffness);
        let mut c = Config::default(); c.look = Look::MacOs; c.anim_speed = Speed::Slow;
        assert_eq!(c.anim().open_ms, slow.open_ms);
        assert_eq!(Config::parse(&c.to_string()).anim_speed, Speed::Slow);
        assert_eq!(Config::parse("animation_speed=ngawur").anim_speed, Speed::Normal);
    }
    #[test] fn chrome_alpha_differs() {
        assert!(Look::Windows10.animations().chrome_alpha > Look::Windows11.animations().chrome_alpha);
        assert!(Look::Windows11.animations().chrome_alpha > Look::MacOs.animations().chrome_alpha);
    }
    #[test] fn overrides_apply_and_roundtrip() {
        let mut c = Config::default(); c.look = Look::Windows10;
        assert!(c.ovr_mut().set("corner_radius", "14") && c.ovr_mut().set("panel_top", "true") && c.ovr_mut().set("open_style", "genie"));
        assert!(c.ovr_mut().set("wobbly_on", "true") && !c.ovr_mut().set("tidak_ada", "1") && !c.ovr_mut().set("dock", "mungkin"));
        c.ovr_mut().set("blur_radius", "999");
        assert_eq!(c.layout().corner_radius, 14); assert!(c.layout().panel_top);
        assert_eq!(Look::Windows10.layout().corner_radius, 0); // preset tak berubah
        let a = c.anim(); assert!(a.wobbly_on && matches!(a.open_style, OpenStyle::GenieToDock) && a.blur_radius == 60);
        let d = Config::parse(&c.to_string());
        assert_eq!(d.ov[Look::Windows10.idx()], c.ov[Look::Windows10.idx()]);
        assert!(d.ov[Look::MacOs.idx()].is_empty()); // timpaan terpisah per tampilan
        c.ovr_mut().clear("corner_radius"); assert_eq!(c.layout().corner_radius, 0);
    }
    #[test] fn looks_roundtrip() { for l in Look::ALL { assert_eq!(Look::from_id(l.id()), Some(l)); } }
    #[test] fn accent_parse() { assert_eq!(Accent::parse("#0078d4"), Some(Accent::BLUE)); assert_eq!(Accent::parse("hijau").unwrap().hex(), "#109e5b"); assert!(Accent::parse("zzz").is_none()); }
    #[test] fn config_roundtrip() {
        let mut c = Config::default(); c.look = Look::MacOs; c.accent = Accent(1, 2, 3); c.wobbly = false;
        let d = Config::parse(&c.to_string());
        assert_eq!(d.look, Look::MacOs); assert_eq!(d.accent, Accent(1, 2, 3)); assert!(!d.wobbly);
    }
    #[test] fn easing_ends() { for e in [Easing::Linear, Easing::EaseOut, Easing::CubicBezier(0.16, 1.0, 0.3, 1.0)] { assert!((e.apply(1.0) - 1.0).abs() < 0.01); assert!(e.apply(0.0).abs() < 0.01); } }
    #[test] fn wobbly_settles() {
        let mut w = Wobbly::new(0.0, 0.0, 100.0, 80.0, Spring { stiffness: 180.0, damping: 20.0 });
        let t = [[50.0, 50.0], [150.0, 50.0], [50.0, 130.0], [150.0, 130.0]];
        for _ in 0..600 { w.step(t, 1.0 / 60.0); }
        assert!(w.settled(t));
    }
    #[test] fn per_animation_config_roundtrip() {
        let mut c = Config::default();
        c.set_anim_on(AnimKind::Minimize, false); c.set_anim_ms(AnimKind::Workspace, 500); c.set_anim_ms(AnimKind::Snap, 99); c.set_anim_ms(AnimKind::OpenClose, 99999);
        let d = Config::parse(&c.to_string());
        assert!(!d.item_on(AnimKind::Minimize) && d.item_on(AnimKind::OpenClose));
        assert_eq!(d.item_ms(AnimKind::Workspace), 500);
        assert_eq!(d.item_ms(AnimKind::Snap), 0, "snap tak punya durasi");
        assert_eq!(d.item_ms(AnimKind::OpenClose), MAX_ANIM_MS, "dibatasi");
        // berkas lama tanpa kunci baru: semua aktif, durasi bawaan
        let old = Config::parse("look=macos\nanimations=true\n");
        assert!(AnimKind::ALL.iter().all(|k| old.anim_enabled(*k)) && AnimKind::ALL.iter().all(|k| old.item_ms(*k) == 0));
        assert_eq!(Config::parse("anim_open_ms=abc").item_ms(AnimKind::OpenClose), 0);
    }
    #[test] fn per_animation_overrides_and_global_switch() {
        let mut c = Config::default(); c.look = Look::MacOs; c.anim_speed = Speed::Fast;
        c.set_anim_ms(AnimKind::OpenClose, 400); c.set_anim_ms(AnimKind::Workspace, 123);
        let p = c.anim();
        assert_eq!((p.open_ms, p.workspace_ms), (400, 123)); // final, tidak ikut x0.65
        assert_eq!(p.minimize_ms, Look::MacOs.animations().scaled(0.65).minimize_ms);
        assert!(p.close_ms < p.open_ms);
        c.set_anim_on(AnimKind::Snap, false);
        assert!(!c.anim_enabled(AnimKind::Snap) && c.anim_enabled(AnimKind::Minimize));
        c.animations = false;
        assert!(AnimKind::ALL.iter().all(|k| !c.anim_enabled(*k)));
    }
    #[test] fn animation_settings_are_separate_per_look() {
        let mut c = Config::default(); c.look = Look::MacOs;
        c.set_anim_on(AnimKind::Minimize, false); c.set_anim_ms(AnimKind::Workspace, 700);
        c.look = Look::Windows10;
        assert!(c.anim_enabled(AnimKind::Minimize) && c.item_ms(AnimKind::Workspace) == 0, "tampilan lain tak ikut berubah");
        c.set_anim_on(AnimKind::OpenClose, false); c.set_anim_ms(AnimKind::Minimize, 333);
        let d = { let mut d = Config::parse(&c.to_string()); d.look = Look::MacOs; d };
        assert!(!d.anim_enabled(AnimKind::Minimize) && d.anim().workspace_ms == 700 && d.anim_enabled(AnimKind::OpenClose));
        let mut w = d.clone(); w.look = Look::Windows10;
        assert!(!w.anim_enabled(AnimKind::OpenClose) && w.anim().minimize_ms == 333);
    }
    #[test] fn panel_plan_default_custom_and_roundtrip() {
        let mut c = Config::default(); // Windows 11: ikon tengah, tray+jam kanan
        let p = c.panel_plan();
        assert_eq!(p.list(Region::Center), vec![PanelItem::Start, PanelItem::Pinned, PanelItem::Tasks]);
        assert_eq!(p.list(Region::Right), vec![PanelItem::Emoji, PanelItem::Tray, PanelItem::Clock]);
        assert!(!c.panel_is_custom());
        let q = p.with(PanelItem::Clock, Some((Region::Left, 0))).with(PanelItem::Tray, None).with(PanelItem::Start, Some((Region::Right, 0)));
        assert_eq!(q.place_of(PanelItem::Clock), Some((Region::Left, 0)));
        assert_eq!(q.place_of(PanelItem::Tray), None);
        assert_eq!(q.place_of(PanelItem::Start), Some((Region::Right, 0)));
        assert!(c.ovr_mut().set("panel", &q.to_text()));
        assert!(!c.ovr_mut().set("panel", "kiri:start") && c.panel_is_custom(), "teks salah ditolak, susunan lama tetap");
        let d = Config::parse(&c.to_string());
        assert_eq!(d.panel_plan(), q);
        assert_eq!(PanelPlan::parse("left:start,start;center:start").unwrap().list(Region::Center), vec![]); // tanpa duplikat
    }
    #[test] fn auto_theme_clock() { assert!(dark_for_hour(23) && dark_for_hour(3) && dark_for_hour(18) && !dark_for_hour(6) && !dark_for_hour(12) && !dark_for_hour(17)); }
    #[test] fn looks_differ() { assert!(Look::MacOs.animations().open_ms != Look::Windows10.animations().open_ms); assert!(!Look::Windows10.animations().wobbly_on); }
    #[test] fn tablet_look_is_touch_sized_and_distinct() {
        assert_eq!(Look::from_id("tablet"), Some(Look::Tablet));
        assert_eq!(Look::ALL.len(), 5);
        let (t, d) = (Look::Tablet.layout(), Look::Windows10.layout());
        assert!(t.auto_maximize && !d.auto_maximize && Look::ALL.iter().filter(|l| l.layout().auto_maximize).count() == 1);
        assert!(t.title_height >= 40 && t.dock && t.top_bar && t.start_menu && t.corner_radius >= 16);
        assert!(Look::Tablet.animations().open_ms != Look::MacOs.animations().open_ms && Look::Tablet.animations().wobbly_on);
    }
    #[test] fn tablet_overrides_are_separate_and_roundtrip() {
        let mut c = Config::default(); c.look = Look::Tablet;
        c.ovr_mut().corner_radius = Some(30);
        let d = Config::parse(&c.to_string());
        assert_eq!(d.look, Look::Tablet);
        assert_eq!(d.layout().corner_radius, 30);
        assert!(d.layout().auto_maximize, "auto_maximize tetap dari preset");
        assert!(d.ov[Look::Windows11.idx()].is_empty() && !d.ov[Look::Tablet.idx()].is_empty());
    }
}
