//! DS Text: editor teks bergaya VS Code.
//! - Tab: Ctrl+N baru, Ctrl+W tutup, Ctrl+Tab / Ctrl+PgUp / Ctrl+PgDn pindah, Alt+1..9 lompat; titik "•" = belum disimpan.
//! - Sidebar folder (Explorer): Ctrl+Shift+O buka folder, Ctrl+B tampil/sembunyi, klik berkas = buka di tab,
//!   klik kanan = berkas baru / folder baru / ganti nama / hapus.
//! - Buka (Ctrl+O), simpan (Ctrl+S), simpan sebagai (Ctrl+Shift+S), cari & ganti (Ctrl+F), bungkus baris, undo/redo.
//! - Nomor baris (gutter kiri, tombol "No.") dan penyorot sintaks (Rust, C/C++, Python, JS/TS, Java, Go, JSON, Shell, konfigurasi, Markdown, HTML/XML, CSS)
//!   menurut nama/ekstensi berkas; berkas > 400 ribu karakter tidak disorot.
//! Argumen: `ds-text [folder] [berkas...]`.
use dsapps::{highlight::{self, Kind, Lang}, ui, util};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, Application, ApplicationWindow, Box as GBox, Button, DrawingArea, Entry, HeaderBar, Label, Notebook, Orientation, Paned, ScrolledWindow,
          TextBuffer, TextSearchFlags, TextView, ToggleButton, TreeIter, TreeStore, TreeView, TreeViewColumn, WrapMode};
use std::{cell::{Cell, RefCell}, collections::HashSet, path::{Path, PathBuf}, rc::Rc, time::Duration};

const FONT_PX: f64 = 14.0;
const HL_MAX_CHARS: i32 = 400_000;
const KINDS: [Kind; 7] = [Kind::Comment, Kind::String, Kind::Number, Kind::Keyword, Kind::Type, Kind::Function, Kind::Meta];

fn tag_name(k: Kind) -> &'static str {
    match k {
        Kind::Comment => "hl-comment", Kind::String => "hl-string", Kind::Number => "hl-number", Kind::Keyword => "hl-keyword",
        Kind::Type => "hl-type", Kind::Function => "hl-function", Kind::Meta => "hl-meta",
    }
}

// ---------------------------------------------------------------------------------------------
// Satu dokumen (isi satu tab)
// ---------------------------------------------------------------------------------------------
struct Ed {
    win: ApplicationWindow,
    status: Label,
    page: ScrolledWindow,
    buf: TextBuffer,
    view: TextView,
    gutter: DrawingArea,
    title: Label,
    path: RefCell<Option<PathBuf>>,
    modified: Cell<bool>,
    lang: Cell<Option<Lang>>,
    hl_dirty: Cell<bool>,
    active: Cell<bool>,
}

impl Ed {
    fn name(&self) -> String {
        self.path.borrow().as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Tanpa judul".into())
    }

    fn pristine(&self) -> bool { self.path.borrow().is_none() && !self.modified.get() && self.buf.char_count() == 0 }

    fn update_title(&self) {
        let name = self.name();
        self.title.set_text(&format!("{}{name}", if self.modified.get() { "• " } else { "" }));
        self.title.set_tooltip_text(self.path.borrow().as_ref().map(|p| p.to_string_lossy().to_string()).as_deref());
        let lang = self.path.borrow().as_ref().and_then(|p| highlight::lang_for(p));
        if lang != self.lang.get() { self.lang.set(lang); self.hl_dirty.set(true); }
        if self.active.get() {
            self.win.set_title(Some(&format!("{}{name} — DS Text", if self.modified.get() { "• " } else { "" })));
            self.update_status();
        }
    }

    /// Terapkan warna sintaks ke seluruh isi buffer (dipanggil dari timer, bukan tiap ketukan).
    fn rehighlight(&self) {
        let (s, e) = self.buf.bounds();
        for k in KINDS { self.buf.remove_tag_by_name(tag_name(k), &s, &e); }
        let Some(lang) = self.lang.get() else { return };
        if self.buf.char_count() > HL_MAX_CHARS { return; }
        let text = self.buf.text(&s, &e, false);
        let mut a = self.buf.start_iter();
        let mut pos = 0usize;
        for sp in highlight::highlight(lang, text.as_str()) {
            a.forward_chars((sp.start - pos) as i32);
            let mut b = a.clone();
            b.forward_chars((sp.end - sp.start) as i32);
            self.buf.apply_tag_by_name(tag_name(sp.kind), &a, &b);
            a = b.clone();
            pos = sp.end;
        }
    }

    fn update_gutter(&self) {
        let digits = self.buf.line_count().to_string().len().max(3) as i32;
        self.gutter.set_content_width(digits * (FONT_PX * 0.62).ceil() as i32 + 18);
        self.gutter.queue_draw();
    }

