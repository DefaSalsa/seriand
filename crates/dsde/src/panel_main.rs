//! dsde-panel: panel, dock, dan menu aplikasi Seriand sebagai klien layer-shell. Pengganti wf-panel/wf-dock.
use dsde::shell;
use dsde::apps::{self, App};
use seriand_core::*;
use shell::draw::{self, Icons, Xform, IDENTITY};
use shell::scene::{self, Action, BarGeom, Data, Rect, Scene, Task};
use shell::status;
use shell::wire::{Args, Conn, Msg, Shm};
use std::io;
use std::time::{Duration, Instant, SystemTime};

const LAYER_TOP: u32 = 2;
const LAYER_OVERLAY: u32 = 3;
const BTN_LEFT: u32 = 0x110;

struct Buffer { id: u32, shm: Shm, busy: bool }

#[derive(Clone, Copy, PartialEq)]
enum Kind { Bar(BarGeom), Menu }

struct Surface {
    kind: Kind, output: u32, surface: u32, layer: u32,
    w: u32, h: u32, scale: u32, buf_dim: (u32, u32),
    buffers: Vec<Buffer>, scene: Scene, dirty: bool, frame: u32, input: Option<Rect>,
    hover: Option<(f32, f32)>, zoom: f32,
}

struct Output { name: u32, id: u32, scale: u32 }
struct Toplevel { handle: u32, app_id: String, title: String, active: bool, ready: bool }
struct Menu { surface: u32, t: f32, closing: bool, scroll: usize }

struct App_ {
    c: Conn, compositor: u32, shm: u32, shell: u32, seat: u32, manager: u32, pointer: u32, touch: u32,
    registry: u32, sync: u32,
    outputs: Vec<Output>, surfaces: Vec<Surface>, toplevels: Vec<Toplevel>,
    menu: Option<Menu>, focus: u32, touching: Option<(i32, u32, f32, f32)>,
    cfg: Config, cfg_time: Option<SystemTime>, apps: Vec<App>, pinned: Vec<String>, icons: Icons,
    clock: String, status: String, dark: bool, children: Vec<std::process::Child>, ready: bool,
}

fn config_mtime() -> Option<SystemTime> { std::fs::metadata(Config::path()).and_then(|m| m.modified()).ok() }

/// ~/.config/seriand/pinned (satu id per baris); tanpa berkas: aplikasi umum yang terpasang.
fn pinned_apps(apps: &[App]) -> Vec<String> {
    let path = format!("{}/seriand/pinned", dsde::settings::config_home());
    if let Ok(t) = std::fs::read_to_string(path) {
        return t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect();
    }
    let want = ["ds-files", "firefox-esr", "ds-termul", "seriand-settings"];
    let mut v: Vec<String> = want.iter().filter(|w| apps.iter().any(|a| a.id == **w)).map(|w| w.to_string()).collect();
    if v.is_empty() { v = apps.iter().take(4).map(|a| a.id.clone()).collect(); }
    v
}

impl App_ {
    fn bind(&mut self, name: u32, iface: &str, version: u32) -> io::Result<u32> {
        let id = self.c.id();
        self.c.send(Msg::new(self.registry, 0).u(name).s(iface).u(version).u(id))?;
        Ok(id)
    }

    fn tasks(&self) -> Vec<Task> {
        self.toplevels.iter().filter(|t| t.ready).map(|t| Task { id: t.handle, app_id: t.app_id.clone(), title: t.title.clone(), active: t.active }).collect()
    }

    fn refresh(&mut self) {
        let (h, m) = status::now();
        let (clock, st, dark) = (format!("{h:02}:{m:02}"), status::status(), dark_for_hour(h));
        if clock != self.clock || st != self.status || dark != self.dark { self.clock = clock; self.status = st; self.dark = dark; self.dirty_all(); }
        self.children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
        let t = config_mtime();
        if t != self.cfg_time {
            self.cfg_time = t;
            self.cfg = Config::load();
            self.apps = apps::discover("/usr/share/applications");
            self.pinned = pinned_apps(&self.apps);
            if let Err(e) = self.rebuild() { eprintln!("dsde-panel: gagal membangun ulang: {e}"); }
        }
    }

    fn dirty_all(&mut self) { for s in &mut self.surfaces { s.dirty = true; } }

    fn rebuild(&mut self) -> io::Result<()> {
        self.menu = None;
        while let Some(s) = self.surfaces.pop() { self.destroy(s)?; }
        let outs: Vec<(u32, u32)> = self.outputs.iter().map(|o| (o.id, o.scale)).collect();
        for (id, scale) in outs { self.add_bars(id, scale)?; }
        Ok(())
    }

