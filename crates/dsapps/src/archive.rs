//! Kompres & ekstrak untuk DS Files. Murni (tanpa GTK): hanya menyusun perintah `tar`/`zip`/`7z`/`gzip`/dst.
//! Program luar dijalankan lewat `run`; nama berkas selalu diberi awalan `./` supaya nama berawalan `-` aman.
use std::{fs, path::{Path, PathBuf}, process::{Command, Stdio}};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format { Zip, Tar, TarGz, TarBz2, TarXz, TarZst, SevenZ, Rar, Gen7, Gz, Bz2, Xz, Zst }

/// Format yang ditawarkan di dialog Kompres (untuk banyak berkas / folder).
pub const MULTI: &[Format] = &[Format::Zip, Format::TarGz, Format::TarXz, Format::TarBz2, Format::TarZst, Format::SevenZ, Format::Tar];
/// Format yang hanya untuk satu berkas biasa (bukan folder).
pub const SINGLE: &[Format] = &[Format::Gz, Format::Xz, Format::Bz2, Format::Zst];

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "ZIP (Deflate)", Format::Tar => "TAR (tanpa kompresi)", Format::TarGz => "TAR.GZ (gzip)",
            Format::TarBz2 => "TAR.BZ2 (bzip2)", Format::TarXz => "TAR.XZ (xz/LZMA2)", Format::TarZst => "TAR.ZST (zstd)",
            Format::SevenZ => "7Z (LZMA2)", Format::Rar => "RAR (hanya ekstrak)", Format::Gen7 => "Arsip lain (hanya ekstrak)", Format::Gz => "GZ (gzip)", Format::Bz2 => "BZ2 (bzip2)",
            Format::Xz => "XZ (xz/LZMA2)", Format::Zst => "ZST (zstd)",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Format::Zip => ".zip", Format::Tar => ".tar", Format::TarGz => ".tar.gz", Format::TarBz2 => ".tar.bz2",
            Format::TarXz => ".tar.xz", Format::TarZst => ".tar.zst", Format::SevenZ => ".7z", Format::Rar => ".rar", Format::Gen7 => "",
            Format::Gz => ".gz", Format::Bz2 => ".bz2", Format::Xz => ".xz", Format::Zst => ".zst",
        }
    }
    /// (terendah, tertinggi, bawaan). `None` = format tanpa level.
    pub fn levels(self) -> Option<(u8, u8, u8)> {
        match self {
            Format::Tar | Format::Rar | Format::Gen7 => None,
            Format::Zip | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::SevenZ | Format::Gz | Format::Bz2 | Format::Xz => Some((1, 9, 6)),
            Format::TarZst | Format::Zst => Some((1, 19, 3)),
        }
    }
    /// Program yang harus ada untuk format ini.
    pub fn tool(self) -> &'static str {
        match self {
            Format::Zip => "zip", Format::SevenZ | Format::Rar | Format::Gen7 => "7z", Format::Tar => "tar",
            Format::TarGz | Format::Gz => "gzip", Format::TarBz2 | Format::Bz2 => "bzip2",
            Format::TarXz | Format::Xz => "xz", Format::TarZst | Format::Zst => "zstd",
        }
    }
    pub fn is_single(self) -> bool { matches!(self, Format::Gz | Format::Bz2 | Format::Xz | Format::Zst) }
}

/// Ekstensi lain yang dibaca `7z` (hanya ekstrak): citra disk, paket, dan arsip lama.
const GEN7: &[&str] = &[".iso", ".deb", ".udeb", ".rpm", ".cab", ".cpio", ".squashfs", ".sqsh", ".lzma", ".arj", ".lzh", ".lha",
    ".dmg", ".zipx", ".wim", ".vhd", ".vhdx", ".z"];

/// Kenali arsip dari nama berkas (tanpa membedakan huruf besar/kecil).
pub fn detect(p: &Path) -> Option<Format> {
    let n = p.file_name()?.to_string_lossy().to_ascii_lowercase();
    let t = |s: &[&str]| s.iter().any(|e| n.ends_with(e));
    Some(if t(&[".tar.gz", ".tgz"]) { Format::TarGz }
    else if t(&[".tar.bz2", ".tbz2", ".tbz"]) { Format::TarBz2 }
    else if t(&[".tar.xz", ".txz"]) { Format::TarXz }
    else if t(&[".tar.zst", ".tzst"]) { Format::TarZst }
    else if t(&[".tar"]) { Format::Tar }
    else if t(&[".zip", ".jar", ".apk"]) { Format::Zip }
    else if t(&[".7z"]) { Format::SevenZ }
    else if t(&[".rar"]) { Format::Rar }
    else if t(GEN7) { Format::Gen7 }
    else if t(&[".gz"]) { Format::Gz }
    else if t(&[".bz2"]) { Format::Bz2 }
    else if t(&[".xz"]) { Format::Xz }
    else if t(&[".zst"]) { Format::Zst }
    else { return None })
}