    /// Gambar nomor baris; hanya baris pertama dari tiap baris buffer yang bernomor (baris terbungkus tidak).
    fn draw_gutter(&self, cr: &cairo::Context, w: i32, h: i32) {
        cr.set_source_rgba(0.5, 0.5, 0.55, 0.35);
        cr.rectangle(w as f64 - 1.0, 0.0, 1.0, h as f64);
        let _ = cr.fill();
        cr.select_font_face("monospace", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(FONT_PX);
        let adv = FONT_PX * 0.602;
        let cur = self.buf.iter_at_offset(self.buf.cursor_position()).line();
        let vis = self.view.visible_rect();
        let (mut it, _) = self.view.line_at_y(vis.y());
        let draw = |it: &gtk::TextIter| -> bool {
            let r = self.view.iter_location(it);
            let (_, wy) = self.view.buffer_to_window_coords(gtk::TextWindowType::Left, 0, r.y());
            if wy > h { return false; }
            let txt = (it.line() + 1).to_string();
            if it.line() == cur { cr.set_source_rgba(0.35, 0.55, 0.9, 1.0); } else { cr.set_source_rgba(0.5, 0.5, 0.55, 0.9); }
            let y = wy as f64 + (r.height() as f64 - FONT_PX * 1.164) / 2.0 + FONT_PX * 0.928;
            cr.move_to(w as f64 - 9.0 - adv * txt.len() as f64, y);
            let _ = cr.show_text(&txt);
            true
        };
        loop {
            if !draw(&it) { break; }
            let prev = it.line();
            if !it.forward_line() {
                if it.line() > prev { draw(&it); } // baris kosong terakhir setelah "\n"
                break;
            }
        }
    }

    fn update_status(&self) {
        if !self.active.get() { return; }
        let it = self.buf.iter_at_offset(self.buf.cursor_position());
        let lang = self.lang.get().map(|l| format!("   ·   {}", l.name())).unwrap_or_default();
        self.status.set_text(&format!("Baris {}, Kolom {}   ·   {} baris{lang}", it.line() + 1, it.line_offset() + 1, self.buf.line_count()));
    }

    fn load(&self, p: &Path) {
        match std::fs::metadata(p) {
            Ok(m) if m.len() > 20 * 1024 * 1024 => { ui::info(&self.win, "Berkas lebih dari 20 MB; terlalu besar untuk DS Text."); return; }
            Err(e) => { ui::info(&self.win, &format!("Tidak bisa membuka berkas:\n{e}")); return; }
            _ => {}
        }
        match std::fs::read(p) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).to_string();
                self.buf.begin_irreversible_action();
                self.buf.set_text(&text);
                self.buf.end_irreversible_action();
                self.buf.place_cursor(&self.buf.start_iter());
                *self.path.borrow_mut() = Some(p.to_path_buf());
                self.modified.set(false);
                self.update_title();
                self.update_status();
            }
            Err(e) => ui::info(&self.win, &format!("Tidak bisa membaca berkas:\n{e}")),
        }
    }

    fn save_to(&self, p: &Path) -> bool {
        let (s, e) = self.buf.bounds();
        let text = self.buf.text(&s, &e, false);
        match std::fs::write(p, text.as_str()) {
            Ok(()) => { *self.path.borrow_mut() = Some(p.to_path_buf()); self.modified.set(false); self.update_title(); true }
            Err(e) => { ui::info(&self.win, &format!("Gagal menyimpan:\n{e}")); false }
        }
    }

    /// Simpan; `done(true)` bila berhasil. Tanpa nama berkas: tampilkan dialog "Simpan sebagai".
    fn save(self: &Rc<Self>, done: impl Fn(bool) + 'static) {
        let cur = self.path.borrow().clone();
        match cur {
            Some(p) => done(self.save_to(&p)),
            None => self.save_as(done),
        }
    }

    fn save_as(self: &Rc<Self>, done: impl Fn(bool) + 'static) {
        let me = self.clone();
        let name = if self.path.borrow().is_some() { self.name() } else { "tanpa-judul.txt".into() };
        ui::choose_file(&self.win, true, &name, move |p| done(me.save_to(&p)));
    }
}

