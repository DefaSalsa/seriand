//! Aplikasi Pengaturan Seriand (GTK4): tampilan, tema, aksen warna, animasi.
//! Build: cargo build --release -p dsde --features ui
use dsde::settings::Settings;
use gtk::prelude::*;
use gtk::{glib, Application, ApplicationWindow, Box as GBox, Button, Entry, Label, Orientation, SpinButton, Switch, ToggleButton};
use seriand_core::*;
use std::{cell::RefCell, rc::Rc};

type Shared = Rc<RefCell<Settings>>;

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("id.seriand.settings").build();
    app.connect_activate(build_ui);
    app.run()
}

fn heading(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l.add_css_class("title-4");
    l
}

/// Baris tombol pilih-satu (radio).
fn radio_row<T: Copy + PartialEq + 'static>(items: &[(T, &str)], current: T, on_select: impl Fn(T) + Clone + 'static) -> GBox {
    let row = GBox::new(Orientation::Horizontal, 6);
    let mut first: Option<ToggleButton> = None;
    for (val, label) in items {
        let b = ToggleButton::with_label(label);
        if let Some(f) = first.as_ref() { b.set_group(Some(f)); } else { first = Some(b.clone()); }
        b.set_active(*val == current); // sebelum connect, supaya tidak memicu apply
        let (v, cb) = (*val, on_select.clone());
        b.connect_toggled(move |btn| { if btn.is_active() { cb(v); } });
        row.append(&b);
    }
    row
}

fn switch_row(label: &str, active: bool, cb: impl Fn(bool) + 'static) -> GBox {
    let row = GBox::new(Orientation::Horizontal, 12);
    let l = Label::new(Some(label));
    l.set_hexpand(true);
    l.set_xalign(0.0);
    let sw = Switch::new();
    sw.set_active(active);
    sw.connect_active_notify(move |s| cb(s.is_active()));
    row.append(&l);
    row.append(&sw);
    row
}

fn save(s: &Shared) {
    // Tema "Otomatis": gelap 18:00-05:59 (sama dengan DSWM, supaya keduanya tidak saling menimpa).
    if let Err(e) = s.borrow().apply(dark_by_clock()) { eprintln!("gagal menyimpan: {e}"); }
}

