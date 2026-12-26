#![forbid(unsafe_code)]

use crate::ast::*;

/// Deterministic canonical source formatter (`nexary fmt`).
pub fn format_program(prog: &Program) -> String {
    let mut out = String::new();
    for cap in &prog.capabilities {
        out.push_str(&format!("capability {};\n", cap.name));
    }
    if !prog.capabilities.is_empty() && (!prog.functions.is_empty() || !prog.statements.is_empty())
    {
        out.push('\n');
    }
    for (i, func) in prog.functions.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        format_fn(func, &mut out);
    }
    if !prog.functions.is_empty() && (!prog.views.is_empty() || !prog.statements.is_empty()) {
        out.push('\n');
    }
    for (i, view) in prog.views.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        format_view(view, &mut out);
    }
    if !prog.views.is_empty() && !prog.statements.is_empty() {
        out.push('\n');
    }
    for stmt in &prog.statements {
        format_stmt(stmt, 0, &mut out);
    }
    out
}

fn format_view(view: &ViewDecl, out: &mut String) {
    out.push_str("view ");
    out.push_str(&view.name);
    out.push_str(" {\n");
    for item in &view.items {
        out.push_str("    ");
        match &item.kind {
            ViewItemKind::Heading(e) => {
                out.push_str("heading(");
                format_expr(e, out);
                out.push_str(");\n");
            }
            ViewItemKind::Text(e) => {
                out.push_str("text(");
                format_expr(e, out);
                out.push_str(");\n");
            }
            ViewItemKind::Button { label, action_id } => {
                out.push_str("button(");
                format_expr(label, out);
                out.push_str(", ");
                format_expr(action_id, out);
                out.push_str(");\n");
            }
            ViewItemKind::Input {
                label,
                placeholder,
                input_id,
            } => {
                out.push_str("input(");
                format_expr(label, out);
                out.push_str(", ");
                format_expr(placeholder, out);
                out.push_str(", ");
                format_expr(input_id, out);
                out.push_str(");\n");
            }
        }
    }
    out.push_str("}\n");
}

fn format_fn(func: &FnDecl, out: &mut String) {
    out.push_str("fn ");
    out.push_str(&func.name);
    out.push('(');
    for (i, p) in func.params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&format!("{}: {}", p.name, p.ty.name));
    }
    out.push(')');
    if let Some(ret) = &func.return_type {
        out.push_str(&format!(" -> {}", ret.name));
    }
    if !func.effects.is_empty() {
        out.push_str(&format!(" effects({})", func.effects.join(", ")));
    }
    out.push_str(" {\n");
    for stmt in &func.body.statements {
        format_stmt(stmt, 1, out);
    }
    out.push_str("}\n");
}

fn format_stmt(stmt: &Stmt, indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    match &stmt.kind {
        StmtKind::Let {
            mutable,
            name,
            ty,
            expr,
        } => {
            out.push_str(&pad);
            out.push_str("let ");
            if *mutable {
                out.push_str("mut ");
            }
            out.push_str(name);
            if let Some(t) = ty {
                out.push_str(&format!(": {}", t.name));
            }
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::Assign { name, expr } => {
            out.push_str(&pad);
            out.push_str(name);
            out.push_str(" = ");
            format_expr(expr, out);
            out.push_str(";\n");
        }
        StmtKind::Print(expr) => {
            out.push_str(&pad);
            out.push_str("print(");
            format_expr(expr, out);
            out.push_str(");\n");
        }
        StmtKind::If {
            cond,
            then_block,
            else_block,
        } => {
            out.push_str(&pad);
            out.push_str("if ");
            format_expr(cond, out);
            out.push_str(" {\n");
            for s in &then_block.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push('}');
            if let Some(eb) = else_block {
                out.push_str(" else {\n");
                for s in &eb.statements {
                    format_stmt(s, indent + 1, out);
                }
                out.push_str(&pad);
                out.push('}');
            }
            out.push('\n');
        }
        StmtKind::While { cond, body } => {
            out.push_str(&pad);
            out.push_str("while ");
            format_expr(cond, out);
            out.push_str(" {\n");
            for s in &body.statements {
                format_stmt(s, indent + 1, out);
            }
            out.push_str(&pad);
            out.push_str("}\n");
        }
        StmtKind::Return(expr) => {
            out.push_str(&pad);
            out.push_str("return");
            if let Some(e) = expr {
                out.push(' ');
                format_expr(e, out);
            }
            out.push_str(";\n");
        }
        StmtKind::Expr(expr) => {
            out.push_str(&pad);
            format_expr(expr, out);
            out.push_str(";\n");
        }
    }
}

fn format_expr(expr: &Expr, out: &mut String) {
    match &expr.kind {
        ExprKind::IntLit(raw) => out.push_str(raw),
        ExprKind::BoolLit(b) => out.push_str(if *b { "true" } else { "false" }),
        ExprKind::StringLit(s) => {
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (c as u32) < 0x20 => {
                        out.push_str(&format!("\\u{:04x}", c as u32));
                    }
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        ExprKind::Ident(name) => out.push_str(name),
        ExprKind::Unary { op, operand } => {
            out.push(match op {
                UnaryOp::Neg => '-',
                UnaryOp::Not => '!',
            });
            if matches!(operand.kind, ExprKind::Binary { .. }) {
                out.push('(');
                format_expr(operand, out);
                out.push(')');
            } else {
                format_expr(operand, out);
            }
        }
        ExprKind::Binary { op, left, right } => {
            let need_l = matches!(left.kind, ExprKind::Binary { .. });
            let need_r = matches!(right.kind, ExprKind::Binary { .. });
            if need_l {
                out.push('(');
            }
            format_expr(left, out);
            if need_l {
                out.push(')');
            }
            out.push(' ');
            out.push_str(match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::Rem => "%",
                BinaryOp::Eq => "==",
                BinaryOp::Ne => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Le => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Ge => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
            });
            out.push(' ');
            if need_r {
                out.push('(');
            }
            format_expr(right, out);
            if need_r {
                out.push(')');
            }
        }
        ExprKind::Call { callee, args } => {
            out.push_str(callee);
            out.push('(');
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                format_expr(a, out);
            }
            out.push(')');
        }
    }
}