fn make_ed(win: &ApplicationWindow, status: &Label, wrap: bool, nums: bool) -> Rc<Ed> {
    let buf = TextBuffer::new(None);
    let view = TextView::with_buffer(&buf);
    view.set_monospace(true);
    view.set_left_margin(8);
    view.set_right_margin(8);
    view.set_top_margin(6);
    view.set_bottom_margin(6);
    view.set_wrap_mode(if wrap { WrapMode::WordChar } else { WrapMode::None });
    view.add_css_class("ds-text-view");
    // Warna sintaks: nada menengah supaya terbaca di tema terang maupun gelap
    for (k, color, italic, bold) in [(Kind::Comment, "#7a8190", true, false), (Kind::String, "#3f9f5a", false, false), (Kind::Number, "#d0802c", false, false),
                                      (Kind::Keyword, "#b061cf", false, true), (Kind::Type, "#3b86d8", false, false), (Kind::Function, "#1fa3a8", false, false), (Kind::Meta, "#c29a2c", false, false)] {
        let style = if italic { gtk::pango::Style::Italic } else { gtk::pango::Style::Normal };
        let weight = if bold { 700 } else { 400 };
        buf.create_tag(Some(tag_name(k)), &[("foreground", &color), ("style", &style), ("weight", &weight)]);
    }
    let gutter = DrawingArea::new();
    gutter.set_visible(nums);
    view.set_gutter(gtk::TextWindowType::Left, Some(&gutter));
    let page = ScrolledWindow::builder().child(&view).hexpand(true).vexpand(true).build();
    let title = Label::new(Some("Tanpa judul"));
    title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    title.set_max_width_chars(24);
    let ed = Rc::new(Ed { win: win.clone(), status: status.clone(), page: page.clone(), buf: buf.clone(), view, gutter: gutter.clone(), title,
        path: RefCell::new(None), modified: Cell::new(false), lang: Cell::new(None), hl_dirty: Cell::new(false), active: Cell::new(false) });
    { let ed = ed.clone(); gutter.set_draw_func(move |_, cr, w, h| ed.draw_gutter(cr, w, h)); }
    { let ed = ed.clone(); buf.connect_changed(move |_| { ed.modified.set(true); ed.hl_dirty.set(true); ed.update_title(); ed.update_status(); ed.update_gutter(); }); }
    { let ed = ed.clone(); buf.connect_cursor_position_notify(move |_| { ed.update_status(); ed.gutter.queue_draw(); }); }
    {
        let adj = page.vadjustment();
        let g = gutter.clone();
        adj.connect_value_changed(move |_| g.queue_draw());
        let g = gutter.clone();
        adj.connect_changed(move |_| g.queue_draw());
    }
    ed.update_gutter();
    ed
}

// ---------------------------------------------------------------------------------------------
// Jendela: tab + sidebar folder
// ---------------------------------------------------------------------------------------------
struct Shell {
    win: ApplicationWindow,
    nb: Notebook,
    status: Label,
    find: Entry,
    repl: Entry,
    eds: RefCell<Vec<Rc<Ed>>>,
    store: TreeStore,
    tree: TreeView,
    root: RefCell<Option<PathBuf>>,
    folder_label: Label,
    hint: Label,
    wrap: Cell<bool>,
    nums: Cell<bool>,
}

const COL_NAME: i32 = 0;
const COL_PATH: i32 = 1;
const COL_DIR: i32 = 2;
const COL_ICON: i32 = 3;

impl Shell {
    fn cur(&self) -> Option<Rc<Ed>> {
        let w = self.nb.nth_page(self.nb.current_page())?;
        self.eds.borrow().iter().find(|e| e.page.upcast_ref::<gtk::Widget>() == &w).cloned()
    }

    fn sync_active(&self) {
        let cur = self.cur();
        let eds: Vec<Rc<Ed>> = self.eds.borrow().clone();
        for e in &eds { e.active.set(cur.as_ref().map(|c| Rc::ptr_eq(c, e)).unwrap_or(false)); }
        if let Some(c) = cur { c.update_title(); c.update_status(); c.gutter.queue_draw(); }
    }

    // ---- tab ----
    /// Buka `path` di tab (pindah ke tab yang sudah ada / pakai tab kosong), atau tab kosong baru bila `None`.
    fn new_tab(self: &Rc<Self>, path: Option<PathBuf>) -> Rc<Ed> {
        if let Some(p) = &path {
            let found = self.eds.borrow().iter().find(|e| e.path.borrow().as_deref() == Some(p.as_path())).cloned();
            if let Some(e) = found {
                if let Some(n) = self.nb.page_num(&e.page) { self.nb.set_current_page(Some(n)); }
                return e;
            }
            if let Some(c) = self.cur() {
                if c.pristine() && p.is_file() { c.load(p); return c; }
            }
        }
        let ed = make_ed(&self.win, &self.status, self.wrap.get(), self.nums.get());
        self.eds.borrow_mut().push(ed.clone());
        let close = Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.set_focusable(false);
        let tab = GBox::new(Orientation::Horizontal, 6);
        tab.append(&ui::tab_icon("text-x-generic-symbolic"));
        tab.append(&ed.title);
        tab.append(&close);
        { let (sh, ed) = (self.clone(), ed.clone()); close.connect_clicked(move |_| sh.close_tab(&ed)); }
        let idx = self.nb.append_page(&ed.page, Some(&tab));
        self.nb.set_tab_reorderable(&ed.page, true);
        self.nb.set_current_page(Some(idx));
        self.sync_active();
        if let Some(p) = path {
            if p.is_file() { ed.load(&p); }
            else if !p.exists() { *ed.path.borrow_mut() = Some(p); ed.update_title(); }
        }
        ed.view.grab_focus();
        ed
    }

    fn remove_tab(self: &Rc<Self>, ed: &Rc<Ed>) {
        if let Some(n) = self.nb.page_num(&ed.page) { self.nb.remove_page(Some(n)); }
        self.eds.borrow_mut().retain(|e| !Rc::ptr_eq(e, ed));
        if self.eds.borrow().is_empty() { self.new_tab(None); } else { self.sync_active(); }
    }

