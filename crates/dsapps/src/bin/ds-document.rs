//! DS Document: penampil PDF. Merender halaman lewat `pdftoppm`/`pdfinfo` (paket poppler-utils) di thread terpisah.
//! Pencarian teks: Ctrl+F (atau tombol Cari), Enter/F3 = berikutnya, Shift+Enter/Shift+F3 = sebelumnya, Esc = tutup.
//! Teks diindeks sekali per berkas lewat `pdftotext -bbox`; hasil disorot di halaman.
use dsapps::{pdfocr, pdfoutline, pdfsearch, ui, util};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, Application, ApplicationWindow, Box as GBox, Button, DrawingArea, Entry, HeaderBar, Label, Orientation, Overlay, ScrolledWindow, SearchEntry, ToggleButton};
use std::{cell::{Cell, RefCell}, path::{Path, PathBuf}, process::Command, rc::Rc, sync::{atomic::{AtomicU32, AtomicU64, Ordering}, mpsc, Arc}, time::Duration};

static SEQ: AtomicU64 = AtomicU64::new(0);

type Rendered = (u64, Result<Vec<u8>, String>);
type OutlineMsg = (PathBuf, Vec<pdfoutline::Item>);
type SearchMsg = (PathBuf, Result<Vec<Vec<pdfsearch::Word>>, String>);

