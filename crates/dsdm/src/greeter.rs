//! Mesin status layar login: pilih user/sesi, autentikasi, penguncian setelah gagal berulang.
use crate::session::Session;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum AuthError { BadCredentials }

/// Implementasi nyata (PAM) menyusul; tes memakai tiruan.
pub trait Authenticator { fn authenticate(&mut self, user: &str, password: &str) -> Result<(), AuthError>; }

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum State { Idle, Failed { attempts: u32 }, LockedFor { secs: u32 }, Success }

pub struct Greeter { pub users: Vec<String>, pub sessions: Vec<Session>, pub user: usize, pub session: usize, state: State, failures: u32 }

/// 5 gagal pertama tanpa kunci, lalu 5, 10, 20, 40, 80 detik (maks).
pub fn lockout_secs(failures: u32) -> u32 { if failures < 5 { 0 } else { 5 * 2u32.pow((failures - 5).min(4)) } }

/// User biasa (uid 1000..65533) dengan shell login yang valid.
pub fn parse_passwd(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 7 { return None; }
        let uid: u32 = f[2].parse().ok()?;
        if !(1000..65534).contains(&uid) { return None; }
        if f[6].ends_with("nologin") || f[6].ends_with("/false") { return None; }
        Some(f[0].to_string())
    }).collect()
}

pub fn encode_last(user: &str, session_id: &str) -> String { format!("user={user}\nsession={session_id}\n") }

impl Greeter {
    pub fn new(users: Vec<String>, sessions: Vec<Session>) -> Self { Greeter { users, sessions, user: 0, session: 0, state: State::Idle, failures: 0 } }
    pub fn state(&self) -> State { self.state }
    pub fn selected_user(&self) -> Option<&str> { self.users.get(self.user).map(|s| s.as_str()) }
    pub fn selected_session(&self) -> Option<&Session> { self.sessions.get(self.session) }
    pub fn select_user(&mut self, i: usize) { if i < self.users.len() { self.user = i; self.failures = 0; self.state = State::Idle; } }
    pub fn select_session(&mut self, i: usize) { if i < self.sessions.len() { self.session = i; } }

    /// Pulihkan pilihan terakhir (isi file dari encode_last).
    pub fn restore(&mut self, text: &str) {
        let (mut u, mut s) = (None, None);
        for l in text.lines() { if let Some((k, v)) = l.split_once('=') { match k { "user" => u = Some(v), "session" => s = Some(v), _ => {} } } }
        if let Some(u) = u { if let Some(i) = self.users.iter().position(|x| x == u) { self.user = i; } }
        if let Some(s) = s { if let Some(i) = self.sessions.iter().position(|x| x.id == s) { self.session = i; } }
    }

    pub fn attempt(&mut self, auth: &mut dyn Authenticator, password: &str) -> State {
        if let State::LockedFor { .. } = self.state { return self.state; }
        let Some(user) = self.users.get(self.user).cloned() else { return self.state };
        match auth.authenticate(&user, password) {
            Ok(()) => { self.failures = 0; self.state = State::Success; }
            Err(_) => {
                self.failures += 1;
                let secs = lockout_secs(self.failures);
                self.state = if secs > 0 { State::LockedFor { secs } } else { State::Failed { attempts: self.failures } };
            }
        }
        self.state
    }

    /// Panggil tiap detik saat terkunci.
    pub fn tick(&mut self, secs: u32) {
        if let State::LockedFor { secs: left } = self.state {
            let left = left.saturating_sub(secs);
            self.state = if left == 0 { State::Idle } else { State::LockedFor { secs: left } };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SessionKind;
    struct Fake(&'static str);
    impl Authenticator for Fake { fn authenticate(&mut self, _u: &str, p: &str) -> Result<(), AuthError> { if p == self.0 { Ok(()) } else { Err(AuthError::BadCredentials) } } }
    fn g() -> Greeter {
        let s = |id: &str| Session { id: id.into(), name: id.into(), exec: id.into(), kind: SessionKind::Wayland };
        Greeter::new(vec!["ani".into(), "budi".into()], vec![s("dswm"), s("dswm-x11")])
    }
    #[test] fn success() { let mut g = g(); assert_eq!(g.attempt(&mut Fake("ok"), "ok"), State::Success); }
    #[test] fn lockout_and_unlock() {
        let mut g = g(); let mut a = Fake("ok");
        for i in 1..5 { assert_eq!(g.attempt(&mut a, "x"), State::Failed { attempts: i }); }
        assert_eq!(g.attempt(&mut a, "x"), State::LockedFor { secs: 5 });
        assert_eq!(g.attempt(&mut a, "ok"), State::LockedFor { secs: 5 }); // saat terkunci, sandi benar pun ditolak
        g.tick(5); assert_eq!(g.state(), State::Idle);
        assert_eq!(g.attempt(&mut a, "x"), State::LockedFor { secs: 10 });
    }
    #[test] fn passwd() {
        let t = "root:x:0:0::/root:/bin/bash\nani:x:1000:1000::/home/ani:/bin/bash\nsvc:x:1001:1001::/:/usr/sbin/nologin\nnobody:x:65534:65534::/:/bin/false\n";
        assert_eq!(parse_passwd(t), vec!["ani".to_string()]);
    }
    #[test] fn restore_last() { let mut g = g(); g.restore(&encode_last("budi", "dswm-x11")); assert_eq!((g.user, g.session), (1, 1)); }
}
