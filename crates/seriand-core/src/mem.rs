//! Anggaran RAM Seriand: ukur tumpukan desktop, dan turunkan efek otomatis bila memori sempit.
//!
//! Fungsi penilaian murni (teks/angka masuk -> keputusan keluar). Hanya `scan_stack` yang membaca /proc.
use crate::{Config, RAM_BUDGET_MB};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meminfo { pub total_mb: u64, pub avail_mb: u64 }

pub fn parse_meminfo(t: &str) -> Option<Meminfo> {
    let f = |k: &str| -> Option<u64> { t.lines().find(|l| l.starts_with(k))?.split_whitespace().nth(1)?.parse().ok() };
    Some(Meminfo { total_mb: f("MemTotal:")? / 1024, avail_mb: f("MemAvailable:")? / 1024 })
}

/// Nilai (kB) suatu kunci, mis. "Pss:" di smaps_rollup atau "VmRSS:" di status. Kunci harus memuat titik dua.
pub fn parse_kb(t: &str, key: &str) -> Option<u64> {
    t.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok())
}

/// Nama proses (kolom `comm`, maks 15 karakter) yang dihitung sebagai bagian desktop Seriand.
/// Aplikasi pengguna (Firefox dll.) dan Calamares (hanya saat memasang) sengaja tidak dihitung.
pub const STACK: &[&str] = &[
    "wayfire", "wf-panel", "wf-dock", "wf-background", "Xwayland", "dsdm", "dsde-settings", "dsde-panel",
    "kwin_x11", "Xorg", "openbox", "tint2", "picom",
    "pipewire", "pipewire-pulse", "wireplumber", "NetworkManager", "wpa_supplicant",
    "systemd", "systemd-journal", "systemd-logind", "systemd-udevd", "dbus-daemon", "polkitd",
];

pub fn is_stack(name: &str) -> bool { STACK.contains(&name) }

#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub mb: f32,
    /// true = PSS (memori bersama dibagi rata); false = RSS (menghitung ganda memori bersama, cenderung terlalu besar).
    pub pss: bool,
}

/// Proses tumpukan Seriand beserta pemakaian memorinya, terbesar dulu. smaps_rollup milik proses lain user
/// hanya terbaca oleh root; selain itu dipakai RSS dari `status`.
pub fn scan_stack() -> Vec<Proc> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return v };
    for e in rd.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
        let dir = e.path();
        let Ok(name) = std::fs::read_to_string(dir.join("comm")) else { continue };
        let name = name.trim().to_string();
        if !is_stack(&name) { continue; }
        let pss = std::fs::read_to_string(dir.join("smaps_rollup")).ok().and_then(|t| parse_kb(&t, "Pss:"));
        let (kb, is_pss) = match pss {
            Some(k) => (k, true),
            None => match std::fs::read_to_string(dir.join("status")).ok().and_then(|t| parse_kb(&t, "VmRSS:")) {
                Some(k) => (k, false),
                None => continue,
            },
        };
        v.push(Proc { pid, name, mb: kb as f32 / 1024.0, pss: is_pss });
    }
    v.sort_by(|a, b| b.mb.partial_cmp(&a.mb).unwrap_or(std::cmp::Ordering::Equal));
    v
}

pub fn stack_mb(v: &[Proc]) -> f32 { v.iter().map(|p| p.mb).sum() }

/// Tahap penghematan otomatis. Hanya turun, tidak naik lagi dalam satu sesi (mencegah bolak-balik).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage { Normal, NoBlur, Lean }

impl Stage {
    pub fn name(self) -> &'static str { match self { Stage::Normal => "normal", Stage::NoBlur => "tanpa blur", Stage::Lean => "hemat (tanpa blur & wobbly)" } }
}

/// `avail_mb` = MemAvailable sistem; `stack_mb` = jumlah memori proses tumpukan Seriand.
pub fn next_stage(cur: Stage, avail_mb: u64, stack_mb: f32) -> Stage {
    let budget = RAM_BUDGET_MB as f32;
    let want = if avail_mb < 200 || stack_mb > budget { Stage::Lean }
        else if avail_mb < 350 || stack_mb > budget * 0.8 { Stage::NoBlur }
        else { Stage::Normal };
    cur.max(want)
}

/// Blur (lewat Caps.low_ram) mati sejak NoBlur.
pub fn stage_low_ram(st: Stage) -> bool { st >= Stage::NoBlur }

/// Config efektif di sebuah tahap: Lean mematikan wobbly.
pub fn stage_config(cfg: &Config, st: Stage) -> Config {
    let mut c = cfg.clone();
    if st == Stage::Lean { c.wobbly = false; }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn meminfo() {
        let m = parse_meminfo("MemTotal:        2048000 kB\nMemFree: 1 kB\nMemAvailable:    1024000 kB\n").unwrap();
        assert_eq!(m, Meminfo { total_mb: 2000, avail_mb: 1000 });
        assert_eq!(parse_meminfo("MemTotal: 1 kB\n"), None);
    }
    #[test] fn kb_fields() {
        assert_eq!(parse_kb("Rss:  10 kB\nPss:        2048 kB\nPss_Anon:  5 kB\n", "Pss:"), Some(2048));
        assert_eq!(parse_kb("Name:\tx\nVmRSS:\t  512 kB\n", "VmRSS:"), Some(512));
        assert_eq!(parse_kb("Pss_Anon: 5 kB\n", "Pss:"), None);
    }
    #[test] fn stack_names() {
        assert!(is_stack("wayfire") && is_stack("pipewire-pulse") && is_stack("systemd-journal"));
        assert!(!is_stack("firefox-esr") && !is_stack("calamares"));
    }
    #[test] fn stages_only_go_down() {
        assert_eq!(next_stage(Stage::Normal, 900, 300.0), Stage::Normal);
        assert_eq!(next_stage(Stage::Normal, 300, 300.0), Stage::NoBlur); // RAM tersedia sempit
        assert_eq!(next_stage(Stage::Normal, 900, 420.0), Stage::NoBlur); // tumpukan > 80% anggaran
        assert_eq!(next_stage(Stage::Normal, 900, 600.0), Stage::Lean);   // melewati anggaran
        assert_eq!(next_stage(Stage::Normal, 150, 100.0), Stage::Lean);
        assert_eq!(next_stage(Stage::Lean, 2000, 100.0), Stage::Lean);    // tak naik lagi
        assert!(stage_low_ram(Stage::NoBlur) && !stage_low_ram(Stage::Normal));
    }
    #[test] fn lean_disables_wobbly() {
        let c = Config::default();
        assert!(c.wobbly && stage_config(&c, Stage::NoBlur).wobbly && !stage_config(&c, Stage::Lean).wobbly);
    }
}