fn render_page(path: &Path, page: u32, dpi: u32) -> Result<Vec<u8>, String> {
    let stem = std::env::temp_dir().join(format!("ds-document-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let (dpi_s, page_s) = (dpi.to_string(), page.to_string());
    let out = Command::new("pdftoppm")
        .args(["-png", "-singlefile", "-r", dpi_s.as_str(), "-f", page_s.as_str(), "-l", page_s.as_str()])
        .arg(path)
        .arg(&stem)
        .output()
        .map_err(|e| format!("pdftoppm tidak bisa dijalankan ({e}). Pasang paket poppler-utils."))?;
    let png = stem.with_extension("png");
    if !out.status.success() {
        let _ = std::fs::remove_file(&png);
        return Err(format!("Gagal merender halaman {page}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let data = std::fs::read(&png).map_err(|e| format!("Hasil render tidak terbaca: {e}"));
    let _ = std::fs::remove_file(&png);
    data
}

fn pdf_info(path: &Path) -> Result<(u32, (f64, f64)), String> {
    let out = Command::new("pdfinfo").args(["-f", "1", "-l", "1"]).arg(path).output()
        .map_err(|e| format!("pdfinfo tidak bisa dijalankan ({e}). Pasang paket poppler-utils."))?;
    if !out.status.success() { return Err(format!("Bukan PDF yang valid atau dikunci sandi: {}", String::from_utf8_lossy(&out.stderr).trim())); }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let pages = util::parse_pdf_pages(&text).ok_or("Jumlah halaman tidak terbaca")?;
    Ok((pages, util::parse_pdf_size(&text).unwrap_or((595.0, 842.0))))
}

struct Doc {
    win: ApplicationWindow,
    pic: gtk::Picture,
    scroll: ScrolledWindow,
    page_entry: Entry,
    total: Label,
    status: Label,
    path: RefCell<Option<PathBuf>>,
    pages: Cell<u32>,
    page: Cell<u32>,
    dpi: Cell<u32>,
    req: Cell<u64>,
    size_pts: Cell<(f64, f64)>,
    tx: mpsc::Sender<Rendered>,
    // pencarian
    area: DrawingArea,
    search_bar: GBox,
    search_entry: SearchEntry,
    search_count: Label,
    words: RefCell<Option<Vec<Vec<pdfsearch::Word>>>>,
    hits: RefCell<Vec<pdfsearch::Hit>>,
    cur: Cell<usize>,
    tex_dpi: Cell<u32>,
    req_dpi: Cell<u32>,
    indexing: Cell<bool>,
    no_text: Cell<bool>,
    scroll_pending: Cell<bool>,
    stx: mpsc::Sender<SearchMsg>,
    // daftar isi (bookmark PDF), dibaca sekali per berkas lewat `pdftohtml -xml`
    toc_side: ScrolledWindow,
    toc_list: gtk::ListBox,
    toc_btn: ToggleButton,
    outline: RefCell<Vec<pdfoutline::Item>>,
    otx: mpsc::Sender<OutlineMsg>,
    // OCR untuk PDF hasil pindai (tombol muncul bila PDF tak punya teks)
    b_ocr: Button,
    ocring: Cell<bool>,
    ocr_prog: Arc<AtomicU32>,
}

impl Doc {
    fn open(self: &Rc<Self>, p: &Path) {
        match pdf_info(p) {
            Ok((pages, size)) => {
                *self.path.borrow_mut() = Some(p.to_path_buf());
                self.pages.set(pages);
                self.size_pts.set(size);
                // berkas baru: indeks & hasil pencarian lama dibuang
                *self.words.borrow_mut() = None;
                self.hits.borrow_mut().clear();
                self.cur.set(0);
                self.indexing.set(false);
                self.no_text.set(false);
                self.ocring.set(false);
                self.b_ocr.set_visible(false);
                self.search_count.set_text("");
                self.clear_toc();
                { let (path, otx) = (p.to_path_buf(), self.otx.clone()); std::thread::spawn(move || { let it = pdfoutline::load(&path); let _ = otx.send((path, it)); }); }
                if self.search_bar.is_visible() { self.start_index(); }
                self.total.set_text(&format!("/ {pages}"));
                self.win.set_title(Some(&format!("{} — DS Document", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())));
                self.show(1);
            }
            Err(e) => self.status.set_text(&e),
        }
    }

    fn clear_toc(&self) {
        self.outline.borrow_mut().clear();
        while let Some(c) = self.toc_list.first_child() { self.toc_list.remove(&c); }
        self.toc_side.set_visible(false);
        self.toc_btn.set_sensitive(false);
    }

    /// Isi panel Daftar isi (indentasi per tingkat); item tanpa halaman tampil redup dan tak bisa diklik. Panel dibuka otomatis.
    fn fill_toc(&self, items: Vec<pdfoutline::Item>) {
        self.clear_toc();
        if items.is_empty() { return; }
        for it in &items {
            let l = Label::new(Some(&it.title));
            l.set_xalign(0.0);
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            l.set_tooltip_text(Some(&it.title));
            l.set_margin_start(8 + 14 * it.level as i32);
            l.set_margin_end(8);
            l.set_margin_top(4);
            l.set_margin_bottom(4);
            if it.page == 0 { l.add_css_class("dim-label"); }
            self.toc_list.append(&l);
        }
        *self.outline.borrow_mut() = items;
        self.toc_btn.set_sensitive(true);
        self.toc_btn.set_active(true);
        self.toc_side.set_visible(true);
    }

    fn show(self: &Rc<Self>, page: u32) {
        let Some(path) = self.path.borrow().clone() else { return };
        let page = page.clamp(1, self.pages.get().max(1));
        self.page.set(page);
        self.page_entry.set_text(&page.to_string());
        self.status.set_text("Merender…");
        let id = self.req.get() + 1;
        self.req.set(id);
        let (tx, dpi) = (self.tx.clone(), self.dpi.get());
        self.req_dpi.set(dpi);
        std::thread::spawn(move || { let _ = tx.send((id, render_page(&path, page, dpi))); });
    }

    fn zoom(self: &Rc<Self>, factor: f64) {
        let d = ((self.dpi.get() as f64) * factor).round().clamp(30.0, 600.0) as u32;
        self.dpi.set(d);
        self.show(self.page.get());
    }

    // ---- pencarian ----

    fn open_search(self: &Rc<Self>) {
        self.search_bar.set_visible(true);
        self.search_entry.grab_focus();
        if self.path.borrow().is_some() && self.words.borrow().is_none() { self.start_index(); }
        if !self.search_entry.text().is_empty() { self.run_search(); }
    }

    fn close_search(self: &Rc<Self>) {
        self.search_bar.set_visible(false);
        self.hits.borrow_mut().clear();
        self.cur.set(0);
        self.area.queue_draw();
        self.scroll.grab_focus();
    }

    /// Ekstrak teks + kotak kata di thread lain (sekali per berkas).
    /// OCR seluruh PDF (maks `pdfocr::MAX_PAGES` halaman pertama) di thread terpisah; hasilnya masuk ke jalur indeks yang sama dengan `pdftotext`.
    fn start_ocr(self: &Rc<Self>) {
        if self.ocring.get() { return; }
        let Some(path) = self.path.borrow().clone() else { return };
        let pages = self.pages.get();
        self.ocring.set(true);
        self.indexing.set(true);
        self.b_ocr.set_sensitive(false);
        self.ocr_prog.store(0, Ordering::Relaxed);
        let (tx, prog) = (self.stx.clone(), self.ocr_prog.clone());
        std::thread::spawn(move || { let r = pdfocr::ocr_pdf(&path, pages, &prog); let _ = tx.send((path, r)); });
    }

    fn start_index(self: &Rc<Self>) {
        if self.indexing.get() { return; }
        let Some(path) = self.path.borrow().clone() else { return };
        self.indexing.set(true);
        self.search_count.set_text("Mengindeks teks…");
        let tx = self.stx.clone();
        std::thread::spawn(move || {
            let r = Command::new("pdftotext").arg("-bbox").arg(&path).arg("-").output()
                .map_err(|e| format!("pdftotext tidak bisa dijalankan ({e}). Pasang paket poppler-utils."))
                .and_then(|o| {
                    if o.status.success() { Ok(pdfsearch::parse_bbox(&String::from_utf8_lossy(&o.stdout))) }
                    else { Err(format!("Gagal mengindeks teks: {}", String::from_utf8_lossy(&o.stderr).trim())) }
                });
            let _ = tx.send((path, r));
        });
    }

    fn run_search(self: &Rc<Self>) {
        let q = self.search_entry.text().to_string();
        if q.trim().is_empty() {
            self.hits.borrow_mut().clear();
            self.cur.set(0);
            self.search_count.set_text("");
            self.area.queue_draw();
            return;
        }
        if self.path.borrow().is_none() { self.search_count.set_text("Buka PDF dulu"); return; }
        let found = { let w = self.words.borrow(); w.as_ref().map(|p| pdfsearch::find(p, &q)) };
        match found {
            None => self.start_index(),
            Some(h) => {
                // mulai dari kecocokan pertama pada/setelah halaman yang sedang dibuka
                let start = h.iter().position(|x| x.page >= self.page.get()).unwrap_or(0);
                *self.hits.borrow_mut() = h;
                self.cur.set(start);
                self.update_count();
                self.goto_hit();
            }
        }
    }

    fn update_count(&self) {
        let n = self.hits.borrow().len();
        let t = if n == 0 {
            if self.no_text.get() { "PDF tanpa teks (hasil pindai?): tekan tombol OCR".to_string() } else { "Tidak ditemukan".to_string() }
        } else {
            format!("{} / {}{}", self.cur.get() + 1, n, if n >= pdfsearch::MAX_HITS { "+" } else { "" })
        };
        self.search_count.set_text(&t);
    }

    fn step(self: &Rc<Self>, dir: i64) {
        let n = self.hits.borrow().len();
        if n == 0 { return; }
        self.cur.set((self.cur.get() as i64 + dir).rem_euclid(n as i64) as usize);
        self.update_count();
        self.goto_hit();
    }

    /// Pindah ke halaman kecocokan aktif (bila perlu) lalu gulir ke sana.
    fn goto_hit(self: &Rc<Self>) {
        let page = self.hits.borrow().get(self.cur.get()).map(|h| h.page);
        let Some(page) = page else { self.area.queue_draw(); return };
        self.scroll_pending.set(true);
        if page != self.page.get() { self.show(page); } else { self.area.queue_draw(); self.scroll_to_hit(); }
    }

    fn scroll_to_hit(&self) {
        if !self.scroll_pending.replace(false) { return; }
        let hits = self.hits.borrow();
        let Some(h) = hits.get(self.cur.get()) else { return };
        if h.page != self.page.get() || h.rects.is_empty() { return; }
        let k = self.tex_dpi.get() as f64 / 72.0;
        let y0 = h.rects.iter().map(|r| r.1).fold(f64::MAX, f64::min) * k;
        let x0 = h.rects.iter().map(|r| r.0).fold(f64::MAX, f64::min) * k;
        let va = self.scroll.vadjustment();
        va.set_value((y0 - va.page_size() / 3.0).clamp(0.0, (va.upper() - va.page_size()).max(0.0)));
        let ha = self.scroll.hadjustment();
        if self.area.content_width() as f64 > ha.page_size() {
            ha.set_value((x0 - ha.page_size() / 3.0).clamp(0.0, (ha.upper() - ha.page_size()).max(0.0)));
        }
    }

    fn fit_width(self: &Rc<Self>) {
        let (w_pts, _) = self.size_pts.get();
        let avail = (self.scroll.width() - 24).max(100) as f64;
        self.dpi.set((avail / w_pts * 72.0).round().clamp(30.0, 600.0) as u32);
        self.show(self.page.get());
    }
}

fn build(app: &Application) {
    let win = ApplicationWindow::builder().application(app).title("DS Document").default_width(900).default_height(700).build();
    let pic = gtk::Picture::new();
    pic.set_can_shrink(false);
    pic.set_halign(gtk::Align::Center);
    pic.set_valign(gtk::Align::Start);
    // Lapisan sorotan di atas gambar halaman (ukuran & posisi sama dengan gambar)
    let area = DrawingArea::new();
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Start);
    area.set_can_target(false);
    let overlay = Overlay::new();
    overlay.set_child(Some(&pic));
    overlay.add_overlay(&area);
    let scroll = ScrolledWindow::builder().child(&overlay).hexpand(true).vexpand(true).build();

    // Bilah pencarian (tersembunyi sampai Ctrl+F)
    let search_entry = SearchEntry::new();
    search_entry.set_hexpand(true);
    // Properti ini baru ada di GTK 4.10, sedangkan Debian 12 masih 4.8.
    if search_entry.find_property("placeholder-text").is_some() { search_entry.set_property("placeholder-text", "Cari teks di PDF…"); }
    let search_count = Label::new(None);
    let b_ocr = Button::with_label("OCR");
    b_ocr.set_tooltip_text(Some("PDF ini tak punya teks: kenali teks dengan OCR (tesseract) supaya bisa dicari"));
    b_ocr.set_visible(false);
    let b_sprev = Button::from_icon_name("go-up-symbolic");
    let b_snext = Button::from_icon_name("go-down-symbolic");
    let b_sclose = Button::from_icon_name("window-close-symbolic");
    b_sprev.set_tooltip_text(Some("Hasil sebelumnya (Shift+Enter)"));
    b_snext.set_tooltip_text(Some("Hasil berikutnya (Enter)"));
    b_sclose.set_tooltip_text(Some("Tutup pencarian (Esc)"));
    let search_bar = GBox::new(Orientation::Horizontal, 6);
    ui::margins(&search_bar, 6);
    search_bar.append(&search_entry);
    search_bar.append(&search_count);
    search_bar.append(&b_ocr);
    search_bar.append(&b_sprev);
    search_bar.append(&b_snext);
    search_bar.append(&b_sclose);
    search_bar.set_visible(false);
    // Panel Daftar isi di kiri (tersembunyi bila PDF tak punya bookmark)
    let toc_list = gtk::ListBox::new();
    toc_list.set_selection_mode(gtk::SelectionMode::Single);
    toc_list.set_activate_on_single_click(true);
    let toc_side = ScrolledWindow::builder().child(&toc_list).min_content_width(230).vexpand(true).build();
    toc_side.set_visible(false);
    let toc_btn = ToggleButton::new();
    toc_btn.set_child(Some(&ui::icon_label_button("view-list-symbolic", "Daftar isi")));
    toc_btn.set_tooltip_text(Some("Daftar isi / bookmark PDF (F9)"));
    toc_btn.set_sensitive(false);
    let page_entry = Entry::new();
    page_entry.set_width_chars(4);
    page_entry.set_max_width_chars(5);
    let total = Label::new(Some("/ –"));
    let status = Label::new(None);
    status.set_xalign(0.0);
    status.set_margin_start(8);
    status.set_margin_bottom(4);

    let (tx, rx) = mpsc::channel::<Rendered>();
    let (stx, srx) = mpsc::channel::<SearchMsg>();
    let (otx, orx) = mpsc::channel::<OutlineMsg>();
    let d = Rc::new(Doc { win: win.clone(), pic: pic.clone(), scroll: scroll.clone(), page_entry: page_entry.clone(), total: total.clone(),
        status: status.clone(), path: RefCell::new(None), pages: Cell::new(0), page: Cell::new(1), dpi: Cell::new(110), req: Cell::new(0),
        size_pts: Cell::new((595.0, 842.0)), tx,
        area: area.clone(), search_bar: search_bar.clone(), search_entry: search_entry.clone(), search_count: search_count.clone(),
        words: RefCell::new(None), hits: RefCell::new(Vec::new()), cur: Cell::new(0), tex_dpi: Cell::new(110), req_dpi: Cell::new(110),
        indexing: Cell::new(false), no_text: Cell::new(false), scroll_pending: Cell::new(false), stx,
        toc_side: toc_side.clone(), toc_list: toc_list.clone(), toc_btn: toc_btn.clone(), outline: RefCell::new(Vec::new()), otx,
        b_ocr: b_ocr.clone(), ocring: Cell::new(false), ocr_prog: Arc::new(AtomicU32::new(0)) });

    // Gambar sorotan hasil pencarian untuk halaman yang tampil (kecocokan aktif = oranye)
    {
        let w = Rc::downgrade(&d);
        area.set_draw_func(move |_, cr, _, _| {
            let Some(d) = w.upgrade() else { return };
            let (k, page, cur) = (d.tex_dpi.get() as f64 / 72.0, d.page.get(), d.cur.get());
            for (i, h) in d.hits.borrow().iter().enumerate() {
                if h.page != page { continue; }
                if i == cur { cr.set_source_rgba(1.0, 0.55, 0.0, 0.45); } else { cr.set_source_rgba(1.0, 0.9, 0.0, 0.35); }
                for r in &h.rects {
                    cr.rectangle(r.0 * k, r.1 * k, (r.2 - r.0) * k, (r.3 - r.1) * k);
                    let _ = cr.fill();
                }
            }
        });
    }

    // Hasil render dari thread -> tekstur (hasil usang dibuang lewat nomor permintaan)
    {
        let d = d.clone();
        glib::timeout_add_local(Duration::from_millis(40), move || {
            if d.ocring.get() { d.search_count.set_text(&format!("OCR {}/{}…", d.ocr_prog.load(Ordering::Relaxed), d.pages.get().min(pdfocr::MAX_PAGES))); }
            while let Ok((id, res)) = rx.try_recv() {
                if id != d.req.get() { continue; }
                match res {
                    Ok(png) => match gdk::Texture::from_bytes(&glib::Bytes::from_owned(png)) {
                        Ok(t) => {
                            d.pic.set_paintable(Some(&t));
                            d.area.set_content_width(t.width());
                            d.area.set_content_height(t.height());
                            d.tex_dpi.set(d.req_dpi.get());
                            d.area.queue_draw();
                            d.status.set_text("");
                            if d.scroll_pending.get() {
                                // tunggu tata letak baru selesai agar rentang gulir sudah benar
                                let d2 = d.clone();
                                glib::timeout_add_local_once(Duration::from_millis(40), move || d2.scroll_to_hit());
                            }
                        }
                        Err(e) => d.status.set_text(&format!("Gambar halaman rusak: {e}")),
                    },
                    Err(e) => d.status.set_text(&e),
                }
            }
            while let Ok((p, items)) = orx.try_recv() {
                if d.path.borrow().as_ref() == Some(&p) { d.fill_toc(items); }
            }
            while let Ok((p, res)) = srx.try_recv() {
                let same = d.path.borrow().as_ref() == Some(&p);
                if !same { continue; }
                d.indexing.set(false);
                match res {
                    Ok(pages) => {
                        d.no_text.set(pages.iter().all(|w| w.is_empty()));
                        if d.ocring.replace(false) && d.pages.get() > pdfocr::MAX_PAGES {
                            d.status.set_text(&format!("OCR hanya untuk {} halaman pertama.", pdfocr::MAX_PAGES));
                        }
                        d.b_ocr.set_sensitive(true);
                        d.b_ocr.set_visible(d.no_text.get());
                        *d.words.borrow_mut() = Some(pages);
                        if d.search_bar.is_visible() && !d.search_entry.text().is_empty() { d.run_search(); } else { d.search_count.set_text(""); }
                    }
                    Err(e) => { d.ocring.set(false); d.b_ocr.set_sensitive(true); d.search_count.set_text(""); d.status.set_text(&e); }
                }
            }
            glib::ControlFlow::Continue
        });
    }

    let hb = HeaderBar::new();
    let b_open = ui::icon_label_button("document-open-symbolic", "Buka");
    let b_prev = Button::from_icon_name("go-previous-symbolic");
    let b_next = Button::from_icon_name("go-next-symbolic");
    let (b_out, b_in, b_fit) = (Button::from_icon_name("zoom-out-symbolic"), Button::from_icon_name("zoom-in-symbolic"), ui::icon_label_button("zoom-fit-best-symbolic", "Pas lebar"));
    b_out.set_tooltip_text(Some("Perkecil"));
    b_in.set_tooltip_text(Some("Perbesar"));
    let b_search = ui::icon_label_button("edit-find-symbolic", "Cari");
    b_search.set_tooltip_text(Some("Cari teks (Ctrl+F)"));
    b_prev.set_tooltip_text(Some("Halaman sebelumnya (PageUp)"));
    b_next.set_tooltip_text(Some("Halaman berikutnya (PageDown)"));
    hb.pack_start(&b_open);
    hb.pack_start(&b_prev);
    hb.pack_start(&page_entry);
    hb.pack_start(&total);
    hb.pack_start(&b_next);
    hb.pack_end(&b_in);
    hb.pack_end(&b_out);
    hb.pack_end(&b_fit);
    hb.pack_end(&b_search);
    hb.pack_end(&toc_btn);
    win.set_titlebar(Some(&hb));

    let root = GBox::new(Orientation::Vertical, 0);
    root.append(&search_bar);
    let body = GBox::new(Orientation::Horizontal, 0);
    body.append(&toc_side);
    body.append(&scroll);
    root.append(&body);
    root.append(&status);
    win.set_child(Some(&root));

    { let d = d.clone(); b_prev.connect_clicked(move |_| d.show(d.page.get().saturating_sub(1))); }
    { let d = d.clone(); b_next.connect_clicked(move |_| d.show(d.page.get() + 1)); }
    { let d = d.clone(); b_in.connect_clicked(move |_| d.zoom(1.25)); }
    { let d = d.clone(); b_out.connect_clicked(move |_| d.zoom(0.8)); }
    { let d = d.clone(); b_fit.connect_clicked(move |_| d.fit_width()); }
    { let d = d.clone(); b_search.connect_clicked(move |_| d.open_search()); }
    { let d = d.clone(); toc_btn.connect_toggled(move |b| d.toc_side.set_visible(b.is_active() && !d.outline.borrow().is_empty())); }
    {
        let d = d.clone();
        toc_list.connect_row_activated(move |_, row| {
            let page = d.outline.borrow().get(row.index() as usize).map(|i| i.page).unwrap_or(0);
            if page > 0 { d.show(page); }
        });
    }
    { let d = d.clone(); b_ocr.connect_clicked(move |_| d.start_ocr()); }
    { let d = d.clone(); b_sprev.connect_clicked(move |_| d.step(-1)); }
    { let d = d.clone(); b_snext.connect_clicked(move |_| d.step(1)); }
    { let d = d.clone(); b_sclose.connect_clicked(move |_| d.close_search()); }
    { let d = d.clone(); search_entry.connect_search_changed(move |_| d.run_search()); }
    { let d = d.clone(); search_entry.connect_activate(move |_| d.step(1)); }
    { let d = d.clone(); search_entry.connect_stop_search(move |_| d.close_search()); }
    {
        // Shift+Enter = hasil sebelumnya (Enter biasa ditangani sinyal activate)
        let ek = gtk::EventControllerKey::new();
        ek.set_propagation_phase(gtk::PropagationPhase::Capture);
        let d = d.clone();
        ek.connect_key_pressed(move |_, k, _, st| {
            let enter = k == gdk::Key::Return || k == gdk::Key::KP_Enter || k == gdk::Key::ISO_Enter;
            if enter && st.contains(gdk::ModifierType::SHIFT_MASK) { d.step(-1); glib::Propagation::Stop } else { glib::Propagation::Proceed }
        });
        search_entry.add_controller(ek);
    }
    { let d = d.clone(); page_entry.connect_activate(move |e| { if let Ok(n) = e.text().trim().parse::<u32>() { d.show(n); } d.scroll.grab_focus(); }); }
    { let d = d.clone(); b_open.connect_clicked(move |_| { let d2 = d.clone(); ui::choose_file(&d.win, false, "", move |p| d2.open(&p)); }); }

    let key = gtk::EventControllerKey::new();
    {
        let d = d.clone();
        key.connect_key_pressed(move |_, k, _, st| {
            let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = st.contains(gdk::ModifierType::SHIFT_MASK);
            // Saat mengetik di kolom cari/halaman, tombol biasa dibiarkan untuk kolom itu
            let typing = d.search_entry.focus_child().is_some() || d.page_entry.focus_child().is_some();
            if k == gdk::Key::F9 { d.toc_btn.set_active(!d.toc_btn.is_active()); }
            else if k == gdk::Key::F3 { d.step(if shift { -1 } else { 1 }); }
            else if ctrl && k.to_lower() == gdk::Key::f { d.open_search(); }
            else if typing && !ctrl { return glib::Propagation::Proceed; }
            else if k == gdk::Key::Page_Down || k == gdk::Key::Right { d.show(d.page.get() + 1); }
            else if k == gdk::Key::Page_Up || k == gdk::Key::Left { d.show(d.page.get().saturating_sub(1)); }
            else if k == gdk::Key::Home { d.show(1); }
            else if k == gdk::Key::End { d.show(d.pages.get()); }
            else if k == gdk::Key::plus || k == gdk::Key::equal || k == gdk::Key::KP_Add { d.zoom(1.25); }
            else if k == gdk::Key::minus || k == gdk::Key::KP_Subtract { d.zoom(0.8); }
            else if ctrl && k.to_lower() == gdk::Key::o { let d2 = d.clone(); ui::choose_file(&d.win, false, "", move |p| d2.open(&p)); }
            else { return glib::Propagation::Proceed; }
            glib::Propagation::Stop
        });
    }
    win.add_controller(key);

    if let Some(p) = std::env::args().nth(1).map(PathBuf::from) {
        if p.is_file() { d.open(&p); } else { status.set_text("Buka PDF dengan tombol Buka atau Ctrl+O."); }
    } else {
        status.set_text("Buka PDF dengan tombol Buka atau Ctrl+O.");
    }
    win.present();
}

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("id.seriand.document").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(build);
    app.run_with_args::<&str>(&[])
}
