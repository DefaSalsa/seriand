//! Penggambaran CPU lewat cairo (FFI langsung; libcairo sudah terpasang bersama GTK).
use super::scene::{Draw, Rect, Rgba, Scene};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};

#[repr(C)] struct Surf { _p: [u8; 0] }
#[repr(C)] struct Cr { _p: [u8; 0] }
#[repr(C)] #[derive(Default)] struct Extents { x_bearing: f64, y_bearing: f64, width: f64, height: f64, x_advance: f64, y_advance: f64 }

#[link(name = "cairo")]
extern "C" {
    fn cairo_image_surface_create_for_data(data: *mut u8, format: c_int, w: c_int, h: c_int, stride: c_int) -> *mut Surf;
    fn cairo_image_surface_create_from_png(path: *const c_char) -> *mut Surf;
    fn cairo_image_surface_get_width(s: *mut Surf) -> c_int;
    fn cairo_image_surface_get_height(s: *mut Surf) -> c_int;
    fn cairo_surface_status(s: *mut Surf) -> c_int;
    fn cairo_surface_flush(s: *mut Surf);
    fn cairo_surface_destroy(s: *mut Surf);
    fn cairo_create(s: *mut Surf) -> *mut Cr;
    fn cairo_destroy(c: *mut Cr);
    fn cairo_save(c: *mut Cr);
    fn cairo_restore(c: *mut Cr);
    fn cairo_scale(c: *mut Cr, x: f64, y: f64);
    fn cairo_translate(c: *mut Cr, x: f64, y: f64);
    fn cairo_new_sub_path(c: *mut Cr);
    fn cairo_close_path(c: *mut Cr);
    fn cairo_arc(c: *mut Cr, x: f64, y: f64, r: f64, a: f64, b: f64);
    fn cairo_rectangle(c: *mut Cr, x: f64, y: f64, w: f64, h: f64);
    fn cairo_fill(c: *mut Cr);
    fn cairo_set_source_rgba(c: *mut Cr, r: f64, g: f64, b: f64, a: f64);
    fn cairo_set_source_surface(c: *mut Cr, s: *mut Surf, x: f64, y: f64);
    fn cairo_paint(c: *mut Cr);
    fn cairo_push_group(c: *mut Cr);
    fn cairo_pop_group_to_source(c: *mut Cr);
    fn cairo_paint_with_alpha(c: *mut Cr, a: f64);
    fn cairo_select_font_face(c: *mut Cr, family: *const c_char, slant: c_int, weight: c_int);
    fn cairo_set_font_size(c: *mut Cr, size: f64);
    fn cairo_text_extents(c: *mut Cr, utf8: *const c_char, e: *mut Extents);
    fn cairo_move_to(c: *mut Cr, x: f64, y: f64);
    fn cairo_show_text(c: *mut Cr, utf8: *const c_char);
}

struct Image(*mut Surf);
impl Drop for Image {
    // SAFETY: dibuat oleh cairo, dihancurkan sekali.
    fn drop(&mut self) { unsafe { cairo_surface_destroy(self.0) } }
}

/// Cache ikon PNG (None = tidak ditemukan).
#[derive(Default)]
pub struct Icons(HashMap<String, Option<Image>>);
impl Icons {
    fn get(&mut self, name: &str) -> Option<*mut Surf> {
        self.0.entry(name.to_string()).or_insert_with(|| {
            let mut paths = Vec::new();
            if name.starts_with('/') { paths.push(name.to_string()); }
            else if !name.is_empty() && !name.contains('/') {
                for s in ["128x128", "96x96", "64x64", "48x48", "256x256", "32x32"] { paths.push(format!("/usr/share/icons/hicolor/{s}/apps/{name}.png")); }
                paths.push(format!("/usr/share/pixmaps/{name}.png"));
            }
            paths.into_iter().find_map(|p| {
                let c = CString::new(p).ok()?;
                // SAFETY: c ber-nul; status diperiksa (Image menghancurkan juga objek galat).
                unsafe { let i = Image(cairo_image_surface_create_from_png(c.as_ptr())); (cairo_surface_status(i.0) == 0).then_some(i) }
            })
        }).as_ref().map(|i| i.0)
    }
}

unsafe fn color(c: *mut Cr, k: Rgba) { cairo_set_source_rgba(c, k.0 as f64, k.1 as f64, k.2 as f64, k.3 as f64) }

