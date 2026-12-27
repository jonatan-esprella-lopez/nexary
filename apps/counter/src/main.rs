#![forbid(unsafe_code)]

//! NEXARY Reference App #1: Counter + 100k Virtualized List + Keyboard/A11y/RTL/High-Contrast.
//!
//! Run interactively on Windows/Linux: `cargo run -p nexary-app-counter`
//!
//! Run deterministic CI verification: `cargo run -p nexary-app-counter -- --headless-test`

use nex_core::AppModel;
use nex_platform::{LifecycleEvent, LifecycleMachine};
use nex_shield::{AppManifest, CapabilityBroker};
use nex_ui::{desktop::run_desktop_window, CanvasApp, HeadlessSession};
use nex_ui_ir::{virtual_window, TextDirection, Theme, UiNode, UiNodeKind, VirtualRow};

const MANIFEST_JSON: &str = include_str!("../manifest.json");

#[derive(Debug, Clone)]
struct CounterState {
    count: i64,
    note: String,
    scroll: f32,
    high_contrast: bool,
    rtl: bool,
    total_events: usize,
}

#[derive(Debug, Clone)]
enum CounterAction {
    Increment,
    Decrement,
    Reset,
    ToggleContrast,
    ToggleRtl,
    AppendNote(String),
    Scroll(f32),
}

struct CounterModel;

impl AppModel for CounterModel {
    type State = CounterState;
    type Action = CounterAction;
    type Command = ();

    fn init() -> Self::State {
        CounterState {
            count: 0,
            note: String::new(),
            scroll: 0.0,
            high_contrast: false,
            rtl: false,
            total_events: 100_000,
        }
    }

    fn update(state: &Self::State, action: Self::Action) -> (Self::State, Vec<Self::Command>) {
        let mut next = state.clone();
        match action {
            CounterAction::Increment => next.count = next.count.saturating_add(1),
            CounterAction::Decrement => next.count = next.count.saturating_sub(1),
            CounterAction::Reset => next.count = 0,
            CounterAction::ToggleContrast => next.high_contrast = !next.high_contrast,
            CounterAction::ToggleRtl => next.rtl = !next.rtl,
            CounterAction::AppendNote(s) => {
                if s == "\x08" {
                    next.note.pop();
                } else {
                    next.note.push_str(&s);
                }
            }
            CounterAction::Scroll(dy) => {
                let max_scroll = (next.total_events as f32) * 28.0;
                next.scroll = (next.scroll + dy).clamp(0.0, max_scroll);
            }
        }
        (next, Vec::new())
    }
}

struct CounterCanvasApp {
    state: CounterState,
}

impl CounterCanvasApp {
    fn new() -> Self {
        Self {
            state: CounterModel::init(),
        }
    }
}

impl CanvasApp for CounterCanvasApp {
    fn title(&self) -> &str {
        "NEXARY Counter + 100k Virtual List"
    }

    fn theme(&self) -> Theme {
        let mut t = if self.state.high_contrast {
            Theme::high_contrast()
        } else {
            Theme::default()
        };
        t.direction = if self.state.rtl {
            TextDirection::Rtl
        } else {
            TextDirection::Ltr
        };
        t
    }

