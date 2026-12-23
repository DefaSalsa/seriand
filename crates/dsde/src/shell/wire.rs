//! Protokol kawat Wayland minimal (tanpa crate): kirim/terima pesan, lewatkan fd, memori bersama.
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::raw::{c_char, c_int, c_uint, c_void};
use std::os::unix::net::UnixStream;

#[repr(C)] struct IoVec { base: *const c_void, len: usize }
#[repr(C)] struct MsgHdr { name: *const c_void, namelen: u32, iov: *const IoVec, iovlen: usize, control: *const c_void, controllen: usize, flags: c_int }
#[repr(C)] struct CmsgFd { len: usize, level: c_int, kind: c_int, fd: c_int, _pad: c_int }
#[repr(C)] struct PollFd { fd: c_int, events: i16, revents: i16 }

extern "C" {
    fn sendmsg(fd: c_int, msg: *const MsgHdr, flags: c_int) -> isize;
    fn poll(fds: *mut PollFd, n: u64, timeout: c_int) -> c_int;
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn ftruncate(fd: c_int, len: i64) -> c_int;
    fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
    fn close(fd: c_int) -> c_int;
}

/// Argumen keluar.
pub struct Msg { obj: u32, op: u16, body: Vec<u8> }
impl Msg {
    pub fn new(obj: u32, op: u16) -> Msg { Msg { obj, op, body: Vec::new() } }
    pub fn u(mut self, v: u32) -> Msg { self.body.extend_from_slice(&v.to_ne_bytes()); self }
    pub fn i(self, v: i32) -> Msg { self.u(v as u32) }
    pub fn s(mut self, s: &str) -> Msg {
        self = self.u(s.len() as u32 + 1);
        self.body.extend_from_slice(s.as_bytes()); self.body.push(0);
        while self.body.len() % 4 != 0 { self.body.push(0); }
        self
    }
    pub fn bytes(&self) -> Vec<u8> {
        let size = 8 + self.body.len();
        let mut v = Vec::with_capacity(size);
        v.extend_from_slice(&self.obj.to_ne_bytes());
        v.extend_from_slice(&(((size as u32) << 16) | self.op as u32).to_ne_bytes());
        v.extend_from_slice(&self.body);
        v
    }
}

