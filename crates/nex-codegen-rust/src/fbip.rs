use super::{emit_expr, escape_rust_string, EmitCtx};
use nex_sema::{BuiltinOp, HirExpr, HirExprKind, SymbolId, TypeId};
use nex_syntax::{BinaryOp, Span};

/// Statistics reported by Perceus / FBIP (Functional-But-In-Place) reuse rewriting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FbipStats {
    pub in_place_rewrites: usize,
}

/// Returns `true` if `expr` references `target` anywhere within its subexpressions.
pub(super) fn expr_references_symbol(expr: &HirExpr, target: SymbolId) -> bool {
    match &expr.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::UIntLit(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::Float32Lit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::StringLit(_)
        | HirExprKind::NoneLit => false,
        HirExprKind::Var(sid) | HirExprKind::InoutVar(sid) => *sid == target,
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
        | HirExprKind::Await(operand) => expr_references_symbol(operand, target),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_references_symbol(left, target) || expr_references_symbol(right, target),
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => args.iter().any(|a| expr_references_symbol(a, target)),
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_references_symbol(k, target) || expr_references_symbol(v, target)),
        HirExprKind::StructInit { fields, .. } => fields
            .iter()
            .any(|(_, e)| expr_references_symbol(e, target)),
        HirExprKind::EnumVariant { payload, .. } => payload
            .as_deref()
            .is_some_and(|p| expr_references_symbol(p, target)),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_references_symbol(cond, target)
                || expr_references_symbol(then_expr, target)
                || expr_references_symbol(else_expr, target)
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_references_symbol(scrutinee, target)
                || arms.iter().any(|arm| {
                    arm.guard
                        .as_deref()
                        .is_some_and(|g| expr_references_symbol(g, target))
                        || expr_references_symbol(&arm.body, target)
                })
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
            expr_references_symbol(list, target)
                || (*param != target && expr_references_symbol(body, target))
        }
        HirExprKind::ListFold {
            list,
            init,
            acc,
            elem,
            body,
            ..
        } => {
            expr_references_symbol(list, target)
                || expr_references_symbol(init, target)
                || (*acc != target && *elem != target && expr_references_symbol(body, target))
        }
    }
}

