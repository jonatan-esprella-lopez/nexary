#![forbid(unsafe_code)]

//! End-to-end AOT verification binary: compiles real `.nex` apps (`task_state.nex`,
//! `release_checklist.nex`, `reactive_counter.nex`) directly into native Rust `CanvasApp`
//! modules at build time with zero interpreter involvement.

use nex_ui::{desktop::run_desktop_window, CanvasApp, HeadlessSession};

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod task_monitor {
    include!(concat!(env!("OUT_DIR"), "/task_monitor.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod release_checklist {
    include!(concat!(env!("OUT_DIR"), "/release_checklist.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod reactive_counter {
    include!(concat!(env!("OUT_DIR"), "/reactive_counter.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod todo_board {
    include!(concat!(env!("OUT_DIR"), "/todo_board.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod persistent_counter {
    include!(concat!(env!("OUT_DIR"), "/persistent_counter.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod system_monitor {
    include!(concat!(env!("OUT_DIR"), "/system_monitor.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod incident_board {
    include!(concat!(env!("OUT_DIR"), "/incident_board.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod control_panel {
    include!(concat!(env!("OUT_DIR"), "/control_panel.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod fleet_monitor {
    include!(concat!(env!("OUT_DIR"), "/fleet_monitor.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod log_explorer {
    include!(concat!(env!("OUT_DIR"), "/log_explorer.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod incident_console {
    include!(concat!(env!("OUT_DIR"), "/incident_console.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod telemetry_studio {
    include!(concat!(env!("OUT_DIR"), "/telemetry_studio.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod audit_viewer {
    include!(concat!(env!("OUT_DIR"), "/audit_viewer.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod release_gate {
    include!(concat!(env!("OUT_DIR"), "/release_gate.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod deploy_orchestrator {
    include!(concat!(env!("OUT_DIR"), "/deploy_orchestrator.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod package_registry {
    include!(concat!(env!("OUT_DIR"), "/package_registry.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod ci_pipeline {
    include!(concat!(env!("OUT_DIR"), "/ci_pipeline.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod metrics_workbench {
    include!(concat!(env!("OUT_DIR"), "/metrics_workbench.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod network_profiler {
    include!(concat!(env!("OUT_DIR"), "/network_profiler.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod cluster_cockpit {
    include!(concat!(env!("OUT_DIR"), "/cluster_cockpit.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod release_timeline {
    include!(concat!(env!("OUT_DIR"), "/release_timeline.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod cost_analyzer {
    include!(concat!(env!("OUT_DIR"), "/cost_analyzer.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod slo_observer {
    include!(concat!(env!("OUT_DIR"), "/slo_observer.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod config_diff_studio {
    include!(concat!(env!("OUT_DIR"), "/config_diff_studio.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod trace_profiler {
    include!(concat!(env!("OUT_DIR"), "/trace_profiler.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod release_board {
    include!(concat!(env!("OUT_DIR"), "/release_board.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod roadmap_planner {
    include!(concat!(env!("OUT_DIR"), "/roadmap_planner.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod packet_lab {
    include!(concat!(env!("OUT_DIR"), "/packet_lab.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod codec_inspector {
    include!(concat!(env!("OUT_DIR"), "/codec_inspector.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod math_studio {
    include!(concat!(env!("OUT_DIR"), "/math_studio.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic
)]
pub mod signal_lab {
    include!(concat!(env!("OUT_DIR"), "/signal_lab.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic,
    clippy::manual_unwrap_or_default
)]
pub mod market_desk {
    include!(concat!(env!("OUT_DIR"), "/market_desk.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic,
    clippy::manual_unwrap_or_default
)]
pub mod allocator_inspector {
    include!(concat!(env!("OUT_DIR"), "/allocator_inspector.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic,
    clippy::manual_unwrap_or_default
)]
pub mod crypto_vault {
    include!(concat!(env!("OUT_DIR"), "/crypto_vault.rs"));
}

#[allow(
    unused_parens,
    dead_code,
    unused_variables,
    unused_mut,
    clippy::style,
    clippy::complexity,
    clippy::perf,
    clippy::expect_used,
    clippy::panic,
    clippy::manual_unwrap_or_default
)]
pub mod wire_codec {
    include!(concat!(env!("OUT_DIR"), "/wire_codec.rs"));
}

fn main() {
    let app = task_monitor::TaskMonitorApp::default();
    if std::env::args().any(|a| a == "--headless") {
        let session = HeadlessSession::new(app, 640, 480);
        let a11y = session.accesskit_tree();
        println!(
            "AOT app '{}' rendered {} commands ({} AccessKit nodes)",
            session.app.title(),
            session.last_scene.commands.len(),
            a11y.nodes.len()
        );
    } else if let Err(e) = run_desktop_window(app, 640, 480) {
        eprintln!("error de ventana: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn semantic_labels<A: CanvasApp>(session: &HeadlessSession<A>) -> Vec<String> {
        session
            .semantics()
            .nodes
            .iter()
            .map(|n| n.name.clone())
            .collect()
    }

    #[test]
    fn aot_task_monitor_conditional_view_and_accesskit() {
        let mut session = HeadlessSession::new(task_monitor::TaskMonitorApp::default(), 640, 480);
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Conditional View App"));
        assert!(labels.iter().any(|l| l == "LISTO PARA INICIAR"));
        assert!(labels.iter().any(|l| l == "Avanzar +50%"));

        session.app.on_action("step");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "PROGRESO: 50%"));

        session.app.on_action("step");
        session.render_frame();
        let done_labels = semantic_labels(&session);
        assert!(done_labels
            .iter()
            .any(|l| l == "COMPLETADO: BUILD VERIFICADO"));
        assert!(done_labels.iter().any(|l| l == "Reiniciar Tarea"));
        assert!(!done_labels.iter().any(|l| l == "Avanzar +50%"));

        session.app.on_action("reset");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "LISTO PARA INICIAR"));

        let tree = session.accesskit_tree();
        assert!(tree.nodes.len() >= 4);
    }

    #[test]
    fn aot_release_checklist_for_loop_and_row_layout() {
        let mut session =
            HeadlessSession::new(release_checklist::ReleaseChecklistApp::default(), 640, 480);
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Release Checklist (1/3)"));
        assert!(labels.iter().any(|l| l == "[OK] 1. Forge Compiler"));
        assert!(labels.iter().any(|l| l == "[OK] 2. Canvas GPU + AccessKit"));
        assert!(labels.iter().any(|l| l == "[OK] 3. Shield SBOM/SLSA"));

        // Verify horizontal Flexbox `row` layout geometry directly from hit regions
        let prev = session
            .last_scene
            .hit_regions
            .iter()
            .find(|r| r.action_id.as_deref() == Some("prev"))
            .expect("prev button region");
        let next = session
            .last_scene
            .hit_regions
            .iter()
            .find(|r| r.action_id.as_deref() == Some("next"))
            .expect("next button region");
        assert!(
            (prev.rect.y - next.rect.y).abs() < 1.0,
            "row buttons must share vertical y coordinate: prev={:?}, next={:?}",
            prev.rect,
            next.rect
        );
        assert!(
            next.rect.x > prev.rect.x,
            "next button must be laid out to the right of prev button"
        );

        session.app.on_action("next");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "NEXARY Release Checklist (2/3)"));

        session.app.on_action("next");
        session.app.on_action("next");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "NEXARY Release Checklist (3/3)"));

        session.app.on_action("prev");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "NEXARY Release Checklist (2/3)"));

        assert!(session.accesskit_tree().nodes.len() >= 6);
    }

    #[test]
    fn aot_reactive_counter_actions_and_ime_input() {
        let mut session =
            HeadlessSession::new(reactive_counter::ReactiveCounterApp::default(), 640, 480);
        session.app.on_action("inc");
        session.app.on_action("inc2");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Contador actual: 3"));

        // Focus traversal to the text input and type UTF-8 text
        let mut focused_note = false;
        for _ in 0..8 {
            if session.focus_next().as_deref() == Some("note") {
                focused_note = true;
                break;
            }
        }
        assert!(focused_note, "expected Tab traversal to reach 'note' input");
        assert!(session.type_text("AOT OK"));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.key == "note" && n.value.as_deref() == Some("AOT OK")));
        assert!(session.accesskit_tree().nodes.len() >= 6);
    }

    #[test]
    fn aot_todo_board_dynamic_append_and_row_layout() {
        let mut session = HeadlessSession::new(todo_board::TodoBoardApp::default(), 640, 480);
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "NEXARY TodoBoard (2)"));

        session.app.on_action("add");
        session.render_frame();
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY TodoBoard (3)"));
        assert!(labels
            .iter()
            .any(|l| l == "Resumen: Auditar TCB / Publicar SBOM / Item #3"));
        assert!(labels.iter().any(|l| l == "- Tarea #3"));

        let add_btn = session
            .last_scene
            .hit_regions
            .iter()
            .find(|r| r.action_id.as_deref() == Some("add"))
            .expect("add button");
        let reset_btn = session
            .last_scene
            .hit_regions
            .iter()
            .find(|r| r.action_id.as_deref() == Some("reset"))
            .expect("reset button");
        assert!((add_btn.rect.y - reset_btn.rect.y).abs() < 1.0);
        assert!(reset_btn.rect.x > add_btn.rect.x);

        // Type custom UTF-8 text into `draft` via IME, submit via `add`, verify task added & draft cleared!
        let mut focused_draft = false;
        for _ in 0..8 {
            if session.focus_next().as_deref() == Some("draft") {
                focused_draft = true;
                break;
            }
        }
        assert!(focused_draft, "expected Tab focus to reach 'draft' input");
        assert!(session.type_text("  Desplegar v0.2  "));
        session.app.on_action("add");
        session.render_frame();
        let after_custom = semantic_labels(&session);
        assert!(after_custom.iter().any(|l| l == "NEXARY TodoBoard (4)"));
        assert!(after_custom.iter().any(|l| l == "- Desplegar v0.2"));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.key == "draft" && n.value.as_deref() == Some("")));
    }

    #[test]
    fn aot_persistent_counter_survives_restart_via_real_sqlite() {
        use nex_core::storage::SqliteKvStore;
        use nex_shield::{
            AppManifest, ApplicationMeta, CapabilitiesConfig, CapabilityBroker, FilesystemCap,
            FilesystemScope, PluginsConfig, ResourcesConfig,
        };
        use std::path::Path;

        let temp_root =
            std::env::temp_dir().join(format!("nexary_aot_sqlite_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_root);
        let manifest = AppManifest {
            schema_version: 1,
            application: ApplicationMeta {
                id: "org.nexary.aot.test".to_string(),
                version: "0.1.0".to_string(),
            },
            targets: vec!["windows".to_string()],
            capabilities: CapabilitiesConfig {
                filesystem: Some(FilesystemCap {
                    scope: FilesystemScope::AppData,
                }),
                ..Default::default()
            },
            plugins: PluginsConfig {
                default_policy: "deny".to_string(),
                allow: Vec::new(),
            },
            resources: ResourcesConfig {
                cache_budget_bytes: 1_048_576,
            },
        };
        let broker = CapabilityBroker::new(manifest).expect("broker");
        let grant = broker
            .grant_filesystem(temp_root.clone())
            .expect("fs grant");

        // Run #1: increment twice and close app + SQLite store
        {
            let store =
                SqliteKvStore::open_with_grant(&grant, Path::new("counter.db")).expect("open #1");
            persistent_counter::set_sqlite_store(store);
            let mut session = HeadlessSession::new(
                persistent_counter::PersistentCounterApp::default(),
                640,
                480,
            );
            assert!(semantic_labels(&session)
                .iter()
                .any(|l| l == "Contador persistente: 0"));
            session.app.on_action("inc");
            session.app.on_action("inc");
            session.render_frame();
            assert!(semantic_labels(&session)
                .iter()
                .any(|l| l == "Contador persistente: 2"));
            persistent_counter::clear_sqlite_store();
        }

        // Run #2: fresh app instance reopens same SQLite DB from disk and restores count == 2
        {
            let store =
                SqliteKvStore::open_with_grant(&grant, Path::new("counter.db")).expect("open #2");
            persistent_counter::set_sqlite_store(store);
            let mut session = HeadlessSession::new(
                persistent_counter::PersistentCounterApp::default(),
                640,
                480,
            );
            assert!(semantic_labels(&session)
                .iter()
                .any(|l| l == "Contador persistente: 2"));
            session.app.on_action("inc");
            session.render_frame();
            assert!(semantic_labels(&session)
                .iter()
                .any(|l| l == "Contador persistente: 3"));
            session.app.on_action("reset");
            session.render_frame();
            assert!(semantic_labels(&session)
                .iter()
                .any(|l| l == "Contador persistente: 0"));
            persistent_counter::clear_sqlite_store();
        }

        let _ = std::fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn aot_system_monitor_card_badge_divider_progress_and_accesskit() {
        let mut session =
            HeadlessSession::new(system_monitor::SystemMonitorApp::default(), 640, 480);
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY System Monitor"));
        assert!(labels.iter().any(|l| l == "ESTADO: SALUDABLE"));
        assert!(labels.iter().any(|l| l == "Telemetría en Tiempo Real"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "CPU Forge"
                && n.value.as_deref() == Some("35%")
        }));

        // Trigger two load spikes (35 -> 60 -> 85%) -> badge flips to alert!
        session.app.on_action("spike");
        session.app.on_action("spike");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "ALERTA: CARGA ALTA"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "CPU Forge"
                && n.value.as_deref() == Some("85%")
        }));

        // Verify AccessKit maps Group and ProgressIndicator roles natively
        let a11y = session.accesskit_tree();
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Group)));
        assert!(
            a11y.nodes
                .iter()
                .any(|(_, n)| n.role()
                    == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::ProgressBar))
        );
    }

    #[test]
    fn aot_incident_board_list_struct_ime_and_accesskit() {
        let mut session =
            HeadlessSession::new(incident_board::IncidentBoardApp::default(), 720, 640);
        let labels = semantic_labels(&session);
        assert!(labels
            .iter()
            .any(|l| l == "NEXARY Incident Board (2 abiertos / 2 total)"));
        assert!(labels.iter().any(|l| l == "INC-1: Latencia WGPU"));
        assert!(labels.iter().any(|l| l == "INC-2: Firma SBOM"));
        assert!(labels.iter().any(|l| l == "CRITICO"));

        // Focus `title` input via Tab, type UTF-8 text, and add a new typed Incident struct
        let mut focused = false;
        for _ in 0..16 {
            if session.focus_next().as_deref() == Some("title") {
                focused = true;
                break;
            }
        }
        assert!(focused, "expected Tab focus to reach 'title' input");
        assert!(session.type_text("  Fuga TLS  "));
        session.app.on_action("add");
        session.render_frame();

        let after_add = semantic_labels(&session);
        assert!(after_add
            .iter()
            .any(|l| l == "NEXARY Incident Board (3 abiertos / 3 total)"));
        assert!(after_add.iter().any(|l| l == "INC-3: Fuga TLS"));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.key == "title" && n.value.as_deref() == Some("")));

        // Advance progress +35% twice: INC-2 reaches 100% ("RESUELTO") and INC-1 reaches 100%
        session.app.on_action("advance");
        session.app.on_action("advance");
        session.render_frame();
        let after_adv = semantic_labels(&session);
        assert!(after_adv
            .iter()
            .any(|l| l == "NEXARY Incident Board (1 abiertos / 3 total)"));
        assert!(after_adv.iter().any(|l| l == "RESUELTO"));

        // Prune resolved incidents via `list_filter` over `List<Incident>`
        session.app.on_action("prune");
        session.render_frame();
        let after_prune = semantic_labels(&session);
        assert!(after_prune
            .iter()
            .any(|l| l == "NEXARY Incident Board (1 abiertos / 1 total)"));
        assert!(after_prune.iter().any(|l| l == "INC-3: Fuga TLS"));
        assert!(!after_prune.iter().any(|l| l == "INC-2: Firma SBOM"));

        // Verify AccessKit exports Group + ProgressIndicator + TextInput natively
        let a11y = session.accesskit_tree();
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Group)));
        assert!(
            a11y.nodes
                .iter()
                .any(|(_, n)| n.role()
                    == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::ProgressBar))
        );
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::TextInput)));
    }

    #[test]
    fn aot_control_panel_checkbox_slider_accesskit_and_sqlite_persistence() {
        use nex_core::storage::SqliteKvStore;
        use nex_shield::{
            AppManifest, ApplicationMeta, CapabilitiesConfig, CapabilityBroker, FilesystemCap,
            FilesystemScope, PluginsConfig, ResourcesConfig,
        };
        use std::path::Path;

        let temp_root =
            std::env::temp_dir().join(format!("nexary_aot_panel_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp_root);
        let manifest = AppManifest {
            schema_version: 1,
            application: ApplicationMeta {
                id: "org.nexary.aot.control_panel".to_string(),
                version: "0.1.0".to_string(),
            },
            targets: vec!["windows".to_string()],
            capabilities: CapabilitiesConfig {
                filesystem: Some(FilesystemCap {
                    scope: FilesystemScope::AppData,
                }),
                ..Default::default()
            },
            plugins: PluginsConfig {
                default_policy: "deny".to_string(),
                allow: Vec::new(),
            },
            resources: ResourcesConfig {
                cache_budget_bytes: 1_048_576,
            },
        };
        let broker = CapabilityBroker::new(manifest).expect("broker");
        let grant = broker
            .grant_filesystem(temp_root.clone())
            .expect("fs grant");

        // Run #1: verify CheckBox & Slider roles + AccessKit Toggled state, mutate & persist to SQLite
        {
            let store =
                SqliteKvStore::open_with_grant(&grant, Path::new("panel.db")).expect("open #1");
            control_panel::set_sqlite_store(store);
            let mut session =
                HeadlessSession::new(control_panel::ControlPanelApp::default(), 720, 640);

            assert!(session.semantics().nodes.iter().any(|n| {
                n.role == nex_ui_ir::SemanticRole::CheckBox
                    && n.name == "Auto-Recuperacion"
                    && n.value.as_deref() == Some("true")
            }));
            assert!(session.semantics().nodes.iter().any(|n| {
                n.role == nex_ui_ir::SemanticRole::Slider
                    && n.name == "Workers Paralelos"
                    && n.value.as_deref() == Some("4")
            }));

            let a11y_before = session.accesskit_tree();
            assert!(a11y_before.nodes.iter().any(|(_, n)| {
                n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::CheckBox)
                    && nex_ui::a11y::is_toggled_true(n)
            }));
            assert!(a11y_before.nodes.iter().any(|(_, n)| {
                n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Slider)
            }));

            // Toggle checkbox -> false, step slider twice (4 -> 6 -> 8)
            session.app.on_action("toggle_heal");
            session.app.on_action("step_workers");
            session.app.on_action("step_workers");
            session.render_frame();

            assert!(semantic_labels(&session).iter().any(|l| l == "MODO MANUAL"));
            let a11y_after = session.accesskit_tree();
            assert!(a11y_after.nodes.iter().any(|(_, n)| {
                n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::CheckBox)
                    && nex_ui::a11y::is_toggled_false(n)
            }));
            assert!(session.semantics().nodes.iter().any(|n| {
                n.role == nex_ui_ir::SemanticRole::Slider && n.value.as_deref() == Some("8")
            }));
            control_panel::clear_sqlite_store();
        }

        // Run #2: reopen SQLite on a fresh app instance -> auto_heal=false & workers=8 restored!
        {
            let store =
                SqliteKvStore::open_with_grant(&grant, Path::new("panel.db")).expect("open #2");
            control_panel::set_sqlite_store(store);
            let session = HeadlessSession::new(control_panel::ControlPanelApp::default(), 720, 640);
            assert!(semantic_labels(&session).iter().any(|l| l == "MODO MANUAL"));
            assert!(session.semantics().nodes.iter().any(|n| {
                n.role == nex_ui_ir::SemanticRole::Slider && n.value.as_deref() == Some("8")
            }));
            control_panel::clear_sqlite_store();
        }

        let _ = std::fs::remove_dir_all(&temp_root);
    }

    #[test]
    fn aot_fleet_monitor_tabs_keyboard_navigation_and_accesskit() {
        let mut session = HeadlessSession::new(fleet_monitor::FleetMonitorApp::default(), 720, 640);

        // Tab 0 active initially: budget=70, CORE-02 has cpu_pct=82 > 70 -> ALERTA
        let labels0 = semantic_labels(&session);
        assert!(labels0.iter().any(|l| l == "NEXARY Fleet Monitor"));
        assert!(labels0.iter().any(|l| l == "Resumen Global"));
        assert!(labels0.iter().any(|l| l == "ALERTA: CPU SOBRE PRESUPUESTO"));

        // Verify AccessKit TabList + selected Tab "Resumen"
        let a11y0 = session.accesskit_tree();
        assert!(a11y0
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::TabList)));
        assert!(a11y0.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Tab)
                && n.label() == Some("Resumen")
                && nex_ui::a11y::is_selected(n)
        }));

        // Keyboard Tab to first tab, then ArrowRight -> Flota (tab 1)
        let first = session.focus_next().expect("focus tab 0");
        assert!(first.ends_with("_tab_0"));
        assert!(session.press_arrow_right());
        let labels1 = semantic_labels(&session);
        assert!(labels1.iter().any(|l| l == "Unidades en Linea"));
        assert!(labels1.iter().any(|l| l == "EDGE-01 (us-east)"));
        assert!(labels1.iter().any(|l| l == "CORE-02 (eu-west)"));
        assert!(!labels1.iter().any(|l| l == "BACKUP-03 (ap-south)"));

        // ArrowRight -> Ajustes (tab 2)
        assert!(session.press_arrow_right());
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Politicas de Flota"));

        // Focus checkbox and toggle via Space
        let mut on_chk = false;
        for _ in 0..8 {
            if let Some(k) = session.focus_next() {
                if k.starts_with("chk_") {
                    on_chk = true;
                    break;
                }
            }
        }
        assert!(on_chk, "expected Tab focus to reach checkbox");
        assert!(session.press_space());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::CheckBox && n.value.as_deref() == Some("false")
        }));

        // Focus slider and adjust with ArrowRight (+5 -> 75, +5 -> 80, +5 -> 85) and ArrowLeft (-5 -> 80)
        let sld = session.focus_next().expect("focus slider");
        assert!(sld.starts_with("sld_"));
        assert!(session.press_arrow_right());
        assert!(session.press_arrow_right());
        assert!(session.press_arrow_right());
        assert!(session.press_arrow_left());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Slider && n.value.as_deref() == Some("80")
        }));
        // Push budget to 85 -> return to tab 0 -> FLOTA DENTRO DE SLO!
        assert!(session.press_arrow_right());
        session.app.on_action("tab_0");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "FLOTA DENTRO DE SLO"));
    }

    #[test]
    fn aot_log_explorer_virtual_list_scroll_and_reactive_theme() {
        let mut session = HeadlessSession::new(log_explorer::LogExplorerApp::default(), 720, 540);

        // 500 logs generated in AOT, yet VirtualList ONLY materializes the visible window!
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "NEXARY Log Explorer (500)"));
        assert!(
            session.last_scene.materialized_nodes < 30,
            "virtual_list must materialize only visible slice, got {}",
            session.last_scene.materialized_nodes
        );
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l.contains("[ERROR] Fallo TLS en nodo #0")));
        assert!(!semantic_labels(&session).iter().any(|l| l.contains("#200")));

        // Scroll down 640px (20 rows * 32px): row #0 leaves viewport, row #20+ enters!
        session.scroll(640.0);
        assert!(semantic_labels(&session).iter().any(|l| l.contains("#20")));
        assert!(!semantic_labels(&session)
            .iter()
            .any(|l| l.contains("[ERROR] Fallo TLS en nodo #0")));

        // Verify AccessKit Role::List + Role::ListItem
        let a11y = session.accesskit_tree();
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::List)));
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::ListItem)));

        // Switch to Accesibilidad tab (tab 2) and toggle live high_contrast + rtl themes!
        assert!(!session.app.theme().high_contrast);
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Ltr);

        session.app.on_action("tab_2");
        session.app.on_action("toggle_hc");
        session.app.on_action("toggle_rtl");
        session.render_frame();

        assert!(session.app.theme().high_contrast);
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "TEMA: ALTO CONTRASTE"));
    }

    #[test]
    fn aot_incident_console_select_banner_arrow_keys_and_accesskit() {
        let mut session =
            HeadlessSession::new(incident_console::IncidentConsoleApp::default(), 720, 620);

        // Initial state: P1 Critico -> Role::Alert error banner + ComboBox controls + filtered virtual_list
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "NEXARY Incident Console (120)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert
                && n.name.contains("[ERROR]")
                && n.value.as_deref() == Some("error")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ComboBox
                && n.name == "Severidad"
                && n.value.as_deref() == Some("P1 Critico")
        }));
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l.contains("[P1][us-east] INC-001")));

        // Verify AccessKit Role::ComboBox and Role::Alert (Live::Assertive)
        let a11y = session.accesskit_tree();
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::ComboBox)));
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Alert)));

        // Focus first ComboBox (`Severidad`) via Tab and advance via ArrowDown -> P2 Alto -> warning banner!
        let mut on_sel = false;
        for _ in 0..8 {
            if let Some(k) = session.focus_next() {
                if k.starts_with("sel_") {
                    on_sel = true;
                    break;
                }
            }
        }
        assert!(on_sel, "expected Tab focus to reach Severidad ComboBox");
        assert!(session.press_arrow_down());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ComboBox
                && n.name == "Severidad"
                && n.value.as_deref() == Some("P2 Alto")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert && n.value.as_deref() == Some("warning")
        }));

        // ArrowDown again -> P3 Medio -> Role::Status info banner!
        assert!(session.press_arrow_down());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name.contains("[INFO]")
                && n.value.as_deref() == Some("info")
        }));
        let a11y_status = session.accesskit_tree();
        assert!(a11y_status
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Status)));

        // ArrowUp goes backward -> back to P2 Alto!
        assert!(session.press_arrow_up());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ComboBox
                && n.name == "Severidad"
                && n.value.as_deref() == Some("P2 Alto")
        }));

        // Trigger mitigation -> Role::Status success banner!
        session.app.on_action("mitigate");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name.contains("[OK]")
                && n.value.as_deref() == Some("success")
        }));
    }

    #[test]
    fn aot_telemetry_studio_stat_toggle_switch_and_list_bool() {
        let mut session =
            HeadlessSession::new(telemetry_studio::TelemetryStudioApp::default(), 740, 620);

        // Initial healthy state: Hyperion ON (42 - 12 = 30 ms), 4/4 probes healthy, Role::Switch Toggled::True
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Telemetry Studio"));
        assert!(labels
            .iter()
            .any(|l| l == "Latencia P95: 30 ms (-12ms codec)"));
        assert!(labels.iter().any(|l| l == "Probes Sanos: 4/4 (+100%)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Switch
                && n.name == "Compresion Hyperion"
                && n.value.as_deref() == Some("true")
        }));

        // Verify AccessKit Role::Switch with Toggled::True
        let a11y = session.accesskit_tree();
        assert!(a11y.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Switch)
                && nex_ui::a11y::is_toggled_true(n)
        }));

        // Tab to first Switch (`tog_...`) and press Space -> toggles Hyperion OFF -> latency rises to 42 ms!
        let mut on_tog = false;
        for _ in 0..8 {
            if let Some(k) = session.focus_next() {
                if k.starts_with("tog_") {
                    on_tog = true;
                    break;
                }
            }
        }
        assert!(on_tog, "expected Tab focus to reach Switch toggle");
        assert!(session.press_space());
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Latencia P95: 42 ms (+0ms raw)"));
        let a11y_off = session.accesskit_tree();
        assert!(a11y_off.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Switch)
                && nex_ui::a11y::is_toggled_false(n)
        }));

        // Trigger spike -> List<bool> probe[2] flips false -> 3/4 (-25%) + Role::Alert warning banner!
        session.app.on_action("spike");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Probes Sanos: 3/4 (-25%)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert && n.value.as_deref() == Some("warning")
        }));

        // Recover -> returns to 4/4 healthy & success status banner!
        session.app.on_action("recover");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status && n.value.as_deref() == Some("success")
        }));
    }

    #[test]
    fn aot_audit_viewer_table_code_block_and_match_expr() {
        let mut session = HeadlessSession::new(audit_viewer::AuditViewerApp::default(), 780, 680);

        // Initial state: All scope (3 rows), 4 active bits (policy_mask = 15), risk sum = 75
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Audit Viewer"));
        assert!(labels.iter().any(|l| l == "Reglas Activas: 4 (+bits)"));
        assert!(labels
            .iter()
            .any(|l| l == "Puntaje Riesgo: 75 (verificado)"));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| { n.role == nex_ui_ir::SemanticRole::Table && n.name == "Table (3x3)" }));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| { n.role == nex_ui_ir::SemanticRole::Cell && n.name == "ID: AUD-03" }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Code
                && n.value
                    .as_deref()
                    .is_some_and(|v| v.contains("default = deny;"))
        }));

        // Verify AccessKit Role::Table, Role::Row, Role::Cell, Role::Code
        let a11y = session.accesskit_tree();
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Table)));
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Row)));
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Cell)));
        assert!(a11y
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Code)));

        // Switch scope via select -> Critical (scope_2): 1 row, error Alert banner, NX500 snippet!
        session.app.on_action("scope_2");
        session.render_frame();
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| { n.role == nex_ui_ir::SemanticRole::Table && n.name == "Table (3x1)" }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert && n.value.as_deref() == Some("error")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Code
                && n.value
                    .as_deref()
                    .is_some_and(|v| v.contains("code = NX500;"))
        }));

        // Tighten policy -> policy_mask = 63 -> count_ones(63) == 6!
        session.app.on_action("tighten");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Reglas Activas: 6 (+bits)"));
    }

    #[test]
    fn aot_release_gate_modal_escape_chip_and_result_enum() {
        let mut session = HeadlessSession::new(release_gate::ReleaseGateApp::default(), 780, 680);

        // Initial state: gate_code = 200 (success), Min=15 ms, Max=42 ms, strict chip ON, modal closed
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Release Gate"));
        assert!(labels.iter().any(|l| l == "Min Latencia: 15 ms (ok)"));
        assert!(labels.iter().any(|l| l == "Max Latencia: 42 ms (sla)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ToggleButton
                && n.name == "Firma Estricta"
                && n.value.as_deref() == Some("true")
        }));
        assert!(!session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.role == nex_ui_ir::SemanticRole::Dialog));

        // Verify AccessKit ToggleButton (Role::Button + Toggled::True)
        let a11y_init = session.accesskit_tree();
        assert!(a11y_init.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::ToggleButton)
                && nex_ui::a11y::is_toggled_true(n)
        }));

        // Focus first chip (`Firma Estricta`) via Tab and press Space -> toggles OFF -> 409 warning!
        let mut on_chip = false;
        for _ in 0..6 {
            if let Some(k) = session.focus_next() {
                if k.starts_with("chip_") {
                    on_chip = true;
                    break;
                }
            }
        }
        assert!(on_chip, "expected Tab focus to reach Chip ToggleButton");
        assert!(session.press_space());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert && n.value.as_deref() == Some("warning")
        }));

        // Open confirmation modal -> Role::Dialog appears in SemanticsTree AND AccessKit!
        session.app.on_action("open_confirm");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Dialog && n.name == "Confirmar Publicacion"
        }));
        let a11y_modal = session.accesskit_tree();
        assert!(a11y_modal
            .nodes
            .iter()
            .any(|(_, n)| n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Dialog)));

        // Press Escape -> dismisses modal cleanly!
        assert!(session.press_escape());
        assert!(!session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.role == nex_ui_ir::SemanticRole::Dialog));

        // Open again and confirm deployment -> deployed_count increments to 1 and closes modal!
        session.app.on_action("open_confirm");
        session.render_frame();
        session.app.on_action("confirm_deploy");
        session.render_frame();
        assert!(!session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.role == nex_ui_ir::SemanticRole::Dialog));
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l.starts_with("Despliegues: 1")));
    }

    #[test]
    fn aot_deploy_orchestrator_accordion_toast_escape_and_tier8() {
        let mut session = HeadlessSession::new(
            deploy_orchestrator::DeployOrchestratorApp::default(),
            800,
            680,
        );

        // Initial state: toast visible (Status/success), accordion collapsed, Canary 25%, Min Latencia 6.25 ms, Nodos EU: 2
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Deploy Orchestrator"));
        assert!(labels.iter().any(|l| l == "Canary: 25% (success)"));
        assert!(labels.iter().any(|l| l == "Min Latencia: 6.25 ms (p50)"));
        assert!(labels.iter().any(|l| l == "Nodos EU: 2 (rep:6)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Despliegue canary sincronizado"
                && n.value.as_deref() == Some("success")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Disclosure
                && n.name == "Topologia del Cluster"
                && n.value.as_deref() == Some("false")
        }));
        assert!(!session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.role == nex_ui_ir::SemanticRole::Table));

        // Verify AccessKit Disclosure initially NOT expanded (`expanded == false`)
        let a11y_init = session.accesskit_tree();
        assert!(a11y_init.nodes.iter().any(|(_, n)| {
            n.label() == Some("Topologia del Cluster") && !nex_ui::a11y::is_expanded(n)
        }));

        // Press Escape -> dismisses the visible Status toast cleanly!
        assert!(session.press_escape());
        assert!(!session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.role == nex_ui_ir::SemanticRole::Status));

        // Focus accordion header via Tab and press Enter -> expands accordion & reveals Table + endpoint!
        let mut on_acc = false;
        for _ in 0..8 {
            if let Some(k) = session.focus_next() {
                if k.starts_with("acc_") {
                    on_acc = true;
                    break;
                }
            }
        }
        assert!(on_acc, "expected Tab focus to reach Accordion Disclosure");
        assert!(session.press_enter());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Disclosure
                && n.name == "Topologia del Cluster"
                && n.value.as_deref() == Some("true")
        }));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.role == nex_ui_ir::SemanticRole::Table));
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Endpoint: deploy.nexary.dev"));

        // Verify AccessKit Disclosure now reports `is_expanded == true`!
        let a11y_open = session.accesskit_tree();
        assert!(a11y_open.nodes.iter().any(|(_, n)| {
            n.label() == Some("Topologia del Cluster") && nex_ui::a11y::is_expanded(n)
        }));

        // Step canary (+25% -> 50%, http 204 -> success toast), then rollback (503 -> error Alert toast)!
        session.app.on_action("step_canary");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Canary: 50% (success)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status && n.name == "Trafico canary elevado a 50%"
        }));

        session.app.on_action("rollback_canary");
        session.render_frame();
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Canary: 25% (error)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert
                && n.name == "Rollback activado por error 503"
                && n.value.as_deref() == Some("error")
        }));
    }

    #[test]
    fn aot_package_registry_breadcrumb_pagination_guards_and_tier9() {
        let mut session =
            HeadlessSession::new(package_registry::PackageRegistryApp::default(), 820, 700);

        // Initial state: breadcrumb 3 items (Registry > Stdlib > nex-http), pagination 1/3 (Prev disabled, Next enabled)
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Package Registry"));
        assert!(labels
            .iter()
            .any(|l| l == "Tier nex-http: GOLD-VERIFIED (5400)"));
        assert!(labels.iter().any(|l| l == "Checksum: 1302 (xen)"));
        assert!(labels.iter().any(|l| l == "Firma: true (idx:1)"));
        assert!(labels.iter().any(|l| l == "Page 1 / 3"));

        // Verify SemanticRole::Navigation + AccessKit Role::Navigation & disabled Prev on page 1
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Navigation
                && n.name == "Breadcrumb"
                && n.value.as_deref() == Some("nex-http")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Navigation
                && n.name == "Pagination"
                && n.value.as_deref() == Some("1/3")
        }));
        let a11y_p1 = session.accesskit_tree();
        assert!(a11y_p1.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Navigation)
                && n.label() == Some("Breadcrumb")
        }));
        assert!(a11y_p1.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Navigation)
                && n.label() == Some("Pagination")
        }));
        assert!(a11y_p1
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Prev") && nex_ui::a11y::is_disabled(n) }));
        assert!(a11y_p1
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Next") && !nex_ui::a11y::is_disabled(n) }));

        // Click Breadcrumb ancestor `crumb_1` ("Stdlib") -> navigates up to ["Registry", "Stdlib"]
        session.app.on_action("crumb_1");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Navigation
                && n.name == "Breadcrumb"
                && n.value.as_deref() == Some("Stdlib")
        }));

        // Click `crumb_0` ("Registry") -> navigates to root ["Registry"]
        session.app.on_action("crumb_0");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Navigation
                && n.name == "Breadcrumb"
                && n.value.as_deref() == Some("Registry")
        }));

        // Advance pagination 1 -> 2 -> 3: Checksum updates (1302 -> 1303 -> 1304), Next becomes disabled!
        session.app.on_action("page_next");
        session.render_frame();
        assert!(semantic_labels(&session).iter().any(|l| l == "Page 2 / 3"));
        assert!(semantic_labels(&session)
            .iter()
            .any(|l| l == "Checksum: 1303 (xen)"));

        session.app.on_action("page_next");
        session.render_frame();
        assert!(semantic_labels(&session).iter().any(|l| l == "Page 3 / 3"));
        let a11y_p3 = session.accesskit_tree();
        assert!(a11y_p3
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Prev") && !nex_ui::a11y::is_disabled(n) }));
        assert!(a11y_p3
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Next") && nex_ui::a11y::is_disabled(n) }));

        // Step back with `page_prev` -> page 2, both Prev & Next enabled!
        session.app.on_action("page_prev");
        session.render_frame();
        let a11y_p2 = session.accesskit_tree();
        assert!(a11y_p2
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Prev") && !nex_ui::a11y::is_disabled(n) }));
        assert!(a11y_p2
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Next") && !nex_ui::a11y::is_disabled(n) }));
    }

    #[test]
    fn aot_ci_pipeline_stepper_tree_view_keyboard_nav_and_tier10() {
        let mut session = HeadlessSession::new(ci_pipeline::CiPipelineApp::default(), 840, 740);

        // Initial state: Stepper at step 1 (Lint=completed, Build=current, Verify=upcoming), TreeView selected=0 (workspace)
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY CI Pipeline"));
        assert!(labels.iter().any(|l| l == "Rama: main (ok)"));
        assert!(labels.iter().any(|l| l == "Exito: 100% (retries:4)"));
        assert!(labels.iter().any(|l| l == "Artefacto: true (top:98)"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Stepper"
                && n.value.as_deref() == Some("2/4")
        }));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.name == "Lint" && n.value.as_deref() == Some("completed")));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.name == "Build" && n.value.as_deref() == Some("current")));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.name == "Verify" && n.value.as_deref() == Some("upcoming")));

        // Verify AccessKit Role::Tree + Role::TreeItem (`workspace` selected!)
        let a11y0 = session.accesskit_tree();
        assert!(a11y0.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Tree)
                && n.label() == Some("Arbol de Trabajos")
        }));
        assert!(a11y0.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::TreeItem)
                && n.label() == Some("workspace")
                && nex_ui::a11y::is_selected(n)
        }));

        // Advance Stepper to Verify (step_2) -> Build becomes completed, Verify becomes current!
        session.app.on_action("step_2");
        session.render_frame();
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.name == "Build" && n.value.as_deref() == Some("completed")));
        assert!(session
            .semantics()
            .nodes
            .iter()
            .any(|n| n.name == "Verify" && n.value.as_deref() == Some("current")));

        // Focus first TreeItem via Tab and navigate via ArrowDown -> `forge-compiler` -> `nex-verify-prover`!
        let mut on_tree_item = false;
        for _ in 0..12 {
            if let Some(k) = session.focus_next() {
                if k.ends_with("_item_0") {
                    on_tree_item = true;
                    break;
                }
            }
        }
        assert!(on_tree_item, "expected Tab focus to reach TreeItem 0");
        assert!(session.press_arrow_down());
        assert!(session.press_arrow_down());
        let a11y_sel2 = session.accesskit_tree();
        assert!(a11y_sel2.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::TreeItem)
                && n.label() == Some("nex-verify-prover")
                && nex_ui::a11y::is_selected(n)
        }));

        // ArrowUp returns to `forge-compiler`!
        assert!(session.press_arrow_up());
        let a11y_sel1 = session.accesskit_tree();
        assert!(a11y_sel1.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::TreeItem)
                && n.label() == Some("forge-compiler")
                && nex_ui::a11y::is_selected(n)
        }));
    }

    #[test]
    fn aot_metrics_workbench_split_pane_gauge_rtl_consts_and_tier11() {
        let mut session =
            HeadlessSession::new(metrics_workbench::MetricsWorkbenchApp::default(), 920, 640);

        // Initial state: consts + Tier-11 stdlib + SplitPane 40% + Gauges (7500/10000 req/s, 64/100 %)
        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Metrics Workbench"));
        assert!(labels
            .iter()
            .any(|l| l == "Protocolo: 0xa5 (10100101) (mode:493)"));
        assert!(labels.iter().any(|l| l == "Magic: 57005 (regiones:3)"));
        assert!(labels.iter().any(|l| l == "Senal: 1025 (offset:1)"));

        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Group
                && n.name == "SplitPane"
                && n.value.as_deref() == Some("40%")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "Throughput"
                && n.value.as_deref() == Some("7500/10000 req/s (75%)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "CPU"
                && n.value.as_deref() == Some("64/100 % (64%)")
        }));

        // Verify AccessKit maps Gauge -> Role::ProgressIndicator and SplitPane -> Role::Group
        let a11y0 = session.accesskit_tree();
        assert!(a11y0.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::ProgressBar)
                && n.label() == Some("Throughput")
        }));
        assert!(a11y0.nodes.iter().any(|(_, n)| {
            n.role() == nex_ui::a11y::map_role(nex_ui_ir::SemanticRole::Group)
                && n.label() == Some("SplitPane")
        }));

        // LTR layout: left pane ("Controles") is strictly left of right pane ("Throughput")
        let left_ltr = session
            .semantics()
            .nodes
            .iter()
            .find(|n| n.name == "Controles")
            .expect("Controles LTR")
            .bounds
            .x;
        let right_ltr = session
            .semantics()
            .nodes
            .iter()
            .find(|n| n.name == "Throughput")
            .expect("Throughput LTR")
            .bounds
            .x;
        assert!(
            left_ltr < right_ltr,
            "LTR split_pane left ({left_ltr}) must be < right ({right_ltr})"
        );

        // Toggle split 40% -> 60% and boost RPS (7500 -> 9000 req/s, 90%)
        session.app.on_action("toggle_split");
        session.app.on_action("boost_rps");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Group
                && n.name == "SplitPane"
                && n.value.as_deref() == Some("60%")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "Throughput"
                && n.value.as_deref() == Some("9000/10000 req/s (90%)")
        }));

        // Toggle RTL -> right pane moves left of left pane!
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        let left_rtl = session
            .semantics()
            .nodes
            .iter()
            .find(|n| n.name == "Controles")
            .expect("Controles RTL")
            .bounds
            .x;
        let right_rtl = session
            .semantics()
            .nodes
            .iter()
            .find(|n| n.name == "Throughput")
            .expect("Throughput RTL")
            .bounds
            .x;
        assert!(
            left_rtl > right_rtl,
            "RTL split_pane left ({left_rtl}) must be > right ({right_rtl})"
        );
    }

    #[test]
    fn aot_network_profiler_sparkline_tag_group_arrow_nav_tuples_and_tier12() {
        let mut session =
            HeadlessSession::new(network_profiler::NetworkProfilerApp::default(), 920, 660);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Network Profiler"));
        assert!(labels
            .iter()
            .any(|l| l == "Endpoint: edge.nexary.dev (puerto:8443)"));
        assert!(labels.iter().any(|l| l == "Nodos SLO: 2 (frame:NX19)"));
        assert!(labels.iter().any(|l| l == "Media/Vector: 18ms (norm:8)"));

        // Verify TagGroup (Role::List + ToggleButton) & Sparkline (Role::Status) semantics
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Regiones"
                && n.value.as_deref() == Some("us-east")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Latencia RTT"
                && n.value.as_deref() == Some("min=12 max=25 last=25 ms (n=6)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Ventana 3x"
                && n.value.as_deref() == Some("min=45 max=66 last=66 ms (n=4)")
        }));

        // Verify AccessKit maps TagGroup ToggleButtons -> Role::Button + Toggled
        let a11y0 = session.accesskit_tree();
        assert!(a11y0
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("us-east") && nex_ui::a11y::is_toggled_true(n) }));
        assert!(a11y0
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("eu-west") && nex_ui::a11y::is_toggled_false(n) }));

        // Focus first tag pill via Tab and switch to `eu-west` using ArrowRight!
        let first_tag = session.focus_next().expect("focus tag 0");
        assert!(first_tag.ends_with("_tag_0"));
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Regiones"
                && n.value.as_deref() == Some("eu-west")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Latencia RTT"
                && n.value.as_deref() == Some("min=28 max=42 last=42 ms (n=6)")
        }));

        // Toggle RTL -> `us-east` tag pill moves right of `eu-west`!
        session.app.on_action("toggle_rtl");
        session.render_frame();
        let x_us = session
            .semantics()
            .nodes
            .iter()
            .find(|n| n.name == "us-east")
            .expect("us-east rtl")
            .bounds
            .x;
        let x_eu = session
            .semantics()
            .nodes
            .iter()
            .find(|n| n.name == "eu-west")
            .expect("eu-west rtl")
            .bounds
            .x;
        assert!(x_us > x_eu, "RTL tag_group must flow right-to-left");
    }

    #[test]
    fn aot_cluster_cockpit_status_dot_kv_list_rtl_type_aliases_and_tier13() {
        let mut session =
            HeadlessSession::new(cluster_cockpit::ClusterCockpitApp::default(), 920, 680);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Cluster Cockpit"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Plano de Control"
                && n.value.as_deref() == Some("healthy")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Resumen del Cluster"
                && n.value.as_deref() == Some("4 items")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Lider"
                && n.value.as_deref() == Some("Alpha (#0)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "SLO <=50ms"
                && n.value.as_deref() == Some("6 ok / 0 slow")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Firma Build"
                && n.value.as_deref() == Some("NX20")
        }));

        // Switch mode via TagGroup action to degraded -> status_dot & kv_list update live!
        session.app.on_action("mode_1");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Plano de Control"
                && n.value.as_deref() == Some("degraded")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "SLO <=50ms"
                && n.value.as_deref() == Some("1 ok / 5 slow")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "Carga Combinada"
                && n.value.as_deref() == Some("60/100 % (60%)")
        }));

        // Check LTR vs RTL key/value column order on `key_value_list`
        let find_text_x =
            |s: &HeadlessSession<cluster_cockpit::ClusterCockpitApp>, needle: &str| -> f32 {
                s.last_scene
                    .commands
                    .iter()
                    .find_map(|c| match c {
                        nex_ui_ir::DrawCmd::DrawText { x, text, .. } if text == needle => Some(*x),
                        _ => None,
                    })
                    .expect("draw text")
            };
        assert!(find_text_x(&session, "Firma Build") < find_text_x(&session, "NX20"));
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_text_x(&session, "Firma Build") > find_text_x(&session, "NX20"));
    }

    #[test]
    fn aot_release_timeline_progress_ring_timeline_rtl_tuple_match_and_tier14() {
        let mut session =
            HeadlessSession::new(release_timeline::ReleaseTimelineApp::default(), 920, 720);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Release Timeline"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "Despliegue v21.0"
                && n.value.as_deref() == Some("25%")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Hitos de Entrega"
                && n.value.as_deref() == Some("3 events")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Compilacion AOT"
                && n.value.as_deref() == Some("[active] Frame 00000015")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Shards"
                && n.value.as_deref() == Some("24 (drift=4)")
        }));

        // Advance stage to Canary (1) + toggle canary_boost -> tuple match (1, true) => 75%!
        session.app.on_action("stg_1");
        session.app.on_action("toggle_boost");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ProgressBar
                && n.name == "Despliegue v21.0"
                && n.value.as_deref() == Some("75%")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Compilacion AOT"
                && n.value.as_deref() == Some("[done] Frame 00000015")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Canario"
                && n.value.as_deref() == Some("[active] v21.0")
        }));

        // Toggle RTL -> timeline done marker dot moves right!
        let find_done_dot_x = |s: &HeadlessSession<release_timeline::ReleaseTimelineApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(22, 163, 74) =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("done dot")
        };
        let x_ltr = find_done_dot_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_done_dot_x(&session) > x_ltr);
    }

    #[test]
    fn aot_cost_analyzer_bar_chart_callout_rtl_for_tuple_and_tier15() {
        let mut session = HeadlessSession::new(cost_analyzer::CostAnalyzerApp::default(), 920, 760);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Cloud Cost Analyzer"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Alert
                && n.name == "Alerta de Presupuesto"
                && n.value.as_deref()
                    == Some("[warning] Gasto 720 USD supera limite 650 USD (delta 70 USD)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Gasto por Servicio"
                && n.value.as_deref() == Some("3 bars")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "prod_compute"
                && n.value.as_deref() == Some("420 USD")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Telemetria"
                && n.value.as_deref() == Some("zeros=2 magic=OK ang=90.25")
        }));

        // Raise budget +100 -> 750 USD >= 720 USD => callout turns into healthy Status!
        session.app.on_action("raise_budget");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Status
                && n.name == "Presupuesto Saludable"
                && n.value.as_deref()
                    == Some("[success] Gasto 720 USD dentro de limite 750 USD (margen 30 USD)")
        }));

        // Switch to staging ("env_1") -> filtered bar_chart has 2 bars
        session.app.on_action("env_1");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Gasto por Servicio"
                && n.value.as_deref() == Some("2 bars")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "stg_compute"
                && n.value.as_deref() == Some("180 USD")
        }));

        // Toggle RTL -> callout accent strip moves right & bar label moves right!
        let find_success_strip_x = |s: &HeadlessSession<cost_analyzer::CostAnalyzerApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(22, 163, 74)
                            && (rect.w - 5.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("success strip")
        };
        let x_ltr = find_success_strip_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_success_strip_x(&session) > x_ltr);
    }

    #[test]
    fn aot_slo_observer_metric_grid_log_stream_rtl_struct_match_and_tier16() {
        let mut session = HeadlessSession::new(slo_observer::SloObserverApp::default(), 920, 760);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY SLO Observer"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Indicadores SLO"
                && n.value.as_deref() == Some("4 metrics")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Estado SLO"
                && n.value.as_deref() == Some("OK (+0.02%)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Sondas Totales"
                && n.value.as_deref() == Some("240 (+40)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Flujo de Eventos"
                && n.value.as_deref() == Some("3 lines")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "[INFO]"
                && n.value.as_deref() == Some("paquete_hex=cafe:0023")
        }));

        // Inject latency/error spike -> struct match classifies ERROR & emits red log bar
        session.app.on_action("toggle_spike");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Estado SLO"
                && n.value.as_deref() == Some("ERROR (-1.40%)")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "[ERROR]"
                && n.value.as_deref() == Some("servicio=checkout p99=144ms")
        }));

        // Toggle RTL -> metric tile 0 & ERROR severity bar both move right!
        let find_err_bar_x = |s: &HeadlessSession<slo_observer::SloObserverApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(220, 38, 38)
                            && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("err bar")
        };
        let x_ltr = find_err_bar_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_err_bar_x(&session) > x_ltr);
    }

    #[test]
    fn aot_config_diff_studio_heatmap_diff_view_rtl_let_struct_and_tier17() {
        let mut session =
            HeadlessSession::new(config_diff_studio::ConfigDiffStudioApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Config Diff Studio"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Mapa de Calor"
                && n.value.as_deref() == Some("3 rows")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "eu-west"
                && n.value.as_deref() == Some("18,86,30,16")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Parche de Configuracion"
                && n.value.as_deref() == Some("3 lines")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "ADD"
                && n.value.as_deref() == Some("+aligned_cap: 24")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Binario"
                && n.value.as_deref() == Some("magic=OK hamming=8 trig=90 ones=68")
        }));

        // Apply patch -> diff_view grows to 4 lines and capacity aligns to 24!
        session.app.on_action("toggle_patch");
        session.render_frame();
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Parche de Configuracion"
                && n.value.as_deref() == Some("4 lines")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Capacidad"
                && n.value.as_deref() == Some("24 (raw=17)")
        }));

        // Toggle RTL -> diff_view green accent bar moves right!
        let find_add_bar_x = |s: &HeadlessSession<config_diff_studio::ConfigDiffStudioApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(22, 163, 74)
                            && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("add bar")
        };
        let x_ltr = find_add_bar_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_add_bar_x(&session) > x_ltr);
    }

    #[test]
    fn aot_trace_profiler_flamegraph_command_palette_rtl_for_struct_and_tier18() {
        let mut session =
            HeadlessSession::new(trace_profiler::TraceProfilerApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Trace Profiler"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Paleta de Perfilado"
                && n.value.as_deref() == Some("0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Flamegraph de Ejecucion"
                && n.value.as_deref() == Some("4 frames")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "cranelift_jit"
                && n.value.as_deref() == Some("depth=1 62%")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Paquete"
                && n.value.as_deref() == Some("tail=OK xor=21ad41ef35fe")
        }));

        // Focus first command palette item via Tab, then press ArrowDown to switch to Formal Prover profile!
        session.focus_next();
        assert!(session.press_arrow_down());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Paleta de Perfilado"
                && n.value.as_deref() == Some("1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "prover_rel"
                && n.value.as_deref() == Some("depth=1 65%")
        }));

        // Toggle RTL -> command palette cyan active accent bar moves right!
        let find_active_bar_x = |s: &HeadlessSession<trace_profiler::TraceProfilerApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(56, 189, 248)
                            && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("command palette active bar")
        };
        let x_ltr = find_active_bar_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_active_bar_x(&session) > x_ltr);
    }

    #[test]
    fn aot_release_board_kanban_alert_feed_rtl_param_struct_and_tier19() {
        let mut session = HeadlessSession::new(release_board::ReleaseBoardApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Release Board"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Tablero de Liberacion"
                && n.value.as_deref() == Some("3 columns")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "TODO"
                && n.value.as_deref() == Some("Audit (14ms);Sign")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Alertas de Compuerta"
                && n.value.as_deref() == Some("0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Integridad"
                && n.value.as_deref() == Some("trim=cafe crc32=3421780262")
        }));

        // Focus first alert item via Tab, press ArrowDown -> switches to alert 1 and updates Kanban board!
        session.focus_next();
        assert!(session.press_arrow_down());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Alertas de Compuerta"
                && n.value.as_deref() == Some("1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "EN_PROGRESO"
                && n.value.as_deref() == Some("Prover (28ms);Sign")
        }));

        // Toggle RTL -> Kanban TODO column flips right AND alert CRIT bar moves right!
        let find_todo_x = |s: &HeadlessSession<release_board::ReleaseBoardApp>| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.name == "TODO")
                .expect("kanban TODO col")
                .bounds
                .x
        };
        let find_crit_bar_x = |s: &HeadlessSession<release_board::ReleaseBoardApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(220, 38, 38)
                            && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("alert CRIT bar")
        };
        let todo_ltr = find_todo_x(&session);
        let crit_ltr = find_crit_bar_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_todo_x(&session) > todo_ltr);
        assert!(find_crit_bar_x(&session) > crit_ltr);
    }

    #[test]
    fn aot_roadmap_planner_gantt_checklist_rtl_param_tuple_and_tier20() {
        let mut session =
            HeadlessSession::new(roadmap_planner::RoadmapPlannerApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Roadmap Planner"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Cronograma Sprint 27"
                && n.value.as_deref() == Some("3 tasks")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Sintaxis"
                && n.value.as_deref() == Some("0%+25%:DONE")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Compuertas de Entrega"
                && n.value.as_deref() == Some("1/3 sel=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Integridad"
                && n.value.as_deref() == Some("trim=cafe adler32=300286872")
        }));

        // Focus first checklist item via Tab, press ArrowDown -> selects item 1 & toggles bit 1!
        session.focus_next();
        assert!(session.press_arrow_down());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Compuertas de Entrega"
                && n.value.as_deref() == Some("2/3 sel=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Prover T21"
                && n.value.as_deref() == Some("25%+45%:DONE")
        }));

        // Toggle RTL -> Gantt bar & checklist green indicator box flip right!
        let find_task_x = |s: &HeadlessSession<roadmap_planner::RoadmapPlannerApp>| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.name == "Sintaxis")
                .expect("gantt Sintaxis bar")
                .bounds
                .x
        };
        let find_chk_box_x = |s: &HeadlessSession<roadmap_planner::RoadmapPlannerApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(22, 163, 74)
                            && (rect.w - 12.0).abs() < 0.5
                            && (rect.h - 12.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("checklist green box")
        };
        let task_ltr = find_task_x(&session);
        let box_ltr = find_chk_box_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_task_x(&session) > task_ltr);
        assert!(find_chk_box_x(&session) > box_ltr);
    }

    #[test]
    fn aot_packet_lab_spark_bar_step_log_rtl_bitwise_assign_and_tier21() {
        let mut session = HeadlessSession::new(packet_lab::PacketLabApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Packet Lab"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Distribucion de Tramas"
                && n.value.as_deref() == Some("4 bars")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "HDR"
                && n.value.as_deref() == Some("80%:ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Bitacora de Pipeline"
                && n.value.as_deref() == Some("1/3 sel=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Hash"
                && n.value.as_deref() == Some("utf8 fnv1a=-8821353812377114648")
        }));

        // Focus first step_log item via Tab, press ArrowDown -> advances to step 1 & updates spark_bar!
        session.focus_next();
        assert!(session.press_arrow_down());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Bitacora de Pipeline"
                && n.value.as_deref() == Some("2/3 sel=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "HDR"
                && n.value.as_deref() == Some("90%:ok")
        }));

        // Toggle RTL -> spark_bar HDR column flips right AND step_log FAIL bar moves right!
        let find_hdr_x = |s: &HeadlessSession<packet_lab::PacketLabApp>| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.name == "HDR")
                .expect("spark_bar HDR col")
                .bounds
                .x
        };
        let find_fail_bar_x = |s: &HeadlessSession<packet_lab::PacketLabApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(220, 38, 38)
                            && (rect.w - 4.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("step_log FAIL bar")
        };
        let hdr_ltr = find_hdr_x(&session);
        let fail_ltr = find_fail_bar_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_hdr_x(&session) > hdr_ltr);
        assert!(find_fail_bar_x(&session) > fail_ltr);
    }

    #[test]
    fn aot_codec_inspector_hex_dump_filter_bar_rtl_nested_tuples_and_tier22() {
        let mut session =
            HeadlessSession::new(codec_inspector::CodecInspectorApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Codec Inspector"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Capas del Codec"
                && n.value.as_deref() == Some("3 filters active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Volcado Hexadecimal"
                && n.value.as_deref() == Some("3 rows")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Codec"
                && n.value.as_deref() == Some("b64=Zm9vYmFy snk=codec_frame_v29 rot=40,10,20,30")
        }));

        // Focus first filter_bar pill via Tab, press ArrowRight -> switches to Base64 filter & updates hex_dump!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Capas del Codec"
                && n.value.as_deref() == Some("3 filters active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Volcado Hexadecimal"
                && n.value.as_deref() == Some("2 rows")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Frame"
                && n.value.as_deref() == Some("tag=base64Payload:16 sum=64")
        }));

        // Toggle RTL -> filter_bar All pill flips right AND hex_dump indigo offset gutter moves right!
        let find_all_pill_x = |s: &HeadlessSession<codec_inspector::CodecInspectorApp>| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ToggleButton && n.name == "All")
                .expect("filter_bar All pill")
                .bounds
                .x
        };
        let find_offset_pill_x = |s: &HeadlessSession<codec_inspector::CodecInspectorApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Color::rgb(79, 70, 229) =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("hex_dump offset pill")
        };
        let pill_ltr = find_all_pill_x(&session);
        let off_ltr = find_offset_pill_x(&session);
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_all_pill_x(&session) > pill_ltr);
        assert!(find_offset_pill_x(&session) > off_ltr);
    }

    #[test]
    fn aot_math_studio_matrix_grid_action_bar_rtl_enum_nested_and_tier23() {
        let mut session = HeadlessSession::new(math_studio::MathStudioApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Math Studio"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Acciones del Estudio"
                && n.value.as_deref() == Some("3 actions active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Matriz de Estado"
                && n.value.as_deref() == Some("4 cells")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "LCM"
                && n.value.as_deref() == Some("36:ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Data"
                && n.value.as_deref() == Some("sum_b=10 ver=v30 b64u=subjects?_d")
        }));

        // Focus first action_bar pill via Tab, press ArrowRight -> switches to IEEE action & updates matrix_grid!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Acciones del Estudio"
                && n.value.as_deref() == Some("3 actions active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Recip"
                && n.value.as_deref() == Some("0.25:ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Enum"
                && n.value.as_deref() == Some("mode=ieee sc=36 sh=12 u=1")
        }));

        // Toggle RTL -> action_bar Algebra pill flips right AND matrix_grid first cell (Recip) flips right!
        let find_action_pill_x =
            |s: &HeadlessSession<math_studio::MathStudioApp>, label: &str| -> f32 {
                s.semantics()
                    .nodes
                    .iter()
                    .find(|n| n.role == nex_ui_ir::SemanticRole::ToggleButton && n.name == label)
                    .expect("action_bar pill")
                    .bounds
                    .x
            };
        let find_cell_x = |s: &HeadlessSession<math_studio::MathStudioApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ListItem && n.name == label)
                .expect("matrix_grid cell")
                .bounds
                .x
        };
        let pill_ltr = find_action_pill_x(&session, "Algebra");
        let cell_ltr = find_cell_x(&session, "Recip");
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_action_pill_x(&session, "Algebra") > pill_ltr);
        assert!(find_cell_x(&session, "Recip") > cell_ltr);
    }

    #[test]
    fn aot_signal_lab_range_bar_segment_control_rtl_let_else_and_tier24() {
        let mut session = HeadlessSession::new(signal_lab::SignalLabApp::default(), 920, 780);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Signal Lab"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Modo de Senal"
                && n.value.as_deref() == Some("3 segments active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Ventanas de Banda"
                && n.value.as_deref() == Some("3 ranges")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Low"
                && n.value.as_deref() == Some("4..40")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Data"
                && n.value.as_deref() == Some("trunc=alpha beta uniq=3 hot=2")
        }));

        // Focus first segment_control button via Tab, press ArrowRight -> switches to Phase & updates range_bar!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Modo de Senal"
                && n.value.as_deref() == Some("3 segments active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "PhaseA"
                && n.value.as_deref() == Some("15..55")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Mode"
                && n.value.as_deref() == Some("name=phase gain=68 miss=0")
        }));

        // Toggle RTL -> segment_control Gain button flips right AND range_bar PhaseA flips right!
        let find_seg_x = |s: &HeadlessSession<signal_lab::SignalLabApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ToggleButton && n.name == label)
                .expect("segment_control button")
                .bounds
                .x
        };
        let find_range_x = |s: &HeadlessSession<signal_lab::SignalLabApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ListItem && n.name == label)
                .expect("range_bar item")
                .bounds
                .x
        };
        let seg_ltr = find_seg_x(&session, "Gain");
        let range_ltr = find_range_x(&session, "PhaseA");
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_seg_x(&session, "Gain") > seg_ltr);
        assert!(find_range_x(&session, "PhaseA") > range_ltr);
    }

    #[test]
    fn aot_market_desk_candlestick_radio_group_rtl_if_let_expr_and_tier25() {
        let mut session = HeadlessSession::new(market_desk::MarketDeskApp::default(), 920, 820);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Market Desk"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Tipo de Orden"
                && n.value.as_deref() == Some("3 options active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::RadioButton
                && n.name == "Limit"
                && n.value.as_deref() == Some("Maker fee:selected")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Accion de Precio"
                && n.value.as_deref() == Some("3 candles")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "09:00"
                && n.value.as_deref() == Some("O=100 H=112 L=96 C=108:bull")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Order"
                && n.value.as_deref() == Some("mode=limit bps=12 mac=50")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Codec"
                && n.value.as_deref() == Some("shared=1 rle=AAABBBCC")
        }));

        // Focus first radio_group item via Tab, press ArrowRight -> switches to Market & updates candlestick!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Tipo de Orden"
                && n.value.as_deref() == Some("3 options active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "10:00"
                && n.value.as_deref() == Some("O=104 H=118 L=101 C=115:bull")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Order"
                && n.value.as_deref() == Some("mode=market bps=25 mac=50")
        }));

        // Toggle RTL -> radio active dot flips right AND candlestick 10:00 slot flips right!
        let find_radio_dot_x = |s: &HeadlessSession<market_desk::MarketDeskApp>| -> f32 {
            s.last_scene
                .commands
                .iter()
                .find_map(|c| match c {
                    nex_ui_ir::DrawCmd::FillRect { rect, color }
                        if *color == nex_ui_ir::Theme::default().primary
                            && (rect.w - 6.0).abs() < 0.5
                            && (rect.h - 6.0).abs() < 0.5 =>
                    {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("radio active dot")
        };
        let find_candle_x = |s: &HeadlessSession<market_desk::MarketDeskApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ListItem && n.name == label)
                .expect("candlestick item")
                .bounds
                .x
        };
        let dot_ltr = find_radio_dot_x(&session);
        let candle_ltr = find_candle_x(&session, "10:00");
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_radio_dot_x(&session) > dot_ltr);
        assert!(find_candle_x(&session, "10:00") > candle_ltr);
    }

    #[test]
    fn aot_allocator_inspector_meter_bar_tab_strip_rtl_matches_and_tier26() {
        let mut session = HeadlessSession::new(
            allocator_inspector::AllocatorInspectorApp::default(),
            920,
            820,
        );

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Allocator Inspector"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::TabList
                && n.name == "Pool Class"
                && n.value.as_deref() == Some("3 tabs active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::Tab
                && n.name == "Slab (64B)"
                && n.value.as_deref() == Some("selected")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Budget Meters"
                && n.value.as_deref() == Some("3 meters")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Aligned"
                && n.value.as_deref() == Some("128/256 (50%):ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Align"
                && n.value.as_deref() == Some("mode=slab up=128 sz=small")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Data"
                && n.value.as_deref() == Some("d0=64 gt=2 fnv=ok")
        }));
        assert!(session
            .accesskit_tree()
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Slab (64B)") && nex_ui::a11y::is_selected(n) }));

        // Focus first tab_strip item via Tab, press ArrowRight -> switches to Arena & updates meter_bar!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::TabList
                && n.name == "Pool Class"
                && n.value.as_deref() == Some("3 tabs active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Aligned"
                && n.value.as_deref() == Some("384/512 (75%):warn")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Align"
                && n.value.as_deref() == Some("mode=arena up=384 sz=big")
        }));
        assert!(session
            .accesskit_tree()
            .nodes
            .iter()
            .any(|(_, n)| { n.label() == Some("Arena (128B)") && nex_ui::a11y::is_selected(n) }));

        // Toggle RTL -> tab_strip Slab flips right AND meter_bar Aligned flips right!
        let find_tab_x =
            |s: &HeadlessSession<allocator_inspector::AllocatorInspectorApp>, label: &str| -> f32 {
                s.semantics()
                    .nodes
                    .iter()
                    .find(|n| n.role == nex_ui_ir::SemanticRole::Tab && n.name == label)
                    .expect("tab_strip tab")
                    .bounds
                    .x
            };
        let find_meter_x =
            |s: &HeadlessSession<allocator_inspector::AllocatorInspectorApp>, label: &str| -> f32 {
                s.semantics()
                    .nodes
                    .iter()
                    .find(|n| n.role == nex_ui_ir::SemanticRole::ListItem && n.name == label)
                    .expect("meter_bar item")
                    .bounds
                    .x
            };
        let tab_ltr = find_tab_x(&session, "Slab (64B)");
        let meter_ltr = find_meter_x(&session, "Aligned");
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_tab_x(&session, "Slab (64B)") > tab_ltr);
        assert!(find_meter_x(&session, "Aligned") > meter_ltr);
    }

    #[test]
    fn aot_crypto_vault_donut_chart_chip_bar_rtl_and_tier27() {
        let mut session = HeadlessSession::new(crypto_vault::CryptoVaultApp::default(), 920, 860);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Crypto Vault"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Key Tiers"
                && n.value.as_deref() == Some("3 chips active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ToggleButton
                && n.name == "Active"
                && n.value.as_deref() == Some("4:active")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Vault Mix"
                && n.value.as_deref() == Some("3 slices")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "AES"
                && n.value.as_deref() == Some("60 (60%):ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Bits"
                && n.value.as_deref() == Some("mode=active clr=8 iso=4 trl=7")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Float"
                && n.value.as_deref() == Some("rt=ok bin=bin dedup=abcda")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Lists"
                && n.value.as_deref() == Some("w0=3 d0=9 keys=ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Bytes"
                && n.value.as_deref() == Some("idx=7 crc=10673")
        }));

        // Focus first chip_bar item via Tab, press ArrowRight -> switches to Rotating & updates donut_chart!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Key Tiers"
                && n.value.as_deref() == Some("3 chips active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "AES"
                && n.value.as_deref() == Some("50 (50%):ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Bits"
                && n.value.as_deref() == Some("mode=rotating clr=32 iso=8 trl=15")
        }));

        // Toggle RTL -> chip_bar Active flips right AND donut_chart AES flips right!
        let find_chip_x = |s: &HeadlessSession<crypto_vault::CryptoVaultApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ToggleButton && n.name == label)
                .expect("chip_bar chip")
                .bounds
                .x
        };
        let find_slice_x =
            |s: &HeadlessSession<crypto_vault::CryptoVaultApp>, label: &str| -> f32 {
                s.semantics()
                    .nodes
                    .iter()
                    .find(|n| n.role == nex_ui_ir::SemanticRole::ListItem && n.name == label)
                    .expect("donut_chart slice")
                    .bounds
                    .x
            };
        let chip_ltr = find_chip_x(&session, "Active");
        let slice_ltr = find_slice_x(&session, "AES");
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_chip_x(&session, "Active") > chip_ltr);
        assert!(find_slice_x(&session, "AES") > slice_ltr);
        assert!(!session
            .last_scene
            .commands
            .iter()
            .any(|c| matches!(c, nex_ui_ir::DrawCmd::PushClip { .. })));
    }

    #[test]
    fn aot_wire_codec_exact_width_hex_dump_meter_bar_and_rtl() {
        let mut session = HeadlessSession::new(wire_codec::WireCodecApp::default(), 920, 860);

        let labels = semantic_labels(&session);
        assert!(labels.iter().any(|l| l == "NEXARY Wire Codec"));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Protocolo Wire"
                && n.value.as_deref() == Some("3 segments active=0")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Trama Binaria BE"
                && n.value.as_deref() == Some("2 rows")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "0000"
                && n.value.as_deref() == Some("022a01bb00000401beef|quic v2")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "0008"
                && n.value.as_deref() == Some("p=443 s=1025|crc=48879")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Escala y Cabecera"
                && n.value.as_deref() == Some("3 meters")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Scale"
                && n.value.as_deref() == Some("60/100 (60%):ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Flags"
                && n.value.as_deref() == Some("42/255 (16%):info")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Version"
                && n.value.as_deref() == Some("2/4 (50%):ok")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Header"
                && n.value.as_deref() == Some("v=2 f=42 p=443")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Wire"
                && n.value.as_deref() == Some("seq=1025 crc=48879")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Width"
                && n.value.as_deref() == Some("u64=50347 wrap=42 i32=98")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Factor"
                && n.value.as_deref() == Some("pct=60 proto=quic port=ok")
        }));

        // Focus first segment_control item via Tab, press ArrowRight -> switches to gRPC!
        session.focus_next();
        assert!(session.press_arrow_right());
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::List
                && n.name == "Protocolo Wire"
                && n.value.as_deref() == Some("3 segments active=1")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "0000"
                && n.value.as_deref() == Some("035520fb00010004cafe|grpc v3")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Scale"
                && n.value.as_deref() == Some("80/100 (80%):warn")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Header"
                && n.value.as_deref() == Some("v=3 f=85 p=8443")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Wire"
                && n.value.as_deref() == Some("seq=65540 crc=51966")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Width"
                && n.value.as_deref() == Some("u64=125949 wrap=85 i32=116")
        }));
        assert!(session.semantics().nodes.iter().any(|n| {
            n.role == nex_ui_ir::SemanticRole::ListItem
                && n.name == "Factor"
                && n.value.as_deref() == Some("pct=80 proto=grpc port=ok")
        }));

        // Toggle RTL -> segment_control QUIC flips right AND meter_bar Scale flips right!
        let find_seg_x = |s: &HeadlessSession<wire_codec::WireCodecApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ToggleButton && n.name == label)
                .expect("segment_control button")
                .bounds
                .x
        };
        let find_meter_x = |s: &HeadlessSession<wire_codec::WireCodecApp>, label: &str| -> f32 {
            s.semantics()
                .nodes
                .iter()
                .find(|n| n.role == nex_ui_ir::SemanticRole::ListItem && n.name == label)
                .expect("meter_bar item")
                .bounds
                .x
        };
        let seg_ltr = find_seg_x(&session, "QUIC");
        let meter_ltr = find_meter_x(&session, "Scale");
        session.app.on_action("toggle_rtl");
        session.render_frame();
        assert_eq!(session.app.theme().direction, nex_ui_ir::TextDirection::Rtl);
        assert!(find_seg_x(&session, "QUIC") > seg_ltr);
        assert!(find_meter_x(&session, "Scale") > meter_ltr);
        assert!(!session
            .last_scene
            .commands
            .iter()
            .any(|c| matches!(c, nex_ui_ir::DrawCmd::PushClip { .. })));
    }
}
