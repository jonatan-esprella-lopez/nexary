//! Standalone W3C WebAssembly 1.0 MVP bump-heap runtime (`List<i64>`, `Bytes`, `String`)
//! for `nex-wasm` with zero host imports and `#![forbid(unsafe_code)]`.
//!
//! Memory map (when `needs_heap` is true):
//! - `0 .. 64`: null guard
//! - `64 .. 65536`: `.rodata` string literal pool (Wasm Data Section `0x0B`)
//! - `65536 .. 262144`: shadow stack (`$sp` = Global 0, grows downward, floor guard at 65536)
//! - `262144 ..`: bump heap (`$hp` = Global 1, grows upward via `memory.grow 0`, 8-byte aligned)
//!
//! Uniform 12-byte heap header (pointed to by `i32` handle):
//! - `+0`: `len: i32` (element count for `List<i64>`, byte count for `Bytes`/`String`)
//! - `+4`: `cap: i32` (allocated capacity in elements/bytes)
//! - `+8`: `data_ptr: i32` (linear memory pointer to contiguous buffer)

use crate::aggregates::write_memarg;
use crate::{
    write_sleb128_i32, write_sleb128_i64, write_uleb128, WasmError, WASM_EMPTY, WASM_I32, WASM_I64,
};
use nex_sema::{BuiltinOp, HirExpr, HirExprKind, HirFn, HirStmt, HirStmtKind, SymbolId, TypeId};
use std::collections::{HashMap, HashSet};

pub(crate) const WASM_RODATA_BASE: u32 = 64;
pub(crate) const WASM_RODATA_LIMIT: u32 = 65_536;
pub(crate) const WASM_STACK_FLOOR: u32 = 65_536;
pub(crate) const WASM_HEAP_MIN_PAGES: u8 = 5; // 320 KiB (256 KiB stack/rodata + 64 KiB initial heap)
pub(crate) const WASM_HEAP_MAX_PAGES: u8 = 16; // 1 MiB max
pub(crate) const WASM_HEAP_BASE: i32 = 262_144; // 4 * 65536
pub(crate) const WASM_HP_GLOBAL: u32 = 1;

pub(crate) fn is_heap_handle_type(ty: TypeId) -> bool {
    let ty = ty.future_inner().unwrap_or(ty);
    matches!(ty, TypeId::ListI64 | TypeId::Bytes | TypeId::String)
}

pub(crate) fn funcs_use_heap(funcs: &[&HirFn]) -> bool {
    for f in funcs {
        if f.params.iter().any(|(_, t)| is_heap_handle_type(*t))
            || is_heap_handle_type(f.return_type)
            || stmts_use_heap(&f.body)
        {
            return true;
        }
    }
    false
}

fn stmts_use_heap(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Let { ty, expr, .. } => is_heap_handle_type(*ty) || expr_uses_heap(expr),
        HirStmtKind::Assign { expr, .. }
        | HirStmtKind::FieldAssign { expr, .. }
        | HirStmtKind::Print(expr)
        | HirStmtKind::Assert(expr)
        | HirStmtKind::Expr(expr) => expr_uses_heap(expr),
        HirStmtKind::AssertEq { left, right } => {
            is_heap_handle_type(left.ty) || expr_uses_heap(left) || expr_uses_heap(right)
        }
        HirStmtKind::IndexAssign { .. } | HirStmtKind::For { .. } => true,
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => expr_uses_heap(cond) || stmts_use_heap(then_stmts) || stmts_use_heap(else_stmts),
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            expr_uses_heap(cond)
                || invariants.iter().any(expr_uses_heap)
                || decreases.as_ref().is_some_and(expr_uses_heap)
                || stmts_use_heap(body)
        }
        HirStmtKind::ForRange {
            start, end, body, ..
        } => expr_uses_heap(start) || expr_uses_heap(end) || stmts_use_heap(body),
        HirStmtKind::Match { scrutinee, arms } => {
            expr_uses_heap(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_heap) || stmts_use_heap(&a.body)
                })
        }
        HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => stmts_use_heap(body),
        HirStmtKind::Return(Some(e)) => expr_uses_heap(e),
        HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => false,
    })
}

fn expr_uses_heap(expr: &HirExpr) -> bool {
    if is_heap_handle_type(expr.ty) {
        return true;
    }
    match &expr.kind {
        HirExprKind::StringLit(_)
        | HirExprKind::ListLit(_)
        | HirExprKind::Ok(_)
        | HirExprKind::Err(_)
        | HirExprKind::Try(_)
        | HirExprKind::Index { .. }
        | HirExprKind::Len(_) => true,
        HirExprKind::Builtin { op, args } => {
            matches!(
                op,
                BuiltinOp::Append
                    | BuiltinOp::ListConcat
                    | BuiltinOp::Reverse
                    | BuiltinOp::Sort
                    | BuiltinOp::ListSumI64
                    | BuiltinOp::BytesNew
                    | BuiltinOp::BytesFromStr
                    | BuiltinOp::BytesPush
                    | BuiltinOp::BytesPushU8
                    | BuiltinOp::BytesGetU8
                    | BuiltinOp::BytesReadU16Be
                    | BuiltinOp::BytesReadU32Be
                    | BuiltinOp::BytesConcat
                    | BuiltinOp::BytesReverse
                    | BuiltinOp::Contains
                    | BuiltinOp::StartsWith
                    | BuiltinOp::EndsWith
            ) || args.iter().any(expr_uses_heap)
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Await(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        } => expr_uses_heap(operand),
        HirExprKind::Binary { left, right, .. } => expr_uses_heap(left) || expr_uses_heap(right),
        HirExprKind::Call { args, .. } => args.iter().any(expr_uses_heap),
        HirExprKind::StructInit { fields, .. } => fields.iter().any(|(_, e)| expr_uses_heap(e)),
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_uses_heap(p),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => expr_uses_heap(cond) || expr_uses_heap(then_expr) || expr_uses_heap(else_expr),
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_uses_heap(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_heap) || expr_uses_heap(&a.body)
                })
        }
        _ => false,
    }
}

