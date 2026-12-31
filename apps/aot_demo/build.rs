#![forbid(unsafe_code)]

use nex_codegen_rust::emit_rust_app_module;
use nex_mir::lower_and_check;
use nex_sema::{analyze_with_policy, CompilePolicy};
use nex_shield::AppManifest;
use nex_syntax::parse;
use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

fn compile_nex_app(
    manifest_dir: &Path,
    out_dir: &Path,
    rel_nex: &str,
    rel_manifest: Option<&str>,
    out_file: &str,
) -> Result<(), Box<dyn Error>> {
    let src_path = manifest_dir.join(rel_nex);
    println!("cargo:rerun-if-changed={}", src_path.display());

    let policy = match rel_manifest {
        Some(mrel) => {
            let mpath = manifest_dir.join(mrel);
            println!("cargo:rerun-if-changed={}", mpath.display());
            let raw = fs::read_to_string(&mpath)?;
            let manifest = AppManifest::parse_json(&raw)?;
            manifest.to_compile_policy(None)
        }
        None => CompilePolicy::default(),
    };

    let src = fs::read_to_string(&src_path)?;
    let ast = parse(&src).map_err(|diags| format!("{rel_nex} parse error: {diags:?}"))?;
    let hir = analyze_with_policy(&ast, &policy)
        .map_err(|diags| format!("{rel_nex} sema error: {diags:?}"))?;
    let mir = lower_and_check(&hir).map_err(|diags| format!("{rel_nex} mir error: {diags:?}"))?;
    let code = emit_rust_app_module(&mir)?;

    fs::write(out_dir.join(out_file), code)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);

    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../task_state.nex",
        None,
        "task_monitor.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../release_checklist.nex",
        None,
        "release_checklist.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../reactive_counter.nex",
        None,
        "reactive_counter.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../todo_list.nex",
        None,
        "todo_board.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../persistent_counter.nex",
        Some("../persistent_counter_manifest.json"),
        "persistent_counter.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../system_monitor.nex",
        None,
        "system_monitor.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../incident_board.nex",
        None,
        "incident_board.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../control_panel.nex",
        Some("../control_panel_manifest.json"),
        "control_panel.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../fleet_monitor.nex",
        None,
        "fleet_monitor.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../log_explorer.nex",
        None,
        "log_explorer.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../incident_console.nex",
        None,
        "incident_console.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../telemetry_studio.nex",
        None,
        "telemetry_studio.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../audit_viewer.nex",
        None,
        "audit_viewer.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../release_gate.nex",
        None,
        "release_gate.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../deploy_orchestrator.nex",
        None,
        "deploy_orchestrator.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../package_registry.nex",
        None,
        "package_registry.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../ci_pipeline.nex",
        None,
        "ci_pipeline.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../metrics_workbench.nex",
        None,
        "metrics_workbench.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../network_profiler.nex",
        None,
        "network_profiler.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../cluster_cockpit.nex",
        None,
        "cluster_cockpit.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../release_timeline.nex",
        None,
        "release_timeline.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../cost_analyzer.nex",
        None,
        "cost_analyzer.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../slo_observer.nex",
        None,
        "slo_observer.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../config_diff_studio.nex",
        None,
        "config_diff_studio.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../trace_profiler.nex",
        None,
        "trace_profiler.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../release_board.nex",
        None,
        "release_board.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../roadmap_planner.nex",
        None,
        "roadmap_planner.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../packet_lab.nex",
        None,
        "packet_lab.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../codec_inspector.nex",
        None,
        "codec_inspector.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../math_studio.nex",
        None,
        "math_studio.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../signal_lab.nex",
        None,
        "signal_lab.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../market_desk.nex",
        None,
        "market_desk.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../allocator_inspector.nex",
        None,
        "allocator_inspector.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../crypto_vault.nex",
        None,
        "crypto_vault.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../wire_codec.nex",
        None,
        "wire_codec.rs",
    )?;
    Ok(())
}
