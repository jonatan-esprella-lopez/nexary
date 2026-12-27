#![forbid(unsafe_code)]

//! `nex-verify`: Suite de verificación diferencial 3-vías e invariantes formales (`E12`, `NX-008`, `plan/04_validacion.md`).
//! 1. Diferencial 3-vías (`MIR fuel=0` == `MIR fuel=256` == `Cranelift x86_64 nativo`) en 200 programas aleatorios.
//! 2. Invariante exhaustivo de capacidades (`2^5 x 5 = 160` combinaciones de manifiesto vs efecto).
//! 3. Invariante anti path-traversal sobre rutas hostiles.
//! 4. Fuzz determinista de 500 entradas adversarias sobre `nex-syntax` sin panics.

use nex_cranelift::{compile_unary_f64_fn, compile_unary_i64_fn, CraneliftError};
use nex_mir::{
    eval_fn_contract_case, evaluate, lower_and_check, lower_and_check_with_fuel,
    ContractEvalOutcome, MirProgram, Value,
};
use nex_sema::{analyze, analyze_with_policy, TypeId};
use nex_shield::{AppManifest, CapabilityBroker};
use nex_syntax::parse;
use nex_wasm::emit_wasm_bytes;
use serde::{Deserialize, Serialize};
use std::path::Path;
use wasmi::{Engine, Linker, Module, Store};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractFnSummary {
    pub name: String,
    pub grid_cases_tested: usize,
    pub admissible_cases_verified: usize,
    pub requires_count: usize,
    pub ensures_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractCheckReport {
    pub functions_checked: usize,
    pub total_grid_cases: usize,
    pub total_admissible_verified: usize,
    pub functions: Vec<ContractFnSummary>,
    pub all_contracts_hold: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub three_way_programs_checked: usize,
    pub three_way_f64_programs_checked: usize,
    pub wasm_programs_checked: usize,
    pub contracts_cases_verified: usize,
    pub capability_matrix_checked: usize,
    pub path_traversal_cases_blocked: usize,
    pub parser_fuzz_cases_survived: usize,
    pub all_invariants_hold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Ok(i64),
    Trap,
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 16
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        let idx = (self.next() as usize) % items.len();
        &items[idx]
    }
}

fn gen_expr(rng: &mut Lcg, depth: usize) -> String {
    if depth == 0 || rng.next().is_multiple_of(4) {
        let atoms = ["x", "0", "1", "2", "3", "7", "-3", "42", "1000"];
        return (*rng.choose(&atoms)).to_string();
    }
    match rng.next() % 6 {
        0 => format!("(-({}))", gen_expr(rng, depth - 1)),
        _ => {
            let ops = ["+", "-", "*", "/", "%"];
            let op = *rng.choose(&ops);
            format!(
                "({} {} {})",
                gen_expr(rng, depth - 1),
                op,
                gen_expr(rng, depth - 1)
            )
        }
    }
}