pub(crate) fn expr_references_symbol(expr: &HirExpr, sym: SymbolId) -> bool {
    match &expr.kind {
        HirExprKind::Var(s) | HirExprKind::InoutVar(s) => *s == sym,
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
        | HirExprKind::Await(operand) => expr_references_symbol(operand, sym),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_references_symbol(left, sym) || expr_references_symbol(right, sym),
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => args.iter().any(|a| expr_references_symbol(a, sym)),
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_references_symbol(k, sym) || expr_references_symbol(v, sym)),
        HirExprKind::StructInit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_references_symbol(e, sym))
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_references_symbol(p, sym),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_references_symbol(cond, sym)
                || expr_references_symbol(then_expr, sym)
                || expr_references_symbol(else_expr, sym)
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_references_symbol(scrutinee, sym)
                || arms.iter().any(|a| {
                    a.guard
                        .as_deref()
                        .is_some_and(|g| expr_references_symbol(g, sym))
                        || expr_references_symbol(&a.body, sym)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_references_symbol(list, sym) || expr_references_symbol(body, sym)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            expr_references_symbol(list, sym)
                || expr_references_symbol(init, sym)
                || expr_references_symbol(body, sym)
        }
        _ => false,
    }
}

// ============================================================================
// Read-Only String Pool (Wasm Data Section 0x0B)
// ============================================================================

#[derive(Debug, Clone, Default)]
pub(crate) struct RodataPool {
    pub bytes: Vec<u8>,
    pub entries: HashMap<String, (u32, u32)>, // literal -> (addr, len)
}

impl RodataPool {
    pub(crate) fn from_funcs(funcs: &[&HirFn]) -> Result<Self, WasmError> {
        let mut seen = HashSet::new();
        let mut ordered = Vec::new();
        for f in funcs {
            collect_str_stmts(&f.body, &mut seen, &mut ordered);
        }
        let mut pool = Self::default();
        for s in ordered {
            let addr = WASM_RODATA_BASE + pool.bytes.len() as u32;
            let len = s.len() as u32;
            if addr.saturating_add(len) > WASM_RODATA_LIMIT {
                return Err(WasmError::Unsupported(
                    "sección .rodata de literales String excede 64 KiB en nex-wasm".to_string(),
                ));
            }
            pool.bytes.extend_from_slice(s.as_bytes());
            pool.entries.insert(s, (addr, len));
        }
        Ok(pool)
    }

    pub(crate) fn emit_data_section_payload(&self) -> Option<Vec<u8>> {
        if self.bytes.is_empty() {
            return None;
        }
        let mut sec = Vec::new();
        write_uleb128(&mut sec, 1); // 1 active segment
        sec.push(0x00); // memory 0, active
        sec.push(0x41); // i32.const WASM_RODATA_BASE
        write_sleb128_i32(&mut sec, WASM_RODATA_BASE as i32);
        sec.push(0x0B); // end init expr
        write_uleb128(&mut sec, self.bytes.len() as u64);
        sec.extend_from_slice(&self.bytes);
        Some(sec)
    }
}

