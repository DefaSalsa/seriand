//! DS Termul: emulator terminal. PTY lewat libc, parsing escape sequence oleh crate `vt100`, gambar lewat cairo.
//! Fitur: warna 256/truecolor, scrollback (roda mouse), seleksi mouse + salin (Ctrl+Shift+C), tempel (Ctrl+Shift+V / Shift+Insert),
//! zoom font (Ctrl +/-/0), jendela baru (Ctrl+Shift+N).
//! Tab: Ctrl+Shift+T baru, Ctrl+Shift+W tutup, Ctrl+PgUp/PgDn atau Ctrl+Tab pindah, Alt+1..9 lompat.
//! Pencarian: Ctrl+Shift+F (Enter = lebih lama, Shift+Enter = lebih baru, Esc = tutup), mencakup scrollback.
//! Jalankan perintah: `ds-termul -e PERINTAH [ARG...]` (tab tertutup saat perintah selesai).
//! Balasan query terminal: DA1/DA2, DSR (status & posisi kursor), ukuran jendela (CSI 18 t).
use dsapps::{term::{self, TermKey}, ui, util};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, Application, ApplicationWindow, Box as GBox, Button, DrawingArea, Entry, Label, Notebook, Orientation, ToggleButton};
use std::{cell::{Cell, RefCell}, fs::File, io::{Read, Write}, os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd}, os::unix::process::CommandExt,
          process::{Command, Stdio}, rc::Rc, sync::mpsc, time::Duration};

const BG: (f64, f64, f64) = (0.07, 0.07, 0.09);
const FG: (f64, f64, f64) = (0.86, 0.86, 0.88);
const DEFAULT_SIZE: f64 = 15.0;

enum Msg { Data(Vec<u8>), Exit }

fn spawn_shell(rows: u16, cols: u16, exec: Option<&[String]>) -> std::io::Result<(File, u32)> {
    let mut master: libc::c_int = 0;
    let mut slave: libc::c_int = 0;
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    let r = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null::<libc::termios>() as _, &ws as *const libc::winsize as _) };
    if r != 0 { return Err(std::io::Error::last_os_error()); }
    unsafe {
        libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
    }
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/bash".into());
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let mut cmd = match exec {
        Some(a) => { let mut c = Command::new(&a[0]); c.args(&a[1..]); c }
        None => Command::new(&shell),
    };
    // Perintah dari -e jalan di folder pemanggil; shell biasa mulai dari HOME.
    if exec.is_none() { cmd.current_dir(home); }
    cmd.env("TERM", "xterm-256color").env("COLORTERM", "truecolor")
        .stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let pid = child.id();
    drop(cmd); // tutup salinan slave di sisi induk, supaya EOF terdeteksi saat shell keluar
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok((unsafe { File::from_raw_fd(master) }, pid))
}

struct Term {
    area: DrawingArea,
    parser: RefCell<vt100::Parser>,
    writer: RefCell<File>,
    master_fd: RawFd,
    size: Cell<f64>,
    scroll: Cell<usize>,
    sel: Cell<Option<((u16, u16), (u16, u16))>>,
    drag_start: Cell<(u16, u16)>,
    pid: u32,
    closed: Cell<bool>,
    scanner: RefCell<term::QueryScanner>,
    // pencarian
    search_on: Cell<bool>,
    query: RefCell<String>,
    case: Cell<bool>,
    matches: RefCell<Vec<term::Match>>,
    cur: Cell<usize>,
    hist: Cell<usize>,
    dirty: Cell<bool>,
    count: Label,
}

fn rgb(c: vt100::Color, default: (f64, f64, f64)) -> (f64, f64, f64) {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) => { let (r, g, b) = term::xterm_color(i); (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0) }
        vt100::Color::Rgb(r, g, b) => (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0),
    }
}

impl Term {
    fn cw(&self) -> f64 { self.size.get() * 0.6 }
    fn ch(&self) -> f64 { (self.size.get() * 1.3).ceil() }

    fn send(&self, b: &[u8]) { let _ = self.writer.borrow_mut().write_all(b); }