    fn close_tab(self: &Rc<Self>, ed: &Rc<Ed>) {
        if !ed.modified.get() { self.remove_tab(ed); return; }
        if let Some(n) = self.nb.page_num(&ed.page) { self.nb.set_current_page(Some(n)); }
        let (sh, ed) = (self.clone(), ed.clone());
        ui::choice(&self.win, "Perubahan belum disimpan", &format!("Simpan perubahan pada \"{}\" sebelum menutup?", ed.name()), &["Batal", "Buang", "Simpan"], move |i| {
            if i == 1 { sh.remove_tab(&ed); }
            else if i == 2 { let (sh2, ed2) = (sh.clone(), ed.clone()); ed.save(move |ok| if ok { sh2.remove_tab(&ed2); }); }
        });
    }

    fn switch_by(&self, delta: i32) {
        let n = self.nb.n_pages() as i32;
        if n < 2 { return; }
        let cur = self.nb.current_page().unwrap_or(0) as i32;
        self.nb.set_current_page(Some((cur + delta).rem_euclid(n) as u32));
    }

    fn open_dialog(self: &Rc<Self>) {
        let sh = self.clone();
        ui::choose_file(&self.win, false, "", move |p| { sh.new_tab(Some(p)); });
    }

    fn open_folder_dialog(self: &Rc<Self>) {
        let sh = self.clone();
        ui::choose_folder(&self.win, move |p| sh.open_folder(p));
    }

    fn apply_wrap(&self, on: bool) {
        self.wrap.set(on);
        for e in self.eds.borrow().iter() { e.view.set_wrap_mode(if on { WrapMode::WordChar } else { WrapMode::None }); e.gutter.queue_draw(); }
    }

    fn apply_nums(&self, on: bool) {
        self.nums.set(on);
        for e in self.eds.borrow().iter() { e.gutter.set_visible(on); }
    }

    // ---- Explorer ----
    fn col_str(&self, it: &TreeIter, col: i32) -> String { self.store.value(it, col).get::<String>().unwrap_or_default() }
    fn col_dir(&self, it: &TreeIter) -> bool { self.store.value(it, COL_DIR).get::<bool>().unwrap_or(false) }

    fn open_folder(self: &Rc<Self>, dir: PathBuf) {
        let name = dir.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_else(|| "/".into());
        self.folder_label.set_text(&name);
        self.folder_label.set_tooltip_text(Some(&dir.to_string_lossy()));
        self.hint.set_visible(false);
        *self.root.borrow_mut() = Some(dir.clone());
        self.fill(None, &dir);
    }

