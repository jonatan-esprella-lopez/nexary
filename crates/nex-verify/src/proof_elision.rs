//! Sound proof-driven check elision certificate builder (`certify_mir_proofs`) and
//! 4-way differential soundness verifier (`verify_proof_elision_differential`) for Etapa 2.

use crate::{compute_modular_proofs, eval_wasm_unary_i64, Outcome};
use nex_cranelift::{compile_binary_i64_fn, compile_unary_i64_fn, CraneliftError};
use nex_mir::{
    evaluate, lower_and_check_with_fuel, MirProgram, ProofAnnotations, ProofElisionStats,
};
use nex_sema::{
    analyze, FnId, HirExpr, HirExprKind, HirFn, HirStmt, HirStmtKind, SymbolId, TypeId,
};
use nex_syntax::{parse, BinaryOp, Span, UnaryOp};
use nex_wasm::emit_wasm_bytes_for_fn;
use std::collections::{BTreeSet, HashSet};
use wasmi::{Engine, Linker, Module, Store};

/// Certifies mathematically proven overflow-free arithmetic, non-zero divisions, and in-bounds
/// `List<i64>` indexing sites across `mir`, attaching a sound [`ProofAnnotations`] certificate
/// to `mir.proofs`.
///
/// Backends (`nex-cranelift`, `nex-wasm`, `nex-codegen-rust --proven-fast`) consume `mir.proofs`
/// to elide redundant checks ONLY inside proven bodies while keeping `requires(...)` preconditions
/// and all unproven sites strictly checked.
#[inline(never)]
pub fn certify_mir_proofs(mir: &mut MirProgram) -> ProofElisionStats {
    let outcomes = compute_modular_proofs(mir);
    let mut proofs = ProofAnnotations::default();

    for func in &mir.hir.functions {
        if outcomes.get(&func.id).is_some_and(|o| o.overflow_free) {
            proofs.proven_overflow_free_fns.insert(func.id);
            let mut arith_spans = BTreeSet::new();
            let mut div_spans = BTreeSet::new();
            collect_body_arith_div_spans(&func.body, &mut arith_spans, &mut div_spans);
            proofs.stats.proven_overflow_free_fns += 1;
            proofs.stats.proven_arith_sites += arith_spans.len();
            proofs.stats.proven_div_sites += div_spans.len();
            if !arith_spans.is_empty() {
                proofs.proven_no_overflow_spans.insert(func.id, arith_spans);
            }
            if !div_spans.is_empty() {
                proofs.proven_non_zero_div_spans.insert(func.id, div_spans);
            }
        }

        let mut bounds_spans = BTreeSet::new();
        let active_facts: Vec<(SymbolId, SymbolId)> = Vec::new();
        collect_proven_list_bounds_stmts(&func.body, &active_facts, &mut bounds_spans);
        if !bounds_spans.is_empty() {
            proofs.stats.proven_bounds_sites += bounds_spans.len();
            proofs
                .proven_in_bounds_index_spans
                .insert(func.id, bounds_spans);
        }
    }

    let stats = proofs.stats;
    mir.proofs = proofs;
    stats
}

fn push_nonzero_span(set: &mut BTreeSet<(usize, usize)>, span: Span) {
    if span.end > span.start {
        set.insert((span.start, span.end));
    }
}

