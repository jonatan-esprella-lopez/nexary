#![forbid(unsafe_code)]

//! `nex-codegen-rust`: Generación de código Rust seguro (`#![forbid(unsafe_code)]`)
//! a partir de MIR validado, sin interpolación de fuente no validado.
//! Incluye `emit_rust` (programas CLI) y `emit_rust_app` (compilación AOT de bloques `app` a `CanvasApp`).

use nex_mir::{MirProgram, ProofAnnotations};
mod builtins;
use builtins::emit_builtin;
mod fbip;
pub use fbip::FbipStats;
use nex_sema::{
    borrowed_root, BuiltinOp, Effect, FnId, HirApp, HirEnum, HirExpr, HirExprKind, HirFn,
    HirPattern, HirStmt, HirStmtKind, HirStruct, HirTestMock, HirViewItem, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, Span, UnaryOp};
use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

/// Runtime for `read_file` / `write_file`. Paths are confined to the working directory, with the
/// same rules as `nex_shield::FileGrant::resolve_relative`.
const FILE_RUNTIME: &str = r#"
#[allow(dead_code)]
mod nex_files {
    use std::path::{Component, Path, PathBuf};

    fn resolve(path: &str) -> Result<PathBuf, String> {
        let root = std::env::current_dir().and_then(std::fs::canonicalize).map_err(|e| e.to_string())?;
        let mut full = root.clone();
        for comp in Path::new(path).components() {
            match comp {
                Component::Normal(part) if !part.to_string_lossy().contains(['\\', ':']) => full.push(part),
                Component::CurDir => {}
                _ => return Err(format!("ruta no permitida: '{path}'")),
            }
        }
        let existing = full.ancestors().find(|p| p.symlink_metadata().is_ok()).unwrap_or(&root);
        let real = std::fs::canonicalize(existing).map_err(|e| e.to_string())?;
        if real.starts_with(&root) {
            Ok(full)
        } else {
            Err(format!("ruta no permitida: '{path}'"))
        }
    }

    pub fn nex_read_file(path: &str) -> Result<String, String> {
        std::fs::read_to_string(resolve(path)?).map_err(|e| e.to_string())
    }

    pub fn nex_write_file(path: &str, contents: &str) -> Result<i64, String> {
        std::fs::write(resolve(path)?, contents).map_err(|e| e.to_string())?;
        Ok(contents.len() as i64)
    }
}
#[allow(unused_imports)]
use nex_files::{nex_read_file, nex_write_file};
"#;

const STDIN_RUNTIME: &str = r#"
#[allow(dead_code)]
fn nex_read_stdin() -> Result<String, String> {
    std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())
}
"#;

const CLOCK_RUNTIME: &str = r#"
#[allow(dead_code)]
fn nex_clock_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
"#;

const HTTP_RUNTIME: &str = r#"
#[allow(dead_code)]
fn nex_http_status(_url: &str) -> Result<i64, String> {
    Err(String::from("http_status requiere host runtime con capability net"))
}
"#;

const JSON_RUNTIME: &str = r#"
#[allow(dead_code)]
mod nex_json {
    fn unescape(s: &str) -> Result<String, String> {
        let bytes = s.as_bytes();
        if bytes.len() < 2 || bytes[0] != b'"' || bytes[bytes.len() - 1] != b'"' {
            return Err(format!("json: se esperaba string, recibido '{s}'"));
        }
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('b') => out.push('\u{0008}'),
                Some('f') => out.push('\u{000C}'),
                Some('u') => {
                    let mut hex = String::with_capacity(4);
                    for _ in 0..4 {
                        match chars.next() {
                            Some(h) if h.is_ascii_hexdigit() => hex.push(h),
                            _ => return Err("json: escape \\uXXXX inválido".to_string()),
                        }
                    }
                    let code = u32::from_str_radix(&hex, 16)
                        .map_err(|_| "json: escape \\uXXXX inválido".to_string())?;
                    let ch = char::from_u32(code)
                        .ok_or_else(|| "json: código Unicode inválido".to_string())?;
                    out.push(ch);
                }
                _ => return Err("json: secuencia de escape inválida".to_string()),
            }
        }
        Ok(out)
    }
    fn skip_ws(b: &[u8], mut i: usize) -> usize {
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
        }
        i
    }
    fn scan_string(b: &[u8], start: usize) -> Result<usize, String> {
        if start >= b.len() || b[start] != b'"' {
            return Err("json: se esperaba '\"'".to_string());
        }
        let mut i = start + 1;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 2,
                b'"' => return Ok(i + 1),
                _ => i += 1,
            }
        }
        Err("json: string sin cerrar".to_string())
    }
    fn scan_value(b: &[u8], start: usize) -> Result<usize, String> {
        if start >= b.len() {
            return Err("json: valor inesperado al final".to_string());
        }
        match b[start] {
            b'"' => scan_string(b, start),
            b'{' | b'[' => {
                let mut depth = 0usize;
                let mut i = start;
                while i < b.len() {
                    match b[i] {
                        b'"' => {
                            i = scan_string(b, i)?;
                            continue;
                        }
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                return Ok(i + 1);
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                Err("json: objeto o arreglo sin cerrar".to_string())
            }
            _ => {
                let mut i = start;
                while i < b.len()
                    && !matches!(b[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
                {
                    i += 1;
                }
                if i == start {
                    Err("json: valor vacío".to_string())
                } else {
                    Ok(i)
                }
            }
        }
    }
    fn find_field<'a>(raw: &'a str, key: &str) -> Result<&'a str, String> {
        let trimmed = raw.trim();
        let b = trimmed.as_bytes();
        if b.len() < 2 || b[0] != b'{' || b[b.len() - 1] != b'}' {
            return Err("json: se esperaba objeto '{...}'".to_string());
        }
        let mut i = 1usize;
        loop {
            i = skip_ws(b, i);
            if i >= b.len() || b[i] == b'}' {
                break;
            }
            let k_end = scan_string(b, i)?;
            let k_str = unescape(&trimmed[i..k_end])?;
            i = skip_ws(b, k_end);
            if i >= b.len() || b[i] != b':' {
                return Err("json: se esperaba ':' tras clave".to_string());
            }
            i = skip_ws(b, i + 1);
            let v_end = scan_value(b, i)?;
            if k_str == key {
                return Ok(trimmed[i..v_end].trim());
            }
            i = skip_ws(b, v_end);
            if i < b.len() && b[i] == b',' {
                i += 1;
                continue;
            }
            if i < b.len() && b[i] == b'}' {
                break;
            }
            return Err("json: se esperaba ',' o '}'".to_string());
        }
        Err(format!("json: clave no encontrada '{key}'"))
    }
    pub fn nex_json_get_raw(raw: &str, key: &str) -> Result<String, String> {
        find_field(raw, key).map(ToString::to_string)
    }
    pub fn nex_json_get_str(raw: &str, key: &str) -> Result<String, String> {
        unescape(find_field(raw, key)?)
    }
    pub fn nex_json_get_i64(raw: &str, key: &str) -> Result<i64, String> {
        let val = find_field(raw, key)?;
        val.parse::<i64>()
            .map_err(|_| format!("json: entero i64 inválido para '{key}': '{val}'"))
    }
    pub fn nex_json_get_f64(raw: &str, key: &str) -> Result<f64, String> {
        let val = find_field(raw, key)?;
        let parsed = val
            .parse::<f64>()
            .map_err(|_| format!("json: número f64 inválido para '{key}': '{val}'"))?;
        if !parsed.is_finite() {
            return Err(format!("json: número no finito para '{key}'"));
        }
        Ok(parsed)
    }
    pub fn nex_json_get_bool(raw: &str, key: &str) -> Result<bool, String> {
        match find_field(raw, key)? {
            "true" => Ok(true),
            "false" => Ok(false),
            val => Err(format!("json: booleano inválido para '{key}': '{val}'")),
        }
    }
}
#[allow(unused_imports)]
use nex_json::{
    nex_json_get_bool, nex_json_get_f64, nex_json_get_i64, nex_json_get_raw, nex_json_get_str,
};
"#;

#[derive(Default, Clone)]
struct EmitCtx {
    state_symbols: HashSet<SymbolId>,
    /// Parameters passed by Rust reference (`inout` as `&mut T`, `ref` as `&T`).
    inout_symbols: HashSet<SymbolId>,
    param_refs: Rc<Vec<Vec<bool>>>,
    use_sqlite_kv: bool,
    in_async_fn: bool,
    fbip_rewrites: Rc<Cell<usize>>,
    proven_fast: bool,
    proofs: Rc<ProofAnnotations>,
    current_fn_id: Option<FnId>,
    in_contract: bool,
    elided_checks: Rc<Cell<usize>>,
}

fn param_refs_by_fn(mir: &MirProgram) -> Rc<Vec<Vec<bool>>> {
    Rc::new(
        mir.hir
            .functions
            .iter()
            .map(|f| f.param_refs.clone())
            .collect(),
    )
}

impl EmitCtx {
    fn var_expr(&self, sid: SymbolId) -> String {
        if self.state_symbols.contains(&sid) {
            format!("self.v{}", sid.0)
        } else {
            format!("v{}", sid.0)
        }
    }

    fn arith_elided(&self, span: Span) -> bool {
        if !self.proven_fast || self.in_contract {
            return false;
        }
        let Some(fid) = self.current_fn_id else {
            return false;
        };
        if self.proofs.is_arith_proven_safe(fid, span) {
            self.elided_checks.set(self.elided_checks.get() + 1);
            true
        } else {
            false
        }
    }

    fn div_elided(&self, span: Span) -> bool {
        if !self.proven_fast || self.in_contract {
            return false;
        }
        let Some(fid) = self.current_fn_id else {
            return false;
        };
        if self.proofs.is_div_proven_safe(fid, span) {
            self.elided_checks.set(self.elided_checks.get() + 1);
            true
        } else {
            false
        }
    }
}

fn type_has_f64(ty: TypeId, structs: &[HirStruct], enums: &[HirEnum], depth: usize) -> bool {
    if depth > 16 {
        return true;
    }
    match ty {
        TypeId::F64 | TypeId::F32 | TypeId::OptionF64 | TypeId::ListF64 | TypeId::MapStringF64 => {
            true
        }
        TypeId::Struct(sid)
        | TypeId::OptionStruct(sid)
        | TypeId::ResultStruct(sid)
        | TypeId::ListStruct(sid) => structs.get(sid.0 as usize).is_some_and(|s| {
            s.fields
                .iter()
                .any(|(_, ft)| type_has_f64(*ft, structs, enums, depth + 1))
        }),
        TypeId::Enum(eid)
        | TypeId::OptionEnum(eid)
        | TypeId::ResultEnum(eid)
        | TypeId::ListEnum(eid) => enums.get(eid.0 as usize).is_some_and(|e| {
            e.variants
                .iter()
                .filter_map(|v| v.payload)
                .any(|pt| type_has_f64(pt, structs, enums, depth + 1))
        }),
        _ => false,
    }
}

fn struct_derives(st: &HirStruct, structs: &[HirStruct], enums: &[HirEnum]) -> &'static str {
    if st
        .fields
        .iter()
        .any(|(_, fty)| type_has_f64(*fty, structs, enums, 0))
    {
        "#[allow(non_snake_case)]\n#[derive(Debug, Clone, PartialEq)]"
    } else {
        "#[allow(non_snake_case)]\n#[derive(Debug, Clone, PartialEq, Eq)]"
    }
}

fn enum_derives(en: &HirEnum, structs: &[HirStruct], enums: &[HirEnum]) -> &'static str {
    let is_unit = en.is_unit_only();
    let has_f64 = en
        .variants
        .iter()
        .filter_map(|v| v.payload)
        .any(|pt| type_has_f64(pt, structs, enums, 0));
    match (is_unit, has_f64) {
        (true, _) => "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        (false, true) => "#[derive(Debug, Clone, PartialEq)]",
        (false, false) => "#[derive(Debug, Clone, PartialEq, Eq)]",
    }
}

fn program_uses_sha256(mir: &MirProgram) -> bool {
    stmts_use_sha256(&mir.hir.main_stmts)
        || mir.hir.functions.iter().any(|f| stmts_use_sha256(&f.body))
        || mir
            .hir
            .apps
            .iter()
            .any(|a| a.handlers.iter().any(|h| stmts_use_sha256(&h.body)))
        || mir.hir.tests.iter().any(|t| stmts_use_sha256(&t.body))
}

fn stmts_use_sha256(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Let { expr, .. }
        | HirStmtKind::Assign { expr, .. }
        | HirStmtKind::FieldAssign { expr, .. }
        | HirStmtKind::Print(expr)
        | HirStmtKind::Assert(expr)
        | HirStmtKind::Expr(expr) => expr_uses_sha256(expr),
        HirStmtKind::AssertEq { left, right } => expr_uses_sha256(left) || expr_uses_sha256(right),
        HirStmtKind::IndexAssign { index, expr, .. } => {
            expr_uses_sha256(index) || expr_uses_sha256(expr)
        }
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => expr_uses_sha256(cond) || stmts_use_sha256(then_stmts) || stmts_use_sha256(else_stmts),
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            expr_uses_sha256(cond)
                || invariants.iter().any(expr_uses_sha256)
                || decreases.as_ref().is_some_and(expr_uses_sha256)
                || stmts_use_sha256(body)
        }
        HirStmtKind::For { iter, body, .. } => expr_uses_sha256(iter) || stmts_use_sha256(body),
        HirStmtKind::ForRange {
            start, end, body, ..
        } => expr_uses_sha256(start) || expr_uses_sha256(end) || stmts_use_sha256(body),
        HirStmtKind::Match { scrutinee, arms } => {
            expr_uses_sha256(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_sha256) || stmts_use_sha256(&a.body)
                })
        }
        HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => stmts_use_sha256(body),
        HirStmtKind::Return(Some(e)) => expr_uses_sha256(e),
        HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => false,
    })
}

fn expr_uses_sha256(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Builtin { op, args } => {
            matches!(op, BuiltinOp::Sha256Hex) || args.iter().any(expr_uses_sha256)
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
        | HirExprKind::Await(operand) => expr_uses_sha256(operand),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_uses_sha256(left) || expr_uses_sha256(right),
        HirExprKind::Call { args, .. } | HirExprKind::ListLit(args) => {
            args.iter().any(expr_uses_sha256)
        }
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_uses_sha256(k) || expr_uses_sha256(v)),
        HirExprKind::StructInit { fields, .. } => fields.iter().any(|(_, e)| expr_uses_sha256(e)),
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_uses_sha256(p),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => expr_uses_sha256(cond) || expr_uses_sha256(then_expr) || expr_uses_sha256(else_expr),
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_uses_sha256(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_sha256) || expr_uses_sha256(&a.body)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_uses_sha256(list) || expr_uses_sha256(body)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => expr_uses_sha256(list) || expr_uses_sha256(init) || expr_uses_sha256(body),
        _ => false,
    }
}

fn program_uses_channel(mir: &MirProgram) -> bool {
    mir.hir
        .symbols
        .iter()
        .any(|s| matches!(s.ty, TypeId::ChannelI64 | TypeId::ChannelString))
        || stmts_use_channel(&mir.hir.main_stmts)
        || mir.hir.functions.iter().any(|f| stmts_use_channel(&f.body))
        || mir
            .hir
            .apps
            .iter()
            .any(|a| a.handlers.iter().any(|h| stmts_use_channel(&h.body)))
        || mir.hir.tests.iter().any(|t| stmts_use_channel(&t.body))
}

fn stmts_use_channel(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Let { ty, expr, .. } => {
            matches!(*ty, TypeId::ChannelI64 | TypeId::ChannelString) || expr_uses_channel(expr)
        }
        HirStmtKind::Assign { expr, .. }
        | HirStmtKind::FieldAssign { expr, .. }
        | HirStmtKind::Print(expr)
        | HirStmtKind::Assert(expr)
        | HirStmtKind::Expr(expr) => expr_uses_channel(expr),
        HirStmtKind::AssertEq { left, right } => {
            expr_uses_channel(left) || expr_uses_channel(right)
        }
        HirStmtKind::IndexAssign { index, expr, .. } => {
            expr_uses_channel(index) || expr_uses_channel(expr)
        }
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => {
            expr_uses_channel(cond)
                || stmts_use_channel(then_stmts)
                || stmts_use_channel(else_stmts)
        }
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            expr_uses_channel(cond)
                || invariants.iter().any(expr_uses_channel)
                || decreases.as_ref().is_some_and(expr_uses_channel)
                || stmts_use_channel(body)
        }
        HirStmtKind::For { iter, body, .. } => expr_uses_channel(iter) || stmts_use_channel(body),
        HirStmtKind::ForRange {
            start, end, body, ..
        } => expr_uses_channel(start) || expr_uses_channel(end) || stmts_use_channel(body),
        HirStmtKind::Match { scrutinee, arms } => {
            expr_uses_channel(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_channel) || stmts_use_channel(&a.body)
                })
        }
        HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => stmts_use_channel(body),
        HirStmtKind::Return(Some(e)) => expr_uses_channel(e),
        HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => false,
    })
}

fn expr_uses_channel(expr: &HirExpr) -> bool {
    if matches!(expr.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
        return true;
    }
    match &expr.kind {
        HirExprKind::Builtin { op, args } => {
            matches!(
                op,
                BuiltinOp::ChannelNew
                    | BuiltinOp::ChannelStrNew
                    | BuiltinOp::ChanSend
                    | BuiltinOp::ChanTrySend
                    | BuiltinOp::ChanRecv
                    | BuiltinOp::ChanTryRecv
                    | BuiltinOp::ChanSelectRecv
                    | BuiltinOp::ChanLen
                    | BuiltinOp::ChanIsClosed
                    | BuiltinOp::ChanClose
            ) || args.iter().any(expr_uses_channel)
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
        | HirExprKind::Await(operand) => expr_uses_channel(operand),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_uses_channel(left) || expr_uses_channel(right),
        HirExprKind::Call { args, .. } | HirExprKind::ListLit(args) => {
            args.iter().any(expr_uses_channel)
        }
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_uses_channel(k) || expr_uses_channel(v)),
        HirExprKind::StructInit { fields, .. } => fields.iter().any(|(_, e)| expr_uses_channel(e)),
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_uses_channel(p),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_uses_channel(cond) || expr_uses_channel(then_expr) || expr_uses_channel(else_expr)
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_uses_channel(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_channel) || expr_uses_channel(&a.body)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_uses_channel(list) || expr_uses_channel(body)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => expr_uses_channel(list) || expr_uses_channel(init) || expr_uses_channel(body),
        _ => false,
    }
}

