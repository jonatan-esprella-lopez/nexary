#![forbid(unsafe_code)]

//! `nex-wasm`: Emisor binario directo W3C WebAssembly 1.0 (`.wasm`) desde `MirProgram`,
//! sin `rustc` ni dependencias externas y 100% en Rust seguro (`#![forbid(unsafe_code)]`).
//!
//! Garantías semánticas preservadas:
//! - Aritmética `i64` checked con trap (`unreachable`) en overflow, división por cero y `i64::MIN / -1` / `% -1`.
//! - Flotante `f64` IEEE-754 binary64 bit-exacto (sin fast-math).
//! - Lógica cortocircuito (`&&`, `||`), control de flujo estructurado (`if`/`else`, `while`, `break`, `continue`),
//!   recursión y llamadas entre funciones exportadas.

mod aggregates;
pub mod component;
mod heap;
mod simd;

use aggregates::{
    is_aggregate_type, is_option_type, is_result_type, unwrap_future_type, LayoutTable,
};
pub use component::{
    emit_wasm_component_bytes, validate_wasm_component_bytes, EmittedComponent, VerifiedComponent,
    COMPONENT_MAGIC_HEADER,
};
use heap::{expr_references_symbol, is_heap_handle_type, HeapHelpers, RodataPool};
use nex_mir::{MirProgram, ProofAnnotations};
use nex_sema::{
    BuiltinOp, EnumId, FnId, HirExpr, HirExprKind, HirFn, HirPattern, HirProgram, HirStmt,
    HirStmtKind, StructId, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, Span, UnaryOp};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Instant;

const WASM_I32: u8 = 0x7F;
const WASM_I64: u8 = 0x7E;
const WASM_F32: u8 = 0x7D;
const WASM_F64: u8 = 0x7C;
const WASM_V128: u8 = 0x7B;
const WASM_EMPTY: u8 = 0x40;

#[derive(Debug, Clone)]
pub enum WasmError {
    Unsupported(String),
    NoExportableFunctions,
}

impl fmt::Display for WasmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WasmError::Unsupported(s) => write!(f, "no soportado por backend nex-wasm: {s}"),
            WasmError::NoExportableFunctions => {
                write!(f, "el programa no contiene funciones exportables a Wasm")
            }
        }
    }
}

impl std::error::Error for WasmError {}

#[derive(Debug, Clone)]
pub struct EmittedWasm {
    pub bytes: Vec<u8>,
    pub exported_functions: Vec<String>,
    pub compile_us: f64,
    pub elided_checks: usize,
}

#[derive(Debug, Clone)]
pub struct EmittedWit {
    pub wit: String,
    pub package: String,
    pub interface: String,
    pub exported_functions: Vec<String>,
    pub exported_types: Vec<String>,
}

fn is_wit_keyword(s: &str) -> bool {
    matches!(
        s,
        "use"
            | "type"
            | "func"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "s8"
            | "s16"
            | "s32"
            | "s64"
            | "f32"
            | "f64"
            | "char"
            | "record"
            | "flags"
            | "variant"
            | "enum"
            | "option"
            | "result"
            | "list"
            | "tuple"
            | "string"
            | "bool"
            | "own"
            | "borrow"
            | "resource"
            | "static"
            | "interface"
            | "world"
            | "package"
            | "import"
            | "export"
            | "include"
            | "with"
            | "as"
            | "from"
    )
}

fn to_wit_ident(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = true;
    let mut prev_lower_or_digit = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_lower_or_digit && !prev_sep {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
            prev_lower_or_digit = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        } else if !prev_sep {
            out.push('-');
            prev_sep = true;
            prev_lower_or_digit = false;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert_str(0, "n-");
    }
    if is_wit_keyword(&out) {
        format!("%{out}")
    } else {
        out
    }
}

fn wit_type_name(
    ty: TypeId,
    struct_names: &HashMap<StructId, String>,
    enum_names: &HashMap<EnumId, String>,
) -> Result<String, WasmError> {
    match ty {
        TypeId::I8 => Ok("s8".to_string()),
        TypeId::I16 => Ok("s16".to_string()),
        TypeId::I32 => Ok("s32".to_string()),
        TypeId::I64 => Ok("s64".to_string()),
        TypeId::U8 => Ok("u8".to_string()),
        TypeId::U16 => Ok("u16".to_string()),
        TypeId::U32 => Ok("u32".to_string()),
        TypeId::U64 => Ok("u64".to_string()),
        TypeId::F32 => Ok("f32".to_string()),
        TypeId::F64 => Ok("f64".to_string()),
        TypeId::Bool => Ok("bool".to_string()),
        TypeId::String => Ok("string".to_string()),
        TypeId::Bytes => Ok("list<u8>".to_string()),
        TypeId::OptionI64 => Ok("option<s64>".to_string()),
        TypeId::OptionF64 => Ok("option<f64>".to_string()),
        TypeId::OptionBool => Ok("option<bool>".to_string()),
        TypeId::OptionString => Ok("option<string>".to_string()),
        TypeId::OptionStruct(sid) => {
            let inner = struct_names.get(&sid).ok_or_else(|| {
                WasmError::Unsupported(format!("struct {:?} no registrado en WIT", sid))
            })?;
            Ok(format!("option<{inner}>"))
        }
        TypeId::OptionEnum(eid) => {
            let inner = enum_names.get(&eid).ok_or_else(|| {
                WasmError::Unsupported(format!("enum {:?} no registrado en WIT", eid))
            })?;
            Ok(format!("option<{inner}>"))
        }
        TypeId::ResultI64 => Ok("result<s64, string>".to_string()),
        TypeId::ResultF64 => Ok("result<f64, string>".to_string()),
        TypeId::ResultBool => Ok("result<bool, string>".to_string()),
        TypeId::ResultString => Ok("result<string, string>".to_string()),
        TypeId::ResultStruct(sid) => {
            let inner = struct_names.get(&sid).ok_or_else(|| {
                WasmError::Unsupported(format!("struct {:?} no registrado en WIT", sid))
            })?;
            Ok(format!("result<{inner}, string>"))
        }
        TypeId::ResultEnum(eid) => {
            let inner = enum_names.get(&eid).ok_or_else(|| {
                WasmError::Unsupported(format!("enum {:?} no registrado en WIT", eid))
            })?;
            Ok(format!("result<{inner}, string>"))
        }
        TypeId::ListI64 => Ok("list<s64>".to_string()),
        TypeId::ListF64 => Ok("list<f64>".to_string()),
        TypeId::ListBool => Ok("list<bool>".to_string()),
        TypeId::ListString => Ok("list<string>".to_string()),
        TypeId::ListStruct(sid) => {
            let inner = struct_names.get(&sid).ok_or_else(|| {
                WasmError::Unsupported(format!("struct {:?} no registrado en WIT", sid))
            })?;
            Ok(format!("list<{inner}>"))
        }
        TypeId::ListEnum(eid) => {
            let inner = enum_names.get(&eid).ok_or_else(|| {
                WasmError::Unsupported(format!("enum {:?} no registrado en WIT", eid))
            })?;
            Ok(format!("list<{inner}>"))
        }
        TypeId::MapStringI64 => Ok("list<tuple<string, s64>>".to_string()),
        TypeId::MapStringF64 => Ok("list<tuple<string, f64>>".to_string()),
        TypeId::MapStringBool => Ok("list<tuple<string, bool>>".to_string()),
        TypeId::MapStringString => Ok("list<tuple<string, string>>".to_string()),
        TypeId::Struct(sid) => struct_names.get(&sid).cloned().ok_or_else(|| {
            WasmError::Unsupported(format!("struct {:?} no registrado en WIT", sid))
        }),
        TypeId::Enum(eid) => enum_names
            .get(&eid)
            .cloned()
            .ok_or_else(|| WasmError::Unsupported(format!("enum {:?} no registrado en WIT", eid))),
        other => Err(WasmError::Unsupported(format!(
            "tipo '{}' no exportable en interfaz WASI 0.2 WIT",
            other.display_name()
        ))),
    }
}

/// Emits a deterministic WASI 0.2 Component Model (`.wit`) interface describing all
/// records, enums/variants, exported functions, declared capabilities, and contracts in `mir`.
pub fn emit_wit_interface(
    mir: &MirProgram,
    package_name: &str,
    interface_name: &str,
) -> Result<EmittedWit, WasmError> {
    if mir.hir.functions.is_empty() && mir.hir.structs.is_empty() && mir.hir.enums.is_empty() {
        return Err(WasmError::NoExportableFunctions);
    }

    let pkg = to_wit_ident(package_name)
        .trim_start_matches('%')
        .to_string();
    let iface = to_wit_ident(interface_name)
        .trim_start_matches('%')
        .to_string();

    let mut used_type_names: HashSet<String> = HashSet::new();
    let mut struct_names: HashMap<StructId, String> = HashMap::new();
    let mut enum_names: HashMap<EnumId, String> = HashMap::new();
    let mut exported_types = Vec::new();

    for st in &mir.hir.structs {
        let mut candidate = to_wit_ident(&st.name);
        if !used_type_names.insert(candidate.clone()) {
            candidate = format!("{}-{}", candidate.trim_start_matches('%'), st.id.0);
            used_type_names.insert(candidate.clone());
        }
        struct_names.insert(st.id, candidate.clone());
        exported_types.push(candidate);
    }
    for en in &mir.hir.enums {
        let mut candidate = to_wit_ident(&en.name);
        if !used_type_names.insert(candidate.clone()) {
            candidate = format!("{}-{}", candidate.trim_start_matches('%'), en.id.0);
            used_type_names.insert(candidate.clone());
        }
        enum_names.insert(en.id, candidate.clone());
        exported_types.push(candidate);
    }

    let mut wit = String::new();
    wit.push_str("// Generated by NEXARY Forge (WASI 0.2 Component Model WIT)\n");
    let caps: Vec<&str> = mir
        .hir
        .declared_capabilities
        .iter()
        .map(|e| e.as_str())
        .collect();
    wit.push_str(&format!("// capabilities: [{}]\n", caps.join(", ")));
    wit.push_str(&format!("package nexary:{pkg}@0.1.0;\n\n"));
    wit.push_str(&format!("interface {iface} {{\n"));

    for st in &mir.hir.structs {
        let sname = &struct_names[&st.id];
        wit.push_str(&format!("    record {sname} {{\n"));
        for (fname, fty) in &st.fields {
            let wt = wit_type_name(*fty, &struct_names, &enum_names)?;
            wit.push_str(&format!("        {}: {wt},\n", to_wit_ident(fname)));
        }
        wit.push_str("    }\n\n");
    }

    for en in &mir.hir.enums {
        let ename = &enum_names[&en.id];
        if en.is_unit_only() {
            wit.push_str(&format!("    enum {ename} {{\n"));
            for v in &en.variants {
                wit.push_str(&format!("        {},\n", to_wit_ident(&v.name)));
            }
            wit.push_str("    }\n\n");
        } else {
            wit.push_str(&format!("    variant {ename} {{\n"));
            for v in &en.variants {
                match v.payload {
                    Some(pty) => {
                        let wt = wit_type_name(pty, &struct_names, &enum_names)?;
                        wit.push_str(&format!("        {}({wt}),\n", to_wit_ident(&v.name)));
                    }
                    None => {
                        wit.push_str(&format!("        {},\n", to_wit_ident(&v.name)));
                    }
                }
            }
            wit.push_str("    }\n\n");
        }
    }

    let mut exported_functions = Vec::new();
    let mut used_fn_names: HashSet<String> = HashSet::new();
    for func in &mir.hir.functions {
        if func.param_inouts.iter().any(|&b| b) {
            return Err(WasmError::Unsupported(format!(
                "parámetros 'inout' en '{}' no son exportables en límite WASI 0.2 WIT",
                func.name
            )));
        }
        let mut fname = to_wit_ident(&func.name);
        if !used_fn_names.insert(fname.clone()) {
            fname = format!("{}-{}", fname.trim_start_matches('%'), func.id.0);
            used_fn_names.insert(fname.clone());
        }
        if !func.effects.effects.is_empty() || !func.requires.is_empty() || !func.ensures.is_empty()
        {
            let effs: Vec<&str> = func.effects.effects.iter().map(|e| e.as_str()).collect();
            wit.push_str(&format!(
                "    /// effects: [{}], requires: {}, ensures: {}\n",
                effs.join(", "),
                func.requires.len(),
                func.ensures.len()
            ));
        }
        let mut params = Vec::with_capacity(func.params.len());
        for (idx, (sid, pty)) in func.params.iter().enumerate() {
            let pname = mir
                .hir
                .symbols
                .get(sid.0 as usize)
                .map(|s| to_wit_ident(&s.name))
                .unwrap_or_else(|| format!("p{idx}"));
            let wt = wit_type_name(*pty, &struct_names, &enum_names)?;
            params.push(format!("{pname}: {wt}"));
        }
        let ret_part = if func.return_type == TypeId::Unit {
            String::new()
        } else {
            let wt = wit_type_name(func.return_type, &struct_names, &enum_names)?;
            format!(" -> {wt}")
        };
        wit.push_str(&format!(
            "    {fname}: func({}){ret_part};\n",
            params.join(", ")
        ));
        exported_functions.push(fname);
    }

    wit.push_str("}\n\n");
    wit.push_str(&format!("world {pkg}-world {{\n    export {iface};\n}}\n"));

    Ok(EmittedWit {
        wit,
        package: format!("nexary:{pkg}@0.1.0"),
        interface: iface,
        exported_functions,
        exported_types,
    })
}

fn wasm_val_type(ty: TypeId) -> Result<Option<u8>, WasmError> {
    match unwrap_future_type(ty) {
        TypeId::I8
        | TypeId::U8
        | TypeId::I16
        | TypeId::U16
        | TypeId::I32
        | TypeId::U32
        | TypeId::Bool
        | TypeId::ListI64
        | TypeId::Bytes
        | TypeId::String => Ok(Some(WASM_I32)),
        TypeId::I64 | TypeId::U64 => Ok(Some(WASM_I64)),
        TypeId::F32 => Ok(Some(WASM_F32)),
        TypeId::F64 => Ok(Some(WASM_F64)),
        TypeId::Unit => Ok(None),
        other => Err(WasmError::Unsupported(format!(
            "tipo '{}' aún no soportado en emisión directa Wasm",
            other.display_name()
        ))),
    }
}

/// Compiles all functions in `mir` directly into a standalone W3C WebAssembly 1.0 binary module.
pub fn emit_wasm_bytes(mir: &MirProgram) -> Result<EmittedWasm, WasmError> {
    let funcs: Vec<&HirFn> = mir.hir.functions.iter().collect();
    emit_wasm_bytes_subset_inner(&funcs, &mir.hir, &mir.proofs, false)
}

/// Compiles all functions in `mir` directly into a W3C WebAssembly SIMD128 (`0xFD`) binary module
/// targeting browsers (V8/SpiderMonkey/JSC) and Wasmtime with hardware vector instructions.
pub fn emit_wasm_simd128_bytes(mir: &MirProgram) -> Result<EmittedWasm, WasmError> {
    let funcs: Vec<&HirFn> = mir.hir.functions.iter().collect();
    emit_wasm_bytes_subset_inner(&funcs, &mir.hir, &mir.proofs, true)
}

/// Compiles `target_fn` and only the helper functions transitively reachable from it into a
/// standalone W3C WebAssembly 1.0 module (allowing mixed numeric + ADT/String source files).
pub fn emit_wasm_bytes_for_fn(mir: &MirProgram, target_fn: &str) -> Result<EmittedWasm, WasmError> {
    let Some(root) = mir.hir.functions.iter().find(|f| f.name == target_fn) else {
        return Err(WasmError::Unsupported(format!(
            "función '{target_fn}' no encontrada para emisión Wasm"
        )));
    };
    let by_id: HashMap<FnId, &HirFn> = mir.hir.functions.iter().map(|f| (f.id, f)).collect();
    let mut reachable = HashSet::new();
    let mut stack = vec![root.id];
    while let Some(fid) = stack.pop() {
        if !reachable.insert(fid) {
            continue;
        }
        if let Some(func) = by_id.get(&fid) {
            let mut callees = Vec::new();
            for req in &func.requires {
                collect_expr_callees(req, &mut callees);
            }
            for ens in &func.ensures {
                collect_expr_callees(ens, &mut callees);
            }
            collect_stmts_callees(&func.body, &mut callees);
            for callee in callees {
                if !reachable.contains(&callee) {
                    stack.push(callee);
                }
            }
        }
    }
    let funcs: Vec<&HirFn> = mir
        .hir
        .functions
        .iter()
        .filter(|f| reachable.contains(&f.id))
        .collect();
    emit_wasm_bytes_subset(&funcs, &mir.hir, &mir.proofs)
}

