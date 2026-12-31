#![forbid(unsafe_code)]

//! `nexary` CLI (`docs/03_herramientas_producto.md`, NX-007).
//! Exit codes: 0 = ok, 1 = user/validation error, 2 = internal error.

mod compliance;
mod docgen;
mod native_fast;
mod repl;

use nex_arena::{
    run_e04_experiment, run_perceus_collection_benchmark, E04Report, PerceusCollectionBenchReport,
};
use nex_bench::{run_suite, samples_to_csv};
use nex_codegen_rust::{emit_rust, emit_rust_app, emit_rust_proven_fast};
use nex_core::http::{CancelToken, HttpMethod, HttpRequest, HttpTransport, LiveHttpsClient};
use nex_core::storage::SqliteKvStore;
use nex_cranelift::{
    compile_binary_i64_fn, compile_nullary_i64_fn, compile_quaternary_i64_fn,
    compile_ternary_i64_fn, compile_unary_i64_fn, emit_object_bytes, E11BackendReport,
};
use nex_gpu::canvas::render_display_list_offscreen;
use nex_gpu::{run_e07_experiment, E07ParityResult};
use nex_hub::{PackageRegistry, PackageRelease, SemVer};
use nex_mir::{
    eval_pure_view, evaluate, evaluate_with_host_io, lower_and_check, run_property_tests,
    run_unit_tests, AppRuntime, HostIo, KvStore, MemoryKvStore, MirProgram, NetClient,
    OfflineNetClient, PropertyTestResult, RenderedViewItem, UnitTestResult,
};
use nex_platform::TargetOs;
use nex_query::{
    check_file_dag_incremental_with_packages, check_workspace_incremental,
    discover_package_roots_for_file, plan_changed_tests, project_compile_policy,
    resolve_project_or_file, run_e10_scaling, save_test_snapshot, BuildStats, E10ScalingReport,
    ResolvedTarget,
};
use nex_sandbox::{run_pure_wasm_i64, run_sandboxed_i64, run_signed_sandboxed_i64};
use nex_sema::{analyze, analyze_with_policy, CompilePolicy, Effect};
use nex_shield::{
    build_sbom, sha256_hex, sign_bundle, sign_plugin, verify_bundle_signature, AppManifest,
    BundleSignature, CapabilityBroker, FileGrant, NetworkGrant, PluginSignature,
    ProvenanceAttestation, SbomComponent,
};
use nex_syntax::{format_source, load_program_with_package_imports, parse, Diagnostic};
use nex_ui::{desktop::run_desktop_window, CanvasApp, HeadlessSession};
use nex_ui_ir::{build_scene, Theme, UiNode, UiNodeKind};
use nex_verify::{
    certify_mir_proofs, run_all_invariants, verify_contracts_bounded, ContractCheckReport,
    VerifyReport,
};
use nex_wasm::{
    emit_wasm_bytes, emit_wasm_bytes_for_fn, emit_wasm_component_bytes, emit_wit_interface,
};
use serde::Serialize;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

#[derive(Debug, Serialize)]
struct JsonResult<T: Serialize> {
    ok: bool,
    command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    diagnostics: Vec<Diagnostic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Step budget of `nexary run`: stops runaway loops without limiting real programs.
const RUN_MAX_STEPS: usize = 2_000_000_000;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print_help();
        return ExitCode::SUCCESS;
    }

    // Everything after `--` belongs to the `.nex` program, not to this CLI.
    let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let program_args = args.get(split + 1..).unwrap_or_default();
    let args = &args[..split];
    if args.is_empty() {
        print_help();
        return ExitCode::from(1);
    }
    let json_mode = args.iter().any(|a| a == "--json");
    let cmd = args[0].as_str();
    let rest = &args[1..];

    let code = match cmd {
        "new" => cmd_new(rest, json_mode),
        "check" => cmd_check(rest, json_mode),
        "build" => cmd_build(rest, json_mode),
        "run" => cmd_run(rest, program_args, json_mode),
        "test" => cmd_test(rest, json_mode),
        "fmt" => cmd_fmt(rest, json_mode),
        "doc" => cmd_doc(rest, json_mode),
        "doctor" => cmd_doctor(json_mode),
        "bench" => cmd_bench(rest, json_mode),
        "audit" => cmd_audit(rest, json_mode),
        "compliance" => cmd_compliance(rest, json_mode),
        "verify" => cmd_verify(rest, json_mode),
        "package" => cmd_package(rest, json_mode),
        "pkg" => cmd_pkg(rest, json_mode),
        "ui-ir" => cmd_ui_ir(rest, json_mode),
        "preview" => cmd_preview(rest, json_mode),
        "plugin" => cmd_plugin(rest, json_mode),
        "repl" => cmd_repl(rest, json_mode),
        "experiments" => cmd_experiments(json_mode),
        _ => {
            emit_err(
                cmd,
                json_mode,
                vec![],
                format!("subcomando desconocido: '{cmd}'"),
            );
            1
        }
    };

    ExitCode::from(code)
}

fn print_help() {
    println!(
        "nexary 0.1.0 — NEXARY Platform CLI\n\
         \n\
         USO:\n\
           nexary new <dir> [--template counter|inventory|app|workspace] [--json]\n\
           nexary check [file.nex | project_dir | nexary.toml] [--manifest manifest.json] [--target <t>] [--incremental] [--strict-contracts] [--json]\n\
           nexary build [file.nex | project_dir | nexary.toml] [-o out.rs|out.exe] [--app] [--compile] [--native-fast] [--proven-fast] [--emit-obj out.obj] [--emit-wasm out.wasm] [--emit-component out.wasm] [--emit-wit out.wit] [--manifest manifest.json] [--target <t>] [--json]\n\
           nexary run [file.nex | project_dir | nexary.toml] [--eval|--native|--cranelift|--wasm] [--fn name] [--arg i64] [--arg2 i64] [--arg3 i64] [--arg4 i64] [--manifest manifest.json] [--allow-fs] [--db rel_name.db] [-- args...]\n\
           nexary test [file.nex | project_dir | conformance_dir] [--manifest manifest.json] [--json]\n\
           nexary fmt <file.nex> [--check]\n\
           nexary doc [file.nex | project_dir | workspace_dir] [-o out.md | out_dir] [--manifest manifest.json] [--json]\n\
           nexary doctor [--json]\n\
           nexary bench [--output samples.csv] [--reps 30] [--json]\n\
           nexary audit [--manifest manifest.json] [--workspace .] [--verify-bundle sig.json --sign-key key] [--json]\n\
           nexary compliance [--manifest manifest.json] [--workspace .] [--out report.json] [--json]\n\
           nexary verify [--conformance dir] [--deep] [--contracts <file.nex> [--strict-contracts]] [--reproducible <file.nex>] [--json]\n\
           nexary package <app_dir> [--out dist] [--target windows] [--sign-key key] [--json]\n\
           nexary pkg <publish|resolve|yank|list> [project_dir | name@ver] --registry reg.json [--publisher id] [--lockfile lock.json] [--json]\n\
           nexary ui-ir <file.nex> [--manifest manifest.json] [--json]\n\
           nexary preview <file.nex> [--headless] [--gpu] [--watch] [--manifest manifest.json] [--db rel_name.db] [--json]\n\
           nexary plugin <plugin.wasm|wat> --manifest manifest.json --id <id> --fn <export> [--arg <i64>] [--sig sig.json --sign-key key | --write-sig sig.json --sign-key key] [--json]\n\
           nexary repl [-e <code...>] [--json]\n\
           nexary experiments [--json]\n"
    );
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].as_str())
}

fn first_positional(args: &[String]) -> Option<&str> {
    let mut skip_next = false;
    for a in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if matches!(
            a.as_str(),
            "--template"
                | "--manifest"
                | "--target"
                | "-o"
                | "--output"
                | "--emit-obj"
                | "--emit-wasm"
                | "--emit-wit"
                | "--db"
                | "--id"
                | "--fn"
                | "--arg"
                | "--arg2"
                | "--arg3"
                | "--arg4"
                | "--reps"
                | "--workspace"
                | "--conformance"
                | "--contracts"
                | "--reproducible"
                | "--sign-key"
                | "--sig"
                | "--write-sig"
                | "--verify-bundle"
                | "--registry"
                | "--publisher"
                | "--lockfile"
                | "--out"
                | "--cache"
        ) {
            skip_next = true;
            continue;
        }
        if !a.starts_with('-') {
            return Some(a.as_str());
        }
    }
    None
}

fn emit_ok<T: Serialize>(cmd: &str, json_mode: bool, data: T, human: &str) {
    if json_mode {
        let payload = JsonResult {
            ok: true,
            command: cmd.to_string(),
            data: Some(data),
            diagnostics: Vec::new(),
            error: None,
        };
        if let Ok(s) = serde_json::to_string_pretty(&payload) {
            println!("{s}");
        }
    } else if !human.is_empty() {
        println!("{human}");
    }
}

fn enrich_diagnostics(diags: &mut [Diagnostic], file: Option<&str>) {
    for d in diags.iter_mut() {
        if let Some(f) = file {
            d.set_patch_file(f);
            if d.suggested_command().is_none() {
                let cmd = if d.code == "NX500" && d.message.contains("'fs'") {
                    format!("nexary check {f} --allow-fs --json")
                } else if d.code == "NX100" || d.code == "NX200" {
                    format!("nexary fmt {f}")
                } else {
                    format!("nexary check {f} --incremental --json")
                };
                *d = d.clone().with_suggested_command(cmd);
            } else if let Some(existing) = d.suggested_command().map(ToString::to_string) {
                if existing.contains("<file>") {
                    *d = d
                        .clone()
                        .with_suggested_command(existing.replace("<file>", f));
                }
            }
        }
    }
}

fn emit_err(cmd: &str, json_mode: bool, diags: Vec<Diagnostic>, msg: String) {
    if json_mode {
        let payload: JsonResult<()> = JsonResult {
            ok: false,
            command: cmd.to_string(),
            data: None,
            diagnostics: diags,
            error: Some(msg),
        };
        if let Ok(s) = serde_json::to_string_pretty(&payload) {
            println!("{s}");
        }
    } else {
        for d in &diags {
            eprintln!("{d}");
        }
        if diags.is_empty() {
            eprintln!("error: {msg}");
        }
    }
}

fn load_policy(args: &[String]) -> Result<CompilePolicy, String> {
    let mut policy = load_manifest_policy(args)?;
    if args.iter().any(|a| a == "--allow-fs") {
        policy.allowed_capabilities.insert(Effect::Fs);
    }
    Ok(policy)
}

fn load_manifest_policy(args: &[String]) -> Result<CompilePolicy, String> {
    let target = flag_value(args, "--target").map(|s| s.to_string());
    if let Some(mpath) = flag_value(args, "--manifest") {
        let raw = fs::read_to_string(mpath).map_err(|e| format!("no se pudo leer {mpath}: {e}"))?;
        let manifest = AppManifest::parse_json(&raw).map_err(|e| e.to_string())?;
        Ok(manifest.to_compile_policy(target))
    } else {
        Ok(CompilePolicy {
            target,
            ..Default::default()
        })
    }
}

/// Real files, stdin and arguments for interpreted programs. The compiler has already checked
/// that the program holds the capabilities it uses.
#[derive(Debug)]
struct CliHostIo {
    files: FileGrant,
    program_args: Vec<String>,
}

impl CliHostIo {
    fn new(program_args: &[String]) -> Result<Self, String> {
        let manifest = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.nexary.cli.run", "version": "0.1.0"},
              "targets": ["windows", "linux"],
              "capabilities": {"filesystem": {"scope": "user_selected"}},
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .map_err(|e| e.to_string())?;
        let cwd = env::current_dir().map_err(|e| e.to_string())?;
        let files = CapabilityBroker::new(manifest)
            .and_then(|broker| broker.grant_filesystem(cwd))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            files,
            program_args: program_args.to_vec(),
        })
    }

    fn resolve(&self, path: &str) -> Result<PathBuf, String> {
        self.files
            .resolve_relative(Path::new(path))
            .map_err(|_| format!("ruta no permitida: '{path}'"))
    }
}

impl HostIo for CliHostIo {
    fn read_file(&self, path: &str) -> Result<String, String> {
        fs::read_to_string(self.resolve(path)?).map_err(|e| e.to_string())
    }

    fn write_file(&self, path: &str, contents: &str) -> Result<(), String> {
        fs::write(self.resolve(path)?, contents).map_err(|e| e.to_string())
    }

    fn read_stdin(&self) -> Result<String, String> {
        std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())
    }

    fn args(&self) -> Vec<String> {
        self.program_args.clone()
    }
}

#[derive(Debug)]
struct CliSqliteKv(SqliteKvStore);

impl KvStore for CliSqliteKv {
    fn put(&mut self, key: &str, value: i64) -> Result<(), String> {
        self.0.put(key, value).map_err(|e| e.to_string())
    }

    fn get(&self, key: &str) -> Result<Option<i64>, String> {
        self.0.get(key).map_err(|e| e.to_string())
    }
}

fn open_cli_sqlite_kv(args: &[String]) -> Result<Option<CliSqliteKv>, String> {
    let Some(db_rel) = flag_value(args, "--db") else {
        return Ok(None);
    };
    let Some(mpath) = flag_value(args, "--manifest") else {
        return Err("--db requiere --manifest con capacidad filesystem autorizada".to_string());
    };
    let raw = fs::read_to_string(mpath).map_err(|e| e.to_string())?;
    let manifest = AppManifest::parse_json(&raw).map_err(|e| e.to_string())?;
    let broker = CapabilityBroker::new(manifest).map_err(|e| e.to_string())?;
    let base_root = Path::new(mpath)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(".nexary_data");
    let grant = broker
        .grant_filesystem(base_root)
        .map_err(|e| e.to_string())?;
    let sqlite =
        SqliteKvStore::open_with_grant(&grant, Path::new(db_rel)).map_err(|e| e.to_string())?;
    Ok(Some(CliSqliteKv(sqlite)))
}

#[derive(Debug)]
struct CliLiveNet {
    client: LiveHttpsClient,
    grant: NetworkGrant,
}

impl NetClient for CliLiveNet {
    fn get_status(&self, url: &str) -> Result<i64, String> {
        let req = HttpRequest {
            method: HttpMethod::Get,
            url: url.to_string(),
            body: Vec::new(),
            timeout: std::time::Duration::from_secs(5),
            max_response_bytes: 1_048_576,
            cancel: CancelToken::default(),
        };
        let resp = self
            .client
            .execute(&self.grant, &req)
            .map_err(|e| e.to_string())?;
        Ok(i64::from(resp.status))
    }
}

fn open_cli_net_client(args: &[String]) -> Result<Box<dyn NetClient>, String> {
    let Some(mpath) = flag_value(args, "--manifest") else {
        return Ok(Box::new(OfflineNetClient));
    };
    let raw = fs::read_to_string(mpath).map_err(|e| e.to_string())?;
    let manifest = AppManifest::parse_json(&raw).map_err(|e| e.to_string())?;
    let broker = CapabilityBroker::new(manifest).map_err(|e| e.to_string())?;
    match broker.grant_network() {
        Ok(grant) => Ok(Box::new(CliLiveNet {
            client: LiveHttpsClient::new(),
            grant,
        })),
        Err(_) => Ok(Box::new(OfflineNetClient)),
    }
}

fn compile_file(
    path: &Path,
    policy: &CompilePolicy,
) -> Result<MirProgram, (Vec<Diagnostic>, String)> {
    let pkg_roots = discover_package_roots_for_file(path).map_err(|msg| (Vec::new(), msg))?;
    let ast = load_program_with_package_imports(path, &pkg_roots)
        .map_err(|d| (vec![d.clone()], d.to_string()))?;
    let hir = analyze_with_policy(&ast, policy).map_err(|d| (vec![d.clone()], d.to_string()))?;
    let mir = lower_and_check(&hir).map_err(|d| (vec![d.clone()], d.to_string()))?;
    Ok(mir)
}

fn cmd_new(args: &[String], json_mode: bool) -> u8 {
    let Some(dir) = first_positional(args) else {
        emit_err(
            "new",
            json_mode,
            vec![],
            "especifica directorio de destino".to_string(),
        );
        return 1;
    };
    let template = flag_value(args, "--template").unwrap_or("counter");
    let root = PathBuf::from(dir);
    if template == "workspace" {
        let lib_src = root.join("packages/core_lib/src");
        let app_src = root.join("packages/app_cli/src");
        if let Err(e) = fs::create_dir_all(&lib_src).and_then(|()| fs::create_dir_all(&app_src)) {
            emit_err("new", json_mode, vec![], e.to_string());
            return 2;
        }
        let ws_toml = "# NEXARY multi-package workspace\n[workspace]\nmembers = [\"packages/core_lib\", \"packages/app_cli\"]\n";
        let lib_toml = "[package]\nname = \"core_lib\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\nmanifest = \"manifest.json\"\n\n[build]\ntargets = [\"windows\", \"linux\"]\nincremental = true\n";
        let app_toml = "[package]\nname = \"app_cli\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\nmanifest = \"manifest.json\"\n\n[build]\ntargets = [\"windows\", \"linux\"]\nincremental = true\n\n[dependencies]\ncore_lib = \"^0.1.0\"\n";
        let deny_manifest = |id: &str| {
            format!(
                "{{\n  \"schema_version\": 1,\n  \"application\": {{\"id\": \"{id}\", \"version\": \"0.1.0\"}},\n  \"targets\": [\"windows\", \"linux\"],\n  \"capabilities\": {{\n    \"camera\": false,\n    \"microphone\": false,\n    \"location\": false\n  }},\n  \"plugins\": {{\"default_policy\": \"deny\", \"allow\": []}},\n  \"resources\": {{\"cache_budget_bytes\": 8388608}}\n}}\n"
            )
        };
        let lib_code = r#"// Shared verified library in NEXARY workspace
fn bounded_scale(x: i64, factor: i64) -> i64
    requires(x >= -1000 && x <= 1000 && factor >= 0 && factor <= 10)
    ensures(result >= 0 && result <= 10000)
{
    let nonneg = clamp(x, 0, 1000);
    return nonneg * factor;
}
"#;
        let lib_main = r#"import "./lib.nex";

print(bounded_scale(25, 4));

test "core_lib_bounded_scale" {
    assert_eq(bounded_scale(-5, 3), 0);
    assert_eq(bounded_scale(25, 4), 100);
}
"#;
        let app_main = r#"import "@core_lib/src/lib.nex";

fn compute_score(raw: i64) -> i64
    requires(raw >= -1000 && raw <= 1000)
    ensures(result >= 0 && result <= 10000)
{
    return bounded_scale(raw, 5);
}

print(compute_score(40));

test "app_cli_uses_core_lib" {
    assert_eq(compute_score(40), 200);
    assert_eq(compute_score(-10), 0);
}
"#;
        let writes: Vec<(PathBuf, String)> = vec![
            (root.join("nexary.toml"), ws_toml.to_string()),
            (
                root.join("packages/core_lib/nexary.toml"),
                lib_toml.to_string(),
            ),
            (
                root.join("packages/core_lib/manifest.json"),
                deny_manifest("org.example.nexary.core_lib"),
            ),
            (lib_src.join("lib.nex"), lib_code.to_string()),
            (lib_src.join("main.nex"), lib_main.to_string()),
            (
                root.join("packages/app_cli/nexary.toml"),
                app_toml.to_string(),
            ),
            (
                root.join("packages/app_cli/manifest.json"),
                deny_manifest("org.example.nexary.app_cli"),
            ),
            (app_src.join("main.nex"), app_main.to_string()),
        ];
        for (p, content) in writes {
            if let Err(e) = fs::write(&p, content) {
                emit_err("new", json_mode, vec![], e.to_string());
                return 2;
            }
        }
        #[derive(Serialize)]
        struct NewWsOut {
            directory: String,
            template: String,
            members: Vec<String>,
        }
        emit_ok(
            "new",
            json_mode,
            NewWsOut {
                directory: root.display().to_string(),
                template: "workspace".to_string(),
                members: vec![
                    "packages/core_lib".to_string(),
                    "packages/app_cli".to_string(),
                ],
            },
            &format!(
                "Workspace NEXARY multi-paquete creado en {}",
                root.display()
            ),
        );
        return 0;
    }
    if let Err(e) = fs::create_dir_all(root.join("src")) {
        emit_err("new", json_mode, vec![], e.to_string());
        return 2;
    }

    let (nex_src, manifest_json) = match template {
        "app" => (
            r#"// NEXARY reactive Canvas app template (WCAG 2.2 + Shield deny-by-default)
fn clamp_step(v: i64) -> i64
    requires(v >= -1000 && v <= 1000)
    ensures(result >= 0 && result <= 100)
{
    if v < 0 {
        return 0;
    }
    if v > 100 {
        return 100;
    }
    return v;
}

fn status_kind(level: i64) -> String {
    if level >= 80 {
        return "warning";
    }
    return "info";
}

app StarterApp {
    theme high_contrast(hc_mode);

    state level: i64 = 25;
    state mode_idx: i64 = 0;
    state hc_mode: bool = false;

    on "inc" {
        level = clamp_step(level + 25);
    }

    on "reset" {
        level = 0;
    }

    on "mode_0" {
        mode_idx = 0;
    }

    on "mode_1" {
        mode_idx = 1;
    }

    on "toggle_hc" {
        hc_mode = !hc_mode;
    }

    view {
        heading("NEXARY Starter App");
        banner(status_kind(level), "Nivel actual: " + to_string(level) + "%");
        progress("Progreso", level);
        select("Modo", ["Estandar", "Diagnostico"], mode_idx, "mode_");
        row {
            button("+25%", "inc");
            button("Reiniciar", "reset");
        }
        checkbox("Alto Contraste", hc_mode, "toggle_hc");
    }
}

test "starter_app_clamp_step" {
    assert_eq(clamp_step(-10), 0);
    assert_eq(clamp_step(50), 50);
    assert_eq(clamp_step(200), 100);
}
"#,
            r#"{
  "schema_version": 1,
  "application": {"id": "org.example.nexary.app", "version": "0.1.0"},
  "targets": ["windows", "linux"],
  "capabilities": {
    "camera": false,
    "microphone": false,
    "location": false
  },
  "plugins": {"default_policy": "deny", "allow": []},
  "resources": {"cache_budget_bytes": 16777216}
}
"#,
        ),
        "inventory" => (
            "// NEXARY inventory template\nfn total_cents(qty: i64, unit_cents: i64) -> i64 {\n    return qty * unit_cents;\n}\nlet total = total_cents(12, 450);\nprint(\"Inventory total cents:\");\nprint(total);\n",
            r#"{
  "schema_version": 1,
  "application": {"id": "org.example.nexary.inventory", "version": "0.1.0"},
  "targets": ["windows", "linux"],
  "capabilities": {
    "filesystem": {"scope": "app_data"},
    "network": {"allowed_hosts": ["api.example.com"], "https_only": true},
    "camera": false,
    "microphone": false,
    "location": false
  },
  "plugins": {"default_policy": "deny", "allow": []},
  "resources": {"cache_budget_bytes": 16777216}
}
"#,
        ),
        _ => (
            "// NEXARY counter template\nlet initial = 40;\nlet count = initial + 2;\nprint(\"Nexary\");\nprint(count);\nprint(true);\n",
            r#"{
  "schema_version": 1,
  "application": {"id": "org.example.nexary.counter", "version": "0.1.0"},
  "targets": ["windows", "linux"],
  "capabilities": {
    "camera": false,
    "microphone": false,
    "location": false
  },
  "plugins": {"default_policy": "deny", "allow": []},
  "resources": {"cache_budget_bytes": 8388608}
}
"#,
        ),
    };

    if let Err(e) = fs::write(root.join("src/main.nex"), nex_src) {
        emit_err("new", json_mode, vec![], e.to_string());
        return 2;
    }
    if let Err(e) = fs::write(root.join("manifest.json"), manifest_json) {
        emit_err("new", json_mode, vec![], e.to_string());
        return 2;
    }
    let pkg_name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("nexary_app");
    let nexary_toml = format!(
        "[package]\n\
         name = \"{pkg_name}\"\n\
         version = \"0.1.0\"\n\
         entry = \"src/main.nex\"\n\
         manifest = \"manifest.json\"\n\n\
         [build]\n\
         targets = [\"windows\", \"linux\"]\n\
         incremental = true\n"
    );
    if let Err(e) = fs::write(root.join("nexary.toml"), nexary_toml) {
        emit_err("new", json_mode, vec![], e.to_string());
        return 2;
    }

    #[derive(Serialize)]
    struct NewOut {
        directory: String,
        template: String,
    }
    emit_ok(
        "new",
        json_mode,
        NewOut {
            directory: root.display().to_string(),
            template: template.to_string(),
        },
        &format!("Proyecto NEXARY ({template}) creado en {}", root.display()),
    );
    0
}

