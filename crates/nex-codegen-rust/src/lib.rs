#![forbid(unsafe_code)]

//! `nex-codegen-rust`: Generación de código Rust seguro (`#![forbid(unsafe_code)]`)
//! a partir de MIR validado, sin interpolación de fuente no validado.
//! Incluye `emit_rust` (programas CLI) y `emit_rust_app` (compilación AOT de bloques `app` a `CanvasApp`).

use nex_mir::MirProgram;
use nex_sema::{
    BuiltinOp, Effect, HirApp, HirEnum, HirExpr, HirExprKind, HirFn, HirPattern, HirStmt,
    HirStmtKind, HirStruct, HirViewItem, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, UnaryOp};
use std::collections::{BTreeSet, HashSet};

#[derive(Default, Clone)]
struct EmitCtx {
    state_symbols: HashSet<SymbolId>,
    inout_symbols: HashSet<SymbolId>,
    use_sqlite_kv: bool,
}

impl EmitCtx {
    fn var_expr(&self, sid: SymbolId) -> String {
        if self.state_symbols.contains(&sid) {
            format!("self.v{}", sid.0)
        } else {
            format!("v{}", sid.0)
        }
    }
}

fn type_has_f64(ty: TypeId, structs: &[HirStruct], enums: &[HirEnum], depth: usize) -> bool {
    if depth > 16 {
        return true;
    }
    match ty {
        TypeId::F64 | TypeId::OptionF64 | TypeId::ListF64 | TypeId::MapStringF64 => true,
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
        | HirExprKind::Try(operand) => expr_uses_sha256(operand),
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
        | HirExprKind::Try(operand) => expr_uses_channel(operand),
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
        | HirExprKind::Try(operand) => expr_uses_cancel_token(operand),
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
        | HirExprKind::Try(operand) => collect_expr_vars(operand, defined, used),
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

fn emit_structs_and_fns(mir: &MirProgram, use_sqlite_kv: bool, out: &mut String) {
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
    let fn_ctx = EmitCtx {
        state_symbols: HashSet::new(),
        inout_symbols: HashSet::new(),
        use_sqlite_kv,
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

/// Emits deterministic, safe Rust 2021 source code from a validated `MirProgram`.
pub fn emit_rust(mir: &MirProgram) -> String {
    let mut out = String::new();
    out.push_str("#![forbid(unsafe_code)]\n");
    out.push_str("#![allow(unused_parens)]\n");
    out.push_str("// Generated by NEXARY Forge (nex-codegen-rust 0.1.0)\n");

    emit_structs_and_fns(mir, false, &mut out);

    let ctx = EmitCtx::default();
    out.push_str("fn main() {\n");
    for stmt in &mir.hir.main_stmts {
        emit_stmt(stmt, 1, &ctx, &mut out);
    }
    out.push_str("}\n");

    if !mir.hir.tests.is_empty() {
        out.push_str("\n#[cfg(test)]\nmod nex_tests {\n    use super::*;\n");
        for (i, t) in mir.hir.tests.iter().enumerate() {
            out.push_str(&format!(
                "    // test {}\n    #[test]\n    fn nex_test_{i}() {{\n",
                t.name
            ));
            for stmt in &t.body {
                emit_stmt(stmt, 2, &ctx, &mut out);
            }
            out.push_str("    }\n");
        }
        out.push_str("}\n");
    }
    out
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
    emit_structs_and_fns(mir, has_fs, &mut out);

    let mut ctx = EmitCtx {
        state_symbols: HashSet::new(),
        inout_symbols: HashSet::new(),
        use_sqlite_kv: has_fs,
    };
    for st in &app.states {
        ctx.state_symbols.insert(st.symbol);
    }
    let init_ctx = EmitCtx {
        state_symbols: HashSet::new(),
        inout_symbols: HashSet::new(),
        use_sqlite_kv: has_fs,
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
        }
    }
}

fn emit_display_string(expr: &HirExpr, ctx: &EmitCtx) -> String {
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
    out.push_str(&format!(
        "// @nex {}:{} fn {}\n",
        func.span.line, func.span.col, func.name
    ));
    out.push_str(&format!("fn nex_fn_{}(", func.id.0));
    for (i, (sid, ty)) in func.params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let is_inout = func.param_inouts.get(i).copied().unwrap_or(false);
        if is_inout {
            fn_ctx.inout_symbols.insert(*sid);
            out.push_str(&format!("v{}: &mut {}", sid.0, ty.rust_name()));
        } else {
            out.push_str(&format!("v{}: {}", sid.0, ty.rust_name()));
        }
    }
    out.push(')');
    if func.return_type != TypeId::Unit {
        out.push_str(&format!(" -> {}", func.return_type.rust_name()));
    }
    out.push_str(" {\n");
    for req in &func.requires {
        let e = emit_expr(req, false, &fn_ctx);
        out.push_str(&format!(
            "    assert!({e}, \"violación de contrato requires en {}\");\n",
            func.name
        ));
    }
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
        out.push_str(&format!("    let {res_var} = (||{ret_sig} {{\n"));
        for stmt in &func.body {
            emit_stmt(stmt, 2, &fn_ctx, out);
        }
        out.push_str("    })();\n");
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
            out.push_str(&format!(
                "{pad}let {mut_kw}v{}: {} = {e}; // @nex {}:{}\n",
                symbol.0,
                ty.rust_name(),
                stmt.span.line,
                stmt.span.col
            ));
        }
        HirStmtKind::Assign { symbol, expr } => {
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
    } else {
        format!("(&({}))", emit_expr(expr, false, ctx))
    }
}

fn emit_expr(expr: &HirExpr, borrow_read: bool, ctx: &EmitCtx) -> String {
    match &expr.kind {
        HirExprKind::IntLit(v) => {
            if *v == i64::MIN {
                "i64::MIN".to_string()
            } else {
                format!("({v}i64)")
            }
        }
        HirExprKind::FloatLit(bits) => format!("f64::from_bits(0x{bits:016x}_u64)"),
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
                && matches!(
                    expr.ty,
                    TypeId::String
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                        | TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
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
                )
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
                    if expr.ty == TypeId::F64 {
                        format!("(-({inner}))")
                    } else {
                        format!("({inner}).checked_neg().expect(\"i64 overflow\")")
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
            let is_f64 = left.ty == TypeId::F64;
            match op {
                BinaryOp::Add => {
                    if left.ty == TypeId::String {
                        format!("format!(\"{{}}{{}}\", {l}, {r})")
                    } else if is_f64 {
                        format!("({l} + {r})")
                    } else {
                        format!("({l}).checked_add({r}).expect(\"i64 arithmetic error\")")
                    }
                }
                BinaryOp::Sub => {
                    if is_f64 {
                        format!("({l} - {r})")
                    } else {
                        format!("({l}).checked_sub({r}).expect(\"i64 arithmetic error\")")
                    }
                }
                BinaryOp::Mul => {
                    if is_f64 {
                        format!("({l} * {r})")
                    } else {
                        format!("({l}).checked_mul({r}).expect(\"i64 arithmetic error\")")
                    }
                }
                BinaryOp::Div => {
                    if is_f64 {
                        format!("({l} / {r})")
                    } else {
                        format!("({l}).checked_div({r}).expect(\"i64 arithmetic error\")")
                    }
                }
                BinaryOp::Rem => format!("({l}).checked_rem({r}).expect(\"i64 arithmetic error\")"),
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
            let rendered: Vec<String> = args.iter().map(|a| emit_expr(a, false, ctx)).collect();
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
            format!(
                "{{ let _ = {u}; Err::<i64, String>(String::from(\"http_status requiere host runtime con capability net\")) }}"
            )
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

#[inline(never)]
fn emit_builtin(op: BuiltinOp, args: &[HirExpr], ret_ty: TypeId, ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::Abs
        | BuiltinOp::Sqrt
        | BuiltinOp::Floor
        | BuiltinOp::Ceil
        | BuiltinOp::Trunc
        | BuiltinOp::Round
        | BuiltinOp::CopysignF64
        | BuiltinOp::IsNanF64
        | BuiltinOp::IsFiniteF64
        | BuiltinOp::PowF64
        | BuiltinOp::SinF64
        | BuiltinOp::CosF64
        | BuiltinOp::LnF64
        | BuiltinOp::ExpF64
        | BuiltinOp::Log10F64
        | BuiltinOp::Atan2F64
        | BuiltinOp::HypotF64
        | BuiltinOp::F64Min
        | BuiltinOp::F64Max
        | BuiltinOp::I64ToF64
        | BuiltinOp::F64ToI64
        | BuiltinOp::F64ToI64Checked
        | BuiltinOp::Min
        | BuiltinOp::Max
        | BuiltinOp::Clamp
        | BuiltinOp::Contains
        | BuiltinOp::Trim
        | BuiltinOp::ToUpper
        | BuiltinOp::ToLower
        | BuiltinOp::Split
        | BuiltinOp::Join
        | BuiltinOp::Replace
        | BuiltinOp::Append
        | BuiltinOp::ListSlice
        | BuiltinOp::ListConcat
        | BuiltinOp::ListTake
        | BuiltinOp::ListDrop
        | BuiltinOp::ListFirst
        | BuiltinOp::ListLast
        | BuiltinOp::ListContains
        | BuiltinOp::ListDedup
        | BuiltinOp::ListSumI64
        | BuiltinOp::ListSumF64
        | BuiltinOp::ListMinI64
        | BuiltinOp::ListMaxI64
        | BuiltinOp::StrTrimStart
        | BuiltinOp::StrTrimEnd
        | BuiltinOp::StrCount
        | BuiltinOp::MapContainsKey
        | BuiltinOp::StrStripPrefix
        | BuiltinOp::StrStripSuffix
        | BuiltinOp::StrIsAscii
        | BuiltinOp::ListMinF64
        | BuiltinOp::ListMaxF64
        | BuiltinOp::ListCount
        | BuiltinOp::MapGetOr
        | BuiltinOp::MapMerge
        | BuiltinOp::MapIsEmpty
        | BuiltinOp::ListIndexOf
        | BuiltinOp::ListRange
        | BuiltinOp::ListSortDesc
        | BuiltinOp::ListZipStr
        | BuiltinOp::ListUniqueCount
        | BuiltinOp::I64ToHex
        | BuiltinOp::I64ToBin
        | BuiltinOp::ParseI64Radix
        | BuiltinOp::StrReverse
        | BuiltinOp::StrIsEmpty
        | BuiltinOp::StrTrimMatches => emit_builtin_part1(op, args, ctx),
        _ => emit_builtin_part2(op, args, ret_ty, ctx),
    }
}

#[inline(never)]
fn emit_builtin_part1(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::Abs => {
            let a = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::F64 {
                format!("({a}).abs()")
            } else {
                format!("({a}).checked_abs().expect(\"i64 abs overflow\")")
            }
        }
        BuiltinOp::Sqrt => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).sqrt()")
        }
        BuiltinOp::Floor => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).floor()")
        }
        BuiltinOp::Ceil => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).ceil()")
        }
        BuiltinOp::Trunc => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).trunc()")
        }
        BuiltinOp::Round => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).round_ties_even()")
        }
        BuiltinOp::I64ToF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}) as f64)")
        }
        BuiltinOp::F64ToI64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __nex_f: f64 = ({a}); assert!(__nex_f.is_finite() && (-9223372036854775808.0..9223372036854775808.0).contains(&__nex_f), \"f64_to_i64 out of i64 range or NaN/Inf\"); __nex_f.trunc() as i64 }}"
            )
        }
        BuiltinOp::F64ToI64Checked => {
            let a = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __nex_f: f64 = ({a}); if __nex_f.is_finite() && (-9223372036854775808.0..9223372036854775808.0).contains(&__nex_f) {{ Some(__nex_f.trunc() as i64) }} else {{ None::<i64> }} }}"
            )
        }
        BuiltinOp::Min => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("({a}).min({b})")
        }
        BuiltinOp::Max => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("({a}).max({b})")
        }
        BuiltinOp::Clamp => {
            let x = emit_expr(&args[0], false, ctx);
            let lo = emit_expr(&args[1], false, ctx);
            let hi = emit_expr(&args[2], false, ctx);
            format!("({x}).clamp({lo}, {hi})")
        }
        BuiltinOp::Contains => {
            let t = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], true, ctx);
            if matches!(
                args[0].ty,
                TypeId::MapStringI64
                    | TypeId::MapStringF64
                    | TypeId::MapStringBool
                    | TypeId::MapStringString
            ) {
                format!("({t}).contains_key(({n}).as_str())")
            } else {
                format!("({t}).contains(({n}).as_str())")
            }
        }
        BuiltinOp::Trim => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).trim().to_string()")
        }
        BuiltinOp::ToUpper => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).to_uppercase()")
        }
        BuiltinOp::ToLower => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).to_lowercase()")
        }
        BuiltinOp::Split => {
            let s = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!(
                "({s}).split(({sep}).as_str()).map(|__p| __p.to_string()).collect::<Vec<String>>()"
            )
        }
        BuiltinOp::Join => {
            let xs = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!("({xs}).join(({sep}).as_str())")
        }
        BuiltinOp::Replace => {
            let s = emit_expr(&args[0], true, ctx);
            let from = emit_expr(&args[1], true, ctx);
            let to = emit_expr(&args[2], true, ctx);
            format!("({s}).replace(({from}).as_str(), ({to}).as_str())")
        }
        BuiltinOp::Append => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let elem = emit_expr(&args[1], true, ctx);
                format!("{{ let mut __v = ({xs}).to_vec(); __v.push(({elem}).to_string()); __v }}")
            } else if matches!(args[1].ty, TypeId::Struct(_) | TypeId::Enum(_)) {
                let elem = emit_expr(&args[1], true, ctx);
                format!("{{ let mut __v = ({xs}).to_vec(); __v.push(({elem}).clone()); __v }}")
            } else {
                let elem = emit_expr(&args[1], false, ctx);
                format!("{{ let mut __v = ({xs}).to_vec(); __v.push({elem}); __v }}")
            }
        }
        BuiltinOp::ListSlice => {
            let xs = emit_expr(&args[0], true, ctx);
            let s = emit_expr(&args[1], false, ctx);
            let e = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __src = {xs}; let __s = usize::try_from({s}).expect(\"list_slice start\"); let __e = usize::try_from({e}).expect(\"list_slice end\"); assert!(__s <= __e && __e <= __src.len(), \"list_slice bounds\"); __src[__s..__e].to_vec() }}"
            )
        }
        BuiltinOp::ListConcat => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let mut __out = ({a}).to_vec(); __out.extend_from_slice(({b}).as_slice()); __out }}"
            )
        }
        BuiltinOp::ListTake => {
            let xs = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __src = {xs}; let __n: i64 = ({n}); let __k = if __n <= 0 {{ 0 }} else {{ usize::try_from(__n).unwrap_or(__src.len()).min(__src.len()) }}; __src[..__k].to_vec() }}"
            )
        }
        BuiltinOp::ListDrop => {
            let xs = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __src = {xs}; let __n: i64 = ({n}); let __k = if __n <= 0 {{ 0 }} else {{ usize::try_from(__n).unwrap_or(__src.len()).min(__src.len()) }}; __src[__k..].to_vec() }}"
            )
        }
        BuiltinOp::ListFirst => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).first().cloned()")
        }
        BuiltinOp::ListLast => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).last().cloned()")
        }
        BuiltinOp::ListContains => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let v = emit_expr(&args[1], true, ctx);
                format!("({xs}).iter().any(|__el| __el.as_str() == ({v}).as_str())")
            } else {
                let v = emit_expr(&args[1], false, ctx);
                format!("({xs}).contains(&({v}))")
            }
        }
        BuiltinOp::ListDedup => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListString {
                format!(
                    "{{ let mut __seen = std::collections::BTreeSet::<String>::new(); let mut __out = Vec::<String>::new(); for __x in ({xs}).iter() {{ if __seen.insert(__x.clone()) {{ __out.push(__x.clone()); }} }} __out }}"
                )
            } else {
                format!(
                    "{{ let mut __seen = std::collections::BTreeSet::new(); let mut __out = Vec::new(); for &__x in ({xs}).iter() {{ if __seen.insert(__x) {{ __out.push(__x); }} }} __out }}"
                )
            }
        }
        BuiltinOp::ListSumI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!(
                "({xs}).iter().copied().try_fold(0i64, i64::checked_add).expect(\"list_sum_i64 overflow\")"
            )
        }
        BuiltinOp::ListSumF64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().fold(0.0_f64, |__acc, __x| __acc + __x)")
        }
        BuiltinOp::ListMinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().min()")
        }
        BuiltinOp::ListMaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().max()")
        }
        BuiltinOp::StrTrimStart => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).trim_start().to_string()")
        }
        BuiltinOp::StrTrimEnd => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).trim_end().to_string()")
        }
        BuiltinOp::StrCount => {
            let hay = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __h = {hay}; let __n = {needle}; if __n.is_empty() {{ 0i64 }} else {{ __h.matches(__n.as_str()).count() as i64 }} }}"
            )
        }
        BuiltinOp::MapContainsKey => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], true, ctx);
            format!("({m}).contains_key(({k}).as_str())")
        }
        BuiltinOp::StrStripPrefix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).strip_prefix(({p}).as_str()).map(str::to_string)")
        }
        BuiltinOp::StrStripSuffix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).strip_suffix(({p}).as_str()).map(str::to_string)")
        }
        BuiltinOp::StrIsAscii => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).is_ascii()")
        }
        BuiltinOp::ListMinF64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().min_by(f64::total_cmp)")
        }
        BuiltinOp::ListMaxF64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().max_by(f64::total_cmp)")
        }
        BuiltinOp::ListCount => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let v = emit_expr(&args[1], true, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().filter(|__el| __el.as_str() == __t.as_str()).count() as i64 }}"
                )
            } else {
                let v = emit_expr(&args[1], false, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().filter(|&&__el| __el == __t).count() as i64 }}"
                )
            }
        }
        BuiltinOp::MapGetOr => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], true, ctx);
            let d = emit_expr(&args[2], false, ctx);
            format!("({m}).get(({k}).as_str()).cloned().unwrap_or({d})")
        }
        BuiltinOp::MapMerge => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let mut __m = ({a}).clone(); for (__k, __v) in ({b}).iter() {{ __m.insert(__k.clone(), __v.clone()); }} __m }}"
            )
        }
        BuiltinOp::ListIndexOf => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let v = emit_expr(&args[1], true, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().position(|__el| __el.as_str() == __t.as_str()).map(|__i| __i as i64) }}"
                )
            } else {
                let v = emit_expr(&args[1], false, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().position(|&__el| __el == __t).map(|__i| __i as i64) }}"
                )
            }
        }
        BuiltinOp::ListRange => {
            let s = emit_expr(&args[0], false, ctx);
            let e = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s: i64 = ({s}); let __e: i64 = ({e}); if __e <= __s {{ Vec::<i64>::new() }} else {{ let __n = i128::from(__e) - i128::from(__s); assert!(__n <= 1_000_000, \"list_range limit exceeded\"); (__s..__e).collect::<Vec<i64>>() }} }}"
            )
        }
        BuiltinOp::StrReverse => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).chars().rev().collect::<String>()")
        }
        BuiltinOp::CopysignF64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).copysign({b}))")
        }
        BuiltinOp::IsNanF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).is_nan())")
        }
        BuiltinOp::IsFiniteF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).is_finite())")
        }
        BuiltinOp::StrIsEmpty => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).is_empty()")
        }
        BuiltinOp::StrTrimMatches => {
            let s = emit_expr(&args[0], true, ctx);
            let ch = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __pat = {ch}; ({s}).trim_matches(|__c| __pat.contains(__c)).to_string() }}"
            )
        }
        BuiltinOp::ListSortDesc => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListF64 {
                format!("{{ let mut __v = ({xs}).clone(); __v.sort_by(|__a, __b| __b.total_cmp(__a)); __v }}")
            } else {
                format!(
                    "{{ let mut __v = ({xs}).clone(); __v.sort_by(|__a, __b| __b.cmp(__a)); __v }}"
                )
            }
        }
        BuiltinOp::ListZipStr => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            let sep = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __sep = {sep}; ({a}).iter().zip(({b}).iter()).map(|(__x, __y)| format!(\"{{__x}}{{__sep}}{{__y}}\")).collect::<Vec<String>>() }}"
            )
        }
        BuiltinOp::MapIsEmpty => {
            let m = emit_expr(&args[0], true, ctx);
            format!("({m}).is_empty()")
        }
        BuiltinOp::PowF64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).powf({b}))")
        }
        BuiltinOp::SinF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).sin())")
        }
        BuiltinOp::CosF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).cos())")
        }
        BuiltinOp::LnF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).ln())")
        }
        BuiltinOp::ExpF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).exp())")
        }
        BuiltinOp::Log10F64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).log10())")
        }
        BuiltinOp::Atan2F64 => {
            let y = emit_expr(&args[0], false, ctx);
            let x = emit_expr(&args[1], false, ctx);
            format!("(({y}).atan2({x}))")
        }
        BuiltinOp::HypotF64 => {
            let x = emit_expr(&args[0], false, ctx);
            let y = emit_expr(&args[1], false, ctx);
            format!("(({x}).hypot({y}))")
        }
        BuiltinOp::F64Min => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).min({b}))")
        }
        BuiltinOp::F64Max => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).max({b}))")
        }
        BuiltinOp::I64ToHex => {
            let n = emit_expr(&args[0], false, ctx);
            format!("format!(\"{{:x}}\", ({n}) as u64)")
        }
        BuiltinOp::I64ToBin => {
            let n = emit_expr(&args[0], false, ctx);
            format!("format!(\"{{:b}}\", ({n}) as u64)")
        }
        BuiltinOp::ParseI64Radix => {
            let s = emit_expr(&args[0], true, ctx);
            let r = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s = {s}; let __r: i64 = ({r}); if !(2..=36).contains(&__r) {{ Err::<i64, String>(format!(\"radix fuera de rango [2, 36]: {{__r}}\")) }} else {{ i64::from_str_radix(__s.trim(), __r as u32).map_err(|_| format!(\"no se pudo analizar '{{__s}}' en base {{__r}}\")) }} }}"
            )
        }
        BuiltinOp::ListUniqueCount => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListF64 {
                format!(
                    "{{ let __xs = {xs}; let __set: std::collections::HashSet<u64> = __xs.iter().map(|__f| __f.to_bits()).collect(); __set.len() as i64 }}"
                )
            } else {
                format!(
                    "{{ let __xs = {xs}; let __set: std::collections::HashSet<_> = __xs.iter().collect(); __set.len() as i64 }}"
                )
            }
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_part2(op: BuiltinOp, args: &[HirExpr], ret_ty: TypeId, ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::StrLines => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).lines().map(str::to_string).collect::<Vec<String>>()")
        }
        BuiltinOp::StrChars => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).chars().map(|__c| __c.to_string()).collect::<Vec<String>>()")
        }
        BuiltinOp::StrSplitWhitespace => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).split_whitespace().map(str::to_string).collect::<Vec<String>>()")
        }
        BuiltinOp::StrReplaceFirst => {
            let s = emit_expr(&args[0], true, ctx);
            let from = emit_expr(&args[1], true, ctx);
            let to = emit_expr(&args[2], true, ctx);
            format!("({s}).replacen(({from}).as_str(), ({to}).as_str(), 1)")
        }
        BuiltinOp::MapKeys => {
            let m = emit_expr(&args[0], true, ctx);
            format!("({m}).keys().cloned().collect::<Vec<String>>()")
        }
        BuiltinOp::MapValues => {
            let m = emit_expr(&args[0], true, ctx);
            match args[0].ty {
                TypeId::MapStringString => {
                    format!("({m}).values().cloned().collect::<Vec<String>>()")
                }
                TypeId::MapStringF64 => format!("({m}).values().copied().collect::<Vec<f64>>()"),
                TypeId::MapStringBool => format!("({m}).values().copied().collect::<Vec<bool>>()"),
                _ => format!("({m}).values().copied().collect::<Vec<i64>>()"),
            }
        }
        BuiltinOp::MapRemove => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], true, ctx);
            format!("{{ let mut __m = ({m}).clone(); __m.remove(({k}).as_str()); __m }}")
        }
        BuiltinOp::Sort => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListF64 {
                format!("{{ let mut __v = ({xs}).to_vec(); __v.sort_by(f64::total_cmp); __v }}")
            } else {
                format!("{{ let mut __v = ({xs}).to_vec(); __v.sort(); __v }}")
            }
        }
        BuiltinOp::Reverse => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let mut __v = ({xs}).to_vec(); __v.reverse(); __v }}")
        }
        BuiltinOp::StartsWith => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).starts_with(({p}).as_str())")
        }
        BuiltinOp::EndsWith => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).ends_with(({p}).as_str())")
        }
        BuiltinOp::ParseI64 => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "({s}).trim().parse::<i64>().map_err(|_| String::from(\"entero i64 inválido\"))"
            )
        }
        BuiltinOp::ParseF64 => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "({s}).trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| String::from(\"flotante f64 inválido\"))"
            )
        }
        BuiltinOp::ParseBool => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ match ({s}).trim().to_ascii_lowercase().as_str() {{ \"true\" => Ok(true), \"false\" => Ok(false), _ => Err(String::from(\"booleano inválido\")) }} }}"
            )
        }
        BuiltinOp::CharsLen => {
            let s = emit_expr(&args[0], true, ctx);
            format!("(({s}).chars().count() as i64)")
        }
        BuiltinOp::StrSlice => {
            let s = emit_expr(&args[0], true, ctx);
            let st = emit_expr(&args[1], false, ctx);
            let en = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __s = {s}; let __st = usize::try_from({st}).expect(\"str_slice negative start\"); let __en = usize::try_from({en}).expect(\"str_slice negative end\"); let __n = __s.chars().count(); assert!(__st <= __en && __en <= __n, \"str_slice out of bounds\"); __s.chars().skip(__st).take(__en - __st).collect::<String>() }}"
            )
        }
        BuiltinOp::StrIndexOf => {
            let hay = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __h = {hay}; let __n = {needle}; __h.find(__n.as_str()).map(|__b| __h[..__b].chars().count() as i64) }}"
            )
        }
        BuiltinOp::StrRepeat => {
            let s = emit_expr(&args[0], true, ctx);
            let count = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s = {s}; let __c = usize::try_from({count}).expect(\"str_repeat negative count\"); assert!(__s.len().checked_mul(__c).is_some_and(|__n| __n <= 16 * 1024 * 1024), \"str_repeat limit exceeded\"); __s.repeat(__c) }}"
            )
        }
        BuiltinOp::StrPadLeft => {
            let s = emit_expr(&args[0], true, ctx);
            let w = emit_expr(&args[1], false, ctx);
            let fill = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __s = {s}; let __w = usize::try_from({w}).expect(\"str_pad_left negative width\"); assert!(__w <= 1_048_576, \"str_pad_left width limit\"); let __ch = ({fill}).chars().next().unwrap_or(' '); let __cur = __s.chars().count(); if __cur >= __w {{ __s.to_string() }} else {{ let mut __out = String::new(); for _ in 0..(__w - __cur) {{ __out.push(__ch); }} __out.push_str(__s.as_str()); __out }} }}"
            )
        }
        BuiltinOp::StrPadRight => {
            let s = emit_expr(&args[0], true, ctx);
            let w = emit_expr(&args[1], false, ctx);
            let fill = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __s = {s}; let __w = usize::try_from({w}).expect(\"str_pad_right negative width\"); assert!(__w <= 1_048_576, \"str_pad_right width limit\"); let __ch = ({fill}).chars().next().unwrap_or(' '); let __cur = __s.chars().count(); if __cur >= __w {{ __s.to_string() }} else {{ let mut __out = __s.to_string(); for _ in 0..(__w - __cur) {{ __out.push(__ch); }} __out }} }}"
            )
        }
        BuiltinOp::IsSome => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_some()")
        }
        BuiltinOp::IsNone => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_none()")
        }
        BuiltinOp::IsOk => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_ok()")
        }
        BuiltinOp::IsErr => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_err()")
        }
        BuiltinOp::UnwrapOr => {
            let a = emit_expr(&args[0], true, ctx);
            let d = emit_expr(&args[1], false, ctx);
            if matches!(
                args[0].ty,
                TypeId::ResultI64
                    | TypeId::ResultF64
                    | TypeId::ResultBool
                    | TypeId::ResultString
                    | TypeId::ResultStruct(_)
                    | TypeId::ResultEnum(_)
            ) {
                format!("({a}).as_ref().ok().cloned().unwrap_or({d})")
            } else {
                format!("({a}).as_ref().cloned().unwrap_or({d})")
            }
        }
        BuiltinOp::InputValue => {
            let id = emit_expr(&args[0], true, ctx);
            format!("self.inputs.get(({id}).as_str()).cloned().unwrap_or_default()")
        }
        BuiltinOp::ClearInput => {
            let id = emit_expr(&args[0], true, ctx);
            format!("{{ self.inputs.remove(({id}).as_str()); }}")
        }
        BuiltinOp::ChannelNew => {
            let cap = emit_expr(&args[0], false, ctx);
            if ret_ty == TypeId::ChannelString {
                format!("NexChannel::<String>::new({cap})")
            } else {
                format!("NexChannel::<i64>::new({cap})")
            }
        }
        BuiltinOp::ChannelStrNew => {
            let cap = emit_expr(&args[0], false, ctx);
            format!("NexChannel::<String>::new({cap})")
        }
        BuiltinOp::ChanSend => {
            let ch = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let val = emit_expr(&args[1], true, ctx);
                format!("({ch}).send(({val}).to_string())")
            } else {
                let val = emit_expr(&args[1], false, ctx);
                format!("({ch}).send({val})")
            }
        }
        BuiltinOp::ChanTrySend => {
            let ch = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let val = emit_expr(&args[1], true, ctx);
                format!("({ch}).try_send(({val}).to_string())")
            } else {
                let val = emit_expr(&args[1], false, ctx);
                format!("({ch}).try_send({val})")
            }
        }
        BuiltinOp::ChanSelectRecv => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("NexChannel::select_recv({a}, {b})")
        }
        BuiltinOp::ChanRecv => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).recv()")
        }
        BuiltinOp::ChanClose => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).close()")
        }
        BuiltinOp::ChanTryRecv => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).try_recv()")
        }
        BuiltinOp::ChanLen => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).len()")
        }
        BuiltinOp::ChanIsClosed => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).is_closed()")
        }
        BuiltinOp::CancelTokenNew => "NexCancelToken::new()".to_string(),
        BuiltinOp::CancelChild => {
            let tok = emit_expr(&args[0], true, ctx);
            format!("({tok}).child()")
        }
        BuiltinOp::Cancel => {
            let tok = emit_expr(&args[0], true, ctx);
            format!("({tok}).cancel()")
        }
        BuiltinOp::IsCancelled => {
            let tok = emit_expr(&args[0], true, ctx);
            format!("({tok}).is_cancelled()")
        }
        BuiltinOp::BytesNew => "Vec::<u8>::new()".to_string(),
        BuiltinOp::BytesFromStr => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).as_bytes().to_vec()")
        }
        BuiltinOp::BytesToStr => {
            let b = emit_expr(&args[0], true, ctx);
            format!(
                "String::from_utf8(({b}).to_vec()).map_err(|_| String::from(\"UTF-8 inválido\"))"
            )
        }
        BuiltinOp::BytesToHex => {
            let b = emit_expr(&args[0], true, ctx);
            format!(
                "{{ const __HEX: &[u8; 16] = b\"0123456789abcdef\"; let __src = {b}; let __bs: &[u8] = __src.as_slice(); let mut __out = String::with_capacity(__bs.len() * 2); for &__x in __bs {{ __out.push(__HEX[(__x >> 4) as usize] as char); __out.push(__HEX[(__x & 0x0f) as usize] as char); }} __out }}"
            )
        }
        BuiltinOp::BytesStartsWith => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("({a}).as_slice().starts_with(({b}).as_slice())")
        }
        BuiltinOp::BytesEndsWith => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("({a}).as_slice().ends_with(({b}).as_slice())")
        }
        BuiltinOp::BytesEq => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("(({a}).as_slice() == ({b}).as_slice())")
        }
        BuiltinOp::BytesRepeat => {
            let b = emit_expr(&args[0], true, ctx);
            let c = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __src = {b}; let __c = usize::try_from({c}).expect(\"bytes_repeat negative count\"); assert!(__src.len().checked_mul(__c).is_some_and(|__n| __n <= 16 * 1024 * 1024), \"bytes_repeat limit exceeded\"); __src.repeat(__c) }}"
            )
        }
        BuiltinOp::BytesFind => {
            let hay = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __h = {hay}; let __n = {needle}; if __n.is_empty() {{ Some(0i64) }} else {{ __h.windows(__n.len()).position(|__w| __w == __n.as_slice()).map(|__i| __i as i64) }} }}"
            )
        }
        BuiltinOp::BytesFromHex => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __raw = {s}; let __s = __raw.trim(); assert!(__s.len() % 2 == 0, \"bytes_from_hex odd length\"); let __bs = __s.as_bytes(); let mut __out = Vec::with_capacity(__bs.len() / 2); let mut __i = 0usize; while __i < __bs.len() {{ let __pair = std::str::from_utf8(&__bs[__i..__i + 2]).expect(\"bytes_from_hex ascii\"); __out.push(u8::from_str_radix(__pair, 16).expect(\"bytes_from_hex hex\")); __i += 2; }} __out }}"
            )
        }
        BuiltinOp::StrSplitOnce | BuiltinOp::StrRsplitOnce => {
            let s = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            let sid = match ret_ty {
                TypeId::OptionStruct(id) => id.0,
                _ => 0,
            };
            let method = if op == BuiltinOp::StrSplitOnce {
                "split_once"
            } else {
                "rsplit_once"
            };
            format!(
                "{{ let __s = {s}; let __sep = {sep}; __s.{method}(__sep.as_str()).map(|(__a, __b)| NexStruct{sid} {{ f__0: __a.to_string(), f__1: __b.to_string() }}) }}"
            )
        }
        BuiltinOp::ListChunk => {
            let xs = emit_expr(&args[0], true, ctx);
            let sz = emit_expr(&args[1], false, ctx);
            let sep = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __xs = {xs}; let __sz: i64 = ({sz}); let __sep = {sep}; assert!(__sz >= 1, \"list_chunk size >= 1\"); __xs.chunks(__sz as usize).map(|__c| __c.join(__sep.as_str())).collect::<Vec<String>>() }}"
            )
        }
        BuiltinOp::ListWindowSum => {
            let xs = emit_expr(&args[0], true, ctx);
            let win = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __xs = {xs}; let __w: i64 = ({win}); assert!(__w >= 1, \"list_window_sum window >= 1\"); let __wu = __w as usize; if __wu > __xs.len() {{ Vec::<i64>::new() }} else {{ __xs.windows(__wu).map(|__sl| {{ let mut __acc: i64 = 0; for &__v in __sl {{ __acc = __acc.checked_add(__v).expect(\"list_window_sum overflow\"); }} __acc }}).collect::<Vec<i64>>() }} }}"
            )
        }
        BuiltinOp::MapFilterValues => {
            let m = emit_expr(&args[0], true, ctx);
            let lo = emit_expr(&args[1], false, ctx);
            let hi = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __m = {m}; let __lo: i64 = ({lo}); let __hi: i64 = ({hi}); __m.iter().filter(|(_, &__v)| __v >= __lo && __v <= __hi).map(|(__k, &__v)| (__k.clone(), __v)).collect::<std::collections::BTreeMap<String, i64>>() }}"
            )
        }
        BuiltinOp::F64Clamp => {
            let x = emit_expr(&args[0], false, ctx);
            let lo = emit_expr(&args[1], false, ctx);
            let hi = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __x: f64 = ({x}); let __lo: f64 = ({lo}); let __hi: f64 = ({hi}); assert!(!__lo.is_nan() && !__hi.is_nan() && __lo <= __hi, \"f64_clamp invalid bounds\"); __x.clamp(__lo, __hi) }}"
            )
        }
        BuiltinOp::LerpF64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let t = emit_expr(&args[2], false, ctx);
            format!("{{ let __a: f64 = ({a}); let __b: f64 = ({b}); let __t: f64 = ({t}); __a + (__b - __a) * __t }}")
        }
        BuiltinOp::StrLinesCount => {
            let s = emit_expr(&args[0], true, ctx);
            format!("(({s}).lines().count() as i64)")
        }
        BuiltinOp::StrCapitalize => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; let mut __cs = __s.chars(); match __cs.next() {{ None => String::new(), Some(__f) => {{ let mut __out = __f.to_uppercase().to_string(); __out.push_str(&__cs.as_str().to_lowercase()); __out }} }} }}"
            )
        }
        BuiltinOp::ListEnumerate => {
            let xs = emit_expr(&args[0], true, ctx);
            let sid = match ret_ty {
                TypeId::ListStruct(id) => id.0,
                _ => 0,
            };
            format!(
                "{{ let __xs = {xs}; __xs.iter().enumerate().map(|(__i, __s)| NexStruct{sid} {{ f__0: __i as i64, f__1: __s.clone() }}).collect::<Vec<NexStruct{sid}>>() }}"
            )
        }
        BuiltinOp::ListPartitionCount => {
            let xs = emit_expr(&args[0], true, ctx);
            let thr = emit_expr(&args[1], false, ctx);
            let sid = match ret_ty {
                TypeId::Struct(id) => id.0,
                _ => 0,
            };
            format!(
                "{{ let __xs = {xs}; let __thr: i64 = ({thr}); let mut __lo: i64 = 0; let mut __hi: i64 = 0; for &__v in __xs.iter() {{ if __v < __thr {{ __lo += 1; }} else {{ __hi += 1; }} }} NexStruct{sid} {{ f__0: __lo, f__1: __hi }} }}"
            )
        }
        BuiltinOp::MapInvertStr => {
            let m = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __m = {m}; let mut __inv = std::collections::BTreeMap::<String, String>::new(); for (__k, __v) in __m.iter() {{ __inv.insert(__v.clone(), __k.clone()); }} __inv }}"
            )
        }
        BuiltinOp::BytesReverse => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let mut __v = ({b}).clone(); __v.reverse(); __v }}")
        }
        BuiltinOp::F64Signum => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: f64 = ({x}); if __x.is_nan() {{ f64::NAN }} else if __x > 0.0 {{ 1.0f64 }} else if __x < 0.0 {{ -1.0f64 }} else {{ 0.0f64 }} }}")
        }
        BuiltinOp::F64RemEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).rem_euclid({b}))")
        }
        BuiltinOp::StrTruncate => {
            let s = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], false, ctx);
            format!("{{ let __n = usize::try_from({n}).expect(\"str_truncate negative len\"); ({s}).chars().take(__n).collect::<String>() }}")
        }
        BuiltinOp::StrEnsurePrefix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __p = {p}; if __s.starts_with(__p.as_str()) {{ __s.to_string() }} else {{ format!(\"{{__p}}{{__s}}\") }} }}")
        }
        BuiltinOp::StrEnsureSuffix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __p = {p}; if __s.ends_with(__p.as_str()) {{ __s.to_string() }} else {{ format!(\"{{__s}}{{__p}}\") }} }}")
        }
        BuiltinOp::ListFlattenStr => {
            let xs = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!("{{ let __xs = {xs}; let __sep = {sep}; if __sep.is_empty() {{ __xs.clone() }} else {{ __xs.iter().flat_map(|__item| __item.split(__sep.as_str()).map(ToString::to_string)).collect::<Vec<String>>() }} }}")
        }
        BuiltinOp::ListInterleave => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; let __m = __a.len().max(__b.len()); let mut __out = Vec::with_capacity(__a.len() + __b.len()); for __i in 0..__m {{ if let Some(__x) = __a.get(__i) {{ __out.push(__x.clone()); }}; if let Some(__y) = __b.get(__i) {{ __out.push(__y.clone()); }}; }} __out }}")
        }
        BuiltinOp::MapEntries => {
            let m = emit_expr(&args[0], true, ctx);
            let sid = match ret_ty {
                TypeId::ListStruct(id) => id.0,
                _ => 0,
            };
            format!("{{ let __m = {m}; __m.iter().map(|(__k, __v)| NexStruct{sid} {{ f__0: __k.clone(), f__1: __v.clone() }}).collect::<Vec<NexStruct{sid}>>() }}")
        }
        BuiltinOp::MapFromPairs => {
            let pairs = emit_expr(&args[0], true, ctx);
            format!("{{ let __ps = {pairs}; let mut __out = std::collections::BTreeMap::<String, String>::new(); for __p in __ps.iter() {{ __out.insert(__p.f__0.clone(), __p.f__1.clone()); }} __out }}")
        }
        BuiltinOp::BytesPadLeft => {
            let b = emit_expr(&args[0], true, ctx);
            let tlen = emit_expr(&args[1], false, ctx);
            let fill = emit_expr(&args[2], false, ctx);
            format!("{{ let __src = {b}; let __tlen = usize::try_from({tlen}).expect(\"bytes_pad_left negative len\"); assert!(__tlen <= 1_048_576, \"bytes_pad_left limit\"); let __byte = u8::try_from({fill}).expect(\"bytes_pad_left fill 0..=255\"); if __src.len() >= __tlen {{ __src.clone() }} else {{ let mut __out = vec![__byte; __tlen - __src.len()]; __out.extend_from_slice(__src.as_slice()); __out }} }}")
        }
        BuiltinOp::F64Fract => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).fract())")
        }
        BuiltinOp::F64ToRadians => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).to_radians())")
        }
        BuiltinOp::F64ToDegrees => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).to_degrees())")
        }
        BuiltinOp::StrBetween => {
            let s = emit_expr(&args[0], true, ctx);
            let st = emit_expr(&args[1], true, ctx);
            let en = emit_expr(&args[2], true, ctx);
            format!("{{ let __s = {s}; let __st = {st}; let __en = {en}; if __st.is_empty() || __en.is_empty() {{ None }} else {{ __s.find(__st.as_str()).and_then(|__i| {{ let __after = &__s[__i + __st.len()..]; __after.find(__en.as_str()).map(|__j| __after[..__j].to_string()) }}) }} }}")
        }
        BuiltinOp::ListPrefixSumI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __acc: i64 = 0; let mut __out = Vec::with_capacity(__xs.len()); for &__v in __xs.iter() {{ __acc = __acc.checked_add(__v).expect(\"list_prefix_sum_i64 overflow\"); __out.push(__acc); }} __out }}")
        }
        BuiltinOp::ListJoinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!("{{ let __xs = {xs}; let __sep = {sep}; __xs.iter().map(ToString::to_string).collect::<Vec<String>>().join(__sep.as_str()) }}")
        }
        BuiltinOp::MapFilterKeysPrefix => {
            let m = emit_expr(&args[0], true, ctx);
            let pref = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __p = {pref}; __m.iter().filter(|(__k, _)| __k.starts_with(__p.as_str())).map(|(__k, __v)| (__k.clone(), __v.clone())).collect::<std::collections::BTreeMap<String, String>>() }}")
        }
        BuiltinOp::MapCountValuesGe => {
            let m = emit_expr(&args[0], true, ctx);
            let thr = emit_expr(&args[1], false, ctx);
            format!("{{ let __m = {m}; let __thr: i64 = ({thr}); __m.values().filter(|&&__v| __v >= __thr).count() as i64 }}")
        }
        BuiltinOp::BytesCountByte => {
            let b = emit_expr(&args[0], true, ctx);
            let bv = emit_expr(&args[1], false, ctx);
            format!("{{ let __byte = u8::try_from({bv}).expect(\"bytes_count_byte 0..=255\"); ({b}).iter().filter(|&&__x| __x == __byte).count() as i64 }}")
        }
        BuiltinOp::BytesSliceEq => {
            let b = emit_expr(&args[0], true, ctx);
            let off = emit_expr(&args[1], false, ctx);
            let needle = emit_expr(&args[2], true, ctx);
            format!("{{ let __src = {b}; let __n = {needle}; usize::try_from({off}).ok().and_then(|__o| __o.checked_add(__n.len()).and_then(|__e| __src.get(__o..__e))).is_some_and(|__sl| __sl == __n.as_slice()) }}")
        }
        BuiltinOp::F64Cbrt => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).cbrt())")
        }
        BuiltinOp::F64Log2 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).log2())")
        }
        BuiltinOp::F64Exp2 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).exp2())")
        }
        BuiltinOp::StrRsplitN => {
            let s = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            let max_p = emit_expr(&args[2], false, ctx);
            format!("{{ let __s = {s}; let __sep = {sep}; let __n = usize::try_from({max_p}).expect(\"str_rsplit_n negative max_parts\"); if __n == 0 {{ Vec::<String>::new() }} else {{ __s.rsplitn(__n, __sep.as_str()).map(ToString::to_string).collect::<Vec<String>>() }} }}")
        }
        BuiltinOp::StrRemoveMatches => {
            let s = emit_expr(&args[0], true, ctx);
            let pat = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __pat = {pat}; if __pat.is_empty() {{ __s.clone() }} else {{ __s.replace(__pat.as_str(), \"\") }} }}")
        }
        BuiltinOp::ListRunningMaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __out = Vec::with_capacity(__xs.len()); let mut __cur: i64 = i64::MIN; for (__i, &__v) in __xs.iter().enumerate() {{ __cur = if __i == 0 {{ __v }} else {{ __cur.max(__v) }}; __out.push(__cur); }} __out }}")
        }
        BuiltinOp::ListDedupAdjacentStr => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __out: Vec<String> = Vec::with_capacity(__xs.len()); for __s in __xs.iter() {{ if __out.last().is_none_or(|__p| __p != __s) {{ __out.push(__s.clone()); }} }} __out }}")
        }
        BuiltinOp::MapUpdateAddI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            let delta = emit_expr(&args[2], false, ctx);
            format!("{{ let mut __m = ({m}).clone(); let __k: String = {k}; let __d: i64 = ({delta}); let __prev = __m.get(&__k).copied().unwrap_or(0i64); let __next = __prev.checked_add(__d).expect(\"map_update_add_i64 overflow\"); __m.insert(__k, __next); __m }}")
        }
        BuiltinOp::MapSumValuesI64 => {
            let m = emit_expr(&args[0], true, ctx);
            format!("{{ let __m = {m}; let mut __acc: i64 = 0; for &__v in __m.values() {{ __acc = __acc.checked_add(__v).expect(\"map_sum_values_i64 overflow\"); }} __acc }}")
        }
        BuiltinOp::BytesChunksHex => {
            let b = emit_expr(&args[0], true, ctx);
            let csz = emit_expr(&args[1], false, ctx);
            format!("{{ let __bs = {b}; let __csz: i64 = ({csz}); assert!(__csz > 0, \"bytes_chunks_hex non-positive chunk_size\"); const __HEX: &[u8; 16] = b\"0123456789abcdef\"; __bs.chunks(__csz as usize).map(|__ch| {{ let mut __s = String::with_capacity(__ch.len() * 2); for &__b in __ch {{ __s.push(__HEX[(__b >> 4) as usize] as char); __s.push(__HEX[(__b & 0x0F) as usize] as char); }} __s }}).collect::<Vec<String>>() }}")
        }
        BuiltinOp::F64Tan => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).tan())")
        }
        BuiltinOp::F64Asin => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).asin())")
        }
        BuiltinOp::F64Acos => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).acos())")
        }
        BuiltinOp::StrCommonPrefix => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; __a.chars().zip(__b.chars()).take_while(|(__ca, __cb)| __ca == __cb).map(|(__ca, _)| __ca).collect::<String>() }}")
        }
        BuiltinOp::StrWrapWords => {
            let s = emit_expr(&args[0], true, ctx);
            let mw = emit_expr(&args[1], false, ctx);
            format!("{{ let __s = {s}; let __mw: i64 = ({mw}); assert!(__mw > 0, \"str_wrap_words non-positive width\"); let __max_w = __mw as usize; let mut __lines: Vec<String> = Vec::new(); let mut __cur = String::new(); let mut __cur_len: usize = 0; for __w in __s.split_whitespace() {{ let __wl = __w.chars().count(); if __cur.is_empty() {{ __cur.push_str(__w); __cur_len = __wl; }} else if __cur_len + 1 + __wl <= __max_w {{ __cur.push(' '); __cur.push_str(__w); __cur_len += 1 + __wl; }} else {{ __lines.push(std::mem::take(&mut __cur)); __cur.push_str(__w); __cur_len = __wl; }} }} if !__cur.is_empty() {{ __lines.push(__cur); }} __lines }}")
        }
        BuiltinOp::ListRunningMinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __out = Vec::with_capacity(__xs.len()); let mut __cur: i64 = i64::MAX; for (__i, &__v) in __xs.iter().enumerate() {{ __cur = if __i == 0 {{ __v }} else {{ __cur.min(__v) }}; __out.push(__cur); }} __out }}")
        }
        BuiltinOp::ListFrequenciesStr => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __freq = std::collections::BTreeMap::<String, i64>::new(); for __s in __xs.iter() {{ *__freq.entry(__s.clone()).or_insert(0i64) += 1i64; }} __freq }}")
        }
        BuiltinOp::MapKeysSortedByValI64 => {
            let m = emit_expr(&args[0], true, ctx);
            format!("{{ let __m = {m}; let mut __ps: Vec<(String, i64)> = __m.iter().map(|(__k, &__v)| (__k.clone(), __v)).collect(); __ps.sort_by(|(__ka, __va), (__kb, __vb)| __vb.cmp(__va).then_with(|| __ka.cmp(__kb))); __ps.into_iter().map(|(__k, _)| __k).collect::<Vec<String>>() }}")
        }
        BuiltinOp::BytesStartsWithHex => {
            let b = emit_expr(&args[0], true, ctx);
            let hp = emit_expr(&args[1], true, ctx);
            format!("{{ let __bs = {b}; let __hp = {hp}; let __hb = __hp.as_bytes(); assert!(__hb.len() % 2 == 0, \"bytes_starts_with_hex odd length\"); let mut __pref = Vec::with_capacity(__hb.len() / 2); for __p in __hb.as_chunks::<2>().0 {{ let __hi = (__p[0] as char).to_digit(16).expect(\"hex hi\"); let __lo = (__p[1] as char).to_digit(16).expect(\"hex lo\"); __pref.push(((__hi << 4) | __lo) as u8); }} __bs.starts_with(__pref.as_slice()) }}")
        }
        BuiltinOp::BytesHammingDistance => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; assert_eq!(__a.len(), __b.len(), \"bytes_hamming_distance length mismatch\"); __a.iter().zip(__b.iter()).map(|(&__x, &__y)| i64::from((__x ^ __y).count_ones())).sum::<i64>() }}")
        }
        BuiltinOp::F64Sinh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).sinh())")
        }
        BuiltinOp::F64Cosh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).cosh())")
        }
        BuiltinOp::F64Tanh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).tanh())")
        }
        BuiltinOp::StrCommonSuffix => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; let mut __rev: Vec<char> = __a.chars().rev().zip(__b.chars().rev()).take_while(|(__ca, __cb)| __ca == __cb).map(|(__ca, _)| __ca).collect(); __rev.reverse(); __rev.into_iter().collect::<String>() }}")
        }
        BuiltinOp::StrEscapeJson => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); for __c in __s.chars() {{ match __c {{ '\"' => __out.push_str(\"\\\\\\\"\"), '\\\\' => __out.push_str(\"\\\\\\\\\"), '\\n' => __out.push_str(\"\\\\n\"), '\\r' => __out.push_str(\"\\\\r\"), '\\t' => __out.push_str(\"\\\\t\"), '\\u{{08}}' => __out.push_str(\"\\\\b\"), '\\u{{0C}}' => __out.push_str(\"\\\\f\"), _ if (__c as u32) < 0x20 => __out.push_str(&format!(\"\\\\u{{:04x}}\", __c as u32)), _ => __out.push(__c), }} }} __out }}")
        }
        BuiltinOp::ListArgmaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __best: Option<(usize, i64)> = None; for (__i, &__v) in __xs.iter().enumerate() {{ match __best {{ None => __best = Some((__i, __v)), Some((_, __bv)) if __v > __bv => __best = Some((__i, __v)), _ => {{}} }} }} __best.map(|(__i, _)| __i as i64) }}")
        }
        BuiltinOp::ListArgminI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __best: Option<(usize, i64)> = None; for (__i, &__v) in __xs.iter().enumerate() {{ match __best {{ None => __best = Some((__i, __v)), Some((_, __bv)) if __v < __bv => __best = Some((__i, __v)), _ => {{}} }} }} __best.map(|(__i, _)| __i as i64) }}")
        }
        BuiltinOp::MapFilterMinI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let mv = emit_expr(&args[1], false, ctx);
            format!("{{ let __m = {m}; let __mv: i64 = ({mv}); __m.iter().filter(|(_, &__v)| __v >= __mv).map(|(__k, &__v)| (__k.clone(), __v)).collect::<std::collections::BTreeMap<String, i64>>() }}")
        }
        BuiltinOp::BytesEndsWithHex => {
            let b = emit_expr(&args[0], true, ctx);
            let hs = emit_expr(&args[1], true, ctx);
            format!("{{ let __bs = {b}; let __hs = {hs}; let __hb = __hs.as_bytes(); assert!(__hb.len() % 2 == 0, \"bytes_ends_with_hex odd length\"); let mut __suff = Vec::with_capacity(__hb.len() / 2); for __p in __hb.as_chunks::<2>().0 {{ let __hi = (__p[0] as char).to_digit(16).expect(\"hex hi\"); let __lo = (__p[1] as char).to_digit(16).expect(\"hex lo\"); __suff.push(((__hi << 4) | __lo) as u8); }} __bs.ends_with(__suff.as_slice()) }}")
        }
        BuiltinOp::BytesXorHex => {
            let b = emit_expr(&args[0], true, ctx);
            let hk = emit_expr(&args[1], true, ctx);
            format!("{{ let __bs = {b}; let __hk = {hk}; let __hb = __hk.as_bytes(); assert!(!__hb.is_empty() && __hb.len() % 2 == 0, \"bytes_xor_hex invalid key\"); let mut __key = Vec::with_capacity(__hb.len() / 2); for __p in __hb.as_chunks::<2>().0 {{ let __hi = (__p[0] as char).to_digit(16).expect(\"hex hi\"); let __lo = (__p[1] as char).to_digit(16).expect(\"hex lo\"); __key.push(((__hi << 4) | __lo) as u8); }} __bs.iter().enumerate().map(|(__i, &__x)| __x ^ __key[__i % __key.len()]).collect::<Vec<u8>>() }}")
        }
        BuiltinOp::F64Asinh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).asinh())")
        }
        BuiltinOp::F64Acosh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).acosh())")
        }
        BuiltinOp::F64Atanh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).atanh())")
        }
        BuiltinOp::StrIndentLines => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __p = {p}; __s.split('\\n').map(|__l| if __l.is_empty() {{ String::new() }} else {{ format!(\"{{__p}}{{__l}}\") }}).collect::<Vec<String>>().join(\"\\n\") }}")
        }
        BuiltinOp::StrDedentLines => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let __ls: Vec<&str> = __s.split('\\n').collect(); let __mi = __ls.iter().filter(|__l| !__l.trim().is_empty()).map(|__l| __l.chars().take_while(|__c| *__c == ' ' || *__c == '\\t').count()).min().unwrap_or(0); __ls.into_iter().map(|__l| if __l.trim().is_empty() {{ String::new() }} else {{ __l.chars().skip(__mi).collect::<String>() }}).collect::<Vec<String>>().join(\"\\n\") }}")
        }
        BuiltinOp::ListMedianI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); if __xs.is_empty() {{ None }} else {{ __xs.sort_unstable(); let __n = __xs.len(); if __n % 2 == 1 {{ Some(__xs[__n / 2]) }} else {{ let __a = __xs[__n / 2 - 1]; let __b = __xs[__n / 2]; Some((__a & __b).wrapping_add((__a ^ __b) >> 1)) }} }} }}")
        }
        BuiltinOp::ListWindowMaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let __xs = {xs}; let __k: i64 = ({k}); assert!(__k > 0, \"list_window_max_i64 non-positive window\"); let __w = __k as usize; if __xs.len() < __w {{ Vec::<i64>::new() }} else {{ __xs.windows(__w).filter_map(|__win| __win.iter().copied().max()).collect::<Vec<i64>>() }} }}")
        }
        BuiltinOp::MapFilterMaxI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let mv = emit_expr(&args[1], false, ctx);
            format!("{{ let __m = {m}; let __mv: i64 = ({mv}); __m.iter().filter(|(_, &__v)| __v <= __mv).map(|(__k, &__v)| (__k.clone(), __v)).collect::<std::collections::BTreeMap<String, i64>>() }}")
        }
        BuiltinOp::BytesTrimZeroPrefix => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let __skip = __bs.iter().take_while(|&&__x| __x == 0).count(); __bs[__skip..].to_vec() }}")
        }
        BuiltinOp::BytesCrc32 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let mut __crc: u32 = 0xFFFF_FFFF; for &__byte in __bs.iter() {{ __crc ^= u32::from(__byte); for _ in 0..8 {{ let __mask = (__crc & 1).wrapping_neg(); __crc = (__crc >> 1) ^ (0xEDB8_8320 & __mask); }} }} i64::from(!__crc) }}")
        }
        BuiltinOp::F64ExpM1 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).exp_m1())")
        }
        BuiltinOp::F64Ln1p => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).ln_1p())")
        }
        BuiltinOp::F64Atan => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).atan())")
        }
        BuiltinOp::StrStripAnsi => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __it = __s.chars().peekable(); while let Some(__c) = __it.next() {{ if __c == '\\x1b' && __it.peek() == Some(&'[') {{ __it.next(); for __nc in __it.by_ref() {{ if ('@'..='~').contains(&__nc) {{ break; }} }} }} else {{ __out.push(__c); }} }} __out }}")
        }
        BuiltinOp::StrPadCenter => {
            let s = emit_expr(&args[0], true, ctx);
            let w = emit_expr(&args[1], false, ctx);
            let p = emit_expr(&args[2], true, ctx);
            format!("{{ let __s = {s}; let __wi: i64 = ({w}); assert!(__wi >= 0, \"str_pad_center negative width\"); let __p = {p}; let __ch = __p.chars().next().unwrap_or(' '); let __w = __wi as usize; let __cur = __s.chars().count(); if __cur >= __w {{ (__s).to_string() }} else {{ let __tot = __w - __cur; let __l = __tot / 2; let __r = __tot - __l; let mut __res = String::with_capacity(__s.len() + __tot * __ch.len_utf8()); for _ in 0..__l {{ __res.push(__ch); }} __res.push_str(AsRef::<str>::as_ref(&__s)); for _ in 0..__r {{ __res.push(__ch); }} __res }} }}")
        }
        BuiltinOp::ListWindowMinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let __xs = {xs}; let __k: i64 = ({k}); assert!(__k > 0, \"list_window_min_i64 non-positive window\"); let __w = __k as usize; if __xs.len() < __w {{ Vec::<i64>::new() }} else {{ __xs.windows(__w).filter_map(|__win| __win.iter().copied().min()).collect::<Vec<i64>>() }} }}")
        }
        BuiltinOp::ListPercentileI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); let __p: i64 = ({p}); assert!((0..=100).contains(&__p), \"list_percentile_i64 out of range 0..=100\"); if __xs.is_empty() {{ None }} else {{ __xs.sort_unstable(); let __idx = (((__p as u128) * ((__xs.len() - 1) as u128)) / 100) as usize; Some(__xs[__idx]) }} }}")
        }
        BuiltinOp::MapFilterKeysSuffix => {
            let m = emit_expr(&args[0], true, ctx);
            let suf = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __suf = {suf}; let __suf_s: &str = AsRef::<str>::as_ref(&__suf); __m.iter().filter(|(__k, _)| __k.ends_with(__suf_s)).map(|(__k, __v)| (__k.clone(), __v.clone())).collect::<std::collections::BTreeMap<String, String>>() }}")
        }
        BuiltinOp::BytesTrimZeroSuffix => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let __end = __bs.iter().rposition(|&__x| __x != 0).map_or(0, |__i| __i + 1); __bs[..__end].to_vec() }}")
        }
        BuiltinOp::BytesAdler32 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; const __MOD: u32 = 65521; let mut __s1: u32 = 1; let mut __s2: u32 = 0; for &__byte in __bs.iter() {{ __s1 = (__s1 + u32::from(__byte)) % __MOD; __s2 = (__s2 + __s1) % __MOD; }} i64::from((__s2 << 16) | __s1) }}")
        }
        BuiltinOp::F64MulAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let c = emit_expr(&args[2], false, ctx);
            format!("(({a}).mul_add({b}, {c}))")
        }
        BuiltinOp::F64IsSignPositive => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_sign_positive())")
        }
        BuiltinOp::F64IsSignNegative => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_sign_negative())")
        }
        BuiltinOp::StrSlugify => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __pd = true; for __c in __s.chars() {{ if __c.is_ascii_alphanumeric() {{ __out.push(__c.to_ascii_lowercase()); __pd = false; }} else if !__pd {{ __out.push('-'); __pd = true; }} }} if __out.ends_with('-') {{ __out.pop(); }} __out }}")
        }
        BuiltinOp::StrLevenshtein => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; let __av: Vec<char> = __a.chars().collect(); let __bv: Vec<char> = __b.chars().collect(); let __m = __av.len(); let __n = __bv.len(); let __d = if __m == 0 {{ __n }} else if __n == 0 {{ __m }} else {{ let mut __prev: Vec<usize> = (0..=__n).collect(); let mut __curr = vec![0usize; __n + 1]; for (__i, &__ac) in __av.iter().enumerate() {{ __curr[0] = __i + 1; for (__j, &__bc) in __bv.iter().enumerate() {{ let __cost = usize::from(__ac != __bc); __curr[__j + 1] = (__prev[__j + 1] + 1).min(__curr[__j] + 1).min(__prev[__j] + __cost); }} std::mem::swap(&mut __prev, &mut __curr); }} __prev[__n] }}; __d as i64 }}")
        }
        BuiltinOp::ListRotateLeftI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); let __k: i64 = ({k}); assert!(__k >= 0, \"list_rotate_left_i64 negative shift\"); if !__xs.is_empty() {{ let __sh = (__k as usize) % __xs.len(); __xs.rotate_left(__sh); }} __xs }}")
        }
        BuiltinOp::ListDotI64 => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; assert_eq!(__a.len(), __b.len(), \"list_dot_i64 length mismatch\"); let mut __acc: i64 = 0; for (&__x, &__y) in __a.iter().zip(__b.iter()) {{ __acc = __acc.checked_add(__x.checked_mul(__y).expect(\"list_dot_i64 overflow\")).expect(\"list_dot_i64 overflow\"); }} __acc }}")
        }
        BuiltinOp::MapPickKeysStr => {
            let m = emit_expr(&args[0], true, ctx);
            let ks = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __ks = {ks}; let mut __out = std::collections::BTreeMap::<String, String>::new(); for __k in __ks.iter() {{ if let Some(__v) = __m.get(__k) {{ __out.insert(__k.clone(), __v.clone()); }} }} __out }}")
        }
        BuiltinOp::BytesIsUtf8 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("std::str::from_utf8(&({b})).is_ok()")
        }
        BuiltinOp::BytesFnv1a64 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let mut __h: u64 = 0xcbf2_9ce4_8422_2325; for &__byte in __bs.iter() {{ __h ^= u64::from(__byte); __h = __h.wrapping_mul(0x0000_0100_0000_01b3); }} __h as i64 }}")
        }
        BuiltinOp::F64IsInfinite => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_infinite())")
        }
        BuiltinOp::F64IsSubnormal => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_subnormal())")
        }
        BuiltinOp::F64ClassifyStr => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(match ({x}).classify() {{ std::num::FpCategory::Nan => \"nan\", std::num::FpCategory::Infinite => \"infinite\", std::num::FpCategory::Zero => \"zero\", std::num::FpCategory::Subnormal => \"subnormal\", std::num::FpCategory::Normal => \"normal\" }}).to_string()")
        }
        BuiltinOp::StrCamelToSnake => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let __cs: Vec<char> = __s.chars().collect(); let mut __out = String::with_capacity(__s.len() + 4); for (__i, &__ch) in __cs.iter().enumerate() {{ if __ch.is_ascii_uppercase() {{ if __i > 0 && !__out.ends_with('_') && (__cs[__i - 1].is_ascii_lowercase() || __cs[__i - 1].is_ascii_digit() || (__cs[__i - 1].is_ascii_uppercase() && __i + 1 < __cs.len() && __cs[__i + 1].is_ascii_lowercase())) {{ __out.push('_'); }} __out.push(__ch.to_ascii_lowercase()); }} else if __ch == '-' || __ch == ' ' {{ if !__out.is_empty() && !__out.ends_with('_') {{ __out.push('_'); }} }} else {{ __out.push(__ch); }} }} __out }}")
        }
        BuiltinOp::StrSnakeToCamel => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __cap = false; for __ch in __s.chars() {{ if __ch == '_' || __ch == '-' {{ if !__out.is_empty() {{ __cap = true; }} }} else if __cap {{ __out.push(__ch.to_ascii_uppercase()); __cap = false; }} else {{ __out.push(__ch.to_ascii_lowercase()); }} }} __out }}")
        }
        BuiltinOp::ListRotateRightI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); let __k: i64 = ({k}); assert!(__k >= 0, \"list_rotate_right_i64 negative shift\"); if !__xs.is_empty() {{ let __sh = ((__k as u64) % (__xs.len() as u64)) as usize; __xs.rotate_right(__sh); }} __xs }}")
        }
        BuiltinOp::ListGcdI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __acc: u64 = 0; for &__x in __xs.iter() {{ let mut __a = __acc; let mut __b = __x.unsigned_abs(); while __b != 0 {{ let __r = __a % __b; __a = __b; __b = __r; }} __acc = __a; }} assert!((__acc as i64) >= 0, \"list_gcd_i64 overflow\"); __acc as i64 }}")
        }
        BuiltinOp::MapOmitKeysStr => {
            let m = emit_expr(&args[0], true, ctx);
            let ks = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __ks = {ks}; let __omit: std::collections::HashSet<&str> = __ks.iter().map(String::as_str).collect(); let mut __out = std::collections::BTreeMap::<String, String>::new(); for (__k, __v) in __m.iter() {{ if !__omit.contains(__k.as_str()) {{ __out.insert(__k.clone(), __v.clone()); }} }} __out }}")
        }
        BuiltinOp::BytesToBase64 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; const __B64: &[u8; 64] = b\"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/\"; let mut __out = String::with_capacity(__bs.len().div_ceil(3) * 4); for __c in __bs.chunks(3) {{ let __b0 = u32::from(__c[0]); let __b1 = if __c.len() > 1 {{ u32::from(__c[1]) }} else {{ 0 }}; let __b2 = if __c.len() > 2 {{ u32::from(__c[2]) }} else {{ 0 }}; let __t = (__b0 << 16) | (__b1 << 8) | __b2; __out.push(__B64[((__t >> 18) & 0x3F) as usize] as char); __out.push(__B64[((__t >> 12) & 0x3F) as usize] as char); __out.push(if __c.len() > 1 {{ __B64[((__t >> 6) & 0x3F) as usize] as char }} else {{ '=' }}); __out.push(if __c.len() > 2 {{ __B64[(__t & 0x3F) as usize] as char }} else {{ '=' }}); }} __out }}")
        }
        BuiltinOp::BytesFromBase64 => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let __raw = __s.as_bytes(); assert!(__raw.len() % 4 == 0, \"bytes_from_base64 length must be multiple of 4\"); let __dec = |__c: u8| -> Option<u8> {{ match __c {{ b'A'..=b'Z' => Some(__c - b'A'), b'a'..=b'z' => Some(__c - b'a' + 26), b'0'..=b'9' => Some(__c - b'0' + 52), b'+' => Some(62), b'/' => Some(63), _ => None }} }}; let mut __out = Vec::with_capacity((__raw.len() / 4) * 3); for (__ci, __c) in __raw.chunks_exact(4).enumerate() {{ let __last = (__ci + 1) * 4 == __raw.len(); let __v0 = __dec(__c[0]).expect(\"bytes_from_base64 invalid char\"); let __v1 = __dec(__c[1]).expect(\"bytes_from_base64 invalid char\"); if __c[2] == b'=' {{ assert!(__last && __c[3] == b'=' && (__v1 & 0x0F) == 0, \"bytes_from_base64 invalid padding\"); __out.push((__v0 << 2) | (__v1 >> 4)); }} else {{ let __v2 = __dec(__c[2]).expect(\"bytes_from_base64 invalid char\"); if __c[3] == b'=' {{ assert!(__last && (__v2 & 0x03) == 0, \"bytes_from_base64 invalid padding\"); __out.push((__v0 << 2) | (__v1 >> 4)); __out.push((__v1 << 4) | (__v2 >> 2)); }} else {{ let __v3 = __dec(__c[3]).expect(\"bytes_from_base64 invalid char\"); __out.push((__v0 << 2) | (__v1 >> 4)); __out.push((__v1 << 4) | (__v2 >> 2)); __out.push((__v2 << 6) | __v3); }} }} }} __out }}")
        }
        BuiltinOp::BytesPush => {
            let b = emit_expr(&args[0], true, ctx);
            let v = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __bs = ({b}).to_vec(); let __byte = u8::try_from({v}).expect(\"byte out of range 0..=255\"); __bs.push(__byte); __bs }}"
            )
        }
        BuiltinOp::BytesGet => {
            let b = emit_expr(&args[0], true, ctx);
            let i = emit_expr(&args[1], false, ctx);
            format!(
                "usize::try_from({i}).ok().and_then(|__u| ({b}).get(__u).copied()).map(i64::from)"
            )
        }
        BuiltinOp::BytesSlice => {
            let b = emit_expr(&args[0], true, ctx);
            let s = emit_expr(&args[1], false, ctx);
            let e = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __src = {b}; let __bs: &[u8] = __src.as_slice(); let __s = usize::try_from({s}).expect(\"bytes_slice start\"); let __e = usize::try_from({e}).expect(\"bytes_slice end\"); assert!(__s <= __e && __e <= __bs.len(), \"bytes_slice bounds\"); __bs[__s..__e].to_vec() }}"
            )
        }
        BuiltinOp::BytesConcat => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let mut __out = ({a}).to_vec(); __out.extend_from_slice(({b}).as_slice()); __out }}"
            )
        }
        BuiltinOp::BytesXor => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __sa = {a}; let __sb = {b}; let __a: &[u8] = __sa.as_slice(); let __b: &[u8] = __sb.as_slice(); assert_eq!(__a.len(), __b.len(), \"bytes_xor length mismatch\"); __a.iter().zip(__b.iter()).map(|(__x, __y)| __x ^ __y).collect::<Vec<u8>>() }}"
            )
        }
        BuiltinOp::Sha256Hex => {
            let inp = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::String {
                format!("nex_sha256_hex(({inp}).as_bytes())")
            } else {
                format!("nex_sha256_hex(({inp}).as_slice())")
            }
        }
        BuiltinOp::BitAnd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}) & ({b}))")
        }
        BuiltinOp::BitOr => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}) | ({b}))")
        }
        BuiltinOp::BitXor => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}) ^ ({b}))")
        }
        BuiltinOp::BitNot => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(!({a}))")
        }
        BuiltinOp::CountOnes => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).count_ones() as i64)")
        }
        BuiltinOp::LeadingZeros => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).leading_zeros() as i64)")
        }
        BuiltinOp::TrailingZeros => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).trailing_zeros() as i64)")
        }
        BuiltinOp::Shl => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"shift out of range 0..=63\"); ((__a as u64) << (__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::Shr => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"shift out of range 0..=63\"); ((__a as u64) >> (__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::Sar => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"shift out of range 0..=63\"); __a >> (__s as u32) }}"
            )
        }
        BuiltinOp::BitGet => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); (((__a as u64) >> (__s as u32)) & 1) as i64 }}"
            )
        }
        BuiltinOp::BitSet => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); ((__a as u64) | (1u64 << (__s as u32))) as i64 }}"
            )
        }
        BuiltinOp::BitClear => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); ((__a as u64) & !(1u64 << (__s as u32))) as i64 }}"
            )
        }
        BuiltinOp::BitToggle => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); ((__a as u64) ^ (1u64 << (__s as u32))) as i64 }}"
            )
        }
        BuiltinOp::BitMask => {
            let n = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __n: i64 = ({n}); assert!((0..=64).contains(&__n), \"bit_mask length out of range 0..=64\"); if __n == 64 {{ -1i64 }} else {{ ((1u64 << (__n as u32)) - 1) as i64 }} }}"
            )
        }
        BuiltinOp::BitExtract => {
            let a = emit_expr(&args[0], false, ctx);
            let off = emit_expr(&args[1], false, ctx);
            let len = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __off: i64 = ({off}); let __len: i64 = ({len}); assert!((0..=64).contains(&__off) && (0..=64).contains(&__len) && __off + __len <= 64, \"bit_extract range out of bounds\"); if __len == 0 {{ 0i64 }} else if __len == 64 {{ __a }} else {{ (((__a as u64) >> (__off as u32)) & ((1u64 << (__len as u32)) - 1)) as i64 }} }}"
            )
        }
        BuiltinOp::SaturatingPow => {
            let base = emit_expr(&args[0], false, ctx);
            let exp = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __b: i64 = ({base}); let mut __e: i64 = ({exp}); assert!(__e >= 0, \"saturating_pow negative exponent\"); let mut __acc: i64 = 1; while __e > 0 {{ if (__e & 1) != 0 {{ __acc = __acc.saturating_mul(__b); }} __e >>= 1; if __e > 0 {{ __b = __b.saturating_mul(__b); }} }} __acc }}"
            )
        }
        BuiltinOp::BitReplace => {
            let x = emit_expr(&args[0], false, ctx);
            let off = emit_expr(&args[1], false, ctx);
            let width = emit_expr(&args[2], false, ctx);
            let val = emit_expr(&args[3], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __off: i64 = ({off}); let __w: i64 = ({width}); let __val: i64 = ({val}); assert!((0..=64).contains(&__off) && (0..=64).contains(&__w) && __off + __w <= 64, \"bit_replace range out of bounds\"); if __w == 0 {{ __x }} else if __w == 64 {{ __val }} else {{ let __m: u64 = (1u64 << (__w as u32)) - 1; (((__x as u64) & !(__m << (__off as u32))) | (((__val as u64) & __m) << (__off as u32))) as i64 }} }}"
            )
        }
        BuiltinOp::WrappingPow => {
            let base = emit_expr(&args[0], false, ctx);
            let exp = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __b: i64 = ({base}); let mut __e: i64 = ({exp}); assert!(__e >= 0, \"wrapping_pow negative exponent\"); let mut __acc: i64 = 1; while __e > 0 {{ if (__e & 1) != 0 {{ __acc = __acc.wrapping_mul(__b); }} __e >>= 1; if __e > 0 {{ __b = __b.wrapping_mul(__b); }} }} __acc }}"
            )
        }
        BuiltinOp::SignExtend => {
            let x = emit_expr(&args[0], false, ctx);
            let bits = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __b: i64 = ({bits}); assert!((1..=64).contains(&__b), \"sign_extend bits out of range 1..=64\"); let __sh: u32 = (64 - __b) as u32; __x.wrapping_shl(__sh) >> __sh }}"
            )
        }
        BuiltinOp::ZeroExtend => {
            let x = emit_expr(&args[0], false, ctx);
            let bits = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __b: i64 = ({bits}); assert!((1..=64).contains(&__b), \"zero_extend bits out of range 1..=64\"); let __sh: u32 = (64 - __b) as u32; (((__x as u64).wrapping_shl(__sh)) >> __sh) as i64 }}"
            )
        }
        BuiltinOp::GcdI64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __u: u64 = ({a} as i64).unsigned_abs(); let mut __v: u64 = ({b} as i64).unsigned_abs(); while __v != 0 {{ let __r = __u % __v; __u = __v; __v = __r; }} assert!((__u as i64) >= 0, \"gcd_i64 overflow\"); __u as i64 }}"
            )
        }
        BuiltinOp::RotateLeft => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"rotate out of range 0..=63\"); ((__a as u64).rotate_left(__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::RotateRight => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"rotate out of range 0..=63\"); ((__a as u64).rotate_right(__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::SaturatingAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).saturating_add({b}))")
        }
        BuiltinOp::SaturatingSub => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).saturating_sub({b}))")
        }
        BuiltinOp::SaturatingMul => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).saturating_mul({b}))")
        }
        BuiltinOp::WrappingAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).wrapping_add({b}))")
        }
        BuiltinOp::WrappingSub => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).wrapping_sub({b}))")
        }
        BuiltinOp::WrappingMul => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).wrapping_mul({b}))")
        }
        BuiltinOp::CheckedAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_add({b}))")
        }
        BuiltinOp::CheckedSub => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_sub({b}))")
        }
        BuiltinOp::CheckedMul => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_mul({b}))")
        }
        BuiltinOp::CheckedDiv => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_div({b}))")
        }
        BuiltinOp::CheckedRem => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_rem({b}))")
        }
        BuiltinOp::CheckedShl => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); if (0..=63).contains(&__s) {{ Some(((__a as u64) << (__s as u32)) as i64) }} else {{ None }} }}"
            )
        }
        BuiltinOp::CheckedShr => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); if (0..=63).contains(&__s) {{ Some(((__a as u64) >> (__s as u32)) as i64) }} else {{ None }} }}"
            )
        }
        BuiltinOp::CheckedPow => {
            let a = emit_expr(&args[0], false, ctx);
            let e = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __e: i64 = ({e}); if __e < 0 {{ None }} else if __a == 1 {{ Some(1) }} else if __a == 0 {{ Some(if __e == 0 {{ 1 }} else {{ 0 }}) }} else if __a == -1 {{ Some(if (__e & 1) == 0 {{ 1 }} else {{ -1 }}) }} else {{ u32::try_from(__e).ok().and_then(|__u| __a.checked_pow(__u)) }} }}"
            )
        }
        BuiltinOp::Signum => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).signum())")
        }
        BuiltinOp::Midpoint => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("{{ let __a: i64 = ({a}); let __b: i64 = ({b}); (__a & __b).wrapping_add((__a ^ __b) >> 1) }}")
        }
        BuiltinOp::DivEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_div_euclid({b}).expect(\"div_euclid trap\"))")
        }
        BuiltinOp::RemEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_rem_euclid({b}).expect(\"rem_euclid trap\"))")
        }
        BuiltinOp::PowI64 => {
            let base = emit_expr(&args[0], false, ctx);
            let exp = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __b: i64 = ({base}); let mut __e: i64 = ({exp}); assert!(__e >= 0, \"pow_i64 negative exponent\"); let mut __acc: i64 = 1; while __e > 0 {{ if (__e & 1) != 0 {{ __acc = __acc.checked_mul(__b).expect(\"pow_i64 overflow\"); }} __e >>= 1; if __e > 0 {{ __b = __b.checked_mul(__b).expect(\"pow_i64 overflow\"); }} }} __acc }}"
            )
        }
        BuiltinOp::IsPowerOfTwo => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); __x > 0 && (__x & (__x - 1)) == 0 }}")
        }
        BuiltinOp::Ilog2 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); assert!(__x > 0, \"ilog2 non-positive\"); 63i64 - (__x.leading_zeros() as i64) }}")
        }
        BuiltinOp::NextPowerOfTwo => {
            let x = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); assert!(__x <= (1i64 << 62), \"next_power_of_two overflow\"); if __x <= 1 {{ 1i64 }} else {{ 1i64 << (64u32 - ((__x - 1) as u64).leading_zeros()) }} }}"
            )
        }
        BuiltinOp::AbsDiff => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); __a.max(__b).checked_sub(__a.min(__b)).expect(\"abs_diff overflow\") }}"
            )
        }
        BuiltinOp::SwapBytes => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).swap_bytes())")
        }
        BuiltinOp::ReverseBits => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).reverse_bits())")
        }
        BuiltinOp::Isqrt => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); assert!(__x >= 0, \"isqrt negative\"); ((__x as u64).isqrt() as i64) }}")
        }
        BuiltinOp::SaturatingAbs => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).saturating_abs())")
        }
        BuiltinOp::SaturatingNeg => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).saturating_neg())")
        }
        BuiltinOp::LeadingOnes => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).leading_ones() as i64)")
        }
        BuiltinOp::TrailingOnes => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).trailing_ones() as i64)")
        }
        BuiltinOp::NextMultipleOf => {
            let a = emit_expr(&args[0], false, ctx);
            let m = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __m: i64 = ({m}); assert!(__a >= 0 && __m > 0, \"next_multiple_of domain\"); let __r = __a % __m; if __r == 0 {{ __a }} else {{ __a.checked_add(__m - __r).expect(\"next_multiple_of overflow\") }} }}"
            )
        }
        BuiltinOp::DivCeil => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); assert!(__b != 0 && !(__a == i64::MIN && __b == -1), \"div_ceil trap\"); let __q = __a / __b; let __r = __a % __b; if __r != 0 && (__r ^ __b) >= 0 {{ __q.checked_add(1).expect(\"div_ceil overflow\") }} else {{ __q }} }}"
            )
        }
        BuiltinOp::DivFloor => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); assert!(__b != 0 && !(__a == i64::MIN && __b == -1), \"div_floor trap\"); let __q = __a / __b; let __r = __a % __b; if __r != 0 && (__r ^ __b) < 0 {{ __q.checked_sub(1).expect(\"div_floor overflow\") }} else {{ __q }} }}"
            )
        }
        _ => unreachable!(),
    }
}

fn emit_i64_lit_pat(v: i64) -> String {
    if v == i64::MIN {
        "i64::MIN".to_string()
    } else {
        format!("{v}i64")
    }
}

fn collect_pattern_defs(pattern: &HirPattern, defs: &mut HashSet<SymbolId>) {
    match pattern {
        HirPattern::Some(inner) | HirPattern::Ok(inner) | HirPattern::Err(inner) => {
            collect_pattern_defs(inner, defs);
        }
        HirPattern::Bind(s) | HirPattern::EnumVariant { bind: Some(s), .. } => {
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
            Some(sid) => format!("NexEnum{}::V{variant_idx}(v{})", enum_id.0, sid.0),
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
}