fn collect_body_arith_div_spans(
    stmts: &[HirStmt],
    arith: &mut BTreeSet<(usize, usize)>,
    div: &mut BTreeSet<(usize, usize)>,
) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::Assign { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => collect_expr_arith_div_spans(expr, arith, div),
            HirStmtKind::AssertEq { left, right } => {
                collect_expr_arith_div_spans(left, arith, div);
                collect_expr_arith_div_spans(right, arith, div);
            }
            HirStmtKind::IndexAssign { index, expr, .. } => {
                collect_expr_arith_div_spans(index, arith, div);
                collect_expr_arith_div_spans(expr, arith, div);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_expr_arith_div_spans(cond, arith, div);
                collect_body_arith_div_spans(then_stmts, arith, div);
                collect_body_arith_div_spans(else_stmts, arith, div);
            }
            HirStmtKind::While { cond, body, .. } => {
                // Note: invariants/decreases stay checked; body & condition are proven safe.
                collect_expr_arith_div_spans(cond, arith, div);
                collect_body_arith_div_spans(body, arith, div);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_expr_arith_div_spans(iter, arith, div);
                collect_body_arith_div_spans(body, arith, div);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_expr_arith_div_spans(start, arith, div);
                collect_expr_arith_div_spans(end, arith, div);
                collect_body_arith_div_spans(body, arith, div);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_expr_arith_div_spans(scrutinee, arith, div);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_expr_arith_div_spans(g, arith, div);
                    }
                    collect_body_arith_div_spans(&arm.body, arith, div);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                collect_body_arith_div_spans(body, arith, div);
            }
            HirStmtKind::Return(Some(e)) => collect_expr_arith_div_spans(e, arith, div),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_expr_arith_div_spans(
    expr: &HirExpr,
    arith: &mut BTreeSet<(usize, usize)>,
    div: &mut BTreeSet<(usize, usize)>,
) {
    match &expr.kind {
        HirExprKind::Unary { op, operand } => {
            if *op == UnaryOp::Neg && expr.ty.is_int() {
                push_nonzero_span(arith, expr.span);
            }
            collect_expr_arith_div_spans(operand, arith, div);
        }
        HirExprKind::Binary { op, left, right } => {
            if left.ty.is_int() {
                match op {
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                        push_nonzero_span(arith, expr.span);
                    }
                    BinaryOp::Div | BinaryOp::Rem => {
                        push_nonzero_span(div, expr.span);
                    }
                    _ => {}
                }
            }
            collect_expr_arith_div_spans(left, arith, div);
            collect_expr_arith_div_spans(right, arith, div);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_expr_arith_div_spans(a, arith, div);
            }
        }
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_expr_arith_div_spans(cond, arith, div);
            collect_expr_arith_div_spans(then_expr, arith, div);
            collect_expr_arith_div_spans(else_expr, arith, div);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_expr_arith_div_spans(scrutinee, arith, div);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_expr_arith_div_spans(g, arith, div);
                }
                collect_expr_arith_div_spans(&arm.body, arith, div);
            }
        }
        HirExprKind::Index { target, index } => {
            collect_expr_arith_div_spans(target, arith, div);
            collect_expr_arith_div_spans(index, arith, div);
        }
        HirExprKind::Some(inner)
        | HirExprKind::Ok(inner)
        | HirExprKind::Err(inner)
        | HirExprKind::Len(inner)
        | HirExprKind::ToString(inner)
        | HirExprKind::FieldAccess { target: inner, .. }
        | HirExprKind::Try(inner)
        | HirExprKind::Await(inner) => collect_expr_arith_div_spans(inner, arith, div),
        HirExprKind::StructInit { fields, .. } => {
            for (_, e) in fields {
                collect_expr_arith_div_spans(e, arith, div);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_expr_arith_div_spans(p, arith, div),
        _ => {}
    }
}

/// Collects all symbols whose binding or length may be mutated in `stmts` (via `Assign` or `InoutVar`).
/// Note: `IndexAssign` (`xs[i] = v`) preserves `len(xs)` and does NOT invalidate `0 <= i < len(xs)`.
fn collect_reassigned_symbols_stmts(stmts: &[HirStmt], out: &mut HashSet<SymbolId>) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Assign { symbol, expr } => {
                out.insert(*symbol);
                collect_inout_symbols_expr(expr, out);
            }
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => collect_inout_symbols_expr(expr, out),
            HirStmtKind::AssertEq { left, right } => {
                collect_inout_symbols_expr(left, out);
                collect_inout_symbols_expr(right, out);
            }
            HirStmtKind::IndexAssign { index, expr, .. } => {
                collect_inout_symbols_expr(index, out);
                collect_inout_symbols_expr(expr, out);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_inout_symbols_expr(cond, out);
                collect_reassigned_symbols_stmts(then_stmts, out);
                collect_reassigned_symbols_stmts(else_stmts, out);
            }
            HirStmtKind::While { cond, body, .. } => {
                collect_inout_symbols_expr(cond, out);
                collect_reassigned_symbols_stmts(body, out);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_inout_symbols_expr(iter, out);
                collect_reassigned_symbols_stmts(body, out);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_inout_symbols_expr(start, out);
                collect_inout_symbols_expr(end, out);
                collect_reassigned_symbols_stmts(body, out);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_inout_symbols_expr(scrutinee, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_inout_symbols_expr(g, out);
                    }
                    collect_reassigned_symbols_stmts(&arm.body, out);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                collect_reassigned_symbols_stmts(body, out);
            }
            HirStmtKind::Return(Some(e)) => collect_inout_symbols_expr(e, out),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_inout_symbols_expr(expr: &HirExpr, out: &mut HashSet<SymbolId>) {
    match &expr.kind {
        HirExprKind::InoutVar(sid) => {
            out.insert(*sid);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_inout_symbols_expr(a, out);
            }
        }
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        } => {
            collect_inout_symbols_expr(left, out);
            collect_inout_symbols_expr(right, out);
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        } => collect_inout_symbols_expr(operand, out),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_inout_symbols_expr(cond, out);
            collect_inout_symbols_expr(then_expr, out);
            collect_inout_symbols_expr(else_expr, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_inout_symbols_expr(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_inout_symbols_expr(g, out);
                }
                collect_inout_symbols_expr(&arm.body, out);
            }
        }
        _ => {}
    }
}

