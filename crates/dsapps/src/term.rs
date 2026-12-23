//! Bagian murni DS Termul: penerjemah tombol -> byte terminal (xterm) dan palet warna.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TermKey { Char(char), Enter, Backspace, Tab, ShiftTab, Escape, Up, Down, Left, Right, Home, End, PageUp, PageDown, Insert, Delete, F(u8) }

pub fn encode_key(key: TermKey, ctrl: bool, alt: bool, app_cursor: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let arrow = |c: char| -> Vec<u8> {
        if ctrl { format!("\x1b[1;5{c}").into_bytes() }
        else if app_cursor { format!("\x1bO{c}").into_bytes() }
        else { format!("\x1b[{c}").into_bytes() }
    };
    match key {
        TermKey::Char(c) => {
            if alt { out.push(0x1b); }
            if ctrl && c == ' ' { out.push(0); }
            else if ctrl && (c.is_ascii_alphabetic() || ('['..='_').contains(&c)) { out.push((c.to_ascii_uppercase() as u8) & 0x1f); }
            else { let mut b = [0u8; 4]; out.extend_from_slice(c.encode_utf8(&mut b).as_bytes()); }
        }
        TermKey::Enter => { if alt { out.push(0x1b); } out.push(b'\r'); }
        TermKey::Backspace => { if alt { out.push(0x1b); } out.push(0x7f); }
        TermKey::Tab => out.push(b'\t'),
        TermKey::ShiftTab => out.extend_from_slice(b"\x1b[Z"),
        TermKey::Escape => out.push(0x1b),
        TermKey::Up => out = arrow('A'),
        TermKey::Down => out = arrow('B'),
        TermKey::Right => out = arrow('C'),
        TermKey::Left => out = arrow('D'),
        TermKey::Home => out = if app_cursor { b"\x1bOH".to_vec() } else { b"\x1b[H".to_vec() },
        TermKey::End => out = if app_cursor { b"\x1bOF".to_vec() } else { b"\x1b[F".to_vec() },
        TermKey::PageUp => out.extend_from_slice(b"\x1b[5~"),
        TermKey::PageDown => out.extend_from_slice(b"\x1b[6~"),
        TermKey::Insert => out.extend_from_slice(b"\x1b[2~"),
        TermKey::Delete => out.extend_from_slice(b"\x1b[3~"),
        TermKey::F(n) => {
            let s: &[u8] = match n {
                1 => b"\x1bOP", 2 => b"\x1bOQ", 3 => b"\x1bOR", 4 => b"\x1bOS",
                5 => b"\x1b[15~", 6 => b"\x1b[17~", 7 => b"\x1b[18~", 8 => b"\x1b[19~",
                9 => b"\x1b[20~", 10 => b"\x1b[21~", 11 => b"\x1b[23~", 12 => b"\x1b[24~",
                _ => b"",
            };
            out.extend_from_slice(s);
        }
    }
    out
}

/// Warna indeks xterm 0..=255 -> RGB.
pub fn xterm_color(i: u8) -> (u8, u8, u8) {
    const BASE: [(u8, u8, u8); 16] = [
        (0x1c, 0x1c, 0x24), (0xcc, 0x42, 0x42), (0x4e, 0xb8, 0x5a), (0xd1, 0xa6, 0x32),
        (0x4a, 0x7f, 0xd6), (0xa8, 0x5f, 0xc4), (0x3f, 0xb3, 0xb3), (0xd0, 0xd0, 0xd0),
        (0x5a, 0x5a, 0x6a), (0xf0, 0x5e, 0x5e), (0x6b, 0xdc, 0x78), (0xf0, 0xca, 0x55),
        (0x6e, 0x9f, 0xf2), (0xc7, 0x84, 0xe0), (0x5f, 0xd6, 0xd6), (0xff, 0xff, 0xff),
    ];
    match i {
        0..=15 => BASE[i as usize],
        16..=231 => {
            const L: [u8; 6] = [0, 95, 135, 175, 215, 255];
            let n = (i - 16) as usize;
            (L[n / 36], L[(n / 6) % 6], L[n % 6])
        }
        _ => { let g = 8 + 10 * (i - 232); (g, g, g) }
    }
}

// ---------------------------------------------------------------------------
// Balasan query terminal (DA, DSR, CPR, ukuran jendela)
// ---------------------------------------------------------------------------

/// Query yang menunggu balasan dari terminal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Query { Da1, Da2, Status, Cpr, DecCpr, TextAreaChars }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ScanState { Ground, Esc, Csi }

/// Pemindai aliran keluaran shell yang mencari query CSI. Tahan terhadap sekuens yang terpotong antar-pembacaan.
#[derive(Debug)]
pub struct QueryScanner { state: ScanState, params: Vec<u8> }

impl Default for QueryScanner {
    fn default() -> Self { Self { state: ScanState::Ground, params: Vec::new() } }
}