fn program_uses_cancel_token(mir: &MirProgram) -> bool {
    mir.hir.symbols.iter().any(|s| s.ty == TypeId::CancelToken)
        || stmts_use_cancel_token(&mir.hir.main_stmts)
        || mir
            .hir
            .functions
            .iter()
            .any(|f| stmts_use_cancel_token(&f.body))
        || mir
            .hir
            .apps
            .iter()
            .any(|a| a.handlers.iter().any(|h| stmts_use_cancel_token(&h.body)))
        || mir
            .hir
            .tests
            .iter()
            .any(|t| stmts_use_cancel_token(&t.body))
}

fn stmts_use_cancel_token(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Let { ty, expr, .. } => {
            *ty == TypeId::CancelToken || expr_uses_cancel_token(expr)
        }
        HirStmtKind::Assign { expr, .. }
        | HirStmtKind::FieldAssign { expr, .. }
        | HirStmtKind::Print(expr)
        | HirStmtKind::Assert(expr)
        | HirStmtKind::Expr(expr) => expr_uses_cancel_token(expr),
        HirStmtKind::AssertEq { left, right } => {
            expr_uses_cancel_token(left) || expr_uses_cancel_token(right)
        }
        HirStmtKind::IndexAssign { index, expr, .. } => {
            expr_uses_cancel_token(index) || expr_uses_cancel_token(expr)
        }
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => {
            expr_uses_cancel_token(cond)
                || stmts_use_cancel_token(then_stmts)
                || stmts_use_cancel_token(else_stmts)
        }
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            expr_uses_cancel_token(cond)
                || invariants.iter().any(expr_uses_cancel_token)
                || decreases.as_ref().is_some_and(expr_uses_cancel_token)
                || stmts_use_cancel_token(body)
        }
        HirStmtKind::For { iter, body, .. } => {
            expr_uses_cancel_token(iter) || stmts_use_cancel_token(body)
        }
        HirStmtKind::ForRange {
            start, end, body, ..
        } => {
            expr_uses_cancel_token(start)
                || expr_uses_cancel_token(end)
                || stmts_use_cancel_token(body)
        }
        HirStmtKind::Match { scrutinee, arms } => {
            expr_uses_cancel_token(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_cancel_token)
                        || stmts_use_cancel_token(&a.body)
                })
        }
        HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => stmts_use_cancel_token(body),
        HirStmtKind::Return(Some(e)) => expr_uses_cancel_token(e),
        HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => false,
    })
}

fn expr_uses_cancel_token(expr: &HirExpr) -> bool {
    if expr.ty == TypeId::CancelToken {
        return true;
    }
    match &expr.kind {
        HirExprKind::Builtin { op, args } => {
            matches!(
                op,
                BuiltinOp::CancelTokenNew
                    | BuiltinOp::CancelChild
                    | BuiltinOp::Cancel
                    | BuiltinOp::IsCancelled
            ) || args.iter().any(expr_uses_cancel_token)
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
        | HirExprKind::Await(operand) => expr_uses_cancel_token(operand),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_uses_cancel_token(left) || expr_uses_cancel_token(right),
        HirExprKind::Call { args, .. } | HirExprKind::ListLit(args) => {
            args.iter().any(expr_uses_cancel_token)
        }
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_uses_cancel_token(k) || expr_uses_cancel_token(v)),
        HirExprKind::StructInit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_uses_cancel_token(e))
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_uses_cancel_token(p),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_uses_cancel_token(cond)
                || expr_uses_cancel_token(then_expr)
                || expr_uses_cancel_token(else_expr)
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_uses_cancel_token(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_cancel_token)
                        || expr_uses_cancel_token(&a.body)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_uses_cancel_token(list) || expr_uses_cancel_token(body)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            expr_uses_cancel_token(list)
                || expr_uses_cancel_token(init)
                || expr_uses_cancel_token(body)
        }
        _ => false,
    }
}

fn program_uses_async(mir: &MirProgram) -> bool {
    mir.hir.functions.iter().any(|f| f.is_async)
        || mir.hir.symbols.iter().any(|s| s.ty.is_future())
        || stmts_use_async(&mir.hir.main_stmts)
        || mir.hir.functions.iter().any(|f| stmts_use_async(&f.body))
        || mir
            .hir
            .apps
            .iter()
            .any(|a| a.handlers.iter().any(|h| stmts_use_async(&h.body)))
        || mir.hir.tests.iter().any(|t| stmts_use_async(&t.body))
}

fn stmts_use_async(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Let { ty, expr, .. } => ty.is_future() || expr_uses_async(expr),
        HirStmtKind::Assign { expr, .. }
        | HirStmtKind::FieldAssign { expr, .. }
        | HirStmtKind::Print(expr)
        | HirStmtKind::Assert(expr)
        | HirStmtKind::Expr(expr) => expr_uses_async(expr),
        HirStmtKind::AssertEq { left, right } => expr_uses_async(left) || expr_uses_async(right),
        HirStmtKind::IndexAssign { index, expr, .. } => {
            expr_uses_async(index) || expr_uses_async(expr)
        }
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => expr_uses_async(cond) || stmts_use_async(then_stmts) || stmts_use_async(else_stmts),
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            expr_uses_async(cond)
                || invariants.iter().any(expr_uses_async)
                || decreases.as_ref().is_some_and(expr_uses_async)
                || stmts_use_async(body)
        }
        HirStmtKind::For { iter, body, .. } => expr_uses_async(iter) || stmts_use_async(body),
        HirStmtKind::ForRange {
            start, end, body, ..
        } => expr_uses_async(start) || expr_uses_async(end) || stmts_use_async(body),
        HirStmtKind::Match { scrutinee, arms } => {
            expr_uses_async(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_async) || stmts_use_async(&a.body)
                })
        }
        HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => stmts_use_async(body),
        HirStmtKind::Return(Some(e)) => expr_uses_async(e),
        HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => false,
    })
}

fn expr_uses_async(expr: &HirExpr) -> bool {
    if expr.ty.is_future() {
        return true;
    }
    match &expr.kind {
        HirExprKind::Await(_) => true,
        HirExprKind::Builtin { op, args } => {
            matches!(
                op,
                BuiltinOp::AsyncYield
                    | BuiltinOp::AsyncJoin2
                    | BuiltinOp::AsyncHttpGet
                    | BuiltinOp::AsyncTcpRoundtrip
            ) || args.iter().any(expr_uses_async)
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
        | HirExprKind::Try(operand) => expr_uses_async(operand),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_uses_async(left) || expr_uses_async(right),
        HirExprKind::Call { args, .. } | HirExprKind::ListLit(args) => {
            args.iter().any(expr_uses_async)
        }
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_uses_async(k) || expr_uses_async(v)),
        HirExprKind::StructInit { fields, .. } => fields.iter().any(|(_, e)| expr_uses_async(e)),
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_uses_async(p),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => expr_uses_async(cond) || expr_uses_async(then_expr) || expr_uses_async(else_expr),
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_uses_async(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_async) || expr_uses_async(&a.body)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_uses_async(list) || expr_uses_async(body)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => expr_uses_async(list) || expr_uses_async(init) || expr_uses_async(body),
        _ => false,
    }
}

fn collect_spawn_captures(stmts: &[HirStmt]) -> Vec<SymbolId> {
    let mut defined = HashSet::new();
    let mut used = BTreeSet::new();
    collect_stmts_vars(stmts, &mut defined, &mut used);
    used.into_iter().collect()
}

fn collect_stmts_vars(
    stmts: &[HirStmt],
    defined: &mut HashSet<SymbolId>,
    used: &mut BTreeSet<SymbolId>,
) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { symbol, expr, .. } => {
                collect_expr_vars(expr, defined, used);
                defined.insert(*symbol);
            }
            HirStmtKind::Assign { symbol, expr }
            | HirStmtKind::FieldAssign { symbol, expr, .. } => {
                if !defined.contains(symbol) {
                    used.insert(*symbol);
                }
                collect_expr_vars(expr, defined, used);
            }
            HirStmtKind::IndexAssign {
                symbol,
                index,
                expr,
                ..
            } => {
                if !defined.contains(symbol) {
                    used.insert(*symbol);
                }
                collect_expr_vars(index, defined, used);
                collect_expr_vars(expr, defined, used);
            }
            HirStmtKind::Print(e) | HirStmtKind::Assert(e) | HirStmtKind::Expr(e) => {
                collect_expr_vars(e, defined, used);
            }
            HirStmtKind::AssertEq { left, right } => {
                collect_expr_vars(left, defined, used);
                collect_expr_vars(right, defined, used);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_expr_vars(cond, defined, used);
                let mut then_def = defined.clone();
                collect_stmts_vars(then_stmts, &mut then_def, used);
                let mut else_def = defined.clone();
                collect_stmts_vars(else_stmts, &mut else_def, used);
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                collect_expr_vars(cond, defined, used);
                for inv in invariants {
                    collect_expr_vars(inv, defined, used);
                }
                if let Some(dec) = decreases {
                    collect_expr_vars(dec, defined, used);
                }
                let mut body_def = defined.clone();
                collect_stmts_vars(body, &mut body_def, used);
            }
            HirStmtKind::For {
                var, iter, body, ..
            } => {
                collect_expr_vars(iter, defined, used);
                let mut body_def = defined.clone();
                body_def.insert(*var);
                collect_stmts_vars(body, &mut body_def, used);
            }
            HirStmtKind::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                collect_expr_vars(start, defined, used);
                collect_expr_vars(end, defined, used);
                let mut body_def = defined.clone();
                body_def.insert(*var);
                collect_stmts_vars(body, &mut body_def, used);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_expr_vars(scrutinee, defined, used);
                for arm in arms {
                    let mut arm_def = defined.clone();
                    collect_pattern_defs(&arm.pattern, &mut arm_def);
                    if let Some(g) = &arm.guard {
                        collect_expr_vars(g, &arm_def, used);
                    }
                    collect_stmts_vars(&arm.body, &mut arm_def, used);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                let mut sub_def = defined.clone();
                collect_stmts_vars(body, &mut sub_def, used);
            }
            HirStmtKind::Return(Some(e)) => collect_expr_vars(e, defined, used),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_expr_vars(expr: &HirExpr, defined: &HashSet<SymbolId>, used: &mut BTreeSet<SymbolId>) {
    match &expr.kind {
        HirExprKind::Var(sid) | HirExprKind::InoutVar(sid) => {
            if !defined.contains(sid) {
                used.insert(*sid);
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
        | HirExprKind::Await(operand) => collect_expr_vars(operand, defined, used),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_expr_vars(left, defined, used);
            collect_expr_vars(right, defined, used);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_expr_vars(a, defined, used);
            }
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_expr_vars(k, defined, used);
                collect_expr_vars(v, defined, used);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, e) in fields {
                collect_expr_vars(e, defined, used);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_expr_vars(p, defined, used),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_expr_vars(cond, defined, used);
            collect_expr_vars(then_expr, defined, used);
            collect_expr_vars(else_expr, defined, used);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_expr_vars(scrutinee, defined, used);
            for arm in arms {
                let mut sub_def = defined.clone();
                collect_pattern_defs(&arm.pattern, &mut sub_def);
                if let Some(g) = &arm.guard {
                    collect_expr_vars(g, &sub_def, used);
                }
                collect_expr_vars(&arm.body, &sub_def, used);
            }
        }
        HirExprKind::ListMap {
            list, param, body, ..
        }
        | HirExprKind::ListFilter {
            list, param, body, ..
        }
        | HirExprKind::ListAny {
            list, param, body, ..
        }
        | HirExprKind::ListAll {
            list, param, body, ..
        }
        | HirExprKind::ListFind {
            list, param, body, ..
        } => {
            collect_expr_vars(list, defined, used);
            let mut sub_def = defined.clone();
            sub_def.insert(*param);
            collect_expr_vars(body, &sub_def, used);
        }
        HirExprKind::ListFold {
            list,
            init,
            acc,
            elem,
            body,
            ..
        } => {
            collect_expr_vars(list, defined, used);
            collect_expr_vars(init, defined, used);
            let mut sub_def = defined.clone();
            sub_def.insert(*acc);
            sub_def.insert(*elem);
            collect_expr_vars(body, &sub_def, used);
        }
        _ => {}
    }
}