    fn add_bars(&mut self, output: u32, scale: u32) -> io::Result<()> {
        for g in scene::bars(&self.cfg) {
            let anchor = if g.top { 1 } else { 2 } | 4 | 8;
            self.add_surface(Kind::Bar(g), output, scale, LAYER_TOP, anchor, g.height, scene::exclusive_zone(&self.cfg, g))?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn add_surface(&mut self, kind: Kind, output: u32, scale: u32, level: u32, anchor: u32, height: u32, zone: i32) -> io::Result<u32> {
        let surface = self.c.id();
        self.c.send(Msg::new(self.compositor, 0).u(surface))?;
        let layer = self.c.id();
        self.c.send(Msg::new(self.shell, 0).u(layer).u(surface).u(output).u(level).s("dsde-panel"))?;
        self.c.send(Msg::new(layer, 0).u(0).u(height))?; // set_size
        self.c.send(Msg::new(layer, 1).u(anchor))?;
        self.c.send(Msg::new(layer, 2).i(zone))?;
        self.c.send(Msg::new(surface, 6))?; // commit awal, menunggu configure
        self.surfaces.push(Surface { kind, output, surface, layer, w: 0, h: 0, scale, buf_dim: (0, 0), buffers: Vec::new(), scene: Scene::default(), dirty: false, frame: 0, input: None, hover: None, zoom: 0.0 });
        Ok(surface)
    }

    fn destroy(&mut self, s: Surface) -> io::Result<()> {
        for b in &s.buffers { self.c.send(Msg::new(b.id, 0))?; }
        self.c.send(Msg::new(s.layer, 7))?;
        self.c.send(Msg::new(s.surface, 0))?;
        if self.focus == s.surface { self.focus = 0; }
        Ok(())
    }

    fn open_menu(&mut self, output: u32) -> io::Result<()> {
        let scale = self.outputs.iter().find(|o| o.id == output).map(|o| o.scale).unwrap_or(1);
        // Seluruh layar, supaya klik di luar menu menutupnya. Zona -1 = abaikan bilah lain.
        let surface = self.add_surface(Kind::Menu, output, scale, LAYER_OVERLAY, 15, 0, -1)?;
        let animate = self.cfg.anim_enabled(AnimKind::OpenClose);
        self.menu = Some(Menu { surface, t: if animate { 0.0 } else { 1.0 }, closing: false, scroll: 0 });
        Ok(())
    }

    fn drop_menu(&mut self) -> io::Result<()> {
        if let Some(m) = self.menu.take() {
            if let Some(i) = self.surfaces.iter().position(|s| s.surface == m.surface) { let s = self.surfaces.remove(i); self.destroy(s)?; }
        }
        Ok(())
    }

    fn close_menu(&mut self) -> io::Result<()> {
        if !self.cfg.anim_enabled(AnimKind::OpenClose) { return self.drop_menu(); }
        if let Some(m) = &mut self.menu { m.closing = true; }
        self.dirty_all();
        Ok(())
    }

    /// Jalankan `Exec` dari berkas .desktop.
    fn spawn(&mut self, cmd: &str) {
        match std::process::Command::new("sh").arg("-c").arg(format!("exec {cmd}")).stdin(std::process::Stdio::null()).spawn() {
            Ok(c) => self.children.push(c),
            Err(e) => eprintln!("dsde-panel: gagal menjalankan '{cmd}': {e}"),
        }
    }

    fn click(&mut self, surface: u32, x: f32, y: f32) -> io::Result<()> {
        let Some(s) = self.surfaces.iter().find(|s| s.surface == surface) else { return Ok(()) };
        let (kind, output) = (s.kind, s.output);
        let action = match s.scene.hit(x, y) {
            Some(a) => a.clone(),
            None if kind == Kind::Menu && !scene::menu_rect(&self.cfg, s.w as f32, s.h as f32).contains(x, y) => Action::CloseMenu,
            None => return Ok(()),
        };
        match action {
            Action::ToggleMenu => { if self.menu.is_some() { self.close_menu()?; } else { self.open_menu(output)?; } }
            Action::CloseMenu => self.close_menu()?,
            Action::Launch(cmd) => { self.spawn(&cmd); self.close_menu()?; }
            Action::Settings => self.spawn("dsde-settings"),
            Action::Emoji => self.spawn("ds-emoji"),
            Action::Task(h) => {
                let Some(active) = self.toplevels.iter().find(|t| t.handle == h).map(|t| t.active) else { return Ok(()) };
                if active { self.c.send(Msg::new(h, 2))?; } // set_minimized
                else { self.c.send(Msg::new(h, 3))?; self.c.send(Msg::new(h, 4).u(self.seat))?; }
            }
        }
        Ok(())
    }

    fn pointer_at(&mut self, surface: u32, pos: Option<(f32, f32)>) {
        if let Some(s) = self.surfaces.iter_mut().find(|s| s.surface == surface) { s.hover = pos; s.dirty = true; }
    }

    fn event(&mut self, obj: u32, op: u16, body: &[u8]) -> io::Result<()> {
        let mut a = Args::new(body);
        if obj == 1 {
            if op == 0 { let (o, code, msg) = (a.u(), a.u(), a.s()); return Err(io::Error::other(format!("galat protokol objek {o} kode {code}: {msg}"))); }
            self.c.recycle(a.u());
        } else if obj == self.registry {
            if op == 0 {
                let (name, iface, ver) = (a.u(), a.s(), a.u());
                match iface.as_str() {
                    "wl_compositor" => self.compositor = self.bind(name, &iface, ver.min(4))?,
                    "wl_shm" => self.shm = self.bind(name, &iface, 1)?,
                    "zwlr_layer_shell_v1" => self.shell = self.bind(name, &iface, ver.min(2))?,
                    "wl_seat" if self.seat == 0 => self.seat = self.bind(name, &iface, ver.min(4))?,
                    "zwlr_foreign_toplevel_manager_v1" => self.manager = self.bind(name, &iface, ver.min(3))?,
                    "wl_output" => {
                        let id = self.bind(name, &iface, ver.min(2))?;
                        self.outputs.push(Output { name, id, scale: 1 });
                        if self.ready { self.add_bars(id, 1)?; }
                    }
                    _ => {}
                }
            } else {
                let name = a.u();
                if let Some(i) = self.outputs.iter().position(|o| o.name == name) {
                    let id = self.outputs.remove(i).id;
                    if self.menu.as_ref().is_some_and(|m| self.surfaces.iter().any(|s| s.surface == m.surface && s.output == id)) { self.menu = None; }
                    while let Some(j) = self.surfaces.iter().position(|s| s.output == id) { let s = self.surfaces.remove(j); self.destroy(s)?; }
                }
            }
        } else if obj == self.sync {
            self.ready = true;
            self.sync = 0;
        } else if obj == self.seat && op == 0 {
            let caps = a.u();
            if caps & 1 != 0 && self.pointer == 0 { self.pointer = self.c.id(); self.c.send(Msg::new(self.seat, 0).u(self.pointer))?; }
            if caps & 4 != 0 && self.touch == 0 { self.touch = self.c.id(); self.c.send(Msg::new(self.seat, 2).u(self.touch))?; }
        } else if obj == self.pointer {
            match op {
                0 => { let (_, s, x, y) = (a.u(), a.u(), a.fixed(), a.fixed()); self.focus = s; self.pointer_at(s, Some((x, y))); }
                1 => { let (_, s) = (a.u(), a.u()); self.pointer_at(s, None); self.focus = 0; }
                2 => { let (_, x, y) = (a.u(), a.fixed(), a.fixed()); self.pointer_at(self.focus, Some((x, y))); }
                3 => {
                    let (_, _, button, state) = (a.u(), a.u(), a.u(), a.u());
                    let pos = self.surfaces.iter().find(|s| s.surface == self.focus).and_then(|s| s.hover);
                    if button == BTN_LEFT && state == 0 { if let Some((x, y)) = pos { self.click(self.focus, x, y)?; } }
                }
                4 => {
                    let (_, axis, v) = (a.u(), a.u(), a.fixed());
                    let n = self.apps.len();
                    if let Some(m) = &mut self.menu {
                        if axis == 0 && m.surface == self.focus {
                            if let Some(s) = self.surfaces.iter_mut().find(|s| s.surface == m.surface) {
                                let max = scene::max_scroll(&self.cfg, n, scene::menu_rect(&self.cfg, s.w as f32, s.h as f32));
                                m.scroll = if v > 0.0 { (m.scroll + 1).min(max) } else { m.scroll.saturating_sub(1) };
                                s.dirty = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        } else if obj == self.touch {
            // Ketuk = tekan lalu lepas tanpa bergeser jauh.
            match op {
                0 => { let (_, _, s, id, x, y) = (a.u(), a.u(), a.u(), a.i(), a.fixed(), a.fixed()); self.touching = Some((id, s, x, y)); }
                1 => { let (_, _, id) = (a.u(), a.u(), a.i()); if let Some((t, s, x, y)) = self.touching { if t == id { self.touching = None; self.click(s, x, y)?; } } }
                2 => { let (_, id, x, y) = (a.u(), a.i(), a.fixed(), a.fixed()); if self.touching.is_some_and(|(t, _, sx, sy)| t == id && (x - sx).abs() + (y - sy).abs() > 16.0) { self.touching = None; } }
                4 => self.touching = None,
                _ => {}
            }
        } else if obj == self.manager && op == 0 {
            let handle = a.u();
            self.toplevels.push(Toplevel { handle, app_id: String::new(), title: String::new(), active: false, ready: false });
        } else if let Some(i) = self.toplevels.iter().position(|t| t.handle == obj) {
            let t = &mut self.toplevels[i];
            match op {
                0 => t.title = a.s(),
                1 => t.app_id = a.s(),
                4 => t.active = a.array_u32().contains(&2),
                5 => { t.ready = true; self.dirty_all(); }
                6 => { self.toplevels.remove(i); self.c.send(Msg::new(obj, 7))?; self.dirty_all(); }
                _ => {}
            }
        } else if let Some(i) = self.outputs.iter().position(|o| o.id == obj) {
            if op == 3 {
                let scale = (a.i().max(1) as u32).min(4);
                self.outputs[i].scale = scale;
                for s in self.surfaces.iter_mut().filter(|s| s.output == obj) { s.scale = scale; s.dirty = s.w > 0; }
            }
        } else {
            for s in &mut self.surfaces {
                if obj == s.layer {
                    if op == 0 {
                        let (serial, w, h) = (a.u(), a.u(), a.u());
                        s.w = w.min(16384); s.h = if h == 0 { match s.kind { Kind::Bar(g) => g.height, Kind::Menu => 0 } } else { h.min(16384) };
                        s.dirty = true;
                        self.c.send(Msg::new(s.layer, 6).u(serial))?;
                    } else {
                        let surface = s.surface;
                        if self.menu.as_ref().is_some_and(|m| m.surface == surface) { self.menu = None; }
                        if let Some(j) = self.surfaces.iter().position(|s| s.surface == surface) { let s = self.surfaces.remove(j); self.destroy(s)?; }
                    }
                    return Ok(());
                }
                if obj == s.frame { s.frame = 0; return Ok(()); }
                if let Some(b) = s.buffers.iter_mut().find(|b| b.id == obj) { b.busy = false; return Ok(()); }
            }
        }
        Ok(())
    }

    /// Majukan animasi; true bila masih bergerak.
    fn animate(&mut self, dt: f32) -> io::Result<bool> {
        let mut moving = false;
        let p = self.cfg.anim();
        if let Some(m) = &mut self.menu {
            let (target, ms) = if m.closing { (0.0, p.close_ms) } else { (1.0, p.open_ms) };
            if m.t != target {
                let step = dt * 1000.0 / ms.max(1) as f32;
                m.t = if m.closing { (m.t - step).max(0.0) } else { (m.t + step).min(1.0) };
                moving = true;
                let id = m.surface;
                if let Some(s) = self.surfaces.iter_mut().find(|s| s.surface == id) { s.dirty = s.w > 0; }
            }
            if self.menu.as_ref().is_some_and(|m| m.closing && m.t <= 0.0) { self.drop_menu()?; }
        }
        for s in &mut self.surfaces {
            let target = if s.hover.is_some() { 1.0 } else { 0.0 };
            if s.zoom != target {
                let step = dt / 0.12;
                s.zoom = if target > s.zoom { (s.zoom + step).min(1.0) } else { (s.zoom - step).max(0.0) };
                s.dirty = s.w > 0;
                moving = true;
            }
        }
        Ok(moving)
    }

    fn draw(&mut self) -> io::Result<()> {
        let tasks = self.tasks();
        let data = Data { apps: &self.apps, pinned: &self.pinned, tasks: &tasks, clock: &self.clock, status: &self.status, dark: self.dark };
        for s in &mut self.surfaces {
            if !s.dirty || s.frame != 0 || s.w == 0 || s.h == 0 { continue; }
            let (pw, ph) = (s.w * s.scale, s.h * s.scale);
            if s.buf_dim != (pw, ph) {
                for b in s.buffers.drain(..) { self.c.send(Msg::new(b.id, 0))?; }
                s.buf_dim = (pw, ph);
                self.c.send(Msg::new(s.surface, 8).i(s.scale as i32))?;
            }
            let i = match s.buffers.iter().position(|b| !b.busy) {
                Some(i) => i,
                None if s.buffers.len() < 2 => {
                    let len = pw as usize * ph as usize * 4;
                    let shm = Shm::new(len)?;
                    let (pool, id) = (self.c.id(), self.c.id());
                    self.c.send_fd(Msg::new(self.shm, 0).u(pool).i(len as i32), shm.fd)?;
                    self.c.send(Msg::new(pool, 0).u(id).i(0).i(pw as i32).i(ph as i32).i(pw as i32 * 4).u(0))?;
                    self.c.send(Msg::new(pool, 1))?;
                    s.buffers.push(Buffer { id, shm, busy: false });
                    s.buffers.len() - 1
                }
                None => continue, // tunggu wl_buffer.release
            };
            let (w, h) = (s.w as f32, s.h as f32);
            let (xf, input): (Xform, Rect) = match s.kind {
                Kind::Bar(g) => {
                    let (sc, bg) = scene::bar_scene(&self.cfg, &data, g, w, s.hover, s.zoom);
                    s.scene = sc;
                    (IDENTITY, bg)
                }
                Kind::Menu => {
                    let r = scene::menu_rect(&self.cfg, w, h);
                    let (t, scroll) = self.menu.as_ref().map(|m| (m.t, m.scroll)).unwrap_or((1.0, 0));
                    let m = scene::menu_anim(&self.cfg, t);
                    s.scene = scene::menu_scene(&self.cfg, &data, r, scroll, s.hover);
                    (Xform { dy: m.dy, scale: m.scale, alpha: m.alpha, cx: r.x + r.w / 2.0, cy: r.y + r.h / 2.0 }, Rect { x: 0.0, y: 0.0, w, h })
                }
            };
            draw::render(s.buffers[i].shm.slice(), s.w, s.h, s.scale, &s.scene, xf, &mut self.icons);
            // Area transparan tidak boleh menelan klik.
            if s.input != Some(input) {
                let region = self.c.id();
                self.c.send(Msg::new(self.compositor, 1).u(region))?;
                self.c.send(Msg::new(region, 1).i(input.x as i32).i(input.y as i32).i(input.w.ceil() as i32).i(input.h.ceil() as i32))?;
                self.c.send(Msg::new(s.surface, 5).u(region))?;
                self.c.send(Msg::new(region, 0))?;
                s.input = Some(input);
            }
            s.frame = self.c.id();
            self.c.send(Msg::new(s.surface, 3).u(s.frame))?;
            self.c.send(Msg::new(s.surface, 1).u(s.buffers[i].id).i(0).i(0))?;
            self.c.send(Msg::new(s.surface, 2).i(0).i(0).i(s.w as i32).i(s.h as i32))?;
            self.c.send(Msg::new(s.surface, 6))?;
            s.buffers[i].busy = true;
            s.dirty = false;
        }
        Ok(())
    }
}

fn run() -> io::Result<()> {
    let mut c = Conn::connect()?;
    let registry = c.id();
    c.send(Msg::new(1, 1).u(registry))?;
    let sync = c.id();
    c.send(Msg::new(1, 0).u(sync))?;
    let apps = apps::discover("/usr/share/applications");
    let pinned = pinned_apps(&apps);
    let mut a = App_ {
        c, compositor: 0, shm: 0, shell: 0, seat: 0, manager: 0, pointer: 0, touch: 0, registry, sync,
        outputs: Vec::new(), surfaces: Vec::new(), toplevels: Vec::new(), menu: None, focus: 0, touching: None,
        cfg: Config::load(), cfg_time: config_mtime(), apps, pinned, icons: Icons::default(),
        clock: String::new(), status: String::new(), dark: false, children: Vec::new(), ready: false,
    };
    while !a.ready { for (o, op, b) in a.c.read(2000)? { a.event(o, op, &b)?; } }
    if a.compositor == 0 || a.shm == 0 || a.shell == 0 { return Err(io::Error::other("kompositor tidak menyediakan layer-shell")); }
    a.refresh();
    a.rebuild()?;
    let (mut last, mut tick, mut moving) = (Instant::now(), Instant::now(), false);
    loop {
        for (o, op, b) in a.c.read(if moving { 8 } else { 1000 })? { a.event(o, op, &b)?; }
        let dt = if moving { last.elapsed().as_secs_f32().min(0.05) } else { 0.008 };
        last = Instant::now();
        if tick.elapsed() >= Duration::from_secs(1) { tick = Instant::now(); a.refresh(); }
        moving = a.animate(dt)?;
        a.draw()?;
    }
}

fn main() {
    if let Err(e) = run() { eprintln!("dsde-panel: {e}"); std::process::exit(1); }
}