/// Attempts to rewrite a collection/string self-assignment (`xs = op(xs, ...)`) into an
/// in-place mutation that avoids cloning the destination buffer.
#[inline(never)]
pub(super) fn try_emit_fbip_assign(
    symbol: SymbolId,
    expr: &HirExpr,
    pad: &str,
    span: Span,
    ctx: &EmitCtx,
) -> Option<String> {
    let lhs_mut = if ctx.inout_symbols.contains(&symbol) {
        format!("(*{})", ctx.var_expr(symbol))
    } else {
        ctx.var_expr(symbol)
    };

    match &expr.kind {
        HirExprKind::Builtin { op, args } => {
            let first = args.first()?;
            if !matches!(&first.kind, HirExprKind::Var(s) if *s == symbol) {
                return None;
            }
            match op {
                BuiltinOp::Append => {
                    let elem_expr = args.get(1)?;
                    if args.len() != 2 {
                        return None;
                    }
                    if elem_expr.ty == TypeId::String {
                        let elem = emit_expr(elem_expr, true, ctx);
                        Some(format!(
                            "{pad}{{ let __fbip_el: String = ({elem}).to_string(); {lhs_mut}.push(__fbip_el); }} // @nex {}:{}",
                            span.line, span.col
                        ))
                    } else if matches!(elem_expr.ty, TypeId::Struct(_) | TypeId::Enum(_)) {
                        let elem = emit_expr(elem_expr, true, ctx);
                        Some(format!(
                            "{pad}{{ let __fbip_el = ({elem}).clone(); {lhs_mut}.push(__fbip_el); }} // @nex {}:{}",
                            span.line, span.col
                        ))
                    } else {
                        let elem = emit_expr(elem_expr, false, ctx);
                        Some(format!(
                            "{pad}{{ let __fbip_el = {elem}; {lhs_mut}.push(__fbip_el); }} // @nex {}:{}",
                            span.line, span.col
                        ))
                    }
                }
                BuiltinOp::ListConcat => {
                    let rhs_expr = args.get(1)?;
                    if args.len() != 2 || expr_references_symbol(rhs_expr, symbol) {
                        return None;
                    }
                    let rhs = emit_expr(rhs_expr, true, ctx);
                    Some(format!(
                        "{pad}{{ let __fbip_rhs = ({rhs}).to_vec(); {lhs_mut}.extend(__fbip_rhs); }} // @nex {}:{}",
                        span.line, span.col
                    ))
                }
                BuiltinOp::Reverse | BuiltinOp::BytesReverse => {
                    if args.len() != 1 {
                        return None;
                    }
                    Some(format!(
                        "{pad}{lhs_mut}.reverse(); // @nex {}:{}",
                        span.line, span.col
                    ))
                }
                BuiltinOp::Sort => {
                    if args.len() != 1 {
                        return None;
                    }
                    if first.ty == TypeId::ListF64 {
                        Some(format!(
                            "{pad}{lhs_mut}.sort_by(f64::total_cmp); // @nex {}:{}",
                            span.line, span.col
                        ))
                    } else {
                        Some(format!(
                            "{pad}{lhs_mut}.sort(); // @nex {}:{}",
                            span.line, span.col
                        ))
                    }
                }
                BuiltinOp::ListSortDesc => {
                    if args.len() != 1 {
                        return None;
                    }
                    if first.ty == TypeId::ListF64 {
                        Some(format!(
                            "{pad}{lhs_mut}.sort_by(|__a, __b| __b.total_cmp(__a)); // @nex {}:{}",
                            span.line, span.col
                        ))
                    } else {
                        Some(format!(
                            "{pad}{lhs_mut}.sort_by(|__a, __b| __b.cmp(__a)); // @nex {}:{}",
                            span.line, span.col
                        ))
                    }
                }
                BuiltinOp::BytesPush => {
                    let val_expr = args.get(1)?;
                    if args.len() != 2 {
                        return None;
                    }
                    let val = emit_expr(val_expr, false, ctx);
                    Some(format!(
                        "{pad}{{ let __fbip_b = u8::try_from({val}).expect(\"byte out of range 0..=255\"); {lhs_mut}.push(__fbip_b); }} // @nex {}:{}",
                        span.line, span.col
                    ))
                }
                BuiltinOp::BytesPushU8 => {
                    let val_expr = args.get(1)?;
                    if args.len() != 2 {
                        return None;
                    }
                    let val = emit_expr(val_expr, false, ctx);
                    Some(format!(
                        "{pad}{{ let __fbip_b: u8 = {val}; {lhs_mut}.push(__fbip_b); }} // @nex {}:{}",
                        span.line, span.col
                    ))
                }
                BuiltinOp::BytesConcat => {
                    let rhs_expr = args.get(1)?;
                    if args.len() != 2 || expr_references_symbol(rhs_expr, symbol) {
                        return None;
                    }
                    let rhs = emit_expr(rhs_expr, true, ctx);
                    Some(format!(
                        "{pad}{{ let __fbip_rhs = ({rhs}).to_vec(); {lhs_mut}.extend_from_slice(__fbip_rhs.as_slice()); }} // @nex {}:{}",
                        span.line, span.col
                    ))
                }
                _ => None,
            }
        }
        HirExprKind::Binary {
            op: BinaryOp::Add,
            left,
            right,
        } => {
            if left.ty != TypeId::String {
                return None;
            }
            if !matches!(&left.kind, HirExprKind::Var(s) if *s == symbol) {
                return None;
            }
            if expr_references_symbol(right, symbol) {
                return None;
            }
            if let HirExprKind::StringLit(lit) = &right.kind {
                Some(format!(
                    "{pad}{lhs_mut}.push_str({}); // @nex {}:{}",
                    escape_rust_string(lit),
                    span.line,
                    span.col
                ))
            } else {
                let rhs = emit_expr(right, true, ctx);
                Some(format!(
                    "{pad}{{ let __fbip_rhs: String = ({rhs}).to_string(); {lhs_mut}.push_str(__fbip_rhs.as_str()); }} // @nex {}:{}",
                    span.line, span.col
                ))
            }
        }
        _ => None,
    }
}