/// Extracts conjunctive guard facts `0 <= idx_sym && idx_sym < len(list_sym)` from a condition.
fn extract_in_bounds_facts(cond: &HirExpr) -> Vec<(SymbolId, SymbolId)> {
    let mut nonneg_vars: HashSet<SymbolId> = HashSet::new();
    let mut upper_pairs: Vec<(SymbolId, SymbolId)> = Vec::new();
    collect_conjuncts_for_bounds(cond, &mut nonneg_vars, &mut upper_pairs);
    upper_pairs
        .into_iter()
        .filter(|(_, idx)| nonneg_vars.contains(idx))
        .collect()
}

fn collect_conjuncts_for_bounds(
    expr: &HirExpr,
    nonneg_vars: &mut HashSet<SymbolId>,
    upper_pairs: &mut Vec<(SymbolId, SymbolId)>,
) {
    let HirExprKind::Binary { op, left, right } = &expr.kind else {
        return;
    };
    match op {
        BinaryOp::And => {
            collect_conjuncts_for_bounds(left, nonneg_vars, upper_pairs);
            collect_conjuncts_for_bounds(right, nonneg_vars, upper_pairs);
        }
        BinaryOp::Ge => {
            // idx >= 0
            if let (HirExprKind::Var(idx), HirExprKind::IntLit(0)) = (&left.kind, &right.kind) {
                nonneg_vars.insert(*idx);
            }
        }
        BinaryOp::Le => {
            // 0 <= idx
            if let (HirExprKind::IntLit(0), HirExprKind::Var(idx)) = (&left.kind, &right.kind) {
                nonneg_vars.insert(*idx);
            }
        }
        BinaryOp::Lt => {
            // idx < len(list)
            if let (HirExprKind::Var(idx), HirExprKind::Len(inner)) = (&left.kind, &right.kind) {
                if inner.ty == TypeId::ListI64 {
                    if let HirExprKind::Var(list_sym) = inner.kind {
                        upper_pairs.push((list_sym, *idx));
                    }
                }
            }
        }
        BinaryOp::Gt => {
            // len(list) > idx
            if let (HirExprKind::Len(inner), HirExprKind::Var(idx)) = (&left.kind, &right.kind) {
                if inner.ty == TypeId::ListI64 {
                    if let HirExprKind::Var(list_sym) = inner.kind {
                        upper_pairs.push((list_sym, *idx));
                    }
                }
            }
        }
        _ => {}
    }
}

