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
use nex_sema::{
    analyze, analyze_with_policy, BuiltinOp, FnId, HirExpr, HirExprKind, HirFn, HirMatchArm,
    HirMatchExprArm, HirPattern, HirStmt, HirStmtKind, SymbolId, TypeId,
};
use nex_shield::{AppManifest, CapabilityBroker};
use nex_syntax::{parse, BinaryOp, UnaryOp};
use nex_wasm::emit_wasm_bytes;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use wasmi::{Engine, Linker, Module, Store};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractCheckReport {
    pub functions_checked: usize,
    pub universally_proven_functions: usize,
    pub termination_proven_functions: usize,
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

    const fn point(v: i64) -> Self {
        Self {
            lo: v as i128,
            hi: v as i128,
        }
    }

    const fn is_empty(self) -> bool {
        self.lo > self.hi
    }

    const fn fits_i64(self) -> bool {
        !self.is_empty() && self.lo >= Self::I64_MIN && self.hi <= Self::I64_MAX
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

    fn checked_neg(self) -> Option<Self> {
        let res = Self {
            lo: self.hi.checked_neg()?,
            hi: self.lo.checked_neg()?,
        };
        res.fits_i64().then_some(res)
    }

    fn checked_div(self, other: Self) -> Option<Self> {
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
        res.fits_i64().then_some(res)
    }

    fn checked_rem(self, other: Self) -> Option<Self> {
        if other.lo <= 0 && other.hi >= 0 {
            return None; // Divisor interval includes 0
        }
        if self.lo <= Self::I64_MIN && other.lo <= -1 && other.hi >= -1 {
            return None; // i64::MIN % -1 overflows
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
        res.fits_i64().then_some(res)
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
    var_iv: HashMap<SymbolId, Interval>,
    var_lin: HashMap<SymbolId, LinearExpr>,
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
            var_iv: HashMap::new(),
            var_lin: HashMap::new(),
            feasible: true,
        };
        for &(sid, _) in params {
            let k = st.fresh_key(Interval::full_i64());
            st.var_iv.insert(sid, Interval::full_i64());
            st.var_lin.insert(sid, LinearExpr::from_key(k));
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
                            self.intersect_sym_interval(
                                k,
                                Interval {
                                    lo: Interval::I64_MIN,
                                    hi,
                                },
                            );
                        }
                    } else if a < 0 {
                        // -b * k + rest <= 0 (b = -a > 0) => b * k >= rest >= rest.lo => k >= ceil(rest.lo / b)
                        if let Some(b) = a.checked_neg() {
                            if let Some(neg_lo) = rest_iv.lo.checked_neg() {
                                let lo = neg_lo.div_euclid(b).saturating_neg();
                                self.intersect_sym_interval(
                                    k,
                                    Interval {
                                        lo,
                                        hi: Interval::I64_MAX,
                                    },
                                );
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
                        self.intersect_sym_interval(
                            key,
                            Interval {
                                lo: Interval::I64_MIN,
                                hi,
                            },
                        );
                    }
                } else if a < 0 {
                    // -b * x + c <= 0 (b = -a > 0)  =>  b * x >= c  =>  x >= ceil(c / b)
                    if let Some(b) = a.checked_neg() {
                        if let Some(neg_c) = expr.constant.checked_neg() {
                            let lo = neg_c.div_euclid(b).saturating_neg();
                            self.intersect_sym_interval(
                                key,
                                Interval {
                                    lo,
                                    hi: Interval::I64_MAX,
                                },
                            );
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
            var_iv,
            var_lin,
            feasible: true,
        }
    }
}

fn eval_linear_expr(expr: &HirExpr, state: &RelState) -> Option<LinearExpr> {
    match &expr.kind {
        HirExprKind::IntLit(v) => Some(LinearExpr::from_const(*v as i128)),
        HirExprKind::Var(sid) => state.var_lin.get(sid).cloned(),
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

#[inline(never)]
fn eval_rel_builtin(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitNot if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let res_iv = Interval {
                lo: (-a_iv.hi).checked_sub(1)?,
                hi: (-a_iv.lo).checked_sub(1)?,
            };
            let res_lin = a_lin
                .and_then(|al| al.scale(-1))
                .and_then(|neg| neg.add(&LinearExpr::from_const(-1)));
            let final_lin = match res_lin {
                Some(le) => Some(le),
                None => Some(LinearExpr::from_key(state.fresh_key(res_iv))),
            };
            res_iv.fits_i64().then_some((res_iv, final_lin))
        }
        BuiltinOp::CountOnes | BuiltinOp::LeadingZeros | BuiltinOp::TrailingZeros
            if args.len() == 1 && args[0].ty == TypeId::I64 =>
        {
            let (a_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let res_iv = if a_iv.lo == a_iv.hi {
                let c = i64::try_from(a_iv.lo).ok()?;
                let exact = match op {
                    BuiltinOp::CountOnes => i128::from(c.count_ones()),
                    BuiltinOp::LeadingZeros => i128::from(c.leading_zeros()),
                    BuiltinOp::TrailingZeros => i128::from(c.trailing_zeros()),
                    _ => unreachable!(),
                };
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            } else {
                match op {
                    BuiltinOp::CountOnes => {
                        let lo = if a_iv.lo > 0 || a_iv.hi < 0 { 1 } else { 0 };
                        let hi = if a_iv.lo >= 0 { 63 } else { 64 };
                        Interval { lo, hi }
                    }
                    BuiltinOp::LeadingZeros => {
                        if a_iv.hi < 0 {
                            return Some((
                                Interval { lo: 0, hi: 0 },
                                Some(LinearExpr::from_const(0)),
                            ));
                        } else if a_iv.lo >= 0 {
                            let lo_i64 = i64::try_from(a_iv.lo).ok()?;
                            let hi_i64 = i64::try_from(a_iv.hi).ok()?;
                            Interval {
                                lo: i128::from(hi_i64.leading_zeros()),
                                hi: i128::from(lo_i64.leading_zeros()),
                            }
                        } else {
                            Interval { lo: 0, hi: 64 }
                        }
                    }
                    BuiltinOp::TrailingZeros => {
                        let hi = if a_iv.lo > 0 || a_iv.hi < 0 { 63 } else { 64 };
                        Interval { lo: 0, hi }
                    }
                    _ => unreachable!(),
                }
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::RotateLeft | BuiltinOp::RotateRight
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (s_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if s_iv.lo < 0 || s_iv.hi > 63 {
                return None;
            }
            if s_iv.lo == 0 && s_iv.hi == 0 {
                return a_iv.fits_i64().then_some((a_iv, a_lin));
            }
            if a_iv.lo == a_iv.hi && s_iv.lo == s_iv.hi {
                let av = i64::try_from(a_iv.lo).ok()?;
                let sv = u32::try_from(s_iv.lo).ok()?;
                let exact = if op == BuiltinOp::RotateLeft {
                    i128::from((av as u64).rotate_left(sv) as i64)
                } else {
                    i128::from((av as u64).rotate_right(sv) as i64)
                };
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::SaturatingAdd | BuiltinOp::SaturatingSub | BuiltinOp::SaturatingMul
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (raw_lo, raw_hi) = match op {
                BuiltinOp::SaturatingAdd => {
                    (a_iv.lo.checked_add(b_iv.lo)?, a_iv.hi.checked_add(b_iv.hi)?)
                }
                BuiltinOp::SaturatingSub => {
                    (a_iv.lo.checked_sub(b_iv.hi)?, a_iv.hi.checked_sub(b_iv.lo)?)
                }
                BuiltinOp::SaturatingMul => {
                    let p1 = a_iv.lo.checked_mul(b_iv.lo)?;
                    let p2 = a_iv.lo.checked_mul(b_iv.hi)?;
                    let p3 = a_iv.hi.checked_mul(b_iv.lo)?;
                    let p4 = a_iv.hi.checked_mul(b_iv.hi)?;
                    (p1.min(p2).min(p3).min(p4), p1.max(p2).max(p3).max(p4))
                }
                _ => unreachable!(),
            };
            let res_iv = Interval {
                lo: raw_lo.clamp(Interval::I64_MIN, Interval::I64_MAX),
                hi: raw_hi.clamp(Interval::I64_MIN, Interval::I64_MAX),
            };
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            let no_saturation = raw_lo >= Interval::I64_MIN && raw_hi <= Interval::I64_MAX;
            let exact_lin = if no_saturation {
                match op {
                    BuiltinOp::SaturatingAdd => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.add(&bl),
                        _ => None,
                    },
                    BuiltinOp::SaturatingSub => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.sub(&bl),
                        _ => None,
                    },
                    BuiltinOp::SaturatingMul => {
                        if a_iv.lo == a_iv.hi {
                            b_lin.and_then(|bl| bl.scale(a_iv.lo))
                        } else if b_iv.lo == b_iv.hi {
                            a_lin.and_then(|al| al.scale(b_iv.lo))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };
            let final_lin =
                exact_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
            Some((res_iv, final_lin))
        }
        BuiltinOp::WrappingAdd | BuiltinOp::WrappingSub | BuiltinOp::WrappingMul
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            let (raw_lo, raw_hi) = match op {
                BuiltinOp::WrappingAdd => {
                    (a_iv.lo.checked_add(b_iv.lo)?, a_iv.hi.checked_add(b_iv.hi)?)
                }
                BuiltinOp::WrappingSub => {
                    (a_iv.lo.checked_sub(b_iv.hi)?, a_iv.hi.checked_sub(b_iv.lo)?)
                }
                BuiltinOp::WrappingMul => {
                    let p1 = a_iv.lo.checked_mul(b_iv.lo)?;
                    let p2 = a_iv.lo.checked_mul(b_iv.hi)?;
                    let p3 = a_iv.hi.checked_mul(b_iv.lo)?;
                    let p4 = a_iv.hi.checked_mul(b_iv.hi)?;
                    (p1.min(p2).min(p3).min(p4), p1.max(p2).max(p3).max(p4))
                }
                _ => unreachable!(),
            };
            let no_wrap = raw_lo >= Interval::I64_MIN && raw_hi <= Interval::I64_MAX;
            if no_wrap {
                let res_iv = Interval {
                    lo: raw_lo,
                    hi: raw_hi,
                };
                if res_iv.lo == res_iv.hi {
                    return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
                }
                let exact_lin = match op {
                    BuiltinOp::WrappingAdd => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.add(&bl),
                        _ => None,
                    },
                    BuiltinOp::WrappingSub => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.sub(&bl),
                        _ => None,
                    },
                    BuiltinOp::WrappingMul => {
                        if a_iv.lo == a_iv.hi {
                            b_lin.and_then(|bl| bl.scale(a_iv.lo))
                        } else if b_iv.lo == b_iv.hi {
                            a_lin.and_then(|al| al.scale(b_iv.lo))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let final_lin =
                    exact_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return Some((res_iv, final_lin));
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let av = i64::try_from(a_iv.lo).ok()?;
                let bv = i64::try_from(b_iv.lo).ok()?;
                let exact = i128::from(match op {
                    BuiltinOp::WrappingAdd => av.wrapping_add(bv),
                    BuiltinOp::WrappingSub => av.wrapping_sub(bv),
                    BuiltinOp::WrappingMul => av.wrapping_mul(bv),
                    _ => unreachable!(),
                });
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::PowI64 if args.len() == 2 && args[0].ty == TypeId::I64 => {
            let (b_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (e_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if e_iv.lo < 0 || e_iv.hi > 62 {
                return None;
            }
            let mut acc_lo = i128::MAX;
            let mut acc_hi = i128::MIN;
            for exp_k in e_iv.lo..=e_iv.hi {
                let k = u32::try_from(exp_k).ok()?;
                let (k_lo, k_hi) = if k == 0 {
                    (1i128, 1i128)
                } else {
                    let p_lo = b_iv.lo.checked_pow(k)?;
                    let p_hi = b_iv.hi.checked_pow(k)?;
                    if k % 2 == 0 {
                        let lo = if b_iv.lo <= 0 && b_iv.hi >= 0 {
                            0
                        } else {
                            p_lo.min(p_hi)
                        };
                        (lo, p_lo.max(p_hi))
                    } else {
                        (p_lo.min(p_hi), p_lo.max(p_hi))
                    }
                };
                let k_iv = Interval { lo: k_lo, hi: k_hi };
                if !k_iv.fits_i64() {
                    return None;
                }
                acc_lo = acc_lo.min(k_lo);
                acc_hi = acc_hi.max(k_hi);
            }
            let res_iv = Interval {
                lo: acc_lo,
                hi: acc_hi,
            };
            let rk = state.fresh_key(res_iv);
            res_iv
                .fits_i64()
                .then_some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Abs if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if a_iv.lo <= Interval::I64_MIN {
                return None;
            }
            if a_iv.lo >= 0 {
                return a_iv.fits_i64().then_some((a_iv, a_lin));
            }
            let abs_lo = if a_iv.lo <= 0 && a_iv.hi >= 0 {
                0
            } else {
                a_iv.lo.abs().min(a_iv.hi.abs())
            };
            let abs_hi = a_iv.lo.abs().max(a_iv.hi.abs());
            let res_iv = Interval {
                lo: abs_lo,
                hi: abs_hi,
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if a_iv.hi <= 0 {
                let neg_lin = a_lin.and_then(|al| al.scale(-1));
                let final_lin =
                    neg_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return Some((res_iv, final_lin));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // Sound universal properties of abs(a): abs(a) >= a  AND  abs(a) >= -a
                if let Some(d1) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d1);
                }
                if let Some(neg_al) = al.scale(-1) {
                    if let Some(d2) = neg_al.sub(&rlin) {
                        state.assume_linear_le_zero(&d2);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::Min | BuiltinOp::Max if args.len() == 2 && args[0].ty == TypeId::I64 => {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let a_le_b = a_iv.hi <= b_iv.lo
                || match (&a_lin, &b_lin) {
                    (Some(al), Some(bl)) => al
                        .sub(bl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if a_le_b {
                return if op == BuiltinOp::Min {
                    a_iv.fits_i64().then_some((a_iv, a_lin))
                } else {
                    b_iv.fits_i64().then_some((b_iv, b_lin))
                };
            }
            let b_le_a = b_iv.hi <= a_iv.lo
                || match (&a_lin, &b_lin) {
                    (Some(al), Some(bl)) => bl
                        .sub(al)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if b_le_a {
                return if op == BuiltinOp::Min {
                    b_iv.fits_i64().then_some((b_iv, b_lin))
                } else {
                    a_iv.fits_i64().then_some((a_iv, a_lin))
                };
            }
            let res_iv = if op == BuiltinOp::Min {
                Interval {
                    lo: a_iv.lo.min(b_iv.lo),
                    hi: a_iv.hi.min(b_iv.hi),
                }
            } else {
                Interval {
                    lo: a_iv.lo.max(b_iv.lo),
                    hi: a_iv.hi.max(b_iv.hi),
                }
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                if op == BuiltinOp::Min {
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if let Some(d) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d);
                }
            }
            if let Some(bl) = b_lin {
                if op == BuiltinOp::Min {
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if let Some(d) = bl.sub(&rlin) {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::Clamp if args.len() == 3 && args[0].ty == TypeId::I64 => {
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (lo_iv, lo_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (hi_iv, hi_lin) =
                eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            let lo_le_hi = lo_iv.hi <= hi_iv.lo
                || match (&lo_lin, &hi_lin) {
                    (Some(ll), Some(hl)) => ll
                        .sub(hl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if !lo_le_hi {
                return None;
            }
            let x_le_lo = x_iv.hi <= lo_iv.lo
                || match (&x_lin, &lo_lin) {
                    (Some(xl), Some(ll)) => xl
                        .sub(ll)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if x_le_lo {
                return lo_iv.fits_i64().then_some((lo_iv, lo_lin));
            }
            let x_ge_hi = x_iv.lo >= hi_iv.hi
                || match (&x_lin, &hi_lin) {
                    (Some(xl), Some(hl)) => hl
                        .sub(xl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if x_ge_hi {
                return hi_iv.fits_i64().then_some((hi_iv, hi_lin));
            }
            let lo_le_x = lo_iv.hi <= x_iv.lo
                || match (&lo_lin, &x_lin) {
                    (Some(ll), Some(xl)) => ll
                        .sub(xl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            let x_le_hi = x_iv.hi <= hi_iv.lo
                || match (&x_lin, &hi_lin) {
                    (Some(xl), Some(hl)) => xl
                        .sub(hl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if lo_le_x && x_le_hi {
                return x_iv.fits_i64().then_some((x_iv, x_lin));
            }
            let res_iv = Interval {
                lo: lo_iv.lo.max(x_iv.lo.min(hi_iv.lo)),
                hi: hi_iv.hi.min(x_iv.hi.max(lo_iv.hi)),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(ll) = lo_lin {
                if let Some(d) = ll.sub(&rlin) {
                    state.assume_linear_le_zero(&d);
                }
            }
            if let Some(hl) = hi_lin {
                if let Some(d) = rlin.sub(&hl) {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::BitAnd
        | BuiltinOp::Shr
        | BuiltinOp::Signum
        | BuiltinOp::Midpoint
        | BuiltinOp::DivEuclid
        | BuiltinOp::RemEuclid => {
            eval_rel_builtin_tier13(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Shl | BuiltinOp::BitOr | BuiltinOp::BitXor => {
            eval_rel_builtin_tier14(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Ilog2 | BuiltinOp::NextPowerOfTwo => {
            eval_rel_builtin_tier15(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::AbsDiff | BuiltinOp::SwapBytes | BuiltinOp::ReverseBits => {
            eval_rel_builtin_tier16(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Isqrt | BuiltinOp::SaturatingAbs | BuiltinOp::SaturatingNeg => {
            eval_rel_builtin_tier17(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::LeadingOnes | BuiltinOp::TrailingOnes | BuiltinOp::NextMultipleOf => {
            eval_rel_builtin_tier18(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::DivCeil | BuiltinOp::DivFloor | BuiltinOp::Sar => {
            eval_rel_builtin_tier19(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitGet | BuiltinOp::BitSet | BuiltinOp::BitClear => {
            eval_rel_builtin_tier20(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitToggle | BuiltinOp::BitMask | BuiltinOp::BitExtract => {
            eval_rel_builtin_tier21(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitReplace | BuiltinOp::WrappingPow => {
            eval_rel_builtin_tier22(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::SignExtend | BuiltinOp::ZeroExtend | BuiltinOp::GcdI64 => {
            eval_rel_builtin_tier23(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::LcmI64 | BuiltinOp::Ilog10 => {
            eval_rel_builtin_tier24(op, args, state, fn_map, proved, all_loops_terminating)
        }
        _ => None,
    }
}

#[inline(never)]
fn known_bits_from_interval(iv: Interval) -> (u64, u64) {
    if !iv.fits_i64() {
        return (0, 0);
    }
    if iv.lo == iv.hi {
        let v = iv.lo as i64 as u64;
        return (v, !v);
    }
    if (iv.lo >= 0 && iv.hi >= 0) || (iv.lo < 0 && iv.hi < 0) {
        let lo_u = iv.lo as i64 as u64;
        let hi_u = iv.hi as i64 as u64;
        let diff = lo_u ^ hi_u;
        let prefix_len = diff.leading_zeros();
        if prefix_len > 0 && prefix_len < 64 {
            let common_mask = !0u64 << (64 - prefix_len);
            return (lo_u & common_mask, (!lo_u) & common_mask);
        }
    }
    (0, 0)
}

#[inline(never)]
fn eval_rel_builtin_tier20(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (k_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    // Soundness: bit_get/bit_set/bit_clear trap NX300 unless 0 <= idx <= 63
    if !a_iv.fits_i64() || k_iv.lo < 0 || k_iv.hi > 63 {
        return None;
    }
    let (mut known_ones, mut known_zeros) = known_bits_from_interval(a_iv);
    if let Some(ref al) = a_lin {
        if al.constant == 0 && al.coeffs.len() == 1 {
            if let Some((&sk, &1)) = al.coeffs.iter().next() {
                if let Some(&(so, sz)) = state.sym_bits.get(&sk) {
                    known_ones |= so;
                    known_zeros |= sz;
                }
            }
        }
    }
    match op {
        BuiltinOp::BitGet => {
            eval_rel_bit_get_core(a_iv, a_lin.as_ref(), k_iv, known_ones, known_zeros, state)
        }
        BuiltinOp::BitSet => {
            if a_iv.lo == a_iv.hi && k_iv.lo == k_iv.hi {
                let exact = ((a_iv.lo as i64 as u64) | (1u64 << (k_iv.lo as u32))) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if k_iv.lo == k_iv.hi {
                let k = k_iv.lo as u32;
                let mask = 1u64 << k;
                // Idempotence: bit k already known 1 => bit_set(a, k) == a
                if (known_ones & mask) != 0 {
                    return Some((a_iv, a_lin));
                }
                let new_ones = known_ones | mask;
                let new_zeros = known_zeros & !mask;
                if k < 63 {
                    let delta = 1i128 << k;
                    let was_zero = (known_zeros & mask) != 0;
                    let res_iv = if was_zero {
                        Interval {
                            lo: a_iv.lo + delta,
                            hi: a_iv.hi + delta,
                        }
                    } else if a_iv.lo >= 0 {
                        Interval {
                            lo: a_iv.lo.max(delta),
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    } else {
                        Interval {
                            lo: a_iv.lo,
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    };
                    if !res_iv.fits_i64() {
                        return None;
                    }
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    state.sym_bits.insert(rk, (new_ones, new_zeros));
                    if let Some(al) = a_lin {
                        if was_zero {
                            // Exact equality: rk == al + 2^k
                            if let Some(al_plus) = al.add(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_plus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_plus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else {
                            // Monotonic bounds: al <= rk <= al + 2^k
                            if let Some(d1) = al.sub(&rlin) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = rlin
                                .sub(&al)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                // k == 63: sets sign bit => result strictly negative [-2^63, -1]
                let res_iv = Interval {
                    lo: Interval::I64_MIN,
                    hi: -1,
                };
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (new_ones, new_zeros));
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if k_iv.hi < 63 && a_iv.lo >= 0 {
                Interval {
                    lo: a_iv.lo,
                    hi: (a_iv.hi + (1i128 << (k_iv.hi as u32))).min(Interval::I64_MAX),
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitClear => {
            if a_iv.lo == a_iv.hi && k_iv.lo == k_iv.hi {
                let exact = ((a_iv.lo as i64 as u64) & !(1u64 << (k_iv.lo as u32))) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if k_iv.lo == k_iv.hi {
                let k = k_iv.lo as u32;
                let mask = 1u64 << k;
                // Idempotence: bit k already known 0 => bit_clear(a, k) == a
                if (known_zeros & mask) != 0 {
                    return Some((a_iv, a_lin));
                }
                let new_ones = known_ones & !mask;
                let new_zeros = known_zeros | mask;
                if k < 63 {
                    let delta = 1i128 << k;
                    let was_one = (known_ones & mask) != 0;
                    let res_iv = if was_one {
                        Interval {
                            lo: a_iv.lo - delta,
                            hi: a_iv.hi - delta,
                        }
                    } else if a_iv.lo >= 0 {
                        Interval {
                            lo: (a_iv.lo - delta).max(0),
                            hi: a_iv.hi,
                        }
                    } else {
                        Interval {
                            lo: (a_iv.lo - delta).max(Interval::I64_MIN),
                            hi: a_iv.hi,
                        }
                    };
                    if !res_iv.fits_i64() {
                        return None;
                    }
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    state.sym_bits.insert(rk, (new_ones, new_zeros));
                    if let Some(al) = a_lin {
                        if was_one {
                            // Exact equality: rk == al - 2^k
                            if let Some(al_minus) = al.sub(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_minus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_minus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else {
                            // Monotonic bounds: al - 2^k <= rk <= al
                            if let Some(d1) = rlin.sub(&al) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = al
                                .sub(&rlin)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                // k == 63: clears sign bit => non-negative [0, 2^63 - 1]
                let res_iv = Interval {
                    lo: 0,
                    hi: Interval::I64_MAX,
                };
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (new_ones, new_zeros));
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if k_iv.hi < 63 && a_iv.lo >= 0 {
                Interval {
                    lo: (a_iv.lo - (1i128 << (k_iv.hi as u32))).max(0),
                    hi: a_iv.hi,
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn single_sym_key(lin: Option<&LinearExpr>) -> Option<SymKey> {
    let al = lin?;
    if al.constant == 0 && al.coeffs.len() == 1 {
        if let Some((&sk, &1)) = al.coeffs.iter().next() {
            return Some(sk);
        }
    }
    None
}

#[inline(never)]
fn known_bits_of_val(iv: Interval, lin: Option<&LinearExpr>, state: &RelState) -> (u64, u64) {
    let (mut ones, mut zeros) = known_bits_from_interval(iv);
    if let Some(sk) = single_sym_key(lin) {
        if let Some(&(so, sz)) = state.sym_bits.get(&sk) {
            ones |= so;
            zeros |= sz;
        }
    }
    (ones, zeros)
}

#[inline(never)]
fn eval_rel_bit_get_core(
    a_iv: Interval,
    a_lin: Option<&LinearExpr>,
    k_iv: Interval,
    known_ones: u64,
    known_zeros: u64,
    state: &mut RelState,
) -> Option<(Interval, Option<LinearExpr>)> {
    if !a_iv.fits_i64() || k_iv.lo < 0 || k_iv.hi > 63 {
        return None;
    }
    if k_iv.lo == k_iv.hi {
        let k = k_iv.lo as u32;
        let mask = 1u64 << k;
        if (known_ones & mask) != 0 {
            return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
        }
        if (known_zeros & mask) != 0 {
            return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
        }
        if let Some(sk) = single_sym_key(a_lin) {
            let mut cur_sk = sk;
            for _ in 0..8 {
                let Some(rec) = state.sym_replace.get(&cur_sk).cloned() else {
                    break;
                };
                if k >= rec.off && k < rec.off + rec.width {
                    if rec.width == 1 && rec.val_iv.lo >= 0 && rec.val_iv.hi <= 1 {
                        return Some((rec.val_iv, rec.val_lin));
                    }
                    break;
                }
                if let Some(bsk) = single_sym_key(rec.base_lin.as_ref()) {
                    cur_sk = bsk;
                } else {
                    break;
                }
            }
            if let Some(&bk) = state.sym_bit_get.get(&(cur_sk, k)) {
                return Some((Interval { lo: 0, hi: 1 }, Some(LinearExpr::from_key(bk))));
            }
            if let Some((prev_k, _, orig_lin)) = state.sym_toggle_inv.get(&cur_sk).cloned() {
                if prev_k.coeffs.is_empty() && prev_k.constant == i128::from(k) {
                    if let Some(orig_sk) = single_sym_key(Some(&orig_lin)) {
                        let orig_bk = match state.sym_bit_get.get(&(orig_sk, k)).copied() {
                            Some(existing) => existing,
                            None => {
                                let bk = state.fresh_key(Interval { lo: 0, hi: 1 });
                                state.sym_bits.insert(bk, (0, !1u64));
                                state.sym_bit_get.insert((orig_sk, k), bk);
                                bk
                            }
                        };
                        let comp = LinearExpr::from_const(1).sub(&LinearExpr::from_key(orig_bk));
                        return Some((Interval { lo: 0, hi: 1 }, comp));
                    }
                }
            }
            let res_iv = Interval { lo: 0, hi: 1 };
            let rk = state.fresh_key(res_iv);
            state.sym_bits.insert(rk, (0, !1u64));
            state.sym_bit_get.insert((cur_sk, k), rk);
            return Some((res_iv, Some(LinearExpr::from_key(rk))));
        }
    }
    let res_iv = Interval { lo: 0, hi: 1 };
    let rk = state.fresh_key(res_iv);
    state.sym_bits.insert(rk, (0, !1u64));
    Some((res_iv, Some(LinearExpr::from_key(rk))))
}

#[inline(never)]
fn eval_rel_builtin_tier21(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitToggle => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (k_iv, k_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_toggle traps NX300 unless 0 <= k <= 63
            if !a_iv.fits_i64() || k_iv.lo < 0 || k_iv.hi > 63 {
                return None;
            }
            // Involution: bit_toggle(bit_toggle(x, k), k) == x (constant or symbolic k)
            if let Some(sk) = single_sym_key(a_lin.as_ref()) {
                if let Some((prev_k_lin, orig_iv, orig_lin)) =
                    state.sym_toggle_inv.get(&sk).cloned()
                {
                    let same_k = match &k_lin {
                        Some(kl) => {
                            *kl == prev_k_lin
                                || kl
                                    .sub(&prev_k_lin)
                                    .and_then(|d| d.bound_in(state))
                                    .is_some_and(|iv| iv.lo == 0 && iv.hi == 0)
                        }
                        None => false,
                    };
                    if same_k {
                        return Some((orig_iv, Some(orig_lin)));
                    }
                }
            }
            if a_iv.lo == a_iv.hi && k_iv.lo == k_iv.hi {
                let exact = ((a_iv.lo as i64 as u64) ^ (1u64 << (k_iv.lo as u32))) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            let (known_ones, known_zeros) = known_bits_of_val(a_iv, a_lin.as_ref(), state);
            if k_iv.lo == k_iv.hi {
                let k = k_iv.lo as u32;
                let mask = 1u64 << k;
                let was_one = (known_ones & mask) != 0;
                let was_zero = (known_zeros & mask) != 0;
                let (new_ones, new_zeros) = if was_one {
                    (known_ones & !mask, known_zeros | mask)
                } else if was_zero {
                    (known_ones | mask, known_zeros & !mask)
                } else {
                    (known_ones & !mask, known_zeros & !mask)
                };
                if k < 63 {
                    let delta = 1i128 << k;
                    let res_iv = if was_one {
                        Interval {
                            lo: a_iv.lo - delta,
                            hi: a_iv.hi - delta,
                        }
                    } else if was_zero {
                        Interval {
                            lo: a_iv.lo + delta,
                            hi: a_iv.hi + delta,
                        }
                    } else if a_iv.lo >= 0 {
                        Interval {
                            lo: (a_iv.lo - delta).max(0),
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    } else {
                        Interval {
                            lo: (a_iv.lo - delta).max(Interval::I64_MIN),
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    };
                    if !res_iv.fits_i64() {
                        return None;
                    }
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    state.sym_bits.insert(rk, (new_ones, new_zeros));
                    if let Some(al) = a_lin {
                        state.sym_toggle_inv.insert(
                            rk,
                            (LinearExpr::from_const(i128::from(k)), a_iv, al.clone()),
                        );
                        if was_one {
                            if let Some(al_minus) = al.sub(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_minus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_minus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else if was_zero {
                            if let Some(al_plus) = al.add(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_plus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_plus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else {
                            // al - 2^k <= rk <= al + 2^k
                            if let Some(d1) = al
                                .sub(&rlin)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = rlin
                                .sub(&al)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                // k == 63: toggles sign bit
                let res_iv = if was_one {
                    Interval {
                        lo: 0,
                        hi: Interval::I64_MAX,
                    }
                } else if was_zero {
                    Interval {
                        lo: Interval::I64_MIN,
                        hi: -1,
                    }
                } else {
                    Interval::full_i64()
                };
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (new_ones, new_zeros));
                if let Some(al) = a_lin {
                    state
                        .sym_toggle_inv
                        .insert(rk, (LinearExpr::from_const(63), a_iv, al));
                }
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if k_iv.hi < 63 && a_iv.lo >= 0 {
                let delta = 1i128 << (k_iv.hi as u32);
                Interval {
                    lo: (a_iv.lo - delta).max(0),
                    hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            if let (Some(kl), Some(al)) = (k_lin, a_lin) {
                state.sym_toggle_inv.insert(rk, (kl, a_iv, al));
            }
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitMask => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (n_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_mask traps NX300 unless 0 <= n <= 64
            if n_iv.lo < 0 || n_iv.hi > 64 {
                return None;
            }
            if n_iv.lo == n_iv.hi {
                let n = n_iv.lo as u32;
                let exact = if n == 64 {
                    -1i64
                } else {
                    ((1u64 << n) - 1) as i64
                };
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            let known_ones = if n_iv.lo == 0 {
                0u64
            } else {
                (1u64 << (n_iv.lo as u32)) - 1
            };
            if n_iv.hi <= 63 {
                let lo = (1i128 << (n_iv.lo as u32)) - 1;
                let hi = (1i128 << (n_iv.hi as u32)) - 1;
                let res_iv = Interval { lo, hi };
                let known_zeros = !((1u64 << (n_iv.hi as u32)) - 1);
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (known_ones, known_zeros));
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = Interval {
                lo: -1,
                hi: Interval::I64_MAX,
            };
            let rk = state.fresh_key(res_iv);
            if known_ones != 0 {
                state.sym_bits.insert(rk, (known_ones, 0));
            }
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitExtract => {
            if args.len() != 3
                || args[0].ty != TypeId::I64
                || args[1].ty != TypeId::I64
                || args[2].ty != TypeId::I64
            {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (off_iv, _) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (w_iv, _) = eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_extract traps unless 0 <= off <= 64, 0 <= w <= 64, off + w <= 64
            if !x_iv.fits_i64()
                || off_iv.lo < 0
                || off_iv.hi > 64
                || w_iv.lo < 0
                || w_iv.hi > 64
                || off_iv.hi + w_iv.hi > 64
            {
                return None;
            }
            eval_rel_bit_extract_core(x_iv, x_lin, off_iv, w_iv, state)
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_bit_extract_core(
    x_iv: Interval,
    x_lin: Option<LinearExpr>,
    off_iv: Interval,
    w_iv: Interval,
    state: &mut RelState,
) -> Option<(Interval, Option<LinearExpr>)> {
    if w_iv.lo == 0 && w_iv.hi == 0 {
        return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
    }
    if w_iv.lo == 64 && w_iv.hi == 64 {
        return Some((x_iv, x_lin));
    }
    if x_iv.lo == x_iv.hi && off_iv.lo == off_iv.hi && w_iv.lo == w_iv.hi {
        let off = off_iv.lo as u32;
        let w = w_iv.lo as u32;
        let exact = (((x_iv.lo as i64 as u64) >> off) & ((1u64 << w) - 1)) as i64;
        return Some((
            Interval::point(exact),
            Some(LinearExpr::from_const(i128::from(exact))),
        ));
    }
    let (known_ones, known_zeros) = known_bits_of_val(x_iv, x_lin.as_ref(), state);
    if w_iv.lo == 1 && w_iv.hi == 1 {
        return eval_rel_bit_get_core(x_iv, x_lin.as_ref(), off_iv, known_ones, known_zeros, state);
    }
    if w_iv.hi <= 63 {
        if off_iv.lo == off_iv.hi && w_iv.lo == w_iv.hi {
            let off = off_iv.lo as u32;
            let w = w_iv.lo as u32;
            let m = (1u64 << w) - 1;
            // Walk `sym_replace` chain for exact round-trip or disjoint field preservation
            let mut cur_iv = x_iv;
            let mut cur_lin = x_lin.clone();
            for _ in 0..8 {
                let Some(sk) = single_sym_key(cur_lin.as_ref()) else {
                    break;
                };
                let Some(rec) = state.sym_replace.get(&sk).cloned() else {
                    break;
                };
                if off == rec.off && w == rec.width {
                    if rec.val_iv.lo >= 0 && rec.val_iv.hi <= i128::from(m) {
                        return Some((rec.val_iv, rec.val_lin));
                    }
                    break;
                }
                if off + w <= rec.off || rec.off + rec.width <= off {
                    cur_iv = rec.base_iv;
                    cur_lin = rec.base_lin;
                } else {
                    break;
                }
            }
            if off == 0 && cur_iv.lo >= 0 && cur_iv.hi <= i128::from(m) {
                return Some((cur_iv, cur_lin));
            }
            if let Some(csk) = single_sym_key(cur_lin.as_ref()) {
                if let Some(&ek) = state.sym_bit_extract.get(&(csk, off, w)) {
                    let eiv = state.sym_intervals.get(&ek).copied().unwrap_or(Interval {
                        lo: 0,
                        hi: i128::from(m),
                    });
                    return Some((eiv, Some(LinearExpr::from_key(ek))));
                }
            }
            let (ck_ones, ck_zeros) = known_bits_of_val(cur_iv, cur_lin.as_ref(), state);
            let eff_ones = known_ones | ck_ones;
            let eff_zeros = known_zeros | ck_zeros;
            let res_ones = (eff_ones >> off) & m;
            let res_zeros = ((eff_zeros >> off) & m) | !m;
            let lo = i128::from(res_ones);
            let hi = i128::from(!res_zeros);
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            state.sym_bits.insert(rk, (res_ones, res_zeros));
            if let Some(csk) = single_sym_key(cur_lin.as_ref()) {
                state.sym_bit_extract.insert((csk, off, w), rk);
            }
            return Some((res_iv, Some(LinearExpr::from_key(rk))));
        }
        let hi = (1i128 << (w_iv.hi as u32)) - 1;
        let res_iv = Interval { lo: 0, hi };
        let high_zeros = !((1u64 << (w_iv.hi as u32)) - 1);
        let rk = state.fresh_key(res_iv);
        state.sym_bits.insert(rk, (0, high_zeros));
        return Some((res_iv, Some(LinearExpr::from_key(rk))));
    }
    let res_iv = Interval::full_i64();
    let rk = state.fresh_key(res_iv);
    Some((res_iv, Some(LinearExpr::from_key(rk))))
}

#[inline(never)]
fn eval_rel_builtin_tier22(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitReplace => {
            if args.len() != 4
                || args[0].ty != TypeId::I64
                || args[1].ty != TypeId::I64
                || args[2].ty != TypeId::I64
                || args[3].ty != TypeId::I64
            {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (off_iv, _) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (w_iv, _) = eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            let (val_iv, val_lin) =
                eval_rel_expr(&args[3], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_replace traps unless 0 <= off, w <= 64 and off + w <= 64
            if !x_iv.fits_i64()
                || !val_iv.fits_i64()
                || off_iv.lo < 0
                || off_iv.hi > 64
                || w_iv.lo < 0
                || w_iv.hi > 64
                || off_iv.hi + w_iv.hi > 64
            {
                return None;
            }
            if w_iv.lo == 0 && w_iv.hi == 0 {
                return Some((x_iv, x_lin));
            }
            if w_iv.lo == 64 && w_iv.hi == 64 {
                return Some((val_iv, val_lin));
            }
            if x_iv.lo == x_iv.hi
                && off_iv.lo == off_iv.hi
                && w_iv.lo == w_iv.hi
                && val_iv.lo == val_iv.hi
            {
                let off = off_iv.lo as u32;
                let w = w_iv.lo as u32;
                let m = (1u64 << w) - 1;
                let cleared = (x_iv.lo as i64 as u64) & !(m << off);
                let inserted = ((val_iv.lo as i64 as u64) & m) << off;
                let exact = (cleared | inserted) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if off_iv.lo == off_iv.hi && w_iv.lo == w_iv.hi {
                let off = off_iv.lo as u32;
                let w = w_iv.lo as u32;
                let (x_o, x_z) = known_bits_of_val(x_iv, x_lin.as_ref(), state);
                let (v_o, v_z) = known_bits_of_val(val_iv, val_lin.as_ref(), state);
                let m = (1u64 << w) - 1;
                let field_mask = m << off;
                let res_ones = (x_o & !field_mask) | ((v_o & m) << off);
                let res_zeros = (x_z & !field_mask) | ((v_z & m) << off);
                let sign_bit = 1u64 << 63;
                let res_iv = if (res_zeros & sign_bit) != 0 {
                    let lo = i128::from(res_ones);
                    let hi = i128::from(!res_zeros);
                    if lo == hi {
                        return Some((
                            Interval::point(lo as i64),
                            Some(LinearExpr::from_const(lo)),
                        ));
                    }
                    Interval { lo, hi }
                } else if (res_ones & sign_bit) != 0 {
                    let lo = i128::from(res_ones as i64);
                    let hi = i128::from((!res_zeros) as i64);
                    if lo == hi {
                        return Some((
                            Interval::point(lo as i64),
                            Some(LinearExpr::from_const(lo)),
                        ));
                    }
                    Interval { lo, hi }
                } else {
                    Interval::full_i64()
                };
                let rk = state.fresh_key(res_iv);
                if res_ones != 0 || res_zeros != 0 {
                    state.sym_bits.insert(rk, (res_ones, res_zeros));
                }
                state.sym_replace.insert(
                    rk,
                    ReplaceRecord {
                        base_iv: x_iv,
                        base_lin: x_lin,
                        off,
                        width: w,
                        val_iv,
                        val_lin,
                    },
                );
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = Interval::full_i64();
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::WrappingPow => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (b_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (e_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: wrapping_pow traps NX300 if exp < 0
            if !b_iv.fits_i64() || !e_iv.fits_i64() || e_iv.lo < 0 {
                return None;
            }
            if e_iv.lo == 0 && e_iv.hi == 0 {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            if b_iv.lo == 1 && b_iv.hi == 1 {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            if b_iv.lo == 0 && b_iv.hi == 0 && e_iv.lo >= 1 {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            if b_iv.lo == b_iv.hi && e_iv.lo == e_iv.hi {
                let mut acc: i64 = 1;
                let mut b = b_iv.lo as i64;
                let mut e = e_iv.lo as i64;
                while e > 0 {
                    if (e & 1) != 0 {
                        acc = acc.wrapping_mul(b);
                    }
                    e >>= 1;
                    if e > 0 {
                        b = b.wrapping_mul(b);
                    }
                }
                return Some((
                    Interval::point(acc),
                    Some(LinearExpr::from_const(i128::from(acc))),
                ));
            }
            let res_iv = Interval::full_i64();
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier23(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::SignExtend => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: sign_extend traps unless 1 <= bits <= 64
            if !x_iv.fits_i64() || !b_iv.fits_i64() || b_iv.lo < 1 || b_iv.hi > 64 {
                return None;
            }
            if b_iv.lo == 64 && b_iv.hi == 64 {
                return Some((x_iv, x_lin));
            }
            if x_iv.lo == x_iv.hi && b_iv.lo == b_iv.hi {
                let sh = (64 - b_iv.lo) as u32;
                let exact = (x_iv.lo as i64).wrapping_shl(sh) >> sh;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if b_iv.lo == b_iv.hi {
                let b = b_iv.lo as u32;
                let min_b: i128 = -(1i128 << (b - 1));
                let max_b: i128 = (1i128 << (b - 1)) - 1;
                // Already within signed b-bit range => exact identity (gives idempotence & widening)
                if x_iv.lo >= min_b && x_iv.hi <= max_b {
                    return Some((x_iv, x_lin));
                }
                let (x_o, x_z) = known_bits_of_val(x_iv, x_lin.as_ref(), state);
                let low_mask = (1u64 << b) - 1;
                let sign_bit = 1u64 << (b - 1);
                let upper_mask = !low_mask;
                let (res_ones, res_zeros, res_iv) = if (x_z & sign_bit) != 0 {
                    let o = x_o & low_mask;
                    let z = (x_z & low_mask) | upper_mask;
                    let lo = i128::from(o).max(0);
                    let hi = i128::from(!z).min(max_b);
                    (o, z, Interval { lo, hi })
                } else if (x_o & sign_bit) != 0 {
                    let o = (x_o & low_mask) | upper_mask;
                    let z = x_z & low_mask;
                    let lo = i128::from(o as i64).max(min_b);
                    let hi = i128::from((!z) as i64).min(-1);
                    (o, z, Interval { lo, hi })
                } else {
                    (
                        x_o & low_mask,
                        x_z & low_mask,
                        Interval {
                            lo: min_b,
                            hi: max_b,
                        },
                    )
                };
                if res_iv.lo == res_iv.hi {
                    return Some((
                        Interval::point(res_iv.lo as i64),
                        Some(LinearExpr::from_const(res_iv.lo)),
                    ));
                }
                let rk = state.fresh_key(res_iv);
                if res_ones != 0 || res_zeros != 0 {
                    state.sym_bits.insert(rk, (res_ones, res_zeros));
                }
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if b_iv.hi <= 63 {
                let bh = b_iv.hi as u32;
                Interval {
                    lo: -(1i128 << (bh - 1)),
                    hi: (1i128 << (bh - 1)) - 1,
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::ZeroExtend => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: zero_extend traps unless 1 <= bits <= 64
            if !x_iv.fits_i64() || !b_iv.fits_i64() || b_iv.lo < 1 || b_iv.hi > 64 {
                return None;
            }
            eval_rel_bit_extract_core(x_iv, x_lin, Interval::point(0), b_iv, state)
        }
        BuiltinOp::GcdI64 => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Soundness: gcd_i64 traps iff mathematical gcd == 2^63, i.e. (MIN, 0), (0, MIN), or (MIN, MIN)
            let a_can_be_min = a_iv.lo <= Interval::I64_MIN;
            let b_can_be_min = b_iv.lo <= Interval::I64_MIN;
            let a_can_be_zero = a_iv.lo <= 0 && a_iv.hi >= 0;
            let b_can_be_zero = b_iv.lo <= 0 && b_iv.hi >= 0;
            if (a_can_be_min && (b_can_be_zero || b_can_be_min)) || (b_can_be_min && a_can_be_zero)
            {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let mut u = (a_iv.lo as i64).unsigned_abs();
                let mut v = (b_iv.lo as i64).unsigned_abs();
                while v != 0 {
                    let r = u % v;
                    u = v;
                    v = r;
                }
                let exact = u as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            // gcd(a, 0) == |a|
            if b_iv.lo == 0 && b_iv.hi == 0 {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            // gcd(0, b) == |b|
            if a_iv.lo == 0 && a_iv.hi == 0 {
                if b_iv.lo >= 0 {
                    return Some((b_iv, b_lin));
                }
                if b_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -b_iv.hi,
                            hi: -b_iv.lo,
                        },
                        b_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            // gcd(a, a) == |a|
            if a_lin.is_some() && a_lin == b_lin {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            // gcd(a, +-1) == 1, gcd(+-1, b) == 1
            if (b_iv.lo == 1 && b_iv.hi == 1)
                || (b_iv.lo == -1 && b_iv.hi == -1)
                || (a_iv.lo == 1 && a_iv.hi == 1)
                || (a_iv.lo == -1 && a_iv.hi == -1)
            {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            // Commutativity canonicalization on symbolic keys
            let sym_pair = match (
                single_sym_key(a_lin.as_ref()),
                single_sym_key(b_lin.as_ref()),
            ) {
                (Some(ka), Some(kb)) => {
                    let pair = if ka.0 <= kb.0 { (ka, kb) } else { (kb, ka) };
                    if let Some(&gk) = state.sym_gcd.get(&pair) {
                        let giv = state.sym_intervals.get(&gk).copied().unwrap_or(Interval {
                            lo: 0,
                            hi: Interval::I64_MAX,
                        });
                        return Some((giv, Some(LinearExpr::from_key(gk))));
                    }
                    Some(pair)
                }
                _ => None,
            };
            let abs_lo = |iv: Interval| -> i128 {
                if iv.lo >= 0 {
                    iv.lo
                } else if iv.hi <= 0 {
                    -iv.hi
                } else {
                    0
                }
            };
            let abs_hi = |iv: Interval| -> i128 { iv.lo.abs().max(iv.hi.abs()) };
            let alo = abs_lo(a_iv);
            let ahi = abs_hi(a_iv);
            let blo = abs_lo(b_iv);
            let bhi = abs_hi(b_iv);
            let lo = if alo > 0 || blo > 0 { 1 } else { 0 };
            let hi = if alo > 0 && blo > 0 {
                ahi.min(bhi)
            } else if alo > 0 {
                ahi
            } else if blo > 0 {
                bhi
            } else {
                ahi.max(bhi)
            }
            .min(Interval::I64_MAX);
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            if let Some(pair) = sym_pair {
                state.sym_gcd.insert(pair, rk);
            }
            // Relational upper bounds: gcd(a, b) <= |a| when a != 0, gcd(a, b) <= |b| when b != 0
            if a_iv.lo >= 1 {
                if let Some(ref al) = a_lin {
                    if let Some(diff) = LinearExpr::from_key(rk).sub(al) {
                        state.assume_linear_le_zero(&diff);
                    }
                }
            } else if a_iv.hi <= -1 && a_iv.lo > Interval::I64_MIN {
                if let Some(ref al) = a_lin {
                    if let Some(sum) = LinearExpr::from_key(rk).add(al) {
                        state.assume_linear_le_zero(&sum);
                    }
                }
            }
            if b_iv.lo >= 1 {
                if let Some(ref bl) = b_lin {
                    if let Some(diff) = LinearExpr::from_key(rk).sub(bl) {
                        state.assume_linear_le_zero(&diff);
                    }
                }
            } else if b_iv.hi <= -1 && b_iv.lo > Interval::I64_MIN {
                if let Some(ref bl) = b_lin {
                    if let Some(sum) = LinearExpr::from_key(rk).add(bl) {
                        state.assume_linear_le_zero(&sum);
                    }
                }
            }
            let tightened = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            Some((tightened, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier24(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::LcmI64 => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness gate: both operands must fit in i64.
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Constant fold with exact checked lcm (returns None on overflow).
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let ua = (a_iv.lo as i64).unsigned_abs();
                let ub = (b_iv.lo as i64).unsigned_abs();
                if ua == 0 || ub == 0 {
                    return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                }
                let mut u = ua;
                let mut v = ub;
                while v != 0 {
                    let r = u % v;
                    u = v;
                    v = r;
                }
                let lcm_u128 = u128::from(ua / u).checked_mul(u128::from(ub))?;
                let exact = i64::try_from(lcm_u128).ok()?;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            // lcm(a, 0) == 0 and lcm(0, b) == 0 (total even when the other operand is i64::MIN).
            if (b_iv.lo == 0 && b_iv.hi == 0) || (a_iv.lo == 0 && a_iv.hi == 0) {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            let a_is_unit = (a_iv.lo == 1 && a_iv.hi == 1) || (a_iv.lo == -1 && a_iv.hi == -1);
            let b_is_unit = (b_iv.lo == 1 && b_iv.hi == 1) || (b_iv.lo == -1 && b_iv.hi == -1);
            let same_lin = a_lin.is_some() && a_lin == b_lin;
            let unit_a_safe = a_is_unit && b_iv.lo > Interval::I64_MIN;
            let unit_b_safe = b_is_unit && a_iv.lo > Interval::I64_MIN;
            let self_safe = same_lin && a_iv.lo > Interval::I64_MIN;

            // Exact algebraic special cases when |result| <= i64::MAX is guaranteed.
            if unit_a_safe {
                if b_iv.lo >= 0 {
                    return Some((b_iv, b_lin));
                }
                if b_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -b_iv.hi,
                            hi: -b_iv.lo,
                        },
                        b_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            if unit_b_safe {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            if self_safe {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }

            // Compute |lo|, |hi| safely in i128 (i64::MIN.abs() == 1i128 << 63).
            let abs_lo = |iv: Interval| -> i128 {
                if iv.lo >= 0 {
                    iv.lo
                } else if iv.hi <= 0 {
                    -iv.hi
                } else {
                    0
                }
            };
            let abs_hi = |iv: Interval| -> i128 { iv.lo.abs().max(iv.hi.abs()) };
            let ahi = abs_hi(a_iv);
            let bhi = abs_hi(b_iv);

            // Sound overflow gate for non-constant cases.
            let prod_opt = ahi.checked_mul(bhi);
            let prod_safe = prod_opt.is_some_and(|p| p <= Interval::I64_MAX);
            if !prod_safe && !unit_a_safe && !unit_b_safe && !self_safe {
                return None;
            }

            // Commutativity canonicalization via sym_lcm on sorted (ka, kb).
            let sym_pair = match (
                single_sym_key(a_lin.as_ref()),
                single_sym_key(b_lin.as_ref()),
            ) {
                (Some(ka), Some(kb)) => {
                    let pair = if ka.0 <= kb.0 { (ka, kb) } else { (kb, ka) };
                    if let Some(&lk) = state.sym_lcm.get(&pair) {
                        let liv = state.sym_intervals.get(&lk).copied().unwrap_or(Interval {
                            lo: 0,
                            hi: Interval::I64_MAX,
                        });
                        return Some((liv, Some(LinearExpr::from_key(lk))));
                    }
                    Some(pair)
                }
                _ => None,
            };

            let alo = abs_lo(a_iv);
            let blo = abs_lo(b_iv);
            let both_nonzero = alo > 0 && blo > 0;
            let lo = if both_nonzero { alo.max(blo).max(1) } else { 0 };
            let hi = if unit_a_safe {
                bhi
            } else if unit_b_safe || self_safe {
                ahi
            } else {
                prod_opt.map_or(Interval::I64_MAX, |p| p.min(Interval::I64_MAX))
            };
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            if let Some(pair) = sym_pair {
                state.sym_lcm.insert(pair, rk);
            }
            // Relational lower bounds when both operands are definitely non-zero: lcm(a, b) >= |a| and >= |b|.
            if both_nonzero {
                let rlin = LinearExpr::from_key(rk);
                if a_iv.lo >= 1 {
                    if let Some(diff) = a_lin.as_ref().and_then(|al| al.sub(&rlin)) {
                        state.assume_linear_le_zero(&diff);
                    }
                } else if a_iv.hi <= -1 && a_iv.lo > Interval::I64_MIN {
                    if let Some(diff) = a_lin
                        .as_ref()
                        .and_then(|al| al.neg())
                        .and_then(|na| na.sub(&rlin))
                    {
                        state.assume_linear_le_zero(&diff);
                    }
                }
                if b_iv.lo >= 1 {
                    if let Some(diff) = b_lin.as_ref().and_then(|bl| bl.sub(&rlin)) {
                        state.assume_linear_le_zero(&diff);
                    }
                } else if b_iv.hi <= -1 && b_iv.lo > Interval::I64_MIN {
                    if let Some(diff) = b_lin
                        .as_ref()
                        .and_then(|bl| bl.neg())
                        .and_then(|nb| nb.sub(&rlin))
                    {
                        state.assume_linear_le_zero(&diff);
                    }
                }
            }
            let tightened = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            Some((tightened, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Ilog10 => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            // Soundness trap gate: ilog10 traps unless x >= 1.
            if !x_iv.fits_i64() || x_iv.lo < 1 {
                return None;
            }
            let lo = i128::from((x_iv.lo as u64).ilog10());
            let hi = i128::from((x_iv.hi as u64).ilog10());
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_is_multiple_of(a_expr: &HirExpr, b_expr: &HirExpr, state: &RelState) -> Option<bool> {
    let eval_arg = |expr: &HirExpr| -> Option<(Interval, Option<LinearExpr>)> {
        if let Some(lin) = eval_linear_expr(expr, state) {
            if let Some(iv) = lin.bound_in(state) {
                return Some((iv, Some(lin)));
            }
        }
        let empty_fns = HashMap::new();
        let empty_proved = HashMap::new();
        let mut st = state.clone();
        let mut term_dummy = true;
        eval_rel_expr(expr, &mut st, &empty_fns, &empty_proved, &mut term_dummy)
    };
    let (a_iv, a_lin) = eval_arg(a_expr)?;
    let (b_iv, _) = eval_arg(b_expr)?;
    // Constant fold (a, b) using exact total formula.
    if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
        let a = a_iv.lo;
        let b = b_iv.lo;
        let holds = if b == 0 {
            a == 0
        } else if b == 1 || b == -1 {
            true
        } else {
            a.rem_euclid(b) == 0
        };
        return Some(holds);
    }
    // b == 1 || b == -1 => true (even for a == i64::MIN).
    if (b_iv.lo == 1 && b_iv.hi == 1) || (b_iv.lo == -1 && b_iv.hi == -1) {
        return Some(true);
    }
    // a == 0 => true (including is_multiple_of(0, 0)).
    if a_iv.lo == 0 && a_iv.hi == 0 {
        return Some(true);
    }
    // b == 0 && a != 0 => false.
    if b_iv.lo == 0 && b_iv.hi == 0 && (a_iv.lo > 0 || a_iv.hi < 0) {
        return Some(false);
    }
    // Linear divisibility: for constant non-zero b, if constant and every coeff are multiples of b => true.
    if b_iv.lo == b_iv.hi && b_iv.lo != 0 {
        let b = b_iv.lo;
        if let Some(ref lin) = a_lin {
            if lin.constant.rem_euclid(b) == 0 && lin.coeffs.values().all(|c| c.rem_euclid(b) == 0)
            {
                return Some(true);
            }
        }
    }
    None
}

#[inline(never)]
fn i128_div_ceil_exact(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r != 0 && (r ^ b) >= 0 {
        q + 1
    } else {
        q
    }
}

#[inline(never)]
fn i128_div_floor_exact(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r != 0 && (r ^ b) < 0 {
        q - 1
    } else {
        q
    }
}

#[inline(never)]
fn eval_rel_builtin_tier19(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (b_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() || !b_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::DivCeil | BuiltinOp::DivFloor => {
            // Soundness: divisor must exclude 0, and (i64::MIN, -1) must be excluded.
            if b_iv.lo <= 0 && b_iv.hi >= 0 {
                return None;
            }
            if a_iv.lo == Interval::I64_MIN && b_iv.lo <= -1 && b_iv.hi >= -1 {
                return None;
            }
            let eval_fn = if op == BuiltinOp::DivCeil {
                i128_div_ceil_exact
            } else {
                i128_div_floor_exact
            };
            let c1 = eval_fn(a_iv.lo, b_iv.lo);
            let c2 = eval_fn(a_iv.lo, b_iv.hi);
            let c3 = eval_fn(a_iv.hi, b_iv.lo);
            let c4 = eval_fn(a_iv.hi, b_iv.hi);
            let res_iv = Interval {
                lo: c1.min(c2).min(c3).min(c4),
                hi: c1.max(c2).max(c3).max(c4),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            if b_iv.lo == b_iv.hi && b_iv.lo == 1 {
                return Some((a_iv, a_lin));
            }
            if b_iv.lo == b_iv.hi && b_iv.lo > 1 {
                let c = b_iv.lo;
                if let Some(ref al) = a_lin {
                    let mut q_coeffs = BTreeMap::new();
                    let mut r_coeffs = BTreeMap::new();
                    for (&k, &coeff) in &al.coeffs {
                        if coeff % c == 0 {
                            let q = coeff / c;
                            if q != 0 {
                                q_coeffs.insert(k, q);
                            }
                        } else {
                            r_coeffs.insert(k, coeff);
                        }
                    }
                    let quot_lin = LinearExpr {
                        constant: al.constant.div_euclid(c),
                        coeffs: q_coeffs,
                    };
                    let rem_lin = LinearExpr {
                        constant: al.constant.rem_euclid(c),
                        coeffs: r_coeffs,
                    };
                    if let Some(rem_iv) = rem_lin.bound_in(state) {
                        if op == BuiltinOp::DivFloor && rem_iv.lo >= 0 && rem_iv.hi < c {
                            let q_iv = quot_lin
                                .bound_in(state)
                                .map(|iv| iv.intersect(res_iv))
                                .unwrap_or(res_iv);
                            if !q_iv.is_empty() && q_iv.fits_i64() {
                                return Some((q_iv, Some(quot_lin)));
                            }
                        }
                        if op == BuiltinOp::DivCeil && rem_iv.lo == 0 && rem_iv.hi == 0 {
                            let q_iv = quot_lin
                                .bound_in(state)
                                .map(|iv| iv.intersect(res_iv))
                                .unwrap_or(res_iv);
                            if !q_iv.is_empty() && q_iv.fits_i64() {
                                return Some((q_iv, Some(quot_lin)));
                            }
                        }
                        if op == BuiltinOp::DivCeil && rem_iv.lo >= 1 && rem_iv.hi < c {
                            if let Some(q1_lin) = quot_lin.add(&LinearExpr::from_const(1)) {
                                let q_iv = q1_lin
                                    .bound_in(state)
                                    .map(|iv| iv.intersect(res_iv))
                                    .unwrap_or(res_iv);
                                if !q_iv.is_empty() && q_iv.fits_i64() {
                                    return Some((q_iv, Some(q1_lin)));
                                }
                            }
                        }
                    }
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let (Some(al), Some(cq)) = (a_lin, rlin.scale(c)) {
                    if op == BuiltinOp::DivCeil {
                        // a <= c * q <= a + (c - 1)
                        if let Some(d1) = al.sub(&cq) {
                            state.assume_linear_le_zero(&d1);
                        }
                        if let Some(d2) = cq
                            .sub(&al)
                            .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                        {
                            state.assume_linear_le_zero(&d2);
                        }
                    } else {
                        // a - (c - 1) <= c * q <= a
                        if let Some(d1) = cq.sub(&al) {
                            state.assume_linear_le_zero(&d1);
                        }
                        if let Some(d2) = al
                            .sub(&cq)
                            .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                        {
                            state.assume_linear_le_zero(&d2);
                        }
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Sar => {
            // Soundness: sar traps NX300 unless 0 <= shift <= 63
            if b_iv.lo < 0 || b_iv.hi > 63 {
                return None;
            }
            if b_iv.lo == 0 && b_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            let c1 = i128::from((a_iv.lo as i64) >> (b_iv.lo as u32));
            let c2 = i128::from((a_iv.lo as i64) >> (b_iv.hi as u32));
            let c3 = i128::from((a_iv.hi as i64) >> (b_iv.lo as u32));
            let c4 = i128::from((a_iv.hi as i64) >> (b_iv.hi as u32));
            let res_iv = Interval {
                lo: c1.min(c2).min(c3).min(c4),
                hi: c1.max(c2).max(c3).max(c4),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            if b_iv.lo == b_iv.hi && (1..=62).contains(&b_iv.lo) {
                let c = 1i128 << (b_iv.lo as u32);
                if let Some(ref al) = a_lin {
                    let mut q_coeffs = BTreeMap::new();
                    let mut r_coeffs = BTreeMap::new();
                    for (&k, &coeff) in &al.coeffs {
                        if coeff % c == 0 {
                            let q = coeff / c;
                            if q != 0 {
                                q_coeffs.insert(k, q);
                            }
                        } else {
                            r_coeffs.insert(k, coeff);
                        }
                    }
                    let quot_lin = LinearExpr {
                        constant: al.constant.div_euclid(c),
                        coeffs: q_coeffs,
                    };
                    let rem_lin = LinearExpr {
                        constant: al.constant.rem_euclid(c),
                        coeffs: r_coeffs,
                    };
                    if let Some(rem_iv) = rem_lin.bound_in(state) {
                        if rem_iv.lo >= 0 && rem_iv.hi < c {
                            let q_iv = quot_lin
                                .bound_in(state)
                                .map(|iv| iv.intersect(res_iv))
                                .unwrap_or(res_iv);
                            if !q_iv.is_empty() && q_iv.fits_i64() {
                                return Some((q_iv, Some(quot_lin)));
                            }
                        }
                    }
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let (Some(al), Some(cq)) = (a_lin, rlin.scale(c)) {
                    // Exact signed floor division by 2^s: a - (2^s - 1) <= 2^s * q <= a
                    if let Some(d1) = cq.sub(&al) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = al
                        .sub(&cq)
                        .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier18(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::LeadingOnes | BuiltinOp::TrailingOnes
            if args.len() == 1 && args[0].ty == TypeId::I64 =>
        {
            let (a_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi {
                let v = a_iv.lo as i64;
                let exact = if op == BuiltinOp::LeadingOnes {
                    v.leading_ones() as i64
                } else {
                    v.trailing_ones() as i64
                };
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            let res_iv = if op == BuiltinOp::LeadingOnes {
                if a_iv.lo >= 0 {
                    return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                } else if a_iv.hi < 0 {
                    Interval { lo: 1, hi: 64 }
                } else {
                    Interval { lo: 0, hi: 64 }
                }
            } else if a_iv.lo >= 0 {
                Interval { lo: 0, hi: 63 }
            } else {
                Interval { lo: 0, hi: 64 }
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::NextMultipleOf
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (m_iv, m_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !m_iv.fits_i64() {
                return None;
            }
            // Soundness: requires a >= 0 && m >= 1
            if a_iv.lo < 0 || m_iv.lo < 1 {
                return None;
            }
            if m_iv.lo == m_iv.hi {
                let c = m_iv.lo;
                let lo_q = (a_iv.lo + c - 1) / c;
                let hi_q = (a_iv.hi + c - 1) / c;
                let res_iv = Interval {
                    lo: lo_q * c,
                    hi: hi_q * c,
                };
                if !res_iv.fits_i64() {
                    return None;
                }
                if lo_q == hi_q {
                    return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
                }
                // Represent exact multiple as `c * qk` so `result % c == 0` is universally provable!
                let qk = state.fresh_key(Interval { lo: lo_q, hi: hi_q });
                let rlin = LinearExpr::from_key(qk).scale(c)?;
                if let Some(al) = a_lin {
                    if let Some(d1) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = rlin
                        .sub(&al)
                        .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                return Some((res_iv, Some(rlin)));
            }
            let res_iv = Interval {
                lo: a_iv.lo,
                hi: a_iv.hi + (m_iv.hi - 1),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                if let Some(d1) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d1);
                }
                if let Some(ml) = m_lin {
                    if let Some(d2) = rlin
                        .sub(&al)
                        .and_then(|e| e.sub(&ml))
                        .and_then(|e| e.add(&LinearExpr::from_const(1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier17(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 1 || args[0].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::Isqrt => {
            // Soundness: isqrt traps NX300 for negative inputs
            if a_iv.lo < 0 {
                return None;
            }
            let lo_r = (a_iv.lo as u64).isqrt() as i64;
            let hi_r = (a_iv.hi as u64).isqrt() as i64;
            let res_iv = Interval {
                lo: i128::from(lo_r),
                hi: i128::from(hi_r),
            };
            if lo_r == hi_r {
                return Some((res_iv, Some(LinearExpr::from_const(i128::from(lo_r)))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // Universal relational axiom for x >= 0: isqrt(x) <= x
                if let Some(d) = rlin.sub(&al) {
                    state.assume_linear_le_zero(&d);
                }
                // Tighter sound linear bound when lo_r >= 2 (x >= 4): lo_r * r <= r * r <= x
                if (2..=1_000_000).contains(&lo_r) {
                    if let Some(scaled) = rlin.scale(i128::from(lo_r)) {
                        if let Some(d2) = scaled.sub(&al) {
                            state.assume_linear_le_zero(&d2);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::SaturatingAbs => {
            if a_iv.lo >= 0 {
                let rlin = a_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(a_iv))));
                return Some((a_iv, rlin));
            }
            if a_iv.hi <= 0 {
                let lo_r = (a_iv.hi as i64).saturating_abs();
                let hi_r = (a_iv.lo as i64).saturating_abs();
                let res_iv = Interval {
                    lo: i128::from(lo_r),
                    hi: i128::from(hi_r),
                };
                if a_iv.lo > i128::from(i64::MIN) {
                    let rlin = a_lin
                        .and_then(|al| al.neg())
                        .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                    return res_iv.fits_i64().then_some((res_iv, rlin));
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(al) = a_lin {
                    if let Some(d) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let hi_r = (a_iv.lo as i64)
                .saturating_abs()
                .max((a_iv.hi as i64).saturating_abs());
            let res_iv = Interval {
                lo: 0,
                hi: i128::from(hi_r),
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                if let Some(d1) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d1);
                }
                if a_iv.lo > i128::from(i64::MIN) {
                    if let Some(neg_a) = al.neg() {
                        if let Some(d2) = neg_a.sub(&rlin) {
                            state.assume_linear_le_zero(&d2);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::SaturatingNeg => {
            let lo_r = (a_iv.hi as i64).saturating_neg();
            let hi_r = (a_iv.lo as i64).saturating_neg();
            let res_iv = Interval {
                lo: i128::from(lo_r),
                hi: i128::from(hi_r),
            };
            if a_iv.lo > i128::from(i64::MIN) {
                let rlin = a_lin
                    .and_then(|al| al.neg())
                    .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return res_iv.fits_i64().then_some((res_iv, rlin));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            res_iv.fits_i64().then_some((res_iv, Some(rlin)))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier16(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::AbsDiff
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            let mut diff_iv = Interval {
                lo: a_iv.lo - b_iv.hi,
                hi: a_iv.hi - b_iv.lo,
            };
            if let (Some(ref al), Some(ref bl)) = (&a_lin, &b_lin) {
                if let Some(d_lin) = al.sub(bl) {
                    if let Some(rb) = d_lin.bound_in(state) {
                        diff_iv = diff_iv.intersect(rb);
                    }
                }
            }
            if diff_iv.is_empty() {
                return None;
            }
            // Soundness: checked abs_diff traps NX300 if |a - b| > i64::MAX
            let max_abs = diff_iv.lo.unsigned_abs().max(diff_iv.hi.unsigned_abs());
            if max_abs > i64::MAX as u128 {
                return None;
            }
            if diff_iv.lo >= 0 {
                let res_lin = match (a_lin, b_lin) {
                    (Some(al), Some(bl)) => al.sub(&bl),
                    _ => None,
                }
                .or_else(|| Some(LinearExpr::from_key(state.fresh_key(diff_iv))));
                return diff_iv.fits_i64().then_some((diff_iv, res_lin));
            }
            if diff_iv.hi <= 0 {
                let res_iv = Interval {
                    lo: -diff_iv.hi,
                    hi: -diff_iv.lo,
                };
                let res_lin = match (b_lin, a_lin) {
                    (Some(bl), Some(al)) => bl.sub(&al),
                    _ => None,
                }
                .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return res_iv.fits_i64().then_some((res_iv, res_lin));
            }
            let res_iv = Interval {
                lo: 0,
                hi: max_abs as i128,
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                // Universal relational axioms: abs_diff(a, b) >= a - b AND abs_diff(a, b) >= b - a
                if let Some(ab) = al.sub(&bl) {
                    if let Some(d1) = ab.sub(&rlin) {
                        state.assume_linear_le_zero(&d1);
                    }
                }
                if let Some(ba) = bl.sub(&al) {
                    if let Some(d2) = ba.sub(&rlin) {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                if a_iv.lo >= 0 && b_iv.lo >= 0 {
                    if let Some(sum_ab) = al.add(&bl) {
                        if let Some(d3) = rlin.sub(&sum_ab) {
                            state.assume_linear_le_zero(&d3);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::SwapBytes | BuiltinOp::ReverseBits
            if args.len() == 1 && args[0].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi {
                let v = a_iv.lo as i64;
                let exact_i64 = if op == BuiltinOp::SwapBytes {
                    v.swap_bytes()
                } else {
                    v.reverse_bits()
                };
                return Some((
                    Interval::point(exact_i64),
                    Some(LinearExpr::from_const(i128::from(exact_i64))),
                ));
            }
            // SSA involution cancellation: swap_bytes(swap_bytes(x)) == x, reverse_bits(reverse_bits(x)) == x
            if let Some(ref al) = a_lin {
                if al.constant == 0 && al.coeffs.len() == 1 {
                    if let Some((&k, &1)) = al.coeffs.iter().next() {
                        if let Some((prev_op, orig_iv, orig_lin)) = state.sym_involution.get(&k) {
                            if *prev_op == op {
                                return Some((*orig_iv, Some(orig_lin.clone())));
                            }
                        }
                    }
                }
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            if let Some(al) = a_lin {
                state.sym_involution.insert(rk, (op, a_iv, al));
            }
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier15(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 1 || args[0].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::Ilog2 => {
            // Soundness: ilog2 traps NX300 unless x >= 1
            if a_iv.lo <= 0 {
                return None;
            }
            let lo_log = 63i128 - i128::from((a_iv.lo as i64).leading_zeros());
            let hi_log = 63i128 - i128::from((a_iv.hi as i64).leading_zeros());
            let res_iv = Interval {
                lo: lo_log,
                hi: hi_log,
            };
            if lo_log == hi_log {
                return Some((res_iv, Some(LinearExpr::from_const(lo_log))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // For all integer a >= 1: ilog2(a) <= a - 1  (i.e. rlin - al + 1 <= 0)
                if let Some(d) = rlin
                    .sub(&al)
                    .and_then(|e| e.add(&LinearExpr::from_const(1)))
                {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::NextPowerOfTwo => {
            // Soundness: next_power_of_two traps NX300 unless x <= 2^62
            const MAX_POW2: i128 = 1i128 << 62;
            if a_iv.hi > MAX_POW2 {
                return None;
            }
            let next_p2 = |v: i128| -> i128 {
                if v <= 1 {
                    1
                } else {
                    1i128 << (64u32 - ((v as i64 - 1) as u64).leading_zeros())
                }
            };
            let lo_p2 = next_p2(a_iv.lo);
            let hi_p2 = next_p2(a_iv.hi);
            let res_iv = Interval {
                lo: lo_p2,
                hi: hi_p2,
            };
            if lo_p2 == hi_p2 {
                return Some((res_iv, Some(LinearExpr::from_const(lo_p2))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // Universal lower bound: next_power_of_two(a) >= a  (al - rlin <= 0)
                if let Some(d_ge) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d_ge);
                }
                // For a >= 1: next_power_of_two(a) <= 2*a - 1  (rlin - 2*al + 1 <= 0)
                if a_iv.lo >= 1 {
                    if let Some(two_a) = al.scale(2) {
                        if let Some(d_ub) = rlin
                            .sub(&two_a)
                            .and_then(|e| e.add(&LinearExpr::from_const(1)))
                        {
                            state.assume_linear_le_zero(&d_ub);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        _ => None,
    }
}

fn linear_divisible_pow2_bits(lin: &LinearExpr) -> Option<u32> {
    let mut acc: u128 = lin.constant.unsigned_abs();
    for &coeff in lin.coeffs.values() {
        acc |= coeff.unsigned_abs();
    }
    if acc == 0 {
        return None;
    }
    let tz = acc.trailing_zeros().min(62);
    (tz >= 1).then_some(tz)
}

#[inline(never)]
fn eval_rel_builtin_tier14(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (b_iv, b_lin) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() || !b_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::Shl => {
            // Soundness: shl traps NX300 unless 0 <= shift <= 63
            if b_iv.lo < 0 || b_iv.hi > 63 {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = i128::from(((a_iv.lo as i64 as u64) << (b_iv.lo as u32)) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if b_iv.lo == 0 && b_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            // Soundness: unsigned shift `a << s` equals `a * 2^s` ONLY when a >= 0, s <= 62,
            // and `a_hi * 2^s_hi <= i64::MAX` (no bit shifts into sign bit 63 or overflows u64).
            if a_iv.lo >= 0 && b_iv.hi <= 62 {
                let lo_mul = a_iv.lo.checked_mul(1i128 << (b_iv.lo as u32));
                let hi_mul = a_iv.hi.checked_mul(1i128 << (b_iv.hi as u32));
                if let (Some(lo), Some(hi)) = (lo_mul, hi_mul) {
                    if hi <= Interval::I64_MAX {
                        let res_iv = Interval { lo, hi };
                        if b_iv.lo == b_iv.hi {
                            let scale = 1i128 << (b_iv.lo as u32);
                            let scaled_lin = a_lin
                                .and_then(|al| al.scale(scale))
                                .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                            return Some((res_iv, scaled_lin));
                        }
                        let rk = state.fresh_key(res_iv);
                        let rlin = LinearExpr::from_key(rk);
                        if let Some(al) = a_lin {
                            if let Some(d) = al.sub(&rlin) {
                                state.assume_linear_le_zero(&d);
                            }
                        }
                        let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                        return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                    }
                }
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitOr | BuiltinOp::BitXor => {
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = i128::from(if op == BuiltinOp::BitOr {
                    (a_iv.lo as i64) | (b_iv.lo as i64)
                } else {
                    (a_iv.lo as i64) ^ (b_iv.lo as i64)
                });
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if a_iv.lo == 0 && a_iv.hi == 0 {
                return Some((b_iv, b_lin));
            }
            if b_iv.lo == 0 && b_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            if let (Some(al), Some(bl)) = (&a_lin, &b_lin) {
                if al == bl {
                    return if op == BuiltinOp::BitXor {
                        Some((Interval::point(0), Some(LinearExpr::from_const(0))))
                    } else {
                        Some((a_iv, a_lin))
                    };
                }
            }
            if a_iv.lo >= 0 && b_iv.lo >= 0 {
                // Disjoint bit-range exactness: if a >= 0 is divisible by 2^k and 0 <= b < 2^k,
                // then a & b == 0 identically, so (a | b) == (a ^ b) == a + b!
                let disjoint_a_hi = a_lin
                    .as_ref()
                    .and_then(linear_divisible_pow2_bits)
                    .is_some_and(|k| b_iv.hi < (1i128 << k));
                let disjoint_b_hi = b_lin
                    .as_ref()
                    .and_then(linear_divisible_pow2_bits)
                    .is_some_and(|k| a_iv.hi < (1i128 << k));
                if (disjoint_a_hi || disjoint_b_hi)
                    && a_iv
                        .hi
                        .checked_add(b_iv.hi)
                        .is_some_and(|s| s <= Interval::I64_MAX)
                {
                    let res_iv = Interval {
                        lo: a_iv.lo + b_iv.lo,
                        hi: a_iv.hi + b_iv.hi,
                    };
                    let sum_lin = match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.add(&bl),
                        _ => None,
                    }
                    .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                    return Some((res_iv, sum_lin));
                }

                // General non-negative upper bound: next_pow2_mask(max(a_hi, b_hi)) capped by a_hi + b_hi
                let max_u = a_iv.hi.max(b_iv.hi) as u64;
                let mask_hi = if max_u == 0 {
                    0i128
                } else {
                    i128::from(u64::MAX >> max_u.leading_zeros())
                };
                let sum_hi = a_iv.hi.saturating_add(b_iv.hi);
                let res_hi = mask_hi.min(sum_hi).min(Interval::I64_MAX);
                let res_lo = if op == BuiltinOp::BitOr {
                    a_iv.lo.max(b_iv.lo)
                } else {
                    0
                };
                let res_iv = Interval {
                    lo: res_lo,
                    hi: res_hi,
                };
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if op == BuiltinOp::BitOr {
                    if let Some(ref al) = a_lin {
                        if let Some(d) = al.sub(&rlin) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                    if let Some(ref bl) = b_lin {
                        if let Some(d) = bl.sub(&rlin) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                }
                if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                    if let Some(sum_ab) = al.add(&bl) {
                        if let Some(d) = rlin.sub(&sum_ab) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier13(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitAnd
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = i128::from((a_iv.lo as i64) & (b_iv.lo as i64));
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if b_iv.lo >= 0 && b_iv.lo == b_iv.hi {
                let m = b_iv.lo;
                if (m & (m + 1)) == 0 && a_iv.lo >= 0 {
                    if a_iv.hi <= m {
                        return Some((a_iv, a_lin));
                    }
                    // Exact Euclidean remainder decomposition for power-of-two mask m = 2^k - 1:
                    // if a >= 0 and a == c*Q + R with c = m + 1 and 0 <= R < c universally,
                    // then bit_and(a, m) == R identically!
                    if (1..(1i128 << 62)).contains(&m) {
                        if let Some(ref al) = a_lin {
                            let c = m + 1;
                            let mut r_coeffs = BTreeMap::new();
                            for (&k, &coeff) in &al.coeffs {
                                if coeff % c != 0 {
                                    r_coeffs.insert(k, coeff);
                                }
                            }
                            let rem_lin = LinearExpr {
                                constant: al.constant.rem_euclid(c),
                                coeffs: r_coeffs,
                            };
                            if let Some(rem_iv) = rem_lin.bound_in(state) {
                                if rem_iv.lo >= 0 && rem_iv.hi < c && rem_iv.fits_i64() {
                                    return Some((rem_iv, Some(rem_lin)));
                                }
                            }
                        }
                    }
                }
            }
            if a_iv.lo >= 0 && a_iv.lo == a_iv.hi {
                let m = a_iv.lo;
                if (m & (m + 1)) == 0 && b_iv.lo >= 0 {
                    if b_iv.hi <= m {
                        return Some((b_iv, b_lin));
                    }
                    if (1..(1i128 << 62)).contains(&m) {
                        if let Some(ref bl) = b_lin {
                            let c = m + 1;
                            let mut r_coeffs = BTreeMap::new();
                            for (&k, &coeff) in &bl.coeffs {
                                if coeff % c != 0 {
                                    r_coeffs.insert(k, coeff);
                                }
                            }
                            let rem_lin = LinearExpr {
                                constant: bl.constant.rem_euclid(c),
                                coeffs: r_coeffs,
                            };
                            if let Some(rem_iv) = rem_lin.bound_in(state) {
                                if rem_iv.lo >= 0 && rem_iv.hi < c && rem_iv.fits_i64() {
                                    return Some((rem_iv, Some(rem_lin)));
                                }
                            }
                        }
                    }
                }
            }
            let res_iv = if a_iv.lo >= 0 && b_iv.lo >= 0 {
                Interval {
                    lo: 0,
                    hi: a_iv.hi.min(b_iv.hi),
                }
            } else if b_iv.lo >= 0 {
                Interval { lo: 0, hi: b_iv.hi }
            } else if a_iv.lo >= 0 {
                Interval { lo: 0, hi: a_iv.hi }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if a_iv.lo >= 0 {
                if let Some(al) = a_lin {
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            if b_iv.lo >= 0 {
                if let Some(bl) = b_lin {
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::Shr
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (s_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: shr traps NX300 unless 0 <= shift <= 63
            if !a_iv.fits_i64() || s_iv.lo < 0 || s_iv.hi > 63 {
                return None;
            }
            if a_iv.lo == a_iv.hi && s_iv.lo == s_iv.hi {
                let exact = i128::from(((a_iv.lo as i64 as u64) >> (s_iv.lo as u32)) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if s_iv.lo == 0 && s_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            if a_iv.lo >= 0 {
                let res_iv = Interval {
                    lo: a_iv.lo >> (s_iv.hi as u32),
                    hi: a_iv.hi >> (s_iv.lo as u32),
                };
                if s_iv.lo == s_iv.hi && (1..=62).contains(&s_iv.lo) {
                    if let Some(ref al) = a_lin {
                        let c = 1i128 << (s_iv.lo as u32);
                        // Exact Euclidean decomposition: al == c * quot_lin + rem_lin.
                        // If 0 <= rem_lin < c universally, then floor(al / c) == quot_lin identically.
                        let mut q_coeffs = BTreeMap::new();
                        let mut r_coeffs = BTreeMap::new();
                        for (&k, &coeff) in &al.coeffs {
                            if coeff % c == 0 {
                                let q = coeff / c;
                                if q != 0 {
                                    q_coeffs.insert(k, q);
                                }
                            } else {
                                r_coeffs.insert(k, coeff);
                            }
                        }
                        let quot_lin = LinearExpr {
                            constant: al.constant.div_euclid(c),
                            coeffs: q_coeffs,
                        };
                        let rem_lin = LinearExpr {
                            constant: al.constant.rem_euclid(c),
                            coeffs: r_coeffs,
                        };
                        if let Some(rem_iv) = rem_lin.bound_in(state) {
                            if rem_iv.lo >= 0 && rem_iv.hi < c {
                                let q_iv = quot_lin
                                    .bound_in(state)
                                    .map(|iv| iv.intersect(res_iv))
                                    .unwrap_or(res_iv);
                                if !q_iv.is_empty() && q_iv.fits_i64() {
                                    return Some((q_iv, Some(quot_lin)));
                                }
                            }
                        }
                    }
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(al) = a_lin {
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                    if s_iv.lo == s_iv.hi && (1..=62).contains(&s_iv.lo) {
                        let c = 1i128 << (s_iv.lo as u32);
                        if let Some(cq) = rlin.scale(c) {
                            if let Some(d1) = cq.sub(&al) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = al
                                .sub(&cq)
                                .and_then(|e| e.add(&LinearExpr::from_const(-(c - 1))))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let res_iv = if s_iv.lo >= 1 {
                Interval {
                    lo: 0,
                    hi: i128::from(u64::MAX >> (s_iv.lo as u32)),
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            res_iv
                .fits_i64()
                .then_some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Signum if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let (a_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() {
                return None;
            }
            if a_iv.lo > 0 {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            if a_iv.hi < 0 {
                return Some((Interval::point(-1), Some(LinearExpr::from_const(-1))));
            }
            if a_iv.lo == 0 && a_iv.hi == 0 {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            let res_iv = Interval {
                lo: if a_iv.lo < 0 { -1 } else { 0 },
                hi: if a_iv.hi > 0 { 1 } else { 0 },
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Midpoint
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = (a_iv.lo + b_iv.lo).div_euclid(2);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            let res_iv = Interval {
                lo: (a_iv.lo + b_iv.lo).div_euclid(2),
                hi: (a_iv.hi + b_iv.hi).div_euclid(2),
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                if let (Some(two_m), Some(sum_ab)) = (rlin.scale(2), al.add(&bl)) {
                    // 2*m <= a + b  AND  a + b - 2*m <= 1
                    if let Some(d1) = two_m.sub(&sum_ab) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = sum_ab
                        .sub(&two_m)
                        .and_then(|e| e.add(&LinearExpr::from_const(-1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                let a_le_b = a_iv.hi <= b_iv.lo
                    || al
                        .sub(&bl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0);
                let b_le_a = b_iv.hi <= a_iv.lo
                    || bl
                        .sub(&al)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0);
                if a_le_b {
                    if let Some(d) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if b_le_a {
                    if let Some(d) = bl.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::DivEuclid | BuiltinOp::RemEuclid
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Soundness: traps on b == 0 or (a == i64::MIN && b == -1)
            if b_iv.lo <= 0 && b_iv.hi >= 0 {
                return None;
            }
            if a_iv.lo <= Interval::I64_MIN && b_iv.lo <= -1 && b_iv.hi >= -1 {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = if op == BuiltinOp::DivEuclid {
                    a_iv.lo.div_euclid(b_iv.lo)
                } else {
                    a_iv.lo.rem_euclid(b_iv.lo)
                };
                let iv = Interval {
                    lo: exact,
                    hi: exact,
                };
                return iv
                    .fits_i64()
                    .then_some((iv, Some(LinearExpr::from_const(exact))));
            }
            if op == BuiltinOp::RemEuclid {
                if b_iv.lo == b_iv.hi && b_iv.lo >= 1 {
                    let c = b_iv.lo;
                    if let Some(ref al) = a_lin {
                        if al.constant % c == 0 && al.coeffs.values().all(|&k| k % c == 0) {
                            return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                        }
                    }
                }
                if b_iv.lo >= 1 {
                    let hi = if a_iv.lo >= 0 {
                        (b_iv.hi - 1).min(a_iv.hi)
                    } else {
                        b_iv.hi - 1
                    };
                    let res_iv = Interval { lo: 0, hi };
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    if let Some(bl) = b_lin {
                        // rem <= b - 1 for ALL signed a (even negative a!)
                        if let Some(d) = rlin
                            .sub(&bl)
                            .and_then(|e| e.add(&LinearExpr::from_const(1)))
                        {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                    if a_iv.lo >= 0 {
                        if let Some(al) = a_lin {
                            if let Some(d) = rlin.sub(&al) {
                                state.assume_linear_le_zero(&d);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                let max_abs_b = (-b_iv.lo).max(-b_iv.hi);
                let res_iv = Interval {
                    lo: 0,
                    hi: max_abs_b - 1,
                };
                let rk = state.fresh_key(res_iv);
                return res_iv
                    .fits_i64()
                    .then_some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            // DivEuclid
            if b_iv.lo == 1 && b_iv.hi == 1 {
                return Some((a_iv, a_lin));
            }
            if b_iv.lo == -1 && b_iv.hi == -1 {
                let res_iv = Interval {
                    lo: -a_iv.hi,
                    hi: -a_iv.lo,
                };
                let neg_lin = a_lin.and_then(|al| al.scale(-1));
                let final_lin =
                    neg_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return res_iv.fits_i64().then_some((res_iv, final_lin));
            }
            let corners = [
                a_iv.lo.div_euclid(b_iv.lo),
                a_iv.lo.div_euclid(b_iv.hi),
                a_iv.hi.div_euclid(b_iv.lo),
                a_iv.hi.div_euclid(b_iv.hi),
            ];
            let res_iv = Interval {
                lo: *corners.iter().min()?,
                hi: *corners.iter().max()?,
            };
            if !res_iv.fits_i64() {
                return None;
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if b_iv.lo >= 1 {
                if let Some(al) = a_lin {
                    if a_iv.lo >= 0 {
                        if let Some(d) = rlin.sub(&al) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                    if b_iv.lo == b_iv.hi {
                        let c = b_iv.lo;
                        if let Some(cq) = rlin.scale(c) {
                            // For Euclidean division by constant c >= 1, c*q <= a <= c*q + c - 1 holds for ALL signed a!
                            if let Some(d1) = cq.sub(&al) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = al
                                .sub(&cq)
                                .and_then(|e| e.add(&LinearExpr::from_const(-(c - 1))))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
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
        HirExprKind::Var(sid) => *state.var_iv.get(sid)?,
        HirExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => {
            let (ov, olin) = eval_rel_expr(operand, state, fn_map, proved, all_loops_terminating)?;
            if lin.is_none() {
                lin = olin.and_then(|l| l.neg());
            }
            ov.checked_neg()?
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
                    if !tight.fits_i64() {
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
                    if !tight.fits_i64() {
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
                    if !tight.fits_i64() {
                        return None;
                    }
                    if lin.is_none() {
                        let rk = state.fresh_key(tight);
                        lin = Some(LinearExpr::from_key(rk));
                    }
                    tight
                }
                BinaryOp::Div => {
                    let res = l.checked_div(r)?;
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
                    let res = l.checked_rem(r)?;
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
                    return iv.fits_i64().then_some((iv, lin));
                }
                (false, true) => {
                    let (iv, lin) = eval_rel_expr(
                        else_expr,
                        &mut else_st,
                        fn_map,
                        proved,
                        all_loops_terminating,
                    )?;
                    return iv.fits_i64().then_some((iv, lin));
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
                    if !join_iv.fits_i64() {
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
            if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) =>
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
            if callee_fn.return_type != TypeId::I64
                || callee_fn.param_inouts.iter().any(|&b| b)
                || callee_fn.params.len() != args.len()
                || !callee_fn.params.iter().all(|(_, t)| *t == TypeId::I64)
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
            let ret_key = state.fresh_key(Interval::full_i64());
            let mut exact_ret_lin: Option<LinearExpr> = None;
            if let Some(rsid) = callee_fn.result_symbol {
                for ens in &callee_fn.ensures {
                    if exact_ret_lin.is_none() {
                        exact_ret_lin = extract_result_linear_eq(ens, rsid, state);
                    }
                }
                saved_iv.push((rsid, state.var_iv.insert(rsid, Interval::full_i64())));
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
                .unwrap_or_else(Interval::full_i64);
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
            return (state.is_feasible() && ret_iv.fits_i64()).then_some((ret_iv, ret_lin));
        }
        _ => return None,
    };
    if let Some(ref le) = lin {
        if let Some(rb) = le.bound_in(state) {
            iv = iv.intersect(rb);
        }
    }
    iv.fits_i64().then_some((iv, lin))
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
            op: BuiltinOp::IsPowerOfTwo,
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
            if let Some(iv) = eval_linear_expr(&args[0], state).and_then(|l| l.bound_in(state)) {
                if iv.lo == iv.hi {
                    let v = iv.lo;
                    return v > 0 && (v & (v - 1)) == 0;
                }
            }
            false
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
    } else if scrutinee.ty == TypeId::I64 {
        let (sc_iv, _) = eval_rel_expr(scrutinee, state, fn_map, proved, all_loops_terminating)?;
        if !sc_iv.fits_i64() {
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
    if !j_iv.fits_i64() {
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
    if scrutinee.ty == TypeId::I64 {
        let (sc_iv, _) =
            eval_rel_expr(scrutinee, &mut state, fn_map, proved, all_loops_terminating)?;
        if !sc_iv.fits_i64() {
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
    } else if scrutinee.ty == TypeId::I64 {
        let (sc_iv, _) =
            eval_rel_expr(scrutinee, &mut state, fn_map, proved, all_loops_terminating)?;
        if !sc_iv.fits_i64() {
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
        if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) {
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
            HirStmtKind::Let { symbol, expr, .. } | HirStmtKind::Assign { symbol, expr } => {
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
            HirStmtKind::AssertEq { left, right }
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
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
                if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) =>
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
        let fk = inv_state.fresh_key(Interval::full_i64());
        inv_state.var_iv.insert(m, Interval::full_i64());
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
    if func.return_type != TypeId::I64
        || func.param_inouts.iter().any(|&b| b)
        || !func.params.iter().all(|(_, t)| *t == TypeId::I64)
    {
        return FnProofOutcome {
            overflow_free: false,
            univ_proven: false,
            termination_proven: false,
            notes: vec![
                "parámetros o retorno no i64 (el probador simbólico cubre funciones i64 puras)"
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
    let mut total_grid = 0usize;
    let mut total_admissible = 0usize;
    let mut universally_proven_functions = 0usize;
    let mut termination_proven_functions = 0usize;

    let modular_proofs = compute_modular_proofs(mir);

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

    Ok(ContractCheckReport {
        functions_checked: summaries.len(),
        universally_proven_functions,
        termination_proven_functions,
        total_grid_cases: total_grid,
        total_admissible_verified: total_admissible,
        functions: summaries,
        all_contracts_hold: true,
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
"#;
    let ast = parse(src).map_err(|d| format!("contracts parse: {d}"))?;
    let hir = analyze(&ast).map_err(|d| format!("contracts sema: {d}"))?;
    let mir = lower_and_check(&hir).map_err(|d| format!("contracts mir: {d}"))?;
    let rep = verify_contracts_bounded(&mir)?;
    if rep.functions_checked != 26
        || rep.total_admissible_verified == 0
        || rep.universally_proven_functions != 26
        || rep.termination_proven_functions != 26
    {
        return Err(
            "verificador relacional inductivo/interprocedimental no probó universalmente (y terminación total) las 26 funciones de referencia"
                .to_string(),
        );
    }
    Ok((
        rep.total_admissible_verified,
        rep.universally_proven_functions,
    ))
}

pub fn run_all_invariants() -> Result<VerifyReport, String> {
    let three_way = verify_three_way_differential(200)?;
    let three_way_f64 = verify_three_way_f64_differential(50)?;
    let (contracts, contracts_univ) = verify_reference_contracts()?;
    let cap_matrix = verify_capability_soundness()?;
    let traversal = verify_path_traversal_invariants()?;
    let fuzz = verify_parser_fuzz_no_panic(500);
    Ok(VerifyReport {
        three_way_programs_checked: three_way,
        three_way_f64_programs_checked: three_way_f64,
        wasm_programs_checked: three_way + three_way_f64,
        contracts_cases_verified: contracts,
        contracts_universally_proven: contracts_univ,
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
        assert_eq!(rep.contracts_universally_proven, 26);
        assert_eq!(rep.capability_matrix_checked, 160);
        assert!(rep.path_traversal_cases_blocked >= 12);
        assert_eq!(rep.parser_fuzz_cases_survived, 500);
    }

    #[test]
    fn bounded_contract_prover_verifies_sound_and_catches_counterexample() {
        let sound = r#"
fn safe_double(x: i64) -> i64
    requires(x >= -1000 && x <= 1000)
    ensures(result >= -2000 && result <= 2000)
{
    return x * 2;
}
"#;
        let mir_ok = lower_and_check(&analyze(&parse(sound).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir_ok).expect("sound contract must verify");
        assert_eq!(rep.functions_checked, 1);
        assert_eq!(rep.universally_proven_functions, 1);
        assert!(rep.functions[0].overflow_free_proven);
        assert_eq!(rep.functions[0].proof_level, "universally_proven");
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
    fn relational_linear_prover_proves_withdraw_max_abs_diff_and_rejects_unsound() {
        let src = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn max_two(a: i64, b: i64) -> i64
    ensures(result >= a && result >= b && (result == a || result == b))
{
    if a >= b {
        return a;
    }
    return b;
}

fn abs_diff_nonneg(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= 0)
    ensures(result >= 0 && (result == a - b || result == b - a))
{
    if a >= b {
        return a - b;
    }
    return b - a;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all relational contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        for f in &rep.functions {
            assert!(
                f.overflow_free_proven,
                "{} must be proven overflow-free",
                f.name
            );
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven",
                f.name
            );
        }

        // Soundness check: unbounded `a + b` with `a >= 0 && b >= 0` CAN overflow at i64::MAX!
        let ov_src = r#"
fn risky_add(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= 0)
    ensures(result >= a)
{
    return a + b;
}
"#;
        let ov_mir = lower_and_check(&analyze(&parse(ov_src).expect("p")).expect("s")).expect("m");
        let (ov_free, univ, _) = prove_fn_intervals_universally(&ov_mir.hir.functions[0]);
        assert!(!ov_free, "risky_add MUST NOT be marked overflow-free");
        assert!(!univ, "risky_add MUST NOT be marked universally proven");
    }

    #[test]
    fn inductive_loop_prover_verifies_count_up_sum_range_and_rejects_broken_invariant() {
        let src = r#"
fn count_up(n: i64) -> i64
    requires(n >= 0 && n <= 1000000)
    ensures(result == n)
{
    let mut i = 0;
    while i < n
        invariant(i >= 0 && i <= n)
        decreases(n - i)
    {
        i += 1;
    }
    return i;
}

fn sum_range(n: i64) -> i64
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
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("inductive loops must verify");
        assert_eq!(rep.functions_checked, 2);
        assert_eq!(rep.universally_proven_functions, 2);
        assert_eq!(rep.termination_proven_functions, 2);
        for f in &rep.functions {
            assert!(f.overflow_free_proven, "{} must be overflow-free", f.name);
            assert!(
                f.termination_proven,
                "{} must prove total termination",
                f.name
            );
            assert_eq!(f.proof_level, "universally_proven");
        }

        // Broken invariant (fails inductive step when i increments to n) -> catches counterexample!
        let bad_inv = r#"
fn broken_loop(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n
        invariant(i < n)
    {
        i += 1;
    }
    return i;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_inv).expect("p")).expect("s")).expect("m");
        let (ov, univ, term) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(!ov && !univ && !term, "broken invariant MUST NOT be proven");
        let err = verify_contracts_bounded(&bad_mir)
            .expect_err("broken invariant must produce runtime counterexample");
        assert!(err.contains("CONTRAEJEMPLO"));

        // Non-decreasing variant `decreases(i)` fails both formal prover and runtime counterexample!
        let bad_dec = r#"
fn non_decreasing(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n
        invariant(i >= 0 && i <= n)
        decreases(i)
    {
        i += 1;
    }
    return i;
}
"#;
        let bad_dec_mir =
            lower_and_check(&analyze(&parse(bad_dec).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, term2) = prove_fn_intervals_universally(&bad_dec_mir.hir.functions[0]);
        assert!(
            !ov2 && !univ2 && !term2,
            "increasing variant MUST NOT be proven terminating"
        );
        let err2 = verify_contracts_bounded(&bad_dec_mir)
            .expect_err("non-decreasing variant must trigger runtime counterexample");
        assert!(err2.contains("CONTRAEJEMPLO"));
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

    #[test]
    fn interprocedural_contract_prover_verifies_modular_composition_and_rejects_bad_callsite() {
        // Order-independent modular composition: caller declared BEFORE its callees!
        let src = r#"
fn double_debit(balance: i64, req1: i64, req2: i64) -> i64
    requires(balance >= 200 && balance <= 1000000)
    ensures(result >= 0 && result <= balance)
{
    let after1 = apply_safe_debit(balance, req1);
    let step2 = clamp_percent(req2);
    if step2 > 0 && step2 <= after1 {
        return withdraw(after1, step2);
    }
    return after1;
}

fn apply_safe_debit(balance: i64, raw_req: i64) -> i64
    requires(balance >= 100 && balance <= 1000000)
    ensures(result >= 0 && result <= balance)
{
    let bounded = clamp_percent(raw_req);
    if bounded > 0 {
        let after_debit = withdraw(balance, bounded);
        assert(after_debit >= 0 && after_debit < balance);
        return after_debit;
    }
    return balance;
}

fn clamp_percent(v: i64) -> i64
    ensures(result >= 0 && result <= 100)
{
    return max(0, min(v, 100));
}

fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("modular composition must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert!(f.overflow_free_proven, "{} must be overflow-free", f.name);
            assert!(f.termination_proven, "{} must be terminating", f.name);
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven",
                f.name
            );
        }

        // Unproven call-site precondition: balance >= 0 does NOT guarantee 50 <= balance!
        let bad_call = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn unsafe_caller(balance: i64) -> i64
    requires(balance >= 0 && balance <= 1000)
    ensures(result >= 0)
{
    return withdraw(balance, 50);
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_call).expect("p")).expect("s")).expect("m");
        let proofs = compute_modular_proofs(&bad_mir);
        let caller_id = bad_mir.hir.functions[1].id;
        let caller_res = proofs.get(&caller_id).expect("caller proof outcome");
        assert!(
            !caller_res.overflow_free && !caller_res.univ_proven && !caller_res.termination_proven,
            "unsafe_caller MUST NOT be universally proven when callee precondition can fail"
        );
        assert!(!caller_res.notes.is_empty());
        let err = verify_contracts_bounded(&bad_mir)
            .expect_err("unsafe_caller must produce counterexample");
        assert!(err.contains("CONTRAEJEMPLO"));

        // Direct recursion MUST NOT assume its own contract circularly!
        let rec_src = r#"
fn bogus_rec(n: i64) -> i64
    requires(n >= 0 && n <= 10)
    ensures(result == 42)
{
    return bogus_rec(n);
}
"#;
        let rec_mir =
            lower_and_check(&analyze(&parse(rec_src).expect("p")).expect("s")).expect("m");
        let rec_proofs = compute_modular_proofs(&rec_mir);
        let rec_res = rec_proofs
            .get(&rec_mir.hir.functions[0].id)
            .expect("rec proof outcome");
        assert!(
            !rec_res.overflow_free && !rec_res.univ_proven && !rec_res.termination_proven,
            "recursive function MUST NOT assume its own contract circularly"
        );
    }

    #[test]
    fn for_range_modulo_and_proof_notes_verifier() {
        let src = r#"
fn static_sum_5(base: i64) -> i64
    requires(base >= 0 && base <= 1000)
    ensures(result == base + 10)
{
    let mut acc = base;
    for i in 0..5 {
        acc += i;
    }
    return acc;
}

fn bucket_hash(x: i64, buckets: i64) -> i64
    requires(x >= 0 && buckets >= 1 && buckets <= 64)
    ensures(result >= 0 && result < 64)
{
    return x % buckets;
}

fn sum_bounded_for(n: i64) -> i64
    requires(n >= 0 && n <= 1000)
    ensures(result >= 0 && result <= 1000000)
{
    let mut acc = 0;
    for i in 0..n {
        acc += i;
    }
    return acc;
}

fn unannotated_while(n: i64) -> i64
    requires(n >= 0 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n {
        i += 1;
    }
    return i;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions[..3] {
            assert_eq!(f.proof_level, "universally_proven", "{} must prove", f.name);
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
            assert!(f.proof_notes.is_empty());
        }
        let unann = &rep.functions[3];
        assert_eq!(unann.name, "unannotated_while");
        assert_eq!(unann.proof_level, "bounded_grid_only");
        assert!(
            unann.proof_notes.iter().any(|n| n.contains("invariant")),
            "expected diagnostic note explaining missing while invariant: {:?}",
            unann.proof_notes
        );

        // Soundness: modulo by divisor that can be 0 MUST NOT be proven!
        let bad_mod = r#"
fn risky_mod(x: i64, d: i64) -> i64
    requires(x >= 0 && d >= 0 && d <= 10)
    ensures(result >= 0)
{
    return x % d;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_mod).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            !ov && !univ,
            "modulo with possible 0 divisor MUST NOT prove"
        );
    }

    #[test]
    fn square_monotonicity_bitnot_pow_and_inclusive_for_verifier() {
        let src = r#"
fn square_plus_one(x: i64) -> i64
    requires(x >= -10000 && x <= 10000)
    ensures(result >= 1 && result <= 100000001)
{
    return x * x + 1;
}

fn bit_not_involution(x: i64) -> i64
    ensures(result == x)
{
    return bit_not(bit_not(x));
}

fn even_power_nonneg(x: i64) -> i64
    requires(x >= -100 && x <= 100)
    ensures(result >= 0 && result <= 100000000)
{
    return pow_i64(x, 4);
}

fn sum_inclusive_cubes_like(n: i64) -> i64
    requires(n >= 0 && n <= 50)
    ensures(result >= 0 && result <= 125000)
{
    let mut acc = 0;
    for i in 1..=n {
        acc += i * i;
    }
    return acc;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: x * x without bounding x CAN overflow i64, so it MUST NOT prove universally!
        let ov_sq = r#"
fn risky_sq(x: i64) -> i64
    ensures(result >= 0)
{
    return x * x;
}
"#;
        let ov_mir = lower_and_check(&analyze(&parse(ov_sq).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&ov_mir.hir.functions[0]);
        assert!(
            !ov && !univ,
            "unbounded x * x can overflow and must NOT prove"
        );
    }

    #[test]
    fn if_expr_and_clamp_relational_prover() {
        let src = r#"
fn max_expr(a: i64, b: i64) -> i64
    ensures(result >= a && result >= b && (result == a || result == b))
{
    return if a >= b { a } else { b };
}

fn safe_div_expr(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 10000 && b >= 0 && b <= 100)
    ensures(result >= 0 && result <= 10000)
{
    return if b > 0 { a / b } else { 0 };
}

fn clamp_symbolic(x: i64, lo: i64, hi: i64) -> i64
    requires(lo <= hi)
    ensures(result >= lo && result <= hi)
{
    return clamp(x, lo, hi);
}

fn clamp_and_classify(x: i64) -> i64
    ensures(result >= 1 && result <= 3)
{
    let c = clamp(x, 0, 100);
    return if c >= 80 { 3 } else if c >= 40 { 2 } else { 1 };
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: clamp without proving lo <= hi CAN trap at runtime, so MUST NOT prove!
        let bad_clamp = r#"
fn risky_clamp(x: i64, lo: i64, hi: i64) -> i64
    ensures(result >= lo)
{
    return clamp(x, lo, hi);
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_clamp).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            !ov && !univ,
            "clamp without proven lo <= hi can trap and must NOT prove"
        );
    }

    #[test]
    fn bit_counts_match_expr_and_while_break_relational_prover() {
        let src = r#"
fn bit_bounds(x: i64) -> i64
    requires(x >= 1 && x <= 255)
    ensures(result >= 57 && result <= 190)
{
    return count_ones(x) + leading_zeros(x) + trailing_zeros(x);
}

fn match_max(a: i64, b: i64) -> i64
    ensures(result >= a && result >= b && (result == a || result == b))
{
    return match a >= b {
        true => a,
        false => b,
    };
}

fn capped_scan_break(n: i64, limit: i64) -> i64
    requires(n >= 0 && n <= 1000 && limit >= 0 && limit <= 1000)
    ensures(result >= 0 && result <= 1000)
{
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        if acc >= limit {
            break;
        }
        acc += 1;
        i += 1;
    }
    return acc;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: mutating `acc` BEFORE `break` outside the postcondition MUST NOT prove!
        let bad_break = r#"
fn unsafe_break_mutation(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result <= 10)
{
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        acc = 999;
        break;
    }
    return acc;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_break).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            ov && !univ,
            "mutation before break violates ensures(result <= 10) and MUST NOT universally prove"
        );
    }

    #[test]
    fn i64_match_rotations_and_while_continue_prover() {
        let src = r#"
fn safe_reciprocal_match(x: i64) -> i64
    requires(x >= 0 && x <= 1000)
    ensures(result >= 0 && result <= 1000)
{
    return match x {
        0 => 0,
        _ => 1000 / x,
    };
}

fn rotate_safe_weight(x: i64, shift: i64) -> i64
    requires(shift >= 0 && shift <= 63)
    ensures(result >= 0 && result <= 64)
{
    let r = rotate_left(x, shift);
    return count_ones(r);
}

fn skip_evens_continue(n: i64) -> i64
    requires(n >= 0 && n <= 500)
    ensures(result >= 0 && result <= 500)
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
    return acc;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness 1: `continue` without decrementing `decreases(n - i)` (infinite loop!) MUST NOT prove!
        let bad_cont = r#"
fn infinite_continue(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n
        invariant(i >= 0 && i <= n)
        decreases(n - i)
    {
        if i == 0 {
            continue;
        }
        i += 1;
    }
    return i;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_cont).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            !ov && !univ,
            "continue without variant decrement MUST NOT prove"
        );

        // Soundness 2: `rotate_left` with unproven shift (could be < 0 or > 63) MUST NOT prove!
        let bad_rot = r#"
fn risky_rotate(x: i64, shift: i64) -> i64
    ensures(result >= 0)
{
    return count_ones(rotate_left(x, shift));
}
"#;
        let rot_mir =
            lower_and_check(&analyze(&parse(bad_rot).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&rot_mir.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "rotate_left without shift in [0, 63] can trap and MUST NOT prove"
        );
    }

    #[test]
    fn match_ranges_saturating_and_for_break_continue_prover() {
        let src = r#"
fn safe_range_or_div(x: i64) -> i64
    requires(x >= -50 && x <= 200)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        -50..=-1 | 0 => 0,
        1..=10 | 20..=30 => 100 / x,
        _ => 100 / x,
    };
}

fn sat_math_never_overflows(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= 0)
    ensures(result >= 0)
{
    let s = saturating_add(a, b);
    let m = saturating_mul(s, 2);
    return saturating_sub(m, 0);
}

fn for_skip_and_break(n: i64) -> i64
    requires(n >= 0 && n <= 120)
    ensures(result >= 0 && result <= 120)
{
    let mut acc = 0;
    for i in 0..n {
        if i % 2 == 0 {
            continue;
        }
        if acc >= 50 {
            break;
        }
        acc += 1;
    }
    return acc;
}

fn small_const_for_break_continue(limit: i64) -> i64
    requires(limit >= 0 && limit <= 20)
    ensures(result >= 0 && result <= 20)
{
    let mut acc = 0;
    for i in 0..10 {
        if i % 2 == 0 {
            continue;
        }
        if acc >= limit {
            break;
        }
        acc += 1;
    }
    return acc;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-9 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness 1: `for` break mutating `acc` beyond postcondition MUST NOT prove!
        let bad_break = r#"
fn bad_for_break(n: i64) -> i64
    requires(n >= 0 && n <= 10)
    ensures(result >= 0 && result <= 10)
{
    let mut acc = 0;
    for i in 0..n {
        if i == 5 {
            acc = 500;
            break;
        }
        acc += 1;
    }
    return acc;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_break).expect("p")).expect("s")).expect("m");
        let (_, univ_bad, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            !univ_bad,
            "for loop with out-of-bounds break mutation MUST NOT universally prove"
        );
        let err = verify_contracts_bounded(&bad_mir)
            .expect_err("bounded checker must catch bad_for_break counterexample");
        assert!(err.contains("CONTRAEJEMPLO"));

        // Soundness 2: `match` range that fails to exclude `0` before `100 / x` MUST NOT prove!
        let bad_range = r#"
fn bad_range_div(x: i64) -> i64
    requires(x >= -5 && x <= 5)
    ensures(result >= -100 && result <= 100)
{
    return match x {
        -5..=-1 => 0,
        _ => 100 / x,
    };
}
"#;
        let bad_range_mir =
            lower_and_check(&analyze(&parse(bad_range).expect("p")).expect("s")).expect("m");
        let (ov_bad, univ_r_bad, _) =
            prove_fn_intervals_universally(&bad_range_mir.hir.functions[0]);
        assert!(
            !ov_bad && !univ_r_bad,
            "range match leaving 0 in wildcard before division MUST NOT prove"
        );
    }

    #[test]
    fn match_guards_and_wrapping_math_prover() {
        let src = r#"
fn guarded_div_i64(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        0..=100 if x > 0 => 100 / x,
        _ => 0,
    };
}

fn lazy_guard_under_range(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        1..=100 if 100 / x >= 10 => 100 / x,
        1..=100 => 100 / x,
        _ => 0,
    };
}

fn guarded_bool_stmt_match(x: i64, enable: i64) -> i64
    requires(x >= -10 && x <= 100 && enable >= 0 && enable <= 1)
    ensures(result >= 0 && result <= 100)
{
    let mut out = 0;
    match enable > 0 {
        true if x > 0 => {
            out = 100 / x;
        }
        true => {
            out = 0;
        }
        false => {
            out = 0;
        }
    }
    return out;
}

fn wrapping_unbounded_and_exact(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 50 && b >= 0 && b <= 50)
    ensures(result >= 0 && result <= 2600)
{
    let sum = wrapping_add(a, b);
    let diff = wrapping_sub(sum, b);
    let prod = wrapping_mul(diff, 50);
    return prod + sum;
}

fn wrapping_full_i64_never_traps(a: i64, b: i64) -> i64
    ensures(result >= 0 && result <= 100)
{
    let h = wrapping_add(wrapping_mul(a, 1315423911), wrapping_sub(b, 7));
    return clamp(h, 0, 100);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 5 Tier-10 contracts must verify");
        assert_eq!(rep.functions_checked, 5);
        assert_eq!(rep.universally_proven_functions, 5);
        assert_eq!(rep.termination_proven_functions, 5);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness 1: guard itself can divide by zero when `x == 0` MUST NOT prove!
        let bad_guard = r#"
fn bad_guard_div(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 1)
{
    return match x {
        0..=100 if 100 / x >= 1 => 1,
        _ => 0,
    };
}
"#;
        let bad_guard_mir =
            lower_and_check(&analyze(&parse(bad_guard).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&bad_guard_mir.hir.functions[0]);
        assert!(
            !ov1 && !univ1,
            "match guard that can divide by zero at x == 0 MUST NOT prove"
        );

        // Soundness 2: `x == 0` fails guard `x > 0` and falls into `_ => 100 / x` MUST NOT prove!
        let bad_fallthrough = r#"
fn bad_guard_fallthrough(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        0..=100 if x > 0 => 1,
        _ => 100 / x,
    };
}
"#;
        let bad_ft_mir =
            lower_and_check(&analyze(&parse(bad_fallthrough).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&bad_ft_mir.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "failing match guard falling through with x == 0 into 100 / x MUST NOT prove"
        );
    }

    #[test]
    fn relational_abs_min_max_clamp_assert_and_if_let_prover() {
        let src = r#"
fn abs_straddling_zero_dominates(x: i64) -> i64
    requires(x >= -1000000 && x <= 1000000)
    ensures(result >= 0 && result >= x)
{
    let a = abs(x);
    assert(a >= x);
    assert(a + x >= 0);
    return a;
}

fn abs_neg_exact_identity(a: i64, b: i64) -> i64
    requires(a >= -500 && a <= 500 && b >= a && b <= 500)
    ensures(result == b - a)
{
    let diff = abs(a - b);
    assert_eq(diff, b - a);
    return diff;
}

fn ordered_min_max_clamp_exact(a: i64, b: i64, x: i64) -> i64
    requires(a >= -100 && a <= 100 && b >= a && b <= 100 && x >= a && x <= b)
    ensures(result == x)
{
    let lo = min(a, b);
    let hi = max(a, b);
    assert_eq(lo, a);
    assert_eq(hi, b);
    return clamp(x, lo, hi);
}

fn if_let_range_div_safe(x: i64) -> i64
    requires(x >= -20 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    let mut out = 0;
    if let 1..=100 = x {
        out = 100 / x;
    } else {
        out = 0;
    }
    return out;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-11 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: false `assert_eq(abs(x), x)` when x can be negative MUST NOT prove!
        let bad_assert = r#"
fn bad_abs_eq(x: i64) -> i64
    requires(x >= -10 && x <= 10)
    ensures(result >= 0)
{
    let a = abs(x);
    assert_eq(a, x);
    return a;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_assert).expect("p")).expect("s")).expect("m");
        let (_, univ_bad, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            !univ_bad,
            "assert_eq(abs(x), x) when x can be negative MUST NOT prove universally"
        );
    }

    #[test]
    fn const_and_euclidean_div_rem_prover() {
        let src = r#"
const ALIGN: i64 = 16;
const LIMIT: i64 = 1_000_000;

fn align_down_remainder(n: i64) -> i64
    requires(n >= 0 && n <= LIMIT)
    ensures(result >= 0 && result < ALIGN)
{
    let blocks = n / ALIGN;
    let aligned = blocks * ALIGN;
    assert(aligned <= n);
    return n - aligned;
}

fn double_half_le_input(n: i64) -> i64
    requires(n >= 0 && n <= LIMIT)
    ensures(result >= 0 && result <= 1)
{
    let half = n / 2;
    assert(half + half <= n);
    return n - (half + half);
}

fn symbolic_mod_strictly_below_divisor(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= LIMIT && b >= 1 && b <= LIMIT)
    ensures(result >= 0 && result < b && result <= a)
{
    return a % b;
}

fn div_by_one_and_neg_one(x: i64) -> i64
    requires(x >= -1000 && x <= 1000)
    ensures(result == 0)
{
    let same = x / 1;
    let opp = x / -1;
    return same + opp;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-12 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: for negative `n`, `n / 2 <= n` is FALSE (-5 / 2 = -2 > -5) -> MUST NOT prove!
        let bad_neg_div = r#"
fn bad_neg_div_bound(n: i64) -> i64
    requires(n >= -100 && n <= 100)
    ensures(result <= n)
{
    return n / 2;
}
"#;
        let bad_mir =
            lower_and_check(&analyze(&parse(bad_neg_div).expect("p")).expect("s")).expect("m");
        let (_, univ_bad, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
        assert!(
            !univ_bad,
            "n / 2 <= n when n can be negative MUST NOT prove universally"
        );
    }

    #[test]
    fn bitmask_shr_midpoint_and_euclid_prover() {
        let src = r#"
const MASK_255: i64 = 0xFF;

fn unpack_u16_sum(x: i64) -> i64
    requires(x >= 0 && x <= 65_535)
    ensures(result >= 0 && result <= 510)
{
    let lo = bit_and(x, MASK_255);
    let hi = shr(x, 8);
    assert(hi * 256 <= x);
    assert(x - hi * 256 <= 255);
    return lo + hi;
}

fn binary_search_mid(lo: i64, hi: i64) -> i64
    requires(lo <= hi)
    ensures(result >= lo && result <= hi)
{
    return midpoint(lo, hi);
}

fn negative_euclid_bucket(x: i64, buckets: i64) -> i64
    requires(x >= -1_000_000 && x <= 1_000_000 && buckets >= 1 && buckets <= 64)
    ensures(result >= 0 && result < buckets)
{
    return rem_euclid(x, buckets);
}

fn signed_euclid_reconstruct(x: i64) -> i64
    requires(x >= -100_000 && x <= 100_000)
    ensures(result >= 0 && result <= 7)
{
    let q = div_euclid(x, 8);
    return x - q * 8;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-13 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness #1: shr with shift possibly >= 64 MUST NOT prove!
        let bad_shr = r#"
fn bad_shift(x: i64, s: i64) -> i64
    requires(x >= 0 && s >= 0 && s <= 64)
    ensures(result >= 0)
{
    return shr(x, s);
}
"#;
        let bad_shr_mir =
            lower_and_check(&analyze(&parse(bad_shr).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&bad_shr_mir.hir.functions[0]);
        assert!(
            !ov1 && !univ1,
            "shr with s <= 64 (can trap at 64) MUST NOT prove"
        );

        // Soundness #2: rem_euclid with divisor possibly 0 MUST NOT prove!
        let bad_euclid = r#"
fn bad_rem_e(x: i64, b: i64) -> i64
    requires(x >= -10 && x <= 10 && b >= 0 && b <= 10)
    ensures(result >= 0)
{
    return rem_euclid(x, b);
}
"#;
        let bad_euclid_mir =
            lower_and_check(&analyze(&parse(bad_euclid).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&bad_euclid_mir.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "rem_euclid with b possibly 0 MUST NOT prove"
        );
    }

    #[test]
    fn shl_bitor_and_bitxor_prover() {
        let src = r#"
fn pack_two_bytes(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 255 && lo >= 0 && lo <= 255)
    ensures(result == hi * 256 + lo && result >= 0 && result <= 65_535)
{
    let shifted = shl(hi, 8);
    let packed = bit_or(shifted, lo);
    assert_eq(shr(packed, 8), hi);
    return packed;
}

fn xor_disjoint_and_self(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 15 && lo >= 0 && lo <= 15)
    ensures(result == hi * 16 + lo)
{
    let zero = bit_xor(hi, hi);
    assert_eq(zero, 0);
    return bit_xor(shl(hi, 4), lo) + zero;
}

fn bitor_general_pow2_bound(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 10 && b >= 0 && b <= 12)
    ensures(result >= a && result >= b && result <= 15 && result <= a + b)
{
    return bit_or(a, b);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-14 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness #1: shl(x, 63) for x == 1 wraps to i64::MIN < 0 -> MUST NOT prove result >= 0!
        let bad_shl_sign = r#"
fn bad_shl63(x: i64) -> i64
    requires(x >= 0 && x <= 1)
    ensures(result >= 0)
{
    return shl(x, 63);
}
"#;
        let bad1 =
            lower_and_check(&analyze(&parse(bad_shl_sign).expect("p")).expect("s")).expect("m");
        let (_, univ1, _) = prove_fn_intervals_universally(&bad1.hir.functions[0]);
        assert!(!univ1, "shl(1, 63) == i64::MIN < 0 MUST NOT prove >= 0");

        // Soundness #2: shl with shift possibly >= 64 traps NX300 -> MUST NOT prove!
        let bad_shl_oob = r#"
fn bad_shl_oob(x: i64, s: i64) -> i64
    requires(x >= 0 && x <= 10 && s >= 0 && s <= 64)
    ensures(result >= 0)
{
    return shl(x, s);
}
"#;
        let bad2 =
            lower_and_check(&analyze(&parse(bad_shl_oob).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&bad2.hir.functions[0]);
        assert!(!ov2 && !univ2, "shl with s <= 64 MUST NOT prove");
    }

    #[test]
    fn pow2_ilog2_and_bitand_unpack_prover() {
        let src = r#"
fn pack_unpack_both_bytes(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 255 && lo >= 0 && lo <= 255)
    ensures(result == hi + lo && result >= 0 && result <= 510)
{
    let packed = bit_or(shl(hi, 8), lo);
    let u_hi = shr(packed, 8);
    let u_lo = bit_and(packed, 255);
    assert_eq(u_hi, hi);
    assert_eq(u_lo, lo);
    return u_hi + u_lo;
}

fn guarded_pow2_log(x: i64) -> i64
    requires(x >= -100 && x <= 1024)
    ensures(result >= 0 && result <= 1024)
{
    if is_power_of_two(x) {
        return ilog2(x);
    }
    return next_power_of_two(x);
}

fn capacity_budget(n: i64) -> i64
    requires(n >= 1 && n <= 500)
    ensures(result >= n && result <= 2 * n - 1 && result <= 512)
{
    return next_power_of_two(n);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-15 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness #1: ilog2(0) traps NX300 -> x >= 0 MUST NOT prove!
        let bad_ilog = r#"
fn bad_ilog_zero(x: i64) -> i64
    requires(x >= 0 && x <= 16)
    ensures(result >= 0)
{
    return ilog2(x);
}
"#;
        let bad1 = lower_and_check(&analyze(&parse(bad_ilog).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&bad1.hir.functions[0]);
        assert!(!ov1 && !univ1, "ilog2(0) traps and MUST NOT prove");

        // Soundness #2: next_power_of_two(2^62 + 1) traps NX300 -> MUST NOT prove!
        let bad_p2 = r#"
fn bad_next_p2_ov(x: i64) -> i64
    requires(x >= 1 && x <= 4_611_686_018_427_387_905)
    ensures(result >= 1)
{
    return next_power_of_two(x);
}
"#;
        let bad2 = lower_and_check(&analyze(&parse(bad_p2).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&bad2.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "next_power_of_two(2^62 + 1) traps and MUST NOT prove"
        );
    }

    #[test]
    fn abs_diff_swap_bytes_and_reverse_bits_prover() {
        let src = r#"
fn ordered_abs_diff(a: i64, b: i64) -> i64
    requires(a >= b && b >= -10_000 && a <= 10_000)
    ensures(result == a - b && result >= 0)
{
    return abs_diff(a, b);
}

fn symmetric_nonneg_diff(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 5000 && b >= 0 && b <= 5000)
    ensures(result >= 0 && result >= a - b && result >= b - a && result <= a + b && result <= 5000)
{
    return abs_diff(a, b);
}

fn double_involution_roundtrip(x: i64) -> i64
    requires(x >= -1_000_000 && x <= 1_000_000)
    ensures(result == x)
{
    let s = swap_bytes(x);
    let back1 = swap_bytes(s);
    assert_eq(back1, x);
    let r = reverse_bits(back1);
    return reverse_bits(r);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-16 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: abs_diff(i64::MAX, -1) overflows i64 -> MUST NOT prove!
        let bad_diff = r#"
fn bad_abs_diff_ov(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= -1 && b <= 0)
    ensures(result >= 0)
{
    return abs_diff(a, b);
}
"#;
        let bad = lower_and_check(&analyze(&parse(bad_diff).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&bad.hir.functions[0]);
        assert!(
            !ov && !univ,
            "abs_diff(i64::MAX, -1) traps overflow and MUST NOT prove"
        );
    }

    #[test]
    fn isqrt_saturating_abs_and_saturating_neg_prover() {
        let src = r#"
fn safe_isqrt_norm(x: i64) -> i64
    requires(x >= 16 && x <= 10_000)
    ensures(result >= 4 && result <= 100 && result * 4 <= x)
{
    let r = isqrt(x);
    assert(r <= x);
    return r;
}

fn sat_abs_full_range(x: i64) -> i64
    requires(x <= 1000)
    ensures(result >= 0 && result >= x)
{
    return saturating_abs(x);
}

fn sat_neg_exact_involution(x: i64) -> i64
    requires(x >= -500_000 && x <= 500_000)
    ensures(result == x)
{
    let n = saturating_neg(x);
    assert_eq(n + x, 0);
    return saturating_neg(n);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-17 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: isqrt(-1) traps NX300 -> MUST NOT prove!
        let bad_sqrt = r#"
fn bad_neg_isqrt(x: i64) -> i64
    requires(x >= -1 && x <= 100)
    ensures(result >= 0)
{
    return isqrt(x);
}
"#;
        let bad = lower_and_check(&analyze(&parse(bad_sqrt).expect("p")).expect("s")).expect("m");
        let (ov, univ, _) = prove_fn_intervals_universally(&bad.hir.functions[0]);
        assert!(!ov && !univ, "isqrt(-1) traps NX300 and MUST NOT prove");
    }

    #[test]
    fn leading_trailing_ones_and_next_multiple_of_prover() {
        let src = r#"
fn align_page_64(n: i64) -> i64
    requires(n >= 0 && n <= 1_000_000)
    ensures(result >= n && result <= n + 63 && result % 64 == 0)
{
    let aligned = next_multiple_of(n, 64);
    assert_eq(rem_euclid(aligned, 64), 0);
    return aligned;
}

fn align_dynamic(n: i64, stride: i64) -> i64
    requires(n >= 0 && n <= 10_000 && stride >= 1 && stride <= 256)
    ensures(result >= n && result <= n + stride - 1)
{
    return next_multiple_of(n, stride);
}

fn bit_ones_bounds(pos: i64, neg: i64) -> i64
    requires(pos >= 0 && pos <= 100_000 && neg <= -1 && neg >= -100_000)
    ensures(result >= 1 && result <= 127)
{
    assert_eq(leading_ones(pos), 0);
    let lp = leading_ones(neg);
    let tp = trailing_ones(pos);
    return lp + tp;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-18 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness 1: negative input traps NX300 -> MUST NOT prove!
        let bad_neg = r#"
fn bad_nm_neg(a: i64) -> i64
    requires(a >= -1 && a <= 100)
    ensures(result >= 0)
{
    return next_multiple_of(a, 8);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_neg).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(
            !ov1 && !univ1,
            "next_multiple_of(-1, 8) traps and MUST NOT prove"
        );

        // Soundness 2: overflow near i64::MAX -> MUST NOT prove!
        let bad_ov = r#"
fn bad_nm_ov(a: i64) -> i64
    requires(a >= 0)
    ensures(result >= a)
{
    return next_multiple_of(a, 8);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_ov).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "next_multiple_of(i64::MAX, 8) traps overflow and MUST NOT prove"
        );
    }

    #[test]
    fn div_ceil_div_floor_and_sar_prover() {
        let src = r#"
fn ceil_blocks(n: i64) -> i64
    requires(n >= -100_000 && n <= 100_000)
    ensures(result * 16 >= n && result * 16 <= n + 15)
{
    let q = div_ceil(n, 16);
    assert_eq(div_ceil(n * 16, 16), n);
    assert_eq(div_ceil(n * 16 + 3, 16), n + 1);
    return q;
}

fn floor_and_sar(x: i64) -> i64
    requires(x >= -100_000 && x <= 100_000)
    ensures(result * 8 <= x && result * 8 >= x - 7)
{
    let f = div_floor(x, 8);
    let s = sar(x, 3);
    assert(f * 8 <= x && f * 8 >= x - 7);
    assert_eq(div_floor(x * 8 + 7, 8), x);
    assert_eq(sar(x * 8 + 7, 3), x);
    return s;
}

fn sign_bit_mask(neg: i64, pos: i64) -> i64
    requires(neg <= -1 && neg >= -10_000 && pos >= 0 && pos <= 10_000)
    ensures(result == -1)
{
    assert_eq(sar(pos, 63), 0);
    return sar(neg, 63);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-19 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness 1: divisor may be 0 -> MUST NOT prove!
        let bad_zero = r#"
fn bad_dc_zero(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 100 && b >= 0 && b <= 10)
    ensures(result >= 0)
{
    return div_ceil(a, b);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_zero).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(!ov1 && !univ1, "div_ceil(a, 0) traps and MUST NOT prove");

        // Soundness 2: i64::MIN / -1 overflows -> MUST NOT prove!
        let bad_min = r#"
fn bad_df_min(a: i64) -> i64
    requires(a <= 0)
    ensures(result >= 0)
{
    return div_floor(a, -1);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_min).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "div_floor(i64::MIN, -1) overflows and MUST NOT prove"
        );

        // Soundness 3: sar with shift > 63 traps -> MUST NOT prove!
        let bad_sar = r#"
fn bad_sar_range(a: i64, s: i64) -> i64
    requires(a >= 0 && a <= 100 && s >= 0 && s <= 64)
    ensures(result >= 0)
{
    return sar(a, s);
}
"#;
        let b3 = lower_and_check(&analyze(&parse(bad_sar).expect("p")).expect("s")).expect("m");
        let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
        assert!(!ov3 && !univ3, "sar(a, 64) traps and MUST NOT prove");
    }

    #[test]
    fn bit_get_bit_set_and_bit_clear_prover() {
        let src = r#"
fn flag_roundtrip(x: i64) -> i64
    requires(x >= 0 && x <= 100_000)
    ensures(result >= x && result <= x + 8)
{
    let s = bit_set(x, 3);
    assert_eq(bit_get(s, 3), 1);
    assert_eq(bit_set(s, 3), s);
    let c = bit_clear(s, 3);
    assert_eq(bit_get(c, 3), 0);
    assert_eq(bit_clear(c, 3), c);
    assert_eq(bit_set(c, 3), s);
    return s;
}

fn clear_sign_nonneg(x: i64) -> i64
    ensures(result >= 0)
{
    let pos = bit_clear(x, 63);
    assert_eq(bit_get(pos, 63), 0);
    let neg = bit_set(pos, 63);
    assert(neg < 0);
    assert_eq(bit_get(neg, 63), 1);
    return pos;
}

fn dynamic_bit_bounds(x: i64, k: i64) -> i64
    requires(k >= 0 && k <= 63)
    ensures(result >= 0 && result <= 1)
{
    return bit_get(x, k);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-20 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: bit index 64 or -1 traps NX300 -> MUST NOT prove!
        let bad_idx = r#"
fn bad_bit_idx(x: i64, k: i64) -> i64
    requires(k >= 0 && k <= 64)
    ensures(result >= 0 && result <= 1)
{
    return bit_get(x, k);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_idx).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(!ov1 && !univ1, "bit_get(x, 64) traps and MUST NOT prove");

        let bad_neg_idx = r#"
fn bad_bit_neg(x: i64, k: i64) -> i64
    requires(k >= -1 && k <= 63)
    ensures(result >= 0)
{
    return bit_clear(x, k);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_neg_idx).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(!ov2 && !univ2, "bit_clear(x, -1) traps and MUST NOT prove");
    }

    #[test]
    fn bit_toggle_bit_mask_and_bit_extract_prover() {
        let src = r#"
fn toggle_involution_and_complement(x: i64, k: i64) -> i64
    requires(x >= 0 && x <= 100_000 && k >= 0 && k <= 63)
    ensures(result == x)
{
    let b0 = bit_get(x, 3);
    let t = bit_toggle(x, 3);
    let b1 = bit_get(t, 3);
    assert_eq(b0 + b1, 1);
    assert_eq(bit_toggle(t, 3), x);
    let td = bit_toggle(x, k);
    return bit_toggle(td, k);
}

fn mask_and_extract_exact_bounds(x: i64, n: i64) -> i64
    requires(x >= 0 && x <= 255 && n >= 2 && n <= 8)
    ensures(result >= 3 && result <= 255)
{
    assert_eq(bit_extract(x, 0, 8), x);
    assert_eq(bit_extract(x, 0, 64), x);
    assert_eq(bit_extract(x, 64, 0), 0);
    let s = bit_set(x, 4);
    assert_eq(bit_extract(s, 4, 1), 1);
    let f = bit_toggle(s, 4);
    assert_eq(bit_extract(f, 4, 1), 0);
    assert_eq(f, s - 16);
    return bit_mask(n);
}

fn extract_nibble_and_sign_flip(x: i64) -> i64
    ensures(result >= 0 && result <= 15)
{
    let neg = bit_set(x, 63);
    let pos = bit_toggle(neg, 63);
    assert(pos >= 0);
    assert_eq(bit_get(pos, 63), 0);
    return bit_extract(pos, 4, 4);
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-21 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: trapping index/mask/extract bounds MUST NOT prove!
        let bad_toggle = r#"
fn bad_toggle(x: i64, k: i64) -> i64
    requires(k >= 0 && k <= 64)
    ensures(result == x)
{
    return bit_toggle(bit_toggle(x, k), k);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_toggle).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(!ov1 && !univ1, "bit_toggle(x, 64) traps and MUST NOT prove");

        let bad_mask = r#"
fn bad_mask(n: i64) -> i64
    requires(n >= 0 && n <= 65)
    ensures(result >= -1)
{
    return bit_mask(n);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_mask).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(!ov2 && !univ2, "bit_mask(65) traps and MUST NOT prove");

        let bad_extract = r#"
fn bad_extract(x: i64) -> i64
    ensures(result >= 0 && result <= 31)
{
    return bit_extract(x, 60, 5);
}
"#;
        let b3 = lower_and_check(&analyze(&parse(bad_extract).expect("p")).expect("s")).expect("m");
        let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
        assert!(
            !ov3 && !univ3,
            "bit_extract(x, 60, 5) traps and MUST NOT prove"
        );
    }

    #[test]
    fn bit_replace_wrapping_pow_and_compound_bitwise_prover() {
        let src = r#"
fn pack_header_noninterference(hdr: i64, ver: i64, port: i64) -> i64
    requires(ver >= 0 && ver <= 15 && port >= 0 && port <= 65535)
    ensures(result == port)
{
    let flags = ver + 16;
    let orig_hi = bit_extract(hdr, 40, 8);
    let orig_b39 = bit_get(hdr, 39);
    let p1 = bit_replace(hdr, 0, 4, ver);
    let p2 = bit_replace(p1, 8, 8, flags);
    let p3 = bit_replace(p2, 16, 16, port);
    assert_eq(bit_extract(p3, 0, 4), ver);
    assert_eq(bit_extract(p3, 8, 8), flags);
    assert_eq(bit_extract(p3, 16, 16), port);
    assert_eq(bit_extract(p3, 40, 8), orig_hi);
    assert_eq(bit_get(p3, 39), orig_b39);
    assert_eq(bit_replace(p3, 64, 0, 99), p3);
    assert_eq(bit_replace(p3, 0, 64, ver), ver);
    return bit_extract(p3, 16, 16);
}

fn compound_bitwise_pack_and_sign(a: i64) -> i64
    requires(a >= 0 && a <= 63)
    ensures(result >= 0 && result == a * 16 + 9)
{
    let mut reg = a;
    reg <<= 4;
    reg |= 9;
    let cleared = bit_replace(reg, 63, 1, 0);
    assert(cleared >= 0);
    assert_eq(wrapping_pow(2, 10), 1024);
    assert_eq(wrapping_pow(2, 64), 0);
    return reg;
}

fn replace_sets_and_clears_sign_bit(x: i64) -> i64
    ensures(result >= 0)
{
    let neg = bit_replace(x, 63, 1, 1);
    assert(neg < 0);
    let pos = bit_replace(neg, 63, 1, 0);
    assert_eq(bit_get(pos, 63), 0);
    return pos;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-22 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: trapping bit_replace range and negative wrapping_pow exp MUST NOT prove!
        let bad_rep = r#"
fn bad_replace(x: i64, v: i64) -> i64
    ensures(result >= 0 || result < 0)
{
    return bit_replace(x, 60, 5, v);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_rep).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(
            !ov1 && !univ1,
            "bit_replace(x, 60, 5, v) traps and MUST NOT prove"
        );

        let bad_wp = r#"
fn bad_wp(a: i64, e: i64) -> i64
    requires(e >= -1 && e <= 10)
    ensures(result >= 0 || result < 0)
{
    return wrapping_pow(a, e);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_wp).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "wrapping_pow(a, -1) traps and MUST NOT prove"
        );
    }

    #[test]
    fn sign_zero_extend_and_gcd_prover() {
        let src = r#"
fn sign_extend_idempotent_and_sign_rep(x: i64, bits: i64) -> i64
    requires(bits >= 1 && bits <= 16)
    ensures(result >= -32768 && result <= 32767)
{
    let s8 = sign_extend(x, 8);
    assert(s8 >= -128 && s8 <= 127);
    assert_eq(sign_extend(s8, 8), s8);
    assert_eq(sign_extend(s8, 16), s8);
    assert_eq(sign_extend(x, 64), x);
    let pos_byte = bit_clear(x, 7);
    assert(sign_extend(pos_byte, 8) >= 0);
    let neg_byte = bit_set(x, 7);
    assert(sign_extend(neg_byte, 8) < 0);
    return sign_extend(x, bits);
}

fn zero_extend_extract_and_replace_laws(x: i64, v: i64) -> i64
    requires(v >= 0 && v <= 255)
    ensures(result == v)
{
    let z8 = zero_extend(x, 8);
    assert(z8 >= 0 && z8 <= 255);
    assert_eq(z8, bit_extract(x, 0, 8));
    assert_eq(zero_extend(z8, 8), z8);
    assert_eq(zero_extend(z8, 16), z8);
    assert_eq(zero_extend(x, 1), bit_get(x, 0));
    assert_eq(zero_extend(x, 64), x);
    let patched = bit_replace(x, 0, 8, v);
    return zero_extend(patched, 8);
}

fn gcd_algebraic_and_relational_bounds(a: i64, b: i64) -> i64
    requires(a >= 1 && b >= 1)
    ensures(result >= 1 && result <= a && result <= b)
{
    let g = gcd_i64(a, b);
    assert_eq(g, gcd_i64(b, a));
    assert_eq(gcd_i64(a, 0), a);
    assert_eq(gcd_i64(0, b), b);
    assert_eq(gcd_i64(a, a), a);
    assert_eq(gcd_i64(a, 1), 1);
    assert_eq(gcd_i64(-a, 0), a);
    assert_eq(gcd_i64(48, 18), 6);
    return g;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-23 contracts must verify");
        assert_eq!(rep.functions_checked, 3);
        assert_eq!(rep.universally_proven_functions, 3);
        assert_eq!(rep.termination_proven_functions, 3);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: sign_extend(x, 0), zero_extend(x, 65), gcd_i64(MIN, 0), gcd_i64(a, b) unconstrained MUST NOT prove!
        let bad_sx = r#"
fn bad_sx(x: i64, b: i64) -> i64
    requires(b >= 0 && b <= 8)
    ensures(result >= 0 || result < 0)
{
    return sign_extend(x, b);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_sx).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(!ov1 && !univ1, "sign_extend(x, 0) traps and MUST NOT prove");

        let bad_zx = r#"
fn bad_zx(x: i64) -> i64
    ensures(result >= 0 || result < 0)
{
    return zero_extend(x, 65);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_zx).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "zero_extend(x, 65) traps and MUST NOT prove"
        );

        let bad_gcd_min = r#"
fn bad_gcd(a: i64) -> i64
    ensures(result >= 0)
{
    return gcd_i64(a, 0);
}
"#;
        let b3 = lower_and_check(&analyze(&parse(bad_gcd_min).expect("p")).expect("s")).expect("m");
        let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
        assert!(
            !ov3 && !univ3,
            "gcd_i64(i64::MIN, 0) traps and MUST NOT prove"
        );

        let bad_gcd_both = r#"
fn bad_gcd2(a: i64, b: i64) -> i64
    ensures(result >= 0)
{
    return gcd_i64(a, b);
}
"#;
        let b4 =
            lower_and_check(&analyze(&parse(bad_gcd_both).expect("p")).expect("s")).expect("m");
        let (ov4, univ4, _) = prove_fn_intervals_universally(&b4.hir.functions[0]);
        assert!(
            !ov4 && !univ4,
            "gcd_i64(i64::MIN, i64::MIN) traps and MUST NOT prove"
        );
    }

    #[test]
    fn lcm_multiple_and_ilog10_prover() {
        let src = r#"
fn lcm_algebraic_and_relational_bounds(a: i64, b: i64) -> i64
    requires(a >= 1 && a <= 1000000 && b >= 1 && b <= 1000000)
    ensures(result >= a && result >= b && result <= 1000000000000)
{
    let l = lcm_i64(a, b);
    assert_eq(l, lcm_i64(b, a));
    assert_eq(lcm_i64(a, 0), 0);
    assert_eq(lcm_i64(0, b), 0);
    assert_eq(lcm_i64(a, a), a);
    assert_eq(lcm_i64(a, 1), a);
    assert_eq(lcm_i64(a, -1), a);
    assert_eq(lcm_i64(-a, 0), 0);
    assert_eq(lcm_i64(12, 18), 36);
    return l;
}

fn lcm_negative_relational_bounds(a: i64, b: i64) -> i64
    requires(a >= -1000 && a <= -1 && b >= 1 && b <= 1000)
    ensures(result >= -a && result >= b && result <= 1000000)
{
    let l = lcm_i64(a, b);
    assert_eq(l, lcm_i64(b, a));
    assert_eq(lcm_i64(a, -1), -a);
    assert_eq(lcm_i64(a, a), -a);
    return l;
}

fn is_multiple_of_divisibility_laws(x: i64, a: i64) -> i64
    requires(x >= 0 && x <= 100000 && a >= 1 && a <= 100000)
    ensures(result == 1)
{
    assert(is_multiple_of(x * 6, 3));
    assert(is_multiple_of(next_multiple_of(x, 8), 8));
    assert(is_multiple_of(x, 1));
    assert(is_multiple_of(x, -1));
    assert(is_multiple_of(0, x));
    assert(!is_multiple_of(a, 0));
    assert(is_multiple_of(18, 6));
    assert(!is_multiple_of(19, 6));
    assert(is_multiple_of(0, 0));
    return 1;
}

fn ilog10_monotonic_and_exact(x: i64) -> i64
    requires(x >= 1 && x <= 1000000)
    ensures(result >= 0 && result <= 6)
{
    assert_eq(ilog10(1), 0);
    assert_eq(ilog10(999), 2);
    assert_eq(ilog10(1000), 3);
    let y = ilog10(x);
    assert(y >= 0 && y <= 6);
    return y;
}
"#;
        let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
        let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-24 contracts must verify");
        assert_eq!(rep.functions_checked, 4);
        assert_eq!(rep.universally_proven_functions, 4);
        assert_eq!(rep.termination_proven_functions, 4);
        for f in &rep.functions {
            assert_eq!(
                f.proof_level, "universally_proven",
                "{} must be universally proven (notes: {:?})",
                f.name, f.proof_notes
            );
            assert!(f.overflow_free_proven);
            assert!(f.termination_proven);
        }

        // Soundness: ilog10(0) traps -> x >= 0 MUST NOT prove!
        let bad_ilog10 = r#"
fn bad_ilog10(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0)
{
    return ilog10(x);
}
"#;
        let b1 = lower_and_check(&analyze(&parse(bad_ilog10).expect("p")).expect("s")).expect("m");
        let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
        assert!(!ov1 && !univ1, "ilog10(0) traps and MUST NOT prove");

        // Soundness: lcm_i64(i64::MIN, 1) overflows i64::MAX -> unconstrained a MUST NOT prove!
        let bad_lcm_min = r#"
fn bad_lcm_min(a: i64) -> i64
    ensures(result >= 0)
{
    return lcm_i64(a, 1);
}
"#;
        let b2 = lower_and_check(&analyze(&parse(bad_lcm_min).expect("p")).expect("s")).expect("m");
        let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
        assert!(
            !ov2 && !univ2,
            "lcm_i64(i64::MIN, 1) overflows and MUST NOT prove"
        );

        // Soundness: unconstrained lcm_i64(a, b) overflows -> MUST NOT prove!
        let bad_lcm_unconstrained = r#"
fn bad_lcm_pair(a: i64, b: i64) -> i64
    ensures(result >= 0)
{
    return lcm_i64(a, b);
}
"#;
        let b3 = lower_and_check(&analyze(&parse(bad_lcm_unconstrained).expect("p")).expect("s"))
            .expect("m");
        let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
        assert!(
            !ov3 && !univ3,
            "unconstrained lcm_i64(a, b) overflows and MUST NOT prove"
        );
    }
}