    /// Isi anak-anak `parent` (None = akar) dengan isi `dir`: folder dulu, lalu berkas, urut abjad. `.git` disembunyikan.
    fn fill(&self, parent: Option<&TreeIter>, dir: &Path) {
        match parent {
            Some(p) => { while let Some(c) = self.store.iter_children(Some(p)) { self.store.remove(&c); } }
            None => self.store.clear(),
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut items: Vec<(String, PathBuf, bool)> = rd.flatten()
            .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
            .filter(|(n, _)| n != ".git")
            .map(|(n, p)| { let d = p.is_dir(); (n, p, d) })
            .collect();
        items.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        for (name, path, is_dir) in items {
            let it = self.store.append(parent);
            let icon = if is_dir { "folder-symbolic" } else { "text-x-generic-symbolic" };
            self.store.set(&it, &[(COL_NAME as u32, &name), (COL_PATH as u32, &path.to_string_lossy().to_string()), (COL_DIR as u32, &is_dir), (COL_ICON as u32, &icon)]);
            if is_dir {
                let ph = self.store.append(Some(&it)); // pengganti supaya panah ekspansi muncul; diisi saat dibuka
                self.store.set(&ph, &[(COL_NAME as u32, &""), (COL_PATH as u32, &""), (COL_DIR as u32, &false), (COL_ICON as u32, &"")]);
            }
        }
    }

    fn on_expand(&self, it: &TreeIter) {
        let Some(first) = self.store.iter_children(Some(it)) else { return };
        if self.col_str(&first, COL_PATH).is_empty() {
            let dir = PathBuf::from(self.col_str(it, COL_PATH));
            self.fill(Some(it), &dir);
        }
    }

    fn find_iter(&self, parent: Option<&TreeIter>, target: &str) -> Option<TreeIter> {
        let it = match parent { Some(p) => self.store.iter_children(Some(p)), None => self.store.iter_first() }?;
        loop {
            let p = self.col_str(&it, COL_PATH);
            if p == target { return Some(it); }
            if !p.is_empty() && self.col_dir(&it) && target.starts_with(&format!("{p}/")) {
                if let Some(r) = self.find_iter(Some(&it), target) { return Some(r); }
            }
            if !self.store.iter_next(&it) { return None; }
        }
    }

    /// Muat ulang seluruh pohon, mempertahankan folder yang sedang terbuka.
    fn refresh_tree(&self) {
        let Some(root) = self.root.borrow().clone() else { return };
        let mut open: Vec<String> = Vec::new();
        self.tree.map_expanded_rows(|_, path| {
            if let Some(it) = self.store.iter(path) { open.push(self.col_str(&it, COL_PATH)); }
        });
        open.sort_by_key(|p| p.len());
        let open: HashSet<String> = open.into_iter().collect::<HashSet<_>>();
        let mut order: Vec<String> = open.into_iter().collect();
        order.sort_by_key(|p| p.len());
        self.fill(None, &root);
        for p in order {
            if let Some(it) = self.find_iter(None, &p) { self.tree.expand_row(&self.store.path(&it), false); }
        }
    }

    fn row_at(&self, x: f64, y: f64) -> Option<(PathBuf, bool)> {
        let (bx, by) = self.tree.convert_widget_to_bin_window_coords(x as i32, y as i32);
        let (tp, _, _, _) = self.tree.path_at_pos(bx, by)?;
        let tp = tp?;
        let it = self.store.iter(&tp)?;
        self.tree.selection().select_path(&tp);
        Some((PathBuf::from(self.col_str(&it, COL_PATH)), self.col_dir(&it)))
    }

    fn context_menu(self: &Rc<Self>, x: f64, y: f64) {
        let Some(root) = self.root.borrow().clone() else { return };
        let target = self.row_at(x, y);
        let dir = match &target {
            Some((p, true)) => p.clone(),
            Some((p, false)) => p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| root.clone()),
            None => root.clone(),
        };
        let pop = gtk::Popover::new();
        pop.set_parent(&self.tree);
        pop.set_has_arrow(false);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let vb = GBox::new(Orientation::Vertical, 0);
        let add = |icon: &str, label: &str, f: Box<dyn Fn()>| {
            ui::menu_item_icon(&vb, &pop, Some(icon), label, "", true, move || f());
        };
        { let (sh, d) = (self.clone(), dir.clone()); add("document-new-symbolic", "Berkas baru…", Box::new(move || sh.new_entry(&d, false))); }
        { let (sh, d) = (self.clone(), dir.clone()); add("folder-new-symbolic", "Folder baru…", Box::new(move || sh.new_entry(&d, true))); }
        if let Some((p, is_dir)) = target {
            { let (sh, p) = (self.clone(), p.clone()); add("document-edit-symbolic", "Ganti nama…", Box::new(move || sh.rename_entry(&p))); }
            { let sh = self.clone(); add("user-trash-symbolic", "Hapus…", Box::new(move || sh.delete_entry(&p, is_dir))); }
        }
        { let sh = self.clone(); add("view-refresh-symbolic", "Muat ulang", Box::new(move || sh.refresh_tree())); }
        pop.set_child(Some(&vb));
        pop.connect_closed(|p| { let p = p.clone(); glib::idle_add_local_once(move || p.unparent()); });
        pop.popup();
    }

    fn new_entry(self: &Rc<Self>, dir: &Path, folder: bool) {
        let (sh, dir) = (self.clone(), dir.to_path_buf());
        ui::ask_text(&self.win, if folder { "Folder baru" } else { "Berkas baru" }, "Nama:", "", move |name| {
            let name = name.trim().to_string();
            if !util::valid_file_name(&name) { ui::info(&sh.win, "Nama tidak valid."); return; }
            let p = dir.join(&name);
            if p.exists() { ui::info(&sh.win, &format!("\"{name}\" sudah ada.")); return; }
            let r = if folder { std::fs::create_dir_all(&p) } else { std::fs::File::create(&p).map(|_| ()) };
            match r {
                Ok(()) => { sh.refresh_tree(); if !folder { sh.new_tab(Some(p)); } }
                Err(e) => ui::info(&sh.win, &format!("Gagal membuat:\n{e}")),
            }
        });
    }

    fn rename_entry(self: &Rc<Self>, old: &Path) {
        let (sh, old) = (self.clone(), old.to_path_buf());
        let cur = old.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        ui::ask_text(&self.win, "Ganti nama", "Nama baru:", &cur, move |name| {
            let name = name.trim().to_string();
            if !util::valid_file_name(&name) { ui::info(&sh.win, "Nama tidak valid."); return; }
            let Some(parent) = old.parent() else { return };
            let new = parent.join(&name);
            if new == old { return; }
            if new.exists() { ui::info(&sh.win, &format!("\"{name}\" sudah ada.")); return; }
            match std::fs::rename(&old, &new) {
                Ok(()) => {
                    for e in sh.eds.borrow().iter() {
                        let cur = e.path.borrow().clone();
                        if let Some(p) = cur {
                            if let Ok(rest) = p.strip_prefix(&old) {
                                *e.path.borrow_mut() = Some(if rest.as_os_str().is_empty() { new.clone() } else { new.join(rest) });
                                e.update_title();
                            }
                        }
                    }
                    sh.refresh_tree();
                }
                Err(e) => ui::info(&sh.win, &format!("Gagal mengganti nama:\n{e}")),
            }
        });
    }

