//! DS Files: jelajah folder, kompres/ekstrak, buka (dengan aplikasi DS), salin/potong/tempel, ganti nama, Sampah, menu klik kanan, seret-dan-lepas.
use dsapps::{archive, ui, util::{self, Kind}};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, Application, ApplicationWindow, Box as GBox, Button, DropDown, Entry, Image, Label, ListBox, Orientation, Scale, ScrolledWindow, SelectionMode, ToggleButton};
use std::{cell::{Cell, RefCell}, path::{Path, PathBuf}, rc::Rc};

struct Fm {
    win: ApplicationWindow,
    list: ListBox,
    path_entry: Entry,
    status: Label,
    cur: RefCell<PathBuf>,
    items: RefCell<Vec<util::Entry>>,
    hidden: Cell<bool>,
    back: RefCell<Vec<PathBuf>>,
    fwd: RefCell<Vec<PathBuf>>,
    clip: RefCell<Option<(Vec<PathBuf>, bool)>>, // (sumber, potong?)
    dragging: Cell<bool>, // true selama seretan berasal dari jendela ini
}

fn home() -> PathBuf { std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")) }

/// Ikon dari tema GTK. Folder khusus di Beranda (Unduhan, Dokumen, ...) memakai ikonnya sendiri; arsip memakai ikon paket.
fn icon_for(e: &util::Entry) -> &'static str {
    if e.is_dir {
        if e.path.parent() == Some(home().as_path()) {
            match e.name.as_str() {
                "Downloads" => return "folder-download",
                "Documents" => return "folder-documents",
                "Pictures" => return "folder-pictures",
                "Music" => return "folder-music",
                "Videos" => return "folder-videos",
                "Desktop" => return "user-desktop",
                _ => {}
            }
        }
        return "folder";
    }
    if archive::detect(&e.path).is_some() { return "package-x-generic"; }
    match util::kind_of(&e.path) {
        Kind::Image => "image-x-generic",
        Kind::Audio => "audio-x-generic",
        Kind::Video => "video-x-generic",
        Kind::Pdf => "application-pdf",
        _ => "text-x-generic",
    }
}

fn fmt_time(t: Option<u64>) -> String {
    t.and_then(|s| glib::DateTime::from_unix_local(s as i64).ok())
        .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn row_for(it: &util::Entry) -> GBox {
    let row = GBox::new(Orientation::Horizontal, 10);
    row.set_margin_top(4);
    row.set_margin_bottom(4);
    row.set_margin_start(8);
    row.set_margin_end(8);
    let icon = Image::from_icon_name(icon_for(it));
    let name = Label::new(Some(&it.name));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let size = Label::new(Some(&if it.is_dir { String::new() } else { util::human_size(it.size) }));
    size.set_width_chars(10);
    size.set_xalign(1.0);
    size.add_css_class("dim-label");
    let when = Label::new(Some(&fmt_time(it.mtime)));
    when.set_width_chars(16);
    when.add_css_class("dim-label");
    row.append(&icon);
    row.append(&name);
    row.append(&size);
    row.append(&when);
    row
}

fn open_path(path: &Path) {
    let p = path.to_string_lossy().to_string();
    let prog = match util::kind_of(path) {
        Kind::Image | Kind::Audio | Kind::Video => Some("ds-media"),
        Kind::Pdf => Some("ds-document"),
        Kind::Text => Some("ds-text"),
        Kind::Other => None,
    };
    if let Some(prog) = prog { if util::spawn_detached(prog, &[&p]) { return; } }
    let uri = gio::File::for_path(path).uri();
    let _ = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>);
}

impl Fm {
    fn go(self: &Rc<Self>, p: PathBuf, record: bool) {
        let p = p.canonicalize().unwrap_or(p);
        if !p.is_dir() { return; }
        match util::list_dir(&p, self.hidden.get()) {
            Ok(v) => {
                if record {
                    let old = self.cur.borrow().clone();
                    if old != p { self.back.borrow_mut().push(old); self.fwd.borrow_mut().clear(); }
                }
                *self.cur.borrow_mut() = p.clone();
                *self.items.borrow_mut() = v;
                self.rebuild();
                self.path_entry.set_text(&p.to_string_lossy());
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
                self.win.set_title(Some(&format!("{name} — DS Files")));
            }
            Err(e) => ui::info(&self.win, &format!("Tidak bisa membuka {}:\n{e}", p.display())),
        }
    }

