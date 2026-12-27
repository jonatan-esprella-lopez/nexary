#![forbid(unsafe_code)]

use nex_codegen_rust::emit_rust_app_module;
use nex_mir::lower_and_check;
use nex_sema::analyze;
use nex_syntax::parse;
use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

fn compile_nex_app(
    manifest_dir: &std::path::Path,
    out_dir: &std::path::Path,
    rel_nex: &str,
    out_file: &str,
) -> Result<(), Box<dyn Error>> {
    let src_path = manifest_dir.join(rel_nex);
    println!("cargo:rerun-if-changed={}", src_path.display());

    let src = fs::read_to_string(&src_path)?;
    let ast = parse(&src).map_err(|diags| format!("{rel_nex} parse error: {diags:?}"))?;
    let hir = analyze(&ast).map_err(|diags| format!("{rel_nex} sema error: {diags:?}"))?;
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
        "task_monitor.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../release_checklist.nex",
        "release_checklist.rs",
    )?;
    compile_nex_app(
        &manifest_dir,
        &out_dir,
        "../reactive_counter.nex",
        "reactive_counter.rs",
    )?;
    Ok(())
}