fn build_ui(app: &Application) {
    let settings: Shared = Rc::new(RefCell::new(Settings::new(Config::load())));
    let cfg = settings.borrow().cfg.clone();

    let root = GBox::new(Orientation::Vertical, 12);
    for m in [root.clone()] { m.set_margin_top(16); m.set_margin_bottom(16); m.set_margin_start(16); m.set_margin_end(16); }

    // Tampilan
    root.append(&heading("Tampilan"));
    let s = settings.clone();
    root.append(&radio_row(
        &[(Look::Windows10, "Windows 10"), (Look::Windows11, "Windows 11"), (Look::MacOs, "macOS"), (Look::SamsungDex, "Samsung DeX"), (Look::Tablet, "Tablet")],
        cfg.look,
        move |l| { s.borrow_mut().set_look(l); save(&s); },
    ));

    // Tema
    root.append(&heading("Tema"));
    let s = settings.clone();
    root.append(&radio_row(
        &[(ThemeMode::Light, "Terang"), (ThemeMode::Dark, "Gelap"), (ThemeMode::Auto, "Otomatis")],
        cfg.theme,
        move |t| { s.borrow_mut().set_theme(t); save(&s); },
    ));

    // Aksen
    root.append(&heading("Warna aksen"));
    let accents = GBox::new(Orientation::Horizontal, 6);
    for (name, _) in Accent::PRESETS {
        let b = Button::with_label(name);
        let s = settings.clone();
        b.connect_clicked(move |_| { s.borrow_mut().set_accent(name); save(&s); });
        accents.append(&b);
    }
    root.append(&accents);
    let hex = Entry::new();
    hex.set_placeholder_text(Some("Warna kustom, mis. #109e5b lalu Enter"));
    let s = settings.clone();
    hex.connect_activate(move |e| {
        let text = e.text();
        if s.borrow_mut().set_accent(text.as_str()) { save(&s); e.remove_css_class("error"); } else { e.add_css_class("error"); }
    });
    root.append(&hex);

    // Efek
    root.append(&heading("Efek"));
    let s = settings.clone();
    root.append(&switch_row("Animasi", cfg.animations, move |v| { s.borrow_mut().set_animations(v); save(&s); }));
    root.append(&heading("Kecepatan animasi"));
    let s = settings.clone();
    root.append(&radio_row(
        &[(Speed::Fast, "Cepat"), (Speed::Normal, "Normal"), (Speed::Slow, "Lambat")],
        cfg.anim_speed,
        move |sp| { s.borrow_mut().set_speed(sp); save(&s); },
    ));
    // Animasi per item: saklar + durasi sendiri (0 = bawaan tampilan terpilih).
    root.append(&heading("Animasi per item (khusus tampilan terpilih)"));
    for kind in AnimKind::ALL {
        let row = GBox::new(Orientation::Horizontal, 8);
        let s = settings.clone();
        let sw = switch_row(kind.label(), cfg.item_on(kind), move |v| { s.borrow_mut().set_anim_on(kind, v); save(&s); });
        sw.set_hexpand(true);
        row.append(&sw);
        if kind.has_duration() {
            let spin = SpinButton::with_range(0.0, MAX_ANIM_MS as f64, 10.0);
            spin.set_value(cfg.item_ms(kind) as f64);
            spin.set_tooltip_text(Some("Durasi (ms). 0 = bawaan tampilan."));
            let s = settings.clone();
            spin.connect_value_changed(move |sp| { s.borrow_mut().set_anim_ms(kind, sp.value() as u32); save(&s); });
            row.append(&spin);
            row.append(&Label::new(Some("ms")));
        }
        root.append(&row);
    }
    let s = settings.clone();
    root.append(&switch_row("Wobbly window", cfg.wobbly, move |v| { s.borrow_mut().set_wobbly(v); save(&s); }));
    let s = settings.clone();
    root.append(&switch_row("Translucency (blur)", cfg.translucency, move |v| { s.borrow_mut().set_translucency(v); save(&s); }));


    // Kustomisasi: menimpa preset tampilan yang sedang aktif (tiap tampilan menyimpan timpaannya sendiri).
    root.append(&heading("Kustomisasi tampilan"));
    let o = cfg.ovr().clone();
    let lay = cfg.layout();
    let ap = cfg.anim();
    let bool_rows: [(&str, &'static str, bool); 7] = [
        ("Panel di atas", "panel_top", lay.panel_top), ("Panel melayang", "panel_floating", matches!(lay.panel, PanelPos::BottomFloating)),
        ("Ikon di tengah", "centered_icons", lay.centered_icons), ("Menu Start", "start_menu", lay.start_menu),
        ("Dock", "dock", lay.dock), ("Bilah atas (gaya macOS)", "top_bar", lay.top_bar), ("Tombol jendela di kiri", "buttons_left", lay.titlebar_buttons_left),
    ];
    for (label, key, cur) in bool_rows {
        let s = settings.clone();
        root.append(&switch_row(label, cur, move |v| { s.borrow_mut().set_override(key, if v { "true" } else { "false" }); save(&s); }));
    }
    let num_rows: [(&str, &'static str, f64, f64, f64, f64); 8] = [
        ("Sudut membulat (px)", "corner_radius", 0.0, 32.0, 1.0, lay.corner_radius as f64),
        ("Tinggi panel (px)", "panel_height", 24.0, 96.0, 2.0, lay.panel_height as f64),
        ("Tinggi bilah judul (px)", "title_height", 20.0, 48.0, 1.0, lay.title_height as f64),
        ("Tebal tepi (px)", "border", 0.0, 4.0, 1.0, lay.border as f64),
        ("Kekuatan blur", "blur_radius", 0.0, 60.0, 2.0, ap.blur_radius as f64),
        ("Kekakuan wobbly", "wobbly_stiffness", 20.0, 600.0, 10.0, ap.wobbly.stiffness as f64),
        ("Redaman wobbly", "wobbly_damping", 2.0, 80.0, 1.0, ap.wobbly.damping as f64),
        ("Opasitas bilah (translucency, 30-100%)", "chrome_alpha", 30.0, 100.0, 2.0, (ap.chrome_alpha * 100.0) as f64),
    ];
    for (label, key, lo, hi, step, cur) in num_rows {
        let row = GBox::new(Orientation::Horizontal, 8);
        let l = Label::new(Some(label)); l.set_hexpand(true); l.set_xalign(0.0);
        let spin = SpinButton::with_range(lo, hi, step);
        spin.set_value(cur);
        let s = settings.clone();
        spin.connect_value_changed(move |sp| {
            let v = if key == "chrome_alpha" { format!("{}", sp.value() / 100.0) } else { format!("{}", sp.value()) };
            s.borrow_mut().set_override(key, &v); save(&s);
        });
        row.append(&l); row.append(&spin); root.append(&row);
    }
    root.append(&heading("Kurva gerak"));
    let s = settings.clone();
    let cur_ease = o.easing.unwrap_or_else(|| match ap.easing { Easing::Linear => EaseId::Linear, Easing::EaseOut => EaseId::EaseOut, Easing::CubicBezier(..) => EaseId::Smooth, Easing::Spring(_) => EaseId::Spring });
    let ease_items: Vec<(EaseId, &str)> = EaseId::ALL.iter().map(|e| (*e, e.label())).collect();
    root.append(&radio_row(&ease_items, cur_ease, move |e| { s.borrow_mut().set_override("easing", e.id()); save(&s); }));
    root.append(&heading("Efek buka/minimize"));
    let s = settings.clone();
    let cur_style = o.open_style.unwrap_or(match ap.open_style { OpenStyle::FadeScale { .. } => StyleId::Fade, OpenStyle::PopFromCenter { .. } => StyleId::Pop, OpenStyle::GenieToDock => StyleId::Genie });
    let style_items: Vec<(StyleId, &str)> = StyleId::ALL.iter().map(|e| (*e, e.label())).collect();
    root.append(&radio_row(&style_items, cur_style, move |e| { s.borrow_mut().set_override("open_style", e.id()); save(&s); }));
    let s = settings.clone();
    root.append(&switch_row("Wobbly aktif di tampilan ini", ap.wobbly_on, move |v| { s.borrow_mut().set_override("wobbly_on", if v { "true" } else { "false" }); save(&s); }));
    let reset = Button::with_label("Kembalikan tampilan ini ke preset");
    let s = settings.clone();
    reset.connect_clicked(move |_| { s.borrow_mut().reset_look(); save(&s); });
    root.append(&reset);
    let hint = Label::new(Some("Ubah lalu buka ulang Pengaturan untuk melihat nilai terbaru di kontrol. Pilih tampilan lain untuk kustomisasi terpisah."));
    hint.set_wrap(true); hint.set_xalign(0.0); hint.add_css_class("dim-label");
    root.append(&hint);


    // Susunan panel: seret item dengan kursor ke Kiri/Tengah/Kanan atau area "Disembunyikan"; tersimpan dan diterapkan begitu dilepas.
    root.append(&heading("Susunan panel (seret item)"));
    let plan = cfg.panel_plan();
    let mk_region = |title: &str| -> GBox {
        let b = GBox::new(Orientation::Horizontal, 6);
        b.set_size_request(-1, 44);
        b.set_hexpand(true);
        b.set_margin_top(2); b.set_margin_bottom(2);
        b.add_css_class("frame");
        b.set_tooltip_text(Some(title));
        b
    };
    let bar = GBox::new(Orientation::Horizontal, 8);
    let region_boxes: Vec<(Option<Region>, GBox)> = vec![
        (Some(Region::Left), mk_region("Kiri")), (Some(Region::Center), mk_region("Tengah")),
        (Some(Region::Right), mk_region("Kanan")), (None, mk_region("Disembunyikan")),
    ];
    let captions = GBox::new(Orientation::Horizontal, 8);
    for (r, rb) in &region_boxes {
        let col = GBox::new(Orientation::Vertical, 2);
        col.set_hexpand(true);
        let cap = Label::new(Some(match r { Some(r) => r.label(), None => "Disembunyikan" }));
        cap.add_css_class("dim-label");
        let c2 = GBox::new(Orientation::Vertical, 2);
        c2.set_hexpand(true);
        c2.append(&cap); c2.append(rb);
        col.append(&c2);
        captions.append(&col);
    }
    bar.append(&captions);
    root.append(&bar);

    let chips: Rc<RefCell<Vec<(PanelItem, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    let boxes: Rc<Vec<(Option<Region>, GBox)>> = Rc::new(region_boxes.clone());
    // Susun ulang widget mengikuti model (sumber kebenaran = Config).
    let arrange = {
        let (chips, boxes) = (chips.clone(), boxes.clone());
        move |plan: &PanelPlan| {
            let all = chips.borrow();
            for (_, chip) in all.iter() {
                if let Some(parent) = chip.parent() { if let Ok(b) = parent.downcast::<GBox>() { b.remove(chip); } }
            }
            for (r, rb) in boxes.iter() {
                let items: Vec<PanelItem> = match r {
                    Some(r) => plan.list(*r),
                    None => PanelItem::ALL.iter().copied().filter(|i| plan.place_of(*i).is_none()).collect(),
                };
                for it in items { if let Some((_, chip)) = all.iter().find(|(i, _)| *i == it) { rb.append(chip); } }
            }
        }
    };
    let arrange = Rc::new(arrange);

    for item in PanelItem::ALL {
        let chip = Button::with_label(item.label());
        let src = gtk::DragSource::new();
        src.set_actions(gtk::gdk::DragAction::MOVE);
        src.connect_prepare(move |_, _, _| Some(gtk::gdk::ContentProvider::for_value(&item.id().to_value())));
        chip.add_controller(src);
        chips.borrow_mut().push((item, chip));
    }
    for (region, rb) in region_boxes.iter() {
        let target = gtk::DropTarget::new(glib::Type::STRING, gtk::gdk::DragAction::MOVE);
        let (region, rb2) = (*region, rb.clone());
        // Umpan balik saat melayang di atas wilayah.
        let rb_enter = rb.clone();
        target.connect_enter(move |_, _, _| { rb_enter.add_css_class("card"); gtk::gdk::DragAction::MOVE });
        let rb_leave = rb.clone();
        target.connect_leave(move |_| { rb_leave.remove_css_class("card"); });
        let (settings, chips, arrange) = (settings.clone(), chips.clone(), arrange.clone());
        target.connect_drop(move |_, value, x, _| {
            rb2.remove_css_class("card");
            let Ok(id) = value.get::<String>() else { return false };
            let Some(item) = PanelItem::from_id(&id) else { return false };
            // Urutan = jumlah item lain yang pusatnya di kiri kursor.
            let dragged = chips.borrow().iter().find(|(i, _)| *i == item).map(|(_, c)| c.clone());
            let mut idx = 0usize;
            let mut cur = rb2.first_child();
            while let Some(w) = cur {
                let is_dragged = dragged.as_ref().map(|d| d.upcast_ref::<gtk::Widget>() == &w).unwrap_or(false);
                if !is_dragged {
                    let a = w.allocation();
                    if (a.x() + a.width() / 2) as f64 > x { break; }
                    idx += 1;
                }
                cur = w.next_sibling();
            }
            settings.borrow_mut().place_panel_item(item, region.map(|r| (r, idx)));
            let plan = settings.borrow().cfg.panel_plan();
            arrange(&plan);
            save(&settings);
            true
        });
        rb.add_controller(target);
    }
    arrange(&plan);
    let reset_panel = Button::with_label("Kembalikan susunan panel ke bawaan");
    let s = settings.clone();
    let ar = arrange.clone();
    reset_panel.connect_clicked(move |_| { s.borrow_mut().reset_panel(); let p = s.borrow().cfg.panel_plan(); ar(&p); save(&s); });
    root.append(&reset_panel);

    let hint2 = Label::new(Some("Seret tombol ke wilayah lain atau ke \"Disembunyikan\"; letakkan di antara item lain untuk mengatur urutan. Panel langsung diperbarui saat dilepas."));
    hint2.set_wrap(true); hint2.set_xalign(0.0); hint2.add_css_class("dim-label");
    root.append(&hint2);
    // --- Pemilih emoji ---
    root.append(&heading("Pemilih emoji"));
    let emoji_hint = Label::new(Some("Pintasan membuka pemilih emoji di aplikasi mana pun (GTK, Qt, X11, terminal): tekan pintasan, ketik nama emoji (mis. smile), pilih, Enter. Aplikasi GTK juga punya Ctrl+. sendiri. Tombol emoji di panel membuka jendela pemilih yang menyalin emoji ke clipboard (tempel dengan Ctrl+V)."));
    emoji_hint.set_wrap(true); emoji_hint.set_xalign(0.0); emoji_hint.add_css_class("dim-label");
    root.append(&emoji_hint);
    let keys_now: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(dsde::settings::emoji_keys()));
    for (key, label) in ime::EMOJI_KEYS {
        let cb = gtk::CheckButton::with_label(label);
        cb.set_active(keys_now.borrow().contains(&key));
        let keys_now = keys_now.clone();
        cb.connect_toggled(move |c| {
            {
                let mut k = keys_now.borrow_mut();
                k.retain(|x| *x != key);
                if c.is_active() { k.push(key); }
            }
            if keys_now.borrow().is_empty() { c.set_active(true); return; } // minimal satu pintasan
            let v: Vec<String> = keys_now.borrow().iter().map(|s| s.to_string()).collect();
            if let Err(e) = dsde::settings::save_emoji_keys(&v) { eprintln!("Pengaturan: gagal menyimpan pintasan emoji: {e}"); }
        });
        root.append(&cb);
    }
    let open_emoji = Button::with_label("Buka pemilih emoji");
    open_emoji.connect_clicked(|_| { let _ = std::process::Command::new("ds-emoji").spawn(); });
    root.append(&open_emoji);

    let note = Label::new(Some("Aplikasi GTK yang sedang terbuka perlu dibuka ulang untuk memakai tema/aksen baru."));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    root.append(&note);

    ApplicationWindow::builder().application(app).title("Pengaturan Seriand").default_width(560).child(&root).build().present();
}
