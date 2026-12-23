//! Backend demo: menjalankan logika DSWM di dalam jendela winit (kompositor bersarang) memakai smithay 0.7.
//! Belum ada klien Wayland sungguhan: jendela yang tampil adalah persegi berwarna yang dikelola `WindowManager`,
//! sehingga animasi buka/tutup, wobbly, workspace, dan pintasan bisa dicoba secara visual.
//!
//! Jalankan: cargo run -p dswm --features backend -- --winit-demo
//!   Super+N buka jendela | drag dengan Alt/Super | Super+Q tutup | Super+Up/Down maximize/restore
//!   Super+1..9 workspace | Alt+Tab ganti jendela
//!
//! Bagian yang paling mungkin butuh penyesuaian kecil bila kompilasi gagal (API berubah antar rilis):
//!   Color32F::new, Keycode::raw(), Renderer::render(...), Frame::draw_solid(...).
use crate::input::*;
use crate::wm::*;
use seriand_core::Config;
use smithay::backend::input::{
    AbsolutePositionEvent, ButtonState, InputEvent as SmInput, KeyState, KeyboardKeyEvent, PointerButtonEvent,
};
use smithay::backend::renderer::{gles::GlesRenderer, Color32F, Frame, Renderer};
use smithay::backend::winit::{self, WinitEvent};
use smithay::utils::{Rectangle, Transform};
use std::time::{Duration, Instant};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const KEY_N: u32 = 49;

fn bbox(q: &[[f32; 2]; 4]) -> (f32, f32, f32, f32) {
    let xs = q.iter().map(|c| c[0]);
    let ys = q.iter().map(|c| c[1]);
    (xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min),
     xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max))
}

fn color_for(id: u64) -> (f32, f32, f32) {
    let h = |m: u64| 0.35 + 0.55 * ((id.wrapping_mul(m) % 100) as f32 / 100.0);
    (h(37), h(53), h(71))
}

pub fn run(cfg: Config) -> Result<(), Box<dyn std::error::Error>> {
    let (mut backend, mut events) = winit::init::<GlesRenderer>()?;
    let size = backend.window_size();
    let mut wm = WindowManager::new(cfg, Rect { x: 0.0, y: 0.0, w: size.w as f32, h: size.h as f32 });
    let mut input = InputState::new(0.0);
    let mut mods = Mods::default();
    let (mut running, mut opened) = (true, 0u32);
    let mut last = Instant::now();

    while running {
        let sz = backend.window_size();
        let _ = events.dispatch_new_events(|ev| match ev {
            WinitEvent::CloseRequested => running = false,
            WinitEvent::Resized { size, .. } => {
                wm.set_monitors(vec![Monitor::single(Rect { x: 0.0, y: 0.0, w: size.w as f32, h: size.h as f32 })]);
            }
            WinitEvent::Input(SmInput::PointerMotionAbsolute { event }) => {
                let (x, y) = (event.x_transformed(sz.w) as f32, event.y_transformed(sz.h) as f32);
                input.handle(&mut wm, InputEvent::PointerMotion { x, y });
            }
            WinitEvent::Input(SmInput::PointerButton { event }) => {
                let button = match event.button_code() { BTN_LEFT => MouseButton::Left, BTN_RIGHT => MouseButton::Right, _ => MouseButton::Middle };
                input.handle(&mut wm, InputEvent::Button { button, pressed: event.state() == ButtonState::Pressed });
            }
            WinitEvent::Input(SmInput::Keyboard { event }) => {
                let code = event.key_code().raw().saturating_sub(8); // xkb keycode = evdev + 8
                let pressed = event.state() == KeyState::Pressed;
                if apply_modifier(code, pressed, &mut mods) {
                    input.handle(&mut wm, InputEvent::ModsChanged(mods));
                } else if pressed && mods.logo && code == KEY_N {
                    let off = (opened % 8) as f32 * 36.0;
                    wm.open(Rect { x: 80.0 + off, y: 80.0 + off, w: 360.0, h: 240.0 });
                    opened += 1;
                } else {
                    input.handle(&mut wm, InputEvent::Key { key: evdev_key(code), pressed });
                }
            }
            _ => {}
        });

        let now = Instant::now();
        let dt = (now - last).as_secs_f32().min(0.05);
        last = now;
        wm.tick(dt);

        let size = backend.window_size();
        let full = Rectangle::from_size(size);
        {
            let (renderer, mut fb) = backend.bind()?;
            let mut frame = renderer.render(&mut fb, size, Transform::Normal)?;
            frame.clear(Color32F::new(0.10, 0.11, 0.13, 1.0), &[full])?;
            for v in wm.visuals() {
                let (x0, y0, x1, y1) = bbox(&v.quad);
                let dst = Rectangle::new((x0 as i32, y0 as i32).into(), (((x1 - x0) as i32).max(1), ((y1 - y0) as i32).max(1)).into());
                let (r, g, b) = color_for(v.id.0);
                let a = v.opacity.clamp(0.0, 1.0);
                // warna premultiplied alpha
                frame.draw_solid(dst, &[Rectangle::from_size(dst.size)], Color32F::new(r * a, g * a, b * a, a))?;
            }
            let _ = frame.finish()?;
        }
        backend.submit(Some(&[full]))?;
        std::thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