fn collect_proven_list_bounds_stmts(
    stmts: &[HirStmt],
    active: &[(SymbolId, SymbolId)],
    out: &mut BTreeSet<(usize, usize)>,
) {
    let mut live: Vec<(SymbolId, SymbolId)> = active.to_vec();
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => {
                collect_proven_list_bounds_expr(expr, &live, out);
                let mut mutated = HashSet::new();
                collect_inout_symbols_expr(expr, &mut mutated);
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
            }
            HirStmtKind::Assign { symbol, expr } => {
                collect_proven_list_bounds_expr(expr, &live, out);
                let mut mutated = HashSet::new();
                mutated.insert(*symbol);
                collect_inout_symbols_expr(expr, &mut mutated);
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
            }
            HirStmtKind::AssertEq { left, right } => {
                collect_proven_list_bounds_expr(left, &live, out);
                collect_proven_list_bounds_expr(right, &live, out);
            }
            HirStmtKind::IndexAssign {
                symbol,
                target_ty,
                index,
                expr,
            } => {
                collect_proven_list_bounds_expr(index, &live, out);
                collect_proven_list_bounds_expr(expr, &live, out);
                if *target_ty == TypeId::ListI64 {
                    if let HirExprKind::Var(idx_sym) = index.kind {
                        if live.contains(&(*symbol, idx_sym)) {
                            push_nonzero_span(out, stmt.span);
                        }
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
                collect_proven_list_bounds_expr(start, &live, out);
                collect_proven_list_bounds_expr(end, &live, out);
                let mut mutated = HashSet::new();
                collect_reassigned_symbols_stmts(body, &mut mutated);
                let mut inner_live: Vec<(SymbolId, SymbolId)> = live
                    .iter()
                    .copied()
                    .filter(|(l, i)| !mutated.contains(l) && !mutated.contains(i))
                    .collect();
                // Sound rule: `for var in 0..len(list)` where neither `list` nor `var` is reassigned in body
                if !*inclusive && matches!(start.kind, HirExprKind::IntLit(0)) {
                    if let HirExprKind::Len(inner) = &end.kind {
                        if inner.ty == TypeId::ListI64 {
                            if let HirExprKind::Var(list_sym) = inner.kind {
                                if !mutated.contains(&list_sym) && !mutated.contains(var) {
                                    inner_live.push((list_sym, *var));
                                }
                            }
                        }
                    }
                }
                collect_proven_list_bounds_stmts(body, &inner_live, out);
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_proven_list_bounds_expr(cond, &live, out);
                let mut mutated_then = HashSet::new();
                collect_reassigned_symbols_stmts(then_stmts, &mut mutated_then);
                let mut then_live = live.clone();
                for (l, i) in extract_in_bounds_facts(cond) {
                    if !mutated_then.contains(&l) && !mutated_then.contains(&i) {
                        then_live.push((l, i));
                    }
                }
                collect_proven_list_bounds_stmts(then_stmts, &then_live, out);
                collect_proven_list_bounds_stmts(else_stmts, &live, out);
                let mut mutated_else = HashSet::new();
                collect_reassigned_symbols_stmts(else_stmts, &mut mutated_else);
                live.retain(|(l, i)| {
                    !mutated_then.contains(l)
                        && !mutated_then.contains(i)
                        && !mutated_else.contains(l)
                        && !mutated_else.contains(i)
                });
            }
            HirStmtKind::While { cond, body, .. } => {
                let mut mutated = HashSet::new();
                collect_reassigned_symbols_stmts(body, &mut mutated);
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
                collect_proven_list_bounds_expr(cond, &live, out);
                collect_proven_list_bounds_stmts(body, &live, out);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_proven_list_bounds_expr(iter, &live, out);
                let mut mutated = HashSet::new();
                collect_reassigned_symbols_stmts(body, &mut mutated);
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
                collect_proven_list_bounds_stmts(body, &live, out);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_proven_list_bounds_expr(scrutinee, &live, out);
                let mut mutated = HashSet::new();
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_proven_list_bounds_expr(g, &live, out);
                    }
                    collect_proven_list_bounds_stmts(&arm.body, &live, out);
                    collect_reassigned_symbols_stmts(&arm.body, &mut mutated);
                }
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                let mut mutated = HashSet::new();
                collect_reassigned_symbols_stmts(body, &mut mutated);
                collect_proven_list_bounds_stmts(body, &live, out);
                live.retain(|(l, i)| !mutated.contains(l) && !mutated.contains(i));
            }
            HirStmtKind::Return(Some(e)) => collect_proven_list_bounds_expr(e, &live, out),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_proven_list_bounds_expr(
    expr: &HirExpr,
    live: &[(SymbolId, SymbolId)],
    out: &mut BTreeSet<(usize, usize)>,
) {
    match &expr.kind {
        HirExprKind::Index { target, index } => {
            collect_proven_list_bounds_expr(target, live, out);
            collect_proven_list_bounds_expr(index, live, out);
            if target.ty == TypeId::ListI64 {
                if let (HirExprKind::Var(list_sym), HirExprKind::Var(idx_sym)) =
                    (&target.kind, &index.kind)
                {
                    if live.contains(&(*list_sym, *idx_sym)) {
                        push_nonzero_span(out, expr.span);
                    }
                }
            }
        }
        HirExprKind::Binary { left, right, .. } => {
            collect_proven_list_bounds_expr(left, live, out);
            collect_proven_list_bounds_expr(right, live, out);
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        } => collect_proven_list_bounds_expr(operand, live, out),
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_proven_list_bounds_expr(a, live, out);
            }
        }
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_proven_list_bounds_expr(cond, live, out);
            let mut then_live = live.to_vec();
            then_live.extend(extract_in_bounds_facts(cond));
            collect_proven_list_bounds_expr(then_expr, &then_live, out);
            collect_proven_list_bounds_expr(else_expr, live, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_proven_list_bounds_expr(scrutinee, live, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_proven_list_bounds_expr(g, live, out);
                }
                collect_proven_list_bounds_expr(&arm.body, live, out);
            }
        }
        _ => {}
    }
}