fn policy_fingerprint(args: &[String]) -> String {
    let mut mat = Vec::new();
    if let Some(mpath) = flag_value(args, "--manifest") {
        if let Ok(mbytes) = fs::read(mpath) {
            mat.extend_from_slice(&mbytes);
        }
    }
    mat.push(0);
    if let Some(t) = flag_value(args, "--target") {
        mat.extend_from_slice(t.as_bytes());
    }
    sha256_hex(&mat)
}

fn resolve_single_entry_and_policy(
    args: &[String],
    cmd: &str,
) -> Result<(PathBuf, CompilePolicy), String> {
    let raw_target = first_positional(args)
        .map(PathBuf::from)
        .or_else(|| {
            Path::new("nexary.toml")
                .is_file()
                .then(|| PathBuf::from("."))
        })
        .ok_or_else(|| {
            format!("especifica archivo .nex o directorio con nexary.toml para '{cmd}'")
        })?;

    let target_flag = flag_value(args, "--target").map(ToString::to_string);
    let override_manifest = flag_value(args, "--manifest").map(Path::new);

    match resolve_project_or_file(&raw_target)? {
        ResolvedTarget::SingleFile(p) => {
            let policy = load_policy(args)?;
            Ok((p, policy))
        }
        ResolvedTarget::Project(proj) => {
            let (policy, _) = project_compile_policy(&proj, override_manifest, target_flag)?;
            Ok((proj.entry, policy))
        }
        ResolvedTarget::Workspace(_) => Err(format!(
            "'{cmd}' requiere un archivo .nex o paquete concreto (usa 'nexary check' o 'nexary test' para workspaces completos)"
        )),
    }
}

fn contracts_verdict(all_proven: bool) -> &'static str {
    if all_proven {
        "OK"
    } else {
        "SIN DEMOSTRAR"
    }
}

fn append_unproven(human: &mut String, unproven: &[String]) {
    if !unproven.is_empty() {
        human.push_str("\n  no demostradas (pueden ser falsas): ");
        human.push_str(&unproven.join(" | "));
    }
}

fn strict_contracts_error(label: &str, report: &ContractCheckReport) -> String {
    format!(
        "STRICT CONTRACTS FAILED ({label}): {}/{} universally_proven; pendientes: {}",
        report.universally_proven_functions,
        report.functions_with_contracts(),
        report.unproven_descriptions().join(" | ")
    )
}

fn enforce_strict_contracts(label: &str, mir: &MirProgram) -> Result<(usize, usize), String> {
    let report = verify_contracts_bounded(mir)?;
    if !report.all_contracts_hold {
        return Err(strict_contracts_error(label, &report));
    }
    Ok((
        report.functions_checked,
        report.universally_proven_functions,
    ))
}

fn cmd_check(args: &[String], json_mode: bool) -> u8 {
    let check_t0 = std::time::Instant::now();
    let raw_target = first_positional(args).map(PathBuf::from).or_else(|| {
        Path::new("nexary.toml")
            .is_file()
            .then(|| PathBuf::from("."))
    });
    let Some(target_path) = raw_target else {
        emit_err(
            "check",
            json_mode,
            vec![],
            "especifica archivo .nex o directorio con nexary.toml".to_string(),
        );
        return 1;
    };
    let resolved = match resolve_project_or_file(&target_path) {
        Ok(r) => r,
        Err(e) => {
            emit_err("check", json_mode, vec![], e);
            return 1;
        }
    };
    let target_flag = flag_value(args, "--target").map(ToString::to_string);
    let strict_contracts = args.iter().any(|a| a == "--strict-contracts");
    let cache_path = env::temp_dir().join("nexary_dag_cache_v3");

    if let ResolvedTarget::Workspace(ws) = resolved {
        return match check_workspace_incremental(&ws, target_flag.clone(), &cache_path) {
            Ok(rep) => {
                if strict_contracts {
                    for member in &ws.members {
                        let (policy, _) =
                            match project_compile_policy(member, None, target_flag.clone()) {
                                Ok(pair) => pair,
                                Err(e) => {
                                    emit_err("check", json_mode, vec![], e);
                                    return 1;
                                }
                            };
                        let mir = match compile_file(&member.entry, &policy) {
                            Ok(m) => m,
                            Err((diags, msg)) => {
                                emit_err("check", json_mode, diags, msg);
                                return 1;
                            }
                        };
                        if let Err(e) = enforce_strict_contracts(&member.name, &mir) {
                            emit_err("check", json_mode, vec![], e);
                            return 1;
                        }
                    }
                }
                let human = format!(
                    "Workspace OK: {} (members={}, modules={}, hits={}, recompiled={})",
                    rep.workspace_root,
                    rep.total_members,
                    rep.total_modules,
                    rep.cache_hits,
                    rep.recompiled
                );
                emit_ok("check", json_mode, rep, &human);
                0
            }
            Err((diags, msg)) => {
                emit_err("check", json_mode, diags, msg);
                1
            }
        };
    }

    let (file_path, policy, pfp, incremental) = match resolved {
        ResolvedTarget::SingleFile(p) => {
            let policy = match load_policy(args) {
                Ok(p) => p,
                Err(e) => {
                    emit_err("check", json_mode, vec![], e);
                    return 1;
                }
            };
            (
                p,
                policy,
                policy_fingerprint(args),
                args.iter().any(|a| a == "--incremental"),
            )
        }
        ResolvedTarget::Project(proj) => {
            let override_m = flag_value(args, "--manifest").map(Path::new);
            let (policy, fp) = match project_compile_policy(&proj, override_m, target_flag) {
                Ok(pair) => pair,
                Err(e) => {
                    emit_err("check", json_mode, vec![], e);
                    return 1;
                }
            };
            let inc = proj.incremental || args.iter().any(|a| a == "--incremental");
            (proj.entry, policy, fp, inc)
        }
        ResolvedTarget::Workspace(_) => unreachable!(),
    };
    let file = file_path.display().to_string();

    #[derive(Serialize)]
    struct CheckOut {
        file: String,
        functions: usize,
        /// Only known when the whole program is analyzed.
        #[serde(skip_serializing_if = "Option::is_none")]
        symbols: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        functions_reused: Option<usize>,
        effects: Vec<String>,
        cache_hit: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        dag_digest: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dag_stats: Option<BuildStats>,
        elapsed_ms: f64,
    }

    if incremental {
        let pkg_roots = match discover_package_roots_for_file(&file_path) {
            Ok(r) => r,
            Err(msg) => {
                emit_err("check", json_mode, vec![], msg);
                return 1;
            }
        };
        return match check_file_dag_incremental_with_packages(
            &file_path,
            &policy,
            &pfp,
            &cache_path,
            &pkg_roots,
        ) {
            Ok(rep) => {
                if strict_contracts {
                    let mir = match compile_file(&file_path, &policy) {
                        Ok(m) => m,
                        Err((diags, msg)) => {
                            emit_err("check", json_mode, diags, msg);
                            return 1;
                        }
                    };
                    if let Err(e) = enforce_strict_contracts(&file, &mir) {
                        emit_err("check", json_mode, vec![], e);
                        return 1;
                    }
                }
                let tag = if rep.cache_hit {
                    "OK (DAG cache hit)"
                } else {
                    "OK (DAG compiled)"
                };
                let elapsed_ms = check_t0.elapsed().as_secs_f64() * 1000.0;
                emit_ok(
                    "check",
                    json_mode,
                    CheckOut {
                        file: file.clone(),
                        functions: rep.functions,
                        symbols: None,
                        functions_reused: Some(rep.functions_reused),
                        effects: rep.effects.clone(),
                        cache_hit: rep.cache_hit,
                        dag_digest: Some(rep.dag_digest),
                        dag_stats: Some(rep.stats),
                        elapsed_ms,
                    },
                    &format!(
                        "{tag}: {file} (modules={}, unchanged={}, functions={}, reused={}, {elapsed_ms:.2} ms, effects: [{}])",
                        rep.stats.total_modules,
                        rep.stats.cache_hits,
                        rep.functions,
                        rep.functions_reused,
                        rep.effects.join(", ")
                    ),
                );
                0
            }
            Err((mut diags, msg)) => {
                enrich_diagnostics(&mut diags, Some(&file));
                emit_err("check", json_mode, diags, msg);
                1
            }
        };
    }

    match compile_file(&file_path, &policy) {
        Ok(mir) => {
            if strict_contracts {
                if let Err(e) = enforce_strict_contracts(&file, &mir) {
                    emit_err("check", json_mode, vec![], e);
                    return 1;
                }
            }
            let effects: Vec<String> = mir
                .hir
                .inferred_effects
                .effects
                .iter()
                .map(|e| e.as_str().to_string())
                .collect();
            let elapsed_ms = check_t0.elapsed().as_secs_f64() * 1000.0;
            emit_ok(
                "check",
                json_mode,
                CheckOut {
                    file: file.clone(),
                    functions: mir.functions.len(),
                    symbols: Some(mir.hir.symbols.len()),
                    functions_reused: None,
                    effects: effects.clone(),
                    cache_hit: false,
                    dag_digest: None,
                    dag_stats: None,
                    elapsed_ms,
                },
                &format!(
                    "OK: {file} ({elapsed_ms:.2} ms, effects: [{}])",
                    effects.join(", ")
                ),
            );
            0
        }
        Err((mut diags, msg)) => {
            enrich_diagnostics(&mut diags, Some(&file));
            emit_err("check", json_mode, diags, msg);
            1
        }
    }
}