    fn delete_entry(self: &Rc<Self>, p: &Path, is_dir: bool) {
        let (sh, p) = (self.clone(), p.to_path_buf());
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let msg = if is_dir { format!("Hapus folder \"{name}\" beserta seluruh isinya secara permanen?") } else { format!("Hapus \"{name}\" secara permanen?") };
        ui::choice(&self.win, "Hapus", &msg, &["Batal", "Hapus"], move |i| {
            if i != 1 { return; }
            let r = if is_dir { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            match r { Ok(()) => sh.refresh_tree(), Err(e) => ui::info(&sh.win, &format!("Gagal menghapus:\n{e}")) }
        });
    }

    // ---- cari & ganti (pada tab aktif) ----
    fn find_next(&self) -> bool {
        let Some(ed) = self.cur() else { return false };
        let q = self.find.text().to_string();
        if q.is_empty() { return false; }
        let from = match ed.buf.selection_bounds() {
            Some((_, end)) => end,
            None => ed.buf.iter_at_mark(&ed.buf.get_insert()),
        };
        let hit = from.forward_search(&q, TextSearchFlags::TEXT_ONLY, None).or_else(|| ed.buf.start_iter().forward_search(&q, TextSearchFlags::TEXT_ONLY, None));
        match hit {
            Some((s, e)) => { ed.buf.select_range(&s, &e); ed.view.scroll_mark_onscreen(&ed.buf.get_insert()); true }
            None => false,
        }
    }

    fn replace_one(&self) {
        let Some(ed) = self.cur() else { return };
        let q = self.find.text().to_string();
        if q.is_empty() { return; }
        let selected = ed.buf.selection_bounds().map(|(s, e)| ed.buf.text(&s, &e, false).to_string());
        if selected.as_deref() == Some(q.as_str()) {
            ed.buf.delete_selection(true, true);
            ed.buf.insert_at_cursor(&self.repl.text());
        }
        self.find_next();
    }

    fn replace_all(&self) {
        let Some(ed) = self.cur() else { return };
        let q = self.find.text().to_string();
        if q.is_empty() { return; }
        let (s, e) = ed.buf.bounds();
        let t = ed.buf.text(&s, &e, false).to_string();
        let n = t.matches(&q).count();
        if n > 0 { ed.buf.set_text(&t.replace(&q, self.repl.text().as_str())); }
        self.status.set_text(&format!("{n} penggantian"));
    }
}

fn build(app: &Application, args: Vec<PathBuf>) {
    let win = ApplicationWindow::builder().application(app).title("DS Text").default_width(1100).default_height(680).build();

    // Font tetap supaya gutter sejajar dengan teks
    let css = gtk::CssProvider::new();
    css.load_from_data(&format!(".ds-text-view {{ font-family: monospace; font-size: {FONT_PX}px; }}"));
    if let Some(d) = gdk::Display::default() { gtk::style_context_add_provider_for_display(&d, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION); }

    let status = Label::new(None);
    status.set_xalign(0.0);
    status.set_margin_start(8);
    status.set_margin_bottom(4);
    let (find, repl) = (Entry::new(), Entry::new());
    find.set_placeholder_text(Some("Cari"));
    repl.set_placeholder_text(Some("Ganti dengan"));

    // Sidebar
    let store = TreeStore::new(&[glib::Type::STRING, glib::Type::STRING, glib::Type::BOOL, glib::Type::STRING]);
    let tree = TreeView::with_model(&store);
    tree.set_headers_visible(false);
    tree.set_activate_on_single_click(true);
    {
        let col = TreeViewColumn::new();
        let ic = gtk::CellRendererPixbuf::new();
        let tx = gtk::CellRendererText::new();
        tx.set_ellipsize(gtk::pango::EllipsizeMode::End);
        col.pack_start(&ic, false);
        col.pack_start(&tx, true);
        col.add_attribute(&ic, "icon-name", COL_ICON);
        col.add_attribute(&tx, "text", COL_NAME);
        tree.append_column(&col);
    }
    let folder_label = Label::new(Some("EXPLORER"));
    folder_label.set_xalign(0.0);
    folder_label.set_hexpand(true);
    folder_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    folder_label.add_css_class("heading");
    let b_folder = Button::from_icon_name("folder-open-symbolic");
    b_folder.set_tooltip_text(Some("Buka folder (Ctrl+Shift+O)"));
    b_folder.add_css_class("flat");
    let b_refresh = Button::from_icon_name("view-refresh-symbolic");
    b_refresh.set_tooltip_text(Some("Muat ulang"));
    b_refresh.add_css_class("flat");
    let sb_head = GBox::new(Orientation::Horizontal, 2);
    ui::margins(&sb_head, 4);
    sb_head.append(&folder_label);
    sb_head.append(&b_folder);
    sb_head.append(&b_refresh);
    let hint = Label::new(Some("Belum ada folder yang dibuka.\nTekan Ctrl+Shift+O."));
    hint.set_wrap(true);
    hint.set_margin_top(12);
    hint.add_css_class("dim-label");
    let tree_scroll = ScrolledWindow::builder().child(&tree).vexpand(true).build();
    let sidebar = GBox::new(Orientation::Vertical, 0);
    sidebar.set_width_request(200);
    sidebar.append(&sb_head);
    sidebar.append(&hint);
    sidebar.append(&tree_scroll);

    // Tab
    let nb = Notebook::new();
    nb.set_scrollable(true);
    nb.set_hexpand(true);
    nb.set_vexpand(true);

    // Header
    let hb = HeaderBar::new();
    let (b_new, b_open, b_save) = (Button::with_label("Baru"), Button::with_label("Buka"), Button::with_label("Simpan"));
    let b_side = ToggleButton::with_label("Folder");
    b_side.set_active(true);
    b_side.set_tooltip_text(Some("Tampilkan/sembunyikan sidebar (Ctrl+B)"));
    let b_find = ToggleButton::with_label("Cari");
    let b_wrap = ToggleButton::with_label("Bungkus");
    b_wrap.set_active(true);
    let b_nums = ToggleButton::with_label("No.");
    b_nums.set_active(true);
    b_nums.set_tooltip_text(Some("Nomor baris"));
    hb.pack_start(&b_side);
    hb.pack_start(&b_new);
    hb.pack_start(&b_open);
    hb.pack_start(&b_save);
    hb.pack_end(&b_wrap);
    hb.pack_end(&b_nums);
    hb.pack_end(&b_find);
    win.set_titlebar(Some(&hb));

    // Bilah cari
    let bar = GBox::new(Orientation::Horizontal, 6);
    ui::margins(&bar, 6);
    let (b_next, b_rep, b_all) = (Button::with_label("Berikut"), Button::with_label("Ganti"), Button::with_label("Semua"));
    find.set_hexpand(true);
    repl.set_hexpand(true);
    for w in [find.upcast_ref::<gtk::Widget>(), repl.upcast_ref(), b_next.upcast_ref(), b_rep.upcast_ref(), b_all.upcast_ref()] { bar.append(w); }
    bar.set_visible(false);

    let right = GBox::new(Orientation::Vertical, 0);
    right.append(&bar);
    right.append(&nb);
    right.append(&status);
    let paned = Paned::new(Orientation::Horizontal);
    paned.set_start_child(Some(&sidebar));
    paned.set_end_child(Some(&right));
    paned.set_position(240);
    paned.set_shrink_start_child(false);
    paned.set_resize_start_child(false);
    win.set_child(Some(&paned));

    let sh = Rc::new(Shell { win: win.clone(), nb: nb.clone(), status: status.clone(), find: find.clone(), repl: repl.clone(), eds: RefCell::new(Vec::new()),
        store: store.clone(), tree: tree.clone(), root: RefCell::new(None), folder_label, hint, wrap: Cell::new(true), nums: Cell::new(true) });

    // Sambungan
    {
        let sh = sh.clone();
        nb.connect_switch_page(move |_, page, _| {
            let eds: Vec<Rc<Ed>> = sh.eds.borrow().clone();
            let mut cur = None;
            for e in &eds {
                let a = e.page.upcast_ref::<gtk::Widget>() == page;
                e.active.set(a);
                if a { cur = Some(e.clone()); }
            }
            if let Some(c) = cur {
                c.update_title();
                c.update_status();
                c.gutter.queue_draw();
                glib::idle_add_local_once(move || { c.view.grab_focus(); });
            }
        });
    }
    { let sh = sh.clone(); b_new.connect_clicked(move |_| { sh.new_tab(None); }); }
    { let sh = sh.clone(); b_open.connect_clicked(move |_| sh.open_dialog()); }
    { let sh = sh.clone(); b_save.connect_clicked(move |_| { if let Some(e) = sh.cur() { e.save(|_| {}); } }); }
    { let sh = sh.clone(); b_folder.connect_clicked(move |_| sh.open_folder_dialog()); }
    { let sh = sh.clone(); b_refresh.connect_clicked(move |_| sh.refresh_tree()); }
    { let s = sidebar.clone(); b_side.connect_toggled(move |b| s.set_visible(b.is_active())); }
    { let sh = sh.clone(); b_wrap.connect_toggled(move |b| sh.apply_wrap(b.is_active())); }
    { let sh = sh.clone(); b_nums.connect_toggled(move |b| sh.apply_nums(b.is_active())); }
    { let (bar, find) = (bar.clone(), find.clone()); b_find.connect_toggled(move |b| { bar.set_visible(b.is_active()); if b.is_active() { find.grab_focus(); } }); }
    { let sh = sh.clone(); b_next.connect_clicked(move |_| { sh.find_next(); }); }
    { let sh = sh.clone(); find.connect_activate(move |_| { sh.find_next(); }); }
    { let sh = sh.clone(); b_rep.connect_clicked(move |_| sh.replace_one()); }
    { let sh = sh.clone(); b_all.connect_clicked(move |_| sh.replace_all()); }

    // Explorer: klik = buka berkas / lipat-buka folder; klik kanan = menu
    {
        let sh = sh.clone();
        tree.connect_row_activated(move |tv, path, _| {
            let Some(it) = sh.store.iter(path) else { return };
            let p = sh.col_str(&it, COL_PATH);
            if p.is_empty() { return; }
            if sh.col_dir(&it) {
                if tv.row_expanded(path) { tv.collapse_row(path); } else { tv.expand_row(path, false); }
            } else { sh.new_tab(Some(PathBuf::from(p))); }
        });
    }
    { let sh = sh.clone(); tree.connect_row_expanded(move |_, it, _| sh.on_expand(it)); }
    {
        let g = gtk::GestureClick::new();
        g.set_button(3);
        let sh = sh.clone();
        g.connect_pressed(move |_, _, x, y| sh.context_menu(x, y));
        tree.add_controller(g);
    }

    // Penyorot sintaks: dijalankan paling sering tiap 150 ms, hanya untuk tab aktif yang berubah
    {
        let sh = sh.clone();
        glib::timeout_add_local(Duration::from_millis(150), move || {
            if let Some(e) = sh.cur() { if e.hl_dirty.replace(false) { e.rehighlight(); } }
            glib::ControlFlow::Continue
        });
    }

    // Pintasan (fase capture supaya tidak dimakan TextView)
    let key = gtk::EventControllerKey::new();
    key.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let (sh, b_find, b_side) = (sh.clone(), b_find.clone(), b_side.clone());
        key.connect_key_pressed(move |_, k, _, st| {
            let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = st.contains(gdk::ModifierType::SHIFT_MASK);
            let alt = st.contains(gdk::ModifierType::ALT_MASK);
            let lk = k.to_lower();
            if ctrl && !alt && lk == gdk::Key::s { if let Some(e) = sh.cur() { if shift { e.save_as(|_| {}); } else { e.save(|_| {}); } } }
            else if ctrl && shift && lk == gdk::Key::o { sh.open_folder_dialog(); }
            else if ctrl && lk == gdk::Key::o { sh.open_dialog(); }
            else if ctrl && lk == gdk::Key::n { sh.new_tab(None); }
            else if ctrl && lk == gdk::Key::w { if let Some(e) = sh.cur() { sh.close_tab(&e); } }
            else if ctrl && lk == gdk::Key::b { b_side.set_active(!b_side.is_active()); }
            else if ctrl && lk == gdk::Key::f { b_find.set_active(true); sh.find.grab_focus(); }
            else if ctrl && (k == gdk::Key::Page_Down || (k == gdk::Key::Tab && !shift)) { sh.switch_by(1); }
            else if ctrl && (k == gdk::Key::Page_Up || k == gdk::Key::ISO_Left_Tab || (k == gdk::Key::Tab && shift)) { sh.switch_by(-1); }
            else if alt && !ctrl && sh.nb.n_pages() > 1 && k.to_unicode().and_then(|c| c.to_digit(10)).map(|d| d >= 1).unwrap_or(false) {
                let d = k.to_unicode().and_then(|c| c.to_digit(10)).unwrap_or(1);
                sh.nb.set_current_page(Some((d - 1).min(sh.nb.n_pages() - 1)));
            }
            else if k == gdk::Key::Escape && b_find.is_active() { b_find.set_active(false); if let Some(e) = sh.cur() { e.view.grab_focus(); } }
            else { return glib::Propagation::Proceed; }
            glib::Propagation::Stop
        });
    }
    win.add_controller(key);

