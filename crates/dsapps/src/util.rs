//! Fungsi murni untuk kelima aplikasi DS (tanpa GTK, bisa diuji tanpa layar).
use std::{fs, io, path::{Path, PathBuf}};

pub fn human_size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 { v /= 1024.0; i += 1; }
    if i == 0 { format!("{n} B") } else { format!("{:.1} {}", v, U[i]) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Image, Audio, Video, Pdf, Text, Other }

const IMG: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "tif", "tiff", "ico"];
const AUD: &[&str] = &["mp3", "flac", "ogg", "oga", "opus", "wav", "m4a", "aac", "wma", "mka"];
const VID: &[&str] = &["mp4", "mkv", "webm", "avi", "mov", "m4v", "mpg", "mpeg", "ogv", "flv", "wmv"];
const TXT: &[&str] = &["txt", "md", "rs", "toml", "json", "xml", "yaml", "yml", "ini", "conf", "cfg", "log", "sh", "py", "c", "h",
    "cpp", "hpp", "js", "ts", "html", "htm", "css", "csv", "desktop", "service", "list", "lock", "tex", "rst", "go", "java", "lua"];
const TXT_NAMES: &[&str] = &["readme", "makefile", "license", "changelog", "dockerfile", "cargo.lock"];

pub fn kind_of(p: &Path) -> Kind {
    let ext = p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    let e = ext.as_str();
    if e == "pdf" { return Kind::Pdf; }
    if IMG.contains(&e) { return Kind::Image; }
    if AUD.contains(&e) { return Kind::Audio; }
    if VID.contains(&e) { return Kind::Video; }
    if TXT.contains(&e) { return Kind::Text; }
    let name = p.file_name().and_then(|n| n.to_str()).map(|n| n.to_ascii_lowercase()).unwrap_or_default();
    if TXT_NAMES.contains(&name.as_str()) { Kind::Text } else { Kind::Other }
}

/// Nama baru yang belum ada: `a.txt` -> `a (1).txt` -> `a (2).txt` ...
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() { return first; }
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i..]), _ => (name, "") };
    let mut n = 1u32;
    loop {
        let c = dir.join(format!("{stem} ({n}){ext}"));
        if !c.exists() { return c; }
        n += 1;
    }
}

pub fn copy_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    let md = fs::symlink_metadata(src)?;
    if md.is_dir() {
        fs::create_dir(dst)?;
        for e in fs::read_dir(src)? {
            let e = e?;
            copy_recursive(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ())
    }
}

pub fn move_path(src: &Path, dst: &Path) -> io::Result<()> {
    if fs::rename(src, dst).is_ok() { return Ok(()); }
    copy_recursive(src, dst)?;
    if fs::symlink_metadata(src)?.is_dir() { fs::remove_dir_all(src) } else { fs::remove_file(src) }
}

#[derive(Clone, Debug)]
pub struct Entry { pub name: String, pub path: PathBuf, pub is_dir: bool, pub size: u64, pub mtime: Option<u64> }

/// Isi folder: folder dulu, lalu berkas, urut nama tanpa membedakan huruf besar/kecil.
pub fn list_dir(dir: &Path, hidden: bool) -> io::Result<Vec<Entry>> {
    let mut v = Vec::new();
    for e in fs::read_dir(dir)? {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy().to_string();
        if !hidden && name.starts_with('.') { continue; }
        let path = e.path();
        let md = fs::metadata(&path).or_else(|_| e.metadata());
        let Ok(md) = md else { continue };
        let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
        v.push(Entry { name, path, is_dir: md.is_dir(), size: md.len(), mtime });
    }
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

/// Berkas media (gambar/audio/video) di satu folder, urut nama.
pub fn media_list(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()
        && matches!(kind_of(p), Kind::Image | Kind::Audio | Kind::Video)).collect()).unwrap_or_default();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