fn cmd_build(args: &[String], json_mode: bool) -> u8 {
    let (file_path, policy) = match resolve_single_entry_and_policy(args, "build") {
        Ok(pair) => pair,
        Err(e) => {
            emit_err("build", json_mode, vec![], e);
            return 1;
        }
    };
    let file_owned = file_path.display().to_string();
    let file = file_owned.as_str();
    let mut mir = match compile_file(&file_path, &policy) {
        Ok(m) => m,
        Err((diags, msg)) => {
            emit_err("build", json_mode, diags, msg);
            return 1;
        }
    };
    let proven_fast = args.iter().any(|a| a == "--proven-fast");
    if proven_fast {
        let _ = certify_mir_proofs(&mut mir);
    }

    // Direct W3C WebAssembly 1.0 binary and/or WASI 0.2 Component Model WIT emission
    let emit_wasm_arg = flag_value(args, "--emit-wasm");
    let emit_wit_arg = flag_value(args, "--emit-wit");
    if emit_wasm_arg.is_some() || emit_wit_arg.is_some() {
        let mod_name = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexary_module");

        let mut wasm_output: Option<String> = None;
        let mut wasm_bytes: Option<usize> = None;
        let mut wasm_sha256: Option<String> = None;
        let mut exported_functions: Vec<String> = Vec::new();
        let mut compile_us: f64 = 0.0;
        let mut elided_checks: usize = 0;

        if let Some(wasm_path) = emit_wasm_arg {
            let emitted = match emit_wasm_bytes(&mir) {
                Ok(e) => e,
                Err(e) => {
                    emit_err("build", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            if let Some(parent) = Path::new(wasm_path)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(e) = fs::write(wasm_path, &emitted.bytes) {
                emit_err("build", json_mode, vec![], e.to_string());
                return 2;
            }
            wasm_output = Some(wasm_path.to_string());
            wasm_bytes = Some(emitted.bytes.len());
            wasm_sha256 = Some(sha256_hex(&emitted.bytes));
            exported_functions = emitted.exported_functions;
            compile_us = emitted.compile_us;
            elided_checks = emitted.elided_checks;
        }

        let mut wit_output: Option<String> = None;
        let mut wit_package: Option<String> = None;
        let mut wit_sha256: Option<String> = None;
        let mut wit_types: Vec<String> = Vec::new();

        if let Some(wit_path) = emit_wit_arg {
            let emitted_wit = match emit_wit_interface(&mir, mod_name, "api") {
                Ok(w) => w,
                Err(e) => {
                    emit_err("build", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            if let Some(parent) = Path::new(wit_path)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                let _ = fs::create_dir_all(parent);
            }
            if let Err(e) = fs::write(wit_path, &emitted_wit.wit) {
                emit_err("build", json_mode, vec![], e.to_string());
                return 2;
            }
            wit_output = Some(wit_path.to_string());
            wit_package = Some(emitted_wit.package);
            wit_sha256 = Some(sha256_hex(emitted_wit.wit.as_bytes()));
            wit_types = emitted_wit.exported_types;
            if exported_functions.is_empty() {
                exported_functions = emitted_wit.exported_functions;
            }
        }

        #[derive(Serialize)]
        struct WasmWitBuildOut {
            source: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            wasm_output: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            wasm_bytes: Option<usize>,
            #[serde(skip_serializing_if = "Option::is_none")]
            wasm_sha256: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            wit_output: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            wit_package: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            wit_sha256: Option<String>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            wit_types: Vec<String>,
            exported_functions: Vec<String>,
            compile_us: f64,
            elided_checks: usize,
        }
        let human = match (&wasm_output, &wit_output) {
            (Some(wp), Some(wtp)) => format!(
                "Built W3C Wasm ({wp}, {} bytes) + WASI 0.2 WIT ({wtp}) exports={exported_functions:?}",
                wasm_bytes.unwrap_or(0)
            ),
            (Some(wp), None) => format!(
                "Built W3C WebAssembly {file} -> {wp} ({} bytes, exports={exported_functions:?}, {compile_us:.1} us)",
                wasm_bytes.unwrap_or(0)
            ),
            (None, Some(wtp)) => format!(
                "Emitted WASI 0.2 WIT {file} -> {wtp} (package={}, types={wit_types:?}, exports={exported_functions:?})",
                wit_package.as_deref().unwrap_or("")
            ),
            (None, None) => unreachable!(),
        };
        emit_ok(
            "build",
            json_mode,
            WasmWitBuildOut {
                source: file.to_string(),
                wasm_output,
                wasm_bytes,
                wasm_sha256,
                wit_output,
                wit_package,
                wit_sha256,
                wit_types,
                exported_functions,
                compile_us,
                elided_checks,
            },
            &human,
        );
        return 0;
    }

    // Direct W3C WASI 0.2 Component Model binary emission (`\0asm\x0d\x00\x01\x00`)
    if let Some(comp_path) = flag_value(args, "--emit-component") {
        let pkg_name = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexary_component");
        let emitted = match emit_wasm_component_bytes(&mir, pkg_name, pkg_name) {
            Ok(e) => e,
            Err(e) => {
                emit_err("build", json_mode, vec![], e.to_string());
                return 1;
            }
        };
        if let Err(e) = fs::write(comp_path, &emitted.bytes) {
            emit_err("build", json_mode, vec![], e.to_string());
            return 2;
        }
        let comp_sha256 = sha256_hex(&emitted.bytes);
        #[derive(Serialize)]
        struct ComponentBuildOut {
            source: String,
            component_output: String,
            component_bytes: usize,
            core_wasm_bytes: usize,
            component_sha256: String,
            exported_functions: Vec<String>,
            exported_types: Vec<String>,
        }
        let human = format!(
            "Built WASI 0.2 component {file} -> {comp_path} ({} bytes, core={} bytes, exports={:?})",
            emitted.bytes.len(),
            emitted.core_wasm_bytes,
            emitted.exported_functions,
        );
        emit_ok(
            "build",
            json_mode,
            ComponentBuildOut {
                source: file.to_string(),
                component_output: comp_path.to_string(),
                component_bytes: emitted.bytes.len(),
                core_wasm_bytes: emitted.core_wasm_bytes,
                component_sha256: comp_sha256,
                exported_functions: emitted.exported_functions,
                exported_types: emitted.exported_types,
            },
            &human,
        );
        return 0;
    }

    // Autonomous sub-100ms native executable build via Cranelift + libnex_rt (zero rustc!)
    if args.iter().any(|a| a == "--native-fast") {
        let mod_name = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexary_app");
        let out_exe = flag_value(args, "-o")
            .or_else(|| flag_value(args, "--output"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let ext = if cfg!(windows) { "exe" } else { "out" };
                Path::new(file).with_extension(ext)
            });
        match native_fast::build_native_fast(&mir, mod_name, &out_exe) {
            Ok(report) => {
                let human = format!(
                    "Built native-fast {file} -> {} ({} bytes, cranelift={:.2} ms, link={:.2} ms, total={:.2} ms, rustc=false)",
                    report.output,
                    report.binary_bytes,
                    report.cranelift_ms,
                    report.link_ms,
                    report.total_ms,
                );
                emit_ok("build", json_mode, report, &human);
                return 0;
            }
            Err(e) => {
                emit_err("build", json_mode, vec![], e);
                return 1;
            }
        }
    }

    // Direct Cranelift AOT native object emission (COFF .obj / ELF .o, zero rustc dependency)
    if let Some(obj_path) = flag_value(args, "--emit-obj") {
        let mod_name = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexary_module");
        let emitted = match emit_object_bytes(&mir, mod_name) {
            Ok(e) => e,
            Err(e) => {
                emit_err("build", json_mode, vec![], e.to_string());
                return 1;
            }
        };
        if let Err(e) = fs::write(obj_path, &emitted.bytes) {
            emit_err("build", json_mode, vec![], e.to_string());
            return 2;
        }
        let obj_sha256 = sha256_hex(&emitted.bytes);
        #[derive(Serialize)]
        struct ObjBuildOut {
            source: String,
            object_output: String,
            object_bytes: usize,
            object_sha256: String,
            exported_symbols: Vec<String>,
            target_triple: String,
            compile_us: f64,
            elided_checks: usize,
        }
        let human = format!(
            "Built native object {file} -> {obj_path} ({} bytes, target={}, symbols={:?}, elided_checks={}, {:.1} us)",
            emitted.bytes.len(),
            emitted.target_triple,
            emitted.exported_symbols,
            emitted.elided_checks,
            emitted.compile_us
        );
        emit_ok(
            "build",
            json_mode,
            ObjBuildOut {
                source: file.to_string(),
                object_output: obj_path.to_string(),
                object_bytes: emitted.bytes.len(),
                object_sha256: obj_sha256,
                exported_symbols: emitted.exported_symbols,
                target_triple: emitted.target_triple,
                compile_us: emitted.compile_us,
                elided_checks: emitted.elided_checks,
            },
            &human,
        );
        return 0;
    }

    let app_mode = args.iter().any(|a| a == "--app");
    let rust_code = if app_mode {
        match emit_rust_app(&mir) {
            Ok(code) => code,
            Err(e) => {
                emit_err("build", json_mode, vec![], e);
                return 1;
            }
        }
    } else if proven_fast {
        emit_rust_proven_fast(&mir).0
    } else {
        emit_rust(&mir)
    };
    let rust_sha256 = sha256_hex(rust_code.as_bytes());
    let out_arg = flag_value(args, "-o")
        .or_else(|| flag_value(args, "--output"))
        .map(PathBuf::from);
    let do_compile = args.iter().any(|a| a == "--compile");
    let has_fs = mir
        .hir
        .inferred_effects
        .effects
        .contains(&nex_sema::Effect::Fs);

    let (written_rs, explicit_bin_out) = if app_mode && do_compile {
        match out_arg {
            Some(p) if p.extension().and_then(|e| e.to_str()) == Some("rs") => {
                if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                    let _ = fs::create_dir_all(parent);
                }
                if let Err(e) = fs::write(&p, &rust_code) {
                    emit_err("build", json_mode, vec![], e.to_string());
                    return 2;
                }
                let bin = p.with_extension(if cfg!(windows) { "exe" } else { "out" });
                (Some(p), Some(bin))
            }
            Some(p) => {
                if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                    let _ = fs::create_dir_all(parent);
                }
                let rs_path = p.with_extension("generated.rs");
                if let Err(e) = fs::write(&rs_path, &rust_code) {
                    emit_err("build", json_mode, vec![], e.to_string());
                    return 2;
                }
                (Some(rs_path), Some(p))
            }
            None => {
                let rs_path = Path::new(file).with_extension("generated.rs");
                if let Err(e) = fs::write(&rs_path, &rust_code) {
                    emit_err("build", json_mode, vec![], e.to_string());
                    return 2;
                }
                let bin = rs_path.with_extension(if cfg!(windows) { "exe" } else { "out" });
                (Some(rs_path), Some(bin))
            }
        }
    } else if let Some(ref p) = out_arg {
        if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(p, &rust_code) {
            emit_err("build", json_mode, vec![], e.to_string());
            return 2;
        }
        (Some(p.clone()), None)
    } else if do_compile {
        let p = Path::new(file).with_extension("generated.rs");
        if let Err(e) = fs::write(&p, &rust_code) {
            emit_err("build", json_mode, vec![], e.to_string());
            return 2;
        }
        (Some(p), None)
    } else {
        (None, None)
    };

    let mut binary_path = None;
    if do_compile {
        if app_mode {
            let Some(bin_dest) = explicit_bin_out else {
                emit_err(
                    "build",
                    json_mode,
                    vec![],
                    "ruta de binario AOT no resuelta".to_string(),
                );
                return 2;
            };
            match compile_aot_app_binary(&rust_code, &rust_sha256, has_fs, &bin_dest) {
                Ok(dest) => binary_path = Some(dest.display().to_string()),
                Err(e) => {
                    emit_err("build", json_mode, vec![], e);
                    return 2;
                }
            }
        } else if let Some(ref rs_path) = written_rs {
            let bin = rs_path.with_extension(if cfg!(windows) { "exe" } else { "out" });
            let status = Command::new("rustc")
                .args(["--edition=2021", "-C", "opt-level=2"])
                .arg(rs_path)
                .arg("-o")
                .arg(&bin)
                .status();
            match status {
                Ok(s) if s.success() => binary_path = Some(bin.display().to_string()),
                Ok(s) => {
                    emit_err(
                        "build",
                        json_mode,
                        vec![],
                        format!("rustc falló con estado {s}"),
                    );
                    return 2;
                }
                Err(e) => {
                    emit_err(
                        "build",
                        json_mode,
                        vec![],
                        format!("no se pudo ejecutar rustc: {e}"),
                    );
                    return 2;
                }
            }
        }
    }

    #[derive(Serialize)]
    struct BuildOut {
        source: String,
        rust_output: Option<String>,
        binary_output: Option<String>,
        rust_sha256: String,
    }
    let human = if written_rs.is_none() && !json_mode {
        rust_code
    } else {
        format!(
            "Built {file} -> rs={:?}, bin={:?} (sha256={})",
            written_rs.as_ref().map(|p| p.display().to_string()),
            binary_path,
            &rust_sha256[..16]
        )
    };
    emit_ok(
        "build",
        json_mode,
        BuildOut {
            source: file.to_string(),
            rust_output: written_rs.map(|p| p.display().to_string()),
            binary_output: binary_path,
            rust_sha256,
        },
        &human,
    );
    0
}

fn find_nexary_workspace_root() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd);
    }
    if let Ok(exe) = env::current_exe() {
        let mut cur = exe.parent();
        while let Some(dir) = cur {
            candidates.push(dir.to_path_buf());
            cur = dir.parent();
        }
    }
    if let Some(manifest_root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
    {
        candidates.push(manifest_root.to_path_buf());
    }
    candidates.into_iter().find(|dir| {
        dir.join("crates")
            .join("nex-ui")
            .join("Cargo.toml")
            .is_file()
    })
}

fn compile_aot_app_binary(
    rust_code: &str,
    rust_sha256: &str,
    has_fs: bool,
    bin_dest: &Path,
) -> Result<PathBuf, String> {
    let ws_root = find_nexary_workspace_root().ok_or_else(|| {
        "no se encontró el workspace de NEXARY (crates/nex-ui/Cargo.toml) para enlazar la app AOT"
            .to_string()
    })?;
    let ws_norm = ws_root.to_string_lossy().replace('\\', "/");
    let stage_dir = env::temp_dir().join(format!("nexary_aot_app_{}", &rust_sha256[..12]));
    let src_dir = stage_dir.join("src");
    fs::create_dir_all(&src_dir).map_err(|e| format!("staging dir error: {e}"))?;

    let mut manifest = format!(
        "[workspace]\n\n\
         [package]\n\
         name = \"nexary_aot_app\"\n\
         version = \"0.1.0\"\n\
         edition = \"2021\"\n\n\
         [dependencies]\n\
         nex-ui = {{ path = \"{ws_norm}/crates/nex-ui\" }}\n\
         nex-ui-ir = {{ path = \"{ws_norm}/crates/nex-ui-ir\" }}\n"
    );
    if has_fs {
        manifest.push_str(&format!(
            "nex-core = {{ path = \"{ws_norm}/crates/nex-core\" }}\n\
             nex-shield = {{ path = \"{ws_norm}/crates/nex-shield\" }}\n"
        ));
    }

    let manifest_path = stage_dir.join("Cargo.toml");
    fs::write(&manifest_path, manifest).map_err(|e| format!("Cargo.toml write error: {e}"))?;
    fs::write(src_dir.join("main.rs"), rust_code)
        .map_err(|e| format!("main.rs write error: {e}"))?;

    let target_dir = ws_root.join("target");
    let out = Command::new("cargo")
        .arg("build")
        .arg("--manifest-path")
        .arg(&manifest_path)
        .arg("--target-dir")
        .arg(&target_dir)
        .args(["-j", "2"])
        .output()
        .map_err(|e| format!("no se pudo ejecutar cargo build: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("cargo build AOT falló: {stderr}"));
    }

    let exe_name = if cfg!(windows) {
        "nexary_aot_app.exe"
    } else {
        "nexary_aot_app"
    };
    let built_bin = target_dir.join("debug").join(exe_name);
    if let Some(parent) = bin_dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("dest dir error: {e}"))?;
    }
    fs::copy(&built_bin, bin_dest).map_err(|e| {
        format!(
            "no se pudo copiar binario AOT a {}: {e}",
            bin_dest.display()
        )
    })?;
    Ok(bin_dest.to_path_buf())
}

