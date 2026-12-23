//! Penyorot sintaks ringan untuk DS Text. Murni (tanpa GTK), jadi bisa diuji dengan `cargo test`.
//! Semua offset dalam KARAKTER (bukan byte), sama dengan offset `TextIter` GTK. Hasil selalu terurut dan tidak tumpang tindih.
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Comment, String, Number, Keyword, Type, Function, Meta }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span { pub start: usize, pub end: usize, pub kind: Kind }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang { Rust, C, Python, JavaScript, Java, Go, Json, Shell, Config, Markdown, Html, Css }

impl Lang {
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "Rust", Lang::C => "C/C++", Lang::Python => "Python", Lang::JavaScript => "JavaScript/TypeScript",
            Lang::Java => "Java", Lang::Go => "Go", Lang::Json => "JSON", Lang::Shell => "Shell", Lang::Config => "Konfigurasi",
            Lang::Markdown => "Markdown", Lang::Html => "HTML/XML", Lang::Css => "CSS",
        }
    }
}

/// Tebak bahasa dari nama/ekstensi berkas.
pub fn lang_for(path: &Path) -> Option<Lang> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    match name.as_str() {
        "build.sh" | ".bashrc" | ".profile" | ".zshrc" | ".bash_profile" | ".bash_aliases" => return Some(Lang::Shell),
        "makefile" | "dockerfile" | "cargo.lock" | ".gitignore" | ".env" => return Some(Lang::Config),
        _ => {}
    }
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    Some(match ext.as_str() {
        "rs" => Lang::Rust,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" => Lang::C,
        "py" | "pyw" => Lang::Python,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => Lang::JavaScript,
        "java" => Lang::Java,
        "go" => Lang::Go,
        "json" => Lang::Json,
        "sh" | "bash" | "zsh" => Lang::Shell,
        "toml" | "ini" | "conf" | "cfg" | "desktop" | "service" | "yml" | "yaml" | "list" | "env" | "properties" | "mk" => Lang::Config,
        "md" | "markdown" => Lang::Markdown,
        "html" | "htm" | "xml" | "svg" | "xhtml" => Lang::Html,
        "css" => Lang::Css,
        _ => return None,
    })
}

struct Cfg {
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    triple: bool,
    kw: &'static [&'static str],
    types: &'static [&'static str],
    upper_type: bool,
    dollar: bool,
    preproc: bool,
    rust: bool,
    keys: bool,
    config: bool,
}

const NONE: Cfg = Cfg { line: &[], block: None, quotes: &[], triple: false, kw: &[], types: &[], upper_type: false, dollar: false, preproc: false, rust: false, keys: false, config: false };