fn collect_stmts_callees(stmts: &[HirStmt], out: &mut Vec<FnId>) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::Assign { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => collect_expr_callees(expr, out),
            HirStmtKind::AssertEq { left, right } => {
                collect_expr_callees(left, out);
                collect_expr_callees(right, out);
            }
            HirStmtKind::IndexAssign { index, expr, .. } => {
                collect_expr_callees(index, out);
                collect_expr_callees(expr, out);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_expr_callees(cond, out);
                collect_stmts_callees(then_stmts, out);
                collect_stmts_callees(else_stmts, out);
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                collect_expr_callees(cond, out);
                for inv in invariants {
                    collect_expr_callees(inv, out);
                }
                if let Some(dec) = decreases {
                    collect_expr_callees(dec, out);
                }
                collect_stmts_callees(body, out);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_expr_callees(iter, out);
                collect_stmts_callees(body, out);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_expr_callees(start, out);
                collect_expr_callees(end, out);
                collect_stmts_callees(body, out);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_expr_callees(scrutinee, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_expr_callees(g, out);
                    }
                    collect_stmts_callees(&arm.body, out);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => collect_stmts_callees(body, out),
            HirStmtKind::Return(Some(e)) => collect_expr_callees(e, out),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_expr_callees(expr: &HirExpr, out: &mut Vec<FnId>) {
    match &expr.kind {
        HirExprKind::Call { callee, args } => {
            out.push(*callee);
            for arg in args {
                collect_expr_callees(arg, out);
            }
        }
        HirExprKind::Builtin { args, .. } | HirExprKind::ListLit(args) => {
            for arg in args {
                collect_expr_callees(arg, out);
            }
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Ok(operand)
        | HirExprKind::Err(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::ToString(operand)
        | HirExprKind::DbGet(operand)
        | HirExprKind::HttpStatus(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        }
        | HirExprKind::Try(operand)
        | HirExprKind::Await(operand) => collect_expr_callees(operand, out),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_expr_callees(left, out);
            collect_expr_callees(right, out);
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_expr_callees(k, out);
                collect_expr_callees(v, out);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, e) in fields {
                collect_expr_callees(e, out);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_expr_callees(p, out),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_expr_callees(cond, out);
            collect_expr_callees(then_expr, out);
            collect_expr_callees(else_expr, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_expr_callees(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_expr_callees(g, out);
                }
                collect_expr_callees(&arm.body, out);
            }
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            collect_expr_callees(list, out);
            collect_expr_callees(body, out);
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            collect_expr_callees(list, out);
            collect_expr_callees(init, out);
            collect_expr_callees(body, out);
        }
        _ => {}
    }
}

fn emit_wasm_bytes_subset(
    funcs: &[&HirFn],
    hir: &HirProgram,
    proofs: &ProofAnnotations,
) -> Result<EmittedWasm, WasmError> {
    emit_wasm_bytes_subset_inner(funcs, hir, proofs, false)
}

fn emit_wasm_bytes_subset_inner(
    funcs: &[&HirFn],
    hir: &HirProgram,
    proofs: &ProofAnnotations,
    simd128: bool,
) -> Result<EmittedWasm, WasmError> {
    let t0 = Instant::now();
    if funcs.is_empty() {
        return Err(WasmError::NoExportableFunctions);
    }

    let layouts = LayoutTable::from_hir(hir);
    let needs_heap = heap::funcs_use_heap(funcs);
    let needs_memory = needs_heap || funcs.iter().any(|f| aggregates::fn_needs_memory(f));
    let rodata = if needs_heap {
        Some(RodataPool::from_funcs(funcs)?)
    } else {
        None
    };
    let heap_helpers = if needs_heap {
        Some(HeapHelpers::allocate(funcs.len() as u32))
    } else {
        None
    };
    let total_fn_count = funcs.len()
        + if needs_heap {
            HeapHelpers::COUNT as usize
        } else {
            0
        };

    let mut fn_indices: HashMap<FnId, u32> = HashMap::new();
    let mut exported_functions = Vec::with_capacity(funcs.len());

    let mut type_sec = Vec::new();
    let mut func_sec = Vec::new();
    let mut export_sec = Vec::new();
    let mut code_sec = Vec::new();

    write_uleb128(&mut type_sec, total_fn_count as u64);
    write_uleb128(&mut func_sec, total_fn_count as u64);
    write_uleb128(&mut export_sec, funcs.len() as u64);
    write_uleb128(&mut code_sec, total_fn_count as u64);

    for (idx, func) in funcs.iter().enumerate() {
        let fidx = idx as u32;
        fn_indices.insert(func.id, fidx);
        exported_functions.push(func.name.clone());

        // Type entry: 0x60 <params> <results>
        type_sec.push(0x60);
        let mut param_types = Vec::with_capacity(func.params.len() + 1);
        for (pidx, (_, pty)) in func.params.iter().enumerate() {
            let is_inout = func.param_inouts.get(pidx).copied().unwrap_or(false);
            if is_inout || is_aggregate_type(*pty) {
                if !layouts.is_native_type(*pty) {
                    return Err(WasmError::Unsupported(format!(
                        "tipo '{}' aún no soportado en emisión directa Wasm",
                        pty.display_name()
                    )));
                }
                param_types.push(WASM_I32);
            } else {
                let Some(wt) = wasm_val_type(*pty)? else {
                    return Err(WasmError::Unsupported(
                        "parámetro Unit no soportado en Wasm".to_string(),
                    ));
                };
                param_types.push(wt);
            }
        }
        let returns_agg = is_aggregate_type(func.return_type);
        if returns_agg {
            if !layouts.is_native_type(func.return_type) {
                return Err(WasmError::Unsupported(format!(
                    "tipo de retorno '{}' aún no soportado en emisión directa Wasm",
                    func.return_type.display_name()
                )));
            }
            // Append final hidden `out_ptr: i32` parameter (sret ABI).
            param_types.push(WASM_I32);
        }
        write_uleb128(&mut type_sec, param_types.len() as u64);
        type_sec.extend_from_slice(&param_types);

        if returns_agg {
            write_uleb128(&mut type_sec, 0);
        } else {
            match wasm_val_type(func.return_type)? {
                Some(rt) => {
                    write_uleb128(&mut type_sec, 1);
                    type_sec.push(rt);
                }
                None => write_uleb128(&mut type_sec, 0),
            }
        }

        // Function entry -> type index
        write_uleb128(&mut func_sec, u64::from(fidx));

        // Export entry -> (name, kind=0x00 func, func_idx)
        write_string(&mut export_sec, &func.name);
        export_sec.push(0x00);
        write_uleb128(&mut export_sec, u64::from(fidx));
    }

    if let Some(hh) = heap_helpers {
        hh.emit_types_and_funcs(&mut type_sec, &mut func_sec);
    }

    let mut total_elided_checks: usize = 0;
    for func in funcs {
        let (body, elided) = compile_fn_body(
            func,
            &fn_indices,
            &layouts,
            proofs,
            heap_helpers,
            rodata.as_ref(),
            simd128,
        )?;
        total_elided_checks += elided;
        write_uleb128(&mut code_sec, body.len() as u64);
        code_sec.extend_from_slice(&body);
    }
    if let Some(hh) = heap_helpers {
        hh.emit_code_bodies(&mut code_sec);
    }

    let mut wasm = Vec::new();
    // Magic + version 1
    wasm.extend_from_slice(&[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]);
    write_section(&mut wasm, 0x01, &type_sec);
    write_section(&mut wasm, 0x03, &func_sec);
    if needs_memory {
        // Memory section (0x05): 1 linear memory, flags=0x01 (min+max).
        let (min_pages, max_pages) = if needs_heap {
            (heap::WASM_HEAP_MIN_PAGES, heap::WASM_HEAP_MAX_PAGES)
        } else {
            (
                aggregates::WASM_SHADOW_STACK_MIN_PAGES,
                aggregates::WASM_SHADOW_STACK_MAX_PAGES,
            )
        };
        let mem_sec = [0x01, 0x01, min_pages, max_pages];
        write_section(&mut wasm, 0x05, &mem_sec);

        // Global section (0x06):
        // - Global 0: mutable i32 shadow stack pointer ($sp = 262144)
        // - Global 1 (only when needs_heap): mutable i32 bump heap pointer ($hp = 262144)
        let mut global_sec = Vec::new();
        write_uleb128(&mut global_sec, if needs_heap { 2 } else { 1 });
        global_sec.push(WASM_I32);
        global_sec.push(0x01); // mut
        global_sec.push(0x41); // i32.const
        write_sleb128_i32(&mut global_sec, aggregates::WASM_SHADOW_STACK_TOP);
        global_sec.push(0x0B); // end
        if needs_heap {
            global_sec.push(WASM_I32);
            global_sec.push(0x01); // mut
            global_sec.push(0x41); // i32.const
            write_sleb128_i32(&mut global_sec, heap::WASM_HEAP_BASE);
            global_sec.push(0x0B); // end
        }
        write_section(&mut wasm, 0x06, &global_sec);
    }
    write_section(&mut wasm, 0x07, &export_sec);
    write_section(&mut wasm, 0x0A, &code_sec);
    if let Some(ref pool) = rodata {
        if let Some(data_payload) = pool.emit_data_section_payload() {
            write_section(&mut wasm, 0x0B, &data_payload);
        }
    }

    Ok(EmittedWasm {
        bytes: wasm,
        exported_functions,
        compile_us: t0.elapsed().as_secs_f64() * 1_000_000.0,
        elided_checks: total_elided_checks,
    })
}

pub(crate) struct FnEmitter<'a> {
    fn_indices: &'a HashMap<FnId, u32>,
    pub(crate) layouts: &'a LayoutTable,
    current_fn_id: FnId,
    proofs: &'a ProofAnnotations,
    in_contract: bool,
    elided_checks: usize,
    pub(crate) heap: Option<HeapHelpers>,
    rodata: Option<&'a RodataPool>,
    pub(crate) simd128: bool,
    pub(crate) locals: HashMap<SymbolId, u32>,
    inout_scalar_ptrs: HashMap<SymbolId, (u32, TypeId)>,
    extra_locals: Vec<u8>,
    param_count: u32,
    tmp_i64_a: u32,
    tmp_i64_b: u32,
    tmp_i64_r: u32,
    saved_sp_local: Option<u32>,
    out_ptr_local: Option<u32>,
    frame_cursor: u32,
    slot_ptr_inits: Vec<(u32, u32)>,
    return_type: TypeId,
    ensures: &'a [HirExpr],
    result_local: Option<u32>,
    pub(crate) code: Vec<u8>,
    pub(crate) control_depth: u32,
    loop_stack: Vec<(u32, u32)>,
}

impl<'a> FnEmitter<'a> {
    fn arith_elided(&self, span: Span) -> bool {
        !self.in_contract && self.proofs.is_arith_proven_safe(self.current_fn_id, span)
    }

    fn div_elided(&self, span: Span) -> bool {
        !self.in_contract && self.proofs.is_div_proven_safe(self.current_fn_id, span)
    }

    fn index_elided(&self, span: Span) -> bool {
        !self.in_contract && self.proofs.is_index_proven_safe(self.current_fn_id, span)
    }

    pub(crate) fn alloc_local(&mut self, wasm_ty: u8) -> u32 {
        let idx = self.param_count + self.extra_locals.len() as u32;
        self.extra_locals.push(wasm_ty);
        idx
    }

    pub(crate) fn alloc_frame_slot(&mut self, size: u32, align: u32) -> u32 {
        let off = aggregates::align_up(self.frame_cursor, align);
        self.frame_cursor = off + size;
        off
    }

    pub(crate) fn alloc_slot_ptr_local(&mut self, size: u32, align: u32) -> u32 {
        let off = self.alloc_frame_slot(size, align);
        let loc = self.alloc_local(WASM_I32);
        self.slot_ptr_inits.push((loc, off));
        loc
    }

    pub(crate) fn emit_i32_const(&mut self, v: i32) {
        self.code.push(0x41);
        write_sleb128_i32(&mut self.code, v);
    }

    pub(crate) fn emit_ptr_add_into(&mut self, base_ptr_loc: u32, offset: u32, dst_loc: u32) {
        self.emit_local_get(base_ptr_loc);
        if offset != 0 {
            self.emit_i32_const(offset as i32);
            self.code.push(0x6A); // i32.add
        }
        self.emit_local_set(dst_loc);
    }

    fn emit_epilogue_restore(&mut self) {
        if let Some(saved_sp) = self.saved_sp_local {
            self.emit_local_get(saved_sp);
            self.code.push(0x24); // global.set 0
            write_uleb128(&mut self.code, 0);
        }
    }

    fn collect_locals(&mut self, stmts: &[HirStmt]) -> Result<(), WasmError> {
        for stmt in stmts {
            match &stmt.kind {
                HirStmtKind::Let { symbol, ty, .. } => {
                    if unwrap_future_type(*ty) == TypeId::Unit {
                        continue;
                    }
                    if is_aggregate_type(*ty) {
                        let tl = self.layouts.type_layout(*ty)?;
                        let ptr_loc = self.alloc_slot_ptr_local(tl.size, tl.align);
                        self.locals.insert(*symbol, ptr_loc);
                    } else {
                        let Some(wt) = wasm_val_type(*ty)? else {
                            return Err(WasmError::Unsupported(
                                "variable local Unit no soportada".to_string(),
                            ));
                        };
                        let idx = self.alloc_local(wt);
                        self.locals.insert(*symbol, idx);
                    }
                }
                HirStmtKind::If {
                    then_stmts,
                    else_stmts,
                    ..
                } => {
                    self.collect_locals(then_stmts)?;
                    self.collect_locals(else_stmts)?;
                }
                HirStmtKind::While { body, .. } | HirStmtKind::Scope(body) => {
                    self.collect_locals(body)?;
                }
                HirStmtKind::For {
                    var, iter, body, ..
                } if iter.ty == TypeId::ListI64 => {
                    let idx = self.alloc_local(WASM_I64);
                    self.locals.insert(*var, idx);
                    self.collect_locals(body)?;
                }
                HirStmtKind::ForRange { var, body, .. } => {
                    let idx = self.alloc_local(WASM_I64);
                    self.locals.insert(*var, idx);
                    self.collect_locals(body)?;
                }
                HirStmtKind::Match { arms, .. } => {
                    for arm in arms {
                        self.collect_locals(&arm.body)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn emit_stmts(&mut self, stmts: &[HirStmt]) -> Result<(), WasmError> {
        for stmt in stmts {
            match &stmt.kind {
                HirStmtKind::Let {
                    symbol, ty, expr, ..
                } => {
                    if unwrap_future_type(*ty) == TypeId::Unit {
                        self.emit_expr(expr)?;
                    } else if is_aggregate_type(*ty) {
                        let tl = self.layouts.type_layout(*ty)?;
                        let Some(&dst_ptr_loc) = self.locals.get(symbol) else {
                            return Err(WasmError::Unsupported(
                                "slot local agregado no asignado".to_string(),
                            ));
                        };
                        let src_ptr_loc = self.alloc_local(WASM_I32);
                        self.emit_expr(expr)?;
                        self.emit_local_set(src_ptr_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            dst_ptr_loc,
                            src_ptr_loc,
                            tl.size,
                        );
                    } else {
                        self.emit_expr(expr)?;
                        let Some(&idx) = self.locals.get(symbol) else {
                            return Err(WasmError::Unsupported(
                                "símbolo local no asignado".to_string(),
                            ));
                        };
                        self.code.push(0x21); // local.set
                        write_uleb128(&mut self.code, u64::from(idx));
                    }
                }
                HirStmtKind::Assign { symbol, expr } => {
                    // Perceus FBIP in-place fast path for owned heap variable updates
                    if let (Some(hh), Some(&var_loc)) = (self.heap, self.locals.get(symbol)) {
                        if !self.inout_scalar_ptrs.contains_key(symbol) {
                            match &expr.kind {
                                HirExprKind::Builtin {
                                    op: BuiltinOp::Append,
                                    args,
                                } if args.len() == 2
                                    && args[0].ty == TypeId::ListI64
                                    && matches!(args[0].kind, HirExprKind::Var(s) if s == *symbol)
                                    && !expr_references_symbol(&args[1], *symbol) =>
                                {
                                    self.emit_local_get(var_loc);
                                    self.emit_expr(&args[1])?;
                                    self.code.push(0x10);
                                    write_uleb128(
                                        &mut self.code,
                                        u64::from(hh.idx.list_push_inplace),
                                    );
                                    self.emit_local_set(var_loc);
                                    continue;
                                }
                                HirExprKind::Builtin {
                                    op: BuiltinOp::BytesPushU8,
                                    args,
                                } if args.len() == 2
                                    && matches!(args[0].kind, HirExprKind::Var(s) if s == *symbol)
                                    && !expr_references_symbol(&args[1], *symbol) =>
                                {
                                    self.emit_local_get(var_loc);
                                    self.emit_expr(&args[1])?;
                                    self.code.push(0x10);
                                    write_uleb128(
                                        &mut self.code,
                                        u64::from(hh.idx.bytes_push_u8_inplace),
                                    );
                                    self.emit_local_set(var_loc);
                                    continue;
                                }
                                HirExprKind::Binary {
                                    op: BinaryOp::Add,
                                    left,
                                    right,
                                } if left.ty == TypeId::String
                                    && matches!(left.kind, HirExprKind::Var(s) if s == *symbol)
                                    && !expr_references_symbol(right, *symbol) =>
                                {
                                    self.emit_local_get(var_loc);
                                    self.emit_expr(right)?;
                                    self.code.push(0x10);
                                    write_uleb128(
                                        &mut self.code,
                                        u64::from(hh.idx.bytes_append_inplace),
                                    );
                                    self.emit_local_set(var_loc);
                                    continue;
                                }
                                _ => {}
                            }
                        }
                    }
                    if let Some(&(ptr_loc, ty)) = self.inout_scalar_ptrs.get(symbol) {
                        let Some(wt) = wasm_val_type(ty)? else {
                            return Err(WasmError::Unsupported(
                                "asignación inout Unit no soportada".to_string(),
                            ));
                        };
                        let val_loc = self.alloc_local(wt);
                        self.emit_expr(expr)?;
                        self.emit_local_set(val_loc);
                        aggregates::emit_store_scalar(self, ptr_loc, 0, val_loc, ty)?;
                    } else if expr.ty == TypeId::Unit {
                        self.emit_expr(expr)?;
                    } else if is_aggregate_type(expr.ty) {
                        let tl = self.layouts.type_layout(expr.ty)?;
                        let Some(&dst_ptr_loc) = self.locals.get(symbol) else {
                            return Err(WasmError::Unsupported(
                                "símbolo agregado no asignado".to_string(),
                            ));
                        };
                        let src_ptr_loc = self.alloc_local(WASM_I32);
                        self.emit_expr(expr)?;
                        self.emit_local_set(src_ptr_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            dst_ptr_loc,
                            src_ptr_loc,
                            tl.size,
                        );
                    } else {
                        self.emit_expr(expr)?;
                        let Some(&idx) = self.locals.get(symbol) else {
                            return Err(WasmError::Unsupported(
                                "símbolo local no asignado".to_string(),
                            ));
                        };
                        self.code.push(0x21); // local.set
                        write_uleb128(&mut self.code, u64::from(idx));
                    }
                }
                HirStmtKind::FieldAssign {
                    symbol,
                    struct_id,
                    field,
                    expr,
                } => {
                    let Some(&base_ptr_loc) = self.locals.get(symbol) else {
                        return Err(WasmError::Unsupported(
                            "variable struct no encontrada en FieldAssign".to_string(),
                        ));
                    };
                    let (field_ty, field_offset, field_size) = {
                        let st = self.layouts.struct_layout(*struct_id)?;
                        let fl = st.fields.iter().find(|f| f.name == *field).ok_or_else(|| {
                            WasmError::Unsupported(format!(
                                "campo '{field}' no encontrado en FieldAssign"
                            ))
                        })?;
                        (fl.ty, fl.offset, fl.size)
                    };
                    if field_ty == TypeId::Unit {
                        self.emit_expr(expr)?;
                    } else if is_aggregate_type(field_ty) {
                        let src_ptr_loc = self.alloc_local(WASM_I32);
                        let dst_field_loc = self.alloc_local(WASM_I32);
                        self.emit_expr(expr)?;
                        self.emit_local_set(src_ptr_loc);
                        self.emit_ptr_add_into(base_ptr_loc, field_offset, dst_field_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            dst_field_loc,
                            src_ptr_loc,
                            field_size,
                        );
                    } else {
                        let Some(wt) = wasm_val_type(field_ty)? else {
                            return Err(WasmError::Unsupported(
                                "campo Unit no soportado".to_string(),
                            ));
                        };
                        let val_loc = self.alloc_local(wt);
                        self.emit_expr(expr)?;
                        self.emit_local_set(val_loc);
                        aggregates::emit_store_scalar(
                            self,
                            base_ptr_loc,
                            field_offset,
                            val_loc,
                            field_ty,
                        )?;
                    }
                }
                HirStmtKind::Scope(body) => {
                    self.emit_stmts(body)?;
                }
                HirStmtKind::If {
                    cond,
                    then_stmts,
                    else_stmts,
                } => {
                    self.emit_expr(cond)?;
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    self.emit_stmts(then_stmts)?;
                    if !else_stmts.is_empty() {
                        self.code.push(0x05); // else
                        self.emit_stmts(else_stmts)?;
                    }
                    self.code.push(0x0B); // end
                    self.control_depth -= 1;
                }
                HirStmtKind::While {
                    cond,
                    invariants,
                    decreases,
                    body,
                } => {
                    self.code.push(0x02); // block (break target)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    let break_depth = self.control_depth;

                    self.code.push(0x03); // loop (continue target)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    let cont_depth = self.control_depth;

                    for inv in invariants {
                        self.emit_expr(inv)?;
                        self.code.push(0x45); // i32.eqz
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable (invariant violation trap)
                        self.code.push(0x0B); // end if
                    }

                    self.emit_expr(cond)?;
                    self.code.push(0x45); // i32.eqz
                    self.code.push(0x0D); // br_if 1 (exit block)
                    write_uleb128(&mut self.code, 1);

                    let dec_local = if let Some(dec) = decreases {
                        let loc = self.alloc_local(WASM_I64);
                        self.emit_expr(dec)?;
                        self.emit_local_set(loc);
                        self.emit_local_get(loc);
                        self.code.push(0x42); // i64.const 0
                        self.code.push(0x00); // sleb128(0)
                        self.code.push(0x53); // i64.lt_s (v_before < 0)
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable (decreases < 0 trap)
                        self.code.push(0x0B); // end if
                        Some(loc)
                    } else {
                        None
                    };

                    self.loop_stack.push((break_depth, cont_depth));
                    self.emit_stmts(body)?;
                    self.loop_stack.pop();

                    if let (Some(dec), Some(loc)) = (decreases, dec_local) {
                        self.emit_expr(dec)?;
                        self.emit_local_get(loc);
                        self.code.push(0x59); // i64.ge_s (v_after >= v_before)
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable (decreases did not strictly decrease)
                        self.code.push(0x0B); // end if
                    }

                    self.code.push(0x0C); // br 0 (repeat loop)
                    write_uleb128(&mut self.code, 0);

                    self.code.push(0x0B); // end loop
                    self.control_depth -= 1;
                    self.code.push(0x0B); // end block
                    self.control_depth -= 1;
                }
                HirStmtKind::Match { scrutinee, arms } => {
                    let sc_loc = if is_aggregate_type(scrutinee.ty) {
                        let loc = self.alloc_local(WASM_I32);
                        self.emit_expr(scrutinee)?;
                        self.emit_local_set(loc);
                        loc
                    } else if scrutinee.ty == TypeId::Unit {
                        self.emit_expr(scrutinee)?;
                        0
                    } else {
                        let sc_wt = wasm_val_type(scrutinee.ty)?.ok_or_else(|| {
                            WasmError::Unsupported(
                                "scrutinee de match no soportado en nex-wasm".to_string(),
                            )
                        })?;
                        let loc = self.alloc_local(sc_wt);
                        self.emit_expr(scrutinee)?;
                        self.emit_local_set(loc);
                        loc
                    };
                    self.code.push(0x02); // outer block (exit after matched arm)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    for arm in arms {
                        let is_wild = matches!(arm.pattern, HirPattern::Wildcard);
                        if is_wild && arm.guard.is_none() {
                            self.emit_stmts(&arm.body)?;
                            self.code.push(0x0C); // br 0 (exit match block)
                            write_uleb128(&mut self.code, 0);
                            break;
                        }
                        match (is_wild, &arm.guard) {
                            (true, Some(g)) => {
                                self.emit_expr(g)?;
                                self.code.push(0x04); // if
                                self.code.push(WASM_EMPTY);
                                self.control_depth += 1;
                                self.emit_stmts(&arm.body)?;
                                self.code.push(0x0C); // br 1 (exit match block)
                                write_uleb128(&mut self.code, 1);
                                self.code.push(0x0B); // end if
                                self.control_depth -= 1;
                            }
                            (false, None) => {
                                aggregates::emit_pattern_match(
                                    self,
                                    sc_loc,
                                    &arm.pattern,
                                    scrutinee.ty,
                                )?;
                                self.code.push(0x04); // if
                                self.code.push(WASM_EMPTY);
                                self.control_depth += 1;
                                self.emit_stmts(&arm.body)?;
                                self.code.push(0x0C); // br 1 (exit match block)
                                write_uleb128(&mut self.code, 1);
                                self.code.push(0x0B); // end if
                                self.control_depth -= 1;
                            }
                            (false, Some(g)) => {
                                aggregates::emit_pattern_match(
                                    self,
                                    sc_loc,
                                    &arm.pattern,
                                    scrutinee.ty,
                                )?;
                                self.code.push(0x04); // if pattern matched
                                self.code.push(WASM_EMPTY);
                                self.control_depth += 1;
                                self.emit_expr(g)?;
                                self.code.push(0x04); // if guard holds (lazy!)
                                self.code.push(WASM_EMPTY);
                                self.control_depth += 1;
                                self.emit_stmts(&arm.body)?;
                                self.code.push(0x0C); // br 2 (exit outer match block)
                                write_uleb128(&mut self.code, 2);
                                self.code.push(0x0B); // end guard if
                                self.control_depth -= 1;
                                self.code.push(0x0B); // end pattern if
                                self.control_depth -= 1;
                            }
                            (true, None) => unreachable!(),
                        }
                    }
                    self.code.push(0x0B); // end outer match block
                    self.control_depth -= 1;
                }
                HirStmtKind::IndexAssign {
                    symbol,
                    target_ty,
                    index,
                    expr,
                } if *target_ty == TypeId::ListI64 => {
                    let Some(hh) = self.heap else {
                        return Err(WasmError::Unsupported(
                            "runtime heap no inicializado para IndexAssign".to_string(),
                        ));
                    };
                    if let Some(&(ptr_loc, ty)) = self.inout_scalar_ptrs.get(symbol) {
                        aggregates::emit_load_scalar(self, ptr_loc, 0, ty)?;
                    } else if let Some(&h_loc) = self.locals.get(symbol) {
                        self.emit_local_get(h_loc);
                    } else {
                        return Err(WasmError::Unsupported(
                            "variable de lista no encontrada en IndexAssign".to_string(),
                        ));
                    }
                    if self.index_elided(stmt.span) {
                        self.elided_checks += 1;
                        // Inline unchecked store: data_ptr + (i32.wrap_i64(idx) << 3)
                        self.code.push(0x28); // i32.load 8 (data_ptr)
                        aggregates::write_memarg(&mut self.code, 8);
                        self.emit_expr(index)?;
                        self.code.push(0xA7); // i32.wrap_i64
                        self.emit_i32_const(3);
                        self.code.push(0x74); // i32.shl
                        self.code.push(0x6A); // i32.add
                        self.emit_expr(expr)?;
                        self.code.push(0x37); // i64.store 0
                        aggregates::write_memarg(&mut self.code, 0);
                    } else {
                        self.emit_expr(index)?;
                        self.emit_expr(expr)?;
                        self.code.push(0x10);
                        write_uleb128(&mut self.code, u64::from(hh.idx.list_set));
                    }
                }
                HirStmtKind::For {
                    var, iter, body, ..
                } if iter.ty == TypeId::ListI64 => {
                    let Some(hh) = self.heap else {
                        return Err(WasmError::Unsupported(
                            "runtime heap no inicializado para for".to_string(),
                        ));
                    };
                    let Some(&var_loc) = self.locals.get(var) else {
                        return Err(WasmError::Unsupported(
                            "variable de bucle for no asignada".to_string(),
                        ));
                    };
                    let h_loc = self.alloc_local(WASM_I32);
                    let len_loc = self.alloc_local(WASM_I32);
                    let idx_loc = self.alloc_local(WASM_I32);
                    self.emit_expr(iter)?;
                    self.emit_local_set(h_loc);
                    self.emit_local_get(h_loc);
                    self.code.push(0x28); // i32.load 0
                    aggregates::write_memarg(&mut self.code, 0);
                    self.emit_local_set(len_loc);
                    self.emit_i32_const(0);
                    self.emit_local_set(idx_loc);

                    self.code.push(0x02); // outer block (break target)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    let break_depth = self.control_depth;

                    self.code.push(0x03); // loop header
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;

                    self.emit_local_get(idx_loc);
                    self.emit_local_get(len_loc);
                    self.code.push(0x4E); // i32.ge_s
                    self.code.push(0x0D); // br_if 1
                    write_uleb128(&mut self.code, 1);

                    // var = list_get(h, idx as i64)
                    self.emit_local_get(h_loc);
                    self.emit_local_get(idx_loc);
                    self.code.push(0xAD); // i64.extend_i32_u
                    self.code.push(0x10); // call list_get
                    write_uleb128(&mut self.code, u64::from(hh.idx.list_get));
                    self.emit_local_set(var_loc);

                    self.code.push(0x02); // inner block (continue target)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    let cont_depth = self.control_depth;

                    self.loop_stack.push((break_depth, cont_depth));
                    self.emit_stmts(body)?;
                    self.loop_stack.pop();

                    self.code.push(0x0B); // end inner block
                    self.control_depth -= 1;

                    self.emit_local_get(idx_loc);
                    self.emit_i32_const(1);
                    self.code.push(0x6A); // i32.add
                    self.emit_local_set(idx_loc);

                    self.code.push(0x0C); // br 0
                    write_uleb128(&mut self.code, 0);

                    self.code.push(0x0B); // end loop
                    self.control_depth -= 1;
                    self.code.push(0x0B); // end outer block
                    self.control_depth -= 1;
                }
                HirStmtKind::ForRange {
                    var,
                    start,
                    end,
                    inclusive,
                    body,
                } => {
                    let Some(&var_loc) = self.locals.get(var) else {
                        return Err(WasmError::Unsupported(
                            "variable de rango no asignada".to_string(),
                        ));
                    };
                    let end_loc = self.alloc_local(WASM_I64);
                    self.emit_expr(start)?;
                    self.emit_local_set(var_loc);
                    self.emit_expr(end)?;
                    self.emit_local_set(end_loc);

                    self.code.push(0x02); // outer block (break target)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    let break_depth = self.control_depth;

                    self.code.push(0x03); // loop header
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;

                    // if exclusive: var >= end { br 1 }; if inclusive: var > end { br 1 }
                    self.emit_local_get(var_loc);
                    self.emit_local_get(end_loc);
                    self.code.push(if *inclusive { 0x55 } else { 0x59 }); // i64.gt_s / i64.ge_s
                    self.code.push(0x0D); // br_if 1
                    write_uleb128(&mut self.code, 1);

                    // inner block (continue target -> falls through to step var += 1)
                    self.code.push(0x02); // block
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    let cont_depth = self.control_depth;

                    self.loop_stack.push((break_depth, cont_depth));
                    self.emit_stmts(body)?;
                    self.loop_stack.pop();

                    self.code.push(0x0B); // end inner block
                    self.control_depth -= 1;

                    if *inclusive {
                        // Guard i64::MAX inclusive upper bound: if var == end { br 1 }
                        self.emit_local_get(var_loc);
                        self.emit_local_get(end_loc);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                    }

                    // var = var + 1 (overflow-free since var < end <= i64::MAX)
                    self.emit_local_get(var_loc);
                    self.emit_i64_const(1);
                    self.code.push(0x7C); // i64.add
                    self.emit_local_set(var_loc);

                    self.code.push(0x0C); // br 0 (repeat loop)
                    write_uleb128(&mut self.code, 0);

                    self.code.push(0x0B); // end loop
                    self.control_depth -= 1;
                    self.code.push(0x0B); // end outer block
                    self.control_depth -= 1;
                }
                HirStmtKind::Break => {
                    let Some(&(break_abs, _)) = self.loop_stack.last() else {
                        return Err(WasmError::Unsupported("break fuera de bucle".to_string()));
                    };
                    self.code.push(0x0C); // br
                    write_uleb128(&mut self.code, u64::from(self.control_depth - break_abs));
                }
                HirStmtKind::Continue => {
                    let Some(&(_, cont_abs)) = self.loop_stack.last() else {
                        return Err(WasmError::Unsupported(
                            "continue fuera de bucle".to_string(),
                        ));
                    };
                    self.code.push(0x0C); // br
                    write_uleb128(&mut self.code, u64::from(self.control_depth - cont_abs));
                }
                HirStmtKind::Return(opt) => {
                    if is_aggregate_type(self.return_type) {
                        let tl = self.layouts.type_layout(self.return_type)?;
                        let Some(out_ptr_loc) = self.out_ptr_local else {
                            return Err(WasmError::Unsupported(
                                "falta out_ptr para retorno agregado en nex-wasm".to_string(),
                            ));
                        };
                        if let Some(e) = opt {
                            let src_ptr_loc = self.alloc_local(WASM_I32);
                            self.emit_expr(e)?;
                            self.emit_local_set(src_ptr_loc);
                            aggregates::emit_mem_copy(
                                &mut self.code,
                                out_ptr_loc,
                                src_ptr_loc,
                                tl.size,
                            );
                        }
                        self.in_contract = true;
                        for ens in self.ensures {
                            self.emit_expr(ens)?;
                            self.code.push(0x45); // i32.eqz
                            self.code.push(0x04); // if
                            self.code.push(WASM_EMPTY);
                            self.code.push(0x00); // unreachable
                            self.code.push(0x0B); // end
                        }
                        self.in_contract = false;
                        self.emit_epilogue_restore();
                        self.code.push(0x0F); // return
                    } else {
                        if let Some(e) = opt {
                            self.emit_expr(e)?;
                        }
                        if !self.ensures.is_empty() {
                            if let Some(rloc) = self.result_local {
                                self.emit_local_set(rloc);
                            }
                            self.in_contract = true;
                            for ens in self.ensures {
                                self.emit_expr(ens)?;
                                self.code.push(0x45); // i32.eqz
                                self.code.push(0x04); // if
                                self.code.push(WASM_EMPTY);
                                self.code.push(0x00); // unreachable
                                self.code.push(0x0B); // end
                            }
                            self.in_contract = false;
                            if let Some(rloc) = self.result_local {
                                self.emit_local_get(rloc);
                            }
                        }
                        self.emit_epilogue_restore();
                        self.code.push(0x0F); // return
                    }
                }
                HirStmtKind::Expr(e) => {
                    self.emit_expr(e)?;
                    if e.ty != TypeId::Unit {
                        self.code.push(0x1A); // drop
                    }
                }
                HirStmtKind::Assert(cond) => {
                    self.emit_expr(cond)?;
                    self.code.push(0x45); // i32.eqz
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.code.push(0x00); // unreachable
                    self.code.push(0x0B); // end
                }
                HirStmtKind::AssertEq { left, right } => {
                    if is_aggregate_type(left.ty) {
                        let lhs_loc = self.alloc_local(WASM_I32);
                        let rhs_loc = self.alloc_local(WASM_I32);
                        self.emit_expr(left)?;
                        self.emit_local_set(lhs_loc);
                        self.emit_expr(right)?;
                        self.emit_local_set(rhs_loc);
                        aggregates::emit_agg_eq(self, lhs_loc, rhs_loc, left.ty)?;
                        self.code.push(0x45); // i32.eqz (trap if not equal)
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                    } else if is_heap_handle_type(left.ty) {
                        let Some(hh) = self.heap else {
                            return Err(WasmError::Unsupported(
                                "runtime heap no inicializado para assert_eq".to_string(),
                            ));
                        };
                        let eq_fn = if left.ty == TypeId::ListI64 {
                            hh.idx.list_eq
                        } else {
                            hh.idx.bytes_eq
                        };
                        self.emit_expr(left)?;
                        self.emit_expr(right)?;
                        self.code.push(0x10);
                        write_uleb128(&mut self.code, u64::from(eq_fn));
                        self.code.push(0x45); // i32.eqz
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                    } else {
                        self.emit_expr(left)?;
                        self.emit_expr(right)?;
                        match left.ty {
                            TypeId::I64 | TypeId::U64 => self.code.push(0x52), // i64.ne
                            TypeId::I8
                            | TypeId::U8
                            | TypeId::I16
                            | TypeId::U16
                            | TypeId::I32
                            | TypeId::U32
                            | TypeId::Bool => self.code.push(0x47), // i32.ne
                            TypeId::F32 => self.code.push(0x5C),               // f32.ne
                            TypeId::F64 => self.code.push(0x62),               // f64.ne
                            other => {
                                return Err(WasmError::Unsupported(format!(
                                    "assert_eq sobre '{}' aún no soportado en nex-wasm",
                                    other.display_name()
                                )));
                            }
                        }
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                    }
                }
                other => {
                    return Err(WasmError::Unsupported(format!(
                        "sentencia aún no soportada en nex-wasm: {other:?}"
                    )));
                }
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn emit_expr(&mut self, expr: &HirExpr) -> Result<(), WasmError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => match expr.ty {
                TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, *v as i32);
                }
                TypeId::U8 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, i32::from(*v as u8));
                }
                TypeId::U16 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, i32::from(*v as u16));
                }
                TypeId::U32 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, (*v as u32) as i32);
                }
                _ => {
                    self.code.push(0x42); // i64.const
                    write_sleb128_i64(&mut self.code, *v);
                }
            },
            HirExprKind::UIntLit(v) => match expr.ty {
                TypeId::U8 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, i32::from(*v as u8));
                }
                TypeId::U16 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, i32::from(*v as u16));
                }
                TypeId::U32 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, (*v as u32) as i32);
                }
                TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                    self.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut self.code, *v as i32);
                }
                _ => {
                    self.code.push(0x42); // i64.const
                    write_sleb128_i64(&mut self.code, *v as i64);
                }
            },
            HirExprKind::FloatLit(bits) => {
                self.code.push(0x44); // f64.const
                self.code.extend_from_slice(&bits.to_le_bytes());
            }
            HirExprKind::Float32Lit(bits) => {
                self.code.push(0x43); // f32.const
                self.code.extend_from_slice(&bits.to_le_bytes());
            }
            HirExprKind::BoolLit(b) => {
                self.code.push(0x41); // i32.const
                write_sleb128_i32(&mut self.code, if *b { 1 } else { 0 });
            }
            HirExprKind::StringLit(s) => {
                let (Some(hh), Some(pool)) = (self.heap, self.rodata) else {
                    return Err(WasmError::Unsupported(
                        "runtime heap/rodata no inicializado para StringLit".to_string(),
                    ));
                };
                let Some(&(addr, len)) = pool.entries.get(s) else {
                    return Err(WasmError::Unsupported(
                        "literal String no encontrado en tabla .rodata".to_string(),
                    ));
                };
                self.emit_i32_const(addr as i32);
                self.emit_i32_const(len as i32);
                self.code.push(0x10); // call bytes_from_raw
                write_uleb128(&mut self.code, u64::from(hh.idx.bytes_from_raw));
            }
            HirExprKind::ListLit(elems) if expr.ty == TypeId::ListI64 => {
                let Some(hh) = self.heap else {
                    return Err(WasmError::Unsupported(
                        "runtime heap no inicializado para ListLit".to_string(),
                    ));
                };
                self.code.push(0x10); // call header_new
                write_uleb128(&mut self.code, u64::from(hh.idx.header_new));
                for el in elems {
                    self.emit_expr(el)?;
                    self.code.push(0x10); // call list_push_inplace
                    write_uleb128(&mut self.code, u64::from(hh.idx.list_push_inplace));
                }
            }
            HirExprKind::Index { target, index } if target.ty == TypeId::ListI64 => {
                let Some(hh) = self.heap else {
                    return Err(WasmError::Unsupported(
                        "runtime heap no inicializado para Index".to_string(),
                    ));
                };
                if self.index_elided(expr.span) {
                    self.elided_checks += 1;
                    self.emit_expr(target)?;
                    self.code.push(0x28); // i32.load 8 (data_ptr)
                    aggregates::write_memarg(&mut self.code, 8);
                    self.emit_expr(index)?;
                    self.code.push(0xA7); // i32.wrap_i64
                    self.emit_i32_const(3);
                    self.code.push(0x74); // i32.shl
                    self.code.push(0x6A); // i32.add
                    self.code.push(0x29); // i64.load 0
                    aggregates::write_memarg(&mut self.code, 0);
                } else {
                    self.emit_expr(target)?;
                    self.emit_expr(index)?;
                    self.code.push(0x10); // call list_get
                    write_uleb128(&mut self.code, u64::from(hh.idx.list_get));
                }
            }
            HirExprKind::Len(inner) if is_heap_handle_type(inner.ty) => {
                self.emit_expr(inner)?;
                self.code.push(0x28); // i32.load 0
                aggregates::write_memarg(&mut self.code, 0);
                self.code.push(0xAD); // i64.extend_i32_u
            }
            HirExprKind::Var(sid) => {
                if unwrap_future_type(expr.ty) == TypeId::Unit {
                    return Ok(());
                }
                if let Some(&(ptr_loc, ty)) = self.inout_scalar_ptrs.get(sid) {
                    aggregates::emit_load_scalar(self, ptr_loc, 0, ty)?;
                } else {
                    let Some(&idx) = self.locals.get(sid) else {
                        return Err(WasmError::Unsupported(
                            "variable no encontrada en Wasm".to_string(),
                        ));
                    };
                    self.code.push(0x20); // local.get
                    write_uleb128(&mut self.code, u64::from(idx));
                }
            }
            HirExprKind::StructInit { struct_id, fields } => {
                let (st_size, st_align, field_infos) = {
                    let st = self.layouts.struct_layout(*struct_id)?;
                    let infos: Vec<(String, TypeId, u32, u32)> = st
                        .fields
                        .iter()
                        .map(|f| (f.name.clone(), f.ty, f.offset, f.size))
                        .collect();
                    (st.size, st.align, infos)
                };
                let dst_ptr_loc = self.alloc_slot_ptr_local(st_size, st_align);
                for (fname, fexpr) in fields {
                    let Some((_, fty, foff, fsize)) =
                        field_infos.iter().find(|(n, _, _, _)| n == fname)
                    else {
                        return Err(WasmError::Unsupported(format!(
                            "campo '{fname}' no encontrado en StructInit"
                        )));
                    };
                    if *fty == TypeId::Unit {
                        self.emit_expr(fexpr)?;
                    } else if is_aggregate_type(*fty) {
                        let src_ptr_loc = self.alloc_local(WASM_I32);
                        let dst_field_loc = self.alloc_local(WASM_I32);
                        self.emit_expr(fexpr)?;
                        self.emit_local_set(src_ptr_loc);
                        self.emit_ptr_add_into(dst_ptr_loc, *foff, dst_field_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            dst_field_loc,
                            src_ptr_loc,
                            *fsize,
                        );
                    } else {
                        let Some(wt) = wasm_val_type(*fty)? else {
                            return Err(WasmError::Unsupported(
                                "campo Unit no soportado".to_string(),
                            ));
                        };
                        let val_loc = self.alloc_local(wt);
                        self.emit_expr(fexpr)?;
                        self.emit_local_set(val_loc);
                        aggregates::emit_store_scalar(self, dst_ptr_loc, *foff, val_loc, *fty)?;
                    }
                }
                self.emit_local_get(dst_ptr_loc);
            }
            HirExprKind::FieldAccess {
                target,
                struct_id,
                field,
            } => {
                let (fty, foff) = {
                    let st = self.layouts.struct_layout(*struct_id)?;
                    let fl = st.fields.iter().find(|f| f.name == *field).ok_or_else(|| {
                        WasmError::Unsupported(format!(
                            "campo '{field}' no encontrado en FieldAccess"
                        ))
                    })?;
                    (fl.ty, fl.offset)
                };
                self.emit_expr(target)?;
                if fty == TypeId::Unit {
                    self.code.push(0x1A); // drop base ptr
                } else if is_aggregate_type(fty) {
                    if foff != 0 {
                        self.emit_i32_const(foff as i32);
                        self.code.push(0x6A); // i32.add
                    }
                } else {
                    let base_loc = self.alloc_local(WASM_I32);
                    self.emit_local_set(base_loc);
                    aggregates::emit_load_scalar(self, base_loc, foff, fty)?;
                }
            }
            HirExprKind::Some(inner) => {
                let opt = self.layouts.option_layout(expr.ty)?;
                let opt_ptr_loc = self.alloc_slot_ptr_local(opt.size, opt.align);
                aggregates::emit_store_u8_const(self, opt_ptr_loc, 0, 1);
                if is_aggregate_type(opt.payload_ty) {
                    let src_ptr_loc = self.alloc_local(WASM_I32);
                    let dst_payload_loc = self.alloc_local(WASM_I32);
                    self.emit_expr(inner)?;
                    self.emit_local_set(src_ptr_loc);
                    self.emit_ptr_add_into(opt_ptr_loc, opt.payload_offset, dst_payload_loc);
                    aggregates::emit_mem_copy(
                        &mut self.code,
                        dst_payload_loc,
                        src_ptr_loc,
                        opt.payload_size,
                    );
                } else {
                    let Some(wt) = wasm_val_type(opt.payload_ty)? else {
                        return Err(WasmError::Unsupported(
                            "Some con payload Unit no soportado".to_string(),
                        ));
                    };
                    let val_loc = self.alloc_local(wt);
                    self.emit_expr(inner)?;
                    self.emit_local_set(val_loc);
                    aggregates::emit_store_scalar(
                        self,
                        opt_ptr_loc,
                        opt.payload_offset,
                        val_loc,
                        opt.payload_ty,
                    )?;
                }
                self.emit_local_get(opt_ptr_loc);
            }
            HirExprKind::NoneLit => {
                let opt = self.layouts.option_layout(expr.ty)?;
                let opt_ptr_loc = self.alloc_slot_ptr_local(opt.size, opt.align);
                aggregates::emit_store_u8_const(self, opt_ptr_loc, 0, 0);
                self.emit_local_get(opt_ptr_loc);
            }
            HirExprKind::Ok(inner) => {
                let rl = self.layouts.result_layout(expr.ty)?;
                let res_ptr_loc = self.alloc_slot_ptr_local(rl.size, rl.align);
                aggregates::emit_store_u8_const(self, res_ptr_loc, 0, 0); // tag 0 = Ok
                if is_aggregate_type(rl.ok_ty) {
                    let src_ptr_loc = self.alloc_local(WASM_I32);
                    let dst_payload_loc = self.alloc_local(WASM_I32);
                    self.emit_expr(inner)?;
                    self.emit_local_set(src_ptr_loc);
                    self.emit_ptr_add_into(res_ptr_loc, rl.payload_offset, dst_payload_loc);
                    aggregates::emit_mem_copy(
                        &mut self.code,
                        dst_payload_loc,
                        src_ptr_loc,
                        rl.ok_size,
                    );
                } else if let Some(wt) = wasm_val_type(rl.ok_ty)? {
                    let val_loc = self.alloc_local(wt);
                    self.emit_expr(inner)?;
                    self.emit_local_set(val_loc);
                    aggregates::emit_store_scalar(
                        self,
                        res_ptr_loc,
                        rl.payload_offset,
                        val_loc,
                        rl.ok_ty,
                    )?;
                } else {
                    self.emit_expr(inner)?;
                }
                self.emit_local_get(res_ptr_loc);
            }
            HirExprKind::Err(msg) => {
                let rl = self.layouts.result_layout(expr.ty)?;
                let res_ptr_loc = self.alloc_slot_ptr_local(rl.size, rl.align);
                aggregates::emit_store_u8_const(self, res_ptr_loc, 0, 1); // tag 1 = Err
                let msg_loc = self.alloc_local(WASM_I32);
                self.emit_expr(msg)?;
                self.emit_local_set(msg_loc);
                aggregates::emit_store_scalar(
                    self,
                    res_ptr_loc,
                    rl.payload_offset,
                    msg_loc,
                    TypeId::String,
                )?;
                self.emit_local_get(res_ptr_loc);
            }
            HirExprKind::Try(inner) => {
                let inner_ptr_loc = self.alloc_local(WASM_I32);
                self.emit_expr(inner)?;
                self.emit_local_set(inner_ptr_loc);

                let out_ptr_loc = self.out_ptr_local.ok_or_else(|| {
                    WasmError::Unsupported(
                        "falta out_ptr para propagación '?' en nex-wasm".to_string(),
                    )
                })?;

                if is_result_type(inner.ty) {
                    let rl = self.layouts.result_layout(inner.ty)?;
                    self.emit_local_get(inner_ptr_loc);
                    self.code.push(0x2D); // i32.load8_u (tag: 0=Ok, 1=Err)
                    aggregates::write_memarg(&mut self.code, 0);
                    self.code.push(0x04); // if (tag != 0 => Err)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    if is_result_type(self.return_type) {
                        let cur_rl = self.layouts.result_layout(self.return_type)?;
                        aggregates::emit_store_u8_const(self, out_ptr_loc, 0, 1);
                        let err_h = self.alloc_local(WASM_I32);
                        aggregates::emit_load_scalar(
                            self,
                            inner_ptr_loc,
                            rl.payload_offset,
                            TypeId::String,
                        )?;
                        self.emit_local_set(err_h);
                        aggregates::emit_store_scalar(
                            self,
                            out_ptr_loc,
                            cur_rl.payload_offset,
                            err_h,
                            TypeId::String,
                        )?;
                    } else if is_option_type(self.return_type) {
                        aggregates::emit_store_u8_const(self, out_ptr_loc, 0, 0);
                    }
                    self.emit_epilogue_restore();
                    self.code.push(0x0F); // return
                    self.code.push(0x0B); // end if
                    self.control_depth -= 1;

                    if is_aggregate_type(rl.ok_ty) {
                        let dst_loc = self.alloc_slot_ptr_local(rl.ok_size, rl.ok_align);
                        let src_loc = self.alloc_local(WASM_I32);
                        self.emit_ptr_add_into(inner_ptr_loc, rl.payload_offset, src_loc);
                        aggregates::emit_mem_copy(&mut self.code, dst_loc, src_loc, rl.ok_size);
                        self.emit_local_get(dst_loc);
                    } else if wasm_val_type(rl.ok_ty)?.is_some() {
                        aggregates::emit_load_scalar(
                            self,
                            inner_ptr_loc,
                            rl.payload_offset,
                            rl.ok_ty,
                        )?;
                    }
                } else if is_option_type(inner.ty) {
                    let ol = self.layouts.option_layout(inner.ty)?;
                    self.emit_local_get(inner_ptr_loc);
                    self.code.push(0x2D); // i32.load8_u (tag: 0=None, 1=Some)
                    aggregates::write_memarg(&mut self.code, 0);
                    self.code.push(0x45); // i32.eqz (tag == 0 => None)
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    if is_option_type(self.return_type) {
                        aggregates::emit_store_u8_const(self, out_ptr_loc, 0, 0);
                    } else if is_result_type(self.return_type) {
                        let cur_rl = self.layouts.result_layout(self.return_type)?;
                        aggregates::emit_store_u8_const(self, out_ptr_loc, 0, 1);
                        let zero_loc = self.alloc_local(WASM_I32);
                        self.code.push(0x41);
                        self.code.push(0x00);
                        self.emit_local_set(zero_loc);
                        aggregates::emit_store_scalar(
                            self,
                            out_ptr_loc,
                            cur_rl.payload_offset,
                            zero_loc,
                            TypeId::String,
                        )?;
                    }
                    self.emit_epilogue_restore();
                    self.code.push(0x0F); // return
                    self.code.push(0x0B); // end if
                    self.control_depth -= 1;

                    if is_aggregate_type(ol.payload_ty) {
                        let dst_loc = self.alloc_slot_ptr_local(ol.payload_size, ol.payload_align);
                        let src_loc = self.alloc_local(WASM_I32);
                        self.emit_ptr_add_into(inner_ptr_loc, ol.payload_offset, src_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            dst_loc,
                            src_loc,
                            ol.payload_size,
                        );
                        self.emit_local_get(dst_loc);
                    } else if wasm_val_type(ol.payload_ty)?.is_some() {
                        aggregates::emit_load_scalar(
                            self,
                            inner_ptr_loc,
                            ol.payload_offset,
                            ol.payload_ty,
                        )?;
                    }
                } else {
                    return Err(WasmError::Unsupported(format!(
                        "operador '?' sobre '{}' no soportado en nex-wasm",
                        inner.ty.display_name()
                    )));
                }
            }
            HirExprKind::Await(operand) => {
                self.emit_expr(operand)?;
            }
            HirExprKind::EnumVariant {
                enum_id,
                variant_idx,
                payload,
            } => {
                let (e_size, e_align, payload_offset, payload_ty) = {
                    let en = self.layouts.enum_layout(*enum_id)?;
                    let pty = en.variants.get(*variant_idx as usize).copied().flatten();
                    (en.size, en.align, en.payload_offset, pty)
                };
                let enum_ptr_loc = self.alloc_slot_ptr_local(e_size, e_align);
                aggregates::emit_store_u32_const(self, enum_ptr_loc, 0, *variant_idx);
                if let Some(pexpr) = payload {
                    let Some(pty) = payload_ty else {
                        return Err(WasmError::Unsupported(
                            "payload inesperado en variante unitaria de enum".to_string(),
                        ));
                    };
                    if pty == TypeId::Unit {
                        self.emit_expr(pexpr)?;
                    } else if is_aggregate_type(pty) {
                        let psize = self.layouts.type_layout(pty)?.size;
                        let src_ptr_loc = self.alloc_local(WASM_I32);
                        let dst_payload_loc = self.alloc_local(WASM_I32);
                        self.emit_expr(pexpr)?;
                        self.emit_local_set(src_ptr_loc);
                        self.emit_ptr_add_into(enum_ptr_loc, payload_offset, dst_payload_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            dst_payload_loc,
                            src_ptr_loc,
                            psize,
                        );
                    } else {
                        let Some(wt) = wasm_val_type(pty)? else {
                            return Err(WasmError::Unsupported(
                                "payload escalar Unit no soportado".to_string(),
                            ));
                        };
                        let val_loc = self.alloc_local(wt);
                        self.emit_expr(pexpr)?;
                        self.emit_local_set(val_loc);
                        aggregates::emit_store_scalar(
                            self,
                            enum_ptr_loc,
                            payload_offset,
                            val_loc,
                            pty,
                        )?;
                    }
                }
                self.emit_local_get(enum_ptr_loc);
            }
            HirExprKind::Unary { op, operand } => {
                self.emit_expr(operand)?;
                match (op, expr.ty) {
                    (UnaryOp::Neg, TypeId::I64) => {
                        if self.arith_elided(expr.span) {
                            self.elided_checks += 1;
                            self.emit_local_set(self.tmp_i64_a);
                            self.emit_i64_const(0);
                            self.emit_local_get(self.tmp_i64_a);
                            self.code.push(0x7D); // i64.sub
                        } else {
                            self.emit_checked_i64_neg();
                        }
                    }
                    (UnaryOp::Neg, ty @ (TypeId::I8 | TypeId::I16 | TypeId::I32)) => {
                        if self.arith_elided(expr.span) {
                            self.elided_checks += 1;
                            let tmp = self.alloc_local(WASM_I32);
                            self.emit_local_set(tmp);
                            self.emit_i32_const(0);
                            self.emit_local_get(tmp);
                            self.code.push(0x6B); // i32.sub
                        } else {
                            self.code.push(0xAC); // i64.extend_i32_s
                            self.emit_local_set(self.tmp_i64_a);
                            self.emit_i64_const(0);
                            self.emit_local_get(self.tmp_i64_a);
                            self.code.push(0x7D); // i64.sub
                            self.emit_check_i64_in_bounds_and_wrap(ty)?;
                        }
                    }
                    (UnaryOp::Neg, TypeId::F32) => self.code.push(0x8C), // f32.neg
                    (UnaryOp::Neg, TypeId::F64) => self.code.push(0x9A), // f64.neg
                    (UnaryOp::Not, TypeId::Bool) => self.code.push(0x45), // i32.eqz
                    _ => {
                        return Err(WasmError::Unsupported(
                            "operador unario no soportado en nex-wasm".to_string(),
                        ));
                    }
                }
            }
            HirExprKind::Binary { op, left, right } => match op {
                BinaryOp::And => {
                    // Short-circuit: if left { right } else { 0 }
                    self.emit_expr(left)?;
                    self.code.push(0x04); // if (result i32)
                    self.code.push(WASM_I32);
                    self.control_depth += 1;
                    self.emit_expr(right)?;
                    self.code.push(0x05); // else
                    self.code.push(0x41); // i32.const 0
                    self.code.push(0x00);
                    self.code.push(0x0B); // end
                    self.control_depth -= 1;
                }
                BinaryOp::Or => {
                    // Short-circuit: if left { 1 } else { right }
                    self.emit_expr(left)?;
                    self.code.push(0x04); // if (result i32)
                    self.code.push(WASM_I32);
                    self.control_depth += 1;
                    self.code.push(0x41); // i32.const 1
                    self.code.push(0x01);
                    self.code.push(0x05); // else
                    self.emit_expr(right)?;
                    self.code.push(0x0B); // end
                    self.control_depth -= 1;
                }
                BinaryOp::Add if left.ty == TypeId::String => {
                    let Some(hh) = self.heap else {
                        return Err(WasmError::Unsupported(
                            "runtime heap no inicializado para String +".to_string(),
                        ));
                    };
                    self.emit_expr(left)?;
                    self.emit_expr(right)?;
                    self.code.push(0x10);
                    write_uleb128(&mut self.code, u64::from(hh.idx.bytes_concat));
                }
                BinaryOp::Eq | BinaryOp::Ne if is_heap_handle_type(left.ty) => {
                    let Some(hh) = self.heap else {
                        return Err(WasmError::Unsupported(
                            "runtime heap no inicializado para igualdad".to_string(),
                        ));
                    };
                    let eq_fn = if left.ty == TypeId::ListI64 {
                        hh.idx.list_eq
                    } else {
                        hh.idx.bytes_eq
                    };
                    self.emit_expr(left)?;
                    self.emit_expr(right)?;
                    self.code.push(0x10);
                    write_uleb128(&mut self.code, u64::from(eq_fn));
                    if *op == BinaryOp::Ne {
                        self.code.push(0x45); // i32.eqz
                    }
                }
                BinaryOp::Eq | BinaryOp::Ne if is_aggregate_type(left.ty) => {
                    let lhs_loc = self.alloc_local(WASM_I32);
                    let rhs_loc = self.alloc_local(WASM_I32);
                    self.emit_expr(left)?;
                    self.emit_local_set(lhs_loc);
                    self.emit_expr(right)?;
                    self.emit_local_set(rhs_loc);
                    aggregates::emit_agg_eq(self, lhs_loc, rhs_loc, left.ty)?;
                    if *op == BinaryOp::Ne {
                        self.code.push(0x45); // i32.eqz
                    }
                }
                _ => {
                    self.emit_expr(left)?;
                    self.emit_expr(right)?;
                    match (left.ty, op) {
                        (TypeId::I64, BinaryOp::Add) => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x7C); // i64.add (proven overflow-free!)
                            } else {
                                self.emit_checked_i64_add();
                            }
                        }
                        (TypeId::I64, BinaryOp::Sub) => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x7D); // i64.sub
                            } else {
                                self.emit_checked_i64_sub();
                            }
                        }
                        (TypeId::I64, BinaryOp::Mul) => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x7E); // i64.mul
                            } else {
                                self.emit_checked_i64_mul();
                            }
                        }
                        // Wasm `i64.div_s` traps on div-by-zero and i64::MIN / -1 per W3C spec
                        (TypeId::I64, BinaryOp::Div) => self.code.push(0x7F),
                        (TypeId::I64, BinaryOp::Rem) => {
                            if self.div_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x81); // i64.rem_s (proven safe!)
                            } else {
                                self.emit_checked_i64_rem();
                            }
                        }
                        (TypeId::I64, BinaryOp::Eq) => self.code.push(0x51),
                        (TypeId::I64, BinaryOp::Ne) => self.code.push(0x52),
                        (TypeId::I64, BinaryOp::Lt) => self.code.push(0x53),
                        (TypeId::I64, BinaryOp::Gt) => self.code.push(0x55),
                        (TypeId::I64, BinaryOp::Le) => self.code.push(0x57),
                        (TypeId::I64, BinaryOp::Ge) => self.code.push(0x59),

                        (TypeId::U64, BinaryOp::Add) => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x7C); // i64.add
                            } else {
                                self.emit_checked_u64_add();
                            }
                        }
                        (TypeId::U64, BinaryOp::Sub) => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x7D); // i64.sub
                            } else {
                                self.emit_checked_u64_sub();
                            }
                        }
                        (TypeId::U64, BinaryOp::Mul) => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.code.push(0x7E); // i64.mul
                            } else {
                                self.emit_checked_u64_mul();
                            }
                        }
                        (TypeId::U64, BinaryOp::Div) => self.code.push(0x80), // i64.div_u
                        (TypeId::U64, BinaryOp::Rem) => self.code.push(0x82), // i64.rem_u
                        (TypeId::U64, BinaryOp::Eq) => self.code.push(0x51),
                        (TypeId::U64, BinaryOp::Ne) => self.code.push(0x52),
                        (TypeId::U64, BinaryOp::Lt) => self.code.push(0x54), // i64.lt_u
                        (TypeId::U64, BinaryOp::Gt) => self.code.push(0x56), // i64.gt_u
                        (TypeId::U64, BinaryOp::Le) => self.code.push(0x58), // i64.le_u
                        (TypeId::U64, BinaryOp::Ge) => self.code.push(0x5A), // i64.ge_u

                        (
                            ty @ (TypeId::I8
                            | TypeId::U8
                            | TypeId::I16
                            | TypeId::U16
                            | TypeId::I32
                            | TypeId::U32),
                            BinaryOp::Add
                            | BinaryOp::Sub
                            | BinaryOp::Mul
                            | BinaryOp::Div
                            | BinaryOp::Rem,
                        ) => {
                            let is_unsigned = ty.is_unsigned_int();
                            if matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
                                && self.arith_elided(expr.span)
                            {
                                self.elided_checks += 1;
                                match op {
                                    BinaryOp::Add => self.code.push(0x6A), // i32.add
                                    BinaryOp::Sub => self.code.push(0x6B), // i32.sub
                                    _ => self.code.push(0x6C),             // i32.mul
                                }
                            } else if matches!(op, BinaryOp::Div | BinaryOp::Rem)
                                && self.div_elided(expr.span)
                            {
                                self.elided_checks += 1;
                                match (is_unsigned, op) {
                                    (true, BinaryOp::Div) => self.code.push(0x6E), // i32.div_u
                                    (true, _) => self.code.push(0x70),             // i32.rem_u
                                    (false, BinaryOp::Div) => self.code.push(0x6D), // i32.div_s
                                    (false, _) => self.code.push(0x6F),            // i32.rem_s
                                }
                            } else {
                                let ext_op = if is_unsigned { 0xAD } else { 0xAC }; // i64.extend_i32_u / _s
                                self.code.push(ext_op);
                                self.emit_local_set(self.tmp_i64_b);
                                self.code.push(ext_op);
                                self.emit_local_set(self.tmp_i64_a);
                                match op {
                                    BinaryOp::Add => {
                                        self.emit_local_get(self.tmp_i64_a);
                                        self.emit_local_get(self.tmp_i64_b);
                                        self.code.push(0x7C); // i64.add
                                        self.emit_check_i64_in_bounds_and_wrap(ty)?;
                                    }
                                    BinaryOp::Sub => {
                                        self.emit_local_get(self.tmp_i64_a);
                                        self.emit_local_get(self.tmp_i64_b);
                                        self.code.push(0x7D); // i64.sub
                                        self.emit_check_i64_in_bounds_and_wrap(ty)?;
                                    }
                                    BinaryOp::Mul => {
                                        self.emit_local_get(self.tmp_i64_a);
                                        self.emit_local_get(self.tmp_i64_b);
                                        self.code.push(0x7E); // i64.mul
                                        if is_unsigned {
                                            self.emit_check_u64_max_and_wrap(ty)?;
                                        } else {
                                            self.emit_check_i64_in_bounds_and_wrap(ty)?;
                                        }
                                    }
                                    BinaryOp::Div => {
                                        self.emit_local_get(self.tmp_i64_a);
                                        self.emit_local_get(self.tmp_i64_b);
                                        if is_unsigned {
                                            self.code.push(0x80); // i64.div_u
                                            self.code.push(0xA7); // i32.wrap_i64
                                        } else {
                                            self.code.push(0x7F); // i64.div_s
                                            self.emit_check_i64_in_bounds_and_wrap(ty)?;
                                        }
                                    }
                                    _ => {
                                        if is_unsigned {
                                            self.emit_local_get(self.tmp_i64_a);
                                            self.emit_local_get(self.tmp_i64_b);
                                            self.code.push(0x82); // i64.rem_u
                                            self.code.push(0xA7); // i32.wrap_i64
                                        } else {
                                            let Some((lo, _)) = ty.int_bounds() else {
                                                return Err(WasmError::Unsupported(
                                                    "tipo entero sin cotas".to_string(),
                                                ));
                                            };
                                            self.emit_local_get(self.tmp_i64_a);
                                            self.emit_i64_const(lo as i64);
                                            self.code.push(0x51); // i64.eq
                                            self.emit_local_get(self.tmp_i64_b);
                                            self.emit_i64_const(-1);
                                            self.code.push(0x51); // i64.eq
                                            self.code.push(0x71); // i32.and
                                            self.code.push(0x04); // if
                                            self.code.push(WASM_EMPTY);
                                            self.code.push(0x00); // unreachable
                                            self.code.push(0x0B); // end
                                            self.emit_local_get(self.tmp_i64_a);
                                            self.emit_local_get(self.tmp_i64_b);
                                            self.code.push(0x81); // i64.rem_s
                                            self.emit_check_i64_in_bounds_and_wrap(ty)?;
                                        }
                                    }
                                }
                            }
                        }
                        (
                            TypeId::I8
                            | TypeId::U8
                            | TypeId::I16
                            | TypeId::U16
                            | TypeId::I32
                            | TypeId::U32,
                            BinaryOp::Eq,
                        ) => self.code.push(0x46),
                        (
                            TypeId::I8
                            | TypeId::U8
                            | TypeId::I16
                            | TypeId::U16
                            | TypeId::I32
                            | TypeId::U32,
                            BinaryOp::Ne,
                        ) => self.code.push(0x47),
                        (TypeId::I8 | TypeId::I16 | TypeId::I32, BinaryOp::Lt) => {
                            self.code.push(0x48); // i32.lt_s
                        }
                        (TypeId::U8 | TypeId::U16 | TypeId::U32, BinaryOp::Lt) => {
                            self.code.push(0x49); // i32.lt_u
                        }
                        (TypeId::I8 | TypeId::I16 | TypeId::I32, BinaryOp::Gt) => {
                            self.code.push(0x4A); // i32.gt_s
                        }
                        (TypeId::U8 | TypeId::U16 | TypeId::U32, BinaryOp::Gt) => {
                            self.code.push(0x4B); // i32.gt_u
                        }
                        (TypeId::I8 | TypeId::I16 | TypeId::I32, BinaryOp::Le) => {
                            self.code.push(0x4C); // i32.le_s
                        }
                        (TypeId::U8 | TypeId::U16 | TypeId::U32, BinaryOp::Le) => {
                            self.code.push(0x4D); // i32.le_u
                        }
                        (TypeId::I8 | TypeId::I16 | TypeId::I32, BinaryOp::Ge) => {
                            self.code.push(0x4E); // i32.ge_s
                        }
                        (TypeId::U8 | TypeId::U16 | TypeId::U32, BinaryOp::Ge) => {
                            self.code.push(0x4F); // i32.ge_u
                        }

                        (TypeId::F32, BinaryOp::Add) => self.code.push(0x92),
                        (TypeId::F32, BinaryOp::Sub) => self.code.push(0x93),
                        (TypeId::F32, BinaryOp::Mul) => self.code.push(0x94),
                        (TypeId::F32, BinaryOp::Div) => self.code.push(0x95),
                        (TypeId::F32, BinaryOp::Eq) => self.code.push(0x5B),
                        (TypeId::F32, BinaryOp::Ne) => self.code.push(0x5C),
                        (TypeId::F32, BinaryOp::Lt) => self.code.push(0x5D),
                        (TypeId::F32, BinaryOp::Gt) => self.code.push(0x5E),
                        (TypeId::F32, BinaryOp::Le) => self.code.push(0x5F),
                        (TypeId::F32, BinaryOp::Ge) => self.code.push(0x60),

                        (TypeId::F64, BinaryOp::Add) => self.code.push(0xA0),
                        (TypeId::F64, BinaryOp::Sub) => self.code.push(0xA1),
                        (TypeId::F64, BinaryOp::Mul) => self.code.push(0xA2),
                        (TypeId::F64, BinaryOp::Div) => self.code.push(0xA3),
                        (TypeId::F64, BinaryOp::Eq) => self.code.push(0x61),
                        (TypeId::F64, BinaryOp::Ne) => self.code.push(0x62),
                        (TypeId::F64, BinaryOp::Lt) => self.code.push(0x63),
                        (TypeId::F64, BinaryOp::Gt) => self.code.push(0x64),
                        (TypeId::F64, BinaryOp::Le) => self.code.push(0x65),
                        (TypeId::F64, BinaryOp::Ge) => self.code.push(0x66),

                        (TypeId::Bool, BinaryOp::Eq) => self.code.push(0x46),
                        (TypeId::Bool, BinaryOp::Ne) => self.code.push(0x47),
                        _ => {
                            return Err(WasmError::Unsupported(format!(
                                "operación binaria {:?} sobre '{}'",
                                op,
                                left.ty.display_name()
                            )));
                        }
                    }
                }
            },
            HirExprKind::Call { callee, args } => {
                let mut pending_reloads: Vec<(SymbolId, u32, TypeId)> = Vec::new();
                for a in args {
                    if let HirExprKind::InoutVar(sid) = a.kind {
                        if is_aggregate_type(a.ty) {
                            let Some(&ptr_loc) = self.locals.get(&sid) else {
                                return Err(WasmError::Unsupported(
                                    "variable inout agregada no encontrada".to_string(),
                                ));
                            };
                            self.emit_local_get(ptr_loc);
                        } else if let Some(&(ptr_loc, _)) = self.inout_scalar_ptrs.get(&sid) {
                            self.emit_local_get(ptr_loc);
                        } else {
                            let Some(&val_loc) = self.locals.get(&sid) else {
                                return Err(WasmError::Unsupported(
                                    "variable inout escalar no encontrada".to_string(),
                                ));
                            };
                            let sl = self.layouts.type_layout(a.ty)?;
                            let spill_ptr_loc = self.alloc_slot_ptr_local(sl.size, sl.align);
                            aggregates::emit_store_scalar(self, spill_ptr_loc, 0, val_loc, a.ty)?;
                            self.emit_local_get(spill_ptr_loc);
                            pending_reloads.push((sid, spill_ptr_loc, a.ty));
                        }
                    } else {
                        self.emit_expr(a)?;
                    }
                }
                let Some(&fidx) = self.fn_indices.get(callee) else {
                    return Err(WasmError::Unsupported(
                        "función destino desconocida".to_string(),
                    ));
                };
                if is_aggregate_type(expr.ty) {
                    let out_layout = self.layouts.type_layout(expr.ty)?;
                    let out_ptr_loc = self.alloc_slot_ptr_local(out_layout.size, out_layout.align);
                    self.emit_local_get(out_ptr_loc);
                    self.code.push(0x10); // call
                    write_uleb128(&mut self.code, u64::from(fidx));
                    for (sid, spill_ptr_loc, ty) in pending_reloads {
                        let Some(&val_loc) = self.locals.get(&sid) else {
                            return Err(WasmError::Unsupported(
                                "variable inout escalar perdida tras llamada".to_string(),
                            ));
                        };
                        aggregates::emit_load_scalar(self, spill_ptr_loc, 0, ty)?;
                        self.emit_local_set(val_loc);
                    }
                    self.emit_local_get(out_ptr_loc);
                } else {
                    self.code.push(0x10); // call
                    write_uleb128(&mut self.code, u64::from(fidx));
                    for (sid, spill_ptr_loc, ty) in pending_reloads {
                        let Some(&val_loc) = self.locals.get(&sid) else {
                            return Err(WasmError::Unsupported(
                                "variable inout escalar perdida tras llamada".to_string(),
                            ));
                        };
                        aggregates::emit_load_scalar(self, spill_ptr_loc, 0, ty)?;
                        self.emit_local_set(val_loc);
                    }
                }
            }
            HirExprKind::Builtin { op, args } => {
                if simd::is_simd_builtin(*op) {
                    return simd::emit_simd_builtin(self, *op, args);
                }
                if let Some(hh) = self.heap {
                    match op {
                        BuiltinOp::Append if args.len() == 2 && args[0].ty == TypeId::ListI64 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.list_append_clone));
                            return Ok(());
                        }
                        BuiltinOp::ListConcat
                            if args.len() == 2 && args[0].ty == TypeId::ListI64 =>
                        {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.list_concat));
                            return Ok(());
                        }
                        BuiltinOp::Reverse if args.len() == 1 && args[0].ty == TypeId::ListI64 => {
                            self.emit_expr(&args[0])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.list_reverse));
                            return Ok(());
                        }
                        BuiltinOp::Sort if args.len() == 1 && args[0].ty == TypeId::ListI64 => {
                            self.emit_expr(&args[0])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.list_sort));
                            return Ok(());
                        }
                        BuiltinOp::ListSumI64 if args.len() == 1 => {
                            self.emit_expr(&args[0])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.list_sum));
                            return Ok(());
                        }
                        BuiltinOp::BytesNew => {
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.header_new));
                            return Ok(());
                        }
                        BuiltinOp::BytesFromStr if args.len() == 1 => {
                            let s_loc = self.alloc_local(WASM_I32);
                            self.emit_expr(&args[0])?;
                            self.emit_local_set(s_loc);
                            self.emit_local_get(s_loc);
                            self.code.push(0x28); // i32.load 8 (data_ptr)
                            aggregates::write_memarg(&mut self.code, 8);
                            self.emit_local_get(s_loc);
                            self.code.push(0x28); // i32.load 0 (len)
                            aggregates::write_memarg(&mut self.code, 0);
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_from_raw));
                            return Ok(());
                        }
                        BuiltinOp::BytesPush if args.len() == 2 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_push));
                            return Ok(());
                        }
                        BuiltinOp::BytesPushU8 if args.len() == 2 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_push_u8));
                            return Ok(());
                        }
                        BuiltinOp::BytesGetU8 if args.len() == 2 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_get_u8));
                            return Ok(());
                        }
                        BuiltinOp::BytesReadU16Be if args.len() == 2 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_read_u16_be));
                            return Ok(());
                        }
                        BuiltinOp::BytesReadU32Be if args.len() == 2 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_read_u32_be));
                            return Ok(());
                        }
                        BuiltinOp::BytesConcat if args.len() == 2 => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_concat));
                            return Ok(());
                        }
                        BuiltinOp::BytesReverse if args.len() == 1 => {
                            self.emit_expr(&args[0])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.bytes_reverse));
                            return Ok(());
                        }
                        BuiltinOp::Contains if args.len() == 2 && args[0].ty == TypeId::String => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.idx.str_contains));
                            return Ok(());
                        }
                        BuiltinOp::StartsWith
                            if args.len() == 2 && args[0].ty == TypeId::String =>
                        {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.str_starts_with));
                            return Ok(());
                        }
                        BuiltinOp::EndsWith if args.len() == 2 && args[0].ty == TypeId::String => {
                            self.emit_expr(&args[0])?;
                            self.emit_expr(&args[1])?;
                            self.code.push(0x10);
                            write_uleb128(&mut self.code, u64::from(hh.str_ends_with));
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                if matches!(
                    op,
                    BuiltinOp::ToU8
                        | BuiltinOp::ToU16
                        | BuiltinOp::ToU32
                        | BuiltinOp::ToU64
                        | BuiltinOp::ToI8
                        | BuiltinOp::ToI16
                        | BuiltinOp::ToI32
                        | BuiltinOp::ToI64
                        | BuiltinOp::ToF32
                        | BuiltinOp::ToF64
                ) {
                    let Some(arg0) = args.first() else {
                        return Err(WasmError::Unsupported(
                            "conversión numérica sin argumento".to_string(),
                        ));
                    };
                    let dst_ty = match op {
                        BuiltinOp::ToU8 => TypeId::U8,
                        BuiltinOp::ToU16 => TypeId::U16,
                        BuiltinOp::ToU32 => TypeId::U32,
                        BuiltinOp::ToU64 => TypeId::U64,
                        BuiltinOp::ToI8 => TypeId::I8,
                        BuiltinOp::ToI16 => TypeId::I16,
                        BuiltinOp::ToI32 => TypeId::I32,
                        BuiltinOp::ToI64 => TypeId::I64,
                        BuiltinOp::ToF32 => TypeId::F32,
                        _ => TypeId::F64,
                    };
                    self.emit_checked_cast(arg0, dst_ty)?;
                    return Ok(());
                }
                if matches!(
                    op,
                    BuiltinOp::AsU8Wrap
                        | BuiltinOp::AsU16Wrap
                        | BuiltinOp::AsU32Wrap
                        | BuiltinOp::AsU64Bits
                        | BuiltinOp::AsI64Bits
                ) {
                    let Some(arg0) = args.first() else {
                        return Err(WasmError::Unsupported(
                            "conversión wrapping/bits sin argumento".to_string(),
                        ));
                    };
                    let dst_ty = match op {
                        BuiltinOp::AsU8Wrap => TypeId::U8,
                        BuiltinOp::AsU16Wrap => TypeId::U16,
                        BuiltinOp::AsU32Wrap => TypeId::U32,
                        BuiltinOp::AsU64Bits => TypeId::U64,
                        _ => TypeId::I64,
                    };
                    self.emit_wrap_or_bits_cast(arg0, dst_ty)?;
                    return Ok(());
                }
                if matches!(op, BuiltinOp::IsSome | BuiltinOp::IsNone) {
                    let Some(arg0) = args.first() else {
                        return Err(WasmError::Unsupported(
                            "is_some/is_none sin argumento".to_string(),
                        ));
                    };
                    let _ = self.layouts.option_layout(arg0.ty)?;
                    self.emit_expr(arg0)?;
                    self.code.push(0x2D); // i32.load8_u
                    aggregates::write_memarg(&mut self.code, 0);
                    if *op == BuiltinOp::IsNone {
                        self.code.push(0x45); // i32.eqz
                    }
                    return Ok(());
                }
                if matches!(op, BuiltinOp::IsOk | BuiltinOp::IsErr) {
                    let Some(arg0) = args.first() else {
                        return Err(WasmError::Unsupported(
                            "is_ok/is_err sin argumento".to_string(),
                        ));
                    };
                    let _ = self.layouts.result_layout(arg0.ty)?;
                    self.emit_expr(arg0)?;
                    self.code.push(0x2D); // i32.load8_u (0=Ok, 1=Err)
                    aggregates::write_memarg(&mut self.code, 0);
                    if *op == BuiltinOp::IsOk {
                        self.code.push(0x45); // i32.eqz
                    }
                    return Ok(());
                }
                if *op == BuiltinOp::AsyncYield {
                    return Ok(());
                }
                if *op == BuiltinOp::AsyncJoin2 {
                    if args.len() != 2 {
                        return Err(WasmError::Unsupported(
                            "async_join2 espera 2 argumentos".to_string(),
                        ));
                    }
                    let TypeId::Struct(sid) = unwrap_future_type(expr.ty) else {
                        return Err(WasmError::Unsupported(
                            "async_join2 debe producir un struct tupla en nex-wasm".to_string(),
                        ));
                    };
                    let (st_size, st_align, f0, f1) = {
                        let st = self.layouts.struct_layout(sid)?;
                        if st.fields.len() != 2 {
                            return Err(WasmError::Unsupported(
                                "tupla async_join2 inválida".to_string(),
                            ));
                        }
                        (
                            st.size,
                            st.align,
                            (st.fields[0].offset, st.fields[0].ty, st.fields[0].size),
                            (st.fields[1].offset, st.fields[1].ty, st.fields[1].size),
                        )
                    };
                    let tup_ptr_loc = self.alloc_slot_ptr_local(st_size, st_align);
                    for (arg, (off, fty, fsize)) in [(&args[0], f0), (&args[1], f1)] {
                        if is_aggregate_type(fty) {
                            let src_loc = self.alloc_local(WASM_I32);
                            let dst_loc = self.alloc_local(WASM_I32);
                            self.emit_expr(arg)?;
                            self.emit_local_set(src_loc);
                            self.emit_ptr_add_into(tup_ptr_loc, off, dst_loc);
                            aggregates::emit_mem_copy(&mut self.code, dst_loc, src_loc, fsize);
                        } else if let Some(wt) = wasm_val_type(fty)? {
                            let v_loc = self.alloc_local(wt);
                            self.emit_expr(arg)?;
                            self.emit_local_set(v_loc);
                            aggregates::emit_store_scalar(self, tup_ptr_loc, off, v_loc, fty)?;
                        } else {
                            self.emit_expr(arg)?;
                        }
                    }
                    self.emit_local_get(tup_ptr_loc);
                    return Ok(());
                }
                if *op == BuiltinOp::UnwrapOr {
                    if args.len() != 2 {
                        return Err(WasmError::Unsupported(
                            "unwrap_or espera 2 argumentos".to_string(),
                        ));
                    }
                    let (payload_ty, payload_offset, payload_size, payload_align, is_result) =
                        if is_option_type(args[0].ty) {
                            let opt = self.layouts.option_layout(args[0].ty)?;
                            (
                                opt.payload_ty,
                                opt.payload_offset,
                                opt.payload_size,
                                opt.payload_align,
                                false,
                            )
                        } else if is_result_type(args[0].ty) {
                            let rl = self.layouts.result_layout(args[0].ty)?;
                            (rl.ok_ty, rl.payload_offset, rl.ok_size, rl.ok_align, true)
                        } else {
                            return Err(WasmError::Unsupported(format!(
                                "unwrap_or sobre '{}' no soportado en nex-wasm",
                                args[0].ty.display_name()
                            )));
                        };
                    let opt_ptr_loc = self.alloc_local(WASM_I32);
                    self.emit_expr(&args[0])?;
                    self.emit_local_set(opt_ptr_loc);
                    self.emit_local_get(opt_ptr_loc);
                    self.code.push(0x2D); // i32.load8_u
                    aggregates::write_memarg(&mut self.code, 0);
                    if is_result {
                        self.code.push(0x45); // i32.eqz (tag == 0 => Ok)
                    }
                    if is_aggregate_type(payload_ty) {
                        let res_ptr_loc = self.alloc_slot_ptr_local(payload_size, payload_align);
                        let tmp_src_loc = self.alloc_local(WASM_I32);
                        self.code.push(0x04); // if (void)
                        self.code.push(WASM_EMPTY);
                        self.control_depth += 1;
                        self.emit_ptr_add_into(opt_ptr_loc, payload_offset, tmp_src_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            res_ptr_loc,
                            tmp_src_loc,
                            payload_size,
                        );
                        self.code.push(0x05); // else (lazy default!)
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(tmp_src_loc);
                        aggregates::emit_mem_copy(
                            &mut self.code,
                            res_ptr_loc,
                            tmp_src_loc,
                            payload_size,
                        );
                        self.code.push(0x0B); // end
                        self.control_depth -= 1;
                        self.emit_local_get(res_ptr_loc);
                    } else {
                        let wt = wasm_val_type(payload_ty)?.ok_or_else(|| {
                            WasmError::Unsupported(
                                "unwrap_or con payload Unit no soportado".to_string(),
                            )
                        })?;
                        self.code.push(0x04); // if (result wt)
                        self.code.push(wt);
                        self.control_depth += 1;
                        aggregates::emit_load_scalar(
                            self,
                            opt_ptr_loc,
                            payload_offset,
                            payload_ty,
                        )?;
                        self.code.push(0x05); // else (lazy default!)
                        self.emit_expr(&args[1])?;
                        self.code.push(0x0B); // end
                        self.control_depth -= 1;
                    }
                    return Ok(());
                }
                match (op, args[0].ty) {
                    (BuiltinOp::Abs, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x99); // f64.abs
                    }
                    (BuiltinOp::Ceil, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x9B); // f64.ceil
                    }
                    (BuiltinOp::Floor, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x9C); // f64.floor
                    }
                    (BuiltinOp::Trunc, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x9D); // f64.trunc
                    }
                    (BuiltinOp::Round, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x9E); // f64.nearest (IEEE-754 ties-to-even)
                    }
                    (BuiltinOp::Sqrt, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x9F); // f64.sqrt
                    }
                    (BuiltinOp::CopysignF64, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0xA6); // f64.copysign
                    }
                    (BuiltinOp::IsNanF64, TypeId::F64) => {
                        let x_loc = self.alloc_local(WASM_F64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(x_loc);
                        self.code.push(0x62); // f64.ne (NaN != NaN -> 1)
                    }
                    (BuiltinOp::IsFiniteF64, TypeId::F64) => {
                        let x_loc = self.alloc_local(WASM_F64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(x_loc);
                        self.code.push(0xA1); // f64.sub (Inf - Inf = NaN; finite - finite = 0.0)
                        self.code.push(0x44); // f64.const 0.0
                        self.code.extend_from_slice(&0.0f64.to_le_bytes());
                        self.code.push(0x61); // f64.eq
                    }
                    (BuiltinOp::I64ToF64, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0xB9); // f64.convert_i64_s
                    }
                    (BuiltinOp::F64ToI64, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0xB0); // i64.trunc_f64_s (traps on NaN/Inf/out-of-range)
                    }
                    (BuiltinOp::Abs, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_checked_i64_abs();
                    }
                    (BuiltinOp::Min, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0xA4); // f64.min
                    }
                    (BuiltinOp::Max, TypeId::F64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0xA5); // f64.max
                    }
                    (BuiltinOp::Min | BuiltinOp::Max, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(self.tmp_i64_b);
                        self.emit_local_set(self.tmp_i64_a);
                        self.emit_local_get(self.tmp_i64_a);
                        self.emit_local_get(self.tmp_i64_b);
                        self.emit_local_get(self.tmp_i64_a);
                        self.emit_local_get(self.tmp_i64_b);
                        self.code
                            .push(if *op == BuiltinOp::Min { 0x53 } else { 0x55 }); // lt_s / gt_s
                        self.code.push(0x1B); // select
                    }
                    (BuiltinOp::Clamp, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let lo_loc = self.alloc_local(WASM_I64);
                        let hi_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(lo_loc);
                        self.emit_expr(&args[2])?;
                        self.emit_local_set(hi_loc);
                        // Guard lo > hi -> unreachable
                        self.emit_local_get(lo_loc);
                        self.emit_local_get(hi_loc);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // v1 = if x < lo { lo } else { x }
                        self.emit_local_get(lo_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(lo_loc);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x1B); // select
                        self.emit_local_set(x_loc);
                        // out = if v1 > hi { hi } else { v1 }
                        self.emit_local_get(hi_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(hi_loc);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x1B); // select
                    }
                    (BuiltinOp::Clamp, TypeId::F64) => {
                        let x_loc = self.alloc_local(WASM_F64);
                        let lo_loc = self.alloc_local(WASM_F64);
                        let hi_loc = self.alloc_local(WASM_F64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(lo_loc);
                        self.emit_expr(&args[2])?;
                        self.emit_local_set(hi_loc);
                        // Guard !(lo <= hi) (traps on lo > hi OR NaN bounds)
                        self.emit_local_get(lo_loc);
                        self.emit_local_get(hi_loc);
                        self.code.push(0x65); // f64.le
                        self.code.push(0x45); // i32.eqz
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // v1 = if x < lo { lo } else { x }
                        self.emit_local_get(lo_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(lo_loc);
                        self.code.push(0x63); // f64.lt
                        self.code.push(0x1B); // select
                        self.emit_local_set(x_loc);
                        // out = if v1 > hi { hi } else { v1 }
                        self.emit_local_get(hi_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(hi_loc);
                        self.code.push(0x64); // f64.gt
                        self.code.push(0x1B); // select
                    }
                    (BuiltinOp::BitAnd, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0x83); // i64.and
                    }
                    (BuiltinOp::BitOr, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0x84); // i64.or
                    }
                    (BuiltinOp::BitXor, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0x85); // i64.xor
                    }
                    (BuiltinOp::BitNot, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_i64_const(-1);
                        self.code.push(0x85); // i64.xor
                    }
                    (BuiltinOp::CountOnes, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x7B); // i64.popcnt
                    }
                    (BuiltinOp::LeadingZeros, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x79); // i64.clz
                    }
                    (BuiltinOp::TrailingZeros, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x7A); // i64.ctz
                    }
                    (BuiltinOp::LeadingOnes, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_i64_const(-1);
                        self.code.push(0x85); // i64.xor
                        self.code.push(0x79); // i64.clz
                    }
                    (BuiltinOp::TrailingOnes, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_i64_const(-1);
                        self.code.push(0x85); // i64.xor
                        self.code.push(0x7A); // i64.ctz
                    }
                    (BuiltinOp::NextMultipleOf, TypeId::I64) => {
                        let a = self.alloc_local(WASM_I64);
                        let m = self.alloc_local(WASM_I64);
                        let rem = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(m);
                        // Trap if a < 0 || m <= 0
                        self.emit_local_get(a);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(m);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(0x40); // void
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_local_get(a);
                        self.emit_local_get(m);
                        self.code.push(0x81); // i64.rem_s
                        self.emit_local_set(rem);
                        self.emit_local_get(rem);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(a);
                        self.code.push(0x05); // else
                        self.emit_local_get(a);
                        self.emit_local_get(m);
                        self.emit_local_get(rem);
                        self.code.push(0x7D); // i64.sub
                        self.emit_checked_i64_add();
                        self.code.push(0x0B); // end
                    }
                    (BuiltinOp::PowI64, TypeId::I64) => {
                        let b_loc = self.alloc_local(WASM_I64);
                        let e_loc = self.alloc_local(WASM_I64);
                        let acc_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(b_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(e_loc);
                        // Guard e < 0 -> unreachable
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(1);
                        self.emit_local_set(acc_loc);

                        self.code.push(0x02); // block (exit)
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x03); // loop
                        self.code.push(WASM_EMPTY);
                        // if e <= 0 { br 1 }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                        // if (e & 1) != 0 { acc = checked_mul(acc, b) }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x83); // i64.and
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(acc_loc);
                        self.emit_local_get(b_loc);
                        self.emit_checked_i64_mul();
                        self.emit_local_set(acc_loc);
                        self.code.push(0x0B); // end
                                              // e = e >> 1
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x87); // i64.shr_s
                        self.emit_local_set(e_loc);
                        // if e > 0 { b = checked_mul(b, b) }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(b_loc);
                        self.emit_local_get(b_loc);
                        self.emit_checked_i64_mul();
                        self.emit_local_set(b_loc);
                        self.code.push(0x0B); // end
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block

                        self.emit_local_get(acc_loc);
                    }
                    (BuiltinOp::DivCeil | BuiltinOp::DivFloor, TypeId::I64) => {
                        let a = self.alloc_local(WASM_I64);
                        let b = self.alloc_local(WASM_I64);
                        let q = self.alloc_local(WASM_I64);
                        let r = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b);
                        // Trap if b == 0 || (a == i64::MIN && b == -1)
                        self.emit_local_get(b);
                        self.code.push(0x50); // i64.eqz
                        self.emit_local_get(a);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.emit_local_get(b);
                        self.emit_i64_const(-1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x71); // i32.and
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x7F); // i64.div_s
                        self.emit_local_set(q);
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x81); // i64.rem_s
                        self.emit_local_set(r);
                        // adjust = (r != 0) && ((r ^ b) >= 0 [ceil] / < 0 [floor])
                        self.emit_local_get(r);
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.emit_local_get(r);
                        self.emit_local_get(b);
                        self.code.push(0x85); // i64.xor
                        self.emit_i64_const(0);
                        self.code.push(if *op == BuiltinOp::DivCeil {
                            0x59 // i64.ge_s
                        } else {
                            0x53 // i64.lt_s
                        });
                        self.code.push(0x71); // i32.and
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(q);
                        self.emit_i64_const(1);
                        self.code.push(if *op == BuiltinOp::DivCeil {
                            0x7C // i64.add
                        } else {
                            0x7D // i64.sub
                        });
                        self.code.push(0x05); // else
                        self.emit_local_get(q);
                        self.code.push(0x0B); // end
                    }
                    (
                        BuiltinOp::Shl
                        | BuiltinOp::Shr
                        | BuiltinOp::Sar
                        | BuiltinOp::BitGet
                        | BuiltinOp::BitSet
                        | BuiltinOp::BitClear
                        | BuiltinOp::BitToggle
                        | BuiltinOp::RotateLeft
                        | BuiltinOp::RotateRight,
                        TypeId::I64,
                    ) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(self.tmp_i64_b);
                        self.emit_local_set(self.tmp_i64_a);
                        // Guard: shift/index < 0 || > 63 -> unreachable
                        self.emit_local_get(self.tmp_i64_b);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(self.tmp_i64_b);
                        self.emit_i64_const(63);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        match op {
                            BuiltinOp::BitGet => {
                                self.emit_local_get(self.tmp_i64_a);
                                self.emit_local_get(self.tmp_i64_b);
                                self.code.push(0x88); // i64.shr_u
                                self.emit_i64_const(1);
                                self.code.push(0x83); // i64.and
                            }
                            BuiltinOp::BitSet => {
                                self.emit_local_get(self.tmp_i64_a);
                                self.emit_i64_const(1);
                                self.emit_local_get(self.tmp_i64_b);
                                self.code.push(0x86); // i64.shl
                                self.code.push(0x84); // i64.or
                            }
                            BuiltinOp::BitClear => {
                                self.emit_local_get(self.tmp_i64_a);
                                self.emit_i64_const(1);
                                self.emit_local_get(self.tmp_i64_b);
                                self.code.push(0x86); // i64.shl
                                self.emit_i64_const(-1);
                                self.code.push(0x85); // i64.xor
                                self.code.push(0x83); // i64.and
                            }
                            BuiltinOp::BitToggle => {
                                self.emit_local_get(self.tmp_i64_a);
                                self.emit_i64_const(1);
                                self.emit_local_get(self.tmp_i64_b);
                                self.code.push(0x86); // i64.shl
                                self.code.push(0x85); // i64.xor
                            }
                            _ => {
                                self.emit_local_get(self.tmp_i64_a);
                                self.emit_local_get(self.tmp_i64_b);
                                self.code.push(match op {
                                    BuiltinOp::Shl => 0x86,        // i64.shl
                                    BuiltinOp::Shr => 0x88,        // i64.shr_u
                                    BuiltinOp::Sar => 0x87,        // i64.shr_s
                                    BuiltinOp::RotateLeft => 0x89, // i64.rotl
                                    _ => 0x8A,                     // i64.rotr
                                });
                            }
                        }
                    }
                    (BuiltinOp::BitMask, TypeId::I64) => {
                        let n_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(n_loc);
                        self.emit_local_get(n_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(n_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_local_get(n_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(-1);
                        self.code.push(0x05); // else
                        self.emit_i64_const(1);
                        self.emit_local_get(n_loc);
                        self.code.push(0x86); // i64.shl
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x0B); // end
                    }
                    (BuiltinOp::BitExtract, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let off_loc = self.alloc_local(WASM_I64);
                        let len_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(off_loc);
                        self.emit_expr(&args[2])?;
                        self.emit_local_set(len_loc);
                        // Guard off < 0 || off > 64 || len < 0 || len > 64
                        self.emit_local_get(off_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(off_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(len_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(len_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // Guard off + len > 64
                        self.emit_local_get(off_loc);
                        self.emit_local_get(len_loc);
                        self.code.push(0x7C); // i64.add
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // if len == 0 { 0 } else if len == 64 { x } else { (x >>_u off) & ((1 << len) - 1) }
                        self.emit_local_get(len_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(0);
                        self.code.push(0x05); // else
                        self.emit_local_get(len_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(x_loc);
                        self.code.push(0x05); // else
                        self.emit_local_get(x_loc);
                        self.emit_local_get(off_loc);
                        self.code.push(0x88); // i64.shr_u
                        self.emit_i64_const(1);
                        self.emit_local_get(len_loc);
                        self.code.push(0x86); // i64.shl
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x83); // i64.and
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::SaturatingPow, TypeId::I64) => {
                        let b_loc = self.alloc_local(WASM_I64);
                        let e_loc = self.alloc_local(WASM_I64);
                        let acc_loc = self.alloc_local(WASM_I64);
                        let ma_loc = self.alloc_local(WASM_I64);
                        let mb_loc = self.alloc_local(WASM_I64);
                        let mp_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(b_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(e_loc);
                        // Guard e < 0 -> unreachable
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(1);
                        self.emit_local_set(acc_loc);

                        self.code.push(0x02); // block (exit)
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x03); // loop
                        self.code.push(WASM_EMPTY);
                        // if e <= 0 { br 1 }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                        // if (e & 1) != 0 { acc = sat_mul(acc, b) }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x83); // i64.and
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(acc_loc);
                        self.emit_local_set(ma_loc);
                        self.emit_local_get(b_loc);
                        self.emit_local_set(mb_loc);
                        // sat_mul(ma_loc, mb_loc)
                        self.emit_local_get(ma_loc);
                        self.code.push(0x50); // i64.eqz
                        self.emit_local_get(mb_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(0);
                        self.code.push(0x05); // else
                        self.emit_local_get(ma_loc);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.emit_local_get(mb_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x71); // i32.and
                        self.emit_local_get(mb_loc);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.emit_local_get(ma_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x71); // i32.and
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                        self.emit_local_get(ma_loc);
                        self.emit_local_get(mb_loc);
                        self.code.push(0x7E); // i64.mul
                        self.emit_local_set(mp_loc);
                        self.emit_local_get(mp_loc);
                        self.emit_local_get(ma_loc);
                        self.code.push(0x7F); // i64.div_s
                        self.emit_local_get(mb_loc);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(ma_loc);
                        self.emit_local_get(mb_loc);
                        self.code.push(0x85); // i64.xor
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x05); // else
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x0B); // end sign if
                        self.code.push(0x05); // else
                        self.emit_local_get(mp_loc);
                        self.code.push(0x0B); // end ov if
                        self.code.push(0x0B); // end min-neg1 if
                        self.code.push(0x0B); // end zero if
                        self.emit_local_set(acc_loc);
                        self.code.push(0x0B); // end odd if
                                              // e = e >> 1
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x87); // i64.shr_s
                        self.emit_local_set(e_loc);
                        // if e > 0 { b = sat_mul(b, b) } (note: b*b >= 0 so overflow -> i64::MAX)
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(b_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(0);
                        self.code.push(0x05); // else
                        self.emit_local_get(b_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7E); // i64.mul
                        self.emit_local_set(mp_loc);
                        self.emit_local_get(mp_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7F); // i64.div_s (safe: b != 0 and b != -1 -> wait: if b == i64::MIN, mp = 0, 0 / i64::MIN = 0 != i64::MIN!)
                        self.emit_local_get(b_loc);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                        self.emit_local_get(mp_loc);
                        self.code.push(0x0B); // end ov if
                        self.code.push(0x0B); // end zero if
                        self.emit_local_set(b_loc);
                        self.code.push(0x0B); // end e>0 if
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block
                        self.emit_local_get(acc_loc);
                    }
                    (BuiltinOp::BitReplace, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let off_loc = self.alloc_local(WASM_I64);
                        let w_loc = self.alloc_local(WASM_I64);
                        let val_loc = self.alloc_local(WASM_I64);
                        let mask_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(off_loc);
                        self.emit_expr(&args[2])?;
                        self.emit_local_set(w_loc);
                        self.emit_expr(&args[3])?;
                        self.emit_local_set(val_loc);
                        // Guard off < 0 || off > 64 || w < 0 || w > 64
                        self.emit_local_get(off_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(off_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(w_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(w_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // Guard off + w > 64
                        self.emit_local_get(off_loc);
                        self.emit_local_get(w_loc);
                        self.code.push(0x7C); // i64.add
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // if w == 0 { x } else if w == 64 { val } else { (x & !(mask << off)) | ((val & mask) << off) }
                        self.emit_local_get(w_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(x_loc);
                        self.code.push(0x05); // else
                        self.emit_local_get(w_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(val_loc);
                        self.code.push(0x05); // else
                        self.emit_i64_const(1);
                        self.emit_local_get(w_loc);
                        self.code.push(0x86); // i64.shl
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(mask_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(mask_loc);
                        self.emit_local_get(off_loc);
                        self.code.push(0x86); // i64.shl
                        self.emit_i64_const(-1);
                        self.code.push(0x85); // i64.xor
                        self.code.push(0x83); // i64.and
                        self.emit_local_get(val_loc);
                        self.emit_local_get(mask_loc);
                        self.code.push(0x83); // i64.and
                        self.emit_local_get(off_loc);
                        self.code.push(0x86); // i64.shl
                        self.code.push(0x84); // i64.or
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::WrappingPow, TypeId::I64) => {
                        let b_loc = self.alloc_local(WASM_I64);
                        let e_loc = self.alloc_local(WASM_I64);
                        let acc_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(b_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(e_loc);
                        // Guard e < 0 -> unreachable
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(1);
                        self.emit_local_set(acc_loc);

                        self.code.push(0x02); // block (exit)
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x03); // loop
                        self.code.push(WASM_EMPTY);
                        // if e <= 0 { br 1 }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                        // if (e & 1) != 0 { acc = acc.wrapping_mul(b) }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x83); // i64.and
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(acc_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7E); // i64.mul
                        self.emit_local_set(acc_loc);
                        self.code.push(0x0B); // end
                                              // e = e >> 1
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x87); // i64.shr_s
                        self.emit_local_set(e_loc);
                        // if e > 0 { b = b.wrapping_mul(b) }
                        self.emit_local_get(e_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(b_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7E); // i64.mul
                        self.emit_local_set(b_loc);
                        self.code.push(0x0B); // end
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block
                        self.emit_local_get(acc_loc);
                    }
                    (BuiltinOp::SignExtend, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        let sh_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(64);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(sh_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(sh_loc);
                        self.code.push(0x86); // i64.shl
                        self.emit_local_get(sh_loc);
                        self.code.push(0x87); // i64.shr_s
                    }
                    (BuiltinOp::ZeroExtend, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        let sh_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(64);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(sh_loc);
                        self.emit_local_get(x_loc);
                        self.emit_local_get(sh_loc);
                        self.code.push(0x86); // i64.shl
                        self.emit_local_get(sh_loc);
                        self.code.push(0x88); // i64.shr_u
                    }
                    (BuiltinOp::GcdI64, TypeId::I64) => {
                        let u_loc = self.alloc_local(WASM_I64);
                        let v_loc = self.alloc_local(WASM_I64);
                        let r_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(u_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(v_loc);
                        // u = u.unsigned_abs()
                        self.emit_local_get(u_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_i64_const(0);
                        self.emit_local_get(u_loc);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(u_loc);
                        self.code.push(0x0B); // end
                                              // v = v.unsigned_abs()
                        self.emit_local_get(v_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.emit_i64_const(0);
                        self.emit_local_get(v_loc);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(v_loc);
                        self.code.push(0x0B); // end
                                              // Euclidean loop
                        self.code.push(0x02); // block (exit)
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x03); // loop
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(v_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                        self.emit_local_get(u_loc);
                        self.emit_local_get(v_loc);
                        self.code.push(0x82); // i64.rem_u
                        self.emit_local_set(r_loc);
                        self.emit_local_get(v_loc);
                        self.emit_local_set(u_loc);
                        self.emit_local_get(r_loc);
                        self.emit_local_set(v_loc);
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block
                                              // Trap if result == 2^63 (signed < 0)
                        self.emit_local_get(u_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_local_get(u_loc);
                    }
                    (BuiltinOp::LcmI64, TypeId::I64) => {
                        let u_orig = self.alloc_local(WASM_I64);
                        let v_orig = self.alloc_local(WASM_I64);
                        let u_loc = self.alloc_local(WASM_I64);
                        let v_loc = self.alloc_local(WASM_I64);
                        let r_loc = self.alloc_local(WASM_I64);
                        let q_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(u_orig);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(v_orig);
                        // if a == 0 || b == 0 { 0 } else { ... }
                        self.emit_local_get(u_orig);
                        self.code.push(0x50); // i64.eqz
                        self.emit_local_get(v_orig);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if -> i64
                        self.code.push(WASM_I64);
                        self.emit_i64_const(0);
                        self.code.push(0x05); // else
                                              // u_orig = u_orig.unsigned_abs()
                        self.emit_local_get(u_orig);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if void
                        self.code.push(WASM_EMPTY);
                        self.emit_i64_const(0);
                        self.emit_local_get(u_orig);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(u_orig);
                        self.code.push(0x0B); // end if
                                              // v_orig = v_orig.unsigned_abs()
                        self.emit_local_get(v_orig);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if void
                        self.code.push(WASM_EMPTY);
                        self.emit_i64_const(0);
                        self.emit_local_get(v_orig);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(v_orig);
                        self.code.push(0x0B); // end if
                                              // Euclidean loop: u_loc = u_orig; v_loc = v_orig
                        self.emit_local_get(u_orig);
                        self.emit_local_set(u_loc);
                        self.emit_local_get(v_orig);
                        self.emit_local_set(v_loc);
                        self.code.push(0x02); // block (exit)
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x03); // loop
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(v_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                        self.emit_local_get(u_loc);
                        self.emit_local_get(v_loc);
                        self.code.push(0x82); // i64.rem_u
                        self.emit_local_set(r_loc);
                        self.emit_local_get(v_loc);
                        self.emit_local_set(u_loc);
                        self.emit_local_get(r_loc);
                        self.emit_local_set(v_loc);
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block
                                              // q = u_orig /u g (where g = u_loc)
                        self.emit_local_get(u_orig);
                        self.emit_local_get(u_loc);
                        self.code.push(0x80); // i64.div_u
                        self.emit_local_set(q_loc);
                        // if q >u (i64::MAX /u v_orig) { unreachable }
                        self.emit_local_get(q_loc);
                        self.emit_i64_const(i64::MAX);
                        self.emit_local_get(v_orig);
                        self.code.push(0x80); // i64.div_u
                        self.code.push(0x56); // i64.gt_u
                        self.code.push(0x04); // if void
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end if
                                              // return q * v_orig
                        self.emit_local_get(q_loc);
                        self.emit_local_get(v_orig);
                        self.code.push(0x7E); // i64.mul
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::IsMultipleOf, TypeId::I64) => {
                        let a_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        // if b == 0 { a == 0 } else if b == -1 { true } else { (a % b) == 0 }
                        self.emit_local_get(b_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x04); // if -> i32
                        self.code.push(WASM_I32);
                        self.emit_local_get(a_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x05); // else
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if -> i32
                        self.code.push(WASM_I32);
                        self.code.push(0x41); // i32.const 1
                        self.code.push(0x01);
                        self.code.push(0x05); // else
                        self.emit_local_get(a_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x81); // i64.rem_s
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::Ilog10, TypeId::I64) => {
                        let n_loc = self.alloc_local(WASM_I64);
                        let k_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(n_loc);
                        // if x <= 0 { trap }
                        self.emit_local_get(n_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x04); // if void
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end if
                                              // k = 0; while n >= 10 { n = n / 10; k = k + 1; }
                        self.emit_i64_const(0);
                        self.emit_local_set(k_loc);
                        self.code.push(0x02); // block (exit)
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x03); // loop
                        self.code.push(WASM_EMPTY);
                        self.emit_local_get(n_loc);
                        self.emit_i64_const(10);
                        self.code.push(0x53); // i64.lt_s (exit if n < 10)
                        self.code.push(0x0D); // br_if 1
                        write_uleb128(&mut self.code, 1);
                        self.emit_local_get(n_loc);
                        self.emit_i64_const(10);
                        self.code.push(0x80); // i64.div_u
                        self.emit_local_set(n_loc);
                        self.emit_local_get(k_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x7C); // i64.add
                        self.emit_local_set(k_loc);
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block
                        self.emit_local_get(k_loc);
                    }
                    (BuiltinOp::Ilog2Ceil, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        // if x <= 0 { trap }
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x04); // if void
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end if
                                              // if x == 1 { 0 } else { 64 - clz(x - 1) }
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(0);
                        self.code.push(0x05); // else
                        self.emit_i64_const(64);
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x79); // i64.clz
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x0B); // end if
                    }
                    (BuiltinOp::MidpointCeil, TypeId::I64) => {
                        let a = self.alloc_local(WASM_I64);
                        let b = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b);
                        // (a | b) - ((a ^ b) >>_s 1)
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x84); // i64.or
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x85); // i64.xor
                        self.emit_i64_const(1);
                        self.code.push(0x87); // i64.shr_s
                        self.code.push(0x7D); // i64.sub
                    }
                    (BuiltinOp::BitParity, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.code.push(0x7B); // i64.popcnt
                        self.emit_i64_const(1);
                        self.code.push(0x83); // i64.and
                    }
                    (BuiltinOp::BitExtractSigned, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let start_loc = self.alloc_local(WASM_I64);
                        let width_loc = self.alloc_local(WASM_I64);
                        let sum_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(start_loc);
                        self.emit_expr(&args[2])?;
                        self.emit_local_set(width_loc);
                        // Guard start < 0 || start > 63 || width < 1 || width > 64
                        self.emit_local_get(start_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(start_loc);
                        self.emit_i64_const(63);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(width_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(width_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // Guard start + width > 64
                        self.emit_local_get(start_loc);
                        self.emit_local_get(width_loc);
                        self.code.push(0x7C); // i64.add
                        self.emit_local_set(sum_loc);
                        self.emit_local_get(sum_loc);
                        self.emit_i64_const(64);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // (x << (64 - (start + width))) >>_s (64 - width)
                        self.emit_local_get(x_loc);
                        self.emit_i64_const(64);
                        self.emit_local_get(sum_loc);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x86); // i64.shl
                        self.emit_i64_const(64);
                        self.emit_local_get(width_loc);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x87); // i64.shr_s
                    }
                    (BuiltinOp::IsPow2OrZero, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        // (x >= 0) && ((x & (x - 1)) == 0)
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x59); // i64.ge_s
                        self.emit_local_get(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x83); // i64.and
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x71); // i32.and
                    }
                    (BuiltinOp::CheckedMulAdd, TypeId::I64) => {
                        let a_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        let c_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        self.emit_expr(&args[2])?;
                        self.emit_local_set(c_loc);
                        self.emit_local_get(a_loc);
                        self.emit_local_get(b_loc);
                        self.emit_checked_i64_mul();
                        self.emit_local_get(c_loc);
                        self.emit_checked_i64_add();
                    }
                    (BuiltinOp::AlignUpPow2, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let align_loc = self.alloc_local(WASM_I64);
                        let mask_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(align_loc);
                        // mask = align - 1
                        self.emit_local_get(align_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(mask_loc);
                        // Guard x < 0 || align <= 0 || (align & mask) != 0
                        self.emit_local_get(x_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(align_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(align_loc);
                        self.emit_local_get(mask_loc);
                        self.code.push(0x83); // i64.and
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // checked (x + mask) & (mask ^ -1)
                        self.emit_local_get(x_loc);
                        self.emit_local_get(mask_loc);
                        self.emit_checked_i64_add();
                        self.emit_local_get(mask_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x85); // i64.xor
                        self.code.push(0x83); // i64.and
                    }
                    (BuiltinOp::AlignDownPow2, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let align_loc = self.alloc_local(WASM_I64);
                        let mask_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(align_loc);
                        // mask = align - 1
                        self.emit_local_get(align_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(mask_loc);
                        // Guard x < 0 || align <= 0 || (align & mask) != 0
                        self.emit_local_get(x_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(align_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x72); // i32.or
                        self.emit_local_get(align_loc);
                        self.emit_local_get(mask_loc);
                        self.code.push(0x83); // i64.and
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // x & (mask ^ -1)
                        self.emit_local_get(x_loc);
                        self.emit_local_get(mask_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x85); // i64.xor
                        self.code.push(0x83); // i64.and
                    }
                    (BuiltinOp::IsAlignedPow2, TypeId::I64) => {
                        let x_loc = self.alloc_local(WASM_I64);
                        let align_loc = self.alloc_local(WASM_I64);
                        let mask_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(align_loc);
                        // mask = align - 1
                        self.emit_local_get(align_loc);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(mask_loc);
                        // Guard align <= 0 || (align & mask) != 0
                        self.emit_local_get(align_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.emit_local_get(align_loc);
                        self.emit_local_get(mask_loc);
                        self.code.push(0x83); // i64.and
                        self.emit_i64_const(0);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // (x & mask) == 0
                        self.emit_local_get(x_loc);
                        self.emit_local_get(mask_loc);
                        self.code.push(0x83); // i64.and
                        self.code.push(0x50); // i64.eqz
                    }
                    (BuiltinOp::BitClearLsb, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_local_get(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x83); // i64.and
                    }
                    (BuiltinOp::BitIsolateLsb, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.emit_local_get(x);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x83); // i64.and
                    }
                    (BuiltinOp::BitTrailingMask, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_local_get(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x85); // i64.xor
                    }
                    (BuiltinOp::SaturatingAdd, TypeId::I64) => {
                        let a_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        // if b > 0 && a > i64::MAX - b { i64::MAX }
                        // else if b < 0 && a < i64::MIN - b { i64::MIN }
                        // else { a + b }
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.emit_local_get(a_loc);
                        self.emit_i64_const(i64::MAX);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x71); // i32.and
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(a_loc);
                        self.emit_i64_const(i64::MIN);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x71); // i32.and
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x05); // else
                        self.emit_local_get(a_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7C); // i64.add
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::SaturatingSub, TypeId::I64) => {
                        let a_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        // if b < 0 && a > i64::MAX + b { i64::MAX }
                        // else if b > 0 && a < i64::MIN + b { i64::MIN }
                        // else { a - b }
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.emit_local_get(a_loc);
                        self.emit_i64_const(i64::MAX);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7C); // i64.add
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x71); // i32.and
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.emit_local_get(a_loc);
                        self.emit_i64_const(i64::MIN);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7C); // i64.add
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x71); // i32.and
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x05); // else
                        self.emit_local_get(a_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::SaturatingMul, TypeId::I64) => {
                        let a_loc = self.alloc_local(WASM_I64);
                        let b_loc = self.alloc_local(WASM_I64);
                        let p_loc = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a_loc);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b_loc);
                        // if a == 0 || b == 0 { 0 }
                        self.emit_local_get(a_loc);
                        self.code.push(0x50); // i64.eqz
                        self.emit_local_get(b_loc);
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(0);
                        self.code.push(0x05); // else
                                              // if (a == i64::MIN && b == -1) || (b == i64::MIN && a == -1) { i64::MAX }
                        self.emit_local_get(a_loc);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x71); // i32.and
                        self.emit_local_get(b_loc);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.emit_local_get(a_loc);
                        self.emit_i64_const(-1);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x71); // i32.and
                        self.code.push(0x72); // i32.or
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                                              // p = a.wrapping_mul(b); if p / a != b { ((a ^ b) < 0) ? i64::MIN : i64::MAX } else { p }
                        self.emit_local_get(a_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x7E); // i64.mul
                        self.emit_local_set(p_loc);
                        self.emit_local_get(p_loc);
                        self.emit_local_get(a_loc);
                        self.code.push(0x7F); // i64.div_s (safe: a != 0 and not (i64::MIN, -1))
                        self.emit_local_get(b_loc);
                        self.code.push(0x52); // i64.ne
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(a_loc);
                        self.emit_local_get(b_loc);
                        self.code.push(0x85); // i64.xor
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x05); // else
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x0B); // end sign if
                        self.code.push(0x05); // else (no overflow)
                        self.emit_local_get(p_loc);
                        self.code.push(0x0B); // end overflow if
                        self.code.push(0x0B); // end min-neg1 if
                        self.code.push(0x0B); // end zero if
                    }
                    (BuiltinOp::WrappingAdd, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0x7C); // i64.add (exact two's-complement wrapping)
                    }
                    (BuiltinOp::WrappingSub, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0x7D); // i64.sub
                    }
                    (BuiltinOp::WrappingMul, TypeId::I64) => {
                        self.emit_expr(&args[0])?;
                        self.emit_expr(&args[1])?;
                        self.code.push(0x7E); // i64.mul
                    }
                    (BuiltinOp::Signum, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0xAD); // i64.extend_i32_u
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0xAD); // i64.extend_i32_u
                        self.code.push(0x7D); // i64.sub
                    }
                    (BuiltinOp::IsPowerOfTwo, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        // (x > 0) && ((x & (x - 1)) == 0)
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.emit_local_get(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x83); // i64.and
                        self.code.push(0x50); // i64.eqz
                        self.code.push(0x71); // i32.and
                    }
                    (BuiltinOp::Ilog2, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        // if x <= 0 { trap }
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x04); // if void
                        self.code.push(0x40);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(63);
                        self.emit_local_get(x);
                        self.code.push(0x79); // i64.clz
                        self.code.push(0x7D); // i64.sub
                    }
                    (BuiltinOp::NextPowerOfTwo, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        // if x > (1 << 62) { trap }
                        self.emit_local_get(x);
                        self.emit_i64_const(1i64 << 62);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if void
                        self.code.push(0x40);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                                              // if x <= 1 { 1 } else { 1 << (64 - clz(x - 1)) }
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(1);
                        self.code.push(0x05); // else
                        self.emit_i64_const(1);
                        self.emit_i64_const(64);
                        self.emit_local_get(x);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x79); // i64.clz
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x86); // i64.shl
                        self.code.push(0x0B); // end
                    }
                    (BuiltinOp::AbsDiff, TypeId::I64) => {
                        let a = self.alloc_local(WASM_I64);
                        let b = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b);
                        // if a >= b { checked_sub(a, b) } else { checked_sub(b, a) }
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x59); // i64.ge_s
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.emit_checked_i64_sub();
                        self.code.push(0x05); // else
                        self.emit_local_get(b);
                        self.emit_local_get(a);
                        self.emit_checked_i64_sub();
                        self.code.push(0x0B); // end
                    }
                    (BuiltinOp::SwapBytes, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_bit_swap_stage(x, 0x00FF_00FF_00FF_00FF_u64 as i64, 8);
                        self.emit_bit_swap_stage(x, 0x0000_FFFF_0000_FFFF_u64 as i64, 16);
                        self.emit_local_get(x);
                        self.emit_i64_const(32);
                        self.code.push(0x8A); // i64.rotr
                    }
                    (BuiltinOp::ReverseBits, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_bit_swap_stage(x, 0x5555_5555_5555_5555_u64 as i64, 1);
                        self.emit_bit_swap_stage(x, 0x3333_3333_3333_3333_u64 as i64, 2);
                        self.emit_bit_swap_stage(x, 0x0F0F_0F0F_0F0F_0F0F_u64 as i64, 4);
                        self.emit_bit_swap_stage(x, 0x00FF_00FF_00FF_00FF_u64 as i64, 8);
                        self.emit_bit_swap_stage(x, 0x0000_FFFF_0000_FFFF_u64 as i64, 16);
                        self.emit_local_get(x);
                        self.emit_i64_const(32);
                        self.code.push(0x8A); // i64.rotr
                    }
                    (BuiltinOp::Isqrt, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        let lo = self.alloc_local(WASM_I64);
                        let hi = self.alloc_local(WASM_I64);
                        let mid = self.alloc_local(WASM_I64);
                        let ans = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        // Trap on x < 0
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(0x40); // void
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_i64_const(0);
                        self.emit_local_set(lo);
                        self.emit_i64_const(0);
                        self.emit_local_set(ans);
                        self.emit_local_get(x);
                        self.emit_i64_const(3_037_000_499);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(x);
                        self.code.push(0x05); // else
                        self.emit_i64_const(3_037_000_499);
                        self.code.push(0x0B); // end
                        self.emit_local_set(hi);
                        // block { loop { br_if 1 (lo > hi); mid = (lo + hi) >> 1; ... } }
                        self.code.push(0x02); // block
                        self.code.push(0x40);
                        self.code.push(0x03); // loop
                        self.code.push(0x40);
                        self.emit_local_get(lo);
                        self.emit_local_get(hi);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x0D); // br_if 1
                        self.code.push(1);
                        self.emit_local_get(lo);
                        self.emit_local_get(hi);
                        self.code.push(0x7C); // i64.add
                        self.emit_i64_const(1);
                        self.code.push(0x88); // i64.shr_u
                        self.emit_local_set(mid);
                        self.emit_local_get(mid);
                        self.emit_local_get(mid);
                        self.code.push(0x7E); // i64.mul
                        self.emit_local_get(x);
                        self.code.push(0x57); // i64.le_s
                        self.code.push(0x04); // if
                        self.code.push(0x40);
                        self.emit_local_get(mid);
                        self.emit_local_set(ans);
                        self.emit_local_get(mid);
                        self.emit_i64_const(1);
                        self.code.push(0x7C); // i64.add
                        self.emit_local_set(lo);
                        self.code.push(0x05); // else
                        self.emit_local_get(mid);
                        self.emit_i64_const(1);
                        self.code.push(0x7D); // i64.sub
                        self.emit_local_set(hi);
                        self.code.push(0x0B); // end if
                        self.code.push(0x0C); // br 0
                        self.code.push(0);
                        self.code.push(0x0B); // end loop
                        self.code.push(0x0B); // end block
                        self.emit_local_get(ans);
                    }
                    (BuiltinOp::SaturatingAbs, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(0);
                        self.code.push(0x59); // i64.ge_s
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_local_get(x);
                        self.code.push(0x05); // else
                        self.emit_local_get(x);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                        self.emit_i64_const(0);
                        self.emit_local_get(x);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x0B); // end outer if
                    }
                    (BuiltinOp::SaturatingNeg, TypeId::I64) => {
                        let x = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(x);
                        self.emit_local_get(x);
                        self.emit_i64_const(i64::MIN);
                        self.code.push(0x51); // i64.eq
                        self.code.push(0x04); // if (result i64)
                        self.code.push(WASM_I64);
                        self.emit_i64_const(i64::MAX);
                        self.code.push(0x05); // else
                        self.emit_i64_const(0);
                        self.emit_local_get(x);
                        self.code.push(0x7D); // i64.sub
                        self.code.push(0x0B); // end
                    }
                    (BuiltinOp::Midpoint, TypeId::I64) => {
                        let a = self.alloc_local(WASM_I64);
                        let b = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b);
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x83); // i64.and
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x85); // i64.xor
                        self.emit_i64_const(1);
                        self.code.push(0x87); // i64.shr_s
                        self.code.push(0x7C); // i64.add
                    }
                    (BuiltinOp::DivEuclid | BuiltinOp::RemEuclid, TypeId::I64) => {
                        let a = self.alloc_local(WASM_I64);
                        let b = self.alloc_local(WASM_I64);
                        let q = self.alloc_local(WASM_I64);
                        let r = self.alloc_local(WASM_I64);
                        self.emit_expr(&args[0])?;
                        self.emit_local_set(a);
                        self.emit_expr(&args[1])?;
                        self.emit_local_set(b);
                        // i64.div_s traps on b == 0 and on i64::MIN / -1 per W3C spec
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x7F); // i64.div_s
                        self.emit_local_set(q);
                        self.emit_local_get(a);
                        self.emit_local_get(b);
                        self.code.push(0x81); // i64.rem_s
                        self.emit_local_set(r);

                        // if r < 0 { if b > 0 { adj_pos } else { adj_neg } } else { base }
                        self.emit_local_get(r);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_I64);
                        self.emit_local_get(b);
                        self.emit_i64_const(0);
                        self.code.push(0x55); // i64.gt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_I64);
                        if *op == BuiltinOp::DivEuclid {
                            self.emit_local_get(q);
                            self.emit_i64_const(1);
                            self.code.push(0x7D); // q - 1
                            self.code.push(0x05); // else
                            self.emit_local_get(q);
                            self.emit_i64_const(1);
                            self.code.push(0x7C); // q + 1
                        } else {
                            self.emit_local_get(r);
                            self.emit_local_get(b);
                            self.code.push(0x7C); // r + b
                            self.code.push(0x05); // else
                            self.emit_local_get(r);
                            self.emit_local_get(b);
                            self.code.push(0x7D); // r - b
                        }
                        self.code.push(0x0B); // end inner if
                        self.code.push(0x05); // else
                        if *op == BuiltinOp::DivEuclid {
                            self.emit_local_get(q);
                        } else {
                            self.emit_local_get(r);
                        }
                        self.code.push(0x0B); // end outer if
                    }
                    _ => {
                        return Err(WasmError::Unsupported(format!(
                            "builtin {:?} aún no soportado en nex-wasm",
                            op
                        )));
                    }
                }
            }
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                if is_aggregate_type(expr.ty) {
                    let tl = self.layouts.type_layout(expr.ty)?;
                    let res_ptr_loc = self.alloc_slot_ptr_local(tl.size, tl.align);
                    let tmp_src_loc = self.alloc_local(WASM_I32);
                    self.emit_expr(cond)?;
                    self.code.push(0x04); // if (void)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    self.emit_expr(then_expr)?;
                    self.emit_local_set(tmp_src_loc);
                    aggregates::emit_mem_copy(&mut self.code, res_ptr_loc, tmp_src_loc, tl.size);
                    self.code.push(0x05); // else
                    self.emit_expr(else_expr)?;
                    self.emit_local_set(tmp_src_loc);
                    aggregates::emit_mem_copy(&mut self.code, res_ptr_loc, tmp_src_loc, tl.size);
                    self.code.push(0x0B); // end
                    self.control_depth -= 1;
                    self.emit_local_get(res_ptr_loc);
                } else if expr.ty == TypeId::Unit {
                    self.emit_expr(cond)?;
                    self.code.push(0x04); // if (void)
                    self.code.push(WASM_EMPTY);
                    self.control_depth += 1;
                    self.emit_expr(then_expr)?;
                    self.code.push(0x05); // else
                    self.emit_expr(else_expr)?;
                    self.code.push(0x0B); // end
                    self.control_depth -= 1;
                } else {
                    let wt = wasm_val_type(expr.ty)?.ok_or_else(|| {
                        WasmError::Unsupported(
                            "expresión 'if' de tipo no soportado en nex-wasm".to_string(),
                        )
                    })?;
                    self.emit_expr(cond)?;
                    self.code.push(0x04); // if (result wt)
                    self.code.push(wt);
                    self.control_depth += 1;
                    self.emit_expr(then_expr)?;
                    self.code.push(0x05); // else
                    self.emit_expr(else_expr)?;
                    self.code.push(0x0B); // end
                    self.control_depth -= 1;
                }
            }
            HirExprKind::MatchExpr { scrutinee, arms } => {
                let sc_loc = if is_aggregate_type(scrutinee.ty) {
                    let loc = self.alloc_local(WASM_I32);
                    self.emit_expr(scrutinee)?;
                    self.emit_local_set(loc);
                    loc
                } else if scrutinee.ty == TypeId::Unit {
                    self.emit_expr(scrutinee)?;
                    0
                } else {
                    let sc_wt = wasm_val_type(scrutinee.ty)?.ok_or_else(|| {
                        WasmError::Unsupported(
                            "scrutinee de match no soportado en nex-wasm".to_string(),
                        )
                    })?;
                    let loc = self.alloc_local(sc_wt);
                    self.emit_expr(scrutinee)?;
                    self.emit_local_set(loc);
                    loc
                };
                let is_agg_res = is_aggregate_type(expr.ty);
                let agg_res = if is_agg_res {
                    let tl = self.layouts.type_layout(expr.ty)?;
                    let res_ptr_loc = self.alloc_slot_ptr_local(tl.size, tl.align);
                    let tmp_src_loc = self.alloc_local(WASM_I32);
                    Some((res_ptr_loc, tmp_src_loc, tl.size))
                } else {
                    None
                };
                let scalar_res_loc = if !is_agg_res && expr.ty != TypeId::Unit {
                    let wt = wasm_val_type(expr.ty)?.ok_or_else(|| {
                        WasmError::Unsupported(
                            "tipo de resultado de 'match' no soportado en nex-wasm".to_string(),
                        )
                    })?;
                    Some(self.alloc_local(wt))
                } else {
                    None
                };
                self.code.push(0x02); // outer block
                self.code.push(WASM_EMPTY);
                self.control_depth += 1;
                let mut hit_wildcard = false;
                for arm in arms {
                    let is_wild = matches!(arm.pattern, HirPattern::Wildcard);
                    if is_wild && arm.guard.is_none() {
                        self.emit_expr(&arm.body)?;
                        if let Some((res_ptr_loc, tmp_src_loc, size)) = agg_res {
                            self.emit_local_set(tmp_src_loc);
                            aggregates::emit_mem_copy(
                                &mut self.code,
                                res_ptr_loc,
                                tmp_src_loc,
                                size,
                            );
                        } else if let Some(res_loc) = scalar_res_loc {
                            self.emit_local_set(res_loc);
                        }
                        self.code.push(0x0C); // br 0
                        write_uleb128(&mut self.code, 0);
                        hit_wildcard = true;
                        break;
                    }
                    match (is_wild, &arm.guard) {
                        (true, Some(g)) => {
                            self.emit_expr(g)?;
                            self.code.push(0x04); // if
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(&arm.body)?;
                            if let Some((res_ptr_loc, tmp_src_loc, size)) = agg_res {
                                self.emit_local_set(tmp_src_loc);
                                aggregates::emit_mem_copy(
                                    &mut self.code,
                                    res_ptr_loc,
                                    tmp_src_loc,
                                    size,
                                );
                            } else if let Some(res_loc) = scalar_res_loc {
                                self.emit_local_set(res_loc);
                            }
                            self.code.push(0x0C); // br 1 (exit outer block)
                            write_uleb128(&mut self.code, 1);
                            self.code.push(0x0B); // end if
                            self.control_depth -= 1;
                        }
                        (false, None) => {
                            aggregates::emit_pattern_match(
                                self,
                                sc_loc,
                                &arm.pattern,
                                scrutinee.ty,
                            )?;
                            self.code.push(0x04); // if
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(&arm.body)?;
                            if let Some((res_ptr_loc, tmp_src_loc, size)) = agg_res {
                                self.emit_local_set(tmp_src_loc);
                                aggregates::emit_mem_copy(
                                    &mut self.code,
                                    res_ptr_loc,
                                    tmp_src_loc,
                                    size,
                                );
                            } else if let Some(res_loc) = scalar_res_loc {
                                self.emit_local_set(res_loc);
                            }
                            self.code.push(0x0C); // br 1 (exit outer block)
                            write_uleb128(&mut self.code, 1);
                            self.code.push(0x0B); // end if
                            self.control_depth -= 1;
                        }
                        (false, Some(g)) => {
                            aggregates::emit_pattern_match(
                                self,
                                sc_loc,
                                &arm.pattern,
                                scrutinee.ty,
                            )?;
                            self.code.push(0x04); // if pattern matched
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(g)?;
                            self.code.push(0x04); // if guard holds (lazy!)
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(&arm.body)?;
                            if let Some((res_ptr_loc, tmp_src_loc, size)) = agg_res {
                                self.emit_local_set(tmp_src_loc);
                                aggregates::emit_mem_copy(
                                    &mut self.code,
                                    res_ptr_loc,
                                    tmp_src_loc,
                                    size,
                                );
                            } else if let Some(res_loc) = scalar_res_loc {
                                self.emit_local_set(res_loc);
                            }
                            self.code.push(0x0C); // br 2 (exit outer block)
                            write_uleb128(&mut self.code, 2);
                            self.code.push(0x0B); // end guard if
                            self.control_depth -= 1;
                            self.code.push(0x0B); // end pattern if
                            self.control_depth -= 1;
                        }
                        (true, None) => unreachable!(),
                    }
                }
                if !hit_wildcard {
                    self.code.push(0x00); // unreachable
                }
                self.code.push(0x0B); // end outer block
                self.control_depth -= 1;
                if let Some((res_ptr_loc, _, _)) = agg_res {
                    self.emit_local_get(res_ptr_loc);
                } else if let Some(res_loc) = scalar_res_loc {
                    self.emit_local_get(res_loc);
                }
            }
            other => {
                return Err(WasmError::Unsupported(format!(
                    "expresión aún no soportada en nex-wasm: {other:?}"
                )));
            }
        }
        Ok(())
    }

    fn emit_local_get(&mut self, idx: u32) {
        self.code.push(0x20);
        write_uleb128(&mut self.code, u64::from(idx));
    }

    fn emit_local_set(&mut self, idx: u32) {
        self.code.push(0x21);
        write_uleb128(&mut self.code, u64::from(idx));
    }

    fn emit_i64_const(&mut self, v: i64) {
        self.code.push(0x42);
        write_sleb128_i64(&mut self.code, v);
    }

    fn emit_checked_i64_neg(&mut self) {
        // stack: [a]
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_i64_const(i64::MIN);
        self.code.push(0x51); // i64.eq
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
        self.emit_i64_const(0);
        self.emit_local_get(self.tmp_i64_a);
        self.code.push(0x7D); // i64.sub
    }

    fn emit_checked_i64_abs(&mut self) {
        // stack: [a]
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_i64_const(i64::MIN);
        self.code.push(0x51); // i64.eq
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
                              // if a < 0 { 0 - a } else { a }
        self.emit_i64_const(0);
        self.emit_local_get(self.tmp_i64_a);
        self.code.push(0x7D); // 0 - a
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_i64_const(0);
        self.code.push(0x53); // a < 0
        self.code.push(0x1B); // select
    }

    fn emit_bit_swap_stage(&mut self, loc: u32, mask: i64, shift: i64) {
        self.emit_local_get(loc);
        self.emit_i64_const(mask);
        self.code.push(0x83); // i64.and
        self.emit_i64_const(shift);
        self.code.push(0x86); // i64.shl
        self.emit_local_get(loc);
        self.emit_i64_const(shift);
        self.code.push(0x88); // i64.shr_u
        self.emit_i64_const(mask);
        self.code.push(0x83); // i64.and
        self.code.push(0x84); // i64.or
        self.emit_local_set(loc);
    }

    fn emit_checked_i64_add(&mut self) {
        // stack: [a, b] -> r = a + b; overflow iff ((r ^ a) & (r ^ b)) < 0
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7C); // i64.add
        self.emit_local_set(self.tmp_i64_r);

        self.emit_local_get(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_a);
        self.code.push(0x85); // xor
        self.emit_local_get(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x85); // xor
        self.code.push(0x83); // and
        self.emit_i64_const(0);
        self.code.push(0x53); // lt_s
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end

        self.emit_local_get(self.tmp_i64_r);
    }

    fn emit_checked_i64_sub(&mut self) {
        // stack: [a, b] -> r = a - b; overflow iff ((a ^ b) & (a ^ r)) < 0
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7D); // i64.sub
        self.emit_local_set(self.tmp_i64_r);

        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x85); // xor
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_r);
        self.code.push(0x85); // xor
        self.code.push(0x83); // and
        self.emit_i64_const(0);
        self.code.push(0x53); // lt_s
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end

        self.emit_local_get(self.tmp_i64_r);
    }

    fn emit_checked_i64_mul(&mut self) {
        // stack: [a, b] -> r = a * b; if b != 0 { if (a == MIN && b == -1) || (r / b != a) { trap } }
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7E); // i64.mul
        self.emit_local_set(self.tmp_i64_r);

        self.emit_local_get(self.tmp_i64_b);
        self.emit_i64_const(0);
        self.code.push(0x52); // b != 0
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);

        // Guard MIN * -1 before dividing
        self.emit_local_get(self.tmp_i64_a);
        self.emit_i64_const(i64::MIN);
        self.code.push(0x51); // a == MIN
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.emit_local_get(self.tmp_i64_b);
        self.emit_i64_const(-1);
        self.code.push(0x51); // b == -1
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
        self.code.push(0x0B); // end

        // Check (r / b) != a
        self.emit_local_get(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7F); // i64.div_s
        self.emit_local_get(self.tmp_i64_a);
        self.code.push(0x52); // i64.ne
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end

        self.code.push(0x0B); // end (b != 0)
        self.emit_local_get(self.tmp_i64_r);
    }

    fn emit_checked_i64_rem(&mut self) {
        // stack: [a, b] -> trap if a == MIN && b == -1 (Wasm traps on b == 0 natively)
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_i64_const(i64::MIN);
        self.code.push(0x51); // a == MIN
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.emit_local_get(self.tmp_i64_b);
        self.emit_i64_const(-1);
        self.code.push(0x51); // b == -1
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
        self.code.push(0x0B); // end

        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x81); // i64.rem_s
    }

    fn emit_f64_const(&mut self, val: f64) {
        self.code.push(0x44); // f64.const
        self.code.extend_from_slice(&val.to_le_bytes());
    }

    fn emit_checked_u64_add(&mut self) {
        // stack: [a, b] -> r = a + b; trap if r <_u a
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7C); // i64.add
        self.emit_local_set(self.tmp_i64_r);

        self.emit_local_get(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_a);
        self.code.push(0x54); // i64.lt_u
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end

        self.emit_local_get(self.tmp_i64_r);
    }

    fn emit_checked_u64_sub(&mut self) {
        // stack: [a, b] -> trap if a <_u b; a - b
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x54); // i64.lt_u
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end

        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7D); // i64.sub
    }

    fn emit_checked_u64_mul(&mut self) {
        // stack: [a, b] -> r = a * b; trap if b != 0 && (r /_u b) != a
        self.emit_local_set(self.tmp_i64_b);
        self.emit_local_set(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_a);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x7E); // i64.mul
        self.emit_local_set(self.tmp_i64_r);

        self.emit_local_get(self.tmp_i64_b);
        self.emit_i64_const(0);
        self.code.push(0x52); // i64.ne (b != 0)
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.emit_local_get(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_b);
        self.code.push(0x80); // i64.div_u
        self.emit_local_get(self.tmp_i64_a);
        self.code.push(0x52); // i64.ne
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
        self.code.push(0x0B); // end

        self.emit_local_get(self.tmp_i64_r);
    }

    fn emit_check_i64_in_bounds_and_wrap(&mut self, target: TypeId) -> Result<(), WasmError> {
        let Some((lo, hi)) = target.int_bounds() else {
            return Err(WasmError::Unsupported(format!(
                "tipo entero '{}' sin cotas",
                target.display_name()
            )));
        };
        // stack: [val_i64] -> [val_i32]
        self.emit_local_set(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_r);
        self.emit_i64_const(lo as i64);
        self.code.push(0x53); // i64.lt_s
        self.emit_local_get(self.tmp_i64_r);
        self.emit_i64_const(hi as i64);
        self.code.push(0x55); // i64.gt_s
        self.code.push(0x72); // i32.or
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
        self.emit_local_get(self.tmp_i64_r);
        self.code.push(0xA7); // i32.wrap_i64
        Ok(())
    }

    fn emit_check_u64_max_and_wrap(&mut self, target: TypeId) -> Result<(), WasmError> {
        let Some((_, hi)) = target.int_bounds() else {
            return Err(WasmError::Unsupported(format!(
                "tipo entero '{}' sin cotas",
                target.display_name()
            )));
        };
        // stack: [val_u64] -> [val_i32]
        self.emit_local_set(self.tmp_i64_r);
        self.emit_local_get(self.tmp_i64_r);
        self.emit_i64_const(hi as i64);
        self.code.push(0x56); // i64.gt_u
        self.code.push(0x04); // if
        self.code.push(WASM_EMPTY);
        self.code.push(0x00); // unreachable
        self.code.push(0x0B); // end
        self.emit_local_get(self.tmp_i64_r);
        self.code.push(0xA7); // i32.wrap_i64
        Ok(())
    }

    fn emit_checked_cast(&mut self, arg: &HirExpr, dst_ty: TypeId) -> Result<(), WasmError> {
        let src_ty = arg.ty;
        self.emit_expr(arg)?;
        if src_ty == dst_ty {
            return Ok(());
        }
        if dst_ty.is_float() {
            let is_f64 = dst_ty == TypeId::F64;
            return match src_ty {
                TypeId::F32 => {
                    self.code.push(0xBB); // f64.promote_f32
                    Ok(())
                }
                TypeId::F64 => {
                    self.code.push(0xB6); // f32.demote_f64
                    Ok(())
                }
                TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                    self.code.push(0xAC); // i64.extend_i32_s
                    self.code.push(if is_f64 { 0xB9 } else { 0xB4 }); // f64/f32.convert_i64_s
                    Ok(())
                }
                TypeId::U8 | TypeId::U16 | TypeId::U32 | TypeId::Bool => {
                    self.code.push(0xAD); // i64.extend_i32_u
                    self.code.push(if is_f64 { 0xBA } else { 0xB5 }); // f64/f32.convert_i64_u
                    Ok(())
                }
                TypeId::I64 => {
                    self.code.push(if is_f64 { 0xB9 } else { 0xB4 });
                    Ok(())
                }
                TypeId::U64 => {
                    self.code.push(if is_f64 { 0xBA } else { 0xB5 });
                    Ok(())
                }
                other => Err(WasmError::Unsupported(format!(
                    "conversión '{}' -> '{}' no soportada en nex-wasm",
                    other.display_name(),
                    dst_ty.display_name()
                ))),
            };
        }
        if src_ty.is_float() {
            if src_ty == TypeId::F32 {
                self.code.push(0xBB); // f64.promote_f32
            }
            let f_loc = self.alloc_local(WASM_F64);
            self.emit_local_set(f_loc);
            return match dst_ty {
                TypeId::I64 => {
                    self.emit_local_get(f_loc);
                    self.emit_f64_const(-9_223_372_036_854_775_808.0);
                    self.code.push(0x66); // f64.ge
                    self.emit_local_get(f_loc);
                    self.emit_f64_const(9_223_372_036_854_775_808.0);
                    self.code.push(0x63); // f64.lt
                    self.code.push(0x71); // i32.and
                    self.code.push(0x45); // i32.eqz
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.code.push(0x00); // unreachable
                    self.code.push(0x0B); // end
                    self.emit_local_get(f_loc);
                    self.code.push(0xB0); // i64.trunc_f64_s
                    Ok(())
                }
                TypeId::U64 => {
                    self.emit_local_get(f_loc);
                    self.emit_f64_const(0.0);
                    self.code.push(0x66); // f64.ge
                    self.emit_local_get(f_loc);
                    self.emit_f64_const(18_446_744_073_709_551_616.0);
                    self.code.push(0x63); // f64.lt
                    self.code.push(0x71); // i32.and
                    self.code.push(0x45); // i32.eqz
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.code.push(0x00); // unreachable
                    self.code.push(0x0B); // end
                    self.emit_local_get(f_loc);
                    self.code.push(0xB1); // i64.trunc_f64_u
                    Ok(())
                }
                _ => {
                    let Some((lo, hi)) = dst_ty.int_bounds() else {
                        return Err(WasmError::Unsupported(format!(
                            "conversión '{}' -> '{}' no soportada en nex-wasm",
                            src_ty.display_name(),
                            dst_ty.display_name()
                        )));
                    };
                    self.emit_local_get(f_loc);
                    self.emit_f64_const(lo as f64);
                    self.code.push(0x66); // f64.ge
                    self.emit_local_get(f_loc);
                    self.emit_f64_const(hi as f64);
                    self.code.push(0x65); // f64.le
                    self.code.push(0x71); // i32.and
                    self.code.push(0x45); // i32.eqz
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.code.push(0x00); // unreachable
                    self.code.push(0x0B); // end
                    self.emit_local_get(f_loc);
                    self.code.push(if dst_ty.is_unsigned_int() {
                        0xB1 // i64.trunc_f64_u
                    } else {
                        0xB0 // i64.trunc_f64_s
                    });
                    self.code.push(0xA7); // i32.wrap_i64
                    Ok(())
                }
            };
        }
        // Integer / bool -> integer
        match src_ty {
            TypeId::U64 => {
                if dst_ty == TypeId::I64 {
                    self.emit_local_set(self.tmp_i64_r);
                    self.emit_local_get(self.tmp_i64_r);
                    self.emit_i64_const(0);
                    self.code.push(0x53); // i64.lt_s (MSB set -> > i64::MAX)
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.code.push(0x00); // unreachable
                    self.code.push(0x0B); // end
                    self.emit_local_get(self.tmp_i64_r);
                    Ok(())
                } else {
                    self.emit_check_u64_max_and_wrap(dst_ty)
                }
            }
            TypeId::I64 => {
                if dst_ty == TypeId::U64 {
                    self.emit_local_set(self.tmp_i64_r);
                    self.emit_local_get(self.tmp_i64_r);
                    self.emit_i64_const(0);
                    self.code.push(0x53); // i64.lt_s
                    self.code.push(0x04); // if
                    self.code.push(WASM_EMPTY);
                    self.code.push(0x00); // unreachable
                    self.code.push(0x0B); // end
                    self.emit_local_get(self.tmp_i64_r);
                    Ok(())
                } else {
                    self.emit_check_i64_in_bounds_and_wrap(dst_ty)
                }
            }
            TypeId::Bool => {
                if matches!(dst_ty, TypeId::I64 | TypeId::U64) {
                    self.code.push(0xAD); // i64.extend_i32_u
                }
                Ok(())
            }
            ty if ty.is_int() => {
                let is_signed = ty.is_signed_int();
                self.code.push(if is_signed { 0xAC } else { 0xAD }); // i64.extend_i32_s / _u
                if dst_ty == TypeId::U64 {
                    if is_signed {
                        self.emit_local_set(self.tmp_i64_r);
                        self.emit_local_get(self.tmp_i64_r);
                        self.emit_i64_const(0);
                        self.code.push(0x53); // i64.lt_s
                        self.code.push(0x04); // if
                        self.code.push(WASM_EMPTY);
                        self.code.push(0x00); // unreachable
                        self.code.push(0x0B); // end
                        self.emit_local_get(self.tmp_i64_r);
                    }
                    Ok(())
                } else if dst_ty == TypeId::I64 {
                    Ok(())
                } else {
                    self.emit_check_i64_in_bounds_and_wrap(dst_ty)
                }
            }
            other => Err(WasmError::Unsupported(format!(
                "conversión '{}' -> '{}' no soportada en nex-wasm",
                other.display_name(),
                dst_ty.display_name()
            ))),
        }
    }

    fn emit_wrap_or_bits_cast(&mut self, arg: &HirExpr, dst_ty: TypeId) -> Result<(), WasmError> {
        let src_ty = arg.ty;
        self.emit_expr(arg)?;
        if matches!(dst_ty, TypeId::U64 | TypeId::I64) {
            return match src_ty {
                TypeId::U64 | TypeId::I64 => Ok(()),
                TypeId::F64 => {
                    self.code.push(0xBD); // i64.reinterpret_f64
                    Ok(())
                }
                TypeId::F32 => {
                    self.code.push(0xBC); // i32.reinterpret_f32
                    self.code.push(0xAD); // i64.extend_i32_u
                    Ok(())
                }
                TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                    self.code.push(0xAC); // i64.extend_i32_s
                    Ok(())
                }
                TypeId::U8 | TypeId::U16 | TypeId::U32 | TypeId::Bool => {
                    self.code.push(0xAD); // i64.extend_i32_u
                    Ok(())
                }
                other => Err(WasmError::Unsupported(format!(
                    "bitcast '{}' -> '{}' no soportado en nex-wasm",
                    other.display_name(),
                    dst_ty.display_name()
                ))),
            };
        }
        // dst_ty is U8 | U16 | U32 (canonical zero-extended in WASM_I32)
        match src_ty {
            TypeId::F32 | TypeId::F64 => {
                if src_ty == TypeId::F32 {
                    self.code.push(0xBB); // f64.promote_f32
                }
                let f_loc = self.alloc_local(WASM_F64);
                self.emit_local_set(f_loc);
                // Pure Wasm 1.0 MVP non-trapping saturating conversion to i64, then wrap & mask
                self.emit_local_get(f_loc);
                self.emit_local_get(f_loc);
                self.code.push(0x62); // f64.ne (NaN)
                self.code.push(0x04); // if (result i64)
                self.code.push(WASM_I64);
                self.emit_i64_const(0);
                self.code.push(0x05); // else
                self.emit_local_get(f_loc);
                self.emit_f64_const(-9_223_372_036_854_775_808.0);
                self.code.push(0x65); // f64.le
                self.code.push(0x04); // if (result i64)
                self.code.push(WASM_I64);
                self.emit_i64_const(i64::MIN);
                self.code.push(0x05); // else
                self.emit_local_get(f_loc);
                self.emit_f64_const(9_223_372_036_854_775_808.0);
                self.code.push(0x66); // f64.ge
                self.code.push(0x04); // if (result i64)
                self.code.push(WASM_I64);
                self.emit_i64_const(i64::MAX);
                self.code.push(0x05); // else
                self.emit_local_get(f_loc);
                self.code.push(0xB0); // i64.trunc_f64_s
                self.code.push(0x0B); // end ge
                self.code.push(0x0B); // end le
                self.code.push(0x0B); // end nan
                self.code.push(0xA7); // i32.wrap_i64
            }
            TypeId::U64 | TypeId::I64 => {
                self.code.push(0xA7); // i32.wrap_i64
            }
            ty if ty.is_int() || ty == TypeId::Bool => {}
            other => {
                return Err(WasmError::Unsupported(format!(
                    "wrap cast '{}' -> '{}' no soportado en nex-wasm",
                    other.display_name(),
                    dst_ty.display_name()
                )));
            }
        }
        match dst_ty {
            TypeId::U8 => {
                self.code.push(0x41); // i32.const 0xFF
                write_sleb128_i32(&mut self.code, 0xFF);
                self.code.push(0x71); // i32.and
            }
            TypeId::U16 => {
                self.code.push(0x41); // i32.const 0xFFFF
                write_sleb128_i32(&mut self.code, 0xFFFF);
                self.code.push(0x71); // i32.and
            }
            _ => {}
        }
        Ok(())
    }
}

