//! Suntingan foto DS Media (murni, tanpa GTK, bisa diuji): rotasi dan balik.
//! Keadaan disimpan sebagai `Transform` terhadap gambar asli (balik kiri-kanan dulu, baru putar searah jarum jam),
//! jadi urutan operasi apa pun tetap satu keadaan kecil dan bisa disetel ulang tanpa memuat ulang berkas.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Transform {
    /// Jumlah putaran 90° searah jarum jam (0..=3), diterapkan SETELAH `flip`.
    pub rot: u8,
    /// Cermin kiri-kanan pada gambar asli.
    pub flip: bool,
    /// Kecerahan dan kontras dalam langkah -5..=5 (kecerahan 20/255 per langkah, kontras 15% per langkah).
    pub bright: i8,
    pub contrast: i8,
}

impl Transform {
    pub fn is_identity(&self) -> bool { self.rot % 4 == 0 && !self.flip && !self.has_tone() }
    pub fn has_tone(&self) -> bool { self.bright != 0 || self.contrast != 0 }
    pub fn brighter(&mut self, d: i8) { self.bright = (self.bright + d).clamp(-5, 5); }
    pub fn more_contrast(&mut self, d: i8) { self.contrast = (self.contrast + d).clamp(-5, 5); }
    pub fn reset(&mut self) { *self = Transform::default(); }
    /// Putar tampilan saat ini 90° searah jarum jam.
    pub fn rotate_cw(&mut self) { self.rot = (self.rot + 1) % 4; }
    /// Putar tampilan saat ini 90° berlawanan jarum jam.
    pub fn rotate_ccw(&mut self) { self.rot = (self.rot + 3) % 4; }
    pub fn rotate_180(&mut self) { self.rot = (self.rot + 2) % 4; }
    /// Cermin tampilan saat ini kiri-kanan.
    pub fn flip_horizontal(&mut self) { self.rot = (4 - self.rot % 4) % 4; self.flip = !self.flip; }
    /// Cermin tampilan saat ini atas-bawah (= cermin kiri-kanan lalu putar 180°).
    pub fn flip_vertical(&mut self) { self.rot = (6 - self.rot % 4) % 4; self.flip = !self.flip; }
    /// Derajat putaran untuk label status: 0, 90, 180, 270.
    pub fn degrees(&self) -> u32 { (self.rot as u32 % 4) * 90 }
    /// Teks ringkas untuk status bar, kosong bila tak ada perubahan.
    pub fn label(&self) -> String {
        let mut v: Vec<String> = Vec::new();
        if self.rot % 4 != 0 { v.push(format!("{}°", self.rot as u32 % 4 * 90)); }
        if self.flip { v.push("dibalik".to_string()); }
        if self.bright != 0 { v.push(format!("cerah {:+}", self.bright)); }
        if self.contrast != 0 { v.push(format!("kontras {:+}", self.contrast)); }
        v.join(" + ")
    }
}

/// Terapkan kecerahan/kontras pada data piksel (3 kanal pertama tiap piksel; alfa tak disentuh).
/// `n` = kanal per piksel (3 atau 4), `rs` = rowstride. v' = (v-128)*kontras + 128 + kecerahan, dibatasi 0..=255.
pub fn adjust_rgb(data: &mut [u8], n: usize, rs: usize, w: usize, h: usize, bright: i8, contrast: i8) {
    if n < 3 { return; }
    let c = 1.0 + contrast as f32 * 0.15;
    let b = bright as f32 * 20.0;
    let mut lut = [0u8; 256];
    for (i, o) in lut.iter_mut().enumerate() { *o = ((i as f32 - 128.0) * c + 128.0 + b).round().clamp(0.0, 255.0) as u8; }
    for y in 0..h {
        for x in 0..w {
            let i = y * rs + x * n;
            if i + 2 >= data.len() { return; }
            for k in 0..3 { data[i + k] = lut[data[i + k] as usize]; }
        }
    }
}

/// Persegi potong dari margin persen (kiri, atas, kanan, bawah) pada gambar w x h -> (x, y, lebar, tinggi).
/// None bila margin berlebih (kiri+kanan atau atas+bawah >= 100%) atau hasilnya kosong.
pub fn crop_rect(w: i32, h: i32, l: u8, t: u8, r: u8, b: u8) -> Option<(i32, i32, i32, i32)> {
    if w <= 0 || h <= 0 || l as u32 + r as u32 >= 100 || t as u32 + b as u32 >= 100 { return None; }
    let (x, y) = (w * l as i32 / 100, h * t as i32 / 100);
    let (cw, ch) = (w - x - w * r as i32 / 100, h - y - h * b as i32 / 100);
    if cw < 1 || ch < 1 { None } else { Some((x, y, cw, ch)) }
}

