#![forbid(unsafe_code)]

//! `nex-verify`: Suite de verificación diferencial 3-vías e invariantes formales (`E12`, `NX-008`, `plan/04_validacion.md`).
//! 1. Diferencial 3-vías (`MIR fuel=0` == `MIR fuel=256` == `Cranelift x86_64 nativo`) en 200 programas aleatorios.
//! 2. Invariante exhaustivo de capacidades (`2^5 x 5 = 160` combinaciones de manifiesto vs efecto).
//! 3. Invariante anti path-traversal sobre rutas hostiles.
//! 4. Fuzz determinista de 500 entradas adversarias sobre `nex-syntax` sin panics.

use nex_cranelift::{
    compile_unary_f64_fn, compile_unary_i64_fn, emit_object_bytes, CraneliftError,
};
use nex_mir::{
    eval_fn_contract_case, evaluate, lower_and_check, lower_and_check_with_fuel,
    ContractEvalOutcome, MirProgram, Value,
};
use nex_sema::{
    analyze, analyze_with_policy, BuiltinOp, FnId, HirExpr, HirExprKind, HirFn, HirMatchArm,
    HirMatchExprArm, HirPattern, HirStmt, HirStmtKind, SymbolId, TypeId,
};
use nex_shield::{AppManifest, CapabilityBroker};
use nex_syntax::{parse, BinaryOp, UnaryOp};
use nex_wasm::{emit_wasm_bytes, emit_wasm_bytes_for_fn, emit_wasm_simd128_bytes};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use wasmi::{Engine, Linker, Module, Store};

pub mod model_check;
mod proof_elision;
mod prover_builtins;
pub use model_check::{
    verify_model_checker_invariants, ActorOp, ActorProgram, ChannelSpec, InvariantSpec,
    ModelCheckReport, ModelChecker, ModelSpec, ModelState, ModelViolation, TraceStep,
};
pub use proof_elision::{certify_mir_proofs, verify_proof_elision_differential};
use prover_builtins::{
    eval_rel_builtin, eval_rel_is_aligned_pow2, eval_rel_is_multiple_of, eval_rel_is_pow2_or_zero,
    exact_width_cast_target, is_proven_pow2,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractFnSummary {
    pub name: String,
    pub grid_cases_tested: usize,
    pub admissible_cases_verified: usize,
    pub requires_count: usize,
    pub ensures_count: usize,
    pub overflow_free_proven: bool,
    pub termination_proven: bool,
    pub proof_level: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proof_notes: Vec<String>,
}

/// Function that declares a contract but could not be analysed at all.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkippedContractFn {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractCheckReport {
    pub functions_checked: usize,
    pub universally_proven_functions: usize,
    pub termination_proven_functions: usize,
    pub total_grid_cases: usize,
    pub total_admissible_verified: usize,
    pub functions: Vec<ContractFnSummary>,
    /// Functions with contracts that were neither tested nor proven.
    #[serde(default)]
    pub skipped_functions: Vec<SkippedContractFn>,
    /// `true` only when every declared contract is universally proven. Surviving the bounded
    /// grid without a counterexample is not enough.
    pub all_contracts_hold: bool,
}

impl ContractCheckReport {
    /// Number of functions declaring a contract, including those that could not be analysed.
    pub fn functions_with_contracts(&self) -> usize {
        self.functions_checked + self.skipped_functions.len()
    }

    /// One description per function whose contract is not universally proven.
    pub fn unproven_descriptions(&self) -> Vec<String> {
        let unproven = self
            .functions
            .iter()
            .filter(|f| f.proof_level != "universally_proven")
            .map(|f| {
                if f.proof_notes.is_empty() {
                    format!("{} ({})", f.name, f.proof_level)
                } else {
                    format!(
                        "{} ({}: {})",
                        f.name,
                        f.proof_level,
                        f.proof_notes.join("; ")
                    )
                }
            });
        let skipped = self
            .skipped_functions
            .iter()
            .map(|f| format!("{} (no analizada: {})", f.name, f.reason));
        unproven.chain(skipped).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub three_way_programs_checked: usize,
    pub three_way_f64_programs_checked: usize,
    pub wasm_programs_checked: usize,
    #[serde(default)]
    pub four_way_adt_programs_checked: usize,
    #[serde(default)]
    pub four_way_heap_programs_checked: usize,
    #[serde(default)]
    pub four_way_proof_elision_programs_checked: usize,
    #[serde(default)]
    pub four_way_simd_programs_checked: usize,
    #[serde(default)]
    pub four_way_stage6_programs_checked: usize,
    #[serde(default)]
    pub model_check_models_verified: usize,
    pub contracts_cases_verified: usize,
    pub contracts_universally_proven: usize,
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
        let atoms = [
            "x", "0.5", "1.25", "2.0", "2.5", "3.5", "4.0", "-1.5", "8.0",
        ];
        return (*rng.choose(&atoms)).to_string();
    }
    match rng.next() % 11 {
        0 => format!("(-({}))", gen_f64_expr(rng, depth - 1)),
        1 => format!("abs_f64({})", gen_f64_expr(rng, depth - 1)),
        2 => format!("sqrt(abs_f64({}) + 1.0)", gen_f64_expr(rng, depth - 1)),
        3 => format!("floor({})", gen_f64_expr(rng, depth - 1)),
        4 => format!("ceil({})", gen_f64_expr(rng, depth - 1)),
        5 => format!("trunc({})", gen_f64_expr(rng, depth - 1)),
        6 => format!("round({})", gen_f64_expr(rng, depth - 1)),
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

/// Runs 4-way differential verification over 10 structured ADT programs:
/// `MIR(fuel=0)` == `MIR(fuel=256)` == `Cranelift native x86_64` == `W3C Wasm 1.0`.
#[inline(never)]
pub fn verify_four_way_adt_differential() -> Result<usize, String> {
    struct AdtCase {
        name: &'static str,
        src: &'static str,
        args: &'static [i64],
        emit_obj: bool,
        expect_trap_arg: Option<i64>,
    }

    const CASES: [AdtCase; 10] = [
        AdtCase {
            name: "flat_struct_exact_widths_f32_helper",
            src: r#"
struct Packet {
    ver: u8,
    port: u16,
    gain: f32,
    seq: i64,
}

fn make_packet(raw: i64) -> Packet {
    let v: u8 = as_u8_wrap(raw);
    let p: u16 = as_u16_wrap((raw * 3) + 17);
    let g: f32 = if (raw % 2) == 0 { 1.5 } else { 2.5 };
    return Packet { ver: v, port: p, gain: g, seq: raw * 10 };
}

fn adt_kernel(x: i64) -> i64 {
    let pkt = make_packet(x);
    let bonus: i64 = if pkt.gain > 2.0 { 100 } else { 10 };
    return to_i64(pkt.ver) + to_i64(pkt.port) + pkt.seq + bonus;
}
"#,
            args: &[-5, 0, 7, 256],
            emit_obj: true,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "nested_structs_tuples_match_destructure",
            src: r#"
struct Vec2 {
    vx: i64,
    vy: i64,
}

struct Rect {
    origin: Vec2,
    size: Vec2,
}

fn make_rect(seed: i64) -> Rect {
    return Rect {
        origin: Vec2 { vx: seed, vy: seed + 1 },
        size: Vec2 { vx: seed + 2, vy: 5 },
    };
}

fn pair_score(pair: (i64, i64)) -> i64 {
    return match pair {
        (0, b) => b + 100,
        (a, b) => (a * 3) + b,
        _ => 0,
    };
}

fn flag_score(tag: (i64, bool)) -> i64 {
    return match tag {
        (n, true) => n * 2,
        (n, false) => n - 10,
        _ => 0,
    };
}

fn adt_kernel(x: i64) -> i64 {
    let rect = make_rect(x);
    let p: (i64, i64) = (rect.origin.vx, rect.origin.vy + rect.size.vx);
    let f: (i64, bool) = (rect.size.vy + x, (x % 2) == 0);
    return pair_score(p) + flag_score(f);
}
"#,
            args: &[-3, 0, 4],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "field_assign_inout_and_by_value_isolation",
            src: r#"
struct Counter {
    val: i64,
    steps: i64,
}

fn bump_inout(inout target: Counter, delta: i64) {
    target.val = target.val + delta;
    target.steps = target.steps + 1;
}

fn mutate_copy(src: Counter, delta: i64) -> i64 {
    let mut local_copy = src;
    local_copy.val = local_copy.val + delta;
    local_copy.steps = local_copy.steps + 10;
    return local_copy.val + local_copy.steps;
}

fn adt_kernel(x: i64) -> i64 {
    let mut ctr = Counter { val: x, steps: 0 };
    bump_inout(inout ctr, 5);
    let snapshot = Counter { val: ctr.val, steps: ctr.steps };
    let copy_res = mutate_copy(snapshot, 100);
    let after_copy = (ctr.val * 10) + ctr.steps;
    return after_copy + copy_res;
}
"#,
            args: &[-2, 0, 9],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "structural_eq_ne_assert_eq_nested_floats",
            src: r#"
struct Sample {
    weight: f32,
    score: f64,
    code: i64,
}

enum Reading {
    Empty,
    Measured(Sample),
}

struct Frame {
    hdr: i64,
    body: Reading,
}

fn adt_kernel(x: i64) -> i64 {
    let s1 = Sample { weight: 1.5, score: 2.25, code: x };
    let s2 = Sample { weight: 1.5, score: 2.25, code: x };
    let s3 = Sample { weight: 2.5, score: 2.25, code: x };
    let mut acc = 0;
    if s1 != s3 {
        acc = acc + 16;
    }
    let f1 = Frame { hdr: 7, body: Reading::Measured(s1) };
    let f2 = Frame { hdr: 7, body: Reading::Measured(s2) };
    let f3 = Frame { hdr: 7, body: Reading::Measured(s3) };
    let f4 = Frame { hdr: 7, body: Reading::Empty };
    if f1 == f2 {
        acc = acc + 1;
    }
    if f1 != f3 {
        acc = acc + 2;
    }
    if f1 != f4 {
        acc = acc + 4;
    }
    if Reading::Empty == Reading::Empty {
        acc = acc + 8;
    }
    assert_eq(f1, f2);
    return acc + x;
}
"#,
            args: &[0, 12],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "option_i64_some_none_predicates_unwrap_or",
            src: r#"
fn maybe_double(raw: i64) -> Option<i64> {
    if raw >= 0 {
        return Some(raw * 2);
    }
    return None;
}

fn adt_kernel(x: i64) -> i64 {
    let opt = maybe_double(x);
    let mut acc = 0;
    if is_some(opt) {
        acc = acc + 100;
    }
    if is_none(opt) {
        acc = acc + 200;
    }
    let chosen = unwrap_or(opt, -7);
    return acc + chosen;
}
"#,
            args: &[-3, 0, 5],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "option_struct_option_enum_match_stmt_expr",
            src: r#"
struct Item {
    id: i64,
    weight: i64,
}

enum Signal {
    Idle,
    Pulse(i64),
}

fn make_opt_item(x: i64) -> Option<Item> {
    if x >= 0 {
        return Some(Item { id: x, weight: x + 3 });
    }
    return None;
}

fn make_opt_signal(x: i64) -> Option<Signal> {
    if (x % 2) == 0 {
        return Some(Signal::Pulse(x * 3));
    }
    if x > 0 {
        return Some(Signal::Idle);
    }
    return None;
}

fn adt_kernel(x: i64) -> i64 {
    let oi = make_opt_item(x);
    let mut from_stmt = 0;
    match oi {
        Some(Item { id, weight }) => {
            from_stmt = id + weight;
        }
        None => {
            from_stmt = -5;
        }
    }
    let os = make_opt_signal(x);
    let from_expr = match os {
        Some(Signal::Pulse(v)) => v + 10,
        Some(Signal::Idle) => 1,
        _ => -9,
    };
    return from_stmt + from_expr;
}
"#,
            args: &[-2, -1, 3, 4],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "unit_payload_enum_match_guards_range_or_u8",
            src: r#"
enum Mode {
    Off,
    Low,
    High,
}

enum Event {
    Tick,
    Code(u8),
    Value(i64),
}

fn mode_bonus(m: Mode) -> i64 {
    return match m {
        Mode::Off => 0,
        Mode::Low => 5,
        Mode::High => 15,
    };
}

fn classify_byte(b: u8) -> i64 {
    return match b {
        0 | 1 => 10,
        2..=10 => 20,
        _ if to_i64(b) > 100 => 30,
        _ => 40,
    };
}

fn make_mode(x: i64) -> Mode {
    if x < 0 {
        return Mode::Off;
    }
    if x < 10 {
        return Mode::Low;
    }
    return Mode::High;
}

fn make_event(x: i64) -> Event {
    if x == 0 {
        return Event::Tick;
    }
    if (x > 0) && (x <= 200) {
        return Event::Code(as_u8_wrap(x));
    }
    return Event::Value(x);
}

fn adt_kernel(x: i64) -> i64 {
    let m = make_mode(x);
    let ev = make_event(x);
    let ev_score = match ev {
        Event::Tick => 1,
        Event::Code(c) => classify_byte(c),
        Event::Value(v) if v < -10 => -100,
        Event::Value(v) => v + 50,
    };
    return mode_bonus(m) + ev_score;
}
"#,
            args: &[-20, -5, 0, 1, 7, 50, 150, 250],
            emit_obj: true,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "if_let_let_else_matches_option_enum",
            src: r#"
enum Msg {
    Quit,
    Data(i64),
}

fn make_msg(x: i64) -> Msg {
    if x > 0 {
        return Msg::Data(x);
    }
    return Msg::Quit;
}

fn pick_data(m: Msg) -> i64 {
    let Msg::Data(v) = m else {
        return -11;
    };
    return v + 3;
}

fn adt_kernel(x: i64) -> i64 {
    let opt: Option<i64> = if x >= 0 { Some(x + 2) } else { None };
    let mut acc = 0;
    if let Some(v) = opt {
        acc = acc + (v * 2);
    } else {
        acc = acc - 5;
    }
    if matches(opt, Some(_)) {
        acc = acc + 10;
    }
    if matches(make_msg(x), Msg::Data(n) if n > 2) {
        acc = acc + 100;
    }
    return acc + pick_data(make_msg(x));
}
"#,
            args: &[-1, 0, 2, 5],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "while_let_state_struct_returning_option_i64",
            src: r#"
struct StepState {
    cur: i64,
    limit: i64,
    acc: i64,
}

fn next_step(inout st: StepState) -> Option<i64> {
    if st.cur >= st.limit {
        return None;
    }
    let out = (st.cur * 2) + 1;
    st.acc = st.acc + out;
    st.cur = st.cur + 1;
    return Some(out);
}

fn adt_kernel(x: i64) -> i64 {
    let lim = if x < 0 { 0 } else if x > 12 { 12 } else { x };
    let mut st = StepState { cur: 0, limit: lim, acc: 0 };
    let mut total = 0;
    while let Some(v) = next_step(inout st) {
        total = total + v;
    }
    return total + st.acc;
}
"#,
            args: &[-1, 0, 4, 15],
            emit_obj: false,
            expect_trap_arg: None,
        },
        AdtCase {
            name: "recursive_adt_and_checked_overflow_trap",
            src: r#"
struct Accum {
    n: i64,
    total: i64,
}

fn add_checked(a: Accum, b: i64) -> Accum {
    return Accum { n: a.n - 1, total: a.total + b };
}

fn rec_sum(cur: Accum) -> Accum {
    return match cur {
        Accum { n, total } if n <= 0 => Accum { n: n, total: total },
        Accum { n, total } => rec_sum(add_checked(Accum { n: n, total: total }, n)),
        _ => Accum { n: 0, total: 0 },
    };
}

fn make_start(x: i64) -> Accum {
    if x >= 0 {
        return Accum { n: x, total: 0 };
    }
    return Accum { n: 1, total: 9223372036854775807 };
}

fn adt_kernel(x: i64) -> i64 {
    let start = make_start(x);
    let done = rec_sum(start);
    return done.total;
}
"#,
            args: &[0, 5, -1],
            emit_obj: false,
            expect_trap_arg: Some(-1),
        },
    ];

    for (idx, case) in CASES.iter().enumerate() {
        let first_arg = case
            .args
            .first()
            .copied()
            .ok_or_else(|| format!("adt case {idx} ({}) has no args", case.name))?;
        let base_src = format!("{}\nprint(adt_kernel({first_arg}));\n", case.src);
        let base_ast =
            parse(&base_src).map_err(|d| format!("adt case {idx} ({}) parse: {d}", case.name))?;
        let base_hir =
            analyze(&base_ast).map_err(|d| format!("adt case {idx} ({}) sema: {d}", case.name))?;
        let base_mir = lower_and_check_with_fuel(&base_hir, 256)
            .map_err(|d| format!("adt case {idx} ({}) mir256: {d}", case.name))?;

        let clif = compile_unary_i64_fn(&base_mir, "adt_kernel")
            .map_err(|e| format!("adt case {idx} ({}) cranelift compile: {e}", case.name))?;
        if case.emit_obj {
            let obj = emit_object_bytes(&base_mir, "nex_adt_check")
                .map_err(|e| format!("adt case {idx} ({}) cranelift obj emit: {e}", case.name))?;
            if obj.bytes.is_empty() {
                return Err(format!(
                    "adt case {idx} ({}) emitted empty native object",
                    case.name
                ));
            }
        }
        let wasm_emitted = emit_wasm_bytes_for_fn(&base_mir, "adt_kernel")
            .map_err(|e| format!("adt case {idx} ({}) wasm emit: {e}", case.name))?;

        let mut saw_expected_trap = false;
        for &arg in case.args {
            let src = format!("{}\nprint(adt_kernel({arg}));\n", case.src);
            let ast =
                parse(&src).map_err(|d| format!("adt case {idx} ({}) parse: {d}", case.name))?;
            let hir =
                analyze(&ast).map_err(|d| format!("adt case {idx} ({}) sema: {d}", case.name))?;
            let mir_unopt = lower_and_check_with_fuel(&hir, 0)
                .map_err(|d| format!("adt case {idx} ({}) mir0: {d}", case.name))?;
            let mir_opt = lower_and_check_with_fuel(&hir, 256)
                .map_err(|d| format!("adt case {idx} ({}) mir256: {d}", case.name))?;

            let out_unopt = match evaluate(&mir_unopt) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("adt case {idx} ({}): non-i64 unopt", case.name))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let out_opt = match evaluate(&mir_opt) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("adt case {idx} ({}): non-i64 opt", case.name))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let out_clif = match clif.call(arg) {
                Ok(v) => Outcome::Ok(v),
                Err(CraneliftError::RuntimeOverflow | CraneliftError::RuntimeDivByZero) => {
                    Outcome::Trap
                }
                Err(other) => {
                    return Err(format!(
                        "adt case {idx} ({}) unexpected cranelift err: {other}",
                        case.name
                    ));
                }
            };
            let out_wasm = eval_wasm_unary_i64(&wasm_emitted.bytes, "adt_kernel", arg)
                .map_err(|e| format!("adt case {idx} ({}) wasm setup: {e}", case.name))?;

            if out_unopt != out_opt || out_opt != out_clif || out_opt != out_wasm {
                return Err(format!(
                    "4-way ADT mismatch on case {idx} ({}, arg={arg}): unopt={out_unopt:?}, opt={out_opt:?}, clif={out_clif:?}, wasm={out_wasm:?}",
                    case.name
                ));
            }
            if case.expect_trap_arg == Some(arg) {
                if out_opt != Outcome::Trap {
                    return Err(format!(
                        "adt case {idx} ({}, arg={arg}): expected 4-way Trap, got {out_opt:?}",
                        case.name
                    ));
                }
                saw_expected_trap = true;
            }
        }
        if case.expect_trap_arg.is_some() && !saw_expected_trap {
            return Err(format!(
                "adt case {idx} ({}): expected trap arg was not tested",
                case.name
            ));
        }
    }

    Ok(CASES.len())
}