    fn refresh(self: &Rc<Self>) { let p = self.cur.borrow().clone(); self.go(p, false); }

    fn rebuild(&self) {
        while let Some(c) = self.list.first_child() { self.list.remove(&c); }
        for it in self.items.borrow().iter() { self.list.append(&row_for(it)); }
        self.status.set_text(&format!("{} item", self.items.borrow().len()));
    }

    fn selected(&self) -> Vec<PathBuf> {
        let items = self.items.borrow();
        self.list.selected_rows().iter().filter_map(|r| items.get(r.index() as usize).map(|e| e.path.clone())).collect()
    }

    fn activate(self: &Rc<Self>, idx: usize) {
        let it = self.items.borrow().get(idx).cloned();
        if let Some(it) = it { if it.is_dir { self.go(it.path, true); } else { open_path(&it.path); } }
    }

    fn up(self: &Rc<Self>) {
        let parent = self.cur.borrow().parent().map(|p| p.to_path_buf());
        if let Some(p) = parent { self.go(p, true); }
    }

    fn go_back(self: &Rc<Self>) {
        let prev = self.back.borrow_mut().pop();
        if let Some(p) = prev { let cur = self.cur.borrow().clone(); self.fwd.borrow_mut().push(cur); self.go(p, false); }
    }

    fn go_fwd(self: &Rc<Self>) {
        let next = self.fwd.borrow_mut().pop();
        if let Some(p) = next { let cur = self.cur.borrow().clone(); self.back.borrow_mut().push(cur); self.go(p, false); }
    }

    fn copy(&self, cut: bool) {
        let sel = self.selected();
        if sel.is_empty() { return; }
        self.status.set_text(&format!("{} item di papan klip{}", sel.len(), if cut { " (potong)" } else { "" }));
        *self.clip.borrow_mut() = Some((sel, cut));
    }

    fn paste(self: &Rc<Self>) {
        let Some((srcs, cut)) = self.clip.borrow().clone() else { return };
        let dir = self.cur.borrow().clone();
        self.transfer(srcs, &dir, cut);
        if cut { *self.clip.borrow_mut() = None; }
    }

    /// Salin atau pindahkan `srcs` ke folder `dir` (dipakai Tempel dan seret-dan-lepas). Nama bentrok diberi nomor.
    fn transfer(self: &Rc<Self>, srcs: Vec<PathBuf>, dir: &Path, cut: bool) {
        let mut errs: Vec<String> = Vec::new();
        for s in srcs {
            let Some(n) = s.file_name() else { continue };
            if cut && s.parent() == Some(dir) { continue; } // dipindah ke folder yang sama: tidak berbuat apa-apa
            let dst = util::unique_path(dir, &n.to_string_lossy());
            if dst.starts_with(&s) { errs.push(format!("{}: tidak bisa menyalin folder ke dalam dirinya sendiri", s.display())); continue; }
            let r = if cut { util::move_path(&s, &dst) } else { util::copy_recursive(&s, &dst) };
            if let Err(e) = r { errs.push(format!("{}: {e}", s.display())); }
        }
        self.refresh();
        if !errs.is_empty() { ui::info(&self.win, &errs.join("\n")); }
    }

    /// Baris folder yang akan menerima lepasan di posisi y (None = folder yang sedang dibuka). Folder yang ikut diseret tidak dihitung.
    fn drop_row(&self, y: f64) -> Option<gtk::ListBoxRow> {
        let r = self.list.row_at_y(y as i32)?;
        let is_dir = self.items.borrow().get(r.index() as usize).map(|e| e.is_dir).unwrap_or(false);
        if !is_dir || (self.dragging.get() && r.is_selected()) { None } else { Some(r) }
    }