unsafe fn round(c: *mut Cr, r: Rect, radius: f32) {
    let (x, y, w, h) = (r.x as f64, r.y as f64, r.w as f64, r.h as f64);
    let k = (radius as f64).min(w / 2.0).min(h / 2.0);
    if k <= 0.0 { cairo_rectangle(c, x, y, w, h); return; }
    let q = std::f64::consts::FRAC_PI_2;
    cairo_new_sub_path(c);
    cairo_arc(c, x + w - k, y + k, k, -q, 0.0);
    cairo_arc(c, x + w - k, y + h - k, k, 0.0, q);
    cairo_arc(c, x + k, y + h - k, k, q, 2.0 * q);
    cairo_arc(c, x + k, y + k, k, 2.0 * q, 3.0 * q);
    cairo_close_path(c);
}

unsafe fn text_width(c: *mut Cr, s: &CStr) -> f64 { let mut e = Extents::default(); cairo_text_extents(c, s.as_ptr(), &mut e); e.x_advance }

unsafe fn text(c: *mut Cr, x: f32, y: f32, size: f32, t: &str, k: Rgba, center: bool, max_w: f32) {
    cairo_select_font_face(c, b"sans-serif\0".as_ptr().cast(), 0, 0);
    cairo_set_font_size(c, size as f64);
    let clean: String = t.chars().filter(|ch| !ch.is_control()).collect();
    let mut s = CString::new(clean.clone()).unwrap_or_default();
    let mut n = clean.chars().count();
    while n > 1 && text_width(c, &s) > max_w as f64 {
        n -= 1;
        s = CString::new(clean.chars().take(n).chain(['…']).collect::<String>()).unwrap_or_default();
    }
    let w = text_width(c, &s);
    color(c, k);
    cairo_move_to(c, x as f64 - if center { w / 2.0 } else { 0.0 }, (y + size * 0.36) as f64);
    cairo_show_text(c, s.as_ptr());
}

/// Transformasi seluruh adegan (animasi menu).
#[derive(Clone, Copy)]
pub struct Xform { pub dy: f32, pub scale: f32, pub alpha: f32, pub cx: f32, pub cy: f32 }
pub const IDENTITY: Xform = Xform { dy: 0.0, scale: 1.0, alpha: 1.0, cx: 0.0, cy: 0.0 };

/// Gambar ke buffer ARGB8888 (premultiplied) berukuran `w*scale` x `h*scale`.
pub fn render(buf: &mut [u8], w: u32, h: u32, scale: u32, scene: &Scene, x: Xform, icons: &mut Icons) {
    let (pw, ph) = ((w * scale) as usize, (h * scale) as usize);
    let need = pw * ph * 4;
    if need == 0 || buf.len() < need { return; }
    buf[..need].fill(0);
    // SAFETY: buffer cukup besar dan hidup sampai surface dihancurkan di akhir fungsi.
    unsafe {
        let surf = cairo_image_surface_create_for_data(buf.as_mut_ptr(), 0, pw as c_int, ph as c_int, (pw * 4) as c_int);
        let c = cairo_create(surf);
        cairo_scale(c, scale as f64, scale as f64);
        cairo_push_group(c);
        cairo_translate(c, x.cx as f64, (x.cy + x.dy) as f64);
        cairo_scale(c, x.scale as f64, x.scale as f64);
        cairo_translate(c, -x.cx as f64, -x.cy as f64);
        for d in &scene.draws {
            match d {
                Draw::Round { r, radius, color: k } => { round(c, *r, *radius); color(c, *k); cairo_fill(c); }
                Draw::Text { x, y, size, text: t, color: k, center, max_w } => text(c, *x, *y, *size, t, *k, *center, *max_w),
                Draw::Icon { r, icon, label } => match icons.get(icon) {
                    Some(img) => {
                        let (iw, ih) = (cairo_image_surface_get_width(img).max(1), cairo_image_surface_get_height(img).max(1));
                        cairo_save(c);
                        cairo_translate(c, r.x as f64, r.y as f64);
                        cairo_scale(c, r.w as f64 / iw as f64, r.h as f64 / ih as f64);
                        cairo_set_source_surface(c, img, 0.0, 0.0);
                        cairo_paint(c);
                        cairo_restore(c);
                    }
                    None => {
                        let hue = label.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)) % 6;
                        let k = [(0.16, 0.50, 0.85), (0.55, 0.32, 0.80), (0.07, 0.60, 0.38), (0.90, 0.50, 0.12), (0.82, 0.25, 0.25), (0.12, 0.60, 0.66)][hue as usize];
                        round(c, *r, r.w * 0.24); color(c, (k.0, k.1, k.2, 1.0)); cairo_fill(c);
                        let first: String = label.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
                        text(c, r.x + r.w / 2.0, r.y + r.h / 2.0, r.h * 0.5, &first, (1.0, 1.0, 1.0, 1.0), true, r.w);
                    }
                },
            }
        }
        cairo_pop_group_to_source(c);
        cairo_paint_with_alpha(c, x.alpha as f64);
        cairo_destroy(c);
        cairo_surface_flush(surf);
        cairo_surface_destroy(surf);
    }
}
