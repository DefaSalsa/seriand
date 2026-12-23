//! Daftar isi (bookmark) PDF untuk DS Document. Murni (tanpa GTK): mengurai keluaran XML `pdftohtml -xml` (poppler-utils),
//! yang memuat `<outline>` bersarang dengan `<item page="N">judul</item>`; anak sebuah item adalah `<outline>` tepat setelahnya.
use std::{path::Path, process::Command};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Kedalaman bersarang, 0 = teratas.
    pub level: usize,
    /// Nomor halaman mulai 1; 0 bila tujuan bookmark tak terbaca (item tampil tapi tak bisa diklik).
    pub page: u32,
    pub title: String,
}

const MAX_ITEMS: usize = 5000;
const MAX_LEVEL: usize = 8;

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(j) = tail.find(';').filter(|j| *j <= 10) else { out.push('&'); rest = &tail[1..]; continue };
        let ent = &tail[1..j];
        let ch = match ent {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch { Some(c) => { out.push(c); rest = &tail[j + 1..]; } None => { out.push('&'); rest = &tail[1..]; } }
    }
    out.push_str(rest);
    out
}

/// Urai keluaran `pdftohtml -xml`. Baris yang tak dikenal diabaikan; hasil dibatasi 5000 item dan kedalaman 8.
pub fn parse(xml: &str) -> Vec<Item> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    for line in xml.lines() {
        let l = line.trim();
        if l == "</outline>" { depth = depth.saturating_sub(1); }
        else if l.starts_with("<outline") && !l.contains("</outline") { depth += 1; }
        else if let Some(rest) = l.strip_prefix("<item") {
            if !rest.starts_with(' ') && !rest.starts_with('>') { continue; }
            let Some(gt) = rest.find('>') else { continue };
            let attrs = &rest[..gt];
            let page = attrs.find("page=\"").and_then(|i| {
                let v = &attrs[i + 6..];
                v[..v.find('"')?].parse::<u32>().ok()
            }).unwrap_or(0);
            let body = &rest[gt + 1..];
            let title = body.strip_suffix("</item>").unwrap_or(body);
            let title = unescape(title).trim().to_string();
            if title.is_empty() { continue; }
            items.push(Item { level: depth.saturating_sub(1).min(MAX_LEVEL), page, title });
            if items.len() >= MAX_ITEMS { break; }
        }
    }
    items
}

/// Baca daftar isi `path` (blokir; panggil dari thread terpisah). Kosong bila PDF tak punya bookmark atau `pdftohtml` tak ada.
pub fn load(path: &Path) -> Vec<Item> {
    let out = Command::new("pdftohtml").args(["-xml", "-i", "-stdout", "-nodrm", "-f", "1", "-l", "1"]).arg(path).output();
    match out {
        Ok(o) if o.status.success() => parse(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_pdftohtml_output() {
        let xml = "<pdf2xml>\n<page number=\"1\">\n<text top=\"1\">Bab 1 &amp; Awal</text>\n</page>\n<outline>\n<item page=\"1\">Bab 1 &amp; Awal</item>\n<outline>\n<item page=\"2\">Sub 1.1 &lt;x&gt;</item>\n<outline>\n<item page=\"3\">Sub 1.1.1</item>\n</outline>\n</outline>\n<item page=\"4\">Bab 2</item>\n</outline>\n</pdf2xml>\n";
        let v = parse(xml);
        let got: Vec<(usize, u32, &str)> = v.iter().map(|i| (i.level, i.page, i.title.as_str())).collect();
        assert_eq!(got, vec![(0, 1, "Bab 1 & Awal"), (1, 2, "Sub 1.1 <x>"), (2, 3, "Sub 1.1.1"), (0, 4, "Bab 2")]);
    }

    #[test]
    fn missing_page_empty_and_garbage() {
        assert!(parse("").is_empty());
        assert!(parse("<pdf2xml></pdf2xml>").is_empty());
        let v = parse("<outline>\n<item>Tanpa halaman</item>\n<item page=\"x\">Rusak</item>\n<item page=\"7\"></item>\n</outline>");
        assert_eq!(v.len(), 2);
        assert!(v.iter().all(|i| i.page == 0));
        // penutup berlebih tidak membuat panik / level negatif
        let v = parse("</outline>\n</outline>\n<outline>\n<item page=\"2\">A</item>");
        assert_eq!(v[0].level, 0);
    }

    #[test]
    fn entities() {
        assert_eq!(unescape("a &amp; b &#65;&#x42; &bogus; &"), "a & b AB &bogus; &");
        assert_eq!(unescape("x&lt;&gt;&quot;&apos;"), "x<>\"'");
    }

    #[test]
    fn depth_is_capped() {
        let mut xml = String::new();
        for _ in 0..20 { xml.push_str("<outline>\n"); }
        xml.push_str("<item page=\"1\">dalam</item>\n");
        assert_eq!(parse(&xml)[0].level, MAX_LEVEL);
    }

    #[test]
    fn real_file_if_available() {
        // Bila pdftohtml ada dan ada berkas contoh lewat DSAPPS_TEST_PDF, pastikan load() tak panik.
        if let Ok(p) = std::env::var("DSAPPS_TEST_PDF") { let _ = load(Path::new(&p)); }
    }
}
