//! Entri /etc/passwd untuk satu user.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PwEntry { pub name: String, pub uid: u32, pub gid: u32, pub home: String, pub shell: String }

pub fn lookup(passwd: &str, name: &str) -> Option<PwEntry> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 7 || f[0] != name { return None; }
        Some(PwEntry { name: f[0].into(), uid: f[2].parse().ok()?, gid: f[3].parse().ok()?, home: f[5].into(), shell: f[6].into() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn finds_user() {
        let t = "root:x:0:0:r:/root:/bin/bash\nani:x:1000:1001:Ani:/home/ani:/bin/zsh\n";
        let e = lookup(t, "ani").unwrap();
        assert_eq!((e.uid, e.gid, e.home.as_str(), e.shell.as_str()), (1000, 1001, "/home/ani", "/bin/zsh"));
        assert!(lookup(t, "budi").is_none() && lookup("rusak", "ani").is_none());
    }
}