    /// Folder tujuan lepas di posisi y: folder di bawah kursor, kalau tidak ada = folder yang sedang dibuka.
    fn drop_dir(&self, y: f64) -> PathBuf {
        if let Some(r) = self.drop_row(y) {
            if let Some(it) = self.items.borrow().get(r.index() as usize) { return it.path.clone(); }
        }
        self.cur.borrow().clone()
    }

    fn trash(self: &Rc<Self>) {
        let sel = self.selected();
        if sel.is_empty() { return; }
        let me = self.clone();
        ui::choice(&self.win, "Pindahkan ke Sampah", &format!("Pindahkan {} item ke Sampah?", sel.len()), &["Batal", "Ke Sampah"], move |i| {
            if i != 1 { return; }
            let mut errs: Vec<String> = Vec::new();
            for p in &sel {
                if let Err(e) = gio::File::for_path(p).trash(None::<&gio::Cancellable>) { errs.push(format!("{}: {e}", p.display())); }
            }
            me.refresh();
            if !errs.is_empty() { ui::info(&me.win, &errs.join("\n")); }
        });
    }

    fn rename(self: &Rc<Self>) {
        let sel = self.selected();
        if sel.len() != 1 { return; }
        let p = sel[0].clone();
        let old = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let me = self.clone();
        ui::ask_text(&self.win, "Ganti nama", "Nama baru:", &old, move |new| {
            if new.contains('/') { ui::info(&me.win, "Nama tidak boleh memuat '/'."); return; }
            if let Err(e) = std::fs::rename(&p, p.with_file_name(&new)) { ui::info(&me.win, &format!("Gagal mengganti nama: {e}")); }
            me.refresh();
        });
    }