/// Pembaca argumen masuk; data pendek menghasilkan 0 / teks kosong (tidak panik).
pub struct Args<'a> { b: &'a [u8], p: usize }
impl<'a> Args<'a> {
    pub fn new(b: &'a [u8]) -> Self { Args { b, p: 0 } }
    pub fn u(&mut self) -> u32 {
        let v = self.b.get(self.p..self.p + 4).map(|s| u32::from_ne_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0);
        self.p += 4; v
    }
    pub fn i(&mut self) -> i32 { self.u() as i32 }
    /// Bilangan tetap 24.8.
    pub fn fixed(&mut self) -> f32 { self.i() as f32 / 256.0 }
    pub fn s(&mut self) -> String {
        let n = self.u() as usize;
        let s = self.b.get(self.p..self.p.saturating_add(n.saturating_sub(1))).unwrap_or(&[]);
        self.p = self.p.saturating_add((n + 3) & !3);
        String::from_utf8_lossy(s).into_owned()
    }
    pub fn array_u32(&mut self) -> Vec<u32> {
        let n = self.u() as usize;
        let out = self.b.get(self.p..self.p.saturating_add(n)).unwrap_or(&[]).chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
        self.p = self.p.saturating_add((n + 3) & !3);
        out
    }
}

/// Ambil satu pesan utuh dari buffer: (objek, opcode, isi).
pub fn next_message(buf: &mut Vec<u8>) -> Option<(u32, u16, Vec<u8>)> {
    if buf.len() < 8 { return None; }
    let obj = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let w = u32::from_ne_bytes([buf[4], buf[5], buf[6], buf[7]]);
    let size = (w >> 16) as usize;
    if size < 8 || buf.len() < size { return None; }
    let body = buf[8..size].to_vec();
    buf.drain(..size);
    Some((obj, (w & 0xffff) as u16, body))
}

pub struct Conn { sock: UnixStream, inbuf: Vec<u8>, next_id: u32, free: Vec<u32> }
impl Conn {
    pub fn connect() -> io::Result<Conn> {
        let name = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
        let path = if name.starts_with('/') { name } else {
            format!("{}/{name}", std::env::var("XDG_RUNTIME_DIR").map_err(|_| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR kosong"))?)
        };
        Ok(Conn { sock: UnixStream::connect(path)?, inbuf: Vec::new(), next_id: 2, free: Vec::new() })
    }
    pub fn id(&mut self) -> u32 { self.free.pop().unwrap_or_else(|| { self.next_id += 1; self.next_id - 1 }) }
    /// Dipanggil saat server mengirim wl_display.delete_id.
    pub fn recycle(&mut self, id: u32) { self.free.push(id); }
    pub fn send(&mut self, m: Msg) -> io::Result<()> { self.sock.write_all(&m.bytes()) }
    pub fn send_fd(&mut self, m: Msg, fd: RawFd) -> io::Result<()> {
        let data = m.bytes();
        let iov = IoVec { base: data.as_ptr().cast(), len: data.len() };
        // SOL_SOCKET = 1, SCM_RIGHTS = 1; CMSG_LEN(4) = 20, CMSG_SPACE(4) = 24 (Linux 64-bit).
        let cm = CmsgFd { len: 20, level: 1, kind: 1, fd, _pad: 0 };
        let hdr = MsgHdr { name: std::ptr::null(), namelen: 0, iov: &iov, iovlen: 1, control: (&cm as *const CmsgFd).cast(), controllen: 24, flags: 0 };
        // SAFETY: semua penunjuk hidup sepanjang panggilan.
        let n = unsafe { sendmsg(self.sock.as_raw_fd(), &hdr, 0x4000 /* MSG_NOSIGNAL */) };
        if n < 0 { return Err(io::Error::last_os_error()); }
        self.sock.write_all(&data[n as usize..])
    }
    /// Tunggu data paling lama `ms`, lalu kembalikan semua pesan utuh. Err = kompositor pergi.
    pub fn read(&mut self, ms: i32) -> io::Result<Vec<(u32, u16, Vec<u8>)>> {
        let mut p = PollFd { fd: self.sock.as_raw_fd(), events: 1, revents: 0 };
        // SAFETY: satu pollfd valid.
        if unsafe { poll(&mut p, 1, ms) } > 0 {
            let mut tmp = [0u8; 8192];
            let n = self.sock.read(&mut tmp)?;
            if n == 0 { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "kompositor menutup koneksi")); }
            self.inbuf.extend_from_slice(&tmp[..n]);
        }
        Ok(std::iter::from_fn(|| next_message(&mut self.inbuf)).collect())
    }
}

/// Memori bersama anonim (memfd) yang dipetakan.
pub struct Shm { pub fd: c_int, ptr: *mut u8, pub len: usize }
impl Shm {
    pub fn new(len: usize) -> io::Result<Shm> {
        // SAFETY: nama ber-nul; hasil setiap panggilan diperiksa.
        unsafe {
            let fd = memfd_create(b"dsde-panel\0".as_ptr().cast(), 1 /* CLOEXEC */);
            if fd < 0 { return Err(io::Error::last_os_error()); }
            if ftruncate(fd, len as i64) != 0 { let e = io::Error::last_os_error(); close(fd); return Err(e); }
            let ptr = mmap(std::ptr::null_mut(), len, 3, 1 /* SHARED */, fd, 0);
            if ptr as isize == -1 { let e = io::Error::last_os_error(); close(fd); return Err(e); }
            Ok(Shm { fd, ptr: ptr.cast(), len })
        }
    }
    pub fn slice(&mut self) -> &mut [u8] {
        // SAFETY: pemetaan sepanjang `len` milik struct ini.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}
impl Drop for Shm {
    // SAFETY: dipetakan dan dibuka oleh `new`.
    fn drop(&mut self) { unsafe { munmap(self.ptr.cast(), self.len); close(self.fd); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn roundtrip_and_partial() {
        let m = Msg::new(7, 3).u(42).s("wl_shm").i(-1).bytes();
        let mut buf = m[..10].to_vec();
        assert!(next_message(&mut buf).is_none());
        buf.extend_from_slice(&m[10..]);
        let (o, op, body) = next_message(&mut buf).unwrap();
        assert_eq!((o, op), (7, 3));
        let mut a = Args::new(&body);
        assert_eq!((a.u(), a.s(), a.i()), (42, "wl_shm".to_string(), -1));
        assert!(buf.is_empty());
    }
    #[test] fn short_data_does_not_panic() {
        let mut a = Args::new(&[1, 0]);
        assert_eq!(a.u(), 0); assert_eq!(a.s(), ""); assert!(a.array_u32().is_empty());
    }
}
