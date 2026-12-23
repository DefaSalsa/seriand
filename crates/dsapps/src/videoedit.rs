//! Simpan video yang diputar/dibalik di DS Media. Murni (tanpa GTK): hanya menyusun argumen `ffmpeg` dan menjalankannya.
//! Urutan operasi sama dengan `imgedit::Transform`: balik kiri-kanan dulu, lalu putar searah jarum jam. Video dienkode ulang.
use crate::imgedit::Transform;
use std::{path::Path, process::{Command, Stdio}};

/// Filter video untuk `t` (None bila tak ada putaran/balik). Kecerahan/kontras tidak dipakai untuk video.
pub fn filter(t: &Transform) -> Option<String> {
    let mut f: Vec<&str> = Vec::new();
    if t.flip { f.push("hflip"); }
    match t.rot % 4 {
        1 => f.push("transpose=1"),
        2 => { f.push("hflip"); f.push("vflip"); }
        3 => f.push("transpose=2"),
        _ => {}
    }
    if f.is_empty() { None } else { Some(f.join(",")) }
}

/// Argumen `ffmpeg` lengkap (tanpa nama program). Penyandi menurut ekstensi tujuan; audio disalin apa adanya.
pub fn ffmpeg_args(src: &Path, dst: &Path, t: &Transform) -> Option<Vec<String>> {
    let vf = filter(t)?;
    let ext = dst.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    let s = |x: &str| x.to_string();
    let mut v = vec![s("-nostdin"), s("-y"), s("-v"), s("error"), s("-i"), src.to_string_lossy().to_string(), s("-vf"), vf];
    match ext.as_str() {
        "webm" => v.extend(["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "32"].map(s)),
        "ogv" => v.extend(["-c:v", "libtheora", "-q:v", "7"].map(s)),
        _ => v.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p"].map(s)),
    }
    v.extend(["-c:a", "copy"].map(s));
    v.push(dst.to_string_lossy().to_string());
    Some(v)
}

/// Jalankan (blokir; panggil dari thread terpisah). Galat = teks stderr ffmpeg atau alasan gagal.
pub fn run(src: &Path, dst: &Path, t: &Transform) -> Result<(), String> {
    if src == dst { return Err("Tujuan tidak boleh sama dengan berkas asli.".to_string()); }
    let args = ffmpeg_args(src, dst, t).ok_or("Belum ada putaran/balik untuk disimpan.")?;
    let out = Command::new("ffmpeg").args(&args).stdin(Stdio::null()).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { "Program 'ffmpeg' belum terpasang.".to_string() } else { format!("ffmpeg: {e}") }
    })?;
    if out.status.success() { Ok(()) } else {
        let _ = std::fs::remove_file(dst);
        let m = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if m.is_empty() { format!("ffmpeg gagal (kode {:?}).", out.status.code()) } else { m })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(rot: u8, flip: bool) -> Transform { Transform { rot, flip, ..Default::default() } }

    #[test]
    fn filters() {
        assert_eq!(filter(&t(0, false)), None);
        assert_eq!(filter(&t(1, false)).unwrap(), "transpose=1");
        assert_eq!(filter(&t(2, false)).unwrap(), "hflip,vflip");
        assert_eq!(filter(&t(3, false)).unwrap(), "transpose=2");
        assert_eq!(filter(&t(0, true)).unwrap(), "hflip");
        assert_eq!(filter(&t(1, true)).unwrap(), "hflip,transpose=1");
        // kecerahan saja bukan perubahan video
        assert_eq!(filter(&Transform { bright: 2, ..Default::default() }), None);
    }

    /// Uji sungguhan bila ffmpeg + libx264 ada: video 64x32 diputar 90° harus menjadi 32x64.
    #[test]
    fn real_rotation_if_ffmpeg() {
        let base = std::env::temp_dir().join(format!("dsvid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let (src, dst) = (base.join("in.mp4"), base.join("out.mp4"));
        let made = Command::new("ffmpeg").args(["-nostdin", "-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=64x32:rate=5:duration=1", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(&src).status().map(|s| s.success()).unwrap_or(false);
        if made {
            run(&src, &dst, &t(1, false)).unwrap();
            let p = Command::new("ffprobe").args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0"]).arg(&dst).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&p.stdout).trim(), "32,64");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn args_by_extension_and_paths() {
        let a = ffmpeg_args(Path::new("/v/a b.mp4"), Path::new("/v/o.mp4"), &t(1, false)).unwrap();
        assert!(a.windows(2).any(|w| w == ["-i", "/v/a b.mp4"]) && a.contains(&"libx264".to_string()) && a.last().unwrap() == "/v/o.mp4");
        assert!(ffmpeg_args(Path::new("a.mkv"), Path::new("o.webm"), &t(2, false)).unwrap().contains(&"libvpx-vp9".to_string()));
        assert!(ffmpeg_args(Path::new("a.mkv"), Path::new("o.ogv"), &t(2, false)).unwrap().contains(&"libtheora".to_string()));
        assert!(ffmpeg_args(Path::new("a.mp4"), Path::new("o.mp4"), &t(0, false)).is_none());
        assert!(run(Path::new("/x/a.mp4"), Path::new("/x/a.mp4"), &t(1, false)).is_err());
    }
}