    fn sel_norm(&self) -> Option<((u16, u16), (u16, u16))> {
        self.sel.get().map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
    }

    fn cell_at(&self, x: f64, y: f64) -> (u16, u16) {
        let p = self.parser.borrow();
        let (rows, cols) = p.screen().size();
        (((y / self.ch()).max(0.0) as u16).min(rows.saturating_sub(1)), ((x / self.cw()).max(0.0) as u16).min(cols.saturating_sub(1)))
    }

    fn draw(&self, cr: &cairo::Context) {
        cr.set_source_rgb(BG.0, BG.1, BG.2);
        let _ = cr.paint();
        let p = self.parser.borrow();
        let scr = p.screen();
        let (rows, cols) = scr.size();
        let (cw, ch) = (self.cw(), self.ch());
        cr.set_font_size(self.size.get());
        let mut bold = false;
        cr.select_font_face("monospace", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        let sel = self.sel_norm();
        let mut mark = vec![0u8; rows as usize * cols as usize];
        if self.search_on.get() {
            let base = self.hist.get().saturating_sub(self.scroll.get());
            let cur = self.cur.get();
            for (i, m) in self.matches.borrow().iter().enumerate() {
                if m.line < base || m.line >= base + rows as usize { continue; }
                let r = m.line - base;
                for c in m.col..(m.col + m.len).min(cols as usize) { mark[r * cols as usize + c] = if i == cur { 2 } else { 1 }; }
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                let Some(cell) = scr.cell(r, c) else { continue };
                if cell.is_wide_continuation() { continue; }
                let in_sel = sel.map(|(a, b)| (r, c) >= a && (r, c) <= b).unwrap_or(false);
                let (mut fg, mut bg) = (rgb(cell.fgcolor(), FG), rgb(cell.bgcolor(), BG));
                if cell.inverse() != in_sel { std::mem::swap(&mut fg, &mut bg); }
                match mark[r as usize * cols as usize + c as usize] {
                    1 => { bg = (0.62, 0.50, 0.10); fg = (0.05, 0.05, 0.05); }
                    2 => { bg = (0.95, 0.55, 0.12); fg = (0.05, 0.05, 0.05); }
                    _ => {}
                }
                let (x, y) = (c as f64 * cw, r as f64 * ch);
                if bg != BG {
                    cr.set_source_rgb(bg.0, bg.1, bg.2);
                    cr.rectangle(x, y, if cell.is_wide() { cw * 2.0 } else { cw }, ch);
                    let _ = cr.fill();
                }
                let s = cell.contents();
                if s.is_empty() || s == " " { continue; }
                if cell.bold() != bold {
                    bold = cell.bold();
                    cr.select_font_face("monospace", cairo::FontSlant::Normal, if bold { cairo::FontWeight::Bold } else { cairo::FontWeight::Normal });
                }
                cr.set_source_rgb(fg.0, fg.1, fg.2);
                cr.move_to(x, y + ch * 0.78);
                let _ = cr.show_text(&s);
                if cell.underline() {
                    cr.rectangle(x, y + ch - 2.0, cw, 1.0);
                    let _ = cr.fill();
                }
            }
        }
        if !scr.hide_cursor() && self.scroll.get() == 0 {
            let (cr_, cc) = scr.cursor_position();
            cr.set_source_rgba(0.9, 0.9, 0.9, if self.area.has_focus() { 0.7 } else { 0.3 });
            cr.rectangle(cc as f64 * cw, cr_ as f64 * ch, cw, ch);
            let _ = cr.fill();
        }
    }

    fn selection_text(&self) -> Option<String> {
        let (a, b) = self.sel_norm()?;
        let p = self.parser.borrow();
        let scr = p.screen();
        let (_, cols) = scr.size();
        let mut out = String::new();
        for r in a.0..=b.0 {
            let c0 = if r == a.0 { a.1 } else { 0 };
            let c1 = if r == b.0 { b.1 } else { cols.saturating_sub(1) };
            let mut line = String::new();
            for c in c0..=c1 {
                if let Some(cell) = scr.cell(r, c) {
                    if cell.is_wide_continuation() { continue; }
                    let t = cell.contents();
                    if t.is_empty() { line.push(' '); } else { line.push_str(&t); }
                }
            }
            out.push_str(line.trim_end());
            if r != b.0 { out.push('\n'); }
        }
        Some(out)
    }

    fn to_bottom(&self) {
        self.scroll.set(0);
        self.parser.borrow_mut().screen_mut().set_scrollback(0);
    }

    fn resize(&self, w: i32, h: i32) {
        let cols = ((w as f64 / self.cw()) as u16).max(2);
        let rows = ((h as f64 / self.ch()) as u16).max(2);
        let cur = self.parser.borrow().screen().size();
        if cur == (rows, cols) { return; }
        self.parser.borrow_mut().screen_mut().set_size(rows, cols);
        let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        unsafe { libc::ioctl(self.master_fd, libc::TIOCSWINSZ, &ws); }
    }

    /// Proses keluaran shell; balas query terminal tepat pada posisi kursor saat query tiba.
    fn feed(&self, d: &[u8]) {
        let events = self.scanner.borrow_mut().scan(d);
        let mut last = 0;
        for (pos, q) in events {
            self.parser.borrow_mut().process(&d[last..pos]);
            last = pos;
            let (reply, cur) = {
                let p = self.parser.borrow();
                (p.screen().size(), p.screen().cursor_position())
            };
            self.send(&term::query_reply(q, cur.0, cur.1, reply.0, reply.1));
        }
        self.parser.borrow_mut().process(&d[last..]);
        if self.search_on.get() { self.dirty.set(true); }
    }

    /// Kumpulkan seluruh teks (scrollback + layar), satu karakter per sel. Mengembalikan (baris, jumlah baris scrollback).
    fn collect_lines(&self) -> (Vec<String>, usize) {
        let mut p = self.parser.borrow_mut();
        let saved = p.screen().scrollback();
        p.screen_mut().set_scrollback(usize::MAX);
        let hist = p.screen().scrollback();
        let (rows, cols) = p.screen().size();
        let mut lines = vec![String::new(); hist + rows as usize];
        let mut o = hist as isize;
        loop {
            let off = o.max(0) as usize;
            p.screen_mut().set_scrollback(off);
            let scr = p.screen();
            for r in 0..rows as usize {
                let mut line = String::with_capacity(cols as usize);
                for c in 0..cols {
                    let ch = match scr.cell(r as u16, c) {
                        Some(cell) if !cell.is_wide_continuation() => cell.contents().chars().next().unwrap_or(' '),
                        _ => ' ',
                    };
                    line.push(ch);
                }
                lines[hist - off + r] = line;
            }
            if off == 0 { break; }
            o -= rows as isize;
        }
        p.screen_mut().set_scrollback(saved);
        (lines, hist)
    }

    fn update_count(&self) {
        let n = self.matches.borrow().len();
        let q_empty = self.query.borrow().is_empty();
        self.count.set_text(&if q_empty { String::new() } else if n == 0 { "0 hasil".to_string() } else { format!("{}/{}", self.cur.get() + 1, n) });
    }

    fn run_search(&self) {
        let q = self.query.borrow().clone();
        let (lines, hist) = self.collect_lines();
        self.hist.set(hist);
        let m = term::find_matches(&lines, &q, self.case.get());
        if self.cur.get() >= m.len() { self.cur.set(m.len().saturating_sub(1)); }
        *self.matches.borrow_mut() = m;
        self.update_count();
        self.area.queue_draw();
    }

    /// Lompat ke hasil sebelumnya (`dir` = -1, lebih lama) / berikutnya (+1, lebih baru); 0 = hasil saat ini.
    fn goto(&self, dir: i64) {
        let n = self.matches.borrow().len();
        if n == 0 { self.update_count(); self.area.queue_draw(); return; }
        self.cur.set((self.cur.get() as i64 + dir).rem_euclid(n as i64) as usize);
        let m = self.matches.borrow()[self.cur.get()];
        let rows = self.parser.borrow().screen().size().0;
        let off = term::scroll_for_line(m.line, self.hist.get(), rows);
        {
            let mut p = self.parser.borrow_mut();
            p.screen_mut().set_scrollback(off);
            self.scroll.set(p.screen().scrollback());
        }
        self.update_count();
        self.area.queue_draw();
    }

    fn paste(self: &Rc<Self>) {
        let me = self.clone();
        self.area.clipboard().read_text_async(None::<&gio::Cancellable>, move |res| {
            if let Ok(Some(t)) = res { me.to_bottom(); me.send(t.as_bytes()); }
        });
    }
}

fn map_key(k: gdk::Key) -> Option<TermKey> {
    let fkeys = [gdk::Key::F1, gdk::Key::F2, gdk::Key::F3, gdk::Key::F4, gdk::Key::F5, gdk::Key::F6,
                 gdk::Key::F7, gdk::Key::F8, gdk::Key::F9, gdk::Key::F10, gdk::Key::F11, gdk::Key::F12];
    if let Some(i) = fkeys.iter().position(|f| *f == k) { return Some(TermKey::F(i as u8 + 1)); }
    let table = [
        (gdk::Key::Return, TermKey::Enter), (gdk::Key::KP_Enter, TermKey::Enter), (gdk::Key::BackSpace, TermKey::Backspace),
        (gdk::Key::Tab, TermKey::Tab), (gdk::Key::ISO_Left_Tab, TermKey::ShiftTab), (gdk::Key::Escape, TermKey::Escape),
        (gdk::Key::Up, TermKey::Up), (gdk::Key::Down, TermKey::Down), (gdk::Key::Left, TermKey::Left), (gdk::Key::Right, TermKey::Right),
        (gdk::Key::Home, TermKey::Home), (gdk::Key::End, TermKey::End), (gdk::Key::Page_Up, TermKey::PageUp), (gdk::Key::Page_Down, TermKey::PageDown),
        (gdk::Key::Insert, TermKey::Insert), (gdk::Key::Delete, TermKey::Delete),
    ];
    if let Some((_, t)) = table.iter().find(|(kk, _)| *kk == k) { return Some(*t); }
    k.to_unicode().filter(|c| !c.is_control()).map(TermKey::Char)
}

fn kill_shell(pid: u32) { unsafe { libc::kill(-(pid as i32), libc::SIGHUP); } }

fn tab_title(pid: u32) -> String {
    let cwd = std::fs::read_link(format!("/proc/{pid}/cwd")).ok();
    let home = std::env::var("HOME").ok();
    match cwd {
        Some(p) if home.as_deref().map(std::path::Path::new) == Some(p.as_path()) => "~".to_string(),
        Some(p) => p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".to_string()),
        None => "Terminal".to_string(),
    }
}

fn new_tab(win: &ApplicationWindow, nb: &Notebook, exec: Option<&[String]>) {
    let area = DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_focusable(true);

    let (rows, cols) = (24u16, 80u16);
    let (master, pid) = match spawn_shell(rows, cols, exec) {
        Ok(f) => f,
        Err(e) => { eprintln!("DS Termul: gagal membuat PTY/shell: {e}"); if nb.n_pages() == 0 { win.close(); } return; }
    };
    let master_fd = master.as_raw_fd();
    let reader = master.try_clone().expect("duplikat fd PTY");
    let (tx, rx) = mpsc::channel::<Msg>();
    std::thread::spawn(move || {
        let mut rd = reader;
        let mut buf = [0u8; 8192];
        loop {
            match rd.read(&mut buf) {
                Ok(0) | Err(_) => { let _ = tx.send(Msg::Exit); break; }
                Ok(n) => { if tx.send(Msg::Data(buf[..n].to_vec())).is_err() { break; } }
            }
        }
    });

    // Bilah pencarian (per tab)
    let bar = GBox::new(Orientation::Horizontal, 6);
    ui_margins(&bar);
    let entry = Entry::new();
    entry.set_placeholder_text(Some("Cari di terminal…"));
    entry.set_hexpand(true);
    let case_btn = ToggleButton::with_label("Aa");
    case_btn.set_tooltip_text(Some("Peka huruf besar/kecil"));
    let older = Button::with_label("▲");
    older.set_tooltip_text(Some("Hasil lebih lama (Enter)"));
    let newer = Button::with_label("▼");
    newer.set_tooltip_text(Some("Hasil lebih baru (Shift+Enter)"));
    let count = Label::new(None);
    count.set_width_chars(8);
    let close_bar = Button::from_icon_name("window-close-symbolic");
    close_bar.add_css_class("flat");
    for w in [entry.upcast_ref::<gtk::Widget>(), case_btn.upcast_ref(), older.upcast_ref(), newer.upcast_ref(), count.upcast_ref(), close_bar.upcast_ref()] { bar.append(w); }
    bar.set_visible(false);

    let page = GBox::new(Orientation::Vertical, 0);
    page.append(&bar);
    page.append(&area);

    let title = Label::new(Some("Terminal"));
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_max_width_chars(18);
    let close_tab_btn = Button::from_icon_name("window-close-symbolic");
    close_tab_btn.add_css_class("flat");
    close_tab_btn.set_focusable(false);
    let tab = GBox::new(Orientation::Horizontal, 6);
    tab.append(&ui::tab_icon("utilities-terminal-symbolic"));
    tab.append(&title);
    tab.append(&close_tab_btn);

    let t = Rc::new(Term { area: area.clone(), parser: RefCell::new(vt100::Parser::new(rows, cols, 5000)), writer: RefCell::new(master), master_fd,
        size: Cell::new(DEFAULT_SIZE), scroll: Cell::new(0), sel: Cell::new(None), drag_start: Cell::new((0, 0)),
        pid, closed: Cell::new(false), scanner: RefCell::new(term::QueryScanner::default()),
        search_on: Cell::new(false), query: RefCell::new(String::new()), case: Cell::new(false), matches: RefCell::new(Vec::new()),
        cur: Cell::new(0), hist: Cell::new(0), dirty: Cell::new(false), count: count.clone() });

    // Tutup tab (aman dipanggil berulang). Jendela ikut menutup bila tab terakhir hilang.
    let close_tab: Rc<dyn Fn()> = {
        let (nb, win, page, t) = (nb.clone(), win.clone(), page.clone(), t.clone());
        Rc::new(move || {
            if let Some(n) = nb.page_num(&page) {
                if !t.closed.replace(true) { kill_shell(t.pid); }
                nb.remove_page(Some(n));
                if nb.n_pages() == 0 { win.close(); }
            }
        })
    };
    { let c = close_tab.clone(); close_tab_btn.connect_clicked(move |_| c()); }

    // Pencarian: buka/tutup/jalankan
    let close_search: Rc<dyn Fn()> = {
        let (t, bar) = (t.clone(), bar.clone());
        Rc::new(move || {
            t.search_on.set(false);
            bar.set_visible(false);
            t.matches.borrow_mut().clear();
            t.count.set_text("");
            t.area.queue_draw();
            t.area.grab_focus();
        })
    };
    let open_search: Rc<dyn Fn()> = {
        let (t, bar, entry) = (t.clone(), bar.clone(), entry.clone());
        Rc::new(move || {
            if let Some(s) = t.selection_text() { if !s.is_empty() && !s.contains('\n') { entry.set_text(&s); } }
            t.search_on.set(true);
            bar.set_visible(true);
            entry.grab_focus();
            entry.select_region(0, -1);
            *t.query.borrow_mut() = entry.text().to_string();
            t.run_search();
            t.cur.set(t.matches.borrow().len().saturating_sub(1));
            t.goto(0);
        })
    };
    let do_search: Rc<dyn Fn()> = {
        let (t, entry) = (t.clone(), entry.clone());
        Rc::new(move || {
            *t.query.borrow_mut() = entry.text().to_string();
            t.run_search();
            t.cur.set(t.matches.borrow().len().saturating_sub(1));
            t.goto(0);
        })
    };
    { let d = do_search.clone(); entry.connect_changed(move |_| d()); }
    { let (t, d) = (t.clone(), do_search.clone()); case_btn.connect_toggled(move |b| { t.case.set(b.is_active()); d(); }); }
    { let t = t.clone(); older.connect_clicked(move |_| t.goto(-1)); }
    { let t = t.clone(); newer.connect_clicked(move |_| t.goto(1)); }
    { let c = close_search.clone(); close_bar.connect_clicked(move |_| c()); }
    {
        let ek = gtk::EventControllerKey::new();
        ek.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (t, c) = (t.clone(), close_search.clone());
        ek.connect_key_pressed(move |_, k, _, st| {
            if k == gdk::Key::Escape { c(); return glib::Propagation::Stop; }
            if k == gdk::Key::Return || k == gdk::Key::KP_Enter {
                t.goto(if st.contains(gdk::ModifierType::SHIFT_MASK) { 1 } else { -1 });
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        entry.add_controller(ek);
    }

    { let t = t.clone(); area.set_draw_func(move |_, cr, _, _| t.draw(cr)); }
    { let t = t.clone(); area.connect_resize(move |_, w, h| t.resize(w, h)); }

    // Data dari shell
    {
        let (t, close_tab) = (t.clone(), close_tab.clone());
        let mut tick = 0u32;
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let mut got = false;
            for _ in 0..64 {
                match rx.try_recv() {
                    Ok(Msg::Data(d)) => { t.feed(&d); got = true; }
                    Ok(Msg::Exit) => { t.closed.set(true); close_tab(); return glib::ControlFlow::Break; }
                    Err(_) => break,
                }
            }
            tick = tick.wrapping_add(1);
            if tick % 30 == 0 && t.dirty.replace(false) && t.search_on.get() { t.run_search(); }
            if got { t.area.queue_draw(); }
            if t.closed.get() { return glib::ControlFlow::Break; }
            glib::ControlFlow::Continue
        });
    }

    // Judul tab = nama folder kerja shell
    {
        let (t, title) = (t.clone(), title.clone());
        glib::timeout_add_seconds_local(1, move || {
            if t.closed.get() { return glib::ControlFlow::Break; }
            let s = tab_title(t.pid);
            if title.text().as_str() != s { title.set_text(&s); }
            glib::ControlFlow::Continue
        });
    }

    // Papan ketik
    let key = gtk::EventControllerKey::new();
    {
        let (t, win, nb, close_tab, open_search) = (t.clone(), win.clone(), nb.clone(), close_tab.clone(), open_search.clone());
        key.connect_key_pressed(move |_, k, _, st| {
            let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
            let alt = st.contains(gdk::ModifierType::ALT_MASK);
            let shift = st.contains(gdk::ModifierType::SHIFT_MASK);
            let lk = k.to_lower();
            if ctrl && shift {
                if lk == gdk::Key::c { if let Some(s) = t.selection_text() { t.area.clipboard().set_text(&s); } }
                else if lk == gdk::Key::v { t.paste(); }
                else if lk == gdk::Key::n { util::spawn_detached("ds-termul", &[]); }
                else if lk == gdk::Key::t { new_tab(&win, &nb, None); }
                else if lk == gdk::Key::w { close_tab(); }
                else if lk == gdk::Key::f { open_search(); }
                else if k == gdk::Key::ISO_Left_Tab { nb.prev_page(); }
                else { return glib::Propagation::Proceed; }
                return glib::Propagation::Stop;
            }
            if ctrl && !alt && (k == gdk::Key::Page_Up || k == gdk::Key::Page_Down || k == gdk::Key::Tab || k == gdk::Key::ISO_Left_Tab) {
                if k == gdk::Key::Page_Up || k == gdk::Key::ISO_Left_Tab { nb.prev_page(); } else { nb.next_page(); }
                return glib::Propagation::Stop;
            }
            if alt && !ctrl && nb.n_pages() > 1 {
                if let Some(d) = k.to_unicode().and_then(|c| c.to_digit(10)).filter(|d| *d >= 1) {
                    nb.set_current_page(Some(d - 1));
                    return glib::Propagation::Stop;
                }
            }
            if shift && k == gdk::Key::Insert { t.paste(); return glib::Propagation::Stop; }
            if ctrl && (k == gdk::Key::plus || k == gdk::Key::equal || k == gdk::Key::KP_Add) { t.size.set((t.size.get() + 1.0).min(48.0)); t.resize(t.area.width(), t.area.height()); t.area.queue_draw(); return glib::Propagation::Stop; }
            if ctrl && (k == gdk::Key::minus || k == gdk::Key::KP_Subtract) { t.size.set((t.size.get() - 1.0).max(7.0)); t.resize(t.area.width(), t.area.height()); t.area.queue_draw(); return glib::Propagation::Stop; }
            if ctrl && k == gdk::Key::_0 { t.size.set(DEFAULT_SIZE); t.resize(t.area.width(), t.area.height()); t.area.queue_draw(); return glib::Propagation::Stop; }
            let Some(tk) = map_key(k) else { return glib::Propagation::Proceed };
            let app_cursor = t.parser.borrow().screen().application_cursor();
            t.to_bottom();
            t.sel.set(None);
            t.send(&term::encode_key(tk, ctrl, alt, app_cursor));
            t.area.queue_draw();
            glib::Propagation::Stop
        });
    }
    area.add_controller(key);

    // Roda mouse = scrollback
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    {
        let t = t.clone();
        wheel.connect_scroll(move |_, _, dy| {
            let cur = t.scroll.get();
            let want = if dy < 0.0 { cur + 3 } else { cur.saturating_sub(3) };
            let mut p = t.parser.borrow_mut();
            p.screen_mut().set_scrollback(want);
            t.scroll.set(p.screen().scrollback());
            drop(p);
            t.area.queue_draw();
            glib::Propagation::Stop
        });
    }
    area.add_controller(wheel);

    // Seleksi mouse
    let drag = gtk::GestureDrag::new();
    {
        let t = t.clone();
        drag.connect_drag_begin(move |_, x, y| {
            t.area.grab_focus();
            t.drag_start.set(t.cell_at(x, y));
            t.sel.set(None);
            t.area.queue_draw();
        });
    }
    {
        let t = t.clone();
        drag.connect_drag_update(move |g, ox, oy| {
            let (sx, sy) = g.start_point().unwrap_or((0.0, 0.0));
            let end = t.cell_at(sx + ox, sy + oy);
            t.sel.set(Some((t.drag_start.get(), end)));
            t.area.queue_draw();
        });
    }
    area.add_controller(drag);

    let idx = nb.append_page(&page, Some(&tab));
    nb.set_tab_reorderable(&page, true);
    nb.set_current_page(Some(idx));
    area.grab_focus();
}

fn ui_margins(b: &GBox) {
    b.set_margin_top(4);
    b.set_margin_bottom(4);
    b.set_margin_start(6);
    b.set_margin_end(6);
}

fn build(app: &Application, exec: Option<&[String]>) {
    let win = ApplicationWindow::builder().application(app).title("DS Termul").default_width(900).default_height(560).build();
    let nb = Notebook::new();
    nb.set_scrollable(true);
    nb.set_hexpand(true);
    nb.set_vexpand(true);
    // Fokus ke terminal tiap pindah tab (anak terakhir halaman = DrawingArea)
    nb.connect_switch_page(|_, page, _| {
        let p = page.clone();
        glib::idle_add_local_once(move || { if let Some(a) = p.last_child() { a.grab_focus(); } });
    });
    let plus = Button::from_icon_name("list-add-symbolic");
    plus.add_css_class("flat");
    plus.set_tooltip_text(Some("Tab baru (Ctrl+Shift+T)"));
    {
        let (win, nb) = (win.clone(), nb.clone());
        plus.connect_clicked(move |_| new_tab(&win, &nb, None));
    }
    nb.set_action_widget(&plus, gtk::PackType::End);
    win.set_child(Some(&nb));
    new_tab(&win, &nb, exec);
    win.present();
}

fn main() -> glib::ExitCode {
    let app = Application::builder().application_id("id.seriand.termul").flags(gio::ApplicationFlags::NON_UNIQUE).build();
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let exec = term::parse_exec(&args);
    app.connect_activate(move |app| build(app, exec.as_deref()));
    app.run_with_args::<&str>(&[])
}
