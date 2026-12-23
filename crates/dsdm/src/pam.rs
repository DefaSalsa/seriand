//! PAM lewat FFI langsung ke libpam (tanpa crate tambahan): autentikasi + sesi logind (pam_systemd).
//! DSDM harus berjalan sebagai root. Build: cargo build -p dsdm --features pam  (butuh libpam0g-dev)
use crate::greeter::{AuthError, Authenticator};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::mem::size_of;
use std::ptr;

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_TTY: c_int = 3;
const PAM_ESTABLISH_CRED: c_int = 0x0002;
const PAM_DELETE_CRED: c_int = 0x0004;

#[repr(C)] struct PamMessage { msg_style: c_int, msg: *const c_char }
#[repr(C)] struct PamResponse { resp: *mut c_char, resp_retcode: c_int }
type ConvFn = extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int;
#[repr(C)] struct PamConv { conv: ConvFn, appdata_ptr: *mut c_void }

#[link(name = "pam")]
extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, handle: *mut *mut c_void) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_open_session(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_close_session(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_set_item(handle: *mut c_void, item_type: c_int, item: *const c_void) -> c_int;
    fn pam_putenv(handle: *mut c_void, name_value: *const c_char) -> c_int;
    fn pam_getenvlist(handle: *mut c_void) -> *mut *mut c_char;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}
extern "C" {
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn strdup(s: *const c_char) -> *mut c_char;
    fn free(p: *mut c_void);
}

/// Callback percakapan: jawab setiap prompt sandi dengan sandi yang diberikan (kosong untuk autologin).
extern "C" fn conversation(n: c_int, msg: *mut *const PamMessage, resp: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    if n <= 0 || n > 32 || data.is_null() { return PAM_CONV_ERR; }
    unsafe {
        let r = calloc(n as usize, size_of::<PamResponse>()) as *mut PamResponse; // dibebaskan oleh PAM (free)
        if r.is_null() { return PAM_BUF_ERR; }
        let pw = &*(data as *const CString);
        for i in 0..n as isize {
            let m = *msg.offset(i);
            if !m.is_null() && ((*m).msg_style == PAM_PROMPT_ECHO_OFF || (*m).msg_style == PAM_PROMPT_ECHO_ON) {
                (*r.offset(i)).resp = strdup(pw.as_ptr());
            }
        }
        *resp = r;
    }
    PAM_SUCCESS
}

/// Satu percakapan PAM: authenticate -> open_session -> (sesi berjalan) -> Drop menutup sesi.
pub struct PamSession { h: *mut c_void, _pw: Box<CString>, cred: bool, opened: bool, last: c_int }

impl PamSession {
    /// `tty` mis. "tty1"; `env` mis. ["XDG_SEAT=seat0", "XDG_VTNR=1"] dibaca pam_systemd.
    pub fn start(service: &str, user: &str, tty: &str, password: &str, env: &[String]) -> Result<PamSession, String> {
        let (Ok(svc), Ok(u), Ok(pw), Ok(tt)) = (CString::new(service), CString::new(user), CString::new(password), CString::new(tty)) else {
            return Err("input mengandung NUL".into());
        };
        let pw = Box::new(pw); // alamat tetap selama PamSession hidup
        unsafe {
            let conv = PamConv { conv: conversation, appdata_ptr: &*pw as *const CString as *mut c_void };
            let mut h: *mut c_void = ptr::null_mut();
            let rc = pam_start(svc.as_ptr(), u.as_ptr(), &conv, &mut h);
            if rc != PAM_SUCCESS { return Err(format!("pam_start gagal ({rc})")); }
            let mut s = PamSession { h, _pw: pw, cred: false, opened: false, last: PAM_SUCCESS };
            pam_set_item(h, PAM_TTY, tt.as_ptr() as *const c_void); // PAM menyalin string
            for e in env { if let Ok(c) = CString::new(e.as_str()) { pam_putenv(h, c.as_ptr()); } }
            s.last = PAM_SUCCESS;
            Ok(s)
        }
    }

    /// Periksa sandi + status akun (kedaluwarsa/terkunci ditolak).
    pub fn authenticate(&mut self) -> Result<(), AuthError> {
        unsafe {
            let mut rc = pam_authenticate(self.h, 0);
            if rc == PAM_SUCCESS { rc = pam_acct_mgmt(self.h, 0); }
            self.last = rc;
            if rc == PAM_SUCCESS { Ok(()) } else { Err(AuthError::BadCredentials) }
        }
    }

    /// Untuk autologin: hanya cek status akun, tanpa sandi.
    pub fn account_ok(&mut self) -> Result<(), AuthError> {
        let rc = unsafe { pam_acct_mgmt(self.h, 0) };
        self.last = rc;
        if rc == PAM_SUCCESS { Ok(()) } else { Err(AuthError::BadCredentials) }
    }

    /// Buat kredensial + sesi (pam_systemd mendaftarkan sesi di logind dan membuat XDG_RUNTIME_DIR).
    pub fn open(&mut self) -> Result<(), String> {
        unsafe {
            let rc = pam_setcred(self.h, PAM_ESTABLISH_CRED);
            if rc != PAM_SUCCESS { self.last = rc; return Err(format!("pam_setcred gagal ({rc})")); }
            self.cred = true;
            let rc = pam_open_session(self.h, 0);
            if rc != PAM_SUCCESS { self.last = rc; return Err(format!("pam_open_session gagal ({rc})")); }
            self.opened = true;
        }
        Ok(())
    }

    /// Variabel lingkungan dari PAM (XDG_RUNTIME_DIR, XDG_SESSION_ID, ...). Hanya bermakna setelah open().
    pub fn env(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        unsafe {
            let list = pam_getenvlist(self.h);
            if list.is_null() { return out; }
            let mut i = 0;
            loop {
                let p = *list.offset(i);
                if p.is_null() { break; }
                if let Some((k, v)) = CStr::from_ptr(p).to_string_lossy().split_once('=') { out.push((k.to_string(), v.to_string())); }
                free(p as *mut c_void);
                i += 1;
            }
            free(list as *mut c_void);
        }
        out
    }
}

impl Drop for PamSession {
    fn drop(&mut self) {
        unsafe {
            if self.opened { pam_close_session(self.h, 0); }
            if self.cred { pam_setcred(self.h, PAM_DELETE_CRED); }
            pam_end(self.h, self.last);
        }
    }
}

/// Penghubung ke mesin layar login. Setelah sandi benar, sesi PAM tersimpan di `active` untuk dibuka.
pub struct PamAuth { pub service: String, pub tty: String, pub vt: u32, pub session_type: String, pub active: Option<PamSession> }

impl PamAuth {
    pub fn new(vt: u32) -> Self { PamAuth { service: "dsdm".into(), tty: format!("tty{vt}"), vt, session_type: "wayland".into(), active: None } }
    pub fn env(&self) -> Vec<String> {
        vec!["XDG_SEAT=seat0".into(), format!("XDG_VTNR={}", self.vt), "XDG_SESSION_CLASS=user".into(),
             format!("XDG_SESSION_TYPE={}", self.session_type), "XDG_SESSION_DESKTOP=seriand".into()]
    }
    /// Autologin: sesi tanpa sandi (akun tetap diperiksa).
    pub fn autologin(&mut self, user: &str) -> Result<(), AuthError> {
        let mut s = PamSession::start(&self.service, user, &self.tty, "", &self.env()).map_err(|_| AuthError::BadCredentials)?;
        s.account_ok()?;
        self.active = Some(s);
        Ok(())
    }
}

impl Authenticator for PamAuth {
    fn authenticate(&mut self, user: &str, password: &str) -> Result<(), AuthError> {
        self.active = None;
        let mut s = PamSession::start(&self.service, user, &self.tty, password, &self.env()).map_err(|_| AuthError::BadCredentials)?;
        s.authenticate()?;
        self.active = Some(s);
        Ok(())
    }
}
