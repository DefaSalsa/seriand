//! Server `wlr-foreign-toplevel-management`: memberi panel daftar jendela dan menerima klik (aktifkan, minimize, tutup).
use crate::native::State;
use crate::taskbar::{diff, Change, Info};
use crate::wm::WindowId;
use smithay::{
    reexports::{
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
            zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
        },
        wayland_server::{backend::ClientId, Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
    },
    wayland::{compositor::with_states, shell::xdg::XdgToplevelSurfaceData},
};

/// Satu panel yang berlangganan: apa yang sudah dikirim dan objek handle-nya.
struct Sub { manager: Manager, sent: Vec<Info>, handles: Vec<(WindowId, Handle)> }

#[derive(Default)]
pub struct Foreign { subs: Vec<Sub> }

pub fn init(dh: &DisplayHandle) { dh.create_global::<State, Manager, ()>(3, ()); }

fn snapshot(state: &State) -> Vec<Info> {
    let focused = state.wm.focused();
    state.wm.task_list().into_iter().filter_map(|(id, maximized, minimized)| {
        let w = state.win(id)?;
        let (title, app_id) = if let Some(t) = w.toplevel() {
            with_states(t.wl_surface(), |s| s.data_map.get::<XdgToplevelSurfaceData>()
                .and_then(|d| d.lock().ok().map(|a| (a.title.clone().unwrap_or_default(), a.app_id.clone().unwrap_or_default()))))
                .unwrap_or_default()
        } else if let Some(x) = w.x11_surface() { (x.title(), x.class()) } else { Default::default() };
        Some(Info { id, title, app_id, maximized, minimized, activated: focused == Some(id) })
    }).collect()
}

/// Kirim perubahan ke semua pelanggan. Dipanggil tiap selesai frame; tanpa pelanggan tak melakukan apa-apa.
pub fn sync(state: &mut State) {
    if state.foreign.subs.is_empty() { return; }
    let now = snapshot(state);
    let dh = state.dh.clone();
    for sub in &mut state.foreign.subs {
        if !sub.manager.is_alive() { continue; }
        for change in diff(&sub.sent, &now) {
            match change {
                Change::New(i) => {
                    let Some(client) = sub.manager.client() else { continue };
                    let Ok(h) = client.create_resource::<Handle, WindowId, State>(&dh, sub.manager.version(), i.id) else { continue };
                    sub.manager.toplevel(&h);
                    h.title(i.title.clone());
                    h.app_id(i.app_id.clone());
                    h.state(i.state_bytes());
                    h.done();
                    sub.handles.push((i.id, h));
                }
                Change::Update { info, title, app_id, state: st } => {
                    let Some((_, h)) = sub.handles.iter().find(|(id, _)| *id == info.id) else { continue };
                    if title { h.title(info.title.clone()); }
                    if app_id { h.app_id(info.app_id.clone()); }
                    if st { h.state(info.state_bytes()); }
                    h.done();
                }
                Change::Closed(id) => {
                    if let Some((_, h)) = sub.handles.iter().find(|(i, _)| *i == id) { h.closed(); }
                    sub.handles.retain(|(i, _)| *i != id);
                }
            }
        }
        sub.sent = now.clone();
    }
    state.foreign.subs.retain(|s| s.manager.is_alive());
}

impl GlobalDispatch<Manager, ()> for State {
    fn bind(state: &mut Self, _: &DisplayHandle, _: &Client, resource: New<Manager>, _: &(), init: &mut DataInit<'_, Self>) {
        let manager = init.init(resource, ());
        state.foreign.subs.push(Sub { manager, sent: Vec::new(), handles: Vec::new() });
        state.redraw = true; // daftar awal dikirim pada frame berikutnya
    }
}

impl Dispatch<Manager, ()> for State {
    fn request(state: &mut Self, _: &Client, resource: &Manager, request: manager::Request, _: &(), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        if let manager::Request::Stop = request {
            resource.finished();
            state.foreign.subs.retain(|s| s.manager != *resource);
        }
    }
    fn destroyed(state: &mut Self, _: ClientId, resource: &Manager, _: &()) {
        state.foreign.subs.retain(|s| s.manager != *resource);
    }
}

impl Dispatch<Handle, WindowId> for State {
    fn request(state: &mut Self, _: &Client, _: &Handle, request: handle::Request, id: &WindowId, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        let id = *id;
        if state.win(id).is_none() { return; } // jendela sudah ditutup
        match request {
            handle::Request::Activate { .. } => state.wm.activate(id),
            handle::Request::SetMinimized => state.wm.set_minimized(id, true),
            handle::Request::UnsetMinimized => state.wm.set_minimized(id, false),
            handle::Request::SetMaximized => { if !state.wm.is_maximized(id) { state.wm.toggle_maximize(id); } }
            handle::Request::UnsetMaximized => { if state.wm.is_maximized(id) { state.wm.toggle_maximize(id); } }
            handle::Request::Close => {
                if let Some(w) = state.win(id) {
                    if let Some(t) = w.toplevel() { t.send_close(); } else if let Some(x) = w.x11_surface() { let _ = x.close(); }
                }
            }
            _ => return,
        }
        state.sync_focus();
        state.redraw = true;
    }
}