/// Runs 3-way differential testing across `count` deterministic random valid programs:
/// `MIR(fuel=0)` == `MIR(fuel=256)` == `Cranelift native x86_64`.
pub fn verify_three_way_differential(count: usize) -> Result<usize, String> {
    let mut rng = Lcg(0x5EED_CAFE_BABE_1234);
    let test_inputs = [-7i64, -1, 0, 1, 5, 42];

    for idx in 0..count {
        let expr = gen_expr(&mut rng, 3);
        let arg = *rng.choose(&test_inputs);
        let src = format!(
            "fn kernel(x: i64) -> i64 {{\n    let a = {expr};\n    let b = (a + 0) * 1;\n    return b;\n}}\nprint(kernel({arg}));\n"
        );

        let ast = parse(&src).map_err(|d| format!("case {idx} parse failed: {d}"))?;
        let hir = analyze(&ast).map_err(|d| format!("case {idx} sema failed: {d}"))?;

        let mir_unopt =
            lower_and_check_with_fuel(&hir, 0).map_err(|d| format!("case {idx} mir0: {d}"))?;
        let mir_opt =
            lower_and_check_with_fuel(&hir, 256).map_err(|d| format!("case {idx} mir256: {d}"))?;

        let out_unopt = match evaluate(&mir_unopt) {
            Ok(lines) => Outcome::Ok(
                lines
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("case {idx}: non-i64 output"))?,
            ),
            Err(_) => Outcome::Trap,
        };
        let out_opt = match evaluate(&mir_opt) {
            Ok(lines) => Outcome::Ok(
                lines
                    .first()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("case {idx}: non-i64 opt output"))?,
            ),
            Err(_) => Outcome::Trap,
        };

        let clif = compile_unary_i64_fn(&mir_opt, "kernel")
            .map_err(|e| format!("case {idx} cranelift compile failed: {e}"))?;
        let out_clif = match clif.call(arg) {
            Ok(v) => Outcome::Ok(v),
            Err(CraneliftError::RuntimeOverflow | CraneliftError::RuntimeDivByZero) => {
                Outcome::Trap
            }
            Err(other) => return Err(format!("case {idx} unexpected cranelift err: {other}")),
        };

        let wasm_emitted =
            emit_wasm_bytes(&mir_opt).map_err(|e| format!("case {idx} wasm emit failed: {e}"))?;
        let out_wasm = eval_wasm_unary_i64(&wasm_emitted.bytes, "kernel", arg)
            .map_err(|e| format!("case {idx} wasm setup failed: {e}"))?;

        if out_unopt != out_opt || out_opt != out_clif || out_opt != out_wasm {
            return Err(format!(
                "4-way mismatch on case {idx} (arg={arg}, expr={expr}): unopt={out_unopt:?}, opt={out_opt:?}, clif={out_clif:?}, wasm={out_wasm:?}"
            ));
        }
    }
    Ok(count)
}

fn eval_wasm_unary_i64(bytes: &[u8], fn_name: &str, arg: i64) -> Result<Outcome, String> {
    let engine = Engine::default();
    let module = Module::new(&engine, bytes).map_err(|e| e.to_string())?;
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| e.to_string())?;
    let func = instance
        .get_typed_func::<i64, i64>(&store, fn_name)
        .map_err(|e| e.to_string())?;
    match func.call(&mut store, arg) {
        Ok(v) => Ok(Outcome::Ok(v)),
        Err(_) => Ok(Outcome::Trap),
    }
}

fn eval_wasm_unary_f64(bytes: &[u8], fn_name: &str, arg: f64) -> Result<f64, String> {
    let engine = Engine::default();
    let module = Module::new(&engine, bytes).map_err(|e| e.to_string())?;
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| e.to_string())?;
    let func = instance
        .get_typed_func::<f64, f64>(&store, fn_name)
        .map_err(|e| e.to_string())?;
    func.call(&mut store, arg).map_err(|e| e.to_string())
}

fn gen_f64_expr(rng: &mut Lcg, depth: usize) -> String {
    if depth == 0 || rng.next().is_multiple_of(4) {
        let atoms = ["x", "0.5", "1.25", "2.0", "3.5", "4.0", "-1.5", "8.0"];
        return (*rng.choose(&atoms)).to_string();
    }
    match rng.next() % 5 {
        0 => format!("(-({}))", gen_f64_expr(rng, depth - 1)),
        _ => {
            let ops = ["+", "-", "*", "/"];
            let op = *rng.choose(&ops);
            format!(
                "({} {} {})",
                gen_f64_expr(rng, depth - 1),
                op,
                gen_f64_expr(rng, depth - 1)
            )
        }
    }
}

