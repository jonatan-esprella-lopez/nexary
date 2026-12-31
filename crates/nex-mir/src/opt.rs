#![forbid(unsafe_code)]

//! Fuel-bounded, trap-preserving algebraic optimizer for MIR/HIR (`arquitectura/02_compilador.md`, NX-028/E06).
//! Every rewrite preserves exact overflow traps, division-by-zero traps, and observable effects.

use nex_sema::{
    BuiltinOp, HirExpr, HirExprKind, HirMatchExprArm, HirPattern, HirProgram, HirStmt, HirStmtKind,
    TypeId,
};
use nex_syntax::{BinaryOp, UnaryOp};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptStats {
    pub rewrites_applied: usize,
    pub dead_branches_eliminated: usize,
    pub fuel_remaining: usize,
}

/// Runs fuel-bounded constant folding, algebraic identities, and dead-branch elimination.
pub fn optimize_hir(hir: &mut HirProgram, fuel: usize) -> OptStats {
    let mut ctx = OptCtx {
        rewrites: 0,
        dead_branches: 0,
        fuel,
    };
    for f in &mut hir.functions {
        for req in &mut f.requires {
            ctx.opt_expr(req);
        }
        for ens in &mut f.ensures {
            ctx.opt_expr(ens);
        }
        ctx.opt_stmts(&mut f.body);
    }
    for t in &mut hir.tests {
        ctx.opt_stmts(&mut t.body);
    }
    for p in &mut hir.properties {
        ctx.opt_stmts(&mut p.body);
    }
    ctx.opt_stmts(&mut hir.main_stmts);
    OptStats {
        rewrites_applied: ctx.rewrites,
        dead_branches_eliminated: ctx.dead_branches,
        fuel_remaining: ctx.fuel,
    }
}

