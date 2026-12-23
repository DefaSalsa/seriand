//! DS Emoji: pemilih emoji mandiri (tombol emoji di panel DSDE). Memakai pemilih emoji bawaan GTK4 (aksi `misc.insert-emoji`
//! pada kolom teks): pilih emoji -> disalin ke clipboard -> jendela disembunyikan -> tempel dengan Ctrl+V di aplikasi mana pun
//! (GTK, Qt, X11, terminal). Tanpa protokol khusus kompositor, jadi jalan di Wayfire, kompositor native, dan sesi X11.
//! Karena clipboard Wayland/X11 hilang saat pemilik keluar, proses tetap hidup (tersembunyi) sampai ada yang menyalin hal lain
//! (atau 10 menit). Esc menutup jendela.
use gtk::gio::prelude::*;
use gtk::prelude::*;
use gtk::{gdk, glib, Application, ApplicationWindow, Box as GBox, Label, Orientation, Text};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Hold = Rc<RefCell<Option<gtk::gio::ApplicationHoldGuard>>>;

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("id.seriand.emoji").build();
    let hold: Hold = Rc::new(RefCell::new(None));
    app.connect_activate(move |app| build(app, hold.clone()));
    app.run()
}

fn build(app: &Application, hold: Hold) {
    let root = GBox::new(Orientation::Vertical, 8);
    root.set_margin_top(12); root.set_margin_bottom(12); root.set_margin_start(12); root.set_margin_end(12);
    let field = Text::new();
    field.set_placeholder_text(Some("Pilih emoji…"));
    field.set_width_chars(24);
    let status = Label::new(Some("Pilih emoji; hasilnya disalin, lalu tempel dengan Ctrl+V."));
    status.set_wrap(true); status.set_xalign(0.0); status.add_css_class("dim-label");
    root.append(&field);
    root.append(&status);
    let win = ApplicationWindow::builder().application(app).title("Emoji").default_width(340).resizable(false).child(&root).build();

    // Esc = tutup tanpa menyalin.
    let keys = gtk::EventControllerKey::new();
    let w = win.clone();
    keys.connect_key_pressed(move |_, key, _, _| { if key == gdk::Key::Escape { w.close(); glib::Propagation::Stop } else { glib::Propagation::Proceed } });
    win.add_controller(keys);

    // Begitu ada emoji di kolom: salin, sembunyikan, dan tahan proses sampai clipboard diganti pihak lain.
    let w = win.clone();
    let s = status.clone();
    field.connect_changed(move |f| {
        let t = f.text().to_string();
        if t.is_empty() { return; }
        let clipboard = f.display().clipboard();
        clipboard.set_text(&t);
        s.set_text(&format!("Disalin: {t}"));
        f.set_sensitive(false);
        if hold.borrow().is_none() {
            if let Some(a) = w.application() {
                *hold.borrow_mut() = Some(a.hold());
                let (a2, h2) = (a.clone(), hold.clone());
                clipboard.connect_changed(move |c| { if !c.is_local() { h2.borrow_mut().take(); a2.quit(); } }); // pihak lain menyalin: selesai
                let (a3, h3) = (a.clone(), hold.clone());
                glib::timeout_add_local_once(Duration::from_secs(600), move || { h3.borrow_mut().take(); a3.quit(); });
            }
        }
        let w2 = w.clone();
        glib::timeout_add_local_once(Duration::from_millis(500), move || w2.set_visible(false));
    });

    win.present();
    field.grab_focus();
    glib::idle_add_local_once(move || { let _ = field.activate_action("misc.insert-emoji", None); });
}