/// Nama arsip tanpa ekstensi arsipnya: `a.tar.gz` -> `a`, `foto.png.gz` -> `foto.png`.
pub fn stem(p: &Path) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match detect(p) {
        Some(_) => {
            let lower = name.to_ascii_lowercase();
            for e in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".tbz", ".txz", ".tzst", ".tar", ".zip", ".jar", ".apk", ".7z", ".rar", ".iso", ".deb", ".udeb", ".rpm", ".cab", ".cpio", ".squashfs", ".sqsh", ".lzma", ".arj", ".lzh", ".lha", ".dmg", ".zipx", ".wim", ".vhdx", ".vhd", ".z", ".gz", ".bz2", ".xz", ".zst"] {
                if lower.ends_with(e) { return name[..name.len() - e.len()].to_string(); }
            }
            name
        }
        None => name,
    }
}

/// Satu perintah siap jalan.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cmd { pub argv: Vec<String>, pub cwd: Option<PathBuf>, pub stdout_to: Option<PathBuf> }

fn s(x: &str) -> String { x.to_string() }
fn dot(n: &str) -> String { format!("./{n}") }
fn clamp(f: Format, lvl: u8) -> Option<u8> { f.levels().map(|(lo, hi, _)| lvl.clamp(lo, hi)) }

/// Susun perintah kompres. `names` = nama berkas/folder di dalam `dir` (bukan path penuh); `out` = arsip hasil (path penuh).
/// Format satu-berkas (`Gz`...) hanya menerima tepat satu berkas biasa; hasilnya `<berkas><ext>` di folder yang sama (`out` diabaikan).
pub fn compress_cmd(f: Format, level: u8, dir: &Path, names: &[String], out: &Path) -> Result<Cmd, String> {
    if names.is_empty() { return Err(s("Tidak ada yang dikompres.")); }
    let lv = clamp(f, level);
    let cwd = Some(dir.to_path_buf());
    let rel: Vec<String> = names.iter().map(|n| dot(n)).collect();
    let o = out.to_string_lossy().to_string();
    let argv: Vec<String> = match f {
        Format::Zip => {
            let mut v = vec![s("zip"), s("-r"), s("-q"), format!("-{}", lv.unwrap_or(6)), o];
            v.extend(rel); v
        }
        Format::Rar | Format::Gen7 => return Err(s("Format ini hanya bisa diekstrak, tidak bisa dibuat.")),
        Format::SevenZ => {
            let mut v = vec![s("7z"), s("a"), s("-y"), format!("-mx={}", lv.unwrap_or(6)), o];
            v.extend(rel); v
        }
        Format::Tar => { let mut v = vec![s("tar"), s("-cf"), o]; v.extend(rel); v }
        Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst => {
            let prog = match f { Format::TarGz => "gzip", Format::TarBz2 => "bzip2", Format::TarXz => "xz", _ => "zstd" };
            let l = lv.unwrap_or(6);
            // zstd di atas 19 butuh --ultra; kita batasi 19 sehingga tak perlu.
            let comp = if f == Format::TarZst { format!("zstd -{l} -q -T0") } else { format!("{prog} -{l}") };
            let mut v = vec![s("tar"), s("-I"), comp, s("-cf"), o];
            v.extend(rel); v
        }
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            if names.len() != 1 { return Err(s("Format ini hanya untuk satu berkas.")); }
            if dir.join(&names[0]).is_dir() { return Err(s("Format ini tidak bisa memampatkan folder; pakai TAR.* atau ZIP.")); }
            let l = lv.unwrap_or(6);
            let mut v = vec![s(f.tool()), format!("-{l}"), s("-k"), s("-f")];
            if f == Format::Zst { v.push(s("-q")); }
            v.push(dot(&names[0])); v
        }
    };
    Ok(Cmd { argv, cwd, stdout_to: None })
}

