//! Pencarian teks PDF (murni, tanpa GTK, bisa diuji): mengurai keluaran `pdftotext -bbox` lalu mencari
//! kecocokan beserta kotaknya (dalam poin PDF, asal kiri-atas) untuk disorot di halaman.

/// Satu kata di halaman: kotaknya dan teksnya (sudah huruf kecil supaya pencarian tak peka kapital).
#[derive(Clone, Debug, PartialEq)]
pub struct Word { pub x0: f64, pub y0: f64, pub x1: f64, pub y1: f64, pub lower: String }

/// Satu kecocokan: nomor halaman (mulai 1) dan kotak-kotak (x0, y0, x1, y1) yang perlu disorot.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit { pub page: u32, pub rects: Vec<(f64, f64, f64, f64)> }

/// Batas jumlah kecocokan supaya pencarian kata sangat umum tidak membebani.
pub const MAX_HITS: usize = 5000;

fn attr(tag: &str, name: &str) -> Option<f64> {
    let key = format!("{name}=\"");
    let i = tag.find(&key)? + key.len();
    let rest = &tag[i..];
    rest[..rest.find('"')?].parse().ok()
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// Urai keluaran `pdftotext -bbox`: satu `Vec<Word>` per halaman, urut baca.
pub fn parse_bbox(xml: &str) -> Vec<Vec<Word>> {
    let mut pages: Vec<Vec<Word>> = Vec::new();
    for line in xml.lines() {
        let l = line.trim();
        if l.starts_with("<page") {
            pages.push(Vec::new());
        } else if l.starts_with("<word") {
            let Some(page) = pages.last_mut() else { continue };
            let Some(gt) = l.find('>') else { continue };
            let (tag, rest) = (&l[..gt], &l[gt + 1..]);
            let text = rest.strip_suffix("</word>").unwrap_or(rest);
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = (attr(tag, "xMin"), attr(tag, "yMin"), attr(tag, "xMax"), attr(tag, "yMax")) else { continue };
            page.push(Word { x0, y0, x1, y1, lower: unescape(text).to_lowercase() });
        }
    }
    pages
}

/// Cari `query` (tak peka kapital). Satu kata: cocok bila terkandung di sebuah kata. Beberapa kata: harus berurutan
/// (kata pertama berakhiran, tengah sama persis, terakhir berawalan token yang bersangkutan).
pub fn find(pages: &[Vec<Word>], query: &str) -> Vec<Hit> {
    let toks: Vec<String> = query.split_whitespace().map(|t| t.to_lowercase()).collect();
    let n = toks.len();
    let mut out = Vec::new();
    if n == 0 { return out; }
    for (pi, words) in pages.iter().enumerate() {
        if words.len() < n { continue; }
        for i in 0..=words.len() - n {
            let ok = (0..n).all(|k| {
                let (w, t) = (words[i + k].lower.as_str(), toks[k].as_str());
                if n == 1 { w.contains(t) } else if k == 0 { w.ends_with(t) } else if k == n - 1 { w.starts_with(t) } else { w == t }
            });
            if ok {
                out.push(Hit { page: pi as u32 + 1, rects: words[i..i + n].iter().map(|w| (w.x0, w.y0, w.x1, w.y1)).collect() });
                if out.len() >= MAX_HITS { return out; }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<doc>
  <page width="595.000000" height="842.000000">
    <word xMin="72.0" yMin="70.0" xMax="110.0" yMax="82.0">Halo</word>
    <word xMin="114.0" yMin="70.0" xMax="160.0" yMax="82.0">Dunia</word>
    <word xMin="72.0" yMin="90.0" xMax="120.0" yMax="102.0">A&amp;B</word>
  </page>
  <page width="595.000000" height="842.000000">
    <word xMin="72.0" yMin="70.0" xMax="130.0" yMax="82.0">dunia</word>
    <word xMin="134.0" yMin="70.0" xMax="170.0" yMax="82.0">baru</word>
  </page>
</doc>"#;

    #[test]
    fn parse_pages_and_words() {
        let p = parse_bbox(SAMPLE);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].len(), 3);
        assert_eq!(p[0][0].lower, "halo");
        assert_eq!(p[0][2].lower, "a&b");
        assert_eq!((p[1][1].x0, p[1][1].x1), (134.0, 170.0));
    }

    #[test]
    fn single_word_case_insensitive_across_pages() {
        let h = find(&parse_bbox(SAMPLE), "DUNIA");
        assert_eq!(h.iter().map(|x| x.page).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn substring_and_entity() {
        let p = parse_bbox(SAMPLE);
        assert_eq!(find(&p, "uni").len(), 2);
        assert_eq!(find(&p, "a&b").len(), 1);
    }

    #[test]
    fn multi_word_in_order() {
        let p = parse_bbox(SAMPLE);
        let h = find(&p, "halo dunia");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].rects.len(), 2);
        assert!(find(&p, "dunia halo").is_empty());
        assert_eq!(find(&p, "dunia baru")[0].page, 2);
    }

    #[test]
    fn empty_query_and_no_match() {
        let p = parse_bbox(SAMPLE);
        assert!(find(&p, "   ").is_empty());
        assert!(find(&p, "tidakada").is_empty());
    }
}
