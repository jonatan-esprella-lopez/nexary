#![forbid(unsafe_code)]

//! `nex-wasm`: Emisor binario directo W3C WebAssembly 1.0 (`.wasm`) desde `MirProgram`,
//! sin `rustc` ni dependencias externas y 100% en Rust seguro (`#![forbid(unsafe_code)]`).
//!
//! Garantías semánticas preservadas:
//! - Aritmética `i64` checked con trap (`unreachable`) en overflow, división por cero y `i64::MIN / -1` / `% -1`.
//! - Flotante `f64` IEEE-754 binary64 bit-exacto (sin fast-math).
//! - Lógica cortocircuito (`&&`, `||`), control de flujo estructurado (`if`/`else`, `while`, `break`, `continue`),
//!   recursión y llamadas entre funciones exportadas.

use nex_mir::MirProgram;
use nex_sema::{
    BuiltinOp, EnumId, FnId, HirExpr, HirExprKind, HirFn, HirPattern, HirStmt, HirStmtKind,
    StructId, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, UnaryOp};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Instant;

const WASM_I32: u8 = 0x7F;
const WASM_I64: u8 = 0x7E;
const WASM_F64: u8 = 0x7C;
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
        TypeId::I64 => Ok("s64".to_string()),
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
    match ty {
        TypeId::I64 => Ok(Some(WASM_I64)),
        TypeId::F64 => Ok(Some(WASM_F64)),
        TypeId::Bool => Ok(Some(WASM_I32)),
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
    emit_wasm_bytes_subset(&funcs)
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
    emit_wasm_bytes_subset(&funcs)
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
        | HirExprKind::Try(operand) => collect_expr_callees(operand, out),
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

fn emit_wasm_bytes_subset(funcs: &[&HirFn]) -> Result<EmittedWasm, WasmError> {
    let t0 = Instant::now();
    if funcs.is_empty() {
        return Err(WasmError::NoExportableFunctions);
    }

    let mut fn_indices: HashMap<FnId, u32> = HashMap::new();
    let mut exported_functions = Vec::with_capacity(funcs.len());

    let mut type_sec = Vec::new();
    let mut func_sec = Vec::new();
    let mut export_sec = Vec::new();
    let mut code_sec = Vec::new();

    write_uleb128(&mut type_sec, funcs.len() as u64);
    write_uleb128(&mut func_sec, funcs.len() as u64);
    write_uleb128(&mut export_sec, funcs.len() as u64);
    write_uleb128(&mut code_sec, funcs.len() as u64);

    for (idx, func) in funcs.iter().enumerate() {
        if func.param_inouts.iter().any(|&b| b) {
            return Err(WasmError::Unsupported(format!(
                "parámetros 'inout' en '{}' aún no soportados en nex-wasm",
                func.name
            )));
        }
        let fidx = idx as u32;
        fn_indices.insert(func.id, fidx);
        exported_functions.push(func.name.clone());

        // Type entry: 0x60 <params> <results>
        type_sec.push(0x60);
        let mut param_types = Vec::with_capacity(func.params.len());
        for (_, pty) in &func.params {
            let Some(wt) = wasm_val_type(*pty)? else {
                return Err(WasmError::Unsupported(
                    "parámetro Unit no soportado en Wasm".to_string(),
                ));
            };
            param_types.push(wt);
        }
        write_uleb128(&mut type_sec, param_types.len() as u64);
        type_sec.extend_from_slice(&param_types);

        match wasm_val_type(func.return_type)? {
            Some(rt) => {
                write_uleb128(&mut type_sec, 1);
                type_sec.push(rt);
            }
            None => write_uleb128(&mut type_sec, 0),
        }

        // Function entry -> type index
        write_uleb128(&mut func_sec, u64::from(fidx));

        // Export entry -> (name, kind=0x00 func, func_idx)
        write_string(&mut export_sec, &func.name);
        export_sec.push(0x00);
        write_uleb128(&mut export_sec, u64::from(fidx));
    }

    for func in funcs {
        let body = compile_fn_body(func, &fn_indices)?;
        write_uleb128(&mut code_sec, body.len() as u64);
        code_sec.extend_from_slice(&body);
    }

    let mut wasm = Vec::new();
    // Magic + version 1
    wasm.extend_from_slice(&[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]);
    write_section(&mut wasm, 0x01, &type_sec);
    write_section(&mut wasm, 0x03, &func_sec);
    write_section(&mut wasm, 0x07, &export_sec);
    write_section(&mut wasm, 0x0A, &code_sec);

    Ok(EmittedWasm {
        bytes: wasm,
        exported_functions,
        compile_us: t0.elapsed().as_secs_f64() * 1_000_000.0,
    })
}

struct FnEmitter<'a> {
    fn_indices: &'a HashMap<FnId, u32>,
    locals: HashMap<SymbolId, u32>,
    extra_locals: Vec<u8>,
    param_count: u32,
    tmp_i64_a: u32,
    tmp_i64_b: u32,
    tmp_i64_r: u32,
    ensures: &'a [HirExpr],
    result_local: Option<u32>,
    code: Vec<u8>,
    control_depth: u32,
    loop_stack: Vec<(u32, u32)>,
}

impl<'a> FnEmitter<'a> {
    fn alloc_local(&mut self, wasm_ty: u8) -> u32 {
        let idx = self.param_count + self.extra_locals.len() as u32;
        self.extra_locals.push(wasm_ty);
        idx
    }