/// Jalankan program terpisah dan jangan biarkan jadi zombie.
pub fn spawn_detached(prog: &str, args: &[&str]) -> bool {
    match std::process::Command::new(prog).args(args).spawn() {
        Ok(mut c) => { std::thread::spawn(move || { let _ = c.wait(); }); true }
        Err(_) => false,
    }
}

/// Dari keluaran `pdfinfo -f 1 -l 1`: jumlah halaman.
pub fn parse_pdf_pages(info: &str) -> Option<u32> {
    info.lines().find_map(|l| l.strip_prefix("Pages:")).and_then(|r| r.trim().parse().ok())
}

/// Dari keluaran `pdfinfo -f 1 -l 1`: ukuran halaman pertama dalam poin (lebar, tinggi).
pub fn parse_pdf_size(info: &str) -> Option<(f64, f64)> {
    let l = info.lines().find(|l| l.contains(" size:"))?;
    let rest = l.split("size:").nth(1)?;
    let mut t = rest.split_whitespace();
    let w: f64 = t.next()?.parse().ok()?;
    t.next()?; // "x"
    let h: f64 = t.next()?.parse().ok()?;
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of(Path::new("a/Foto.JPG")), Kind::Image);
        assert_eq!(kind_of(Path::new("lagu.flac")), Kind::Audio);
        assert_eq!(kind_of(Path::new("film.mkv")), Kind::Video);
        assert_eq!(kind_of(Path::new("x.pdf")), Kind::Pdf);
        assert_eq!(kind_of(Path::new("catatan.md")), Kind::Text);
        assert_eq!(kind_of(Path::new("Makefile")), Kind::Text);
        assert_eq!(kind_of(Path::new("arsip.zip")), Kind::Other);
    }

    #[test]
    fn unique_and_copy_and_list() {
        let d = std::env::temp_dir().join(format!("dsapps-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("a.txt"), "x").unwrap();
        fs::write(d.join("sub/b.txt"), "y").unwrap();
        fs::write(d.join(".rahasia"), "z").unwrap();
        assert_eq!(unique_path(&d, "a.txt"), d.join("a (1).txt"));
        assert_eq!(unique_path(&d, "baru.txt"), d.join("baru.txt"));
        copy_recursive(&d.join("sub"), &d.join("sub2")).unwrap();
        assert_eq!(fs::read_to_string(d.join("sub2/b.txt")).unwrap(), "y");
        let l = list_dir(&d, false).unwrap();
        let names: Vec<_> = l.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "sub2", "a.txt"]); // folder dulu, tersembunyi tak tampil
        assert_eq!(list_dir(&d, true).unwrap().len(), 4);
        move_path(&d.join("a.txt"), &d.join("sub/a.txt")).unwrap();
        assert!(d.join("sub/a.txt").exists() && !d.join("a.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn pdf_info() {
        let info = "Title: x\nPages:           12\nPage    1 size: 595.276 x 841.89 pts (A4)\n";
        assert_eq!(parse_pdf_pages(info), Some(12));
        let (w, h) = parse_pdf_size(info).unwrap();
        assert!((w - 595.276).abs() < 1e-6 && (h - 841.89).abs() < 1e-6);
        assert_eq!(parse_pdf_pages("kosong"), None);
    }
}

/// Nama berkas/folder tunggal yang aman dibuat (tanpa pemisah path, bukan "." / "..", tidak kosong).
pub fn valid_file_name(n: &str) -> bool {
    let n = n.trim();
    !n.is_empty() && n != "." && n != ".." && !n.contains('/') && !n.contains('\0') && n.len() <= 255
}

#[cfg(test)]
mod name_tests {
    use super::valid_file_name;
    #[test]
    fn names() {
        assert!(valid_file_name("a.txt") && valid_file_name(" b c ") && valid_file_name(".hidden"));
        assert!(!valid_file_name("") && !valid_file_name("  ") && !valid_file_name("..") && !valid_file_name("a/b") && !valid_file_name("."));
    }
}
