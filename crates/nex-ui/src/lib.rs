#![forbid(unsafe_code)]

//! `nex-ui`: Adaptadores de Canvas sobre `nex-ui-ir` (ADR-002).
//! - `SoftwareRasterizer`: rasterizador CPU seguro sin WebView ni GPU obligatoria.
//! - `HeadlessSession`: controlador determinista para pruebas de accesibilidad, teclado, IME y B01/B02.
//! - `run_desktop_window`: ventana nativa real de Windows/Linux vía `winit` + `softbuffer`.

pub mod a11y;
pub mod desktop;
pub mod font;
pub mod raster;

use nex_ui_ir::{build_scene, DisplayList, SemanticsTree, Theme, UiNode};

/// Application contract rendered by any NEXARY Canvas backend (headless or native desktop).
pub trait CanvasApp {
    fn title(&self) -> &str;
    fn view(&self) -> UiNode;
    fn on_action(&mut self, action_id: &str);
    fn on_text_input(&mut self, input_id: &str, text: &str);
    fn on_scroll(&mut self, delta_y: f32);
    fn theme(&self) -> Theme {
        Theme::default()
    }
    /// Returns `true` if this app wants periodic background polling (e.g. `--watch` hot reload).
    fn wants_watch_poll(&self) -> bool {
        false
    }
    /// Called periodically when `wants_watch_poll()` is `true`; return `true` to trigger a redraw.
    fn poll_reload(&mut self) -> bool {
        false
    }
}

/// Deterministic headless driver for automated UI, keyboard focus, IME, and accessibility tests.
#[derive(Debug)]
pub struct HeadlessSession<A: CanvasApp> {
    pub app: A,
    pub width: u32,
    pub height: u32,
    pub focused_key: Option<String>,
    pub last_scene: DisplayList,
    pub framebuffer: Vec<u32>,
}

impl<A: CanvasApp> HeadlessSession<A> {
    pub fn new(app: A, width: u32, height: u32) -> Self {
        let mut s = Self {
            app,
            width,
            height,
            focused_key: None,
            last_scene: DisplayList::default(),
            framebuffer: vec![0; (width as usize) * (height as usize)],
        };
        s.render_frame();
        s
    }

    pub fn render_frame(&mut self) -> &DisplayList {
        let tree = self.app.view();
        let theme = self.app.theme();
        self.last_scene = build_scene(
            &tree,
            self.width as f32,
            self.height as f32,
            &theme,
            self.focused_key.as_deref(),
        );
        raster::rasterize(
            &self.last_scene,
            self.width as usize,
            self.height as usize,
            &mut self.framebuffer,
        );
        &self.last_scene
    }

    pub fn semantics(&self) -> &SemanticsTree {
        &self.last_scene.semantics
    }

    /// Exports the live `SemanticsTree` as a native OS `accesskit::TreeUpdate` (NX-016).
    pub fn accesskit_tree(&self) -> accesskit::TreeUpdate {
        a11y::build_tree_update(self.app.title(), &self.last_scene.semantics)
    }

    /// Keyboard Tab focus traversal (WCAG 2.2 keyboard navigation).
    pub fn focus_next(&mut self) -> Option<String> {
        let keys = self.last_scene.semantics.focusable_keys();
        if keys.is_empty() {
            self.focused_key = None;
            return None;
        }
        let next_idx = match &self.focused_key {
            Some(cur) => keys
                .iter()
                .position(|k| k == cur)
                .map(|i| (i + 1) % keys.len())
                .unwrap_or(0),
            None => 0,
        };
        self.focused_key = Some(keys[next_idx].clone());
        self.render_frame();
        self.focused_key.clone()
    }