    // Tutup jendela: tab yang belum disimpan ditanyakan satu per satu
    {
        let sh = sh.clone();
        win.connect_close_request(move |w| {
            let dirty = sh.eds.borrow().iter().find(|e| e.modified.get()).cloned();
            let Some(ed) = dirty else { return glib::Propagation::Proceed };
            if let Some(n) = sh.nb.page_num(&ed.page) { sh.nb.set_current_page(Some(n)); }
            let w2 = w.clone();
            ui::choice(w, "Perubahan belum disimpan", &format!("Simpan perubahan pada \"{}\" sebelum menutup?", ed.name()), &["Batal", "Buang", "Simpan"], move |i| {
                if i == 1 { ed.modified.set(false); w2.close(); }
                else if i == 2 { let w3 = w2.clone(); ed.save(move |ok| if ok { w3.close(); }); }
            });
            glib::Propagation::Stop
        });
    }

    // Argumen: folder pertama dibuka di sidebar, berkas dibuka di tab
    let mut folder_done = false;
    for p in args {
        if p.is_dir() { if !folder_done { sh.open_folder(p); folder_done = true; } }
        else { sh.new_tab(Some(p)); }
    }
    if sh.eds.borrow().is_empty() { sh.new_tab(None); }
    sidebar.set_visible(true);
    win.present();
}

fn main() -> glib::ExitCode {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let app = Application::builder().application_id("id.seriand.text").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(move |a| build(a, args.clone()));
    app.run_with_args::<&str>(&[])
}
