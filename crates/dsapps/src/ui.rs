//! Dialog kecil bersama kelima aplikasi. Hanya memakai API GTK4 4.0-4.8 (Debian 12), tanpa FileDialog/AlertDialog.
use gtk::prelude::*;
use gtk::{Box as GBox, Button, Entry, FileChooserAction, FileChooserDialog, Label, Orientation, ResponseType};
use std::{path::PathBuf, rc::Rc};

pub fn margins(w: &impl IsA<gtk::Widget>, m: i32) {
    w.set_margin_top(m);
    w.set_margin_bottom(m);
    w.set_margin_start(m);
    w.set_margin_end(m);
}

/// Dialog pilihan. Tombol terakhir = aksi utama. `cb` menerima indeks tombol; menutup lewat X = batal (cb tak dipanggil).
pub fn choice(parent: &impl IsA<gtk::Window>, title: &str, msg: &str, buttons: &[&str], cb: impl Fn(usize) + 'static) {
    let win = gtk::Window::builder().title(title).modal(true).transient_for(parent).resizable(false).build();
    let vb = GBox::new(Orientation::Vertical, 14);
    margins(&vb, 16);
    let l = Label::new(Some(msg));
    l.set_wrap(true);
    l.set_max_width_chars(48);
    l.set_xalign(0.0);
    vb.append(&l);
    let row = GBox::new(Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::End);
    let cb: Rc<dyn Fn(usize)> = Rc::new(cb);
    for (i, t) in buttons.iter().enumerate() {
        let b = Button::with_label(t);
        if i + 1 == buttons.len() { b.add_css_class("suggested-action"); }
        let (cb, w) = (cb.clone(), win.clone());
        b.connect_clicked(move |_| { w.close(); cb(i); });
        row.append(&b);
    }
    vb.append(&row);
    win.set_child(Some(&vb));
    win.present();
}

pub fn info(parent: &impl IsA<gtk::Window>, msg: &str) {
    choice(parent, "Info", msg, &["OK"], |_| {});
}

/// Minta satu baris teks (nama berkas, dll.).
pub fn ask_text(parent: &impl IsA<gtk::Window>, title: &str, label: &str, initial: &str, cb: impl Fn(String) + 'static) {
    let win = gtk::Window::builder().title(title).modal(true).transient_for(parent).default_width(380).build();
    let vb = GBox::new(Orientation::Vertical, 10);
    margins(&vb, 16);
    let l = Label::new(Some(label));
    l.set_xalign(0.0);
    let entry = Entry::new();
    entry.set_text(initial);
    entry.set_activates_default(true);
    let row = GBox::new(Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::End);
    let cancel = Button::with_label("Batal");
    let ok = Button::with_label("OK");
    ok.add_css_class("suggested-action");
    row.append(&cancel);
    row.append(&ok);
    vb.append(&l);
    vb.append(&entry);
    vb.append(&row);
    win.set_child(Some(&vb));
    let cb: Rc<dyn Fn(String)> = Rc::new(cb);
    {
        let w = win.clone();
        cancel.connect_clicked(move |_| w.close());
    }
    let done = {
        let (w, e, cb) = (win.clone(), entry.clone(), cb.clone());
        Rc::new(move || {
            let t = e.text().to_string();
            w.close();
            if !t.trim().is_empty() { cb(t); }
        })
    };
    {
        let d = done.clone();
        ok.connect_clicked(move |_| d());
    }
    {
        let d = done.clone();
        entry.connect_activate(move |_| d());
    }
    win.present();
    entry.grab_focus();
}

/// Pilih berkas untuk dibuka (`save=false`) atau nama simpan (`save=true`).
pub fn choose_file(parent: &impl IsA<gtk::Window>, save: bool, name: &str, cb: impl Fn(PathBuf) + 'static) {
    let action = if save { FileChooserAction::Save } else { FileChooserAction::Open };
    let ok = if save { "Simpan" } else { "Buka" };
    let dlg = FileChooserDialog::new(Some(if save { "Simpan sebagai" } else { "Buka berkas" }), Some(parent), action,
        &[("Batal", ResponseType::Cancel), (ok, ResponseType::Accept)]);
    dlg.set_modal(true);
    if save { dlg.set_current_name(name); }
    dlg.connect_response(move |d, r| {
        if r == ResponseType::Accept {
            if let Some(p) = d.file().and_then(|f| f.path()) { cb(p); }
        }
        d.close();
    });
    dlg.present();
}

/// Pilih folder.
pub fn choose_folder(parent: &impl IsA<gtk::Window>, cb: impl Fn(PathBuf) + 'static) {
    let dlg = FileChooserDialog::new(Some("Buka folder"), Some(parent), FileChooserAction::SelectFolder,
        &[("Batal", ResponseType::Cancel), ("Buka", ResponseType::Accept)]);
    dlg.set_modal(true);
    dlg.connect_response(move |d, r| {
        if r == ResponseType::Accept {
            if let Some(p) = d.file().and_then(|f| f.path()) { cb(p); }
        }
        d.close();
    });
    dlg.present();
}

/// Satu baris menu klik kanan / popover: teks di kiri, petunjuk pintasan di kanan. Menutup popover lalu menjalankan aksi.
/// `enabled=false` menampilkan barisnya tetapi tak bisa diklik (supaya letak menu tidak berubah-ubah).
pub fn menu_item(vb: &GBox, pop: &gtk::Popover, text: &str, hint: &str, enabled: bool, act: impl Fn() + 'static) {
    menu_item_icon(vb, pop, None, text, hint, enabled, act);
}

/// Seperti `menu_item`, tetapi dengan ikon dari tema GTK di kiri (nama ikon simbolik, mis. "edit-copy-symbolic").
pub fn menu_item_icon(vb: &GBox, pop: &gtk::Popover, icon: Option<&str>, text: &str, hint: &str, enabled: bool, act: impl Fn() + 'static) {
    let row = GBox::new(Orientation::Horizontal, 10);
    if let Some(i) = icon { row.append(&gtk::Image::from_icon_name(i)); }
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_hexpand(true);
    let h = Label::new(Some(hint));
    h.add_css_class("dim-label");
    row.append(&l);
    row.append(&h);
    let b = Button::new();
    b.set_child(Some(&row));
    b.add_css_class("flat");
    b.set_sensitive(enabled);
    let p = pop.clone();
    b.connect_clicked(move |_| { p.popdown(); act(); });
    vb.append(&b);
}

pub fn menu_sep(vb: &GBox) { vb.append(&gtk::Separator::new(Orientation::Horizontal)); }

/// Tombol teks dengan ikon tema GTK di kiri (nama ikon simbolik).
pub fn icon_label_button(icon: &str, text: &str) -> Button {
    let row = GBox::new(Orientation::Horizontal, 6);
    row.append(&gtk::Image::from_icon_name(icon));
    row.append(&Label::new(Some(text)));
    let b = Button::new();
    b.set_child(Some(&row));
    b
}

/// Ikon kecil untuk judul tab (ikon tema GTK).
pub fn tab_icon(icon: &str) -> gtk::Image { gtk::Image::from_icon_name(icon) }
