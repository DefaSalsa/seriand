//! /etc/seriand/dsdm.conf (key=value): autologin=<user>, vt=<n>, session=<id>.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DmConf { pub autologin: Option<String>, pub vt: u32, pub session: Option<String> }

impl Default for DmConf { fn default() -> Self { DmConf { autologin: None, vt: 1, session: None } } }

impl DmConf {
    pub fn parse(text: &str) -> DmConf {
        let mut c = DmConf::default();
        for l in text.lines() {
            let l = l.trim();
            if l.starts_with('#') { continue; }
            let Some((k, v)) = l.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "autologin" if !v.is_empty() => c.autologin = Some(v.to_string()),
                "vt" => if let Ok(n) = v.parse::<u32>() { if (1..=63).contains(&n) { c.vt = n } },
                "session" if !v.is_empty() => c.session = Some(v.to_string()),
                _ => {}
            }
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn parse() {
        let c = DmConf::parse("# x\nautologin = user\nvt=2\nsession=dswm-x11\nvt=999\n");
        assert_eq!(c, DmConf { autologin: Some("user".into()), vt: 2, session: Some("dswm-x11".into()) });
        assert_eq!(DmConf::parse(""), DmConf::default());
    }
}