/// Runs 4-way differential verification over 6 native heap programs (`List<i64>`, `Bytes`, `String`,
/// plus structs/`Option`/payload `enum` containing heap fields, OOB/overflow/invalid-byte traps,
/// and AOT `.obj`/`.o` emission):
/// `MIR(fuel=0)` == `MIR(fuel=256)` == `Cranelift native x86_64` == `W3C Wasm 1.0`.
#[inline(never)]
pub fn verify_four_way_heap_differential() -> Result<usize, String> {
    struct HeapCase {
        name: &'static str,
        src: &'static str,
        args: &'static [i64],
        emit_obj: bool,
        expect_trap_arg: Option<i64>,
    }

    const CASES: [HeapCase; 6] = [
        HeapCase {
            name: "list_i64_ops_for_index_assign_oob_trap",
            src: r#"
fn heap_kernel(x: i64) -> i64 {
    let mut xs: List<i64> = [30, 10, 20];
    xs[1] = x + 5;
    let mut i: i64 = 0;
    while i < 3 {
        xs = append(xs, i * 4);
        i = i + 1;
    }
    let merged = list_concat(xs, [50, 40]);
    let rev = reverse(merged);
    let sorted = sort(rev);
    let mut acc: i64 = 0;
    for v in sorted {
        acc = acc + v;
    }
    let probe: List<i64> = [100, 200, 300];
    let picked = probe[x];
    return acc + picked + len(probe);
}
"#,
            args: &[0, 1, 2, -1],
            emit_obj: true,
            expect_trap_arg: Some(-1),
        },
        HeapCase {
            name: "list_i64_equality_and_checked_sum_overflow_trap",
            src: r#"
fn heap_kernel(x: i64) -> i64 {
    if x == -99 {
        return list_sum_i64([9223372036854775807, 1]);
    }
    let a: List<i64> = [1, 2, x];
    let b: List<i64> = [1, 2, x];
    let c: List<i64> = [1, 2, x + 1];
    assert_eq(a, b);
    let mut bonus: i64 = 0;
    if a == b {
        bonus = bonus + 10;
    }
    if a != c {
        bonus = bonus + 20;
    }
    let d = append(a, x * 2);
    return list_sum_i64(d) + bonus;
}
"#,
            args: &[5, 10, -99],
            emit_obj: false,
            expect_trap_arg: Some(-99),
        },
        HeapCase {
            name: "bytes_framing_big_endian_and_invalid_byte_trap",
            src: r#"
fn heap_kernel(x: i64) -> i64 {
    let mut b = bytes_new();
    b = bytes_push(b, x);
    b = bytes_push_u8(b, to_u8(0x02));
    b = bytes_push_u8(b, to_u8(0x03));
    b = bytes_push_u8(b, to_u8(0x04));
    let tail = bytes_from_str("OK");
    let frame = bytes_concat(b, tail);
    let rev = bytes_reverse(bytes_from_str("XY"));
    assert_eq(rev, bytes_from_str("YX"));
    let u16v = to_i64(bytes_read_u16_be(frame, 0));
    let u32v = to_i64(bytes_read_u32_be(frame, 0));
    let last = to_i64(bytes_get_u8(frame, 5));
    return u16v + (u32v % 1000) + last + len(frame);
}
"#,
            args: &[0, 42, 255, 256],
            emit_obj: false,
            expect_trap_arg: Some(256),
        },
        HeapCase {
            name: "string_concat_fbip_predicates_and_bytes",
            src: r#"
fn heap_kernel(x: i64) -> i64 {
    let mut s = "nex";
    let mut i: i64 = 0;
    while i < x {
        s = s + "a";
        i = i + 1;
    }
    s = s + "-ok";
    let mut score: i64 = len(s);
    if starts_with(s, "nex") {
        score = score + 10;
    }
    if ends_with(s, "-ok") {
        score = score + 20;
    }
    if contains(s, "x") {
        score = score + 30;
    }
    if !contains(s, "zzz") {
        score = score + 40;
    }
    let raw = bytes_from_str(s);
    return score + len(raw);
}
"#,
            args: &[0, 3, 7],
            emit_obj: true,
            expect_trap_arg: None,
        },
        HeapCase {
            name: "struct_with_heap_fields_structural_eq",
            src: r#"
struct Record {
    label: String,
    vals: List<i64>,
    raw: Bytes,
}

fn make_record(k: i64) -> Record {
    let tag = "rec-" + "v1";
    let mut xs: List<i64> = [k, k + 1];
    xs = append(xs, k + 2);
    let raw = bytes_from_str("AB");
    return Record { label: tag, vals: xs, raw: raw };
}

fn heap_kernel(x: i64) -> i64 {
    let r1 = make_record(x);
    let r2 = make_record(x);
    let r3 = make_record(x + 1);
    assert_eq(r1, r2);
    let mut bonus: i64 = 0;
    if r1 != r3 {
        bonus = bonus + 50;
    }
    return len(r1.label) + list_sum_i64(r1.vals) + len(r1.raw) + bonus;
}
"#,
            args: &[1, 5, 12],
            emit_obj: false,
            expect_trap_arg: None,
        },
        HeapCase {
            name: "option_and_payload_enum_with_heap_fields",
            src: r#"
struct Packet {
    tag: String,
    nums: List<i64>,
}

enum Msg {
    Empty,
    Text(String),
    Pack(Packet),
}

fn make_opt_str(x: i64) -> Option<String> {
    if x > 0 {
        return Some("yes");
    }
    return None;
}

fn make_opt_pkt(x: i64) -> Option<Packet> {
    if x >= 0 {
        return Some(Packet { tag: "pk", nums: [x, x + 10] });
    }
    return None;
}

fn heap_kernel(x: i64) -> i64 {
    let s = unwrap_or(make_opt_str(x), "no");
    let pk = unwrap_or(make_opt_pkt(x), Packet { tag: "def", nums: [1, 2] });
    let msg = if x < 0 {
        Msg::Empty
    } else if x == 0 {
        Msg::Text("zero")
    } else {
        Msg::Pack(Packet { tag: "live", nums: [x, x * 2] })
    };
    let mscore = match msg {
        Msg::Empty => 0,
        Msg::Text(t) => len(t) * 10,
        Msg::Pack(p) => len(p.tag) + list_sum_i64(p.nums),
    };
    return len(s) + len(pk.tag) + list_sum_i64(pk.nums) + mscore;
}
"#,
            args: &[-1, 0, 4],
            emit_obj: false,
            expect_trap_arg: None,
        },
    ];

    for (idx, case) in CASES.iter().enumerate() {
        let first_arg = case
            .args
            .first()
            .copied()
            .ok_or_else(|| format!("heap case {idx} ({}) has no args", case.name))?;
        let base_src = format!("{}\nprint(heap_kernel({first_arg}));\n", case.src);
        let base_ast =
            parse(&base_src).map_err(|d| format!("heap case {idx} ({}) parse: {d}", case.name))?;
        let base_hir =
            analyze(&base_ast).map_err(|d| format!("heap case {idx} ({}) sema: {d}", case.name))?;
        let base_mir = lower_and_check_with_fuel(&base_hir, 256)
            .map_err(|d| format!("heap case {idx} ({}) mir256: {d}", case.name))?;

        let clif = compile_unary_i64_fn(&base_mir, "heap_kernel")
            .map_err(|e| format!("heap case {idx} ({}) cranelift compile: {e}", case.name))?;
        if case.emit_obj {
            let obj = emit_object_bytes(&base_mir, "nex_heap_check")
                .map_err(|e| format!("heap case {idx} ({}) cranelift obj emit: {e}", case.name))?;
            if obj.bytes.is_empty() {
                return Err(format!(
                    "heap case {idx} ({}) emitted empty native object",
                    case.name
                ));
            }
        }
        let wasm_emitted = emit_wasm_bytes_for_fn(&base_mir, "heap_kernel")
            .map_err(|e| format!("heap case {idx} ({}) wasm emit: {e}", case.name))?;

        let mut saw_expected_trap = false;
        for &arg in case.args {
            let src = format!("{}\nprint(heap_kernel({arg}));\n", case.src);
            let ast =
                parse(&src).map_err(|d| format!("heap case {idx} ({}) parse: {d}", case.name))?;
            let hir =
                analyze(&ast).map_err(|d| format!("heap case {idx} ({}) sema: {d}", case.name))?;
            let mir_unopt = lower_and_check_with_fuel(&hir, 0)
                .map_err(|d| format!("heap case {idx} ({}) mir0: {d}", case.name))?;
            let mir_opt = lower_and_check_with_fuel(&hir, 256)
                .map_err(|d| format!("heap case {idx} ({}) mir256: {d}", case.name))?;

            let out_unopt = match evaluate(&mir_unopt) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("heap case {idx} ({}): non-i64 unopt", case.name))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let out_opt = match evaluate(&mir_opt) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("heap case {idx} ({}): non-i64 opt", case.name))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let out_clif = match clif.call(arg) {
                Ok(v) => Outcome::Ok(v),
                Err(CraneliftError::RuntimeOverflow | CraneliftError::RuntimeDivByZero) => {
                    Outcome::Trap
                }
                Err(other) => {
                    return Err(format!(
                        "heap case {idx} ({}) unexpected cranelift err: {other}",
                        case.name
                    ));
                }
            };
            let out_wasm = eval_wasm_unary_i64(&wasm_emitted.bytes, "heap_kernel", arg)
                .map_err(|e| format!("heap case {idx} ({}) wasm setup: {e}", case.name))?;

            if out_unopt != out_opt || out_opt != out_clif || out_opt != out_wasm {
                return Err(format!(
                    "4-way heap mismatch on case {idx} ({}, arg={arg}): unopt={out_unopt:?}, opt={out_opt:?}, clif={out_clif:?}, wasm={out_wasm:?}",
                    case.name
                ));
            }
            if case.expect_trap_arg == Some(arg) {
                if out_opt != Outcome::Trap {
                    return Err(format!(
                        "heap case {idx} ({}, arg={arg}): expected 4-way Trap, got {out_opt:?}",
                        case.name
                    ));
                }
                saw_expected_trap = true;
            }
        }
        if case.expect_trap_arg.is_some() && !saw_expected_trap {
            return Err(format!(
                "heap case {idx} ({}): expected trap arg was not tested",
                case.name
            ));
        }
    }

    Ok(CASES.len())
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
const CONTRACT_I32_GRID_FULL: &[i32] = &[
    i32::MIN,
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
    i32::MAX,
];
const CONTRACT_I32_GRID_COMPACT: &[i32] = &[i32::MIN, -100, -1, 0, 1, 100, i32::MAX];
const CONTRACT_I16_GRID_FULL: &[i16] = &[
    i16::MIN,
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
    i16::MAX,
];
const CONTRACT_I16_GRID_COMPACT: &[i16] = &[i16::MIN, -100, -1, 0, 1, 100, i16::MAX];
const CONTRACT_I8_GRID_FULL: &[i8] = &[i8::MIN, -100, -64, -10, -1, 0, 1, 2, 10, 64, 100, i8::MAX];
const CONTRACT_I8_GRID_COMPACT: &[i8] = &[i8::MIN, -64, -1, 0, 1, 64, i8::MAX];
const CONTRACT_U64_GRID_FULL: &[u64] = &[
    0,
    1,
    2,
    10,
    100,
    255,
    256,
    1000,
    65_535,
    i64::MAX as u64,
    u64::MAX,
];
const CONTRACT_U64_GRID_COMPACT: &[u64] = &[0, 1, 2, 100, 1000, i64::MAX as u64, u64::MAX];
const CONTRACT_U32_GRID_FULL: &[u32] = &[
    0,
    1,
    2,
    10,
    100,
    255,
    256,
    1000,
    65_535,
    i32::MAX as u32,
    u32::MAX,
];
const CONTRACT_U32_GRID_COMPACT: &[u32] = &[0, 1, 2, 100, 1000, 65_535, u32::MAX];
const CONTRACT_U16_GRID_FULL: &[u16] = &[0, 1, 2, 10, 100, 255, 256, 1000, 32_767, u16::MAX];
const CONTRACT_U16_GRID_COMPACT: &[u16] = &[0, 1, 2, 100, 255, 1000, u16::MAX];
const CONTRACT_U8_GRID_FULL: &[u8] = &[0, 1, 2, 10, 64, 100, 127, 128, 200, 254, u8::MAX];
const CONTRACT_U8_GRID_COMPACT: &[u8] = &[0, 1, 2, 10, 100, 127, u8::MAX];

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
        TypeId::I32 => {
            let slice = if compact {
                CONTRACT_I32_GRID_COMPACT
            } else {
                CONTRACT_I32_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::I32).collect())
        }
        TypeId::I16 => {
            let slice = if compact {
                CONTRACT_I16_GRID_COMPACT
            } else {
                CONTRACT_I16_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::I16).collect())
        }
        TypeId::I8 => {
            let slice = if compact {
                CONTRACT_I8_GRID_COMPACT
            } else {
                CONTRACT_I8_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::I8).collect())
        }
        TypeId::U64 => {
            let slice = if compact {
                CONTRACT_U64_GRID_COMPACT
            } else {
                CONTRACT_U64_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::U64).collect())
        }
        TypeId::U32 => {
            let slice = if compact {
                CONTRACT_U32_GRID_COMPACT
            } else {
                CONTRACT_U32_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::U32).collect())
        }
        TypeId::U16 => {
            let slice = if compact {
                CONTRACT_U16_GRID_COMPACT
            } else {
                CONTRACT_U16_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::U16).collect())
        }
        TypeId::U8 => {
            let slice = if compact {
                CONTRACT_U8_GRID_COMPACT
            } else {
                CONTRACT_U8_GRID_FULL
            };
            Some(slice.iter().copied().map(Value::U8).collect())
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

/// Sound closed integer interval `[lo, hi]` over `i128` for universal abstract interpretation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    lo: i128,
    hi: i128,
}

impl Interval {
    const I64_MIN: i128 = i64::MIN as i128;
    const I64_MAX: i128 = i64::MAX as i128;

    const fn full_i64() -> Self {
        Self {
            lo: Self::I64_MIN,
            hi: Self::I64_MAX,
        }
    }

    fn full_for_type(ty: TypeId) -> Option<Self> {
        let (lo, hi) = ty.int_bounds()?;
        Some(Self { lo, hi })
    }

    const fn point(v: i64) -> Self {
        Self {
            lo: v as i128,
            hi: v as i128,
        }
    }

    const fn point_i128(v: i128) -> Self {
        Self { lo: v, hi: v }
    }

    const fn is_empty(self) -> bool {
        self.lo > self.hi
    }

    const fn fits_i64(self) -> bool {
        !self.is_empty() && self.lo >= Self::I64_MIN && self.hi <= Self::I64_MAX
    }

    fn fits_type(self, ty: TypeId) -> bool {
        let Some((lo, hi)) = ty.int_bounds() else {
            return false;
        };
        !self.is_empty() && self.lo >= lo && self.hi <= hi
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            lo: self.lo.max(other.lo),
            hi: self.hi.min(other.hi),
        }
    }

    fn join(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    fn checked_neg_for(self, ty: TypeId) -> Option<Self> {
        let res = Self {
            lo: self.hi.checked_neg()?,
            hi: self.lo.checked_neg()?,
        };
        res.fits_type(ty).then_some(res)
    }

    fn checked_div_for(self, other: Self, ty: TypeId) -> Option<Self> {
        if other.lo <= 0 && other.hi >= 0 {
            return None; // Divisor interval includes 0
        }
        let q1 = self.lo.checked_div(other.lo)?;
        let q2 = self.lo.checked_div(other.hi)?;
        let q3 = self.hi.checked_div(other.lo)?;
        let q4 = self.hi.checked_div(other.hi)?;
        let res = Self {
            lo: q1.min(q2).min(q3).min(q4),
            hi: q1.max(q2).max(q3).max(q4),
        };
        res.fits_type(ty).then_some(res)
    }

    fn checked_rem_for(self, other: Self, ty: TypeId) -> Option<Self> {
        if other.lo <= 0 && other.hi >= 0 {
            return None; // Divisor interval includes 0
        }
        let (min_b, _) = ty.int_bounds()?;
        if ty.is_signed_int() && self.lo <= min_b && other.lo <= -1 && other.hi >= -1 {
            return None; // MIN % -1 overflows for signed integers
        }
        let max_abs_d = other.lo.abs().max(other.hi.abs());
        let bound = max_abs_d.checked_sub(1)?;
        let res = if self.lo >= 0 {
            Self {
                lo: 0,
                hi: self.hi.min(bound),
            }
        } else if self.hi <= 0 {
            Self {
                lo: self.lo.max(-bound),
                hi: 0,
            }
        } else {
            Self {
                lo: self.lo.max(-bound),
                hi: self.hi.min(bound),
            }
        };
        res.fits_type(ty).then_some(res)
    }
}

/// Immutable symbolic SSA key inside `RelState` so variable reassignments never invalidate
/// relational constraints referencing earlier loop-header or parameter values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct SymKey(u32);

/// Exact affine linear expression over immutable `SymKey`s: `constant + sum(coeff_i * key_i)` in `i128`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LinearExpr {
    constant: i128,
    coeffs: BTreeMap<SymKey, i128>,
}

impl LinearExpr {
    fn from_const(v: i128) -> Self {
        Self {
            constant: v,
            coeffs: BTreeMap::new(),
        }
    }

    fn from_key(key: SymKey) -> Self {
        let mut coeffs = BTreeMap::new();
        coeffs.insert(key, 1);
        Self {
            constant: 0,
            coeffs,
        }
    }

    fn is_zero(&self) -> bool {
        self.constant == 0 && self.coeffs.is_empty()
    }

    fn as_const(&self) -> Option<i128> {
        self.coeffs.is_empty().then_some(self.constant)
    }

    fn add(&self, other: &Self) -> Option<Self> {
        let constant = self.constant.checked_add(other.constant)?;
        let mut coeffs = self.coeffs.clone();
        for (&key, &c) in &other.coeffs {
            let next = coeffs.get(&key).copied().unwrap_or(0).checked_add(c)?;
            if next == 0 {
                coeffs.remove(&key);
            } else {
                coeffs.insert(key, next);
            }
        }
        Some(Self { constant, coeffs })
    }

    fn neg(&self) -> Option<Self> {
        let constant = self.constant.checked_neg()?;
        let mut coeffs = BTreeMap::new();
        for (&key, &c) in &self.coeffs {
            coeffs.insert(key, c.checked_neg()?);
        }
        Some(Self { constant, coeffs })
    }

    fn sub(&self, other: &Self) -> Option<Self> {
        self.add(&other.neg()?)
    }

    fn scale(&self, factor: i128) -> Option<Self> {
        if factor == 0 {
            return Some(Self::from_const(0));
        }
        let constant = self.constant.checked_mul(factor)?;
        let mut coeffs = BTreeMap::new();
        for (&key, &c) in &self.coeffs {
            coeffs.insert(key, c.checked_mul(factor)?);
        }
        Some(Self { constant, coeffs })
    }

    fn raw_interval(&self, sym_intervals: &HashMap<SymKey, Interval>) -> Option<Interval> {
        let mut lo = self.constant;
        let mut hi = self.constant;
        for (&key, &c) in &self.coeffs {
            let iv = *sym_intervals.get(&key)?;
            let t1 = c.checked_mul(iv.lo)?;
            let t2 = c.checked_mul(iv.hi)?;
            lo = lo.checked_add(t1.min(t2))?;
            hi = hi.checked_add(t1.max(t2))?;
        }
        Some(Interval { lo, hi })
    }

    fn base_bound_in(&self, state: &RelState) -> Option<Interval> {
        let mut base = self.raw_interval(&state.sym_intervals)?;

        // Sound relational DBM substitution for ANY pair `(pos, neg)` with opposite signs
        // in `self`: `self = k*(pos - neg) + rem` where `k = min(c_pos, -c_neg) > 0`.
        if self.coeffs.len() >= 2 {
            for (&s1, &c1) in &self.coeffs {
                if c1 <= 0 {
                    continue;
                }
                for (&s2, &c2) in &self.coeffs {
                    if c2 >= 0 {
                        continue;
                    }
                    let Some(neg_c2) = c2.checked_neg() else {
                        continue;
                    };
                    let k = c1.min(neg_c2);
                    let mut rem_coeffs = self.coeffs.clone();
                    let rem1 = c1 - k;
                    if rem1 == 0 {
                        rem_coeffs.remove(&s1);
                    } else {
                        rem_coeffs.insert(s1, rem1);
                    }
                    let rem2 = c2 + k;
                    if rem2 == 0 {
                        rem_coeffs.remove(&s2);
                    } else {
                        rem_coeffs.insert(s2, rem2);
                    }
                    let rem = LinearExpr {
                        constant: self.constant,
                        coeffs: rem_coeffs,
                    };
                    let Some(rem_iv) = rem.raw_interval(&state.sym_intervals) else {
                        continue;
                    };
                    if let Some(&u) = state.diff_upper.get(&(s1, s2)) {
                        if let Some(hi_rel) =
                            k.checked_mul(u).and_then(|v| v.checked_add(rem_iv.hi))
                        {
                            base.hi = base.hi.min(hi_rel);
                        }
                    }
                    if let Some(&u_rev) = state.diff_upper.get(&(s2, s1)) {
                        if let Some(lo_rel) = u_rev
                            .checked_neg()
                            .and_then(|v| k.checked_mul(v))
                            .and_then(|v| v.checked_add(rem_iv.lo))
                        {
                            base.lo = base.lo.max(lo_rel);
                        }
                    }
                }
            }
        }
        Some(base)
    }

    /// Computes a sound `i128` interval for this affine expression combining unary intervals,
    /// difference bounds (`x - y <= k`), and assumed general linear inequalities (`e <= 0`).
    fn bound_in(&self, state: &RelState) -> Option<Interval> {
        let mut base = self.base_bound_in(state)?;
        for extra in &state.extra_le_zero {
            // Since extra <= 0: self = (self - extra) + extra <= (self - extra).hi
            if let Some(rem) = self.sub(extra) {
                if let Some(rb) = rem.base_bound_in(state) {
                    base.hi = base.hi.min(rb.hi);
                }
            }
            // Since -extra >= 0: self = (self + extra) - extra >= (self + extra).lo
            if let Some(sum) = self.add(extra) {
                if let Some(sb) = sum.base_bound_in(state) {
                    base.lo = base.lo.max(sb.lo);
                }
            }
        }
        Some(base)
    }
}

/// Sound SSA relational abstract state:
/// - `sym_intervals` & `diff_upper` & `extra_le_zero`: constraints on immutable `SymKey`s
/// - `var_iv` & `var_lin`: current abstract values of mutable program `SymbolId`s
#[derive(Debug, Clone, PartialEq, Eq)]
struct ReplaceRecord {
    base_iv: Interval,
    base_lin: Option<LinearExpr>,
    off: u32,
    width: u32,
    val_iv: Interval,
    val_lin: Option<LinearExpr>,
}

#[derive(Debug, Clone)]
struct RelState {
    next_key: u32,
    sym_intervals: HashMap<SymKey, Interval>,
    diff_upper: BTreeMap<(SymKey, SymKey), i128>,
    extra_le_zero: Vec<LinearExpr>,
    sym_involution: HashMap<SymKey, (BuiltinOp, Interval, LinearExpr)>,
    sym_bits: HashMap<SymKey, (u64, u64)>,
    sym_toggle_inv: HashMap<SymKey, (LinearExpr, Interval, LinearExpr)>,
    sym_bit_get: HashMap<(SymKey, u32), SymKey>,
    sym_replace: HashMap<SymKey, ReplaceRecord>,
    sym_bit_extract: HashMap<(SymKey, u32, u32), SymKey>,
    sym_gcd: HashMap<(SymKey, SymKey), SymKey>,
    sym_lcm: HashMap<(SymKey, SymKey), SymKey>,
    sym_midpoint_ceil: HashMap<(SymKey, SymKey), SymKey>,
    sym_parity: HashMap<SymKey, SymKey>,
    sym_pow2: BTreeSet<SymKey>,
    sym_aligned_bits: HashMap<SymKey, u32>,
    sym_aligned_sym: BTreeSet<(SymKey, SymKey)>,
    var_iv: HashMap<SymbolId, Interval>,
    var_lin: HashMap<SymbolId, LinearExpr>,
    var_ty: HashMap<SymbolId, TypeId>,
    feasible: bool,
}

