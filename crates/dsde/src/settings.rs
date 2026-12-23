//! Model pengaturan: ganti tampilan, tema, aksen, animasi. Menyimpan config dan CSS GTK.
use seriand_core::*;

pub struct Settings { pub cfg: Config }

pub fn config_home() -> String {
    std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{}/.config", std::env::var("HOME").unwrap_or_default()))
}

/// Pintasan pemilih emoji aktif (fcitx5 quickphrase milik pengguna; bawaan bila belum diubah).
pub fn emoji_keys() -> Vec<&'static str> { ime::load(&config_home()) }

/// Simpan pintasan emoji lalu minta fcitx5 memuat ulang konfigurasi (diabaikan bila fcitx5 tak berjalan).
pub fn save_emoji_keys(keys: &[String]) -> std::io::Result<()> {
    ime::save(&config_home(), keys)?;
    let _ = std::process::Command::new("fcitx5-remote").arg("-r").status();
    Ok(())
}

impl Settings {
    pub fn new(cfg: Config) -> Self { Settings { cfg } }
    pub fn set_look(&mut self, l: Look) { self.cfg.look = l; }
    pub fn set_theme(&mut self, t: ThemeMode) { self.cfg.theme = t; }
    /// Terima nama preset ("hijau") atau hex ("#109e5b"). false jika tidak valid.
    pub fn set_accent(&mut self, s: &str) -> bool { match Accent::parse(s) { Some(a) => { self.cfg.accent = a; true } None => false } }
    pub fn set_animations(&mut self, on: bool) { self.cfg.animations = on; }
    pub fn set_wobbly(&mut self, on: bool) { self.cfg.wobbly = on; }
    pub fn set_anim_on(&mut self, k: AnimKind, on: bool) { self.cfg.set_anim_on(k, on); }
    /// 0 = durasi bawaan tampilan.
    pub fn set_anim_ms(&mut self, k: AnimKind, ms: u32) { self.cfg.set_anim_ms(k, ms); }
    /// Kembalikan animasi tampilan aktif ke bawaan (saklar aktif, durasi bawaan, kecepatan normal).
    pub fn reset_animations(&mut self) {
        self.cfg.anim_on = [true; 4]; self.cfg.anim_ms = [0; 4];
        let o = self.cfg.ovr_mut(); o.anim_on = [None; 4]; o.anim_ms = [None; 4];
        self.cfg.anim_speed = Speed::Normal;
    }
    /// Letakkan item panel di wilayah/urutan (urutan mulai 0), atau sembunyikan (None). Membuat susunan kustom dari susunan berlaku.
    pub fn place_panel_item(&mut self, it: PanelItem, to: Option<(Region, usize)>) {
        let p = self.cfg.panel_plan().with(it, to);
        self.cfg.ovr_mut().panel = Some(p);
    }
    /// Kembalikan susunan panel tampilan aktif ke bawaan.
    pub fn reset_panel(&mut self) { self.cfg.ovr_mut().panel = None; }
    /// Atur satu kustomisasi tampilan aktif (kunci seperti di `Overrides::set`). false bila tidak valid.
    pub fn set_override(&mut self, key: &str, value: &str) -> bool { self.cfg.ovr_mut().set(key, value) }
    /// Kembalikan satu kustomisasi ke preset.
    pub fn clear_override(&mut self, key: &str) { self.cfg.ovr_mut().clear(key); }
    /// Kembalikan SEMUA kustomisasi tampilan aktif ke preset.
    pub fn reset_look(&mut self) { *self.cfg.ovr_mut() = Overrides::default(); }
    pub fn set_speed(&mut self, sp: Speed) { self.cfg.anim_speed = sp; }
    pub fn set_translucency(&mut self, on: bool) { self.cfg.translucency = on; }
    pub fn css(&self, dark_now: bool) -> String { gtk_css_r(self.cfg.layout().corner_radius, self.cfg.theme, dark_now, self.cfg.accent) }

    /// Simpan config Seriand dan tulis gtk.css (GTK3 & GTK4) agar semua aplikasi GTK ikut tema/aksen.
    pub fn apply(&self, dark_now: bool) -> std::io::Result<()> {
        self.cfg.save()?;
        let css = self.css(dark_now);
        for v in ["gtk-3.0", "gtk-4.0"] {
            let dir = format!("{}/{v}", config_home());
            std::fs::create_dir_all(&dir)?;
            std::fs::write(format!("{dir}/gtk.css"), &css)?;
        }
        // Kompositor, panel, picom, dan settings.ini GTK ikut diperbarui (Wayfire memuat ulang otomatis).
        runtime::write_session_files(&self.cfg, runtime::detect_caps(), dark_now, &config_home())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn accent_and_look_change_css() {
        let mut s = Settings::new(Config::default());
        assert!(s.set_accent("#112233") && !s.set_accent("bukan-warna"));
        assert!(s.css(false).contains("#112233"));
        s.set_look(Look::Windows10);
        assert!(s.css(false).contains("border-radius: 0px"));
    }
    #[test] fn speed_saved_in_config_text() {
        let mut s = Settings::new(Config::default());
        s.set_speed(Speed::Fast);
        assert!(s.cfg.to_string().contains("animation_speed=cepat"));
    }
    #[test] fn per_animation_settings_persist_and_reset() {
        let mut s = Settings::new(Config::default());
        s.set_anim_on(AnimKind::Minimize, false); s.set_anim_ms(AnimKind::Workspace, 450);
        let t = s.cfg.to_string();
        assert!(t.contains("anim_minimize=false") && t.contains("anim_workspace_ms=450"));
        let back = Config::parse(&t);
        assert!(!back.anim_enabled(AnimKind::Minimize) && back.anim().workspace_ms == 450);
        s.reset_animations();
        assert!(s.cfg.anim_enabled(AnimKind::Minimize) && s.cfg.item_ms(AnimKind::Workspace) == 0);
    }
    #[test] fn dark_mode() {
        let mut s = Settings::new(Config::default());
        s.set_theme(ThemeMode::Dark);
        assert!(s.css(false).contains("#202124"));
        s.set_theme(ThemeMode::Auto);
        assert!(s.css(false).contains("#f3f3f3"));
    }
    #[test] fn custom_overrides_per_look_and_reset() {
        let mut s = Settings::new(Config::default());
        s.set_look(Look::Windows10);
        assert!(s.set_override("corner_radius", "20") && !s.set_override("corner_radius", "abc"));
        assert!(s.css(false).contains("border-radius: 20px"));
        s.set_look(Look::MacOs);
        assert!(s.css(false).contains("border-radius: 10px")); // timpaan tidak bocor ke tampilan lain
        s.set_look(Look::Windows10); s.reset_look();
        assert!(s.css(false).contains("border-radius: 0px"));
    }
    #[test] fn panel_arrangement_per_look_and_reset() {
        let mut s = Settings::new(Config::default());
        s.set_look(Look::Windows11);
        s.place_panel_item(PanelItem::Clock, Some((Region::Left, 0)));
        s.place_panel_item(PanelItem::Tray, None);
        let w = runtime::wf_shell_ini(&s.cfg, runtime::Caps { gpu_ok: true, low_ram: false }, false);
        assert!(w.contains("widgets_left = clock") && w.contains("widgets_right = \n"), "{w}");
        s.set_look(Look::Windows10);
        assert!(!s.cfg.panel_is_custom(), "susunan tiap tampilan terpisah");
        s.set_look(Look::Windows11); s.reset_panel();
        assert!(!s.cfg.panel_is_custom());
    }
}
