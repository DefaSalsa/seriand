//! Pintasan pemilih emoji (fcitx5 quickphrase/emoji). Dipakai Pengaturan untuk membaca dan menulis
//! `~/.config/fcitx5/conf/quickphrase.conf`; modul ini murni (tanpa I/O kecuali `load`/`save`) sehingga bisa diuji.

/// Pintasan yang boleh dipilih: (nama tombol fcitx5, label tampil). Hanya kombinasi Super yang bebas dari pintasan DSWM
/// (Super+Q/M/I/1..9/Enter/panah) dan dari GTK (`Ctrl+.` tetap milik GTK sendiri).
pub const EMOJI_KEYS: [(&str, &str); 3] = [("Super+semicolon", "Super + ;"), ("Super+grave", "Super + `"), ("Super+period", "Super + .")];

/// Pintasan bawaan: ketiganya aktif.
pub fn default_keys() -> Vec<&'static str> { EMOJI_KEYS.iter().map(|(k, _)| *k).collect() }

/// Hanya kunci yang dikenal, tanpa duplikat, urutan mengikuti `EMOJI_KEYS`. Kosong tidak diizinkan: kembali ke bawaan
/// (tanpa pintasan, pemilih emoji di aplikasi non-GTK tak bisa dibuka).
pub fn normalize(keys: &[String]) -> Vec<&'static str> {
    let v: Vec<&'static str> = EMOJI_KEYS.iter().map(|(k, _)| *k).filter(|k| keys.iter().any(|x| x == k)).collect();
    if v.is_empty() { default_keys() } else { v }
}

/// Isi `quickphrase.conf` untuk pintasan terpilih.
pub fn quickphrase_conf(keys: &[String]) -> String {
    let mut s = String::from("# Dibuat oleh Pengaturan Seriand. Pemilih emoji/frasa cepat fcitx5: tekan pintasan, ketik nama emoji, pilih, Enter.\n");
    s += "Choose Modifier=None\nSpell=True\nFallbackSpellLanguage=en\n\n[TriggerKey]\n";
    for (i, k) in normalize(keys).iter().enumerate() { s += &format!("{i}={k}\n"); }
    s
}

/// Baca pintasan dari isi `quickphrase.conf` (bagian `[TriggerKey]`). Kosong/tak dikenal -> bawaan.
pub fn parse_keys(text: &str) -> Vec<&'static str> {
    let (mut in_sec, mut found) = (false, Vec::new());
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { in_sec = line == "[TriggerKey]"; continue; }
        if in_sec { if let Some((_, v)) = line.split_once('=') { found.push(v.trim().to_string()); } }
    }
    normalize(&found)
}

pub fn conf_path(config_home: &str) -> String { format!("{config_home}/fcitx5/conf/quickphrase.conf") }

/// Pintasan aktif milik pengguna (berkas belum ada -> bawaan).
pub fn load(config_home: &str) -> Vec<&'static str> {
    std::fs::read_to_string(conf_path(config_home)).map(|t| parse_keys(&t)).unwrap_or_else(|_| default_keys())
}

/// Simpan pintasan; fcitx5 perlu dimuat ulang (`fcitx5-remote -r`) oleh pemanggil.
pub fn save(config_home: &str, keys: &[String]) -> std::io::Result<()> {
    let p = conf_path(config_home);
    if let Some(d) = std::path::Path::new(&p).parent() { std::fs::create_dir_all(d)?; }
    std::fs::write(p, quickphrase_conf(keys))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> { v.iter().map(|x| x.to_string()).collect() }
    #[test] fn only_known_keys_and_never_empty() {
        assert_eq!(normalize(&s(&["Super+period", "Ctrl+x", "Super+period"])), vec!["Super+period"]);
        assert_eq!(normalize(&s(&[])), default_keys());
        assert_eq!(normalize(&s(&["Alt+F4"])), default_keys(), "kunci asing ditolak");
    }
    #[test] fn conf_roundtrip_and_default_matches_skel() {
        let t = quickphrase_conf(&s(&["Super+grave", "Super+semicolon"]));
        assert!(t.contains("[TriggerKey]\n0=Super+semicolon\n1=Super+grave\n"));
        assert_eq!(parse_keys(&t), vec!["Super+semicolon", "Super+grave"]);
        assert_eq!(parse_keys(""), default_keys());
        let skel = "[TriggerKey]\n0=Super+semicolon\n1=Super+grave\n2=Super+period\n";
        assert_eq!(parse_keys(skel), default_keys());
    }
    #[test] fn save_and_load_use_fcitx_conf_dir() {
        let d = std::env::temp_dir().join(format!("seriand-ime-{}", std::process::id()));
        let h = d.to_str().unwrap();
        assert_eq!(load(h), default_keys());
        save(h, &s(&["Super+period"])).unwrap();
        assert_eq!(load(h), vec!["Super+period"]);
        assert!(std::fs::read_to_string(format!("{h}/fcitx5/conf/quickphrase.conf")).unwrap().contains("0=Super+period"));
        let _ = std::fs::remove_dir_all(d);
    }
    #[test] fn emoji_item_is_in_default_panel_and_has_no_wf_widget() {
        use crate::{Config, PanelItem};
        assert!(Config::default().panel_plan().place_of(PanelItem::Emoji).is_some());
        assert_eq!(PanelItem::Emoji.widgets(), "");
        assert_eq!(PanelItem::from_id("emoji"), Some(PanelItem::Emoji));
    }
}