fn cmd_run(args: &[String], program_args: &[String], json_mode: bool) -> u8 {
    let (file_path, policy) = match resolve_single_entry_and_policy(args, "run") {
        Ok(pair) => pair,
        Err(e) => {
            emit_err("run", json_mode, vec![], e);
            return 1;
        }
    };
    let mut mir = match compile_file(&file_path, &policy) {
        Ok(m) => m,
        Err((diags, msg)) => {
            emit_err("run", json_mode, diags, msg);
            return 1;
        }
    };

    let proven_fast = args.iter().any(|a| a == "--proven-fast");
    if proven_fast {
        let _ = certify_mir_proofs(&mut mir);
    }
    let native_mode = args.iter().any(|a| a == "--native");
    let cranelift_mode = args.iter().any(|a| a == "--cranelift");
    let wasm_mode = args.iter().any(|a| a == "--wasm");

    if cranelift_mode || wasm_mode {
        let Some(fn_name) = flag_value(args, "--fn") else {
            emit_err(
                "run",
                json_mode,
                vec![],
                "--cranelift y --wasm ejecutan una sola función, no el programa completo: especifica --fn <nombre> y sus --arg, o usa --native o --eval"
                    .to_string(),
            );
            return 1;
        };
        let target_fn = mir.hir.functions.iter().find(|f| f.name == fn_name);
        let Some(func) = target_fn else {
            emit_err(
                "run",
                json_mode,
                vec![],
                format!("no se encontró la función '{fn_name}'"),
            );
            return 1;
        };
        let mut fn_args = Vec::new();
        for (idx, flag) in ["--arg", "--arg2", "--arg3", "--arg4"].iter().enumerate() {
            if func.params.len() > idx {
                let Some(raw) = flag_value(args, flag) else {
                    emit_err(
                        "run",
                        json_mode,
                        vec![],
                        format!(
                            "falta {flag}: '{fn_name}' requiere {} argumento(s)",
                            func.params.len()
                        ),
                    );
                    return 1;
                };
                match raw.parse::<i64>() {
                    Ok(v) => fn_args.push(v),
                    Err(_) => {
                        emit_err(
                            "run",
                            json_mode,
                            vec![],
                            format!("{flag} inválido (se esperaba i64): '{raw}'"),
                        );
                        return 1;
                    }
                }
            }
        }

        if cranelift_mode {
            let t_exec = std::time::Instant::now();
            let (compile_us, elided_checks, value) = match fn_args.as_slice() {
                [] => match compile_nullary_i64_fn(&mir, &func.name) {
                    Ok(c) => match c.call() {
                        Ok(v) => (c.compile_us, c.elided_checks, v),
                        Err(e) => {
                            emit_err("run", json_mode, vec![], e.to_string());
                            return 1;
                        }
                    },
                    Err(e) => {
                        emit_err("run", json_mode, vec![], e.to_string());
                        return 1;
                    }
                },
                [a] => match compile_unary_i64_fn(&mir, &func.name) {
                    Ok(c) => match c.call(*a) {
                        Ok(v) => (c.compile_us, c.elided_checks, v),
                        Err(e) => {
                            emit_err("run", json_mode, vec![], e.to_string());
                            return 1;
                        }
                    },
                    Err(e) => {
                        emit_err("run", json_mode, vec![], e.to_string());
                        return 1;
                    }
                },
                [a, b] => match compile_binary_i64_fn(&mir, &func.name) {
                    Ok(c) => match c.call(*a, *b) {
                        Ok(v) => (c.compile_us, c.elided_checks, v),
                        Err(e) => {
                            emit_err("run", json_mode, vec![], e.to_string());
                            return 1;
                        }
                    },
                    Err(e) => {
                        emit_err("run", json_mode, vec![], e.to_string());
                        return 1;
                    }
                },
                [a, b, c] => match compile_ternary_i64_fn(&mir, &func.name) {
                    Ok(compiled) => match compiled.call(*a, *b, *c) {
                        Ok(v) => (compiled.compile_us, compiled.elided_checks, v),
                        Err(e) => {
                            emit_err("run", json_mode, vec![], e.to_string());
                            return 1;
                        }
                    },
                    Err(e) => {
                        emit_err("run", json_mode, vec![], e.to_string());
                        return 1;
                    }
                },
                [a, b, c, d] => match compile_quaternary_i64_fn(&mir, &func.name) {
                    Ok(compiled) => match compiled.call(*a, *b, *c, *d) {
                        Ok(v) => (compiled.compile_us, compiled.elided_checks, v),
                        Err(e) => {
                            emit_err("run", json_mode, vec![], e.to_string());
                            return 1;
                        }
                    },
                    Err(e) => {
                        emit_err("run", json_mode, vec![], e.to_string());
                        return 1;
                    }
                },
                _ => {
                    emit_err(
                        "run",
                        json_mode,
                        vec![],
                        "run --cranelift soporta funciones i64 de 0 a 4 parámetros".to_string(),
                    );
                    return 1;
                }
            };
            let total_us = t_exec.elapsed().as_secs_f64() * 1_000_000.0;
            let exec_us = (total_us - compile_us).max(0.0);

            #[derive(Serialize)]
            struct DirectCraneliftRunOut {
                backend: &'static str,
                function: String,
                args: Vec<i64>,
                return_value: i64,
                compile_us: f64,
                exec_us: f64,
                elided_checks: usize,
            }
            let human = format!("{value}");
            emit_ok(
                "run",
                json_mode,
                DirectCraneliftRunOut {
                    backend: "cranelift",
                    function: func.name.clone(),
                    args: fn_args,
                    return_value: value,
                    compile_us,
                    exec_us,
                    elided_checks,
                },
                &human,
            );
            return 0;
        }

        // Direct W3C WebAssembly 1.0 emit + sandboxed fuel-metered execution (zero rustc!)
        let emitted = match emit_wasm_bytes_for_fn(&mir, &func.name) {
            Ok(e) => e,
            Err(e) => {
                emit_err("run", json_mode, vec![], e.to_string());
                return 1;
            }
        };
        let t_exec = std::time::Instant::now();
        let (value, fuel_consumed) =
            match run_pure_wasm_i64(&emitted.bytes, &func.name, &fn_args, 50_000_000) {
                Ok(r) => r,
                Err(e) => {
                    emit_err("run", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
        let exec_us = t_exec.elapsed().as_secs_f64() * 1_000_000.0;
        let wasm_sha256 = sha256_hex(&emitted.bytes);

        #[derive(Serialize)]
        struct DirectWasmRunOut {
            backend: &'static str,
            function: String,
            args: Vec<i64>,
            return_value: i64,
            wasm_bytes: usize,
            wasm_sha256: String,
            compile_us: f64,
            exec_us: f64,
            fuel_consumed: u64,
            elided_checks: usize,
        }
        let human = format!("{value}");
        emit_ok(
            "run",
            json_mode,
            DirectWasmRunOut {
                backend: "wasm",
                function: func.name.clone(),
                args: fn_args,
                return_value: value,
                wasm_bytes: emitted.bytes.len(),
                wasm_sha256,
                compile_us: emitted.compile_us,
                exec_us,
                fuel_consumed,
                elided_checks: emitted.elided_checks,
            },
            &human,
        );
        return 0;
    }

    if native_mode {
        let rust_code = if proven_fast {
            emit_rust_proven_fast(&mir).0
        } else {
            emit_rust(&mir)
        };
        let tmp_dir = env::temp_dir().join("nexary_run");
        let _ = fs::create_dir_all(&tmp_dir);
        let rs_file = tmp_dir.join("prog.rs");
        let bin_file = tmp_dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
        if let Err(e) = fs::write(&rs_file, &rust_code) {
            emit_err("run", json_mode, vec![], e.to_string());
            return 2;
        }
        let compile = Command::new("rustc")
            .args(["--edition=2021"])
            .arg(&rs_file)
            .arg("-o")
            .arg(&bin_file)
            .output();
        match compile {
            Ok(o) if o.status.success() => {}
            Ok(o) => {
                emit_err(
                    "run",
                    json_mode,
                    vec![],
                    String::from_utf8_lossy(&o.stderr).to_string(),
                );
                return 2;
            }
            Err(e) => {
                emit_err("run", json_mode, vec![], e.to_string());
                return 2;
            }
        }
        match Command::new(&bin_file)
            .args(program_args)
            .stdin(std::process::Stdio::inherit())
            .output()
        {
            Ok(o) if o.status.success() => {
                let stdout = String::from_utf8_lossy(&o.stdout).to_string();
                let lines: Vec<String> = stdout.lines().map(|s| s.to_string()).collect();
                emit_ok("run", json_mode, lines, stdout.trim_end());
                0
            }
            Ok(o) => {
                emit_err(
                    "run",
                    json_mode,
                    vec![],
                    format!(
                        "fallo en ejecución nativa: {}",
                        String::from_utf8_lossy(&o.stderr)
                    ),
                );
                1
            }
            Err(e) => {
                emit_err("run", json_mode, vec![], e.to_string());
                2
            }
        }
    } else {
        let mut store: Box<dyn KvStore> = match open_cli_sqlite_kv(args) {
            Ok(Some(kv)) => Box::new(kv),
            Ok(None) => Box::new(MemoryKvStore::default()),
            Err(e) => {
                emit_err("run", json_mode, vec![], e);
                return 1;
            }
        };
        let net = match open_cli_net_client(args) {
            Ok(n) => n,
            Err(e) => {
                emit_err("run", json_mode, vec![], e);
                return 1;
            }
        };
        let io = match CliHostIo::new(program_args) {
            Ok(io) => io,
            Err(e) => {
                emit_err("run", json_mode, vec![], e);
                return 1;
            }
        };
        let eval_res =
            evaluate_with_host_io(&mir, store.as_mut(), net.as_ref(), &io, RUN_MAX_STEPS);
        match eval_res {
            Ok(lines) => {
                let human = lines.join("\n");
                emit_ok("run", json_mode, lines, &human);
                0
            }
            Err(d) => {
                emit_err("run", json_mode, vec![d.clone()], d.to_string());
                1
            }
        }
    }
}

fn collect_nex_files_in_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let skip = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| matches!(n, "target" | ".git" | "node_modules" | "dist"));
            if !skip {
                collect_nex_files_in_dir(&p, out);
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some("nex") {
            out.push(p);
        }
    }
}

fn cmd_fmt(args: &[String], json_mode: bool) -> u8 {
    let target_str = first_positional(args).map(PathBuf::from).or_else(|| {
        Path::new("nexary.toml")
            .is_file()
            .then(|| PathBuf::from("."))
    });
    let Some(target_path) = target_str else {
        emit_err(
            "fmt",
            json_mode,
            vec![],
            "especifica archivo .nex o directorio de proyecto/workspace".to_string(),
        );
        return 1;
    };
    let check_only = args.iter().any(|a| a == "--check");

    if target_path.is_dir() {
        let mut files = Vec::new();
        match resolve_project_or_file(&target_path) {
            Ok(ResolvedTarget::Workspace(ws)) => {
                for m in &ws.members {
                    collect_nex_files_in_dir(&m.root, &mut files);
                }
            }
            Ok(ResolvedTarget::Project(proj)) => {
                collect_nex_files_in_dir(&proj.root, &mut files);
            }
            _ => {
                collect_nex_files_in_dir(&target_path, &mut files);
            }
        }
        files.sort();
        files.dedup();
        if files.is_empty() {
            emit_err(
                "fmt",
                json_mode,
                vec![],
                format!(
                    "no se encontraron archivos .nex en {}",
                    target_path.display()
                ),
            );
            return 1;
        }
        #[derive(Serialize)]
        struct DirFmtOut {
            target: String,
            files_checked: usize,
            files_formatted: usize,
            needs_formatting: Vec<String>,
        }
        let mut needs_formatting = Vec::new();
        let mut files_formatted = 0usize;
        for fpath in &files {
            let src = match fs::read_to_string(fpath) {
                Ok(s) => s,
                Err(e) => {
                    emit_err("fmt", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            let ast = match parse(&src) {
                Ok(a) => a,
                Err(d) => {
                    emit_err(
                        "fmt",
                        json_mode,
                        vec![d.clone()],
                        format!("{}: {d}", fpath.display()),
                    );
                    return 1;
                }
            };
            let formatted = match format_source(&src, &ast) {
                Ok(f) => f,
                Err(d) => {
                    emit_err(
                        "fmt",
                        json_mode,
                        vec![d.clone()],
                        format!("{}: {d}", fpath.display()),
                    );
                    return 1;
                }
            };
            if src != formatted {
                if check_only {
                    needs_formatting.push(fpath.display().to_string());
                } else {
                    if let Err(e) = fs::write(fpath, &formatted) {
                        emit_err("fmt", json_mode, vec![], e.to_string());
                        return 2;
                    }
                    files_formatted += 1;
                }
            }
        }
        if check_only && !needs_formatting.is_empty() {
            emit_err(
                "fmt",
                json_mode,
                vec![],
                format!(
                    "{} archivo(s) requieren formateo en {}: {}",
                    needs_formatting.len(),
                    target_path.display(),
                    needs_formatting.join(", ")
                ),
            );
            return 1;
        }
        let out = DirFmtOut {
            target: target_path.display().to_string(),
            files_checked: files.len(),
            files_formatted,
            needs_formatting,
        };
        let human = if check_only {
            format!(
                "FMT CHECK OK ({}): {} archivo(s) formateados",
                out.target, out.files_checked
            )
        } else {
            format!(
                "FMT OK ({}): {} revisados, {} actualizados",
                out.target, out.files_checked, out.files_formatted
            )
        };
        emit_ok("fmt", json_mode, out, &human);
        return 0;
    }

    let file = target_path.display().to_string();
    let src = match fs::read_to_string(&target_path) {
        Ok(s) => s,
        Err(e) => {
            emit_err("fmt", json_mode, vec![], e.to_string());
            return 1;
        }
    };
    let ast = match parse(&src) {
        Ok(a) => a,
        Err(d) => {
            emit_err("fmt", json_mode, vec![d.clone()], d.to_string());
            return 1;
        }
    };
    let formatted = match format_source(&src, &ast) {
        Ok(f) => f,
        Err(d) => {
            emit_err("fmt", json_mode, vec![d.clone()], d.to_string());
            return 1;
        }
    };
    if check_only {
        if src == formatted {
            emit_ok("fmt", json_mode, true, &format!("OK: {file} formateado"));
            0
        } else {
            emit_err(
                "fmt",
                json_mode,
                vec![],
                format!("{file} requiere formateo"),
            );
            1
        }
    } else {
        if let Err(e) = fs::write(&target_path, &formatted) {
            emit_err("fmt", json_mode, vec![], e.to_string());
            return 2;
        }
        emit_ok(
            "fmt",
            json_mode,
            file.clone(),
            &format!("Formateado: {file}"),
        );
        0
    }
}

fn probe_cmd(bin: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(bin).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    }
}

fn cmd_doctor(json_mode: bool) -> u8 {
    #[derive(Serialize)]
    struct DoctorReport {
        host_os: TargetOs,
        rustc: Option<String>,
        cargo: Option<String>,
        python: Option<String>,
        git: Option<String>,
        installed_rust_targets: Vec<String>,
        license_policy: String,
        auto_install: bool,
    }

    let targets = probe_cmd("rustup", &["target", "list", "--installed"])
        .map(|s| s.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default();

    let report = DoctorReport {
        host_os: TargetOs::current_host(),
        rustc: probe_cmd("rustc", &["--version"]),
        cargo: probe_cmd("cargo", &["--version"]),
        python: probe_cmd("python", &["--version"]),
        git: probe_cmd("git", &["--version"]),
        installed_rust_targets: targets,
        license_policy: "MIT OR Apache-2.0 (deny GPL in core)".to_string(),
        auto_install: false,
    };

    let human = format!(
        "NEXARY Doctor (host={:?}, auto_install=false)\n  rustc: {:?}\n  cargo: {:?}\n  python: {:?}\n  git: {:?}\n  targets: {:?}\n  policy: {}",
        report.host_os,
        report.rustc,
        report.cargo,
        report.python,
        report.git,
        report.installed_rust_targets,
        report.license_policy
    );
    emit_ok("doctor", json_mode, report, &human);
    0
}

fn cmd_bench(args: &[String], json_mode: bool) -> u8 {
    let reps: usize = flag_value(args, "--reps")
        .and_then(|s| s.parse().ok())
        .unwrap_or(30);
    let output_path = flag_value(args, "--output").or_else(|| flag_value(args, "-o"));
    let target = format!("{}-{}", env::consts::ARCH, env::consts::OS);
    let commit = probe_cmd("git", &["rev-parse", "--short", "HEAD"])
        .unwrap_or_else(|| "local-dev".to_string());
    let device = format!("{}-host", env::consts::OS);

    let samples = run_suite(&commit, &target, &device, reps);
    let csv = samples_to_csv(&samples);

    if let Some(p) = output_path {
        if let Err(e) = fs::write(p, &csv) {
            emit_err("bench", json_mode, vec![], e.to_string());
            return 2;
        }
    }

    #[derive(Serialize)]
    struct BenchSummary {
        samples_count: usize,
        reps: usize,
        output_file: Option<String>,
    }
    let summary = BenchSummary {
        samples_count: samples.len(),
        reps,
        output_file: output_path.map(|s| s.to_string()),
    };
    let human = match output_path {
        Some(p) => format!(
            "Benchmark completado: {} muestras guardadas en {p}",
            samples.len()
        ),
        None => csv,
    };
    emit_ok("bench", json_mode, summary, &human);
    0
}

fn cmd_audit(args: &[String], json_mode: bool) -> u8 {
    let ws = PathBuf::from(flag_value(args, "--workspace").unwrap_or("."));
    let mut findings: Vec<String> = Vec::new();

    if !ws.join("Cargo.lock").exists() {
        findings.push("falta Cargo.lock para builds reproducibles (--locked)".to_string());
    }
    if !ws.join("SECURITY.md").exists() {
        findings.push("falta SECURITY.md".to_string());
    }
    if !ws.join("deny.toml").exists() {
        findings.push("falta deny.toml (política de licencias/supply-chain)".to_string());
    }

    if let Some(mpath) = flag_value(args, "--manifest") {
        match fs::read_to_string(mpath) {
            Ok(raw) => {
                if let Err(e) = AppManifest::parse_json(&raw) {
                    findings.push(format!("manifest inválido ({mpath}): {e}"));
                }
            }
            Err(e) => findings.push(format!("no se pudo leer {mpath}: {e}")),
        }
    }

    let mut bundle_verified = None;
    if let Some(sig_path_str) = flag_value(args, "--verify-bundle") {
        let Some(sign_key) = flag_value(args, "--sign-key") else {
            findings.push("--verify-bundle requiere --sign-key <clave>".to_string());
            bundle_verified = Some(false);
            // Fall through to report failure
            let _ = sig_path_str;
            return emit_audit_result(&ws, findings, bundle_verified, json_mode);
        };
        let sig_path = Path::new(sig_path_str);
        let base = sig_path.parent().unwrap_or_else(|| Path::new("."));
        match fs::read_to_string(sig_path)
            .map_err(|e| e.to_string())
            .and_then(|raw| {
                serde_json::from_str::<BundleSignature>(&raw).map_err(|e| e.to_string())
            }) {
            Ok(sig) => {
                let art = fs::read(base.join(&sig.artifact_name));
                let sbom = fs::read(base.join(&sig.sbom_name));
                let prov = fs::read(base.join(&sig.provenance_name));
                match (art, sbom, prov) {
                    (Ok(ab), Ok(sb), Ok(pb)) => {
                        match verify_bundle_signature(&sig, sign_key.as_bytes(), &ab, &sb, &pb) {
                            Ok(()) => bundle_verified = Some(true),
                            Err(e) => {
                                findings.push(format!("firma de bundle inválida: {e}"));
                                bundle_verified = Some(false);
                            }
                        }
                    }
                    _ => {
                        findings.push(
                            "faltan archivos referenciados por la firma (artefacto/SBOM/provenance)"
                                .to_string(),
                        );
                        bundle_verified = Some(false);
                    }
                }
            }
            Err(e) => {
                findings.push(format!("no se pudo leer firma '{sig_path_str}': {e}"));
                bundle_verified = Some(false);
            }
        }
    }

    emit_audit_result(&ws, findings, bundle_verified, json_mode)
}

fn emit_audit_result(
    ws: &Path,
    findings: Vec<String>,
    bundle_verified: Option<bool>,
    json_mode: bool,
) -> u8 {
    #[derive(Serialize)]
    struct AuditOut {
        workspace: String,
        passed: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        bundle_signature_verified: Option<bool>,
        findings: Vec<String>,
    }

    let passed = findings.is_empty();
    let out = AuditOut {
        workspace: ws.display().to_string(),
        passed,
        bundle_signature_verified: bundle_verified,
        findings: findings.clone(),
    };
    if passed {
        emit_ok(
            "audit",
            json_mode,
            out,
            "AUDIT OK: sin hallazgos bloqueantes",
        );
        0
    } else {
        let joined = findings.join("; ");
        emit_err(
            "audit",
            json_mode,
            vec![],
            format!("AUDIT FAILED: {joined}"),
        );
        1
    }
}

fn run_conformance_suite(dir: &Path, differential: bool) -> Result<(usize, usize), String> {
    let pos_dir = dir.join("positive");
    let neg_dir = dir.join("negative");
    let mut pos_passed = 0usize;
    let mut neg_passed = 0usize;

    if pos_dir.exists() {
        let mut entries: Vec<PathBuf> = fs::read_dir(&pos_dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "nex"))
            .collect();
        entries.sort();

        let tmp = env::temp_dir().join("nexary_verify_diff");
        let _ = fs::create_dir_all(&tmp);

        for nex_path in entries {
            let mir = compile_file(&nex_path, &CompilePolicy::default())
                .map_err(|(_, msg)| format!("{}: {msg}", nex_path.display()))?;
            let eval_out =
                evaluate(&mir).map_err(|d| format!("{}: fallo eval {d}", nex_path.display()))?;

            let expected_path = nex_path.with_extension("expected.txt");
            if expected_path.exists() {
                let expected: Vec<String> = fs::read_to_string(&expected_path)
                    .map_err(|e| e.to_string())?
                    .lines()
                    .map(|l| l.to_string())
                    .collect();
                if eval_out != expected {
                    return Err(format!(
                        "{}: salida eval {:?} != esperada {:?}",
                        nex_path.display(),
                        eval_out,
                        expected
                    ));
                }
            }

            if differential {
                let rs_code = emit_rust(&mir);
                let rs_path = tmp.join("case.rs");
                let bin_path = tmp.join(if cfg!(windows) { "case.exe" } else { "case" });
                fs::write(&rs_path, &rs_code).map_err(|e| e.to_string())?;
                let c = Command::new("rustc")
                    .args(["--edition=2021"])
                    .arg(&rs_path)
                    .arg("-o")
                    .arg(&bin_path)
                    .output()
                    .map_err(|e| e.to_string())?;
                if !c.status.success() {
                    return Err(format!(
                        "rustc falló en {}: {}",
                        nex_path.display(),
                        String::from_utf8_lossy(&c.stderr)
                    ));
                }
                let run = Command::new(&bin_path)
                    .output()
                    .map_err(|e| e.to_string())?;
                if !run.status.success() {
                    return Err(format!("binario nativo falló en {}", nex_path.display()));
                }
                let native_out: Vec<String> = String::from_utf8_lossy(&run.stdout)
                    .lines()
                    .map(|l| l.to_string())
                    .collect();
                if native_out != eval_out {
                    return Err(format!(
                        "desajuste diferencial en {}: eval={eval_out:?} vs rust={native_out:?}",
                        nex_path.display()
                    ));
                }
            }
            pos_passed += 1;
        }
    }

    if neg_dir.exists() {
        let mut entries: Vec<PathBuf> = fs::read_dir(&neg_dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "nex"))
            .collect();
        entries.sort();

        for nex_path in entries {
            let expected_code = fs::read_to_string(nex_path.with_extension("code.txt"))
                .map_err(|e| format!("falta .code.txt para {}: {e}", nex_path.display()))?
                .trim()
                .to_string();

            let actual_code = match compile_file(&nex_path, &CompilePolicy::default()) {
                Ok(mir) => match evaluate(&mir) {
                    Ok(_) => {
                        return Err(format!(
                            "caso negativo {} pasó inesperadamente (se esperaba {expected_code})",
                            nex_path.display()
                        ));
                    }
                    Err(d) => d.code,
                },
                Err((diags, _)) => diags
                    .first()
                    .map(|d| d.code.clone())
                    .unwrap_or_else(|| "UNKNOWN".to_string()),
            };

            if actual_code != expected_code {
                return Err(format!(
                    "{}: código {actual_code} != esperado {expected_code}",
                    nex_path.display()
                ));
            }
            neg_passed += 1;
        }
    }

    Ok((pos_passed, neg_passed))
}

fn cmd_test(args: &[String], json_mode: bool) -> u8 {
    let target = PathBuf::from(first_positional(args).unwrap_or("conformance"));
    if (target.is_dir() && target.join("nexary.toml").is_file())
        || target.file_name().and_then(|n| n.to_str()) == Some("nexary.toml")
    {
        let resolved = match resolve_project_or_file(&target) {
            Ok(r) => r,
            Err(e) => {
                emit_err("test", json_mode, vec![], e);
                return 1;
            }
        };
        let target_flag = flag_value(args, "--target").map(ToString::to_string);
        let override_m = flag_value(args, "--manifest").map(Path::new);
        let projects = match resolved {
            ResolvedTarget::Project(p) => vec![p],
            ResolvedTarget::Workspace(ws) => ws.members,
            ResolvedTarget::SingleFile(_) => Vec::new(),
        };
        let mut all_results: Vec<UnitTestResult> = Vec::new();
        let mut all_props: Vec<PropertyTestResult> = Vec::new();
        for proj in &projects {
            let (policy, _) = match project_compile_policy(proj, override_m, target_flag.clone()) {
                Ok(pair) => pair,
                Err(e) => {
                    emit_err("test", json_mode, vec![], e);
                    return 1;
                }
            };
            let mir = match compile_file(&proj.entry, &policy) {
                Ok(m) => m,
                Err((diags, msg)) => {
                    emit_err("test", json_mode, diags, msg);
                    return 1;
                }
            };
            for mut r in run_unit_tests(&mir) {
                r.name = format!("{}::{}", proj.name, r.name);
                all_results.push(r);
            }
            for mut p in run_property_tests(&mir, 64, 0x005E_ED44) {
                p.name = format!("{}::{}", proj.name, p.name);
                all_props.push(p);
            }
        }
        let unit_passed = all_results.iter().filter(|r| r.passed).count();
        let unit_failed = all_results.len() - unit_passed;
        let prop_passed = all_props.iter().filter(|p| p.passed).count();
        let prop_failed = all_props.len() - prop_passed;
        let passed = unit_passed + prop_passed;
        let failed = unit_failed + prop_failed;
        #[derive(Serialize)]
        struct ProjectTestOut {
            target: String,
            packages_tested: usize,
            total: usize,
            passed: usize,
            failed: usize,
            tests: Vec<UnitTestResult>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            property_tests: Vec<PropertyTestResult>,
        }
        let human = format!(
            "Project tests ({}): {passed}/{} passed ({unit_passed} unit, {prop_passed} property), {failed} failed",
            target.display(),
            all_results.len() + all_props.len()
        );
        emit_ok(
            "test",
            json_mode,
            ProjectTestOut {
                target: target.display().to_string(),
                packages_tested: projects.len(),
                total: all_results.len() + all_props.len(),
                passed,
                failed,
                tests: all_results,
                property_tests: all_props,
            },
            &human,
        );
        return if failed == 0 { 0 } else { 1 };
    }
    if target.is_file() && target.extension().is_some_and(|e| e == "nex") {
        let test_t0 = std::time::Instant::now();
        let changed_only = args.iter().any(|a| a == "--changed");
        let changed_cache = flag_value(args, "--cache")
            .map(PathBuf::from)
            .unwrap_or_else(|| env::temp_dir().join("nexary_test_changed_cache_v1.json"));
        let policy = match load_policy(args) {
            Ok(p) => p,
            Err(e) => {
                emit_err("test", json_mode, vec![], e);
                return 1;
            }
        };

        let mut changed_plan = None;
        if changed_only {
            let source = match fs::read_to_string(&target) {
                Ok(s) => s,
                Err(e) => {
                    emit_err(
                        "test",
                        json_mode,
                        vec![],
                        format!("error leyendo {}: {e}", target.display()),
                    );
                    return 1;
                }
            };
            let ast = match parse(&source) {
                Ok(a) => a,
                Err(d) => {
                    let mut diags = vec![d.clone()];
                    enrich_diagnostics(&mut diags, Some(&target.display().to_string()));
                    emit_err("test", json_mode, diags, d.to_string());
                    return 1;
                }
            };
            let plan = plan_changed_tests(&target, &source, &ast, &changed_cache);
            if plan.selected_unit_tests.is_empty() && plan.selected_properties.is_empty() {
                let elapsed_ms = test_t0.elapsed().as_secs_f64() * 1000.0;
                #[derive(Serialize)]
                struct ChangedZeroOut {
                    file: String,
                    changed_only: bool,
                    passed: usize,
                    failed: usize,
                    skipped: usize,
                    changed_definitions: Vec<String>,
                    elapsed_ms: f64,
                }
                let skipped = plan.skipped_unit_tests.len() + plan.skipped_properties.len();
                emit_ok(
                    "test",
                    json_mode,
                    ChangedZeroOut {
                        file: target.display().to_string(),
                        changed_only: true,
                        passed: 0,
                        failed: 0,
                        skipped,
                        changed_definitions: plan.changed_definitions,
                        elapsed_ms,
                    },
                    &format!(
                        "NEXARY test --changed ({}): 0 affected, {skipped} skipped ({elapsed_ms:.2} ms)",
                        target.display()
                    ),
                );
                return 0;
            }
            changed_plan = Some(plan);
        }

        let mut mir = match compile_file(&target, &policy) {
            Ok(m) => m,
            Err((mut diags, msg)) => {
                enrich_diagnostics(&mut diags, Some(&target.display().to_string()));
                emit_err("test", json_mode, diags, msg);
                return 1;
            }
        };

        let mut skipped_count = 0usize;
        let mut changed_defs = Vec::new();
        if let Some(ref plan) = changed_plan {
            let sel_u: std::collections::HashSet<&str> = plan
                .selected_unit_tests
                .iter()
                .map(String::as_str)
                .collect();
            let sel_p: std::collections::HashSet<&str> = plan
                .selected_properties
                .iter()
                .map(String::as_str)
                .collect();
            mir.hir.tests.retain(|t| sel_u.contains(t.name.as_str()));
            mir.hir
                .properties
                .retain(|p| sel_p.contains(p.name.as_str()));
            skipped_count = plan.skipped_unit_tests.len() + plan.skipped_properties.len();
            changed_defs = plan.changed_definitions.clone();
        }

        let results = run_unit_tests(&mir);
        let property_tests = run_property_tests(&mir, 64, 0x005E_ED44);
        let unit_passed = results.iter().filter(|r| r.passed).count();
        let unit_failed = results.len().saturating_sub(unit_passed);
        let property_passed = property_tests.iter().filter(|p| p.passed).count();
        let property_failed = property_tests.len().saturating_sub(property_passed);
        let passed = unit_passed + property_passed;
        let failed = unit_failed + property_failed;
        let elapsed_ms = test_t0.elapsed().as_secs_f64() * 1000.0;
        #[derive(Serialize)]
        struct NexUnitTestOut {
            file: String,
            passed: usize,
            failed: usize,
            #[serde(skip_serializing_if = "is_zero")]
            skipped: usize,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            changed_definitions: Vec<String>,
            elapsed_ms: f64,
            results: Vec<UnitTestResult>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            property_tests: Vec<PropertyTestResult>,
        }
        fn is_zero(n: &usize) -> bool {
            *n == 0
        }
        let summary = if changed_only {
            format!(
                "NEXARY test --changed ({}): {unit_passed} unit + {property_passed} property passed, {skipped_count} skipped, {failed} failed ({elapsed_ms:.2} ms)",
                target.display()
            )
        } else if property_tests.is_empty() {
            format!(
                "NEXARY unit tests ({}): {unit_passed} passed, {unit_failed} failed ({elapsed_ms:.2} ms)",
                target.display()
            )
        } else {
            format!(
                "NEXARY tests ({}): {unit_passed} unit + {property_passed} property passed, {failed} failed ({elapsed_ms:.2} ms)",
                target.display()
            )
        };
        if failed == 0 {
            if let Some(ref plan) = changed_plan {
                save_test_snapshot(&target, &plan.snapshot, &changed_cache);
            }
            emit_ok(
                "test",
                json_mode,
                NexUnitTestOut {
                    file: target.display().to_string(),
                    passed,
                    failed,
                    skipped: skipped_count,
                    changed_definitions: changed_defs,
                    elapsed_ms,
                    results,
                    property_tests,
                },
                &summary,
            );
            return 0;
        } else {
            let mut errs: Vec<String> = results
                .iter()
                .filter_map(|r| {
                    r.error
                        .as_ref()
                        .map(|e| format!("test '{}' FAILED: {e}", r.name))
                })
                .collect();
            for p in &property_tests {
                if !p.passed {
                    let shrunk = p
                        .shrunk_counterexample
                        .as_ref()
                        .map(|pairs| {
                            pairs
                                .iter()
                                .map(|(k, v)| format!("{k}={v}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    let err_msg = p.error.as_deref().unwrap_or("property failed");
                    errs.push(format!(
                        "property '{}' FAILED after {} cases (minimal counterexample after {} shrink steps: [{shrunk}]): {err_msg}",
                        p.name, p.cases_tested, p.shrink_steps
                    ));
                }
            }
            emit_err("test", json_mode, vec![], errs.join("; "));
            return 1;
        }
    }

    match run_conformance_suite(&target, false) {
        Ok((pos, neg)) => {
            #[derive(Serialize)]
            struct TestOut {
                positive_passed: usize,
                negative_passed: usize,
            }
            emit_ok(
                "test",
                json_mode,
                TestOut {
                    positive_passed: pos,
                    negative_passed: neg,
                },
                &format!("Conformance OK: {pos} positivos, {neg} negativos"),
            );
            0
        }
        Err(e) => {
            emit_err("test", json_mode, vec![], e);
            1
        }
    }
}

fn cmd_verify(args: &[String], json_mode: bool) -> u8 {
    if let Some(repro_file) = flag_value(args, "--reproducible") {
        let policy = match load_policy(args) {
            Ok(p) => p,
            Err(e) => {
                emit_err("verify", json_mode, vec![], e);
                return 1;
            }
        };
        let path = Path::new(repro_file);
        let mir_a = match compile_file(path, &policy) {
            Ok(m) => m,
            Err((diags, msg)) => {
                emit_err("verify", json_mode, diags, msg);
                return 1;
            }
        };
        let mir_b = match compile_file(path, &policy) {
            Ok(m) => m,
            Err((diags, msg)) => {
                emit_err("verify", json_mode, diags, msg);
                return 1;
            }
        };

        let rust_sha_a = sha256_hex(emit_rust(&mir_a).as_bytes());
        let rust_sha_b = sha256_hex(emit_rust(&mir_b).as_bytes());
        let rust_ok = rust_sha_a == rust_sha_b;

        let (wasm_sha, wasm_ok) = match (emit_wasm_bytes(&mir_a), emit_wasm_bytes(&mir_b)) {
            (Ok(a), Ok(b)) => {
                let sa = sha256_hex(&a.bytes);
                let sb = sha256_hex(&b.bytes);
                (Some(sa.clone()), Some(sa == sb))
            }
            _ => (None, None),
        };

        let mod_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("nexary_repro");
        let (obj_sha, obj_ok) = match (
            emit_object_bytes(&mir_a, mod_name),
            emit_object_bytes(&mir_b, mod_name),
        ) {
            (Ok(a), Ok(b)) => {
                let sa = sha256_hex(&a.bytes);
                let sb = sha256_hex(&b.bytes);
                (Some(sa.clone()), Some(sa == sb))
            }
            _ => (None, None),
        };

        let all_ok = rust_ok && wasm_ok.unwrap_or(true) && obj_ok.unwrap_or(true);

        #[derive(Serialize)]
        struct ReproducibleOut {
            file: String,
            rust_aot_sha256: String,
            rust_aot_reproducible: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            wasm_sha256: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            wasm_reproducible: Option<bool>,
            #[serde(skip_serializing_if = "Option::is_none")]
            native_obj_sha256: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            native_obj_reproducible: Option<bool>,
            all_reproducible: bool,
        }

        let out = ReproducibleOut {
            file: repro_file.to_string(),
            rust_aot_sha256: rust_sha_a.clone(),
            rust_aot_reproducible: rust_ok,
            wasm_sha256: wasm_sha,
            wasm_reproducible: wasm_ok,
            native_obj_sha256: obj_sha,
            native_obj_reproducible: obj_ok,
            all_reproducible: all_ok,
        };
        if all_ok {
            emit_ok(
                "verify",
                json_mode,
                out,
                &format!(
                    "REPRODUCIBLE OK ({repro_file}): rust={}, wasm={:?}, obj={:?}",
                    &rust_sha_a[..16],
                    wasm_ok,
                    obj_ok
                ),
            );
            return 0;
        }
        emit_err(
            "verify",
            json_mode,
            vec![],
            format!("no-determinismo detectado compilando {repro_file}"),
        );
        return 1;
    }

    if let Some(contract_target) = flag_value(args, "--contracts") {
        let strict_contracts = args.iter().any(|a| a == "--strict-contracts");
        let target_flag = flag_value(args, "--target").map(ToString::to_string);
        let resolved = match resolve_project_or_file(Path::new(contract_target)) {
            Ok(r) => r,
            Err(e) => {
                emit_err("verify", json_mode, vec![], e);
                return 1;
            }
        };

        if let ResolvedTarget::Workspace(ws) = resolved {
            #[derive(Serialize)]
            struct MemberContractsOut {
                member: String,
                entry: String,
                functions_checked: usize,
                universally_proven_functions: usize,
                termination_proven_functions: usize,
                total_admissible_verified: usize,
                total_grid_cases: usize,
                functions: Vec<nex_verify::ContractFnSummary>,
                skipped_functions: Vec<nex_verify::SkippedContractFn>,
                all_contracts_hold: bool,
            }
            #[derive(Serialize)]
            struct WorkspaceContractsOut {
                workspace_root: String,
                members_checked: usize,
                functions_checked: usize,
                universally_proven_functions: usize,
                termination_proven_functions: usize,
                total_admissible_verified: usize,
                total_grid_cases: usize,
                members: Vec<MemberContractsOut>,
                all_contracts_hold: bool,
            }

            let mut members_out = Vec::with_capacity(ws.members.len());
            let mut total_fns = 0usize;
            let mut total_declared = 0usize;
            let mut total_univ = 0usize;
            let mut total_term = 0usize;
            let mut total_adm = 0usize;
            let mut total_grid = 0usize;
            let mut unproved_msgs = Vec::new();

            for member in &ws.members {
                let (policy, _) = match project_compile_policy(member, None, target_flag.clone()) {
                    Ok(pair) => pair,
                    Err(e) => {
                        emit_err("verify", json_mode, vec![], e);
                        return 1;
                    }
                };
                let mir = match compile_file(&member.entry, &policy) {
                    Ok(m) => m,
                    Err((diags, msg)) => {
                        emit_err("verify", json_mode, diags, msg);
                        return 1;
                    }
                };
                let report = match verify_contracts_bounded(&mir) {
                    Ok(r) => r,
                    Err(e) => {
                        emit_err(
                            "verify",
                            json_mode,
                            vec![],
                            format!("member '{}': {e}", member.name),
                        );
                        return 1;
                    }
                };
                unproved_msgs.extend(
                    report
                        .unproven_descriptions()
                        .into_iter()
                        .map(|d| format!("{}::{d}", member.name)),
                );
                total_declared += report.functions_with_contracts();
                total_fns += report.functions_checked;
                total_univ += report.universally_proven_functions;
                total_term += report.termination_proven_functions;
                total_adm += report.total_admissible_verified;
                total_grid += report.total_grid_cases;
                members_out.push(MemberContractsOut {
                    member: member.name.clone(),
                    entry: member.entry.display().to_string(),
                    functions_checked: report.functions_checked,
                    universally_proven_functions: report.universally_proven_functions,
                    termination_proven_functions: report.termination_proven_functions,
                    total_admissible_verified: report.total_admissible_verified,
                    total_grid_cases: report.total_grid_cases,
                    functions: report.functions,
                    skipped_functions: report.skipped_functions,
                    all_contracts_hold: report.all_contracts_hold,
                });
            }

            if strict_contracts && !unproved_msgs.is_empty() {
                emit_err(
                    "verify",
                    json_mode,
                    vec![],
                    format!(
                        "STRICT CONTRACTS FAILED ({contract_target}): {total_univ}/{total_declared} universally_proven; pendientes: {}",
                        unproved_msgs.join(" | ")
                    ),
                );
                return 1;
            }
            let out = WorkspaceContractsOut {
                workspace_root: ws.root.display().to_string(),
                members_checked: members_out.len(),
                functions_checked: total_fns,
                universally_proven_functions: total_univ,
                termination_proven_functions: total_term,
                total_admissible_verified: total_adm,
                total_grid_cases: total_grid,
                members: members_out,
                all_contracts_hold: unproved_msgs.is_empty(),
            };
            let mut human = format!(
                "WORKSPACE CONTRACTS {} ({contract_target}): {} paquete(s), {} función(es) ({} universally_proven), {} casos admisibles verificados",
                contracts_verdict(out.all_contracts_hold),
                out.members_checked,
                out.functions_checked,
                out.universally_proven_functions,
                out.total_admissible_verified
            );
            append_unproven(&mut human, &unproved_msgs);
            emit_ok("verify", json_mode, out, &human);
            return 0;
        }

        let (entry_path, policy) = match resolved {
            ResolvedTarget::SingleFile(p) => {
                let policy = match load_policy(args) {
                    Ok(pol) => pol,
                    Err(e) => {
                        emit_err("verify", json_mode, vec![], e);
                        return 1;
                    }
                };
                (p, policy)
            }
            ResolvedTarget::Project(proj) => {
                let override_m = flag_value(args, "--manifest").map(Path::new);
                let (policy, _) = match project_compile_policy(&proj, override_m, target_flag) {
                    Ok(pair) => pair,
                    Err(e) => {
                        emit_err("verify", json_mode, vec![], e);
                        return 1;
                    }
                };
                (proj.entry, policy)
            }
            ResolvedTarget::Workspace(_) => unreachable!(),
        };
        let mir = match compile_file(&entry_path, &policy) {
            Ok(m) => m,
            Err((diags, msg)) => {
                emit_err("verify", json_mode, diags, msg);
                return 1;
            }
        };
        match verify_contracts_bounded(&mir) {
            Ok(report) => {
                if strict_contracts && !report.all_contracts_hold {
                    let msg = strict_contracts_error(contract_target, &report);
                    emit_err("verify", json_mode, vec![], msg);
                    return 1;
                }
                let mut human = format!(
                    "CONTRACTS {} ({contract_target}): {} función(es) ({} universally_proven), {} casos admisibles verificados ({} en grilla)",
                    contracts_verdict(report.all_contracts_hold),
                    report.functions_with_contracts(),
                    report.universally_proven_functions,
                    report.total_admissible_verified,
                    report.total_grid_cases
                );
                append_unproven(&mut human, &report.unproven_descriptions());
                emit_ok("verify", json_mode, report, &human);
                return 0;
            }
            Err(e) => {
                emit_err("verify", json_mode, vec![], e);
                return 1;
            }
        }
    }

    let dir = PathBuf::from(flag_value(args, "--conformance").unwrap_or("conformance"));
    let deep = args.iter().any(|a| a == "--deep");
    let deep_report = if deep {
        match run_all_invariants() {
            Ok(rep) => Some(rep),
            Err(e) => {
                emit_err(
                    "verify",
                    json_mode,
                    vec![],
                    format!("deep verify failed: {e}"),
                );
                return 1;
            }
        }
    } else {
        None
    };

    match run_conformance_suite(&dir, true) {
        Ok((pos, neg)) => {
            #[derive(Serialize)]
            struct VerifyOut {
                differential_positive_passed: usize,
                negative_passed: usize,
                rustc_verified: bool,
                #[serde(skip_serializing_if = "Option::is_none")]
                deep_invariants: Option<VerifyReport>,
            }
            emit_ok(
                "verify",
                json_mode,
                VerifyOut {
                    differential_positive_passed: pos,
                    negative_passed: neg,
                    rustc_verified: true,
                    deep_invariants: deep_report,
                },
                &format!(
                    "VERIFY OK: {pos} positivos (diferencial MIR==rustc), {neg} negativos{}",
                    if deep {
                        " + 3-way Cranelift/E12/fuzz invariants OK"
                    } else {
                        ""
                    }
                ),
            );
            0
        }
        Err(e) => {
            emit_err("verify", json_mode, vec![], e);
            1
        }
    }
}

fn cmd_package(args: &[String], json_mode: bool) -> u8 {
    let Some(app_dir) = first_positional(args) else {
        emit_err(
            "package",
            json_mode,
            vec![],
            "especifica directorio de app".to_string(),
        );
        return 1;
    };
    let app_path = PathBuf::from(app_dir);
    let out_dir = PathBuf::from(flag_value(args, "--out").unwrap_or("dist"));
    let target = flag_value(args, "--target").unwrap_or("windows");

    let manifest_raw = match fs::read_to_string(app_path.join("manifest.json")) {
        Ok(s) => s,
        Err(e) => {
            emit_err(
                "package",
                json_mode,
                vec![],
                format!("falta manifest.json: {e}"),
            );
            return 1;
        }
    };
    let manifest = match AppManifest::parse_json(&manifest_raw) {
        Ok(m) => m,
        Err(e) => {
            emit_err("package", json_mode, vec![], e.to_string());
            return 1;
        }
    };

    // Find a .nex file inside app_dir/src
    let nex_file = fs::read_dir(app_path.join("src")).ok().and_then(|rd| {
        rd.filter_map(|e| e.ok().map(|x| x.path()))
            .find(|p| p.extension().is_some_and(|e| e == "nex"))
    });

    let Some(nex_path) = nex_file else {
        emit_err(
            "package",
            json_mode,
            vec![],
            "no se encontró archivo .nex en src/".to_string(),
        );
        return 1;
    };

    let policy = manifest.to_compile_policy(Some(target.to_string()));
    let mir = match compile_file(&nex_path, &policy) {
        Ok(m) => m,
        Err((diags, msg)) => {
            emit_err("package", json_mode, diags, msg);
            return 1;
        }
    };
    let rust_code = emit_rust(&mir);
    let artifact_sha = sha256_hex(rust_code.as_bytes());

    if let Err(e) = fs::create_dir_all(&out_dir) {
        emit_err("package", json_mode, vec![], e.to_string());
        return 2;
    }

    let artifact_name = format!(
        "{}-{}.rs",
        manifest.application.id, manifest.application.version
    );
    let artifact_path = out_dir.join(&artifact_name);
    if let Err(e) = fs::write(&artifact_path, &rust_code) {
        emit_err("package", json_mode, vec![], e.to_string());
        return 2;
    }

    let lock_sha = fs::read("Cargo.lock").ok().map(|b| sha256_hex(&b));
    let sbom = build_sbom(
        &manifest,
        target,
        vec![SbomComponent {
            name: manifest.application.id.clone(),
            version: manifest.application.version.clone(),
            license: "MIT OR Apache-2.0".to_string(),
            sha256: artifact_sha.clone(),
        }],
    );
    let provenance = ProvenanceAttestation {
        predicate_type: "https://slsa.dev/provenance/v1".to_string(),
        subject_name: artifact_name.clone(),
        subject_sha256: artifact_sha.clone(),
        builder_id: "nexary-cli-0.1.0-local".to_string(),
        rustc_version: probe_cmd("rustc", &["--version"]).unwrap_or_else(|| "unknown".to_string()),
        target: target.to_string(),
        lockfile_sha256: lock_sha,
        reproducible_flags: vec!["--edition=2021".to_string(), "--locked".to_string()],
    };

    let sbom_name = format!("{}.sbom.cdx.json", manifest.application.id);
    let prov_name = format!("{}.provenance.json", manifest.application.id);
    let sbom_path = out_dir.join(&sbom_name);
    let prov_path = out_dir.join(&prov_name);
    let sbom_json = serde_json::to_string_pretty(&sbom).unwrap_or_default();
    let prov_json = serde_json::to_string_pretty(&provenance).unwrap_or_default();
    let _ = fs::write(&sbom_path, &sbom_json);
    let _ = fs::write(&prov_path, &prov_json);

    let signature_path = if let Some(sign_key) = flag_value(args, "--sign-key") {
        let sig = sign_bundle(
            sign_key.as_bytes(),
            &artifact_name,
            &sbom_name,
            &prov_name,
            rust_code.as_bytes(),
            sbom_json.as_bytes(),
            prov_json.as_bytes(),
        );
        let sig_path = out_dir.join(format!("{}.signature.json", manifest.application.id));
        if let Ok(sig_json) = serde_json::to_string_pretty(&sig) {
            let _ = fs::write(&sig_path, sig_json);
        }
        Some(sig_path.display().to_string())
    } else {
        None
    };

    #[derive(Serialize)]
    struct PackageOut {
        artifact: String,
        sha256: String,
        sbom: String,
        provenance: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
    }
    emit_ok(
        "package",
        json_mode,
        PackageOut {
            artifact: artifact_path.display().to_string(),
            sha256: artifact_sha,
            sbom: sbom_path.display().to_string(),
            provenance: prov_path.display().to_string(),
            signature: signature_path,
        },
        &format!(
            "Empaquetado OK: {} + SBOM + Provenance en {}",
            artifact_name,
            out_dir.display()
        ),
    );
    0
}

fn rendered_to_ui_node(
    prefix: &str,
    idx: usize,
    item: RenderedViewItem,
    inputs: &HashMap<String, String>,
    scroll_offset: f32,
) -> UiNode {
    let key = format!("{prefix}_{idx}");
    match item {
        RenderedViewItem::Heading(text) => UiNode::heading(key, text),
        RenderedViewItem::Text(text) => UiNode::text(key, text),
        RenderedViewItem::Button { label, action_id } => UiNode::button(key, label, action_id),
        RenderedViewItem::Input {
            label,
            placeholder,
            input_id,
        } => UiNode {
            key,
            kind: UiNodeKind::TextInput {
                label,
                value: inputs.get(&input_id).cloned().unwrap_or_default(),
                placeholder,
                input_id,
            },
        },
        RenderedViewItem::Row(items) => {
            let children = items
                .into_iter()
                .enumerate()
                .map(|(j, sub)| rendered_to_ui_node(&key, j, sub, inputs, scroll_offset))
                .collect();
            UiNode::row(key, children)
        }
        RenderedViewItem::Card { title, items } => {
            let children = items
                .into_iter()
                .enumerate()
                .map(|(j, sub)| rendered_to_ui_node(&key, j, sub, inputs, scroll_offset))
                .collect();
            UiNode::card(key, title, children)
        }
        RenderedViewItem::Badge(label) => UiNode::badge(key, label),
        RenderedViewItem::Divider => UiNode::divider(key),
        RenderedViewItem::Progress { label, percent } => UiNode::progress(key, label, percent),
        RenderedViewItem::CheckBox {
            label,
            checked,
            action_id,
        } => UiNode::checkbox(key, label, checked, action_id),
        RenderedViewItem::Slider {
            label,
            value,
            min,
            max,
            action_id,
        } => UiNode::slider(key, label, value, min, max, action_id),
        RenderedViewItem::Tabs {
            labels,
            active,
            action_prefix,
        } => UiNode::tabs(key, labels, active, action_prefix),
        RenderedViewItem::VirtualList {
            label,
            items,
            viewport_height,
        } => UiNode::virtual_list(key, label, &items, scroll_offset, viewport_height as f32),
        RenderedViewItem::Select {
            label,
            options,
            selected,
            action_prefix,
        } => UiNode::select(key, label, options, selected, action_prefix),
        RenderedViewItem::Banner { kind, text } => UiNode::banner(key, kind, text),
        RenderedViewItem::Stat {
            label,
            value,
            delta,
        } => UiNode::stat(key, label, value, delta),
        RenderedViewItem::Toggle {
            label,
            on,
            action_id,
        } => UiNode::toggle(key, label, on, action_id),
        RenderedViewItem::Table { headers, rows } => UiNode::table(key, headers, rows),
        RenderedViewItem::CodeBlock(text) => UiNode::code_block(key, text),
        RenderedViewItem::Chip {
            label,
            selected,
            action_id,
        } => UiNode::chip(key, label, selected, action_id),
        RenderedViewItem::Modal {
            title,
            visible,
            close_action_id,
            items,
        } => {
            let children = items
                .into_iter()
                .enumerate()
                .map(|(j, sub)| rendered_to_ui_node(&key, j, sub, inputs, scroll_offset))
                .collect();
            UiNode::modal(key, title, visible, close_action_id, children)
        }
        RenderedViewItem::Accordion {
            title,
            expanded,
            toggle_action_id,
            items,
        } => {
            let children = items
                .into_iter()
                .enumerate()
                .map(|(j, sub)| rendered_to_ui_node(&key, j, sub, inputs, scroll_offset))
                .collect();
            UiNode::accordion(key, title, expanded, toggle_action_id, children)
        }
        RenderedViewItem::Toast {
            kind,
            text,
            visible,
            dismiss_action_id,
        } => UiNode::toast(key, kind, text, visible, dismiss_action_id),
        RenderedViewItem::Breadcrumb {
            items,
            action_prefix,
        } => UiNode::breadcrumb(key, items, action_prefix),
        RenderedViewItem::Pagination {
            page,
            total_pages,
            action_prefix,
        } => UiNode::pagination(key, page, total_pages, action_prefix),
        RenderedViewItem::Stepper {
            steps,
            active_step,
            action_prefix,
        } => UiNode::stepper(key, steps, active_step, action_prefix),
        RenderedViewItem::TreeView {
            label,
            nodes,
            selected,
            action_prefix,
        } => UiNode::tree_view(key, label, nodes, selected, action_prefix),
        RenderedViewItem::Gauge {
            label,
            value,
            max,
            unit,
        } => UiNode::gauge(key, label, value, max, unit),
        RenderedViewItem::SplitPane {
            ratio_pct,
            left,
            right,
        } => {
            let l_nodes = left
                .into_iter()
                .enumerate()
                .map(|(j, sub)| {
                    rendered_to_ui_node(&format!("{key}_l"), j, sub, inputs, scroll_offset)
                })
                .collect();
            let r_nodes = right
                .into_iter()
                .enumerate()
                .map(|(j, sub)| {
                    rendered_to_ui_node(&format!("{key}_r"), j, sub, inputs, scroll_offset)
                })
                .collect();
            UiNode::split_pane(key, ratio_pct, l_nodes, r_nodes)
        }
        RenderedViewItem::Sparkline {
            label,
            samples,
            unit,
        } => UiNode::sparkline(key, label, samples, unit),
        RenderedViewItem::TagGroup {
            label,
            tags,
            active_idx,
            action_prefix,
        } => UiNode::tag_group(key, label, tags, active_idx, action_prefix),
        RenderedViewItem::StatusDot { label, level } => UiNode::status_dot(key, label, level),
        RenderedViewItem::KeyValueList { title, pairs } => {
            UiNode::key_value_list(key, title, pairs)
        }
        RenderedViewItem::ProgressRing { label, percent } => {
            UiNode::progress_ring(key, label, percent)
        }
        RenderedViewItem::Timeline { title, events } => UiNode::timeline(key, title, events),
        RenderedViewItem::BarChart {
            title,
            entries,
            unit,
        } => UiNode::bar_chart(key, title, entries, unit),
        RenderedViewItem::Callout { kind, title, body } => UiNode::callout(key, kind, title, body),
        RenderedViewItem::MetricGrid { title, items } => UiNode::metric_grid(key, title, items),
        RenderedViewItem::LogStream { title, lines } => UiNode::log_stream(key, title, lines),
        RenderedViewItem::Heatmap { title, rows } => UiNode::heatmap(key, title, rows),
        RenderedViewItem::DiffView { title, lines } => UiNode::diff_view(key, title, lines),
        RenderedViewItem::Flamegraph { title, frames } => UiNode::flamegraph(key, title, frames),
        RenderedViewItem::CommandPalette {
            title,
            items,
            selected,
            action_prefix,
        } => UiNode::command_palette(key, title, items, selected, action_prefix),
        RenderedViewItem::KanbanBoard { title, columns } => {
            UiNode::kanban_board(key, title, columns)
        }
        RenderedViewItem::AlertFeed {
            title,
            alerts,
            selected,
            action_prefix,
        } => UiNode::alert_feed(key, title, alerts, selected, action_prefix),
        RenderedViewItem::GanttChart { title, tasks } => UiNode::gantt_chart(key, title, tasks),
        RenderedViewItem::Checklist {
            title,
            items,
            selected,
            action_prefix,
        } => UiNode::checklist(key, title, items, selected, action_prefix),
        RenderedViewItem::SparkBar { title, bars } => UiNode::spark_bar(key, title, bars),
        RenderedViewItem::StepLog {
            title,
            steps,
            selected,
            action_prefix,
        } => UiNode::step_log(key, title, steps, selected, action_prefix),
        RenderedViewItem::HexDump { title, rows } => UiNode::hex_dump(key, title, rows),
        RenderedViewItem::FilterBar {
            title,
            filters,
            active_idx,
            action_prefix,
        } => UiNode::filter_bar(key, title, filters, active_idx, action_prefix),
        RenderedViewItem::MatrixGrid { title, cells } => UiNode::matrix_grid(key, title, cells),
        RenderedViewItem::ActionBar {
            title,
            actions,
            active_idx,
            action_prefix,
        } => UiNode::action_bar(key, title, actions, active_idx, action_prefix),
        RenderedViewItem::RangeBar { title, ranges } => UiNode::range_bar(key, title, ranges),
        RenderedViewItem::SegmentControl {
            title,
            segments,
            active_idx,
            action_prefix,
        } => UiNode::segment_control(key, title, segments, active_idx, action_prefix),
        RenderedViewItem::Candlestick { title, candles } => {
            UiNode::candlestick(key, title, candles)
        }
        RenderedViewItem::RadioGroup {
            title,
            options,
            active_idx,
            action_prefix,
        } => UiNode::radio_group(key, title, options, active_idx, action_prefix),
        RenderedViewItem::MeterBar { title, meters } => UiNode::meter_bar(key, title, meters),
        RenderedViewItem::TabStrip {
            title,
            tabs,
            active_idx,
            action_prefix,
        } => UiNode::tab_strip(key, title, tabs, active_idx, action_prefix),
        RenderedViewItem::DonutChart { title, slices } => UiNode::donut_chart(key, title, slices),
        RenderedViewItem::ChipBar {
            title,
            chips,
            active_idx,
            action_prefix,
        } => UiNode::chip_bar(key, title, chips, active_idx, action_prefix),
    }
}

fn cmd_doc(args: &[String], json_mode: bool) -> u8 {
    let target_str = first_positional(args).unwrap_or(".");
    let target = match resolve_project_or_file(Path::new(target_str)) {
        Ok(t) => t,
        Err(e) => {
            emit_err("doc", json_mode, vec![], e);
            return 1;
        }
    };
    let out_opt = flag_value(args, "-o")
        .or_else(|| flag_value(args, "--output"))
        .map(str::to_string);
    let check_mode = args.iter().any(|a| a == "--check");
    if check_mode && out_opt.is_none() {
        emit_err(
            "doc",
            json_mode,
            vec![],
            "doc --check requiere -o <archivo.md|dir>".to_string(),
        );
        return 1;
    }

    match target {
        ResolvedTarget::Workspace(ws) => {
            let mut pkg_docs = Vec::with_capacity(ws.members.len());
            let mut per_pkg_md: Vec<(String, String)> = Vec::with_capacity(ws.members.len());
            for member in &ws.members {
                let mut ast_files = vec![member.entry.clone()];
                let src_dir = member.root.join("src");
                if src_dir.is_dir() {
                    if let Ok(rd) = fs::read_dir(&src_dir) {
                        let mut extras: Vec<PathBuf> = rd
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| {
                                p.is_file()
                                    && p.extension().is_some_and(|e| e == "nex")
                                    && p != &member.entry
                            })
                            .collect();
                        extras.sort();
                        ast_files.extend(extras);
                    }
                }
                let (policy, _) = project_compile_policy(
                    member,
                    flag_value(args, "--manifest").map(Path::new),
                    flag_value(args, "--target").map(str::to_string),
                )
                .unwrap_or_else(|_| (CompilePolicy::default(), String::new()));
                let mut combined_md =
                    format!("# Package `{}` (`{}`)\n\n", member.name, member.version);
                let mut structs = 0usize;
                let mut enums = 0usize;
                let mut functions = 0usize;
                let mut apps = 0usize;
                let mut tests = 0usize;
                let mut univ_proven = 0usize;

                for mod_path in &ast_files {
                    let raw = match fs::read_to_string(mod_path) {
                        Ok(s) => s,
                        Err(e) => {
                            emit_err(
                                "doc",
                                json_mode,
                                vec![],
                                format!("no se pudo leer '{}': {e}", mod_path.display()),
                            );
                            return 1;
                        }
                    };
                    let ast = match parse(&raw) {
                        Ok(p) => p,
                        Err(d) => {
                            emit_err(
                                "doc",
                                json_mode,
                                vec![d],
                                format!("error de sintaxis en '{}'", mod_path.display()),
                            );
                            return 1;
                        }
                    };
                    let mir = compile_file(mod_path, &policy).ok();
                    let rel_disp = mod_path
                        .strip_prefix(&member.root)
                        .unwrap_or(mod_path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let rep = docgen::generate_markdown_doc(&rel_disp, &ast, mir.as_ref(), None);
                    structs += rep.structs;
                    enums += rep.enums;
                    functions += rep.functions;
                    apps += rep.apps;
                    tests += rep.tests;
                    univ_proven += rep.universally_proven_functions;
                    combined_md.push_str(&rep.markdown);
                    combined_md.push('\n');
                }
                let doc_file = format!("{}.md", member.name);
                let entry_rel = member
                    .entry
                    .strip_prefix(&member.root)
                    .unwrap_or(&member.entry)
                    .to_string_lossy()
                    .replace('\\', "/");
                let deps: Vec<String> = member
                    .dependencies
                    .iter()
                    .map(|(k, v)| format!("{k} {v}"))
                    .collect();
                pkg_docs.push(docgen::WorkspacePackageDoc {
                    name: member.name.clone(),
                    version: member.version.clone(),
                    entry: entry_rel,
                    dependencies: deps,
                    structs,
                    enums,
                    functions,
                    apps,
                    tests,
                    universally_proven_functions: univ_proven,
                    doc_file: doc_file.clone(),
                });
                per_pkg_md.push((doc_file, combined_md));
            }
            let ws_disp = ws.root.display().to_string();
            let index_md = docgen::build_workspace_index_markdown(&ws_disp, &pkg_docs);
            if let Some(ref dest_dir) = out_opt {
                let dir = Path::new(dest_dir);
                if check_mode {
                    if let Err(e) = docgen::check_doc_matches(&dir.join("INDEX.md"), &index_md) {
                        emit_err("doc", json_mode, vec![], e);
                        return 1;
                    }
                    for (fname, content) in &per_pkg_md {
                        if let Err(e) = docgen::check_doc_matches(&dir.join(fname), content) {
                            emit_err("doc", json_mode, vec![], e);
                            return 1;
                        }
                    }
                } else {
                    if let Err(e) = fs::create_dir_all(dir) {
                        emit_err(
                            "doc",
                            json_mode,
                            vec![],
                            format!("no se pudo crear directorio '{dest_dir}': {e}"),
                        );
                        return 1;
                    }
                    if let Err(e) = fs::write(dir.join("INDEX.md"), &index_md) {
                        emit_err(
                            "doc",
                            json_mode,
                            vec![],
                            format!("no se pudo escribir INDEX.md: {e}"),
                        );
                        return 1;
                    }
                    for (fname, content) in &per_pkg_md {
                        if let Err(e) = fs::write(dir.join(fname), content) {
                            emit_err(
                                "doc",
                                json_mode,
                                vec![],
                                format!("no se pudo escribir '{fname}': {e}"),
                            );
                            return 1;
                        }
                    }
                }
            }
            let total_functions: usize = pkg_docs.iter().map(|p| p.functions).sum();
            let total_universally_proven: usize = pkg_docs
                .iter()
                .map(|p| p.universally_proven_functions)
                .sum();
            let ws_report = docgen::WorkspaceDocReport {
                workspace_root: ws_disp,
                output_dir: out_opt.clone(),
                total_packages: pkg_docs.len(),
                total_functions,
                total_universally_proven,
                packages: pkg_docs,
                index_markdown: index_md.clone(),
            };
            if json_mode {
                emit_ok("doc", true, ws_report, "");
            } else if let Some(ref dest_dir) = out_opt {
                println!(
                    "Documentación de workspace generada en {dest_dir} ({} paquetes, {} fns, {} universally_proven)",
                    ws_report.total_packages,
                    ws_report.total_functions,
                    ws_report.total_universally_proven
                );
            } else {
                print!("{index_md}");
            }
            0
        }
        ResolvedTarget::Project(proj) => {
            let (policy, _) = project_compile_policy(
                &proj,
                flag_value(args, "--manifest").map(Path::new),
                flag_value(args, "--target").map(str::to_string),
            )
            .unwrap_or_else(|_| (CompilePolicy::default(), String::new()));
            emit_single_file_doc(&proj.entry, &policy, out_opt, check_mode, json_mode)
        }
        ResolvedTarget::SingleFile(path) => {
            let policy = load_policy(args).unwrap_or_default();
            emit_single_file_doc(&path, &policy, out_opt, check_mode, json_mode)
        }
    }
}

fn emit_single_file_doc(
    path: &Path,
    policy: &CompilePolicy,
    out_path: Option<String>,
    check_mode: bool,
    json_mode: bool,
) -> u8 {
    let file = path.display().to_string();
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            emit_err(
                "doc",
                json_mode,
                vec![],
                format!("no se pudo leer '{file}': {e}"),
            );
            return 1;
        }
    };
    let ast = match parse(&raw) {
        Ok(p) => p,
        Err(d) => {
            emit_err(
                "doc",
                json_mode,
                vec![d],
                "error de sintaxis al generar docs".to_string(),
            );
            return 1;
        }
    };
    let mir = compile_file(path, policy).ok();
    let report = docgen::generate_markdown_doc(&file, &ast, mir.as_ref(), out_path.clone());
    if let Some(ref dest) = out_path {
        if check_mode {
            if let Err(e) = docgen::check_doc_matches(Path::new(dest), &report.markdown) {
                emit_err("doc", json_mode, vec![], e);
                return 1;
            }
        } else {
            if let Some(parent) = Path::new(dest).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = fs::create_dir_all(parent);
                }
            }
            if let Err(e) = fs::write(dest, &report.markdown) {
                emit_err(
                    "doc",
                    json_mode,
                    vec![],
                    format!("no se pudo escribir '{dest}': {e}"),
                );
                return 1;
            }
        }
    }
    if json_mode {
        emit_ok("doc", true, report, "");
    } else if let Some(ref dest) = out_path {
        println!(
            "Documentación generada en {dest} ({} structs, {} enums, {} fns, {} apps, {} universally_proven)",
            report.structs,
            report.enums,
            report.functions,
            report.apps,
            report.universally_proven_functions
        );
    } else {
        print!("{}", report.markdown);
    }
    0
}

fn cmd_ui_ir(args: &[String], json_mode: bool) -> u8 {
    let Some(file) = first_positional(args) else {
        emit_err(
            "ui-ir",
            json_mode,
            vec![],
            "especifica archivo .nex".to_string(),
        );
        return 1;
    };
    let policy = match load_policy(args) {
        Ok(p) => p,
        Err(e) => {
            emit_err("ui-ir", json_mode, vec![], e);
            return 1;
        }
    };
    let mir = match compile_file(Path::new(file), &policy) {
        Ok(m) => m,
        Err((diags, msg)) => {
            emit_err("ui-ir", json_mode, diags, msg);
            return 1;
        }
    };

    if mir.hir.views.is_empty() {
        emit_err(
            "ui-ir",
            json_mode,
            vec![],
            "el archivo no declara ningún bloque 'view'".to_string(),
        );
        return 1;
    }

    #[derive(Serialize)]
    struct LoweredView {
        name: String,
        ui_tree: UiNode,
        draw_commands: usize,
        semantic_nodes: usize,
        focusable_keys: Vec<String>,
    }

    let mut lowered = Vec::new();
    for view in &mir.hir.views {
        let rendered = match eval_pure_view(&mir, &view.items) {
            Ok(items) => items,
            Err(d) => {
                emit_err("ui-ir", json_mode, vec![d.clone()], d.to_string());
                return 1;
            }
        };
        let empty_inputs = HashMap::new();
        let children: Vec<UiNode> = rendered
            .into_iter()
            .enumerate()
            .map(|(idx, item)| rendered_to_ui_node(&view.name, idx, item, &empty_inputs, 0.0))
            .collect();
        let tree = UiNode {
            key: view.name.clone(),
            kind: UiNodeKind::Column {
                gap: 8.0,
                padding: 16.0,
                children,
            },
        };
        let dl = build_scene(&tree, 800.0, 600.0, &Theme::default(), None);
        lowered.push(LoweredView {
            name: view.name.clone(),
            ui_tree: tree,
            draw_commands: dl.commands.len(),
            semantic_nodes: dl.semantics.nodes.len(),
            focusable_keys: dl.semantics.focusable_keys(),
        });
    }

    let summary = format!(
        "UI IR OK: {} vista(s) compiladas desde {file}",
        lowered.len()
    );
    emit_ok("ui-ir", json_mode, lowered, &summary);
    0
}

fn cmd_experiments(json_mode: bool) -> u8 {
    use std::time::Instant;

    let e04 = run_e04_experiment(512, 16, 1000);
    let e04_perceus_collections = run_perceus_collection_benchmark(2_000);
    let e07_64 = run_e07_experiment(64 * 64);
    let e07_512 = run_e07_experiment(512 * 512);
    let e07_1024 = run_e07_experiment(1024 * 1024);

    let e10_100 = match run_e10_scaling(100) {
        Ok(r) => r,
        Err(e) => {
            emit_err("experiments", json_mode, vec![], e);
            return 2;
        }
    };
    let e10_1000 = match run_e10_scaling(1000) {
        Ok(r) => r,
        Err(e) => {
            emit_err("experiments", json_mode, vec![], e);
            return 2;
        }
    };

    // E11: Cranelift direct native machine code vs MIR reference evaluator
    let e11_src = r#"
fn sum_squares(n: i64) -> i64 {
    let mut acc = 0;
    let mut i = 1;
    while i <= n {
        acc = acc + i * i;
        i = i + 1;
    }
    return acc;
}
print(sum_squares(1000));
"#;
    let ast = match parse(e11_src) {
        Ok(a) => a,
        Err(d) => {
            emit_err("experiments", json_mode, vec![d.clone()], d.to_string());
            return 2;
        }
    };
    let hir = match analyze(&ast) {
        Ok(h) => h,
        Err(d) => {
            emit_err("experiments", json_mode, vec![d.clone()], d.to_string());
            return 2;
        }
    };
    let mir = match lower_and_check(&hir) {
        Ok(m) => m,
        Err(d) => {
            emit_err("experiments", json_mode, vec![d.clone()], d.to_string());
            return 2;
        }
    };

    let t_mir = Instant::now();
    let mir_val: i64 = match evaluate(&mir) {
        Ok(lines) => lines.first().and_then(|s| s.parse().ok()).unwrap_or(0),
        Err(d) => {
            emit_err("experiments", json_mode, vec![d.clone()], d.to_string());
            return 2;
        }
    };
    let mir_eval_us = t_mir.elapsed().as_secs_f64() * 1_000_000.0;

    let compiled = match compile_unary_i64_fn(&mir, "sum_squares") {
        Ok(c) => c,
        Err(e) => {
            emit_err("experiments", json_mode, vec![], e.to_string());
            return 2;
        }
    };
    let t_clif = Instant::now();
    let clif_val = match compiled.call(1000) {
        Ok(v) => v,
        Err(e) => {
            emit_err("experiments", json_mode, vec![], e.to_string());
            return 2;
        }
    };
    let cranelift_exec_us = t_clif.elapsed().as_secs_f64() * 1_000_000.0;

    let e11 = E11BackendReport {
        cranelift_compile_us: compiled.compile_us,
        cranelift_exec_us,
        mir_eval_us,
        result_value: clif_val,
        differential_match: clif_val == mir_val,
    };

    // E13: Proof-driven check elision (Cranelift native latency + Wasm size + Rust --proven-fast)
    let e13_src = r#"
fn proven_sum_sq(n: i64) -> i64
    requires(n >= 0 && n <= 1000)
    ensures(result >= 0)
{
    let mut acc: i64 = 0;
    for i in 1..=n {
        acc = acc + i * i;
    }
    return acc;
}
"#;
    #[derive(Serialize)]
    struct ProofElisionBenchReport {
        cranelift_checked_us: f64,
        cranelift_elided_us: f64,
        cranelift_speedup: f64,
        cranelift_elided_checks: usize,
        wasm_checked_bytes: usize,
        wasm_elided_bytes: usize,
        wasm_bytes_saved: usize,
        wasm_elided_checks: usize,
        rust_proven_fast_elided_checks: usize,
        results_match: bool,
    }
    let e13_proof_elision = {
        let ast13 = parse(e13_src).ok();
        let mir_chk = ast13
            .as_ref()
            .and_then(|a| analyze(a).ok())
            .and_then(|h| lower_and_check(&h).ok());
        if let Some(mir_chk) = mir_chk {
            let mut mir_fast = mir_chk.clone();
            let _ = certify_mir_proofs(&mut mir_fast);
            let c_chk = compile_unary_i64_fn(&mir_chk, "proven_sum_sq").ok();
            let c_fast = compile_unary_i64_fn(&mir_fast, "proven_sum_sq").ok();
            let w_chk = emit_wasm_bytes_for_fn(&mir_chk, "proven_sum_sq").ok();
            let w_fast = emit_wasm_bytes_for_fn(&mir_fast, "proven_sum_sq").ok();
            let (_rs_fast, rs_elided) = emit_rust_proven_fast(&mir_fast);
            if let (Some(c_chk), Some(c_fast), Some(w_chk), Some(w_fast)) =
                (c_chk, c_fast, w_chk, w_fast)
            {
                let iters = 1_000usize;
                let mut v_chk = 0i64;
                let t0 = Instant::now();
                for _ in 0..iters {
                    v_chk = c_chk.call(1000).unwrap_or(-1);
                }
                let chk_us = t0.elapsed().as_secs_f64() * 1_000_000.0;

                let mut v_fast = 0i64;
                let t1 = Instant::now();
                for _ in 0..iters {
                    v_fast = c_fast.call(1000).unwrap_or(-2);
                }
                let fast_us = t1.elapsed().as_secs_f64() * 1_000_000.0;
                ProofElisionBenchReport {
                    cranelift_checked_us: chk_us,
                    cranelift_elided_us: fast_us,
                    cranelift_speedup: if fast_us > 0.0 { chk_us / fast_us } else { 1.0 },
                    cranelift_elided_checks: c_fast.elided_checks,
                    wasm_checked_bytes: w_chk.bytes.len(),
                    wasm_elided_bytes: w_fast.bytes.len(),
                    wasm_bytes_saved: w_chk.bytes.len().saturating_sub(w_fast.bytes.len()),
                    wasm_elided_checks: w_fast.elided_checks,
                    rust_proven_fast_elided_checks: rs_elided,
                    results_match: v_chk == v_fast && v_chk == 333_833_500,
                }
            } else {
                ProofElisionBenchReport {
                    cranelift_checked_us: 0.0,
                    cranelift_elided_us: 0.0,
                    cranelift_speedup: 0.0,
                    cranelift_elided_checks: 0,
                    wasm_checked_bytes: 0,
                    wasm_elided_bytes: 0,
                    wasm_bytes_saved: 0,
                    wasm_elided_checks: 0,
                    rust_proven_fast_elided_checks: 0,
                    results_match: false,
                }
            }
        } else {
            ProofElisionBenchReport {
                cranelift_checked_us: 0.0,
                cranelift_elided_us: 0.0,
                cranelift_speedup: 0.0,
                cranelift_elided_checks: 0,
                wasm_checked_bytes: 0,
                wasm_elided_bytes: 0,
                wasm_bytes_saved: 0,
                wasm_elided_checks: 0,
                rust_proven_fast_elided_checks: 0,
                results_match: false,
            }
        }
    };

    #[derive(Serialize)]
    struct SimdAndReactorBenchReport {
        simd_us: f64,
        scalar_us: f64,
        simd_speedup_vs_scalar: f64,
        simd_results_match: bool,
        reactor_10k_tasks: usize,
        reactor_10k_ms: f64,
        reactor_worker_threads: usize,
        reactor_work_steals: usize,
    }
    let e14_simd_and_reactor = {
        let e14_src = r#"
fn simd_bench(iters: i64) -> i64 {
    let mut v0 = vec4f32_new(to_f32(1), to_f32(2), to_f32(3), to_f32(4));
    let mut v1 = vec4f32_new(to_f32(5), to_f32(6), to_f32(7), to_f32(8));
    let mut v2 = vec4f32_new(to_f32(9), to_f32(10), to_f32(11), to_f32(12));
    let mut v3 = vec4f32_new(to_f32(13), to_f32(14), to_f32(15), to_f32(16));
    let one = vec4f32_splat(to_f32(1));
    let k = vec4f32_splat(to_f32(1));
    let mut i = 0;
    while i < iters {
        v0 = vec4f32_add(vec4f32_mul(v0, one), k);
        v1 = vec4f32_add(vec4f32_mul(v1, one), k);
        v2 = vec4f32_add(vec4f32_mul(v2, one), k);
        v3 = vec4f32_add(vec4f32_mul(v3, one), k);
        i = i + 1;
    }
    let sum01 = vec4f32_add(v0, v1);
    let sum23 = vec4f32_add(v2, v3);
    return f64_to_i64(to_f64(vec4f32_sum(vec4f32_add(sum01, sum23))));
}

fn scalar_bench(iters: i64) -> i64 {
    let mut s0: f32 = to_f32(1);
    let mut s1: f32 = to_f32(2);
    let mut s2: f32 = to_f32(3);
    let mut s3: f32 = to_f32(4);
    let mut s4: f32 = to_f32(5);
    let mut s5: f32 = to_f32(6);
    let mut s6: f32 = to_f32(7);
    let mut s7: f32 = to_f32(8);
    let mut s8: f32 = to_f32(9);
    let mut s9: f32 = to_f32(10);
    let mut s10: f32 = to_f32(11);
    let mut s11: f32 = to_f32(12);
    let mut s12: f32 = to_f32(13);
    let mut s13: f32 = to_f32(14);
    let mut s14: f32 = to_f32(15);
    let mut s15: f32 = to_f32(16);
    let one: f32 = to_f32(1);
    let k: f32 = to_f32(1);
    let mut i = 0;
    while i < iters {
        s0 = s0 * one + k;
        s1 = s1 * one + k;
        s2 = s2 * one + k;
        s3 = s3 * one + k;
        s4 = s4 * one + k;
        s5 = s5 * one + k;
        s6 = s6 * one + k;
        s7 = s7 * one + k;
        s8 = s8 * one + k;
        s9 = s9 * one + k;
        s10 = s10 * one + k;
        s11 = s11 * one + k;
        s12 = s12 * one + k;
        s13 = s13 * one + k;
        s14 = s14 * one + k;
        s15 = s15 * one + k;
        i = i + 1;
    }
    let a = ((s0 + s1) + (s2 + s3)) + ((s4 + s5) + (s6 + s7));
    let b = ((s8 + s9) + (s10 + s11)) + ((s12 + s13) + (s14 + s15));
    return f64_to_i64(to_f64(a + b));
}
"#;
        let (simd_us, scalar_us, simd_ok) = parse(e14_src)
            .ok()
            .and_then(|a| analyze(&a).ok())
            .and_then(|h| lower_and_check(&h).ok())
            .and_then(|mir14| {
                let f_simd = compile_unary_i64_fn(&mir14, "simd_bench").ok()?;
                let f_scal = compile_unary_i64_fn(&mir14, "scalar_bench").ok()?;
                let n = 100_000i64;
                let _ = f_simd.call(1_000);
                let _ = f_scal.call(1_000);
                let t0 = Instant::now();
                let mut v_simd = 0i64;
                for _ in 0..5 {
                    v_simd = f_simd.call(n).unwrap_or(-1);
                }
                let s_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
                let t1 = Instant::now();
                let mut v_scal = 0i64;
                for _ in 0..5 {
                    v_scal = f_scal.call(n).unwrap_or(-2);
                }
                let sc_us = t1.elapsed().as_secs_f64() * 1_000_000.0;
                Some((s_us, sc_us, v_simd == v_scal && v_simd == 1_600_136))
            })
            .unwrap_or((0.0, 0.0, false));

        let rt = nex_core::reactor::WorkStealingRuntime::with_workers(4);
        let chan = nex_core::reactor::AsyncChannel::<usize>::bounded(256);
        let rt_t0 = Instant::now();
        let mut handles = Vec::with_capacity(10_000);
        for i in 0..5_000usize {
            let tx = std::sync::Arc::clone(&chan);
            handles.push(rt.spawn(async move {
                let _ = tx.send(i).await;
                1usize
            }));
        }
        for _ in 0..5_000usize {
            let rx = std::sync::Arc::clone(&chan);
            handles.push(rt.spawn(async move {
                let _ = rx.recv().await;
                1usize
            }));
        }
        let mut done = 0usize;
        for h in handles {
            done += h.join_blocking();
        }
        let rt_ms = rt_t0.elapsed().as_secs_f64() * 1000.0;
        let m = rt.metrics();
        SimdAndReactorBenchReport {
            simd_us,
            scalar_us,
            simd_speedup_vs_scalar: if simd_us > 0.0 {
                scalar_us / simd_us
            } else {
                1.0
            },
            simd_results_match: simd_ok,
            reactor_10k_tasks: done,
            reactor_10k_ms: rt_ms,
            reactor_worker_threads: m.worker_threads,
            reactor_work_steals: m.work_steals,
        }
    };

    #[derive(Serialize)]
    struct NativeFastBenchReport {
        cranelift_ms: f64,
        link_ms: f64,
        total_ms: f64,
        binary_bytes: usize,
        invoked_rustc: bool,
        executed_stdout_matches_mir: bool,
    }
    let e15_native_fast_build = {
        let e15_src = r#"
trait Scorable { fn score(self) -> i64; }
struct Boxed<T> { val: T }
struct Item { w: i64, tag: String }
impl Scorable for Item { fn score(self) -> i64 { return self.w * 10 + len(self.tag); } }
fn measure<T: Scorable>(x: T) -> i64 { return x.score(); }
fn safe_div(a: i64, b: i64) -> Result<i64, String> {
    if b == 0 { return Err("div0"); }
    return Ok(a / b);
}
async fn calc(x: i64) -> i64 {
    await async_yield();
    return x * 2 + 1;
}
let b: Boxed<i64> = Boxed { val: 4 };
let sc = measure(Item { w: b.val, tag: "nx" });
let q = unwrap_or(safe_div(40, 4), 0);
let (a, c) = await async_join2(calc(3), calc(5));
print(sc + q + a + c);
"#;
        let mir15 = parse(e15_src)
            .ok()
            .and_then(|a| analyze(&a).ok())
            .and_then(|h| lower_and_check(&h).ok());
        let expected_out = mir15
            .as_ref()
            .and_then(|m| evaluate(m).ok())
            .map(|v| v.join("\n"))
            .unwrap_or_default();
        let tmp_dir = std::env::temp_dir().join("nexary_e15_native_fast");
        let _ = fs::create_dir_all(&tmp_dir);
        let exe_path = tmp_dir.join(if cfg!(windows) {
            "e15_demo.exe"
        } else {
            "e15_demo"
        });
        // Warmup once so OS DLL copy & linker binary page cache are primed.
        if let Some(m) = mir15.as_ref() {
            let _ = native_fast::build_native_fast(m, "e15_warm", &exe_path);
        }
        let report = mir15
            .as_ref()
            .and_then(|m| native_fast::build_native_fast(m, "e15_demo", &exe_path).ok());
        if let Some(rep) = report {
            let exec_ok = std::process::Command::new(&exe_path)
                .output()
                .ok()
                .is_some_and(|o| {
                    o.status.success()
                        && String::from_utf8_lossy(&o.stdout).trim() == expected_out.trim()
                });
            let _ = fs::remove_file(&exe_path);
            NativeFastBenchReport {
                cranelift_ms: rep.cranelift_ms,
                link_ms: rep.link_ms,
                total_ms: rep.total_ms,
                binary_bytes: rep.binary_bytes,
                invoked_rustc: rep.invoked_rustc,
                executed_stdout_matches_mir: exec_ok,
            }
        } else {
            NativeFastBenchReport {
                cranelift_ms: 0.0,
                link_ms: 0.0,
                total_ms: 0.0,
                binary_bytes: 0,
                invoked_rustc: false,
                executed_stdout_matches_mir: false,
            }
        }
    };

    #[derive(Serialize)]
    struct ExperimentsBundle {
        e04_perceus_arenas: E04Report,
        e04_perceus_collections: PerceusCollectionBenchReport,
        e07_gpu_parity: Vec<E07ParityResult>,
        e10_incremental_cache: Vec<E10ScalingReport>,
        e11_cranelift_native: E11BackendReport,
        e13_proof_elision: ProofElisionBenchReport,
        e14_simd_and_reactor: SimdAndReactorBenchReport,
        e15_native_fast_build: NativeFastBenchReport,
    }

    let bundle = ExperimentsBundle {
        e04_perceus_arenas: e04,
        e04_perceus_collections,
        e07_gpu_parity: vec![e07_64, e07_512, e07_1024],
        e10_incremental_cache: vec![e10_100, e10_1000],
        e11_cranelift_native: e11,
        e13_proof_elision,
        e14_simd_and_reactor,
        e15_native_fast_build,
    };
    let summary = format!(
        "Experimentos E04/E07/E10/E11 completados — E04 colecciones FBIP (reuses={}, cow={}, list={:.2}x, bytes={:.2}x, str={:.2}x, ok={}, cow_ok={}; usa --json para métricas crudas)",
        bundle.e04_perceus_collections.total_in_place_reuses,
        bundle.e04_perceus_collections.total_cow_clones,
        bundle.e04_perceus_collections.list_speedup_vs_copy,
        bundle.e04_perceus_collections.bytes_speedup_vs_copy,
        bundle.e04_perceus_collections.string_speedup_vs_copy,
        bundle.e04_perceus_collections.results_match,
        bundle.e04_perceus_collections.snapshot_cow_verified,
    );
    emit_ok("experiments", json_mode, bundle, &summary);
    0
}

struct WatchState {
    path: PathBuf,
    policy: CompilePolicy,
    last_modified: Option<std::time::SystemTime>,
    reload_count: usize,
    last_preserved: usize,
    last_error: Option<String>,
}

struct NexPreviewApp {
    title: String,
    runtime: Option<AppRuntime>,
    base_children: Vec<UiNode>,
    inputs: HashMap<String, String>,
    action_log: Vec<String>,
    scroll_offset: f32,
    watch: Option<WatchState>,
}

impl CanvasApp for NexPreviewApp {
    fn title(&self) -> &str {
        &self.title
    }

    fn theme(&self) -> Theme {
        if let Some(rt) = &self.runtime {
            let (hc, rtl) = rt.eval_theme();
            let mut t = if hc {
                Theme::high_contrast()
            } else {
                Theme::default()
            };
            if rtl {
                t.direction = nex_ui_ir::TextDirection::Rtl;
            }
            t
        } else {
            Theme::default()
        }
    }

    fn wants_watch_poll(&self) -> bool {
        self.watch.is_some()
    }

    fn poll_reload(&mut self) -> bool {
        let Some(w) = &mut self.watch else {
            return false;
        };
        let Ok(meta) = fs::metadata(&w.path) else {
            return false;
        };
        let Ok(mtime) = meta.modified() else {
            return false;
        };
        if w.last_modified == Some(mtime) {
            return false;
        }
        w.last_modified = Some(mtime);
        match compile_file(&w.path, &w.policy) {
            Ok(mir) => {
                if let Some(rt) = &mut self.runtime {
                    if !mir.hir.apps.is_empty() {
                        match rt.reload_preserving_state(mir) {
                            Ok(preserved) => {
                                w.reload_count += 1;
                                w.last_preserved = preserved;
                                w.last_error = None;
                                return true;
                            }
                            Err(d) => {
                                w.last_error = Some(d.to_string());
                                return true;
                            }
                        }
                    }
                } else if let Some(first_view) = mir.hir.views.first() {
                    match eval_pure_view(&mir, &first_view.items) {
                        Ok(rendered) => {
                            let empty_inputs = HashMap::new();
                            self.base_children = rendered
                                .into_iter()
                                .enumerate()
                                .map(|(idx, item)| {
                                    rendered_to_ui_node(
                                        &first_view.name,
                                        idx,
                                        item,
                                        &empty_inputs,
                                        self.scroll_offset,
                                    )
                                })
                                .collect();
                            w.reload_count += 1;
                            w.last_error = None;
                            return true;
                        }
                        Err(d) => {
                            w.last_error = Some(d.to_string());
                            return true;
                        }
                    }
                }
                false
            }
            Err((_, msg)) => {
                w.last_error = Some(msg);
                true
            }
        }
    }

    fn view(&self) -> UiNode {
        let mut children = Vec::new();
        if let Some(rt) = &self.runtime {
            if let Ok(items) = rt.render_view() {
                let app_name = rt.app_name();
                for (idx, item) in items.into_iter().enumerate() {
                    children.push(rendered_to_ui_node(
                        app_name,
                        idx,
                        item,
                        &self.inputs,
                        self.scroll_offset,
                    ));
                }
            }
        } else {
            for node in &self.base_children {
                let updated = match &node.kind {
                    UiNodeKind::TextInput {
                        label,
                        placeholder,
                        input_id,
                        ..
                    } => UiNode {
                        key: node.key.clone(),
                        kind: UiNodeKind::TextInput {
                            label: label.clone(),
                            value: self.inputs.get(input_id).cloned().unwrap_or_default(),
                            placeholder: placeholder.clone(),
                            input_id: input_id.clone(),
                        },
                    },
                    _ => node.clone(),
                };
                children.push(updated);
            }
        }
        let status_text = if let Some(w) = &self.watch {
            if let Some(err) = &w.last_error {
                format!("HOT RELOAD ERROR (estado preservado): {err}")
            } else if w.reload_count > 0 {
                format!(
                    "HOT RELOAD #{} OK ({} estado(s) preservados) | ACCIONES: {}",
                    w.reload_count,
                    w.last_preserved,
                    self.action_log.len()
                )
            } else if self.action_log.is_empty() {
                "NEXARY PREVIEW --watch | TAB=FOCO | ENTER=ACCION".to_string()
            } else {
                format!(
                    "WATCH | ACCIONES ({}): {}",
                    self.action_log.len(),
                    self.action_log.last().map(String::as_str).unwrap_or("")
                )
            }
        } else if self.action_log.is_empty() {
            "NEXARY PREVIEW | TAB=FOCO | ENTER=ACCION".to_string()
        } else {
            format!(
                "ACCIONES ({}): {}",
                self.action_log.len(),
                self.action_log.last().map(String::as_str).unwrap_or("")
            )
        };
        children.push(UiNode {
            key: "_preview_status".to_string(),
            kind: UiNodeKind::Text {
                text: status_text,
                muted: true,
            },
        });
        UiNode {
            key: self.title.clone(),
            kind: UiNodeKind::Column {
                gap: 10.0,
                padding: 16.0,
                children,
            },
        }
    }

    fn on_action(&mut self, action_id: &str) {
        if let Some(rt) = &mut self.runtime {
            let _ = rt.dispatch(action_id);
            self.inputs = rt.inputs().clone();
        }
        self.action_log.push(action_id.to_string());
    }

    fn on_text_input(&mut self, input_id: &str, text: &str) {
        let entry = self.inputs.entry(input_id.to_string()).or_default();
        if text == "\x08" {
            let _ = nex_ui_ir::text::pop_last_grapheme(entry);
        } else {
            entry.push_str(text);
        }
        if let Some(rt) = &mut self.runtime {
            rt.set_input(input_id, entry.clone());
        }
    }

    fn on_scroll(&mut self, delta_y: f32) {
        self.scroll_offset = (self.scroll_offset + delta_y).max(0.0);
    }
}

fn cmd_preview(args: &[String], json_mode: bool) -> u8 {
    let Some(file) = first_positional(args) else {
        emit_err(
            "preview",
            json_mode,
            vec![],
            "especifica archivo .nex".to_string(),
        );
        return 1;
    };
    let headless = args.iter().any(|a| a == "--headless");
    let use_gpu = args.iter().any(|a| a == "--gpu");
    let watch_mode = args.iter().any(|a| a == "--watch");
    let policy = match load_policy(args) {
        Ok(p) => p,
        Err(e) => {
            emit_err("preview", json_mode, vec![], e);
            return 1;
        }
    };
    let watch_state = if watch_mode {
        Some(WatchState {
            path: PathBuf::from(file),
            policy: policy.clone(),
            last_modified: fs::metadata(file).and_then(|m| m.modified()).ok(),
            reload_count: 0,
            last_preserved: 0,
            last_error: None,
        })
    } else {
        None
    };
    let mir = match compile_file(Path::new(file), &policy) {
        Ok(m) => m,
        Err((diags, msg)) => {
            emit_err("preview", json_mode, diags, msg);
            return 1;
        }
    };
    let (view_name, app) = if !mir.hir.apps.is_empty() {
        let store: Box<dyn KvStore> = match open_cli_sqlite_kv(args) {
            Ok(Some(kv)) => Box::new(kv),
            Ok(None) => Box::new(MemoryKvStore::default()),
            Err(e) => {
                emit_err("preview", json_mode, vec![], e);
                return 1;
            }
        };
        let net = match open_cli_net_client(args) {
            Ok(n) => n,
            Err(e) => {
                emit_err("preview", json_mode, vec![], e);
                return 1;
            }
        };
        let rt = match AppRuntime::with_host(mir, 0, store, net) {
            Ok(r) => r,
            Err(d) => {
                emit_err("preview", json_mode, vec![d.clone()], d.to_string());
                return 1;
            }
        };
        let name = rt.app_name().to_string();
        (
            name.clone(),
            NexPreviewApp {
                title: format!("NEXARY App — {name}"),
                runtime: Some(rt),
                base_children: Vec::new(),
                inputs: HashMap::new(),
                action_log: Vec::new(),
                scroll_offset: 0.0,
                watch: watch_state,
            },
        )
    } else if let Some(first_view) = mir.hir.views.first() {
        let rendered = match eval_pure_view(&mir, &first_view.items) {
            Ok(items) => items,
            Err(d) => {
                emit_err("preview", json_mode, vec![d.clone()], d.to_string());
                return 1;
            }
        };
        let empty_inputs = HashMap::new();
        let base_children: Vec<UiNode> = rendered
            .into_iter()
            .enumerate()
            .map(|(idx, item)| rendered_to_ui_node(&first_view.name, idx, item, &empty_inputs, 0.0))
            .collect();
        (
            first_view.name.clone(),
            NexPreviewApp {
                title: format!("NEXARY Preview — {}", first_view.name),
                runtime: None,
                base_children,
                inputs: HashMap::new(),
                action_log: Vec::new(),
                scroll_offset: 0.0,
                watch: watch_state,
            },
        )
    } else {
        emit_err(
            "preview",
            json_mode,
            vec![],
            "el archivo no declara ningún bloque 'app' ni 'view'".to_string(),
        );
        return 1;
    };

    if headless {
        let mut session = HeadlessSession::new(app, 640, 420);
        session.focus_next();
        session.activate_focused();
        session.focus_next();
        session.activate_focused();
        session.type_text("nexary");

        let gpu_draw_calls = if use_gpu {
            render_display_list_offscreen(&session.last_scene, 640, 420)
                .ok()
                .map(|(_, st)| st.draw_calls)
        } else {
            None
        };

        let rendered_texts: Vec<String> = session
            .semantics()
            .nodes
            .iter()
            .filter(|n| {
                matches!(
                    n.role,
                    nex_ui_ir::SemanticRole::Heading | nex_ui_ir::SemanticRole::Text
                )
            })
            .map(|n| n.name.clone())
            .collect();

        #[derive(Serialize)]
        struct PreviewReport {
            view_name: String,
            actions_triggered: Vec<String>,
            rendered_texts: Vec<String>,
            inputs_captured: HashMap<String, String>,
            semantic_nodes: usize,
            gpu_draw_calls: Option<usize>,
        }
        let report = PreviewReport {
            view_name: view_name.clone(),
            actions_triggered: session.app.action_log.clone(),
            rendered_texts,
            inputs_captured: session.app.inputs.clone(),
            semantic_nodes: session.semantics().nodes.len(),
            gpu_draw_calls,
        };
        emit_ok(
            "preview",
            json_mode,
            report,
            &format!("Preview headless OK para '{view_name}'"),
        );
        0
    } else if use_gpu {
        match nex_gpu::surface::run_gpu_window(app, 760, 520) {
            Ok(()) => 0,
            Err(e) => {
                emit_err("preview", json_mode, vec![], e);
                2
            }
        }
    } else {
        match run_desktop_window(app, 760, 520) {
            Ok(()) => 0,
            Err(e) => {
                emit_err("preview", json_mode, vec![], e);
                2
            }
        }
    }
}

fn cmd_plugin(args: &[String], json_mode: bool) -> u8 {
    let Some(plugin_path) = first_positional(args) else {
        emit_err(
            "plugin",
            json_mode,
            vec![],
            "especifica archivo .wasm o .wat del plugin".to_string(),
        );
        return 1;
    };
    let Some(mpath) = flag_value(args, "--manifest") else {
        emit_err(
            "plugin",
            json_mode,
            vec![],
            "nexary plugin requiere --manifest <manifest.json> con digest SHA-256 autorizado"
                .to_string(),
        );
        return 1;
    };
    let Some(plugin_id) = flag_value(args, "--id") else {
        emit_err(
            "plugin",
            json_mode,
            vec![],
            "especifica --id <plugin_id> declarado en plugins.allow".to_string(),
        );
        return 1;
    };
    let export_fn = flag_value(args, "--fn").unwrap_or("run");
    let arg_val: i64 = match flag_value(args, "--arg") {
        Some(raw) => match raw.parse() {
            Ok(v) => v,
            Err(_) => {
                emit_err(
                    "plugin",
                    json_mode,
                    vec![],
                    format!("--arg inválido (se esperaba i64): '{raw}'"),
                );
                return 1;
            }
        },
        None => 0,
    };

    let raw_manifest = match fs::read_to_string(mpath) {
        Ok(s) => s,
        Err(e) => {
            emit_err("plugin", json_mode, vec![], e.to_string());
            return 1;
        }
    };
    let manifest = match AppManifest::parse_json(&raw_manifest) {
        Ok(m) => m,
        Err(e) => {
            emit_err("plugin", json_mode, vec![], e.to_string());
            return 1;
        }
    };
    let wasm_bytes = match fs::read(plugin_path) {
        Ok(b) => b,
        Err(e) => {
            emit_err("plugin", json_mode, vec![], e.to_string());
            return 1;
        }
    };

    if let Some(write_sig_path) = flag_value(args, "--write-sig") {
        let Some(key) = flag_value(args, "--sign-key") else {
            emit_err(
                "plugin",
                json_mode,
                vec![],
                "--write-sig requiere --sign-key <clave>".to_string(),
            );
            return 1;
        };
        let sig = sign_plugin(key.as_bytes(), plugin_id, &wasm_bytes);
        let sig_json = match serde_json::to_string_pretty(&sig) {
            Ok(s) => s,
            Err(e) => {
                emit_err("plugin", json_mode, vec![], e.to_string());
                return 2;
            }
        };
        if let Err(e) = fs::write(write_sig_path, sig_json) {
            emit_err("plugin", json_mode, vec![], e.to_string());
            return 2;
        }
        emit_ok(
            "plugin",
            json_mode,
            sig,
            &format!("Firma HMAC-SHA256 escrita para plugin '{plugin_id}' -> {write_sig_path}"),
        );
        return 0;
    }

    let (run_res, signature_verified) = if let Some(sig_path) = flag_value(args, "--sig") {
        let Some(key) = flag_value(args, "--sign-key") else {
            emit_err(
                "plugin",
                json_mode,
                vec![],
                "--sig requiere --sign-key <clave>".to_string(),
            );
            return 1;
        };
        let raw_sig = match fs::read_to_string(sig_path) {
            Ok(s) => s,
            Err(e) => {
                emit_err("plugin", json_mode, vec![], e.to_string());
                return 1;
            }
        };
        let sig: PluginSignature = match serde_json::from_str(&raw_sig) {
            Ok(s) => s,
            Err(e) => {
                emit_err(
                    "plugin",
                    json_mode,
                    vec![],
                    format!("firma de plugin JSON inválida: {e}"),
                );
                return 1;
            }
        };
        (
            run_signed_sandboxed_i64(
                &manifest,
                plugin_id,
                &wasm_bytes,
                export_fn,
                arg_val,
                &sig,
                key.as_bytes(),
            ),
            true,
        )
    } else {
        (
            run_sandboxed_i64(&manifest, plugin_id, &wasm_bytes, export_fn, arg_val),
            false,
        )
    };

    match run_res {
        Ok(out) => {
            #[derive(Serialize)]
            struct PluginRunOut {
                plugin_id: String,
                export_fn: String,
                arg: i64,
                return_value: i64,
                fuel_consumed: u64,
                host_logs: Vec<i64>,
                sha256: String,
                signature_verified: bool,
            }
            let sha = sha256_hex(&wasm_bytes);
            let human = format!(
                "Plugin '{plugin_id}'::{export_fn}({arg_val}) = {} (fuel={}, sig_verified={signature_verified}, logs={:?})",
                out.return_value, out.fuel_consumed, out.host_logs
            );
            emit_ok(
                "plugin",
                json_mode,
                PluginRunOut {
                    plugin_id: plugin_id.to_string(),
                    export_fn: export_fn.to_string(),
                    arg: arg_val,
                    return_value: out.return_value,
                    fuel_consumed: out.fuel_consumed,
                    host_logs: out.host_logs,
                    sha256: sha,
                    signature_verified,
                },
                &human,
            );
            0
        }
        Err(e) => {
            emit_err("plugin", json_mode, vec![], e.to_string());
            1
        }
    }
}

fn cmd_repl(args: &[String], json_mode: bool) -> u8 {
    if let Some(expr) = flag_value(args, "-e") {
        let mut reader = std::io::Cursor::new(format!("{expr}\n"));
        let mut sink = Vec::new();
        match repl::run_repl_io(&mut reader, &mut sink, !json_mode) {
            Ok(summary) => {
                if json_mode {
                    let ok = summary.errors == 0;
                    if ok {
                        emit_ok("repl", true, summary, "");
                        return 0;
                    }
                    let detail = if summary.error_messages.is_empty() {
                        format!("REPL reporto {} errores", summary.errors)
                    } else {
                        summary.error_messages.join("; ")
                    };
                    emit_err("repl", true, vec![], detail);
                    return 1;
                }
                let text = String::from_utf8_lossy(&sink);
                for line in text.lines() {
                    if !line.starts_with("NEXARY 0.1.0 REPL") && !line.starts_with("nex> ") {
                        println!("{line}");
                    } else if let Some(rest) = line.strip_prefix("nex> ") {
                        if !rest.is_empty() {
                            println!("{rest}");
                        }
                    }
                }
                if summary.errors == 0 {
                    0
                } else {
                    1
                }
            }
            Err(e) => {
                emit_err("repl", json_mode, vec![], e.to_string());
                2
            }
        }
    } else {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut reader = stdin.lock();
        let mut writer = stdout.lock();
        match repl::run_repl_io(&mut reader, &mut writer, !json_mode) {
            Ok(summary) => {
                if json_mode {
                    drop(writer);
                    emit_ok("repl", true, summary, "");
                }
                0
            }
            Err(e) => {
                drop(writer);
                emit_err("repl", json_mode, vec![], e.to_string());
                2
            }
        }
    }
}

fn cmd_compliance(args: &[String], json_mode: bool) -> u8 {
    let ws = flag_value(args, "--workspace")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let manifest = flag_value(args, "--manifest").map(PathBuf::from);
    let report = compliance::evaluate_workspace_compliance(&ws, manifest.as_deref());

    if let Some(out_path) = flag_value(args, "--out").or_else(|| flag_value(args, "-o")) {
        if let Some(parent) = Path::new(out_path)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
        {
            let _ = fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&report) {
            Ok(serialized) => {
                if let Err(e) = fs::write(out_path, serialized) {
                    emit_err("compliance", json_mode, vec![], e.to_string());
                    return 2;
                }
            }
            Err(e) => {
                emit_err("compliance", json_mode, vec![], e.to_string());
                return 2;
            }
        }
    }

    let human = format!(
        "NEXARY Compliance Report: {} verified, {} partial (external/hardware/HSM), {} failed | Safe crates: {}/{} (TCB={:?})",
        report.summary_verified,
        report.summary_partial,
        report.summary_failed,
        report.memory_safety.safe_forbid_unsafe_crates,
        report.memory_safety.total_crates,
        report.memory_safety.audited_tcb_crates
    );

    if report.summary_failed == 0 {
        emit_ok("compliance", json_mode, report, &human);
        0
    } else {
        emit_err("compliance", json_mode, vec![], human);
        1
    }
}

fn parse_dep_semver(req: &str) -> Result<SemVer, String> {
    let bare = req.strip_prefix('^').unwrap_or(req);
    SemVer::parse(bare).map_err(|e| e.to_string())
}

fn hash_project_sources(proj: &nex_query::NexaryProject) -> Result<String, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    fn collect_nex(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path.is_dir() {
                collect_nex(&path, out)?;
            } else if path.extension().is_some_and(|e| e == "nex")
                || path.file_name().and_then(|n| n.to_str()) == Some("nexary.toml")
            {
                out.push(path);
            }
        }
        Ok(())
    }
    collect_nex(&proj.root, &mut files)?;
    files.sort();
    let mut payload = Vec::new();
    for f in files {
        let rel = f
            .strip_prefix(&proj.root)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        payload.extend_from_slice(rel.as_bytes());
        payload.push(0);
        let bytes = fs::read(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        payload.extend_from_slice(&bytes);
        payload.push(0);
    }
    Ok(sha256_hex(&payload))
}

fn cmd_pkg(args: &[String], json_mode: bool) -> u8 {
    let Some(sub) = args.first().map(String::as_str) else {
        emit_err(
            "pkg",
            json_mode,
            vec![],
            "especifica subcomando: publish | resolve | yank | list".to_string(),
        );
        return 1;
    };
    let rest = &args[1..];
    let reg_path = PathBuf::from(flag_value(rest, "--registry").unwrap_or("nexary_registry.json"));

    match sub {
        "list" => {
            let reg = match PackageRegistry::load_from_file(&reg_path) {
                Ok(r) => r,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            let releases: Vec<PackageRelease> = reg.list_releases().into_iter().cloned().collect();
            let human = format!(
                "Registry {} ({} releases)",
                reg_path.display(),
                releases.len()
            );
            emit_ok("pkg", json_mode, releases, &human);
            0
        }
        "publish" => {
            let target = PathBuf::from(first_positional(rest).unwrap_or("."));
            let proj = match resolve_project_or_file(&target) {
                Ok(ResolvedTarget::Project(p)) => p,
                Ok(_) => {
                    emit_err(
                        "pkg",
                        json_mode,
                        vec![],
                        "pkg publish requiere un directorio con [package] en nexary.toml"
                            .to_string(),
                    );
                    return 1;
                }
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e);
                    return 1;
                }
            };
            let (policy, _) = match project_compile_policy(&proj, None, None) {
                Ok(p) => p,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e);
                    return 1;
                }
            };
            // Refuse publishing if the package fails compilation/verification!
            if let Err((diags, msg)) = compile_file(&proj.entry, &policy) {
                emit_err("pkg", json_mode, diags, msg);
                return 1;
            }
            let version = match SemVer::parse(&proj.version) {
                Ok(v) => v,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            let mut deps = std::collections::BTreeMap::new();
            for (k, v) in &proj.dependencies {
                match parse_dep_semver(v) {
                    Ok(sv) => {
                        deps.insert(k.clone(), sv);
                    }
                    Err(e) => {
                        emit_err("pkg", json_mode, vec![], e);
                        return 1;
                    }
                }
            }
            let digest = match hash_project_sources(&proj) {
                Ok(d) => d,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e);
                    return 1;
                }
            };
            let publisher_id = flag_value(rest, "--publisher")
                .unwrap_or("local-dev")
                .to_string();
            let release = PackageRelease {
                name: proj.name.clone(),
                version,
                publisher_id,
                sha256: digest,
                yanked: false,
                deps,
            };
            let mut reg = match PackageRegistry::load_from_file(&reg_path) {
                Ok(r) => r,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            if let Err(e) = reg.publish(release.clone()) {
                emit_err("pkg", json_mode, vec![], e.to_string());
                return 1;
            }
            if let Err(e) = reg.save_to_file(&reg_path) {
                emit_err("pkg", json_mode, vec![], e.to_string());
                return 2;
            }
            let human = format!(
                "Published {}@{} (sha256={}) -> {}",
                release.name,
                release.version,
                &release.sha256[..16],
                reg_path.display()
            );
            emit_ok("pkg", json_mode, release, &human);
            0
        }
        "resolve" => {
            let target = PathBuf::from(first_positional(rest).unwrap_or("."));
            let proj = match resolve_project_or_file(&target) {
                Ok(ResolvedTarget::Project(p)) => p,
                Ok(_) => {
                    emit_err(
                        "pkg",
                        json_mode,
                        vec![],
                        "pkg resolve requiere un directorio con [package] en nexary.toml"
                            .to_string(),
                    );
                    return 1;
                }
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e);
                    return 1;
                }
            };
            let mut reqs = std::collections::BTreeMap::new();
            for (k, v) in &proj.dependencies {
                match parse_dep_semver(v) {
                    Ok(sv) => {
                        reqs.insert(k.clone(), sv);
                    }
                    Err(e) => {
                        emit_err("pkg", json_mode, vec![], e);
                        return 1;
                    }
                }
            }
            let reg = match PackageRegistry::load_from_file(&reg_path) {
                Ok(r) => r,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            let locked = match reg.resolve_lockfile(&reqs) {
                Ok(l) => l,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            #[derive(Serialize)]
            struct LockfileOut {
                package: String,
                registry: String,
                resolved_count: usize,
                locked: std::collections::BTreeMap<String, PackageRelease>,
            }
            let out = LockfileOut {
                package: proj.name.clone(),
                registry: reg_path.display().to_string(),
                resolved_count: locked.len(),
                locked,
            };
            if let Some(lock_path) = flag_value(rest, "--lockfile") {
                match serde_json::to_string_pretty(&out) {
                    Ok(s) => {
                        if let Err(e) = fs::write(lock_path, s) {
                            emit_err("pkg", json_mode, vec![], e.to_string());
                            return 2;
                        }
                    }
                    Err(e) => {
                        emit_err("pkg", json_mode, vec![], e.to_string());
                        return 2;
                    }
                }
            }
            let human = format!(
                "Resolved {} dependencies for '{}' against {}",
                out.resolved_count,
                proj.name,
                reg_path.display()
            );
            emit_ok("pkg", json_mode, out, &human);
            0
        }
        "yank" => {
            let Some(spec) = first_positional(rest) else {
                emit_err(
                    "pkg",
                    json_mode,
                    vec![],
                    "especifica paquete como <nombre>@<version>".to_string(),
                );
                return 1;
            };
            let Some((name, ver_str)) = spec.split_once('@') else {
                emit_err(
                    "pkg",
                    json_mode,
                    vec![],
                    format!("formato inválido '{spec}'; usa <nombre>@<version>"),
                );
                return 1;
            };
            let version = match SemVer::parse(ver_str) {
                Ok(v) => v,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            let mut reg = match PackageRegistry::load_from_file(&reg_path) {
                Ok(r) => r,
                Err(e) => {
                    emit_err("pkg", json_mode, vec![], e.to_string());
                    return 1;
                }
            };
            if let Err(e) = reg.yank(name, version) {
                emit_err("pkg", json_mode, vec![], e.to_string());
                return 1;
            }
            if let Err(e) = reg.save_to_file(&reg_path) {
                emit_err("pkg", json_mode, vec![], e.to_string());
                return 2;
            }
            #[derive(Serialize)]
            struct YankOut {
                name: String,
                version: String,
                yanked: bool,
                history_preserved: bool,
            }
            emit_ok(
                "pkg",
                json_mode,
                YankOut {
                    name: name.to_string(),
                    version: version.to_string(),
                    yanked: true,
                    history_preserved: true,
                },
                &format!("Yanked {name}@{version} (historial preservado)"),
            );
            0
        }
        other => {
            emit_err(
                "pkg",
                json_mode,
                vec![],
                format!("subcomando pkg desconocido: '{other}' (usa publish|resolve|yank|list)"),
            );
            1
        }
    }
}
