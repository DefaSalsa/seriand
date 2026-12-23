//! OCR untuk PDF hasil pindai di DS Document (supaya pencarian teks bekerja). Memakai `pdftoppm` (poppler-utils) + `tesseract`.
//! Murni (tanpa GTK): `parse_tsv` dan `pick_langs` diuji unit; `ocr_pdf` menjalankan program luar (blokir; panggil dari thread).
//! Hasilnya sama bentuknya dengan `pdfsearch::parse_bbox` (kata + kotak dalam poin PDF), jadi pencarian & sorotan tak berubah.
use crate::pdfsearch::Word;
use std::{path::Path, process::{Command, Stdio}, sync::atomic::{AtomicU32, Ordering}};

/// Halaman yang di-OCR dibatasi supaya dokumen tebal tak memakan waktu berjam-jam; halaman lain dianggap tanpa teks.
pub const MAX_PAGES: u32 = 150;
/// Resolusi render untuk OCR (dpi).
pub const DPI: u32 = 200;

/// Pilih bahasa dari keluaran `tesseract --list-langs`: Indonesia dan Inggris bila ada ("ind+eng"). None bila keduanya tak terpasang.
pub fn pick_langs(list: &str) -> Option<String> {
    let have: Vec<&str> = list.lines().map(str::trim).collect();
    let v: Vec<&str> = ["ind", "eng"].into_iter().filter(|l| have.contains(l)).collect();
    if v.is_empty() { None } else { Some(v.join("+")) }
}

/// Urai keluaran `tesseract ... tsv` satu halaman. Hanya baris tingkat 5 (kata) dengan keyakinan >= 0 dan teks tak kosong;
/// koordinat piksel pada `dpi` diubah ke poin PDF (x 72/dpi).
pub fn parse_tsv(tsv: &str, dpi: f64) -> Vec<Word> {
    let k = 72.0 / dpi;
    let mut out = Vec::new();
    for line in tsv.lines() {
        let c: Vec<&str> = line.splitn(12, '\t').collect();
        if c.len() < 12 || c[0] != "5" { continue; }
        let text = c[11].trim();
        let conf: f64 = c[10].trim().parse().unwrap_or(-1.0);
        let (Ok(l), Ok(t), Ok(w), Ok(h)) = (c[6].parse::<f64>(), c[7].parse::<f64>(), c[8].parse::<f64>(), c[9].parse::<f64>()) else { continue };
        if text.is_empty() || conf < 0.0 || w <= 0.0 || h <= 0.0 { continue; }
        out.push(Word { x0: l * k, y0: t * k, x1: (l + w) * k, y1: (t + h) * k, lower: text.to_lowercase() });
    }
    out
}

/// Bahasa OCR yang tersedia, atau pesan galat yang bisa ditampilkan langsung.
pub fn available_langs() -> Result<String, String> {
    let o = Command::new("tesseract").arg("--list-langs").stdin(Stdio::null()).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { "Program 'tesseract' belum terpasang (paket tesseract-ocr).".to_string() } else { format!("tesseract: {e}") }
    })?;
    // sebagian versi menulis daftar ke stderr
    let text = format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    pick_langs(&text).ok_or_else(|| "Paket bahasa OCR belum terpasang (tesseract-ocr-ind / tesseract-ocr-eng).".to_string())
}

/// OCR `pages` halaman pertama (maks `MAX_PAGES`) dari `path`. `prog` diisi jumlah halaman yang selesai (untuk tampilan kemajuan).
/// Hasil: satu `Vec<Word>` per halaman PDF (halaman di luar batas = kosong).
pub fn ocr_pdf(path: &Path, pages: u32, prog: &AtomicU32) -> Result<Vec<Vec<Word>>, String> {
    let langs = available_langs()?;
    let mut out: Vec<Vec<Word>> = vec![Vec::new(); pages as usize];
    for p in 1..=pages.min(MAX_PAGES) {
        let (ps, dpi) = (p.to_string(), DPI.to_string());
        // tanpa titik di nama dasar, supaya with_extension("png") tepat menghasilkan berkas yang ditulis pdftoppm
        let stem = std::env::temp_dir().join(format!("ds-ocr-{}-{}", std::process::id(), p));
        let r = Command::new("pdftoppm").args(["-gray", "-png", "-singlefile", "-r", dpi.as_str(), "-f", ps.as_str(), "-l", ps.as_str()])
            .arg(path).arg(&stem).stdin(Stdio::null()).output()
            .map_err(|e| format!("pdftoppm tidak bisa dijalankan ({e}). Pasang paket poppler-utils."))?;
        let png = stem.with_extension("png");
        if !r.status.success() { let _ = std::fs::remove_file(&png); return Err(format!("Gagal merender halaman {p}: {}", String::from_utf8_lossy(&r.stderr).trim())); }
        let t = Command::new("tesseract").arg(&png).arg("stdout").args(["-l", langs.as_str(), "tsv"]).stdin(Stdio::null()).output();
        let _ = std::fs::remove_file(&png);
        let t = t.map_err(|e| format!("tesseract: {e}"))?;
        if !t.status.success() { return Err(format!("OCR halaman {p} gagal: {}", String::from_utf8_lossy(&t.stderr).trim())); }
        out[p as usize - 1] = parse_tsv(&String::from_utf8_lossy(&t.stdout), DPI as f64);
        prog.store(p, Ordering::Relaxed);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn langs() {
        assert_eq!(pick_langs("List of available languages (3):\neng\nosd\nind\n").as_deref(), Some("ind+eng"));
        assert_eq!(pick_langs("eng\n").as_deref(), Some("eng"));
        assert_eq!(pick_langs("osd\nfra\n"), None);
        assert_eq!(pick_langs(""), None);
    }

    #[test]
    fn tsv_words_and_scaling() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
1\t1\t0\t0\t0\t0\t0\t0\t1654\t2339\t-1\t\n\
5\t1\t1\t1\t1\t1\t200\t100\t400\t50\t96.5\tHalo\n\
5\t1\t1\t1\t1\t2\t650\t100\t200\t50\t-1\tsampah\n\
5\t1\t1\t1\t1\t3\t900\t100\t100\t50\t90\t  \n\
5\t1\t1\t1\t1\t4\t900\t100\t0\t50\t90\tnol\n";
        let w = parse_tsv(tsv, 200.0);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].lower, "halo");
        // 200 px @200dpi = 72 pt; lebar 400 px = 144 pt
        assert!((w[0].x0 - 72.0).abs() < 1e-9 && (w[0].x1 - 216.0).abs() < 1e-9 && (w[0].y0 - 36.0).abs() < 1e-9 && (w[0].y1 - 54.0).abs() < 1e-9);
        assert!(parse_tsv("", 200.0).is_empty());
        assert!(parse_tsv("5\tbukan\ttsv", 200.0).is_empty());
    }

    /// Uji sungguhan bila tesseract + bahasa ada: PDF berisi gambar kata "Seriand" harus ditemukan.
    #[test]
    fn real_scan_if_tools_exist() {
        if available_langs().is_err() { return; }
        let Ok(p) = std::env::var("DSAPPS_TEST_SCAN_PDF") else { return };
        let prog = AtomicU32::new(0);
        let pages = ocr_pdf(Path::new(&p), 1, &prog).unwrap();
        assert!(crate::pdfsearch::find(&pages, "seriand").len() >= 1);
        assert_eq!(prog.load(Ordering::Relaxed), 1);
    }
}