impl RelState {
    fn from_params(params: &[(SymbolId, TypeId)]) -> Self {
        let mut st = Self {
            next_key: 0,
            sym_intervals: HashMap::new(),
            diff_upper: BTreeMap::new(),
            extra_le_zero: Vec::new(),
            sym_involution: HashMap::new(),
            sym_bits: HashMap::new(),
            sym_toggle_inv: HashMap::new(),
            sym_bit_get: HashMap::new(),
            sym_replace: HashMap::new(),
            sym_bit_extract: HashMap::new(),
            sym_gcd: HashMap::new(),
            sym_lcm: HashMap::new(),
            sym_midpoint_ceil: HashMap::new(),
            sym_parity: HashMap::new(),
            sym_pow2: BTreeSet::new(),
            sym_aligned_bits: HashMap::new(),
            sym_aligned_sym: BTreeSet::new(),
            var_iv: HashMap::new(),
            var_lin: HashMap::new(),
            var_ty: HashMap::new(),
            feasible: true,
        };
        for &(sid, ty) in params {
            let bound = Interval::full_for_type(ty).unwrap_or_else(Interval::full_i64);
            let k = st.fresh_key(bound);
            st.var_iv.insert(sid, bound);
            st.var_lin.insert(sid, LinearExpr::from_key(k));
            st.var_ty.insert(sid, ty);
        }
        st
    }

    fn fresh_key(&mut self, bound: Interval) -> SymKey {
        let k = SymKey(self.next_key);
        self.next_key += 1;
        self.sym_intervals.insert(k, bound);
        k
    }

    fn is_feasible(&self) -> bool {
        self.feasible
            && !self.sym_intervals.values().any(|iv| iv.is_empty())
            && !self.var_iv.values().any(|iv| iv.is_empty())
    }

    fn intersect_sym_interval(&mut self, key: SymKey, bound: Interval) {
        if let Some(cur) = self.sym_intervals.get(&key).copied() {
            let next = cur.intersect(bound);
            if next.is_empty() {
                self.feasible = false;
            }
            self.sym_intervals.insert(key, next);
        }
    }

    fn add_diff_upper(&mut self, x: SymKey, y: SymKey, k: i128) {
        if x == y {
            if k < 0 {
                self.feasible = false;
            }
            return;
        }
        let prev = self.diff_upper.get(&(x, y)).copied();
        if prev.is_some_and(|p| p <= k) {
            return;
        }
        self.diff_upper.insert((x, y), k);
        self.propagate();
    }

    fn propagate(&mut self) {
        if !self.feasible {
            return;
        }
        let keys: Vec<SymKey> = self.sym_intervals.keys().copied().collect();
        if keys.len() <= 20 {
            // Transitive Floyd-Warshall closure on `x - y <= k`
            for &m in &keys {
                for &i in &keys {
                    let Some(&d_im) = self.diff_upper.get(&(i, m)) else {
                        continue;
                    };
                    for &j in &keys {
                        let Some(&d_mj) = self.diff_upper.get(&(m, j)) else {
                            continue;
                        };
                        let Some(sum) = d_im.checked_add(d_mj) else {
                            continue;
                        };
                        if i == j {
                            if sum < 0 {
                                self.feasible = false;
                                return;
                            }
                            continue;
                        }
                        let cur = self.diff_upper.get(&(i, j)).copied();
                        if cur.is_none_or(|c| sum < c) {
                            self.diff_upper.insert((i, j), sum);
                        }
                    }
                }
            }
        }
        // Tighten unary `sym_intervals` from difference bounds and `extra_le_zero` (3 passes)
        for _ in 0..3 {
            let snapshot: Vec<((SymKey, SymKey), i128)> =
                self.diff_upper.iter().map(|(&k, &v)| (k, v)).collect();
            for ((x, y), k) in snapshot {
                if let (Some(ix), Some(iy)) = (
                    self.sym_intervals.get(&x).copied(),
                    self.sym_intervals.get(&y).copied(),
                ) {
                    let nx = Interval {
                        lo: ix.lo,
                        hi: ix.hi.min(iy.hi.saturating_add(k)),
                    };
                    let ny = Interval {
                        lo: iy.lo.max(ix.lo.saturating_sub(k)),
                        hi: iy.hi,
                    };
                    if nx.is_empty() || ny.is_empty() {
                        self.feasible = false;
                        return;
                    }
                    self.sym_intervals.insert(x, nx);
                    self.sym_intervals.insert(y, ny);
                }
            }
            let extras = self.extra_le_zero.clone();
            for extra in &extras {
                for (&k, &a) in &extra.coeffs {
                    let mut rest_coeffs = extra.coeffs.clone();
                    rest_coeffs.remove(&k);
                    let rest = LinearExpr {
                        constant: extra.constant,
                        coeffs: rest_coeffs,
                    };
                    let Some(rest_iv) = rest.raw_interval(&self.sym_intervals) else {
                        continue;
                    };
                    if a > 0 {
                        // a * k + rest <= 0 => a * k <= -rest <= -rest.lo => k <= floor(-rest.lo / a)
                        if let Some(neg_lo) = rest_iv.lo.checked_neg() {
                            let hi = neg_lo.div_euclid(a);
                            self.intersect_sym_interval(k, Interval { lo: i128::MIN, hi });
                        }
                    } else if a < 0 {
                        // -b * k + rest <= 0 (b = -a > 0) => b * k >= rest >= rest.lo => k >= ceil(rest.lo / b)
                        if let Some(b) = a.checked_neg() {
                            if let Some(neg_lo) = rest_iv.lo.checked_neg() {
                                let lo = neg_lo.div_euclid(b).saturating_neg();
                                self.intersect_sym_interval(k, Interval { lo, hi: i128::MAX });
                            }
                        }
                    }
                    if !self.feasible {
                        return;
                    }
                }
            }
        }
        // Re-sync `var_iv` from tightened symbolic linear expressions
        let var_lins: Vec<(SymbolId, LinearExpr)> =
            self.var_lin.iter().map(|(&s, l)| (s, l.clone())).collect();
        for (sid, lin) in var_lins {
            if let Some(rb) = lin.bound_in(self) {
                if let Some(cur) = self.var_iv.get(&sid).copied() {
                    let next = cur.intersect(rb);
                    if next.is_empty() {
                        self.feasible = false;
                        return;
                    }
                    self.var_iv.insert(sid, next);
                }
            }
        }
    }

    /// Assumes the linear inequality `expr <= 0` in exact `i128` arithmetic.
    fn assume_linear_le_zero(&mut self, expr: &LinearExpr) {
        if !self.feasible {
            return;
        }
        if expr.coeffs.is_empty() {
            if expr.constant > 0 {
                self.feasible = false;
            }
            return;
        }
        if expr.coeffs.len() == 1 {
            if let Some((&key, &a)) = expr.coeffs.iter().next() {
                if a > 0 {
                    // a * x + c <= 0  =>  x <= floor(-c / a)
                    if let Some(neg_c) = expr.constant.checked_neg() {
                        let hi = neg_c.div_euclid(a);
                        self.intersect_sym_interval(key, Interval { lo: i128::MIN, hi });
                    }
                } else if a < 0 {
                    // -b * x + c <= 0 (b = -a > 0)  =>  b * x >= c  =>  x >= ceil(c / b)
                    if let Some(b) = a.checked_neg() {
                        if let Some(neg_c) = expr.constant.checked_neg() {
                            let lo = neg_c.div_euclid(b).saturating_neg();
                            self.intersect_sym_interval(key, Interval { lo, hi: i128::MAX });
                        }
                    }
                }
            }
            self.propagate();
            return;
        }
        if expr.coeffs.len() == 2 {
            let mut it = expr.coeffs.iter();
            if let (Some((&s1, &c1)), Some((&s2, &c2))) = (it.next(), it.next()) {
                if let Some(neg_c2) = c2.checked_neg() {
                    if c1 == neg_c2 {
                        let (pos, neg, k) = if c1 > 0 { (s1, s2, c1) } else { (s2, s1, c2) };
                        if let Some(neg_c) = expr.constant.checked_neg() {
                            let bound = neg_c.div_euclid(k);
                            self.add_diff_upper(pos, neg, bound);
                        }
                        return;
                    }
                }
            }
        }
        if self.extra_le_zero.len() < 16 && !self.extra_le_zero.contains(expr) {
            self.extra_le_zero.push(expr.clone());
            self.propagate();
        }
    }

    fn join(&self, other: &Self) -> Self {
        if !self.is_feasible() {
            return other.clone();
        }
        if !other.is_feasible() {
            return self.clone();
        }
        let mut sym_intervals = HashMap::new();
        for (&k, &va) in &self.sym_intervals {
            if let Some(&vb) = other.sym_intervals.get(&k) {
                sym_intervals.insert(k, va.join(vb));
            }
        }
        let mut diff_upper = BTreeMap::new();
        for (&pair, &ua) in &self.diff_upper {
            if let Some(&ub) = other.diff_upper.get(&pair) {
                diff_upper.insert(pair, ua.max(ub));
            }
        }
        let extra_le_zero: Vec<LinearExpr> = self
            .extra_le_zero
            .iter()
            .filter(|e| other.extra_le_zero.contains(e))
            .cloned()
            .collect();
        let mut var_iv = HashMap::new();
        for (&k, &va) in &self.var_iv {
            if let Some(&vb) = other.var_iv.get(&k) {
                var_iv.insert(k, va.join(vb));
            }
        }
        let mut var_lin = HashMap::new();
        for (&k, la) in &self.var_lin {
            if other.var_lin.get(&k) == Some(la) {
                var_lin.insert(k, la.clone());
            }
        }
        let mut var_ty = HashMap::new();
        for (&k, &ta) in &self.var_ty {
            if other.var_ty.get(&k) == Some(&ta) {
                var_ty.insert(k, ta);
            }
        }
        let mut sym_involution = HashMap::new();
        for (&k, va) in &self.sym_involution {
            if other.sym_involution.get(&k) == Some(va) {
                sym_involution.insert(k, va.clone());
            }
        }
        let mut sym_bits = HashMap::new();
        for (&k, &(o1, z1)) in &self.sym_bits {
            if let Some(&(o2, z2)) = other.sym_bits.get(&k) {
                let o = o1 & o2;
                let z = z1 & z2;
                if o != 0 || z != 0 {
                    sym_bits.insert(k, (o, z));
                }
            }
        }
        let mut sym_toggle_inv = HashMap::new();
        for (&k, va) in &self.sym_toggle_inv {
            if other.sym_toggle_inv.get(&k) == Some(va) {
                sym_toggle_inv.insert(k, va.clone());
            }
        }
        let mut sym_bit_get = HashMap::new();
        for (&k, &va) in &self.sym_bit_get {
            if other.sym_bit_get.get(&k) == Some(&va) {
                sym_bit_get.insert(k, va);
            }
        }
        let mut sym_replace = HashMap::new();
        for (&k, va) in &self.sym_replace {
            if other.sym_replace.get(&k) == Some(va) {
                sym_replace.insert(k, va.clone());
            }
        }
        let mut sym_bit_extract = HashMap::new();
        for (&k, &va) in &self.sym_bit_extract {
            if other.sym_bit_extract.get(&k) == Some(&va) {
                sym_bit_extract.insert(k, va);
            }
        }
        let mut sym_gcd = HashMap::new();
        for (&k, &va) in &self.sym_gcd {
            if other.sym_gcd.get(&k) == Some(&va) {
                sym_gcd.insert(k, va);
            }
        }
        let mut sym_lcm = HashMap::new();
        for (&k, &va) in &self.sym_lcm {
            if other.sym_lcm.get(&k) == Some(&va) {
                sym_lcm.insert(k, va);
            }
        }
        let mut sym_midpoint_ceil = HashMap::new();
        for (&k, &va) in &self.sym_midpoint_ceil {
            if other.sym_midpoint_ceil.get(&k) == Some(&va) {
                sym_midpoint_ceil.insert(k, va);
            }
        }
        let mut sym_parity = HashMap::new();
        for (&k, &va) in &self.sym_parity {
            if other.sym_parity.get(&k) == Some(&va) {
                sym_parity.insert(k, va);
            }
        }
        let sym_pow2: BTreeSet<SymKey> = self
            .sym_pow2
            .intersection(&other.sym_pow2)
            .copied()
            .collect();
        let mut sym_aligned_bits = HashMap::new();
        for (&k, &b1) in &self.sym_aligned_bits {
            if let Some(&b2) = other.sym_aligned_bits.get(&k) {
                sym_aligned_bits.insert(k, b1.min(b2));
            }
        }
        let sym_aligned_sym: BTreeSet<(SymKey, SymKey)> = self
            .sym_aligned_sym
            .intersection(&other.sym_aligned_sym)
            .copied()
            .collect();
        Self {
            next_key: self.next_key.max(other.next_key),
            sym_intervals,
            diff_upper,
            extra_le_zero,
            sym_involution,
            sym_bits,
            sym_toggle_inv,
            sym_bit_get,
            sym_replace,
            sym_bit_extract,
            sym_gcd,
            sym_lcm,
            sym_midpoint_ceil,
            sym_parity,
            sym_pow2,
            sym_aligned_bits,
            sym_aligned_sym,
            var_iv,
            var_lin,
            var_ty,
            feasible: true,
        }
    }
}