fn emit_structs_and_fns(
    mir: &MirProgram,
    use_sqlite_kv: bool,
    fbip_rewrites: Rc<Cell<usize>>,
    proven_fast: bool,
    elided_checks: Rc<Cell<usize>>,
    out: &mut String,
) {
    if program_uses_sha256(mir) {
        out.push_str(
            "fn nex_sha256_hex(data: &[u8]) -> String {\n\
             \x20   const K: [u32; 64] = [\n\
             \x20       0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,\n\
             \x20       0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,\n\
             \x20       0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,\n\
             \x20       0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,\n\
             \x20       0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,\n\
             \x20       0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,\n\
             \x20       0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,\n\
             \x20       0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,\n\
             \x20   ];\n\
             \x20   let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];\n\
             \x20   let bit_len = (data.len() as u64).wrapping_mul(8);\n\
             \x20   let mut msg = Vec::with_capacity(data.len() + 72);\n\
             \x20   msg.extend_from_slice(data);\n\
             \x20   msg.push(0x80);\n\
             \x20   while (msg.len() % 64) != 56 { msg.push(0); }\n\
             \x20   msg.extend_from_slice(&bit_len.to_be_bytes());\n\
             \x20   for chunk in msg.chunks_exact(64) {\n\
             \x20       let mut w = [0u32; 64];\n\
             \x20       for i in 0..16 {\n\
             \x20           w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);\n\
             \x20       }\n\
             \x20       for i in 16..64 {\n\
             \x20           let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);\n\
             \x20           let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);\n\
             \x20           w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);\n\
             \x20       }\n\
             \x20       let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;\n\
             \x20       for i in 0..64 {\n\
             \x20           let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);\n\
             \x20           let ch = (e & f) ^ ((!e) & g);\n\
             \x20           let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);\n\
             \x20           let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);\n\
             \x20           let maj = (a & b) ^ (a & c) ^ (b & c);\n\
             \x20           let t2 = s0.wrapping_add(maj);\n\
             \x20           hh = g; g = f; f = e; e = d.wrapping_add(t1);\n\
             \x20           d = c; c = b; b = a; a = t1.wrapping_add(t2);\n\
             \x20       }\n\
             \x20       h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b);\n\
             \x20       h[2] = h[2].wrapping_add(c); h[3] = h[3].wrapping_add(d);\n\
             \x20       h[4] = h[4].wrapping_add(e); h[5] = h[5].wrapping_add(f);\n\
             \x20       h[6] = h[6].wrapping_add(g); h[7] = h[7].wrapping_add(hh);\n\
             \x20   }\n\
             \x20   const HEX: &[u8; 16] = b\"0123456789abcdef\";\n\
             \x20   let mut out = String::with_capacity(64);\n\
             \x20   for word in h {\n\
             \x20       for b in word.to_be_bytes() {\n\
             \x20           out.push(HEX[(b >> 4) as usize] as char);\n\
             \x20           out.push(HEX[(b & 0x0f) as usize] as char);\n\
             \x20       }\n\
             \x20   }\n\
             \x20   out\n\
             }\n\n",
        );
    }
    if program_uses_channel(mir) {
        out.push_str(
            "#[derive(Clone)]\n\
             struct NexChannel<T> {\n\
             \x20   cap: usize,\n\
             \x20   inner: std::sync::Arc<(\n\
             \x20       std::sync::Mutex<(std::collections::VecDeque<T>, bool)>,\n\
             \x20       std::sync::Condvar,\n\
             \x20       std::sync::Condvar,\n\
             \x20   )>,\n\
             }\n\
             impl<T> std::fmt::Debug for NexChannel<T> {\n\
             \x20   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n\
             \x20       if std::any::type_name::<T>().ends_with(\"String\") {\n\
             \x20           write!(f, \"Channel<String>\")\n\
             \x20       } else {\n\
             \x20           write!(f, \"Channel<i64>\")\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             impl<T> std::fmt::Display for NexChannel<T> {\n\
             \x20   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n\
             \x20       std::fmt::Debug::fmt(self, f)\n\
             \x20   }\n\
             }\n\
             impl<T> PartialEq for NexChannel<T> {\n\
             \x20   fn eq(&self, other: &Self) -> bool {\n\
             \x20       std::sync::Arc::ptr_eq(&self.inner, &other.inner)\n\
             \x20   }\n\
             }\n\
             impl<T> Eq for NexChannel<T> {}\n\
             impl<T> NexChannel<T> {\n\
             \x20   fn new(cap: i64) -> Self {\n\
             \x20       assert!((1..=1_000_000).contains(&cap), \"capacidad de canal inválida\");\n\
             \x20       Self {\n\
             \x20           cap: cap as usize,\n\
             \x20           inner: std::sync::Arc::new((\n\
             \x20               std::sync::Mutex::new((std::collections::VecDeque::new(), false)),\n\
             \x20               std::sync::Condvar::new(),\n\
             \x20               std::sync::Condvar::new(),\n\
             \x20           )),\n\
             \x20       }\n\
             \x20   }\n\
             \x20   fn send(&self, val: T) -> bool {\n\
             \x20       let (lock, not_full, not_empty) = &*self.inner;\n\
             \x20       let mut state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       while state.0.len() >= self.cap && !state.1 {\n\
             \x20           state = not_full.wait(state).expect(\"channel condvar poisoned\");\n\
             \x20       }\n\
             \x20       if state.1 {\n\
             \x20           return false;\n\
             \x20       }\n\
             \x20       state.0.push_back(val);\n\
             \x20       not_empty.notify_one();\n\
             \x20       true\n\
             \x20   }\n\
             \x20   fn try_send(&self, val: T) -> bool {\n\
             \x20       let (lock, _, not_empty) = &*self.inner;\n\
             \x20       let mut state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       if state.1 || state.0.len() >= self.cap {\n\
             \x20           return false;\n\
             \x20       }\n\
             \x20       state.0.push_back(val);\n\
             \x20       not_empty.notify_one();\n\
             \x20       true\n\
             \x20   }\n\
             \x20   fn select_recv(a: &Self, b: &Self) -> Option<T> {\n\
             \x20       loop {\n\
             \x20           if let Some(v) = a.try_recv() {\n\
             \x20               return Some(v);\n\
             \x20           }\n\
             \x20           if let Some(v) = b.try_recv() {\n\
             \x20               return Some(v);\n\
             \x20           }\n\
             \x20           if a.is_closed() && b.is_closed() {\n\
             \x20               if let Some(v) = a.try_recv() {\n\
             \x20                   return Some(v);\n\
             \x20               }\n\
             \x20               if let Some(v) = b.try_recv() {\n\
             \x20                   return Some(v);\n\
             \x20               }\n\
             \x20               return None;\n\
             \x20           }\n\
             \x20           std::thread::yield_now();\n\
             \x20           std::thread::sleep(std::time::Duration::from_micros(50));\n\
             \x20       }\n\
             \x20   }\n\
             \x20   fn recv(&self) -> Option<T> {\n\
             \x20       let (lock, not_full, not_empty) = &*self.inner;\n\
             \x20       let mut state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       while state.0.is_empty() && !state.1 {\n\
             \x20           state = not_empty.wait(state).expect(\"channel condvar poisoned\");\n\
             \x20       }\n\
             \x20       let val = state.0.pop_front();\n\
             \x20       if val.is_some() {\n\
             \x20           not_full.notify_one();\n\
             \x20       }\n\
             \x20       val\n\
             \x20   }\n\
             \x20   fn try_recv(&self) -> Option<T> {\n\
             \x20       let (lock, not_full, _) = &*self.inner;\n\
             \x20       let mut state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       let val = state.0.pop_front();\n\
             \x20       if val.is_some() {\n\
             \x20           not_full.notify_one();\n\
             \x20       }\n\
             \x20       val\n\
             \x20   }\n\
             \x20   fn len(&self) -> i64 {\n\
             \x20       let (lock, _, _) = &*self.inner;\n\
             \x20       let state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       state.0.len() as i64\n\
             \x20   }\n\
             \x20   fn is_closed(&self) -> bool {\n\
             \x20       let (lock, _, _) = &*self.inner;\n\
             \x20       let state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       state.1\n\
             \x20   }\n\
             \x20   fn close(&self) {\n\
             \x20       let (lock, not_full, not_empty) = &*self.inner;\n\
             \x20       let mut state = lock.lock().expect(\"channel mutex poisoned\");\n\
             \x20       state.1 = true;\n\
             \x20       not_full.notify_all();\n\
             \x20       not_empty.notify_all();\n\
             \x20   }\n\
             }\n\n",
        );
    }
    if program_uses_cancel_token(mir) {
        out.push_str(
            "#[derive(Clone)]\n\
             struct NexCancelToken {\n\
             \x20   flag: std::sync::Arc<std::sync::atomic::AtomicBool>,\n\
             \x20   parent: Option<Box<NexCancelToken>>,\n\
             }\n\
             impl std::fmt::Debug for NexCancelToken {\n\
             \x20   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n\
             \x20       write!(f, \"CancelToken\")\n\
             \x20   }\n\
             }\n\
             impl std::fmt::Display for NexCancelToken {\n\
             \x20   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n\
             \x20       write!(f, \"CancelToken\")\n\
             \x20   }\n\
             }\n\
             impl PartialEq for NexCancelToken {\n\
             \x20   fn eq(&self, other: &Self) -> bool {\n\
             \x20       std::sync::Arc::ptr_eq(&self.flag, &other.flag)\n\
             \x20   }\n\
             }\n\
             impl Eq for NexCancelToken {}\n\
             impl NexCancelToken {\n\
             \x20   fn new() -> Self {\n\
             \x20       Self {\n\
             \x20           flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),\n\
             \x20           parent: None,\n\
             \x20       }\n\
             \x20   }\n\
             \x20   fn child(&self) -> Self {\n\
             \x20       Self {\n\
             \x20           flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),\n\
             \x20           parent: Some(Box::new(self.clone())),\n\
             \x20       }\n\
             \x20   }\n\
             \x20   fn cancel(&self) {\n\
             \x20       self.flag.store(true, std::sync::atomic::Ordering::SeqCst);\n\
             \x20   }\n\
             \x20   fn is_cancelled(&self) -> bool {\n\
             \x20       self.flag.load(std::sync::atomic::Ordering::SeqCst)\n\
             \x20           || self.parent.as_deref().is_some_and(|p| p.is_cancelled())\n\
             \x20   }\n\
             }\n\n",
        );
    }
    if mir.hir.inferred_effects.effects.contains(&Effect::Fs) {
        if use_sqlite_kv {
            out.push_str(
                "std::thread_local! {\n\
                 \x20   static NEX_SQLITE_KV: std::cell::RefCell<Option<nex_core::storage::SqliteKvStore>> = const { std::cell::RefCell::new(None) };\n\
                 }\n\n\
                 pub fn set_sqlite_store(store: nex_core::storage::SqliteKvStore) {\n\
                 \x20   NEX_SQLITE_KV.with(|slot| {\n\
                 \x20       *slot.borrow_mut() = Some(store);\n\
                 \x20   });\n\
                 }\n\n\
                 pub fn clear_sqlite_store() {\n\
                 \x20   NEX_SQLITE_KV.with(|slot| {\n\
                 \x20       *slot.borrow_mut() = None;\n\
                 \x20   });\n\
                 }\n\n\
                 fn nex_kv_put(key: &str, value: i64) -> i64 {\n\
                 \x20   NEX_SQLITE_KV.with(|slot| {\n\
                 \x20       let mut guard = slot.borrow_mut();\n\
                 \x20       if guard.is_none() {\n\
                 \x20           *guard = Some(nex_core::storage::SqliteKvStore::open_in_memory().expect(\"sqlite in-memory init\"));\n\
                 \x20       }\n\
                 \x20       if let Some(store) = guard.as_mut() {\n\
                 \x20           store.put(key, value).expect(\"sqlite kv put\");\n\
                 \x20       }\n\
                 \x20   });\n\
                 \x20   value\n\
                 }\n\n\
                 fn nex_kv_get(key: &str) -> Option<i64> {\n\
                 \x20   NEX_SQLITE_KV.with(|slot| {\n\
                 \x20       let guard = slot.borrow();\n\
                 \x20       match guard.as_ref() {\n\
                 \x20           Some(store) => store.get(key).expect(\"sqlite kv get\"),\n\
                 \x20           None => None,\n\
                 \x20       }\n\
                 \x20   })\n\
                 }\n\n",
            );
        } else {
            out.push_str(
                "std::thread_local! {\n\
                 \x20   static NEX_KV: std::cell::RefCell<std::collections::BTreeMap<String, i64>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };\n\
                 }\n\n",
            );
        }
    }
    if program_uses_async(mir) {
        out.push_str(
            "#[allow(dead_code)]\n\
             struct NexThreadWaker(std::thread::Thread);\n\
             impl std::task::Wake for NexThreadWaker {\n\
             \x20   fn wake(self: std::sync::Arc<Self>) {\n\
             \x20       self.0.unpark();\n\
             \x20   }\n\
             \x20   fn wake_by_ref(self: &std::sync::Arc<Self>) {\n\
             \x20       self.0.unpark();\n\
             \x20   }\n\
             }\n\
             #[allow(dead_code)]\n\
             fn nex_block_on<F: std::future::Future>(fut: F) -> F::Output {\n\
             \x20   let mut fut = Box::pin(fut);\n\
             \x20   let waker = std::task::Waker::from(std::sync::Arc::new(NexThreadWaker(std::thread::current())));\n\
             \x20   let mut cx = std::task::Context::from_waker(&waker);\n\
             \x20   loop {\n\
             \x20       match fut.as_mut().poll(&mut cx) {\n\
             \x20           std::task::Poll::Ready(val) => return val,\n\
             \x20           std::task::Poll::Pending => std::thread::park_timeout(std::time::Duration::from_millis(1)),\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             #[allow(dead_code)]\n\
             struct NexYieldNow(bool);\n\
             impl std::future::Future for NexYieldNow {\n\
             \x20   type Output = ();\n\
             \x20   fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {\n\
             \x20       if self.0 {\n\
             \x20           std::task::Poll::Ready(())\n\
             \x20       } else {\n\
             \x20           self.0 = true;\n\
             \x20           cx.waker().wake_by_ref();\n\
             \x20           std::task::Poll::Pending\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             #[allow(dead_code)]\n\
             struct NexJoin2<A: std::future::Future, B: std::future::Future> {\n\
             \x20   a: Option<std::pin::Pin<Box<A>>>,\n\
             \x20   b: Option<std::pin::Pin<Box<B>>>,\n\
             \x20   out_a: Option<A::Output>,\n\
             \x20   out_b: Option<B::Output>,\n\
             }\n\
             impl<A: std::future::Future, B: std::future::Future> Unpin for NexJoin2<A, B> {}\n\
             #[allow(dead_code)]\n\
             impl<A: std::future::Future, B: std::future::Future> NexJoin2<A, B> {\n\
             \x20   fn new(a: A, b: B) -> Self {\n\
             \x20       Self {\n\
             \x20           a: Some(Box::pin(a)),\n\
             \x20           b: Some(Box::pin(b)),\n\
             \x20           out_a: None,\n\
             \x20           out_b: None,\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             impl<A: std::future::Future, B: std::future::Future> std::future::Future for NexJoin2<A, B> {\n\
             \x20   type Output = (A::Output, B::Output);\n\
             \x20   fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {\n\
             \x20       let this = self.get_mut();\n\
             \x20       let ready_a = match this.a.as_mut() {\n\
             \x20           Some(fut_a) => match fut_a.as_mut().poll(cx) {\n\
             \x20               std::task::Poll::Ready(val) => Some(val),\n\
             \x20               std::task::Poll::Pending => None,\n\
             \x20           },\n\
             \x20           None => None,\n\
             \x20       };\n\
             \x20       if let Some(val) = ready_a {\n\
             \x20           this.out_a = Some(val);\n\
             \x20           this.a = None;\n\
             \x20       }\n\
             \x20       let ready_b = match this.b.as_mut() {\n\
             \x20           Some(fut_b) => match fut_b.as_mut().poll(cx) {\n\
             \x20               std::task::Poll::Ready(val) => Some(val),\n\
             \x20               std::task::Poll::Pending => None,\n\
             \x20           },\n\
             \x20           None => None,\n\
             \x20       };\n\
             \x20       if let Some(val) = ready_b {\n\
             \x20           this.out_b = Some(val);\n\
             \x20           this.b = None;\n\
             \x20       }\n\
             \x20       if this.out_a.is_some() && this.out_b.is_some() {\n\
             \x20           match (this.out_a.take(), this.out_b.take()) {\n\
             \x20               (Some(va), Some(vb)) => std::task::Poll::Ready((va, vb)),\n\
             \x20               _ => std::task::Poll::Pending,\n\
             \x20           }\n\
             \x20       } else {\n\
             \x20           std::task::Poll::Pending\n\
             \x20       }\n\
             \x20   }\n\
             }\n\
             #[allow(dead_code)]\n\
             async fn nex_async_tcp_roundtrip(host: String, port: i64, payload: String) -> Result<String, String> {\n\
             \x20   use std::io::{ErrorKind, Read, Write};\n\
             \x20   use std::net::{Shutdown, TcpStream, ToSocketAddrs};\n\
             \x20   use std::time::{Duration, Instant};\n\
             \x20   const MAX_BYTES: usize = 64 * 1024;\n\
             \x20   let port_u16 = u16::try_from(port).map_err(|_| format!(\"puerto TCP inválido: {port}\"))?;\n\
             \x20   let addr = (host.as_str(), port_u16)\n\
             \x20       .to_socket_addrs()\n\
             \x20       .map_err(|e| e.to_string())?\n\
             \x20       .next()\n\
             \x20       .ok_or_else(|| format!(\"sin dirección para {host}:{port_u16}\"))?;\n\
             \x20   let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))\n\
             \x20       .map_err(|e| e.to_string())?;\n\
             \x20   stream.set_nonblocking(true).map_err(|e| e.to_string())?;\n\
             \x20   let deadline = Instant::now() + Duration::from_secs(5);\n\
             \x20   let bytes = payload.as_bytes();\n\
             \x20   let mut written = 0usize;\n\
             \x20   while written < bytes.len() {\n\
             \x20       match stream.write(&bytes[written..]) {\n\
             \x20           Ok(0) => return Err(\"conexión cerrada al escribir\".to_string()),\n\
             \x20           Ok(n) => written += n,\n\
             \x20           Err(ref e) if e.kind() == ErrorKind::WouldBlock => {\n\
             \x20               if Instant::now() >= deadline {\n\
             \x20                   return Err(\"timeout de escritura TCP\".to_string());\n\
             \x20               }\n\
             \x20               NexYieldNow(false).await;\n\
             \x20           }\n\
             \x20           Err(ref e) if e.kind() == ErrorKind::Interrupted => continue,\n\
             \x20           Err(e) => return Err(e.to_string()),\n\
             \x20       }\n\
             \x20   }\n\
             \x20   let _ = stream.shutdown(Shutdown::Write);\n\
             \x20   let mut out = Vec::new();\n\
             \x20   let mut chunk = [0u8; 4096];\n\
             \x20   while out.len() < MAX_BYTES {\n\
             \x20       match stream.read(&mut chunk) {\n\
             \x20           Ok(0) => break,\n\
             \x20           Ok(n) => {\n\
             \x20               let rem = MAX_BYTES - out.len();\n\
             \x20               out.extend_from_slice(&chunk[..n.min(rem)]);\n\
             \x20           }\n\
             \x20           Err(ref e) if e.kind() == ErrorKind::WouldBlock => {\n\
             \x20               if Instant::now() >= deadline {\n\
             \x20                   return Err(\"timeout de lectura TCP\".to_string());\n\
             \x20               }\n\
             \x20               NexYieldNow(false).await;\n\
             \x20           }\n\
             \x20           Err(ref e) if e.kind() == ErrorKind::Interrupted => continue,\n\
             \x20           Err(e) => {\n\
             \x20               if !out.is_empty() {\n\
             \x20                   break;\n\
             \x20               }\n\
             \x20               return Err(e.to_string());\n\
             \x20           }\n\
             \x20       }\n\
             \x20   }\n\
             \x20   Ok(String::from_utf8_lossy(&out).into_owned())\n\
             }\n\
             #[allow(dead_code)]\n\
             async fn nex_async_http_get(url: String) -> Result<String, String> {\n\
             \x20   let rest = url\n\
             \x20       .strip_prefix(\"http://\")\n\
             \x20       .ok_or_else(|| \"nex_async_http_get soporta únicamente http://\".to_string())?;\n\
             \x20   let (authority, path) = match rest.find('/') {\n\
             \x20       Some(idx) => (&rest[..idx], &rest[idx..]),\n\
             \x20       None => (rest, \"/\"),\n\
             \x20   };\n\
             \x20   let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {\n\
             \x20       let (h, tail) = after_bracket\n\
             \x20           .split_once(']')\n\
             \x20           .ok_or_else(|| format!(\"URL inválida: {url}\"))?;\n\
             \x20       let p = if let Some(ps) = tail.strip_prefix(':') {\n\
             \x20           ps.parse::<u16>().map_err(|_| format!(\"puerto inválido: {ps}\"))?\n\
             \x20       } else {\n\
             \x20           80\n\
             \x20       };\n\
             \x20       (h.to_string(), p)\n\
             \x20   } else if let Some((h, ps)) = authority.rsplit_once(':') {\n\
             \x20       let p = ps.parse::<u16>().map_err(|_| format!(\"puerto inválido: {ps}\"))?;\n\
             \x20       (h.to_string(), p)\n\
             \x20   } else {\n\
             \x20       (authority.to_string(), 80)\n\
             \x20   };\n\
             \x20   let req = format!(\"GET {path} HTTP/1.1\\r\\nHost: {authority}\\r\\nConnection: close\\r\\nUser-Agent: nexary-async/0.1\\r\\n\\r\\n\");\n\
             \x20   nex_async_tcp_roundtrip(host, i64::from(port), req).await\n\
             }\n\n",
        );
    }
    let param_refs = param_refs_by_fn(mir);
    let fn_ctx = EmitCtx {
        state_symbols: HashSet::new(),
        inout_symbols: HashSet::new(),
        param_refs: param_refs.clone(),
        use_sqlite_kv,
        in_async_fn: false,
        fbip_rewrites,
        proven_fast,
        proofs: Rc::new(mir.proofs.clone()),
        current_fn_id: None,
        in_contract: false,
        elided_checks,
    };
    for en in &mir.hir.enums {
        out.push_str(&format!(
            "{}\nenum NexEnum{} {{\n",
            enum_derives(en, &mir.hir.structs, &mir.hir.enums),
            en.id.0
        ));
        for (vidx, v) in en.variants.iter().enumerate() {
            match v.payload {
                Some(pty) => out.push_str(&format!("    V{vidx}({}),\n", pty.rust_name())),
                None => out.push_str(&format!("    V{vidx},\n")),
            }
        }
        out.push_str("}\n");
        out.push_str(&format!(
            "impl std::fmt::Display for NexEnum{} {{\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{\n        match self {{\n",
            en.id.0
        ));
        for (vidx, v) in en.variants.iter().enumerate() {
            match v.payload {
                Some(pty) if pty.is_future() => {
                    out.push_str(&format!(
                        "            Self::V{vidx}(_) => write!(f, \"{}::{}(Future<pending>)\"),\n",
                        en.name, v.name
                    ));
                }
                Some(pty) => {
                    let fmt_spec = match pty {
                        TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                        | TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultBytes
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_)
                        | TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                        | TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                        | TypeId::Bytes
                        | TypeId::ChannelI64
                        | TypeId::ChannelString
                        | TypeId::CancelToken
                        | TypeId::Struct(_) => "{val:?}",
                        _ => "{val}",
                    };
                    out.push_str(&format!(
                        "            Self::V{vidx}(val) => write!(f, \"{}::{}({fmt_spec})\"),\n",
                        en.name, v.name
                    ));
                }
                None => {
                    out.push_str(&format!(
                        "            Self::V{vidx} => write!(f, \"{}::{}\"),\n",
                        en.name, v.name
                    ));
                }
            }
        }
        out.push_str("        }\n    }\n}\n\n");
    }

    for st in &mir.hir.structs {
        out.push_str(&format!(
            "{}\nstruct NexStruct{} {{\n",
            struct_derives(st, &mir.hir.structs, &mir.hir.enums),
            st.id.0
        ));
        for (fname, fty) in &st.fields {
            out.push_str(&format!("    f_{fname}: {},\n", fty.rust_name()));
        }
        out.push_str("}\n\n");
    }

    for func in &mir.hir.functions {
        emit_fn(func, &fn_ctx, out);
        out.push('\n');
    }
}

