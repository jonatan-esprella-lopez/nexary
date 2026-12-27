#![forbid(unsafe_code)]

//! NEXARY Reference App #2: Offline-first Inventory backed by parameterized SQLite (`nex-core`),
//! Shield capability broker (`nex-shield`), and Canvas virtualized UI (`nex-ui`).
//!
//! Run interactively: `cargo run -p nexary-app-inventory`
//!
//! Run headless verification: `cargo run -p nexary-app-inventory -- --headless-test`

use nex_core::storage::{InventoryItem, InventoryStore};
use nex_platform::{LifecycleEvent, LifecycleMachine};
use nex_shield::{AppManifest, CapabilityBroker};
use nex_ui::{desktop::run_desktop_window, CanvasApp, HeadlessSession};
use nex_ui_ir::{virtual_window, UiNode, UiNodeKind, VirtualRow};

const MANIFEST_JSON: &str = include_str!("../manifest.json");

struct InventoryApp {
    store: InventoryStore,
    query: String,
    items_cache: Vec<InventoryItem>,
    scroll: f32,
    status: String,
    next_sku_seq: i64,
}

impl InventoryApp {
    fn new() -> Result<Self, String> {
        let mut store = InventoryStore::open_in_memory().map_err(|e| e.to_string())?;
        let seed = vec![
            (
                "SKU-0001".to_string(),
                "Laptop Workstation 16".to_string(),
                14,
                149_900,
            ),
            (
                "SKU-0002".to_string(),
                "Teclado Mecanico ISO".to_string(),
                42,
                8_900,
            ),
            (
                "SKU-0003".to_string(),
                "Monitor 4K IPS 27".to_string(),
                9,
                42_500,
            ),
            (
                "SKU-0004".to_string(),
                "Dock USB-C Thunderbolt".to_string(),
                27,
                19_900,
            ),
        ];
        let _ = store.insert_batch(&seed);
        let mut app = Self {
            store,
            query: String::new(),
            items_cache: Vec::new(),
            scroll: 0.0,
            status: "OFFLINE SQLITE OK".to_string(),
            next_sku_seq: 5,
        };
        app.refresh();
        Ok(app)
    }

    fn refresh(&mut self) {
        match self.store.search_paginated(&self.query, 500, 0) {
            Ok(rows) => self.items_cache = rows,
            Err(e) => self.status = format!("ERROR: {e}"),
        }
    }
}

impl CanvasApp for InventoryApp {
    fn title(&self) -> &str {
        "NEXARY Inventory (Offline SQLite)"
    }

