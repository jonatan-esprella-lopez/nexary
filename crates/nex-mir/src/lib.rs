#![forbid(unsafe_code)]

//! `nex-mir`: Lowering de HIR a MIR (CFG de bloques básicos), validación de ownership/moves/mutabilidad
//! (`NX400`), constant folding seguro e intérprete de referencia para pruebas diferenciales.

use nex_sema::{
    FnId, HirExpr, HirExprKind, HirFn, HirProgram, HirStmt, HirStmtKind, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, Diagnostic, Span, UnaryOp};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
    pub main_cfg: MirCfg,
    pub hir: HirProgram,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirFunction {
    pub id: FnId,
    pub name: String,
    pub cfg: MirCfg,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirCfg {
    pub blocks: Vec<BasicBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasicBlock {
    pub id: BlockId,
    pub ops: Vec<MirOp>,
    pub terminator: Terminator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MirOp {
    Init { symbol: SymbolId, ty: TypeId },
    Assign { symbol: SymbolId },
    Move { symbol: SymbolId },
    BorrowRead { symbol: SymbolId },
    Print,
    Call { callee: FnId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Terminator {
    Goto(BlockId),
    Branch { then_bb: BlockId, else_bb: BlockId },
    Return,
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    I64(i64),
    Bool(bool),
    String(String),
    Unit,
}

impl Value {
    pub fn format_output(&self) -> String {
        match self {
            Value::I64(v) => v.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::String(s) => s.clone(),
            Value::Unit => "()".to_string(),
        }
    }
}

/// Lowers HIR -> MIR CFG, runs ownership/move/mutability checks (`NX400`),
/// and performs safe constant folding on pure expressions.
pub fn lower_and_check(hir: &HirProgram) -> Result<MirProgram, Diagnostic> {
    let mut optimized_hir = hir.clone();
    for f in &mut optimized_hir.functions {
        for s in &mut f.body {
            fold_stmt(s);
        }
    }
    for s in &mut optimized_hir.main_stmts {
        fold_stmt(s);
    }

    let mut functions = Vec::with_capacity(optimized_hir.functions.len());
    for f in &optimized_hir.functions {
        let cfg = check_and_build_cfg(&optimized_hir, &f.params, &f.body)?;
        functions.push(MirFunction {
            id: f.id,
            name: f.name.clone(),
            cfg,
        });
    }

    let main_cfg = check_and_build_cfg(&optimized_hir, &[], &optimized_hir.main_stmts)?;
    Ok(MirProgram {
        functions,
        main_cfg,
        hir: optimized_hir,
    })
}

fn check_and_build_cfg(
    hir: &HirProgram,
    params: &[(SymbolId, TypeId)],
    stmts: &[HirStmt],
) -> Result<MirCfg, Diagnostic> {
    let mut state = MoveState {
        hir,
        initialized: HashSet::new(),
        moved: HashSet::new(),
        blocks: vec![BasicBlock {
            id: BlockId(0),
            ops: Vec::new(),
            terminator: Terminator::End,
        }],
        current: BlockId(0),
    };
    for &(sid, ty) in params {
        state.initialized.insert(sid);
        state.push_op(MirOp::Init { symbol: sid, ty });
    }
    state.check_stmts(stmts)?;
    Ok(MirCfg {
        blocks: state.blocks,
    })
}

struct MoveState<'a> {
    hir: &'a HirProgram,
    initialized: HashSet<SymbolId>,
    moved: HashSet<SymbolId>,
    blocks: Vec<BasicBlock>,
    current: BlockId,
}

impl<'a> MoveState<'a> {
    fn push_op(&mut self, op: MirOp) {
        self.blocks[self.current.0].ops.push(op);
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(BasicBlock {
            id,
            ops: Vec::new(),
            terminator: Terminator::End,
        });
        id
    }

    fn check_stmts(&mut self, stmts: &[HirStmt]) -> Result<(), Diagnostic> {
        for stmt in stmts {
            self.check_stmt(stmt)?;
        }
        Ok(())
    }

    fn check_stmt(&mut self, stmt: &HirStmt) -> Result<(), Diagnostic> {
        match &stmt.kind {
            HirStmtKind::Let {
                symbol, ty, expr, ..
            } => {
                self.check_expr(expr, UseMode::MoveOrCopy)?;
                self.initialized.insert(*symbol);
                self.moved.remove(symbol);
                self.push_op(MirOp::Init {
                    symbol: *symbol,
                    ty: *ty,
                });
            }
            HirStmtKind::Assign { symbol, expr } => {
                let info = &self.hir.symbols[symbol.0 as usize];
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("no se puede asignar a variable inmutable '{}'", info.name),
                    )
                    .with_help("declara la variable con 'let mut'"));
                }
                self.check_expr(expr, UseMode::MoveOrCopy)?;
                // Re-initializing a moved mutable variable restores validity
                self.initialized.insert(*symbol);
                self.moved.remove(symbol);
                self.push_op(MirOp::Assign { symbol: *symbol });
            }
            HirStmtKind::Print(expr) => {
                // `print` borrows read-only (&T), keeping compatibility with starter examples
                // while still rejecting use-after-move.
                self.check_expr(expr, UseMode::BorrowRead)?;
                self.push_op(MirOp::Print);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                self.check_expr(cond, UseMode::MoveOrCopy)?;
                let then_bb = self.new_block();
                let else_bb = self.new_block();
                let join_bb = self.new_block();
                self.blocks[self.current.0].terminator = Terminator::Branch { then_bb, else_bb };

                let before_moved = self.moved.clone();

                self.current = then_bb;
                self.check_stmts(then_stmts)?;
                self.blocks[self.current.0].terminator = Terminator::Goto(join_bb);
                let then_moved = self.moved.clone();

                self.moved = before_moved;
                self.current = else_bb;
                self.check_stmts(else_stmts)?;
                self.blocks[self.current.0].terminator = Terminator::Goto(join_bb);
                let else_moved = self.moved.clone();

                // Conservative merge: if moved in either branch, consider moved at join
                self.moved = then_moved.union(&else_moved).copied().collect();
                self.current = join_bb;
            }
            HirStmtKind::While { cond, body } => {
                let cond_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.blocks[self.current.0].terminator = Terminator::Goto(cond_bb);

                self.current = cond_bb;
                self.check_expr(cond, UseMode::MoveOrCopy)?;
                self.blocks[self.current.0].terminator = Terminator::Branch {
                    then_bb: body_bb,
                    else_bb: exit_bb,
                };

                let outer_init = self.initialized.clone();
                let before_moved = self.moved.clone();
                self.current = body_bb;
                self.check_stmts(body)?;
                // Moving an outer non-Copy variable inside a loop without reinitializing it is invalid!
                for moved_sym in self.moved.difference(&before_moved) {
                    if outer_init.contains(moved_sym) {
                        let info = &self.hir.symbols[moved_sym.0 as usize];
                        return Err(Diagnostic::error(
                            "NX400",
                            stmt.span,
                            format!(
                                "variable '{}' movida dentro de bucle 'while' podría usarse en la siguiente iteración",
                                info.name
                            ),
                        ));
                    }
                }
                self.blocks[self.current.0].terminator = Terminator::Goto(cond_bb);
                self.current = exit_bb;
            }
            HirStmtKind::Return(opt_expr) => {
                if let Some(e) = opt_expr {
                    self.check_expr(e, UseMode::MoveOrCopy)?;
                }
                self.blocks[self.current.0].terminator = Terminator::Return;
            }
            HirStmtKind::Expr(expr) => {
                self.check_expr(expr, UseMode::MoveOrCopy)?;
            }
        }
        Ok(())
    }

    fn check_expr(&mut self, expr: &HirExpr, mode: UseMode) -> Result<(), Diagnostic> {
        match &expr.kind {
            HirExprKind::IntLit(_) | HirExprKind::BoolLit(_) | HirExprKind::StringLit(_) => Ok(()),
            HirExprKind::Var(sid) => {
                let info = &self.hir.symbols[sid.0 as usize];
                if !self.initialized.contains(sid) {
                    return Err(Diagnostic::error(
                        "NX400",
                        expr.span,
                        format!("uso de variable no inicializada '{}'", info.name),
                    ));
                }
                if self.moved.contains(sid) {
                    return Err(Diagnostic::error(
                        "NX400",
                        expr.span,
                        format!("uso tras move de variable '{}'", info.name),
                    )
                    .with_help("los valores String tienen semántica de movimiento afín"));
                }
                if !info.ty.is_copy() && mode == UseMode::MoveOrCopy {
                    self.moved.insert(*sid);
                    self.push_op(MirOp::Move { symbol: *sid });
                } else {
                    self.push_op(MirOp::BorrowRead { symbol: *sid });
                }
                Ok(())
            }
            HirExprKind::Unary { operand, .. } => self.check_expr(operand, UseMode::MoveOrCopy),
            HirExprKind::Binary { op, left, right } => {
                let sub_mode = match op {
                    BinaryOp::Eq | BinaryOp::Ne => UseMode::BorrowRead,
                    _ => UseMode::MoveOrCopy,
                };
                self.check_expr(left, sub_mode)?;
                self.check_expr(right, sub_mode)
            }
            HirExprKind::Call { callee, args } => {
                for arg in args {
                    self.check_expr(arg, UseMode::MoveOrCopy)?;
                }
                self.push_op(MirOp::Call { callee: *callee });
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UseMode {
    MoveOrCopy,
    BorrowRead,
}

/// Pure, overflow-safe constant folding (preserves exact overflow/div-by-zero traps).
fn fold_stmt(stmt: &mut HirStmt) {
    match &mut stmt.kind {
        HirStmtKind::Let { expr, .. }
        | HirStmtKind::Assign { expr, .. }
        | HirStmtKind::Print(expr)
        | HirStmtKind::Expr(expr) => fold_expr(expr),
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => {
            fold_expr(cond);
            for s in then_stmts {
                fold_stmt(s);
            }
            for s in else_stmts {
                fold_stmt(s);
            }
        }
        HirStmtKind::While { cond, body } => {
            fold_expr(cond);
            for s in body {
                fold_stmt(s);
            }
        }
        HirStmtKind::Return(Some(e)) => fold_expr(e),
        HirStmtKind::Return(None) => {}
    }
}

fn fold_expr(expr: &mut HirExpr) {
    match &mut expr.kind {
        HirExprKind::Unary { op, operand } => {
            fold_expr(operand);
            match (op, &operand.kind) {
                (UnaryOp::Neg, HirExprKind::IntLit(v)) => {
                    if let Some(neg) = v.checked_neg() {
                        expr.kind = HirExprKind::IntLit(neg);
                    }
                }
                (UnaryOp::Not, HirExprKind::BoolLit(b)) => {
                    expr.kind = HirExprKind::BoolLit(!b);
                }
                _ => {}
            }
        }
        HirExprKind::Binary { op, left, right } => {
            fold_expr(left);
            fold_expr(right);
            match (&left.kind, &right.kind) {
                (HirExprKind::IntLit(a), HirExprKind::IntLit(b)) => match op {
                    BinaryOp::Add => {
                        if let Some(v) = a.checked_add(*b) {
                            expr.kind = HirExprKind::IntLit(v);
                        }
                    }
                    BinaryOp::Sub => {
                        if let Some(v) = a.checked_sub(*b) {
                            expr.kind = HirExprKind::IntLit(v);
                        }
                    }
                    BinaryOp::Mul => {
                        if let Some(v) = a.checked_mul(*b) {
                            expr.kind = HirExprKind::IntLit(v);
                        }
                    }
                    BinaryOp::Div => {
                        if *b != 0 {
                            if let Some(v) = a.checked_div(*b) {
                                expr.kind = HirExprKind::IntLit(v);
                            }
                        }
                    }
                    BinaryOp::Rem => {
                        if *b != 0 {
                            if let Some(v) = a.checked_rem(*b) {
                                expr.kind = HirExprKind::IntLit(v);
                            }
                        }
                    }
                    BinaryOp::Eq => expr.kind = HirExprKind::BoolLit(a == b),
                    BinaryOp::Ne => expr.kind = HirExprKind::BoolLit(a != b),
                    BinaryOp::Lt => expr.kind = HirExprKind::BoolLit(a < b),
                    BinaryOp::Le => expr.kind = HirExprKind::BoolLit(a <= b),
                    BinaryOp::Gt => expr.kind = HirExprKind::BoolLit(a > b),
                    BinaryOp::Ge => expr.kind = HirExprKind::BoolLit(a >= b),
                    _ => {}
                },
                (HirExprKind::BoolLit(a), HirExprKind::BoolLit(b)) => match op {
                    BinaryOp::Eq => expr.kind = HirExprKind::BoolLit(a == b),
                    BinaryOp::Ne => expr.kind = HirExprKind::BoolLit(a != b),
                    BinaryOp::And => expr.kind = HirExprKind::BoolLit(*a && *b),
                    BinaryOp::Or => expr.kind = HirExprKind::BoolLit(*a || *b),
                    _ => {}
                },
                _ => {}
            }
        }
        HirExprKind::Call { args, .. } => {
            for a in args {
                fold_expr(a);
            }
        }
        _ => {}
    }
}

/// Reference interpreter for differential testing against generated Rust binaries.
pub fn evaluate(mir: &MirProgram) -> Result<Vec<String>, Diagnostic> {
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 100_000,
    };
    let mut env = HashMap::new();
    let _ = rt.exec_stmts(&mir.hir.main_stmts, &mut env)?;
    Ok(rt.output)
}

/// Evaluates a pure String expression (used when lowering declarative `view` blocks to UI IR).
pub fn eval_pure_string(mir: &MirProgram, expr: &HirExpr) -> Result<String, Diagnostic> {
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 10_000,
    };
    let mut env = HashMap::new();
    match rt.eval_expr(expr, &mut env)? {
        Value::String(s) => Ok(s),
        _ => Err(Diagnostic::error(
            "NX300",
            expr.span,
            "expresión de vista no produjo String",
        )),
    }
}

struct Runtime<'a> {
    hir: &'a HirProgram,
    output: Vec<String>,
    steps: usize,
    max_steps: usize,
}

impl<'a> Runtime<'a> {
    fn tick(&mut self, span: Span) -> Result<(), Diagnostic> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(Diagnostic::error(
                "NX300",
                span,
                "límite máximo de pasos de evaluación alcanzado",
            ));
        }
        Ok(())
    }

    fn exec_stmts(
        &mut self,
        stmts: &[HirStmt],
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Option<Value>, Diagnostic> {
        for stmt in stmts {
            self.tick(stmt.span)?;
            match &stmt.kind {
                HirStmtKind::Let { symbol, expr, .. } => {
                    let v = self.eval_expr(expr, env)?;
                    env.insert(*symbol, v);
                }
                HirStmtKind::Assign { symbol, expr } => {
                    let v = self.eval_expr(expr, env)?;
                    env.insert(*symbol, v);
                }
                HirStmtKind::Print(expr) => {
                    let v = self.eval_expr(expr, env)?;
                    self.output.push(v.format_output());
                }
                HirStmtKind::If {
                    cond,
                    then_stmts,
                    else_stmts,
                } => {
                    let Value::Bool(c) = self.eval_expr(cond, env)? else {
                        return Err(Diagnostic::error("NX300", cond.span, "condición no bool"));
                    };
                    let branch = if c { then_stmts } else { else_stmts };
                    if let Some(ret) = self.exec_stmts(branch, env)? {
                        return Ok(Some(ret));
                    }
                }
                HirStmtKind::While { cond, body } => loop {
                    self.tick(stmt.span)?;
                    let Value::Bool(c) = self.eval_expr(cond, env)? else {
                        return Err(Diagnostic::error("NX300", cond.span, "condición no bool"));
                    };
                    if !c {
                        break;
                    }
                    if let Some(ret) = self.exec_stmts(body, env)? {
                        return Ok(Some(ret));
                    }
                },
                HirStmtKind::Return(opt) => {
                    let val = match opt {
                        Some(e) => self.eval_expr(e, env)?,
                        None => Value::Unit,
                    };
                    return Ok(Some(val));
                }
                HirStmtKind::Expr(expr) => {
                    let _ = self.eval_expr(expr, env)?;
                }
            }
        }
        Ok(None)
    }

    fn eval_expr(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        self.tick(expr.span)?;
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(Value::I64(*v)),
            HirExprKind::BoolLit(b) => Ok(Value::Bool(*b)),
            HirExprKind::StringLit(s) => Ok(Value::String(s.clone())),
            HirExprKind::Var(sid) => env.get(sid).cloned().ok_or_else(|| {
                Diagnostic::error("NX400", expr.span, "variable sin valor en runtime")
            }),
            HirExprKind::Unary { op, operand } => {
                let v = self.eval_expr(operand, env)?;
                match (op, v) {
                    (UnaryOp::Neg, Value::I64(n)) => n
                        .checked_neg()
                        .map(Value::I64)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i64")),
                    (UnaryOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "error de tipo unario",
                    )),
                }
            }
            HirExprKind::Binary { op, left, right } => {
                // Short-circuit && and ||
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    let Value::Bool(a) = self.eval_expr(left, env)? else {
                        return Err(Diagnostic::error("NX300", left.span, "se esperaba bool"));
                    };
                    if *op == BinaryOp::And && !a {
                        return Ok(Value::Bool(false));
                    }
                    if *op == BinaryOp::Or && a {
                        return Ok(Value::Bool(true));
                    }
                    let Value::Bool(b) = self.eval_expr(right, env)? else {
                        return Err(Diagnostic::error("NX300", right.span, "se esperaba bool"));
                    };
                    return Ok(Value::Bool(b));
                }

                let lv = self.eval_expr(left, env)?;
                let rv = self.eval_expr(right, env)?;
                match (op, lv, rv) {
                    (BinaryOp::Add, Value::I64(a), Value::I64(b)) => a
                        .checked_add(b)
                        .map(Value::I64)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i64")),
                    (BinaryOp::Sub, Value::I64(a), Value::I64(b)) => a
                        .checked_sub(b)
                        .map(Value::I64)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i64")),
                    (BinaryOp::Mul, Value::I64(a), Value::I64(b)) => a
                        .checked_mul(b)
                        .map(Value::I64)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i64")),
                    (BinaryOp::Div, Value::I64(a), Value::I64(b)) => {
                        if b == 0 {
                            return Err(Diagnostic::error("NX300", expr.span, "división por cero"));
                        }
                        a.checked_div(b)
                            .map(Value::I64)
                            .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i64"))
                    }
                    (BinaryOp::Rem, Value::I64(a), Value::I64(b)) => {
                        if b == 0 {
                            return Err(Diagnostic::error("NX300", expr.span, "módulo por cero"));
                        }
                        a.checked_rem(b)
                            .map(Value::I64)
                            .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i64"))
                    }
                    (BinaryOp::Lt, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a < b)),
                    (BinaryOp::Le, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a <= b)),
                    (BinaryOp::Gt, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a > b)),
                    (BinaryOp::Ge, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a >= b)),
                    (BinaryOp::Eq, a, b) => Ok(Value::Bool(a == b)),
                    (BinaryOp::Ne, a, b) => Ok(Value::Bool(a != b)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "tipos incompatibles en operación binaria",
                    )),
                }
            }
            HirExprKind::Call { callee, args } => {
                let func: &HirFn = &self.hir.functions[callee.0 as usize];
                let mut fn_env = HashMap::new();
                for ((param_id, _), arg_expr) in func.params.iter().zip(args.iter()) {
                    let val = self.eval_expr(arg_expr, env)?;
                    fn_env.insert(*param_id, val);
                }
                let ret = self.exec_stmts(&func.body, &mut fn_env)?;
                Ok(ret.unwrap_or(Value::Unit))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_sema::analyze;
    use nex_syntax::parse;

    #[test]
    fn rejects_use_after_move_and_immutable_assign() {
        let src = r#"let a = "hola"; let b = a; print(a);"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let err = lower_and_check(&hir).expect_err("use after move");
        assert_eq!(err.code, "NX400");

        let src2 = "let x = 1; x = 2;";
        let hir2 = analyze(&parse(src2).expect("parse")).expect("sema");
        let err2 = lower_and_check(&hir2).expect_err("immutable assign");
        assert_eq!(err2.code, "NX400");
    }

    #[test]
    fn evaluates_arithmetic_and_functions() {
        let src = r#"
fn fact(n: i64) -> i64 {
    let mut acc = 1;
    let mut i = 1;
    while i <= n {
        acc = acc * i;
        i = i + 1;
    }
    return acc;
}
print(fact(5));
print(-7 / 3);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let out = evaluate(&mir).expect("eval");
        assert_eq!(out, vec!["120", "-2"]);
    }

    #[test]
    fn traps_overflow_and_div_min() {
        for bad in [
            "print(9223372036854775807 + 1);",
            "print(1 / 0);",
            "print((-9223372036854775807 - 1) / -1);",
        ] {
            let hir = analyze(&parse(bad).expect("parse")).expect("sema");
            let mir = lower_and_check(&hir).expect("mir");
            let err = evaluate(&mir).expect_err("must trap");
            assert_eq!(err.code, "NX300");
        }
    }
}