    /// Menu klik kanan. Klik pada item yang belum terpilih memilihnya sendiri; klik di ruang kosong membatalkan pilihan.
    /// Bilah judul dan tombol jendela (tutup/maksimalkan/minimalkan) bawaan tidak disentuh.
    fn context_menu(self: &Rc<Self>, x: f64, y: f64) {
        let row = self.list.row_at_y(y as i32);
        match &row {
            Some(r) => { if !r.is_selected() { self.list.unselect_all(); self.list.select_row(Some(r)); } }
            None => self.list.unselect_all(),
        }
        let n = self.selected().len();
        let idx = row.as_ref().map(|r| r.index() as usize);
        let can_paste = self.clip.borrow().is_some();

        let pop = gtk::Popover::new();
        pop.set_parent(&self.list);
        pop.set_has_arrow(false);
        pop.set_halign(gtk::Align::Start);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let vb = GBox::new(Orientation::Vertical, 0);
        ui::margins(&vb, 4);
        let n_arc = self.selected_archives().len();
        if n > 0 {
            { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("document-open-symbolic"), "Buka", "Enter", n == 1, move || { if let Some(i) = idx { me.activate(i); } }); }
            ui::menu_sep(&vb);
            { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("edit-copy-symbolic"), "Salin", "Ctrl+C", true, move || me.copy(false)); }
            { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("edit-cut-symbolic"), "Potong", "Ctrl+X", true, move || me.copy(true)); }
        }
        { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("edit-paste-symbolic"), "Tempel", "Ctrl+V", can_paste, move || me.paste()); }
        if n > 0 {
            ui::menu_sep(&vb);
            { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("package-x-generic-symbolic"), "Kompres…", "", true, move || me.compress_dialog()); }
            if n_arc > 0 {
                { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("folder-download-symbolic"), "Ekstrak di sini", "", true, move || me.extract(None)); }
                { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("folder-open-symbolic"), "Ekstrak ke…", "", true, move || me.extract_to()); }
            }
            ui::menu_sep(&vb);
            { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("document-edit-symbolic"), "Ganti nama…", "F2", n == 1, move || me.rename()); }
            { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("user-trash-symbolic"), "Pindahkan ke Sampah…", "Del", true, move || me.trash()); }
        }
        ui::menu_sep(&vb);
        { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("folder-new-symbolic"), "Folder baru…", "", true, move || me.make(true)); }
        { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("document-new-symbolic"), "Berkas baru…", "", true, move || me.make(false)); }
        ui::menu_sep(&vb);
        { let me = self.clone(); ui::menu_item_icon(&vb, &pop, Some("view-refresh-symbolic"), "Muat ulang", "F5", true, move || me.refresh()); }
        pop.set_child(Some(&vb));
        pop.connect_closed(|p| { let p = p.clone(); glib::idle_add_local_once(move || p.unparent()); });
        pop.popup();
    }

    /// Jalankan perintah arsip berurutan di thread terpisah supaya jendela tidak macet; muat ulang setelah selesai.
    fn run_jobs(self: &Rc<Self>, what: &str, jobs: Vec<archive::Cmd>) {
        if jobs.is_empty() { return; }
        self.status.set_text(&format!("{what}…"));
        let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
        std::thread::spawn(move || {
            let errs: Vec<String> = jobs.iter().filter_map(|c| archive::run(c).err()).collect();
            let _ = tx.send(errs);
        });
        let me = self.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(120), move || match rx.try_recv() {
            Ok(errs) => {
                me.refresh();
                if !errs.is_empty() { ui::info(&me.win, &errs.join("\n")); }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(_) => glib::ControlFlow::Break,
        });
    }

    /// Arsip di antara item terpilih.
    fn selected_archives(&self) -> Vec<(PathBuf, archive::Format)> {
        self.selected().into_iter().filter_map(|p| archive::detect(&p).map(|f| (p, f))).collect()
    }

    /// Ekstrak ke `dest` (jika None: folder baru bernama arsip di folder sekarang, satu per arsip).
    fn extract(self: &Rc<Self>, dest: Option<PathBuf>) {
        let mut jobs = Vec::new();
        for (a, f) in self.selected_archives() {
            let d = match &dest {
                Some(d) => d.clone(),
                None => util::unique_path(&self.cur.borrow(), &archive::stem(&a)),
            };
            if let Err(e) = std::fs::create_dir_all(&d) { ui::info(&self.win, &format!("{}: {e}", d.display())); return; }
            jobs.push(archive::extract_cmd(f, &a, &d));
        }
        self.run_jobs("Mengekstrak", jobs);
    }

    fn extract_to(self: &Rc<Self>) {
        let me = self.clone();
        ui::choose_folder(&self.win, move |d| me.extract(Some(d)));
    }

    /// Dialog Kompres: nama, algoritma (format), dan level.
    fn compress_dialog(self: &Rc<Self>) {
        let sel = self.selected();
        if sel.is_empty() { return; }
        let dir = self.cur.borrow().clone();
        let names: Vec<String> = sel.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect();
        let single_file = sel.len() == 1 && sel[0].is_file();
        let mut fmts: Vec<archive::Format> = archive::MULTI.to_vec();
        if single_file { fmts.extend_from_slice(archive::SINGLE); }
        let labels: Vec<&str> = fmts.iter().map(|f| f.label()).collect();
        let base = if sel.len() == 1 { names[0].clone() } else {
            dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "arsip".into())
        };

        let win = gtk::Window::builder().title("Kompres").modal(true).transient_for(&self.win).default_width(420).build();
        let vb = GBox::new(Orientation::Vertical, 10);
        ui::margins(&vb, 16);
        let name = Entry::new();
        name.set_text(&base);
        let combo = DropDown::from_strings(&labels);
        let scale = Scale::with_range(Orientation::Horizontal, 1.0, 9.0, 1.0);
        scale.set_digits(0);
        scale.set_draw_value(true);
        scale.set_value_pos(gtk::PositionType::Right);
        scale.set_hexpand(true);
        let lvl_label = Label::new(Some("Level kompresi:"));
        lvl_label.set_xalign(0.0);
        let hint = Label::new(None);
        hint.set_xalign(0.0);
        hint.add_css_class("dim-label");
        let fl = Rc::new(fmts);
        let sync = {
            let (fl, combo, scale, hint) = (fl.clone(), combo.clone(), scale.clone(), hint.clone());
            Rc::new(move || {
                let f = fl[combo.selected() as usize];
                match f.levels() {
                    Some((lo, hi, def)) => { scale.set_range(lo as f64, hi as f64); scale.set_value(def as f64); scale.set_sensitive(true);
                        hint.set_text("Kiri = cepat, kanan = ukuran lebih kecil."); }
                    None => { scale.set_sensitive(false); hint.set_text("Format ini tidak memakai level."); }
                }
            })
        };
        { let s = sync.clone(); combo.connect_selected_notify(move |_| s()); }
        sync();
        let row = GBox::new(Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        let (cancel, ok) = (Button::with_label("Batal"), Button::with_label("Kompres"));
        ok.add_css_class("suggested-action");
        row.append(&cancel);
        row.append(&ok);
        let nl = Label::new(Some("Nama arsip:"));
        nl.set_xalign(0.0);
        vb.append(&nl);
        vb.append(&name);
        let al = Label::new(Some("Algoritma:"));
        al.set_xalign(0.0);
        vb.append(&al);
        vb.append(&combo);
        vb.append(&lvl_label);
        vb.append(&scale);
        vb.append(&hint);
        vb.append(&row);
        win.set_child(Some(&vb));
        { let w = win.clone(); cancel.connect_clicked(move |_| w.close()); }
        {
            let (me, w, fl, combo, scale, name) = (self.clone(), win.clone(), fl.clone(), combo.clone(), scale.clone(), name.clone());
            ok.connect_clicked(move |_| {
                let f = fl[combo.selected() as usize];
                let n = name.text().to_string();
                if !util::valid_file_name(&n) { ui::info(&w, "Nama arsip tidak valid."); return; }
                let out = if f.is_single() {
                    dir.join(format!("{}{}", names[0], f.ext()))
                } else { util::unique_path(&dir, &format!("{n}{}", f.ext())) };
                if out.exists() { ui::info(&w, &format!("{} sudah ada.", out.display())); return; }
                match archive::compress_cmd(f, scale.value() as u8, &dir, &names, &out) {
                    Ok(c) => { w.close(); me.run_jobs("Mengompres", vec![c]); }
                    Err(e) => ui::info(&w, &e),
                }
            });
        }
        win.present();
        name.grab_focus();
    }

    fn make(self: &Rc<Self>, folder: bool) {
        let me = self.clone();
        let (title, label, init) = if folder { ("Folder baru", "Nama folder:", "Folder baru") } else { ("Berkas baru", "Nama berkas:", "baru.txt") };
        ui::ask_text(&self.win, title, label, init, move |name| {
            if name.contains('/') { ui::info(&me.win, "Nama tidak boleh memuat '/'."); return; }
            let p = me.cur.borrow().join(&name);
            let r = if folder { std::fs::create_dir(&p) } else { std::fs::OpenOptions::new().write(true).create_new(true).open(&p).map(|_| ()) };
            if let Err(e) = r { ui::info(&me.win, &format!("Gagal membuat: {e}")); }
            me.refresh();
        });
    }
}