/// Susun perintah ekstrak `archive` ke folder `dest` (harus sudah dibuat).
pub fn extract_cmd(f: Format, archive: &Path, dest: &Path) -> Cmd {
    let a = archive.to_string_lossy().to_string();
    let d = dest.to_string_lossy().to_string();
    let mut stdout_to = None;
    let argv = match f {
        Format::Zip => vec![s("unzip"), s("-q"), s("-n"), a, s("-d"), d],
        Format::SevenZ | Format::Rar | Format::Gen7 => vec![s("7z"), s("x"), s("-y"), format!("-o{d}"), a],
        Format::Tar | Format::TarGz | Format::TarBz2 | Format::TarXz | Format::TarZst =>
            vec![s("tar"), s("-xf"), a, s("-C"), d],
        Format::Gz | Format::Bz2 | Format::Xz | Format::Zst => {
            stdout_to = Some(dest.join(stem(archive)));
            let prog = f.tool();
            let mut v = vec![s(prog), s("-d"), s("-c")];
            if f == Format::Zst { v.push(s("-q")); }
            v.push(a); v
        }
    };
    Cmd { argv, cwd: None, stdout_to }
}

/// Jalankan (blokir) perintah; panggil dari thread terpisah. Galat = teks stderr atau alasan gagal.
pub fn run(c: &Cmd) -> Result<(), String> {
    let mut cmd = Command::new(&c.argv[0]);
    cmd.args(&c.argv[1..]).stdin(Stdio::null()).stderr(Stdio::piped());
    if let Some(d) = &c.cwd { cmd.current_dir(d); }
    match &c.stdout_to {
        Some(p) => { cmd.stdout(Stdio::from(fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()))?)); }
        None => { cmd.stdout(Stdio::null()); }
    }
    let out = cmd.output().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound {
        format!("Program '{}' belum terpasang.", c.argv[0])
    } else { format!("{}: {e}", c.argv[0]) })?;
    if out.status.success() { Ok(()) } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if msg.is_empty() { format!("{} gagal (kode {:?}).", c.argv[0], out.status.code()) } else { msg })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_and_stem() {
        assert_eq!(detect(Path::new("/x/A.TAR.GZ")), Some(Format::TarGz));
        assert_eq!(detect(Path::new("a.tgz")), Some(Format::TarGz));
        assert_eq!(detect(Path::new("a.zip")), Some(Format::Zip));
        assert_eq!(detect(Path::new("a.txt")), None);
        assert_eq!(detect(Path::new("foto.png.gz")), Some(Format::Gz));
        assert_eq!(stem(Path::new("/x/data.tar.xz")), "data");
        assert_eq!(stem(Path::new("foto.png.gz")), "foto.png");
        assert_eq!(stem(Path::new("plain.txt")), "plain.txt");
    }

    fn have(tool: &str) -> bool { Command::new(tool).arg("--help").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() }

    #[test]
    fn gen7_detect_and_stem() {
        for (n, st) in [("a.ISO", "a"), ("x.deb", "x"), ("pkg.rpm", "pkg"), ("w.cab", "w"), ("fs.squashfs", "fs"), ("a.tar.Z", "a.tar"), ("d.vhdx", "d")] {
            assert_eq!(detect(Path::new(n)), Some(Format::Gen7), "{n}");
            assert_eq!(stem(Path::new(n)), st, "{n}");
        }
        assert_eq!(detect(Path::new("a.docx")), None);
        assert!(compress_cmd(Format::Gen7, 6, Path::new("/d"), &[s("a")], Path::new("/d/a")).is_err());
        assert_eq!(extract_cmd(Format::Gen7, Path::new("/d/a.iso"), Path::new("/o")).argv[0], "7z");
    }

    /// Bolak-balik sungguhan untuk tiap format yang programnya terpasang (yang tak ada dilewati, bukan dianggap lolos palsu).
    #[test]
    fn real_roundtrips_all_available() {
        let base = std::env::temp_dir().join(format!("dsarc-all-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let mut tested = Vec::new();
        for f in MULTI.iter().chain(SINGLE.iter()).copied() {
            if !have(f.tool()) { continue; }
            let dir = base.join(format!("{f:?}"));
            fs::create_dir_all(dir.join("src/sub")).unwrap();
            fs::write(dir.join("src/sub/b.txt"), "isi-b").unwrap();
            fs::write(dir.join("one.txt"), "isi-satu").unwrap();
            let (names, out): (Vec<String>, PathBuf) = if f.is_single() { (vec![s("one.txt")], dir.join(format!("one.txt{}", f.ext()))) }
                else { (vec![s("src"), s("one.txt")], dir.join(format!("o{}", f.ext()))) };
            run(&compress_cmd(f, 3, &dir, &names, &out).unwrap()).unwrap_or_else(|e| panic!("kompres {f:?}: {e}"));
            assert!(out.exists(), "{f:?}");
            assert_eq!(detect(&out), Some(f), "{f:?}");
            let dest = dir.join("ex");
            fs::create_dir(&dest).unwrap();
            run(&extract_cmd(f, &out, &dest)).unwrap_or_else(|e| panic!("ekstrak {f:?}: {e}"));
            if f.is_single() { assert_eq!(fs::read_to_string(dest.join("one.txt")).unwrap(), "isi-satu", "{f:?}"); }
            else {
                assert_eq!(fs::read_to_string(dest.join("src/sub/b.txt")).unwrap(), "isi-b", "{f:?}");
                assert_eq!(fs::read_to_string(dest.join("one.txt")).unwrap(), "isi-satu", "{f:?}");
            }
            tested.push(f);
        }
        let _ = fs::remove_dir_all(&base);
        eprintln!("format teruji sungguhan: {tested:?}");
        assert!(tested.contains(&Format::TarGz));
    }

    #[test]
    fn rar_extract_only() {
        assert_eq!(detect(Path::new("/x/a.RAR")), Some(Format::Rar));
        assert_eq!(stem(Path::new("a.rar")), "a");
        assert!(compress_cmd(Format::Rar, 6, Path::new("/d"), &[s("a")], Path::new("/d/a.rar")).is_err());
        assert!(!MULTI.contains(&Format::Rar) && !SINGLE.contains(&Format::Rar));
        let e = extract_cmd(Format::Rar, Path::new("/d/a.rar"), Path::new("/o"));
        assert_eq!(e.argv, vec![s("7z"), s("x"), s("-y"), s("-o/o"), s("/d/a.rar")]);
    }

    #[test]
    fn levels_clamped() {
        let c = compress_cmd(Format::TarZst, 99, Path::new("/d"), &[s("a")], Path::new("/d/a.tar.zst")).unwrap();
        assert!(c.argv.contains(&s("zstd -19 -q -T0")));
        let c = compress_cmd(Format::Zip, 0, Path::new("/d"), &[s("a")], Path::new("/d/a.zip")).unwrap();
        assert_eq!(c.argv[3], "-1");
        assert!(Format::Tar.levels().is_none());
    }

    #[test]
    fn names_are_protected_from_option_injection() {
        let c = compress_cmd(Format::TarGz, 6, Path::new("/d"), &[s("-odd.txt")], Path::new("/d/o.tar.gz")).unwrap();
        assert_eq!(c.argv.last().unwrap(), "./-odd.txt");
        assert_eq!(c.cwd, Some(PathBuf::from("/d")));
    }

    #[test]
    fn single_file_formats() {
        assert!(compress_cmd(Format::Gz, 6, Path::new("/d"), &[s("a"), s("b")], Path::new("/d/x")).is_err());
        assert!(compress_cmd(Format::Gz, 6, Path::new("/d"), &[], Path::new("/d/x")).is_err());
        let e = extract_cmd(Format::Gz, Path::new("/d/foto.png.gz"), Path::new("/out"));
        assert_eq!(e.stdout_to, Some(PathBuf::from("/out/foto.png")));
        assert_eq!(e.argv, vec![s("gzip"), s("-d"), s("-c"), s("/d/foto.png.gz")]);
    }

    #[test]
    fn extract_forms() {
        let e = extract_cmd(Format::TarXz, Path::new("/d/a.tar.xz"), Path::new("/o"));
        assert_eq!(e.argv, vec![s("tar"), s("-xf"), s("/d/a.tar.xz"), s("-C"), s("/o")]);
        let e = extract_cmd(Format::Zip, Path::new("/d/a.zip"), Path::new("/o"));
        assert_eq!(e.argv[0], "unzip");
        let e = extract_cmd(Format::SevenZ, Path::new("/d/a.7z"), Path::new("/o"));
        assert!(e.argv.contains(&s("-o/o")));
    }

    #[test]
    fn real_roundtrip_tar_gz() {
        let base = std::env::temp_dir().join(format!("dsarc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src/sub")).unwrap();
        fs::write(base.join("src/sub/b.txt"), "yo").unwrap();
        fs::write(base.join("-odd.txt"), "x").unwrap();
        let out = base.join("o.tar.gz");
        let c = compress_cmd(Format::TarGz, 6, &base, &[s("src"), s("-odd.txt")], &out).unwrap();
        run(&c).unwrap();
        let dest = base.join("ex");
        fs::create_dir(&dest).unwrap();
        run(&extract_cmd(Format::TarGz, &out, &dest)).unwrap();
        assert_eq!(fs::read_to_string(dest.join("src/sub/b.txt")).unwrap(), "yo");
        assert_eq!(fs::read_to_string(dest.join("-odd.txt")).unwrap(), "x");
        let _ = fs::remove_dir_all(&base);
    }
}