fn eval_wasm_binary_i64(bytes: &[u8], fn_name: &str, a: i64, b: i64) -> Result<Outcome, String> {
    let engine = Engine::default();
    let module = Module::new(&engine, bytes).map_err(|e| e.to_string())?;
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| e.to_string())?;
    let func = instance
        .get_typed_func::<(i64, i64), i64>(&store, fn_name)
        .map_err(|e| e.to_string())?;
    match func.call(&mut store, (a, b)) {
        Ok(v) => Ok(Outcome::Ok(v)),
        Err(_) => Ok(Outcome::Trap),
    }
}

/// Verifies soundness, 4-way differential equivalence (`MIR checked == Cranelift checked ==
/// Cranelift elided == Wasm checked == Wasm elided`), Wasm bytecode shrinkage, and negative
/// soundness (unproven ops are NEVER elided and STILL trap) across 5 proof-elision suites.
#[inline(never)]
pub fn verify_proof_elision_differential() -> Result<usize, String> {
    struct UnaryCase {
        name: &'static str,
        src: &'static str,
        args: &'static [i64],
        expect_elided: bool,
        expect_wasm_smaller: bool,
        expect_trap_arg: Option<i64>,
    }

    const UNARY_CASES: [UnaryCase; 4] = [
        UnaryCase {
            name: "sum_squares_proven_loop_and_requires_trap",
            src: r#"
fn kernel(n: i64) -> i64
    requires(n >= 0 && n <= 1000)
    ensures(result >= 0)
{
    let mut acc: i64 = 0;
    for i in 1..=n {
        acc = acc + i * i;
    }
    return acc;
}
"#,
            args: &[0, 1, 10, 100, 1000, -1, 1001],
            expect_elided: true,
            expect_wasm_smaller: true,
            expect_trap_arg: Some(-1),
        },
        UnaryCase {
            name: "while_invariant_and_proven_nonzero_div_rem",
            src: r#"
fn kernel(n: i64) -> i64
    requires(n >= 1 && n <= 500)
    ensures(result >= 0)
{
    let mut i: i64 = 0;
    let mut acc: i64 = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i * 500)
        decreases(n - i)
    {
        acc = acc + i;
        i = i + 1;
    }
    return (acc / n) + (acc % n);
}
"#,
            args: &[1, 5, 50, 500, 0, 501],
            expect_elided: true,
            expect_wasm_smaller: true,
            expect_trap_arg: Some(0),
        },
        UnaryCase {
            name: "exact_width_u8_u16_u32_proven_elision",
            src: r#"
fn kernel(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 500)
{
    let a: u8 = to_u8(x);
    let b: u8 = to_u8(50);
    let s: u8 = a + b;
    let d: u8 = s - to_u8(10);
    let w: u16 = to_u16(d) * to_u16(2);
    return to_i64(w);
}
"#,
            args: &[0, 25, 100, -5, 101],
            expect_elided: true,
            expect_wasm_smaller: true,
            expect_trap_arg: Some(101),
        },
        UnaryCase {
            name: "list_bounds_elision_for_and_guarded_if_with_oob_trap",
            src: r#"
fn kernel(probe: i64) -> i64 {
    let mut xs: List<i64> = [10, 20, 30, 40];
    let mut total: i64 = 0;
    for i in 0..len(xs) {
        xs[i] = xs[i] + 5;
        total = total + xs[i];
    }
    if probe >= 0 && probe < len(xs) {
        total = total + xs[probe];
        return total;
    }
    // Unguarded OOB access when probe < 0 or probe >= 4 MUST still trap!
    return xs[probe];
}
"#,
            args: &[0, 2, 3, -1, 4],
            expect_elided: true,
            expect_wasm_smaller: false,
            expect_trap_arg: Some(-1),
        },
    ];

    for (idx, case) in UNARY_CASES.iter().enumerate() {
        let first_arg = case.args[0];
        let base_src = format!("{}\nprint(kernel({first_arg}));\n", case.src);
        let ast = parse(&base_src).map_err(|d| format!("elision case {idx} parse: {d}"))?;
        let hir = analyze(&ast).map_err(|d| format!("elision case {idx} sema: {d}"))?;
        let mir_checked = lower_and_check_with_fuel(&hir, 256)
            .map_err(|d| format!("elision case {idx} mir: {d}"))?;
        let mut mir_elided = mir_checked.clone();
        let stats = certify_mir_proofs(&mut mir_elided);

        let clif_checked = compile_unary_i64_fn(&mir_checked, "kernel")
            .map_err(|e| format!("elision case {idx} clif checked: {e}"))?;
        let clif_elided = compile_unary_i64_fn(&mir_elided, "kernel")
            .map_err(|e| format!("elision case {idx} clif elided: {e}"))?;
        let wasm_checked = emit_wasm_bytes_for_fn(&mir_checked, "kernel")
            .map_err(|e| format!("elision case {idx} wasm checked: {e}"))?;
        let wasm_elided = emit_wasm_bytes_for_fn(&mir_elided, "kernel")
            .map_err(|e| format!("elision case {idx} wasm elided: {e}"))?;

        if case.expect_elided && (clif_elided.elided_checks == 0 || wasm_elided.elided_checks == 0)
        {
            return Err(format!(
                "elision case {idx} ({}) expected >0 elided checks, got clif={}, wasm={}, stats={stats:?}",
                case.name, clif_elided.elided_checks, wasm_elided.elided_checks
            ));
        }
        if case.expect_wasm_smaller && wasm_elided.bytes.len() >= wasm_checked.bytes.len() {
            return Err(format!(
                "elision case {idx} ({}) expected smaller Wasm binary: elided={} >= checked={}",
                case.name,
                wasm_elided.bytes.len(),
                wasm_checked.bytes.len()
            ));
        }

        let mut saw_trap = false;
        for &arg in case.args {
            let src = format!("{}\nprint(kernel({arg}));\n", case.src);
            let a = parse(&src).map_err(|d| format!("elision case {idx} parse: {d}"))?;
            let h = analyze(&a).map_err(|d| format!("elision case {idx} sema: {d}"))?;
            let m = lower_and_check_with_fuel(&h, 256)
                .map_err(|d| format!("elision case {idx} mir: {d}"))?;
            let out_mir = match evaluate(&m) {
                Ok(lines) => Outcome::Ok(
                    lines
                        .first()
                        .and_then(|s| s.parse().ok())
                        .ok_or_else(|| format!("elision case {idx}: non-i64 output"))?,
                ),
                Err(_) => Outcome::Trap,
            };
            let out_cc = match clif_checked.call(arg) {
                Ok(v) => Outcome::Ok(v),
                Err(CraneliftError::RuntimeOverflow | CraneliftError::RuntimeDivByZero) => {
                    Outcome::Trap
                }
                Err(e) => return Err(format!("elision case {idx} clif checked err: {e}")),
            };
            let out_ce = match clif_elided.call(arg) {
                Ok(v) => Outcome::Ok(v),
                Err(CraneliftError::RuntimeOverflow | CraneliftError::RuntimeDivByZero) => {
                    Outcome::Trap
                }
                Err(e) => return Err(format!("elision case {idx} clif elided err: {e}")),
            };
            let out_wc = eval_wasm_unary_i64(&wasm_checked.bytes, "kernel", arg)?;
            let out_we = eval_wasm_unary_i64(&wasm_elided.bytes, "kernel", arg)?;
            if out_mir != out_cc || out_mir != out_ce || out_mir != out_wc || out_mir != out_we {
                return Err(format!(
                    "proof-elision 5-way mismatch on {} (arg={arg}): mir={out_mir:?}, cc={out_cc:?}, ce={out_ce:?}, wc={out_wc:?}, we={out_we:?}",
                    case.name
                ));
            }
            if case.expect_trap_arg == Some(arg) {
                if out_mir != Outcome::Trap {
                    return Err(format!(
                        "elision case {} (arg={arg}) expected Trap, got {out_mir:?}",
                        case.name
                    ));
                }
                saw_trap = true;
            }
        }
        if case.expect_trap_arg.is_some() && !saw_trap {
            return Err(format!(
                "elision case {} expected trap arg not tested",
                case.name
            ));
        }
    }

    // Suite 5: Negative soundness test — unproven arithmetic/div MUST NEVER be elided and MUST trap!
    let neg_src = r#"