/// Ubah seleksi mouse (koordinat widget: x0,y0,x1,y1 sembarang urutan) menjadi persegi piksel gambar (x, y, lebar, tinggi).
/// Gambar `iw` x `ih` ditampilkan "pas" (skala seragam, dipusatkan) di widget `pw` x `ph`. Bagian seleksi di luar gambar dipotong;
/// None bila hasilnya lebih kecil dari 2 piksel.
pub fn widget_to_image_rect(pw: f64, ph: f64, iw: f64, ih: f64, sel: (f64, f64, f64, f64)) -> Option<(i32, i32, i32, i32)> {
    if pw <= 0.0 || ph <= 0.0 || iw <= 0.0 || ih <= 0.0 { return None; }
    let s = (pw / iw).min(ph / ih);
    let (ox, oy) = ((pw - iw * s) / 2.0, (ph - ih * s) / 2.0);
    let conv = |v: f64, o: f64, n: f64| ((v - o) / s).clamp(0.0, n);
    let (x0, x1) = (conv(sel.0.min(sel.2), ox, iw), conv(sel.0.max(sel.2), ox, iw));
    let (y0, y1) = (conv(sel.1.min(sel.3), oy, ih), conv(sel.1.max(sel.3), oy, ih));
    let (x, y) = (x0.round() as i32, y0.round() as i32);
    let (w, h) = (x1.round() as i32 - x, y1.round() as i32 - y);
    if w < 2 || h < 2 { None } else { Some((x, y, w, h)) }
}

/// Format simpan menurut ekstensi: (jenis untuk gdk-pixbuf, ekstensi yang perlu ditambahkan bila ekstensi tak dikenal).
/// Hanya format yang bisa DITULIS gdk-pixbuf: png, jpeg, bmp, tiff, ico. Selain itu disimpan sebagai png.
pub fn save_format(path: &Path) -> (&'static str, Option<&'static str>) {
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" => ("png", None),
        "jpg" | "jpeg" => ("jpeg", None),
        "bmp" => ("bmp", None),
        "tif" | "tiff" => ("tiff", None),
        "ico" => ("ico", None),
        _ => ("png", Some("png")),
    }
}

/// Nama berkas hasil simpan: tambahkan ekstensi bila format tak dikenal (mis. "foto" atau "foto.webp" -> "foto.png").
pub fn with_save_ext(path: &Path) -> std::path::PathBuf {
    match save_format(path).1 {
        Some(add) => {
            let mut s = path.as_os_str().to_os_string();
            s.push(".");
            s.push(add);
            std::path::PathBuf::from(s)
        }
        None => path.to_path_buf(),
    }
}