/// Runs 3-way IEEE-754 `f64` differential testing (`MIR fuel=0` == `MIR fuel=256` == `Cranelift native SSE2/AVX`).
pub fn verify_three_way_f64_differential(count: usize) -> Result<usize, String> {
    let mut rng = Lcg(0xF640_1EEE_7540_0001);
    let test_inputs = [-3.5_f64, -1.0, 0.25, 1.5, 4.25, 10.0];

    for idx in 0..count {
        let expr = gen_f64_expr(&mut rng, 3);
        let arg = *rng.choose(&test_inputs);
        let arg_lit = format!("{arg:.2}");
        let src = format!(
            "fn fkernel(x: f64) -> f64 {{\n    let y = {expr};\n    return y;\n}}\nprint(fkernel({arg_lit}));\n"
        );

        let ast = parse(&src).map_err(|d| format!("f64 case {idx} parse failed: {d}"))?;
        let hir = analyze(&ast).map_err(|d| format!("f64 case {idx} sema failed: {d}"))?;
        let mir_unopt =
            lower_and_check_with_fuel(&hir, 0).map_err(|d| format!("f64 case {idx} mir0: {d}"))?;
        let mir_opt = lower_and_check_with_fuel(&hir, 256)
            .map_err(|d| format!("f64 case {idx} mir256: {d}"))?;

        let out_unopt = evaluate(&mir_unopt).map_err(|d| format!("f64 case {idx} eval0: {d}"))?;
        let out_opt = evaluate(&mir_opt).map_err(|d| format!("f64 case {idx} eval256: {d}"))?;

        let clif = compile_unary_f64_fn(&mir_opt, "fkernel")
            .map_err(|e| format!("f64 case {idx} cranelift compile failed: {e}"))?;
        let out_clif = clif
            .call(arg)
            .map_err(|e| format!("f64 case {idx} cranelift exec failed: {e}"))?;
        let clif_str = out_clif.to_string();

        let wasm_emitted = emit_wasm_bytes(&mir_opt)
            .map_err(|e| format!("f64 case {idx} wasm emit failed: {e}"))?;
        let out_wasm = eval_wasm_unary_f64(&wasm_emitted.bytes, "fkernel", arg)
            .map_err(|e| format!("f64 case {idx} wasm exec failed: {e}"))?;
        let wasm_str = out_wasm.to_string();

        if out_unopt != out_opt || out_opt[0] != clif_str || out_opt[0] != wasm_str {
            return Err(format!(
                "f64 4-way mismatch on case {idx} (arg={arg}, expr={expr}): unopt={out_unopt:?}, opt={out_opt:?}, clif={clif_str}, wasm={wasm_str}"
            ));
        }
    }
    Ok(count)
}

/// Exhaustively verifies capability soundness across all 2^5 manifest subsets x 5 sensitive capabilities = 160 checks (E12).
pub fn verify_capability_soundness() -> Result<usize, String> {
    let caps = ["fs", "net", "camera", "microphone", "location"];
    let mut checked = 0usize;

    for mask in 0u8..32u8 {
        let has_fs = (mask & 1) != 0;
        let has_net = (mask & 2) != 0;
        let has_cam = (mask & 4) != 0;
        let has_mic = (mask & 8) != 0;
        let has_loc = (mask & 16) != 0;

        let fs_json = if has_fs {
            r#"{"scope":"app_data"}"#
        } else {
            "null"
        };
        let net_json = if has_net {
            r#"{"allowed_hosts":["api.example.com"],"https_only":true}"#
        } else {
            "null"
        };
        let raw_manifest = format!(
            r#"{{
              "schema_version": 1,
              "application": {{"id": "org.example.e12", "version": "0.1.0"}},
              "targets": ["windows"],
              "capabilities": {{
                "filesystem": {fs_json},
                "network": {net_json},
                "camera": {has_cam},
                "microphone": {has_mic},
                "location": {has_loc}
              }},
              "plugins": {{"default_policy": "deny", "allow": []}},
              "resources": {{"cache_budget_bytes": 1048576}}
            }}"#
        );
        let manifest =
            AppManifest::parse_json(&raw_manifest).map_err(|e| format!("mask {mask}: {e}"))?;
        let policy = manifest.to_compile_policy(Some("windows".to_string()));

        for (bit, &cap_name) in caps.iter().enumerate() {
            let expected_allowed = (mask & (1 << bit)) != 0;
            let src = format!("capability {cap_name};\nprint(1);\n");
            let ast = parse(&src).map_err(|d| format!("parse cap {cap_name}: {d}"))?;
            let res = analyze_with_policy(&ast, &policy);
            match (expected_allowed, res) {
                (true, Ok(_)) => {}
                (false, Err(d)) if d.code == "NX500" => {}
                (true, Err(d)) => {
                    return Err(format!(
                        "capability '{cap_name}' was granted (mask={mask}) but rejected with {d}"
                    ));
                }
                (false, Ok(_)) => {
                    return Err(format!(
                        "SOUNDNESS VIOLATION: capability '{cap_name}' denied (mask={mask}) compiled!"
                    ));
                }
                (false, Err(d)) => {
                    return Err(format!(
                        "capability '{cap_name}' expected NX500, got {}",
                        d.code
                    ));
                }
            }
            checked += 1;
        }
    }
    Ok(checked)
}

