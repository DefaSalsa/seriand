//! DS Media: pemutar musik, video, dan penampil foto. Daftar putar = media lain di folder yang sama.
//! Menu **Edit** (foto dan video; video hanya tampilan, tanpa simpan): putar kiri/kanan 90°, 180°, balik horizontal/vertikal, setel ulang, simpan sebagai / timpa (logika di `imgedit.rs`).
//! Memakai GtkVideo (GStreamer): butuh libgtk-4-media-gstreamer + plugin gstreamer di ISO.
use dsapps::{imgedit::{self, Transform}, ui, util::{self, Kind}, videoedit};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, Application, ApplicationWindow, Box as GBox, Button, HeaderBar, Label, ListBox, MenuButton, Orientation, Popover, ScrolledWindow, Stack, ToggleButton};
use gdk::gdk_pixbuf::{prelude::*, Pixbuf, PixbufAnimation, PixbufRotation};
use std::{cell::{Cell, RefCell}, path::{Path, PathBuf}, rc::Rc, time::Duration};

struct Media {
    win: ApplicationWindow,
    video: gtk::Video,
    pic: gtk::Picture,
    stack: Stack,
    list: ListBox,
    status: Label,
    files: RefCell<Vec<PathBuf>>,
    cur: Cell<Option<usize>>,
    gen: Cell<u64>,
    /// Foto asli (sudah menurut EXIF) + transformasi rotasi/balik yang sedang berlaku. Kosong untuk video/musik/GIF/SVG.
    orig: RefCell<Option<Pixbuf>>,
    tx: Cell<Transform>,
    edit_btn: MenuButton,
    /// Rotasi video: GtkVideo tak bisa diputar, jadi video yang diputar/dibalik digambar ulang lewat GtkPicture + transformasi GSK
    /// di dalam Fixed (tanpa kontrol bawaan; spasi, F11, panah tetap bekerja). Tanpa perubahan, GtkVideo biasa dipakai.
    is_video: Cell<bool>,
    /// Keadaan sebelum potong terakhir (foto asli + transformasi), untuk Batalkan potong / Setel ulang. Potong sendiri tak bisa untuk GIF animasi.
    crop_undo: RefCell<Option<(Pixbuf, Transform)>>,
    animating: Cell<bool>,
    /// Potong dengan mouse: lapisan gambar seleksi di atas foto + bilah Terapkan/Batal. `sel` = (x0, y0, x1, y1) koordinat widget foto.
    crop_area: gtk::DrawingArea,
    crop_bar: GBox,
    sel: Cell<Option<(f64, f64, f64, f64)>>,
    crop_on: Cell<bool>,
    zoom_btn: ToggleButton,
    vblank: GBox,
    vfix: gtk::Fixed,
    vpic: gtk::Picture,
    vlast: Cell<(i32, i32, Transform)>,
}

