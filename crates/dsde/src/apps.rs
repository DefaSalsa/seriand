//! Daftar aplikasi dari file .desktop untuk menu mulai / launcher.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App { pub id: String, pub name: String, pub exec: String, pub icon: String, pub categories: Vec<String> }

/// Buang kode field (%u %F dst) dari Exec.
pub fn strip_field_codes(exec: &str) -> String {
    exec.split_whitespace().filter(|t| !(t.len() == 2 && t.starts_with('%'))).collect::<Vec<_>>().join(" ")
}

pub fn parse_app(id: &str, text: &str) -> Option<App> {
    let (mut in_entry, mut name, mut exec, mut icon, mut cats, mut is_app) = (false, None, None, String::new(), Vec::new(), false);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') { in_entry = line == "[Desktop Entry]"; continue; }
        if !in_entry { continue; }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            match k.trim() {
                "Type" => is_app = v == "Application",
                "Name" => if name.is_none() { name = Some(v.to_string()) },
                "Exec" => exec = Some(strip_field_codes(v)),
                "Icon" => icon = v.to_string(),
                "Categories" => cats = v.split(';').filter(|s| !s.is_empty()).map(String::from).collect(),
                "NoDisplay" | "Hidden" if v == "true" => return None,
                _ => {}
            }
        }
    }
    if !is_app { return None; }
    Some(App { id: id.to_string(), name: name?, exec: exec?, icon, categories: cats })
}

pub fn discover(dir: &str) -> Vec<App> {
    let mut apps = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "desktop").unwrap_or(false) {
                let id = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                if let Ok(t) = std::fs::read_to_string(&p) { if let Some(a) = parse_app(&id, &t) { apps.push(a); } }
            }
        }
    }
    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

/// Awalan nama dulu, lalu yang mengandung di nama/perintah.
pub fn search<'a>(apps: &'a [App], q: &str) -> Vec<&'a App> {
    let q = q.trim().to_lowercase();
    if q.is_empty() { return apps.iter().collect(); }
    let (mut pre, mut sub) = (Vec::new(), Vec::new());
    for a in apps {
        let n = a.name.to_lowercase();
        if n.starts_with(&q) { pre.push(a) } else if n.contains(&q) || a.exec.to_lowercase().contains(&q) { sub.push(a) }
    }
    pre.extend(sub);
    pre
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(n: &str, e: &str) -> App { App { id: n.into(), name: n.into(), exec: e.into(), icon: String::new(), categories: vec![] } }
    #[test] fn codes() { assert_eq!(strip_field_codes("firefox %u --new-window"), "firefox --new-window"); }
    #[test] fn parse() {
        let a = parse_app("ff", "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\nIcon=firefox\nCategories=Network;WebBrowser;\n").unwrap();
        assert_eq!((a.exec.as_str(), a.categories.len()), ("firefox", 2));
        assert!(parse_app("x", "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n").is_none());
        assert!(parse_app("x", "[Desktop Entry]\nType=Link\nName=X\nExec=x\n").is_none());
    }
    #[test] fn search_order() {
        let apps = vec![app("Foto Viewer", "viewer"), app("Fox", "fox"), app("Browser", "foxy")];
        let r: Vec<&str> = search(&apps, "fo").iter().map(|a| a.name.as_str()).collect();
        assert_eq!(r, vec!["Foto Viewer", "Fox", "Browser"]);
        assert_eq!(search(&apps, "").len(), 3);
    }
}