/// Verifies `FileGrant` blocks all hostile path-traversal vectors.
pub fn verify_path_traversal_invariants() -> Result<usize, String> {
    let manifest = AppManifest::parse_json(
        r#"{
          "schema_version": 1,
          "application": {"id": "org.example.fs", "version": "0.1.0"},
          "targets": ["windows"],
          "capabilities": {"filesystem": {"scope": "app_data"}},
          "plugins": {"default_policy": "deny", "allow": []},
          "resources": {"cache_budget_bytes": 1048576}
        }"#,
    )
    .map_err(|e| e.to_string())?;
    let broker = CapabilityBroker::new(manifest).map_err(|e| e.to_string())?;
    let grant = broker
        .grant_filesystem(std::env::temp_dir())
        .map_err(|e| e.to_string())?;

    let hostile = [
        "..",
        "../secret.txt",
        "..\\secret.txt",
        "a/../../secret.txt",
        "a/b/../../../etc/passwd",
        "/etc/passwd",
        "\\Windows\\System32\\cmd.exe",
        "C:\\Windows\\win.ini",
        "C:relative_drive.txt",
        "\\\\server\\share\\file.txt",
        "./../escape",
        "dir/./../../escape",
    ];
    for p in hostile {
        if grant.resolve_relative(Path::new(p)).is_ok() {
            return Err(format!("PATH TRAVERSAL ESCAPE: '{p}' was allowed!"));
        }
    }
    Ok(hostile.len())
}

/// Runs deterministic adversarial fuzz inputs over `nex-syntax::parse`, ensuring 0 panics.
pub fn verify_parser_fuzz_no_panic(cases: usize) -> usize {
    let mut rng = Lcg(0xDEAD_BEEF_9999_0001);
    let alphabet = [
        "let ",
        "mut ",
        "fn ",
        "view ",
        "match ",
        "if ",
        "else ",
        "while ",
        "return ",
        "print(",
        "Some(",
        "None",
        "Ok(",
        "Err(",
        "=>",
        "->",
        "{",
        "}",
        "(",
        ")",
        ";",
        ",",
        ":",
        "+",
        "-",
        "*",
        "/",
        "\"abc\"",
        "\"\\ud800\"",
        "\"\\u00f1\"",
        "999999999999999999999",
        "0",
        "x",
        "//cmt\n",
        " ",
        "\n",
        "!",
        "&&",
        "||",
        "==",
    ];
    for _ in 0..cases {
        let len = (rng.next() as usize) % 40 + 1;
        let mut s = String::new();
        for _ in 0..len {
            s.push_str(rng.choose(&alphabet));
        }
        if let Ok(ast) = parse(&s) {
            if let Ok(hir) = analyze(&ast) {
                let _ = lower_and_check_with_fuel(&hir, 64);
            }
        }
    }
    cases
}

const CONTRACT_I64_GRID_FULL: &[i64] = &[
    i64::MIN,
    -1000,
    -100,
    -10,
    -1,
    0,
    1,
    2,
    10,
    100,
    1000,
    i64::MAX,
];

const CONTRACT_I64_GRID_COMPACT: &[i64] = &[i64::MIN, -100, -1, 0, 1, 100, i64::MAX];

fn param_domain(ty: TypeId, compact: bool) -> Option<Vec<Value>> {
    match ty {
        TypeId::I64 => {
            let slice = if compact {
                CONTRACT_I64_GRID_COMPACT
            } else {
                CONTRACT_I64_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::I64).collect())
        }
        TypeId::Bool => Some(vec![Value::Bool(false), Value::Bool(true)]),
        _ => None,
    }
}

fn build_cartesian_cases(domains: &[Vec<Value>]) -> Vec<Vec<Value>> {
    let mut acc: Vec<Vec<Value>> = vec![Vec::new()];
    for dom in domains {
        let mut next = Vec::with_capacity(acc.len() * dom.len());
        for prefix in &acc {
            for val in dom {
                let mut row = prefix.clone();
                row.push(val.clone());
                next.push(row);
            }
        }
        acc = next;
    }
    acc
}

