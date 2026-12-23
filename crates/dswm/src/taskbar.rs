//! Daftar jendela untuk panel: hitung perubahan sejak kiriman terakhir. Murni (tanpa smithay), diuji unit.
use crate::wm::WindowId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info { pub id: WindowId, pub title: String, pub app_id: String, pub maximized: bool, pub minimized: bool, pub activated: bool }

impl Info {
    /// Isi array `state` wlr-foreign-toplevel: maximized=0, minimized=1, activated=2 (u32 native).
    pub fn state_bytes(&self) -> Vec<u8> {
        [(self.maximized, 0u32), (self.minimized, 1), (self.activated, 2)].iter()
            .filter(|(on, _)| *on).flat_map(|(_, v)| v.to_ne_bytes()).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    New(Info),
    /// Hanya bidang yang berubah yang perlu dikirim (ditandai true).
    Update { info: Info, title: bool, app_id: bool, state: bool },
    Closed(WindowId),
}

pub fn diff(old: &[Info], new: &[Info]) -> Vec<Change> {
    let mut out: Vec<Change> = old.iter().filter(|o| !new.iter().any(|n| n.id == o.id)).map(|o| Change::Closed(o.id)).collect();
    for n in new {
        match old.iter().find(|o| o.id == n.id) {
            None => out.push(Change::New(n.clone())),
            Some(o) if o != n => out.push(Change::Update {
                info: n.clone(), title: o.title != n.title, app_id: o.app_id != n.app_id,
                state: o.state_bytes() != n.state_bytes(),
            }),
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn i(n: u64, title: &str) -> Info { Info { id: WindowId(n), title: title.into(), app_id: "foot".into(), maximized: false, minimized: false, activated: false } }
    #[test] fn new_update_close() {
        assert_eq!(diff(&[], &[i(1, "a")]), vec![Change::New(i(1, "a"))]);
        assert!(diff(&[i(1, "a")], &[i(1, "a")]).is_empty());
        let mut b = i(1, "b"); b.activated = true;
        assert_eq!(diff(&[i(1, "a")], &[b.clone()]), vec![Change::Update { info: b, title: true, app_id: false, state: true }]);
        assert_eq!(diff(&[i(1, "a")], &[]), vec![Change::Closed(WindowId(1))]);
    }
    #[test] fn state_array() {
        let mut a = i(1, "a");
        assert!(a.state_bytes().is_empty());
        a.minimized = true; a.activated = true;
        assert_eq!(a.state_bytes(), [1u32.to_ne_bytes(), 2u32.to_ne_bytes()].concat());
    }
}