fn collect_str_stmts(stmts: &[HirStmt], seen: &mut HashSet<String>, out: &mut Vec<String>) {
    for s in stmts {
        match &s.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::Assign { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => collect_str_expr(expr, seen, out),
            HirStmtKind::AssertEq { left, right } => {
                collect_str_expr(left, seen, out);
                collect_str_expr(right, seen, out);
            }
            HirStmtKind::IndexAssign { index, expr, .. } => {
                collect_str_expr(index, seen, out);
                collect_str_expr(expr, seen, out);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_str_expr(cond, seen, out);
                collect_str_stmts(then_stmts, seen, out);
                collect_str_stmts(else_stmts, seen, out);
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                collect_str_expr(cond, seen, out);
                for inv in invariants {
                    collect_str_expr(inv, seen, out);
                }
                if let Some(dec) = decreases {
                    collect_str_expr(dec, seen, out);
                }
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_str_expr(iter, seen, out);
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_str_expr(start, seen, out);
                collect_str_expr(end, seen, out);
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_str_expr(scrutinee, seen, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_str_expr(g, seen, out);
                    }
                    collect_str_stmts(&arm.body, seen, out);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::Return(Some(e)) => collect_str_expr(e, seen, out),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_str_expr(expr: &HirExpr, seen: &mut HashSet<String>, out: &mut Vec<String>) {
    match &expr.kind {
        HirExprKind::StringLit(s) => {
            if seen.insert(s.clone()) {
                out.push(s.clone());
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
        | HirExprKind::Await(operand) => collect_str_expr(operand, seen, out),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_str_expr(left, seen, out);
            collect_str_expr(right, seen, out);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_str_expr(a, seen, out);
            }
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_str_expr(k, seen, out);
                collect_str_expr(v, seen, out);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, e) in fields {
                collect_str_expr(e, seen, out);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_str_expr(p, seen, out),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_str_expr(cond, seen, out);
            collect_str_expr(then_expr, seen, out);
            collect_str_expr(else_expr, seen, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_str_expr(scrutinee, seen, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_str_expr(g, seen, out);
                }
                collect_str_expr(&arm.body, seen, out);
            }
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            collect_str_expr(list, seen, out);
            collect_str_expr(body, seen, out);
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            collect_str_expr(list, seen, out);
            collect_str_expr(init, seen, out);
            collect_str_expr(body, seen, out);
        }
        _ => {}
    }
}

// ============================================================================
// Pure Wasm 1.0 MVP Helper Functions (24 helpers, unexported)
// ============================================================================

pub(crate) const HEAP_HELPER_COUNT: u32 = 24;

#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapHelperIndices {
    pub heap_alloc: u32,
    pub mem_copy_dyn: u32,
    pub header_new: u32,
    pub list_push_inplace: u32,
    pub list_append_clone: u32,
    pub list_get: u32,
    pub list_set: u32,
    pub list_sum: u32,
    pub list_concat: u32,
    pub list_reverse: u32,
    pub list_sort: u32,
    pub list_eq: u32,
    pub bytes_from_raw: u32,
    pub bytes_push_u8_inplace: u32,
    pub bytes_push_u8: u32,
    pub bytes_push: u32,
    pub bytes_get_u8: u32,
    pub bytes_read_u16_be: u32,
    pub bytes_read_u32_be: u32,
    pub bytes_concat: u32,
    pub bytes_append_inplace: u32,
    pub bytes_reverse: u32,
    pub bytes_eq: u32,
    pub str_contains: u32,
    // starts_with / ends_with are small enough to fold cleanly via bytes_match_at? Wait:
    // keep explicit helpers for crystal clarity; total = 26 helpers!
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapHelpers {
    pub idx: HeapHelperIndices,
    pub str_starts_with: u32,
    pub str_ends_with: u32,
}

impl HeapHelpers {
    pub(crate) const COUNT: u32 = HEAP_HELPER_COUNT + 2; // 26 helpers

    pub(crate) fn allocate(base_fn_idx: u32) -> Self {
        let mut n = base_fn_idx;
        let mut next = || {
            let v = n;
            n += 1;
            v
        };
        let idx = HeapHelperIndices {
            heap_alloc: next(),
            mem_copy_dyn: next(),
            header_new: next(),
            list_push_inplace: next(),
            list_append_clone: next(),
            list_get: next(),
            list_set: next(),
            list_sum: next(),
            list_concat: next(),
            list_reverse: next(),
            list_sort: next(),
            list_eq: next(),
            bytes_from_raw: next(),
            bytes_push_u8_inplace: next(),
            bytes_push_u8: next(),
            bytes_push: next(),
            bytes_get_u8: next(),
            bytes_read_u16_be: next(),
            bytes_read_u32_be: next(),
            bytes_concat: next(),
            bytes_append_inplace: next(),
            bytes_reverse: next(),
            bytes_eq: next(),
            str_contains: next(),
        };
        let str_starts_with = next();
        let str_ends_with = next();
        Self {
            idx,
            str_starts_with,
            str_ends_with,
        }
    }

    pub(crate) fn emit_types_and_funcs(&self, type_sec: &mut Vec<u8>, func_sec: &mut Vec<u8>) {
        let sigs: [(&[u8], &[u8]); 26] = [
            (&[WASM_I32], &[WASM_I32]),             // heap_alloc(size) -> ptr
            (&[WASM_I32, WASM_I32, WASM_I32], &[]), // mem_copy_dyn(dst, src, n)
            (&[], &[WASM_I32]),                     // header_new() -> h
            (&[WASM_I32, WASM_I64], &[WASM_I32]),   // list_push_inplace(h, v) -> h
            (&[WASM_I32, WASM_I64], &[WASM_I32]),   // list_append_clone(h, v) -> h
            (&[WASM_I32, WASM_I64], &[WASM_I64]),   // list_get(h, idx) -> v
            (&[WASM_I32, WASM_I64, WASM_I64], &[]), // list_set(h, idx, v)
            (&[WASM_I32], &[WASM_I64]),             // list_sum(h) -> sum
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // list_concat(a, b) -> h
            (&[WASM_I32], &[WASM_I32]),             // list_reverse(h) -> h
            (&[WASM_I32], &[WASM_I32]),             // list_sort(h) -> h
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // list_eq(a, b) -> bool
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // bytes_from_raw(ptr, len) -> h
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // bytes_push_u8_inplace(h, b) -> h
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // bytes_push_u8(h, b) -> h
            (&[WASM_I32, WASM_I64], &[WASM_I32]),   // bytes_push(h, v) -> h
            (&[WASM_I32, WASM_I64], &[WASM_I32]),   // bytes_get_u8(h, idx) -> u8
            (&[WASM_I32, WASM_I64], &[WASM_I32]),   // bytes_read_u16_be(h, off) -> u16
            (&[WASM_I32, WASM_I64], &[WASM_I32]),   // bytes_read_u32_be(h, off) -> u32
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // bytes_concat(a, b) -> h
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // bytes_append_inplace(a, b) -> h
            (&[WASM_I32], &[WASM_I32]),             // bytes_reverse(h) -> h
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // bytes_eq(a, b) -> bool
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // str_contains(h, n) -> bool
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // str_starts_with(s, p) -> bool
            (&[WASM_I32, WASM_I32], &[WASM_I32]),   // str_ends_with(s, su) -> bool
        ];
        for (i, (params, results)) in sigs.iter().enumerate() {
            type_sec.push(0x60);
            write_uleb128(type_sec, params.len() as u64);
            type_sec.extend_from_slice(params);
            write_uleb128(type_sec, results.len() as u64);
            type_sec.extend_from_slice(results);
            let fidx = self.idx.heap_alloc + i as u32;
            write_uleb128(func_sec, u64::from(fidx));
        }
    }

    pub(crate) fn emit_code_bodies(&self, code_sec: &mut Vec<u8>) {
        let bodies = [
            self.body_heap_alloc(),
            self.body_mem_copy_dyn(),
            self.body_header_new(),
            self.body_list_push_inplace(),
            self.body_list_append_clone(),
            self.body_list_get(),
            self.body_list_set(),
            self.body_list_sum(),
            self.body_list_concat(),
            self.body_list_reverse(),
            self.body_list_sort(),
            self.body_list_eq(),
            self.body_bytes_from_raw(),
            self.body_bytes_push_u8_inplace(),
            self.body_bytes_push_u8(),
            self.body_bytes_push(),
            self.body_bytes_get_u8(),
            self.body_bytes_read_u16_be(),
            self.body_bytes_read_u32_be(),
            self.body_bytes_concat(),
            self.body_bytes_append_inplace(),
            self.body_bytes_reverse(),
            self.body_bytes_eq(),
            self.body_str_contains(),
            self.body_str_starts_with(),
            self.body_str_ends_with(),
        ];
        for body in bodies {
            write_uleb128(code_sec, body.len() as u64);
            code_sec.extend_from_slice(&body);
        }
    }

    fn body_heap_alloc(&self) -> Vec<u8> {
        // param 0: size (i32)
        // locals: 1=aligned(i32), 2=ptr(i32), 3=new_hp(i32), 4=cur_bytes(i32)
        let mut c = WasmAsm::new(&[(4, WASM_I32)]);
        // if size < 0 { unreachable }
        c.lget(0).i32c(0).op(0x48).if_void().trap().end();
        // aligned = (size + 7) & !7
        c.lget(0).i32c(7).op(0x6A).i32c(-8).op(0x71).lset(1);
        c.lget(1).i32c(0).op(0x48).if_void().trap().end();
        // ptr = global.get 1; new_hp = ptr + aligned
        c.gget(WASM_HP_GLOBAL).lset(2);
        c.lget(2).lget(1).op(0x6A).lset(3);
        // if new_hp <_u ptr { unreachable }
        c.lget(3).lget(2).op(0x49).if_void().trap().end();
        // cur_bytes = memory.size(0) << 16
        c.mem_size().i32c(16).op(0x74).lset(4);
        // if new_hp >_u cur_bytes { grow }
        c.lget(3).lget(4).op(0x4B).if_void();
        // pages = ((new_hp - cur_bytes) + 65535) >> 16
        c.lget(3)
            .lget(4)
            .op(0x6B)
            .i32c(65_535)
            .op(0x6A)
            .i32c(16)
            .op(0x76)
            .mem_grow()
            .i32c(-1)
            .op(0x46)
            .if_void()
            .trap()
            .end();
        c.end();
        c.lget(3).gset(WASM_HP_GLOBAL);
        c.lget(2);
        c.finish()
    }

    fn body_mem_copy_dyn(&self) -> Vec<u8> {
        // params: 0=dst(i32), 1=src(i32), 2=n(i32); local 3=i(i32)
        let mut c = WasmAsm::new(&[(1, WASM_I32)]);
        c.block_void().loop_void();
        c.lget(3).lget(2).op(0x4E).br_if(1); // if i >=_s n break
        c.lget(0).lget(3).op(0x6A);
        c.lget(1).lget(3).op(0x6A).load8_u(0);
        c.store8(0);
        c.lget(3).i32c(1).op(0x6A).lset(3);
        c.br(0).end().end();
        c.finish()
    }

    fn body_header_new(&self) -> Vec<u8> {
        // local 0=h(i32)
        let mut c = WasmAsm::new(&[(1, WASM_I32)]);
        c.i32c(12).call(self.idx.heap_alloc).lset(0);
        c.lget(0).i32c(0).store32(0);
        c.lget(0).i32c(0).store32(4);
        c.lget(0).i32c(0).store32(8);
        c.lget(0);
        c.finish()
    }

    fn body_list_push_inplace(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=val(i64)
        // locals: 2=len(i32), 3=cap(i32), 4=data(i32), 5=new_cap(i32), 6=new_data(i32)
        let mut c = WasmAsm::new(&[(5, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(0).load32(4).lset(3);
        c.lget(0).load32(8).lset(4);
        c.lget(2).lget(3).op(0x46).if_void(); // if len == cap
        c.lget(3)
            .op(0x45)
            .if_i32()
            .i32c(4)
            .else_op()
            .lget(3)
            .i32c(2)
            .op(0x6C)
            .end()
            .lset(5);
        c.lget(5).lget(3).op(0x4C).if_void().trap().end(); // overflow check
        c.lget(5).i32c(3).op(0x74).call(self.idx.heap_alloc).lset(6);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(6)
            .lget(4)
            .lget(2)
            .i32c(3)
            .op(0x74)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(0).lget(5).store32(4);
        c.lget(0).lget(6).store32(8);
        c.lget(6).lset(4);
        c.end();
        // data[len << 3] = val
        c.lget(4)
            .lget(2)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .lget(1)
            .store64(0);
        c.lget(0).lget(2).i32c(1).op(0x6A).store32(0);
        c.lget(0);
        c.finish()
    }

    fn body_list_append_clone(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=val(i64)
        // locals: 2=len(i32), 3=new_len(i32), 4=nh(i32), 5=nd(i32)
        let mut c = WasmAsm::new(&[(4, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(2).i32c(1).op(0x6A).lset(3);
        c.i32c(12).call(self.idx.heap_alloc).lset(4);
        c.lget(3).i32c(3).op(0x74).call(self.idx.heap_alloc).lset(5);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(5)
            .lget(0)
            .load32(8)
            .lget(2)
            .i32c(3)
            .op(0x74)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(5)
            .lget(2)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .lget(1)
            .store64(0);
        c.lget(4).lget(3).store32(0);
        c.lget(4).lget(3).store32(4);
        c.lget(4).lget(5).store32(8);
        c.lget(4);
        c.finish()
    }

    fn body_list_get(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=idx(i64)
        let mut c = WasmAsm::new(&[]);
        c.lget(1).i64c(0).op(0x53); // idx < 0
        c.lget(1).lget(0).load32(0).op(0xAD).op(0x59); // idx >= len
        c.op(0x72).if_void().trap().end();
        c.lget(0)
            .load32(8)
            .lget(1)
            .op(0xA7)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .load64(0);
        c.finish()
    }

    fn body_list_set(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=idx(i64), 2=val(i64)
        let mut c = WasmAsm::new(&[]);
        c.lget(1).i64c(0).op(0x53);
        c.lget(1).lget(0).load32(0).op(0xAD).op(0x59);
        c.op(0x72).if_void().trap().end();
        c.lget(0)
            .load32(8)
            .lget(1)
            .op(0xA7)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .lget(2)
            .store64(0);
        c.finish()
    }

    fn body_list_sum(&self) -> Vec<u8> {
        // param: 0=h(i32)
        // locals: 1=len(i32), 2=data(i32), 3=i(i32), 4=acc(i64), 5=v(i64), 6=r(i64)
        let mut c = WasmAsm::new(&[(3, WASM_I32), (3, WASM_I64)]);
        c.lget(0).load32(0).lset(1);
        c.lget(0).load32(8).lset(2);
        c.block_void().loop_void();
        c.lget(3).lget(1).op(0x4E).br_if(1);
        c.lget(2)
            .lget(3)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .load64(0)
            .lset(5);
        c.lget(4).lget(5).op(0x7C).lset(6);
        // overflow check: ((acc ^ v) >= 0) && ((acc ^ r) < 0)
        c.lget(4).lget(5).op(0x85).i64c(0).op(0x59);
        c.lget(4).lget(6).op(0x85).i64c(0).op(0x53);
        c.op(0x71).if_void().trap().end();
        c.lget(6).lset(4);
        c.lget(3).i32c(1).op(0x6A).lset(3);
        c.br(0).end().end();
        c.lget(4);
        c.finish()
    }

    fn body_list_concat(&self) -> Vec<u8> {
        // params: 0=a(i32), 1=b(i32)
        // locals: 2=la(i32), 3=lb(i32), 4=tot(i32), 5=nh(i32), 6=nd(i32)
        let mut c = WasmAsm::new(&[(5, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(1).load32(0).lset(3);
        c.lget(2).lget(3).op(0x6A).lset(4);
        c.i32c(12).call(self.idx.heap_alloc).lset(5);
        c.lget(4).i32c(0).op(0x4A).if_void();
        c.lget(4).i32c(3).op(0x74).call(self.idx.heap_alloc).lset(6);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(6)
            .lget(0)
            .load32(8)
            .lget(2)
            .i32c(3)
            .op(0x74)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(3).i32c(0).op(0x4A).if_void();
        c.lget(6)
            .lget(2)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .lget(1)
            .load32(8)
            .lget(3)
            .i32c(3)
            .op(0x74)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.end();
        c.lget(5).lget(4).store32(0);
        c.lget(5).lget(4).store32(4);
        c.lget(5).lget(6).store32(8);
        c.lget(5);
        c.finish()
    }

    fn body_list_reverse(&self) -> Vec<u8> {
        // param: 0=h(i32)
        // locals: 1=n(i32), 2=src(i32), 3=nh(i32), 4=nd(i32), 5=i(i32)
        let mut c = WasmAsm::new(&[(5, WASM_I32)]);
        c.lget(0).load32(0).lset(1);
        c.lget(0).load32(8).lset(2);
        c.i32c(12).call(self.idx.heap_alloc).lset(3);
        c.lget(1).i32c(0).op(0x4A).if_void();
        c.lget(1).i32c(3).op(0x74).call(self.idx.heap_alloc).lset(4);
        c.block_void().loop_void();
        c.lget(5).lget(1).op(0x4E).br_if(1);
        // nd[(n - 1 - i) << 3] = src[i << 3]
        c.lget(4)
            .lget(1)
            .i32c(1)
            .op(0x6B)
            .lget(5)
            .op(0x6B)
            .i32c(3)
            .op(0x74)
            .op(0x6A);
        c.lget(2).lget(5).i32c(3).op(0x74).op(0x6A).load64(0);
        c.store64(0);
        c.lget(5).i32c(1).op(0x6A).lset(5);
        c.br(0).end().end();
        c.end();
        c.lget(3).lget(1).store32(0);
        c.lget(3).lget(1).store32(4);
        c.lget(3).lget(4).store32(8);
        c.lget(3);
        c.finish()
    }

    fn body_list_sort(&self) -> Vec<u8> {
        // param: 0=h(i32)
        // locals: 1=n(i32), 2=nh(i32), 3=nd(i32), 4=i(i32), 5=j(i32), 6=key(i64), 7=cur(i64)
        let mut c = WasmAsm::new(&[(5, WASM_I32), (2, WASM_I64)]);
        c.lget(0).load32(0).lset(1);
        c.i32c(12).call(self.idx.heap_alloc).lset(2);
        c.lget(1).i32c(0).op(0x4A).if_void();
        c.lget(1).i32c(3).op(0x74).call(self.idx.heap_alloc).lset(3);
        c.lget(3)
            .lget(0)
            .load32(8)
            .lget(1)
            .i32c(3)
            .op(0x74)
            .call(self.idx.mem_copy_dyn);
        // Insertion sort: i = 1; while i < n
        c.i32c(1).lset(4);
        c.block_void().loop_void();
        c.lget(4).lget(1).op(0x4E).br_if(1);
        c.lget(3)
            .lget(4)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .load64(0)
            .lset(6);
        c.lget(4).i32c(1).op(0x6B).lset(5);
        c.block_void().loop_void();
        c.lget(5).i32c(0).op(0x48).br_if(1); // if j < 0 break
        c.lget(3)
            .lget(5)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .load64(0)
            .lset(7);
        c.lget(7).lget(6).op(0x57).br_if(1); // if cur <= key break
                                             // nd[(j+1)<<3] = cur
        c.lget(3)
            .lget(5)
            .i32c(1)
            .op(0x6A)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .lget(7)
            .store64(0);
        c.lget(5).i32c(1).op(0x6B).lset(5);
        c.br(0).end().end();
        // nd[(j+1)<<3] = key
        c.lget(3)
            .lget(5)
            .i32c(1)
            .op(0x6A)
            .i32c(3)
            .op(0x74)
            .op(0x6A)
            .lget(6)
            .store64(0);
        c.lget(4).i32c(1).op(0x6A).lset(4);
        c.br(0).end().end();
        c.end();
        c.lget(2).lget(1).store32(0);
        c.lget(2).lget(1).store32(4);
        c.lget(2).lget(3).store32(8);
        c.lget(2);
        c.finish()
    }

    fn body_list_eq(&self) -> Vec<u8> {
        // params: 0=a(i32), 1=b(i32)
        // locals: 2=la(i32), 3=da(i32), 4=db(i32), 5=i(i32)
        let mut c = WasmAsm::new(&[(4, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(2)
            .lget(1)
            .load32(0)
            .op(0x47)
            .if_void()
            .i32c(0)
            .ret()
            .end();
        c.lget(0).load32(8).lset(3);
        c.lget(1).load32(8).lset(4);
        c.block_void().loop_void();
        c.lget(5).lget(2).op(0x4E).br_if(1);
        c.lget(3).lget(5).i32c(3).op(0x74).op(0x6A).load64(0);
        c.lget(4).lget(5).i32c(3).op(0x74).op(0x6A).load64(0);
        c.op(0x52).if_void().i32c(0).ret().end();
        c.lget(5).i32c(1).op(0x6A).lset(5);
        c.br(0).end().end();
        c.i32c(1);
        c.finish()
    }

    fn body_bytes_from_raw(&self) -> Vec<u8> {
        // params: 0=src(i32), 1=len(i32); locals: 2=nh(i32), 3=nd(i32)
        let mut c = WasmAsm::new(&[(2, WASM_I32)]);
        c.i32c(12).call(self.idx.heap_alloc).lset(2);
        c.lget(1).i32c(0).op(0x4A).if_void();
        c.lget(1).call(self.idx.heap_alloc).lset(3);
        c.lget(3).lget(0).lget(1).call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(2).lget(1).store32(0);
        c.lget(2).lget(1).store32(4);
        c.lget(2).lget(3).store32(8);
        c.lget(2);
        c.finish()
    }

    fn body_bytes_push_u8_inplace(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=byte(i32)
        // locals: 2=len(i32), 3=cap(i32), 4=data(i32), 5=new_cap(i32), 6=new_data(i32)
        let mut c = WasmAsm::new(&[(5, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(0).load32(4).lset(3);
        c.lget(0).load32(8).lset(4);
        c.lget(2).lget(3).op(0x46).if_void();
        c.lget(3)
            .op(0x45)
            .if_i32()
            .i32c(8)
            .else_op()
            .lget(3)
            .i32c(2)
            .op(0x6C)
            .end()
            .lset(5);
        c.lget(5).lget(3).op(0x4C).if_void().trap().end();
        c.lget(5).call(self.idx.heap_alloc).lset(6);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(6).lget(4).lget(2).call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(0).lget(5).store32(4);
        c.lget(0).lget(6).store32(8);
        c.lget(6).lset(4);
        c.end();
        c.lget(4).lget(2).op(0x6A).lget(1).store8(0);
        c.lget(0).lget(2).i32c(1).op(0x6A).store32(0);
        c.lget(0);
        c.finish()
    }

    fn body_bytes_push_u8(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=byte(i32); locals: 2=len(i32), 3=nl(i32), 4=nh(i32), 5=nd(i32)
        let mut c = WasmAsm::new(&[(4, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(2).i32c(1).op(0x6A).lset(3);
        c.i32c(12).call(self.idx.heap_alloc).lset(4);
        c.lget(3).call(self.idx.heap_alloc).lset(5);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(5)
            .lget(0)
            .load32(8)
            .lget(2)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(5).lget(2).op(0x6A).lget(1).store8(0);
        c.lget(4).lget(3).store32(0);
        c.lget(4).lget(3).store32(4);
        c.lget(4).lget(5).store32(8);
        c.lget(4);
        c.finish()
    }

    fn body_bytes_push(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=val(i64) -> h(i32)
        let mut c = WasmAsm::new(&[]);
        c.lget(1).i64c(0).op(0x53);
        c.lget(1).i64c(255).op(0x55);
        c.op(0x72).if_void().trap().end();
        c.lget(0).lget(1).op(0xA7).call(self.idx.bytes_push_u8);
        c.finish()
    }

    fn body_bytes_get_u8(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=idx(i64) -> u8(i32)
        let mut c = WasmAsm::new(&[]);
        c.lget(1).i64c(0).op(0x53);
        c.lget(1).lget(0).load32(0).op(0xAD).op(0x59);
        c.op(0x72).if_void().trap().end();
        c.lget(0).load32(8).lget(1).op(0xA7).op(0x6A).load8_u(0);
        c.finish()
    }

    fn body_bytes_read_u16_be(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=off(i64); local: 2=p(i32)
        let mut c = WasmAsm::new(&[(1, WASM_I32)]);
        c.lget(1).i64c(0).op(0x53);
        c.lget(1)
            .lget(0)
            .load32(0)
            .op(0xAD)
            .i64c(2)
            .op(0x7D)
            .op(0x55); // off > len - 2
        c.op(0x72).if_void().trap().end();
        c.lget(0).load32(8).lget(1).op(0xA7).op(0x6A).lset(2);
        c.lget(2).load8_u(0).i32c(8).op(0x74);
        c.lget(2).load8_u(1).op(0x72);
        c.finish()
    }

    fn body_bytes_read_u32_be(&self) -> Vec<u8> {
        // params: 0=h(i32), 1=off(i64); local: 2=p(i32)
        let mut c = WasmAsm::new(&[(1, WASM_I32)]);
        c.lget(1).i64c(0).op(0x53);
        c.lget(1)
            .lget(0)
            .load32(0)
            .op(0xAD)
            .i64c(4)
            .op(0x7D)
            .op(0x55); // off > len - 4
        c.op(0x72).if_void().trap().end();
        c.lget(0).load32(8).lget(1).op(0xA7).op(0x6A).lset(2);
        c.lget(2).load8_u(0).i32c(24).op(0x74);
        c.lget(2).load8_u(1).i32c(16).op(0x74).op(0x72);
        c.lget(2).load8_u(2).i32c(8).op(0x74).op(0x72);
        c.lget(2).load8_u(3).op(0x72);
        c.finish()
    }

    fn body_bytes_concat(&self) -> Vec<u8> {
        // params: 0=a(i32), 1=b(i32); locals: 2=la, 3=lb, 4=tot, 5=nh, 6=nd
        let mut c = WasmAsm::new(&[(5, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(1).load32(0).lset(3);
        c.lget(2).lget(3).op(0x6A).lset(4);
        c.i32c(12).call(self.idx.heap_alloc).lset(5);
        c.lget(4).i32c(0).op(0x4A).if_void();
        c.lget(4).call(self.idx.heap_alloc).lset(6);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(6)
            .lget(0)
            .load32(8)
            .lget(2)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(3).i32c(0).op(0x4A).if_void();
        c.lget(6)
            .lget(2)
            .op(0x6A)
            .lget(1)
            .load32(8)
            .lget(3)
            .call(self.idx.mem_copy_dyn);
        c.end();
        c.end();
        c.lget(5).lget(4).store32(0);
        c.lget(5).lget(4).store32(4);
        c.lget(5).lget(6).store32(8);
        c.lget(5);
        c.finish()
    }

    fn body_bytes_append_inplace(&self) -> Vec<u8> {
        // params: 0=a(i32), 1=b(i32)
        // locals: 2=la, 3=lb, 4=new_len, 5=cap, 6=data, 7=new_cap, 8=new_data
        let mut c = WasmAsm::new(&[(7, WASM_I32)]);
        c.lget(1).load32(0).lset(3);
        c.lget(3).op(0x45).if_void().lget(0).ret().end();
        c.lget(0).load32(0).lset(2);
        c.lget(2).lget(3).op(0x6A).lset(4);
        c.lget(0).load32(4).lset(5);
        c.lget(0).load32(8).lset(6);
        c.lget(4).lget(5).op(0x4A).if_void(); // if new_len > cap
        c.lget(5).i32c(2).op(0x6C).lset(7);
        c.lget(7).lget(4).op(0x48).if_void().lget(4).lset(7).end();
        c.lget(7).call(self.idx.heap_alloc).lset(8);
        c.lget(2).i32c(0).op(0x4A).if_void();
        c.lget(8).lget(6).lget(2).call(self.idx.mem_copy_dyn);
        c.end();
        c.lget(0).lget(7).store32(4);
        c.lget(0).lget(8).store32(8);
        c.lget(8).lset(6);
        c.end();
        c.lget(6)
            .lget(2)
            .op(0x6A)
            .lget(1)
            .load32(8)
            .lget(3)
            .call(self.idx.mem_copy_dyn);
        c.lget(0).lget(4).store32(0);
        c.lget(0);
        c.finish()
    }

    fn body_bytes_reverse(&self) -> Vec<u8> {
        // param: 0=h(i32); locals: 1=n, 2=src, 3=nh, 4=nd, 5=i
        let mut c = WasmAsm::new(&[(5, WASM_I32)]);
        c.lget(0).load32(0).lset(1);
        c.lget(0).load32(8).lset(2);
        c.i32c(12).call(self.idx.heap_alloc).lset(3);
        c.lget(1).i32c(0).op(0x4A).if_void();
        c.lget(1).call(self.idx.heap_alloc).lset(4);
        c.block_void().loop_void();
        c.lget(5).lget(1).op(0x4E).br_if(1);
        c.lget(4).lget(1).i32c(1).op(0x6B).lget(5).op(0x6B).op(0x6A);
        c.lget(2).lget(5).op(0x6A).load8_u(0);
        c.store8(0);
        c.lget(5).i32c(1).op(0x6A).lset(5);
        c.br(0).end().end();
        c.end();
        c.lget(3).lget(1).store32(0);
        c.lget(3).lget(1).store32(4);
        c.lget(3).lget(4).store32(8);
        c.lget(3);
        c.finish()
    }

    fn body_bytes_eq(&self) -> Vec<u8> {
        // params: 0=a(i32), 1=b(i32); locals: 2=la, 3=da, 4=db, 5=i
        let mut c = WasmAsm::new(&[(4, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(2)
            .lget(1)
            .load32(0)
            .op(0x47)
            .if_void()
            .i32c(0)
            .ret()
            .end();
        c.lget(0).load32(8).lset(3);
        c.lget(1).load32(8).lset(4);
        c.block_void().loop_void();
        c.lget(5).lget(2).op(0x4E).br_if(1);
        c.lget(3).lget(5).op(0x6A).load8_u(0);
        c.lget(4).lget(5).op(0x6A).load8_u(0);
        c.op(0x47).if_void().i32c(0).ret().end();
        c.lget(5).i32c(1).op(0x6A).lset(5);
        c.br(0).end().end();
        c.i32c(1);
        c.finish()
    }

    fn body_str_contains(&self) -> Vec<u8> {
        // params: 0=hay(i32), 1=needle(i32)
        // locals: 2=hn, 3=nn, 4=hd, 5=nd, 6=limit, 7=i, 8=j, 9=matched
        let mut c = WasmAsm::new(&[(8, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(1).load32(0).lset(3);
        c.lget(3).op(0x45).if_void().i32c(1).ret().end();
        c.lget(3).lget(2).op(0x4A).if_void().i32c(0).ret().end();
        c.lget(0).load32(8).lset(4);
        c.lget(1).load32(8).lset(5);
        c.lget(2).lget(3).op(0x6B).lset(6); // limit = hn - nn
        c.block_void().loop_void();
        c.lget(7).lget(6).op(0x4A).br_if(1); // if i > limit break
        c.i32c(1).lset(9);
        c.i32c(0).lset(8);
        c.block_void().loop_void();
        c.lget(8).lget(3).op(0x4E).br_if(1); // if j >= nn break
        c.lget(4).lget(7).op(0x6A).lget(8).op(0x6A).load8_u(0);
        c.lget(5).lget(8).op(0x6A).load8_u(0);
        c.op(0x47).if_void().i32c(0).lset(9).br(2).end();
        c.lget(8).i32c(1).op(0x6A).lset(8);
        c.br(0).end().end();
        c.lget(9).if_void().i32c(1).ret().end();
        c.lget(7).i32c(1).op(0x6A).lset(7);
        c.br(0).end().end();
        c.i32c(0);
        c.finish()
    }

    fn body_str_starts_with(&self) -> Vec<u8> {
        // params: 0=s(i32), 1=pref(i32); locals: 2=pn, 3=sd, 4=pd, 5=i
        let mut c = WasmAsm::new(&[(4, WASM_I32)]);
        c.lget(1).load32(0).lset(2);
        c.lget(2)
            .lget(0)
            .load32(0)
            .op(0x4A)
            .if_void()
            .i32c(0)
            .ret()
            .end();
        c.lget(0).load32(8).lset(3);
        c.lget(1).load32(8).lset(4);
        c.block_void().loop_void();
        c.lget(5).lget(2).op(0x4E).br_if(1);
        c.lget(3).lget(5).op(0x6A).load8_u(0);
        c.lget(4).lget(5).op(0x6A).load8_u(0);
        c.op(0x47).if_void().i32c(0).ret().end();
        c.lget(5).i32c(1).op(0x6A).lset(5);
        c.br(0).end().end();
        c.i32c(1);
        c.finish()
    }

    fn body_str_ends_with(&self) -> Vec<u8> {
        // params: 0=s(i32), 1=suff(i32); locals: 2=sn, 3=un, 4=sd, 5=ud, 6=off, 7=i
        let mut c = WasmAsm::new(&[(6, WASM_I32)]);
        c.lget(0).load32(0).lset(2);
        c.lget(1).load32(0).lset(3);
        c.lget(3).lget(2).op(0x4A).if_void().i32c(0).ret().end();
        c.lget(0).load32(8).lset(4);
        c.lget(1).load32(8).lset(5);
        c.lget(2).lget(3).op(0x6B).lset(6);
        c.block_void().loop_void();
        c.lget(7).lget(3).op(0x4E).br_if(1);
        c.lget(4).lget(6).op(0x6A).lget(7).op(0x6A).load8_u(0);
        c.lget(5).lget(7).op(0x6A).load8_u(0);
        c.op(0x47).if_void().i32c(0).ret().end();
        c.lget(7).i32c(1).op(0x6A).lset(7);
        c.br(0).end().end();
        c.i32c(1);
        c.finish()
    }
}

/// Tiny zero-allocation Wasm 1.0 MVP instruction assembler for internal runtime helpers.
struct WasmAsm {
    buf: Vec<u8>,
}

impl WasmAsm {
    fn new(local_groups: &[(u32, u8)]) -> Self {
        let mut buf = Vec::new();
        write_uleb128(&mut buf, local_groups.len() as u64);
        for &(count, ty) in local_groups {
            write_uleb128(&mut buf, u64::from(count));
            buf.push(ty);
        }
        Self { buf }
    }

    fn finish(mut self) -> Vec<u8> {
        self.buf.push(0x0B); // end fn
        self.buf
    }

    fn op(&mut self, byte: u8) -> &mut Self {
        self.buf.push(byte);
        self
    }

    fn trap(&mut self) -> &mut Self {
        self.buf.push(0x00);
        self
    }

    fn block_void(&mut self) -> &mut Self {
        self.buf.push(0x02);
        self.buf.push(WASM_EMPTY);
        self
    }

    fn loop_void(&mut self) -> &mut Self {
        self.buf.push(0x03);
        self.buf.push(WASM_EMPTY);
        self
    }

    fn if_void(&mut self) -> &mut Self {
        self.buf.push(0x04);
        self.buf.push(WASM_EMPTY);
        self
    }

    fn if_i32(&mut self) -> &mut Self {
        self.buf.push(0x04);
        self.buf.push(WASM_I32);
        self
    }

    fn else_op(&mut self) -> &mut Self {
        self.buf.push(0x05);
        self
    }

    fn end(&mut self) -> &mut Self {
        self.buf.push(0x0B);
        self
    }

    fn br(&mut self, depth: u32) -> &mut Self {
        self.buf.push(0x0C);
        write_uleb128(&mut self.buf, u64::from(depth));
        self
    }

    fn br_if(&mut self, depth: u32) -> &mut Self {
        self.buf.push(0x0D);
        write_uleb128(&mut self.buf, u64::from(depth));
        self
    }

    fn ret(&mut self) -> &mut Self {
        self.buf.push(0x0F);
        self
    }

    fn call(&mut self, fn_idx: u32) -> &mut Self {
        self.buf.push(0x10);
        write_uleb128(&mut self.buf, u64::from(fn_idx));
        self
    }

    fn lget(&mut self, idx: u32) -> &mut Self {
        self.buf.push(0x20);
        write_uleb128(&mut self.buf, u64::from(idx));
        self
    }

    fn lset(&mut self, idx: u32) -> &mut Self {
        self.buf.push(0x21);
        write_uleb128(&mut self.buf, u64::from(idx));
        self
    }

    #[allow(dead_code)]
    fn ltee(&mut self, idx: u32) -> &mut Self {
        self.buf.push(0x22);
        write_uleb128(&mut self.buf, u64::from(idx));
        self
    }

    fn gget(&mut self, idx: u32) -> &mut Self {
        self.buf.push(0x23);
        write_uleb128(&mut self.buf, u64::from(idx));
        self
    }

    fn gset(&mut self, idx: u32) -> &mut Self {
        self.buf.push(0x24);
        write_uleb128(&mut self.buf, u64::from(idx));
        self
    }

    fn load32(&mut self, off: u32) -> &mut Self {
        self.buf.push(0x28);
        write_memarg(&mut self.buf, off);
        self
    }

    fn load64(&mut self, off: u32) -> &mut Self {
        self.buf.push(0x29);
        write_memarg(&mut self.buf, off);
        self
    }

    fn load8_u(&mut self, off: u32) -> &mut Self {
        self.buf.push(0x2D);
        write_memarg(&mut self.buf, off);
        self
    }

    fn store32(&mut self, off: u32) -> &mut Self {
        self.buf.push(0x36);
        write_memarg(&mut self.buf, off);
        self
    }

    fn store64(&mut self, off: u32) -> &mut Self {
        self.buf.push(0x37);
        write_memarg(&mut self.buf, off);
        self
    }

    fn store8(&mut self, off: u32) -> &mut Self {
        self.buf.push(0x3A);
        write_memarg(&mut self.buf, off);
        self
    }

    fn mem_size(&mut self) -> &mut Self {
        self.buf.push(0x3F);
        self.buf.push(0x00);
        self
    }

    fn mem_grow(&mut self) -> &mut Self {
        self.buf.push(0x40);
        self.buf.push(0x00);
        self
    }

    fn i32c(&mut self, v: i32) -> &mut Self {
        self.buf.push(0x41);
        write_sleb128_i32(&mut self.buf, v);
        self
    }

    fn i64c(&mut self, v: i64) -> &mut Self {
        self.buf.push(0x42);
        write_sleb128_i64(&mut self.buf, v);
        self
    }
}