    fn view(&self) -> UiNode {
        let total = self.items_cache.len();
        let (start, end) = virtual_window(total, 30.0, self.scroll, 320.0, 2);
        let rows: Vec<VirtualRow> = self.items_cache[start..end]
            .iter()
            .map(|it| VirtualRow {
                key: format!("sku-{}", it.sku),
                primary_text: format!("{} | {}", it.sku, it.name),
                secondary_text: format!(
                    "QTY: {} | ${}.{:02}",
                    it.quantity,
                    it.unit_cents / 100,
                    it.unit_cents % 100
                ),
                action_id: Some(format!("inc:{}", it.sku)),
            })
            .collect();

        UiNode {
            key: "root".to_string(),
            kind: UiNodeKind::Column {
                gap: 10.0,
                padding: 16.0,
                children: vec![
                    UiNode {
                        key: "hdr".to_string(),
                        kind: UiNodeKind::Heading {
                            text: format!("INVENTORY ({} ITEMS)", total),
                        },
                    },
                    UiNode {
                        key: "status".to_string(),
                        kind: UiNodeKind::Text {
                            text: self.status.clone(),
                            muted: true,
                        },
                    },
                    UiNode {
                        key: "toolbar".to_string(),
                        kind: UiNodeKind::Row {
                            gap: 8.0,
                            children: vec![
                                UiNode {
                                    key: "search_input".to_string(),
                                    kind: UiNodeKind::TextInput {
                                        label: "Buscar SKU o nombre".to_string(),
                                        value: self.query.clone(),
                                        placeholder: "BUSCAR SKU O PRODUCTO...".to_string(),
                                        input_id: "search".to_string(),
                                    },
                                },
                                UiNode {
                                    key: "btn_add".to_string(),
                                    kind: UiNodeKind::Button {
                                        label: "+ NUEVO ITEM".to_string(),
                                        action_id: "add".to_string(),
                                        enabled: true,
                                    },
                                },
                            ],
                        },
                    },
                    UiNode {
                        key: "inv_list".to_string(),
                        kind: UiNodeKind::VirtualList {
                            label: "Inventario SQLite".to_string(),
                            total_items: total,
                            row_height: 30.0,
                            scroll_offset: self.scroll,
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
        if action_id == "add" {
            let sku = format!("SKU-{:04}", self.next_sku_seq);
            let name = format!("Componente Serie {}", self.next_sku_seq);
            self.next_sku_seq += 1;
            match self.store.insert_item(&sku, &name, 10, 12_500) {
                Ok(_) => {
                    self.status = format!("AGREGADO {sku}");
                    self.refresh();
                }
                Err(e) => self.status = format!("ERROR: {e}"),
            }
        } else if let Some(sku) = action_id.strip_prefix("inc:") {
            match self.store.update_quantity(sku, 1) {
                Ok(qty) => {
                    self.status = format!("{sku} STOCK={qty}");
                    self.refresh();
                }
                Err(e) => self.status = format!("ERROR: {e}"),
            }
        }
    }

    fn on_text_input(&mut self, input_id: &str, text: &str) {
        if input_id == "search" {
            if text == "\x08" {
                self.query.pop();
            } else {
                self.query.push_str(text);
            }
            self.refresh();
        }
    }

    fn on_scroll(&mut self, delta_y: f32) {
        self.scroll = (self.scroll + delta_y).max(0.0);
    }
}

fn main() {
    let manifest = AppManifest::parse_json(MANIFEST_JSON).unwrap_or_else(|e| {
        eprintln!("manifest error: {e}");
        std::process::exit(1);
    });
    let broker = CapabilityBroker::new(manifest).unwrap_or_else(|e| {
        eprintln!("broker error: {e}");
        std::process::exit(1);
    });
    // Enforce deny-by-default camera policy
    if broker.check_camera().is_ok() {
        eprintln!("unexpected camera permission granted");
        std::process::exit(1);
    }
    let mut lifecycle = LifecycleMachine::default();
    let _ = lifecycle.apply(LifecycleEvent::Start);
    let _ = lifecycle.apply(LifecycleEvent::Resume);

    let app = InventoryApp::new().unwrap_or_else(|e| {
        eprintln!("storage init error: {e}");
        std::process::exit(1);
    });

    let headless = std::env::args().any(|a| a == "--headless-test");
    if headless {
        let mut session = HeadlessSession::new(app, 860, 600);
        session.app.on_action("add");
        session.app.on_action("inc:SKU-0001");
        session.render_frame();
        let count = session.app.store.count().unwrap_or(0);
        if count != 5 {
            eprintln!("expected 5 items, got {count}");
            std::process::exit(1);
        }
        println!(
            "inventory headless OK: count={}, status={}",
            session.app.items_cache.len(),
            session.app.status
        );
        return;
    }

    let use_gpu = std::env::args().any(|a| a == "--gpu");
    if use_gpu {
        if let Err(e) = nex_gpu::surface::run_gpu_window(app, 900, 620) {
            eprintln!("GPU swapchain no disponible ({e}); usando fallback CPU");
            if let Ok(fallback) = InventoryApp::new() {
                if let Err(cpu_err) = run_desktop_window(fallback, 900, 620) {
                    eprintln!("Error abriendo ventana nativa: {cpu_err}");
                }
            }
        }
        return;
    }

    if let Err(e) = run_desktop_window(app, 900, 620) {
        eprintln!("Error abriendo ventana nativa: {e}");
    }
}