fn risky_add(a: i64, b: i64) -> i64 {
    return a + b;
}

fn risky_div(a: i64, b: i64) -> i64 {
    return a / b;
}
"#;
    let ast = parse(neg_src).map_err(|d| format!("neg elision parse: {d}"))?;
    let hir = analyze(&ast).map_err(|d| format!("neg elision sema: {d}"))?;
    let mut mir = lower_and_check_with_fuel(&hir, 256).map_err(|d| format!("neg mir: {d}"))?;
    let neg_stats = certify_mir_proofs(&mut mir);
    if neg_stats.proven_overflow_free_fns != 0
        || neg_stats.proven_arith_sites != 0
        || neg_stats.proven_div_sites != 0
    {
        return Err(format!(
            "unproven functions MUST NOT be certified: {neg_stats:?}"
        ));
    }
    let clif_add =
        compile_binary_i64_fn(&mir, "risky_add").map_err(|e| format!("neg clif_add: {e}"))?;
    let clif_div =
        compile_binary_i64_fn(&mir, "risky_div").map_err(|e| format!("neg clif_div: {e}"))?;
    if clif_add.elided_checks != 0 || clif_div.elided_checks != 0 {
        return Err("unproven functions MUST have 0 Cranelift elided checks".to_string());
    }
    if clif_add.call(i64::MAX, 1) != Err(CraneliftError::RuntimeOverflow) {
        return Err("risky_add(MAX, 1) MUST still trap in Cranelift".to_string());
    }
    if clif_div.call(10, 0) != Err(CraneliftError::RuntimeDivByZero) {
        return Err("risky_div(10, 0) MUST still trap in Cranelift".to_string());
    }
    let wasm_add =
        emit_wasm_bytes_for_fn(&mir, "risky_add").map_err(|e| format!("neg wasm_add: {e}"))?;
    let wasm_div =
        emit_wasm_bytes_for_fn(&mir, "risky_div").map_err(|e| format!("neg wasm_div: {e}"))?;
    if wasm_add.elided_checks != 0 || wasm_div.elided_checks != 0 {
        return Err("unproven functions MUST have 0 Wasm elided checks".to_string());
    }
    if eval_wasm_binary_i64(&wasm_add.bytes, "risky_add", i64::MAX, 1)? != Outcome::Trap {
        return Err("risky_add(MAX, 1) MUST still trap in Wasm".to_string());
    }
    if eval_wasm_binary_i64(&wasm_div.bytes, "risky_div", 10, 0)? != Outcome::Trap {
        return Err("risky_div(10, 0) MUST still trap in Wasm".to_string());
    }

    Ok(UNARY_CASES.len() + 1)
}

#[allow(dead_code)]
fn _keep_hir_fn_import(_: &HirFn, _: FnId) {}