fn compile_fn_body(
    func: &HirFn,
    fn_indices: &HashMap<FnId, u32>,
    layouts: &LayoutTable,
    proofs: &ProofAnnotations,
    heap: Option<HeapHelpers>,
    rodata: Option<&RodataPool>,
    simd128: bool,
) -> Result<(Vec<u8>, usize), WasmError> {
    let fn_uses_memory = aggregates::fn_needs_memory(func);
    let returns_agg = is_aggregate_type(func.return_type);
    let out_ptr_local = if returns_agg {
        Some(func.params.len() as u32)
    } else {
        None
    };
    let param_count = func.params.len() as u32 + u32::from(returns_agg);
    let extra_locals = vec![WASM_I64, WASM_I64, WASM_I64];

    let mut emitter = FnEmitter {
        fn_indices,
        layouts,
        current_fn_id: func.id,
        proofs,
        in_contract: false,
        elided_checks: 0,
        heap,
        rodata,
        simd128,
        locals: HashMap::new(),
        inout_scalar_ptrs: HashMap::new(),
        extra_locals,
        param_count,
        tmp_i64_a: param_count,
        tmp_i64_b: param_count + 1,
        tmp_i64_r: param_count + 2,
        saved_sp_local: None,
        out_ptr_local,
        frame_cursor: 0,
        slot_ptr_inits: Vec::new(),
        return_type: func.return_type,
        ensures: &func.ensures,
        result_local: None,
        code: Vec::new(),
        control_depth: 0,
        loop_stack: Vec::new(),
    };

    let fp_local = if fn_uses_memory {
        let saved_sp = emitter.alloc_local(WASM_I32);
        let fp = emitter.alloc_local(WASM_I32);
        emitter.saved_sp_local = Some(saved_sp);
        Some(fp)
    } else {
        None
    };

    let mut agg_param_copies: Vec<(u32, u32, u32)> = Vec::new();
    for (i, (sid, pty)) in func.params.iter().enumerate() {
        let is_inout = func.param_inouts.get(i).copied().unwrap_or(false);
        let param_idx = i as u32;
        if is_inout && !is_aggregate_type(*pty) {
            emitter.inout_scalar_ptrs.insert(*sid, (param_idx, *pty));
        } else if !is_inout && is_aggregate_type(*pty) {
            let tl = layouts.type_layout(*pty)?;
            let owned_ptr_loc = emitter.alloc_slot_ptr_local(tl.size, tl.align);
            emitter.locals.insert(*sid, owned_ptr_loc);
            agg_param_copies.push((param_idx, owned_ptr_loc, tl.size));
        } else {
            emitter.locals.insert(*sid, param_idx);
        }
    }

    if !func.ensures.is_empty() {
        if let Some(rsid) = func.result_symbol {
            if returns_agg {
                if let Some(out_ptr) = out_ptr_local {
                    emitter.locals.insert(rsid, out_ptr);
                }
            } else if let Some(wt) = wasm_val_type(func.return_type)? {
                let idx = emitter.alloc_local(wt);
                emitter.locals.insert(rsid, idx);
                emitter.result_local = Some(idx);
            }
        }
    }

    emitter.collect_locals(&func.body)?;
    emitter.in_contract = true;
    for req in &func.requires {
        emitter.emit_expr(req)?;
        emitter.code.push(0x45); // i32.eqz
        emitter.code.push(0x04); // if
        emitter.code.push(WASM_EMPTY);
        emitter.code.push(0x00); // unreachable
        emitter.code.push(0x0B); // end
    }
    emitter.in_contract = false;
    emitter.emit_stmts(&func.body)?;
    if func.return_type != TypeId::Unit {
        // Explicit trap if control ever falls off non-Unit function (sema guarantees return)
        emitter.code.push(0x00); // unreachable
    } else {
        emitter.emit_epilogue_restore();
    }
    emitter.code.push(0x0B); // end fn

    // Compress consecutive locals of the same type into Wasm local declaration groups
    let mut groups: Vec<(u32, u8)> = Vec::new();
    for &ty in &emitter.extra_locals {
        if let Some(last) = groups.last_mut() {
            if last.1 == ty {
                last.0 += 1;
                continue;
            }
        }
        groups.push((1, ty));
    }

    let mut body = Vec::new();
    write_uleb128(&mut body, groups.len() as u64);
    for (count, ty) in groups {
        write_uleb128(&mut body, u64::from(count));
        body.push(ty);
    }

    if let (Some(saved_sp), Some(fp)) = (emitter.saved_sp_local, fp_local) {
        let frame_size = aggregates::align_up(emitter.frame_cursor, 8);
        body.push(0x23); // global.get 0
        write_uleb128(&mut body, 0);
        body.push(0x21); // local.set saved_sp
        write_uleb128(&mut body, u64::from(saved_sp));
        if frame_size > 0 {
            let stack_guard = if heap.is_some() {
                frame_size.saturating_add(heap::WASM_STACK_FLOOR)
            } else {
                frame_size
            };
            // Shadow stack overflow guard: if saved_sp <_u stack_guard { unreachable }
            body.push(0x20); // local.get saved_sp
            write_uleb128(&mut body, u64::from(saved_sp));
            body.push(0x41); // i32.const stack_guard
            write_sleb128_i32(&mut body, stack_guard as i32);
            body.push(0x49); // i32.lt_u
            body.push(0x04); // if
            body.push(WASM_EMPTY);
            body.push(0x00); // unreachable
            body.push(0x0B); // end
                             // fp = saved_sp - frame_size; global 0 = fp
            body.push(0x20); // local.get saved_sp
            write_uleb128(&mut body, u64::from(saved_sp));
            body.push(0x41); // i32.const frame_size
            write_sleb128_i32(&mut body, frame_size as i32);
            body.push(0x6B); // i32.sub
            body.push(0x22); // local.tee fp
            write_uleb128(&mut body, u64::from(fp));
            body.push(0x24); // global.set 0
            write_uleb128(&mut body, 0);
        } else {
            body.push(0x20); // local.get saved_sp
            write_uleb128(&mut body, u64::from(saved_sp));
            body.push(0x21); // local.set fp
            write_uleb128(&mut body, u64::from(fp));
        }
        for (ptr_loc, off) in &emitter.slot_ptr_inits {
            body.push(0x20); // local.get fp
            write_uleb128(&mut body, u64::from(fp));
            if *off != 0 {
                body.push(0x41); // i32.const off
                write_sleb128_i32(&mut body, *off as i32);
                body.push(0x6A); // i32.add
            }
            body.push(0x21); // local.set ptr_loc
            write_uleb128(&mut body, u64::from(*ptr_loc));
        }
        for (param_idx, dst_ptr_loc, size) in &agg_param_copies {
            aggregates::emit_mem_copy(&mut body, *dst_ptr_loc, *param_idx, *size);
        }
    }

    body.extend_from_slice(&emitter.code);
    Ok((body, emitter.elided_checks))
}

fn write_section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
    out.push(id);
    write_uleb128(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    write_uleb128(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

fn write_uleb128(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let mut byte = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn write_sleb128_i32(out: &mut Vec<u8>, mut v: i32) {
    loop {
        let byte = (v as u8) & 0x7F;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        if done {
            out.push(byte);
            break;
        } else {
            out.push(byte | 0x80);
        }
    }
}

fn write_sleb128_i64(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let byte = (v as u8) & 0x7F;
        v >>= 7;
        let done = (v == 0 && (byte & 0x40) == 0) || (v == -1 && (byte & 0x40) != 0);
        if done {
            out.push(byte);
            break;
        } else {
            out.push(byte | 0x80);
        }
    }
}

#[cfg(test)]
mod tests;
