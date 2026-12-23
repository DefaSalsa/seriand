//! Jam dan status (jaringan, baterai) tanpa proses luar.
use std::os::raw::{c_char, c_int, c_long};

#[repr(C)] struct Tm { sec: c_int, min: c_int, hour: c_int, mday: c_int, mon: c_int, year: c_int, wday: c_int, yday: c_int, isdst: c_int, gmtoff: c_long, zone: *const c_char }
extern "C" { fn time(t: *mut c_long) -> c_long; fn localtime_r(t: *const c_long, out: *mut Tm) -> *mut Tm; }

/// (jam, menit) lokal.
pub fn now() -> (u32, u32) {
    // SAFETY: Tm nol sah; localtime_r menulis ke dalamnya.
    unsafe {
        let t = time(std::ptr::null_mut());
        let mut tm: Tm = std::mem::zeroed();
        localtime_r(&t, &mut tm);
        (tm.hour as u32, tm.min as u32)
    }
}

pub fn format_status(net_up: bool, battery: Option<u32>) -> String {
    let n = if net_up { "Online" } else { "Offline" };
    match battery { Some(b) => format!("{n}  {}%", b.min(100)), None => n.to_string() }
}

pub fn status() -> String {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();
    let dirs = |p: &str| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let net = dirs("/sys/class/net").into_iter().any(|p| !p.ends_with("lo") && read(p.join("operstate")) == "up");
    let bat = dirs("/sys/class/power_supply").into_iter().filter(|p| read(p.join("type")) == "Battery").find_map(|p| read(p.join("capacity")).parse().ok());
    format_status(net, bat)
}

#[cfg(test)]
mod tests {
    #[test] fn text() {
        assert_eq!(super::format_status(true, Some(150)), "Online  100%");
        assert_eq!(super::format_status(false, None), "Offline");
    }
}