/// Returns true ONLY if evaluating `expr` cannot trap (no overflow, div-by-zero, or function calls)
/// and has no observable side effects.
fn is_trap_free_pure(expr: &HirExpr) -> bool {
    matches!(
        expr.kind,
        HirExprKind::IntLit(_)
            | HirExprKind::UIntLit(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::Float32Lit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::StringLit(_)
            | HirExprKind::Var(_)
    )
}

struct OptCtx {
    rewrites: usize,
    dead_branches: usize,
    fuel: usize,
}

impl OptCtx {
    fn consume_fuel(&mut self) -> bool {
        if self.fuel == 0 {
            return false;
        }
        self.fuel -= 1;
        self.rewrites += 1;
        true
    }

    fn opt_stmts(&mut self, stmts: &mut Vec<HirStmt>) {
        let mut out = Vec::with_capacity(stmts.len());
        let mut terminated = false;
        for mut stmt in std::mem::take(stmts) {
            if terminated {
                if self.consume_fuel() {
                    self.dead_branches += 1;
                    continue;
                }
                out.push(stmt);
                continue;
            }
            match &mut stmt.kind {
                HirStmtKind::Let { expr, .. }
                | HirStmtKind::Assign { expr, .. }
                | HirStmtKind::Print(expr)
                | HirStmtKind::Assert(expr)
                | HirStmtKind::Expr(expr) => {
                    self.opt_expr(expr);
                    out.push(stmt);
                }
                HirStmtKind::AssertEq { left, right } => {
                    self.opt_expr(left);
                    self.opt_expr(right);
                    out.push(stmt);
                }
                HirStmtKind::IndexAssign { index, expr, .. } => {
                    self.opt_expr(index);
                    self.opt_expr(expr);
                    out.push(stmt);
                }
                HirStmtKind::FieldAssign { expr, .. } => {
                    self.opt_expr(expr);
                    out.push(stmt);
                }
                HirStmtKind::For { iter, body, .. } => {
                    self.opt_expr(iter);
                    self.opt_stmts(body);
                    out.push(stmt);
                }
                HirStmtKind::ForRange {
                    start, end, body, ..
                } => {
                    self.opt_expr(start);
                    self.opt_expr(end);
                    self.opt_stmts(body);
                    out.push(stmt);
                }
                HirStmtKind::Return(Some(e)) => {
                    self.opt_expr(e);
                    out.push(stmt);
                    terminated = true;
                }
                HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {
                    out.push(stmt);
                    terminated = true;
                }
                HirStmtKind::While {
                    cond,
                    invariants,
                    decreases,
                    body,
                } => {
                    self.opt_expr(cond);
                    for inv in invariants.iter_mut() {
                        self.opt_expr(inv);
                    }
                    if let Some(dec) = decreases.as_mut() {
                        self.opt_expr(dec);
                    }
                    self.opt_stmts(body);
                    if invariants.is_empty()
                        && decreases.is_none()
                        && matches!(cond.kind, HirExprKind::BoolLit(false))
                        && self.consume_fuel()
                    {
                        self.dead_branches += 1;
                    } else {
                        out.push(stmt);
                    }
                }
                HirStmtKind::Match { scrutinee, arms } => {
                    self.opt_expr(scrutinee);
                    for arm in arms {
                        if let Some(g) = &mut arm.guard {
                            self.opt_expr(g);
                        }
                        self.opt_stmts(&mut arm.body);
                    }
                    out.push(stmt);
                }
                HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                    self.opt_stmts(body);
                    out.push(stmt);
                }
                HirStmtKind::If {
                    cond,
                    then_stmts,
                    else_stmts,
                } => {
                    self.opt_expr(cond);
                    self.opt_stmts(then_stmts);
                    self.opt_stmts(else_stmts);
                    match cond.kind {
                        HirExprKind::BoolLit(true) if self.consume_fuel() => {
                            self.dead_branches += 1;
                            if ends_with_block_terminator(then_stmts) {
                                terminated = true;
                            }
                            out.extend(std::mem::take(then_stmts));
                        }
                        HirExprKind::BoolLit(false) if self.consume_fuel() => {
                            self.dead_branches += 1;
                            if ends_with_block_terminator(else_stmts) {
                                terminated = true;
                            }
                            out.extend(std::mem::take(else_stmts));
                        }
                        _ => out.push(stmt),
                    }
                }
            }
        }
        *stmts = out;
    }

    fn opt_expr(&mut self, expr: &mut HirExpr) {
        if self.fuel == 0 {
            return;
        }

        // First recursively optimize children
        match &mut expr.kind {
            HirExprKind::Unary { operand, .. } => self.opt_expr(operand),
            HirExprKind::Binary { left, right, .. } => {
                self.opt_expr(left);
                self.opt_expr(right);
            }
            HirExprKind::Call { args, .. } | HirExprKind::Builtin { args, .. } => {
                for a in args {
                    self.opt_expr(a);
                }
            }
            HirExprKind::ListMap { list, body, .. }
            | HirExprKind::ListFilter { list, body, .. }
            | HirExprKind::ListAny { list, body, .. }
            | HirExprKind::ListAll { list, body, .. }
            | HirExprKind::ListFind { list, body, .. } => {
                self.opt_expr(list);
                self.opt_expr(body);
            }
            HirExprKind::ListFold {
                list, init, body, ..
            } => {
                self.opt_expr(list);
                self.opt_expr(init);
                self.opt_expr(body);
            }
            HirExprKind::EnumVariant {
                payload: Some(p), ..
            } => {
                self.opt_expr(p);
            }
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                self.opt_expr(cond);
                self.opt_expr(then_expr);
                self.opt_expr(else_expr);
                if let HirExprKind::BoolLit(b) = cond.kind {
                    if self.consume_fuel() {
                        let chosen = if b {
                            then_expr.as_ref().clone()
                        } else {
                            else_expr.as_ref().clone()
                        };
                        *expr = chosen;
                    }
                }
            }
            HirExprKind::MatchExpr { scrutinee, arms } => {
                self.opt_expr(scrutinee);
                for arm in arms.iter_mut() {
                    if let Some(g) = &mut arm.guard {
                        self.opt_expr(g);
                    }
                    self.opt_expr(&mut arm.body);
                }
                if let Some(chosen) =
                    fold_const_match_expr(scrutinee, arms).filter(|_| self.consume_fuel())
                {
                    *expr = chosen;
                }
            }
            HirExprKind::Some(inner)
            | HirExprKind::Ok(inner)
            | HirExprKind::Err(inner)
            | HirExprKind::Len(inner)
            | HirExprKind::ToString(inner)
            | HirExprKind::DbGet(inner)
            | HirExprKind::HttpStatus(inner)
            | HirExprKind::Try(inner)
            | HirExprKind::Await(inner) => {
                self.opt_expr(inner);
            }
            HirExprKind::DbPut { key, value } => {
                self.opt_expr(key);
                self.opt_expr(value);
            }
            HirExprKind::ListLit(elems) => {
                for el in elems {
                    self.opt_expr(el);
                }
            }
            HirExprKind::MapLit(entries) => {
                for (k, v) in entries {
                    self.opt_expr(k);
                    self.opt_expr(v);
                }
            }
            HirExprKind::Index { target, index } => {
                self.opt_expr(target);
                self.opt_expr(index);
            }
            HirExprKind::StructInit { fields, .. } => {
                for (_, fexpr) in fields {
                    self.opt_expr(fexpr);
                }
            }
            HirExprKind::FieldAccess { target, .. } => {
                self.opt_expr(target);
            }
            _ => {}
        }

        if let Some(new_kind) = try_rewrite_expr(expr) {
            if self.consume_fuel() {
                expr.kind = new_kind;
            }
        }
    }
}

