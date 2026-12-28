#![forbid(unsafe_code)]

//! Fuel-bounded, trap-preserving algebraic optimizer for MIR/HIR (`arquitectura/02_compilador.md`, NX-028/E06).
//! Every rewrite preserves exact overflow traps, division-by-zero traps, and observable effects.

use nex_sema::{HirExpr, HirExprKind, HirProgram, HirStmt, HirStmtKind};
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
            | HirExprKind::FloatLit(_)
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
        for mut stmt in std::mem::take(stmts) {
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
                }
                HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {
                    out.push(stmt)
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
                            out.extend(std::mem::take(then_stmts));
                        }
                        HirExprKind::BoolLit(false) if self.consume_fuel() => {
                            self.dead_branches += 1;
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
                for arm in arms {
                    if let Some(g) = &mut arm.guard {
                        self.opt_expr(g);
                    }
                    self.opt_expr(&mut arm.body);
                }
            }
            HirExprKind::Some(inner)
            | HirExprKind::Ok(inner)
            | HirExprKind::Err(inner)
            | HirExprKind::Len(inner)
            | HirExprKind::ToString(inner)
            | HirExprKind::DbGet(inner)
            | HirExprKind::HttpStatus(inner)
            | HirExprKind::Try(inner) => {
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

        // Apply constant folding & overflow-preserving algebraic identities
        let replacement: Option<HirExprKind> = match &expr.kind {
            HirExprKind::ToString(inner) => match &inner.kind {
                HirExprKind::IntLit(v) => Some(HirExprKind::StringLit(v.to_string())),
                HirExprKind::BoolLit(b) => Some(HirExprKind::StringLit(b.to_string())),
                HirExprKind::StringLit(s) => Some(HirExprKind::StringLit(s.clone())),
                _ => None,
            },
            HirExprKind::Unary { op, operand } => match (op, &operand.kind) {
                (UnaryOp::Neg, HirExprKind::IntLit(v)) => v.checked_neg().map(HirExprKind::IntLit),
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
                (BinaryOp::Add, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    a.checked_add(*b).map(HirExprKind::IntLit)
                }
                (BinaryOp::Sub, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    a.checked_sub(*b).map(HirExprKind::IntLit)
                }
                (BinaryOp::Mul, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    a.checked_mul(*b).map(HirExprKind::IntLit)
                }
                (BinaryOp::Div, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) if *b != 0 => {
                    a.checked_div(*b).map(HirExprKind::IntLit)
                }
                (BinaryOp::Rem, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) if *b != 0 => {
                    a.checked_rem(*b).map(HirExprKind::IntLit)
                }
                (BinaryOp::Eq, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    Some(HirExprKind::BoolLit(a == b))
                }
                (BinaryOp::Ne, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    Some(HirExprKind::BoolLit(a != b))
                }
                (BinaryOp::Lt, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    Some(HirExprKind::BoolLit(a < b))
                }
                (BinaryOp::Le, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    Some(HirExprKind::BoolLit(a <= b))
                }
                (BinaryOp::Gt, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
                    Some(HirExprKind::BoolLit(a > b))
                }
                (BinaryOp::Ge, HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => {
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
                | (BinaryOp::Div, _, HirExprKind::IntLit(1)) => Some(left.kind.clone()),
                (BinaryOp::Add, HirExprKind::IntLit(0), _)
                | (BinaryOp::Mul, HirExprKind::IntLit(1), _) => Some(right.kind.clone()),

                // x * 0 -> 0 ONLY when x is provably trap-free and pure!
                (BinaryOp::Mul, _, HirExprKind::IntLit(0)) if is_trap_free_pure(left) => {
                    Some(HirExprKind::IntLit(0))
                }
                (BinaryOp::Mul, HirExprKind::IntLit(0), _) if is_trap_free_pure(right) => {
                    Some(HirExprKind::IntLit(0))
                }

                // Boolean short-circuit identities
                (BinaryOp::And, HirExprKind::BoolLit(true), _) => Some(right.kind.clone()),
                (BinaryOp::And, HirExprKind::BoolLit(false), _) => {
                    Some(HirExprKind::BoolLit(false))
                }
                (BinaryOp::Or, HirExprKind::BoolLit(false), _) => Some(right.kind.clone()),
                (BinaryOp::Or, HirExprKind::BoolLit(true), _) => Some(HirExprKind::BoolLit(true)),
                _ => None,
            },
            _ => None,
        };

        if let Some(new_kind) = replacement {
            if self.consume_fuel() {
                expr.kind = new_kind;
            }
        }
    }
}