    fn collect_locals(&mut self, stmts: &[HirStmt]) -> Result<(), WasmError> {
        for stmt in stmts {
            match &stmt.kind {
                HirStmtKind::Let { symbol, ty, .. } => {
                    let Some(wt) = wasm_val_type(*ty)? else {
                        return Err(WasmError::Unsupported(
                            "variable local Unit no soportada".to_string(),
                        ));
                    };
                    let idx = self.alloc_local(wt);
                    self.locals.insert(*symbol, idx);
                }
                HirStmtKind::If {
                    then_stmts,
                    else_stmts,
                    ..
                } => {
                    self.collect_locals(then_stmts)?;
                    self.collect_locals(else_stmts)?;
                }
                HirStmtKind::While { body, .. } => {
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

    fn emit_stmts(&mut self, stmts: &[HirStmt]) -> Result<(), WasmError> {
        for stmt in stmts {
            match &stmt.kind {
                HirStmtKind::Let { symbol, expr, .. } | HirStmtKind::Assign { symbol, expr } => {
                    self.emit_expr(expr)?;
                    let Some(&idx) = self.locals.get(symbol) else {
                        return Err(WasmError::Unsupported(
                            "símbolo local no asignado".to_string(),
                        ));
                    };
                    self.code.push(0x21); // local.set
                    write_uleb128(&mut self.code, u64::from(idx));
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
                HirStmtKind::Match { scrutinee, arms }
                    if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) =>
                {
                    let sc_wt = if scrutinee.ty == TypeId::Bool {
                        WASM_I32
                    } else {
                        WASM_I64
                    };
                    let sc_loc = self.alloc_local(sc_wt);
                    self.emit_expr(scrutinee)?;
                    self.emit_local_set(sc_loc);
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
                                self.emit_pattern_cond(sc_loc, &arm.pattern, scrutinee.ty)?;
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
                                self.emit_pattern_cond(sc_loc, &arm.pattern, scrutinee.ty)?;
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
                    if let Some(e) = opt {
                        self.emit_expr(e)?;
                    }
                    if !self.ensures.is_empty() {
                        if let Some(rloc) = self.result_local {
                            self.emit_local_set(rloc);
                        }
                        for ens in self.ensures {
                            self.emit_expr(ens)?;
                            self.code.push(0x45); // i32.eqz
                            self.code.push(0x04); // if
                            self.code.push(WASM_EMPTY);
                            self.code.push(0x00); // unreachable
                            self.code.push(0x0B); // end
                        }
                        if let Some(rloc) = self.result_local {
                            self.emit_local_get(rloc);
                        }
                    }
                    self.code.push(0x0F); // return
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
                    self.emit_expr(left)?;
                    self.emit_expr(right)?;
                    match left.ty {
                        TypeId::I64 => self.code.push(0x52),  // i64.ne
                        TypeId::Bool => self.code.push(0x47), // i32.ne
                        TypeId::F64 => self.code.push(0x62),  // f64.ne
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
                other => {
                    return Err(WasmError::Unsupported(format!(
                        "sentencia aún no soportada en nex-wasm: {other:?}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn emit_expr(&mut self, expr: &HirExpr) -> Result<(), WasmError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                self.code.push(0x42); // i64.const
                write_sleb128_i64(&mut self.code, *v);
            }
            HirExprKind::FloatLit(bits) => {
                self.code.push(0x44); // f64.const
                self.code.extend_from_slice(&bits.to_le_bytes());
            }
            HirExprKind::BoolLit(b) => {
                self.code.push(0x41); // i32.const
                write_sleb128_i32(&mut self.code, if *b { 1 } else { 0 });
            }
            HirExprKind::Var(sid) => {
                let Some(&idx) = self.locals.get(sid) else {
                    return Err(WasmError::Unsupported(
                        "variable no encontrada en Wasm".to_string(),
                    ));
                };
                self.code.push(0x20); // local.get
                write_uleb128(&mut self.code, u64::from(idx));
            }
            HirExprKind::Unary { op, operand } => {
                self.emit_expr(operand)?;
                match (op, expr.ty) {
                    (UnaryOp::Neg, TypeId::I64) => self.emit_checked_i64_neg(),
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
                _ => {
                    self.emit_expr(left)?;
                    self.emit_expr(right)?;
                    match (left.ty, op) {
                        (TypeId::I64, BinaryOp::Add) => self.emit_checked_i64_add(),
                        (TypeId::I64, BinaryOp::Sub) => self.emit_checked_i64_sub(),
                        (TypeId::I64, BinaryOp::Mul) => self.emit_checked_i64_mul(),
                        // Wasm `i64.div_s` traps on div-by-zero and i64::MIN / -1 per W3C spec
                        (TypeId::I64, BinaryOp::Div) => self.code.push(0x7F),
                        (TypeId::I64, BinaryOp::Rem) => self.emit_checked_i64_rem(),
                        (TypeId::I64, BinaryOp::Eq) => self.code.push(0x51),
                        (TypeId::I64, BinaryOp::Ne) => self.code.push(0x52),
                        (TypeId::I64, BinaryOp::Lt) => self.code.push(0x53),
                        (TypeId::I64, BinaryOp::Gt) => self.code.push(0x55),
                        (TypeId::I64, BinaryOp::Le) => self.code.push(0x57),
                        (TypeId::I64, BinaryOp::Ge) => self.code.push(0x59),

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
                for a in args {
                    self.emit_expr(a)?;
                }
                let Some(&fidx) = self.fn_indices.get(callee) else {
                    return Err(WasmError::Unsupported(
                        "función destino desconocida".to_string(),
                    ));
                };
                self.code.push(0x10); // call
                write_uleb128(&mut self.code, u64::from(fidx));
            }
            HirExprKind::Builtin { op, args } => match (op, args[0].ty) {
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
            },
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let wt = wasm_val_type(expr.ty)?.ok_or_else(|| {
                    WasmError::Unsupported(
                        "expresión 'if' de tipo Unit no soportada en nex-wasm".to_string(),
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
            HirExprKind::MatchExpr { scrutinee, arms }
                if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) =>
            {
                let wt = wasm_val_type(expr.ty)?.ok_or_else(|| {
                    WasmError::Unsupported(
                        "expresión 'match' de tipo Unit no soportada en nex-wasm".to_string(),
                    )
                })?;
                let sc_wt = if scrutinee.ty == TypeId::Bool {
                    WASM_I32
                } else {
                    WASM_I64
                };
                let sc_loc = self.alloc_local(sc_wt);
                let res_loc = self.alloc_local(wt);
                self.emit_expr(scrutinee)?;
                self.emit_local_set(sc_loc);
                self.code.push(0x02); // outer block
                self.code.push(WASM_EMPTY);
                self.control_depth += 1;
                let mut hit_wildcard = false;
                for arm in arms {
                    let is_wild = matches!(arm.pattern, HirPattern::Wildcard);
                    if is_wild && arm.guard.is_none() {
                        self.emit_expr(&arm.body)?;
                        self.emit_local_set(res_loc);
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
                            self.emit_local_set(res_loc);
                            self.code.push(0x0C); // br 1 (exit outer block)
                            write_uleb128(&mut self.code, 1);
                            self.code.push(0x0B); // end if
                            self.control_depth -= 1;
                        }
                        (false, None) => {
                            self.emit_pattern_cond(sc_loc, &arm.pattern, scrutinee.ty)?;
                            self.code.push(0x04); // if
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(&arm.body)?;
                            self.emit_local_set(res_loc);
                            self.code.push(0x0C); // br 1 (exit outer block)
                            write_uleb128(&mut self.code, 1);
                            self.code.push(0x0B); // end if
                            self.control_depth -= 1;
                        }
                        (false, Some(g)) => {
                            self.emit_pattern_cond(sc_loc, &arm.pattern, scrutinee.ty)?;
                            self.code.push(0x04); // if pattern matched
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(g)?;
                            self.code.push(0x04); // if guard holds (lazy!)
                            self.code.push(WASM_EMPTY);
                            self.control_depth += 1;
                            self.emit_expr(&arm.body)?;
                            self.emit_local_set(res_loc);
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
                self.emit_local_get(res_loc);
            }
            other => {
                return Err(WasmError::Unsupported(format!(
                    "expresión aún no soportada en nex-wasm: {other:?}"
                )));
            }
        }
        Ok(())
    }

    fn emit_pattern_cond(
        &mut self,
        sc_loc: u32,
        pat: &HirPattern,
        sc_ty: TypeId,
    ) -> Result<(), WasmError> {
        match pat {
            HirPattern::Bool(true) if sc_ty == TypeId::Bool => {
                self.emit_local_get(sc_loc);
                Ok(())
            }
            HirPattern::Bool(false) if sc_ty == TypeId::Bool => {
                self.emit_local_get(sc_loc);
                self.code.push(0x45); // i32.eqz
                Ok(())
            }
            HirPattern::Int(k) if sc_ty == TypeId::I64 => {
                self.emit_local_get(sc_loc);
                self.emit_i64_const(*k);
                self.code.push(0x51); // i64.eq
                Ok(())
            }
            HirPattern::IntRange(lo, hi) if sc_ty == TypeId::I64 => {
                self.emit_local_get(sc_loc);
                self.emit_i64_const(*lo);
                self.code.push(0x59); // i64.ge_s
                self.emit_local_get(sc_loc);
                self.emit_i64_const(*hi);
                self.code.push(0x57); // i64.le_s
                self.code.push(0x71); // i32.and
                Ok(())
            }
            HirPattern::Or(alts) => {
                self.code.push(0x41); // i32.const 0
                self.code.push(0x00);
                for alt in alts {
                    self.emit_pattern_cond(sc_loc, alt, sc_ty)?;
                    self.code.push(0x72); // i32.or
                }
                Ok(())
            }
            HirPattern::Wildcard => {
                self.code.push(0x41); // i32.const 1
                self.code.push(0x01);
                Ok(())
            }
            _ => Err(WasmError::Unsupported(
                "patrón match no soportado en nex-wasm".to_string(),
            )),
        }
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
}

fn compile_fn_body(func: &HirFn, fn_indices: &HashMap<FnId, u32>) -> Result<Vec<u8>, WasmError> {
    let mut locals = HashMap::new();
    for (i, (sid, _)) in func.params.iter().enumerate() {
        locals.insert(*sid, i as u32);
    }
    let param_count = func.params.len() as u32;
    let mut extra_locals = vec![WASM_I64, WASM_I64, WASM_I64];
    let mut result_local = None;
    if !func.ensures.is_empty() {
        if let Some(rsid) = func.result_symbol {
            if let Some(wt) = wasm_val_type(func.return_type)? {
                let idx = param_count + extra_locals.len() as u32;
                extra_locals.push(wt);
                locals.insert(rsid, idx);
                result_local = Some(idx);
            }
        }
    }
    let mut emitter = FnEmitter {
        fn_indices,
        locals,
        extra_locals,
        param_count,
        tmp_i64_a: param_count,
        tmp_i64_b: param_count + 1,
        tmp_i64_r: param_count + 2,
        ensures: &func.ensures,
        result_local,
        code: Vec::new(),
        control_depth: 0,
        loop_stack: Vec::new(),
    };
    emitter.collect_locals(&func.body)?;
    for req in &func.requires {
        emitter.emit_expr(req)?;
        emitter.code.push(0x45); // i32.eqz
        emitter.code.push(0x04); // if
        emitter.code.push(WASM_EMPTY);
        emitter.code.push(0x00); // unreachable
        emitter.code.push(0x0B); // end
    }
    emitter.emit_stmts(&func.body)?;
    if func.return_type != TypeId::Unit {
        // Explicit trap if control ever falls off non-Unit function (sema guarantees return)
        emitter.code.push(0x00); // unreachable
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
    body.extend_from_slice(&emitter.code);
    Ok(body)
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
mod tests {
    use super::*;
    use nex_mir::lower_and_check;
    use nex_sema::analyze;
    use nex_syntax::parse;
    use wasmi::{Engine, Linker, Module, Store};

    #[test]
    fn emits_and_executes_valid_wasm_with_loops_recursion_f64_and_traps() {
        let src = r#"
fn fib(n: i64) -> i64 {
    if n <= 1 {
        return n;
    }
    return fib(n - 1) + fib(n - 2);
}

fn sum_even_up_to(n: i64) -> i64 {
    let mut i = 0;
    let mut acc = 0;
    while i <= n {
        i += 1;
        if i % 2 != 0 {
            continue;
        }
        if i > n {
            break;
        }
        acc += i;
    }
    return acc;
}

fn safe_add(a: i64, b: i64) -> i64 {
    return a + b;
}

fn scale_f64(x: f64, k: f64) -> f64 {
    return max(abs(x * k), 1.5);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        assert_eq!(&emitted.bytes[..8], &[0, b'a', b's', b'm', 1, 0, 0, 0]);
        assert_eq!(emitted.exported_functions.len(), 4);

        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fib = instance
            .get_typed_func::<i64, i64>(&store, "fib")
            .expect("fib");
        assert_eq!(fib.call(&mut store, 10).expect("fib(10)"), 55);

        let sum_even = instance
            .get_typed_func::<i64, i64>(&store, "sum_even_up_to")
            .expect("sum_even");
        assert_eq!(sum_even.call(&mut store, 10).expect("sum_even(10)"), 30);

        let safe_add = instance
            .get_typed_func::<(i64, i64), i64>(&store, "safe_add")
            .expect("safe_add");
        assert_eq!(safe_add.call(&mut store, (20, 22)).expect("add"), 42);
        // Overflow must trap deterministically!
        assert!(safe_add.call(&mut store, (i64::MAX, 1)).is_err());

        let scale = instance
            .get_typed_func::<(f64, f64), f64>(&store, "scale_f64")
            .expect("scale_f64");
        assert_eq!(
            scale
                .call(&mut store, (-2.5, 3.0))
                .expect("scale")
                .to_bits(),
            7.5_f64.to_bits()
        );
        assert_eq!(
            scale
                .call(&mut store, (0.2, 1.0))
                .expect("scale min")
                .to_bits(),
            1.5_f64.to_bits()
        );
    }

    #[test]
    fn wasm_enforces_requires_and_ensures_contracts() {
        let src = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn buggy_post(x: i64) -> i64
    ensures(result > x)
{
    return x;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let withdraw = instance
            .get_typed_func::<(i64, i64), i64>(&store, "withdraw")
            .expect("withdraw");
        assert_eq!(withdraw.call(&mut store, (500, 125)).expect("valid"), 375);
        assert!(
            withdraw.call(&mut store, (100, 150)).is_err(),
            "requires violation must trap in Wasm"
        );

        let buggy = instance
            .get_typed_func::<i64, i64>(&store, "buggy_post")
            .expect("buggy_post");
        assert!(
            buggy.call(&mut store, 10).is_err(),
            "ensures violation must trap in Wasm"
        );
    }

    #[test]
    fn emits_wasi02_wit_with_records_variants_and_contracts() {
        let src = r#"
struct MetricPoint {
    label: String,
    value: f64,
}

enum Status {
    Healthy,
    Degraded,
}

enum Maybe<T> {
    Just(T),
    Nothing,
}

fn summarize(pt: MetricPoint, st: Status, extra: Maybe<i64>, raw: Bytes) -> Result<String, String>
    requires(len(raw) >= 0)
{
    match st {
        Status::Healthy => {
            match extra {
                Maybe::Just(v) => { return Ok(pt.label + ":" + to_string(v)); }
                Maybe::Nothing => { return Ok(pt.label); }
            }
        }
        Status::Degraded => {
            return Err("degraded");
        }
    }
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wit_interface(&mir, "telemetry_pkg", "metrics_api").expect("emit wit");
        assert_eq!(emitted.package, "nexary:telemetry-pkg@0.1.0");
        assert!(emitted.wit.contains("package nexary:telemetry-pkg@0.1.0;"));
        assert!(emitted.wit.contains("interface metrics-api {"));
        assert!(emitted.wit.contains("record metric-point {"));
        assert!(emitted.wit.contains("enum status {"));
        assert!(emitted.wit.contains("variant maybe {"));
        assert!(emitted.wit.contains("just(s64),"));
        assert!(emitted
            .wit
            .contains("/// effects: [], requires: 1, ensures: 0"));
        assert!(emitted.wit.contains(
            "summarize: func(pt: metric-point, st: status, extra: maybe, raw: list<u8>) -> result<string, string>;"
        ));
        assert!(emitted
            .wit
            .contains("world telemetry-pkg-world {\n    export metrics-api;\n}"));
    }

    #[test]
    fn wasm_executes_ieee754_f64_math_builtins_bit_exact() {
        let src = r#"
fn math_pack(x: f64) -> f64 {
    return sqrt(abs_f64(x) + 1.0) + floor(x) + ceil(x) + trunc(x) + round(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");
        let f = instance
            .get_typed_func::<f64, f64>(&store, "math_pack")
            .expect("math_pack");

        for &x in &[-3.5_f64, -2.5, -0.25, 0.0, 2.5, 3.5, 8.0] {
            let expected =
                (x.abs() + 1.0).sqrt() + x.floor() + x.ceil() + x.trunc() + x.round_ties_even();
            let got = f.call(&mut store, x).expect("call math_pack");
            assert_eq!(got.to_bits(), expected.to_bits(), "mismatch for x={x}");
        }
    }

    #[test]
    fn wasm_executes_for_range_continue_break_and_checked_casts() {
        let src = r#"
fn sum_odd_range(n: i64) -> i64 {
    let mut acc = 0;
    for i in 0..n {
        if i % 2 == 0 {
            continue;
        }
        if i >= 15 {
            break;
        }
        acc += i;
    }
    return acc;
}

fn scaled_int(n: i64) -> i64 {
    return f64_to_i64(i64_to_f64(n) * 1.5);
}

fn raw_cast(x: f64) -> i64 {
    return f64_to_i64(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let sum_odd = instance
            .get_typed_func::<i64, i64>(&store, "sum_odd_range")
            .expect("sum_odd_range");
        assert_eq!(sum_odd.call(&mut store, 20).expect("sum_odd(20)"), 49);
        assert_eq!(sum_odd.call(&mut store, 0).expect("empty"), 0);
        assert_eq!(sum_odd.call(&mut store, -3).expect("neg"), 0);

        let scaled = instance
            .get_typed_func::<i64, i64>(&store, "scaled_int")
            .expect("scaled_int");
        assert_eq!(scaled.call(&mut store, 10).expect("scaled(10)"), 15);
        assert_eq!(scaled.call(&mut store, -7).expect("scaled(-7)"), -10);

        let raw_cast = instance
            .get_typed_func::<f64, i64>(&store, "raw_cast")
            .expect("raw_cast");
        assert_eq!(raw_cast.call(&mut store, -42.9).expect("-42.9"), -42);
        assert!(raw_cast.call(&mut store, f64::NAN).is_err());
        assert!(raw_cast.call(&mut store, f64::INFINITY).is_err());
        assert!(raw_cast.call(&mut store, 1.0e20).is_err());
    }

    #[test]
    fn wasm_executes_inclusive_range_bit_not_and_checked_pow() {
        let src = r#"
fn sum_inclusive(n: i64) -> i64 {
    let mut s = 0;
    for i in 1..=n {
        if i == 3 {
            continue;
        }
        s += i;
    }
    return s;
}

fn max_bound_tick(hi: i64) -> i64 {
    let mut c = 0;
    for i in hi..=hi {
        c += 1;
    }
    return c;
}

fn mask_inv(x: i64) -> i64 {
    return bit_not(x);
}

fn pow_checked(base: i64, exp: i64) -> i64 {
    return pow_i64(base, exp);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let sum_inc = instance
            .get_typed_func::<i64, i64>(&store, "sum_inclusive")
            .expect("sum_inclusive");
        assert_eq!(sum_inc.call(&mut store, 5).expect("sum(5)"), 12);
        assert_eq!(sum_inc.call(&mut store, 0).expect("sum(0)"), 0);

        let max_tick = instance
            .get_typed_func::<i64, i64>(&store, "max_bound_tick")
            .expect("max_bound_tick");
        assert_eq!(
            max_tick
                .call(&mut store, i64::MAX)
                .expect("i64::MAX..=i64::MAX"),
            1
        );

        let mask_inv = instance
            .get_typed_func::<i64, i64>(&store, "mask_inv")
            .expect("mask_inv");
        assert_eq!(mask_inv.call(&mut store, 0).expect("bit_not(0)"), -1);
        assert_eq!(mask_inv.call(&mut store, 42).expect("bit_not(42)"), !42);

        let pow_fn = instance
            .get_typed_func::<(i64, i64), i64>(&store, "pow_checked")
            .expect("pow_checked");
        assert_eq!(pow_fn.call(&mut store, (2, 10)).expect("2^10"), 1024);
        assert_eq!(pow_fn.call(&mut store, (0, 0)).expect("0^0"), 1);
        assert_eq!(pow_fn.call(&mut store, (2, 62)).expect("2^62"), 1i64 << 62);
        assert_eq!(
            pow_fn.call(&mut store, (-2, 63)).expect("(-2)^63"),
            i64::MIN
        );
        assert!(pow_fn.call(&mut store, (2, 63)).is_err());
        assert!(pow_fn.call(&mut store, (3, -1)).is_err());
    }

    #[test]
    fn wasm_executes_if_expr_short_circuit_and_clamp() {
        let src = r#"
fn safe_div_or(a: i64, b: i64) -> i64 {
    return if b != 0 { a / b } else { -1 };
}

fn clamp_i64_demo(x: i64, lo: i64, hi: i64) -> i64 {
    return clamp(x, lo, hi);
}

fn classify_f64(x: f64) -> f64 {
    return clamp(if x < 0.0 { -x } else { x * 2.0 }, 1.0, 10.0);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let safe_div = instance
            .get_typed_func::<(i64, i64), i64>(&store, "safe_div_or")
            .expect("safe_div_or");
        assert_eq!(safe_div.call(&mut store, (42, 0)).expect("div0"), -1);
        assert_eq!(safe_div.call(&mut store, (42, 6)).expect("div6"), 7);

        let clamp_i = instance
            .get_typed_func::<(i64, i64, i64), i64>(&store, "clamp_i64_demo")
            .expect("clamp_i64_demo");
        assert_eq!(clamp_i.call(&mut store, (150, 0, 100)).expect("hi"), 100);
        assert_eq!(clamp_i.call(&mut store, (-5, 0, 100)).expect("lo"), 0);
        assert_eq!(clamp_i.call(&mut store, (50, 0, 100)).expect("mid"), 50);
        assert!(clamp_i.call(&mut store, (50, 100, 0)).is_err());

        let clf = instance
            .get_typed_func::<f64, f64>(&store, "classify_f64")
            .expect("classify_f64");
        assert_eq!(clf.call(&mut store, -0.5).expect("-0.5"), 1.0);
        assert_eq!(clf.call(&mut store, -3.5).expect("-3.5"), 3.5);
        assert_eq!(clf.call(&mut store, 8.0).expect("8.0"), 10.0);
    }

    #[test]
    fn wasm_executes_match_expr_and_hardware_bit_counts() {
        let src = r#"
fn bit_metrics(x: i64) -> i64 {
    return count_ones(x) * 10000 + leading_zeros(x) * 100 + trailing_zeros(x);
}

fn bool_match_score(flag: bool, x: i64) -> i64 {
    return match flag {
        true => x * 3,
        false => x + 7,
    };
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let bm = instance
            .get_typed_func::<i64, i64>(&store, "bit_metrics")
            .expect("bit_metrics");
        for &v in &[0i64, 1, -1, 8, 255, i64::MIN, i64::MAX, 0x0F0F_F0F0] {
            let expected = (v.count_ones() as i64) * 10000
                + (v.leading_zeros() as i64) * 100
                + (v.trailing_zeros() as i64);
            assert_eq!(bm.call(&mut store, v).expect("call"), expected);
        }

        let bmatch = instance
            .get_typed_func::<(i32, i64), i64>(&store, "bool_match_score")
            .expect("bool_match_score");
        assert_eq!(bmatch.call(&mut store, (1, 10)).expect("true"), 30);
        assert_eq!(bmatch.call(&mut store, (0, 10)).expect("false"), 17);
    }

    #[test]
    fn wasm_executes_i64_match_and_bit_rotations() {
        let src = r#"
fn http_bucket(code: i64) -> i64 {
    return match code {
        -1 => 999,
        200 => 1,
        404 => 2,
        500 => 3,
        _ => 0,
    };
}

fn stmt_dispatch(code: i64) -> i64 {
    let mut out = 0;
    match code {
        0 => { out = 10; }
        -5 => { out = 50; }
        _ => { out = code * 2; }
    }
    return out;
}

fn rot_left_val(x: i64, n: i64) -> i64 {
    return rotate_left(x, n);
}

fn rot_right_val(x: i64, n: i64) -> i64 {
    return rotate_right(x, n);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let hb = instance
            .get_typed_func::<i64, i64>(&store, "http_bucket")
            .expect("http_bucket");
        assert_eq!(hb.call(&mut store, -1).expect("-1"), 999);
        assert_eq!(hb.call(&mut store, 200).expect("200"), 1);
        assert_eq!(hb.call(&mut store, 404).expect("404"), 2);
        assert_eq!(hb.call(&mut store, 500).expect("500"), 3);
        assert_eq!(hb.call(&mut store, 301).expect("301"), 0);

        let sd = instance
            .get_typed_func::<i64, i64>(&store, "stmt_dispatch")
            .expect("stmt_dispatch");
        assert_eq!(sd.call(&mut store, 0).expect("0"), 10);
        assert_eq!(sd.call(&mut store, -5).expect("-5"), 50);
        assert_eq!(sd.call(&mut store, 7).expect("7"), 14);

        let rl = instance
            .get_typed_func::<(i64, i64), i64>(&store, "rot_left_val")
            .expect("rot_left_val");
        let rr = instance
            .get_typed_func::<(i64, i64), i64>(&store, "rot_right_val")
            .expect("rot_right_val");
        for &v in &[0i64, 1, -1, i64::MIN, i64::MAX, 0x0123_4567_89AB_CDEF] {
            for &n in &[0i64, 1, 7, 13, 32, 63] {
                let l = rl.call(&mut store, (v, n)).expect("rotl");
                assert_eq!(l, (v as u64).rotate_left(n as u32) as i64);
                assert_eq!(rr.call(&mut store, (l, n)).expect("rotr"), v);
            }
        }
        assert!(rl.call(&mut store, (1, -1)).is_err());
        assert!(rr.call(&mut store, (1, 64)).is_err());
    }

    #[test]
    fn wasm_executes_match_ranges_or_patterns_and_saturating_math() {
        let src = r#"
fn http_class(code: i64) -> i64 {
    return match code {
        -10..=-1 => -1,
        200..=299 | 304 => 2,
        400 | 401 | 403..=404 => 4,
        500..=599 => 5,
        _ => 0,
    };
}

fn sat_add(a: i64, b: i64) -> i64 { return saturating_add(a, b); }
fn sat_sub(a: i64, b: i64) -> i64 { return saturating_sub(a, b); }
fn sat_mul(a: i64, b: i64) -> i64 { return saturating_mul(a, b); }
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let hc = instance
            .get_typed_func::<i64, i64>(&store, "http_class")
            .expect("http_class");
        assert_eq!(hc.call(&mut store, -5).expect("-5"), -1);
        assert_eq!(hc.call(&mut store, 204).expect("204"), 2);
        assert_eq!(hc.call(&mut store, 304).expect("304"), 2);
        assert_eq!(hc.call(&mut store, 403).expect("403"), 4);
        assert_eq!(hc.call(&mut store, 503).expect("503"), 5);
        assert_eq!(hc.call(&mut store, 302).expect("302"), 0);

        let sa = instance
            .get_typed_func::<(i64, i64), i64>(&store, "sat_add")
            .expect("sat_add");
        let ss = instance
            .get_typed_func::<(i64, i64), i64>(&store, "sat_sub")
            .expect("sat_sub");
        let sm = instance
            .get_typed_func::<(i64, i64), i64>(&store, "sat_mul")
            .expect("sat_mul");
        let edges = [
            i64::MIN,
            i64::MIN + 1,
            -100,
            -2,
            -1,
            0,
            1,
            2,
            100,
            i64::MAX - 1,
            i64::MAX,
        ];
        for &a in &edges {
            for &b in &edges {
                assert_eq!(
                    sa.call(&mut store, (a, b)).expect("add"),
                    a.saturating_add(b),
                    "add({a},{b})"
                );
                assert_eq!(
                    ss.call(&mut store, (a, b)).expect("sub"),
                    a.saturating_sub(b),
                    "sub({a},{b})"
                );
                assert_eq!(
                    sm.call(&mut store, (a, b)).expect("mul"),
                    a.saturating_mul(b),
                    "mul({a},{b})"
                );
            }
        }
    }

    #[test]
    fn wasm_executes_match_guards_and_wrapping_math() {
        let src = r#"
fn guarded_route(x: i64, flag: i64) -> i64 {
    let tag = match x {
        1..=100 if 100 / x >= 10 => 10,
        1..=100 if x % 2 == 0 => 20,
        _ if flag > 0 => 30,
        _ => 0,
    };
    let mut bonus = 0;
    match flag > 0 {
        true if x > 50 => { bonus = 5; }
        true => { bonus = 2; }
        false => { bonus = 1; }
    }
    return tag + bonus;
}

fn wrap_add(a: i64, b: i64) -> i64 { return wrapping_add(a, b); }
fn wrap_sub(a: i64, b: i64) -> i64 { return wrapping_sub(a, b); }
fn wrap_mul(a: i64, b: i64) -> i64 { return wrapping_mul(a, b); }
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let gr = instance
            .get_typed_func::<(i64, i64), i64>(&store, "guarded_route")
            .expect("guarded_route");
        assert_eq!(gr.call(&mut store, (0, 1)).expect("0,1"), 32);
        assert_eq!(gr.call(&mut store, (5, 0)).expect("5,0"), 11);
        assert_eq!(gr.call(&mut store, (60, 1)).expect("60,1"), 25);
        assert_eq!(gr.call(&mut store, (61, 0)).expect("61,0"), 1);

        let wa = instance
            .get_typed_func::<(i64, i64), i64>(&store, "wrap_add")
            .expect("wrap_add");
        let ws = instance
            .get_typed_func::<(i64, i64), i64>(&store, "wrap_sub")
            .expect("wrap_sub");
        let wm = instance
            .get_typed_func::<(i64, i64), i64>(&store, "wrap_mul")
            .expect("wrap_mul");
        let edges = [
            i64::MIN,
            i64::MIN + 1,
            -17,
            -1,
            0,
            1,
            17,
            i64::MAX - 1,
            i64::MAX,
        ];
        for &a in &edges {
            for &b in &edges {
                assert_eq!(wa.call(&mut store, (a, b)).expect("wa"), a.wrapping_add(b));
                assert_eq!(ws.call(&mut store, (a, b)).expect("ws"), a.wrapping_sub(b));
                assert_eq!(wm.call(&mut store, (a, b)).expect("wm"), a.wrapping_mul(b));
            }
        }
    }

    #[test]
    fn wasm_executes_f64_copysign_nan_and_finite() {
        let src = r#"
fn signed_mag(mag: f64, sign: f64) -> f64 {
    return copysign_f64(mag, sign);
}

fn classify_f64(x: f64) -> i64 {
    if is_nan_f64(x) {
        return -1;
    }
    if is_finite_f64(x) {
        return 1;
    }
    return 0;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let sm = instance
            .get_typed_func::<(f64, f64), f64>(&store, "signed_mag")
            .expect("signed_mag");
        assert_eq!(
            sm.call(&mut store, (3.5, -1.0)).expect("neg").to_bits(),
            (-3.5f64).to_bits()
        );
        assert_eq!(
            sm.call(&mut store, (-3.5, 2.0)).expect("pos").to_bits(),
            (3.5f64).to_bits()
        );
        assert_eq!(
            sm.call(&mut store, (0.0, -0.0)).expect("nz").to_bits(),
            (-0.0f64).to_bits()
        );

        let clf = instance
            .get_typed_func::<f64, i64>(&store, "classify_f64")
            .expect("classify_f64");
        assert_eq!(clf.call(&mut store, 42.25).expect("fin"), 1);
        assert_eq!(clf.call(&mut store, -0.0).expect("nz"), 1);
        assert_eq!(clf.call(&mut store, f64::INFINITY).expect("inf"), 0);
        assert_eq!(clf.call(&mut store, f64::NEG_INFINITY).expect("ninf"), 0);
        assert_eq!(clf.call(&mut store, f64::NAN).expect("nan"), -1);
    }

    #[test]
    fn wasm_executes_module_consts_and_radix_literals() {
        let src = r#"
const BASE_MASK: i64 = 0x00FF;
const STEP_BITS: i64 = 0b0010_0100;
const PERMS: i64 = 0o755;
const SCALE: i64 = 1_000 + BASE_MASK;

fn mask_and_scale(x: i64) -> i64 {
    let masked = bit_and(x, BASE_MASK);
    return match masked {
        0x00..=0x0F => masked + STEP_BITS,
        _ => masked + PERMS + SCALE,
    };
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");
        let f = instance
            .get_typed_func::<i64, i64>(&store, "mask_and_scale")
            .expect("mask_and_scale");
        assert_eq!(f.call(&mut store, 0xAB05).expect("low"), 5 + 36);
        assert_eq!(f.call(&mut store, 0xAB20).expect("hi"), 0x20 + 0o755 + 1255);
    }

    #[test]
    fn wasm_executes_signum_midpoint_and_euclid_ops() {
        let src = r#"
fn test_signum(x: i64) -> i64 {
    return signum(x);
}

fn test_mid(a: i64, b: i64) -> i64 {
    return midpoint(a, b);
}

fn test_div_e(a: i64, b: i64) -> i64 {
    return div_euclid(a, b);
}

fn test_rem_e(a: i64, b: i64) -> i64 {
    return rem_euclid(a, b);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fs = instance
            .get_typed_func::<i64, i64>(&store, "test_signum")
            .expect("signum");
        assert_eq!(fs.call(&mut store, -99).expect("neg"), -1);
        assert_eq!(fs.call(&mut store, 0).expect("zero"), 0);
        assert_eq!(fs.call(&mut store, 42).expect("pos"), 1);

        let fm = instance
            .get_typed_func::<(i64, i64), i64>(&store, "test_mid")
            .expect("mid");
        assert_eq!(
            fm.call(&mut store, (i64::MAX, i64::MAX)).expect("mm"),
            i64::MAX
        );
        assert_eq!(
            fm.call(&mut store, (i64::MIN, i64::MIN)).expect("nn"),
            i64::MIN
        );
        assert_eq!(fm.call(&mut store, (i64::MAX, i64::MIN)).expect("mn"), -1);
        assert_eq!(fm.call(&mut store, (-5, -6)).expect("neg"), -6);

        let fd = instance
            .get_typed_func::<(i64, i64), i64>(&store, "test_div_e")
            .expect("div_e");
        let fr = instance
            .get_typed_func::<(i64, i64), i64>(&store, "test_rem_e")
            .expect("rem_e");
        assert_eq!(fd.call(&mut store, (-7, 3)).expect("d1"), -3);
        assert_eq!(fr.call(&mut store, (-7, 3)).expect("r1"), 2);
        assert_eq!(fd.call(&mut store, (-7, -3)).expect("d2"), 3);
        assert_eq!(fr.call(&mut store, (-7, -3)).expect("r2"), 2);
        assert_eq!(fr.call(&mut store, (-1, i64::MIN)).expect("r3"), i64::MAX);
        assert!(fd.call(&mut store, (7, 0)).is_err());
        assert!(fd.call(&mut store, (i64::MIN, -1)).is_err());
        assert!(fr.call(&mut store, (i64::MIN, -1)).is_err());
    }

    #[test]
    fn wasm_executes_assert_assert_eq_and_type_aliases() {
        let src = r#"
type Score = i64;
const LIMIT: Score = 100;

fn checked_step(x: Score) -> Score {
    assert(x >= 0 && x <= LIMIT);
    let doubled: Score = x + x;
    assert_eq(doubled, x * 2);
    return doubled;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");
        let f = instance
            .get_typed_func::<i64, i64>(&store, "checked_step")
            .expect("checked_step");
        assert_eq!(f.call(&mut store, 0).expect("zero"), 0);
        assert_eq!(f.call(&mut store, 42).expect("42"), 84);
        assert!(f.call(&mut store, -1).is_err());
        assert!(f.call(&mut store, 101).is_err());
    }

    #[test]
    fn wasm_executes_divmod_assign_and_pow2_ilog2_ops() {
        let src = r#"
fn reduce_divmod(x: i64) -> i64 {
    let mut v = x;
    v /= 3;
    v %= 10;
    return v;
}

fn check_pow2_score(x: i64) -> i64 {
    if is_power_of_two(x) {
        return ilog2(x);
    }
    return next_power_of_two(x);
}

fn test_ilog2(x: i64) -> i64 {
    return ilog2(x);
}

fn test_next_p2(x: i64) -> i64 {
    return next_power_of_two(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fr = instance
            .get_typed_func::<i64, i64>(&store, "reduce_divmod")
            .expect("reduce_divmod");
        assert_eq!(fr.call(&mut store, 100).expect("100"), 3);
        assert_eq!(fr.call(&mut store, 37).expect("37"), 2);

        let fp = instance
            .get_typed_func::<i64, i64>(&store, "check_pow2_score")
            .expect("check_pow2_score");
        assert_eq!(fp.call(&mut store, 1).expect("1"), 0);
        assert_eq!(fp.call(&mut store, 16).expect("16"), 4);
        assert_eq!(fp.call(&mut store, 1i64 << 62).expect("2^62"), 62);
        assert_eq!(fp.call(&mut store, 0).expect("0"), 1);
        assert_eq!(fp.call(&mut store, -5).expect("-5"), 1);
        assert_eq!(fp.call(&mut store, 17).expect("17"), 32);

        let fl = instance
            .get_typed_func::<i64, i64>(&store, "test_ilog2")
            .expect("test_ilog2");
        assert_eq!(fl.call(&mut store, i64::MAX).expect("max"), 62);
        assert!(fl.call(&mut store, 0).is_err());
        assert!(fl.call(&mut store, -8).is_err());

        let fn2 = instance
            .get_typed_func::<i64, i64>(&store, "test_next_p2")
            .expect("test_next_p2");
        assert_eq!(fn2.call(&mut store, i64::MIN).expect("min"), 1);
        assert_eq!(
            fn2.call(&mut store, 1i64 << 62).expect("max_p2"),
            1i64 << 62
        );
        assert!(fn2.call(&mut store, (1i64 << 62) + 1).is_err());
    }

    #[test]
    fn wasm_executes_abs_diff_swap_bytes_and_reverse_bits() {
        let src = r#"
fn dist(a: i64, b: i64) -> i64 {
    return abs_diff(a, b);
}

fn bswap_val(x: i64) -> i64 {
    return swap_bytes(x);
}

fn bitrev_val(x: i64) -> i64 {
    return reverse_bits(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fd = instance
            .get_typed_func::<(i64, i64), i64>(&store, "dist")
            .expect("dist");
        assert_eq!(fd.call(&mut store, (10, 3)).expect("d1"), 7);
        assert_eq!(fd.call(&mut store, (3, 10)).expect("d2"), 7);
        assert_eq!(fd.call(&mut store, (-5, 5)).expect("d3"), 10);
        assert_eq!(fd.call(&mut store, (i64::MIN, i64::MIN)).expect("d4"), 0);
        assert_eq!(fd.call(&mut store, (-1, i64::MIN)).expect("d5"), i64::MAX);
        assert!(fd.call(&mut store, (0, i64::MIN)).is_err());
        assert!(fd.call(&mut store, (i64::MAX, -1)).is_err());

        let fs = instance
            .get_typed_func::<i64, i64>(&store, "bswap_val")
            .expect("bswap");
        assert_eq!(
            fs.call(&mut store, 0x0102_0304_0506_0708).expect("s1"),
            0x0807_0605_0403_0201
        );
        assert_eq!(fs.call(&mut store, 0).expect("s0"), 0);

        let fr = instance
            .get_typed_func::<i64, i64>(&store, "bitrev_val")
            .expect("bitrev");
        assert_eq!(fr.call(&mut store, 1).expect("r1"), i64::MIN);
        assert_eq!(fr.call(&mut store, i64::MIN).expect("rmin"), 1);
        assert_eq!(
            fr.call(&mut store, 0x0123_4567_89AB_CDEF_u64 as i64)
                .expect("rhex"),
            (0x0123_4567_89AB_CDEF_u64 as i64).reverse_bits()
        );
    }

    #[test]
    fn wasm_executes_isqrt_saturating_abs_and_saturating_neg() {
        let src = r#"
fn root(x: i64) -> i64 {
    return isqrt(x);
}

fn sabs(x: i64) -> i64 {
    return saturating_abs(x);
}

fn sneg(x: i64) -> i64 {
    return saturating_neg(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fr = instance
            .get_typed_func::<i64, i64>(&store, "root")
            .expect("root");
        assert_eq!(fr.call(&mut store, 0).expect("r0"), 0);
        assert_eq!(fr.call(&mut store, 1).expect("r1"), 1);
        assert_eq!(fr.call(&mut store, 2).expect("r2"), 1);
        assert_eq!(fr.call(&mut store, 8).expect("r8"), 2);
        assert_eq!(fr.call(&mut store, 9).expect("r9"), 3);
        assert_eq!(fr.call(&mut store, 10_000).expect("r100"), 100);
        assert_eq!(fr.call(&mut store, i64::MAX).expect("rmax"), 3_037_000_499);
        assert!(fr.call(&mut store, -1).is_err());
        assert!(fr.call(&mut store, i64::MIN).is_err());

        let fa = instance
            .get_typed_func::<i64, i64>(&store, "sabs")
            .expect("sabs");
        assert_eq!(fa.call(&mut store, 0).expect("a0"), 0);
        assert_eq!(fa.call(&mut store, 42).expect("a42"), 42);
        assert_eq!(fa.call(&mut store, -42).expect("am42"), 42);
        assert_eq!(fa.call(&mut store, i64::MIN).expect("amin"), i64::MAX);
        assert_eq!(fa.call(&mut store, i64::MAX).expect("amax"), i64::MAX);

        let fn_neg = instance
            .get_typed_func::<i64, i64>(&store, "sneg")
            .expect("sneg");
        assert_eq!(fn_neg.call(&mut store, 0).expect("n0"), 0);
        assert_eq!(fn_neg.call(&mut store, 42).expect("n42"), -42);
        assert_eq!(fn_neg.call(&mut store, -42).expect("nm42"), 42);
        assert_eq!(fn_neg.call(&mut store, i64::MIN).expect("nmin"), i64::MAX);
        assert_eq!(fn_neg.call(&mut store, i64::MAX).expect("nmax"), -i64::MAX);
    }

    #[test]
    fn wasm_executes_leading_trailing_ones_and_next_multiple_of() {
        let src = r#"
fn lones(x: i64) -> i64 {
    return leading_ones(x);
}

fn tones(x: i64) -> i64 {
    return trailing_ones(x);
}

fn align_up(a: i64, m: i64) -> i64 {
    return next_multiple_of(a, m);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fl = instance
            .get_typed_func::<i64, i64>(&store, "lones")
            .expect("lones");
        assert_eq!(fl.call(&mut store, 0).expect("l0"), 0);
        assert_eq!(fl.call(&mut store, -1).expect("lm1"), 64);
        assert_eq!(fl.call(&mut store, i64::MIN).expect("lmin"), 1);
        assert_eq!(fl.call(&mut store, i64::MAX).expect("lmax"), 0);

        let ft = instance
            .get_typed_func::<i64, i64>(&store, "tones")
            .expect("tones");
        assert_eq!(ft.call(&mut store, 0).expect("t0"), 0);
        assert_eq!(ft.call(&mut store, 7).expect("t7"), 3);
        assert_eq!(ft.call(&mut store, 0xFF).expect("tff"), 8);
        assert_eq!(ft.call(&mut store, -1).expect("tm1"), 64);

        let fa = instance
            .get_typed_func::<(i64, i64), i64>(&store, "align_up")
            .expect("align_up");
        assert_eq!(fa.call(&mut store, (0, 8)).expect("a0"), 0);
        assert_eq!(fa.call(&mut store, (1, 8)).expect("a1"), 8);
        assert_eq!(fa.call(&mut store, (8, 8)).expect("a8"), 8);
        assert_eq!(fa.call(&mut store, (13, 5)).expect("a13"), 15);
        assert_eq!(fa.call(&mut store, (i64::MAX, 1)).expect("amax1"), i64::MAX);
        assert!(fa.call(&mut store, (i64::MAX, 2)).is_err());
        assert!(fa.call(&mut store, (-1, 4)).is_err());
        assert!(fa.call(&mut store, (5, 0)).is_err());
        assert!(fa.call(&mut store, (5, -2)).is_err());
    }

    #[test]
    fn wasm_executes_div_ceil_div_floor_and_sar() {
        let src = r#"
fn dc(a: i64, b: i64) -> i64 {
    return div_ceil(a, b);
}

fn df(a: i64, b: i64) -> i64 {
    return div_floor(a, b);
}

fn ashr(a: i64, s: i64) -> i64 {
    return sar(a, s);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fdc = instance
            .get_typed_func::<(i64, i64), i64>(&store, "dc")
            .expect("dc");
        assert_eq!(fdc.call(&mut store, (7, 3)).expect("dc1"), 3);
        assert_eq!(fdc.call(&mut store, (6, 3)).expect("dc2"), 2);
        assert_eq!(fdc.call(&mut store, (-7, 3)).expect("dc3"), -2);
        assert_eq!(fdc.call(&mut store, (7, -3)).expect("dc4"), -2);
        assert_eq!(fdc.call(&mut store, (-7, -3)).expect("dc5"), 3);
        assert_eq!(fdc.call(&mut store, (0, 5)).expect("dc6"), 0);
        assert_eq!(
            fdc.call(&mut store, (i64::MAX, 2)).expect("dc7"),
            1i64 << 62
        );
        assert!(fdc.call(&mut store, (5, 0)).is_err());
        assert!(fdc.call(&mut store, (i64::MIN, -1)).is_err());

        let fdf = instance
            .get_typed_func::<(i64, i64), i64>(&store, "df")
            .expect("df");
        assert_eq!(fdf.call(&mut store, (7, 3)).expect("df1"), 2);
        assert_eq!(fdf.call(&mut store, (6, 3)).expect("df2"), 2);
        assert_eq!(fdf.call(&mut store, (-7, 3)).expect("df3"), -3);
        assert_eq!(fdf.call(&mut store, (7, -3)).expect("df4"), -3);
        assert_eq!(fdf.call(&mut store, (-7, -3)).expect("df5"), 2);
        assert_eq!(
            fdf.call(&mut store, (i64::MIN, 2)).expect("df6"),
            -(1i64 << 62)
        );
        assert!(fdf.call(&mut store, (5, 0)).is_err());
        assert!(fdf.call(&mut store, (i64::MIN, -1)).is_err());

        let fs = instance
            .get_typed_func::<(i64, i64), i64>(&store, "ashr")
            .expect("ashr");
        assert_eq!(fs.call(&mut store, (16, 2)).expect("s1"), 4);
        assert_eq!(fs.call(&mut store, (-16, 2)).expect("s2"), -4);
        assert_eq!(fs.call(&mut store, (-7, 1)).expect("s3"), -4);
        assert_eq!(fs.call(&mut store, (-1, 63)).expect("s4"), -1);
        assert_eq!(fs.call(&mut store, (i64::MIN, 63)).expect("s5"), -1);
        assert!(fs.call(&mut store, (10, -1)).is_err());
        assert!(fs.call(&mut store, (10, 64)).is_err());
    }

    #[test]
    fn wasm_executes_bit_get_bit_set_and_bit_clear() {
        let src = r#"
fn bg(a: i64, k: i64) -> i64 {
    return bit_get(a, k);
}

fn bs(a: i64, k: i64) -> i64 {
    return bit_set(a, k);
}

fn bc(a: i64, k: i64) -> i64 {
    return bit_clear(a, k);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fbg = instance
            .get_typed_func::<(i64, i64), i64>(&store, "bg")
            .expect("bg");
        assert_eq!(fbg.call(&mut store, (0b1010, 0)).expect("g0"), 0);
        assert_eq!(fbg.call(&mut store, (0b1010, 1)).expect("g1"), 1);
        assert_eq!(fbg.call(&mut store, (i64::MIN, 63)).expect("g63"), 1);
        assert_eq!(fbg.call(&mut store, (i64::MAX, 63)).expect("gmax"), 0);
        assert!(fbg.call(&mut store, (1, -1)).is_err());
        assert!(fbg.call(&mut store, (1, 64)).is_err());

        let fbs = instance
            .get_typed_func::<(i64, i64), i64>(&store, "bs")
            .expect("bs");
        assert_eq!(fbs.call(&mut store, (0, 0)).expect("s0"), 1);
        assert_eq!(fbs.call(&mut store, (0b1000, 1)).expect("s1"), 0b1010);
        assert_eq!(fbs.call(&mut store, (0, 63)).expect("s63"), i64::MIN);
        assert!(fbs.call(&mut store, (0, 64)).is_err());

        let fbc = instance
            .get_typed_func::<(i64, i64), i64>(&store, "bc")
            .expect("bc");
        assert_eq!(fbc.call(&mut store, (0b1010, 1)).expect("c1"), 0b1000);
        assert_eq!(fbc.call(&mut store, (i64::MIN, 63)).expect("c63"), 0);
        assert_eq!(fbc.call(&mut store, (-1, 63)).expect("cm1"), i64::MAX);
        assert!(fbc.call(&mut store, (0, -1)).is_err());
    }

    #[test]
    fn wasm_executes_bit_toggle_mask_extract_and_saturating_pow() {
        let src = r#"
fn bt(a: i64, k: i64) -> i64 {
    return bit_toggle(a, k);
}

fn bm(n: i64) -> i64 {
    return bit_mask(n);
}

fn be(a: i64, off: i64, width: i64) -> i64 {
    return bit_extract(a, off, width);
}

fn sp(a: i64, e: i64) -> i64 {
    return saturating_pow(a, e);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fbt = instance
            .get_typed_func::<(i64, i64), i64>(&store, "bt")
            .expect("bt");
        assert_eq!(fbt.call(&mut store, (0b1010, 0)).expect("t0"), 0b1011);
        assert_eq!(fbt.call(&mut store, (0b1010, 1)).expect("t1"), 0b1000);
        assert_eq!(fbt.call(&mut store, (0, 63)).expect("t63"), i64::MIN);
        assert_eq!(fbt.call(&mut store, (i64::MIN, 63)).expect("tmin"), 0);
        assert!(fbt.call(&mut store, (1, -1)).is_err());
        assert!(fbt.call(&mut store, (1, 64)).is_err());

        let fbm = instance
            .get_typed_func::<i64, i64>(&store, "bm")
            .expect("bm");
        assert_eq!(fbm.call(&mut store, 0).expect("m0"), 0);
        assert_eq!(fbm.call(&mut store, 1).expect("m1"), 1);
        assert_eq!(fbm.call(&mut store, 8).expect("m8"), 255);
        assert_eq!(fbm.call(&mut store, 63).expect("m63"), i64::MAX);
        assert_eq!(fbm.call(&mut store, 64).expect("m64"), -1);
        assert!(fbm.call(&mut store, -1).is_err());
        assert!(fbm.call(&mut store, 65).is_err());

        let fbe = instance
            .get_typed_func::<(i64, i64, i64), i64>(&store, "be")
            .expect("be");
        assert_eq!(fbe.call(&mut store, (0xABCD, 4, 8)).expect("e1"), 0xBC);
        assert_eq!(fbe.call(&mut store, (0xABCD, 0, 0)).expect("e0"), 0);
        assert_eq!(fbe.call(&mut store, (0xABCD, 64, 0)).expect("e64_0"), 0);
        assert_eq!(fbe.call(&mut store, (-1, 0, 64)).expect("eall"), -1);
        assert_eq!(fbe.call(&mut store, (-1, 0, 63)).expect("e63"), i64::MAX);
        assert_eq!(fbe.call(&mut store, (i64::MIN, 63, 1)).expect("esgn"), 1);
        assert!(fbe.call(&mut store, (1, -1, 1)).is_err());
        assert!(fbe.call(&mut store, (1, 0, -1)).is_err());
        assert!(fbe.call(&mut store, (1, 60, 5)).is_err());

        let fsp = instance
            .get_typed_func::<(i64, i64), i64>(&store, "sp")
            .expect("sp");
        assert_eq!(fsp.call(&mut store, (0, 0)).expect("p00"), 1);
        assert_eq!(fsp.call(&mut store, (0, 10)).expect("p010"), 0);
        assert_eq!(fsp.call(&mut store, (2, 10)).expect("p210"), 1024);
        assert_eq!(fsp.call(&mut store, (2, 63)).expect("p263"), i64::MAX);
        assert_eq!(fsp.call(&mut store, (-2, 63)).expect("pm263"), i64::MIN);
        assert_eq!(fsp.call(&mut store, (-2, 64)).expect("pm264"), i64::MAX);
        assert_eq!(fsp.call(&mut store, (-2, 65)).expect("pm265"), i64::MIN);
        assert_eq!(fsp.call(&mut store, (1, i64::MAX)).expect("p1m"), 1);
        assert_eq!(fsp.call(&mut store, (-1, i64::MAX)).expect("pm1m"), -1);
        assert_eq!(
            fsp.call(&mut store, (i64::MIN, 2)).expect("pmin2"),
            i64::MAX
        );
        assert_eq!(
            fsp.call(&mut store, (i64::MIN, 3)).expect("pmin3"),
            i64::MIN
        );
        assert!(fsp.call(&mut store, (2, -1)).is_err());
    }

    #[test]
    fn wasm_executes_bitwise_compound_assign_bit_replace_and_wrapping_pow() {
        let src = r#"
fn mix(a: i64, b: i64) -> i64 {
    let mut x = a;
    x |= b;
    x &= 255;
    x ^= 15;
    x <<= 2;
    x >>= 1;
    return x;
}

fn br(x: i64, off: i64, width: i64, val: i64) -> i64 {
    return bit_replace(x, off, width, val);
}

fn wp(a: i64, e: i64) -> i64 {
    return wrapping_pow(a, e);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fmix = instance
            .get_typed_func::<(i64, i64), i64>(&store, "mix")
            .expect("mix");
        assert_eq!(
            fmix.call(&mut store, (0x12, 0x04)).expect("m"),
            (((0x16 & 255) ^ 15) << 2) >> 1
        );

        let fbr = instance
            .get_typed_func::<(i64, i64, i64, i64), i64>(&store, "br")
            .expect("br");
        assert_eq!(
            fbr.call(&mut store, (0xABCD, 4, 8, 0x55)).expect("r1"),
            0xA55D
        );
        assert_eq!(
            fbr.call(&mut store, (0xABCD, 4, 8, 0xFF55)).expect("r2"),
            0xA55D
        );
        assert_eq!(fbr.call(&mut store, (0, 63, 1, 1)).expect("r3"), i64::MIN);
        assert_eq!(fbr.call(&mut store, (-1, 63, 1, 0)).expect("r4"), i64::MAX);
        assert_eq!(fbr.call(&mut store, (42, 64, 0, 999)).expect("r5"), 42);
        assert_eq!(fbr.call(&mut store, (42, 0, 64, -7)).expect("r6"), -7);
        assert!(fbr.call(&mut store, (1, -1, 1, 0)).is_err());
        assert!(fbr.call(&mut store, (1, 0, -1, 0)).is_err());
        assert!(fbr.call(&mut store, (1, 60, 5, 0)).is_err());

        let fwp = instance
            .get_typed_func::<(i64, i64), i64>(&store, "wp")
            .expect("wp");
        assert_eq!(fwp.call(&mut store, (0, 0)).expect("w0"), 1);
        assert_eq!(fwp.call(&mut store, (2, 10)).expect("w10"), 1024);
        assert_eq!(fwp.call(&mut store, (2, 63)).expect("w63"), i64::MIN);
        assert_eq!(fwp.call(&mut store, (2, 64)).expect("w64"), 0);
        assert_eq!(
            fwp.call(&mut store, (3, 40)).expect("w3_40"),
            3i64.wrapping_pow(40)
        );
        assert_eq!(fwp.call(&mut store, (-1, i64::MAX)).expect("wm1"), -1);
        assert!(fwp.call(&mut store, (2, -1)).is_err());
    }

    #[test]
    fn wasm_executes_sign_extend_zero_extend_and_gcd_i64() {
        let src = r#"
fn sx(x: i64, bits: i64) -> i64 {
    return sign_extend(x, bits);
}

fn zx(x: i64, bits: i64) -> i64 {
    return zero_extend(x, bits);
}

fn g(a: i64, b: i64) -> i64 {
    return gcd_i64(a, b);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fsx = instance
            .get_typed_func::<(i64, i64), i64>(&store, "sx")
            .expect("sx");
        assert_eq!(fsx.call(&mut store, (0x7F, 8)).expect("s1"), 127);
        assert_eq!(fsx.call(&mut store, (0x80, 8)).expect("s2"), -128);
        assert_eq!(fsx.call(&mut store, (0xFF, 8)).expect("s3"), -1);
        assert_eq!(fsx.call(&mut store, (1, 1)).expect("s4"), -1);
        assert_eq!(fsx.call(&mut store, (2, 1)).expect("s5"), 0);
        assert_eq!(fsx.call(&mut store, (i64::MIN, 64)).expect("s6"), i64::MIN);
        assert!(fsx.call(&mut store, (42, 0)).is_err());
        assert!(fsx.call(&mut store, (42, 65)).is_err());

        let fzx = instance
            .get_typed_func::<(i64, i64), i64>(&store, "zx")
            .expect("zx");
        assert_eq!(fzx.call(&mut store, (-1, 8)).expect("z1"), 255);
        assert_eq!(fzx.call(&mut store, (-1, 1)).expect("z2"), 1);
        assert_eq!(fzx.call(&mut store, (-1, 63)).expect("z3"), i64::MAX);
        assert_eq!(fzx.call(&mut store, (-1, 64)).expect("z4"), -1);
        assert_eq!(fzx.call(&mut store, (i64::MIN, 63)).expect("z5"), 0);
        assert!(fzx.call(&mut store, (42, 0)).is_err());
        assert!(fzx.call(&mut store, (42, 65)).is_err());

        let fg = instance
            .get_typed_func::<(i64, i64), i64>(&store, "g")
            .expect("g");
        assert_eq!(fg.call(&mut store, (48, 18)).expect("g1"), 6);
        assert_eq!(fg.call(&mut store, (-48, 18)).expect("g2"), 6);
        assert_eq!(fg.call(&mut store, (0, 0)).expect("g3"), 0);
        assert_eq!(fg.call(&mut store, (0, -15)).expect("g4"), 15);
        assert_eq!(fg.call(&mut store, (15, 0)).expect("g5"), 15);
        assert_eq!(fg.call(&mut store, (i64::MIN, 2)).expect("g6"), 2);
        assert_eq!(fg.call(&mut store, (i64::MIN, 1)).expect("g7"), 1);
        assert_eq!(
            fg.call(&mut store, (i64::MIN, i64::MIN / 2)).expect("g8"),
            1i64 << 62
        );
        assert!(fg.call(&mut store, (i64::MIN, 0)).is_err());
        assert!(fg.call(&mut store, (0, i64::MIN)).is_err());
        assert!(fg.call(&mut store, (i64::MIN, i64::MIN)).is_err());
    }

    #[test]
    fn wasm_executes_lcm_is_multiple_of_and_ilog10() {
        let src = r#"
fn l(a: i64, b: i64) -> i64 {
    return lcm_i64(a, b);
}

fn m(a: i64, b: i64) -> bool {
    return is_multiple_of(a, b);
}

fn d(x: i64) -> i64 {
    return ilog10(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fl = instance
            .get_typed_func::<(i64, i64), i64>(&store, "l")
            .expect("l");
        assert_eq!(fl.call(&mut store, (4, 6)).expect("l1"), 12);
        assert_eq!(fl.call(&mut store, (-4, 6)).expect("l2"), 12);
        assert_eq!(fl.call(&mut store, (4, -6)).expect("l3"), 12);
        assert_eq!(fl.call(&mut store, (-4, -6)).expect("l4"), 12);
        assert_eq!(fl.call(&mut store, (0, 0)).expect("l5"), 0);
        assert_eq!(fl.call(&mut store, (0, 7)).expect("l6"), 0);
        assert_eq!(fl.call(&mut store, (7, 0)).expect("l7"), 0);
        assert_eq!(fl.call(&mut store, (0, i64::MIN)).expect("l8"), 0);
        assert_eq!(fl.call(&mut store, (i64::MIN, 0)).expect("l9"), 0);
        assert_eq!(fl.call(&mut store, (i64::MAX, 1)).expect("l10"), i64::MAX);
        assert_eq!(
            fl.call(&mut store, (1i64 << 40, 1i64 << 40)).expect("l11"),
            1i64 << 40
        );
        assert!(fl.call(&mut store, (i64::MIN, 1)).is_err());
        assert!(fl.call(&mut store, (i64::MIN, 2)).is_err());
        assert!(fl.call(&mut store, (i64::MIN, i64::MIN)).is_err());
        assert!(fl.call(&mut store, (1i64 << 40, (1i64 << 40) + 1)).is_err());

        let fm = instance
            .get_typed_func::<(i64, i64), i32>(&store, "m")
            .expect("m");
        assert_eq!(fm.call(&mut store, (0, 0)).expect("m1"), 1);
        assert_eq!(fm.call(&mut store, (5, 0)).expect("m2"), 0);
        assert_eq!(fm.call(&mut store, (-5, 0)).expect("m3"), 0);
        assert_eq!(fm.call(&mut store, (i64::MIN, -1)).expect("m4"), 1);
        assert_eq!(fm.call(&mut store, (i64::MAX, -1)).expect("m5"), 1);
        assert_eq!(fm.call(&mut store, (12, 4)).expect("m6"), 1);
        assert_eq!(fm.call(&mut store, (13, 4)).expect("m7"), 0);
        assert_eq!(fm.call(&mut store, (-12, 4)).expect("m8"), 1);
        assert_eq!(fm.call(&mut store, (12, -4)).expect("m9"), 1);
        assert_eq!(fm.call(&mut store, (-12, -4)).expect("m10"), 1);
        assert_eq!(fm.call(&mut store, (i64::MIN, i64::MIN)).expect("m11"), 1);
        assert_eq!(fm.call(&mut store, (0, 7)).expect("m12"), 1);
        assert_eq!(fm.call(&mut store, (1, i64::MIN)).expect("m13"), 0);

        let fd = instance.get_typed_func::<i64, i64>(&store, "d").expect("d");
        assert_eq!(fd.call(&mut store, 1).expect("d1"), 0);
        assert_eq!(fd.call(&mut store, 9).expect("d2"), 0);
        assert_eq!(fd.call(&mut store, 10).expect("d3"), 1);
        assert_eq!(fd.call(&mut store, 99).expect("d4"), 1);
        assert_eq!(fd.call(&mut store, 100).expect("d5"), 2);
        assert_eq!(fd.call(&mut store, 999).expect("d6"), 2);
        assert_eq!(fd.call(&mut store, 1000).expect("d7"), 3);
        assert_eq!(
            fd.call(&mut store, 1_000_000_000_000_000_000).expect("d8"),
            18
        );
        assert_eq!(fd.call(&mut store, i64::MAX).expect("d9"), 18);
        assert!(fd.call(&mut store, 0).is_err());
        assert!(fd.call(&mut store, -5).is_err());
        assert!(fd.call(&mut store, i64::MIN).is_err());
    }

    #[test]
    fn wasm_executes_ilog2_ceil_midpoint_ceil_and_bit_parity() {
        let src = r#"
fn c(x: i64) -> i64 {
    return ilog2_ceil(x);
}

fn mc(a: i64, b: i64) -> i64 {
    return midpoint_ceil(a, b);
}

fn bp(x: i64) -> i64 {
    return bit_parity(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fc = instance.get_typed_func::<i64, i64>(&store, "c").expect("c");
        assert_eq!(fc.call(&mut store, 1).expect("c1"), 0);
        assert_eq!(fc.call(&mut store, 2).expect("c2"), 1);
        assert_eq!(fc.call(&mut store, 3).expect("c3"), 2);
        assert_eq!(fc.call(&mut store, 4).expect("c4"), 2);
        assert_eq!(fc.call(&mut store, 5).expect("c5"), 3);
        assert_eq!(fc.call(&mut store, 16).expect("c6"), 4);
        assert_eq!(fc.call(&mut store, 17).expect("c7"), 5);
        assert_eq!(fc.call(&mut store, 1i64 << 62).expect("c8"), 62);
        assert_eq!(fc.call(&mut store, (1i64 << 62) + 1).expect("c9"), 63);
        assert_eq!(fc.call(&mut store, i64::MAX).expect("c10"), 63);
        assert!(fc.call(&mut store, 0).is_err());
        assert!(fc.call(&mut store, -1).is_err());
        assert!(fc.call(&mut store, i64::MIN).is_err());

        let fmc = instance
            .get_typed_func::<(i64, i64), i64>(&store, "mc")
            .expect("mc");
        assert_eq!(fmc.call(&mut store, (0, 0)).expect("mc1"), 0);
        assert_eq!(fmc.call(&mut store, (1, 2)).expect("mc2"), 2);
        assert_eq!(fmc.call(&mut store, (2, 2)).expect("mc3"), 2);
        assert_eq!(fmc.call(&mut store, (-1, 0)).expect("mc4"), 0);
        assert_eq!(fmc.call(&mut store, (-3, -2)).expect("mc5"), -2);
        assert_eq!(fmc.call(&mut store, (-5, 2)).expect("mc6"), -1);
        assert_eq!(
            fmc.call(&mut store, (i64::MAX, i64::MAX)).expect("mc7"),
            i64::MAX
        );
        assert_eq!(
            fmc.call(&mut store, (i64::MAX, i64::MAX - 1)).expect("mc8"),
            i64::MAX
        );
        assert_eq!(
            fmc.call(&mut store, (i64::MIN, i64::MIN)).expect("mc9"),
            i64::MIN
        );
        assert_eq!(
            fmc.call(&mut store, (i64::MIN, i64::MIN + 1))
                .expect("mc10"),
            i64::MIN + 1
        );
        assert_eq!(fmc.call(&mut store, (i64::MIN, i64::MAX)).expect("mc11"), 0);

        let fbp = instance
            .get_typed_func::<i64, i64>(&store, "bp")
            .expect("bp");
        assert_eq!(fbp.call(&mut store, 0).expect("bp1"), 0);
        assert_eq!(fbp.call(&mut store, 1).expect("bp2"), 1);
        assert_eq!(fbp.call(&mut store, 3).expect("bp3"), 0);
        assert_eq!(fbp.call(&mut store, 7).expect("bp4"), 1);
        assert_eq!(fbp.call(&mut store, -1).expect("bp5"), 0);
        assert_eq!(fbp.call(&mut store, i64::MIN).expect("bp6"), 1);
        assert_eq!(fbp.call(&mut store, i64::MAX).expect("bp7"), 1);
    }

    #[test]
    fn wasm_executes_bit_extract_signed_pow2_or_zero_and_checked_mul_add() {
        let src = r#"
fn bes(x: i64, start: i64, width: i64) -> i64 {
    return bit_extract_signed(x, start, width);
}

fn p2(x: i64) -> bool {
    return is_pow2_or_zero(x);
}

fn cma(a: i64, b: i64, c: i64) -> i64 {
    return checked_mul_add(a, b, c);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let fbes = instance
            .get_typed_func::<(i64, i64, i64), i64>(&store, "bes")
            .expect("bes");
        assert_eq!(fbes.call(&mut store, (0b101100, 2, 4)).expect("bes1"), -5);
        assert_eq!(fbes.call(&mut store, (0b011100, 2, 4)).expect("bes2"), 7);
        assert_eq!(fbes.call(&mut store, (0xABCD, 4, 8)).expect("bes3"), -68);
        assert_eq!(fbes.call(&mut store, (0, 0, 1)).expect("bes4"), 0);
        assert_eq!(fbes.call(&mut store, (1, 0, 1)).expect("bes5"), -1);
        assert_eq!(fbes.call(&mut store, (-1, 0, 1)).expect("bes6"), -1);
        assert_eq!(fbes.call(&mut store, (i64::MIN, 63, 1)).expect("bes7"), -1);
        assert_eq!(fbes.call(&mut store, (i64::MAX, 63, 1)).expect("bes8"), 0);
        assert_eq!(
            fbes.call(&mut store, (0x0123_4567_89AB_CDEF, 0, 64))
                .expect("bes9"),
            0x0123_4567_89AB_CDEF
        );
        assert_eq!(
            fbes.call(&mut store, (i64::MIN, 0, 64)).expect("bes10"),
            i64::MIN
        );
        assert_eq!(fbes.call(&mut store, (-1, 0, 64)).expect("bes11"), -1);
        assert!(fbes.call(&mut store, (0, -1, 1)).is_err());
        assert!(fbes.call(&mut store, (0, 64, 1)).is_err());
        assert!(fbes.call(&mut store, (0, 0, 0)).is_err());
        assert!(fbes.call(&mut store, (0, 0, -1)).is_err());
        assert!(fbes.call(&mut store, (0, 0, 65)).is_err());
        assert!(fbes.call(&mut store, (0, 63, 2)).is_err());
        assert!(fbes.call(&mut store, (0, 32, 33)).is_err());

        let fp2 = instance
            .get_typed_func::<i64, i32>(&store, "p2")
            .expect("p2");
        assert_eq!(fp2.call(&mut store, 0).expect("p2_0"), 1);
        assert_eq!(fp2.call(&mut store, 1).expect("p2_1"), 1);
        assert_eq!(fp2.call(&mut store, 2).expect("p2_2"), 1);
        assert_eq!(fp2.call(&mut store, 3).expect("p2_3"), 0);
        assert_eq!(fp2.call(&mut store, 4).expect("p2_4"), 1);
        assert_eq!(fp2.call(&mut store, 1i64 << 62).expect("p2_62"), 1);
        assert_eq!(fp2.call(&mut store, (1i64 << 62) + 1).expect("p2_62p"), 0);
        assert_eq!(fp2.call(&mut store, i64::MAX).expect("p2_max"), 0);
        assert_eq!(fp2.call(&mut store, -1).expect("p2_m1"), 0);
        assert_eq!(fp2.call(&mut store, -2).expect("p2_m2"), 0);
        assert_eq!(fp2.call(&mut store, i64::MIN).expect("p2_min"), 0);

        let fcma = instance
            .get_typed_func::<(i64, i64, i64), i64>(&store, "cma")
            .expect("cma");
        assert_eq!(fcma.call(&mut store, (3, 4, 5)).expect("cma1"), 17);
        assert_eq!(fcma.call(&mut store, (-3, 4, 5)).expect("cma2"), -7);
        assert_eq!(fcma.call(&mut store, (-3, -4, -5)).expect("cma3"), 7);
        assert_eq!(
            fcma.call(&mut store, (0, i64::MAX, i64::MIN))
                .expect("cma4"),
            i64::MIN
        );
        assert_eq!(
            fcma.call(&mut store, (i64::MAX, 1, 0)).expect("cma5"),
            i64::MAX
        );
        assert_eq!(
            fcma.call(&mut store, (i64::MIN, 1, i64::MAX))
                .expect("cma6"),
            -1
        );
        assert_eq!(
            fcma.call(&mut store, (-(1i64 << 32), 1i64 << 31, 0))
                .expect("cma7"),
            i64::MIN
        );
        assert!(fcma.call(&mut store, (i64::MAX, 2, 0)).is_err());
        assert!(fcma.call(&mut store, (i64::MIN, -1, 0)).is_err());
        assert!(fcma.call(&mut store, (1i64 << 32, 1i64 << 31, 0)).is_err());
        assert!(fcma.call(&mut store, (i64::MAX, 1, 1)).is_err());
        assert!(fcma.call(&mut store, (i64::MIN, 1, -1)).is_err());
        assert!(fcma
            .call(&mut store, (-(1i64 << 32), 1i64 << 31, -1))
            .is_err());
        assert!(fcma.call(&mut store, (i64::MAX, 2, -i64::MAX)).is_err());
    }

    #[test]
    fn wasm_executes_align_up_down_and_is_aligned_pow2() {
        let src = r#"
fn aup(x: i64, align: i64) -> i64 {
    return align_up_pow2(x, align);
}

fn adn(x: i64, align: i64) -> i64 {
    return align_down_pow2(x, align);
}

fn ia(x: i64, align: i64) -> bool {
    return is_aligned_pow2(x, align);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
        let engine = Engine::default();
        let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
        let mut store = Store::new(&engine, ());
        let linker = Linker::new(&engine);
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("instantiate");

        let faup = instance
            .get_typed_func::<(i64, i64), i64>(&store, "aup")
            .expect("aup");
        assert_eq!(faup.call(&mut store, (0, 1)).expect("aup1"), 0);
        assert_eq!(faup.call(&mut store, (1, 1)).expect("aup2"), 1);
        assert_eq!(faup.call(&mut store, (8, 1)).expect("aup3"), 8);
        assert_eq!(faup.call(&mut store, (9, 1)).expect("aup4"), 9);
        assert_eq!(faup.call(&mut store, (0, 8)).expect("aup5"), 0);
        assert_eq!(faup.call(&mut store, (1, 8)).expect("aup6"), 8);
        assert_eq!(faup.call(&mut store, (8, 8)).expect("aup7"), 8);
        assert_eq!(faup.call(&mut store, (9, 8)).expect("aup8"), 16);
        assert_eq!(faup.call(&mut store, (0, 4096)).expect("aup9"), 0);
        assert_eq!(faup.call(&mut store, (1, 4096)).expect("aup10"), 4096);
        assert_eq!(faup.call(&mut store, (8, 4096)).expect("aup11"), 4096);
        assert_eq!(faup.call(&mut store, (9, 4096)).expect("aup12"), 4096);
        assert_eq!(faup.call(&mut store, (4096, 4096)).expect("aup13"), 4096);
        assert_eq!(faup.call(&mut store, (4097, 4096)).expect("aup14"), 8192);
        assert_eq!(
            faup.call(&mut store, (i64::MAX - 7, 8)).expect("aup15"),
            i64::MAX - 7
        );
        assert!(faup.call(&mut store, (0, 6)).is_err());
        assert!(faup.call(&mut store, (8, 0)).is_err());
        assert!(faup.call(&mut store, (8, -8)).is_err());
        assert!(faup.call(&mut store, (8, i64::MIN)).is_err());
        assert!(faup.call(&mut store, (-1, 8)).is_err());
        assert!(faup.call(&mut store, (i64::MAX, 8)).is_err());
        assert!(faup.call(&mut store, (i64::MAX - 6, 8)).is_err());

        let fadn = instance
            .get_typed_func::<(i64, i64), i64>(&store, "adn")
            .expect("adn");
        assert_eq!(fadn.call(&mut store, (0, 1)).expect("adn1"), 0);
        assert_eq!(fadn.call(&mut store, (1, 1)).expect("adn2"), 1);
        assert_eq!(fadn.call(&mut store, (8, 1)).expect("adn3"), 8);
        assert_eq!(fadn.call(&mut store, (9, 1)).expect("adn4"), 9);
        assert_eq!(fadn.call(&mut store, (0, 8)).expect("adn5"), 0);
        assert_eq!(fadn.call(&mut store, (1, 8)).expect("adn6"), 0);
        assert_eq!(fadn.call(&mut store, (8, 8)).expect("adn7"), 8);
        assert_eq!(fadn.call(&mut store, (9, 8)).expect("adn8"), 8);
        assert_eq!(fadn.call(&mut store, (0, 4096)).expect("adn9"), 0);
        assert_eq!(fadn.call(&mut store, (1, 4096)).expect("adn10"), 0);
        assert_eq!(fadn.call(&mut store, (8, 4096)).expect("adn11"), 0);
        assert_eq!(fadn.call(&mut store, (9, 4096)).expect("adn12"), 0);
        assert_eq!(fadn.call(&mut store, (4096, 4096)).expect("adn13"), 4096);
        assert_eq!(fadn.call(&mut store, (4097, 4096)).expect("adn14"), 4096);
        assert_eq!(
            fadn.call(&mut store, (i64::MAX, 8)).expect("adn15"),
            i64::MAX - 7
        );
        assert!(fadn.call(&mut store, (0, 6)).is_err());
        assert!(fadn.call(&mut store, (8, 0)).is_err());
        assert!(fadn.call(&mut store, (8, -8)).is_err());
        assert!(fadn.call(&mut store, (8, i64::MIN)).is_err());
        assert!(fadn.call(&mut store, (-1, 8)).is_err());

        let fia = instance
            .get_typed_func::<(i64, i64), i32>(&store, "ia")
            .expect("ia");
        assert_eq!(fia.call(&mut store, (0, 1)).expect("ia1"), 1);
        assert_eq!(fia.call(&mut store, (1, 1)).expect("ia2"), 1);
        assert_eq!(fia.call(&mut store, (-1, 1)).expect("ia3"), 1);
        assert_eq!(fia.call(&mut store, (0, 8)).expect("ia4"), 1);
        assert_eq!(fia.call(&mut store, (1, 8)).expect("ia5"), 0);
        assert_eq!(fia.call(&mut store, (8, 8)).expect("ia6"), 1);
        assert_eq!(fia.call(&mut store, (9, 8)).expect("ia7"), 0);
        assert_eq!(fia.call(&mut store, (-8, 8)).expect("ia8"), 1);
        assert_eq!(fia.call(&mut store, (-9, 8)).expect("ia9"), 0);
        assert_eq!(fia.call(&mut store, (0, 4096)).expect("ia10"), 1);
        assert_eq!(fia.call(&mut store, (1, 4096)).expect("ia11"), 0);
        assert_eq!(fia.call(&mut store, (8, 4096)).expect("ia12"), 0);
        assert_eq!(fia.call(&mut store, (9, 4096)).expect("ia13"), 0);
        assert_eq!(fia.call(&mut store, (4096, 4096)).expect("ia14"), 1);
        assert_eq!(fia.call(&mut store, (-4096, 4096)).expect("ia15"), 1);
        assert_eq!(fia.call(&mut store, (i64::MIN, 4096)).expect("ia16"), 1);
        assert!(fia.call(&mut store, (0, 6)).is_err());
        assert!(fia.call(&mut store, (8, 0)).is_err());
        assert!(fia.call(&mut store, (8, -8)).is_err());
        assert!(fia.call(&mut store, (8, i64::MIN)).is_err());
    }
}