impl QueryScanner {
    /// Mengembalikan daftar (posisi_setelah_query, query) relatif terhadap `data`.
    /// Pemanggil memproses `data` sampai posisi itu ke parser lebih dulu, baru membalas (supaya posisi kursor akurat).
    pub fn scan(&mut self, data: &[u8]) -> Vec<(usize, Query)> {
        let mut out = Vec::new();
        for (i, &b) in data.iter().enumerate() {
            match self.state {
                ScanState::Ground => { if b == 0x1b { self.state = ScanState::Esc; } }
                ScanState::Esc => {
                    if b == b'[' { self.state = ScanState::Csi; self.params.clear(); }
                    else if b == 0x1b { /* tetap Esc */ }
                    else { self.state = ScanState::Ground; }
                }
                ScanState::Csi => match b {
                    0x1b => self.state = ScanState::Esc,
                    0x18 | 0x1a => self.state = ScanState::Ground,
                    0x20..=0x3f => { if self.params.len() < 32 { self.params.push(b); } }
                    0x40..=0x7e => {
                        self.state = ScanState::Ground;
                        if let Some(q) = Self::classify(&self.params, b) { out.push((i + 1, q)); }
                    }
                    _ => {}
                },
            }
        }
        out
    }

    fn classify(params: &[u8], fin: u8) -> Option<Query> {
        match (fin, params) {
            (b'c', b"") | (b'c', b"0") => Some(Query::Da1),
            (b'c', b">") | (b'c', b">0") => Some(Query::Da2),
            (b'n', b"5") => Some(Query::Status),
            (b'n', b"6") => Some(Query::Cpr),
            (b'n', b"?6") => Some(Query::DecCpr),
            (b't', b"18") => Some(Query::TextAreaChars),
            _ => None,
        }
    }
}

/// Byte balasan untuk sebuah query. `row`/`col` = posisi kursor berbasis 0; `rows`/`cols` = ukuran layar.
pub fn query_reply(q: Query, row: u16, col: u16, rows: u16, cols: u16) -> Vec<u8> {
    match q {
        Query::Da1 => b"\x1b[?62;22c".to_vec(),
        Query::Da2 => b"\x1b[>0;10;1c".to_vec(),
        Query::Status => b"\x1b[0n".to_vec(),
        Query::Cpr => format!("\x1b[{};{}R", row + 1, col + 1).into_bytes(),
        Query::DecCpr => format!("\x1b[?{};{}R", row + 1, col + 1).into_bytes(),
        Query::TextAreaChars => format!("\x1b[8;{rows};{cols}t").into_bytes(),
    }
}

// ---------------------------------------------------------------------------
// Pencarian di layar + scrollback
// ---------------------------------------------------------------------------

/// Satu hasil pencarian. `line` = baris absolut (0 = baris tertua di scrollback), `col`/`len` dalam sel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Match { pub line: usize, pub col: usize, pub len: usize }

fn fold(c: char) -> char { c.to_lowercase().next().unwrap_or(c) }

/// Cari `needle` di setiap baris. Satu karakter = satu sel, jadi `col` cocok dengan kolom layar.
pub fn find_matches(lines: &[String], needle: &str, case_sensitive: bool) -> Vec<Match> {
    let n: Vec<char> = needle.chars().map(|c| if case_sensitive { c } else { fold(c) }).collect();
    let mut out = Vec::new();
    if n.is_empty() { return out; }
    for (line, text) in lines.iter().enumerate() {
        let h: Vec<char> = text.chars().map(|c| if case_sensitive { c } else { fold(c) }).collect();
        if h.len() < n.len() { continue; }
        let mut i = 0;
        while i + n.len() <= h.len() {
            if h[i..i + n.len()] == n[..] { out.push(Match { line, col: i, len: n.len() }); i += n.len(); } else { i += 1; }
        }
    }
    out
}

