//! DSDE: desktop. Model panel, daftar aplikasi, dan pengaturan ada di lib (siap uji).
//! TODO: jendela GTK4 + layer-shell yang menggambar PanelModel, menu mulai, aplikasi Pengaturan.
use dsde::{apps, panel, settings::Settings};
use seriand_core::*;

fn main() {
    let cfg = Config::load();
    let installed = apps::discover("/usr/share/applications");
    let pinned: Vec<String> = installed.iter().take(3).map(|a| a.id.clone()).collect();
    let m = panel::build_cfg(&cfg, 1920.0, &pinned, &[]);
    println!("DSDE: look={} tinggi panel={} item={} aplikasi={}", cfg.look.id(), m.height, m.bar.len(), installed.len());
    if let Err(e) = Settings::new(cfg).apply(true) { eprintln!("gagal menyimpan tema: {e}"); }
}