/// Emits deterministic, safe Rust 2021 source code from a validated `MirProgram`,
/// along with Perceus / FBIP reuse rewrite statistics.
pub fn emit_rust_with_stats(mir: &MirProgram) -> (String, FbipStats) {
    let (out, fbip, _) = emit_rust_internal(mir, false);
    (out, fbip)
}

/// Emits deterministic, `#![forbid(unsafe_code)]` Rust 2021 code using proof-driven check
/// elision (`wrapping_*` / direct `/` `%`) ONLY on sites mathematically certified in `mir.proofs`.
/// Unproven sites and `requires`/`ensures` contracts remain strictly checked.
pub fn emit_rust_proven_fast(mir: &MirProgram) -> (String, usize) {
    let (out, _, elided) = emit_rust_internal(mir, true);
    (out, elided)
}

fn emit_rust_internal(mir: &MirProgram, proven_fast: bool) -> (String, FbipStats, usize) {
    let mut out = String::new();
    out.push_str("#![forbid(unsafe_code)]\n");
    out.push_str("#![allow(unused_parens)]\n");
    out.push_str("// Generated by NEXARY Forge (nex-codegen-rust 0.1.0)\n");

    let elided_checks = Rc::new(Cell::new(0));
    let ctx = EmitCtx {
        param_refs: param_refs_by_fn(mir),
        proven_fast,
        proofs: Rc::new(mir.proofs.clone()),
        elided_checks: elided_checks.clone(),
        ..EmitCtx::default()
    };
    emit_structs_and_fns(
        mir,
        false,
        ctx.fbip_rewrites.clone(),
        proven_fast,
        elided_checks.clone(),
        &mut out,
    );

    out.push_str("fn main() {\n");
    for stmt in &mir.hir.main_stmts {
        emit_stmt(stmt, 1, &ctx, &mut out);
    }
    out.push_str("}\n");

    if !mir.hir.tests.is_empty() || !mir.hir.properties.is_empty() {
        out.push_str("\n#[cfg(test)]\nmod nex_tests {\n    use super::*;\n");
        for (i, t) in mir.hir.tests.iter().enumerate() {
            out.push_str(&format!(
                "    // test {}\n    #[test]\n    fn nex_test_{i}() {{\n",
                t.name
            ));
            let mut net_entries: Vec<(&str, i64)> = Vec::new();
            let mut fs_entries: Vec<(&str, &str)> = Vec::new();
            let mut clock_val: Option<i64> = None;
            for m in &t.mocks {
                match m {
                    HirTestMock::MockNet { url, status, .. } => {
                        net_entries.push((url.as_str(), *status));
                    }
                    HirTestMock::MockFs { path, content, .. } => {
                        fs_entries.push((path.as_str(), content.as_str()));
                    }
                    HirTestMock::MockClock { timestamp, .. } => {
                        clock_val = Some(*timestamp);
                    }
                }
            }
            if !net_entries.is_empty() {
                out.push_str("        let nex_http_status = |url: &str| -> Result<i64, String> {\n            match url {\n");
                for (u, st) in &net_entries {
                    out.push_str(&format!("                {u:?} => Ok({st}_i64),\n"));
                }
                out.push_str("                other => Err(format!(\"mock_net: URL no registrada '{other}'\")),\n            }\n        };\n");
            }
            if !fs_entries.is_empty() {
                out.push_str("        let _nex_mock_fs = std::cell::RefCell::new(std::collections::HashMap::<String, String>::from([\n");
                for (p, c) in &fs_entries {
                    out.push_str(&format!(
                        "            (String::from({p:?}), String::from({c:?})),\n"
                    ));
                }
                out.push_str("        ]));\n");
                out.push_str("        let nex_read_file = |p: &str| -> Result<String, String> { _nex_mock_fs.borrow().get(p).cloned().ok_or_else(|| format!(\"mock_fs: archivo no encontrado '{p}'\")) };\n");
                out.push_str("        let nex_write_file = |p: &str, c: &str| -> Result<i64, String> { _nex_mock_fs.borrow_mut().insert(p.to_string(), c.to_string()); Ok(c.len() as i64) };\n");
            }
            if let Some(ts) = clock_val {
                out.push_str(&format!(
                    "        let nex_clock_now = || -> i64 {{ {ts}_i64 }};\n"
                ));
            }
            for stmt in &t.body {
                emit_stmt(stmt, 2, &ctx, &mut out);
            }
            out.push_str("    }\n");
        }
        for (i, p) in mir.hir.properties.iter().enumerate() {
            let prop_seed: u64 = 0x005E_ED44 ^ ((i as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
            out.push_str(&format!(
                "    // property {}\n    #[test]\n    fn nex_prop_{i}() {{\n",
                p.name
            ));
            out.push_str(&format!("        let mut _rng: u64 = {prop_seed}_u64;\n"));
            out.push_str("        let mut _next = || -> u64 { _rng = _rng.wrapping_add(0x9E37_79B9_7F4A_7C15); let mut z = _rng; z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9); z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB); z ^ (z >> 31) };\n");
            out.push_str("        for _case in 0..64usize {\n");
            for param in &p.params {
                let vname = format!("v_{}", param.symbol.0);
                if param.ty == TypeId::Bool {
                    out.push_str(&format!(
                        "            let {vname}: bool = match _case {{ 0 => false, 1 => true, _ => (_next() & 1) != 0 }};\n"
                    ));
                } else {
                    let (type_lo, type_hi): (i128, i128) = match param.ty {
                        TypeId::I8 => (i128::from(i8::MIN), i128::from(i8::MAX)),
                        TypeId::I16 => (i128::from(i16::MIN), i128::from(i16::MAX)),
                        TypeId::I32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
                        TypeId::I64 => (-10_000, 10_000),
                        TypeId::U8 => (0, i128::from(u8::MAX)),
                        TypeId::U16 => (0, i128::from(u16::MAX)),
                        TypeId::U32 | TypeId::U64 => (0, 65_535),
                        _ => (0, 1_000),
                    };
                    let (lo, hi) = if let Some((r_lo, r_hi, inc)) = param.range {
                        let hi_eff = if inc {
                            i128::from(r_hi)
                        } else {
                            i128::from(r_hi) - 1
                        };
                        (i128::from(r_lo), hi_eff.max(i128::from(r_lo)))
                    } else {
                        (type_lo, type_hi)
                    };
                    let origin = if lo <= 0 && 0 <= hi {
                        0
                    } else if lo > 0 {
                        lo
                    } else {
                        hi
                    };
                    let rust_ty = match param.ty {
                        TypeId::I8 => "i8",
                        TypeId::I16 => "i16",
                        TypeId::I32 => "i32",
                        TypeId::U8 => "u8",
                        TypeId::U16 => "u16",
                        TypeId::U32 => "u32",
                        TypeId::U64 => "u64",
                        _ => "i64",
                    };
                    let span = (hi - lo) as u128;
                    let sample_expr = if span == 0 {
                        format!("{lo}_i128")
                    } else {
                        let width = span + 1;
                        format!("{lo}_i128 + ((u128::from(_next()) % {width}_u128) as i128)")
                    };
                    out.push_str(&format!(
                        "            let {vname}: {rust_ty} = (match _case {{ 0 => {origin}_i128, 1 => {lo}_i128, 2 => {hi}_i128, _ => {sample_expr} }}) as {rust_ty};\n"
                    ));
                }
            }
            for stmt in &p.body {
                emit_stmt(stmt, 3, &ctx, &mut out);
            }
            out.push_str("        }\n    }\n");
        }
        out.push_str("}\n");
    }
    if out.contains("nex_read_file(") || out.contains("nex_write_file(") {
        out.push_str(FILE_RUNTIME);
    }
    if out.contains("nex_read_stdin(") {
        out.push_str(STDIN_RUNTIME);
    }
    if out.contains("nex_clock_now(") {
        out.push_str(CLOCK_RUNTIME);
    }
    if out.contains("nex_http_status(") {
        out.push_str(HTTP_RUNTIME);
    }
    if out.contains("nex_json_get_") {
        out.push_str(JSON_RUNTIME);
    }
    let stats = FbipStats {
        in_place_rewrites: ctx.fbip_rewrites.get(),
    };
    (out, stats, elided_checks.get())
}

/// Emits deterministic, safe Rust 2021 source code from a validated `MirProgram`.
pub fn emit_rust(mir: &MirProgram) -> String {
    emit_rust_with_stats(mir).0
}

/// Emits a reusable Rust module implementing `CanvasApp` from the first reactive
/// `app { state ...; on ...; view ...; }` block in `mir` (without inner crate attributes or `fn main`).
/// Suitable for `include!(concat!(env!("OUT_DIR"), "/..."))` in AOT crates.
pub fn emit_rust_app_module(mir: &MirProgram) -> Result<String, String> {
    let app: &HirApp = mir.hir.apps.first().ok_or_else(|| {
        "el programa no contiene ningún bloque 'app' para compilar AOT".to_string()
    })?;

    let mut out = String::new();
    out.push_str(
        "// AOT Reactive CanvasApp module generated by NEXARY Forge (nex-codegen-rust 0.1.0)\n",
    );
    out.push_str("use nex_ui::CanvasApp;\n");
    out.push_str("use nex_ui_ir::UiNode;\n");
    out.push_str("use std::collections::HashMap;\n\n");

    let has_fs = mir.hir.inferred_effects.effects.contains(&Effect::Fs);
    let fbip_rewrites = Rc::new(Cell::new(0));
    let elided_checks = Rc::new(Cell::new(0));
    emit_structs_and_fns(
        mir,
        has_fs,
        fbip_rewrites.clone(),
        false,
        elided_checks.clone(),
        &mut out,
    );

    let param_refs = param_refs_by_fn(mir);
    let mut ctx = EmitCtx {
        state_symbols: HashSet::new(),
        inout_symbols: HashSet::new(),
        param_refs: param_refs.clone(),
        use_sqlite_kv: has_fs,
        in_async_fn: false,
        fbip_rewrites: fbip_rewrites.clone(),
        ..EmitCtx::default()
    };
    for st in &app.states {
        ctx.state_symbols.insert(st.symbol);
    }
    let init_ctx = EmitCtx {
        state_symbols: HashSet::new(),
        inout_symbols: HashSet::new(),
        param_refs: param_refs.clone(),
        use_sqlite_kv: has_fs,
        in_async_fn: false,
        fbip_rewrites,
        ..EmitCtx::default()
    };

    let struct_name = format!("{}App", app.name);
    out.push_str(&format!(
        "#[derive(Debug, Clone)]\npub struct {struct_name} {{\n"
    ));
    for st in &app.states {
        out.push_str(&format!(
            "    // state {}\n    v{}: {},\n",
            st.name,
            st.symbol.0,
            st.ty.rust_name()
        ));
    }
    out.push_str("    inputs: HashMap<String, String>,\n");
    out.push_str("    scroll_offset: f32,\n");
    out.push_str("}\n\n");

    out.push_str(&format!("impl Default for {struct_name} {{\n"));
    out.push_str("    fn default() -> Self {\n");
    out.push_str("        Self {\n");
    for st in &app.states {
        let init_e = emit_expr(&st.init, false, &init_ctx);
        out.push_str(&format!("            v{}: {init_e},\n", st.symbol.0));
    }
    out.push_str("            inputs: HashMap::new(),\n");
    out.push_str("            scroll_offset: 0.0,\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    out.push_str(&format!("impl CanvasApp for {struct_name} {{\n"));
    out.push_str("    fn title(&self) -> &str {\n");
    out.push_str(&format!(
        "        {}\n",
        escape_rust_string(&format!("NEXARY — {}", app.name))
    ));
    out.push_str("    }\n\n");

    out.push_str("    fn view(&self) -> UiNode {\n");
    out.push_str("        let mut children = Vec::new();\n");
    out.push_str("        let mut __nex_key_seq: usize = 0;\n");
    let mut counter = 0usize;
    emit_app_view_items(&app.view_items, "children", 2, &mut counter, &ctx, &mut out);
    out.push_str("        UiNode::column(\"root\", children)\n");
    out.push_str("    }\n\n");

    out.push_str("    fn on_action(&mut self, action_id: &str) {\n");
    out.push_str("        match action_id {\n");
    for h in &app.handlers {
        out.push_str(&format!(
            "            {} => {{\n",
            escape_rust_string(&h.action_id)
        ));
        for st in &h.body {
            emit_stmt(st, 4, &ctx, &mut out);
        }
        out.push_str("            }\n");
    }
    out.push_str("            _ => {}\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");

    out.push_str("    fn on_text_input(&mut self, input_id: &str, text: &str) {\n");
    out.push_str("        let entry = self.inputs.entry(input_id.to_string()).or_default();\n");
    out.push_str("        if text == \"\\x08\" {\n");
    out.push_str("            let _ = nex_ui_ir::text::pop_last_grapheme(entry);\n");
    out.push_str("        } else {\n");
    out.push_str("            entry.push_str(text);\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");

    out.push_str(
        "    fn on_scroll(&mut self, delta_y: f32) {\n\
         \x20       self.scroll_offset = (self.scroll_offset + delta_y).max(0.0);\n\
         \x20   }\n",
    );
    if app.high_contrast.is_some() || app.rtl.is_some() {
        let hc_expr = app
            .high_contrast
            .as_ref()
            .map(|e| emit_expr(e, false, &ctx))
            .unwrap_or_else(|| "false".to_string());
        let rtl_expr = app
            .rtl
            .as_ref()
            .map(|e| emit_expr(e, false, &ctx))
            .unwrap_or_else(|| "false".to_string());
        out.push_str(&format!(
            "\n    fn theme(&self) -> nex_ui_ir::Theme {{\n\
             \x20       let mut t = if {hc_expr} {{ nex_ui_ir::Theme::high_contrast() }} else {{ nex_ui_ir::Theme::default() }};\n\
             \x20       if {rtl_expr} {{ t.direction = nex_ui_ir::TextDirection::Rtl; }}\n\
             \x20       t\n\
             \x20   }}\n"
        ));
    }
    out.push_str("}\n");

    Ok(out)
}

/// Emits a standalone AOT `#![forbid(unsafe_code)]` Rust `CanvasApp` source file from the first
/// reactive `app { state ...; on ...; view ...; }` block in `mir` (zero interpreter overhead).
pub fn emit_rust_app(mir: &MirProgram) -> Result<String, String> {
    let app: &HirApp = mir.hir.apps.first().ok_or_else(|| {
        "el programa no contiene ningún bloque 'app' para compilar AOT".to_string()
    })?;
    let struct_name = format!("{}App", app.name);
    let module_body = emit_rust_app_module(mir)?;

    let has_fs = mir.hir.inferred_effects.effects.contains(&Effect::Fs);
    let mut out = String::new();
    out.push_str("#![forbid(unsafe_code)]\n");
    out.push_str("#![allow(unused_parens, dead_code)]\n");
    out.push_str("use nex_ui::{desktop::run_desktop_window, HeadlessSession};\n");
    out.push_str(&module_body);
    out.push('\n');
    out.push_str("fn main() {\n");
    out.push_str("    let cli_args: Vec<String> = std::env::args().collect();\n");
    if has_fs {
        out.push_str(
            "    if let Some(db_rel) = cli_args.windows(2).find(|w| w[0] == \"--db\").map(|w| w[1].clone()) {\n\
             \x20       let manifest = nex_shield::AppManifest {\n\
             \x20           schema_version: 1,\n\
             \x20           application: nex_shield::ApplicationMeta {\n\
             \x20               id: String::from(\"org.nexary.aot\"),\n\
             \x20               version: String::from(\"0.1.0\"),\n\
             \x20           },\n\
             \x20           targets: vec![String::from(\"windows\"), String::from(\"linux\"), String::from(\"macos\")],\n\
             \x20           capabilities: nex_shield::CapabilitiesConfig {\n\
             \x20               filesystem: Some(nex_shield::FilesystemCap { scope: nex_shield::FilesystemScope::AppData }),\n\
             \x20               ..Default::default()\n\
             \x20           },\n\
             \x20           plugins: nex_shield::PluginsConfig {\n\
             \x20               default_policy: String::from(\"deny\"),\n\
             \x20               allow: Vec::new(),\n\
             \x20           },\n\
             \x20           resources: nex_shield::ResourcesConfig { cache_budget_bytes: 8_388_608 },\n\
             \x20       };\n\
             \x20       let broker = nex_shield::CapabilityBroker::new(manifest).expect(\"shield broker\");\n\
             \x20       let root = std::env::current_dir().expect(\"cwd\").join(\".nexary_data\");\n\
             \x20       let grant = broker.grant_filesystem(root).expect(\"fs grant\");\n\
             \x20       let store = nex_core::storage::SqliteKvStore::open_with_grant(&grant, std::path::Path::new(&db_rel)).expect(\"sqlite open\");\n\
             \x20       set_sqlite_store(store);\n\
             \x20   }\n",
        );
    }
    out.push_str(&format!("    let app = {struct_name}::default();\n"));
    out.push_str("    if cli_args.iter().any(|a| a == \"--headless\") {\n");
    out.push_str("        let session = HeadlessSession::new(app, 640, 480);\n");
    out.push_str("        println!(\"AOT app '{}' rendered {} commands\", session.app.title(), session.last_scene.commands.len());\n");
    out.push_str("    } else if let Err(e) = run_desktop_window(app, 640, 480) {\n");
    out.push_str("        eprintln!(\"error de ventana: {e}\");\n");
    out.push_str("        std::process::exit(1);\n");
    out.push_str("    }\n");
    out.push_str("}\n");

    Ok(out)
}

#[inline(never)]
fn emit_app_view_items(
    items: &[HirViewItem],
    target_vec: &str,
    indent: usize,
    counter: &mut usize,
    ctx: &EmitCtx,
    out: &mut String,
) {
    let pad = "    ".repeat(indent);
    for item in items {
        let idx = *counter;
        *counter += 1;
        match item {
            HirViewItem::If {
                cond,
                then_items,
                else_items,
            } => {
                let c = emit_expr(cond, false, ctx);
                out.push_str(&format!("{pad}if {c} {{\n"));
                emit_app_view_items(then_items, target_vec, indent + 1, counter, ctx, out);
                out.push_str(&format!("{pad}}}"));
                if !else_items.is_empty() {
                    out.push_str(" else {\n");
                    emit_app_view_items(else_items, target_vec, indent + 1, counter, ctx, out);
                    out.push_str(&format!("{pad}}}"));
                }
                out.push('\n');
            }
            HirViewItem::For {
                var,
                var_ty,
                iter,
                items,
            } => {
                let it = emit_expr(iter, true, ctx);
                if matches!(
                    iter.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    out.push_str(&format!("{pad}for v{}_ref in ({it}).keys() {{\n", var.0));
                    out.push_str(&format!(
                        "{pad}    let v{}: String = v{}_ref.clone();\n",
                        var.0, var.0
                    ));
                } else if *var_ty == TypeId::String
                    || matches!(*var_ty, TypeId::Struct(_) | TypeId::Enum(_))
                {
                    out.push_str(&format!("{pad}for v{}_ref in ({it}).iter() {{\n", var.0));
                    out.push_str(&format!(
                        "{pad}    let v{}: {} = v{}_ref.clone();\n",
                        var.0,
                        var_ty.rust_name(),
                        var.0
                    ));
                } else {
                    out.push_str(&format!("{pad}for &v{} in ({it}).iter() {{\n", var.0));
                }
                emit_app_view_items(items, target_vec, indent + 1, counter, ctx, out);
                out.push_str(&format!("{pad}}}\n"));
            }
            HirViewItem::Row(items) => {
                let row_vec = format!("row_children_{idx}");
                out.push_str(&format!("{pad}let mut {row_vec} = Vec::new();\n"));
                emit_app_view_items(items, &row_vec, indent, counter, ctx, out);
                out.push_str(&format!(
                    "{pad}__nex_key_seq += 1;\n\
                     {pad}{target_vec}.push(UiNode::row(format!(\"row_{idx}_{{__nex_key_seq}}\"), {row_vec}));\n"
                ));
            }
            HirViewItem::Card { title, items } => {
                let card_vec = format!("card_children_{idx}");
                let ttl = emit_display_string(title, ctx);
                out.push_str(&format!("{pad}let mut {card_vec} = Vec::new();\n"));
                emit_app_view_items(items, &card_vec, indent, counter, ctx, out);
                out.push_str(&format!(
                    "{pad}__nex_key_seq += 1;\n\
                     {pad}{target_vec}.push(UiNode::card(format!(\"card_{idx}_{{__nex_key_seq}}\"), {ttl}, {card_vec}));\n"
                ));
            }
            HirViewItem::Modal {
                title,
                visible,
                close_action_id,
                items,
            } => {
                let modal_vec = format!("modal_children_{idx}");
                let ttl = emit_display_string(title, ctx);
                let vis = emit_expr(visible, false, ctx);
                let close_act = emit_display_string(close_action_id, ctx);
                out.push_str(&format!(
                    "{pad}let mut {modal_vec} = Vec::new();\n\
                     {pad}let __modal_vis_{idx} = {vis};\n\
                     {pad}if __modal_vis_{idx} {{\n"
                ));
                emit_app_view_items(items, &modal_vec, indent + 1, counter, ctx, out);
                out.push_str(&format!(
                    "{pad}}}\n\
                     {pad}__nex_key_seq += 1;\n\
                     {pad}{target_vec}.push(UiNode::modal(format!(\"modal_{idx}_{{__nex_key_seq}}\"), {ttl}, __modal_vis_{idx}, {close_act}, {modal_vec}));\n"
                ));
            }
            HirViewItem::Accordion {
                title,
                expanded,
                toggle_action_id,
                items,
            } => {
                let acc_vec = format!("acc_children_{idx}");
                let ttl = emit_display_string(title, ctx);
                let exp = emit_expr(expanded, false, ctx);
                let act = emit_display_string(toggle_action_id, ctx);
                out.push_str(&format!(
                    "{pad}let mut {acc_vec} = Vec::new();\n\
                     {pad}let __acc_exp_{idx} = {exp};\n\
                     {pad}if __acc_exp_{idx} {{\n"
                ));
                emit_app_view_items(items, &acc_vec, indent + 1, counter, ctx, out);
                out.push_str(&format!(
                    "{pad}}}\n\
                     {pad}__nex_key_seq += 1;\n\
                     {pad}{target_vec}.push(UiNode::accordion(format!(\"acc_{idx}_{{__nex_key_seq}}\"), {ttl}, __acc_exp_{idx}, {act}, {acc_vec}));\n"
                ));
            }
            HirViewItem::SplitPane {
                ratio_pct,
                left,
                right,
            } => {
                let ratio = emit_expr(ratio_pct, false, ctx);
                let left_vec = format!("split_l_{idx}");
                let right_vec = format!("split_r_{idx}");
                out.push_str(&format!(
                    "{pad}let mut {left_vec} = Vec::new();\n\
                     {pad}let mut {right_vec} = Vec::new();\n"
                ));
                emit_app_view_items(left, &left_vec, indent, counter, ctx, out);
                emit_app_view_items(right, &right_vec, indent, counter, ctx, out);
                out.push_str(&format!(
                    "{pad}__nex_key_seq += 1;\n\
                     {pad}{target_vec}.push(UiNode::split_pane(format!(\"split_{idx}_{{__nex_key_seq}}\"), {ratio}, {left_vec}, {right_vec}));\n"
                ));
            }
            _ => emit_app_leaf_view_item(item, idx, &pad, target_vec, ctx, out),
        }
    }
}

#[inline(never)]
fn emit_app_leaf_view_item(
    item: &HirViewItem,
    idx: usize,
    pad: &str,
    target_vec: &str,
    ctx: &EmitCtx,
    out: &mut String,
) {
    match item {
        HirViewItem::Heading(e) => {
            let rendered = emit_display_string(e, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::heading(format!(\"h_{idx}_{{__nex_key_seq}}\"), {rendered}));\n"
            ));
        }
        HirViewItem::Text(e) => {
            let rendered = emit_display_string(e, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::text(format!(\"t_{idx}_{{__nex_key_seq}}\"), {rendered}));\n"
            ));
        }
        HirViewItem::Button { label, action_id } => {
            let lbl = emit_display_string(label, ctx);
            let act = emit_display_string(action_id, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::button(format!(\"btn_{idx}_{{__nex_key_seq}}\"), {lbl}, {act}));\n"
            ));
        }
        HirViewItem::Input {
            label,
            placeholder,
            input_id,
        } => {
            let lbl = emit_display_string(label, ctx);
            let ph = emit_display_string(placeholder, ctx);
            let id = emit_display_string(input_id, ctx);
            out.push_str(&format!(
                "{pad}let inp_id_{idx} = {id};\n\
                 {pad}let inp_val_{idx} = self.inputs.get(&inp_id_{idx}).cloned().unwrap_or_default();\n\
                 {pad}{target_vec}.push(UiNode::text_input(&inp_id_{idx}, {lbl}, inp_val_{idx}, {ph}));\n"
            ));
        }
        HirViewItem::Badge(e) => {
            let rendered = emit_display_string(e, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::badge(format!(\"badge_{idx}_{{__nex_key_seq}}\"), {rendered}));\n"
            ));
        }
        HirViewItem::Divider => {
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::divider(format!(\"div_{idx}_{{__nex_key_seq}}\")));\n"
            ));
        }
        HirViewItem::Progress { label, percent } => {
            let lbl = emit_display_string(label, ctx);
            let pct = emit_expr(percent, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::progress(format!(\"prog_{idx}_{{__nex_key_seq}}\"), {lbl}, {pct}));\n"
            ));
        }
        HirViewItem::CheckBox {
            label,
            checked,
            action_id,
        } => {
            let lbl = emit_display_string(label, ctx);
            let chk = emit_expr(checked, false, ctx);
            let act = emit_display_string(action_id, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::checkbox(format!(\"chk_{idx}_{{__nex_key_seq}}\"), {lbl}, {chk}, {act}));\n"
            ));
        }
        HirViewItem::Slider {
            label,
            value,
            min,
            max,
            action_id,
        } => {
            let lbl = emit_display_string(label, ctx);
            let val = emit_expr(value, false, ctx);
            let lo = emit_expr(min, false, ctx);
            let hi = emit_expr(max, false, ctx);
            let act = emit_display_string(action_id, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::slider(format!(\"sld_{idx}_{{__nex_key_seq}}\"), {lbl}, {val}, {lo}, {hi}, {act}));\n"
            ));
        }
        HirViewItem::Tabs {
            labels,
            active,
            action_prefix,
        } => {
            let lbls = emit_expr(labels, false, ctx);
            let act_idx = emit_expr(active, false, ctx);
            let prefix = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::tabs(format!(\"tabs_{idx}_{{__nex_key_seq}}\"), {lbls}, ({act_idx}).max(0) as usize, {prefix}));\n"
            ));
        }
        HirViewItem::VirtualList {
            label,
            items,
            viewport_height,
        } => {
            let lbl = emit_display_string(label, ctx);
            let xs = emit_expr(items, true, ctx);
            let vh = emit_expr(viewport_height, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::virtual_list(format!(\"vlist_{idx}_{{__nex_key_seq}}\"), {lbl}, &({xs}), self.scroll_offset, ({vh}).clamp(64, 2000) as f32));\n"
            ));
        }
        HirViewItem::Select {
            label,
            options,
            selected,
            action_prefix,
        } => {
            let lbl = emit_display_string(label, ctx);
            let opts = emit_expr(options, false, ctx);
            let sel = emit_expr(selected, false, ctx);
            let prefix = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::select(format!(\"sel_{idx}_{{__nex_key_seq}}\"), {lbl}, {opts}, ({sel}).max(0) as usize, {prefix}));\n"
            ));
        }
        HirViewItem::Banner { kind, text } => {
            let k = emit_display_string(kind, ctx);
            let t = emit_display_string(text, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::banner(format!(\"ban_{idx}_{{__nex_key_seq}}\"), {k}, {t}));\n"
            ));
        }
        HirViewItem::Stat {
            label,
            value,
            delta,
        } => {
            let lbl = emit_display_string(label, ctx);
            let val = emit_display_string(value, ctx);
            let dlt = emit_display_string(delta, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::stat(format!(\"stat_{idx}_{{__nex_key_seq}}\"), {lbl}, {val}, {dlt}));\n"
            ));
        }
        HirViewItem::Toggle {
            label,
            on,
            action_id,
        } => {
            let lbl = emit_display_string(label, ctx);
            let is_on = emit_expr(on, false, ctx);
            let act = emit_display_string(action_id, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::toggle(format!(\"tog_{idx}_{{__nex_key_seq}}\"), {lbl}, {is_on}, {act}));\n"
            ));
        }
        HirViewItem::Table { headers, rows } => {
            let hs = emit_expr(headers, false, ctx);
            let rs = emit_expr(rows, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::table(format!(\"tbl_{idx}_{{__nex_key_seq}}\"), {hs}, {rs}));\n"
            ));
        }
        HirViewItem::CodeBlock(e) => {
            let txt = emit_display_string(e, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::code_block(format!(\"code_{idx}_{{__nex_key_seq}}\"), {txt}));\n"
            ));
        }
        HirViewItem::Chip {
            label,
            selected,
            action_id,
        } => {
            let lbl = emit_display_string(label, ctx);
            let sel = emit_expr(selected, false, ctx);
            let act = emit_display_string(action_id, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::chip(format!(\"chip_{idx}_{{__nex_key_seq}}\"), {lbl}, {sel}, {act}));\n"
            ));
        }
        HirViewItem::Toast {
            kind,
            text,
            visible,
            dismiss_action_id,
        } => {
            let k = emit_display_string(kind, ctx);
            let txt = emit_display_string(text, ctx);
            let vis = emit_expr(visible, false, ctx);
            let dismiss_act = emit_display_string(dismiss_action_id, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::toast(format!(\"toast_{idx}_{{__nex_key_seq}}\"), {k}, {txt}, {vis}, {dismiss_act}));\n"
            ));
        }
        HirViewItem::Breadcrumb {
            items,
            action_prefix,
        } => {
            let xs = emit_expr(items, false, ctx);
            let prefix = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::breadcrumb(format!(\"crumb_{idx}_{{__nex_key_seq}}\"), {xs}, {prefix}));\n"
            ));
        }
        HirViewItem::Pagination {
            page,
            total_pages,
            action_prefix,
        } => {
            let p = emit_expr(page, false, ctx);
            let tot = emit_expr(total_pages, false, ctx);
            let prefix = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::pagination(format!(\"page_{idx}_{{__nex_key_seq}}\"), {p}, {tot}, {prefix}));\n"
            ));
        }
        HirViewItem::Stepper {
            steps,
            active_step,
            action_prefix,
        } => {
            let xs = emit_expr(steps, false, ctx);
            let act = emit_expr(active_step, false, ctx);
            let prefix = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::stepper(format!(\"step_{idx}_{{__nex_key_seq}}\"), {xs}, ({act}).max(0) as usize, {prefix}));\n"
            ));
        }
        HirViewItem::TreeView {
            label,
            nodes,
            selected,
            action_prefix,
        } => {
            let lbl = emit_display_string(label, ctx);
            let xs = emit_expr(nodes, false, ctx);
            let sel = emit_expr(selected, false, ctx);
            let prefix = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::tree_view(format!(\"tree_{idx}_{{__nex_key_seq}}\"), {lbl}, {xs}, ({sel}).max(0) as usize, {prefix}));\n"
            ));
        }
        HirViewItem::Gauge {
            label,
            value,
            max,
            unit,
        } => {
            let lbl = emit_display_string(label, ctx);
            let val = emit_expr(value, false, ctx);
            let mx = emit_expr(max, false, ctx);
            let u = emit_display_string(unit, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::gauge(format!(\"gauge_{idx}_{{__nex_key_seq}}\"), {lbl}, {val}, {mx}, {u}));\n"
            ));
        }
        HirViewItem::Sparkline {
            label,
            samples,
            unit,
        } => {
            let lbl = emit_display_string(label, ctx);
            let samp = emit_expr(samples, false, ctx);
            let u = emit_display_string(unit, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::sparkline(format!(\"spark_{idx}_{{__nex_key_seq}}\"), {lbl}, {samp}, {u}));\n"
            ));
        }
        HirViewItem::TagGroup {
            label,
            tags,
            active_idx,
            action_prefix,
        } => {
            let lbl = emit_display_string(label, ctx);
            let tlist = emit_expr(tags, false, ctx);
            let aidx = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::tag_group(format!(\"taggrp_{idx}_{{__nex_key_seq}}\"), {lbl}, {tlist}, {aidx}, {pref}));\n"
            ));
        }
        HirViewItem::StatusDot { label, level } => {
            let lbl = emit_display_string(label, ctx);
            let lvl = emit_display_string(level, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::status_dot(format!(\"sdot_{idx}_{{__nex_key_seq}}\"), {lbl}, {lvl}));\n"
            ));
        }
        HirViewItem::KeyValueList { title, pairs } => {
            let t = emit_display_string(title, ctx);
            let ps = emit_expr(pairs, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::key_value_list(format!(\"kvlist_{idx}_{{__nex_key_seq}}\"), {t}, {ps}));\n"
            ));
        }
        HirViewItem::ProgressRing { label, percent } => {
            let lbl = emit_display_string(label, ctx);
            let pct = emit_expr(percent, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::progress_ring(format!(\"pring_{idx}_{{__nex_key_seq}}\"), {lbl}, {pct}));\n"
            ));
        }
        HirViewItem::Timeline { title, events } => {
            let t = emit_display_string(title, ctx);
            let evs = emit_expr(events, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::timeline(format!(\"tline_{idx}_{{__nex_key_seq}}\"), {t}, {evs}));\n"
            ));
        }
        HirViewItem::BarChart {
            title,
            entries,
            unit,
        } => {
            let t = emit_display_string(title, ctx);
            let ents = emit_expr(entries, false, ctx);
            let u = emit_display_string(unit, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::bar_chart(format!(\"bchart_{idx}_{{__nex_key_seq}}\"), {t}, {ents}, {u}));\n"
            ));
        }
        HirViewItem::Callout { kind, title, body } => {
            let k = emit_display_string(kind, ctx);
            let t = emit_display_string(title, ctx);
            let b = emit_display_string(body, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::callout(format!(\"callout_{idx}_{{__nex_key_seq}}\"), {k}, {t}, {b}));\n"
            ));
        }
        HirViewItem::MetricGrid { title, items } => {
            let t = emit_display_string(title, ctx);
            let its = emit_expr(items, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::metric_grid(format!(\"mgrid_{idx}_{{__nex_key_seq}}\"), {t}, {its}));\n"
            ));
        }
        HirViewItem::LogStream { title, lines } => {
            let t = emit_display_string(title, ctx);
            let ls = emit_expr(lines, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::log_stream(format!(\"lstream_{idx}_{{__nex_key_seq}}\"), {t}, {ls}));\n"
            ));
        }
        HirViewItem::Heatmap { title, rows } => {
            let t = emit_display_string(title, ctx);
            let rs = emit_expr(rows, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::heatmap(format!(\"hmap_{idx}_{{__nex_key_seq}}\"), {t}, {rs}));\n"
            ));
        }
        HirViewItem::DiffView { title, lines } => {
            let t = emit_display_string(title, ctx);
            let ls = emit_expr(lines, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::diff_view(format!(\"dview_{idx}_{{__nex_key_seq}}\"), {t}, {ls}));\n"
            ));
        }
        HirViewItem::Flamegraph { title, frames } => {
            let t = emit_display_string(title, ctx);
            let fs = emit_expr(frames, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::flamegraph(format!(\"fgraph_{idx}_{{__nex_key_seq}}\"), {t}, {fs}));\n"
            ));
        }
        HirViewItem::CommandPalette {
            title,
            items,
            selected,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let its = emit_expr(items, false, ctx);
            let sel = emit_expr(selected, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::command_palette(format!(\"cpal_{idx}_{{__nex_key_seq}}\"), {t}, {its}, ({sel}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::KanbanBoard { title, columns } => {
            let t = emit_display_string(title, ctx);
            let cols = emit_expr(columns, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::kanban_board(format!(\"kban_{idx}_{{__nex_key_seq}}\"), {t}, {cols}));\n"
            ));
        }
        HirViewItem::AlertFeed {
            title,
            alerts,
            selected,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let als = emit_expr(alerts, false, ctx);
            let sel = emit_expr(selected, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::alert_feed(format!(\"afeed_{idx}_{{__nex_key_seq}}\"), {t}, {als}, ({sel}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::GanttChart { title, tasks } => {
            let t = emit_display_string(title, ctx);
            let ts = emit_expr(tasks, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::gantt_chart(format!(\"gantt_{idx}_{{__nex_key_seq}}\"), {t}, {ts}));\n"
            ));
        }
        HirViewItem::Checklist {
            title,
            items,
            selected,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let its = emit_expr(items, false, ctx);
            let sel = emit_expr(selected, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::checklist(format!(\"chkl_{idx}_{{__nex_key_seq}}\"), {t}, {its}, ({sel}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::SparkBar { title, bars } => {
            let t = emit_display_string(title, ctx);
            let bs = emit_expr(bars, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::spark_bar(format!(\"sbar_{idx}_{{__nex_key_seq}}\"), {t}, {bs}));\n"
            ));
        }
        HirViewItem::StepLog {
            title,
            steps,
            selected,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let st = emit_expr(steps, false, ctx);
            let sel = emit_expr(selected, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::step_log(format!(\"slog_{idx}_{{__nex_key_seq}}\"), {t}, {st}, ({sel}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::HexDump { title, rows } => {
            let t = emit_display_string(title, ctx);
            let rs = emit_expr(rows, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::hex_dump(format!(\"hexd_{idx}_{{__nex_key_seq}}\"), {t}, {rs}));\n"
            ));
        }
        HirViewItem::FilterBar {
            title,
            filters,
            active_idx,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let flts = emit_expr(filters, false, ctx);
            let act = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::filter_bar(format!(\"fbar_{idx}_{{__nex_key_seq}}\"), {t}, {flts}, ({act}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::MatrixGrid { title, cells } => {
            let t = emit_display_string(title, ctx);
            let cs = emit_expr(cells, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::matrix_grid(format!(\"mgrid_{idx}_{{__nex_key_seq}}\"), {t}, {cs}));\n"
            ));
        }
        HirViewItem::ActionBar {
            title,
            actions,
            active_idx,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let acts = emit_expr(actions, false, ctx);
            let act = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::action_bar(format!(\"abar_{idx}_{{__nex_key_seq}}\"), {t}, {acts}, ({act}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::RangeBar { title, ranges } => {
            let t = emit_display_string(title, ctx);
            let rngs = emit_expr(ranges, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::range_bar(format!(\"rbar_{idx}_{{__nex_key_seq}}\"), {t}, {rngs}));\n"
            ));
        }
        HirViewItem::SegmentControl {
            title,
            segments,
            active_idx,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let segs = emit_expr(segments, false, ctx);
            let act = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::segment_control(format!(\"seg_{idx}_{{__nex_key_seq}}\"), {t}, {segs}, ({act}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::Candlestick { title, candles } => {
            let t = emit_display_string(title, ctx);
            let cndls = emit_expr(candles, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::candlestick(format!(\"cdl_{idx}_{{__nex_key_seq}}\"), {t}, {cndls}));\n"
            ));
        }
        HirViewItem::RadioGroup {
            title,
            options,
            active_idx,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let opts = emit_expr(options, false, ctx);
            let act = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::radio_group(format!(\"rgrp_{idx}_{{__nex_key_seq}}\"), {t}, {opts}, ({act}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::MeterBar { title, meters } => {
            let t = emit_display_string(title, ctx);
            let mtrs = emit_expr(meters, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::meter_bar(format!(\"mbar_{idx}_{{__nex_key_seq}}\"), {t}, {mtrs}));\n"
            ));
        }
        HirViewItem::TabStrip {
            title,
            tabs,
            active_idx,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let tbs = emit_expr(tabs, false, ctx);
            let act = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::tab_strip(format!(\"tstr_{idx}_{{__nex_key_seq}}\"), {t}, {tbs}, ({act}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::DonutChart { title, slices } => {
            let t = emit_display_string(title, ctx);
            let sl = emit_expr(slices, false, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::donut_chart(format!(\"donut_{idx}_{{__nex_key_seq}}\"), {t}, {sl}));\n"
            ));
        }
        HirViewItem::ChipBar {
            title,
            chips,
            active_idx,
            action_prefix,
        } => {
            let t = emit_display_string(title, ctx);
            let ch = emit_expr(chips, false, ctx);
            let act = emit_expr(active_idx, false, ctx);
            let pref = emit_display_string(action_prefix, ctx);
            out.push_str(&format!(
                "{pad}__nex_key_seq += 1;\n\
                 {pad}{target_vec}.push(UiNode::chip_bar(format!(\"chip_{idx}_{{__nex_key_seq}}\"), {t}, {ch}, ({act}).max(0) as usize, {pref}));\n"
            ));
        }
        HirViewItem::If { .. }
        | HirViewItem::For { .. }
        | HirViewItem::Row(_)
        | HirViewItem::Card { .. }
        | HirViewItem::Modal { .. }
        | HirViewItem::Accordion { .. }
        | HirViewItem::SplitPane { .. } => {}
    }
}

fn emit_display_string(expr: &HirExpr, ctx: &EmitCtx) -> String {
    if expr.ty.is_future() {
        return "String::from(\"Future<pending>\")".to_string();
    }
    match expr.ty {
        TypeId::String => {
            let e = emit_expr(expr, true, ctx);
            format!("({e}).to_string()")
        }
        TypeId::OptionI64
        | TypeId::OptionF64
        | TypeId::OptionBool
        | TypeId::OptionString
        | TypeId::OptionStruct(_)
        | TypeId::OptionEnum(_)
        | TypeId::ResultI64
        | TypeId::ResultF64
        | TypeId::ResultBool
        | TypeId::ResultString
        | TypeId::ResultBytes
        | TypeId::ResultStruct(_)
        | TypeId::ResultEnum(_)
        | TypeId::ListI64
        | TypeId::ListF64
        | TypeId::ListBool
        | TypeId::ListString
        | TypeId::ListStruct(_)
        | TypeId::ListEnum(_)
        | TypeId::MapStringI64
        | TypeId::MapStringF64
        | TypeId::MapStringBool
        | TypeId::MapStringString
        | TypeId::Bytes
        | TypeId::Vec4f32
        | TypeId::Vec4i64
        | TypeId::Vec8u8
        | TypeId::ChannelI64
        | TypeId::ChannelString
        | TypeId::CancelToken
        | TypeId::Struct(_) => {
            let e = emit_expr(expr, true, ctx);
            format!("format!(\"{{:?}}\", {e})")
        }
        _ => {
            let e = emit_expr(expr, true, ctx);
            format!("format!(\"{{}}\", {e})")
        }
    }
}

fn emit_fn(func: &HirFn, base_ctx: &EmitCtx, out: &mut String) {
    let mut fn_ctx = base_ctx.clone();
    fn_ctx.current_fn_id = Some(func.id);
    out.push_str(&format!(
        "// @nex {}:{} fn {}\n",
        func.span.line, func.span.col, func.name
    ));
    if func.is_async {
        fn_ctx.in_async_fn = true;
        out.push_str(&format!("async fn nex_fn_{}(", func.id.0));
    } else {
        out.push_str(&format!("fn nex_fn_{}(", func.id.0));
    }
    for (i, (sid, ty)) in func.params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let is_inout = func.param_inouts.get(i).copied().unwrap_or(false);
        if is_inout {
            fn_ctx.inout_symbols.insert(*sid);
            out.push_str(&format!("v{}: &mut {}", sid.0, ty.rust_name()));
        } else if func.param_refs.get(i).copied().unwrap_or(false) {
            fn_ctx.inout_symbols.insert(*sid);
            out.push_str(&format!("v{}: &{}", sid.0, ty.rust_name()));
        } else {
            out.push_str(&format!("v{}: {}", sid.0, ty.rust_name()));
        }
    }
    out.push(')');
    if func.return_type != TypeId::Unit {
        out.push_str(&format!(" -> {}", func.return_type.rust_name()));
    }
    out.push_str(" {\n");
    fn_ctx.in_contract = true;
    for req in &func.requires {
        let e = emit_expr(req, false, &fn_ctx);
        out.push_str(&format!(
            "    assert!({e}, \"violación de contrato requires en {}\");\n",
            func.name
        ));
    }
    fn_ctx.in_contract = false;
    if func.ensures.is_empty() {
        for stmt in &func.body {
            emit_stmt(stmt, 1, &fn_ctx, out);
        }
    } else {
        let ret_sig = if func.return_type == TypeId::Unit {
            String::new()
        } else {
            format!(" -> {}", func.return_type.rust_name())
        };
        let res_var = match func.result_symbol {
            Some(sid) => format!("v{}", sid.0),
            None => "__nex_contract_result".to_string(),
        };
        if func.is_async {
            out.push_str(&format!("    let {res_var} = (async {{\n"));
            for stmt in &func.body {
                emit_stmt(stmt, 2, &fn_ctx, out);
            }
            out.push_str("    }).await;\n");
        } else {
            out.push_str(&format!("    let {res_var} = (||{ret_sig} {{\n"));
            for stmt in &func.body {
                emit_stmt(stmt, 2, &fn_ctx, out);
            }
            out.push_str("    })();\n");
        }
        fn_ctx.in_contract = true;
        for ens in &func.ensures {
            let e = emit_expr(ens, false, &fn_ctx);
            out.push_str(&format!(
                "    assert!({e}, \"violación de contrato ensures en {}\");\n",
                func.name
            ));
        }
        if func.return_type != TypeId::Unit {
            out.push_str(&format!("    {res_var}\n"));
        }
    }
    out.push_str("}\n");
}

fn emit_stmt(stmt: &HirStmt, indent: usize, ctx: &EmitCtx, out: &mut String) {
    let pad = "    ".repeat(indent);
    match &stmt.kind {
        HirStmtKind::Let {
            symbol,
            mutable,
            ty,
            expr,
        } => {
            let mut_kw = if *mutable { "mut " } else { "" };
            let e = emit_expr(expr, false, ctx);
            if ty.is_future() {
                out.push_str(&format!(
                    "{pad}let {mut_kw}v{} = {e}; // @nex {}:{}\n",
                    symbol.0, stmt.span.line, stmt.span.col
                ));
            } else {
                out.push_str(&format!(
                    "{pad}let {mut_kw}v{}: {} = {e}; // @nex {}:{}\n",
                    symbol.0,
                    ty.rust_name(),
                    stmt.span.line,
                    stmt.span.col
                ));
            }
        }
        HirStmtKind::Assign { symbol, expr } => {
            if let Some(fbip_line) = fbip::try_emit_fbip_assign(*symbol, expr, &pad, stmt.span, ctx)
            {
                ctx.fbip_rewrites
                    .set(ctx.fbip_rewrites.get().saturating_add(1));
                out.push_str(&fbip_line);
                out.push('\n');
                return;
            }
            let e = emit_expr(expr, false, ctx);
            let lhs = ctx.var_expr(*symbol);
            if ctx.inout_symbols.contains(symbol) {
                out.push_str(&format!(
                    "{pad}*{lhs} = {e}; // @nex {}:{}\n",
                    stmt.span.line, stmt.span.col
                ));
            } else {
                out.push_str(&format!(
                    "{pad}{lhs} = {e}; // @nex {}:{}\n",
                    stmt.span.line, stmt.span.col
                ));
            }
        }
        HirStmtKind::FieldAssign {
            symbol,
            field,
            expr,
            ..
        } => {
            let e = emit_expr(expr, false, ctx);
            let lhs = ctx.var_expr(*symbol);
            out.push_str(&format!(
                "{pad}{lhs}.f_{field} = {e}; // @nex {}:{}\n",
                stmt.span.line, stmt.span.col
            ));
        }
        HirStmtKind::IndexAssign {
            symbol,
            target_ty,
            index,
            expr,
        } => {
            let lhs = ctx.var_expr(*symbol);
            let val = emit_expr(expr, false, ctx);
            match target_ty {
                TypeId::MapStringI64
                | TypeId::MapStringF64
                | TypeId::MapStringBool
                | TypeId::MapStringString => {
                    let key = emit_expr(index, true, ctx);
                    out.push_str(&format!(
                        "{pad}{lhs}.insert(({key}).to_string(), {val}); // @nex {}:{}\n",
                        stmt.span.line, stmt.span.col
                    ));
                }
                _ => {
                    let idx = emit_expr(index, false, ctx);
                    out.push_str(&format!(
                        "{pad}*({lhs}.get_mut(usize::try_from({idx}).expect(\"list index out of bounds\")).expect(\"list index out of bounds\")) = {val}; // @nex {}:{}\n",
                        stmt.span.line, stmt.span.col
                    ));
                }
            }
        }
        HirStmtKind::Print(expr) => {
            if expr.ty.is_future() {
                out.push_str(&format!(
                    "{pad}println!(\"Future<pending>\"); // @nex {}:{}\n",
                    stmt.span.line, stmt.span.col
                ));
                return;
            }
            let e = emit_expr(expr, true, ctx);
            let fmt_str = match expr.ty {
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_)
                | TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultBytes
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_)
                | TypeId::ListI64
                | TypeId::ListF64
                | TypeId::ListBool
                | TypeId::ListString
                | TypeId::ListStruct(_)
                | TypeId::ListEnum(_)
                | TypeId::MapStringI64
                | TypeId::MapStringF64
                | TypeId::MapStringBool
                | TypeId::MapStringString
                | TypeId::Bytes
                | TypeId::Struct(_) => "{:?}",
                _ => "{}",
            };
            out.push_str(&format!(
                "{pad}println!(\"{fmt_str}\", {e}); // @nex {}:{}\n",
                stmt.span.line, stmt.span.col
            ));
        }
        HirStmtKind::Assert(expr) => {
            let e = emit_expr(expr, false, ctx);
            out.push_str(&format!(
                "{pad}assert!({e}); // @nex {}:{}\n",
                stmt.span.line, stmt.span.col
            ));
        }
        HirStmtKind::AssertEq { left, right } => {
            let l = emit_ref(left, ctx);
            let r = emit_ref(right, ctx);
            out.push_str(&format!(
                "{pad}assert_eq!({l}, {r}); // @nex {}:{}\n",
                stmt.span.line, stmt.span.col
            ));
        }
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => {
            let c = emit_expr(cond, false, ctx);
            out.push_str(&format!("{pad}if {c} {{\n"));
            for s in then_stmts {
                emit_stmt(s, indent + 1, ctx, out);
            }
            out.push_str(&format!("{pad}}}"));
            if !else_stmts.is_empty() {
                out.push_str(" else {\n");
                for s in else_stmts {
                    emit_stmt(s, indent + 1, ctx, out);
                }
                out.push_str(&format!("{pad}}}"));
            }
            out.push('\n');
        }
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            let c = emit_expr(cond, false, ctx);
            if invariants.is_empty() && decreases.is_none() {
                if matches!(cond.kind, HirExprKind::BoolLit(true)) {
                    out.push_str(&format!("{pad}loop {{\n"));
                } else {
                    out.push_str(&format!("{pad}while {c} {{\n"));
                }
                for s in body {
                    emit_stmt(s, indent + 1, ctx, out);
                }
                out.push_str(&format!("{pad}}}\n"));
            } else {
                out.push_str(&format!("{pad}loop {{\n"));
                let inner_pad = "    ".repeat(indent + 1);
                for inv in invariants {
                    let ie = emit_expr(inv, false, ctx);
                    out.push_str(&format!(
                        "{inner_pad}assert!({ie}, \"violación de contrato invariant en while\");\n"
                    ));
                }
                out.push_str(&format!(
                    "{inner_pad}if !({c}) {{\n{inner_pad}    break;\n{inner_pad}}}\n"
                ));
                if let Some(dec) = decreases {
                    let de = emit_expr(dec, false, ctx);
                    out.push_str(&format!(
                        "{inner_pad}let __nex_dec_before: i64 = {de};\n\
                         {inner_pad}assert!(__nex_dec_before >= 0, \"violación de contrato decreases (< 0) en while\");\n"
                    ));
                }
                for s in body {
                    emit_stmt(s, indent + 1, ctx, out);
                }
                if let Some(dec) = decreases {
                    let de = emit_expr(dec, false, ctx);
                    out.push_str(&format!(
                        "{inner_pad}let __nex_dec_after: i64 = {de};\n\
                         {inner_pad}assert!(__nex_dec_after < __nex_dec_before, \"violación de contrato decreases (no decrece) en while\");\n"
                    ));
                }
                out.push_str(&format!("{pad}}}\n"));
            }
        }
        HirStmtKind::For {
            var,
            var_ty,
            iter,
            body,
        } => {
            let it = emit_expr(iter, true, ctx);
            if matches!(
                iter.ty,
                TypeId::MapStringI64
                    | TypeId::MapStringF64
                    | TypeId::MapStringBool
                    | TypeId::MapStringString
            ) {
                out.push_str(&format!("{pad}for v{}_ref in ({it}).keys() {{\n", var.0));
                out.push_str(&format!(
                    "{pad}    let v{}: String = v{}_ref.clone();\n",
                    var.0, var.0
                ));
            } else if *var_ty == TypeId::String
                || matches!(*var_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                out.push_str(&format!("{pad}for v{}_ref in ({it}).iter() {{\n", var.0));
                out.push_str(&format!(
                    "{pad}    let v{}: {} = v{}_ref.clone();\n",
                    var.0,
                    var_ty.rust_name(),
                    var.0
                ));
            } else {
                out.push_str(&format!("{pad}for &v{} in ({it}).iter() {{\n", var.0));
            }
            for s in body {
                emit_stmt(s, indent + 1, ctx, out);
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        HirStmtKind::ForRange {
            var,
            start,
            end,
            inclusive,
            body,
        } => {
            let s_expr = emit_expr(start, false, ctx);
            let e_expr = emit_expr(end, false, ctx);
            let range_op = if *inclusive { "..=" } else { ".." };
            out.push_str(&format!(
                "{pad}for v{} in ({s_expr}){range_op}({e_expr}) {{\n",
                var.0
            ));
            for s in body {
                emit_stmt(s, indent + 1, ctx, out);
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        HirStmtKind::Match { scrutinee, arms } => {
            let s = emit_expr(scrutinee, false, ctx);
            out.push_str(&format!("{pad}match ({s}) {{\n"));
            let arm_pad = "    ".repeat(indent + 1);
            for arm in arms {
                let pat = emit_pattern(&arm.pattern);
                if let Some(g) = &arm.guard {
                    let gs = emit_expr(g, false, ctx);
                    out.push_str(&format!("{arm_pad}{pat} if {gs} => {{\n"));
                } else {
                    out.push_str(&format!("{arm_pad}{pat} => {{\n"));
                }
                for st in &arm.body {
                    emit_stmt(st, indent + 2, ctx, out);
                }
                out.push_str(&format!("{arm_pad}}}\n"));
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        HirStmtKind::Break => {
            out.push_str(&format!("{pad}break;\n"));
        }
        HirStmtKind::Continue => {
            out.push_str(&format!("{pad}continue;\n"));
        }
        HirStmtKind::Scope(stmts) => {
            out.push_str(&format!("{pad}std::thread::scope(|__nex_scope| {{\n"));
            for s in stmts {
                emit_stmt(s, indent + 1, ctx, out);
            }
            out.push_str(&format!("{pad}}});\n"));
        }
        HirStmtKind::Spawn(body) => {
            let captures = collect_spawn_captures(body);
            let mut spawn_ctx = ctx.clone();
            out.push_str(&format!("{pad}{{\n"));
            for sid in &captures {
                let cap_expr = if ctx.inout_symbols.contains(sid) {
                    format!("(*{}).clone()", ctx.var_expr(*sid))
                } else {
                    format!("({}).clone()", ctx.var_expr(*sid))
                };
                out.push_str(&format!("{pad}    let v{} = {cap_expr};\n", sid.0));
                spawn_ctx.state_symbols.remove(sid);
                spawn_ctx.inout_symbols.remove(sid);
            }
            out.push_str(&format!("{pad}    __nex_scope.spawn(move || {{\n"));
            for s in body {
                emit_stmt(s, indent + 2, &spawn_ctx, out);
            }
            out.push_str(&format!("{pad}    }});\n"));
            out.push_str(&format!("{pad}}}\n"));
        }
        HirStmtKind::Return(opt) => match opt {
            Some(e) => {
                let re = emit_expr(e, false, ctx);
                out.push_str(&format!("{pad}return {re};\n"));
            }
            None => out.push_str(&format!("{pad}return;\n")),
        },
        HirStmtKind::Expr(expr) => {
            let e = emit_expr(expr, false, ctx);
            out.push_str(&format!("{pad}let _ = {e};\n"));
        }
    }
}

fn emit_ref(expr: &HirExpr, ctx: &EmitCtx) -> String {
    if let HirExprKind::Var(sid) = expr.kind {
        if ctx.inout_symbols.contains(&sid) {
            format!("(&*{})", ctx.var_expr(sid))
        } else {
            format!("(&{})", ctx.var_expr(sid))
        }
    } else if let (HirExprKind::FieldAccess { target, field, .. }, Some(_)) =
        (&expr.kind, borrowed_root(expr))
    {
        format!("(&{}.f_{field})", emit_ref(target, ctx))
    } else {
        format!("(&({}))", emit_expr(expr, false, ctx))
    }
}

fn emit_expr(expr: &HirExpr, borrow_read: bool, ctx: &EmitCtx) -> String {
    match &expr.kind {
        HirExprKind::IntLit(v) => match expr.ty {
            TypeId::I8 => {
                let n = *v as i8;
                if n == i8::MIN {
                    "i8::MIN".to_string()
                } else {
                    format!("({n}i8)")
                }
            }
            TypeId::I16 => {
                let n = *v as i16;
                if n == i16::MIN {
                    "i16::MIN".to_string()
                } else {
                    format!("({n}i16)")
                }
            }
            TypeId::I32 => {
                let n = *v as i32;
                if n == i32::MIN {
                    "i32::MIN".to_string()
                } else {
                    format!("({n}i32)")
                }
            }
            _ => {
                if *v == i64::MIN {
                    "i64::MIN".to_string()
                } else {
                    format!("({v}i64)")
                }
            }
        },
        HirExprKind::UIntLit(v) => match expr.ty {
            TypeId::U8 => format!("({}u8)", *v as u8),
            TypeId::U16 => format!("({}u16)", *v as u16),
            TypeId::U32 => format!("({}u32)", *v as u32),
            _ => format!("({v}u64)"),
        },
        HirExprKind::FloatLit(bits) => format!("f64::from_bits(0x{bits:016x}_u64)"),
        HirExprKind::Float32Lit(bits) => format!("f32::from_bits(0x{bits:08x}_u32)"),
        HirExprKind::BoolLit(b) => b.to_string(),
        HirExprKind::StringLit(s) => format!("String::from({})", escape_rust_string(s)),
        HirExprKind::InoutVar(sid) => {
            let name = ctx.var_expr(*sid);
            if ctx.inout_symbols.contains(sid) {
                name
            } else {
                format!("(&mut {name})")
            }
        }
        HirExprKind::Var(sid) => {
            let name = ctx.var_expr(*sid);
            if ctx.inout_symbols.contains(sid) {
                if borrow_read {
                    format!("(&*{name})")
                } else if !expr.ty.is_copy() || matches!(expr.ty, TypeId::Enum(_)) {
                    format!("(*{name}).clone()")
                } else {
                    format!("(*{name})")
                }
            } else if borrow_read
                && (expr.ty.is_future()
                    || matches!(
                        expr.ty,
                        TypeId::String
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_)
                            | TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultBytes
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_)
                            | TypeId::ListI64
                            | TypeId::ListF64
                            | TypeId::ListBool
                            | TypeId::ListString
                            | TypeId::ListStruct(_)
                            | TypeId::ListEnum(_)
                            | TypeId::MapStringI64
                            | TypeId::MapStringF64
                            | TypeId::MapStringBool
                            | TypeId::MapStringString
                            | TypeId::Bytes
                            | TypeId::ChannelI64
                            | TypeId::ChannelString
                            | TypeId::CancelToken
                            | TypeId::Struct(_)
                            | TypeId::Enum(_)
                    ))
            {
                format!("(&{name})")
            } else if ctx.state_symbols.contains(sid)
                && (!expr.ty.is_copy() || matches!(expr.ty, TypeId::Enum(_)))
            {
                format!("({name}).clone()")
            } else {
                name
            }
        }
        HirExprKind::Unary { op, operand } => {
            let inner = emit_expr(operand, false, ctx);
            match op {
                UnaryOp::Neg => {
                    if expr.ty.is_float() {
                        format!("(-({inner}))")
                    } else if ctx.arith_elided(expr.span) {
                        format!("(({inner}).wrapping_neg())")
                    } else {
                        let ty_name = expr.ty.display_name();
                        format!(
                            "match ({inner}).checked_neg() {{ Some(__v) => __v, None => panic!(\"NX300: {ty_name} overflow\") }}"
                        )
                    }
                }
                UnaryOp::Not => format!("(!({inner}))"),
            }
        }
        HirExprKind::Binary { op, left, right } => {
            if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
                let l = emit_ref(left, ctx);
                let r = emit_ref(right, ctx);
                return if *op == BinaryOp::Eq {
                    format!("({l} == {r})")
                } else {
                    format!("({l} != {r})")
                };
            }
            let borrow_str = *op == BinaryOp::Add && left.ty == TypeId::String;
            let l = emit_expr(left, borrow_str, ctx);
            let r = emit_expr(right, borrow_str, ctx);
            let is_float = left.ty.is_float();
            let ty_name = left.ty.display_name();
            match op {
                BinaryOp::Add => {
                    if left.ty == TypeId::String {
                        format!("format!(\"{{}}{{}}\", {l}, {r})")
                    } else if is_float {
                        format!("({l} + {r})")
                    } else if ctx.arith_elided(expr.span) {
                        format!("(({l}).wrapping_add({r}))")
                    } else {
                        format!(
                            "match ({l}).checked_add({r}) {{ Some(__v) => __v, None => panic!(\"NX300: {ty_name} arithmetic overflow\") }}"
                        )
                    }
                }
                BinaryOp::Sub => {
                    if is_float {
                        format!("({l} - {r})")
                    } else if ctx.arith_elided(expr.span) {
                        format!("(({l}).wrapping_sub({r}))")
                    } else {
                        format!(
                            "match ({l}).checked_sub({r}) {{ Some(__v) => __v, None => panic!(\"NX300: {ty_name} arithmetic overflow\") }}"
                        )
                    }
                }
                BinaryOp::Mul => {
                    if is_float {
                        format!("({l} * {r})")
                    } else if ctx.arith_elided(expr.span) {
                        format!("(({l}).wrapping_mul({r}))")
                    } else {
                        format!(
                            "match ({l}).checked_mul({r}) {{ Some(__v) => __v, None => panic!(\"NX300: {ty_name} arithmetic overflow\") }}"
                        )
                    }
                }
                BinaryOp::Div => {
                    if is_float {
                        format!("({l} / {r})")
                    } else if ctx.div_elided(expr.span) {
                        format!("(({l}) / ({r}))")
                    } else {
                        format!(
                            "match ({l}).checked_div({r}) {{ Some(__v) => __v, None => panic!(\"NX300: {ty_name} division error\") }}"
                        )
                    }
                }
                BinaryOp::Rem => {
                    if ctx.div_elided(expr.span) {
                        format!("(({l}) % ({r}))")
                    } else {
                        format!(
                            "match ({l}).checked_rem({r}) {{ Some(__v) => __v, None => panic!(\"NX300: {ty_name} remainder error\") }}"
                        )
                    }
                }
                BinaryOp::Eq | BinaryOp::Ne => unreachable!(),
                BinaryOp::Lt => format!("({l} < {r})"),
                BinaryOp::Le => format!("({l} <= {r})"),
                BinaryOp::Gt => format!("({l} > {r})"),
                BinaryOp::Ge => format!("({l} >= {r})"),
                BinaryOp::And => format!("({l} && {r})"),
                BinaryOp::Or => format!("({l} || {r})"),
            }
        }
        HirExprKind::Call { callee, args } => {
            let refs = ctx.param_refs.get(callee.0 as usize);
            let rendered: Vec<String> = args
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    if refs.is_some_and(|r| r.get(i).copied().unwrap_or(false)) {
                        emit_ref(a, ctx)
                    } else {
                        emit_expr(a, false, ctx)
                    }
                })
                .collect();
            format!("nex_fn_{}({})", callee.0, rendered.join(", "))
        }
        HirExprKind::Builtin { op, args } => emit_builtin(*op, args, expr.ty, ctx),
        HirExprKind::ListMap {
            list,
            param,
            param_ty,
            body,
        } => {
            let xs = emit_expr(list, true, ctx);
            let b = emit_expr(body, false, ctx);
            if *param_ty == TypeId::String
                || matches!(*param_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                format!(
                    "({xs}).iter().map(|v{}_ref| {{ let v{}: {} = v{}_ref.clone(); {b} }}).collect::<Vec<_>>()",
                    param.0,
                    param.0,
                    param_ty.rust_name(),
                    param.0
                )
            } else {
                format!("({xs}).iter().map(|&v{}| {b}).collect::<Vec<_>>()", param.0)
            }
        }
        HirExprKind::ListFilter {
            list,
            param,
            param_ty,
            body,
        } => {
            let xs = emit_expr(list, true, ctx);
            let b = emit_expr(body, false, ctx);
            if *param_ty == TypeId::String
                || matches!(*param_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                format!(
                    "({xs}).iter().filter(|v{}_ref| {{ let v{}: {} = (*v{}_ref).clone(); {b} }}).cloned().collect::<Vec<{}>>()",
                    param.0,
                    param.0,
                    param_ty.rust_name(),
                    param.0,
                    param_ty.rust_name()
                )
            } else {
                format!(
                    "({xs}).iter().filter(|&&v{}| {b}).copied().collect::<Vec<{}>>()",
                    param.0,
                    param_ty.rust_name()
                )
            }
        }
        HirExprKind::ListAny {
            list,
            param,
            param_ty,
            body,
        } => {
            let xs = emit_expr(list, true, ctx);
            let b = emit_expr(body, false, ctx);
            if *param_ty == TypeId::String
                || matches!(*param_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                format!(
                    "({xs}).iter().any(|v{}_ref| {{ let v{}: {} = v{}_ref.clone(); {b} }})",
                    param.0,
                    param.0,
                    param_ty.rust_name(),
                    param.0
                )
            } else {
                format!("({xs}).iter().any(|&v{}| {b})", param.0)
            }
        }
        HirExprKind::ListAll {
            list,
            param,
            param_ty,
            body,
        } => {
            let xs = emit_expr(list, true, ctx);
            let b = emit_expr(body, false, ctx);
            if *param_ty == TypeId::String
                || matches!(*param_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                format!(
                    "({xs}).iter().all(|v{}_ref| {{ let v{}: {} = v{}_ref.clone(); {b} }})",
                    param.0,
                    param.0,
                    param_ty.rust_name(),
                    param.0
                )
            } else {
                format!("({xs}).iter().all(|&v{}| {b})", param.0)
            }
        }
        HirExprKind::ListFind {
            list,
            param,
            param_ty,
            body,
        } => {
            let xs = emit_expr(list, true, ctx);
            let b = emit_expr(body, false, ctx);
            if *param_ty == TypeId::String
                || matches!(*param_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                format!(
                    "({xs}).iter().find(|v{}_ref| {{ let v{}: {} = (*v{}_ref).clone(); {b} }}).cloned()",
                    param.0,
                    param.0,
                    param_ty.rust_name(),
                    param.0
                )
            } else {
                format!("({xs}).iter().find(|&&v{}| {b}).copied()", param.0)
            }
        }
        HirExprKind::ListFold {
            list,
            init,
            acc,
            elem,
            elem_ty,
            body,
        } => {
            let xs = emit_expr(list, true, ctx);
            let iv = emit_expr(init, false, ctx);
            let b = emit_expr(body, false, ctx);
            if *elem_ty == TypeId::String || matches!(*elem_ty, TypeId::Struct(_) | TypeId::Enum(_))
            {
                format!(
                    "({xs}).iter().fold({iv}, |v{}, v{}_ref| {{ let v{}: {} = v{}_ref.clone(); {b} }})",
                    acc.0,
                    elem.0,
                    elem.0,
                    elem_ty.rust_name(),
                    elem.0
                )
            } else {
                format!("({xs}).iter().fold({iv}, |v{}, &v{}| {b})", acc.0, elem.0)
            }
        }
        HirExprKind::Some(inner) => format!("Some({})", emit_expr(inner, false, ctx)),
        HirExprKind::NoneLit => match expr.ty {
            TypeId::OptionString => "None::<String>".to_string(),
            TypeId::OptionF64 => "None::<f64>".to_string(),
            TypeId::OptionBool => "None::<bool>".to_string(),
            TypeId::OptionStruct(sid) => format!("None::<NexStruct{}>", sid.0),
            TypeId::OptionEnum(eid) => format!("None::<NexEnum{}>", eid.0),
            _ => "None::<i64>".to_string(),
        },
        HirExprKind::Ok(inner) => match expr.ty {
            TypeId::ResultF64 => {
                format!("Ok::<f64, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultBool => {
                format!("Ok::<bool, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultString => {
                format!("Ok::<String, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultBytes => {
                format!("Ok::<Vec<u8>, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultStruct(sid) => format!(
                "Ok::<NexStruct{}, String>({})",
                sid.0,
                emit_expr(inner, false, ctx)
            ),
            TypeId::ResultEnum(eid) => format!(
                "Ok::<NexEnum{}, String>({})",
                eid.0,
                emit_expr(inner, false, ctx)
            ),
            _ => format!("Ok::<i64, String>({})", emit_expr(inner, false, ctx)),
        },
        HirExprKind::Err(inner) => match expr.ty {
            TypeId::ResultF64 => {
                format!("Err::<f64, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultBool => {
                format!("Err::<bool, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultString => {
                format!("Err::<String, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultBytes => {
                format!("Err::<Vec<u8>, String>({})", emit_expr(inner, false, ctx))
            }
            TypeId::ResultStruct(sid) => format!(
                "Err::<NexStruct{}, String>({})",
                sid.0,
                emit_expr(inner, false, ctx)
            ),
            TypeId::ResultEnum(eid) => format!(
                "Err::<NexEnum{}, String>({})",
                eid.0,
                emit_expr(inner, false, ctx)
            ),
            _ => format!("Err::<i64, String>({})", emit_expr(inner, false, ctx)),
        },
        HirExprKind::ListLit(elems) => {
            if elems.is_empty() {
                match expr.ty {
                    TypeId::ListString => "Vec::<String>::new()".to_string(),
                    TypeId::ListF64 => "Vec::<f64>::new()".to_string(),
                    TypeId::ListBool => "Vec::<bool>::new()".to_string(),
                    TypeId::ListStruct(sid) => format!("Vec::<NexStruct{}>::new()", sid.0),
                    TypeId::ListEnum(eid) => format!("Vec::<NexEnum{}>::new()", eid.0),
                    _ => "Vec::<i64>::new()".to_string(),
                }
            } else {
                let items: Vec<String> = elems.iter().map(|e| emit_expr(e, false, ctx)).collect();
                format!("vec![{}]", items.join(", "))
            }
        }
        HirExprKind::MapLit(entries) => {
            let mut s = match expr.ty {
                TypeId::MapStringString => String::from(
                    "{ let mut __m = std::collections::BTreeMap::<String, String>::new(); ",
                ),
                TypeId::MapStringF64 => String::from(
                    "{ let mut __m = std::collections::BTreeMap::<String, f64>::new(); ",
                ),
                TypeId::MapStringBool => String::from(
                    "{ let mut __m = std::collections::BTreeMap::<String, bool>::new(); ",
                ),
                _ => String::from(
                    "{ let mut __m = std::collections::BTreeMap::<String, i64>::new(); ",
                ),
            };
            for (k, v) in entries {
                let ke = emit_expr(k, true, ctx);
                let ve = emit_expr(v, false, ctx);
                s.push_str(&format!("__m.insert(({ke}).to_string(), {ve}); "));
            }
            s.push_str("__m }");
            s
        }
        HirExprKind::Index { target, index } => {
            let t = emit_expr(target, true, ctx);
            if matches!(
                target.ty,
                TypeId::MapStringI64 | TypeId::MapStringF64 | TypeId::MapStringBool
            ) {
                let k = emit_expr(index, true, ctx);
                format!("({t}).get(({k}).as_str()).copied()")
            } else if target.ty == TypeId::MapStringString {
                let k = emit_expr(index, true, ctx);
                format!("({t}).get(({k}).as_str()).cloned()")
            } else {
                let i = emit_expr(index, false, ctx);
                if expr.ty == TypeId::String
                    || matches!(expr.ty, TypeId::Struct(_) | TypeId::Enum(_))
                {
                    format!(
                        "({t}).get(usize::try_from({i}).expect(\"list index out of bounds\")).cloned().expect(\"list index out of bounds\")"
                    )
                } else {
                    format!(
                        "({t}).get(usize::try_from({i}).expect(\"list index out of bounds\")).copied().expect(\"list index out of bounds\")"
                    )
                }
            }
        }
        HirExprKind::Len(inner) => {
            let v = emit_expr(inner, true, ctx);
            format!("(({v}).len() as i64)")
        }
        HirExprKind::ToString(inner) => {
            let v = emit_expr(inner, true, ctx);
            format!("format!(\"{{}}\", {v})")
        }
        HirExprKind::DbPut { key, value } => {
            let k = emit_expr(key, true, ctx);
            let v = emit_expr(value, false, ctx);
            if ctx.use_sqlite_kv {
                format!("nex_kv_put(({k}).as_str(), {v})")
            } else {
                format!(
                    "{{ let __v = {v}; NEX_KV.with(|m| m.borrow_mut().insert(({k}).to_string(), __v)); __v }}"
                )
            }
        }
        HirExprKind::DbGet(key) => {
            let k = emit_expr(key, true, ctx);
            if ctx.use_sqlite_kv {
                format!("nex_kv_get(({k}).as_str())")
            } else {
                format!("NEX_KV.with(|m| m.borrow().get(({k}).as_str()).copied())")
            }
        }
        HirExprKind::HttpStatus(url) => {
            let u = emit_expr(url, true, ctx);
            format!("nex_http_status(({u}).as_str())")
        }
        HirExprKind::StructInit { struct_id, fields } => {
            let parts: Vec<String> = fields
                .iter()
                .map(|(fname, fexpr)| format!("f_{fname}: {}", emit_expr(fexpr, false, ctx)))
                .collect();
            format!("NexStruct{} {{ {} }}", struct_id.0, parts.join(", "))
        }
        HirExprKind::FieldAccess { target, field, .. } => {
            let t = emit_expr(target, true, ctx);
            let base = format!("({t}).f_{field}");
            if !borrow_read && !expr.ty.is_copy() {
                format!("({base}).clone()")
            } else {
                base
            }
        }
        HirExprKind::Try(inner) => format!("({})?", emit_expr(inner, false, ctx)),
        HirExprKind::Await(inner) => {
            if ctx.in_async_fn {
                format!("({}).await", emit_expr(inner, false, ctx))
            } else {
                format!("nex_block_on({})", emit_expr(inner, false, ctx))
            }
        }
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            let c = emit_expr(cond, false, ctx);
            let t = emit_expr(then_expr, borrow_read, ctx);
            let e = emit_expr(else_expr, borrow_read, ctx);
            format!("(if {c} {{ {t} }} else {{ {e} }})")
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            let s = emit_expr(scrutinee, false, ctx);
            let mut parts = Vec::with_capacity(arms.len());
            for arm in arms {
                let pat = emit_pattern(&arm.pattern);
                let b = emit_expr(&arm.body, false, ctx);
                if let Some(g) = &arm.guard {
                    let gs = emit_expr(g, false, ctx);
                    parts.push(format!("{pat} if {gs} => {{ {b} }}"));
                } else {
                    parts.push(format!("{pat} => {{ {b} }}"));
                }
            }
            format!("(match ({s}) {{ {} }})", parts.join(", "))
        }
        HirExprKind::EnumVariant {
            enum_id,
            variant_idx,
            payload,
        } => match payload {
            Some(p) => format!(
                "NexEnum{}::V{variant_idx}({})",
                enum_id.0,
                emit_expr(p, false, ctx)
            ),
            None => format!("NexEnum{}::V{variant_idx}", enum_id.0),
        },
    }
}

fn emit_i64_lit_pat(v: i64) -> String {
    if v == i64::MIN {
        "i64::MIN".to_string()
    } else {
        format!("{v}")
    }
}

fn collect_pattern_defs(pattern: &HirPattern, defs: &mut HashSet<SymbolId>) {
    match pattern {
        HirPattern::Some(inner)
        | HirPattern::Ok(inner)
        | HirPattern::Err(inner)
        | HirPattern::EnumVariant {
            bind: Some(inner), ..
        } => {
            collect_pattern_defs(inner, defs);
        }
        HirPattern::Bind(s) => {
            defs.insert(*s);
        }
        HirPattern::Tuple { elems, .. } => {
            for e in elems {
                collect_pattern_defs(e, defs);
            }
        }
        HirPattern::Struct { fields, .. } => {
            for (_, _, p) in fields {
                collect_pattern_defs(p, defs);
            }
        }
        HirPattern::Or(pats) => {
            for p in pats {
                collect_pattern_defs(p, defs);
            }
        }
        _ => {}
    }
}

fn emit_pattern(pattern: &HirPattern) -> String {
    match pattern {
        HirPattern::Some(inner) => format!("Some({})", emit_pattern(inner)),
        HirPattern::None => "None".to_string(),
        HirPattern::Ok(inner) => format!("Ok({})", emit_pattern(inner)),
        HirPattern::Err(inner) => format!("Err({})", emit_pattern(inner)),
        HirPattern::Bool(b) => b.to_string(),
        HirPattern::Int(v) => emit_i64_lit_pat(*v),
        HirPattern::IntRange(lo, hi) => {
            format!("{}..={}", emit_i64_lit_pat(*lo), emit_i64_lit_pat(*hi))
        }
        HirPattern::Or(pats) => pats
            .iter()
            .map(emit_pattern)
            .collect::<Vec<_>>()
            .join(" | "),
        HirPattern::EnumVariant {
            enum_id,
            variant_idx,
            bind,
        } => match bind {
            Some(inner) => format!(
                "NexEnum{}::V{variant_idx}({})",
                enum_id.0,
                emit_pattern(inner)
            ),
            None => format!("NexEnum{}::V{variant_idx}", enum_id.0),
        },
        HirPattern::Bind(sid) => format!("v{}", sid.0),
        HirPattern::Tuple { struct_id, elems } => {
            let fields = elems
                .iter()
                .enumerate()
                .map(|(i, p)| format!("f__{i}: {}", emit_pattern(p)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("NexStruct{} {{ {fields} }}", struct_id.0)
        }
        HirPattern::Struct {
            struct_id,
            fields,
            has_rest,
        } => {
            let mut parts: Vec<String> = fields
                .iter()
                .map(|(fname, _, p)| format!("f_{fname}: {}", emit_pattern(p)))
                .collect();
            if *has_rest {
                parts.push("..".to_string());
            }
            format!("NexStruct{} {{ {} }}", struct_id.0, parts.join(", "))
        }
        HirPattern::Wildcard => "_".to_string(),
    }
}

fn escape_rust_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 32 || (c as u32) > 126 => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_mir::lower_and_check;
    use nex_sema::analyze;
    use nex_syntax::parse;

    #[test]
    fn emits_safe_checked_rust() {
        let src = r#"let a = 40; let b = a + 2; print("Nexary"); print(b);"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("#![forbid(unsafe_code)]"));
        assert!(rust.contains(".checked_add("));
        assert!(rust.contains("String::from(\"Nexary\")"));
    }

    #[test]
    fn escapes_hostile_strings_and_keywords() {
        let src = r#"let unsafe = "\";"; print(unsafe);"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("let v0: String"));
        assert!(!rust.contains("let unsafe"));
        assert!(rust.contains("\\\";"));
    }

    #[test]
    fn emits_ieee754_float_without_fast_math() {
        let src = r#"let a: f64 = 1.5; let b: Float = 2.25; let c = a + b * 2.0; print(c);"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("f64::from_bits("));
        assert!(rust.contains("let v2: f64"));
        assert!(!rust.contains(".checked_add("));
    }

    #[test]
    fn emits_aot_canvas_app_from_reactive_nex() {
        let src = r#"
fn double_step(n: i64) -> i64 {
    return n + 2;
}
app ReactiveCounter {
    state count: i64 = 0;
    state title: String = "Hola";
    on "inc" {
        count = double_step(count);
    }
    view {
        heading(title);
        text(count);
        button("+2", "inc");
        input("Nota", "Escribe...", "note");
    }
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let app_rs = emit_rust_app(&mir).expect("emit app");
        assert!(app_rs.contains("#![forbid(unsafe_code)]"));
        assert!(app_rs.contains("pub struct ReactiveCounterApp"));
        assert!(app_rs.contains("impl CanvasApp for ReactiveCounterApp"));
        assert!(app_rs.contains("self.v1 = nex_fn_0(self.v1)"));
        assert!(app_rs.contains("\"inc\" =>"));
        assert!(app_rs.contains("UiNode::button("));
    }

    #[test]
    fn emits_structured_concurrency_scope_spawn_and_channel() {
        let src = r#"
let ch: Channel<i64> = channel(4);
let base = 7;
scope {
    spawn {
        chan_send(ch, base * 2);
    }
}
chan_close(ch);
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("struct NexChannel<T>"));
        assert!(rust.contains("std::thread::scope(|__nex_scope|"));
        assert!(rust.contains("__nex_scope.spawn(move ||"));
        assert!(rust.contains("NexChannel::<i64>::new("));
    }

    #[test]
    fn emits_fbip_in_place_reuse_for_list_bytes_and_string_loops() {
        let src = r#"
let mut xs: List<i64> = [];
let tail_xs: List<i64> = [9, 8];
let mut fs: List<f64> = [3.0, 1.0, 2.0];
let mut bs: Bytes = bytes_new();
let tail_bs: Bytes = bytes_from_str("ok");
let mut s: String = "";
let suffix: String = "!";
for i in 0..4 {
    xs = append(xs, i);
    xs = append(xs, len(xs));
    bs = bytes_push(bs, i);
    bs = bytes_push_u8(bs, 7);
    s = s + "a";
    s = s + suffix;
}
xs = list_concat(xs, tail_xs);
xs = reverse(xs);
xs = sort(xs);
xs = list_sort_desc(xs);
fs = sort(fs);
fs = list_sort_desc(fs);
bs = bytes_concat(bs, tail_bs);
bs = bytes_reverse(bs);
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let (rust, stats) = emit_rust_with_stats(&mir);
        assert_eq!(stats.in_place_rewrites, 14);
        assert!(rust.contains("let __fbip_el ="));
        assert!(rust.contains(".push(__fbip_el);"));
        assert!(rust.contains("u8::try_from("));
        assert!(rust.contains("let __fbip_b: u8 ="));
        assert!(rust.contains(".push(__fbip_b);"));
        assert!(rust.contains(".push_str(\"a\");"));
        assert!(rust.contains(".push_str(__fbip_rhs.as_str());"));
        assert!(rust.contains(".extend(__fbip_rhs);"));
        assert!(rust.contains(".extend_from_slice(__fbip_rhs.as_slice());"));
        assert!(rust.contains(".reverse();"));
        assert!(rust.contains(".sort();"));
        assert!(rust.contains(".sort_by(f64::total_cmp);"));
        assert!(rust.contains(".sort_by(|__a, __b| __b.cmp(__a));"));
        assert!(rust.contains(".sort_by(|__a, __b| __b.total_cmp(__a));"));
    }

    #[test]
    fn fbip_preserves_self_aliasing_safety_for_self_concat_and_self_add() {
        let src = r#"
let mut xs: List<i64> = [1, 2];
let mut bs: Bytes = bytes_from_str("hi");
let mut s: String = "ab";
xs = list_concat(xs, xs);
xs = list_concat(xs, reverse(xs));
bs = bytes_concat(bs, bs);
s = s + s;
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let (rust, stats) = emit_rust_with_stats(&mir);
        assert_eq!(stats.in_place_rewrites, 0);
        assert!(!rust.contains("__fbip_"));
        assert!(rust.contains(".extend_from_slice("));
        assert!(rust.contains("format!(\"{}{}\","));
    }

    #[test]
    fn emits_zero_unsafe_async_fn_await_join2_and_yield_runtime() {
        let src = r#"
async fn step(n: i64) -> i64 {
    await async_yield();
    return n + 1;
}
async fn combine(x: i64, y: i64) -> i64 {
    let fa = step(x);
    let fb = step(y);
    let pair = await async_join2(fa, fb);
    return pair.0 + pair.1;
}
let total = await combine(10, 20);
assert_eq(total, 32);
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("#![forbid(unsafe_code)]"));
        assert!(!rust.contains("unsafe "));
        assert!(rust.contains("struct NexThreadWaker"));
        assert!(rust.contains("fn nex_block_on<"));
        assert!(rust.contains("struct NexYieldNow(bool)"));
        assert!(rust.contains("struct NexJoin2<"));
        assert!(rust.contains("async fn nex_async_tcp_roundtrip("));
        assert!(rust.contains("async fn nex_async_http_get("));
        assert!(rust.contains("async fn nex_fn_0("));
        assert!(rust.contains("async fn nex_fn_1("));
        assert!(rust.contains("NexYieldNow(false)"));
        assert!(rust.contains("NexJoin2::new("));
        assert!(rust.contains(".await"));
        assert!(rust.contains("nex_block_on("));
    }

    #[test]
    fn emits_nex_block_on_for_top_level_and_test_await() {
        let src = r#"
async fn compute(n: i64) -> i64 {
    return n * 3;
}
let top_val = await compute(7);
assert_eq(top_val, 21);
test "async_in_test" {
    let fut = compute(4);
    let res = await fut;
    assert_eq(res, 12);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("async fn nex_fn_0("));
        assert_eq!(rust.matches("nex_block_on(").count(), 2);
        assert!(!rust.contains(": NexFuture<"));
    }

    #[test]
    fn proven_fast_elides_only_certified_body_ops_and_keeps_contracts_checked() {
        let src = r#"
fn safe_sq(x: i64) -> i64
    requires(x >= 0 && x <= 1000)
    ensures(result >= 0)
{
    return x * x + 1;
}

fn risky_add(a: i64, b: i64) -> i64 {
    return a + b;
}
"#;
        let mut mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        // Mark ONLY fn 0 (`safe_sq`) as proven overflow-free; leave fn 1 (`risky_add`) uncertified.
        mir.proofs
            .proven_overflow_free_fns
            .insert(mir.hir.functions[0].id);

        let checked_rs = emit_rust(&mir);
        assert!(checked_rs.contains("checked_mul"));
        assert!(!checked_rs.contains("wrapping_mul"));

        let (fast_rs, elided) = emit_rust_proven_fast(&mir);
        assert_eq!(elided, 2, "expected mul + add elided in safe_sq");
        assert!(fast_rs.contains("#![forbid(unsafe_code)]"));
        assert!(
            fast_rs.contains("assert!("),
            "requires/ensures must remain asserted"
        );
        assert!(fast_rs.contains("wrapping_mul"));
        assert!(fast_rs.contains("wrapping_add"));
        // Uncertified `risky_add` MUST retain checked_add!
        assert!(fast_rs.contains("checked_add"));
    }

    #[test]
    fn emits_mocked_unit_tests_and_property_tests_safely() {
        let src = r#"
test "mocked net fs clock" with mock_net("https://x.test" => 200), mock_fs("/a" => "hi"), mock_clock(123456) {
    assert_eq(unwrap_or(http_status("https://x.test"), 0), 200);
    assert_eq(unwrap_or(read_file("/a"), ""), "hi");
    assert_eq(clock_now(), 123456);
}

property "add id" (x: i64 in -100..=100, b: bool) {
    if b {
        assert_eq(x + 0, x);
    }
}

print(42);
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let rust = emit_rust(&mir);
        assert!(rust.contains("#![forbid(unsafe_code)]"));
        assert!(rust.contains("fn nex_test_0()"));
        assert!(rust.contains("let nex_http_status ="));
        assert!(rust.contains("let _nex_mock_fs ="));
        assert!(rust.contains("let nex_clock_now = || -> i64 { 123456_i64 };"));
        assert!(rust.contains("fn nex_prop_0()"));
        assert!(rust.contains("for _case in 0..64usize"));
    }
}