/// Offset scrollback agar baris absolut `line` tampil di tengah layar. `hist` = jumlah baris scrollback.
pub fn scroll_for_line(line: usize, hist: usize, rows: u16) -> usize {
    let mid = (rows / 2) as i64;
    (hist as i64 + mid - line as i64).clamp(0, hist as i64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_ctrl() {
        assert_eq!(encode_key(TermKey::Char('a'), false, false, false), b"a");
        assert_eq!(encode_key(TermKey::Char('c'), true, false, false), vec![3]);
        assert_eq!(encode_key(TermKey::Char('d'), true, false, false), vec![4]);
        assert_eq!(encode_key(TermKey::Char(' '), true, false, false), vec![0]);
        assert_eq!(encode_key(TermKey::Char('x'), false, true, false), b"\x1bx");
        assert_eq!(encode_key(TermKey::Char('é'), false, false, false), "é".as_bytes());
    }

    #[test]
    fn special_keys() {
        assert_eq!(encode_key(TermKey::Enter, false, false, false), b"\r");
        assert_eq!(encode_key(TermKey::Backspace, false, false, false), vec![0x7f]);
        assert_eq!(encode_key(TermKey::Up, false, false, false), b"\x1b[A");
        assert_eq!(encode_key(TermKey::Up, false, false, true), b"\x1bOA");
        assert_eq!(encode_key(TermKey::Left, true, false, false), b"\x1b[1;5D");
        assert_eq!(encode_key(TermKey::Delete, false, false, false), b"\x1b[3~");
        assert_eq!(encode_key(TermKey::F(5), false, false, false), b"\x1b[15~");
        assert_eq!(encode_key(TermKey::F(1), false, false, false), b"\x1bOP");
        assert!(encode_key(TermKey::F(99), false, false, false).is_empty());
    }

    #[test]
    fn palette() {
        assert_eq!(xterm_color(15), (0xff, 0xff, 0xff));
        assert_eq!(xterm_color(16), (0, 0, 0));
        assert_eq!(xterm_color(231), (255, 255, 255));
        assert_eq!(xterm_color(196), (255, 0, 0));
        assert_eq!(xterm_color(232), (8, 8, 8));
        assert_eq!(xterm_color(255), (238, 238, 238));
    }
    #[test]
    fn scanner_finds_queries_and_positions() {
        let mut s = QueryScanner::default();
        let ev = s.scan(b"abc\x1b[6ndef\x1b[c");
        assert_eq!(ev, vec![(7, Query::Cpr), (13, Query::Da1)]);
        assert_eq!(s.scan(b"\x1b[>c\x1b[0c\x1b[5n\x1b[?6n\x1b[18t").iter().map(|e| e.1).collect::<Vec<_>>(),
                   vec![Query::Da2, Query::Da1, Query::Status, Query::DecCpr, Query::TextAreaChars]);
    }

    #[test]
    fn scanner_split_across_reads_and_ignores_others() {
        let mut s = QueryScanner::default();
        assert!(s.scan(b"x\x1b[").is_empty());
        assert!(s.scan(b"6").is_empty());
        assert_eq!(s.scan(b"nZ"), vec![(1, Query::Cpr)]);
        assert!(s.scan(b"\x1b[31m\x1b[2J\x1b[1;1H\x1b[?25l").is_empty());
        assert!(s.scan(b"\x1b[6\x18n").is_empty()); // CAN membatalkan
    }

    #[test]
    fn replies() {
        assert_eq!(query_reply(Query::Cpr, 0, 0, 24, 80), b"\x1b[1;1R");
        assert_eq!(query_reply(Query::Cpr, 9, 19, 24, 80), b"\x1b[10;20R");
        assert_eq!(query_reply(Query::DecCpr, 1, 2, 24, 80), b"\x1b[?2;3R");
        assert_eq!(query_reply(Query::Status, 0, 0, 1, 1), b"\x1b[0n");
        assert_eq!(query_reply(Query::TextAreaChars, 0, 0, 24, 80), b"\x1b[8;24;80t");
        assert!(query_reply(Query::Da1, 0, 0, 1, 1).starts_with(b"\x1b[?"));
    }

    #[test]
    fn search_basic() {
        let lines: Vec<String> = ["Hello world", "no match", "hello HELLO"].iter().map(|s| s.to_string()).collect();
        let m = find_matches(&lines, "hello", false);
        assert_eq!(m, vec![Match { line: 0, col: 0, len: 5 }, Match { line: 2, col: 0, len: 5 }, Match { line: 2, col: 6, len: 5 }]);
        assert_eq!(find_matches(&lines, "hello", true), vec![Match { line: 2, col: 0, len: 5 }]);
        assert!(find_matches(&lines, "", false).is_empty());
        assert!(find_matches(&lines, "zzz", false).is_empty());
        assert_eq!(find_matches(&["aaaa".to_string()], "aa", true).len(), 2);
    }

    #[test]
    fn scroll_target() {
        assert_eq!(scroll_for_line(0, 100, 24), 100);      // baris tertua -> paling atas
        assert_eq!(scroll_for_line(100, 100, 24), 12);     // di tengah saat baris pertama layar
        assert_eq!(scroll_for_line(120, 100, 24), 0);      // sudah di layar bawah
        assert_eq!(scroll_for_line(50, 100, 24), 62);
    }
}

/// Perintah dari `-e` (gaya xterm): semua argumen sesudahnya. Satu argumen berisi spasi dijalankan lewat `sh -c`.
pub fn parse_exec(args: &[String]) -> Option<Vec<String>> {
    let i = args.iter().position(|a| a == "-e")?;
    match &args[i + 1..] {
        [] => None,
        [one] if one.contains(char::is_whitespace) && !std::path::Path::new(one).exists() => {
            Some(vec!["/bin/sh".into(), "-c".into(), one.clone()])
        }
        rest => Some(rest.to_vec()),
    }
}

#[cfg(test)]
mod exec_tests {
    use super::parse_exec;
    fn v(a: &[&str]) -> Vec<String> { a.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn parses_exec_option() {
        assert_eq!(parse_exec(&v(&[])), None);
        assert_eq!(parse_exec(&v(&["-e"])), None);
        assert_eq!(parse_exec(&v(&["-e", "htop", "-d", "5"])), Some(v(&["htop", "-d", "5"])));
        assert_eq!(parse_exec(&v(&["-e", "ls -l"])), Some(v(&["/bin/sh", "-c", "ls -l"])));
    }
}