/// Bounded formal contract verifier (`nexary verify --contracts <file.nex>`).
/// Exhaustively evaluates every function declaring `requires(...)` or `ensures(...)` over
/// an adversarial boundary grid (`i64::MIN`, `-1000`, `-100`, `-10`, `-1`, `0`, `1`, `2`, `10`,
/// `100`, `1000`, `i64::MAX`, and `bool` domain) for up to 3 parameters, reporting an exact
/// counterexample if any admissible input traps or violates a postcondition.
pub fn verify_contracts_bounded(mir: &MirProgram) -> Result<ContractCheckReport, String> {
    let mut summaries = Vec::new();
    let mut total_grid = 0usize;
    let mut total_admissible = 0usize;

    for func in &mir.hir.functions {
        if func.requires.is_empty() && func.ensures.is_empty() {
            continue;
        }
        if func.param_inouts.iter().any(|&b| b) {
            continue;
        }
        if func.params.is_empty() || func.params.len() > 3 {
            continue;
        }
        let compact = func.params.len() >= 3;
        let mut domains = Vec::with_capacity(func.params.len());
        let mut supported = true;
        for &(_, pty) in &func.params {
            if let Some(dom) = param_domain(pty, compact) {
                domains.push(dom);
            } else {
                supported = false;
                break;
            }
        }
        if !supported {
            continue;
        }

        let cases = build_cartesian_cases(&domains);
        let mut admissible = 0usize;
        for case in &cases {
            match eval_fn_contract_case(mir, func.id, case) {
                ContractEvalOutcome::PreconditionNotMet => {}
                ContractEvalOutcome::Verified(_) => {
                    admissible += 1;
                }
                ContractEvalOutcome::Violated(reason) => {
                    let arg_list: Vec<String> = case.iter().map(Value::format_output).collect();
                    return Err(format!(
                        "CONTRAEJEMPLO en '{}({})': {reason}",
                        func.name,
                        arg_list.join(", ")
                    ));
                }
            }
        }
        total_grid += cases.len();
        total_admissible += admissible;
        summaries.push(ContractFnSummary {
            name: func.name.clone(),
            grid_cases_tested: cases.len(),
            admissible_cases_verified: admissible,
            requires_count: func.requires.len(),
            ensures_count: func.ensures.len(),
        });
    }

    Ok(ContractCheckReport {
        functions_checked: summaries.len(),
        total_grid_cases: total_grid,
        total_admissible_verified: total_admissible,
        functions: summaries,
        all_contracts_hold: true,
    })
}

fn verify_reference_contracts() -> Result<usize, String> {
    let src = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn clamp_percent(v: i64) -> i64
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

fn bounded_add(a: i64, b: i64) -> i64
    requires(a >= -1000 && a <= 1000 && b >= -1000 && b <= 1000)
    ensures(result >= -2000 && result <= 2000)
{
    return a + b;
}
"#;
    let ast = parse(src).map_err(|d| format!("contracts parse: {d}"))?;
    let hir = analyze(&ast).map_err(|d| format!("contracts sema: {d}"))?;
    let mir = lower_and_check(&hir).map_err(|d| format!("contracts mir: {d}"))?;
    let rep = verify_contracts_bounded(&mir)?;
    if rep.functions_checked != 3 || rep.total_admissible_verified == 0 {
        return Err("verificador de contratos no cubrió las funciones de referencia".to_string());
    }
    Ok(rep.total_admissible_verified)
}