    fn view(&self) -> UiNode {
        let (start, end) =
            virtual_window(self.state.total_events, 28.0, self.state.scroll, 320.0, 2);
        let rows: Vec<VirtualRow> = (start..end)
            .map(|i| VirtualRow {
                key: format!("evt-{i}"),
                primary_text: format!("Event #{i:06} | count={}", self.state.count),
                secondary_text: format!("delta={}", (i as i64) + self.state.count),
                action_id: Some("inc".to_string()),
            })
            .collect();

        UiNode {
            key: "root".to_string(),
            kind: UiNodeKind::Column {
                gap: 10.0,
                padding: 16.0,
                children: vec![
                    UiNode {
                        key: "heading".to_string(),
                        kind: UiNodeKind::Heading {
                            text: format!("NEXARY COUNTER: {}", self.state.count),
                        },
                    },
                    UiNode {
                        key: "subtitle".to_string(),
                        kind: UiNodeKind::Text {
                            text: "TAB=FOCO | ENTER=ACTIVAR | FLECHAS=SCROLL | SIN WEBVIEW"
                                .to_string(),
                            muted: true,
                        },
                    },
                    UiNode {
                        key: "controls".to_string(),
                        kind: UiNodeKind::Row {
                            gap: 8.0,
                            children: vec![
                                UiNode {
                                    key: "btn_inc".to_string(),
                                    kind: UiNodeKind::Button {
                                        label: "+1 INC".to_string(),
                                        action_id: "inc".to_string(),
                                        enabled: true,
                                    },
                                },
                                UiNode {
                                    key: "btn_dec".to_string(),
                                    kind: UiNodeKind::Button {
                                        label: "-1 DEC".to_string(),
                                        action_id: "dec".to_string(),
                                        enabled: true,
                                    },
                                },
                                UiNode {
                                    key: "btn_reset".to_string(),
                                    kind: UiNodeKind::Button {
                                        label: "RESET".to_string(),
                                        action_id: "reset".to_string(),
                                        enabled: true,
                                    },
                                },
                                UiNode {
                                    key: "btn_contrast".to_string(),
                                    kind: UiNodeKind::Button {
                                        label: "CONTRAST".to_string(),
                                        action_id: "contrast".to_string(),
                                        enabled: true,
                                    },
                                },
                                UiNode {
                                    key: "btn_rtl".to_string(),
                                    kind: UiNodeKind::Button {
                                        label: "RTL".to_string(),
                                        action_id: "rtl".to_string(),
                                        enabled: true,
                                    },
                                },
                            ],
                        },
                    },
                    UiNode {
                        key: "note_input".to_string(),
                        kind: UiNodeKind::TextInput {
                            label: "Nota".to_string(),
                            value: self.state.note.clone(),
                            placeholder: "ESCRIBE UNA NOTA...".to_string(),
                            input_id: "note".to_string(),
                        },
                    },
                    UiNode {
                        key: "virtual_list".to_string(),
                        kind: UiNodeKind::VirtualList {
                            label: "Log Virtualizado".to_string(),
                            total_items: self.state.total_events,
                            row_height: 28.0,
                            scroll_offset: self.state.scroll,
                            viewport_height: 320.0,
                            visible_start: start,
                            visible_rows: rows,
                        },
                    },
                ],
            },
        }
    }

    fn on_action(&mut self, action_id: &str) {
        let act = match action_id {
            "inc" => CounterAction::Increment,
            "dec" => CounterAction::Decrement,
            "reset" => CounterAction::Reset,
            "contrast" => CounterAction::ToggleContrast,
            "rtl" => CounterAction::ToggleRtl,
            _ => return,
        };
        let (next, _) = CounterModel::update(&self.state, act);
        self.state = next;
    }

    fn on_text_input(&mut self, input_id: &str, text: &str) {
        if input_id == "note" {
            let (next, _) =
                CounterModel::update(&self.state, CounterAction::AppendNote(text.to_string()));
            self.state = next;
        }
    }

    fn on_scroll(&mut self, delta_y: f32) {
        let (next, _) = CounterModel::update(&self.state, CounterAction::Scroll(delta_y));
        self.state = next;
    }
}

fn main() {
    let manifest = AppManifest::parse_json(MANIFEST_JSON).unwrap_or_else(|e| {
        eprintln!("manifest error: {e}");
        std::process::exit(1);
    });
    let _broker = CapabilityBroker::new(manifest).unwrap_or_else(|e| {
        eprintln!("broker error: {e}");
        std::process::exit(1);
    });
    let mut lifecycle = LifecycleMachine::default();
    let _ = lifecycle.apply(LifecycleEvent::Start);
    let _ = lifecycle.apply(LifecycleEvent::Resume);

    let headless = std::env::args().any(|a| a == "--headless-test");
    if headless {
        let mut session = HeadlessSession::new(CounterCanvasApp::new(), 800, 600);
        session.focus_next();
        session.activate_focused();
        session.activate_focused();
        session.scroll(1400.0);
        assert_eq!(session.app.state.count, 2);
        assert!(session.last_scene.materialized_nodes < 40);
        println!(
            "counter headless OK: count={}, materialized_nodes={}, semantic_nodes={}",
            session.app.state.count,
            session.last_scene.materialized_nodes,
            session.semantics().nodes.len()
        );
        return;
    }

    let use_gpu = std::env::args().any(|a| a == "--gpu");
    if use_gpu {
        if let Err(e) = nex_gpu::surface::run_gpu_window(CounterCanvasApp::new(), 860, 620) {
            eprintln!("GPU swapchain no disponible ({e}); usando fallback CPU softbuffer");
            if let Err(cpu_err) = run_desktop_window(CounterCanvasApp::new(), 860, 620) {
                eprintln!("Error abriendo ventana nativa: {cpu_err}");
            }
        }
        return;
    }

    if let Err(e) = run_desktop_window(CounterCanvasApp::new(), 860, 620) {
        eprintln!("Error abriendo ventana nativa: {e}");
    }
}