#[inline(never)]
fn try_rewrite_expr(expr: &HirExpr) -> Option<HirExprKind> {
    match &expr.kind {
        HirExprKind::ToString(inner) => match &inner.kind {
            HirExprKind::IntLit(v) => Some(HirExprKind::StringLit(v.to_string())),
            HirExprKind::UIntLit(v) => Some(HirExprKind::StringLit(v.to_string())),
            HirExprKind::BoolLit(b) => Some(HirExprKind::StringLit(b.to_string())),
            HirExprKind::StringLit(s) => Some(HirExprKind::StringLit(s.clone())),
            _ => None,
        },
        HirExprKind::Unary { op, operand } => match (op, &operand.kind) {
            (UnaryOp::Neg, HirExprKind::IntLit(v)) if operand.ty == TypeId::I64 => {
                v.checked_neg().map(HirExprKind::IntLit)
            }
            (UnaryOp::Neg, HirExprKind::FloatLit(bits)) => {
                let res = -f64::from_bits(*bits);
                res.is_finite()
                    .then_some(HirExprKind::FloatLit(res.to_bits()))
            }
            (UnaryOp::Not, HirExprKind::BoolLit(b)) => Some(HirExprKind::BoolLit(!b)),
            // !!b -> b
            (
                UnaryOp::Not,
                HirExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: inner,
                },
            ) => Some(inner.kind.clone()),
            _ => None,
        },
        HirExprKind::Binary { op, left, right } => match (op, &left.kind, &right.kind) {
            // Constant folding (overflow & div-by-zero safe)
            (BinaryOp::Add, HirExprKind::StringLit(a), HirExprKind::StringLit(b)) => {
                Some(HirExprKind::StringLit(format!("{a}{b}")))
            }
            (BinaryOp::Add, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                a.checked_add(*b).map(HirExprKind::IntLit)
            }
            (BinaryOp::Sub, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                a.checked_sub(*b).map(HirExprKind::IntLit)
            }
            (BinaryOp::Mul, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                a.checked_mul(*b).map(HirExprKind::IntLit)
            }
            (BinaryOp::Div, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 && *b != 0 =>
            {
                a.checked_div(*b).map(HirExprKind::IntLit)
            }
            (BinaryOp::Rem, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 && *b != 0 =>
            {
                a.checked_rem(*b).map(HirExprKind::IntLit)
            }
            (BinaryOp::Eq, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                Some(HirExprKind::BoolLit(a == b))
            }
            (BinaryOp::Ne, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                Some(HirExprKind::BoolLit(a != b))
            }
            (BinaryOp::Lt, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                Some(HirExprKind::BoolLit(a < b))
            }
            (BinaryOp::Le, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                Some(HirExprKind::BoolLit(a <= b))
            }
            (BinaryOp::Gt, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                Some(HirExprKind::BoolLit(a > b))
            }
            (BinaryOp::Ge, HirExprKind::IntLit(a), HirExprKind::IntLit(b))
                if left.ty == TypeId::I64 && right.ty == TypeId::I64 =>
            {
                Some(HirExprKind::BoolLit(a >= b))
            }
            // IEEE-754 exact finite constant folding (never fast-math, no reassociation)
            (BinaryOp::Add, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => {
                let r = f64::from_bits(*a) + f64::from_bits(*b);
                r.is_finite().then_some(HirExprKind::FloatLit(r.to_bits()))
            }
            (BinaryOp::Sub, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => {
                let r = f64::from_bits(*a) - f64::from_bits(*b);
                r.is_finite().then_some(HirExprKind::FloatLit(r.to_bits()))
            }
            (BinaryOp::Mul, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => {
                let r = f64::from_bits(*a) * f64::from_bits(*b);
                r.is_finite().then_some(HirExprKind::FloatLit(r.to_bits()))
            }
            (BinaryOp::Div, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => {
                let r = f64::from_bits(*a) / f64::from_bits(*b);
                r.is_finite().then_some(HirExprKind::FloatLit(r.to_bits()))
            }
            (BinaryOp::Eq, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => Some(
                HirExprKind::BoolLit(f64::from_bits(*a) == f64::from_bits(*b)),
            ),
            (BinaryOp::Ne, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => Some(
                HirExprKind::BoolLit(f64::from_bits(*a) != f64::from_bits(*b)),
            ),
            (BinaryOp::Lt, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => Some(
                HirExprKind::BoolLit(f64::from_bits(*a) < f64::from_bits(*b)),
            ),
            (BinaryOp::Le, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => Some(
                HirExprKind::BoolLit(f64::from_bits(*a) <= f64::from_bits(*b)),
            ),
            (BinaryOp::Gt, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => Some(
                HirExprKind::BoolLit(f64::from_bits(*a) > f64::from_bits(*b)),
            ),
            (BinaryOp::Ge, HirExprKind::FloatLit(a), HirExprKind::FloatLit(b)) => Some(
                HirExprKind::BoolLit(f64::from_bits(*a) >= f64::from_bits(*b)),
            ),
            (BinaryOp::And, HirExprKind::BoolLit(a), HirExprKind::BoolLit(b)) => {
                Some(HirExprKind::BoolLit(*a && *b))
            }
            (BinaryOp::Or, HirExprKind::BoolLit(a), HirExprKind::BoolLit(b)) => {
                Some(HirExprKind::BoolLit(*a || *b))
            }

            // Exact i64 algebraic identities (preserve MIN/MAX behavior)
            (BinaryOp::Add, _, HirExprKind::IntLit(0))
            | (BinaryOp::Sub, _, HirExprKind::IntLit(0))
            | (BinaryOp::Mul, _, HirExprKind::IntLit(1))
            | (BinaryOp::Div, _, HirExprKind::IntLit(1))
                if expr.ty == TypeId::I64 =>
            {
                Some(left.kind.clone())
            }
            (BinaryOp::Add, HirExprKind::IntLit(0), _)
            | (BinaryOp::Mul, HirExprKind::IntLit(1), _)
                if expr.ty == TypeId::I64 =>
            {
                Some(right.kind.clone())
            }

            // x * 0 -> 0 ONLY when x is provably trap-free and pure!
            (BinaryOp::Mul, _, HirExprKind::IntLit(0))
                if expr.ty == TypeId::I64 && is_trap_free_pure(left) =>
            {
                Some(HirExprKind::IntLit(0))
            }
            (BinaryOp::Mul, HirExprKind::IntLit(0), _)
                if expr.ty == TypeId::I64 && is_trap_free_pure(right) =>
            {
                Some(HirExprKind::IntLit(0))
            }

            // Boolean short-circuit identities
            (BinaryOp::And, HirExprKind::BoolLit(true), _) => Some(right.kind.clone()),
            (BinaryOp::And, HirExprKind::BoolLit(false), _) => Some(HirExprKind::BoolLit(false)),
            (BinaryOp::Or, HirExprKind::BoolLit(false), _) => Some(right.kind.clone()),
            (BinaryOp::Or, HirExprKind::BoolLit(true), _) => Some(HirExprKind::BoolLit(true)),

            // Reflexive identities (never f64 Eq/Ne because NaN != NaN)
            (BinaryOp::Sub, HirExprKind::Var(sa), HirExprKind::Var(sb))
                if sa == sb && left.ty == TypeId::I64 =>
            {
                Some(HirExprKind::IntLit(0))
            }
            (BinaryOp::Eq, HirExprKind::Var(sa), HirExprKind::Var(sb))
                if sa == sb && matches!(left.ty, TypeId::I64 | TypeId::Bool | TypeId::String) =>
            {
                Some(HirExprKind::BoolLit(true))
            }
            (BinaryOp::Ne, HirExprKind::Var(sa), HirExprKind::Var(sb))
                if sa == sb && matches!(left.ty, TypeId::I64 | TypeId::Bool | TypeId::String) =>
            {
                Some(HirExprKind::BoolLit(false))
            }
            _ => None,
        },
        HirExprKind::Builtin { op, args } => {
            fold_pure_builtin(*op, args).or_else(|| fold_builtin_identity(*op, args))
        }
        _ => None,
    }
}

fn ends_with_block_terminator(stmts: &[HirStmt]) -> bool {
    matches!(
        stmts.last().map(|s| &s.kind),
        Some(HirStmtKind::Return(_) | HirStmtKind::Break | HirStmtKind::Continue)
    )
}

#[inline(never)]
fn match_const_int(pat: &HirPattern, v: i64) -> Option<bool> {
    match pat {
        HirPattern::Int(k) => Some(v == *k),
        HirPattern::IntRange(lo, hi) => Some((*lo..=*hi).contains(&v)),
        HirPattern::Wildcard => Some(true),
        HirPattern::Or(alts) => {
            let mut matched = false;
            for alt in alts {
                match match_const_int(alt, v) {
                    Some(true) => matched = true,
                    Some(false) => {}
                    None => return None,
                }
            }
            Some(matched)
        }
        _ => None,
    }
}

#[inline(never)]
fn match_const_bool(pat: &HirPattern, b: bool) -> Option<bool> {
    match pat {
        HirPattern::Bool(kb) => Some(b == *kb),
        HirPattern::Wildcard => Some(true),
        HirPattern::Or(alts) => {
            let mut matched = false;
            for alt in alts {
                match match_const_bool(alt, b) {
                    Some(true) => matched = true,
                    Some(false) => {}
                    None => return None,
                }
            }
            Some(matched)
        }
        _ => None,
    }
}

#[inline(never)]
fn fold_const_match_expr(scrutinee: &HirExpr, arms: &[HirMatchExprArm]) -> Option<HirExpr> {
    if !arms.iter().all(|a| a.guard.is_none()) {
        return None;
    }
    let key = match scrutinee.kind {
        HirExprKind::IntLit(v) => Ok(v),
        HirExprKind::BoolLit(b) => Err(b),
        _ => return None,
    };
    for arm in arms {
        let matched = match key {
            Ok(v) => match_const_int(&arm.pattern, v)?,
            Err(b) => match_const_bool(&arm.pattern, b)?,
        };
        if matched {
            return Some(arm.body.clone());
        }
    }
    None
}

fn fold_builtin_identity(op: BuiltinOp, args: &[HirExpr]) -> Option<HirExprKind> {
    match (op, args) {
        (BuiltinOp::BitAnd, [a, b]) => match (&a.kind, &b.kind) {
            (_, HirExprKind::IntLit(0)) if is_trap_free_pure(a) => Some(HirExprKind::IntLit(0)),
            (HirExprKind::IntLit(0), _) if is_trap_free_pure(b) => Some(HirExprKind::IntLit(0)),
            (_, HirExprKind::IntLit(-1)) => Some(a.kind.clone()),
            (HirExprKind::IntLit(-1), _) => Some(b.kind.clone()),
            (HirExprKind::Var(sa), HirExprKind::Var(sb)) if sa == sb => Some(HirExprKind::Var(*sa)),
            _ => None,
        },
        (BuiltinOp::BitOr, [a, b]) => match (&a.kind, &b.kind) {
            (_, HirExprKind::IntLit(0)) => Some(a.kind.clone()),
            (HirExprKind::IntLit(0), _) => Some(b.kind.clone()),
            (_, HirExprKind::IntLit(-1)) if is_trap_free_pure(a) => Some(HirExprKind::IntLit(-1)),
            (HirExprKind::IntLit(-1), _) if is_trap_free_pure(b) => Some(HirExprKind::IntLit(-1)),
            (HirExprKind::Var(sa), HirExprKind::Var(sb)) if sa == sb => Some(HirExprKind::Var(*sa)),
            _ => None,
        },
        (BuiltinOp::BitXor, [a, b]) => match (&a.kind, &b.kind) {
            (_, HirExprKind::IntLit(0)) => Some(a.kind.clone()),
            (HirExprKind::IntLit(0), _) => Some(b.kind.clone()),
            (HirExprKind::Var(sa), HirExprKind::Var(sb)) if sa == sb => {
                Some(HirExprKind::IntLit(0))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Exact, trap-preserving constant folding for pure `i64`/`bool` builtins.
/// Mirrors every precondition and overflow check in `builtins.rs`.
#[inline(never)]
fn fold_pure_builtin(op: BuiltinOp, args: &[HirExpr]) -> Option<HirExprKind> {
    match args {
        [a] => {
            let HirExprKind::IntLit(x) = a.kind else {
                return None;
            };
            match op {
                BuiltinOp::Abs => x.checked_abs().map(HirExprKind::IntLit),
                BuiltinOp::Signum => Some(HirExprKind::IntLit(x.signum())),
                BuiltinOp::BitNot => Some(HirExprKind::IntLit(!x)),
                BuiltinOp::CountOnes => Some(HirExprKind::IntLit(x.count_ones() as i64)),
                BuiltinOp::LeadingZeros => Some(HirExprKind::IntLit(x.leading_zeros() as i64)),
                BuiltinOp::TrailingZeros => Some(HirExprKind::IntLit(x.trailing_zeros() as i64)),
                BuiltinOp::LeadingOnes => Some(HirExprKind::IntLit(x.leading_ones() as i64)),
                BuiltinOp::TrailingOnes => Some(HirExprKind::IntLit(x.trailing_ones() as i64)),
                BuiltinOp::BitParity => Some(HirExprKind::IntLit((x.count_ones() & 1) as i64)),
                BuiltinOp::IsPowerOfTwo => Some(HirExprKind::BoolLit(x > 0 && (x & (x - 1)) == 0)),
                BuiltinOp::IsPow2OrZero => {
                    Some(HirExprKind::BoolLit(x >= 0 && (x & x.wrapping_sub(1)) == 0))
                }
                BuiltinOp::SwapBytes => Some(HirExprKind::IntLit(x.swap_bytes())),
                BuiltinOp::ReverseBits => Some(HirExprKind::IntLit(x.reverse_bits())),
                BuiltinOp::SaturatingNeg => Some(HirExprKind::IntLit(x.saturating_neg())),
                BuiltinOp::SaturatingAbs => Some(HirExprKind::IntLit(x.saturating_abs())),
                BuiltinOp::Ilog2 => {
                    (x > 0).then(|| HirExprKind::IntLit(63 - (x.leading_zeros() as i64)))
                }
                BuiltinOp::Ilog2Ceil => {
                    if x <= 0 {
                        None
                    } else if x == 1 {
                        Some(HirExprKind::IntLit(0))
                    } else {
                        Some(HirExprKind::IntLit(64 - ((x - 1).leading_zeros() as i64)))
                    }
                }
                BuiltinOp::Ilog10 => {
                    (x > 0).then(|| HirExprKind::IntLit((x as u64).ilog10() as i64))
                }
                BuiltinOp::BitClearLsb => Some(HirExprKind::IntLit(x & x.wrapping_sub(1))),
                BuiltinOp::BitIsolateLsb => Some(HirExprKind::IntLit(x.isolate_lowest_one())),
                BuiltinOp::BitTrailingMask => Some(HirExprKind::IntLit(x ^ x.wrapping_sub(1))),
                _ => None,
            }
        }
        [a, b] => {
            let (HirExprKind::IntLit(x), HirExprKind::IntLit(y)) = (&a.kind, &b.kind) else {
                return None;
            };
            let (x, y) = (*x, *y);
            match op {
                BuiltinOp::Min => Some(HirExprKind::IntLit(x.min(y))),
                BuiltinOp::Max => Some(HirExprKind::IntLit(x.max(y))),
                BuiltinOp::BitAnd => Some(HirExprKind::IntLit(x & y)),
                BuiltinOp::BitOr => Some(HirExprKind::IntLit(x | y)),
                BuiltinOp::BitXor => Some(HirExprKind::IntLit(x ^ y)),
                BuiltinOp::Midpoint => {
                    Some(HirExprKind::IntLit((x & y).wrapping_add((x ^ y) >> 1)))
                }
                BuiltinOp::MidpointCeil => {
                    Some(HirExprKind::IntLit((x | y).wrapping_sub((x ^ y) >> 1)))
                }
                BuiltinOp::AbsDiff => x.max(y).checked_sub(x.min(y)).map(HirExprKind::IntLit),
                BuiltinOp::GcdI64 => {
                    let mut u = x.unsigned_abs();
                    let mut v = y.unsigned_abs();
                    while v != 0 {
                        let r = u % v;
                        u = v;
                        v = r;
                    }
                    i64::try_from(u).ok().map(HirExprKind::IntLit)
                }
                BuiltinOp::LcmI64 => {
                    if x == 0 || y == 0 {
                        return Some(HirExprKind::IntLit(0));
                    }
                    let u = x.unsigned_abs();
                    let v = y.unsigned_abs();
                    let mut gx = u;
                    let mut gy = v;
                    while gy != 0 {
                        let r = gx % gy;
                        gx = gy;
                        gy = r;
                    }
                    let q = u / gx;
                    if q > (i64::MAX as u64) / v {
                        None
                    } else {
                        Some(HirExprKind::IntLit((q * v) as i64))
                    }
                }
                BuiltinOp::IsMultipleOf => {
                    let out = if y == 0 {
                        x == 0
                    } else if y == -1 {
                        true
                    } else {
                        x % y == 0
                    };
                    Some(HirExprKind::BoolLit(out))
                }
                BuiltinOp::SaturatingAdd => Some(HirExprKind::IntLit(x.saturating_add(y))),
                BuiltinOp::SaturatingSub => Some(HirExprKind::IntLit(x.saturating_sub(y))),
                BuiltinOp::SaturatingMul => Some(HirExprKind::IntLit(x.saturating_mul(y))),
                BuiltinOp::WrappingAdd => Some(HirExprKind::IntLit(x.wrapping_add(y))),
                BuiltinOp::WrappingSub => Some(HirExprKind::IntLit(x.wrapping_sub(y))),
                BuiltinOp::WrappingMul => Some(HirExprKind::IntLit(x.wrapping_mul(y))),
                BuiltinOp::AlignUpPow2 => {
                    if x < 0 || y <= 0 || (y & (y - 1)) != 0 {
                        return None;
                    }
                    let mask = y - 1;
                    x.checked_add(mask).map(|s| HirExprKind::IntLit(s & !mask))
                }
                BuiltinOp::AlignDownPow2 => {
                    if x < 0 || y <= 0 || (y & (y - 1)) != 0 {
                        return None;
                    }
                    Some(HirExprKind::IntLit(x & !(y - 1)))
                }
                BuiltinOp::IsAlignedPow2 => {
                    if y <= 0 || (y & (y - 1)) != 0 {
                        return None;
                    }
                    Some(HirExprKind::BoolLit((x & (y - 1)) == 0))
                }
                _ => None,
            }
        }
        [a, b, c] => {
            let (HirExprKind::IntLit(x), HirExprKind::IntLit(y), HirExprKind::IntLit(z)) =
                (&a.kind, &b.kind, &c.kind)
            else {
                return None;
            };
            let (x, y, z) = (*x, *y, *z);
            match op {
                BuiltinOp::Clamp => (y <= z).then(|| HirExprKind::IntLit(x.clamp(y, z))),
                BuiltinOp::CheckedMulAdd => x
                    .checked_mul(y)
                    .and_then(|p| p.checked_add(z))
                    .map(HirExprKind::IntLit),
                BuiltinOp::BitExtractSigned => {
                    if !(0..=63).contains(&y) || !(1..=64).contains(&z) || y + z > 64 {
                        return None;
                    }
                    let shl = (64 - y - z) as u32;
                    let shr = (64 - z) as u32;
                    Some(HirExprKind::IntLit((((x as u64) << shl) as i64) >> shr))
                }
                _ => None,
            }
        }
        _ => None,
    }
}
