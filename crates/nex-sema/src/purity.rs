//! Effects that functions really have, including those of everything they call. Contracts may
//! only call functions without effects, whether or not those effects are declared.

use super::*;

/// Calls `visit` on `expr` and everything inside it.
pub(super) fn visit_expr<'h>(expr: &'h HirExpr, visit: &mut dyn FnMut(&'h HirExpr)) {
    visit(expr);
    match &expr.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::UIntLit(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::Float32Lit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::StringLit(_)
        | HirExprKind::NoneLit
        | HirExprKind::Var(_)
        | HirExprKind::InoutVar(_) => {}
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
        | HirExprKind::Await(operand) => visit_expr(operand, visit),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            visit_expr(left, visit);
            visit_expr(right, visit);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                visit_expr(a, visit);
            }
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            visit_expr(list, visit);
            visit_expr(body, visit);
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            visit_expr(list, visit);
            visit_expr(init, visit);
            visit_expr(body, visit);
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                visit_expr(k, visit);
                visit_expr(v, visit);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, f) in fields {
                visit_expr(f, visit);
            }
        }
        HirExprKind::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                visit_expr(p, visit);
            }
        }
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            visit_expr(cond, visit);
            visit_expr(then_expr, visit);
            visit_expr(else_expr, visit);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            visit_expr(scrutinee, visit);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    visit_expr(g, visit);
                }
                visit_expr(&arm.body, visit);
            }
        }
    }
}

/// Calls `code` on every expression of `stmts` that runs, and `spec` on loop invariants and
/// measures.
fn visit_stmts<'h>(
    stmts: &'h [HirStmt],
    code: &mut dyn FnMut(&'h HirExpr),
    spec: &mut dyn FnMut(&'h HirExpr),
) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::Assign { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => code(expr),
            HirStmtKind::IndexAssign { index, expr, .. } => {
                code(index);
                code(expr);
            }
            HirStmtKind::AssertEq { left, right } => {
                code(left);
                code(right);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                code(cond);
                visit_stmts(then_stmts, code, spec);
                visit_stmts(else_stmts, code, spec);
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                code(cond);
                invariants.iter().chain(decreases).for_each(&mut *spec);
                visit_stmts(body, code, spec);
            }
            HirStmtKind::For { iter, body, .. } => {
                code(iter);
                visit_stmts(body, code, spec);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                code(start);
                code(end);
                visit_stmts(body, code, spec);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                code(scrutinee);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        code(g);
                    }
                    visit_stmts(&arm.body, code, spec);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => visit_stmts(body, code, spec),
            HirStmtKind::Return(value) => {
                if let Some(v) = value {
                    code(v);
                }
            }
            HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn callees(expr: &HirExpr, out: &mut HashSet<FnId>) {
    visit_expr(expr, &mut |e| {
        if let HirExprKind::Call { callee, .. } = e.kind {
            out.insert(callee);
        }
    });
}

/// Adds to the effects of each function those of the functions it calls, directly or not.
pub(super) fn propagate_effects(functions: &[HirFn], effects: &mut HashMap<FnId, EffectSet>) {
    let mut callers: HashMap<FnId, Vec<FnId>> = HashMap::new();
    for f in functions {
        let mut called = HashSet::new();
        visit_stmts(&f.body, &mut |e| callees(e, &mut called), &mut |_| {});
        for callee in called {
            callers.entry(callee).or_default().push(f.id);
        }
    }
    let mut changed: Vec<FnId> = functions.iter().map(|f| f.id).collect();
    while let Some(id) = changed.pop() {
        let Some(from) = effects.get(&id).filter(|e| !e.effects.is_empty()).cloned() else {
            continue;
        };
        for &caller in callers.get(&id).into_iter().flatten() {
            let to = effects.entry(caller).or_default();
            let before = to.effects.len();
            to.union_with(&from);
            if to.effects.len() != before {
                changed.push(caller);
            }
        }
    }
}

/// Rejects contracts and loop invariants that call a function with effects.
pub(super) fn check_contract_purity<'h>(
    functions: &'h [HirFn],
    blocks: impl Iterator<Item = &'h [HirStmt]>,
    effects: &HashMap<FnId, EffectSet>,
) -> Result<(), Diagnostic> {
    let mut specs: Vec<&HirExpr> = Vec::new();
    for f in functions {
        specs.extend(f.requires.iter().chain(&f.ensures));
    }
    for block in functions.iter().map(|f| f.body.as_slice()).chain(blocks) {
        visit_stmts(block, &mut |_| {}, &mut |e| specs.push(e));
    }
    for spec in specs {
        let mut called = HashSet::new();
        callees(spec, &mut called);
        let impure = called
            .iter()
            .filter_map(|id| effects.get(id))
            .flat_map(|e| &e.effects)
            .find(|&&e| e != Effect::Ui);
        if let Some(effect) = impure {
            return Err(Diagnostic::error(
                "NX500",
                spec.span,
                format!(
                    "un contrato debe ser puro, y este llama a una función con efecto '{}'",
                    effect.as_str()
                ),
            ));
        }
    }
    Ok(())
}
