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
}