/// Saran nama untuk "Simpan sebagai": `foto.jpg` -> `foto (diputar).jpg`.
pub fn suggest_name(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "gambar".to_string());
    let ext = path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "png".to_string());
    format!("{stem} (diputar).{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Kisi kecil sebagai "gambar": baris = y, kolom = x.
    type G = Vec<Vec<u8>>;
    fn cw(g: &G) -> G { let (h, w) = (g.len(), g[0].len()); (0..w).map(|x| (0..h).map(|y| g[h - 1 - y][x]).collect()).collect() }
    fn ccw(g: &G) -> G { let (h, w) = (g.len(), g[0].len()); (0..w).map(|x| (0..h).map(|y| g[y][w - 1 - x]).collect()).collect() }
    fn fh(g: &G) -> G { g.iter().map(|r| r.iter().rev().cloned().collect()).collect() }
    fn fv(g: &G) -> G { g.iter().rev().cloned().collect() }
    fn apply(t: &Transform, g: &G) -> G {
        let mut v = if t.flip { fh(g) } else { g.clone() };
        for _ in 0..t.rot % 4 { v = cw(&v); }
        v
    }
    fn sample() -> G { vec![vec![1, 2, 3], vec![4, 5, 6]] }

    #[test]
    fn grid_helpers_are_sane() {
        assert_eq!(cw(&sample()), vec![vec![4, 1], vec![5, 2], vec![6, 3]]);
        assert_eq!(ccw(&sample()), vec![vec![3, 6], vec![2, 5], vec![1, 4]]);
        assert_eq!(ccw(&cw(&sample())), sample());
    }

    #[test]
    fn identity_and_roundtrips() {
        let mut t = Transform::default();
        assert!(t.is_identity() && t.label().is_empty());
        for _ in 0..4 { t.rotate_cw(); }
        assert!(t.is_identity());
        t.rotate_cw();
        t.rotate_ccw();
        assert!(t.is_identity());
        t.flip_horizontal();
        t.flip_horizontal();
        assert!(t.is_identity());
        t.flip_vertical();
        t.flip_vertical();
        assert!(t.is_identity());
        t.rotate_180();
        t.rotate_180();
        assert!(t.is_identity());
    }

    #[test]
    fn flip_h_then_v_is_rotate_180() {
        let (mut a, mut b) = (Transform::default(), Transform::default());
        a.flip_horizontal();
        a.flip_vertical();
        b.rotate_180();
        assert_eq!(apply(&a, &sample()), apply(&b, &sample()));
    }

    /// Setiap urutan operasi pada keadaan ringkas harus sama dengan menerapkan operasi itu langsung pada gambar yang sedang tampil.
    #[test]
    fn every_sequence_matches_direct_ops() {
        fn run(depth: u32, t: Transform, v: G) {
            assert_eq!(apply(&t, &sample()), v, "{t:?}");
            if depth == 0 { return; }
            let mut n = t; n.rotate_cw();         run(depth - 1, n, cw(&v));
            let mut n = t; n.rotate_ccw();        run(depth - 1, n, ccw(&v));
            let mut n = t; n.rotate_180();        run(depth - 1, n, cw(&cw(&v)));
            let mut n = t; n.flip_horizontal();   run(depth - 1, n, fh(&v));
            let mut n = t; n.flip_vertical();     run(depth - 1, n, fv(&v));
        }
        run(5, Transform::default(), sample());
    }

    #[test]
    fn labels() {
        let mut t = Transform::default();
        t.rotate_cw();
        assert_eq!(t.label(), "90°");
        assert_eq!(t.degrees(), 90);
        t.flip_horizontal();
        assert!(t.label().contains("dibalik"));
        t.reset();
        assert!(t.is_identity());
    }

    #[test]
    fn tone_adjust() {
        let mut t = Transform::default();
        t.brighter(9);
        assert_eq!(t.bright, 5);
        t.brighter(-20);
        assert_eq!(t.bright, -5);
        t.reset();
        assert!(t.is_identity());
        t.more_contrast(1);
        assert!(!t.is_identity() && t.label() == "kontras +1");
        // 1 piksel RGBA, rowstride 4 (+ 2 byte sisa baris yang tak boleh berubah)
        let mut d = vec![100u8, 128, 250, 77, 9, 9];
        adjust_rgb(&mut d, 4, 6, 1, 1, 1, 0);
        assert_eq!(d, vec![120, 148, 255, 77, 9, 9]);
        let mut d = vec![10u8, 128, 240];
        adjust_rgb(&mut d, 3, 3, 1, 1, 0, 5); // kontras 1.75
        assert_eq!(d, vec![0, 128, 255]);
        let mut d = vec![1u8, 2, 3];
        adjust_rgb(&mut d, 3, 3, 1, 1, 0, 0);
        assert_eq!(d, vec![1, 2, 3]);
    }

    #[test]
    fn crop_rects() {
        assert_eq!(crop_rect(200, 100, 0, 0, 0, 0), Some((0, 0, 200, 100)));
        assert_eq!(crop_rect(200, 100, 10, 20, 10, 20), Some((20, 20, 160, 60)));
        assert_eq!(crop_rect(200, 100, 50, 0, 50, 0), None);
        assert_eq!(crop_rect(200, 100, 0, 60, 0, 40), None);
        assert_eq!(crop_rect(0, 100, 0, 0, 0, 0), None);
        let (x, y, w, h) = crop_rect(3, 3, 33, 33, 33, 33).unwrap();
        assert!(x + w <= 3 && y + h <= 3 && w >= 1 && h >= 1);
    }

    #[test]
    fn mouse_selection_maps_to_pixels() {
        // gambar 100x100 di widget 200x100: skala 1, ditengah (ox = 50)
        assert_eq!(widget_to_image_rect(200.0, 100.0, 100.0, 100.0, (50.0, 0.0, 150.0, 50.0)), Some((0, 0, 100, 50)));
        // urutan sudut dibalik + melewati tepi gambar -> dipotong
        assert_eq!(widget_to_image_rect(200.0, 100.0, 100.0, 100.0, (190.0, 90.0, 100.0, 40.0)), Some((50, 40, 50, 50)));
        // skala 0.5, oy = 50
        assert_eq!(widget_to_image_rect(200.0, 200.0, 400.0, 200.0, (0.0, 50.0, 100.0, 150.0)), Some((0, 0, 200, 200)));
        // seluruhnya di luar gambar / terlalu kecil / ukuran tak sah
        assert_eq!(widget_to_image_rect(200.0, 100.0, 100.0, 100.0, (0.0, 0.0, 40.0, 90.0)), None);
        assert_eq!(widget_to_image_rect(200.0, 100.0, 100.0, 100.0, (100.0, 50.0, 101.0, 90.0)), None);
        assert_eq!(widget_to_image_rect(0.0, 100.0, 100.0, 100.0, (0.0, 0.0, 9.0, 9.0)), None);
    }

    #[test]
    fn save_formats() {
        assert_eq!(save_format(Path::new("a.JPG")), ("jpeg", None));
        assert_eq!(save_format(Path::new("a.png")), ("png", None));
        assert_eq!(save_format(Path::new("a.webp")), ("png", Some("png")));
        assert_eq!(with_save_ext(Path::new("/x/a.webp")), Path::new("/x/a.webp.png"));
        assert_eq!(with_save_ext(Path::new("/x/foto")), Path::new("/x/foto.png"));
        assert_eq!(with_save_ext(Path::new("/x/a.png")), Path::new("/x/a.png"));
        assert_eq!(suggest_name(Path::new("/x/foto.jpg")), "foto (diputar).jpg");
    }
}