/// Pindahkan sorotan "folder tujuan" dari baris lama ke baris baru (tema GTK: warna pilihan).
fn set_hover(slot: &RefCell<Option<gtk::ListBoxRow>>, new: Option<gtk::ListBoxRow>) {
    let mut s = slot.borrow_mut();
    if *s == new { return; }
    if let Some(o) = s.as_ref() { o.remove_css_class("drop-hover"); }
    if let Some(n) = &new { n.add_css_class("drop-hover"); }
    *s = new;
}

fn install_css() {
    let p = gtk::CssProvider::new();
    p.load_from_data(".drop-hover { outline: 2px solid currentColor; outline-offset: -2px; border-radius: 6px; }\n\
        .drop-hover { background-color: alpha(@theme_selected_bg_color, 0.25); outline-color: @theme_selected_bg_color; }");
    if let Some(d) = gdk::Display::default() { gtk::style_context_add_provider_for_display(&d, &p, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION); }
}

/// Ctrl ditekan saat melepas (= salin, bukan pindah).
fn ctrl_held(t: &gtk::DropTarget) -> bool {
    t.current_drop().and_then(|d| d.device()).map(|d| d.modifier_state().contains(gdk::ModifierType::CONTROL_MASK)).unwrap_or(false)
}

fn tool(icon: &str, tip: &str) -> Button {
    let b = Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tip));
    b
}