fn cfg(l: Lang) -> Cfg {
    match l {
        Lang::Rust => Cfg { line: &["//"], block: Some(("/*", "*/")), quotes: &['"'], upper_type: true, rust: true,
            kw: &["as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let",
                  "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while"],
            types: &["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool", "char", "str"], ..NONE },
        Lang::C => Cfg { line: &["//"], block: Some(("/*", "*/")), quotes: &['"', '\''], preproc: true,
            kw: &["auto", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else", "enum", "extern", "false", "for", "goto", "if", "inline",
                  "namespace", "new", "nullptr", "override", "private", "protected", "public", "register", "return", "sizeof", "static", "struct", "switch", "template",
                  "this", "throw", "true", "try", "typedef", "typename", "union", "using", "virtual", "volatile", "while"],
            types: &["bool", "char", "double", "float", "int", "long", "short", "signed", "unsigned", "void", "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t", "int64_t"], ..NONE },
        Lang::Python => Cfg { line: &["#"], quotes: &['"', '\''], triple: true,
            kw: &["and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for", "from", "global",
                  "if", "import", "in", "is", "lambda", "match", "None", "nonlocal", "not", "or", "pass", "raise", "return", "self", "True", "try", "while", "with", "yield"], ..NONE },
        Lang::JavaScript => Cfg { line: &["//"], block: Some(("/*", "*/")), quotes: &['"', '\'', '`'], upper_type: true,
            kw: &["as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "enum", "export", "extends", "false",
                  "finally", "for", "from", "function", "if", "implements", "import", "in", "instanceof", "interface", "let", "new", "null", "of", "private", "protected", "public",
                  "readonly", "return", "static", "super", "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "var", "void", "while", "with", "yield"], ..NONE },
        Lang::Java => Cfg { line: &["//"], block: Some(("/*", "*/")), quotes: &['"', '\''], upper_type: true,
            kw: &["abstract", "break", "case", "catch", "class", "const", "continue", "default", "do", "else", "enum", "extends", "false", "final", "finally", "for", "if", "implements",
                  "import", "instanceof", "interface", "native", "new", "null", "package", "private", "protected", "public", "return", "static", "super", "switch", "synchronized",
                  "this", "throw", "throws", "true", "try", "var", "volatile", "while"],
            types: &["boolean", "byte", "char", "double", "float", "int", "long", "short", "void"], ..NONE },
        Lang::Go => Cfg { line: &["//"], block: Some(("/*", "*/")), quotes: &['"', '`', '\''],
            kw: &["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "false", "for", "func", "go", "goto", "if", "import", "interface", "map",
                  "nil", "package", "range", "return", "select", "struct", "switch", "true", "type", "var"],
            types: &["bool", "byte", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64"], ..NONE },
        Lang::Json => Cfg { quotes: &['"'], kw: &["true", "false", "null"], keys: true, ..NONE },
        Lang::Shell => Cfg { line: &["#"], quotes: &['"', '\''], dollar: true,
            kw: &["alias", "break", "case", "continue", "do", "done", "elif", "else", "esac", "exit", "export", "fi", "for", "function", "if", "in", "local", "readonly", "return",
                  "select", "set", "shift", "source", "then", "unset", "until", "while"], ..NONE },
        Lang::Config => Cfg { quotes: &['"', '\''], config: true, kw: &["true", "false", "yes", "no", "on", "off", "null"], ..NONE },
        _ => NONE,
    }
}

/// Sorot `text`. Teks sangat besar sebaiknya dilewati pemanggil.
pub fn highlight(lang: Lang, text: &str) -> Vec<Span> {
    let ch: Vec<char> = text.chars().collect();
    match lang {
        Lang::Markdown => markdown(&ch),
        Lang::Html => html(&ch),
        Lang::Css => css(&ch),
        l => generic(&ch, &cfg(l)),
    }
}

fn starts(ch: &[char], i: usize, s: &str) -> bool {
    let mut k = i;
    for c in s.chars() {
        if k >= ch.len() || ch[k] != c { return false; }
        k += 1;
    }
    true
}

fn eol(ch: &[char], i: usize) -> usize { ch[i..].iter().position(|c| *c == '\n').map(|p| i + p).unwrap_or(ch.len()) }
fn is_ident(c: char) -> bool { c.is_alphanumeric() || c == '_' }

fn find_str(ch: &[char], from: usize, s: &str) -> Option<usize> {
    let mut i = from;
    while i < ch.len() {
        if starts(ch, i, s) { return Some(i); }
        i += 1;
    }
    None
}

/// Indeks karakter non-spasi (pada baris yang sama) setelah `i`.
fn next_nonspace(ch: &[char], mut i: usize) -> Option<char> {
    while i < ch.len() && (ch[i] == ' ' || ch[i] == '\t') { i += 1; }
    ch.get(i).copied()
}

/// Akhir string berkutip yang dimulai di `i` (kutip pembuka). Mengembalikan indeks setelah kutip penutup.
fn quoted_end(ch: &[char], i: usize, multiline: bool) -> usize {
    let q = ch[i];
    let mut j = i + 1;
    while j < ch.len() {
        if ch[j] == '\\' { j += 2; continue; }
        if ch[j] == q { return j + 1; }
        if ch[j] == '\n' && !multiline { return j; }
        j += 1;
    }
    ch.len()
}

fn generic(ch: &[char], c: &Cfg) -> Vec<Span> {
    let n = ch.len();
    let mut out: Vec<Span> = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    let push = |out: &mut Vec<Span>, s: usize, e: usize, k: Kind| { if e > s { out.push(Span { start: s, end: e.min(n), kind: k }); } };
    while i < n {
        let x = ch[i];
        if x == '\n' { line_start = true; i += 1; continue; }
        if x.is_whitespace() { i += 1; continue; }
        let ls = line_start;
        line_start = false;

        if c.config && ls {
            if x == '#' || x == ';' { let e = eol(ch, i); push(&mut out, i, e, Kind::Comment); i = e; continue; }
            if x == '[' {
                let e = eol(ch, i);
                let close = ch[i..e].iter().position(|c| *c == ']').map(|p| i + p + 1).unwrap_or(e);
                push(&mut out, i, close, Kind::Meta);
                i = close;
                continue;
            }
            let mut j = i;
            while j < n && !matches!(ch[j], '=' | ':' | '\n' | '"' | '\'') { j += 1; }
            if j < n && matches!(ch[j], '=' | ':') && j > i {
                let mut k = j;
                while k > i && ch[k - 1].is_whitespace() { k -= 1; }
                push(&mut out, i, k, Kind::Type);
                i = j + 1;
                continue;
            }
        }

        // komentar baris
        let mut handled = false;
        for lc in c.line {
            if starts(ch, i, lc) {
                if *lc == "#" && c.dollar && i > 0 && !ch[i - 1].is_whitespace() && ch[i - 1] != ';' { continue; }
                let e = eol(ch, i);
                push(&mut out, i, e, Kind::Comment);
                i = e;
                handled = true;
                break;
            }
        }
        if handled { continue; }
        // komentar blok
        if let Some((o, cl)) = c.block {
            if starts(ch, i, o) {
                let e = find_str(ch, i + o.chars().count(), cl).map(|p| p + cl.chars().count()).unwrap_or(n);
                push(&mut out, i, e, Kind::Comment);
                i = e;
                continue;
            }
        }
        // preprosesor C
        if c.preproc && ls && x == '#' { let e = eol(ch, i); push(&mut out, i, e, Kind::Meta); i = e; continue; }
        // atribut Rust: #[...] / #![...]
        if c.rust && x == '#' && (starts(ch, i, "#[") || starts(ch, i, "#![")) {
            let e = eol(ch, i);
            let close = ch[i..e].iter().position(|c| *c == ']').map(|p| i + p + 1).unwrap_or(e);
            push(&mut out, i, close, Kind::Meta);
            i = close;
            continue;
        }
        // literal karakter Rust ('a', '\n') — selain itu ' adalah lifetime
        if c.rust && x == '\'' {
            if i + 1 < n && ch[i + 1] == '\\' {
                if let Some(p) = ch[i + 2..n.min(i + 10)].iter().position(|c| *c == '\'') { push(&mut out, i, i + 3 + p, Kind::String); i += 3 + p; continue; }
            } else if i + 2 < n && ch[i + 2] == '\'' { push(&mut out, i, i + 3, Kind::String); i += 3; continue; }
            i += 1;
            continue;
        }
        // string tiga kutip (Python)
        if c.triple && (starts(ch, i, "\"\"\"") || starts(ch, i, "'''")) {
            let q: String = ch[i..i + 3].iter().collect();
            let e = find_str(ch, i + 3, &q).map(|p| p + 3).unwrap_or(n);
            push(&mut out, i, e, Kind::String);
            i = e;
            continue;
        }
        // string berkutip
        if c.quotes.contains(&x) {
            let e = quoted_end(ch, i, x == '`');
            let kind = if c.keys && next_nonspace(ch, e) == Some(':') { Kind::Function } else { Kind::String };
            push(&mut out, i, e, kind);
            i = e.max(i + 1);
            continue;
        }
        // angka
        if x.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (is_ident(ch[j]) || (ch[j] == '.' && j + 1 < n && ch[j + 1].is_ascii_digit())) { j += 1; }
            push(&mut out, i, j, Kind::Number);
            i = j;
            continue;
        }
        // variabel shell
        if c.dollar && x == '$' {
            let mut j = i + 1;
            if j < n && ch[j] == '{' { while j < n && ch[j] != '}' && ch[j] != '\n' { j += 1; } if j < n && ch[j] == '}' { j += 1; } }
            else if j < n && is_ident(ch[j]) { while j < n && is_ident(ch[j]) { j += 1; } }
            else if j < n && matches!(ch[j], '?' | '@' | '*' | '#' | '!' | '$') { j += 1; }
            push(&mut out, i, j, Kind::Type);
            i = j;
            continue;
        }
        // pengenal
        if x.is_alphabetic() || x == '_' {
            let mut j = i + 1;
            while j < n && is_ident(ch[j]) { j += 1; }
            let w: String = ch[i..j].iter().collect();
            let kind = if c.kw.contains(&w.as_str()) { Some(Kind::Keyword) }
                else if c.types.contains(&w.as_str()) { Some(Kind::Type) }
                else if c.upper_type && x.is_uppercase() && j - i > 1 { Some(Kind::Type) }
                else if (c.rust && j < n && ch[j] == '!' && !starts(ch, j, "!=")) || (!c.config && next_nonspace(ch, j) == Some('(')) { Some(Kind::Function) }
                else { None };
            if let Some(k) = kind { push(&mut out, i, j, k); }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

fn markdown(ch: &[char]) -> Vec<Span> {
    let n = ch.len();
    let mut out = Vec::new();
    let mut in_code = false;
    let mut s = 0;
    while s <= n {
        let e = eol(ch, s.min(n));
        if s < n || e > s {
            let line = &ch[s..e];
            let first = line.iter().position(|c| !c.is_whitespace());
            let trimmed_starts = |p: &str| first.map(|f| starts(ch, s + f, p)).unwrap_or(false);
            if trimmed_starts("```") || trimmed_starts("~~~") {
                in_code = !in_code;
                out.push(Span { start: s, end: e, kind: Kind::String });
            } else if in_code {
                if e > s { out.push(Span { start: s, end: e, kind: Kind::String }); }
            } else if line.first() == Some(&'#') && line.iter().take_while(|c| **c == '#').count() <= 6 && line.iter().find(|c| **c != '#').map(|c| *c == ' ').unwrap_or(true) {
                out.push(Span { start: s, end: e, kind: Kind::Keyword });
            } else if trimmed_starts(">") {
                out.push(Span { start: s, end: e, kind: Kind::Comment });
            } else {
                let mut j = 0;
                if let Some(f) = first {
                    // penanda daftar: - * + atau "1."
                    if matches!(line[f], '-' | '*' | '+') && line.get(f + 1) == Some(&' ') { out.push(Span { start: s + f, end: s + f + 1, kind: Kind::Meta }); j = f + 1; }
                    else {
                        let d = line[f..].iter().take_while(|c| c.is_ascii_digit()).count();
                        if d > 0 && line.get(f + d) == Some(&'.') && line.get(f + d + 1) == Some(&' ') { out.push(Span { start: s + f, end: s + f + d + 1, kind: Kind::Meta }); j = f + d + 1; }
                    }
                }
                while j < line.len() {
                    if line[j] == '`' {
                        if let Some(p) = line[j + 1..].iter().position(|c| *c == '`') {
                            out.push(Span { start: s + j, end: s + j + p + 2, kind: Kind::String });
                            j += p + 2;
                            continue;
                        }
                    }
                    j += 1;
                }
            }
        }
        if e >= n { break; }
        s = e + 1;
    }
    out
}

fn html(ch: &[char]) -> Vec<Span> {
    let n = ch.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if starts(ch, i, "<!--") {
            let e = find_str(ch, i + 4, "-->").map(|p| p + 3).unwrap_or(n);
            out.push(Span { start: i, end: e, kind: Kind::Comment });
            i = e;
        } else if ch[i] == '<' && i + 1 < n && (ch[i + 1].is_alphabetic() || matches!(ch[i + 1], '/' | '!' | '?')) {
            let mut j = i + 1;
            if matches!(ch[j], '/' | '!' | '?') { j += 1; }
            while j < n && (is_ident(ch[j]) || ch[j] == '-' || ch[j] == ':') { j += 1; }
            out.push(Span { start: i, end: j, kind: Kind::Meta });
            while j < n && ch[j] != '>' {
                if ch[j] == '"' || ch[j] == '\'' {
                    let e = quoted_end(ch, j, true);
                    out.push(Span { start: j, end: e, kind: Kind::String });
                    j = e.max(j + 1);
                } else if ch[j].is_alphabetic() {
                    let s = j;
                    while j < n && (is_ident(ch[j]) || ch[j] == '-' || ch[j] == ':') { j += 1; }
                    out.push(Span { start: s, end: j, kind: Kind::Type });
                } else { j += 1; }
            }
            if j < n { out.push(Span { start: j, end: j + 1, kind: Kind::Meta }); j += 1; }
            i = j;
        } else { i += 1; }
    }
    out
}

fn css(ch: &[char]) -> Vec<Span> {
    let n = ch.len();
    let mut out = Vec::new();
    let (mut i, mut depth) = (0usize, 0i32);
    while i < n {
        let x = ch[i];
        if starts(ch, i, "/*") {
            let e = find_str(ch, i + 2, "*/").map(|p| p + 2).unwrap_or(n);
            out.push(Span { start: i, end: e, kind: Kind::Comment });
            i = e;
        } else if x == '"' || x == '\'' {
            let e = quoted_end(ch, i, false);
            out.push(Span { start: i, end: e, kind: Kind::String });
            i = e.max(i + 1);
        } else if x == '{' { depth += 1; i += 1; }
        else if x == '}' { depth = (depth - 1).max(0); i += 1; }
        else if x == '@' {
            let mut j = i + 1;
            while j < n && (is_ident(ch[j]) || ch[j] == '-') { j += 1; }
            out.push(Span { start: i, end: j, kind: Kind::Keyword });
            i = j;
        } else if x == '#' || x == '.' {
            let mut j = i + 1;
            while j < n && (is_ident(ch[j]) || ch[j] == '-') { j += 1; }
            if j > i + 1 {
                let hex = depth > 0 && x == '#' && ch[i + 1..j].iter().all(|c| c.is_ascii_hexdigit());
                if hex { out.push(Span { start: i, end: j, kind: Kind::Number }); }
                else if depth == 0 { out.push(Span { start: i, end: j, kind: Kind::Function }); }
            }
            i = j.max(i + 1);
        } else if x.is_ascii_digit() && depth > 0 {
            let mut j = i + 1;
            while j < n && (is_ident(ch[j]) || ch[j] == '.' || ch[j] == '%') { j += 1; }
            out.push(Span { start: i, end: j, kind: Kind::Number });
            i = j;
        } else if x.is_alphabetic() || x == '-' || x == '_' {
            let mut j = i + 1;
            while j < n && (is_ident(ch[j]) || ch[j] == '-') { j += 1; }
            if depth > 0 { if next_nonspace(ch, j) == Some(':') { out.push(Span { start: i, end: j, kind: Kind::Type }); } }
            else if x.is_alphabetic() { out.push(Span { start: i, end: j, kind: Kind::Keyword }); }
            i = j;
        } else { i += 1; }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(lang: Lang, src: &str) -> Vec<(String, Kind)> {
        let ch: Vec<char> = src.chars().collect();
        highlight(lang, src).iter().map(|s| (ch[s.start..s.end].iter().collect(), s.kind)).collect()
    }
    fn has(t: &[(String, Kind)], s: &str, k: Kind) -> bool { t.iter().any(|(a, b)| a == s && *b == k) }

    #[test]
    fn rust_basics() {
        let t = toks(Lang::Rust, "fn main() { let s: &str = \"hi\"; // c\n let n = 42; println!(\"x\"); }");
        assert!(has(&t, "fn", Kind::Keyword) && has(&t, "main", Kind::Function) && has(&t, "let", Kind::Keyword));
        assert!(has(&t, "\"hi\"", Kind::String) && has(&t, "// c", Kind::Comment) && has(&t, "42", Kind::Number));
        assert!(has(&t, "str", Kind::Type) && has(&t, "println", Kind::Function));
    }

    #[test]
    fn rust_attr_char_lifetime() {
        let t = toks(Lang::Rust, "#[derive(Debug)]\nstruct A<'a> { c: char = 'x', n: '\\n' }");
        assert!(has(&t, "#[derive(Debug)]", Kind::Meta) && has(&t, "'x'", Kind::String) && has(&t, "'\\n'", Kind::String));
        assert!(!t.iter().any(|(s, k)| *k == Kind::String && s.starts_with("'a")));
    }

    #[test]
    fn python_triple_and_comment() {
        let t = toks(Lang::Python, "x = \"\"\"a\nb\"\"\"  # note\ndef f(): return None");
        assert!(has(&t, "\"\"\"a\nb\"\"\"", Kind::String) && has(&t, "# note", Kind::Comment));
        assert!(has(&t, "def", Kind::Keyword) && has(&t, "None", Kind::Keyword) && has(&t, "f", Kind::Function));
    }

    #[test]
    fn json_keys() {
        let t = toks(Lang::Json, "{\"a\": [1, 2.5, true], \"b\": \"v\"}");
        assert!(has(&t, "\"a\"", Kind::Function) && has(&t, "\"b\"", Kind::Function) && has(&t, "\"v\"", Kind::String));
        assert!(has(&t, "2.5", Kind::Number) && has(&t, "true", Kind::Keyword));
    }

    #[test]
    fn shell_vars_and_hash() {
        let t = toks(Lang::Shell, "#!/bin/sh\necho $HOME ${#x} $? # c\nif [ -z \"$a\" ]; then exit; fi");
        assert!(has(&t, "#!/bin/sh", Kind::Comment) && has(&t, "$HOME", Kind::Type) && has(&t, "${#x}", Kind::Type) && has(&t, "$?", Kind::Type));
        assert!(has(&t, "# c", Kind::Comment) && has(&t, "if", Kind::Keyword) && has(&t, "fi", Kind::Keyword));
        assert_eq!(t.iter().filter(|(_, k)| *k == Kind::Comment).count(), 2);
    }

    #[test]
    fn c_preproc_and_block_comment() {
        let t = toks(Lang::C, "#include <stdio.h>\n/* x\ny */ int main(void) { return 0; }");
        assert!(has(&t, "#include <stdio.h>", Kind::Meta) && has(&t, "/* x\ny */", Kind::Comment));
        assert!(has(&t, "int", Kind::Type) && has(&t, "return", Kind::Keyword) && has(&t, "main", Kind::Function));
    }

    #[test]
    fn config_sections_keys() {
        let t = toks(Lang::Config, "# c\n[Unit]\nDescription=Hello world\nExecStart = /bin/x --a=b\n; also\nEnabled=true");
        assert!(has(&t, "# c", Kind::Comment) && has(&t, "[Unit]", Kind::Meta) && has(&t, "Description", Kind::Type) && has(&t, "ExecStart", Kind::Type));
        assert!(has(&t, "; also", Kind::Comment) && has(&t, "true", Kind::Keyword));
    }

    #[test]
    fn markdown_blocks() {
        let t = toks(Lang::Markdown, "# Judul\n- item `kode` ok\n```rust\nlet x;\n```\n> kutipan\n1. satu");
        assert!(has(&t, "# Judul", Kind::Keyword) && has(&t, "-", Kind::Meta) && has(&t, "`kode`", Kind::String));
        assert!(has(&t, "let x;", Kind::String) && has(&t, "> kutipan", Kind::Comment) && has(&t, "1.", Kind::Meta));
    }

    #[test]
    fn html_and_css() {
        let t = toks(Lang::Html, "<!-- c --><div class=\"a b\" id='x'>hi</div>");
        assert!(has(&t, "<!-- c -->", Kind::Comment) && has(&t, "<div", Kind::Meta) && has(&t, "class", Kind::Type) && has(&t, "\"a b\"", Kind::String) && has(&t, "</div", Kind::Meta));
        let t = toks(Lang::Css, "a.b { color: #fff; margin: 10px; } @media x {}");
        assert!(has(&t, ".b", Kind::Function) && has(&t, "color", Kind::Type) && has(&t, "#fff", Kind::Number) && has(&t, "10px", Kind::Number) && has(&t, "@media", Kind::Keyword));
    }

    #[test]
    fn offsets_are_chars_not_bytes() {
        let s = highlight(Lang::Python, "é = 1");
        assert_eq!(s, vec![Span { start: 4, end: 5, kind: Kind::Number }]);
    }

    #[test]
    fn detects_languages() {
        for (f, l) in [("a.rs", Lang::Rust), ("x.CPP", Lang::C), ("build.sh", Lang::Shell), ("a.service", Lang::Config), ("README.md", Lang::Markdown), ("i.html", Lang::Html), ("c.json", Lang::Json)] {
            assert_eq!(lang_for(Path::new(f)), Some(l), "{f}");
        }
        assert_eq!(lang_for(Path::new("a.unknown")), None);
        assert_eq!(lang_for(Path::new("noext")), None);
    }

    /// Masukan acak/rusak tidak boleh panik, dan hasil harus terurut, tidak tumpang tindih, dan di dalam teks.
    #[test]
    fn never_panics_and_spans_are_valid() {
        let alphabet: Vec<char> = "\"'`#/*<>!-[]{}()$\\\n =:;.é1aZ_@%?&".chars().collect();
        let mut seed = 12345u64;
        let langs = [Lang::Rust, Lang::C, Lang::Python, Lang::JavaScript, Lang::Java, Lang::Go, Lang::Json, Lang::Shell, Lang::Config, Lang::Markdown, Lang::Html, Lang::Css];
        for _ in 0..400 {
            let len = {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                ((seed >> 33) % 60) as usize
            };
            let s: String = (0..len).map(|_| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); alphabet[((seed >> 33) as usize) % alphabet.len()] }).collect();
            let n = s.chars().count();
            for l in langs {
                let spans = highlight(l, &s);
                let mut prev = 0;
                for sp in &spans {
                    assert!(sp.start >= prev && sp.end > sp.start && sp.end <= n, "{l:?} {s:?} {sp:?}");
                    prev = sp.end;
                }
            }
        }
    }
}
