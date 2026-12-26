#![forbid(unsafe_code)]

//! Native Windows/Linux desktop window runner using `winit` + `softbuffer` (zero WebView).

use crate::{raster, CanvasApp};
use nex_ui_ir::{build_scene, DisplayList};
use softbuffer::{Context, Surface};
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowAttributes, WindowId};

pub fn run_desktop_window<A: CanvasApp + 'static>(
    app: A,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let mut runner = DesktopRunner {
        app,
        initial_width: width,
        initial_height: height,
        window: None,
        surface: None,
        cursor: (0.0, 0.0),
        focused_key: None,
        last_scene: DisplayList::default(),
    };
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())
}

struct DesktopRunner<A: CanvasApp> {
    app: A,
    initial_width: u32,
    initial_height: u32,
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    cursor: (f32, f32),
    focused_key: Option<String>,
    last_scene: DisplayList,
}

impl<A: CanvasApp> DesktopRunner<A> {
    fn redraw(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let Some(surface) = &mut self.surface else {
            return;
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let tree = self.app.view();
        let theme = self.app.theme();
        self.last_scene = build_scene(
            &tree,
            size.width as f32,
            size.height as f32,
            &theme,
            self.focused_key.as_deref(),
        );
        if let Ok(mut buf) = surface.buffer_mut() {
            raster::rasterize(
                &self.last_scene,
                size.width as usize,
                size.height as usize,
                &mut buf,
            );
            let _ = buf.present();
        }
    }

    fn focus_next(&mut self) {
        let keys = self.last_scene.semantics.focusable_keys();
        if keys.is_empty() {
            self.focused_key = None;
            return;
        }
        let next = match &self.focused_key {
            Some(cur) => keys
                .iter()
                .position(|k| k == cur)
                .map(|i| (i + 1) % keys.len())
                .unwrap_or(0),
            None => 0,
        };
        self.focused_key = Some(keys[next].clone());
    }
}

impl<A: CanvasApp> ApplicationHandler for DesktopRunner<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = WindowAttributes::default()
                .with_title(self.app.title())
                .with_inner_size(LogicalSize::new(self.initial_width, self.initial_height));
            if let Ok(win) = event_loop.create_window(attrs) {
                let win = Rc::new(win);
                if let Ok(ctx) = Context::new(Rc::clone(&win)) {
                    if let Ok(surf) = Surface::new(&ctx, Rc::clone(&win)) {
                        self.surface = Some(surf);
                    }
                }
                win.request_redraw();
                self.window = Some(win);
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(_) => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(region) = self
                    .last_scene
                    .hit_test(self.cursor.0, self.cursor.1)
                    .cloned()
                {
                    if region.focusable {
                        self.focused_key = Some(region.key);
                    }
                    if let Some(act) = region.action_id {
                        self.app.on_action(&act);
                    }
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 36.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y as f32,
                };
                self.app.on_scroll(dy);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                match event.logical_key {
                    Key::Named(NamedKey::Tab) => self.focus_next(),
                    Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                        if let Some(key) = self.focused_key.clone() {
                            if let Some(act) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.action_id.clone())
                            {
                                self.app.on_action(&act);
                            }
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) => self.app.on_scroll(28.0),
                    Key::Named(NamedKey::ArrowUp) => self.app.on_scroll(-28.0),
                    Key::Named(NamedKey::Backspace) => {
                        if let Some(key) = self.focused_key.clone() {
                            if let Some(id) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.input_id.clone())
                            {
                                self.app.on_text_input(&id, "\x08");
                            }
                        }
                    }
                    Key::Character(ref ch) => {
                        if let Some(key) = self.focused_key.clone() {
                            if let Some(id) = self
                                .last_scene
                                .hit_regions
                                .iter()
                                .find(|r| r.key == key)
                                .and_then(|r| r.input_id.clone())
                            {
                                self.app.on_text_input(&id, ch.as_str());
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}