fn build(app: &Application) {
    install_css();
    let list = ListBox::new();
    list.set_selection_mode(SelectionMode::Multiple);
    list.set_activate_on_single_click(false);
    list.set_vexpand(true); // ruang kosong di bawah daftar tetap bisa diklik kanan
    let path_entry = Entry::new();
    path_entry.set_hexpand(true);
    let status = Label::new(None);
    status.set_xalign(0.0);
    status.set_margin_start(8);
    status.set_margin_bottom(4);
    let win = ApplicationWindow::builder().application(app).title("DS Files").default_width(980).default_height(620).build();

    let fm = Rc::new(Fm {
        win: win.clone(), list: list.clone(), path_entry: path_entry.clone(), status: status.clone(),
        cur: RefCell::new(PathBuf::new()), items: RefCell::new(Vec::new()), hidden: Cell::new(false),
        back: RefCell::new(Vec::new()), fwd: RefCell::new(Vec::new()), clip: RefCell::new(None), dragging: Cell::new(false),
    });

    // Bilah alat
    let (b_back, b_fwd, b_up, b_home) = (tool("go-previous-symbolic", "Mundur (Alt+←)"), tool("go-next-symbolic", "Maju (Alt+→)"),
        tool("go-up-symbolic", "Naik satu folder (Alt+↑)"), tool("user-home-symbolic", "Beranda"));
    let hidden = ToggleButton::with_label("Tersembunyi");
    hidden.set_tooltip_text(Some("Tampilkan berkas tersembunyi (Ctrl+H)"));
    let nav = GBox::new(Orientation::Horizontal, 6);
    for b in [&b_back, &b_fwd, &b_up, &b_home] { nav.append(b); }
    nav.append(&path_entry);
    nav.append(&hidden);
    ui::margins(&nav, 6);

    let (b_dir, b_file, b_copy, b_cut, b_paste, b_ren, b_del) = (
        ui::icon_label_button("folder-new-symbolic", "Folder baru"), ui::icon_label_button("document-new-symbolic", "Berkas baru"),
        ui::icon_label_button("edit-copy-symbolic", "Salin"), ui::icon_label_button("edit-cut-symbolic", "Potong"),
        ui::icon_label_button("edit-paste-symbolic", "Tempel"), ui::icon_label_button("document-edit-symbolic", "Ganti nama"),
        ui::icon_label_button("user-trash-symbolic", "Hapus"));
    let ops = GBox::new(Orientation::Horizontal, 6);
    ops.set_margin_start(6);
    ops.set_margin_end(6);
    for b in [&b_dir, &b_file, &b_copy, &b_cut, &b_paste, &b_ren, &b_del] { ops.append(b); }

    // Panel tempat
    let places = ListBox::new();
    let mut dests: Vec<PathBuf> = Vec::new();
    let mut add_place = |label: &str, icon: &str, p: PathBuf| {
        if !p.is_dir() { return; }
        let r = GBox::new(Orientation::Horizontal, 8);
        r.set_margin_top(6);
        r.set_margin_bottom(6);
        r.set_margin_start(10);
        r.set_margin_end(10);
        r.append(&Image::from_icon_name(icon));
        let l = Label::new(Some(label));
        l.set_xalign(0.0);
        r.append(&l);
        places.append(&r);
        dests.push(p);
    };
    add_place("Beranda", "user-home-symbolic", home());
    for (label, dir, icon) in [("Desktop", "Desktop", "user-desktop-symbolic"), ("Dokumen", "Documents", "folder-documents-symbolic"),
        ("Unduhan", "Downloads", "folder-download-symbolic"), ("Gambar", "Pictures", "folder-pictures-symbolic"),
        ("Musik", "Music", "folder-music-symbolic"), ("Video", "Videos", "folder-videos-symbolic")] {
        add_place(label, icon, home().join(dir));
    }
    add_place("Sistem berkas", "drive-harddisk-symbolic", PathBuf::from("/"));
    let dests = Rc::new(dests);
    {
        let fm = fm.clone();
        let dests = dests.clone();
        places.connect_row_activated(move |_, row| { if let Some(p) = dests.get(row.index() as usize) { fm.go(p.clone(), true); } });
    }
    let side = ScrolledWindow::builder().child(&places).min_content_width(170).vexpand(true).build();
    let main = ScrolledWindow::builder().child(&list).hexpand(true).vexpand(true).build();
    let body = GBox::new(Orientation::Horizontal, 0);
    body.append(&side);
    body.append(&main);

    let root = GBox::new(Orientation::Vertical, 0);
    root.append(&nav);
    root.append(&ops);
    root.append(&body);
    root.append(&status);
    win.set_child(Some(&root));

    // Sambungan
    { let fm = fm.clone(); list.connect_row_activated(move |_, row| fm.activate(row.index() as usize)); }
    {
        let g = gtk::GestureClick::new();
        g.set_button(3);
        let fm = fm.clone();
        g.connect_pressed(move |_, _, x, y| fm.context_menu(x, y));
        list.add_controller(g);
    }
    { let fm = fm.clone(); b_back.connect_clicked(move |_| fm.go_back()); }
    { let fm = fm.clone(); b_fwd.connect_clicked(move |_| fm.go_fwd()); }
    { let fm = fm.clone(); b_up.connect_clicked(move |_| fm.up()); }
    { let fm = fm.clone(); b_home.connect_clicked(move |_| fm.go(home(), true)); }
    { let fm = fm.clone(); hidden.connect_toggled(move |b| { fm.hidden.set(b.is_active()); fm.refresh(); }); }
    {
        let fm = fm.clone();
        path_entry.connect_activate(move |e| {
            let t = e.text().to_string();
            let p = if let Some(rest) = t.strip_prefix("~") { PathBuf::from(format!("{}{}", home().display(), rest)) } else { PathBuf::from(&t) };
            if p.is_dir() { fm.go(p, true); } else { ui::info(&fm.win, &format!("Bukan folder: {t}")); }
        });
    }
    { let fm = fm.clone(); b_dir.connect_clicked(move |_| fm.make(true)); }
    { let fm = fm.clone(); b_file.connect_clicked(move |_| fm.make(false)); }
    { let fm = fm.clone(); b_copy.connect_clicked(move |_| fm.copy(false)); }
    { let fm = fm.clone(); b_cut.connect_clicked(move |_| fm.copy(true)); }
    { let fm = fm.clone(); b_paste.connect_clicked(move |_| fm.paste()); }
    { let fm = fm.clone(); b_ren.connect_clicked(move |_| fm.rename()); }
    { let fm = fm.clone(); b_del.connect_clicked(move |_| fm.trash()); }

    // Seret-dan-lepas. Dari jendela ini: pindah (Ctrl = salin). Dari aplikasi lain: salin.
    // Lepas di atas folder (daftar atau panel Tempat) = masuk ke folder itu, yang disorot selama seretan.
    // Menyeret keluar ke aplikasi lain memakai daftar berkas (text/uri-list) yang disediakan GTK.
    let list_hover: Rc<RefCell<Option<gtk::ListBoxRow>>> = Rc::new(RefCell::new(None));
    let place_hover: Rc<RefCell<Option<gtk::ListBoxRow>>> = Rc::new(RefCell::new(None));
    {
        let src = gtk::DragSource::new();
        src.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
        let fm2 = fm.clone();
        src.connect_prepare(move |_, _, y| {
            if let Some(r) = fm2.list.row_at_y(y as i32) {
                if !r.is_selected() { fm2.list.unselect_all(); fm2.list.select_row(Some(&r)); }
            }
            let files: Vec<gio::File> = fm2.selected().iter().map(|p| gio::File::for_path(p)).collect();
            if files.is_empty() { return None; }
            Some(gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()))
        });
        {
            let fm = fm.clone();
            src.connect_drag_begin(move |_, drag| {
                fm.dragging.set(true);
                if let Some(r) = fm.list.selected_rows().first() {
                    let pt = gtk::WidgetPaintable::new(Some(r));
                    gtk::DragIcon::set_from_paintable(drag, &pt, 0, 0);
                }
            });
        }
        {
            let (fm, lh, ph) = (fm.clone(), list_hover.clone(), place_hover.clone());
            src.connect_drag_end(move |_, _, _| { fm.dragging.set(false); set_hover(&lh, None); set_hover(&ph, None); });
        }
        list.add_controller(src);

        // Tujuan: daftar berkas
        let dt = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
        {
            let (fm, lh) = (fm.clone(), list_hover.clone());
            dt.connect_motion(move |_, _, y| {
                set_hover(&lh, fm.drop_row(y));
                if fm.dragging.get() { gdk::DragAction::MOVE } else { gdk::DragAction::COPY }
            });
        }
        { let lh = list_hover.clone(); dt.connect_leave(move |_| set_hover(&lh, None)); }
        {
            let (fm2, lh) = (fm.clone(), list_hover.clone());
            dt.connect_drop(move |t, v, _, y| {
                set_hover(&lh, None);
                let Ok(fl) = v.get::<gdk::FileList>() else { return false };
                let srcs: Vec<PathBuf> = fl.files().iter().filter_map(|f| f.path()).collect();
                if srcs.is_empty() { return false; }
                let cut = fm2.dragging.get() && !ctrl_held(t);
                let dir = fm2.drop_dir(y);
                fm2.transfer(srcs, &dir, cut);
                true
            });
        }
        list.add_controller(dt);

        // Tujuan: panel Tempat di sisi kiri
        let pdt = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
        {
            let (fm, ph, places) = (fm.clone(), place_hover.clone(), places.clone());
            pdt.connect_motion(move |_, _, y| {
                set_hover(&ph, places.row_at_y(y as i32));
                if fm.dragging.get() { gdk::DragAction::MOVE } else { gdk::DragAction::COPY }
            });
        }
        { let ph = place_hover.clone(); pdt.connect_leave(move |_| set_hover(&ph, None)); }
        {
            let (fm2, ph, places, dests) = (fm.clone(), place_hover.clone(), places.clone(), dests.clone());
            pdt.connect_drop(move |t, v, _, y| {
                set_hover(&ph, None);
                let Ok(fl) = v.get::<gdk::FileList>() else { return false };
                let srcs: Vec<PathBuf> = fl.files().iter().filter_map(|f| f.path()).collect();
                let Some(dir) = places.row_at_y(y as i32).and_then(|r| dests.get(r.index() as usize).cloned()) else { return false };
                if srcs.is_empty() { return false; }
                let cut = fm2.dragging.get() && !ctrl_held(t);
                fm2.transfer(srcs, &dir, cut);
                true
            });
        }
        places.add_controller(pdt);
    }

    // Pintasan
    let key = gtk::EventControllerKey::new();
    {
        let fm = fm.clone();
        let hidden = hidden.clone();
        key.connect_key_pressed(move |_, k, _, st| {
            let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
            let alt = st.contains(gdk::ModifierType::ALT_MASK);
            let lk = k.to_lower();
            if k == gdk::Key::Delete { fm.trash(); }
            else if k == gdk::Key::F2 { fm.rename(); }
            else if k == gdk::Key::F5 { fm.refresh(); }
            else if k == gdk::Key::BackSpace { fm.up(); }
            else if alt && k == gdk::Key::Left { fm.go_back(); }
            else if alt && k == gdk::Key::Right { fm.go_fwd(); }
            else if alt && k == gdk::Key::Up { fm.up(); }
            else if ctrl && lk == gdk::Key::c { fm.copy(false); }
            else if ctrl && lk == gdk::Key::x { fm.copy(true); }
            else if ctrl && lk == gdk::Key::v { fm.paste(); }
            else if ctrl && lk == gdk::Key::h { hidden.set_active(!hidden.is_active()); }
            else if ctrl && lk == gdk::Key::l { fm.path_entry.grab_focus(); }
            else { return glib::Propagation::Proceed; }
            glib::Propagation::Stop
        });
    }
    win.add_controller(key);

    let start = std::env::args().nth(1).map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(home);
    fm.go(start, false);
    win.present();
}

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("id.seriand.files").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    app.connect_activate(build);
    app.run_with_args::<&str>(&[])
}