impl Media {
    fn open_file(self: &Rc<Self>, path: &Path) {
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        let mut v = util::media_list(&dir);
        if !v.iter().any(|p| p == path) { v.push(path.to_path_buf()); }
        while let Some(c) = self.list.first_child() { self.list.remove(&c); }
        for p in &v {
            let l = Label::new(Some(&p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
            l.set_xalign(0.0);
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            l.set_margin_top(5);
            l.set_margin_bottom(5);
            l.set_margin_start(8);
            l.set_margin_end(8);
            self.list.append(&l);
        }
        let idx = v.iter().position(|p| p == path).unwrap_or(0);
        *self.files.borrow_mut() = v;
        self.play(idx);
    }

    fn play(self: &Rc<Self>, idx: usize) {
        let Some(path) = self.files.borrow().get(idx).cloned() else { return };
        self.cur.set(Some(idx));
        *self.crop_undo.borrow_mut() = None;
        self.animating.set(false);
        self.crop_mode(false);
        self.gen.set(self.gen.get() + 1);
        let g = self.gen.get();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.win.set_title(Some(&format!("{name} — DS Media")));
        if let Some(row) = self.list.row_at_index(idx as i32) { self.list.select_row(Some(&row)); }
        match util::kind_of(&path) {
            Kind::Image => {
                self.is_video.set(false);
                self.video.set_filename(None::<&Path>);
                self.load_image(&path);
                self.stack.set_visible_child_name("image");
            }
            _ => {
                self.pic.set_filename(None::<&Path>);
                *self.orig.borrow_mut() = None;
                self.tx.set(Transform::default());
                self.is_video.set(util::kind_of(&path) == Kind::Video);
                self.edit_btn.set_sensitive(self.is_video.get());
                self.video.set_autoplay(true);
                self.video.set_filename(Some(&path));
                self.stack.set_visible_child_name("video");
                // Putar otomatis berkas berikutnya saat selesai.
                let me = self.clone();
                glib::timeout_add_local(Duration::from_millis(700), move || {
                    if me.gen.get() != g { return glib::ControlFlow::Break; }
                    if let Some(s) = me.video.media_stream() {
                        if s.is_ended() { me.step(1, false); return glib::ControlFlow::Break; }
                    }
                    glib::ControlFlow::Continue
                });
            }
        }
        self.update_status();
    }

    fn update_status(&self) {
        let Some(i) = self.cur.get() else { self.status.set_text(""); return };
        let (n, lbl) = (self.files.borrow().len(), self.tx.get().label());
        self.status.set_text(&if lbl.is_empty() { format!("{} / {}", i + 1, n) } else { format!("{} / {} · {}", i + 1, n, lbl) });
    }

    /// Muat foto sebagai Pixbuf supaya bisa diputar/dibalik. GIF (animasi) dan SVG (vektor) tetap lewat GtkPicture apa adanya, tanpa menu Edit.
    fn load_image(self: &Rc<Self>, path: &Path) {
        self.tx.set(Transform::default());
        let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
        if ext == "gif" {
            if let Ok(anim) = PixbufAnimation::from_file(path) {
                if !anim.is_static_image() { self.play_anim(anim); return; }
            }
        }
        // SVG dimuat lewat pemuat librsvg (librsvg2-common ada di daftar paket) pada ukuran bawaannya, jadi bisa diedit; bila gagal, tampil apa adanya lewat GtkPicture.
        let pb = Pixbuf::from_file(path).ok().map(|p| p.apply_embedded_orientation().unwrap_or(p));
        match pb {
            Some(pb) => {
                *self.orig.borrow_mut() = Some(pb);
                self.edit_btn.set_sensitive(true);
                self.refresh();
            }
            None => {
                *self.orig.borrow_mut() = None;
                self.edit_btn.set_sensitive(false);
                self.pic.set_filename(Some(path));
            }
        }
    }

    /// GIF animasi: frame diambil dari `PixbufAnimation` tiap 30 ms (hanya diganti bila sudah waktunya), lalu lewat jalur
    /// foto yang sama, jadi putar/balik juga berlaku. Berhenti sendiri saat berkas lain dibuka (`gen` berubah).
    /// Simpan sebagai… menyimpan frame yang sedang tampil; Simpan (timpa) tidak tersedia untuk GIF.
    fn play_anim(self: &Rc<Self>, anim: PixbufAnimation) {
        let g = self.gen.get();
        self.animating.set(true);
        let iter = anim.iter(None);
        *self.orig.borrow_mut() = Some(iter.pixbuf());
        self.edit_btn.set_sensitive(true);
        self.refresh();
        let me = self.clone();
        glib::timeout_add_local(Duration::from_millis(30), move || {
            if me.gen.get() != g { return glib::ControlFlow::Break; }
            if iter.advance(std::time::SystemTime::now()) {
                *me.orig.borrow_mut() = Some(iter.pixbuf());
                me.refresh();
            }
            glib::ControlFlow::Continue
        });
    }

    fn transformed(orig: &Pixbuf, t: Transform) -> Option<Pixbuf> {
        let pb = if t.flip { orig.flip(true)? } else { orig.clone() };
        match t.rot % 4 {
            1 => pb.rotate_simple(PixbufRotation::Clockwise),
            2 => pb.rotate_simple(PixbufRotation::Upsidedown),
            3 => pb.rotate_simple(PixbufRotation::Counterclockwise),
            _ => Some(pb),
        }
        .map(|p| Self::tone(p, t))
    }

    /// Kecerahan/kontras (foto saja) lewat tabel pencarian di `imgedit::adjust_rgb`.
    fn tone(pb: Pixbuf, t: Transform) -> Pixbuf {
        if !t.has_tone() { return pb; }
        let (w, h, rs, n) = (pb.width() as usize, pb.height() as usize, pb.rowstride() as usize, pb.n_channels() as usize);
        let mut data = pb.read_pixel_bytes().to_vec();
        imgedit::adjust_rgb(&mut data, n, rs, w, h, t.bright, t.contrast);
        Pixbuf::from_bytes(&glib::Bytes::from_owned(data), pb.colorspace(), pb.has_alpha(), pb.bits_per_sample(), pb.width(), pb.height(), pb.rowstride())
    }

    fn refresh(&self) {
        if let Some(pb) = self.current_pixbuf() { self.pic.set_paintable(Some(&gdk::Texture::for_pixbuf(&pb))); }
        self.update_status();
    }

    fn current_pixbuf(&self) -> Option<Pixbuf> {
        let o = self.orig.borrow();
        Self::transformed(o.as_ref()?, self.tx.get())
    }

    fn current_path(&self) -> Option<PathBuf> { self.cur.get().and_then(|i| self.files.borrow().get(i).cloned()) }

    /// Terapkan satu operasi rotasi/balik pada foto yang sedang tampil (tak berbuat apa-apa untuk video/musik).
    fn edit(&self, f: impl Fn(&mut Transform)) {
        if self.orig.borrow().is_none() {
            if self.is_video.get() {
                let mut t = self.tx.get();
                f(&mut t);
                t.bright = 0; // kecerahan/kontras hanya untuk foto
                t.contrast = 0;
                self.tx.set(t);
                self.apply_video();
            }
            return;
        }
        let mut t = self.tx.get();
        f(&mut t);
        self.tx.set(t);
        self.refresh();
    }

    /// Dialog Potong: margin dalam persen dari tiap sisi pada tampilan saat ini (sudah termasuk putaran/kecerahan).
    /// Hasilnya menggantikan foto di layar; Batalkan potong / Setel ulang mengembalikannya. Berkas baru berubah saat disimpan.
    fn crop_dialog(self: &Rc<Self>) {
        if self.orig.borrow().is_none() {
            if self.is_video.get() { ui::info(&self.win, "Potong hanya untuk foto."); }
            return;
        }
        if self.animating.get() { ui::info(&self.win, "Potong tidak tersedia untuk GIF animasi."); return; }
        let win = gtk::Window::builder().title("Potong foto").modal(true).transient_for(&self.win).default_width(320).build();
        let vb = GBox::new(Orientation::Vertical, 10);
        ui::margins(&vb, 16);
        let grid = gtk::Grid::new();
        grid.set_row_spacing(8);
        grid.set_column_spacing(10);
        let mut spins: Vec<gtk::SpinButton> = Vec::new();
        for (i, name) in ["Kiri (%)", "Atas (%)", "Kanan (%)", "Bawah (%)"].iter().enumerate() {
            let l = Label::new(Some(name));
            l.set_xalign(0.0);
            let s = gtk::SpinButton::with_range(0.0, 90.0, 1.0);
            s.set_hexpand(true);
            grid.attach(&l, 0, i as i32, 1, 1);
            grid.attach(&s, 1, i as i32, 1, 1);
            spins.push(s);
        }
        let hint = Label::new(Some("Bagian yang dibuang dari tiap tepi, persen dari ukuran saat ini."));
        hint.set_xalign(0.0);
        hint.set_wrap(true);
        hint.add_css_class("dim-label");
        let row = GBox::new(Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        let (cancel, ok) = (Button::with_label("Batal"), Button::with_label("Potong"));
        ok.add_css_class("suggested-action");
        row.append(&cancel);
        row.append(&ok);
        vb.append(&grid);
        vb.append(&hint);
        vb.append(&row);
        win.set_child(Some(&vb));
        { let w = win.clone(); cancel.connect_clicked(move |_| w.close()); }
        {
            let (me, w) = (self.clone(), win.clone());
            ok.connect_clicked(move |_| {
                let v: Vec<u8> = spins.iter().map(|s| s.value() as u8).collect();
                let Some(cur) = me.current_pixbuf() else { return };
                let Some((x, y, cw, ch)) = imgedit::crop_rect(cur.width(), cur.height(), v[0], v[1], v[2], v[3]) else {
                    ui::info(&w, "Margin terlalu besar: tidak ada gambar yang tersisa.");
                    return;
                };
                if me.commit_crop(&cur, x, y, cw, ch) { w.close(); }
            });
        }
        win.present();
    }

    /// Ganti foto di layar dengan potongan (x, y, lebar, tinggi) dari `cur` (tampilan saat ini); simpan keadaan lama untuk dibatalkan.
    fn commit_crop(&self, cur: &Pixbuf, x: i32, y: i32, cw: i32, ch: i32) -> bool {
        let Some(sub) = cur.new_subpixbuf(x, y, cw, ch).copy() else { return false };
        let before = self.orig.borrow().clone().map(|o| (o, self.tx.get()));
        if self.crop_undo.borrow().is_none() { *self.crop_undo.borrow_mut() = before; }
        *self.orig.borrow_mut() = Some(sub);
        self.tx.set(Transform::default());
        self.refresh();
        true
    }

    /// Mode potong dengan mouse: tampilan dipaksa "pas layar" supaya petakan koordinat seleksi -> piksel foto (`imgedit::widget_to_image_rect`) benar.
    fn crop_mode(&self, on: bool) {
        self.crop_on.set(on);
        self.sel.set(None);
        self.crop_area.set_visible(on);
        self.crop_bar.set_visible(on);
        self.crop_area.queue_draw();
    }

    fn start_crop_mouse(&self) {
        if self.orig.borrow().is_none() {
            if self.is_video.get() { ui::info(&self.win, "Potong hanya untuk foto."); }
            return;
        }
        if self.animating.get() { ui::info(&self.win, "Potong tidak tersedia untuk GIF animasi."); return; }
        self.zoom_btn.set_active(false);
        self.crop_mode(true);
    }

    fn apply_crop_mouse(&self) {
        let Some(sel) = self.sel.get() else { ui::info(&self.win, "Seret di atas foto untuk memilih area, lalu tekan Potong."); return };
        let Some(cur) = self.current_pixbuf() else { return };
        match imgedit::widget_to_image_rect(self.pic.width() as f64, self.pic.height() as f64, cur.width() as f64, cur.height() as f64, sel) {
            Some((x, y, w, h)) => { if self.commit_crop(&cur, x, y, w, h) { self.crop_mode(false); } }
            None => ui::info(&self.win, "Area terlalu kecil atau di luar foto."),
        }
    }

    /// Kembalikan foto sebelum potong (dan transformasinya). Mengembalikan true bila ada yang dipulihkan.
    fn undo_crop(&self) -> bool {
        let Some((o, t)) = self.crop_undo.borrow_mut().take() else { return false };
        *self.orig.borrow_mut() = Some(o);
        self.tx.set(t);
        self.refresh();
        true
    }

    fn save_as(self: &Rc<Self>) {
        let Some(path) = self.current_path() else { return };
        if self.orig.borrow().is_none() {
            if self.is_video.get() {
                if self.tx.get().is_identity() { ui::info(&self.win, "Belum ada putaran/balik untuk disimpan."); return; }
                let me = self.clone();
                ui::choose_file(&self.win, true, &imgedit::suggest_name(&path), move |dst| me.save_video(&path, &dst));
            }
            return;
        }
        let me = self.clone();
        ui::choose_file(&self.win, true, &imgedit::suggest_name(&path), move |dst| me.write(&dst, false));
    }

    /// Simpan video terputar ke `dst` lewat ffmpeg di thread terpisah; hasil dilaporkan lewat dialog setelah selesai.
    fn save_video(self: &Rc<Self>, src: &Path, dst: &Path) {
        let (src, dst, t) = (src.to_path_buf(), dst.to_path_buf(), self.tx.get());
        self.status.set_text("Menyimpan video…");
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        { let (s, d) = (src.clone(), dst.clone()); std::thread::spawn(move || { let _ = tx.send(videoedit::run(&s, &d, &t)); }); }
        let me = self.clone();
        glib::timeout_add_local(Duration::from_millis(200), move || match rx.try_recv() {
            Ok(r) => {
                me.update_status();
                match r {
                    Ok(()) => ui::info(&me.win, &format!("Tersimpan: {}", dst.display())),
                    Err(e) => ui::info(&me.win, &format!("Gagal menyimpan video: {e}")),
                }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(_) => glib::ControlFlow::Break,
        });
    }

    fn save_over(self: &Rc<Self>) {
        let Some(path) = self.current_path() else { return };
        if self.orig.borrow().is_none() { if self.is_video.get() { ui::info(&self.win, "Video tidak ditimpa: pakai Simpan sebagai… (ffmpeg mengenkode ulang ke berkas baru)."); } return; }
        if self.tx.get().is_identity() { ui::info(&self.win, "Belum ada perubahan untuk disimpan."); return; }
        if imgedit::save_format(&path).1.is_some() { ui::info(&self.win, "Format ini tidak bisa ditulis ulang. Pakai Simpan sebagai…"); return; }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let jpeg = if imgedit::save_format(&path).0 == "jpeg" { "\nJPEG dikompresi ulang saat disimpan." } else { "" };
        let me = self.clone();
        ui::choice(&self.win, "Timpa berkas?", &format!("\"{name}\" akan ditimpa dengan hasil putaran/balik.{jpeg}"), &["Batal", "Timpa"], move |i| { if i == 1 { me.write(&path, true); } });
    }

    /// Tampilkan video menurut `tx`: identitas = GtkVideo biasa; selain itu GtkPicture yang diputar/dibalik.
    fn apply_video(&self) {
        if self.tx.get().is_identity() {
            self.stack.set_visible_child_name("video");
        } else {
            if let Some(s) = self.video.media_stream() { self.vpic.set_paintable(Some(&s)); }
            self.stack.set_visible_child_name("video_rot");
            self.layout_rot();
        }
        self.update_status();
    }

    /// Ukuran bingkai video terputar: untuk 90°/270° lebar dan tinggi ditukar, lalu diputar mengelilingi pusat area.
    /// Matriks = T(pusat) · R · S(balik) · T(-pusat bingkai); balik dulu, putar kemudian (sama dengan `Transform`).
    fn layout_rot(&self) {
        let t = self.tx.get();
        let (w, h) = (self.vblank.width() as f32, self.vblank.height() as f32);
        if w <= 0.0 || h <= 0.0 { return; }
        let (rw, rh) = if t.rot % 2 == 1 { (h, w) } else { (w, h) };
        self.vpic.set_size_request(rw as i32, rh as i32);
        let tr = gtk::gsk::Transform::new()
            .translate(&gtk::graphene::Point::new(w / 2.0, h / 2.0))
            .rotate(t.degrees() as f32)
            .scale(if t.flip { -1.0 } else { 1.0 }, 1.0)
            .translate(&gtk::graphene::Point::new(-rw / 2.0, -rh / 2.0));
        self.vfix.set_child_transform(&self.vpic, Some(&tr));
    }

    fn write(&self, dst: &Path, over: bool) {
        let Some(pb) = self.current_pixbuf() else { return };
        let dst = imgedit::with_save_ext(dst);
        match pb.savev(&dst, imgedit::save_format(&dst).0, &[]) {
            Ok(()) => {
                if over {
                    *self.orig.borrow_mut() = Some(pb);
                    self.tx.set(Transform::default());
                    self.refresh();
                }
                ui::info(&self.win, &format!("Tersimpan: {}", dst.display()));
            }
            Err(e) => ui::info(&self.win, &format!("Gagal menyimpan: {e}")),
        }
    }

    /// Pindah `d` berkas; `wrap` = berputar di ujung daftar.
    fn step(self: &Rc<Self>, d: i32, wrap: bool) {
        let n = self.files.borrow().len() as i32;
        if n == 0 { return; }
        let cur = self.cur.get().map(|c| c as i32).unwrap_or(0);
        let mut next = cur + d;
        if next < 0 || next >= n { if wrap { next = (next + n) % n; } else { return; } }
        self.play(next as usize);
    }

    fn toggle_play(&self) {
        if let Some(s) = self.video.media_stream() { if s.is_playing() { s.pause(); } else { s.play(); } }
    }
}

/// Satu baris menu Edit: ikon tema GTK + teks di kiri, petunjuk pintasan di kanan; menutup popover lalu menjalankan aksi.
fn menu_item(vb: &GBox, pop: &Popover, icon: &str, text: &str, hint: &str, act: impl Fn() + 'static) {
    ui::menu_item_icon(vb, pop, Some(icon), text, hint, true, act);
}

fn build(app: &Application) {
    let win = ApplicationWindow::builder().application(app).title("DS Media").default_width(1000).default_height(640).build();
    let video = gtk::Video::new();
    video.set_hexpand(true);
    video.set_vexpand(true);
    let pic = gtk::Picture::new();
    pic.set_can_shrink(true);
    let pic_scroll = ScrolledWindow::builder().child(&pic).hexpand(true).vexpand(true).build();
    let empty = Label::new(Some("Buka berkas media (Ctrl+O) atau pilih dari DS Files."));
    let stack = Stack::new();
    stack.add_named(&empty, Some("empty"));
    stack.add_named(&video, Some("video"));
    // Lapisan potong: gambar peredup di luar seleksi + bilah Terapkan/Batal (keduanya tersembunyi di luar mode potong)
    let crop_area = gtk::DrawingArea::new();
    crop_area.set_hexpand(true);
    crop_area.set_vexpand(true);
    crop_area.set_visible(false);
    let crop_bar = GBox::new(Orientation::Horizontal, 8);
    crop_bar.add_css_class("osd");
    crop_bar.set_halign(gtk::Align::Center);
    crop_bar.set_valign(gtk::Align::End);
    crop_bar.set_margin_bottom(14);
    ui::margins(&crop_bar, 8);
    let (crop_cancel, crop_ok) = (Button::with_label("Batal (Esc)"), Button::with_label("Potong (Enter)"));
    crop_bar.append(&Label::new(Some("Seret di foto untuk memilih area")));
    crop_bar.append(&crop_cancel);
    crop_bar.append(&crop_ok);
    crop_bar.set_visible(false);
    let img_ov = gtk::Overlay::new();
    img_ov.set_child(Some(&pic_scroll));
    img_ov.add_overlay(&crop_area);
    img_ov.add_overlay(&crop_bar);
    let b_zoom = ToggleButton::with_label("100%");
    stack.add_named(&img_ov, Some("image"));
    // Bingkai video terputar: `vblank` hanya penentu ukuran; Fixed ada di atasnya sebagai overlay yang tak ikut diukur.
    let vblank = GBox::new(Orientation::Vertical, 0);
    vblank.set_hexpand(true);
    vblank.set_vexpand(true);
    let vfix = gtk::Fixed::new();
    let vpic = gtk::Picture::new();
    vpic.set_can_shrink(true);
    vpic.set_content_fit(gtk::ContentFit::Contain);
    vfix.put(&vpic, 0.0, 0.0);
    let vover = gtk::Overlay::new();
    vover.set_child(Some(&vblank));
    vover.add_overlay(&vfix);
    vover.set_measure_overlay(&vfix, false);
    vover.set_overflow(gtk::Overflow::Hidden);
    stack.add_named(&vover, Some("video_rot"));
    stack.set_visible_child_name("empty");

    let list = ListBox::new();
    let side = ScrolledWindow::builder().child(&list).min_content_width(240).vexpand(true).build();
    let status = Label::new(None);
    let edit_btn = MenuButton::new();
    edit_btn.set_label("Edit");
    edit_btn.set_tooltip_text(Some("Edit: putar & balik (foto dan video)"));
    edit_btn.set_sensitive(false);

    let m = Rc::new(Media { win: win.clone(), video: video.clone(), pic: pic.clone(), stack: stack.clone(), list: list.clone(), status: status.clone(),
        files: RefCell::new(Vec::new()), cur: Cell::new(None), gen: Cell::new(0),
        orig: RefCell::new(None), tx: Cell::new(Transform::default()), edit_btn: edit_btn.clone(),
        is_video: Cell::new(false), crop_undo: RefCell::new(None), animating: Cell::new(false),
        crop_area: crop_area.clone(), crop_bar: crop_bar.clone(), sel: Cell::new(None), crop_on: Cell::new(false), zoom_btn: b_zoom.clone(), vblank: vblank.clone(), vfix: vfix.clone(), vpic: vpic.clone(), vlast: Cell::new((0, 0, Transform::default())) });
    {
        let m2 = m.clone();
        crop_area.set_draw_func(move |_, cr, w, h| {
            let Some((x0, y0, x1, y1)) = m2.sel.get() else { return };
            let (l, t, r, b) = (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.5);
            cr.rectangle(0.0, 0.0, w as f64, h as f64);
            cr.rectangle(l, t, r - l, b - t);
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            let _ = cr.fill();
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
            cr.set_line_width(1.5);
            cr.rectangle(l, t, r - l, b - t);
            let _ = cr.stroke();
        });
        let g = gtk::GestureDrag::new();
        {
            let m3 = m.clone();
            g.connect_drag_update(move |g, dx, dy| {
                if let Some((sx, sy)) = g.start_point() { m3.sel.set(Some((sx, sy, sx + dx, sy + dy))); m3.crop_area.queue_draw(); }
            });
        }
        crop_area.add_controller(g);
        { let m3 = m.clone(); crop_ok.connect_clicked(move |_| m3.apply_crop_mouse()); }
        { let m3 = m.clone(); crop_cancel.connect_clicked(move |_| m3.crop_mode(false)); }
    }
    // Atur ulang letak video terputar saat ukuran area berubah (jendela diubah ukurannya, layar penuh).
    {
        let m = m.clone();
        vblank.add_tick_callback(move |b, _| {
            let cur = (b.width(), b.height(), m.tx.get());
            if m.is_video.get() && m.vlast.get() != cur { m.vlast.set(cur); m.layout_rot(); }
            glib::ControlFlow::Continue
        });
    }

    let hb = HeaderBar::new();
    let b_open = Button::with_label("Buka");
    let b_prev = Button::from_icon_name("media-skip-backward-symbolic");
    let b_next = Button::from_icon_name("media-skip-forward-symbolic");
    b_prev.set_tooltip_text(Some("Sebelumnya (←)"));
    b_next.set_tooltip_text(Some("Berikutnya (→)"));
    let b_list = ToggleButton::with_label("Daftar");
    b_list.set_active(true);
    b_zoom.set_tooltip_text(Some("Foto: ukuran asli / pas layar"));
    hb.pack_start(&b_open);
    hb.pack_start(&b_prev);
    hb.pack_start(&b_next);
    hb.pack_end(&b_list);
    hb.pack_end(&b_zoom);
    hb.pack_end(&edit_btn);
    hb.pack_end(&status);
    win.set_titlebar(Some(&hb));

    // Menu Edit (popover). Bilah judul/tombol jendela tidak diubah.
    let pop = Popover::new();
    let vb = GBox::new(Orientation::Vertical, 2);
    ui::margins(&vb, 6);
    menu_item(&vb, &pop, "object-rotate-left-symbolic", "Putar kiri 90°", "L", { let m = m.clone(); move || m.edit(|t| t.rotate_ccw()) });
    menu_item(&vb, &pop, "object-rotate-right-symbolic", "Putar kanan 90°", "R", { let m = m.clone(); move || m.edit(|t| t.rotate_cw()) });
    menu_item(&vb, &pop, "view-refresh-symbolic", "Putar 180°", "", { let m = m.clone(); move || m.edit(|t| t.rotate_180()) });
    vb.append(&gtk::Separator::new(Orientation::Horizontal));
    menu_item(&vb, &pop, "object-flip-horizontal-symbolic", "Balik horizontal", "", { let m = m.clone(); move || m.edit(|t| t.flip_horizontal()) });
    menu_item(&vb, &pop, "object-flip-vertical-symbolic", "Balik vertikal", "", { let m = m.clone(); move || m.edit(|t| t.flip_vertical()) });
    vb.append(&gtk::Separator::new(Orientation::Horizontal));
    menu_item(&vb, &pop, "display-brightness-symbolic", "Lebih cerah", "", { let m = m.clone(); move || m.edit(|t| t.brighter(1)) });
    menu_item(&vb, &pop, "display-brightness-symbolic", "Lebih gelap", "", { let m = m.clone(); move || m.edit(|t| t.brighter(-1)) });
    menu_item(&vb, &pop, "view-reveal-symbolic", "Kontras naik", "", { let m = m.clone(); move || m.edit(|t| t.more_contrast(1)) });
    menu_item(&vb, &pop, "view-conceal-symbolic", "Kontras turun", "", { let m = m.clone(); move || m.edit(|t| t.more_contrast(-1)) });
    vb.append(&gtk::Separator::new(Orientation::Horizontal));
    menu_item(&vb, &pop, "edit-cut-symbolic", "Potong dengan mouse", "", { let m = m.clone(); move || m.start_crop_mouse() });
    menu_item(&vb, &pop, "edit-cut-symbolic", "Potong (angka)…", "", { let m = m.clone(); move || m.crop_dialog() });
    menu_item(&vb, &pop, "edit-undo-symbolic", "Batalkan potong", "", { let m = m.clone(); move || { m.undo_crop(); } });
    menu_item(&vb, &pop, "edit-undo-symbolic", "Setel ulang", "", { let m = m.clone(); move || { m.undo_crop(); m.edit(|t| t.reset()); } });
    vb.append(&gtk::Separator::new(Orientation::Horizontal));
    menu_item(&vb, &pop, "document-save-as-symbolic", "Simpan sebagai…", "Ctrl+Shift+S", { let m = m.clone(); move || m.save_as() });
    menu_item(&vb, &pop, "document-save-symbolic", "Simpan (timpa)…", "", { let m = m.clone(); move || m.save_over() });
    pop.set_child(Some(&vb));
    edit_btn.set_popover(Some(&pop));

    let body = GBox::new(Orientation::Horizontal, 0);
    body.append(&side);
    body.append(&stack);
    win.set_child(Some(&body));

    { let m = m.clone(); list.connect_row_activated(move |_, row| m.play(row.index() as usize)); }
    { let m = m.clone(); b_prev.connect_clicked(move |_| m.step(-1, true)); }
    { let m = m.clone(); b_next.connect_clicked(move |_| m.step(1, true)); }
    { let side = side.clone(); b_list.connect_toggled(move |b| side.set_visible(b.is_active())); }
    { let pic = pic.clone(); b_zoom.connect_toggled(move |b| {
        pic.set_can_shrink(!b.is_active());
        pic.set_halign(if b.is_active() { gtk::Align::Center } else { gtk::Align::Fill });
        pic.set_valign(if b.is_active() { gtk::Align::Center } else { gtk::Align::Fill });
    }); }
    {
        let m = m.clone();
        b_open.connect_clicked(move |_| { let m2 = m.clone(); ui::choose_file(&m.win, false, "", move |p| m2.open_file(&p)); });
    }

    let key = gtk::EventControllerKey::new();
    key.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let (m, b_zoom) = (m.clone(), b_zoom.clone());
        key.connect_key_pressed(move |_, k, _, st| {
            let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
            if m.crop_on.get() && k == gdk::Key::Escape { m.crop_mode(false); }
            else if m.crop_on.get() && (k == gdk::Key::Return || k == gdk::Key::KP_Enter) { m.apply_crop_mouse(); }
            else if k == gdk::Key::space { m.toggle_play(); }
            else if k == gdk::Key::Right || k == gdk::Key::Page_Down { m.step(1, true); }
            else if k == gdk::Key::Left || k == gdk::Key::Page_Up { m.step(-1, true); }
            else if k == gdk::Key::F11 { let f = m.win.is_fullscreen(); m.win.set_fullscreened(!f); }
            else if k == gdk::Key::Escape && m.win.is_fullscreen() { m.win.set_fullscreened(false); }
            else if k == gdk::Key::z || k == gdk::Key::Z { b_zoom.set_active(!b_zoom.is_active()); }
            else if ctrl && st.contains(gdk::ModifierType::SHIFT_MASK) && k.to_lower() == gdk::Key::s { m.save_as(); }
            else if !ctrl && k.to_lower() == gdk::Key::l { m.edit(|t| t.rotate_ccw()); }
            else if !ctrl && k.to_lower() == gdk::Key::r { m.edit(|t| t.rotate_cw()); }
            else if ctrl && k.to_lower() == gdk::Key::o { let m2 = m.clone(); ui::choose_file(&m.win, false, "", move |p| m2.open_file(&p)); }
            else { return glib::Propagation::Proceed; }
            glib::Propagation::Stop
        });
    }
    win.add_controller(key);

    if let Some(p) = std::env::args().nth(1).map(PathBuf::from) { if p.is_file() { m.open_file(&p); } }
    win.present();
}

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("id.seriand.media").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(build);
    app.run_with_args::<&str>(&[])
}