pub fn run_all_invariants() -> Result<VerifyReport, String> {
    let three_way = verify_three_way_differential(200)?;
    let three_way_f64 = verify_three_way_f64_differential(50)?;
    let contracts = verify_reference_contracts()?;
    let cap_matrix = verify_capability_soundness()?;
    let traversal = verify_path_traversal_invariants()?;
    let fuzz = verify_parser_fuzz_no_panic(500);
    Ok(VerifyReport {
        three_way_programs_checked: three_way,
        three_way_f64_programs_checked: three_way_f64,
        wasm_programs_checked: three_way + three_way_f64,
        contracts_cases_verified: contracts,
        capability_matrix_checked: cap_matrix,
        path_traversal_cases_blocked: traversal,
        parser_fuzz_cases_survived: fuzz,
        all_invariants_hold: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_formal_and_differential_invariants_pass() {
        let rep = run_all_invariants().expect("invariants must hold");
        assert!(rep.all_invariants_hold);
        assert_eq!(rep.three_way_programs_checked, 200);
        assert_eq!(rep.three_way_f64_programs_checked, 50);
        assert_eq!(rep.wasm_programs_checked, 250);
        assert!(rep.contracts_cases_verified >= 100);
        assert_eq!(rep.capability_matrix_checked, 160);
        assert!(rep.path_traversal_cases_blocked >= 12);
        assert_eq!(rep.parser_fuzz_cases_survived, 500);
    }

    #[test]
    fn bounded_contract_prover_verifies_sound_and_catches_counterexample() {
        let sound = r#"
fn safe_double(x: i64) -> i64
    requires(x >= -1000 && x <= 1000)
    ensures(result == x + x && result >= -2000 && result <= 2000)
{
    return x * 2;
}
"#;
        let mir_ok = lower_and_check(&analyze(&parse(sound).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir_ok).expect("sound contract must verify");
        assert_eq!(rep.functions_checked, 1);
        assert!(rep.total_admissible_verified >= 9);

        let buggy = r#"
fn broken(x: i64) -> i64
    requires(x >= 0)
    ensures(result > 0)
{
    return x;
}
"#;
        let mir_bad = lower_and_check(&analyze(&parse(buggy).expect("p")).expect("s")).expect("m");
        let err = verify_contracts_bounded(&mir_bad).expect_err("must find counterexample");
        assert!(err.contains("CONTRAEJEMPLO"));
        assert!(err.contains("broken(0)"));
    }

    #[test]
    fn four_way_checked_bitwise_parity_across_mir_cranelift_and_wasm() {
        let src = r#"
fn mix(x: i64) -> i64 {
    let a = bit_xor(shl(x, 3), shr(x, 1));
    return bit_or(bit_and(a, 65535), 7);
}
fn shift_var(s: i64) -> i64 {
    return shl(-1, s);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let clif_mix = compile_unary_i64_fn(&mir, "mix").expect("clif mix");
        let clif_sh = compile_unary_i64_fn(&mir, "shift_var").expect("clif shift");
        let wasm = emit_wasm_bytes(&mir).expect("wasm");

        for &arg in &[-1024i64, -1, 0, 1, 42, 999_999] {
            let mir_res =
                match eval_fn_contract_case(&mir, mir.hir.functions[0].id, &[Value::I64(arg)]) {
                    ContractEvalOutcome::Verified(Value::I64(v)) => Outcome::Ok(v),
                    _ => Outcome::Trap,
                };
            let clif_res = match clif_mix.call(arg) {
                Ok(v) => Outcome::Ok(v),
                Err(_) => Outcome::Trap,
            };
            let wasm_res = eval_wasm_unary_i64(&wasm.bytes, "mix", arg).expect("wasm mix");
            assert_eq!(mir_res, clif_res, "MIR vs Cranelift mismatch on arg={arg}");
            assert_eq!(mir_res, wasm_res, "MIR vs Wasm mismatch on arg={arg}");
        }

        // Shift bounds traps MUST agree across MIR, Cranelift, and Wasm!
        for &shift in &[-1i64, 0, 1, 63, 64] {
            let mir_res =
                match eval_fn_contract_case(&mir, mir.hir.functions[1].id, &[Value::I64(shift)]) {
                    ContractEvalOutcome::Verified(Value::I64(v)) => Outcome::Ok(v),
                    _ => Outcome::Trap,
                };
            let clif_res = match clif_sh.call(shift) {
                Ok(v) => Outcome::Ok(v),
                Err(_) => Outcome::Trap,
            };
            let wasm_res = eval_wasm_unary_i64(&wasm.bytes, "shift_var", shift).expect("wasm sh");
            assert_eq!(
                mir_res, clif_res,
                "shift MIR vs Cranelift mismatch on s={shift}"
            );
            assert_eq!(mir_res, wasm_res, "shift MIR vs Wasm mismatch on s={shift}");
            if !(0..=63).contains(&shift) {
                assert_eq!(
                    mir_res,
                    Outcome::Trap,
                    "out-of-range shift {shift} must trap"
                );
            }
        }
    }
}