    /// Keyboard Shift+Tab reverse focus traversal.
    pub fn focus_prev(&mut self) -> Option<String> {
        let keys = self.last_scene.semantics.focusable_keys();
        if keys.is_empty() {
            self.focused_key = None;
            return None;
        }
        let prev_idx = match &self.focused_key {
            Some(cur) => keys
                .iter()
                .position(|k| k == cur)
                .map(|i| if i == 0 { keys.len() - 1 } else { i - 1 })
                .unwrap_or(0),
            None => keys.len() - 1,
        };
        self.focused_key = Some(keys[prev_idx].clone());
        self.render_frame();
        self.focused_key.clone()
    }

    /// Keyboard Enter/Space activation on currently focused element.
    pub fn activate_focused(&mut self) -> bool {
        let Some(key) = self.focused_key.clone() else {
            return false;
        };
        let action = self
            .last_scene
            .hit_regions
            .iter()
            .find(|r| r.key == key)
            .and_then(|r| r.action_id.clone());
        if let Some(act) = action {
            self.app.on_action(&act);
            self.render_frame();
            return true;
        }
        false
    }

    /// Simulates mouse click at logical coordinates.
    pub fn click_at(&mut self, x: f32, y: f32) -> bool {
        let hit = self.last_scene.hit_test(x, y).cloned();
        if let Some(region) = hit {
            if region.focusable {
                self.focused_key = Some(region.key.clone());
            }
            if let Some(act) = region.action_id {
                self.app.on_action(&act);
            }
            self.render_frame();
            return true;
        }
        false
    }

    /// Simulates IME / UTF-8 text entry into the focused TextInput.
    pub fn type_text(&mut self, text: &str) -> bool {
        let Some(key) = self.focused_key.clone() else {
            return false;
        };
        let input_id = self
            .last_scene
            .hit_regions
            .iter()
            .find(|r| r.key == key)
            .and_then(|r| r.input_id.clone());
        if let Some(id) = input_id {
            self.app.on_text_input(&id, text);
            self.render_frame();
            return true;
        }
        false
    }

    pub fn scroll(&mut self, delta_y: f32) {
        self.app.on_scroll(delta_y);
        self.render_frame();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_ui_ir::UiNodeKind;

    struct DemoCounter {
        count: i64,
        note: String,
    }

    impl CanvasApp for DemoCounter {
        fn title(&self) -> &str {
            "Demo Counter"
        }
        fn view(&self) -> UiNode {
            UiNode {
                key: "root".to_string(),
                kind: UiNodeKind::Column {
                    gap: 8.0,
                    padding: 16.0,
                    children: vec![
                        UiNode {
                            key: "title".to_string(),
                            kind: UiNodeKind::Heading {
                                text: format!("Count: {}", self.count),
                            },
                        },
                        UiNode {
                            key: "inc_btn".to_string(),
                            kind: UiNodeKind::Button {
                                label: "Increment".to_string(),
                                action_id: "inc".to_string(),
                                enabled: true,
                            },
                        },
                        UiNode {
                            key: "note_input".to_string(),
                            kind: UiNodeKind::TextInput {
                                label: "Nota".to_string(),
                                value: self.note.clone(),
                                placeholder: "Escribe...".to_string(),
                                input_id: "note".to_string(),
                            },
                        },
                    ],
                },
            }
        }
        fn on_action(&mut self, action_id: &str) {
            if action_id == "inc" {
                self.count += 1;
            }
        }
        fn on_text_input(&mut self, input_id: &str, text: &str) {
            if input_id == "note" {
                self.note.push_str(text);
            }
        }
        fn on_scroll(&mut self, _delta_y: f32) {}
    }

    #[test]
    fn keyboard_a11y_and_ime_flow() {
        let mut session = HeadlessSession::new(
            DemoCounter {
                count: 0,
                note: String::new(),
            },
            640,
            480,
        );
        assert_eq!(session.focus_next().as_deref(), Some("inc_btn"));
        assert!(session.activate_focused());
        assert_eq!(session.app.count, 1);

        assert_eq!(session.focus_next().as_deref(), Some("note_input"));
        assert!(session.type_text("Hola ñ"));
        assert_eq!(session.app.note, "Hola ñ");
        assert!(session.framebuffer.iter().any(|&px| px != 0));
    }
}
