//! Penemuan sesi (file .desktop di wayland-sessions / xsessions).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionKind { Wayland, X11 }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session { pub id: String, pub name: String, pub exec: String, pub kind: SessionKind }

pub const DEFAULT_DIRS: [(&str, SessionKind); 2] = [
    ("/usr/share/wayland-sessions", SessionKind::Wayland),
    ("/usr/share/xsessions", SessionKind::X11),
];

pub fn parse_desktop(id: &str, text: &str, kind: SessionKind) -> Option<Session> {
    let (mut in_entry, mut name, mut exec) = (false, None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { in_entry = line == "[Desktop Entry]"; continue; }
        if !in_entry { continue; }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            match k.trim() {
                "Name" => if name.is_none() { name = Some(v.to_string()) },
                "Exec" => exec = Some(v.to_string()),
                "Hidden" | "NoDisplay" if v == "true" => return None,
                _ => {}
            }
        }
    }
    Some(Session { id: id.to_string(), name: name?, exec: exec?, kind })
}

/// Sesi DSWM selalu di urutan pertama (default).
pub fn discover(dirs: &[(&str, SessionKind)]) -> Vec<Session> {
    let mut out = Vec::new();
    for (dir, kind) in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path())
            .filter(|p| p.extension().map(|e| e == "desktop").unwrap_or(false)).collect();
        files.sort();
        for p in files {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
            if let Ok(t) = std::fs::read_to_string(&p) {
                if let Some(s) = parse_desktop(&stem, &t, *kind) { out.push(s); }
            }
        }
    }
    out.sort_by_key(|s| !s.id.starts_with("dswm"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn parse_ok() {
        let t = "[Desktop Entry]\nName=Seriand\nExec=/usr/bin/dswm\nType=Application\n[Desktop Action x]\nName=Lain\n";
        let s = parse_desktop("dswm", t, SessionKind::Wayland).unwrap();
        assert_eq!((s.name.as_str(), s.exec.as_str()), ("Seriand", "/usr/bin/dswm"));
    }
    #[test] fn parse_hidden_and_incomplete() {
        assert!(parse_desktop("a", "[Desktop Entry]\nName=A\nExec=a\nNoDisplay=true\n", SessionKind::X11).is_none());
        assert!(parse_desktop("a", "[Desktop Entry]\nName=A\n", SessionKind::X11).is_none());
    }
}