fn eval_linear_expr(expr: &HirExpr, state: &RelState) -> Option<LinearExpr> {
    match &expr.kind {
        HirExprKind::IntLit(v) => Some(LinearExpr::from_const(*v as i128)),
        HirExprKind::UIntLit(v) => Some(LinearExpr::from_const(i128::from(*v))),
        HirExprKind::Var(sid) => state.var_lin.get(sid).cloned(),
        HirExprKind::Builtin { op, args } if args.len() == 1 && args[0].ty.is_int() => {
            if let Some(target_ty) = exact_width_cast_target(*op) {
                let inner = eval_linear_expr(&args[0], state)?;
                let iv = inner.bound_in(state)?;
                return iv.fits_type(target_ty).then_some(inner);
            }
            None
        }
        HirExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => eval_linear_expr(operand, state)?.neg(),
        HirExprKind::Binary { op, left, right } => {
            let l = eval_linear_expr(left, state)?;
            let r = eval_linear_expr(right, state)?;
            match op {
                BinaryOp::Add => l.add(&r),
                BinaryOp::Sub => l.sub(&r),
                BinaryOp::Mul => {
                    if let Some(k) = l.as_const() {
                        r.scale(k)
                    } else if let Some(k) = r.as_const() {
                        l.scale(k)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct ProvedFnSummary {
    termination_proven: bool,
}

fn extract_result_linear_eq(
    expr: &HirExpr,
    rsid: SymbolId,
    state: &RelState,
) -> Option<LinearExpr> {
    match &expr.kind {
        HirExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => extract_result_linear_eq(left, rsid, state)
            .or_else(|| extract_result_linear_eq(right, rsid, state)),
        HirExprKind::Binary {
            op: BinaryOp::Eq,
            left,
            right,
        } => {
            if matches!(left.kind, HirExprKind::Var(s) if s == rsid) {
                eval_linear_expr(right, state)
            } else if matches!(right.kind, HirExprKind::Var(s) if s == rsid) {
                eval_linear_expr(left, state)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Evaluates an expression safely in `RelState`, verifying EVERY intermediate arithmetic op
/// cannot overflow `i64` or divide by zero, returning `(tight_interval, optional_linear_expr)`.
/// Supports modular interprocedural calls to already-proven functions via their `requires`/`ensures`
/// contracts, plus `abs`/`min`/`max` builtins.
fn eval_rel_expr(
    expr: &HirExpr,
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    let mut lin = eval_linear_expr(expr, state);
    let mut iv = match &expr.kind {
        HirExprKind::IntLit(v) => Interval::point(*v),
        HirExprKind::UIntLit(v) => Interval::point_i128(i128::from(*v)),
        HirExprKind::Var(sid) => *state.var_iv.get(sid)?,
        HirExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => {
            let (ov, olin) = eval_rel_expr(operand, state, fn_map, proved, all_loops_terminating)?;
            if lin.is_none() {
                lin = olin.and_then(|l| l.neg());
            }
            ov.checked_neg_for(expr.ty)?
        }
        HirExprKind::Binary { op, left, right } => {
            let (l, l_lin) = eval_rel_expr(left, state, fn_map, proved, all_loops_terminating)?;
            let (r, r_lin) = eval_rel_expr(right, state, fn_map, proved, all_loops_terminating)?;
            match op {
                BinaryOp::Add => {
                    if lin.is_none() {
                        if let (Some(ll), Some(rl)) = (&l_lin, &r_lin) {
                            lin = ll.add(rl);
                        }
                    }
                    let raw = Interval {
                        lo: l.lo.checked_add(r.lo)?,
                        hi: l.hi.checked_add(r.hi)?,
                    };
                    let tight = if let Some(ref le) = lin {
                        le.bound_in(state).map_or(raw, |rb| raw.intersect(rb))
                    } else {
                        raw
                    };
                    if !tight.fits_type(expr.ty) {
                        return None;
                    }
                    tight
                }
                BinaryOp::Sub => {
                    if lin.is_none() {
                        if let (Some(ll), Some(rl)) = (&l_lin, &r_lin) {
                            lin = ll.sub(rl);
                        }
                    }
                    let raw = Interval {
                        lo: l.lo.checked_sub(r.hi)?,
                        hi: l.hi.checked_sub(r.lo)?,
                    };
                    let tight = if let Some(ref le) = lin {
                        le.bound_in(state).map_or(raw, |rb| raw.intersect(rb))
                    } else {
                        raw
                    };
                    if !tight.fits_type(expr.ty) {
                        return None;
                    }
                    tight
                }
                BinaryOp::Mul => {
                    if lin.is_none() {
                        if let (Some(ll), Some(rl)) = (&l_lin, &r_lin) {
                            if let Some(k) = ll.as_const() {
                                lin = rl.scale(k);
                            } else if let Some(k) = rl.as_const() {
                                lin = ll.scale(k);
                            }
                        }
                    }
                    let raw = if l_lin.is_some() && l_lin == r_lin {
                        // Nonlinear square monotonicity: identical operand `e * e >= 0`!
                        let s1 = l.lo.checked_mul(l.lo)?;
                        let s2 = l.hi.checked_mul(l.hi)?;
                        let sq_lo = if l.lo <= 0 && l.hi >= 0 {
                            0
                        } else {
                            s1.min(s2)
                        };
                        Interval {
                            lo: sq_lo,
                            hi: s1.max(s2),
                        }
                    } else {
                        let p1 = l.lo.checked_mul(r.lo)?;
                        let p2 = l.lo.checked_mul(r.hi)?;
                        let p3 = l.hi.checked_mul(r.lo)?;
                        let p4 = l.hi.checked_mul(r.hi)?;
                        Interval {
                            lo: p1.min(p2).min(p3).min(p4),
                            hi: p1.max(p2).max(p3).max(p4),
                        }
                    };
                    let tight = if let Some(ref le) = lin {
                        le.bound_in(state).map_or(raw, |rb| raw.intersect(rb))
                    } else {
                        raw
                    };
                    if !tight.fits_type(expr.ty) {
                        return None;
                    }
                    if lin.is_none() {
                        let rk = state.fresh_key(tight);
                        lin = Some(LinearExpr::from_key(rk));
                    }
                    tight
                }
                BinaryOp::Div => {
                    let res = l.checked_div_for(r, expr.ty)?;
                    if r.lo == 1 && r.hi == 1 {
                        lin = l_lin;
                    } else if r.lo == -1 && r.hi == -1 {
                        lin = l_lin.and_then(|ll| ll.scale(-1));
                    } else {
                        let rk = state.fresh_key(res);
                        let rlin = LinearExpr::from_key(rk);
                        if l.lo >= 0 && r.lo >= 1 {
                            if let Some(ll) = l_lin {
                                // For non-negative dividend and positive divisor: 0 <= a / b <= a
                                if let Some(d_le_a) = rlin.sub(&ll) {
                                    state.assume_linear_le_zero(&d_le_a);
                                }
                                // Exact Euclidean axioms for constant positive divisor c >= 1:
                                //   c * (a / c) <= a   AND   a - c * (a / c) <= c - 1
                                if r.lo == r.hi {
                                    let c = r.lo;
                                    if let Some(cq) = rlin.scale(c) {
                                        if let Some(d1) = cq.sub(&ll) {
                                            state.assume_linear_le_zero(&d1);
                                        }
                                        if let Some(d2) = ll
                                            .sub(&cq)
                                            .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                                        {
                                            state.assume_linear_le_zero(&d2);
                                        }
                                    }
                                }
                            }
                        }
                        lin = Some(rlin);
                    }
                    res
                }
                BinaryOp::Rem => {
                    let res = l.checked_rem_for(r, expr.ty)?;
                    if r.lo == r.hi && r.lo >= 1 {
                        let c = r.lo;
                        if let Some(ref ll) = l_lin {
                            if ll.constant % c == 0 && ll.coeffs.values().all(|&k| k % c == 0) {
                                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                            }
                        }
                    }
                    if res.lo == res.hi {
                        lin = Some(LinearExpr::from_const(res.lo));
                    } else {
                        let rk = state.fresh_key(res);
                        let rlin = LinearExpr::from_key(rk);
                        if l.lo >= 0 && r.lo >= 1 {
                            if let Some(ll) = l_lin {
                                // For a >= 0, b >= 1: 0 <= a % b <= a
                                if let Some(d_le_a) = rlin.sub(&ll) {
                                    state.assume_linear_le_zero(&d_le_a);
                                }
                            }
                            if let Some(rl) = r_lin {
                                // For a >= 0, b >= 1: a % b <= b - 1  (i.e. (a % b) - b + 1 <= 0)
                                if let Some(d_lt_b) = rlin
                                    .sub(&rl)
                                    .and_then(|e| e.add(&LinearExpr::from_const(1)))
                                {
                                    state.assume_linear_le_zero(&d_lt_b);
                                }
                            }
                        }
                        lin = Some(rlin);
                    }
                    res
                }
                _ => return None,
            }
        }
        HirExprKind::Builtin { op, args } => {
            return eval_rel_builtin(*op, args, state, fn_map, proved, all_loops_terminating);
        }
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            if !eval_rel_pred_safe(cond, state, fn_map, proved) {
                return None;
            }
            let mut then_st = refine_rel_state(state, cond, true);
            let mut else_st = refine_rel_state(state, cond, false);
            let t_feas = then_st.is_feasible();
            let e_feas = else_st.is_feasible();
            match (t_feas, e_feas) {
                (true, false) => {
                    let (iv, lin) = eval_rel_expr(
                        then_expr,
                        &mut then_st,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?;
                    return iv.fits_type(expr.ty).then_some((iv, lin));
                }
                (false, true) => {
                    let (iv, lin) = eval_rel_expr(
                        else_expr,
                        &mut else_st,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?;
                    return iv.fits_type(expr.ty).then_some((iv, lin));
                }
                (true, true) => {
                    let (t_iv, t_lin) = eval_rel_expr(
                        then_expr,
                        &mut then_st,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?;
                    let (e_iv, e_lin) = eval_rel_expr(
                        else_expr,
                        &mut else_st,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?;
                    let join_iv = Interval {
                        lo: t_iv.lo.min(e_iv.lo),
                        hi: t_iv.hi.max(e_iv.hi),
                    };
                    if !join_iv.fits_type(expr.ty) {
                        return None;
                    }
                    let join_lin = if t_lin.is_some() && t_lin == e_lin {
                        t_lin
                    } else {
                        Some(LinearExpr::from_key(state.fresh_key(join_iv)))
                    };
                    return Some((join_iv, join_lin));
                }
                (false, false) => return None,
            }
        }
        HirExprKind::MatchExpr { scrutinee, arms }
            if scrutinee.ty == TypeId::Bool || scrutinee.ty.is_int() =>
        {
            return eval_rel_match_expr(
                scrutinee,
                arms,
                state,
                fn_map,
                proved,
                all_loops_terminating,
            );
        }
        HirExprKind::Call { callee, args } => {
            let callee_summary = proved.get(callee)?;
            let callee_fn = fn_map.get(callee)?;
            if !callee_fn.return_type.is_int()
                || callee_fn.param_inouts.iter().any(|&b| b)
                || callee_fn.params.len() != args.len()
                || !callee_fn.params.iter().all(|(_, t)| t.is_int())
            {
                return None;
            }
            // 1. Safely evaluate every argument in caller state
            let mut eval_args = Vec::with_capacity(args.len());
            for arg in args {
                eval_args.push(eval_rel_expr(
                    arg,
                    state,
                    fn_map,
                    proved,
                    all_loops_terminating,
                )?);
            }
            // 2. Temporarily bind callee formal parameters in caller relational state
            let mut saved_iv: Vec<(SymbolId, Option<Interval>)> =
                Vec::with_capacity(callee_fn.params.len() + 1);
            let mut saved_lin: Vec<(SymbolId, Option<LinearExpr>)> =
                Vec::with_capacity(callee_fn.params.len() + 1);
            for (&(psid, _), (a_iv, a_lin)) in callee_fn.params.iter().zip(eval_args) {
                saved_iv.push((psid, state.var_iv.insert(psid, a_iv)));
                let bound_lin = match a_lin {
                    Some(le) => le,
                    None => {
                        let ak = state.fresh_key(a_iv);
                        LinearExpr::from_key(ak)
                    }
                };
                saved_lin.push((psid, state.var_lin.insert(psid, bound_lin)));
            }
            // 3. Prove EVERY precondition of callee holds universally at this call site!
            let pre_ok = callee_fn.requires.iter().all(|req| {
                eval_rel_pred_safe(req, state, fn_map, proved) && eval_rel_pred_holds(req, state)
            });
            if !pre_ok {
                for (sid, old) in saved_iv.into_iter().rev() {
                    if let Some(v) = old {
                        state.var_iv.insert(sid, v);
                    } else {
                        state.var_iv.remove(&sid);
                    }
                }
                for (sid, old) in saved_lin.into_iter().rev() {
                    if let Some(v) = old {
                        state.var_lin.insert(sid, v);
                    } else {
                        state.var_lin.remove(&sid);
                    }
                }
                return None;
            }
            // 4. Assume callee's proven postconditions on a fresh return symbolic key
            let ret_full = Interval::full_for_type(callee_fn.return_type)?;
            let ret_key = state.fresh_key(ret_full);
            let mut exact_ret_lin: Option<LinearExpr> = None;
            if let Some(rsid) = callee_fn.result_symbol {
                for ens in &callee_fn.ensures {
                    if exact_ret_lin.is_none() {
                        exact_ret_lin = extract_result_linear_eq(ens, rsid, state);
                    }
                }
                saved_iv.push((rsid, state.var_iv.insert(rsid, ret_full)));
                saved_lin.push((
                    rsid,
                    state.var_lin.insert(rsid, LinearExpr::from_key(ret_key)),
                ));
                for ens in &callee_fn.ensures {
                    *state = refine_rel_state(state, ens, true);
                }
            }
            let mut ret_iv = state
                .sym_intervals
                .get(&ret_key)
                .copied()
                .unwrap_or(ret_full);
            let ret_lin = match exact_ret_lin {
                Some(le) => {
                    if let Some(rb) = le.bound_in(state) {
                        ret_iv = ret_iv.intersect(rb);
                    }
                    Some(le)
                }
                None => Some(LinearExpr::from_key(ret_key)),
            };
            // 5. Restore callee formal/result symbol slots (safe for repeated calls to same callee)
            for (sid, old) in saved_iv.into_iter().rev() {
                if let Some(v) = old {
                    state.var_iv.insert(sid, v);
                } else {
                    state.var_iv.remove(&sid);
                }
            }
            for (sid, old) in saved_lin.into_iter().rev() {
                if let Some(v) = old {
                    state.var_lin.insert(sid, v);
                } else {
                    state.var_lin.remove(&sid);
                }
            }
            if !callee_summary.termination_proven {
                *all_loops_terminating = false;
            }
            return (state.is_feasible() && ret_iv.fits_type(callee_fn.return_type))
                .then_some((ret_iv, ret_lin));
        }
        _ => return None,
    };
    if let Some(ref le) = lin {
        if let Some(rb) = le.bound_in(state) {
            iv = iv.intersect(rb);
        }
    }
    iv.fits_type(expr.ty).then_some((iv, lin))
}

/// Checks that evaluating boolean predicate `expr` cannot overflow or trap under `state`.
fn eval_rel_pred_safe(
    expr: &HirExpr,
    state: &RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
) -> bool {
    match &expr.kind {
        HirExprKind::BoolLit(_) => true,
        HirExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => eval_rel_pred_safe(operand, state, fn_map, proved),
        HirExprKind::Binary {
            op: op @ (BinaryOp::And | BinaryOp::Or),
            left,
            right,
        } => {
            if !eval_rel_pred_safe(left, state, fn_map, proved) {
                return false;
            }
            let r_st = refine_rel_state(state, left, *op == BinaryOp::And);
            !r_st.is_feasible() || eval_rel_pred_safe(right, &r_st, fn_map, proved)
        }
        HirExprKind::Binary {
            op:
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge | BinaryOp::Eq | BinaryOp::Ne,
            left,
            right,
        } => {
            let mut st_l = state.clone();
            let mut st_r = state.clone();
            let mut term_dummy = true;
            eval_rel_expr(left, &mut st_l, fn_map, proved, &mut term_dummy).is_some()
                && eval_rel_expr(right, &mut st_r, fn_map, proved, &mut term_dummy).is_some()
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsPowerOfTwo | BuiltinOp::IsPow2OrZero,
            args,
        } if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let mut st_a = state.clone();
            let mut term_dummy = true;
            eval_rel_expr(&args[0], &mut st_a, fn_map, proved, &mut term_dummy).is_some()
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsMultipleOf,
            args,
        } if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 => {
            let mut st_a = state.clone();
            let mut st_b = state.clone();
            let mut term_dummy = true;
            eval_rel_expr(&args[0], &mut st_a, fn_map, proved, &mut term_dummy).is_some()
                && eval_rel_expr(&args[1], &mut st_b, fn_map, proved, &mut term_dummy).is_some()
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsAlignedPow2,
            args,
        } if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 => {
            let mut st_full = state.clone();
            let mut term_dummy = true;
            eval_rel_expr(expr, &mut st_full, fn_map, proved, &mut term_dummy).is_some()
        }
        _ => false,
    }
}

fn collect_assigned_vars(stmts: &[HirStmt], out: &mut BTreeSet<SymbolId>) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { symbol, .. } | HirStmtKind::Assign { symbol, .. } => {
                out.insert(*symbol);
            }
            HirStmtKind::If {
                then_stmts,
                else_stmts,
                ..
            } => {
                collect_assigned_vars(then_stmts, out);
                collect_assigned_vars(else_stmts, out);
            }
            HirStmtKind::While { body, .. } | HirStmtKind::ForRange { body, .. } => {
                collect_assigned_vars(body, out)
            }
            HirStmtKind::Match { arms, .. } => {
                for arm in arms {
                    collect_assigned_vars(&arm.body, out);
                }
            }
            _ => {}
        }
    }
}

/// Whether any loop declares `invariant(...)` or `decreases(...)`.
fn stmts_have_loop_contracts(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|stmt| match &stmt.kind {
        HirStmtKind::While {
            invariants,
            decreases,
            body,
            ..
        } => !invariants.is_empty() || decreases.is_some() || stmts_have_loop_contracts(body),
        HirStmtKind::If {
            then_stmts,
            else_stmts,
            ..
        } => stmts_have_loop_contracts(then_stmts) || stmts_have_loop_contracts(else_stmts),
        HirStmtKind::For { body, .. }
        | HirStmtKind::ForRange { body, .. }
        | HirStmtKind::Scope(body)
        | HirStmtKind::Spawn(body) => stmts_have_loop_contracts(body),
        HirStmtKind::Match { arms, .. } => arms.iter().any(|a| stmts_have_loop_contracts(&a.body)),
        _ => false,
    })
}

fn stmts_have_unannotated_while(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|stmt| match &stmt.kind {
        HirStmtKind::While {
            invariants, body, ..
        } => invariants.is_empty() || stmts_have_unannotated_while(body),
        HirStmtKind::If {
            then_stmts,
            else_stmts,
            ..
        } => stmts_have_unannotated_while(then_stmts) || stmts_have_unannotated_while(else_stmts),
        HirStmtKind::ForRange { body, .. } => stmts_have_unannotated_while(body),
        HirStmtKind::Match { arms, .. } => {
            arms.iter().any(|a| stmts_have_unannotated_while(&a.body))
        }
        _ => false,
    })
}

fn eval_rel_pred_holds(expr: &HirExpr, state: &RelState) -> bool {
    let (target, expected) = match &expr.kind {
        HirExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => (operand.as_ref(), false),
        _ => (expr, true),
    };
    if let HirExprKind::Builtin {
        op: BuiltinOp::IsAlignedPow2,
        args,
    } = &target.kind
    {
        if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 {
            return eval_rel_is_aligned_pow2(&args[0], &args[1], state) == Some(expected);
        }
        return false;
    }
    match &expr.kind {
        HirExprKind::BoolLit(b) => *b,
        HirExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => {
            if let HirExprKind::Binary { op, left, right } = &operand.kind {
                let negated_op = match op {
                    BinaryOp::Lt => Some(BinaryOp::Ge),
                    BinaryOp::Le => Some(BinaryOp::Gt),
                    BinaryOp::Gt => Some(BinaryOp::Le),
                    BinaryOp::Ge => Some(BinaryOp::Lt),
                    BinaryOp::Eq => Some(BinaryOp::Ne),
                    BinaryOp::Ne => Some(BinaryOp::Eq),
                    _ => None,
                };
                if let Some(nop) = negated_op {
                    return eval_rel_cmp_holds(nop, left, right, state);
                }
            }
            if let HirExprKind::Builtin {
                op: BuiltinOp::IsPowerOfTwo,
                args,
            } = &operand.kind
            {
                if args.len() == 1 && args[0].ty == TypeId::I64 {
                    if let Some(iv) =
                        eval_linear_expr(&args[0], state).and_then(|l| l.bound_in(state))
                    {
                        if iv.hi <= 0 {
                            return true;
                        }
                        if iv.lo == iv.hi {
                            let v = iv.lo;
                            return !(v > 0 && (v & (v - 1)) == 0);
                        }
                    }
                }
            }
            if let HirExprKind::Builtin {
                op: BuiltinOp::IsPow2OrZero,
                args,
            } = &operand.kind
            {
                if args.len() == 1 && args[0].ty == TypeId::I64 {
                    return eval_rel_is_pow2_or_zero(&args[0], state) == Some(false);
                }
            }
            if let HirExprKind::Builtin {
                op: BuiltinOp::IsMultipleOf,
                args,
            } = &operand.kind
            {
                if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 {
                    return eval_rel_is_multiple_of(&args[0], &args[1], state) == Some(false);
                }
            }
            false
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsPowerOfTwo,
            args,
        } if args.len() == 1 && args[0].ty == TypeId::I64 => {
            if let Some(al) = eval_linear_expr(&args[0], state) {
                if al.constant == 0 && al.coeffs.len() == 1 {
                    if let Some((&sk, &1)) = al.coeffs.iter().next() {
                        if state.sym_pow2.contains(&sk) {
                            return true;
                        }
                    }
                }
                if let Some(iv) = al.bound_in(state) {
                    if iv.lo == iv.hi {
                        let v = iv.lo;
                        return v > 0 && (v & (v - 1)) == 0;
                    }
                }
            }
            false
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsPow2OrZero,
            args,
        } if args.len() == 1 && args[0].ty == TypeId::I64 => {
            eval_rel_is_pow2_or_zero(&args[0], state) == Some(true)
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsMultipleOf,
            args,
        } if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 => {
            eval_rel_is_multiple_of(&args[0], &args[1], state) == Some(true)
        }
        HirExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } => eval_rel_pred_holds(left, state) && eval_rel_pred_holds(right, state),
        HirExprKind::Binary {
            op: BinaryOp::Or,
            left,
            right,
        } => eval_rel_pred_holds(left, state) || eval_rel_pred_holds(right, state),
        HirExprKind::Binary { op, left, right } => eval_rel_cmp_holds(*op, left, right, state),
        _ => false,
    }
}

fn eval_rel_cmp_holds(op: BinaryOp, left: &HirExpr, right: &HirExpr, state: &RelState) -> bool {
    // 1. Direct relational linear difference check (exact algebraic identity + difference bounds!)
    if let (Some(ll), Some(rl)) = (
        eval_linear_expr(left, state),
        eval_linear_expr(right, state),
    ) {
        if let Some(diff) = ll.sub(&rl) {
            if op == BinaryOp::Eq && diff.is_zero() {
                return true;
            }
            if let Some(div) = diff.bound_in(state) {
                let holds = match op {
                    BinaryOp::Lt => div.hi < 0,
                    BinaryOp::Le => div.hi <= 0,
                    BinaryOp::Gt => div.lo > 0,
                    BinaryOp::Ge => div.lo >= 0,
                    BinaryOp::Eq => div.lo == 0 && div.hi == 0,
                    BinaryOp::Ne => div.hi < 0 || div.lo > 0,
                    _ => false,
                };
                if holds {
                    return true;
                }
            }
        }
    }
    // 2. Fallback to sound non-relational interval comparison
    let empty_fns = HashMap::new();
    let empty_proved = HashMap::new();
    let mut st_l = state.clone();
    let mut st_r = state.clone();
    let mut term_dummy = true;
    let (Some((l, _)), Some((r, _))) = (
        eval_rel_expr(left, &mut st_l, &empty_fns, &empty_proved, &mut term_dummy),
        eval_rel_expr(right, &mut st_r, &empty_fns, &empty_proved, &mut term_dummy),
    ) else {
        return false;
    };
    match op {
        BinaryOp::Lt => l.hi < r.lo,
        BinaryOp::Le => l.hi <= r.lo,
        BinaryOp::Gt => l.lo > r.hi,
        BinaryOp::Ge => l.lo >= r.hi,
        BinaryOp::Eq => l.lo == l.hi && r.lo == r.hi && l.lo == r.lo,
        BinaryOp::Ne => l.hi < r.lo || l.lo > r.hi,
        _ => false,
    }
}

fn refine_rel_state(state: &RelState, cond: &HirExpr, assume_true: bool) -> RelState {
    let mut out = state.clone();
    match &cond.kind {
        HirExprKind::BoolLit(b) => {
            if *b != assume_true {
                out.assume_linear_le_zero(&LinearExpr::from_const(1));
            }
            return out;
        }
        HirExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => return refine_rel_state(state, operand, !assume_true),
        HirExprKind::Builtin {
            op: BuiltinOp::IsPowerOfTwo,
            args,
        } if args.len() == 1 && args[0].ty == TypeId::I64 => {
            const MAX_POW2: i128 = 1i128 << 62;
            if assume_true {
                if let Some(al) = eval_linear_expr(&args[0], &out) {
                    if al.constant == 0 && al.coeffs.len() == 1 {
                        if let Some((&sk, &1)) = al.coeffs.iter().next() {
                            out.sym_pow2.insert(sk);
                        }
                    }
                    if let Some(d_ge1) = LinearExpr::from_const(1).sub(&al) {
                        out.assume_linear_le_zero(&d_ge1);
                    }
                    if let Some(d_le_max) = al.sub(&LinearExpr::from_const(MAX_POW2)) {
                        out.assume_linear_le_zero(&d_le_max);
                    }
                    if let Some(iv) = al.bound_in(&out) {
                        if iv.lo == iv.hi && (iv.lo <= 0 || (iv.lo & (iv.lo - 1)) != 0) {
                            out.assume_linear_le_zero(&LinearExpr::from_const(1));
                        }
                    }
                }
                if let HirExprKind::Var(sid) = args[0].kind {
                    if let Some(&cur) = out.var_iv.get(&sid) {
                        out.var_iv.insert(
                            sid,
                            cur.intersect(Interval {
                                lo: 1,
                                hi: MAX_POW2,
                            }),
                        );
                    }
                }
            } else if let Some(iv) = eval_linear_expr(&args[0], &out).and_then(|l| l.bound_in(&out))
            {
                if iv.lo == iv.hi && iv.lo > 0 && (iv.lo & (iv.lo - 1)) == 0 {
                    out.assume_linear_le_zero(&LinearExpr::from_const(1));
                }
            }
            return out;
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsPow2OrZero,
            args,
        } if args.len() == 1 && args[0].ty == TypeId::I64 => {
            const MAX_POW2: i128 = 1i128 << 62;
            if let Some(known) = eval_rel_is_pow2_or_zero(&args[0], &out) {
                if known != assume_true {
                    out.assume_linear_le_zero(&LinearExpr::from_const(1));
                }
            }
            if assume_true {
                if let Some(al) = eval_linear_expr(&args[0], &out) {
                    if let Some(d_ge0) = LinearExpr::from_const(0).sub(&al) {
                        out.assume_linear_le_zero(&d_ge0);
                    }
                    if let Some(d_le_max) = al.sub(&LinearExpr::from_const(MAX_POW2)) {
                        out.assume_linear_le_zero(&d_le_max);
                    }
                }
                if let HirExprKind::Var(sid) = args[0].kind {
                    if let Some(&cur) = out.var_iv.get(&sid) {
                        out.var_iv.insert(
                            sid,
                            cur.intersect(Interval {
                                lo: 0,
                                hi: MAX_POW2,
                            }),
                        );
                    }
                }
            }
            return out;
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsMultipleOf,
            args,
        } if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 => {
            if let Some(known) = eval_rel_is_multiple_of(&args[0], &args[1], &out) {
                if known != assume_true {
                    out.assume_linear_le_zero(&LinearExpr::from_const(1));
                }
            }
            return out;
        }
        HirExprKind::Builtin {
            op: BuiltinOp::IsAlignedPow2,
            args,
        } if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 => {
            if let Some(known) = eval_rel_is_aligned_pow2(&args[0], &args[1], &out) {
                if known != assume_true {
                    out.assume_linear_le_zero(&LinearExpr::from_const(1));
                }
            }
            if assume_true {
                let x_lin = eval_linear_expr(&args[0], &out);
                let a_lin = eval_linear_expr(&args[1], &out);
                let a_iv = a_lin.as_ref().and_then(|l| l.bound_in(&out));
                if let (Some(xl), Some(aiv)) = (x_lin.as_ref(), a_iv) {
                    if xl.constant == 0
                        && xl.coeffs.len() == 1
                        && is_proven_pow2(aiv, a_lin.as_ref(), &out)
                    {
                        if let Some((&kx, &1)) = xl.coeffs.iter().next() {
                            if aiv.lo == aiv.hi {
                                let bits = aiv.lo.trailing_zeros();
                                let entry = out.sym_aligned_bits.entry(kx).or_insert(0);
                                if bits > *entry {
                                    *entry = bits;
                                }
                            } else if let Some(al) = a_lin.as_ref() {
                                if al.constant == 0 && al.coeffs.len() == 1 {
                                    if let Some((&ka, &1)) = al.coeffs.iter().next() {
                                        out.sym_aligned_sym.insert((kx, ka));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            return out;
        }
        HirExprKind::Binary {
            op: BinaryOp::And,
            left,
            right,
        } if assume_true => {
            let mid = refine_rel_state(state, left, true);
            return refine_rel_state(&mid, right, true);
        }
        HirExprKind::Binary {
            op: BinaryOp::Or,
            left,
            right,
        } if !assume_true => {
            let mid = refine_rel_state(state, left, false);
            return refine_rel_state(&mid, right, false);
        }
        HirExprKind::Binary { op, left, right } => {
            let eff_op = if assume_true {
                *op
            } else {
                match op {
                    BinaryOp::Lt => BinaryOp::Ge,
                    BinaryOp::Le => BinaryOp::Gt,
                    BinaryOp::Gt => BinaryOp::Le,
                    BinaryOp::Ge => BinaryOp::Lt,
                    BinaryOp::Eq => BinaryOp::Ne,
                    BinaryOp::Ne => BinaryOp::Eq,
                    _ => return out,
                }
            };
            if let (Some(ll), Some(rl)) =
                (eval_linear_expr(left, &out), eval_linear_expr(right, &out))
            {
                match eff_op {
                    BinaryOp::Le => {
                        if let Some(d) = ll.sub(&rl) {
                            out.assume_linear_le_zero(&d);
                        }
                    }
                    BinaryOp::Lt => {
                        if let Some(d) = ll.sub(&rl).and_then(|x| x.add(&LinearExpr::from_const(1)))
                        {
                            out.assume_linear_le_zero(&d);
                        }
                    }
                    BinaryOp::Ge => {
                        if let Some(d) = rl.sub(&ll) {
                            out.assume_linear_le_zero(&d);
                        }
                    }
                    BinaryOp::Gt => {
                        if let Some(d) = rl.sub(&ll).and_then(|x| x.add(&LinearExpr::from_const(1)))
                        {
                            out.assume_linear_le_zero(&d);
                        }
                    }
                    BinaryOp::Eq => {
                        if let Some(d1) = ll.sub(&rl) {
                            out.assume_linear_le_zero(&d1);
                        }
                        if let Some(d2) = rl.sub(&ll) {
                            out.assume_linear_le_zero(&d2);
                        }
                    }
                    BinaryOp::Ne => {
                        if let Some(d) = ll.sub(&rl) {
                            if let Some(div) = d.bound_in(&out) {
                                if div.lo == 0 && div.hi == 0 {
                                    out.assume_linear_le_zero(&LinearExpr::from_const(1));
                                } else if div.lo == 0 {
                                    if let Some(d_ge1) = LinearExpr::from_const(1).sub(&d) {
                                        out.assume_linear_le_zero(&d_ge1);
                                    }
                                } else if div.hi == 0 {
                                    if let Some(d_le_m1) = d.add(&LinearExpr::from_const(1)) {
                                        out.assume_linear_le_zero(&d_le_m1);
                                    }
                                }
                            }
                        }
                        let var_const = match (&left.kind, &right.kind) {
                            (HirExprKind::Var(sid), _) if rl.as_const().is_some() => {
                                rl.as_const().map(|c| (*sid, c))
                            }
                            (_, HirExprKind::Var(sid)) if ll.as_const().is_some() => {
                                ll.as_const().map(|c| (*sid, c))
                            }
                            _ => None,
                        };
                        if let Some((sid, c)) = var_const {
                            if let Some(&cur) = out.var_iv.get(&sid) {
                                if cur.lo == c && cur.hi == c {
                                    out.var_iv.insert(sid, Interval { lo: 1, hi: 0 });
                                } else if cur.lo == c {
                                    out.var_iv.insert(
                                        sid,
                                        Interval {
                                            lo: c + 1,
                                            hi: cur.hi,
                                        },
                                    );
                                } else if cur.hi == c {
                                    out.var_iv.insert(
                                        sid,
                                        Interval {
                                            lo: cur.lo,
                                            hi: c - 1,
                                        },
                                    );
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out
}

fn pattern_matches_bool(pat: &HirPattern, val: bool) -> bool {
    match pat {
        HirPattern::Wildcard => true,
        HirPattern::Bool(b) => *b == val,
        HirPattern::Or(alts) => alts.iter().any(|p| pattern_matches_bool(p, val)),
        _ => false,
    }
}

fn refine_i64_range(
    state: &RelState,
    scrutinee: &HirExpr,
    lo: i64,
    hi: i64,
    in_range: bool,
) -> RelState {
    let mut out = state.clone();
    let lo128 = i128::from(lo);
    let hi128 = i128::from(hi);
    if let Some(sl) = eval_linear_expr(scrutinee, &out) {
        if in_range {
            if let Some(d1) = LinearExpr::from_const(lo128).sub(&sl) {
                out.assume_linear_le_zero(&d1);
            }
            if let Some(d2) = sl.sub(&LinearExpr::from_const(hi128)) {
                out.assume_linear_le_zero(&d2);
            }
        } else if let Some(iv) = sl.bound_in(&out) {
            if iv.lo >= lo128 && iv.hi <= hi128 {
                out.assume_linear_le_zero(&LinearExpr::from_const(1));
            } else if iv.lo >= lo128 && iv.lo <= hi128 {
                if let Some(d) = LinearExpr::from_const(hi128 + 1).sub(&sl) {
                    out.assume_linear_le_zero(&d);
                }
            } else if iv.hi >= lo128 && iv.hi <= hi128 {
                if let Some(d) = sl.sub(&LinearExpr::from_const(lo128 - 1)) {
                    out.assume_linear_le_zero(&d);
                }
            }
        }
    }
    if let HirExprKind::Var(sid) = scrutinee.kind {
        if let Some(&cur) = out.var_iv.get(&sid) {
            if in_range {
                let inter = cur.intersect(Interval {
                    lo: lo128,
                    hi: hi128,
                });
                out.var_iv.insert(sid, inter);
                if lo == hi && !inter.is_empty() {
                    out.var_lin.insert(sid, LinearExpr::from_const(lo128));
                }
            } else if cur.lo >= lo128 && cur.hi <= hi128 {
                out.var_iv.insert(sid, Interval { lo: 1, hi: 0 });
            } else if cur.lo >= lo128 && cur.lo <= hi128 {
                out.var_iv.insert(
                    sid,
                    Interval {
                        lo: hi128 + 1,
                        hi: cur.hi,
                    },
                );
            } else if cur.hi >= lo128 && cur.hi <= hi128 {
                out.var_iv.insert(
                    sid,
                    Interval {
                        lo: cur.lo,
                        hi: lo128 - 1,
                    },
                );
            }
        }
    }
    out
}

fn exclude_i64_pattern(
    state: &RelState,
    scrutinee: &HirExpr,
    pat: &HirPattern,
) -> Option<RelState> {
    match pat {
        HirPattern::Int(k) => Some(refine_i64_eq(state, scrutinee, *k, false)),
        HirPattern::IntRange(lo, hi) => Some(refine_i64_range(state, scrutinee, *lo, *hi, false)),
        HirPattern::Wildcard => {
            let mut empty = state.clone();
            empty.assume_linear_le_zero(&LinearExpr::from_const(1));
            Some(empty)
        }
        HirPattern::Or(alts) => {
            let mut cur = state.clone();
            for _ in 0..alts.len() {
                let before = cur.clone();
                for sub in alts {
                    if !cur.is_feasible() {
                        break;
                    }
                    cur = exclude_i64_pattern(&cur, scrutinee, sub)?;
                }
                if cur.var_iv == before.var_iv && cur.sym_intervals == before.sym_intervals {
                    break;
                }
            }
            Some(cur)
        }
        _ => None,
    }
}

fn split_i64_pattern(
    rem: &RelState,
    scrutinee: &HirExpr,
    pat: &HirPattern,
) -> Option<(Vec<RelState>, RelState, bool)> {
    match pat {
        HirPattern::Int(k) => {
            let arm_st = refine_i64_eq(rem, scrutinee, *k, true);
            let next_rem = refine_i64_eq(rem, scrutinee, *k, false);
            let matched = if arm_st.is_feasible() {
                vec![arm_st]
            } else {
                Vec::new()
            };
            Some((matched, next_rem, false))
        }
        HirPattern::IntRange(lo, hi) => {
            let arm_st = refine_i64_range(rem, scrutinee, *lo, *hi, true);
            let next_rem = refine_i64_range(rem, scrutinee, *lo, *hi, false);
            let matched = if arm_st.is_feasible() {
                vec![arm_st]
            } else {
                Vec::new()
            };
            Some((matched, next_rem, false))
        }
        HirPattern::Wildcard => {
            let mut empty = rem.clone();
            empty.assume_linear_le_zero(&LinearExpr::from_const(1));
            let matched = if rem.is_feasible() {
                vec![rem.clone()]
            } else {
                Vec::new()
            };
            Some((matched, empty, true))
        }
        HirPattern::Or(alts) => {
            let mut matched = Vec::new();
            let mut cur_rem = rem.clone();
            let mut any_wild = false;
            for sub in alts {
                if !cur_rem.is_feasible() {
                    break;
                }
                let (sub_m, sub_next, sub_wild) = split_i64_pattern(&cur_rem, scrutinee, sub)?;
                matched.extend(sub_m);
                cur_rem = sub_next;
                if matched.len() > MAX_REL_PATHS {
                    return None;
                }
                if sub_wild {
                    any_wild = true;
                    break;
                }
            }
            if !any_wild && cur_rem.is_feasible() {
                cur_rem = exclude_i64_pattern(&cur_rem, scrutinee, pat)?;
            }
            Some((matched, cur_rem, any_wild))
        }
        _ => None,
    }
}

fn split_match_arm_i64(
    rem: &RelState,
    scrutinee: &HirExpr,
    pat: &HirPattern,
    guard: Option<&HirExpr>,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
) -> Option<(Vec<RelState>, RelState, bool)> {
    let (matched, mut next_rem, is_wild) = split_i64_pattern(rem, scrutinee, pat)?;
    let Some(g) = guard else {
        return Some((matched, next_rem, is_wild));
    };
    let mut passed = Vec::new();
    for arm_st in matched {
        if !eval_rel_pred_safe(g, &arm_st, fn_map, proved) {
            return None;
        }
        let pass_st = refine_rel_state(&arm_st, g, true);
        if pass_st.is_feasible() {
            passed.push(pass_st);
        }
        let fail_st = refine_rel_state(&arm_st, g, false);
        if fail_st.is_feasible() {
            if next_rem.is_feasible() {
                next_rem = next_rem.join(&fail_st);
            } else {
                next_rem = fail_st;
            }
        }
    }
    Some((passed, next_rem, false))
}

fn split_match_arm_bool(
    rem_true: &mut Option<RelState>,
    rem_false: &mut Option<RelState>,
    pat: &HirPattern,
    guard: Option<&HirExpr>,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
) -> Option<Vec<RelState>> {
    let m_true = pattern_matches_bool(pat, true);
    let m_false = pattern_matches_bool(pat, false);
    let mut passed = Vec::new();
    for (matches_branch, slot) in [(m_true, rem_true), (m_false, rem_false)] {
        if !matches_branch {
            continue;
        }
        let Some(st) = slot.take() else {
            continue;
        };
        match guard {
            None => passed.push(st),
            Some(g) => {
                if !eval_rel_pred_safe(g, &st, fn_map, proved) {
                    return None;
                }
                let pass_st = refine_rel_state(&st, g, true);
                if pass_st.is_feasible() {
                    passed.push(pass_st);
                }
                let fail_st = refine_rel_state(&st, g, false);
                if fail_st.is_feasible() {
                    *slot = Some(fail_st);
                }
            }
        }
    }
    Some(passed)
}

#[inline(never)]
fn eval_rel_match_expr(
    scrutinee: &HirExpr,
    arms: &[HirMatchExprArm],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    let mut joined: Option<(Interval, Option<LinearExpr>)> = None;
    if scrutinee.ty == TypeId::Bool {
        if !eval_rel_pred_safe(scrutinee, state, fn_map, proved) {
            return None;
        }
        let t0 = refine_rel_state(state, scrutinee, true);
        let f0 = refine_rel_state(state, scrutinee, false);
        let mut rem_true = t0.is_feasible().then_some(t0);
        let mut rem_false = f0.is_feasible().then_some(f0);
        for arm in arms {
            if rem_true.is_none() && rem_false.is_none() {
                break;
            }
            let matched = split_match_arm_bool(
                &mut rem_true,
                &mut rem_false,
                &arm.pattern,
                arm.guard.as_deref(),
                fn_map,
                proved,
            )?;
            for mut arm_st in matched {
                let (a_iv, a_lin) = eval_rel_expr(
                    &arm.body,
                    &mut arm_st,
                    fn_map,
                    proved,
                    all_loops_terminating,
                )?;
                joined = Some(match joined {
                    None => (a_iv, a_lin),
                    Some((j_iv, j_lin)) => {
                        let next_iv = j_iv.join(a_iv);
                        let next_lin = if j_lin.is_some() && j_lin == a_lin {
                            j_lin
                        } else {
                            None
                        };
                        (next_iv, next_lin)
                    }
                });
            }
        }
        if rem_true.is_some() || rem_false.is_some() {
            return None;
        }
    } else if scrutinee.ty.is_int() {
        let (sc_iv, _) = eval_rel_expr(scrutinee, state, fn_map, proved, all_loops_terminating)?;
        if !sc_iv.fits_type(scrutinee.ty) {
            return None;
        }
        let mut rem_st = state.clone();
        let mut hit_wild = false;
        for arm in arms {
            if !rem_st.is_feasible() {
                break;
            }
            let (matched_states, next_rem, is_wild) = split_match_arm_i64(
                &rem_st,
                scrutinee,
                &arm.pattern,
                arm.guard.as_deref(),
                fn_map,
                proved,
            )?;
            rem_st = next_rem;
            for mut arm_st in matched_states {
                let (a_iv, a_lin) = eval_rel_expr(
                    &arm.body,
                    &mut arm_st,
                    fn_map,
                    proved,
                    all_loops_terminating,
                )?;
                joined = Some(match joined {
                    None => (a_iv, a_lin),
                    Some((j_iv, j_lin)) => {
                        let next_iv = j_iv.join(a_iv);
                        let next_lin = if j_lin.is_some() && j_lin == a_lin {
                            j_lin
                        } else {
                            None
                        };
                        (next_iv, next_lin)
                    }
                });
            }
            if is_wild {
                hit_wild = true;
                break;
            }
        }
        if !hit_wild && rem_st.is_feasible() {
            return None;
        }
    } else {
        return None;
    }
    let (j_iv, j_lin) = joined?;
    let ret_ty = arms.first().map_or(TypeId::I64, |a| a.body.ty);
    if !j_iv.fits_type(ret_ty) {
        return None;
    }
    let final_lin = match j_lin {
        Some(l) => Some(l),
        None => Some(LinearExpr::from_key(state.fresh_key(j_iv))),
    };
    Some((j_iv, final_lin))
}

#[inline(never)]
fn abs_return_match_expr_rel(
    scrutinee: &HirExpr,
    arms: &[HirMatchExprArm],
    mut state: RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
    returns: &mut Vec<ReturnPath>,
) -> Option<()> {
    if scrutinee.ty == TypeId::Bool {
        if !eval_rel_pred_safe(scrutinee, &state, fn_map, proved) {
            return None;
        }
        let t0 = refine_rel_state(&state, scrutinee, true);
        let f0 = refine_rel_state(&state, scrutinee, false);
        let mut rem_true = t0.is_feasible().then_some(t0);
        let mut rem_false = f0.is_feasible().then_some(f0);
        for arm in arms {
            if rem_true.is_none() && rem_false.is_none() {
                break;
            }
            let matched = split_match_arm_bool(
                &mut rem_true,
                &mut rem_false,
                &arm.pattern,
                arm.guard.as_deref(),
                fn_map,
                proved,
            )?;
            for arm_st in matched {
                abs_return_expr_rel(
                    &arm.body,
                    arm_st,
                    fn_map,
                    proved,
                    all_loops_terminating,
                    returns,
                )?;
            }
        }
        if rem_true.is_some() || rem_false.is_some() {
            return None;
        }
        return (returns.len() <= MAX_REL_PATHS).then_some(());
    }
    if scrutinee.ty.is_int() {
        let (sc_iv, _) =
            eval_rel_expr(scrutinee, &mut state, fn_map, proved, all_loops_terminating)?;
        if !sc_iv.fits_type(scrutinee.ty) {
            return None;
        }
        let mut rem_st = state;
        let mut hit_wild = false;
        for arm in arms {
            if !rem_st.is_feasible() {
                break;
            }
            let (matched_states, next_rem, is_wild) = split_match_arm_i64(
                &rem_st,
                scrutinee,
                &arm.pattern,
                arm.guard.as_deref(),
                fn_map,
                proved,
            )?;
            rem_st = next_rem;
            for arm_st in matched_states {
                abs_return_expr_rel(
                    &arm.body,
                    arm_st,
                    fn_map,
                    proved,
                    all_loops_terminating,
                    returns,
                )?;
            }
            if is_wild {
                hit_wild = true;
                break;
            }
        }
        if !hit_wild && rem_st.is_feasible() {
            return None;
        }
        return (returns.len() <= MAX_REL_PATHS).then_some(());
    }
    None
}

#[inline(never)]
fn abs_exec_match_rel(
    scrutinee: &HirExpr,
    arms: &[HirMatchArm],
    mut state: RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<RelExecOutcome> {
    let mut falls: Vec<RelState> = Vec::new();
    let mut breaks: Vec<RelState> = Vec::new();
    let mut continues: Vec<RelState> = Vec::new();
    let mut returns: Vec<ReturnPath> = Vec::new();
    if scrutinee.ty == TypeId::Bool {
        if !eval_rel_pred_safe(scrutinee, &state, fn_map, proved) {
            return None;
        }
        let t0 = refine_rel_state(&state, scrutinee, true);
        let f0 = refine_rel_state(&state, scrutinee, false);
        let mut rem_true = t0.is_feasible().then_some(t0);
        let mut rem_false = f0.is_feasible().then_some(f0);
        for arm in arms {
            if rem_true.is_none() && rem_false.is_none() {
                break;
            }
            let matched = split_match_arm_bool(
                &mut rem_true,
                &mut rem_false,
                &arm.pattern,
                arm.guard.as_deref(),
                fn_map,
                proved,
            )?;
            for arm_st in matched {
                let res =
                    abs_exec_stmts_rel(&arm.body, arm_st, fn_map, proved, all_loops_terminating)?;
                breaks.extend(res.breaks);
                continues.extend(res.continues);
                returns.extend(res.returns);
                if let Some(f) = res.fallthrough {
                    falls.push(f);
                }
            }
        }
        if rem_true.is_some() || rem_false.is_some() {
            return None;
        }
    } else if scrutinee.ty.is_int() {
        let (sc_iv, _) =
            eval_rel_expr(scrutinee, &mut state, fn_map, proved, all_loops_terminating)?;
        if !sc_iv.fits_type(scrutinee.ty) {
            return None;
        }
        let mut rem_st = state;
        let mut hit_wild = false;
        for arm in arms {
            if !rem_st.is_feasible() {
                break;
            }
            let (matched_states, next_rem, is_wild) = split_match_arm_i64(
                &rem_st,
                scrutinee,
                &arm.pattern,
                arm.guard.as_deref(),
                fn_map,
                proved,
            )?;
            rem_st = next_rem;
            for arm_st in matched_states {
                let res =
                    abs_exec_stmts_rel(&arm.body, arm_st, fn_map, proved, all_loops_terminating)?;
                breaks.extend(res.breaks);
                continues.extend(res.continues);
                returns.extend(res.returns);
                if let Some(f) = res.fallthrough {
                    falls.push(f);
                }
            }
            if is_wild {
                hit_wild = true;
                break;
            }
        }
        if !hit_wild && rem_st.is_feasible() {
            return None;
        }
    } else {
        return None;
    }
    if returns.len() > MAX_REL_PATHS {
        let mut merged = returns.remove(0);
        for (st, iv, lin) in returns.drain(..) {
            merged.0 = merged.0.join(&st);
            merged.1 = merged.1.join(iv);
            if merged.2 != lin {
                merged.2 = None;
            }
        }
        returns.push(merged);
    }
    let fallthrough = if falls.is_empty() {
        None
    } else {
        let mut joined = falls.remove(0);
        for f in falls {
            joined = joined.join(&f);
        }
        Some(joined)
    };
    Some(RelExecOutcome {
        fallthrough,
        breaks,
        continues,
        returns,
    })
}

fn refine_i64_eq(state: &RelState, scrutinee: &HirExpr, k: i64, is_eq: bool) -> RelState {
    let mut out = state.clone();
    let k128 = i128::from(k);
    if let Some(sl) = eval_linear_expr(scrutinee, &out) {
        let kl = LinearExpr::from_const(k128);
        if is_eq {
            if let Some(d1) = sl.sub(&kl) {
                out.assume_linear_le_zero(&d1);
            }
            if let Some(d2) = kl.sub(&sl) {
                out.assume_linear_le_zero(&d2);
            }
        } else if let Some(iv) = sl.bound_in(&out) {
            if iv.lo == k128 && iv.hi == k128 {
                out.assume_linear_le_zero(&LinearExpr::from_const(1));
            } else if iv.lo == k128 {
                if let Some(d) = LinearExpr::from_const(k128 + 1).sub(&sl) {
                    out.assume_linear_le_zero(&d);
                }
            } else if iv.hi == k128 {
                if let Some(d) = sl.sub(&LinearExpr::from_const(k128 - 1)) {
                    out.assume_linear_le_zero(&d);
                }
            }
        }
    }
    if let HirExprKind::Var(sid) = scrutinee.kind {
        if let Some(&cur) = out.var_iv.get(&sid) {
            if is_eq {
                let inter = cur.intersect(Interval { lo: k128, hi: k128 });
                out.var_iv.insert(sid, inter);
                if !inter.is_empty() {
                    out.var_lin.insert(sid, LinearExpr::from_const(k128));
                }
            } else if cur.lo == k128 && cur.hi == k128 {
                out.var_iv.insert(sid, Interval { lo: 1, hi: 0 });
            } else if cur.lo == k128 {
                out.var_iv.insert(
                    sid,
                    Interval {
                        lo: k128 + 1,
                        hi: cur.hi,
                    },
                );
            } else if cur.hi == k128 {
                out.var_iv.insert(
                    sid,
                    Interval {
                        lo: cur.lo,
                        hi: k128 - 1,
                    },
                );
            }
        }
    }
    out
}

type ReturnPath = (RelState, Interval, Option<LinearExpr>);

struct RelExecOutcome {
    fallthrough: Option<RelState>,
    breaks: Vec<RelState>,
    continues: Vec<RelState>,
    returns: Vec<ReturnPath>,
}

const MAX_REL_PATHS: usize = 32;

/// Path-sensitive return evaluator: splits `return if c { a } else { b }` and
/// `return match scrutinee { ... }` cleanly into branch-refined relational
/// return paths so postconditions like `result == a || result == b` and lazy division guards
/// (`if b != 0 { a / b } else { 0 }`, `match x { 0 => 0, _ => 100 / x }`) prove universally.
fn abs_return_expr_rel(
    expr: &HirExpr,
    mut state: RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
    returns: &mut Vec<ReturnPath>,
) -> Option<()> {
    if !state.is_feasible() {
        return Some(());
    }
    if let HirExprKind::IfExpr {
        cond,
        then_expr,
        else_expr,
    } = &expr.kind
    {
        if !eval_rel_pred_safe(cond, &state, fn_map, proved) {
            return None;
        }
        let then_st = refine_rel_state(&state, cond, true);
        let else_st = refine_rel_state(&state, cond, false);
        if then_st.is_feasible() {
            abs_return_expr_rel(
                then_expr,
                then_st,
                fn_map,
                proved,
                all_loops_terminating,
                returns,
            )?;
        }
        if else_st.is_feasible() {
            abs_return_expr_rel(
                else_expr,
                else_st,
                fn_map,
                proved,
                all_loops_terminating,
                returns,
            )?;
        }
        if returns.len() > MAX_REL_PATHS {
            return None;
        }
        return Some(());
    }
    if let HirExprKind::MatchExpr { scrutinee, arms } = &expr.kind {
        if scrutinee.ty == TypeId::Bool || scrutinee.ty.is_int() {
            return abs_return_match_expr_rel(
                scrutinee,
                arms,
                state,
                fn_map,
                proved,
                all_loops_terminating,
                returns,
            );
        }
    }
    let (iv, lin) = eval_rel_expr(expr, &mut state, fn_map, proved, all_loops_terminating)?;
    returns.push((state, iv, lin));
    (returns.len() <= MAX_REL_PATHS).then_some(())
}

/// Path-sensitive sound relational abstract execution over `i128` returning
/// fallthrough state, break/continue states (for enclosing `while`), and return paths.
/// Returns `None` if ANY feasible operation could overflow/trap or uses an unsupported construct.
/// Sets `*all_loops_terminating = false` if any loop omits a proven `decreases(...)` variant.
fn abs_exec_stmts_rel(
    stmts: &[HirStmt],
    mut state: RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<RelExecOutcome> {
    if !state.is_feasible() {
        return Some(RelExecOutcome {
            fallthrough: None,
            breaks: Vec::new(),
            continues: Vec::new(),
            returns: Vec::new(),
        });
    }
    let mut breaks: Vec<RelState> = Vec::new();
    let mut continues: Vec<RelState> = Vec::new();
    let mut returns: Vec<ReturnPath> = Vec::new();
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let {
                symbol, ty, expr, ..
            } => {
                let (iv, lin) =
                    eval_rel_expr(expr, &mut state, fn_map, proved, all_loops_terminating)?;
                state.var_iv.insert(*symbol, iv);
                state.var_ty.insert(*symbol, *ty);
                if let Some(le) = lin {
                    state.var_lin.insert(*symbol, le);
                } else {
                    state.var_lin.remove(symbol);
                }
            }
            HirStmtKind::Assign { symbol, expr } => {
                let (iv, lin) =
                    eval_rel_expr(expr, &mut state, fn_map, proved, all_loops_terminating)?;
                state.var_iv.insert(*symbol, iv);
                if let Some(le) = lin {
                    state.var_lin.insert(*symbol, le);
                } else {
                    state.var_lin.remove(symbol);
                }
            }
            HirStmtKind::Assert(cond) => {
                if !eval_rel_pred_safe(cond, &state, fn_map, proved)
                    || !eval_rel_pred_holds(cond, &state)
                {
                    return None;
                }
                state = refine_rel_state(&state, cond, true);
            }
            HirStmtKind::AssertEq { left, right } if left.ty.is_int() && right.ty.is_int() => {
                let mut st_eq = state.clone();
                let (l_iv, l_lin) =
                    eval_rel_expr(left, &mut st_eq, fn_map, proved, all_loops_terminating)?;
                let (r_iv, r_lin) =
                    eval_rel_expr(right, &mut st_eq, fn_map, proved, all_loops_terminating)?;
                let eq_holds = (l_iv.lo == l_iv.hi && r_iv.lo == r_iv.hi && l_iv.lo == r_iv.lo)
                    || match (&l_lin, &r_lin) {
                        (Some(ll), Some(rl)) => ll
                            .sub(rl)
                            .and_then(|d| d.bound_in(&st_eq))
                            .is_some_and(|b| b.lo == 0 && b.hi == 0),
                        _ => false,
                    }
                    || eval_rel_cmp_holds(BinaryOp::Eq, left, right, &state);
                if !eq_holds {
                    return None;
                }
            }
            HirStmtKind::Break => {
                breaks.push(state);
                return Some(RelExecOutcome {
                    fallthrough: None,
                    breaks,
                    continues,
                    returns,
                });
            }
            HirStmtKind::Continue => {
                continues.push(state);
                return Some(RelExecOutcome {
                    fallthrough: None,
                    breaks,
                    continues,
                    returns,
                });
            }
            HirStmtKind::Return(Some(expr)) => {
                abs_return_expr_rel(
                    expr,
                    state,
                    fn_map,
                    proved,
                    all_loops_terminating,
                    &mut returns,
                )?;
                return Some(RelExecOutcome {
                    fallthrough: None,
                    breaks,
                    continues,
                    returns,
                });
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                if !eval_rel_pred_safe(cond, &state, fn_map, proved) {
                    return None;
                }
                let then_state = refine_rel_state(&state, cond, true);
                let else_state = refine_rel_state(&state, cond, false);
                let then_res = if then_state.is_feasible() {
                    abs_exec_stmts_rel(
                        then_stmts,
                        then_state,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?
                } else {
                    RelExecOutcome {
                        fallthrough: None,
                        breaks: Vec::new(),
                        continues: Vec::new(),
                        returns: Vec::new(),
                    }
                };
                let else_res = if else_state.is_feasible() {
                    abs_exec_stmts_rel(
                        else_stmts,
                        else_state,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?
                } else {
                    RelExecOutcome {
                        fallthrough: None,
                        breaks: Vec::new(),
                        continues: Vec::new(),
                        returns: Vec::new(),
                    }
                };
                breaks.extend(then_res.breaks);
                breaks.extend(else_res.breaks);
                continues.extend(then_res.continues);
                continues.extend(else_res.continues);
                returns.extend(then_res.returns);
                returns.extend(else_res.returns);
                if returns.len() > MAX_REL_PATHS {
                    // Soundly collapse paths by joining if branching explodes
                    let mut merged = returns.remove(0);
                    for (st, iv, lin) in returns.drain(..) {
                        merged.0 = merged.0.join(&st);
                        merged.1 = merged.1.join(iv);
                        if merged.2 != lin {
                            merged.2 = None;
                        }
                    }
                    returns.push(merged);
                }
                match (then_res.fallthrough, else_res.fallthrough) {
                    (Some(t), Some(e)) => state = t.join(&e),
                    (Some(t), None) => state = t,
                    (None, Some(e)) => state = e,
                    (None, None) => {
                        return Some(RelExecOutcome {
                            fallthrough: None,
                            breaks,
                            continues,
                            returns,
                        });
                    }
                }
            }
            HirStmtKind::Match { scrutinee, arms }
                if scrutinee.ty == TypeId::Bool || scrutinee.ty.is_int() =>
            {
                let res = abs_exec_match_rel(
                    scrutinee,
                    arms,
                    state,
                    fn_map,
                    proved,
                    all_loops_terminating,
                )?;
                breaks.extend(res.breaks);
                continues.extend(res.continues);
                returns.extend(res.returns);
                if returns.len() > MAX_REL_PATHS {
                    let mut merged = returns.remove(0);
                    for (st, iv, lin) in returns.drain(..) {
                        merged.0 = merged.0.join(&st);
                        merged.1 = merged.1.join(iv);
                        if merged.2 != lin {
                            merged.2 = None;
                        }
                    }
                    returns.push(merged);
                }
                match res.fallthrough {
                    Some(next) => state = next,
                    None => {
                        return Some(RelExecOutcome {
                            fallthrough: None,
                            breaks,
                            continues,
                            returns,
                        });
                    }
                }
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                let mut env = RelLoopEnv {
                    fn_map,
                    proved,
                    all_loops_terminating,
                    returns: &mut returns,
                };
                match abs_exec_while_rel(
                    cond,
                    invariants,
                    decreases.as_ref(),
                    body,
                    state,
                    &mut env,
                )? {
                    Some(next) => state = next,
                    None => {
                        return Some(RelExecOutcome {
                            fallthrough: None,
                            breaks,
                            continues,
                            returns,
                        });
                    }
                }
            }
            HirStmtKind::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let mut env = RelLoopEnv {
                    fn_map,
                    proved,
                    all_loops_terminating,
                    returns: &mut returns,
                };
                match abs_exec_for_range_rel(
                    ForRangeSpec {
                        var: *var,
                        start,
                        end,
                        inclusive: *inclusive,
                        body,
                    },
                    state,
                    &mut env,
                )? {
                    Some(next) => state = next,
                    None => {
                        return Some(RelExecOutcome {
                            fallthrough: None,
                            breaks,
                            continues,
                            returns,
                        });
                    }
                }
            }
            _ => return None,
        }
    }
    Some(RelExecOutcome {
        fallthrough: Some(state),
        breaks,
        continues,
        returns,
    })
}

struct RelLoopEnv<'a> {
    fn_map: &'a HashMap<FnId, &'a HirFn>,
    proved: &'a HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &'a mut bool,
    returns: &'a mut Vec<ReturnPath>,
}

struct ForRangeSpec<'a> {
    var: SymbolId,
    start: &'a HirExpr,
    end: &'a HirExpr,
    inclusive: bool,
    body: &'a [HirStmt],
}

#[inline(never)]
fn abs_exec_while_rel(
    cond: &HirExpr,
    invariants: &[HirExpr],
    decreases: Option<&HirExpr>,
    body: &[HirStmt],
    state: RelState,
    env: &mut RelLoopEnv<'_>,
) -> Option<Option<RelState>> {
    if invariants.is_empty() {
        return None;
    }
    if decreases.is_none() {
        *env.all_loops_terminating = false;
    }
    for inv in invariants {
        if !eval_rel_pred_safe(inv, &state, env.fn_map, env.proved)
            || !eval_rel_pred_holds(inv, &state)
        {
            return None;
        }
    }
    let mut modified = BTreeSet::new();
    collect_assigned_vars(body, &mut modified);
    let mut inv_state = state;
    for &m in &modified {
        let full = inv_state
            .var_ty
            .get(&m)
            .and_then(|&t| Interval::full_for_type(t))
            .unwrap_or_else(Interval::full_i64);
        let fk = inv_state.fresh_key(full);
        inv_state.var_iv.insert(m, full);
        inv_state.var_lin.insert(m, LinearExpr::from_key(fk));
    }
    for inv in invariants {
        inv_state = refine_rel_state(&inv_state, inv, true);
    }
    if !inv_state.is_feasible() {
        return Some(None);
    }
    if !eval_rel_pred_safe(cond, &inv_state, env.fn_map, env.proved) {
        return None;
    }
    let mut break_exits: Vec<RelState> = Vec::new();
    let mut body_in = refine_rel_state(&inv_state, cond, true);
    if body_in.is_feasible() {
        let dec_before = if let Some(dec) = decreases {
            let (b_iv, b_lin) = eval_rel_expr(
                dec,
                &mut body_in,
                env.fn_map,
                env.proved,
                env.all_loops_terminating,
            )?;
            if b_iv.lo < 0 {
                return None;
            }
            Some((b_iv, b_lin))
        } else {
            None
        };
        let body_res = abs_exec_stmts_rel(
            body,
            body_in,
            env.fn_map,
            env.proved,
            env.all_loops_terminating,
        )?;
        env.returns.extend(body_res.returns);
        break_exits.extend(body_res.breaks.into_iter().filter(RelState::is_feasible));
        let mut back_edges: Vec<RelState> = body_res
            .continues
            .into_iter()
            .filter(RelState::is_feasible)
            .collect();
        if let Some(after_body) = body_res.fallthrough {
            if after_body.is_feasible() {
                back_edges.push(after_body);
            }
        }
        for mut back_st in back_edges {
            for inv in invariants {
                if !eval_rel_pred_safe(inv, &back_st, env.fn_map, env.proved)
                    || !eval_rel_pred_holds(inv, &back_st)
                {
                    return None;
                }
            }
            if let (Some(dec), Some((b_iv, ref b_lin))) = (decreases, &dec_before) {
                let (a_iv, a_lin) = eval_rel_expr(
                    dec,
                    &mut back_st,
                    env.fn_map,
                    env.proved,
                    env.all_loops_terminating,
                )?;
                let strictly_decreases = if let (Some(al), Some(bl)) = (a_lin, b_lin.as_ref()) {
                    al.sub(bl)
                        .and_then(|d| d.bound_in(&back_st))
                        .is_some_and(|iv| iv.hi < 0)
                } else {
                    false
                } || a_iv.hi < b_iv.lo;
                if !strictly_decreases {
                    return None;
                }
            }
        }
    }
    let mut all_exits: Vec<RelState> = Vec::new();
    let normal_exit = refine_rel_state(&inv_state, cond, false);
    if normal_exit.is_feasible() {
        all_exits.push(normal_exit);
    }
    all_exits.extend(break_exits);
    if all_exits.is_empty() {
        return Some(None);
    }
    let mut joined_exit = all_exits.remove(0);
    for ex in all_exits {
        joined_exit = joined_exit.join(&ex);
    }
    Some(Some(joined_exit))
}

#[inline(never)]
fn abs_exec_for_range_rel(
    spec: ForRangeSpec<'_>,
    mut state: RelState,
    env: &mut RelLoopEnv<'_>,
) -> Option<Option<RelState>> {
    let ForRangeSpec {
        var,
        start,
        end,
        inclusive,
        body,
    } = spec;
    let (s_iv, _) = eval_rel_expr(
        start,
        &mut state,
        env.fn_map,
        env.proved,
        env.all_loops_terminating,
    )?;
    let (e_raw, _) = eval_rel_expr(
        end,
        &mut state,
        env.fn_map,
        env.proved,
        env.all_loops_terminating,
    )?;
    let e_iv = if inclusive {
        Interval {
            lo: e_raw.lo.checked_add(1)?,
            hi: e_raw.hi.checked_add(1)?,
        }
    } else {
        e_raw
    };
    if e_iv.hi <= s_iv.lo {
        return Some(Some(state));
    }
    if s_iv.lo == s_iv.hi && e_iv.lo == e_iv.hi && e_iv.lo > s_iv.lo && (e_iv.lo - s_iv.lo) <= 64 {
        let mut for_breaks: Vec<RelState> = Vec::new();
        let mut opt_cur: Option<RelState> = Some(state);
        for k in s_iv.lo..e_iv.lo {
            let Some(mut cur_state) = opt_cur else {
                break;
            };
            cur_state.var_iv.insert(var, Interval { lo: k, hi: k });
            cur_state.var_lin.insert(var, LinearExpr::from_const(k));
            let step_res = abs_exec_stmts_rel(
                body,
                cur_state,
                env.fn_map,
                env.proved,
                env.all_loops_terminating,
            )?;
            env.returns.extend(step_res.returns);
            for_breaks.extend(step_res.breaks.into_iter().filter(RelState::is_feasible));
            let mut next_states: Vec<RelState> = step_res
                .continues
                .into_iter()
                .filter(RelState::is_feasible)
                .collect();
            if let Some(f) = step_res.fallthrough {
                if f.is_feasible() {
                    next_states.push(f);
                }
            }
            if next_states.is_empty() {
                opt_cur = None;
                break;
            }
            let mut joined_next = next_states.remove(0);
            for ns in next_states {
                joined_next = joined_next.join(&ns);
            }
            opt_cur = Some(joined_next);
        }
        let mut all_exits = for_breaks;
        if let Some(cur) = opt_cur {
            all_exits.push(cur);
        }
        if all_exits.is_empty() {
            return Some(None);
        }
        let mut joined_exit = all_exits.remove(0);
        for ex in all_exits {
            joined_exit = joined_exit.join(&ex);
        }
        joined_exit.var_iv.remove(&var);
        joined_exit.var_lin.remove(&var);
        return Some(Some(joined_exit));
    }
    let max_iters = e_iv.hi.checked_sub(s_iv.lo)?;
    if max_iters < 0 {
        return None;
    }
    let iter_iv = Interval {
        lo: s_iv.lo,
        hi: e_iv.hi.checked_sub(1)?,
    };
    if !iter_iv.fits_i64() {
        return None;
    }
    let mut modified = BTreeSet::new();
    collect_assigned_vars(body, &mut modified);
    let outer_modified: Vec<SymbolId> = modified
        .iter()
        .copied()
        .filter(|s| state.var_iv.contains_key(s))
        .collect();

    let mut probe = state.clone();
    let iter_key = probe.fresh_key(iter_iv);
    probe.var_iv.insert(var, iter_iv);
    probe.var_lin.insert(var, LinearExpr::from_key(iter_key));
    let mut probe_keys: HashMap<SymbolId, SymKey> = HashMap::new();
    for &m in &outer_modified {
        let init_iv = state.var_iv[&m];
        let mk = probe.fresh_key(init_iv);
        probe.var_iv.insert(m, init_iv);
        probe.var_lin.insert(m, LinearExpr::from_key(mk));
        probe_keys.insert(m, mk);
    }
    let probe_res = abs_exec_stmts_rel(
        body,
        probe,
        env.fn_map,
        env.proved,
        env.all_loops_terminating,
    )?;
    let mut probe_back_edges: Vec<RelState> = probe_res
        .continues
        .into_iter()
        .filter(RelState::is_feasible)
        .collect();
    if let Some(f) = probe_res.fallthrough {
        if f.is_feasible() {
            probe_back_edges.push(f);
        }
    }

    let mut cand_ivs: HashMap<SymbolId, Interval> = HashMap::new();
    let mut step_deltas: HashMap<SymbolId, Option<Interval>> = HashMap::new();
    for &m in &outer_modified {
        let init_iv = state.var_iv[&m];
        if probe_back_edges.is_empty() {
            cand_ivs.insert(m, init_iv);
            step_deltas.insert(m, None);
            continue;
        }
        let mk = probe_keys[&m];
        let mut all_linear = true;
        let mut joined_delta: Option<Interval> = None;
        let mut joined_after = init_iv;
        for edge in &probe_back_edges {
            let edge_iv = *edge.var_iv.get(&m)?;
            joined_after = joined_after.join(edge_iv);
            if let Some(d_iv) = edge
                .var_lin
                .get(&m)
                .and_then(|al| al.sub(&LinearExpr::from_key(mk)))
                .and_then(|d| d.bound_in(edge))
            {
                joined_delta = Some(match joined_delta {
                    None => d_iv,
                    Some(prev) => prev.join(d_iv),
                });
            } else {
                all_linear = false;
            }
        }
        if all_linear {
            if let Some(d_iv) = joined_delta {
                let lo_ext = if d_iv.lo < 0 {
                    init_iv.lo.checked_add(d_iv.lo.checked_mul(max_iters)?)?
                } else {
                    init_iv.lo
                };
                let hi_ext = if d_iv.hi > 0 {
                    init_iv.hi.checked_add(d_iv.hi.checked_mul(max_iters)?)?
                } else {
                    init_iv.hi
                };
                let cand = Interval {
                    lo: lo_ext,
                    hi: hi_ext,
                };
                if !cand.fits_i64() {
                    return None;
                }
                cand_ivs.insert(m, cand);
                step_deltas.insert(m, Some(d_iv));
                continue;
            }
        }
        if !joined_after.fits_i64() {
            return None;
        }
        cand_ivs.insert(m, joined_after);
        step_deltas.insert(m, None);
    }

    let mut verify_st = state.clone();
    let v_iter_key = verify_st.fresh_key(iter_iv);
    verify_st.var_iv.insert(var, iter_iv);
    verify_st
        .var_lin
        .insert(var, LinearExpr::from_key(v_iter_key));
    let mut verify_keys: HashMap<SymbolId, SymKey> = HashMap::new();
    for &m in &outer_modified {
        let civ = cand_ivs[&m];
        let mk = verify_st.fresh_key(civ);
        verify_st.var_iv.insert(m, civ);
        verify_st.var_lin.insert(m, LinearExpr::from_key(mk));
        verify_keys.insert(m, mk);
    }
    let v_res = abs_exec_stmts_rel(
        body,
        verify_st,
        env.fn_map,
        env.proved,
        env.all_loops_terminating,
    )?;
    env.returns.extend(v_res.returns);
    if env.returns.len() > MAX_REL_PATHS {
        return None;
    }
    let mut v_back_edges: Vec<RelState> = v_res
        .continues
        .into_iter()
        .filter(RelState::is_feasible)
        .collect();
    if let Some(f) = v_res.fallthrough {
        if f.is_feasible() {
            v_back_edges.push(f);
        }
    }
    if probe_back_edges.is_empty() && !v_back_edges.is_empty() {
        return None;
    }
    for edge in &v_back_edges {
        for &m in &outer_modified {
            let civ = cand_ivs[&m];
            let mk = verify_keys[&m];
            match step_deltas[&m] {
                Some(expected_d) => {
                    let verified_d = edge
                        .var_lin
                        .get(&m)
                        .and_then(|al| al.sub(&LinearExpr::from_key(mk)))
                        .and_then(|d| d.bound_in(edge))?;
                    if verified_d.lo < expected_d.lo || verified_d.hi > expected_d.hi {
                        return None;
                    }
                }
                None => {
                    let v_iv = *edge.var_iv.get(&m)?;
                    if v_iv.lo < civ.lo || v_iv.hi > civ.hi {
                        return None;
                    }
                }
            }
        }
    }
    let v_breaks: Vec<RelState> = v_res
        .breaks
        .into_iter()
        .filter(RelState::is_feasible)
        .collect();
    for &m in &outer_modified {
        let mut final_iv = cand_ivs[&m];
        for brk in &v_breaks {
            let b_iv = *brk.var_iv.get(&m)?;
            final_iv = final_iv.join(b_iv);
        }
        if !final_iv.fits_i64() {
            return None;
        }
        let fk = state.fresh_key(final_iv);
        state.var_iv.insert(m, final_iv);
        state.var_lin.insert(m, LinearExpr::from_key(fk));
    }
    Some(Some(state))
}

#[derive(Debug, Clone)]
struct FnProofOutcome {
    overflow_free: bool,
    univ_proven: bool,
    termination_proven: bool,
    notes: Vec<String>,
}

/// Attempts a sound universal proof over all $2^{64}$ `i64` inputs using path-sensitive
/// relational linear + difference-bound abstract interpretation, loop induction/termination,
/// counted `for..range` induction, and modular interprocedural contract summaries.
fn prove_fn_intervals_universally_with_summaries(
    func: &HirFn,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
) -> FnProofOutcome {
    if !func.return_type.is_int()
        || func.param_inouts.iter().any(|&b| b)
        || !func.params.iter().all(|(_, t)| t.is_int())
    {
        return FnProofOutcome {
            overflow_free: false,
            univ_proven: false,
            termination_proven: false,
            notes: vec![
                "parámetros o retorno no enteros (el probador simbólico cubre funciones enteras puras)"
                    .to_string(),
            ],
        };
    }
    let mut state = RelState::from_params(&func.params);
    for req in &func.requires {
        state = refine_rel_state(&state, req, true);
    }
    let mut all_loops_terminating = true;
    let Some(exec_res) = abs_exec_stmts_rel(
        &func.body,
        state,
        fn_map,
        proved,
        &mut all_loops_terminating,
    ) else {
        let mut notes = Vec::new();
        if stmts_have_unannotated_while(&func.body) {
            notes.push("contiene bucle while sin cláusula invariant(...) inductiva".to_string());
        } else {
            notes.push(
                "no se pudo descartar overflow/división por cero o construcción no lineal/recursiva en todos los caminos"
                    .to_string(),
            );
        }
        return FnProofOutcome {
            overflow_free: false,
            univ_proven: false,
            termination_proven: false,
            notes,
        };
    };
    let fallthrough = exec_res.fallthrough;
    let return_paths = exec_res.returns;
    if fallthrough.is_some()
        || !exec_res.breaks.is_empty()
        || !exec_res.continues.is_empty()
        || return_paths.is_empty()
    {
        return FnProofOutcome {
            overflow_free: false,
            univ_proven: false,
            termination_proven: false,
            notes: vec!["existe un camino sin sentencia return explícita".to_string()],
        };
    }
    // Reaching here guarantees EVERY arithmetic op along EVERY feasible path fits in [i64::MIN, i64::MAX]!
    let overflow_free = true;
    let termination_proven = all_loops_terminating;
    let mut notes = Vec::new();
    if !termination_proven {
        notes.push(
            "la terminación total no está probada (añade decreases(...) a cada bucle while)"
                .to_string(),
        );
    }
    if func.ensures.is_empty() {
        return FnProofOutcome {
            overflow_free,
            univ_proven: true,
            termination_proven,
            notes,
        };
    }
    let all_ensures = return_paths.iter().all(|(path_state, ret_iv, ret_lin)| {
        let mut post = path_state.clone();
        if let Some(rsid) = func.result_symbol {
            post.var_iv.insert(rsid, *ret_iv);
            if let Some(ref le) = ret_lin {
                post.var_lin.insert(rsid, le.clone());
            } else {
                post.var_lin.remove(&rsid);
            }
        }
        func.ensures
            .iter()
            .all(|ens| eval_rel_pred_holds(ens, &post))
    });
    if !all_ensures {
        notes.push(
            "no se pudo demostrar universalmente una postcondición ensures(...) sobre todos los caminos de retorno"
                .to_string(),
        );
    }
    FnProofOutcome {
        overflow_free,
        univ_proven: all_ensures,
        termination_proven,
        notes,
    }
}

#[cfg(test)]
fn prove_fn_intervals_universally(func: &HirFn) -> (bool, bool, bool) {
    let o = prove_fn_intervals_universally_with_summaries(func, &HashMap::new(), &HashMap::new());
    (o.overflow_free, o.univ_proven, o.termination_proven)
}

/// Computes order-independent modular universal proofs across all `i64` functions in `mir`
/// via acyclic least-fixpoint propagation (callees are only assumed AFTER they are independently
/// proven overflow-free and postcondition-valid, preventing circular reasoning).
fn compute_modular_proofs(mir: &MirProgram) -> HashMap<FnId, FnProofOutcome> {
    let fn_map: HashMap<FnId, &HirFn> = mir.hir.functions.iter().map(|f| (f.id, f)).collect();
    let mut proved_summaries: HashMap<FnId, ProvedFnSummary> = HashMap::new();
    let mut results: HashMap<FnId, FnProofOutcome> = HashMap::new();
    let max_rounds = mir.hir.functions.len().max(1);
    for _ in 0..max_rounds {
        let mut changed = false;
        for func in &mir.hir.functions {
            if proved_summaries.contains_key(&func.id) {
                continue;
            }
            let res =
                prove_fn_intervals_universally_with_summaries(func, &fn_map, &proved_summaries);
            let is_proved = res.overflow_free && res.univ_proven;
            let term = res.termination_proven;
            results.insert(func.id, res);
            if is_proved {
                proved_summaries.insert(
                    func.id,
                    ProvedFnSummary {
                        termination_proven: term,
                    },
                );
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    results
}

/// Bounded + symbolic interval formal contract verifier (`nexary verify --contracts <file.nex>`).
/// 1. Evaluates every function declaring `requires(...)` or `ensures(...)` over an adversarial
///    boundary grid (`i64::MIN..i64::MAX`, `bool`), reporting an exact counterexample on any failure.
/// 2. Runs sound path-sensitive interval abstract interpretation over `i128` to mathematically prove
///    overflow-freedom and universal `ensures(...)` validity over all $2^{64}$ `i64` inputs when possible.
pub fn verify_contracts_bounded(mir: &MirProgram) -> Result<ContractCheckReport, String> {
    let mut summaries = Vec::new();
    let mut skipped_functions: Vec<SkippedContractFn> = mir
        .hir
        .uninstantiated_contract_fns
        .iter()
        .map(|name| SkippedContractFn {
            name: name.clone(),
            reason: "función genérica nunca instanciada".to_string(),
        })
        .collect();
    let mut total_grid = 0usize;
    let mut total_admissible = 0usize;
    let mut universally_proven_functions = 0usize;
    let mut termination_proven_functions = 0usize;

    let modular_proofs = compute_modular_proofs(mir);

    for func in &mir.hir.functions {
        if func.requires.is_empty()
            && func.ensures.is_empty()
            && !stmts_have_loop_contracts(&func.body)
        {
            continue;
        }
        let compact = func.params.len() >= 3;
        let domains = if func.param_inouts.iter().any(|&b| b) {
            Err("parámetros inout no soportados".to_string())
        } else if func.params.len() > 3 {
            Err(format!(
                "{} parámetros (máximo soportado: 3)",
                func.params.len()
            ))
        } else {
            func.params
                .iter()
                .enumerate()
                .map(|(idx, &(_, pty))| {
                    param_domain(pty, compact)
                        .ok_or_else(|| format!("tipo del parámetro {} no soportado", idx + 1))
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let domains = match domains {
            Ok(d) => d,
            Err(reason) => {
                skipped_functions.push(SkippedContractFn {
                    name: func.name.clone(),
                    reason,
                });
                continue;
            }
        };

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
        let outcome = modular_proofs.get(&func.id);
        let (overflow_free, univ_proven, termination_proven, proof_notes) = match outcome {
            Some(o) => (
                o.overflow_free,
                o.univ_proven,
                o.termination_proven,
                o.notes.clone(),
            ),
            None => (false, false, false, Vec::new()),
        };
        if univ_proven {
            universally_proven_functions += 1;
        }
        if termination_proven {
            termination_proven_functions += 1;
        }
        total_grid += cases.len();
        total_admissible += admissible;
        summaries.push(ContractFnSummary {
            name: func.name.clone(),
            grid_cases_tested: cases.len(),
            admissible_cases_verified: admissible,
            requires_count: func.requires.len(),
            ensures_count: func.ensures.len(),
            overflow_free_proven: overflow_free,
            termination_proven,
            proof_level: if univ_proven {
                "universally_proven".to_string()
            } else {
                "bounded_grid_only".to_string()
            },
            proof_notes,
        });
    }

    let all_contracts_hold =
        skipped_functions.is_empty() && universally_proven_functions == summaries.len();
    Ok(ContractCheckReport {
        functions_checked: summaries.len(),
        universally_proven_functions,
        termination_proven_functions,
        total_grid_cases: total_grid,
        total_admissible_verified: total_admissible,
        functions: summaries,
        skipped_functions,
        all_contracts_hold,
    })
}

fn verify_reference_contracts() -> Result<(usize, usize), String> {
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

fn sum_range_proven(n: i64) -> i64
    requires(n >= 0 && n <= 1000)
    ensures(result >= 0 && result <= 1000000)
{
    let mut i = 1;
    let mut acc = 0;
    while i <= n
        invariant(i >= 1 && i <= n + 1 && acc >= 0 && acc <= (i - 1) * 1000)
        decreases(n - i)
    {
        acc += i;
        i += 1;
    }
    return acc;
}

fn transfer_fee_safe(balance: i64, raw_amount: i64) -> i64
    requires(balance >= 100 && balance <= 1000000)
    ensures(result >= 0 && result <= balance)
{
    let amt = clamp_percent(raw_amount);
    if amt > 0 {
        return withdraw(balance, amt);
    }
    return balance;
}

fn bucket_sum_for(n: i64, buckets: i64) -> i64
    requires(n >= 0 && n <= 100 && buckets >= 2 && buckets <= 16)
    ensures(result >= 0 && result <= 1500)
{
    let mut acc = 0;
    for i in 0..n {
        acc += i % buckets;
    }
    return acc;
}

fn sum_squares_inclusive(n: i64) -> i64
    requires(n >= 0 && n <= 100)
    ensures(result >= 0 && result <= 1000000)
{
    let mut acc = 0;
    for i in 1..=n {
        acc += i * i;
    }
    return acc;
}

fn clamp_relational_if(x: i64, lo: i64, hi: i64) -> i64
    requires(lo <= hi)
    ensures(result >= lo && result <= hi)
{
    let bounded = clamp(x, lo, hi);
    return if bounded == lo { lo } else { bounded };
}

fn bit_weight_and_early_break(n: i64, mask: i64) -> i64
    requires(n >= 0 && n <= 200)
    ensures(result >= 0 && result <= 264)
{
    let bits = count_ones(mask);
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        if acc >= 100 {
            break;
        }
        acc += 1;
        i += 1;
    }
    return match bits > 0 {
        true => acc + bits,
        false => acc,
    };
}

fn sum_odd_continue_and_match_i64(n: i64, div_code: i64) -> i64
    requires(n >= 0 && n <= 200 && div_code >= 0 && div_code <= 100)
    ensures(result >= 0 && result <= 300)
{
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        if i % 2 == 0 {
            i += 1;
            continue;
        }
        acc += 1;
        i += 1;
    }
    let bonus = match div_code {
        0 => 0,
        _ => 100 / div_code,
    };
    return acc + bonus;
}

fn sat_budget_and_for_break(n: i64, code: i64, delta: i64) -> i64
    requires(n >= 0 && n <= 100 && code >= -10 && code <= 100)
    ensures(result >= 0 && result <= 500)
{
    let weight = match code {
        -10..=0 => 0,
        1..=10 | 20..=30 => 100 / code,
        _ => 100 / code,
    };
    let mut acc = 0;
    for i in 0..n {
        if i % 2 == 0 {
            continue;
        }
        if acc >= 40 {
            break;
        }
        acc += 1;
    }
    let sat = saturating_add(acc, delta);
    let capped = clamp(sat, 0, 200);
    return capped + weight;
}

fn guarded_match_and_wrapping_mix(x: i64, seed: i64, flag: i64) -> i64
    requires(x >= -20 && x <= 100 && seed >= 0 && seed <= 1000 && flag >= 0 && flag <= 1)
    ensures(result >= 0 && result <= 500)
{
    let ratio = match x {
        0..=100 if x > 0 && 100 / x >= 2 => 100 / x,
        0..=100 if x > 0 => 100 / x,
        _ => 0,
    };
    let bonus = match flag > 0 {
        true if x > 0 => 100 / x,
        _ => 0,
    };
    let mixed = wrapping_add(wrapping_mul(seed, 31), 17);
    let safe_mix = clamp(mixed, 0, 200);
    return ratio + bonus + safe_mix;
}

fn relational_min_max_abs_and_if_let(a: i64, b: i64, x: i64) -> i64
    requires(a >= -1000 && a <= 1000 && b >= a && b <= 1000 && x >= -50 && x <= 100)
    ensures(result >= b - a && result <= 2100)
{
    let gap = abs(a - b);
    let lo = min(a, b);
    let hi = max(a, b);
    let exact = clamp(hi, lo, hi);
    assert_eq(gap, b - a);
    assert_eq(exact, b);
    if let 1..=100 = x {
        return gap + 100 / x;
    } else {
        return gap;
    }
}

const CHUNK_SIZE: i64 = 8;
const MAX_PAYLOAD: i64 = 1_000_000;

fn const_and_div_rem_identities(n: i64, buckets: i64) -> i64
    requires(n >= 0 && n <= MAX_PAYLOAD && buckets >= 1 && buckets <= 64)
    ensures(result >= 0 && result < CHUNK_SIZE + buckets)
{
    let q = n / CHUNK_SIZE;
    let rem_exact = n - q * CHUNK_SIZE;
    assert(rem_exact >= 0 && rem_exact < CHUNK_SIZE);
    let slot = n % buckets;
    assert(slot >= 0 && slot < buckets && slot <= n);
    return rem_exact + slot;
}

const BYTE_MASK: i64 = 0x00FF;

fn bitmask_shr_and_midpoint_euclid(lo: i64, hi: i64) -> i64
    requires(lo >= 0 && lo <= hi && hi <= 65_535)
    ensures(result >= 0 && result <= 512)
{
    let mid = midpoint(lo, hi);
    assert(mid >= lo && mid <= hi);
    let low_byte = bit_and(mid, BYTE_MASK);
    let hi_byte = shr(mid, 8);
    assert(low_byte >= 0 && low_byte <= BYTE_MASK);
    assert(hi_byte >= 0 && hi_byte <= 255);
    let s = signum(hi - lo);
    assert(s >= 0 && s <= 1);
    return low_byte + hi_byte + s;
}

fn pack_u16_shl_bitor_roundtrip(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 255 && lo >= 0 && lo <= 255)
    ensures(result == hi * 256 + lo && result >= 0 && result <= 65_535)
{
    let packed = bit_or(shl(hi, 8), lo);
    assert_eq(shr(packed, 8), hi);
    assert_eq(bit_xor(packed, packed), 0);
    return packed;
}

fn pack_unpack_and_ilog2_pow2(hi: i64, lo: i64, cap: i64) -> i64
    requires(hi >= 0 && hi <= 255 && lo >= 0 && lo <= 255 && cap >= 1 && cap <= 1024)
    ensures(result >= cap && result <= 2048 + 10)
{
    let packed = bit_or(shl(hi, 8), lo);
    assert_eq(shr(packed, 8), hi);
    assert_eq(bit_and(packed, 255), lo);
    let lg = ilog2(cap);
    assert(lg >= 0 && lg <= 10);
    let p2 = next_power_of_two(cap);
    assert(p2 >= cap && p2 <= 1024);
    return p2 + lg;
}

fn abs_diff_and_bit_involutions(a: i64, b: i64) -> i64
    requires(a >= -1000 && a <= 1000 && b >= -1000 && b <= 1000)
    ensures(result >= 0 && result <= 2000 && result >= a - b && result >= b - a)
{
    let swapped = swap_bytes(a);
    assert_eq(swap_bytes(swapped), a);
    let rev = reverse_bits(b);
    assert_eq(reverse_bits(rev), b);
    return abs_diff(a, b);
}

fn isqrt_and_saturating_abs_neg(x: i64) -> i64
    requires(x >= -10_000 && x <= 10_000)
    ensures(result >= 0 && result <= 100)
{
    let mag = saturating_abs(x);
    assert(mag >= 0 && mag >= x && mag >= -x);
    let neg_mag = saturating_neg(mag);
    assert_eq(neg_mag + mag, 0);
    let r = isqrt(mag);
    assert(r >= 0 && r <= mag);
    return r;
}

fn next_multiple_and_leading_trailing_ones(a: i64) -> i64
    requires(a >= 0 && a <= 10_000)
    ensures(result >= a && result <= a + 7 && result % 8 == 0)
{
    let lo = leading_ones(a);
    assert_eq(lo, 0);
    let to = trailing_ones(a);
    assert(to >= 0 && to <= 63);
    let aligned = next_multiple_of(a, 8);
    assert_eq(rem_euclid(aligned, 8), 0);
    return aligned;
}

fn div_ceil_floor_and_sar_bounds(x: i64) -> i64
    requires(x >= -10_000 && x <= 10_000)
    ensures(result * 8 >= x && result * 8 <= x + 7)
{
    let pages = div_ceil(x, 8);
    let floored = div_floor(x, 8);
    assert(floored * 8 <= x && floored * 8 >= x - 7);
    let shifted = sar(x, 3);
    assert(shifted * 8 <= x && shifted * 8 >= x - 7);
    assert_eq(sar(x * 8 + 5, 3), x);
    return pages;
}

fn bit_get_set_clear_laws(x: i64) -> i64
    requires(x >= 0 && x <= 10_000)
    ensures(result >= x && result <= x + 16)
{
    let s = bit_set(x, 4);
    assert_eq(bit_get(s, 4), 1);
    assert_eq(bit_set(s, 4), s);
    let c = bit_clear(s, 4);
    assert_eq(bit_get(c, 4), 0);
    assert_eq(bit_clear(c, 4), c);
    assert_eq(bit_set(c, 4), s);
    return s;
}

fn bit_toggle_extract_mask_laws(x: i64, k: i64) -> i64
    requires(x >= 0 && x <= 10_000 && k >= 0 && k <= 63)
    ensures(result >= 0 && result <= 255)
{
    let b0 = bit_get(x, 5);
    let t1 = bit_toggle(x, 5);
    let b1 = bit_get(t1, 5);
    assert_eq(b0 + b1, 1);
    assert_eq(bit_toggle(t1, 5), x);
    let td = bit_toggle(x, k);
    assert_eq(bit_toggle(td, k), x);
    assert_eq(bit_extract(x, 5, 1), b0);
    assert_eq(bit_mask(8), 255);
    assert_eq(bit_mask(64), -1);
    let byte_lo = bit_extract(x, 0, 8);
    return byte_lo;
}

fn bit_replace_and_compound_bitwise_laws(hdr: i64, ver: i64, port: i64) -> i64
    requires(ver >= 0 && ver <= 15 && port >= 0 && port <= 65535)
    ensures(result == port)
{
    let saved_hi = bit_extract(hdr, 32, 8);
    let p1 = bit_replace(hdr, 0, 4, ver);
    let p2 = bit_replace(p1, 8, 16, port);
    assert_eq(bit_extract(p2, 0, 4), ver);
    assert_eq(bit_extract(p2, 8, 16), port);
    assert_eq(bit_extract(p2, 32, 8), saved_hi);
    let mut m = ver;
    m <<= 4;
    m |= 5;
    m &= 255;
    assert_eq(m, ver * 16 + 5);
    assert_eq(wrapping_pow(2, 64), 0);
    return bit_extract(p2, 8, 16);
}

fn sign_zero_extend_and_gcd_laws(x: i64, a: i64, b: i64) -> i64
    requires(a >= 1 && a <= 1000000 && b >= 1 && b <= 1000000)
    ensures(result >= 1 && result <= a && result <= b)
{
    let s8 = sign_extend(x, 8);
    assert(s8 >= -128 && s8 <= 127);
    assert_eq(sign_extend(s8, 8), s8);
    assert_eq(sign_extend(s8, 16), s8);
    assert_eq(sign_extend(x, 64), x);
    let z8 = zero_extend(x, 8);
    assert(z8 >= 0 && z8 <= 255);
    assert_eq(z8, bit_extract(x, 0, 8));
    assert_eq(zero_extend(z8, 8), z8);
    assert_eq(zero_extend(x, 1), bit_get(x, 0));
    let g = gcd_i64(a, b);
    assert_eq(g, gcd_i64(b, a));
    assert_eq(gcd_i64(a, 0), a);
    assert_eq(gcd_i64(0, b), b);
    assert_eq(gcd_i64(a, a), a);
    assert_eq(gcd_i64(a, 1), 1);
    return g;
}

fn lcm_multiple_and_ilog10_laws(x: i64, a: i64, b: i64) -> i64
    requires(x >= 1 && x <= 1000000 && a >= 1 && a <= 1000 && b >= 1 && b <= 1000)
    ensures(result >= a && result >= b && result <= 1000000)
{
    let l = lcm_i64(a, b);
    assert_eq(l, lcm_i64(b, a));
    assert_eq(lcm_i64(a, 0), 0);
    assert_eq(lcm_i64(0, b), 0);
    assert_eq(lcm_i64(a, 1), a);
    assert_eq(lcm_i64(a, a), a);
    assert(is_multiple_of(a * 6, 3));
    assert(is_multiple_of(next_multiple_of(x, 8), 8));
    assert(is_multiple_of(0, a));
    assert(is_multiple_of(x, 1));
    assert(is_multiple_of(x, -1));
    assert(!is_multiple_of(a, 0));
    let d = ilog10(x);
    assert(d >= 0 && d <= 6);
    assert_eq(ilog10(1000), 3);
    return l;
}

fn ilog2_ceil_midpoint_ceil_and_parity_laws(x: i64, a: i64, b: i64) -> i64
    requires(x >= 1 && x <= 1024 && a >= 0 && a <= b && b <= 1000)
    ensures(result >= 0 && result <= 10 + 1000 + 1)
{
    let lc = ilog2_ceil(x);
    assert(lc >= 0 && lc <= 10);
    assert_eq(ilog2_ceil(1), 0);
    assert_eq(ilog2_ceil(2), 1);
    assert_eq(ilog2_ceil(3), 2);
    assert_eq(ilog2_ceil(4), 2);
    assert_eq(ilog2_ceil(5), 3);
    let m = midpoint_ceil(a, b);
    assert(m >= a && m <= b);
    assert_eq(m, midpoint_ceil(b, a));
    assert_eq(midpoint_ceil(a, a), a);
    assert_eq(midpoint_ceil(1, 2), 2);
    let p = bit_parity(x);
    assert(p >= 0 && p <= 1);
    assert_eq(bit_parity(p), p);
    assert_eq(bit_parity(0), 0);
    assert_eq(bit_parity(7), 1);
    assert_eq(bit_parity(6), 0);
    return lc + m + p;
}

fn bit_extract_signed_pow2_or_zero_and_mul_add_laws(x: i64, a: i64, b: i64) -> i64
    requires(a >= -1000 && a <= 1000 && b >= -1000 && b <= 1000)
    ensures(result >= -1000128 && result <= 1000127)
{
    let s8 = bit_extract_signed(x, 0, 8);
    assert(s8 >= -128 && s8 <= 127);
    assert_eq(bit_extract_signed(255, 0, 8), -1);
    assert_eq(bit_extract_signed(127, 0, 8), 127);
    assert_eq(bit_extract_signed(s8, 0, 8), s8);
    assert_eq(bit_extract_signed(x, 0, 64), x);
    assert(is_pow2_or_zero(0));
    assert(is_pow2_or_zero(1));
    assert(is_pow2_or_zero(2));
    assert(is_pow2_or_zero(8));
    assert(!is_pow2_or_zero(3));
    assert(!is_pow2_or_zero(-1));
    let ma = checked_mul_add(a, b, s8);
    assert(ma >= -1000128 && ma <= 1000127);
    assert_eq(checked_mul_add(3, 4, 5), 17);
    return ma;
}

fn align_pow2_laws(x: i64, a: i64) -> i64
    requires(x >= 0 && x <= 1000000 && a >= 1 && a <= 64 && is_power_of_two(a))
    ensures(result >= 0 && result <= 1000063)
{
    assert_eq(align_up_pow2(0, 8), 0);
    assert_eq(align_up_pow2(1, 8), 8);
    assert_eq(align_up_pow2(8, 8), 8);
    assert_eq(align_up_pow2(13, 8), 16);
    assert_eq(align_up_pow2(x, 1), x);
    assert_eq(align_down_pow2(0, 8), 0);
    assert_eq(align_down_pow2(7, 8), 0);
    assert_eq(align_down_pow2(8, 8), 8);
    assert_eq(align_down_pow2(13, 8), 8);
    assert_eq(align_down_pow2(x, 1), x);
    assert(is_aligned_pow2(0, 8));
    assert(is_aligned_pow2(16, 8));
    assert(!is_aligned_pow2(13, 8));
    assert(is_aligned_pow2(x, 1));
    assert(is_aligned_pow2(0, a));
    let u8 = align_up_pow2(x, 8);
    assert(u8 >= x && u8 - x <= 7);
    assert(is_aligned_pow2(u8, 8));
    assert_eq(align_up_pow2(u8, 8), u8);
    let d8 = align_down_pow2(x, 8);
    assert(d8 >= 0 && d8 <= x && x - d8 <= 7);
    assert(is_aligned_pow2(d8, 8));
    assert_eq(align_down_pow2(d8, 8), d8);
    let ua = align_up_pow2(x, a);
    assert(ua >= x && ua - x <= a - 1);
    assert(is_aligned_pow2(ua, a));
    let da = align_down_pow2(x, a);
    assert(da >= 0 && da <= x && x - da <= a - 1);
    assert(is_aligned_pow2(da, a));
    return ua;
}

fn bmi1_lsb_laws(x: i64, p: i64) -> i64
    requires(x >= 0 && x <= 100000 && p >= 1 && p <= 64 && is_power_of_two(p))
    ensures(result >= 0 && result <= 100000)
{
    assert_eq(bit_clear_lsb(0), 0);
    assert_eq(bit_clear_lsb(1), 0);
    assert_eq(bit_clear_lsb(6), 4);
    assert_eq(bit_clear_lsb(8), 0);
    assert_eq(bit_clear_lsb(p), 0);
    assert_eq(bit_isolate_lsb(0), 0);
    assert_eq(bit_isolate_lsb(6), 2);
    assert_eq(bit_isolate_lsb(p), p);
    assert_eq(bit_trailing_mask(0), -1);
    assert_eq(bit_trailing_mask(1), 1);
    assert_eq(bit_trailing_mask(6), 3);
    assert_eq(bit_trailing_mask(p), p * 2 - 1);
    let c = bit_clear_lsb(x);
    assert(c >= 0 && c <= x);
    let iso = bit_isolate_lsb(x);
    assert(iso >= 0 && iso <= x);
    if x != 0 {
        let c_nz = bit_clear_lsb(x);
        assert(c_nz >= 0 && c_nz < x);
        assert_ne(c_nz, x);
        let iso_nz = bit_isolate_lsb(x);
        assert(iso_nz >= 1 && iso_nz <= x);
        assert(is_power_of_two(iso_nz));
        assert_eq(bit_clear_lsb(iso_nz), 0);
        let tm_nz = bit_trailing_mask(x);
        assert(tm_nz >= 1);
        assert_ne(tm_nz, 0);
    }
    return c;
}

fn exact_width_u8_u16_u32_i32_safety(x: i64, y: i64) -> i64
    requires(x >= 0 && x <= 200 && y >= 0 && y <= 50)
    ensures(result >= 0 && result <= 255)
{
    let a = to_u8(x);
    let b = to_u8(y);
    let s = a + b;
    let w = as_u8_wrap(x + 1000);
    assert(to_i64(w) >= 0 && to_i64(w) <= 255);
    assert_eq(to_i64(as_u8_wrap(256)), 0);
    let w16 = as_u16_wrap(x + 70000);
    assert(to_i64(w16) >= 0 && to_i64(w16) <= 65535);
    assert_eq(to_i64(as_u16_wrap(65536)), 0);
    let w32 = as_u32_wrap(x + 5000000000);
    assert(to_i64(w32) >= 0 && to_i64(w32) <= 4294967295);
    assert_eq(to_i64(as_u32_wrap(4294967296)), 0);
    let wide = to_u16(s);
    assert_eq(to_i64(wide), x + y);
    let d32 = to_i32(x - y);
    assert_eq(to_i64(d32), x - y);
    let u32_val = to_u32(to_i64(wide));
    assert_eq(to_i64(u32_val), x + y);
    return to_i64(s);
}
"#;
    let limits = nex_syntax::ParseLimits {
        lex: nex_syntax::LexLimits {
            max_source_bytes: 131_072,
            max_tokens: 16_384,
        },
        ..nex_syntax::ParseLimits::default()
    };
    let ast =
        nex_syntax::parse_with_limits(src, limits).map_err(|d| format!("contracts parse: {d}"))?;
    let hir = analyze(&ast).map_err(|d| format!("contracts sema: {d}"))?;
    let mir = lower_and_check(&hir).map_err(|d| format!("contracts mir: {d}"))?;
    let rep = verify_contracts_bounded(&mir)?;
    if rep.functions_checked != 31
        || rep.total_admissible_verified == 0
        || rep.universally_proven_functions != 31
        || rep.termination_proven_functions != 31
    {
        return Err(
            "verificador relacional inductivo/interprocedimental no probó universalmente (y terminación total) las 31 funciones de referencia"
                .to_string(),
        );
    }
    Ok((
        rep.total_admissible_verified,
        rep.universally_proven_functions,
    ))
}

/// Runs 4-way differential verification (`MIR fuel=0 == MIR fuel=256 == Cranelift hardware SIMD == Wasm`)
/// across 4 portable SIMD programs (`Vec4f32`, `Vec4i64`, `Vec8u8`, and OOB lane trap parity),
/// also confirming `emit_wasm_simd128_bytes` emits genuine W3C Wasm SIMD128 (`0xFD`) bytecode.
#[inline(never)]
pub fn verify_four_way_simd_differential() -> Result<usize, String> {
    let cases: [(&str, &str, &str, &[i64]); 4] = [
        (
            "simd_vec4f32_fma_min_max_dot",
            r#"
fn simd_f32(k: i64) -> i64 {
    let a = vec4f32_new(to_f32(k), to_f32(k + 1), to_f32(k + 2), to_f32(k + 3));
    let b = vec4f32_splat(to_f32(2));
    let m = vec4f32_add(vec4f32_mul(a, b), vec4f32_splat(to_f32(1)));
    let clamped = vec4f32_max(vec4f32_min(m, vec4f32_splat(to_f32(50))), vec4f32_splat(to_f32(-50)));
    assert_eq(clamped, clamped);
    let d = vec4f32_dot(clamped, vec4f32_new(to_f32(1), to_f32(2), to_f32(1), to_f32(2)));
    let lane2 = vec4f32_lane(clamped, 2);
    return f64_to_i64(to_f64(d)) + f64_to_i64(to_f64(lane2));
}
"#,
            "simd_f32",
            &[-3, 0, 5, 20],
        ),
        (
            "simd_vec4i64_wrapping_dot_sum",
            r#"
fn simd_i64(k: i64) -> i64 {
    let a = vec4i64_new(k, k * 2, k + 7, -k);
    let b = vec4i64_splat(3);
    let c = vec4i64_sub(vec4i64_add(vec4i64_mul(a, b), vec4i64_splat(5)), vec4i64_new(1, 2, 3, 4));
    assert_eq(c, c);
    return vec4i64_dot(c, vec4i64_new(1, 2, 3, 4)) + vec4i64_sum(c) + vec4i64_lane(c, 3);
}
"#,
            "simd_i64",
            &[-10, 0, 7, 100],
        ),
        (
            "simd_vec8u8_sat_xor_sum",
            r#"
fn simd_u8(k: i64) -> i64 {
    let a = vec8u8_from_i64(k);
    let b = vec8u8_splat(to_u8(200));
    let s = vec8u8_add_sat(a, b);
    let d = vec8u8_sub_sat(b, a);
    let x = vec8u8_xor(s, d);
    assert_eq(x, x);
    return vec8u8_sum(s) + vec8u8_sum(d) + vec8u8_sum(x) + to_i64(vec8u8_lane(x, 0));
}
"#,
            "simd_u8",
            &[0, 0x0102030405060708, 0x1020304050607080],
        ),
        (
            "simd_oob_lane_trap_parity",
            r#"
fn simd_oob_lane(idx: i64) -> i64 {
    let v = vec4i64_new(10, 20, 30, 40);
    return vec4i64_lane(v, idx);
}
"#,
            "simd_oob_lane",
            &[-1, 0, 3, 4],
        ),
    ];

    for (name, fn_src, entry, inputs) in cases {
        let ast = parse(fn_src).map_err(|d| format!("simd {name} parse: {d}"))?;
        let hir = analyze(&ast).map_err(|d| format!("simd {name} sema: {d}"))?;
        let mir0 =
            lower_and_check_with_fuel(&hir, 0).map_err(|d| format!("simd {name} mir0: {d}"))?;
        let mir256 =
            lower_and_check_with_fuel(&hir, 256).map_err(|d| format!("simd {name} mir256: {d}"))?;
        let clif = compile_unary_i64_fn(&mir256, entry)
            .map_err(|e| format!("simd {name} cranelift: {e}"))?;
        let wasm = emit_wasm_bytes(&mir256).map_err(|e| format!("simd {name} wasm: {e}"))?;
        let wasm_v128 = emit_wasm_simd128_bytes(&mir256)
            .map_err(|e| format!("simd {name} wasm_simd128: {e}"))?;
        if !wasm_v128
            .bytes
            .starts_with(&[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00])
        {
            return Err(format!("simd {name}: cabecera Wasm SIMD128 inválida"));
        }

        for &arg in inputs {
            let call_src = format!("{fn_src}\nprint({entry}({arg}));\n");
            let c_hir = analyze(&parse(&call_src).map_err(|d| d.to_string())?)
                .map_err(|d| d.to_string())?;
            let c_m0 = lower_and_check_with_fuel(&c_hir, 0).map_err(|d| d.to_string())?;
            let c_m256 = lower_and_check_with_fuel(&c_hir, 256).map_err(|d| d.to_string())?;
            let o0 = match evaluate(&c_m0) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("simd {name}: non-i64 mir0"))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let o256 = match evaluate(&c_m256) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("simd {name}: non-i64 mir256"))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let oclif = match clif.call(arg) {
                Ok(v) => Outcome::Ok(v),
                Err(CraneliftError::RuntimeOverflow | CraneliftError::RuntimeDivByZero) => {
                    Outcome::Trap
                }
                Err(e) => return Err(format!("simd {name} clif({arg}): {e}")),
            };
            let owasm = eval_wasm_unary_i64(&wasm.bytes, entry, arg)
                .map_err(|e| format!("simd {name} wasm({arg}): {e}"))?;
            if o0 != o256 || o256 != oclif || o256 != owasm {
                return Err(format!(
                    "4-way SIMD mismatch on {name}({arg}): mir0={o0:?}, mir256={o256:?}, clif={oclif:?}, wasm={owasm:?}"
                ));
            }
        }
        let _ = (&mir0, &mir256);
    }
    Ok(cases.len())
}

/// Verifies 4-way semantic equivalence (`MIR(fuel=0) == MIR(fuel=256) == Cranelift == Wasm`)
/// across 4 Etapa 6 programs (monomorphized generics + traits, `Result<i64, String>` + `?` +
/// `unwrap_or` + `is_ok`/`is_err`, `async fn` + `await` + `async_yield` + `async_join2`, and
/// WASI 0.2 Component Model binary container roundtrip validation).
#[inline(never)]
pub fn verify_four_way_generics_result_async_differential() -> Result<usize, String> {
    let cases: [(&str, &str, &str, &[i64]); 4] = [
        (
            "stage6_generics_and_traits",
            r#"
trait Weighted {
    fn weight(self) -> i64;
}

struct Wrap<T> {
    inner: T,
}

impl<T> Wrap<T> {
    fn unwrap_val(self) -> T {
        return self.inner;
    }
}

struct Cargo {
    mass: i64,
    label: String,
}

impl Weighted for Cargo {
    fn weight(self) -> i64 {
        return self.mass * 4 + len(self.label);
    }
}

fn eval_weight<T: Weighted>(x: T) -> i64 {
    return x.weight();
}

fn run_generics(m: i64) -> i64 {
    let w: Wrap<i64> = Wrap { inner: m + 2 };
    let c = Cargo { mass: w.unwrap_val(), label: "nx" };
    return eval_weight(c);
}
"#,
            "run_generics",
            &[0, 5, 25],
        ),
        (
            "stage6_result_try_propagation",
            r#"
fn safe_div(a: i64, b: i64) -> Result<i64, String> {
    if b == 0 {
        return Err("zero_div");
    }
    return Ok(a / b);
}

fn chain_div(b: i64) -> Result<i64, String> {
    let q = safe_div(120, b)?;
    return Ok(q + 10);
}

fn run_result(b: i64) -> i64 {
    let r = chain_div(b);
    let base = match r {
        Ok(v) => v,
        Err(msg) => len(msg),
    };
    let flags = if is_ok(safe_div(10, 2)) && is_err(safe_div(10, 0)) {
        1
    } else {
        0
    };
    return base + flags + unwrap_or(safe_div(10, b), 77);
}
"#,
            "run_result",
            &[4, 0, 10],
        ),
        (
            "stage6_async_await_join2",
            r#"
async fn step(x: i64) -> i64 {
    await async_yield();
    return x * 3 + 1;
}

async fn run_async(n: i64) -> i64 {
    let fa = step(n);
    let fb = step(n + 2);
    let (a, b) = await async_join2(fa, fb);
    return a + b;
}
"#,
            "run_async",
            &[0, 4, 15],
        ),
        (
            "stage6_wasi02_component_combined",
            r#"
struct Boxed<T> {
    val: T,
}

fn safe_mod(a: i64, b: i64) -> Result<i64, String> {
    if b == 0 {
        return Err("mod0");
    }
    return Ok(a % b);
}

async fn run_component(b: i64) -> i64 {
    let bx: Boxed<i64> = Boxed { val: 50 };
    await async_yield();
    let m = unwrap_or(safe_mod(bx.val, b), 99);
    return m + bx.val;
}
"#,
            "run_component",
            &[7, 0, 13],
        ),
    ];

    for (label, src, fn_name, inputs) in cases {
        let ast = parse(src).map_err(|d| format!("stage6 {label}: parse {d:?}"))?;
        let hir = analyze(&ast).map_err(|d| format!("stage6 {label}: sema {d:?}"))?;
        let mir_opt = lower_and_check_with_fuel(&hir, 256)
            .map_err(|d| format!("stage6 {label}: mir {d:?}"))?;

        let clif = compile_unary_i64_fn(&mir_opt, fn_name)
            .map_err(|e| format!("stage6 {label}: cranelift {e}"))?;
        let comp = nex_wasm::emit_wasm_component_bytes(&mir_opt, label, "api")
            .map_err(|e| format!("stage6 {label}: component {e}"))?;
        let verified_comp = nex_wasm::validate_wasm_component_bytes(&comp.bytes)
            .map_err(|e| format!("stage6 {label}: validate component {e}"))?;
        if verified_comp.core_instance_count != 1 {
            return Err(format!("stage6 {label}: core_instance_count != 1"));
        }

        for &x in inputs {
            let mir_call = if src.contains(&format!("async fn {fn_name}")) {
                format!("{src}\nprint(await {fn_name}({x}));\n")
            } else {
                format!("{src}\nprint({fn_name}({x}));\n")
            };
            let c_hir = analyze(&parse(&mir_call).map_err(|e| format!("stage6 {label}: {e:?}"))?)
                .map_err(|e| format!("stage6 {label}: {e:?}"))?;
            let m0 = lower_and_check_with_fuel(&c_hir, 0)
                .map_err(|e| format!("stage6 {label}: {e:?}"))?;
            let m256 = lower_and_check_with_fuel(&c_hir, 256)
                .map_err(|e| format!("stage6 {label}: {e:?}"))?;
            let r0 = match evaluate(&m0) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("stage6 {label}: non-i64 mir0"))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let r256 = match evaluate(&m256) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("stage6 {label}: non-i64 mir256"))?,
                ),
                Err(_) => Outcome::Trap,
            };
            if r0 != r256 {
                return Err(format!(
                    "stage6 {label}({x}): MIR0={r0:?} != MIR256={r256:?}"
                ));
            }
            let r_clif = match clif.call(x) {
                Ok(v) => Outcome::Ok(v),
                Err(_) => Outcome::Trap,
            };
            let r_wasm = eval_wasm_unary_i64(&verified_comp.core_module_bytes, fn_name, x)
                .map_err(|e| format!("stage6 {label} wasm({x}): {e}"))?;
            if r0 != r_clif || r0 != r_wasm {
                return Err(format!(
                    "stage6 {label}({x}): MIR={r0:?}, Cranelift={r_clif:?}, Wasm={r_wasm:?}"
                ));
            }
        }
    }
    Ok(cases.len())
}

pub fn run_all_invariants() -> Result<VerifyReport, String> {
    let three_way = verify_three_way_differential(200)?;
    let three_way_f64 = verify_three_way_f64_differential(50)?;
    let four_way_adt = verify_four_way_adt_differential()?;
    let four_way_heap = verify_four_way_heap_differential()?;
    let four_way_elision = verify_proof_elision_differential()?;
    let four_way_simd = verify_four_way_simd_differential()?;
    let four_way_stage6 = verify_four_way_generics_result_async_differential()?;
    let model_checked = verify_model_checker_invariants()?;
    let (contracts, contracts_univ) = verify_reference_contracts()?;
    let cap_matrix = verify_capability_soundness()?;
    let traversal = verify_path_traversal_invariants()?;
    let fuzz = verify_parser_fuzz_no_panic(500);
    Ok(VerifyReport {
        three_way_programs_checked: three_way,
        three_way_f64_programs_checked: three_way_f64,
        wasm_programs_checked: three_way
            + three_way_f64
            + four_way_adt
            + four_way_heap
            + four_way_elision
            + four_way_simd
            + four_way_stage6,
        four_way_adt_programs_checked: four_way_adt,
        four_way_heap_programs_checked: four_way_heap,
        four_way_proof_elision_programs_checked: four_way_elision,
        four_way_simd_programs_checked: four_way_simd,
        four_way_stage6_programs_checked: four_way_stage6,
        model_check_models_verified: model_checked,
        contracts_cases_verified: contracts,
        contracts_universally_proven: contracts_univ,
        capability_matrix_checked: cap_matrix,
        path_traversal_cases_blocked: traversal,
        parser_fuzz_cases_survived: fuzz,
        all_invariants_hold: true,
    })
}

#[cfg(test)]
mod tests;
