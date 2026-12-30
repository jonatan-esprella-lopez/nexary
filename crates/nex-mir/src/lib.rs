#![forbid(unsafe_code)]

//! `nex-mir`: Lowering de HIR a MIR (CFG de bloques básicos), validación de ownership/moves/mutabilidad
//! (`NX400`), optimizador algebraico acotado por fuel (`opt`) e intérprete de referencia.

pub mod opt;

use nex_sema::{
    BuiltinOp, EnumId, FnId, HirApp, HirExpr, HirExprKind, HirFn, HirPattern, HirProgram, HirStmt,
    HirStmtKind, HirViewItem, StructId, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, Diagnostic, Span, UnaryOp};
pub use opt::{optimize_hir, OptStats};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
    pub main_cfg: MirCfg,
    pub hir: HirProgram,
    pub opt_stats: OptStats,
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
    F64(u64),
    Bool(bool),
    String(String),
    OptionI64(Option<i64>),
    OptionF64(Option<u64>),
    OptionBool(Option<bool>),
    OptionString(Option<String>),
    OptionStruct(Option<Box<Value>>),
    OptionEnum(Option<Box<Value>>),
    ResultI64(Result<i64, String>),
    ResultF64(Result<u64, String>),
    ResultBool(Result<bool, String>),
    ResultString(Result<String, String>),
    ResultStruct(Result<Box<Value>, String>),
    ResultEnum(Result<Box<Value>, String>),
    ListI64(Vec<i64>),
    ListF64(Vec<u64>),
    ListBool(Vec<bool>),
    ListString(Vec<String>),
    ListStruct(Vec<Value>),
    ListEnum(Vec<Value>),
    MapStringI64(BTreeMap<String, i64>),
    MapStringF64(BTreeMap<String, u64>),
    MapStringBool(BTreeMap<String, bool>),
    MapStringString(BTreeMap<String, String>),
    Bytes(Vec<u8>),
    ChannelI64(usize),
    ChannelString(usize),
    CancelToken(usize),
    Struct {
        id: StructId,
        fields: BTreeMap<String, Value>,
    },
    Enum {
        id: EnumId,
        variant_idx: u32,
        payload: Option<Box<Value>>,
        display: String,
    },
    Unit,
}

impl Value {
    pub fn format_output(&self) -> String {
        match self {
            Value::I64(v) => v.to_string(),
            Value::F64(bits) => f64::from_bits(*bits).to_string(),
            Value::Bool(b) => b.to_string(),
            Value::String(s) => s.clone(),
            Value::OptionI64(Some(v)) => format!("Some({v})"),
            Value::OptionI64(None) => "None".to_string(),
            Value::OptionF64(Some(bits)) => format!("Some({:?})", f64::from_bits(*bits)),
            Value::OptionF64(None) => "None".to_string(),
            Value::OptionBool(Some(b)) => format!("Some({b})"),
            Value::OptionBool(None) => "None".to_string(),
            Value::OptionString(Some(s)) => format!("Some({s:?})"),
            Value::OptionString(None) => "None".to_string(),
            Value::OptionStruct(Some(v)) => format!("Some({})", v.format_output()),
            Value::OptionStruct(None) => "None".to_string(),
            Value::OptionEnum(Some(v)) => format!("Some({})", v.format_output()),
            Value::OptionEnum(None) => "None".to_string(),
            Value::ResultI64(Ok(v)) => format!("Ok({v})"),
            Value::ResultI64(Err(e)) => format!("Err({e:?})"),
            Value::ResultF64(Ok(bits)) => format!("Ok({:?})", f64::from_bits(*bits)),
            Value::ResultF64(Err(e)) => format!("Err({e:?})"),
            Value::ResultBool(Ok(b)) => format!("Ok({b})"),
            Value::ResultBool(Err(e)) => format!("Err({e:?})"),
            Value::ResultString(Ok(s)) => format!("Ok({s:?})"),
            Value::ResultString(Err(e)) => format!("Err({e:?})"),
            Value::ResultStruct(Ok(v)) | Value::ResultEnum(Ok(v)) => {
                format!("Ok({})", v.format_output())
            }
            Value::ResultStruct(Err(e)) | Value::ResultEnum(Err(e)) => format!("Err({e:?})"),
            Value::ListI64(xs) => format!("{xs:?}"),
            Value::ListF64(xs) => {
                let floats: Vec<f64> = xs.iter().map(|b| f64::from_bits(*b)).collect();
                format!("{floats:?}")
            }
            Value::ListBool(xs) => format!("{xs:?}"),
            Value::ListString(xs) => format!("{xs:?}"),
            Value::ListStruct(xs) | Value::ListEnum(xs) => {
                let parts: Vec<String> = xs.iter().map(Value::format_output).collect();
                format!("[{}]", parts.join(", "))
            }
            Value::MapStringI64(m) => format!("{m:?}"),
            Value::MapStringF64(m) => {
                let floats: BTreeMap<&String, f64> =
                    m.iter().map(|(k, b)| (k, f64::from_bits(*b))).collect();
                format!("{floats:?}")
            }
            Value::MapStringBool(m) => format!("{m:?}"),
            Value::MapStringString(m) => format!("{m:?}"),
            Value::Bytes(bs) => format!("{bs:?}"),
            Value::ChannelI64(_) => "Channel<i64>".to_string(),
            Value::ChannelString(_) => "Channel<String>".to_string(),
            Value::CancelToken(_) => "CancelToken".to_string(),
            Value::Struct { fields, .. } => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.format_output()))
                    .collect();
                format!("{{ {} }}", parts.join(", "))
            }
            Value::Enum {
                payload, display, ..
            } => match payload {
                Some(inner) => format!("{display}({})", inner.format_output()),
                None => display.clone(),
            },
            Value::Unit => "()".to_string(),
        }
    }
}

/// Lowers HIR -> MIR CFG, runs ownership/move/mutability checks (`NX400`),
/// and performs fuel-bounded, trap-preserving optimization.
pub fn lower_and_check(hir: &HirProgram) -> Result<MirProgram, Diagnostic> {
    lower_and_check_with_fuel(hir, 256)
}

/// Lowers HIR -> MIR CFG with configurable optimization fuel (0 disables rewrites for differential testing).
pub fn lower_and_check_with_fuel(hir: &HirProgram, fuel: usize) -> Result<MirProgram, Diagnostic> {
    let mut optimized_hir = hir.clone();
    let opt_stats = optimize_hir(&mut optimized_hir, fuel);

    let mut functions = Vec::with_capacity(optimized_hir.functions.len());
    for f in &optimized_hir.functions {
        let cfg = check_and_build_cfg(&optimized_hir, &f.params, &f.body)?;
        functions.push(MirFunction {
            id: f.id,
            name: f.name.clone(),
            cfg,
        });
    }

    for t in &optimized_hir.tests {
        let _ = check_and_build_cfg(&optimized_hir, &[], &t.body)?;
    }

    let main_cfg = check_and_build_cfg(&optimized_hir, &[], &optimized_hir.main_stmts)?;
    Ok(MirProgram {
        functions,
        main_cfg,
        hir: optimized_hir,
        opt_stats,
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

    fn init_pattern_bindings(&mut self, pat: &HirPattern, scrutinee_ty: TypeId) {
        match pat {
            HirPattern::Some(inner) | HirPattern::Ok(inner) => {
                let bind_ty = match scrutinee_ty {
                    TypeId::OptionString | TypeId::ResultString => TypeId::String,
                    TypeId::OptionF64 | TypeId::ResultF64 => TypeId::F64,
                    TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                    TypeId::OptionStruct(s) | TypeId::ResultStruct(s) => TypeId::Struct(s),
                    TypeId::OptionEnum(e) | TypeId::ResultEnum(e) => TypeId::Enum(e),
                    _ => TypeId::I64,
                };
                self.init_pattern_bindings(inner, bind_ty);
            }
            HirPattern::Err(inner) => {
                self.init_pattern_bindings(inner, TypeId::String);
            }
            HirPattern::EnumVariant {
                enum_id,
                variant_idx,
                bind: Some(sid),
            } => {
                let pty = self.hir.enums[enum_id.0 as usize].variants[*variant_idx as usize]
                    .payload
                    .unwrap_or(TypeId::Unit);
                self.initialized.insert(*sid);
                self.push_op(MirOp::Init {
                    symbol: *sid,
                    ty: pty,
                });
            }
            HirPattern::Bind(sid) => {
                self.initialized.insert(*sid);
                self.push_op(MirOp::Init {
                    symbol: *sid,
                    ty: scrutinee_ty,
                });
            }
            HirPattern::Tuple { struct_id, elems } => {
                let field_tys: Vec<TypeId> = self.hir.structs[struct_id.0 as usize]
                    .fields
                    .iter()
                    .map(|(_, ty)| *ty)
                    .collect();
                for (sub_pat, fty) in elems.iter().zip(field_tys) {
                    self.init_pattern_bindings(sub_pat, fty);
                }
            }
            HirPattern::Struct {
                struct_id, fields, ..
            } => {
                let field_tys: Vec<TypeId> = self.hir.structs[struct_id.0 as usize]
                    .fields
                    .iter()
                    .map(|(_, ty)| *ty)
                    .collect();
                for (_, fidx, sub_pat) in fields {
                    if let Some(&fty) = field_tys.get(*fidx) {
                        self.init_pattern_bindings(sub_pat, fty);
                    }
                }
            }
            HirPattern::None
            | HirPattern::Bool(_)
            | HirPattern::Int(_)
            | HirPattern::IntRange(_, _)
            | HirPattern::Or(_)
            | HirPattern::EnumVariant { bind: None, .. }
            | HirPattern::Wildcard => {}
        }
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
            HirStmtKind::IndexAssign {
                symbol,
                index,
                expr,
                ..
            } => {
                let info = &self.hir.symbols[symbol.0 as usize];
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("no se puede mutar colección inmutable '{}'", info.name),
                    )
                    .with_help("declara la variable con 'let mut'"));
                }
                if !self.initialized.contains(symbol) || self.moved.contains(symbol) {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("colección '{}' no inicializada o ya movida", info.name),
                    ));
                }
                self.check_expr(index, UseMode::BorrowRead)?;
                self.check_expr(expr, UseMode::MoveOrCopy)?;
                self.push_op(MirOp::Assign { symbol: *symbol });
            }
            HirStmtKind::FieldAssign { symbol, expr, .. } => {
                let info = &self.hir.symbols[symbol.0 as usize];
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("no se puede mutar struct inmutable '{}'", info.name),
                    )
                    .with_help("declara la variable con 'let mut'"));
                }
                if !self.initialized.contains(symbol) || self.moved.contains(symbol) {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("struct '{}' no inicializado o ya movido", info.name),
                    ));
                }
                self.check_expr(expr, UseMode::MoveOrCopy)?;
                self.push_op(MirOp::Assign { symbol: *symbol });
            }
            HirStmtKind::Print(expr) => {
                // `print` borrows read-only (&T), keeping compatibility with starter examples
                // while still rejecting use-after-move.
                self.check_expr(expr, UseMode::BorrowRead)?;
                self.push_op(MirOp::Print);
            }
            HirStmtKind::Assert(expr) => {
                self.check_expr(expr, UseMode::MoveOrCopy)?;
            }
            HirStmtKind::AssertEq { left, right } => {
                self.check_expr(left, UseMode::BorrowRead)?;
                self.check_expr(right, UseMode::BorrowRead)?;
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
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                let cond_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.blocks[self.current.0].terminator = Terminator::Goto(cond_bb);

                self.current = cond_bb;
                for inv in invariants {
                    self.check_expr(inv, UseMode::BorrowRead)?;
                }
                if let Some(dec) = decreases {
                    self.check_expr(dec, UseMode::BorrowRead)?;
                }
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
            HirStmtKind::For {
                var,
                var_ty,
                iter,
                body,
            } => {
                // Borrow the iterable read-only so iterating a collection preserves it
                self.check_expr(iter, UseMode::BorrowRead)?;
                let head_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.blocks[self.current.0].terminator = Terminator::Goto(head_bb);
                self.blocks[head_bb.0].terminator = Terminator::Branch {
                    then_bb: body_bb,
                    else_bb: exit_bb,
                };

                let outer_init = self.initialized.clone();
                let before_moved = self.moved.clone();
                self.current = body_bb;
                self.initialized.insert(*var);
                self.push_op(MirOp::Init {
                    symbol: *var,
                    ty: *var_ty,
                });
                self.check_stmts(body)?;
                for moved_sym in self.moved.difference(&before_moved) {
                    if outer_init.contains(moved_sym) {
                        let info = &self.hir.symbols[moved_sym.0 as usize];
                        return Err(Diagnostic::error(
                            "NX400",
                            stmt.span,
                            format!(
                                "variable '{}' movida dentro de bucle 'for' podría usarse en la siguiente iteración",
                                info.name
                            ),
                        ));
                    }
                }
                self.blocks[self.current.0].terminator = Terminator::Goto(head_bb);
                self.current = exit_bb;
            }
            HirStmtKind::ForRange {
                var,
                start,
                end,
                body,
                ..
            } => {
                self.check_expr(start, UseMode::MoveOrCopy)?;
                self.check_expr(end, UseMode::MoveOrCopy)?;
                let head_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();
                self.blocks[self.current.0].terminator = Terminator::Goto(head_bb);
                self.blocks[head_bb.0].terminator = Terminator::Branch {
                    then_bb: body_bb,
                    else_bb: exit_bb,
                };

                let outer_init = self.initialized.clone();
                let before_moved = self.moved.clone();
                self.current = body_bb;
                self.initialized.insert(*var);
                self.push_op(MirOp::Init {
                    symbol: *var,
                    ty: TypeId::I64,
                });
                self.check_stmts(body)?;
                for moved_sym in self.moved.difference(&before_moved) {
                    if outer_init.contains(moved_sym) {
                        let info = &self.hir.symbols[moved_sym.0 as usize];
                        return Err(Diagnostic::error(
                            "NX400",
                            stmt.span,
                            format!(
                                "variable '{}' movida dentro de bucle 'for' podría usarse en la siguiente iteración",
                                info.name
                            ),
                        ));
                    }
                }
                self.blocks[self.current.0].terminator = Terminator::Goto(head_bb);
                self.current = exit_bb;
            }
            HirStmtKind::Match { scrutinee, arms } => {
                self.check_expr(scrutinee, UseMode::MoveOrCopy)?;
                let join_bb = self.new_block();
                let before_moved = self.moved.clone();
                let mut merged_moved = before_moved.clone();
                for arm in arms {
                    let arm_bb = self.new_block();
                    self.current = arm_bb;
                    self.moved = before_moved.clone();
                    self.init_pattern_bindings(&arm.pattern, scrutinee.ty);
                    if let Some(g) = &arm.guard {
                        self.check_expr(g, UseMode::BorrowRead)?;
                    }
                    self.check_stmts(&arm.body)?;
                    self.blocks[self.current.0].terminator = Terminator::Goto(join_bb);
                    merged_moved = merged_moved.union(&self.moved).copied().collect();
                }
                self.moved = merged_moved;
                self.current = join_bb;
            }
            HirStmtKind::Break | HirStmtKind::Continue => {}
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                self.check_stmts(body)?;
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
            HirExprKind::IntLit(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::BoolLit(_)
            | HirExprKind::StringLit(_)
            | HirExprKind::NoneLit => Ok(()),
            HirExprKind::EnumVariant { payload, .. } => {
                if let Some(p) = payload {
                    self.check_expr(p, UseMode::MoveOrCopy)?;
                }
                Ok(())
            }
            HirExprKind::Builtin { op, args } => {
                if *op == BuiltinOp::UnwrapOr {
                    self.check_expr(&args[0], UseMode::BorrowRead)?;
                    self.check_expr(&args[1], UseMode::MoveOrCopy)?;
                    return Ok(());
                }
                if *op == BuiltinOp::MapGetOr {
                    self.check_expr(&args[0], UseMode::BorrowRead)?;
                    self.check_expr(&args[1], UseMode::BorrowRead)?;
                    self.check_expr(&args[2], UseMode::MoveOrCopy)?;
                    return Ok(());
                }
                let arg_mode = match op {
                    BuiltinOp::Contains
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
                    | BuiltinOp::ListMinF64
                    | BuiltinOp::ListMaxF64
                    | BuiltinOp::ListCount
                    | BuiltinOp::ListIndexOf
                    | BuiltinOp::ListRange
                    | BuiltinOp::ListSortDesc
                    | BuiltinOp::ListZipStr
                    | BuiltinOp::ListUniqueCount
                    | BuiltinOp::MapKeys
                    | BuiltinOp::MapValues
                    | BuiltinOp::MapRemove
                    | BuiltinOp::MapContainsKey
                    | BuiltinOp::MapMerge
                    | BuiltinOp::MapIsEmpty
                    | BuiltinOp::Sort
                    | BuiltinOp::Reverse
                    | BuiltinOp::StartsWith
                    | BuiltinOp::EndsWith
                    | BuiltinOp::CharsLen
                    | BuiltinOp::StrSlice
                    | BuiltinOp::StrIndexOf
                    | BuiltinOp::StrRepeat
                    | BuiltinOp::StrPadLeft
                    | BuiltinOp::StrPadRight
                    | BuiltinOp::StrLines
                    | BuiltinOp::StrChars
                    | BuiltinOp::StrSplitWhitespace
                    | BuiltinOp::StrReplaceFirst
                    | BuiltinOp::StrTrimStart
                    | BuiltinOp::StrTrimEnd
                    | BuiltinOp::StrCount
                    | BuiltinOp::StrStripPrefix
                    | BuiltinOp::StrStripSuffix
                    | BuiltinOp::StrIsAscii
                    | BuiltinOp::StrReverse
                    | BuiltinOp::StrIsEmpty
                    | BuiltinOp::StrTrimMatches
                    | BuiltinOp::ParseI64
                    | BuiltinOp::ParseF64
                    | BuiltinOp::ParseBool
                    | BuiltinOp::ParseI64Radix
                    | BuiltinOp::IsSome
                    | BuiltinOp::IsNone
                    | BuiltinOp::IsOk
                    | BuiltinOp::IsErr
                    | BuiltinOp::InputValue
                    | BuiltinOp::ClearInput
                    | BuiltinOp::ChannelNew
                    | BuiltinOp::ChannelStrNew
                    | BuiltinOp::ChanSend
                    | BuiltinOp::ChanTrySend
                    | BuiltinOp::ChanRecv
                    | BuiltinOp::ChanTryRecv
                    | BuiltinOp::ChanSelectRecv
                    | BuiltinOp::ChanLen
                    | BuiltinOp::ChanIsClosed
                    | BuiltinOp::ChanClose
                    | BuiltinOp::CancelTokenNew
                    | BuiltinOp::CancelChild
                    | BuiltinOp::Cancel
                    | BuiltinOp::IsCancelled
                    | BuiltinOp::BytesNew
                    | BuiltinOp::BytesFromStr
                    | BuiltinOp::BytesToStr
                    | BuiltinOp::BytesToHex
                    | BuiltinOp::BytesPush
                    | BuiltinOp::BytesGet
                    | BuiltinOp::BytesSlice
                    | BuiltinOp::BytesConcat
                    | BuiltinOp::BytesXor
                    | BuiltinOp::BytesStartsWith
                    | BuiltinOp::BytesEndsWith
                    | BuiltinOp::BytesEq
                    | BuiltinOp::BytesRepeat
                    | BuiltinOp::BytesFind
                    | BuiltinOp::BytesFromHex
                    | BuiltinOp::BytesReverse
                    | BuiltinOp::BytesPadLeft
                    | BuiltinOp::BytesCountByte
                    | BuiltinOp::BytesSliceEq
                    | BuiltinOp::BytesChunksHex
                    | BuiltinOp::BytesStartsWithHex
                    | BuiltinOp::BytesHammingDistance
                    | BuiltinOp::BytesEndsWithHex
                    | BuiltinOp::BytesXorHex
                    | BuiltinOp::BytesTrimZeroPrefix
                    | BuiltinOp::BytesCrc32
                    | BuiltinOp::BytesTrimZeroSuffix
                    | BuiltinOp::BytesAdler32
                    | BuiltinOp::BytesIsUtf8
                    | BuiltinOp::BytesFnv1a64
                    | BuiltinOp::BytesToBase64
                    | BuiltinOp::BytesFromBase64
                    | BuiltinOp::StrSplitOnce
                    | BuiltinOp::StrRsplitOnce
                    | BuiltinOp::StrLinesCount
                    | BuiltinOp::StrCapitalize
                    | BuiltinOp::StrTruncate
                    | BuiltinOp::StrEnsurePrefix
                    | BuiltinOp::StrEnsureSuffix
                    | BuiltinOp::StrBetween
                    | BuiltinOp::StrRsplitN
                    | BuiltinOp::StrRemoveMatches
                    | BuiltinOp::StrCommonPrefix
                    | BuiltinOp::StrWrapWords
                    | BuiltinOp::StrCommonSuffix
                    | BuiltinOp::StrEscapeJson
                    | BuiltinOp::StrIndentLines
                    | BuiltinOp::StrDedentLines
                    | BuiltinOp::StrStripAnsi
                    | BuiltinOp::StrPadCenter
                    | BuiltinOp::StrSlugify
                    | BuiltinOp::StrLevenshtein
                    | BuiltinOp::StrCamelToSnake
                    | BuiltinOp::StrSnakeToCamel
                    | BuiltinOp::ListChunk
                    | BuiltinOp::ListWindowSum
                    | BuiltinOp::ListEnumerate
                    | BuiltinOp::ListPartitionCount
                    | BuiltinOp::ListFlattenStr
                    | BuiltinOp::ListInterleave
                    | BuiltinOp::ListPrefixSumI64
                    | BuiltinOp::ListJoinI64
                    | BuiltinOp::ListRunningMaxI64
                    | BuiltinOp::ListDedupAdjacentStr
                    | BuiltinOp::ListRunningMinI64
                    | BuiltinOp::ListFrequenciesStr
                    | BuiltinOp::ListArgmaxI64
                    | BuiltinOp::ListArgminI64
                    | BuiltinOp::ListMedianI64
                    | BuiltinOp::ListWindowMaxI64
                    | BuiltinOp::ListWindowMinI64
                    | BuiltinOp::ListPercentileI64
                    | BuiltinOp::ListRotateLeftI64
                    | BuiltinOp::ListDotI64
                    | BuiltinOp::ListRotateRightI64
                    | BuiltinOp::ListGcdI64
                    | BuiltinOp::MapFilterValues
                    | BuiltinOp::MapInvertStr
                    | BuiltinOp::MapEntries
                    | BuiltinOp::MapFromPairs
                    | BuiltinOp::MapFilterKeysPrefix
                    | BuiltinOp::MapCountValuesGe
                    | BuiltinOp::MapUpdateAddI64
                    | BuiltinOp::MapSumValuesI64
                    | BuiltinOp::MapKeysSortedByValI64
                    | BuiltinOp::MapFilterMinI64
                    | BuiltinOp::MapFilterMaxI64
                    | BuiltinOp::MapFilterKeysSuffix
                    | BuiltinOp::MapPickKeysStr
                    | BuiltinOp::MapOmitKeysStr
                    | BuiltinOp::Sha256Hex => UseMode::BorrowRead,
                    _ => UseMode::MoveOrCopy,
                };
                for a in args {
                    self.check_expr(a, arg_mode)?;
                }
                Ok(())
            }
            HirExprKind::ListMap {
                list,
                param,
                param_ty,
                body,
            }
            | HirExprKind::ListFilter {
                list,
                param,
                param_ty,
                body,
            }
            | HirExprKind::ListAny {
                list,
                param,
                param_ty,
                body,
            }
            | HirExprKind::ListAll {
                list,
                param,
                param_ty,
                body,
            }
            | HirExprKind::ListFind {
                list,
                param,
                param_ty,
                body,
            } => {
                self.check_expr(list, UseMode::BorrowRead)?;
                let before_moved = self.moved.clone();
                self.initialized.insert(*param);
                self.push_op(MirOp::Init {
                    symbol: *param,
                    ty: *param_ty,
                });
                self.check_expr(body, UseMode::MoveOrCopy)?;
                for sid in self.moved.difference(&before_moved) {
                    if sid != param {
                        let info = &self.hir.symbols[sid.0 as usize];
                        return Err(Diagnostic::error(
                            "NX400",
                            body.span,
                            format!(
                                "variable externa '{}' no puede moverse dentro de un closure repetido",
                                info.name
                            ),
                        ));
                    }
                }
                self.moved = before_moved;
                Ok(())
            }
            HirExprKind::ListFold {
                list,
                init,
                acc,
                elem,
                elem_ty,
                body,
            } => {
                self.check_expr(list, UseMode::BorrowRead)?;
                self.check_expr(init, UseMode::MoveOrCopy)?;
                let before_moved = self.moved.clone();
                self.initialized.insert(*acc);
                self.initialized.insert(*elem);
                self.push_op(MirOp::Init {
                    symbol: *acc,
                    ty: init.ty,
                });
                self.push_op(MirOp::Init {
                    symbol: *elem,
                    ty: *elem_ty,
                });
                self.check_expr(body, UseMode::MoveOrCopy)?;
                for sid in self.moved.difference(&before_moved) {
                    if sid != acc && sid != elem {
                        let info = &self.hir.symbols[sid.0 as usize];
                        return Err(Diagnostic::error(
                            "NX400",
                            body.span,
                            format!(
                                "variable externa '{}' no puede moverse dentro de list_fold",
                                info.name
                            ),
                        ));
                    }
                }
                self.moved = before_moved;
                Ok(())
            }
            HirExprKind::Some(inner)
            | HirExprKind::Ok(inner)
            | HirExprKind::Err(inner)
            | HirExprKind::Try(inner) => self.check_expr(inner, UseMode::MoveOrCopy),
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                self.check_expr(cond, UseMode::MoveOrCopy)?;
                let before_moved = self.moved.clone();
                self.check_expr(then_expr, mode)?;
                let then_moved = self.moved.clone();
                self.moved = before_moved;
                self.check_expr(else_expr, mode)?;
                self.moved = self.moved.union(&then_moved).copied().collect();
                Ok(())
            }
            HirExprKind::MatchExpr { scrutinee, arms } => {
                self.check_expr(scrutinee, UseMode::MoveOrCopy)?;
                let before_moved = self.moved.clone();
                let mut merged_moved: HashSet<SymbolId> = HashSet::new();
                for arm in arms {
                    self.moved = before_moved.clone();
                    self.init_pattern_bindings(&arm.pattern, scrutinee.ty);
                    if let Some(g) = &arm.guard {
                        self.check_expr(g, UseMode::BorrowRead)?;
                    }
                    self.check_expr(&arm.body, mode)?;
                    merged_moved = merged_moved.union(&self.moved).copied().collect();
                }
                self.moved = merged_moved;
                Ok(())
            }
            HirExprKind::ListLit(elems) => {
                for el in elems {
                    self.check_expr(el, UseMode::MoveOrCopy)?;
                }
                Ok(())
            }
            HirExprKind::MapLit(entries) => {
                for (k, v) in entries {
                    self.check_expr(k, UseMode::BorrowRead)?;
                    self.check_expr(v, UseMode::MoveOrCopy)?;
                }
                Ok(())
            }
            HirExprKind::Index { target, index } => {
                // Indexing borrows both the collection and lookup key read-only!
                self.check_expr(target, UseMode::BorrowRead)?;
                self.check_expr(index, UseMode::BorrowRead)
            }
            HirExprKind::Len(inner)
            | HirExprKind::ToString(inner)
            | HirExprKind::DbGet(inner)
            | HirExprKind::HttpStatus(inner) => self.check_expr(inner, UseMode::BorrowRead),
            HirExprKind::DbPut { key, value } => {
                self.check_expr(key, UseMode::BorrowRead)?;
                self.check_expr(value, UseMode::MoveOrCopy)
            }
            HirExprKind::StructInit { fields, .. } => {
                for (_, fexpr) in fields {
                    self.check_expr(fexpr, UseMode::MoveOrCopy)?;
                }
                Ok(())
            }
            HirExprKind::FieldAccess { target, .. } => {
                // Reading a field borrows the struct read-only so `s.a + s.b` works cleanly!
                self.check_expr(target, UseMode::BorrowRead)
            }
            HirExprKind::InoutVar(sid) => {
                let info = &self.hir.symbols[sid.0 as usize];
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        expr.span,
                        format!("préstamo 'inout' requiere variable mutable '{}'", info.name),
                    ));
                }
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
                        format!("uso después de move de '{}'", info.name),
                    ));
                }
                self.push_op(MirOp::Assign { symbol: *sid });
                Ok(())
            }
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
                let is_copy = match info.ty {
                    TypeId::Enum(eid) => self.hir.enums[eid.0 as usize].is_unit_only(),
                    other => other.is_copy(),
                };
                if !is_copy && mode == UseMode::MoveOrCopy {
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
                    BinaryOp::Add if left.ty == TypeId::String => UseMode::BorrowRead,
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

/// Capability-gated key-value storage interface backing `.nex` `db_put` / `db_get`.
pub trait KvStore: std::fmt::Debug {
    fn put(&mut self, key: &str, value: i64) -> Result<(), String>;
    fn get(&self, key: &str) -> Result<Option<i64>, String>;
}

/// Deterministic in-memory `KvStore` default (used for unit tests and ephemeral runs).
#[derive(Debug, Default, Clone)]
pub struct MemoryKvStore {
    data: BTreeMap<String, i64>,
}

impl KvStore for MemoryKvStore {
    fn put(&mut self, key: &str, value: i64) -> Result<(), String> {
        self.data.insert(key.to_string(), value);
        Ok(())
    }

    fn get(&self, key: &str) -> Result<Option<i64>, String> {
        Ok(self.data.get(key).copied())
    }
}

/// Capability-gated HTTP/TLS client interface backing `.nex` `http_status(url) -> Result<i64, String>`.
pub trait NetClient: std::fmt::Debug {
    fn get_status(&self, url: &str) -> Result<i64, String>;
}

/// Default offline/sandboxed `NetClient` when no host network grant is attached.
#[derive(Debug, Default, Clone)]
pub struct OfflineNetClient;

impl NetClient for OfflineNetClient {
    fn get_status(&self, _url: &str) -> Result<i64, String> {
        Err("sin transporte de red autorizado en este host".to_string())
    }
}

/// Reference interpreter for differential testing against generated Rust binaries.
pub fn evaluate(mir: &MirProgram) -> Result<Vec<String>, Diagnostic> {
    let mut store = MemoryKvStore::default();
    let net = OfflineNetClient;
    evaluate_with_host(mir, &mut store, &net)
}

/// Evaluates `mir` against an explicit capability-scoped `KvStore` (e.g., `SqliteKvStore`).
pub fn evaluate_with_store(
    mir: &MirProgram,
    store: &mut dyn KvStore,
) -> Result<Vec<String>, Diagnostic> {
    let net = OfflineNetClient;
    evaluate_with_host(mir, store, &net)
}

/// Evaluates a single function's contracts (`requires` / `ensures`) on concrete `Value` arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContractEvalOutcome {
    /// Precondition `requires(...)` did not hold for these inputs (admissibility filter).
    PreconditionNotMet,
    /// Precondition held, body returned without trap, and all `ensures(...)` held.
    Verified(Value),
    /// Precondition held, but execution trapped or violated an `ensures(...)` postcondition.
    Violated(String),
}

/// Evaluates `mir.hir.functions[fn_id]` on concrete `args` for bounded formal contract checking.
pub fn eval_fn_contract_case(mir: &MirProgram, fn_id: FnId, args: &[Value]) -> ContractEvalOutcome {
    let Some(func) = mir.hir.functions.get(fn_id.0 as usize) else {
        return ContractEvalOutcome::Violated(format!("función FnId({}) no encontrada", fn_id.0));
    };
    if func.params.len() != args.len() {
        return ContractEvalOutcome::Violated(format!(
            "aridad inválida para '{}': esperaba {}, recibió {}",
            func.name,
            func.params.len(),
            args.len()
        ));
    }

    let mut store = MemoryKvStore::default();
    let net = OfflineNetClient;
    let mut inputs = HashMap::new();
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 50_000,
        store: &mut store,
        net: &net,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
    };

    let mut fn_env = HashMap::new();
    for ((param_id, _), val) in func.params.iter().zip(args.iter()) {
        fn_env.insert(*param_id, val.clone());
    }

    for req in &func.requires {
        match rt.eval_expr(req, &mut fn_env) {
            Ok(Value::Bool(true)) => {}
            Ok(Value::Bool(false)) | Err(_) => return ContractEvalOutcome::PreconditionNotMet,
            Ok(_) => {
                return ContractEvalOutcome::Violated(
                    "precondición 'requires' no devolvió bool".to_string(),
                );
            }
        }
    }

    let ret = match rt.exec_stmts(&func.body, &mut fn_env) {
        Ok(ExecFlow::Return(v)) => v,
        Ok(_) => Value::Unit,
        Err(d) => {
            return ContractEvalOutcome::Violated(format!("trap/error en cuerpo: {d}"));
        }
    };

    if !func.ensures.is_empty() {
        if let Some(rsid) = func.result_symbol {
            fn_env.insert(rsid, ret.clone());
        }
        for ens in &func.ensures {
            match rt.eval_expr(ens, &mut fn_env) {
                Ok(Value::Bool(true)) => {}
                Ok(Value::Bool(false)) => {
                    return ContractEvalOutcome::Violated(format!(
                        "postcondición 'ensures' violada (result={})",
                        ret.format_output()
                    ));
                }
                Ok(_) => {
                    return ContractEvalOutcome::Violated(
                        "postcondición 'ensures' no devolvió bool".to_string(),
                    );
                }
                Err(d) => {
                    return ContractEvalOutcome::Violated(format!(
                        "error evaluando postcondición 'ensures': {d}"
                    ));
                }
            }
        }
    }

    ContractEvalOutcome::Verified(ret)
}

/// Evaluates `mir` against capability-scoped `KvStore` (fs) and `NetClient` (net/TLS).
pub fn evaluate_with_host(
    mir: &MirProgram,
    store: &mut dyn KvStore,
    net: &dyn NetClient,
) -> Result<Vec<String>, Diagnostic> {
    let mut inputs = HashMap::new();
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 100_000,
        store,
        net,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
    };
    let mut env = HashMap::new();
    let _ = rt.exec_stmts(&mir.hir.main_stmts, &mut env)?;
    Ok(rt.output)
}

/// Result of executing a single built-in `.nex` `test "..." { ... }` block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnitTestResult {
    pub name: String,
    pub passed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub duration_us: f64,
}

/// Executes all built-in `test "..." { ... }` blocks in `mir` in isolated environments.
pub fn run_unit_tests(mir: &MirProgram) -> Vec<UnitTestResult> {
    let mut results = Vec::with_capacity(mir.hir.tests.len());
    for t in &mir.hir.tests {
        let t0 = std::time::Instant::now();
        let mut store = MemoryKvStore::default();
        let net = OfflineNetClient;
        let mut inputs = HashMap::new();
        let mut rt = Runtime {
            hir: &mir.hir,
            output: Vec::new(),
            steps: 0,
            max_steps: 100_000,
            store: &mut store,
            net: &net,
            inputs: &mut inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
        };
        let mut env = HashMap::new();
        let res = rt.exec_stmts(&t.body, &mut env);
        let duration_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        match res {
            Ok(_) => results.push(UnitTestResult {
                name: t.name.clone(),
                passed: true,
                error: None,
                duration_us,
            }),
            Err(d) => results.push(UnitTestResult {
                name: t.name.clone(),
                passed: false,
                error: Some(d.to_string()),
                duration_us,
            }),
        }
    }
    results
}

/// Evaluates a pure declarative `view` item list (supporting nested `if / else`) into rendered UI items.
pub fn eval_pure_view(
    mir: &MirProgram,
    items: &[HirViewItem],
) -> Result<Vec<RenderedViewItem>, Diagnostic> {
    let mut store = MemoryKvStore::default();
    let net = OfflineNetClient;
    let mut inputs = HashMap::new();
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 50_000,
        store: &mut store,
        net: &net,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
    };
    let mut env = HashMap::new();
    let mut out = Vec::new();
    eval_view_items_into(&mut rt, items, &mut env, &mut out)?;
    Ok(out)
}

fn eval_view_items_into(
    rt: &mut Runtime<'_>,
    items: &[HirViewItem],
    env: &mut HashMap<SymbolId, Value>,
    out: &mut Vec<RenderedViewItem>,
) -> Result<(), Diagnostic> {
    for item in items {
        match item {
            HirViewItem::Heading(e) => {
                out.push(RenderedViewItem::Heading(
                    rt.eval_expr(e, env)?.format_output(),
                ));
            }
            HirViewItem::Text(e) => {
                out.push(RenderedViewItem::Text(
                    rt.eval_expr(e, env)?.format_output(),
                ));
            }
            HirViewItem::Button { label, action_id } => {
                out.push(RenderedViewItem::Button {
                    label: rt.eval_expr(label, env)?.format_output(),
                    action_id: rt.eval_expr(action_id, env)?.format_output(),
                });
            }
            HirViewItem::Input {
                label,
                placeholder,
                input_id,
            } => {
                out.push(RenderedViewItem::Input {
                    label: rt.eval_expr(label, env)?.format_output(),
                    placeholder: rt.eval_expr(placeholder, env)?.format_output(),
                    input_id: rt.eval_expr(input_id, env)?.format_output(),
                });
            }
            HirViewItem::If {
                cond,
                then_items,
                else_items,
            } => {
                let Value::Bool(c) = rt.eval_expr(cond, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "condición de vista no bool",
                    ));
                };
                if c {
                    eval_view_items_into(rt, then_items, env, out)?;
                } else {
                    eval_view_items_into(rt, else_items, env, out)?;
                }
            }
            HirViewItem::For {
                var, iter, items, ..
            } => {
                let elems: Vec<Value> = match rt.eval_expr(iter, env)? {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    Value::MapStringI64(m) => m.into_keys().map(Value::String).collect(),
                    Value::MapStringF64(m) => m.into_keys().map(Value::String).collect(),
                    Value::MapStringBool(m) => m.into_keys().map(Value::String).collect(),
                    Value::MapStringString(m) => m.into_keys().map(Value::String).collect(),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            iter.span,
                            "iterable de vista inválido",
                        ));
                    }
                };
                for elem in elems {
                    rt.tick(iter.span)?;
                    env.insert(*var, elem);
                    eval_view_items_into(rt, items, env, out)?;
                }
            }
            HirViewItem::Row(items) => {
                let mut row_children = Vec::new();
                eval_view_items_into(rt, items, env, &mut row_children)?;
                out.push(RenderedViewItem::Row(row_children));
            }
            HirViewItem::Card { title, items } => {
                let title_str = rt.eval_expr(title, env)?.format_output();
                let mut card_children = Vec::new();
                eval_view_items_into(rt, items, env, &mut card_children)?;
                out.push(RenderedViewItem::Card {
                    title: title_str,
                    items: card_children,
                });
            }
            HirViewItem::Badge(e) => {
                out.push(RenderedViewItem::Badge(
                    rt.eval_expr(e, env)?.format_output(),
                ));
            }
            HirViewItem::Divider => {
                out.push(RenderedViewItem::Divider);
            }
            HirViewItem::Progress { label, percent } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::I64(pct) = rt.eval_expr(percent, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        percent.span,
                        "progress(...) requiere porcentaje i64",
                    ));
                };
                out.push(RenderedViewItem::Progress {
                    label: lbl,
                    percent: pct.clamp(0, 100),
                });
            }
            HirViewItem::CheckBox {
                label,
                checked,
                action_id,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::Bool(chk) = rt.eval_expr(checked, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        checked.span,
                        "checkbox(...) requiere estado bool",
                    ));
                };
                let act = rt.eval_expr(action_id, env)?.format_output();
                out.push(RenderedViewItem::CheckBox {
                    label: lbl,
                    checked: chk,
                    action_id: act,
                });
            }
            HirViewItem::Slider {
                label,
                value,
                min,
                max,
                action_id,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let (Value::I64(val), Value::I64(lo), Value::I64(hi)) = (
                    rt.eval_expr(value, env)?,
                    rt.eval_expr(min, env)?,
                    rt.eval_expr(max, env)?,
                ) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        value.span,
                        "slider(...) requiere valor, min y max i64",
                    ));
                };
                let act = rt.eval_expr(action_id, env)?.format_output();
                out.push(RenderedViewItem::Slider {
                    label: lbl,
                    value: val,
                    min: lo,
                    max: hi,
                    action_id: act,
                });
            }
            HirViewItem::Tabs {
                labels,
                active,
                action_prefix,
            } => {
                let Value::ListString(lbls) = rt.eval_expr(labels, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        labels.span,
                        "tabs(...) requiere List<String>",
                    ));
                };
                let Value::I64(act_idx) = rt.eval_expr(active, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active.span,
                        "tabs(...) requiere índice activo i64",
                    ));
                };
                let prefix = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::Tabs {
                    labels: lbls,
                    active: act_idx.max(0) as usize,
                    action_prefix: prefix,
                });
            }
            HirViewItem::VirtualList {
                label,
                items,
                viewport_height,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::ListString(xs) = rt.eval_expr(items, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        "virtual_list(...) requiere List<String>",
                    ));
                };
                let Value::I64(vh) = rt.eval_expr(viewport_height, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        viewport_height.span,
                        "virtual_list(...) requiere altura i64",
                    ));
                };
                out.push(RenderedViewItem::VirtualList {
                    label: lbl,
                    items: xs,
                    viewport_height: vh.clamp(64, 2000),
                });
            }
            HirViewItem::Select {
                label,
                options,
                selected,
                action_prefix,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::ListString(opts) = rt.eval_expr(options, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        options.span,
                        "select(...) requiere opciones List<String>",
                    ));
                };
                let Value::I64(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "select(...) requiere índice seleccionado i64",
                    ));
                };
                let prefix = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::Select {
                    label: lbl,
                    options: opts,
                    selected: sel.max(0) as usize,
                    action_prefix: prefix,
                });
            }
            HirViewItem::Banner { kind, text } => {
                let k = rt.eval_expr(kind, env)?.format_output();
                let t = rt.eval_expr(text, env)?.format_output();
                out.push(RenderedViewItem::Banner { kind: k, text: t });
            }
            HirViewItem::Stat {
                label,
                value,
                delta,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let val = rt.eval_expr(value, env)?.format_output();
                let dlt = rt.eval_expr(delta, env)?.format_output();
                out.push(RenderedViewItem::Stat {
                    label: lbl,
                    value: val,
                    delta: dlt,
                });
            }
            HirViewItem::Toggle {
                label,
                on,
                action_id,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::Bool(is_on) = rt.eval_expr(on, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        on.span,
                        "toggle(...) requiere bool",
                    ));
                };
                let act = rt.eval_expr(action_id, env)?.format_output();
                out.push(RenderedViewItem::Toggle {
                    label: lbl,
                    on: is_on,
                    action_id: act,
                });
            }
            HirViewItem::Table { headers, rows } => {
                let Value::ListString(hs) = rt.eval_expr(headers, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        headers.span,
                        "table(...) requiere List<String> en cabeceras",
                    ));
                };
                let Value::ListString(rs) = rt.eval_expr(rows, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        rows.span,
                        "table(...) requiere List<String> en filas",
                    ));
                };
                out.push(RenderedViewItem::Table {
                    headers: hs,
                    rows: rs,
                });
            }
            HirViewItem::CodeBlock(e) => {
                let txt = rt.eval_expr(e, env)?.format_output();
                out.push(RenderedViewItem::CodeBlock(txt));
            }
            HirViewItem::Chip {
                label,
                selected,
                action_id,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::Bool(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "chip(...) requiere bool",
                    ));
                };
                let act = rt.eval_expr(action_id, env)?.format_output();
                out.push(RenderedViewItem::Chip {
                    label: lbl,
                    selected: sel,
                    action_id: act,
                });
            }
            HirViewItem::Modal {
                title,
                visible,
                close_action_id,
                items,
            } => {
                let ttl = rt.eval_expr(title, env)?.format_output();
                let Value::Bool(vis) = rt.eval_expr(visible, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        visible.span,
                        "modal(...) requiere bool en visibilidad",
                    ));
                };
                let close_act = rt.eval_expr(close_action_id, env)?.format_output();
                let mut children = Vec::new();
                if vis {
                    eval_view_items_into(rt, items, env, &mut children)?;
                }
                out.push(RenderedViewItem::Modal {
                    title: ttl,
                    visible: vis,
                    close_action_id: close_act,
                    items: children,
                });
            }
            HirViewItem::Accordion {
                title,
                expanded,
                toggle_action_id,
                items,
            } => {
                let ttl = rt.eval_expr(title, env)?.format_output();
                let Value::Bool(exp) = rt.eval_expr(expanded, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expanded.span,
                        "accordion(...) requiere bool en estado expandido",
                    ));
                };
                let act = rt.eval_expr(toggle_action_id, env)?.format_output();
                let mut children = Vec::new();
                if exp {
                    eval_view_items_into(rt, items, env, &mut children)?;
                }
                out.push(RenderedViewItem::Accordion {
                    title: ttl,
                    expanded: exp,
                    toggle_action_id: act,
                    items: children,
                });
            }
            HirViewItem::Toast {
                kind,
                text,
                visible,
                dismiss_action_id,
            } => {
                let k = rt.eval_expr(kind, env)?.format_output();
                let txt = rt.eval_expr(text, env)?.format_output();
                let Value::Bool(vis) = rt.eval_expr(visible, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        visible.span,
                        "toast(...) requiere bool en visibilidad",
                    ));
                };
                let dismiss_act = rt.eval_expr(dismiss_action_id, env)?.format_output();
                out.push(RenderedViewItem::Toast {
                    kind: k,
                    text: txt,
                    visible: vis,
                    dismiss_action_id: dismiss_act,
                });
            }
            HirViewItem::Breadcrumb {
                items,
                action_prefix,
            } => {
                let Value::ListString(xs) = rt.eval_expr(items, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        "breadcrumb(...) requiere List<String>",
                    ));
                };
                let prefix = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::Breadcrumb {
                    items: xs,
                    action_prefix: prefix,
                });
            }
            HirViewItem::Pagination {
                page,
                total_pages,
                action_prefix,
            } => {
                let Value::I64(p) = rt.eval_expr(page, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        page.span,
                        "pagination(...) requiere i64 en pagina actual",
                    ));
                };
                let Value::I64(tot) = rt.eval_expr(total_pages, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        total_pages.span,
                        "pagination(...) requiere i64 en total de paginas",
                    ));
                };
                let prefix = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::Pagination {
                    page: p,
                    total_pages: tot,
                    action_prefix: prefix,
                });
            }
            HirViewItem::Stepper {
                steps,
                active_step,
                action_prefix,
            } => {
                let Value::ListString(xs) = rt.eval_expr(steps, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        steps.span,
                        "stepper(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_step, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_step.span,
                        "stepper(...) requiere i64 en paso activo",
                    ));
                };
                let prefix = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::Stepper {
                    steps: xs,
                    active_step: act.max(0) as usize,
                    action_prefix: prefix,
                });
            }
            HirViewItem::TreeView {
                label,
                nodes,
                selected,
                action_prefix,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::ListString(xs) = rt.eval_expr(nodes, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        nodes.span,
                        "tree_view(...) requiere List<String>",
                    ));
                };
                let Value::I64(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "tree_view(...) requiere i64 en nodo seleccionado",
                    ));
                };
                let prefix = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::TreeView {
                    label: lbl,
                    nodes: xs,
                    selected: sel.max(0) as usize,
                    action_prefix: prefix,
                });
            }
            HirViewItem::Gauge {
                label,
                value,
                max,
                unit,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::I64(val) = rt.eval_expr(value, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        value.span,
                        "gauge(...) requiere i64 en valor",
                    ));
                };
                let Value::I64(mx) = rt.eval_expr(max, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        max.span,
                        "gauge(...) requiere i64 en máximo",
                    ));
                };
                let u = rt.eval_expr(unit, env)?.format_output();
                out.push(RenderedViewItem::Gauge {
                    label: lbl,
                    value: val,
                    max: mx,
                    unit: u,
                });
            }
            HirViewItem::SplitPane {
                ratio_pct,
                left,
                right,
            } => {
                let Value::I64(ratio) = rt.eval_expr(ratio_pct, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        ratio_pct.span,
                        "split_pane(...) requiere i64 en porcentaje",
                    ));
                };
                let mut l_out = Vec::new();
                let mut r_out = Vec::new();
                eval_view_items_into(rt, left, env, &mut l_out)?;
                eval_view_items_into(rt, right, env, &mut r_out)?;
                out.push(RenderedViewItem::SplitPane {
                    ratio_pct: ratio,
                    left: l_out,
                    right: r_out,
                });
            }
            HirViewItem::Sparkline {
                label,
                samples,
                unit,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::ListI64(vals) = rt.eval_expr(samples, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        samples.span,
                        "sparkline(...) requiere List<i64>",
                    ));
                };
                let u = rt.eval_expr(unit, env)?.format_output();
                out.push(RenderedViewItem::Sparkline {
                    label: lbl,
                    samples: vals,
                    unit: u,
                });
            }
            HirViewItem::TagGroup {
                label,
                tags,
                active_idx,
                action_prefix,
            } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::ListString(tlist) = rt.eval_expr(tags, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        tags.span,
                        "tag_group(...) requiere List<String>",
                    ));
                };
                let Value::I64(idx) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "tag_group(...) requiere i64",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::TagGroup {
                    label: lbl,
                    tags: tlist,
                    active_idx: idx,
                    action_prefix: pref,
                });
            }
            HirViewItem::StatusDot { label, level } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let lvl = rt.eval_expr(level, env)?.format_output();
                out.push(RenderedViewItem::StatusDot {
                    label: lbl,
                    level: lvl,
                });
            }
            HirViewItem::KeyValueList { title, pairs } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rows) = rt.eval_expr(pairs, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        pairs.span,
                        "key_value_list(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::KeyValueList {
                    title: t,
                    pairs: rows,
                });
            }
            HirViewItem::ProgressRing { label, percent } => {
                let lbl = rt.eval_expr(label, env)?.format_output();
                let Value::I64(pct) = rt.eval_expr(percent, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        percent.span,
                        "progress_ring(...) requiere i64",
                    ));
                };
                out.push(RenderedViewItem::ProgressRing {
                    label: lbl,
                    percent: pct,
                });
            }
            HirViewItem::Timeline { title, events } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(evs) = rt.eval_expr(events, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        events.span,
                        "timeline(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::Timeline {
                    title: t,
                    events: evs,
                });
            }
            HirViewItem::BarChart {
                title,
                entries,
                unit,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rows) = rt.eval_expr(entries, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        entries.span,
                        "bar_chart(...) requiere List<String>",
                    ));
                };
                let u = rt.eval_expr(unit, env)?.format_output();
                out.push(RenderedViewItem::BarChart {
                    title: t,
                    entries: rows,
                    unit: u,
                });
            }
            HirViewItem::Callout { kind, title, body } => {
                let k = rt.eval_expr(kind, env)?.format_output();
                let t = rt.eval_expr(title, env)?.format_output();
                let b = rt.eval_expr(body, env)?.format_output();
                out.push(RenderedViewItem::Callout {
                    kind: k,
                    title: t,
                    body: b,
                });
            }
            HirViewItem::MetricGrid { title, items } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rows) = rt.eval_expr(items, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        "metric_grid(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::MetricGrid {
                    title: t,
                    items: rows,
                });
            }
            HirViewItem::LogStream { title, lines } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rows) = rt.eval_expr(lines, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        lines.span,
                        "log_stream(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::LogStream {
                    title: t,
                    lines: rows,
                });
            }
            HirViewItem::Heatmap { title, rows } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rs) = rt.eval_expr(rows, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        rows.span,
                        "heatmap(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::Heatmap { title: t, rows: rs });
            }
            HirViewItem::DiffView { title, lines } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(ls) = rt.eval_expr(lines, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        lines.span,
                        "diff_view(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::DiffView {
                    title: t,
                    lines: ls,
                });
            }
            HirViewItem::Flamegraph { title, frames } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(fs) = rt.eval_expr(frames, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        frames.span,
                        "flamegraph(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::Flamegraph {
                    title: t,
                    frames: fs,
                });
            }
            HirViewItem::CommandPalette {
                title,
                items,
                selected,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(its) = rt.eval_expr(items, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        "command_palette(...) requiere List<String>",
                    ));
                };
                let Value::I64(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "command_palette(...) requiere i64 en seleccionado",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::CommandPalette {
                    title: t,
                    items: its,
                    selected: sel.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::KanbanBoard { title, columns } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(cols) = rt.eval_expr(columns, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        columns.span,
                        "kanban_board(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::KanbanBoard {
                    title: t,
                    columns: cols,
                });
            }
            HirViewItem::AlertFeed {
                title,
                alerts,
                selected,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(als) = rt.eval_expr(alerts, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        alerts.span,
                        "alert_feed(...) requiere List<String>",
                    ));
                };
                let Value::I64(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "alert_feed(...) requiere i64 en alerta seleccionada",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::AlertFeed {
                    title: t,
                    alerts: als,
                    selected: sel.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::GanttChart { title, tasks } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(ts) = rt.eval_expr(tasks, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        tasks.span,
                        "gantt_chart(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::GanttChart {
                    title: t,
                    tasks: ts,
                });
            }
            HirViewItem::Checklist {
                title,
                items,
                selected,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(its) = rt.eval_expr(items, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        items.span,
                        "checklist(...) requiere List<String>",
                    ));
                };
                let Value::I64(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "checklist(...) requiere i64 en elemento seleccionado",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::Checklist {
                    title: t,
                    items: its,
                    selected: sel.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::SparkBar { title, bars } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(bs) = rt.eval_expr(bars, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        bars.span,
                        "spark_bar(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::SparkBar { title: t, bars: bs });
            }
            HirViewItem::StepLog {
                title,
                steps,
                selected,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(st) = rt.eval_expr(steps, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        steps.span,
                        "step_log(...) requiere List<String>",
                    ));
                };
                let Value::I64(sel) = rt.eval_expr(selected, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        selected.span,
                        "step_log(...) requiere i64 en paso seleccionado",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::StepLog {
                    title: t,
                    steps: st,
                    selected: sel.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::HexDump { title, rows } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rs) = rt.eval_expr(rows, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        rows.span,
                        "hex_dump(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::HexDump { title: t, rows: rs });
            }
            HirViewItem::FilterBar {
                title,
                filters,
                active_idx,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(flts) = rt.eval_expr(filters, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        filters.span,
                        "filter_bar(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "filter_bar(...) requiere i64 en filtro activo",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::FilterBar {
                    title: t,
                    filters: flts,
                    active_idx: act.max(0) as usize,
                    action_prefix: pref,
                });
            }
        }
    }
    Ok(())
}

/// Evaluates a pure String expression (used when lowering declarative `view` blocks to UI IR).
pub fn eval_pure_string(mir: &MirProgram, expr: &HirExpr) -> Result<String, Diagnostic> {
    let mut store = MemoryKvStore::default();
    let net = OfflineNetClient;
    let mut inputs = HashMap::new();
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 10_000,
        store: &mut store,
        net: &net,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
    };
    let mut env = HashMap::new();
    Ok(rt.eval_expr(expr, &mut env)?.format_output())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderedViewItem {
    Heading(String),
    Text(String),
    Button {
        label: String,
        action_id: String,
    },
    Input {
        label: String,
        placeholder: String,
        input_id: String,
    },
    Row(Vec<RenderedViewItem>),
    Card {
        title: String,
        items: Vec<RenderedViewItem>,
    },
    Badge(String),
    Divider,
    Progress {
        label: String,
        percent: i64,
    },
    CheckBox {
        label: String,
        checked: bool,
        action_id: String,
    },
    Slider {
        label: String,
        value: i64,
        min: i64,
        max: i64,
        action_id: String,
    },
    Tabs {
        labels: Vec<String>,
        active: usize,
        action_prefix: String,
    },
    VirtualList {
        label: String,
        items: Vec<String>,
        viewport_height: i64,
    },
    Select {
        label: String,
        options: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    Banner {
        kind: String,
        text: String,
    },
    Stat {
        label: String,
        value: String,
        delta: String,
    },
    Toggle {
        label: String,
        on: bool,
        action_id: String,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<String>,
    },
    CodeBlock(String),
    Chip {
        label: String,
        selected: bool,
        action_id: String,
    },
    Modal {
        title: String,
        visible: bool,
        close_action_id: String,
        items: Vec<RenderedViewItem>,
    },
    Accordion {
        title: String,
        expanded: bool,
        toggle_action_id: String,
        items: Vec<RenderedViewItem>,
    },
    Toast {
        kind: String,
        text: String,
        visible: bool,
        dismiss_action_id: String,
    },
    Breadcrumb {
        items: Vec<String>,
        action_prefix: String,
    },
    Pagination {
        page: i64,
        total_pages: i64,
        action_prefix: String,
    },
    Stepper {
        steps: Vec<String>,
        active_step: usize,
        action_prefix: String,
    },
    TreeView {
        label: String,
        nodes: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    Gauge {
        label: String,
        value: i64,
        max: i64,
        unit: String,
    },
    SplitPane {
        ratio_pct: i64,
        left: Vec<RenderedViewItem>,
        right: Vec<RenderedViewItem>,
    },
    Sparkline {
        label: String,
        samples: Vec<i64>,
        unit: String,
    },
    TagGroup {
        label: String,
        tags: Vec<String>,
        active_idx: i64,
        action_prefix: String,
    },
    StatusDot {
        label: String,
        level: String,
    },
    KeyValueList {
        title: String,
        pairs: Vec<String>,
    },
    ProgressRing {
        label: String,
        percent: i64,
    },
    Timeline {
        title: String,
        events: Vec<String>,
    },
    BarChart {
        title: String,
        entries: Vec<String>,
        unit: String,
    },
    Callout {
        kind: String,
        title: String,
        body: String,
    },
    MetricGrid {
        title: String,
        items: Vec<String>,
    },
    LogStream {
        title: String,
        lines: Vec<String>,
    },
    Heatmap {
        title: String,
        rows: Vec<String>,
    },
    DiffView {
        title: String,
        lines: Vec<String>,
    },
    Flamegraph {
        title: String,
        frames: Vec<String>,
    },
    CommandPalette {
        title: String,
        items: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    KanbanBoard {
        title: String,
        columns: Vec<String>,
    },
    AlertFeed {
        title: String,
        alerts: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    GanttChart {
        title: String,
        tasks: Vec<String>,
    },
    Checklist {
        title: String,
        items: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    SparkBar {
        title: String,
        bars: Vec<String>,
    },
    StepLog {
        title: String,
        steps: Vec<String>,
        selected: usize,
        action_prefix: String,
    },
    HexDump {
        title: String,
        rows: Vec<String>,
    },
    FilterBar {
        title: String,
        filters: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
}

/// Live reactive runtime executing a `.nex` `app` block's `state`, `on` handlers, and pure `view`.
#[derive(Debug)]
pub struct AppRuntime {
    mir: MirProgram,
    app_index: usize,
    env: HashMap<SymbolId, Value>,
    store: Box<dyn KvStore>,
    net: Box<dyn NetClient>,
    inputs: HashMap<String, String>,
}

impl AppRuntime {
    pub fn new(mir: MirProgram, app_index: usize) -> Result<Self, Diagnostic> {
        Self::with_host(
            mir,
            app_index,
            Box::new(MemoryKvStore::default()),
            Box::new(OfflineNetClient),
        )
    }

    pub fn with_store(
        mir: MirProgram,
        app_index: usize,
        store: Box<dyn KvStore>,
    ) -> Result<Self, Diagnostic> {
        Self::with_host(mir, app_index, store, Box::new(OfflineNetClient))
    }

    pub fn with_host(
        mir: MirProgram,
        app_index: usize,
        mut store: Box<dyn KvStore>,
        net: Box<dyn NetClient>,
    ) -> Result<Self, Diagnostic> {
        let app: &HirApp = mir.hir.apps.get(app_index).ok_or_else(|| {
            Diagnostic::error("NX300", Span::zero(), "bloque 'app' no encontrado")
        })?;
        let mut env = HashMap::new();
        let mut inputs = HashMap::new();
        {
            let mut rt = Runtime {
                hir: &mir.hir,
                output: Vec::new(),
                steps: 0,
                max_steps: 50_000,
                store: store.as_mut(),
                net: net.as_ref(),
                inputs: &mut inputs,
                channels: Vec::new(),
                cancel_tokens: Vec::new(),
                pending_return: None,
            };
            for st in &app.states {
                let val = rt.eval_expr(&st.init, &mut env)?;
                env.insert(st.symbol, val);
            }
        }
        Ok(Self {
            mir,
            app_index,
            env,
            store,
            net,
            inputs,
        })
    }

    pub fn app_name(&self) -> &str {
        &self.mir.hir.apps[self.app_index].name
    }

    /// Evaluates optional reactive `theme high_contrast(...)` and `theme rtl(...)` expressions.
    pub fn eval_theme(&self) -> (bool, bool) {
        let app = &self.mir.hir.apps[self.app_index];
        if app.high_contrast.is_none() && app.rtl.is_none() {
            return (false, false);
        }
        let mut store = MemoryKvStore::default();
        let net = OfflineNetClient;
        let mut inputs = self.inputs.clone();
        let mut rt = Runtime {
            hir: &self.mir.hir,
            output: Vec::new(),
            steps: 0,
            max_steps: 10_000,
            store: &mut store,
            net: &net,
            inputs: &mut inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
        };
        let mut env = self.env.clone();
        let hc = app
            .high_contrast
            .as_ref()
            .and_then(|e| rt.eval_expr(e, &mut env).ok())
            .is_some_and(|v| matches!(v, Value::Bool(true)));
        let rtl = app
            .rtl
            .as_ref()
            .and_then(|e| rt.eval_expr(e, &mut env).ok())
            .is_some_and(|v| matches!(v, Value::Bool(true)));
        (hc, rtl)
    }

    pub fn set_input(&mut self, input_id: &str, value: String) {
        self.inputs.insert(input_id.to_string(), value);
    }

    pub fn inputs(&self) -> &HashMap<String, String> {
        &self.inputs
    }

    /// Hot-reloads the compiled `MirProgram` for this app while preserving the live values
    /// of every `state` variable whose `(name, ty)` matches in the reloaded app.
    /// Returns the number of preserved state fields.
    pub fn reload_preserving_state(&mut self, new_mir: MirProgram) -> Result<usize, Diagnostic> {
        let old_app = &self.mir.hir.apps[self.app_index];
        let mut saved_by_name: HashMap<(String, TypeId), Value> = HashMap::new();
        for st in &old_app.states {
            if let Some(val) = self.env.get(&st.symbol) {
                saved_by_name.insert((st.name.clone(), st.ty), val.clone());
            }
        }

        let new_app_index = new_mir
            .hir
            .apps
            .iter()
            .position(|a| a.name == old_app.name)
            .unwrap_or(0);
        let new_app = new_mir.hir.apps.get(new_app_index).ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                Span::zero(),
                "bloque 'app' no encontrado tras hot reload",
            )
        })?;

        let mut new_env = HashMap::new();
        let mut preserved = 0usize;
        {
            let mut rt = Runtime {
                hir: &new_mir.hir,
                output: Vec::new(),
                steps: 0,
                max_steps: 50_000,
                store: self.store.as_mut(),
                net: self.net.as_ref(),
                inputs: &mut self.inputs,
                channels: Vec::new(),
                cancel_tokens: Vec::new(),
                pending_return: None,
            };
            for st in &new_app.states {
                if let Some(old_val) = saved_by_name.remove(&(st.name.clone(), st.ty)) {
                    new_env.insert(st.symbol, old_val);
                    preserved += 1;
                } else {
                    let val = rt.eval_expr(&st.init, &mut new_env)?;
                    new_env.insert(st.symbol, val);
                }
            }
        }

        self.mir = new_mir;
        self.app_index = new_app_index;
        self.env = new_env;
        Ok(preserved)
    }

    /// Executes the `.nex` `on "<action_id>"` handler, updating reactive state deterministically.
    pub fn dispatch(&mut self, action_id: &str) -> Result<bool, Diagnostic> {
        let handlers = &self.mir.hir.apps[self.app_index].handlers;
        let Some(handler) = handlers.iter().find(|h| h.action_id == action_id) else {
            return Ok(false);
        };
        let mut rt = Runtime {
            hir: &self.mir.hir,
            output: Vec::new(),
            steps: 0,
            max_steps: 50_000,
            store: self.store.as_mut(),
            net: self.net.as_ref(),
            inputs: &mut self.inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
        };
        let _ = rt.exec_stmts(&handler.body, &mut self.env)?;
        Ok(true)
    }

    /// Evaluates the pure `.nex` `view` block against the current live reactive state.
    pub fn render_view(&self) -> Result<Vec<RenderedViewItem>, Diagnostic> {
        let app = &self.mir.hir.apps[self.app_index];
        // Pure views cannot call db_put/db_get/http_status (enforced by sema FR-03)
        let mut dummy_store = MemoryKvStore::default();
        let dummy_net = OfflineNetClient;
        let mut view_inputs = self.inputs.clone();
        let mut rt = Runtime {
            hir: &self.mir.hir,
            output: Vec::new(),
            steps: 0,
            max_steps: 50_000,
            store: &mut dummy_store,
            net: &dummy_net,
            inputs: &mut view_inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
        };
        let mut env_snapshot = self.env.clone();
        let mut out = Vec::with_capacity(app.view_items.len());
        eval_view_items_into(&mut rt, &app.view_items, &mut env_snapshot, &mut out)?;
        Ok(out)
    }
}

#[derive(Debug, Clone)]
struct ChannelState {
    capacity: usize,
    queue: VecDeque<Value>,
    closed: bool,
}

#[derive(Debug, Clone, Copy)]
struct CancelTokenState {
    cancelled: bool,
    parent: Option<usize>,
}

struct Runtime<'a> {
    hir: &'a HirProgram,
    output: Vec<String>,
    steps: usize,
    max_steps: usize,
    store: &'a mut dyn KvStore,
    net: &'a dyn NetClient,
    inputs: &'a mut HashMap<String, String>,
    channels: Vec<ChannelState>,
    cancel_tokens: Vec<CancelTokenState>,
    pending_return: Option<Value>,
}

enum ExecFlow {
    Next,
    Return(Value),
    Break,
    Continue,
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
    ) -> Result<ExecFlow, Diagnostic> {
        match self.exec_stmts_inner(stmts, env) {
            Ok(flow) => Ok(flow),
            Err(d) => {
                if let Some(rv) = self.pending_return.take() {
                    Ok(ExecFlow::Return(rv))
                } else {
                    Err(d)
                }
            }
        }
    }

    fn exec_stmts_inner(
        &mut self,
        stmts: &[HirStmt],
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<ExecFlow, Diagnostic> {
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
                HirStmtKind::IndexAssign {
                    symbol,
                    index,
                    expr,
                    ..
                } => {
                    let idx_val = self.eval_expr(index, env)?;
                    let new_val = self.eval_expr(expr, env)?;
                    let slot = env.get_mut(symbol).ok_or_else(|| {
                        Diagnostic::error("NX400", stmt.span, "colección sin valor en runtime")
                    })?;
                    match (slot, idx_val, new_val) {
                        (Value::MapStringI64(m), Value::String(k), Value::I64(v)) => {
                            m.insert(k, v);
                        }
                        (Value::MapStringF64(m), Value::String(k), Value::F64(v)) => {
                            m.insert(k, v);
                        }
                        (Value::MapStringBool(m), Value::String(k), Value::Bool(v)) => {
                            m.insert(k, v);
                        }
                        (Value::MapStringString(m), Value::String(k), Value::String(v)) => {
                            m.insert(k, v);
                        }
                        (Value::ListI64(xs), Value::I64(i), Value::I64(v)) => {
                            let Ok(u) = usize::try_from(i) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice negativo fuera de rango: {i}"),
                                ));
                            };
                            let Some(elem) = xs.get_mut(u) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice {i} fuera de rango (len={})", xs.len()),
                                ));
                            };
                            *elem = v;
                        }
                        (Value::ListF64(xs), Value::I64(i), Value::F64(v)) => {
                            let Ok(u) = usize::try_from(i) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice negativo fuera de rango: {i}"),
                                ));
                            };
                            let Some(elem) = xs.get_mut(u) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice {i} fuera de rango (len={})", xs.len()),
                                ));
                            };
                            *elem = v;
                        }
                        (Value::ListBool(xs), Value::I64(i), Value::Bool(v)) => {
                            let Ok(u) = usize::try_from(i) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice negativo fuera de rango: {i}"),
                                ));
                            };
                            let Some(elem) = xs.get_mut(u) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice {i} fuera de rango (len={})", xs.len()),
                                ));
                            };
                            *elem = v;
                        }
                        (Value::ListString(xs), Value::I64(i), Value::String(v)) => {
                            let Ok(u) = usize::try_from(i) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice negativo fuera de rango: {i}"),
                                ));
                            };
                            let Some(elem) = xs.get_mut(u) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice {i} fuera de rango (len={})", xs.len()),
                                ));
                            };
                            *elem = v;
                        }
                        (Value::ListStruct(xs), Value::I64(i), v @ Value::Struct { .. })
                        | (Value::ListEnum(xs), Value::I64(i), v @ Value::Enum { .. }) => {
                            let Ok(u) = usize::try_from(i) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice negativo fuera de rango: {i}"),
                                ));
                            };
                            let Some(elem) = xs.get_mut(u) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    stmt.span,
                                    format!("índice {i} fuera de rango (len={})", xs.len()),
                                ));
                            };
                            *elem = v;
                        }
                        _ => {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "tipos incompatibles en asignación indexada",
                            ));
                        }
                    }
                }
                HirStmtKind::FieldAssign {
                    symbol,
                    field,
                    expr,
                    ..
                } => {
                    let new_val = self.eval_expr(expr, env)?;
                    let slot = env.get_mut(symbol).ok_or_else(|| {
                        Diagnostic::error("NX400", stmt.span, "struct sin valor en runtime")
                    })?;
                    let Value::Struct { fields, .. } = slot else {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            "asignación de campo requiere struct",
                        ));
                    };
                    fields.insert(field.clone(), new_val);
                }
                HirStmtKind::Print(expr) => {
                    let v = self.eval_expr(expr, env)?;
                    self.output.push(v.format_output());
                }
                HirStmtKind::Assert(expr) => {
                    let Value::Bool(cond) = self.eval_expr(expr, env)? else {
                        return Err(Diagnostic::error("NX300", expr.span, "assert espera bool"));
                    };
                    if !cond {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            "asercíon fallida: assert(false)",
                        ));
                    }
                }
                HirStmtKind::AssertEq { left, right } => {
                    let lv = self.eval_expr(left, env)?;
                    let rv = self.eval_expr(right, env)?;
                    let equal = match (&lv, &rv) {
                        (Value::F64(a), Value::F64(b)) => f64::from_bits(*a) == f64::from_bits(*b),
                        _ => lv == rv,
                    };
                    if !equal {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "assert_eq falló: '{}' != '{}'",
                                lv.format_output(),
                                rv.format_output()
                            ),
                        ));
                    }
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
                    match self.exec_stmts(branch, env)? {
                        ExecFlow::Next => {}
                        other => return Ok(other),
                    }
                }
                HirStmtKind::While { .. }
                | HirStmtKind::For { .. }
                | HirStmtKind::ForRange { .. }
                | HirStmtKind::Match { .. } => match self.exec_compound_stmt(stmt, env)? {
                    ExecFlow::Next => {}
                    other => return Ok(other),
                },
                HirStmtKind::Break => return Ok(ExecFlow::Break),
                HirStmtKind::Continue => return Ok(ExecFlow::Continue),
                HirStmtKind::Scope(stmts) => match self.exec_stmts(stmts, env)? {
                    ExecFlow::Next => {}
                    other => return Ok(other),
                },
                HirStmtKind::Spawn(body) => {
                    let mut task_env = env.clone();
                    let _ = self.exec_stmts(body, &mut task_env)?;
                }
                HirStmtKind::Return(opt) => {
                    let val = match opt {
                        Some(e) => self.eval_expr(e, env)?,
                        None => Value::Unit,
                    };
                    return Ok(ExecFlow::Return(val));
                }
                HirStmtKind::Expr(expr) => {
                    let _ = self.eval_expr(expr, env)?;
                }
            }
        }
        Ok(ExecFlow::Next)
    }

    #[inline(never)]
    fn exec_compound_stmt(
        &mut self,
        stmt: &HirStmt,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<ExecFlow, Diagnostic> {
        match &stmt.kind {
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => loop {
                self.tick(stmt.span)?;
                for inv in invariants {
                    let Value::Bool(ok) = self.eval_expr(inv, env)? else {
                        return Err(Diagnostic::error("NX300", inv.span, "invariant no bool"));
                    };
                    if !ok {
                        return Err(Diagnostic::error(
                            "NX300",
                            inv.span,
                            "violación de contrato 'invariant' en bucle while",
                        ));
                    }
                }
                let Value::Bool(c) = self.eval_expr(cond, env)? else {
                    return Err(Diagnostic::error("NX300", cond.span, "condición no bool"));
                };
                if !c {
                    break;
                }
                let dec_before = if let Some(dec) = decreases {
                    let Value::I64(v) = self.eval_expr(dec, env)? else {
                        return Err(Diagnostic::error("NX300", dec.span, "decreases no i64"));
                    };
                    if v < 0 {
                        return Err(Diagnostic::error(
                            "NX300",
                            dec.span,
                            "violación de contrato 'decreases' (< 0) en bucle while",
                        ));
                    }
                    Some(v)
                } else {
                    None
                };
                match self.exec_stmts(body, env)? {
                    ExecFlow::Next | ExecFlow::Continue => {
                        if let (Some(dec), Some(prev)) = (decreases, dec_before) {
                            let Value::I64(after) = self.eval_expr(dec, env)? else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    dec.span,
                                    "decreases no i64",
                                ));
                            };
                            if after >= prev {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    dec.span,
                                    "violación de contrato 'decreases' (no decrece estrictamente) en bucle while",
                                ));
                            }
                        }
                    }
                    ExecFlow::Break => break,
                    ExecFlow::Return(v) => return Ok(ExecFlow::Return(v)),
                }
            },
            HirStmtKind::For {
                var, iter, body, ..
            } => {
                let items: Vec<Value> = match self.eval_expr(iter, env)? {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    Value::MapStringI64(m) => m.into_keys().map(Value::String).collect(),
                    Value::MapStringF64(m) => m.into_keys().map(Value::String).collect(),
                    Value::MapStringBool(m) => m.into_keys().map(Value::String).collect(),
                    Value::MapStringString(m) => m.into_keys().map(Value::String).collect(),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            iter.span,
                            "iterable inválido en 'for'",
                        ));
                    }
                };
                for item in items {
                    self.tick(stmt.span)?;
                    env.insert(*var, item);
                    match self.exec_stmts(body, env)? {
                        ExecFlow::Next | ExecFlow::Continue => {}
                        ExecFlow::Break => break,
                        ExecFlow::Return(v) => return Ok(ExecFlow::Return(v)),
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
                let Value::I64(start_v) = self.eval_expr(start, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        start.span,
                        "inicio de rango en 'for' requiere i64",
                    ));
                };
                let Value::I64(end_v) = self.eval_expr(end, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        end.span,
                        "fin de rango en 'for' requiere i64",
                    ));
                };
                let mut cur = start_v;
                loop {
                    let in_bounds = if *inclusive {
                        cur <= end_v
                    } else {
                        cur < end_v
                    };
                    if !in_bounds {
                        break;
                    }
                    self.tick(stmt.span)?;
                    env.insert(*var, Value::I64(cur));
                    match self.exec_stmts(body, env)? {
                        ExecFlow::Next | ExecFlow::Continue => {}
                        ExecFlow::Break => break,
                        ExecFlow::Return(v) => return Ok(ExecFlow::Return(v)),
                    }
                    if *inclusive && cur == end_v {
                        break;
                    }
                    cur += 1;
                }
            }
            HirStmtKind::Match { scrutinee, arms } => {
                let val = self.eval_expr(scrutinee, env)?;
                for arm in arms {
                    let mut bind_sids = Vec::new();
                    let prev: Vec<(SymbolId, Option<Value>)> = if arm.guard.is_some() {
                        collect_pattern_bindings(&arm.pattern, &mut bind_sids);
                        bind_sids
                            .iter()
                            .map(|s| (*s, env.get(s).cloned()))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if bind_match_pattern(&val, &arm.pattern, env) {
                        if let Some(g) = &arm.guard {
                            let Value::Bool(ok) = self.eval_expr(g, env)? else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    g.span,
                                    "guarda 'if' en rama match requiere bool",
                                ));
                            };
                            if !ok {
                                for (s, p) in prev {
                                    if let Some(pv) = p {
                                        env.insert(s, pv);
                                    } else {
                                        env.remove(&s);
                                    }
                                }
                                continue;
                            }
                        }
                        match self.exec_stmts(&arm.body, env)? {
                            ExecFlow::Next => {}
                            other => return Ok(other),
                        }
                        break;
                    }
                }
            }
            _ => {}
        }
        Ok(ExecFlow::Next)
    }

    #[inline(never)]
    fn eval_expr(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        self.tick(expr.span)?;
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(Value::I64(*v)),
            HirExprKind::FloatLit(bits) => Ok(Value::F64(*bits)),
            HirExprKind::BoolLit(b) => Ok(Value::Bool(*b)),
            HirExprKind::StringLit(s) => Ok(Value::String(s.clone())),
            HirExprKind::NoneLit => match expr.ty {
                TypeId::OptionString => Ok(Value::OptionString(None)),
                TypeId::OptionF64 => Ok(Value::OptionF64(None)),
                TypeId::OptionBool => Ok(Value::OptionBool(None)),
                TypeId::OptionStruct(_) => Ok(Value::OptionStruct(None)),
                TypeId::OptionEnum(_) => Ok(Value::OptionEnum(None)),
                _ => Ok(Value::OptionI64(None)),
            },
            HirExprKind::Some(_)
            | HirExprKind::Ok(_)
            | HirExprKind::Err(_)
            | HirExprKind::Try(_) => self.eval_wrapper_expr(expr, env),
            HirExprKind::ListLit(_)
            | HirExprKind::MapLit(_)
            | HirExprKind::Index { .. }
            | HirExprKind::Len(_)
            | HirExprKind::ToString(_)
            | HirExprKind::DbPut { .. }
            | HirExprKind::DbGet(_)
            | HirExprKind::HttpStatus(_)
            | HirExprKind::StructInit { .. }
            | HirExprKind::FieldAccess { .. }
            | HirExprKind::EnumVariant { .. } => self.eval_container_expr(expr, env),
            HirExprKind::Builtin { op, args } => {
                self.eval_builtin(*op, args, expr.ty, expr.span, env)
            }
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let Value::Bool(b) = self.eval_expr(cond, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "condición de expresión 'if' requiere bool",
                    ));
                };
                if b {
                    self.eval_expr(then_expr, env)
                } else {
                    self.eval_expr(else_expr, env)
                }
            }
            HirExprKind::MatchExpr { scrutinee, arms } => {
                self.eval_match_expr(scrutinee, arms, expr.span, env)
            }
            HirExprKind::ListMap { .. }
            | HirExprKind::ListFilter { .. }
            | HirExprKind::ListAny { .. }
            | HirExprKind::ListAll { .. }
            | HirExprKind::ListFind { .. }
            | HirExprKind::ListFold { .. } => self.eval_list_hof(expr, env),
            HirExprKind::InoutVar(sid) => env.get(sid).cloned().ok_or_else(|| {
                Diagnostic::error("NX400", expr.span, "variable 'inout' sin valor en runtime")
            }),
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
                    (UnaryOp::Neg, Value::F64(bits)) => {
                        Ok(Value::F64((-f64::from_bits(bits)).to_bits()))
                    }
                    (UnaryOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "error de tipo unario",
                    )),
                }
            }
            HirExprKind::Binary { op, left, right } => {
                self.eval_binary(*op, left, right, expr.span, env)
            }
            HirExprKind::Call { callee, args } => self.eval_call(*callee, args, env),
        }
    }

    #[inline(never)]
    fn eval_wrapper_expr(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match &expr.kind {
            HirExprKind::Some(inner) => match self.eval_expr(inner, env)? {
                Value::I64(v) => Ok(Value::OptionI64(Some(v))),
                Value::F64(b) => Ok(Value::OptionF64(Some(b))),
                Value::Bool(b) => Ok(Value::OptionBool(Some(b))),
                Value::String(s) => Ok(Value::OptionString(Some(s))),
                v @ Value::Struct { .. } => Ok(Value::OptionStruct(Some(Box::new(v)))),
                v @ Value::Enum { .. } => Ok(Value::OptionEnum(Some(Box::new(v)))),
                _ => Err(Diagnostic::error(
                    "NX300",
                    inner.span,
                    "Some espera i64, f64, bool, String, struct o enum",
                )),
            },
            HirExprKind::Ok(inner) => match self.eval_expr(inner, env)? {
                Value::I64(v) => Ok(Value::ResultI64(Ok(v))),
                Value::F64(b) => Ok(Value::ResultF64(Ok(b))),
                Value::Bool(b) => Ok(Value::ResultBool(Ok(b))),
                Value::String(s) => Ok(Value::ResultString(Ok(s))),
                v @ Value::Struct { .. } => Ok(Value::ResultStruct(Ok(Box::new(v)))),
                v @ Value::Enum { .. } => Ok(Value::ResultEnum(Ok(Box::new(v)))),
                _ => Err(Diagnostic::error(
                    "NX300",
                    inner.span,
                    "Ok espera i64, f64, bool, String, struct o enum",
                )),
            },
            HirExprKind::Err(inner) => {
                let Value::String(s) = self.eval_expr(inner, env)? else {
                    return Err(Diagnostic::error("NX300", inner.span, "Err espera String"));
                };
                match expr.ty {
                    TypeId::ResultF64 => Ok(Value::ResultF64(Err(s))),
                    TypeId::ResultBool => Ok(Value::ResultBool(Err(s))),
                    TypeId::ResultString => Ok(Value::ResultString(Err(s))),
                    TypeId::ResultStruct(_) => Ok(Value::ResultStruct(Err(s))),
                    TypeId::ResultEnum(_) => Ok(Value::ResultEnum(Err(s))),
                    _ => Ok(Value::ResultI64(Err(s))),
                }
            }
            HirExprKind::Try(inner) => match self.eval_expr(inner, env)? {
                Value::OptionI64(Some(v)) | Value::ResultI64(Ok(v)) => Ok(Value::I64(v)),
                Value::OptionF64(Some(b)) | Value::ResultF64(Ok(b)) => Ok(Value::F64(b)),
                Value::OptionBool(Some(b)) | Value::ResultBool(Ok(b)) => Ok(Value::Bool(b)),
                Value::OptionString(Some(s)) | Value::ResultString(Ok(s)) => Ok(Value::String(s)),
                Value::OptionStruct(Some(v))
                | Value::OptionEnum(Some(v))
                | Value::ResultStruct(Ok(v))
                | Value::ResultEnum(Ok(v)) => Ok(*v),
                Value::OptionI64(None) => {
                    self.pending_return = Some(Value::OptionI64(None));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::OptionF64(None) => {
                    self.pending_return = Some(Value::OptionF64(None));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::OptionBool(None) => {
                    self.pending_return = Some(Value::OptionBool(None));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::OptionString(None) => {
                    self.pending_return = Some(Value::OptionString(None));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::OptionStruct(None) => {
                    self.pending_return = Some(Value::OptionStruct(None));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::OptionEnum(None) => {
                    self.pending_return = Some(Value::OptionEnum(None));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::ResultI64(Err(e)) => {
                    self.pending_return = Some(Value::ResultI64(Err(e)));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::ResultF64(Err(e)) => {
                    self.pending_return = Some(Value::ResultF64(Err(e)));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::ResultBool(Err(e)) => {
                    self.pending_return = Some(Value::ResultBool(Err(e)));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::ResultString(Err(e)) => {
                    self.pending_return = Some(Value::ResultString(Err(e)));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::ResultStruct(Err(e)) => {
                    self.pending_return = Some(Value::ResultStruct(Err(e)));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                Value::ResultEnum(Err(e)) => {
                    self.pending_return = Some(Value::ResultEnum(Err(e)));
                    Err(Diagnostic::error("NX300", expr.span, "try short-circuit"))
                }
                _ => Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    "operador '?' requiere Option o Result",
                )),
            },
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_container_expr(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match &expr.kind {
            HirExprKind::ListLit(elems) => match expr.ty {
                TypeId::ListString => {
                    let mut out = Vec::with_capacity(elems.len());
                    for el in elems {
                        let Value::String(s) = self.eval_expr(el, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                "elemento de lista no String",
                            ));
                        };
                        out.push(s);
                    }
                    Ok(Value::ListString(out))
                }
                TypeId::ListF64 => {
                    let mut out = Vec::with_capacity(elems.len());
                    for el in elems {
                        let Value::F64(b) = self.eval_expr(el, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                "elemento de lista no f64",
                            ));
                        };
                        out.push(b);
                    }
                    Ok(Value::ListF64(out))
                }
                TypeId::ListBool => {
                    let mut out = Vec::with_capacity(elems.len());
                    for el in elems {
                        let Value::Bool(b) = self.eval_expr(el, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                "elemento de lista no bool",
                            ));
                        };
                        out.push(b);
                    }
                    Ok(Value::ListBool(out))
                }
                TypeId::ListStruct(_) => {
                    let mut out = Vec::with_capacity(elems.len());
                    for el in elems {
                        let v = self.eval_expr(el, env)?;
                        if !matches!(v, Value::Struct { .. }) {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                "elemento de lista no struct",
                            ));
                        }
                        out.push(v);
                    }
                    Ok(Value::ListStruct(out))
                }
                TypeId::ListEnum(_) => {
                    let mut out = Vec::with_capacity(elems.len());
                    for el in elems {
                        let v = self.eval_expr(el, env)?;
                        if !matches!(v, Value::Enum { .. }) {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                "elemento de lista no enum",
                            ));
                        }
                        out.push(v);
                    }
                    Ok(Value::ListEnum(out))
                }
                _ => {
                    let mut out = Vec::with_capacity(elems.len());
                    for el in elems {
                        let Value::I64(v) = self.eval_expr(el, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                "elemento de lista no i64",
                            ));
                        };
                        out.push(v);
                    }
                    Ok(Value::ListI64(out))
                }
            },
            HirExprKind::MapLit(entries) => match expr.ty {
                TypeId::MapStringString => {
                    let mut m = BTreeMap::new();
                    for (k, v) in entries {
                        let Value::String(ks) = self.eval_expr(k, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                k.span,
                                "clave map no es String",
                            ));
                        };
                        let Value::String(vs) = self.eval_expr(v, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                v.span,
                                "valor map no es String",
                            ));
                        };
                        m.insert(ks, vs);
                    }
                    Ok(Value::MapStringString(m))
                }
                TypeId::MapStringF64 => {
                    let mut m = BTreeMap::new();
                    for (k, v) in entries {
                        let Value::String(ks) = self.eval_expr(k, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                k.span,
                                "clave map no es String",
                            ));
                        };
                        let Value::F64(vf) = self.eval_expr(v, env)? else {
                            return Err(Diagnostic::error("NX300", v.span, "valor map no es f64"));
                        };
                        m.insert(ks, vf);
                    }
                    Ok(Value::MapStringF64(m))
                }
                TypeId::MapStringBool => {
                    let mut m = BTreeMap::new();
                    for (k, v) in entries {
                        let Value::String(ks) = self.eval_expr(k, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                k.span,
                                "clave map no es String",
                            ));
                        };
                        let Value::Bool(vb) = self.eval_expr(v, env)? else {
                            return Err(Diagnostic::error("NX300", v.span, "valor map no es bool"));
                        };
                        m.insert(ks, vb);
                    }
                    Ok(Value::MapStringBool(m))
                }
                _ => {
                    let mut m = BTreeMap::new();
                    for (k, v) in entries {
                        let Value::String(ks) = self.eval_expr(k, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                k.span,
                                "clave map no es String",
                            ));
                        };
                        let Value::I64(vi) = self.eval_expr(v, env)? else {
                            return Err(Diagnostic::error("NX300", v.span, "valor map no es i64"));
                        };
                        m.insert(ks, vi);
                    }
                    Ok(Value::MapStringI64(m))
                }
            },
            HirExprKind::Index { target, index } => {
                let target_val = self.eval_expr(target, env)?;
                let idx_val = self.eval_expr(index, env)?;
                match (target_val, idx_val) {
                    (Value::MapStringI64(m), Value::String(k)) => {
                        Ok(Value::OptionI64(m.get(&k).copied()))
                    }
                    (Value::MapStringF64(m), Value::String(k)) => {
                        Ok(Value::OptionF64(m.get(&k).copied()))
                    }
                    (Value::MapStringBool(m), Value::String(k)) => {
                        Ok(Value::OptionBool(m.get(&k).copied()))
                    }
                    (Value::MapStringString(m), Value::String(k)) => {
                        Ok(Value::OptionString(m.get(&k).cloned()))
                    }
                    (Value::ListI64(xs), Value::I64(idx)) => {
                        let Ok(u) = usize::try_from(idx) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice negativo fuera de rango: {idx}"),
                            ));
                        };
                        xs.get(u).copied().map(Value::I64).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice {idx} fuera de rango (len={})", xs.len()),
                            )
                        })
                    }
                    (Value::ListF64(xs), Value::I64(idx)) => {
                        let Ok(u) = usize::try_from(idx) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice negativo fuera de rango: {idx}"),
                            ));
                        };
                        xs.get(u).copied().map(Value::F64).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice {idx} fuera de rango (len={})", xs.len()),
                            )
                        })
                    }
                    (Value::ListBool(xs), Value::I64(idx)) => {
                        let Ok(u) = usize::try_from(idx) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice negativo fuera de rango: {idx}"),
                            ));
                        };
                        xs.get(u).copied().map(Value::Bool).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice {idx} fuera de rango (len={})", xs.len()),
                            )
                        })
                    }
                    (Value::ListString(xs), Value::I64(idx)) => {
                        let Ok(u) = usize::try_from(idx) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice negativo fuera de rango: {idx}"),
                            ));
                        };
                        xs.get(u).cloned().map(Value::String).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice {idx} fuera de rango (len={})", xs.len()),
                            )
                        })
                    }
                    (Value::ListStruct(xs) | Value::ListEnum(xs), Value::I64(idx)) => {
                        let Ok(u) = usize::try_from(idx) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice negativo fuera de rango: {idx}"),
                            ));
                        };
                        xs.get(u).cloned().ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("índice {idx} fuera de rango (len={})", xs.len()),
                            )
                        })
                    }
                    _ => Err(Diagnostic::error(
                        "NX300",
                        target.span,
                        "tipos incompatibles en indexación",
                    )),
                }
            }
            HirExprKind::Len(inner) => match self.eval_expr(inner, env)? {
                Value::ListI64(xs) => Ok(Value::I64(xs.len() as i64)),
                Value::ListF64(xs) => Ok(Value::I64(xs.len() as i64)),
                Value::ListBool(xs) => Ok(Value::I64(xs.len() as i64)),
                Value::ListString(xs) => Ok(Value::I64(xs.len() as i64)),
                Value::ListStruct(xs) | Value::ListEnum(xs) => Ok(Value::I64(xs.len() as i64)),
                Value::MapStringI64(m) => Ok(Value::I64(m.len() as i64)),
                Value::MapStringF64(m) => Ok(Value::I64(m.len() as i64)),
                Value::MapStringBool(m) => Ok(Value::I64(m.len() as i64)),
                Value::MapStringString(m) => Ok(Value::I64(m.len() as i64)),
                Value::String(s) => Ok(Value::I64(s.len() as i64)),
                Value::Bytes(bs) => Ok(Value::I64(bs.len() as i64)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    inner.span,
                    "len requiere List, Map, String o Bytes",
                )),
            },
            HirExprKind::ToString(inner) => {
                let v = self.eval_expr(inner, env)?;
                Ok(Value::String(v.format_output()))
            }
            HirExprKind::DbPut { key, value } => {
                let Value::String(k) = self.eval_expr(key, env)? else {
                    return Err(Diagnostic::error("NX300", key.span, "db_put espera String"));
                };
                let Value::I64(v) = self.eval_expr(value, env)? else {
                    return Err(Diagnostic::error("NX300", value.span, "db_put espera i64"));
                };
                self.store
                    .put(&k, v)
                    .map_err(|e| Diagnostic::error("NX500", expr.span, e))?;
                Ok(Value::I64(v))
            }
            HirExprKind::DbGet(key) => {
                let Value::String(k) = self.eval_expr(key, env)? else {
                    return Err(Diagnostic::error("NX300", key.span, "db_get espera String"));
                };
                let val = self
                    .store
                    .get(&k)
                    .map_err(|e| Diagnostic::error("NX500", expr.span, e))?;
                Ok(Value::OptionI64(val))
            }
            HirExprKind::HttpStatus(url) => {
                let Value::String(u) = self.eval_expr(url, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        url.span,
                        "http_status espera String",
                    ));
                };
                Ok(Value::ResultI64(self.net.get_status(&u)))
            }
            HirExprKind::StructInit { struct_id, fields } => {
                let mut map = BTreeMap::new();
                for (fname, fexpr) in fields {
                    let v = self.eval_expr(fexpr, env)?;
                    map.insert(fname.clone(), v);
                }
                Ok(Value::Struct {
                    id: *struct_id,
                    fields: map,
                })
            }
            HirExprKind::FieldAccess { target, field, .. } => {
                let Value::Struct { fields, .. } = self.eval_expr(target, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        target.span,
                        "se esperaba struct",
                    ));
                };
                fields.get(field).cloned().ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, format!("campo '{field}' inexistente"))
                })
            }
            HirExprKind::EnumVariant {
                enum_id,
                variant_idx,
                payload,
            } => {
                let en = &self.hir.enums[enum_id.0 as usize];
                let vname = &en.variants[*variant_idx as usize].name;
                let pv = match payload {
                    Some(pe) => Some(Box::new(self.eval_expr(pe, env)?)),
                    None => None,
                };
                Ok(Value::Enum {
                    id: *enum_id,
                    variant_idx: *variant_idx,
                    payload: pv,
                    display: format!("{}::{vname}", en.name),
                })
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_binary(
        &mut self,
        op: BinaryOp,
        left: &HirExpr,
        right: &HirExpr,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let Value::Bool(a) = self.eval_expr(left, env)? else {
                return Err(Diagnostic::error("NX300", left.span, "se esperaba bool"));
            };
            if op == BinaryOp::And && !a {
                return Ok(Value::Bool(false));
            }
            if op == BinaryOp::Or && a {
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
                .ok_or_else(|| Diagnostic::error("NX300", span, "overflow i64")),
            (BinaryOp::Add, Value::String(a), Value::String(b)) => {
                Ok(Value::String(format!("{a}{b}")))
            }
            (BinaryOp::Sub, Value::I64(a), Value::I64(b)) => a
                .checked_sub(b)
                .map(Value::I64)
                .ok_or_else(|| Diagnostic::error("NX300", span, "overflow i64")),
            (BinaryOp::Mul, Value::I64(a), Value::I64(b)) => a
                .checked_mul(b)
                .map(Value::I64)
                .ok_or_else(|| Diagnostic::error("NX300", span, "overflow i64")),
            (BinaryOp::Div, Value::I64(a), Value::I64(b)) => {
                if b == 0 {
                    return Err(Diagnostic::error("NX300", span, "división por cero"));
                }
                a.checked_div(b)
                    .map(Value::I64)
                    .ok_or_else(|| Diagnostic::error("NX300", span, "overflow i64"))
            }
            (BinaryOp::Rem, Value::I64(a), Value::I64(b)) => {
                if b == 0 {
                    return Err(Diagnostic::error("NX300", span, "módulo por cero"));
                }
                a.checked_rem(b)
                    .map(Value::I64)
                    .ok_or_else(|| Diagnostic::error("NX300", span, "overflow i64"))
            }
            (BinaryOp::Lt, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a < b)),
            (BinaryOp::Le, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a <= b)),
            (BinaryOp::Gt, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a > b)),
            (BinaryOp::Ge, Value::I64(a), Value::I64(b)) => Ok(Value::Bool(a >= b)),
            (BinaryOp::Add, Value::F64(a), Value::F64(b)) => Ok(Value::F64(
                (f64::from_bits(a) + f64::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Sub, Value::F64(a), Value::F64(b)) => Ok(Value::F64(
                (f64::from_bits(a) - f64::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Mul, Value::F64(a), Value::F64(b)) => Ok(Value::F64(
                (f64::from_bits(a) * f64::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Div, Value::F64(a), Value::F64(b)) => Ok(Value::F64(
                (f64::from_bits(a) / f64::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Lt, Value::F64(a), Value::F64(b)) => {
                Ok(Value::Bool(f64::from_bits(a) < f64::from_bits(b)))
            }
            (BinaryOp::Le, Value::F64(a), Value::F64(b)) => {
                Ok(Value::Bool(f64::from_bits(a) <= f64::from_bits(b)))
            }
            (BinaryOp::Gt, Value::F64(a), Value::F64(b)) => {
                Ok(Value::Bool(f64::from_bits(a) > f64::from_bits(b)))
            }
            (BinaryOp::Ge, Value::F64(a), Value::F64(b)) => {
                Ok(Value::Bool(f64::from_bits(a) >= f64::from_bits(b)))
            }
            (BinaryOp::Eq, Value::F64(a), Value::F64(b)) => {
                Ok(Value::Bool(f64::from_bits(a) == f64::from_bits(b)))
            }
            (BinaryOp::Ne, Value::F64(a), Value::F64(b)) => {
                Ok(Value::Bool(f64::from_bits(a) != f64::from_bits(b)))
            }
            (BinaryOp::Eq, a, b) => Ok(Value::Bool(a == b)),
            (BinaryOp::Ne, a, b) => Ok(Value::Bool(a != b)),
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                "tipos incompatibles en operación binaria",
            )),
        }
    }

    #[inline(never)]
    fn eval_call(
        &mut self,
        callee: FnId,
        args: &[HirExpr],
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        let func: &HirFn = &self.hir.functions[callee.0 as usize];
        let mut fn_env = HashMap::new();
        let mut inout_writebacks: Vec<(SymbolId, SymbolId)> = Vec::new();
        for ((param_id, _), arg_expr) in func.params.iter().zip(args.iter()) {
            if let HirExprKind::InoutVar(caller_sid) = arg_expr.kind {
                inout_writebacks.push((*param_id, caller_sid));
            }
            let val = self.eval_expr(arg_expr, env)?;
            fn_env.insert(*param_id, val);
        }
        for req in &func.requires {
            let Value::Bool(ok) = self.eval_expr(req, &mut fn_env)? else {
                return Err(Diagnostic::error(
                    "NX300",
                    req.span,
                    "contrato requires no booleano",
                ));
            };
            if !ok {
                return Err(Diagnostic::error(
                    "NX300",
                    req.span,
                    format!("violación de precondición 'requires' en '{}'", func.name),
                ));
            }
        }
        let ret = match self.exec_stmts(&func.body, &mut fn_env)? {
            ExecFlow::Return(v) => coerce_try_return_value(v, func.return_type),
            _ => Value::Unit,
        };
        if !func.ensures.is_empty() {
            if let Some(rsid) = func.result_symbol {
                fn_env.insert(rsid, ret.clone());
            }
            for ens in &func.ensures {
                let Value::Bool(ok) = self.eval_expr(ens, &mut fn_env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        ens.span,
                        "contrato ensures no booleano",
                    ));
                };
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        ens.span,
                        format!("violación de postcondición 'ensures' en '{}'", func.name),
                    ));
                }
            }
        }
        for (param_id, caller_sid) in inout_writebacks {
            if let Some(updated) = fn_env.remove(&param_id) {
                env.insert(caller_sid, updated);
            }
        }
        Ok(ret)
    }

    #[inline(never)]
    fn eval_match_expr(
        &mut self,
        scrutinee: &HirExpr,
        arms: &[nex_sema::HirMatchExprArm],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        let val = self.eval_expr(scrutinee, env)?;
        for arm in arms {
            let mut bind_sids = Vec::new();
            let prev: Vec<(SymbolId, Option<Value>)> = if arm.guard.is_some() {
                collect_pattern_bindings(&arm.pattern, &mut bind_sids);
                bind_sids
                    .iter()
                    .map(|s| (*s, env.get(s).cloned()))
                    .collect()
            } else {
                Vec::new()
            };
            if bind_match_pattern(&val, &arm.pattern, env) {
                if let Some(g) = &arm.guard {
                    let Value::Bool(ok) = self.eval_expr(g, env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            g.span,
                            "guarda 'if' en rama match requiere bool",
                        ));
                    };
                    if !ok {
                        for (s, p) in prev {
                            if let Some(pv) = p {
                                env.insert(s, pv);
                            } else {
                                env.remove(&s);
                            }
                        }
                        continue;
                    }
                }
                return self.eval_expr(&arm.body, env);
            }
        }
        Err(Diagnostic::error(
            "NX300",
            span,
            "expresión match sin rama coincidente en runtime",
        ))
    }

    #[inline(never)]
    fn eval_list_hof(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match &expr.kind {
            HirExprKind::ListMap {
                list, param, body, ..
            } => {
                let elems: Vec<Value> = match self.eval_expr(list, env)? {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            list.span,
                            "list_map espera List",
                        ));
                    }
                };
                match expr.ty {
                    TypeId::ListString => {
                        let mut out = Vec::with_capacity(elems.len());
                        for el in elems {
                            self.tick(body.span)?;
                            env.insert(*param, el);
                            let Value::String(s) = self.eval_expr(body, env)? else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    body.span,
                                    "list_map esperaba String",
                                ));
                            };
                            out.push(s);
                        }
                        Ok(Value::ListString(out))
                    }
                    TypeId::ListF64 => {
                        let mut out = Vec::with_capacity(elems.len());
                        for el in elems {
                            self.tick(body.span)?;
                            env.insert(*param, el);
                            let Value::F64(b) = self.eval_expr(body, env)? else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    body.span,
                                    "list_map esperaba f64",
                                ));
                            };
                            out.push(b);
                        }
                        Ok(Value::ListF64(out))
                    }
                    TypeId::ListBool => {
                        let mut out = Vec::with_capacity(elems.len());
                        for el in elems {
                            self.tick(body.span)?;
                            env.insert(*param, el);
                            let Value::Bool(b) = self.eval_expr(body, env)? else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    body.span,
                                    "list_map esperaba bool",
                                ));
                            };
                            out.push(b);
                        }
                        Ok(Value::ListBool(out))
                    }
                    TypeId::ListStruct(_) => {
                        let mut out = Vec::with_capacity(elems.len());
                        for el in elems {
                            self.tick(body.span)?;
                            env.insert(*param, el);
                            let v = self.eval_expr(body, env)?;
                            if !matches!(v, Value::Struct { .. }) {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    body.span,
                                    "list_map esperaba struct",
                                ));
                            }
                            out.push(v);
                        }
                        Ok(Value::ListStruct(out))
                    }
                    TypeId::ListEnum(_) => {
                        let mut out = Vec::with_capacity(elems.len());
                        for el in elems {
                            self.tick(body.span)?;
                            env.insert(*param, el);
                            let v = self.eval_expr(body, env)?;
                            if !matches!(v, Value::Enum { .. }) {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    body.span,
                                    "list_map esperaba enum",
                                ));
                            }
                            out.push(v);
                        }
                        Ok(Value::ListEnum(out))
                    }
                    _ => {
                        let mut out = Vec::with_capacity(elems.len());
                        for el in elems {
                            self.tick(body.span)?;
                            env.insert(*param, el);
                            let Value::I64(n) = self.eval_expr(body, env)? else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    body.span,
                                    "list_map esperaba i64",
                                ));
                            };
                            out.push(n);
                        }
                        Ok(Value::ListI64(out))
                    }
                }
            }
            HirExprKind::ListFilter {
                list, param, body, ..
            } => match self.eval_expr(list, env)? {
                Value::ListI64(xs) => {
                    let mut out = Vec::new();
                    for x in xs {
                        self.tick(body.span)?;
                        env.insert(*param, Value::I64(x));
                        let Value::Bool(keep) = self.eval_expr(body, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_filter esperaba bool",
                            ));
                        };
                        if keep {
                            out.push(x);
                        }
                    }
                    Ok(Value::ListI64(out))
                }
                Value::ListF64(xs) => {
                    let mut out = Vec::new();
                    for x in xs {
                        self.tick(body.span)?;
                        env.insert(*param, Value::F64(x));
                        let Value::Bool(keep) = self.eval_expr(body, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_filter esperaba bool",
                            ));
                        };
                        if keep {
                            out.push(x);
                        }
                    }
                    Ok(Value::ListF64(out))
                }
                Value::ListBool(xs) => {
                    let mut out = Vec::new();
                    for x in xs {
                        self.tick(body.span)?;
                        env.insert(*param, Value::Bool(x));
                        let Value::Bool(keep) = self.eval_expr(body, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_filter esperaba bool",
                            ));
                        };
                        if keep {
                            out.push(x);
                        }
                    }
                    Ok(Value::ListBool(out))
                }
                Value::ListString(xs) => {
                    let mut out = Vec::new();
                    for s in xs {
                        self.tick(body.span)?;
                        env.insert(*param, Value::String(s.clone()));
                        let Value::Bool(keep) = self.eval_expr(body, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_filter esperaba bool",
                            ));
                        };
                        if keep {
                            out.push(s);
                        }
                    }
                    Ok(Value::ListString(out))
                }
                Value::ListStruct(xs) => {
                    let mut out = Vec::new();
                    for s in xs {
                        self.tick(body.span)?;
                        env.insert(*param, s.clone());
                        let Value::Bool(keep) = self.eval_expr(body, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_filter esperaba bool",
                            ));
                        };
                        if keep {
                            out.push(s);
                        }
                    }
                    Ok(Value::ListStruct(out))
                }
                Value::ListEnum(xs) => {
                    let mut out = Vec::new();
                    for s in xs {
                        self.tick(body.span)?;
                        env.insert(*param, s.clone());
                        let Value::Bool(keep) = self.eval_expr(body, env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_filter esperaba bool",
                            ));
                        };
                        if keep {
                            out.push(s);
                        }
                    }
                    Ok(Value::ListEnum(out))
                }
                _ => Err(Diagnostic::error(
                    "NX300",
                    list.span,
                    "list_filter espera List",
                )),
            },
            HirExprKind::ListAny {
                list, param, body, ..
            } => {
                let elems: Vec<Value> = match self.eval_expr(list, env)? {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            list.span,
                            "list_any espera List",
                        ));
                    }
                };
                for elem in elems {
                    self.tick(body.span)?;
                    env.insert(*param, elem);
                    let Value::Bool(matched) = self.eval_expr(body, env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            body.span,
                            "list_any esperaba bool",
                        ));
                    };
                    if matched {
                        return Ok(Value::Bool(true));
                    }
                }
                Ok(Value::Bool(false))
            }
            HirExprKind::ListAll {
                list, param, body, ..
            } => {
                let elems: Vec<Value> = match self.eval_expr(list, env)? {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            list.span,
                            "list_all espera List",
                        ));
                    }
                };
                for elem in elems {
                    self.tick(body.span)?;
                    env.insert(*param, elem);
                    let Value::Bool(matched) = self.eval_expr(body, env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            body.span,
                            "list_all esperaba bool",
                        ));
                    };
                    if !matched {
                        return Ok(Value::Bool(false));
                    }
                }
                Ok(Value::Bool(true))
            }
            HirExprKind::ListFind {
                list, param, body, ..
            } => {
                let raw = self.eval_expr(list, env)?;
                let elems: Vec<Value> = match raw {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            list.span,
                            "list_find espera List",
                        ));
                    }
                };
                for elem in elems {
                    self.tick(body.span)?;
                    env.insert(*param, elem.clone());
                    let Value::Bool(matched) = self.eval_expr(body, env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            body.span,
                            "list_find esperaba bool",
                        ));
                    };
                    if matched {
                        return match elem {
                            Value::I64(n) => Ok(Value::OptionI64(Some(n))),
                            Value::F64(b) => Ok(Value::OptionF64(Some(b))),
                            Value::Bool(b) => Ok(Value::OptionBool(Some(b))),
                            Value::String(s) => Ok(Value::OptionString(Some(s))),
                            v @ Value::Struct { .. } => Ok(Value::OptionStruct(Some(Box::new(v)))),
                            v @ Value::Enum { .. } => Ok(Value::OptionEnum(Some(Box::new(v)))),
                            _ => Err(Diagnostic::error(
                                "NX300",
                                body.span,
                                "list_find tipo no soportado",
                            )),
                        };
                    }
                }
                match expr.ty {
                    TypeId::OptionF64 => Ok(Value::OptionF64(None)),
                    TypeId::OptionBool => Ok(Value::OptionBool(None)),
                    TypeId::OptionString => Ok(Value::OptionString(None)),
                    TypeId::OptionStruct(_) => Ok(Value::OptionStruct(None)),
                    TypeId::OptionEnum(_) => Ok(Value::OptionEnum(None)),
                    _ => Ok(Value::OptionI64(None)),
                }
            }
            HirExprKind::ListFold {
                list,
                init,
                acc,
                elem,
                body,
                ..
            } => {
                let elems: Vec<Value> = match self.eval_expr(list, env)? {
                    Value::ListI64(xs) => xs.into_iter().map(Value::I64).collect(),
                    Value::ListF64(xs) => xs.into_iter().map(Value::F64).collect(),
                    Value::ListBool(xs) => xs.into_iter().map(Value::Bool).collect(),
                    Value::ListString(xs) => xs.into_iter().map(Value::String).collect(),
                    Value::ListStruct(xs) | Value::ListEnum(xs) => xs,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            list.span,
                            "list_fold espera List",
                        ));
                    }
                };
                let mut cur = self.eval_expr(init, env)?;
                for el in elems {
                    self.tick(body.span)?;
                    env.insert(*acc, cur);
                    env.insert(*elem, el);
                    cur = self.eval_expr(body, env)?;
                }
                Ok(cur)
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::CharsLen
            | BuiltinOp::StrSlice
            | BuiltinOp::StrIndexOf
            | BuiltinOp::StrRepeat
            | BuiltinOp::StrPadLeft
            | BuiltinOp::StrPadRight
            | BuiltinOp::IsSome
            | BuiltinOp::IsNone
            | BuiltinOp::IsOk
            | BuiltinOp::IsErr
            | BuiltinOp::UnwrapOr
            | BuiltinOp::InputValue
            | BuiltinOp::ClearInput
            | BuiltinOp::ChannelNew
            | BuiltinOp::ChannelStrNew
            | BuiltinOp::ChanSend
            | BuiltinOp::ChanTrySend
            | BuiltinOp::ChanSelectRecv
            | BuiltinOp::ChanRecv
            | BuiltinOp::ChanClose
            | BuiltinOp::ChanTryRecv
            | BuiltinOp::ChanLen
            | BuiltinOp::ChanIsClosed
            | BuiltinOp::CancelTokenNew
            | BuiltinOp::CancelChild
            | BuiltinOp::Cancel
            | BuiltinOp::IsCancelled
            | BuiltinOp::BytesNew
            | BuiltinOp::BytesFromStr
            | BuiltinOp::BytesToStr
            | BuiltinOp::BytesToHex
            | BuiltinOp::BytesStartsWith
            | BuiltinOp::BytesEndsWith
            | BuiltinOp::BytesEq
            | BuiltinOp::BytesRepeat
            | BuiltinOp::BytesFind
            | BuiltinOp::BytesFromHex
            | BuiltinOp::BytesReverse
            | BuiltinOp::BytesPadLeft
            | BuiltinOp::BytesCountByte
            | BuiltinOp::BytesSliceEq
            | BuiltinOp::BytesChunksHex
            | BuiltinOp::BytesStartsWithHex
            | BuiltinOp::BytesHammingDistance
            | BuiltinOp::BytesEndsWithHex
            | BuiltinOp::BytesXorHex
            | BuiltinOp::BytesTrimZeroPrefix
            | BuiltinOp::BytesCrc32
            | BuiltinOp::StrSplitOnce
            | BuiltinOp::StrRsplitOnce
            | BuiltinOp::StrLinesCount
            | BuiltinOp::StrCapitalize
            | BuiltinOp::StrTruncate
            | BuiltinOp::StrEnsurePrefix
            | BuiltinOp::StrEnsureSuffix
            | BuiltinOp::StrBetween
            | BuiltinOp::StrRsplitN
            | BuiltinOp::StrRemoveMatches
            | BuiltinOp::StrCommonPrefix
            | BuiltinOp::StrWrapWords
            | BuiltinOp::StrCommonSuffix
            | BuiltinOp::StrEscapeJson
            | BuiltinOp::StrIndentLines
            | BuiltinOp::StrDedentLines
            | BuiltinOp::StrStripAnsi
            | BuiltinOp::StrPadCenter
            | BuiltinOp::StrSlugify
            | BuiltinOp::StrLevenshtein
            | BuiltinOp::StrCamelToSnake
            | BuiltinOp::StrSnakeToCamel
            | BuiltinOp::ListChunk
            | BuiltinOp::ListWindowSum
            | BuiltinOp::ListEnumerate
            | BuiltinOp::ListPartitionCount
            | BuiltinOp::ListFlattenStr
            | BuiltinOp::ListInterleave
            | BuiltinOp::ListPrefixSumI64
            | BuiltinOp::ListJoinI64
            | BuiltinOp::ListRunningMaxI64
            | BuiltinOp::ListDedupAdjacentStr
            | BuiltinOp::ListRunningMinI64
            | BuiltinOp::ListFrequenciesStr
            | BuiltinOp::ListArgmaxI64
            | BuiltinOp::ListArgminI64
            | BuiltinOp::ListMedianI64
            | BuiltinOp::ListWindowMaxI64
            | BuiltinOp::ListWindowMinI64
            | BuiltinOp::ListPercentileI64
            | BuiltinOp::ListRotateLeftI64
            | BuiltinOp::ListDotI64
            | BuiltinOp::ListRotateRightI64
            | BuiltinOp::ListGcdI64
            | BuiltinOp::MapFilterValues
            | BuiltinOp::MapInvertStr
            | BuiltinOp::MapEntries
            | BuiltinOp::MapFromPairs
            | BuiltinOp::MapFilterKeysPrefix
            | BuiltinOp::MapCountValuesGe
            | BuiltinOp::MapUpdateAddI64
            | BuiltinOp::MapSumValuesI64
            | BuiltinOp::MapKeysSortedByValI64
            | BuiltinOp::MapFilterMinI64
            | BuiltinOp::MapFilterMaxI64
            | BuiltinOp::MapFilterKeysSuffix
            | BuiltinOp::MapPickKeysStr
            | BuiltinOp::MapOmitKeysStr
            | BuiltinOp::F64Clamp
            | BuiltinOp::LerpF64
            | BuiltinOp::F64Signum
            | BuiltinOp::F64RemEuclid
            | BuiltinOp::F64Fract
            | BuiltinOp::F64ToRadians
            | BuiltinOp::F64ToDegrees
            | BuiltinOp::F64Cbrt
            | BuiltinOp::F64Log2
            | BuiltinOp::F64Exp2
            | BuiltinOp::F64Tan
            | BuiltinOp::F64Asin
            | BuiltinOp::F64Acos
            | BuiltinOp::F64Sinh
            | BuiltinOp::F64Cosh
            | BuiltinOp::F64Tanh
            | BuiltinOp::F64Asinh
            | BuiltinOp::F64Acosh
            | BuiltinOp::F64Atanh
            | BuiltinOp::F64ExpM1
            | BuiltinOp::F64Ln1p
            | BuiltinOp::F64Atan
            | BuiltinOp::F64MulAdd
            | BuiltinOp::F64IsSignPositive
            | BuiltinOp::F64IsSignNegative
            | BuiltinOp::F64IsInfinite
            | BuiltinOp::F64IsSubnormal
            | BuiltinOp::F64ClassifyStr
            | BuiltinOp::BytesTrimZeroSuffix
            | BuiltinOp::BytesAdler32
            | BuiltinOp::BytesIsUtf8
            | BuiltinOp::BytesFnv1a64
            | BuiltinOp::BytesToBase64
            | BuiltinOp::BytesFromBase64
            | BuiltinOp::BytesPush
            | BuiltinOp::BytesGet
            | BuiltinOp::BytesSlice
            | BuiltinOp::BytesConcat
            | BuiltinOp::BytesXor
            | BuiltinOp::Sha256Hex
            | BuiltinOp::BitAnd
            | BuiltinOp::BitOr
            | BuiltinOp::BitXor
            | BuiltinOp::BitNot
            | BuiltinOp::CountOnes
            | BuiltinOp::LeadingZeros
            | BuiltinOp::TrailingZeros
            | BuiltinOp::Shl
            | BuiltinOp::Shr
            | BuiltinOp::RotateLeft
            | BuiltinOp::RotateRight
            | BuiltinOp::SaturatingAdd
            | BuiltinOp::SaturatingSub
            | BuiltinOp::SaturatingMul
            | BuiltinOp::WrappingAdd
            | BuiltinOp::WrappingSub
            | BuiltinOp::WrappingMul
            | BuiltinOp::CheckedAdd
            | BuiltinOp::CheckedSub
            | BuiltinOp::CheckedMul
            | BuiltinOp::CheckedDiv
            | BuiltinOp::CheckedRem
            | BuiltinOp::PowI64
            | BuiltinOp::Signum
            | BuiltinOp::Midpoint
            | BuiltinOp::DivEuclid
            | BuiltinOp::RemEuclid
            | BuiltinOp::IsPowerOfTwo
            | BuiltinOp::Ilog2
            | BuiltinOp::NextPowerOfTwo
            | BuiltinOp::AbsDiff
            | BuiltinOp::SwapBytes
            | BuiltinOp::ReverseBits
            | BuiltinOp::Isqrt
            | BuiltinOp::SaturatingAbs
            | BuiltinOp::SaturatingNeg
            | BuiltinOp::LeadingOnes
            | BuiltinOp::TrailingOnes
            | BuiltinOp::NextMultipleOf
            | BuiltinOp::DivCeil
            | BuiltinOp::DivFloor
            | BuiltinOp::Sar
            | BuiltinOp::CheckedShl
            | BuiltinOp::CheckedShr
            | BuiltinOp::BitGet
            | BuiltinOp::BitSet
            | BuiltinOp::BitClear
            | BuiltinOp::BitToggle
            | BuiltinOp::BitMask
            | BuiltinOp::BitExtract
            | BuiltinOp::BitReplace
            | BuiltinOp::CheckedPow
            | BuiltinOp::SaturatingPow
            | BuiltinOp::WrappingPow
            | BuiltinOp::SignExtend
            | BuiltinOp::ZeroExtend
            | BuiltinOp::GcdI64 => self.eval_builtin_part2(op, args, ret_ty, span, env),
            _ => self.eval_builtin_part1(op, args, ret_ty, span, env),
        }
    }

    #[inline(never)]
    fn eval_builtin_part1(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        _ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::Abs => match self.eval_expr(&args[0], env)? {
                Value::I64(n) => n
                    .checked_abs()
                    .map(Value::I64)
                    .ok_or_else(|| Diagnostic::error("NX300", span, "overflow i64 en abs")),
                Value::F64(b) => Ok(Value::F64(f64::from_bits(b).abs().to_bits())),
                _ => Err(Diagnostic::error("NX300", span, "abs inválido")),
            },
            BuiltinOp::Sqrt
            | BuiltinOp::Floor
            | BuiltinOp::Ceil
            | BuiltinOp::Trunc
            | BuiltinOp::Round
            | BuiltinOp::SinF64
            | BuiltinOp::CosF64
            | BuiltinOp::LnF64
            | BuiltinOp::ExpF64
            | BuiltinOp::Log10F64 => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "operación matemática f64 inválida",
                    ));
                };
                let x = f64::from_bits(b);
                let out = match op {
                    BuiltinOp::Sqrt => x.sqrt(),
                    BuiltinOp::Floor => x.floor(),
                    BuiltinOp::Ceil => x.ceil(),
                    BuiltinOp::Trunc => x.trunc(),
                    BuiltinOp::SinF64 => x.sin(),
                    BuiltinOp::CosF64 => x.cos(),
                    BuiltinOp::LnF64 => x.ln(),
                    BuiltinOp::ExpF64 => x.exp(),
                    BuiltinOp::Log10F64 => x.log10(),
                    BuiltinOp::Round => x.round_ties_even(),
                    _ => unreachable!(),
                };
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::CopysignF64
            | BuiltinOp::PowF64
            | BuiltinOp::Atan2F64
            | BuiltinOp::HypotF64
            | BuiltinOp::F64Min
            | BuiltinOp::F64Max => {
                let Value::F64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "operación matemática f64 binaria inválida",
                    ));
                };
                let Value::F64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "operación matemática f64 binaria inválida",
                    ));
                };
                let fa = f64::from_bits(a);
                let fb = f64::from_bits(b);
                let out = match op {
                    BuiltinOp::CopysignF64 => fa.copysign(fb),
                    BuiltinOp::PowF64 => fa.powf(fb),
                    BuiltinOp::Atan2F64 => fa.atan2(fb),
                    BuiltinOp::HypotF64 => fa.hypot(fb),
                    BuiltinOp::F64Min => fa.min(fb),
                    _ => fa.max(fb),
                };
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::IsNanF64 | BuiltinOp::IsFiniteF64 => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "operación de predicado f64 inválida",
                    ));
                };
                let x = f64::from_bits(b);
                let out = if op == BuiltinOp::IsNanF64 {
                    x.is_nan()
                } else {
                    x.is_finite()
                };
                Ok(Value::Bool(out))
            }
            BuiltinOp::I64ToF64 => {
                let Value::I64(n) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "i64_to_f64 espera i64"));
                };
                Ok(Value::F64((n as f64).to_bits()))
            }
            BuiltinOp::F64ToI64 => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_to_i64 espera f64"));
                };
                let x = f64::from_bits(b);
                if !x.is_finite() || !(-9223372036854775808.0..9223372036854775808.0).contains(&x) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_to_i64 fuera de rango i64 o NaN/Inf",
                    ));
                }
                Ok(Value::I64(x.trunc() as i64))
            }
            BuiltinOp::F64ToI64Checked => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_to_i64_checked espera f64",
                    ));
                };
                let x = f64::from_bits(b);
                if x.is_finite() && (-9223372036854775808.0..9223372036854775808.0).contains(&x) {
                    Ok(Value::OptionI64(Some(x.trunc() as i64)))
                } else {
                    Ok(Value::OptionI64(None))
                }
            }
            BuiltinOp::Min => {
                let a = self.eval_expr(&args[0], env)?;
                let b = self.eval_expr(&args[1], env)?;
                match (a, b) {
                    (Value::I64(x), Value::I64(y)) => Ok(Value::I64(x.min(y))),
                    (Value::F64(x), Value::F64(y)) => Ok(Value::F64(
                        f64::from_bits(x).min(f64::from_bits(y)).to_bits(),
                    )),
                    _ => Err(Diagnostic::error("NX300", span, "min inválido")),
                }
            }
            BuiltinOp::Max => {
                let a = self.eval_expr(&args[0], env)?;
                let b = self.eval_expr(&args[1], env)?;
                match (a, b) {
                    (Value::I64(x), Value::I64(y)) => Ok(Value::I64(x.max(y))),
                    (Value::F64(x), Value::F64(y)) => Ok(Value::F64(
                        f64::from_bits(x).max(f64::from_bits(y)).to_bits(),
                    )),
                    _ => Err(Diagnostic::error("NX300", span, "max inválido")),
                }
            }
            BuiltinOp::Clamp => {
                let xv = self.eval_expr(&args[0], env)?;
                let lov = self.eval_expr(&args[1], env)?;
                let hiv = self.eval_expr(&args[2], env)?;
                match (xv, lov, hiv) {
                    (Value::I64(x), Value::I64(lo), Value::I64(hi)) => {
                        if lo > hi {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                format!("clamp requiere min <= max (recibido {lo} > {hi})"),
                            ));
                        }
                        Ok(Value::I64(x.clamp(lo, hi)))
                    }
                    (Value::F64(xb), Value::F64(lob), Value::F64(hib)) => {
                        let x = f64::from_bits(xb);
                        let lo = f64::from_bits(lob);
                        let hi = f64::from_bits(hib);
                        if lo.is_nan() || hi.is_nan() || lo > hi {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "clamp f64 requiere min <= max sin NaN en límites",
                            ));
                        }
                        let out = if x < lo {
                            lo
                        } else if x > hi {
                            hi
                        } else {
                            x
                        };
                        Ok(Value::F64(out.to_bits()))
                    }
                    _ => Err(Diagnostic::error("NX300", span, "clamp inválido")),
                }
            }
            BuiltinOp::Contains => {
                let target = self.eval_expr(&args[0], env)?;
                let Value::String(needle) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "needle no String"));
                };
                match target {
                    Value::String(s) => Ok(Value::Bool(s.contains(&needle))),
                    Value::MapStringI64(m) => Ok(Value::Bool(m.contains_key(&needle))),
                    Value::MapStringF64(m) => Ok(Value::Bool(m.contains_key(&needle))),
                    Value::MapStringBool(m) => Ok(Value::Bool(m.contains_key(&needle))),
                    Value::MapStringString(m) => Ok(Value::Bool(m.contains_key(&needle))),
                    _ => Err(Diagnostic::error("NX300", span, "contains inválido")),
                }
            }
            BuiltinOp::Trim => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "trim espera String"));
                };
                Ok(Value::String(s.trim().to_string()))
            }
            BuiltinOp::ToUpper => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "to_upper espera String"));
                };
                Ok(Value::String(s.to_uppercase()))
            }
            BuiltinOp::ToLower => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "to_lower espera String"));
                };
                Ok(Value::String(s.to_lowercase()))
            }
            BuiltinOp::Split => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "split espera String"));
                };
                let Value::String(sep) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "separador split espera String",
                    ));
                };
                let parts: Vec<String> = s.split(&sep).map(ToString::to_string).collect();
                Ok(Value::ListString(parts))
            }
            BuiltinOp::Join => {
                let Value::ListString(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "join espera List<String>"));
                };
                let Value::String(sep) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "separador join espera String",
                    ));
                };
                Ok(Value::String(xs.join(&sep)))
            }
            BuiltinOp::Replace => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "replace espera String"));
                };
                let Value::String(from) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "replace patrón espera String",
                    ));
                };
                let Value::String(to) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "replace reemplazo espera String",
                    ));
                };
                Ok(Value::String(s.replace(&from, &to)))
            }
            BuiltinOp::Append => {
                let list = self.eval_expr(&args[0], env)?;
                let elem = self.eval_expr(&args[1], env)?;
                match (list, elem) {
                    (Value::ListI64(mut xs), Value::I64(v)) => {
                        xs.push(v);
                        Ok(Value::ListI64(xs))
                    }
                    (Value::ListF64(mut xs), Value::F64(v)) => {
                        xs.push(v);
                        Ok(Value::ListF64(xs))
                    }
                    (Value::ListBool(mut xs), Value::Bool(v)) => {
                        xs.push(v);
                        Ok(Value::ListBool(xs))
                    }
                    (Value::ListString(mut xs), Value::String(v)) => {
                        xs.push(v);
                        Ok(Value::ListString(xs))
                    }
                    (Value::ListStruct(mut xs), v @ Value::Struct { .. }) => {
                        xs.push(v);
                        Ok(Value::ListStruct(xs))
                    }
                    (Value::ListEnum(mut xs), v @ Value::Enum { .. }) => {
                        xs.push(v);
                        Ok(Value::ListEnum(xs))
                    }
                    _ => Err(Diagnostic::error("NX300", span, "append inválido")),
                }
            }
            BuiltinOp::ListSlice => {
                let list = self.eval_expr(&args[0], env)?;
                let Value::I64(s) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_slice start no i64"));
                };
                let Value::I64(e) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_slice end no i64"));
                };
                let (Ok(su), Ok(eu)) = (usize::try_from(s), usize::try_from(e)) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_slice rango negativo [{s}..{e}]"),
                    ));
                };
                match list {
                    Value::ListI64(xs) if su <= eu && eu <= xs.len() => {
                        Ok(Value::ListI64(xs[su..eu].to_vec()))
                    }
                    Value::ListF64(xs) if su <= eu && eu <= xs.len() => {
                        Ok(Value::ListF64(xs[su..eu].to_vec()))
                    }
                    Value::ListBool(xs) if su <= eu && eu <= xs.len() => {
                        Ok(Value::ListBool(xs[su..eu].to_vec()))
                    }
                    Value::ListString(xs) if su <= eu && eu <= xs.len() => {
                        Ok(Value::ListString(xs[su..eu].to_vec()))
                    }
                    Value::ListStruct(xs) if su <= eu && eu <= xs.len() => {
                        Ok(Value::ListStruct(xs[su..eu].to_vec()))
                    }
                    Value::ListEnum(xs) if su <= eu && eu <= xs.len() => {
                        Ok(Value::ListEnum(xs[su..eu].to_vec()))
                    }
                    _ => Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_slice rango [{s}..{e}] fuera de límites"),
                    )),
                }
            }
            BuiltinOp::ListConcat => {
                let a = self.eval_expr(&args[0], env)?;
                let b = self.eval_expr(&args[1], env)?;
                match (a, b) {
                    (Value::ListI64(mut x), Value::ListI64(y)) => {
                        x.extend(y);
                        Ok(Value::ListI64(x))
                    }
                    (Value::ListF64(mut x), Value::ListF64(y)) => {
                        x.extend(y);
                        Ok(Value::ListF64(x))
                    }
                    (Value::ListBool(mut x), Value::ListBool(y)) => {
                        x.extend(y);
                        Ok(Value::ListBool(x))
                    }
                    (Value::ListString(mut x), Value::ListString(y)) => {
                        x.extend(y);
                        Ok(Value::ListString(x))
                    }
                    (Value::ListStruct(mut x), Value::ListStruct(y)) => {
                        x.extend(y);
                        Ok(Value::ListStruct(x))
                    }
                    (Value::ListEnum(mut x), Value::ListEnum(y)) => {
                        x.extend(y);
                        Ok(Value::ListEnum(x))
                    }
                    _ => Err(Diagnostic::error("NX300", span, "list_concat inválido")),
                }
            }
            BuiltinOp::ListTake | BuiltinOp::ListDrop => {
                let list = self.eval_expr(&args[0], env)?;
                let Value::I64(n) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_take/drop n no i64"));
                };
                let take = op == BuiltinOp::ListTake;
                let clamp_n = |len: usize| -> usize {
                    if n <= 0 {
                        0
                    } else {
                        usize::try_from(n).unwrap_or(len).min(len)
                    }
                };
                match list {
                    Value::ListI64(xs) => {
                        let k = clamp_n(xs.len());
                        Ok(Value::ListI64(if take {
                            xs[..k].to_vec()
                        } else {
                            xs[k..].to_vec()
                        }))
                    }
                    Value::ListF64(xs) => {
                        let k = clamp_n(xs.len());
                        Ok(Value::ListF64(if take {
                            xs[..k].to_vec()
                        } else {
                            xs[k..].to_vec()
                        }))
                    }
                    Value::ListBool(xs) => {
                        let k = clamp_n(xs.len());
                        Ok(Value::ListBool(if take {
                            xs[..k].to_vec()
                        } else {
                            xs[k..].to_vec()
                        }))
                    }
                    Value::ListString(xs) => {
                        let k = clamp_n(xs.len());
                        Ok(Value::ListString(if take {
                            xs[..k].to_vec()
                        } else {
                            xs[k..].to_vec()
                        }))
                    }
                    Value::ListStruct(xs) => {
                        let k = clamp_n(xs.len());
                        Ok(Value::ListStruct(if take {
                            xs[..k].to_vec()
                        } else {
                            xs[k..].to_vec()
                        }))
                    }
                    Value::ListEnum(xs) => {
                        let k = clamp_n(xs.len());
                        Ok(Value::ListEnum(if take {
                            xs[..k].to_vec()
                        } else {
                            xs[k..].to_vec()
                        }))
                    }
                    _ => Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_take/list_drop requiere List",
                    )),
                }
            }
            BuiltinOp::ListFirst | BuiltinOp::ListLast => {
                let list = self.eval_expr(&args[0], env)?;
                let first = op == BuiltinOp::ListFirst;
                match list {
                    Value::ListI64(xs) => Ok(Value::OptionI64(if first {
                        xs.first().copied()
                    } else {
                        xs.last().copied()
                    })),
                    Value::ListF64(xs) => Ok(Value::OptionF64(if first {
                        xs.first().copied()
                    } else {
                        xs.last().copied()
                    })),
                    Value::ListBool(xs) => Ok(Value::OptionBool(if first {
                        xs.first().copied()
                    } else {
                        xs.last().copied()
                    })),
                    Value::ListString(xs) => Ok(Value::OptionString(if first {
                        xs.first().cloned()
                    } else {
                        xs.last().cloned()
                    })),
                    Value::ListStruct(xs) => Ok(Value::OptionStruct(
                        (if first { xs.first() } else { xs.last() })
                            .cloned()
                            .map(Box::new),
                    )),
                    Value::ListEnum(xs) => Ok(Value::OptionEnum(
                        (if first { xs.first() } else { xs.last() })
                            .cloned()
                            .map(Box::new),
                    )),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_first/list_last requiere List",
                    )),
                }
            }
            BuiltinOp::ListContains => {
                let list = self.eval_expr(&args[0], env)?;
                let item = self.eval_expr(&args[1], env)?;
                match (list, item) {
                    (Value::ListI64(xs), Value::I64(v)) => Ok(Value::Bool(xs.contains(&v))),
                    (Value::ListF64(xs), Value::F64(vb)) => {
                        let target = f64::from_bits(vb);
                        Ok(Value::Bool(
                            xs.iter().any(|&el| f64::from_bits(el) == target),
                        ))
                    }
                    (Value::ListBool(xs), Value::Bool(v)) => Ok(Value::Bool(xs.contains(&v))),
                    (Value::ListString(xs), Value::String(v)) => Ok(Value::Bool(xs.contains(&v))),
                    _ => Err(Diagnostic::error("NX300", span, "list_contains inválido")),
                }
            }
            BuiltinOp::ListDedup => match self.eval_expr(&args[0], env)? {
                Value::ListI64(xs) => {
                    let mut seen = std::collections::BTreeSet::new();
                    let out = xs.into_iter().filter(|x| seen.insert(*x)).collect();
                    Ok(Value::ListI64(out))
                }
                Value::ListBool(xs) => {
                    let mut seen = std::collections::BTreeSet::new();
                    let out = xs.into_iter().filter(|x| seen.insert(*x)).collect();
                    Ok(Value::ListBool(out))
                }
                Value::ListString(xs) => {
                    let mut seen = std::collections::BTreeSet::new();
                    let out = xs.into_iter().filter(|x| seen.insert(x.clone())).collect();
                    Ok(Value::ListString(out))
                }
                _ => Err(Diagnostic::error("NX300", span, "list_dedup inválido")),
            },
            BuiltinOp::ListSumI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sum_i64 espera List<i64>",
                    ));
                };
                let Some(total) = xs.into_iter().try_fold(0i64, i64::checked_add) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "overflow de i64 en list_sum_i64",
                    ));
                };
                Ok(Value::I64(total))
            }
            BuiltinOp::ListSumF64 => {
                let Value::ListF64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sum_f64 espera List<f64>",
                    ));
                };
                let total = xs
                    .into_iter()
                    .fold(0.0_f64, |acc, b| acc + f64::from_bits(b));
                Ok(Value::F64(total.to_bits()))
            }
            BuiltinOp::ListMinI64 | BuiltinOp::ListMaxI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_min_i64/list_max_i64 espera List<i64>",
                    ));
                };
                let res = if op == BuiltinOp::ListMinI64 {
                    xs.into_iter().min()
                } else {
                    xs.into_iter().max()
                };
                Ok(Value::OptionI64(res))
            }
            BuiltinOp::StrTrimStart | BuiltinOp::StrTrimEnd => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_start/str_trim_end espera String",
                    ));
                };
                let out = if op == BuiltinOp::StrTrimStart {
                    s.trim_start().to_string()
                } else {
                    s.trim_end().to_string()
                };
                Ok(Value::String(out))
            }
            BuiltinOp::StrCount => {
                let Value::String(hay) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_count espera String"));
                };
                let Value::String(needle) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_count espera String"));
                };
                let n = if needle.is_empty() {
                    0
                } else {
                    hay.matches(needle.as_str()).count() as i64
                };
                Ok(Value::I64(n))
            }
            BuiltinOp::MapContainsKey => {
                let m = self.eval_expr(&args[0], env)?;
                let Value::String(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_contains_key clave no String",
                    ));
                };
                let found = match m {
                    Value::MapStringI64(map) => map.contains_key(&k),
                    Value::MapStringF64(map) => map.contains_key(&k),
                    Value::MapStringBool(map) => map.contains_key(&k),
                    Value::MapStringString(map) => map.contains_key(&k),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "map_contains_key espera Map",
                        ));
                    }
                };
                Ok(Value::Bool(found))
            }
            BuiltinOp::StrStripPrefix | BuiltinOp::StrStripSuffix => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_strip_prefix/str_strip_suffix espera String",
                    ));
                };
                let Value::String(pat) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_strip_prefix/str_strip_suffix espera String",
                    ));
                };
                let out = if op == BuiltinOp::StrStripPrefix {
                    s.strip_prefix(pat.as_str()).map(str::to_string)
                } else {
                    s.strip_suffix(pat.as_str()).map(str::to_string)
                };
                Ok(Value::OptionString(out))
            }
            BuiltinOp::StrIsAscii => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii espera String",
                    ));
                };
                Ok(Value::Bool(s.is_ascii()))
            }
            BuiltinOp::ListMinF64 | BuiltinOp::ListMaxF64 => {
                let Value::ListF64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_min_f64/list_max_f64 espera List<f64>",
                    ));
                };
                let res = if op == BuiltinOp::ListMinF64 {
                    xs.into_iter()
                        .map(f64::from_bits)
                        .min_by(f64::total_cmp)
                        .map(f64::to_bits)
                } else {
                    xs.into_iter()
                        .map(f64::from_bits)
                        .max_by(f64::total_cmp)
                        .map(f64::to_bits)
                };
                Ok(Value::OptionF64(res))
            }
            BuiltinOp::ListCount => {
                let list = self.eval_expr(&args[0], env)?;
                let item = self.eval_expr(&args[1], env)?;
                let count = match (list, item) {
                    (Value::ListI64(xs), Value::I64(v)) => {
                        xs.iter().filter(|&&el| el == v).count() as i64
                    }
                    (Value::ListF64(xs), Value::F64(vb)) => {
                        let target = f64::from_bits(vb);
                        xs.iter()
                            .filter(|&&el| f64::from_bits(el) == target)
                            .count() as i64
                    }
                    (Value::ListBool(xs), Value::Bool(v)) => {
                        xs.iter().filter(|&&el| el == v).count() as i64
                    }
                    (Value::ListString(xs), Value::String(v)) => {
                        xs.iter().filter(|el| el.as_str() == v.as_str()).count() as i64
                    }
                    _ => return Err(Diagnostic::error("NX300", span, "list_count inválido")),
                };
                Ok(Value::I64(count))
            }
            BuiltinOp::MapGetOr => {
                let m = self.eval_expr(&args[0], env)?;
                let Value::String(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_get_or clave no String",
                    ));
                };
                let def = self.eval_expr(&args[2], env)?;
                match (m, def) {
                    (Value::MapStringI64(map), Value::I64(d)) => {
                        Ok(Value::I64(map.get(&k).copied().unwrap_or(d)))
                    }
                    (Value::MapStringF64(map), Value::F64(d)) => {
                        Ok(Value::F64(map.get(&k).copied().unwrap_or(d)))
                    }
                    (Value::MapStringBool(map), Value::Bool(d)) => {
                        Ok(Value::Bool(map.get(&k).copied().unwrap_or(d)))
                    }
                    (Value::MapStringString(map), Value::String(d)) => {
                        Ok(Value::String(map.get(&k).cloned().unwrap_or(d)))
                    }
                    _ => Err(Diagnostic::error("NX300", span, "map_get_or inválido")),
                }
            }
            BuiltinOp::MapMerge => {
                let a = self.eval_expr(&args[0], env)?;
                let b = self.eval_expr(&args[1], env)?;
                match (a, b) {
                    (Value::MapStringI64(mut ma), Value::MapStringI64(mb)) => {
                        ma.extend(mb);
                        Ok(Value::MapStringI64(ma))
                    }
                    (Value::MapStringF64(mut ma), Value::MapStringF64(mb)) => {
                        ma.extend(mb);
                        Ok(Value::MapStringF64(ma))
                    }
                    (Value::MapStringBool(mut ma), Value::MapStringBool(mb)) => {
                        ma.extend(mb);
                        Ok(Value::MapStringBool(ma))
                    }
                    (Value::MapStringString(mut ma), Value::MapStringString(mb)) => {
                        ma.extend(mb);
                        Ok(Value::MapStringString(ma))
                    }
                    _ => Err(Diagnostic::error("NX300", span, "map_merge inválido")),
                }
            }
            BuiltinOp::ListIndexOf => {
                let list = self.eval_expr(&args[0], env)?;
                let item = self.eval_expr(&args[1], env)?;
                let pos = match (list, item) {
                    (Value::ListI64(xs), Value::I64(v)) => {
                        xs.iter().position(|&el| el == v).map(|i| i as i64)
                    }
                    (Value::ListF64(xs), Value::F64(vb)) => {
                        let target = f64::from_bits(vb);
                        xs.iter()
                            .position(|&el| f64::from_bits(el) == target)
                            .map(|i| i as i64)
                    }
                    (Value::ListBool(xs), Value::Bool(v)) => {
                        xs.iter().position(|&el| el == v).map(|i| i as i64)
                    }
                    (Value::ListString(xs), Value::String(v)) => xs
                        .iter()
                        .position(|el| el.as_str() == v.as_str())
                        .map(|i| i as i64),
                    _ => return Err(Diagnostic::error("NX300", span, "list_index_of inválido")),
                };
                Ok(Value::OptionI64(pos))
            }
            BuiltinOp::ListRange => {
                let Value::I64(start) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_range espera i64"));
                };
                let Value::I64(end) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_range espera i64"));
                };
                if end <= start {
                    return Ok(Value::ListI64(Vec::new()));
                }
                let count = i128::from(end) - i128::from(start);
                if count > 1_000_000 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_range excede el límite seguro de 1_000_000 elementos",
                    ));
                }
                Ok(Value::ListI64((start..end).collect()))
            }
            BuiltinOp::StrReverse => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_reverse espera String",
                    ));
                };
                Ok(Value::String(s.chars().rev().collect()))
            }
            BuiltinOp::StrIsEmpty => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_empty espera String",
                    ));
                };
                Ok(Value::Bool(s.is_empty()))
            }
            BuiltinOp::StrTrimMatches => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_matches espera String",
                    ));
                };
                let Value::String(chars) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_matches espera patrón String",
                    ));
                };
                let trimmed = s.trim_matches(|c| chars.contains(c)).to_string();
                Ok(Value::String(trimmed))
            }
            BuiltinOp::ListSortDesc => match self.eval_expr(&args[0], env)? {
                Value::ListI64(mut xs) => {
                    xs.sort_by(|a, b| b.cmp(a));
                    Ok(Value::ListI64(xs))
                }
                Value::ListF64(mut xs) => {
                    xs.sort_by(|a, b| f64::from_bits(*b).total_cmp(&f64::from_bits(*a)));
                    Ok(Value::ListF64(xs))
                }
                Value::ListString(mut xs) => {
                    xs.sort_by(|a, b| b.cmp(a));
                    Ok(Value::ListString(xs))
                }
                _ => Err(Diagnostic::error(
                    "NX300",
                    span,
                    "list_sort_desc requiere List<i64|f64|String>",
                )),
            },
            BuiltinOp::ListZipStr => {
                let Value::ListString(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str espera List<String>",
                    ));
                };
                let Value::ListString(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str espera List<String>",
                    ));
                };
                let Value::String(sep) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str espera separador String",
                    ));
                };
                let zipped = a
                    .into_iter()
                    .zip(b)
                    .map(|(x, y)| format!("{x}{sep}{y}"))
                    .collect();
                Ok(Value::ListString(zipped))
            }
            BuiltinOp::MapIsEmpty => match self.eval_expr(&args[0], env)? {
                Value::MapStringI64(m) => Ok(Value::Bool(m.is_empty())),
                Value::MapStringF64(m) => Ok(Value::Bool(m.is_empty())),
                Value::MapStringBool(m) => Ok(Value::Bool(m.is_empty())),
                Value::MapStringString(m) => Ok(Value::Bool(m.is_empty())),
                _ => Err(Diagnostic::error("NX300", span, "map_is_empty espera Map")),
            },
            BuiltinOp::I64ToHex | BuiltinOp::I64ToBin => {
                let Value::I64(n) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "se esperaba i64"));
                };
                let s = if op == BuiltinOp::I64ToHex {
                    format!("{:x}", n as u64)
                } else {
                    format!("{:b}", n as u64)
                };
                Ok(Value::String(s))
            }
            BuiltinOp::ParseI64Radix => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64_radix espera String",
                    ));
                };
                let Value::I64(radix) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64_radix espera radix i64",
                    ));
                };
                if !(2..=36).contains(&radix) {
                    return Ok(Value::ResultI64(Err(format!(
                        "radix fuera de rango [2, 36]: {radix}"
                    ))));
                }
                match i64::from_str_radix(s.trim(), radix as u32) {
                    Ok(v) => Ok(Value::ResultI64(Ok(v))),
                    Err(_) => Ok(Value::ResultI64(Err(format!(
                        "no se pudo analizar '{s}' en base {radix}"
                    )))),
                }
            }
            BuiltinOp::ListUniqueCount => match self.eval_expr(&args[0], env)? {
                Value::ListI64(xs) => {
                    let set: HashSet<i64> = xs.into_iter().collect();
                    Ok(Value::I64(set.len() as i64))
                }
                Value::ListF64(xs) => {
                    let set: HashSet<u64> = xs.into_iter().collect();
                    Ok(Value::I64(set.len() as i64))
                }
                Value::ListBool(xs) => {
                    let set: HashSet<bool> = xs.into_iter().collect();
                    Ok(Value::I64(set.len() as i64))
                }
                Value::ListString(xs) => {
                    let set: HashSet<String> = xs.into_iter().collect();
                    Ok(Value::I64(set.len() as i64))
                }
                _ => Err(Diagnostic::error(
                    "NX300",
                    span,
                    "list_unique_count espera List",
                )),
            },
            BuiltinOp::StrLines => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_lines espera String"));
                };
                Ok(Value::ListString(
                    s.lines().map(str::to_string).collect::<Vec<String>>(),
                ))
            }
            BuiltinOp::StrChars => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_chars espera String"));
                };
                Ok(Value::ListString(
                    s.chars().map(|c| c.to_string()).collect::<Vec<String>>(),
                ))
            }
            BuiltinOp::StrSplitWhitespace => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_split_whitespace espera String",
                    ));
                };
                Ok(Value::ListString(
                    s.split_whitespace()
                        .map(str::to_string)
                        .collect::<Vec<String>>(),
                ))
            }
            BuiltinOp::StrReplaceFirst => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first espera String",
                    ));
                };
                let Value::String(from) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first espera String en 'from'",
                    ));
                };
                let Value::String(to) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first espera String en 'to'",
                    ));
                };
                Ok(Value::String(s.replacen(&from, &to, 1)))
            }
            BuiltinOp::MapKeys => match self.eval_expr(&args[0], env)? {
                Value::MapStringI64(m) => Ok(Value::ListString(m.into_keys().collect())),
                Value::MapStringF64(m) => Ok(Value::ListString(m.into_keys().collect())),
                Value::MapStringBool(m) => Ok(Value::ListString(m.into_keys().collect())),
                Value::MapStringString(m) => Ok(Value::ListString(m.into_keys().collect())),
                _ => Err(Diagnostic::error("NX300", span, "map_keys espera Map")),
            },
            BuiltinOp::MapValues => match self.eval_expr(&args[0], env)? {
                Value::MapStringI64(m) => Ok(Value::ListI64(m.into_values().collect())),
                Value::MapStringF64(m) => Ok(Value::ListF64(m.into_values().collect())),
                Value::MapStringBool(m) => Ok(Value::ListBool(m.into_values().collect())),
                Value::MapStringString(m) => Ok(Value::ListString(m.into_values().collect())),
                _ => Err(Diagnostic::error("NX300", span, "map_values espera Map")),
            },
            BuiltinOp::MapRemove => {
                let m = self.eval_expr(&args[0], env)?;
                let Value::String(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_remove clave no String",
                    ));
                };
                match m {
                    Value::MapStringI64(mut map) => {
                        map.remove(&k);
                        Ok(Value::MapStringI64(map))
                    }
                    Value::MapStringF64(mut map) => {
                        map.remove(&k);
                        Ok(Value::MapStringF64(map))
                    }
                    Value::MapStringBool(mut map) => {
                        map.remove(&k);
                        Ok(Value::MapStringBool(map))
                    }
                    Value::MapStringString(mut map) => {
                        map.remove(&k);
                        Ok(Value::MapStringString(map))
                    }
                    _ => Err(Diagnostic::error("NX300", span, "map_remove espera Map")),
                }
            }
            BuiltinOp::Sort => match self.eval_expr(&args[0], env)? {
                Value::ListI64(mut xs) => {
                    xs.sort();
                    Ok(Value::ListI64(xs))
                }
                Value::ListF64(mut xs) => {
                    xs.sort_by(|a, b| f64::from_bits(*a).total_cmp(&f64::from_bits(*b)));
                    Ok(Value::ListF64(xs))
                }
                Value::ListBool(mut xs) => {
                    xs.sort();
                    Ok(Value::ListBool(xs))
                }
                Value::ListString(mut xs) => {
                    xs.sort();
                    Ok(Value::ListString(xs))
                }
                _ => Err(Diagnostic::error("NX300", span, "sort inválido")),
            },
            BuiltinOp::Reverse => match self.eval_expr(&args[0], env)? {
                Value::ListI64(mut xs) => {
                    xs.reverse();
                    Ok(Value::ListI64(xs))
                }
                Value::ListF64(mut xs) => {
                    xs.reverse();
                    Ok(Value::ListF64(xs))
                }
                Value::ListBool(mut xs) => {
                    xs.reverse();
                    Ok(Value::ListBool(xs))
                }
                Value::ListString(mut xs) => {
                    xs.reverse();
                    Ok(Value::ListString(xs))
                }
                Value::ListStruct(mut xs) => {
                    xs.reverse();
                    Ok(Value::ListStruct(xs))
                }
                Value::ListEnum(mut xs) => {
                    xs.reverse();
                    Ok(Value::ListEnum(xs))
                }
                _ => Err(Diagnostic::error("NX300", span, "reverse inválido")),
            },
            BuiltinOp::StartsWith => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "starts_with espera String",
                    ));
                };
                let Value::String(p) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "prefijo starts_with espera String",
                    ));
                };
                Ok(Value::Bool(s.starts_with(&p)))
            }
            BuiltinOp::EndsWith => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "ends_with espera String"));
                };
                let Value::String(p) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "sufijo ends_with espera String",
                    ));
                };
                Ok(Value::Bool(s.ends_with(&p)))
            }
            BuiltinOp::ParseI64 => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "parse_i64 espera String"));
                };
                let parsed = s
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| "entero i64 inválido".to_string());
                Ok(Value::ResultI64(parsed))
            }
            BuiltinOp::ParseF64 => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "parse_f64 espera String"));
                };
                let parsed = s
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(f64::to_bits)
                    .ok_or_else(|| "flotante f64 inválido".to_string());
                Ok(Value::ResultF64(parsed))
            }
            BuiltinOp::ParseBool => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "parse_bool espera String"));
                };
                let norm = s.trim().to_ascii_lowercase();
                let parsed = match norm.as_str() {
                    "true" => Ok(true),
                    "false" => Ok(false),
                    _ => Err("booleano inválido".to_string()),
                };
                Ok(Value::ResultBool(parsed))
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_part2(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::CharsLen => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "chars_len espera String"));
                };
                Ok(Value::I64(s.chars().count() as i64))
            }
            BuiltinOp::StrSlice => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_slice espera String"));
                };
                let Value::I64(start) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "start no i64"));
                };
                let Value::I64(end) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "end no i64"));
                };
                let total = s.chars().count();
                let (Ok(st), Ok(en)) = (usize::try_from(start), usize::try_from(end)) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "índices negativos en str_slice",
                    ));
                };
                if st > en || en > total {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "rango [{start}..{end}) fuera de límites en str_slice (chars={total})"
                        ),
                    ));
                }
                let sliced: String = s.chars().skip(st).take(en - st).collect();
                Ok(Value::String(sliced))
            }
            BuiltinOp::StrIndexOf => {
                let Value::String(hay) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_index_of espera String",
                    ));
                };
                let Value::String(needle) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_index_of espera aguja String",
                    ));
                };
                let found = hay
                    .find(&needle)
                    .map(|byte_idx| hay[..byte_idx].chars().count() as i64);
                Ok(Value::OptionI64(found))
            }
            BuiltinOp::StrRepeat => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_repeat espera String"));
                };
                let Value::I64(count) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_repeat espera i64"));
                };
                let Ok(c) = usize::try_from(count) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("str_repeat no admite conteo negativo: {count}"),
                    ));
                };
                if s.len().checked_mul(c).is_none_or(|n| n > 16 * 1024 * 1024) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_repeat excede el límite seguro de 16 MiB",
                    ));
                }
                Ok(Value::String(s.repeat(c)))
            }
            BuiltinOp::StrPadLeft | BuiltinOp::StrPadRight => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_pad espera String"));
                };
                let Value::I64(width) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_pad width no i64"));
                };
                let Value::String(fill) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_pad fill no String"));
                };
                let Ok(w) = usize::try_from(width) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("str_pad no admite width negativo: {width}"),
                    ));
                };
                if w > 1_048_576 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_pad excede el ancho máximo seguro (1048576)",
                    ));
                }
                let pad_char = fill.chars().next().unwrap_or(' ');
                let cur_chars = s.chars().count();
                if cur_chars >= w {
                    Ok(Value::String(s))
                } else {
                    let missing = w - cur_chars;
                    let mut out = String::with_capacity(s.len() + missing * pad_char.len_utf8());
                    if op == BuiltinOp::StrPadLeft {
                        for _ in 0..missing {
                            out.push(pad_char);
                        }
                        out.push_str(&s);
                    } else {
                        out.push_str(&s);
                        for _ in 0..missing {
                            out.push(pad_char);
                        }
                    }
                    Ok(Value::String(out))
                }
            }
            BuiltinOp::IsSome | BuiltinOp::IsNone => {
                let is_some = match self.eval_expr(&args[0], env)? {
                    Value::OptionI64(o) => o.is_some(),
                    Value::OptionF64(o) => o.is_some(),
                    Value::OptionBool(o) => o.is_some(),
                    Value::OptionString(o) => o.is_some(),
                    Value::OptionStruct(o) | Value::OptionEnum(o) => o.is_some(),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "is_some/is_none espera Option",
                        ));
                    }
                };
                Ok(Value::Bool(if op == BuiltinOp::IsSome {
                    is_some
                } else {
                    !is_some
                }))
            }
            BuiltinOp::IsOk | BuiltinOp::IsErr => {
                let is_ok = match self.eval_expr(&args[0], env)? {
                    Value::ResultI64(r) => r.is_ok(),
                    Value::ResultF64(r) => r.is_ok(),
                    Value::ResultBool(r) => r.is_ok(),
                    Value::ResultString(r) => r.is_ok(),
                    Value::ResultStruct(r) | Value::ResultEnum(r) => r.is_ok(),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "is_ok/is_err espera Result",
                        ));
                    }
                };
                Ok(Value::Bool(if op == BuiltinOp::IsOk {
                    is_ok
                } else {
                    !is_ok
                }))
            }
            BuiltinOp::UnwrapOr => {
                let container = self.eval_expr(&args[0], env)?;
                let default_val = self.eval_expr(&args[1], env)?;
                match container {
                    Value::OptionI64(Some(v)) | Value::ResultI64(Ok(v)) => Ok(Value::I64(v)),
                    Value::OptionF64(Some(v)) | Value::ResultF64(Ok(v)) => Ok(Value::F64(v)),
                    Value::OptionBool(Some(v)) | Value::ResultBool(Ok(v)) => Ok(Value::Bool(v)),
                    Value::OptionString(Some(v)) | Value::ResultString(Ok(v)) => {
                        Ok(Value::String(v))
                    }
                    Value::OptionStruct(Some(v))
                    | Value::OptionEnum(Some(v))
                    | Value::ResultStruct(Ok(v))
                    | Value::ResultEnum(Ok(v)) => Ok(*v),
                    Value::OptionI64(None)
                    | Value::OptionF64(None)
                    | Value::OptionBool(None)
                    | Value::OptionString(None)
                    | Value::OptionStruct(None)
                    | Value::OptionEnum(None)
                    | Value::ResultI64(Err(_))
                    | Value::ResultF64(Err(_))
                    | Value::ResultBool(Err(_))
                    | Value::ResultString(Err(_))
                    | Value::ResultStruct(Err(_))
                    | Value::ResultEnum(Err(_)) => Ok(default_val),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        span,
                        "unwrap_or espera Option o Result",
                    )),
                }
            }
            BuiltinOp::InputValue => {
                let Value::String(id) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "input_value espera String",
                    ));
                };
                Ok(Value::String(
                    self.inputs.get(&id).cloned().unwrap_or_default(),
                ))
            }
            BuiltinOp::ClearInput => {
                let Value::String(id) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clear_input espera String",
                    ));
                };
                self.inputs.remove(&id);
                Ok(Value::Unit)
            }
            BuiltinOp::ChannelNew | BuiltinOp::ChannelStrNew => {
                let Value::I64(cap) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "channel espera i64"));
                };
                if !(1..=1_000_000).contains(&cap) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("capacidad de canal fuera de rango [1, 1000000]: {cap}"),
                    ));
                }
                let id = self.channels.len();
                self.channels.push(ChannelState {
                    capacity: cap as usize,
                    queue: VecDeque::new(),
                    closed: false,
                });
                if op == BuiltinOp::ChannelStrNew || ret_ty == TypeId::ChannelString {
                    Ok(Value::ChannelString(id))
                } else {
                    Ok(Value::ChannelI64(id))
                }
            }
            BuiltinOp::ChanSend => {
                let ch_val = self.eval_expr(&args[0], env)?;
                let item = self.eval_expr(&args[1], env)?;
                let id = match (&ch_val, &item) {
                    (Value::ChannelI64(id), Value::I64(_))
                    | (Value::ChannelString(id), Value::String(_)) => *id,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "tipos incompatibles en chan_send",
                        ));
                    }
                };
                let Some(ch) = self.channels.get_mut(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                if ch.closed {
                    return Ok(Value::Bool(false));
                }
                if ch.queue.len() >= ch.capacity {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "canal acotado lleno (backpressure excedido en evaluación determinista)",
                    ));
                }
                ch.queue.push_back(item);
                Ok(Value::Bool(true))
            }
            BuiltinOp::ChanTrySend => {
                let ch_val = self.eval_expr(&args[0], env)?;
                let item = self.eval_expr(&args[1], env)?;
                let id = match (&ch_val, &item) {
                    (Value::ChannelI64(id), Value::I64(_))
                    | (Value::ChannelString(id), Value::String(_)) => *id,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_try_send requiere (Channel<T>, T) homogéneo",
                        ));
                    }
                };
                let Some(ch) = self.channels.get_mut(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                if ch.closed || ch.queue.len() >= ch.capacity {
                    return Ok(Value::Bool(false));
                }
                ch.queue.push_back(item);
                Ok(Value::Bool(true))
            }
            BuiltinOp::ChanSelectRecv => {
                let (id_a, is_str) = match self.eval_expr(&args[0], env)? {
                    Value::ChannelI64(id) => (id, false),
                    Value::ChannelString(id) => (id, true),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_select_recv espera Channel<i64> o Channel<String>",
                        ));
                    }
                };
                let id_b = match (self.eval_expr(&args[1], env)?, is_str) {
                    (Value::ChannelI64(id), false) | (Value::ChannelString(id), true) => id,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_select_recv requiere canales homogéneos del mismo tipo",
                        ));
                    }
                };
                let popped = self
                    .channels
                    .get_mut(id_a)
                    .and_then(|ch| ch.queue.pop_front())
                    .or_else(|| {
                        self.channels
                            .get_mut(id_b)
                            .and_then(|ch| ch.queue.pop_front())
                    });
                if let Some(v) = popped {
                    match (is_str, v) {
                        (false, Value::I64(n)) => Ok(Value::OptionI64(Some(n))),
                        (true, Value::String(s)) => Ok(Value::OptionString(Some(s))),
                        _ => Err(Diagnostic::error(
                            "NX300",
                            span,
                            "tipo interno inesperado en canal",
                        )),
                    }
                } else {
                    let both_closed = self.channels.get(id_a).is_some_and(|c| c.closed)
                        && self.channels.get(id_b).is_some_and(|c| c.closed);
                    if both_closed {
                        if is_str {
                            Ok(Value::OptionString(None))
                        } else {
                            Ok(Value::OptionI64(None))
                        }
                    } else {
                        Err(Diagnostic::error(
                            "NX300",
                            span,
                            "deadlock detectado: chan_select_recv sobre canales vacíos con canal abierto",
                        ))
                    }
                }
            }
            BuiltinOp::ChanRecv => {
                let (id, is_str) = match self.eval_expr(&args[0], env)? {
                    Value::ChannelI64(id) => (id, false),
                    Value::ChannelString(id) => (id, true),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_recv espera Channel<i64> o Channel<String>",
                        ));
                    }
                };
                let Some(ch) = self.channels.get_mut(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                if let Some(v) = ch.queue.pop_front() {
                    match (is_str, v) {
                        (false, Value::I64(n)) => Ok(Value::OptionI64(Some(n))),
                        (true, Value::String(s)) => Ok(Value::OptionString(Some(s))),
                        _ => Err(Diagnostic::error(
                            "NX300",
                            span,
                            "tipo interno inesperado en canal",
                        )),
                    }
                } else if ch.closed {
                    if is_str {
                        Ok(Value::OptionString(None))
                    } else {
                        Ok(Value::OptionI64(None))
                    }
                } else {
                    Err(Diagnostic::error(
                        "NX300",
                        span,
                        "deadlock detectado: chan_recv sobre canal abierto y vacío",
                    ))
                }
            }
            BuiltinOp::ChanTryRecv => {
                let (id, is_str) = match self.eval_expr(&args[0], env)? {
                    Value::ChannelI64(id) => (id, false),
                    Value::ChannelString(id) => (id, true),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_try_recv espera Channel<i64> o Channel<String>",
                        ));
                    }
                };
                let Some(ch) = self.channels.get_mut(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                if let Some(v) = ch.queue.pop_front() {
                    match (is_str, v) {
                        (false, Value::I64(n)) => Ok(Value::OptionI64(Some(n))),
                        (true, Value::String(s)) => Ok(Value::OptionString(Some(s))),
                        _ => Err(Diagnostic::error(
                            "NX300",
                            span,
                            "tipo interno inesperado en canal",
                        )),
                    }
                } else if is_str {
                    Ok(Value::OptionString(None))
                } else {
                    Ok(Value::OptionI64(None))
                }
            }
            BuiltinOp::ChanLen => {
                let id = match self.eval_expr(&args[0], env)? {
                    Value::ChannelI64(id) | Value::ChannelString(id) => id,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_len espera Channel<i64> o Channel<String>",
                        ));
                    }
                };
                let Some(ch) = self.channels.get(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                Ok(Value::I64(ch.queue.len() as i64))
            }
            BuiltinOp::ChanIsClosed => {
                let id = match self.eval_expr(&args[0], env)? {
                    Value::ChannelI64(id) | Value::ChannelString(id) => id,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_is_closed espera Channel<i64> o Channel<String>",
                        ));
                    }
                };
                let Some(ch) = self.channels.get(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                Ok(Value::Bool(ch.closed))
            }
            BuiltinOp::CancelTokenNew => {
                let id = self.cancel_tokens.len();
                self.cancel_tokens.push(CancelTokenState {
                    cancelled: false,
                    parent: None,
                });
                Ok(Value::CancelToken(id))
            }
            BuiltinOp::CancelChild => {
                let Value::CancelToken(parent_id) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel_child espera CancelToken",
                    ));
                };
                if parent_id >= self.cancel_tokens.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de CancelToken inválido",
                    ));
                }
                let id = self.cancel_tokens.len();
                self.cancel_tokens.push(CancelTokenState {
                    cancelled: false,
                    parent: Some(parent_id),
                });
                Ok(Value::CancelToken(id))
            }
            BuiltinOp::Cancel => {
                let Value::CancelToken(id) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel espera CancelToken",
                    ));
                };
                let Some(tok) = self.cancel_tokens.get_mut(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de CancelToken inválido",
                    ));
                };
                tok.cancelled = true;
                Ok(Value::Unit)
            }
            BuiltinOp::IsCancelled => {
                let Value::CancelToken(mut id) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_cancelled espera CancelToken",
                    ));
                };
                let mut depth = 0usize;
                while depth < 64 {
                    let Some(tok) = self.cancel_tokens.get(id) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "identificador de CancelToken inválido",
                        ));
                    };
                    if tok.cancelled {
                        return Ok(Value::Bool(true));
                    }
                    let Some(parent) = tok.parent else {
                        return Ok(Value::Bool(false));
                    };
                    id = parent;
                    depth += 1;
                }
                Ok(Value::Bool(false))
            }
            BuiltinOp::ChanClose => {
                let id = match self.eval_expr(&args[0], env)? {
                    Value::ChannelI64(id) | Value::ChannelString(id) => id,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "chan_close espera Channel<i64> o Channel<String>",
                        ));
                    }
                };
                let Some(ch) = self.channels.get_mut(id) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "identificador de canal inválido",
                    ));
                };
                ch.closed = true;
                Ok(Value::Unit)
            }
            BuiltinOp::BytesNew => Ok(Value::Bytes(Vec::new())),
            BuiltinOp::BytesFromStr => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_str espera String",
                    ));
                };
                Ok(Value::Bytes(s.into_bytes()))
            }
            BuiltinOp::BytesToStr => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_str espera Bytes",
                    ));
                };
                let res = String::from_utf8(bs).map_err(|_| "UTF-8 inválido".to_string());
                Ok(Value::ResultString(res))
            }
            BuiltinOp::BytesToHex => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_hex espera Bytes",
                    ));
                };
                Ok(Value::String(encode_hex(&bs)))
            }
            BuiltinOp::BytesStartsWith | BuiltinOp::BytesEndsWith | BuiltinOp::BytesEq => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with/bytes_ends_with/bytes_eq espera Bytes",
                    ));
                };
                let Value::Bytes(pat) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with/bytes_ends_with/bytes_eq espera Bytes",
                    ));
                };
                let ok = match op {
                    BuiltinOp::BytesStartsWith => data.starts_with(&pat),
                    BuiltinOp::BytesEndsWith => data.ends_with(&pat),
                    _ => data == pat,
                };
                Ok(Value::Bool(ok))
            }
            BuiltinOp::BytesRepeat => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_repeat espera Bytes",
                    ));
                };
                let Value::I64(count) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_repeat espera i64"));
                };
                let Ok(c) = usize::try_from(count) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_repeat no admite conteo negativo: {count}"),
                    ));
                };
                if bs.len().checked_mul(c).is_none_or(|n| n > 16 * 1024 * 1024) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_repeat excede el límite seguro de 16 MiB",
                    ));
                }
                Ok(Value::Bytes(bs.repeat(c)))
            }
            BuiltinOp::BytesFind => {
                let Value::Bytes(hay) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_find espera Bytes"));
                };
                let Value::Bytes(needle) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_find espera Bytes"));
                };
                let found = if needle.is_empty() {
                    Some(0i64)
                } else {
                    hay.windows(needle.len())
                        .position(|w| w == needle.as_slice())
                        .map(|idx| idx as i64)
                };
                Ok(Value::OptionI64(found))
            }
            BuiltinOp::BytesFromHex => {
                let Value::String(raw) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_hex espera String",
                    ));
                };
                let s = raw.trim();
                if s.len() % 2 != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_hex requiere cadena hexadecimal de longitud par",
                    ));
                }
                let mut out = Vec::with_capacity(s.len() / 2);
                let bs = s.as_bytes();
                let mut i = 0usize;
                while i < bs.len() {
                    let pair = std::str::from_utf8(&bs[i..i + 2]).map_err(|_| {
                        Diagnostic::error("NX300", span, "bytes_from_hex: dígito no ASCII")
                    })?;
                    let byte = u8::from_str_radix(pair, 16).map_err(|_| {
                        Diagnostic::error(
                            "NX300",
                            span,
                            format!("bytes_from_hex: par hexadecimal inválido '{pair}'"),
                        )
                    })?;
                    out.push(byte);
                    i += 2;
                }
                Ok(Value::Bytes(out))
            }
            BuiltinOp::StrSplitOnce | BuiltinOp::StrRsplitOnce => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_split_once/str_rsplit_once espera String",
                    ));
                };
                let Value::String(sep) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_split_once/str_rsplit_once espera separador String",
                    ));
                };
                let TypeId::OptionStruct(struct_id) = ret_ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "tipo de retorno tupla inválido para str_split_once",
                    ));
                };
                let split = if op == BuiltinOp::StrSplitOnce {
                    s.split_once(sep.as_str())
                } else {
                    s.rsplit_once(sep.as_str())
                };
                match split {
                    Some((a, b)) => {
                        let mut fields = BTreeMap::new();
                        fields.insert("_0".to_string(), Value::String(a.to_string()));
                        fields.insert("_1".to_string(), Value::String(b.to_string()));
                        Ok(Value::OptionStruct(Some(Box::new(Value::Struct {
                            id: struct_id,
                            fields,
                        }))))
                    }
                    None => Ok(Value::OptionStruct(None)),
                }
            }
            BuiltinOp::ListChunk => {
                let Value::ListString(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_chunk espera List<String>",
                    ));
                };
                let Value::I64(size) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_chunk espera i64"));
                };
                let Value::String(sep) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "list_chunk espera String"));
                };
                if size <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_chunk requiere size >= 1 (recibido {size})"),
                    ));
                }
                let sz = size as usize;
                let out: Vec<String> = xs.chunks(sz).map(|c| c.join(&sep)).collect();
                Ok(Value::ListString(out))
            }
            BuiltinOp::ListWindowSum => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_sum espera List<i64>",
                    ));
                };
                let Value::I64(win) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_sum espera i64",
                    ));
                };
                if win <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_window_sum requiere window >= 1 (recibido {win})"),
                    ));
                }
                let w = win as usize;
                if w > xs.len() {
                    return Ok(Value::ListI64(Vec::new()));
                }
                let mut out = Vec::with_capacity(xs.len() - w + 1);
                for slice in xs.windows(w) {
                    let mut sum: i64 = 0;
                    for &v in slice {
                        sum = sum.checked_add(v).ok_or_else(|| {
                            Diagnostic::error("NX300", span, "overflow i64 en list_window_sum")
                        })?;
                    }
                    out.push(sum);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::MapFilterValues => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values espera Map<String, i64>",
                    ));
                };
                let Value::I64(lo) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values espera min i64",
                    ));
                };
                let Value::I64(hi) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values espera max i64",
                    ));
                };
                let filtered: BTreeMap<String, i64> = m
                    .into_iter()
                    .filter(|(_, v)| *v >= lo && *v <= hi)
                    .collect();
                Ok(Value::MapStringI64(filtered))
            }
            BuiltinOp::F64Clamp | BuiltinOp::LerpF64 => {
                let Value::F64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando f64 requerido"));
                };
                let Value::F64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando f64 requerido"));
                };
                let Value::F64(c) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando f64 requerido"));
                };
                let (fa, fb, fc) = (f64::from_bits(a), f64::from_bits(b), f64::from_bits(c));
                let out = if op == BuiltinOp::F64Clamp {
                    if fb.is_nan() || fc.is_nan() || fb > fc {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "f64_clamp requiere lo <= hi (sin NaN)",
                        ));
                    }
                    fa.clamp(fb, fc)
                } else {
                    fa + (fb - fa) * fc
                };
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::StrLinesCount => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_lines_count espera String",
                    ));
                };
                Ok(Value::I64(s.lines().count() as i64))
            }
            BuiltinOp::StrCapitalize => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_capitalize espera String",
                    ));
                };
                let mut chars = s.chars();
                let res = match chars.next() {
                    None => String::new(),
                    Some(first) => {
                        let mut out = first.to_uppercase().to_string();
                        out.push_str(&chars.as_str().to_lowercase());
                        out
                    }
                };
                Ok(Value::String(res))
            }
            BuiltinOp::ListEnumerate => {
                let Value::ListString(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_enumerate espera List<String>",
                    ));
                };
                let TypeId::ListStruct(sid) = ret_ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "tipo de retorno inválido para list_enumerate",
                    ));
                };
                let out: Vec<Value> = xs
                    .into_iter()
                    .enumerate()
                    .map(|(i, s)| {
                        let mut fields = BTreeMap::new();
                        fields.insert("_0".to_string(), Value::I64(i as i64));
                        fields.insert("_1".to_string(), Value::String(s));
                        Value::Struct { id: sid, fields }
                    })
                    .collect();
                Ok(Value::ListStruct(out))
            }
            BuiltinOp::ListPartitionCount => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_partition_count espera List<i64>",
                    ));
                };
                let Value::I64(thr) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_partition_count espera umbral i64",
                    ));
                };
                let TypeId::Struct(sid) = ret_ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "tipo de retorno inválido para list_partition_count",
                    ));
                };
                let mut below: i64 = 0;
                let mut ge: i64 = 0;
                for v in xs {
                    if v < thr {
                        below += 1;
                    } else {
                        ge += 1;
                    }
                }
                let mut fields = BTreeMap::new();
                fields.insert("_0".to_string(), Value::I64(below));
                fields.insert("_1".to_string(), Value::I64(ge));
                Ok(Value::Struct { id: sid, fields })
            }
            BuiltinOp::MapInvertStr => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_invert_str espera Map<String, String>",
                    ));
                };
                let mut inv = BTreeMap::new();
                for (k, v) in m {
                    inv.insert(v, k);
                }
                Ok(Value::MapStringString(inv))
            }
            BuiltinOp::BytesReverse => {
                let Value::Bytes(mut bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_reverse espera Bytes",
                    ));
                };
                bs.reverse();
                Ok(Value::Bytes(bs))
            }
            BuiltinOp::F64Signum => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_signum espera f64"));
                };
                let x = f64::from_bits(b);
                let out = if x.is_nan() {
                    f64::NAN
                } else if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else {
                    0.0
                };
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::F64RemEuclid => {
                let Value::F64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_rem_euclid espera f64",
                    ));
                };
                let Value::F64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_rem_euclid espera f64",
                    ));
                };
                let out = f64::from_bits(a).rem_euclid(f64::from_bits(b));
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::StrTruncate => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate espera String",
                    ));
                };
                let Value::I64(max_c) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "str_truncate espera i64"));
                };
                let Ok(n) = usize::try_from(max_c) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("str_truncate no admite longitud negativa: {max_c}"),
                    ));
                };
                Ok(Value::String(s.chars().take(n).collect()))
            }
            BuiltinOp::StrEnsurePrefix => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_ensure_prefix espera String",
                    ));
                };
                let Value::String(pref) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_ensure_prefix espera String",
                    ));
                };
                let out = if s.starts_with(&pref) {
                    s
                } else {
                    format!("{pref}{s}")
                };
                Ok(Value::String(out))
            }
            BuiltinOp::StrEnsureSuffix => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_ensure_suffix espera String",
                    ));
                };
                let Value::String(suf) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_ensure_suffix espera String",
                    ));
                };
                let out = if s.ends_with(&suf) {
                    s
                } else {
                    format!("{s}{suf}")
                };
                Ok(Value::String(out))
            }
            BuiltinOp::ListFlattenStr => {
                let Value::ListString(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_flatten_str espera List<String>",
                    ));
                };
                let Value::String(sep) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_flatten_str espera separador String",
                    ));
                };
                if sep.is_empty() {
                    return Ok(Value::ListString(xs));
                }
                let mut out = Vec::new();
                for item in xs {
                    for part in item.split(&sep) {
                        out.push(part.to_string());
                    }
                }
                Ok(Value::ListString(out))
            }
            BuiltinOp::ListInterleave => {
                let Value::ListString(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_interleave espera List<String>",
                    ));
                };
                let Value::ListString(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_interleave espera List<String>",
                    ));
                };
                let max_len = a.len().max(b.len());
                let mut out = Vec::with_capacity(a.len() + b.len());
                for i in 0..max_len {
                    if let Some(x) = a.get(i) {
                        out.push(x.clone());
                    }
                    if let Some(y) = b.get(i) {
                        out.push(y.clone());
                    }
                }
                Ok(Value::ListString(out))
            }
            BuiltinOp::MapEntries => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_entries espera Map<String, String>",
                    ));
                };
                let TypeId::ListStruct(sid) = ret_ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "tipo de retorno inválido para map_entries",
                    ));
                };
                let out: Vec<Value> = m
                    .into_iter()
                    .map(|(k, v)| {
                        let mut fields = BTreeMap::new();
                        fields.insert("_0".to_string(), Value::String(k));
                        fields.insert("_1".to_string(), Value::String(v));
                        Value::Struct { id: sid, fields }
                    })
                    .collect();
                Ok(Value::ListStruct(out))
            }
            BuiltinOp::MapFromPairs => {
                let Value::ListStruct(pairs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_from_pairs espera List<(String, String)>",
                    ));
                };
                let mut out = BTreeMap::new();
                for item in pairs {
                    let Value::Struct { fields, .. } = item else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "map_from_pairs requiere tuplas (String, String)",
                        ));
                    };
                    let (Some(Value::String(k)), Some(Value::String(v))) =
                        (fields.get("_0"), fields.get("_1"))
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "map_from_pairs requiere tuplas (String, String)",
                        ));
                    };
                    out.insert(k.clone(), v.clone());
                }
                Ok(Value::MapStringString(out))
            }
            BuiltinOp::BytesPadLeft => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left espera Bytes",
                    ));
                };
                let Value::I64(target_len) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left espera target_len i64",
                    ));
                };
                let Value::I64(fill) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left espera fill i64",
                    ));
                };
                let Ok(tlen) = usize::try_from(target_len) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_pad_left no admite target_len negativo: {target_len}"),
                    ));
                };
                if tlen > 1_048_576 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left excede límite seguro de 1 MiB",
                    ));
                }
                let Ok(byte) = u8::try_from(fill) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_pad_left requiere byte en 0..=255 (recibido {fill})"),
                    ));
                };
                if bs.len() >= tlen {
                    return Ok(Value::Bytes(bs));
                }
                let mut out = vec![byte; tlen - bs.len()];
                out.extend_from_slice(&bs);
                Ok(Value::Bytes(out))
            }
            BuiltinOp::F64Fract
            | BuiltinOp::F64ToRadians
            | BuiltinOp::F64ToDegrees
            | BuiltinOp::F64Cbrt
            | BuiltinOp::F64Log2
            | BuiltinOp::F64Exp2
            | BuiltinOp::F64Tan
            | BuiltinOp::F64Asin
            | BuiltinOp::F64Acos
            | BuiltinOp::F64Sinh
            | BuiltinOp::F64Cosh
            | BuiltinOp::F64Tanh
            | BuiltinOp::F64Asinh
            | BuiltinOp::F64Acosh
            | BuiltinOp::F64Atanh
            | BuiltinOp::F64ExpM1
            | BuiltinOp::F64Ln1p
            | BuiltinOp::F64Atan => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando f64 requerido"));
                };
                let x = f64::from_bits(b);
                let out = match op {
                    BuiltinOp::F64Fract => x.fract(),
                    BuiltinOp::F64ToRadians => x.to_radians(),
                    BuiltinOp::F64ToDegrees => x.to_degrees(),
                    BuiltinOp::F64Cbrt => x.cbrt(),
                    BuiltinOp::F64Log2 => x.log2(),
                    BuiltinOp::F64Exp2 => x.exp2(),
                    BuiltinOp::F64Tan => x.tan(),
                    BuiltinOp::F64Asin => x.asin(),
                    BuiltinOp::F64Acos => x.acos(),
                    BuiltinOp::F64Sinh => x.sinh(),
                    BuiltinOp::F64Cosh => x.cosh(),
                    BuiltinOp::F64Tanh => x.tanh(),
                    BuiltinOp::F64Asinh => x.asinh(),
                    BuiltinOp::F64Acosh => x.acosh(),
                    BuiltinOp::F64Atanh => x.atanh(),
                    BuiltinOp::F64ExpM1 => x.exp_m1(),
                    BuiltinOp::F64Ln1p => x.ln_1p(),
                    _ => x.atan(),
                };
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::StrBetween => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between espera String",
                    ));
                };
                let Value::String(start) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between espera String",
                    ));
                };
                let Value::String(end) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between espera String",
                    ));
                };
                if start.is_empty() || end.is_empty() {
                    return Ok(Value::OptionString(None));
                }
                let found = s.find(&start).and_then(|i| {
                    let after = &s[i + start.len()..];
                    after.find(&end).map(|j| after[..j].to_string())
                });
                Ok(Value::OptionString(found))
            }
            BuiltinOp::ListPrefixSumI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_prefix_sum_i64 espera List<i64>",
                    ));
                };
                let mut acc: i64 = 0;
                let mut out = Vec::with_capacity(xs.len());
                for v in xs {
                    acc = acc.checked_add(v).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento en list_prefix_sum_i64")
                    })?;
                    out.push(acc);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::ListJoinI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_join_i64 espera List<i64>",
                    ));
                };
                let Value::String(sep) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_join_i64 espera separador String",
                    ));
                };
                let joined = xs
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(&sep);
                Ok(Value::String(joined))
            }
            BuiltinOp::MapFilterKeysPrefix => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_prefix espera Map<String, String>",
                    ));
                };
                let Value::String(pref) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_prefix espera prefijo String",
                    ));
                };
                let filtered: BTreeMap<String, String> = m
                    .into_iter()
                    .filter(|(k, _)| k.starts_with(&pref))
                    .collect();
                Ok(Value::MapStringString(filtered))
            }
            BuiltinOp::MapCountValuesGe => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_ge espera Map<String, i64>",
                    ));
                };
                let Value::I64(thr) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_ge espera umbral i64",
                    ));
                };
                let cnt = m.values().filter(|&&v| v >= thr).count() as i64;
                Ok(Value::I64(cnt))
            }
            BuiltinOp::BytesCountByte => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_count_byte espera Bytes",
                    ));
                };
                let Value::I64(bv) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_count_byte espera byte i64",
                    ));
                };
                let Ok(byte) = u8::try_from(bv) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_count_byte requiere byte en 0..=255 (recibido {bv})"),
                    ));
                };
                let cnt = bs.iter().filter(|&&x| x == byte).count() as i64;
                Ok(Value::I64(cnt))
            }
            BuiltinOp::BytesSliceEq => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq espera Bytes",
                    ));
                };
                let Value::I64(off) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq espera offset i64",
                    ));
                };
                let Value::Bytes(needle) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq espera needle Bytes",
                    ));
                };
                let matched = usize::try_from(off)
                    .ok()
                    .and_then(|o| o.checked_add(needle.len()).and_then(|e| bs.get(o..e)))
                    .is_some_and(|sl| sl == needle.as_slice());
                Ok(Value::Bool(matched))
            }
            BuiltinOp::StrRsplitN => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n espera String",
                    ));
                };
                let Value::String(sep) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n espera separador String",
                    ));
                };
                let Value::I64(max_p) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n espera max_parts i64",
                    ));
                };
                let Ok(n) = usize::try_from(max_p) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("str_rsplit_n requiere max_parts >= 0 (recibido {max_p})"),
                    ));
                };
                let parts: Vec<String> = if n == 0 {
                    Vec::new()
                } else {
                    s.rsplitn(n, sep.as_str())
                        .map(ToString::to_string)
                        .collect()
                };
                Ok(Value::ListString(parts))
            }
            BuiltinOp::StrRemoveMatches => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_remove_matches espera String",
                    ));
                };
                let Value::String(pat) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_remove_matches espera patrón String",
                    ));
                };
                let out = if pat.is_empty() {
                    s
                } else {
                    s.replace(pat.as_str(), "")
                };
                Ok(Value::String(out))
            }
            BuiltinOp::ListRunningMaxI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_running_max_i64 espera List<i64>",
                    ));
                };
                let mut out = Vec::with_capacity(xs.len());
                let mut cur = i64::MIN;
                for (i, v) in xs.into_iter().enumerate() {
                    cur = if i == 0 { v } else { cur.max(v) };
                    out.push(cur);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::ListDedupAdjacentStr => {
                let Value::ListString(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dedup_adjacent_str espera List<String>",
                    ));
                };
                let mut out: Vec<String> = Vec::with_capacity(xs.len());
                for s in xs {
                    if out.last().is_none_or(|prev| prev != &s) {
                        out.push(s);
                    }
                }
                Ok(Value::ListString(out))
            }
            BuiltinOp::MapUpdateAddI64 => {
                let Value::MapStringI64(mut m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 espera Map<String, i64>",
                    ));
                };
                let Value::String(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 espera clave String",
                    ));
                };
                let Value::I64(delta) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 espera delta i64",
                    ));
                };
                let prev = m.get(&k).copied().unwrap_or(0);
                let next = prev.checked_add(delta).ok_or_else(|| {
                    Diagnostic::error("NX300", span, "desbordamiento en map_update_add_i64")
                })?;
                m.insert(k, next);
                Ok(Value::MapStringI64(m))
            }
            BuiltinOp::MapSumValuesI64 => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_sum_values_i64 espera Map<String, i64>",
                    ));
                };
                let mut acc: i64 = 0;
                for &v in m.values() {
                    acc = acc.checked_add(v).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento en map_sum_values_i64")
                    })?;
                }
                Ok(Value::I64(acc))
            }
            BuiltinOp::BytesChunksHex => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_chunks_hex espera Bytes",
                    ));
                };
                let Value::I64(csz) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_chunks_hex espera chunk_size i64",
                    ));
                };
                if csz <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_chunks_hex requiere chunk_size > 0 (recibido {csz})"),
                    ));
                }
                let n = usize::try_from(csz).unwrap_or(1);
                let chunks: Vec<String> = bs.chunks(n).map(encode_hex).collect();
                Ok(Value::ListString(chunks))
            }
            BuiltinOp::StrCommonPrefix => {
                let Value::String(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_prefix espera String",
                    ));
                };
                let Value::String(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_prefix espera String",
                    ));
                };
                let pref: String = a
                    .chars()
                    .zip(b.chars())
                    .take_while(|(ca, cb)| ca == cb)
                    .map(|(ca, _)| ca)
                    .collect();
                Ok(Value::String(pref))
            }
            BuiltinOp::StrWrapWords => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_wrap_words espera String",
                    ));
                };
                let Value::I64(mw) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_wrap_words espera max_width i64",
                    ));
                };
                if mw <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("str_wrap_words requiere max_width > 0 (recibido {mw})"),
                    ));
                }
                let max_w = usize::try_from(mw).unwrap_or(1);
                let mut lines: Vec<String> = Vec::new();
                let mut cur = String::new();
                let mut cur_len = 0usize;
                for word in s.split_whitespace() {
                    let wlen = word.chars().count();
                    if cur.is_empty() {
                        cur.push_str(word);
                        cur_len = wlen;
                    } else if cur_len + 1 + wlen <= max_w {
                        cur.push(' ');
                        cur.push_str(word);
                        cur_len += 1 + wlen;
                    } else {
                        lines.push(std::mem::take(&mut cur));
                        cur.push_str(word);
                        cur_len = wlen;
                    }
                }
                if !cur.is_empty() {
                    lines.push(cur);
                }
                Ok(Value::ListString(lines))
            }
            BuiltinOp::ListRunningMinI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_running_min_i64 espera List<i64>",
                    ));
                };
                let mut out = Vec::with_capacity(xs.len());
                let mut cur = i64::MAX;
                for (i, v) in xs.into_iter().enumerate() {
                    cur = if i == 0 { v } else { cur.min(v) };
                    out.push(cur);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::ListFrequenciesStr => {
                let Value::ListString(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_frequencies_str espera List<String>",
                    ));
                };
                let mut freq: BTreeMap<String, i64> = BTreeMap::new();
                for s in xs {
                    *freq.entry(s).or_insert(0) += 1;
                }
                Ok(Value::MapStringI64(freq))
            }
            BuiltinOp::MapKeysSortedByValI64 => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_keys_sorted_by_val_i64 espera Map<String, i64>",
                    ));
                };
                let mut pairs: Vec<(String, i64)> = m.into_iter().collect();
                pairs.sort_by(|(ka, va), (kb, vb)| vb.cmp(va).then_with(|| ka.cmp(kb)));
                Ok(Value::ListString(
                    pairs.into_iter().map(|(k, _)| k).collect(),
                ))
            }
            BuiltinOp::BytesStartsWithHex => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex espera Bytes",
                    ));
                };
                let Value::String(hex) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex espera String hexadecimal",
                    ));
                };
                let hb = hex.as_bytes();
                if hb.len() % 2 != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex requiere cadena hexadecimal de longitud par",
                    ));
                }
                let mut pref = Vec::with_capacity(hb.len() / 2);
                for pair in hb.as_chunks::<2>().0 {
                    let hi = (pair[0] as char).to_digit(16);
                    let lo = (pair[1] as char).to_digit(16);
                    let (Some(h), Some(l)) = (hi, lo) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_starts_with_hex contiene dígito hexadecimal inválido",
                        ));
                    };
                    pref.push(((h << 4) | l) as u8);
                }
                Ok(Value::Bool(bs.starts_with(&pref)))
            }
            BuiltinOp::BytesHammingDistance => {
                let Value::Bytes(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_hamming_distance espera Bytes",
                    ));
                };
                let Value::Bytes(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_hamming_distance espera Bytes",
                    ));
                };
                if a.len() != b.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_hamming_distance requiere igual longitud ({} != {})",
                            a.len(),
                            b.len()
                        ),
                    ));
                }
                let dist: i64 = a
                    .iter()
                    .zip(b.iter())
                    .map(|(&x, &y)| i64::from((x ^ y).count_ones()))
                    .sum();
                Ok(Value::I64(dist))
            }
            BuiltinOp::StrCommonSuffix => {
                let Value::String(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_suffix espera String",
                    ));
                };
                let Value::String(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_suffix espera String",
                    ));
                };
                let mut rev: Vec<char> = a
                    .chars()
                    .rev()
                    .zip(b.chars().rev())
                    .take_while(|(ca, cb)| ca == cb)
                    .map(|(ca, _)| ca)
                    .collect();
                rev.reverse();
                Ok(Value::String(rev.into_iter().collect()))
            }
            BuiltinOp::StrEscapeJson => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_escape_json espera String",
                    ));
                };
                let mut out = String::with_capacity(s.len());
                for c in s.chars() {
                    match c {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        '\u{08}' => out.push_str("\\b"),
                        '\u{0C}' => out.push_str("\\f"),
                        _ if (c as u32) < 0x20 => {
                            out.push_str(&format!("\\u{:04x}", c as u32));
                        }
                        _ => out.push(c),
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::ListArgmaxI64 | BuiltinOp::ListArgminI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_argmax_i64/list_argmin_i64 espera List<i64>",
                    ));
                };
                let mut best: Option<(usize, i64)> = None;
                for (i, v) in xs.into_iter().enumerate() {
                    match best {
                        None => best = Some((i, v)),
                        Some((_, bv)) => {
                            let better = if op == BuiltinOp::ListArgmaxI64 {
                                v > bv
                            } else {
                                v < bv
                            };
                            if better {
                                best = Some((i, v));
                            }
                        }
                    }
                }
                Ok(Value::OptionI64(best.map(|(i, _)| i as i64)))
            }
            BuiltinOp::MapFilterMinI64 => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_min_i64 espera Map<String, i64>",
                    ));
                };
                let Value::I64(mv) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_min_i64 espera umbral i64",
                    ));
                };
                let out: BTreeMap<String, i64> = m.into_iter().filter(|(_, v)| *v >= mv).collect();
                Ok(Value::MapStringI64(out))
            }
            BuiltinOp::BytesEndsWithHex => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex espera Bytes",
                    ));
                };
                let Value::String(hex) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex espera String hexadecimal",
                    ));
                };
                let hb = hex.as_bytes();
                if hb.len() % 2 != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex requiere cadena hexadecimal de longitud par",
                    ));
                }
                let mut suff = Vec::with_capacity(hb.len() / 2);
                for pair in hb.as_chunks::<2>().0 {
                    let hi = (pair[0] as char).to_digit(16);
                    let lo = (pair[1] as char).to_digit(16);
                    let (Some(h), Some(l)) = (hi, lo) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_ends_with_hex contiene dígito hexadecimal inválido",
                        ));
                    };
                    suff.push(((h << 4) | l) as u8);
                }
                Ok(Value::Bool(bs.ends_with(&suff)))
            }
            BuiltinOp::BytesXorHex => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex espera Bytes",
                    ));
                };
                let Value::String(hex) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex espera String hexadecimal",
                    ));
                };
                let hb = hex.as_bytes();
                if hb.is_empty() || hb.len() % 2 != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex requiere clave hexadecimal no vacía de longitud par",
                    ));
                }
                let mut key = Vec::with_capacity(hb.len() / 2);
                for pair in hb.as_chunks::<2>().0 {
                    let hi = (pair[0] as char).to_digit(16);
                    let lo = (pair[1] as char).to_digit(16);
                    let (Some(h), Some(l)) = (hi, lo) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_xor_hex contiene dígito hexadecimal inválido",
                        ));
                    };
                    key.push(((h << 4) | l) as u8);
                }
                let out: Vec<u8> = bs
                    .iter()
                    .enumerate()
                    .map(|(i, &b)| b ^ key[i % key.len()])
                    .collect();
                Ok(Value::Bytes(out))
            }
            BuiltinOp::StrIndentLines => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_indent_lines espera String",
                    ));
                };
                let Value::String(prefix) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_indent_lines espera prefijo String",
                    ));
                };
                let out = s
                    .split('\n')
                    .map(|line| {
                        if line.is_empty() {
                            String::new()
                        } else {
                            format!("{prefix}{line}")
                        }
                    })
                    .collect::<Vec<String>>()
                    .join("\n");
                Ok(Value::String(out))
            }
            BuiltinOp::StrDedentLines => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_dedent_lines espera String",
                    ));
                };
                let lines: Vec<&str> = s.split('\n').collect();
                let min_indent = lines
                    .iter()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
                    .min()
                    .unwrap_or(0);
                let out = lines
                    .into_iter()
                    .map(|l| {
                        if l.trim().is_empty() {
                            String::new()
                        } else {
                            l.chars().skip(min_indent).collect::<String>()
                        }
                    })
                    .collect::<Vec<String>>()
                    .join("\n");
                Ok(Value::String(out))
            }
            BuiltinOp::ListMedianI64 => {
                let Value::ListI64(mut xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_median_i64 espera List<i64>",
                    ));
                };
                if xs.is_empty() {
                    return Ok(Value::OptionI64(None));
                }
                xs.sort_unstable();
                let n = xs.len();
                let med = if n % 2 == 1 {
                    xs[n / 2]
                } else {
                    let a = xs[n / 2 - 1];
                    let b = xs[n / 2];
                    (a & b).wrapping_add((a ^ b) >> 1)
                };
                Ok(Value::OptionI64(Some(med)))
            }
            BuiltinOp::ListWindowMaxI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_max_i64 espera List<i64>",
                    ));
                };
                let Value::I64(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_max_i64 espera ventana i64",
                    ));
                };
                if k <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_window_max_i64 requiere ventana > 0 (recibido {k})"),
                    ));
                }
                let w = usize::try_from(k).unwrap_or(1);
                if xs.len() < w {
                    return Ok(Value::ListI64(Vec::new()));
                }
                let out: Vec<i64> = xs
                    .windows(w)
                    .filter_map(|win| win.iter().copied().max())
                    .collect();
                Ok(Value::ListI64(out))
            }
            BuiltinOp::MapFilterMaxI64 => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_max_i64 espera Map<String, i64>",
                    ));
                };
                let Value::I64(mv) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_max_i64 espera techo i64",
                    ));
                };
                let out: BTreeMap<String, i64> = m.into_iter().filter(|(_, v)| *v <= mv).collect();
                Ok(Value::MapStringI64(out))
            }
            BuiltinOp::BytesTrimZeroPrefix => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_trim_zero_prefix espera Bytes",
                    ));
                };
                let skip = bs.iter().take_while(|&&b| b == 0).count();
                Ok(Value::Bytes(bs[skip..].to_vec()))
            }
            BuiltinOp::BytesCrc32 => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_crc32 espera Bytes"));
                };
                let mut crc: u32 = 0xFFFF_FFFF;
                for &byte in &bs {
                    crc ^= u32::from(byte);
                    for _ in 0..8 {
                        let mask = (crc & 1).wrapping_neg();
                        crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                    }
                }
                Ok(Value::I64(i64::from(!crc)))
            }
            BuiltinOp::StrStripAnsi => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_strip_ansi espera String",
                    ));
                };
                let mut out = String::with_capacity(s.len());
                let mut chars = s.chars().peekable();
                while let Some(c) = chars.next() {
                    if c == '\x1b' && chars.peek() == Some(&'[') {
                        chars.next();
                        for nc in chars.by_ref() {
                            if ('@'..='~').contains(&nc) {
                                break;
                            }
                        }
                    } else {
                        out.push(c);
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::StrPadCenter => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_pad_center espera String",
                    ));
                };
                let Value::I64(w_i64) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_pad_center espera width i64",
                    ));
                };
                let Value::String(pad) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_pad_center espera pad String",
                    ));
                };
                if w_i64 < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("str_pad_center requiere width >= 0 (recibido {w_i64})"),
                    ));
                }
                let ch = pad.chars().next().unwrap_or(' ');
                let w = usize::try_from(w_i64).unwrap_or(0);
                let cur = s.chars().count();
                if cur >= w {
                    return Ok(Value::String(s));
                }
                let total = w - cur;
                let left = total / 2;
                let right = total - left;
                let mut out = String::with_capacity(s.len() + total * ch.len_utf8());
                for _ in 0..left {
                    out.push(ch);
                }
                out.push_str(&s);
                for _ in 0..right {
                    out.push(ch);
                }
                Ok(Value::String(out))
            }
            BuiltinOp::ListWindowMinI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_min_i64 espera List<i64>",
                    ));
                };
                let Value::I64(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_min_i64 espera ventana i64",
                    ));
                };
                if k <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_window_min_i64 requiere ventana > 0 (recibido {k})"),
                    ));
                }
                let w = usize::try_from(k).unwrap_or(1);
                if xs.len() < w {
                    return Ok(Value::ListI64(Vec::new()));
                }
                let out: Vec<i64> = xs
                    .windows(w)
                    .filter_map(|win| win.iter().copied().min())
                    .collect();
                Ok(Value::ListI64(out))
            }
            BuiltinOp::ListPercentileI64 => {
                let Value::ListI64(mut xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_percentile_i64 espera List<i64>",
                    ));
                };
                let Value::I64(p) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_percentile_i64 espera percentil i64",
                    ));
                };
                if !(0..=100).contains(&p) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_percentile_i64 requiere percentil en [0, 100] (recibido {p})"
                        ),
                    ));
                }
                if xs.is_empty() {
                    return Ok(Value::OptionI64(None));
                }
                xs.sort_unstable();
                let idx = (((p as u128) * ((xs.len() - 1) as u128)) / 100) as usize;
                Ok(Value::OptionI64(Some(xs[idx])))
            }
            BuiltinOp::MapFilterKeysSuffix => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_suffix espera Map<String, String>",
                    ));
                };
                let Value::String(suf) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_suffix espera sufijo String",
                    ));
                };
                let out: BTreeMap<String, String> = m
                    .into_iter()
                    .filter(|(k, _)| k.ends_with(suf.as_str()))
                    .collect();
                Ok(Value::MapStringString(out))
            }
            BuiltinOp::BytesTrimZeroSuffix => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_trim_zero_suffix espera Bytes",
                    ));
                };
                let end = bs.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
                Ok(Value::Bytes(bs[..end].to_vec()))
            }
            BuiltinOp::BytesAdler32 => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_adler32 espera Bytes",
                    ));
                };
                const MOD: u32 = 65521;
                let mut s1: u32 = 1;
                let mut s2: u32 = 0;
                for &byte in &bs {
                    s1 = (s1 + u32::from(byte)) % MOD;
                    s2 = (s2 + s1) % MOD;
                }
                Ok(Value::I64(i64::from((s2 << 16) | s1)))
            }
            BuiltinOp::F64MulAdd => {
                let Value::F64(ab) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_mul_add espera f64"));
                };
                let Value::F64(bb) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_mul_add espera f64"));
                };
                let Value::F64(cb) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_mul_add espera f64"));
                };
                let out = f64::from_bits(ab).mul_add(f64::from_bits(bb), f64::from_bits(cb));
                Ok(Value::F64(out.to_bits()))
            }
            BuiltinOp::F64IsSignPositive | BuiltinOp::F64IsSignNegative => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando f64 requerido"));
                };
                let x = f64::from_bits(b);
                let out = if op == BuiltinOp::F64IsSignPositive {
                    x.is_sign_positive()
                } else {
                    x.is_sign_negative()
                };
                Ok(Value::Bool(out))
            }
            BuiltinOp::StrSlugify => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_slugify espera String",
                    ));
                };
                let mut out = String::with_capacity(s.len());
                let mut prev_dash = true;
                for c in s.chars() {
                    if c.is_ascii_alphanumeric() {
                        out.push(c.to_ascii_lowercase());
                        prev_dash = false;
                    } else if !prev_dash {
                        out.push('-');
                        prev_dash = true;
                    }
                }
                if out.ends_with('-') {
                    out.pop();
                }
                Ok(Value::String(out))
            }
            BuiltinOp::StrLevenshtein => {
                let Value::String(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_levenshtein espera String",
                    ));
                };
                let Value::String(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_levenshtein espera String",
                    ));
                };
                let av: Vec<char> = a.chars().collect();
                let bv: Vec<char> = b.chars().collect();
                let m = av.len();
                let n = bv.len();
                let dist = if m == 0 {
                    n
                } else if n == 0 {
                    m
                } else {
                    let mut prev: Vec<usize> = (0..=n).collect();
                    let mut curr = vec![0usize; n + 1];
                    for (i, &ac) in av.iter().enumerate() {
                        curr[0] = i + 1;
                        for (j, &bc) in bv.iter().enumerate() {
                            let cost = usize::from(ac != bc);
                            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
                        }
                        std::mem::swap(&mut prev, &mut curr);
                    }
                    prev[n]
                };
                Ok(Value::I64(dist as i64))
            }
            BuiltinOp::ListRotateLeftI64 => {
                let Value::ListI64(mut xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_left_i64 espera List<i64>",
                    ));
                };
                let Value::I64(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_left_i64 espera desplazamiento i64",
                    ));
                };
                if k < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("list_rotate_left_i64 requiere desplazamiento >= 0 (recibido {k})"),
                    ));
                }
                if !xs.is_empty() {
                    let shift = (k as usize) % xs.len();
                    xs.rotate_left(shift);
                }
                Ok(Value::ListI64(xs))
            }
            BuiltinOp::ListDotI64 => {
                let Value::ListI64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dot_i64 espera List<i64>",
                    ));
                };
                let Value::ListI64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dot_i64 espera List<i64>",
                    ));
                };
                if a.len() != b.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_dot_i64 requiere longitudes iguales ({} != {})",
                            a.len(),
                            b.len()
                        ),
                    ));
                }
                let mut acc: i64 = 0;
                for (&x, &y) in a.iter().zip(b.iter()) {
                    let prod = x.checked_mul(y).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "overflow en list_dot_i64")
                    })?;
                    acc = acc.checked_add(prod).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "overflow en list_dot_i64")
                    })?;
                }
                Ok(Value::I64(acc))
            }
            BuiltinOp::MapPickKeysStr => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_pick_keys_str espera Map<String, String>",
                    ));
                };
                let Value::ListString(keys) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_pick_keys_str espera List<String>",
                    ));
                };
                let mut out = BTreeMap::new();
                for k in keys {
                    if let Some(v) = m.get(&k) {
                        out.insert(k, v.clone());
                    }
                }
                Ok(Value::MapStringString(out))
            }
            BuiltinOp::BytesIsUtf8 => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_is_utf8 espera Bytes",
                    ));
                };
                Ok(Value::Bool(std::str::from_utf8(&bs).is_ok()))
            }
            BuiltinOp::BytesFnv1a64 => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_fnv1a_64 espera Bytes",
                    ));
                };
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for &byte in &bs {
                    h ^= u64::from(byte);
                    h = h.wrapping_mul(0x0000_0100_0000_01b3);
                }
                Ok(Value::I64(h as i64))
            }
            BuiltinOp::F64IsInfinite | BuiltinOp::F64IsSubnormal => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando f64 requerido"));
                };
                let x = f64::from_bits(b);
                let out = if op == BuiltinOp::F64IsInfinite {
                    x.is_infinite()
                } else {
                    x.is_subnormal()
                };
                Ok(Value::Bool(out))
            }
            BuiltinOp::F64ClassifyStr => {
                let Value::F64(b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_classify_str espera f64",
                    ));
                };
                let label = match f64::from_bits(b).classify() {
                    std::num::FpCategory::Nan => "nan",
                    std::num::FpCategory::Infinite => "infinite",
                    std::num::FpCategory::Zero => "zero",
                    std::num::FpCategory::Subnormal => "subnormal",
                    std::num::FpCategory::Normal => "normal",
                };
                Ok(Value::String(label.to_string()))
            }
            BuiltinOp::StrCamelToSnake => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_camel_to_snake espera String",
                    ));
                };
                let chars: Vec<char> = s.chars().collect();
                let mut out = String::with_capacity(s.len() + 4);
                for (i, &ch) in chars.iter().enumerate() {
                    if ch.is_ascii_uppercase() {
                        if i > 0
                            && !out.ends_with('_')
                            && (chars[i - 1].is_ascii_lowercase()
                                || chars[i - 1].is_ascii_digit()
                                || (chars[i - 1].is_ascii_uppercase()
                                    && i + 1 < chars.len()
                                    && chars[i + 1].is_ascii_lowercase()))
                        {
                            out.push('_');
                        }
                        out.push(ch.to_ascii_lowercase());
                    } else if ch == '-' || ch == ' ' {
                        if !out.is_empty() && !out.ends_with('_') {
                            out.push('_');
                        }
                    } else {
                        out.push(ch);
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::StrSnakeToCamel => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_snake_to_camel espera String",
                    ));
                };
                let mut out = String::with_capacity(s.len());
                let mut cap_next = false;
                for ch in s.chars() {
                    if ch == '_' || ch == '-' {
                        if !out.is_empty() {
                            cap_next = true;
                        }
                    } else if cap_next {
                        out.push(ch.to_ascii_uppercase());
                        cap_next = false;
                    } else {
                        out.push(ch.to_ascii_lowercase());
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::ListRotateRightI64 => {
                let Value::ListI64(mut xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_right_i64 espera List<i64>",
                    ));
                };
                let Value::I64(k) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_right_i64 espera desplazamiento i64",
                    ));
                };
                if k < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_rotate_right_i64 requiere desplazamiento >= 0 (recibido {k})"
                        ),
                    ));
                }
                if !xs.is_empty() {
                    let shift = ((k as u64) % (xs.len() as u64)) as usize;
                    xs.rotate_right(shift);
                }
                Ok(Value::ListI64(xs))
            }
            BuiltinOp::ListGcdI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_gcd_i64 espera List<i64>",
                    ));
                };
                let mut acc: u64 = 0;
                for x in xs {
                    let mut a = acc;
                    let mut b = x.unsigned_abs();
                    while b != 0 {
                        let r = a % b;
                        a = b;
                        b = r;
                    }
                    acc = a;
                }
                if (acc as i64) < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_gcd_i64 overflow: resultado 2^63 excede i64::MAX",
                    ));
                }
                Ok(Value::I64(acc as i64))
            }
            BuiltinOp::MapOmitKeysStr => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_omit_keys_str espera Map<String, String>",
                    ));
                };
                let Value::ListString(keys) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_omit_keys_str espera List<String>",
                    ));
                };
                let omit: HashSet<String> = keys.into_iter().collect();
                let mut out = BTreeMap::new();
                for (k, v) in m {
                    if !omit.contains(&k) {
                        out.insert(k, v);
                    }
                }
                Ok(Value::MapStringString(out))
            }
            BuiltinOp::BytesToBase64 => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_base64 espera Bytes",
                    ));
                };
                const B64: &[u8; 64] =
                    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
                let mut out = String::with_capacity(bs.len().div_ceil(3) * 4);
                for chunk in bs.chunks(3) {
                    let b0 = u32::from(chunk[0]);
                    let b1 = if chunk.len() > 1 {
                        u32::from(chunk[1])
                    } else {
                        0
                    };
                    let b2 = if chunk.len() > 2 {
                        u32::from(chunk[2])
                    } else {
                        0
                    };
                    let triple = (b0 << 16) | (b1 << 8) | b2;
                    out.push(B64[((triple >> 18) & 0x3F) as usize] as char);
                    out.push(B64[((triple >> 12) & 0x3F) as usize] as char);
                    if chunk.len() > 1 {
                        out.push(B64[((triple >> 6) & 0x3F) as usize] as char);
                    } else {
                        out.push('=');
                    }
                    if chunk.len() > 2 {
                        out.push(B64[(triple & 0x3F) as usize] as char);
                    } else {
                        out.push('=');
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::BytesFromBase64 => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_base64 espera String",
                    ));
                };
                let raw = s.as_bytes();
                if !raw.len().is_multiple_of(4) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_base64 requiere longitud múltiplo de 4",
                    ));
                }
                let dec = |c: u8| -> Option<u8> {
                    match c {
                        b'A'..=b'Z' => Some(c - b'A'),
                        b'a'..=b'z' => Some(c - b'a' + 26),
                        b'0'..=b'9' => Some(c - b'0' + 52),
                        b'+' => Some(62),
                        b'/' => Some(63),
                        _ => None,
                    }
                };
                let mut out = Vec::with_capacity((raw.len() / 4) * 3);
                for (ci, chunk) in raw.as_chunks::<4>().0.iter().enumerate() {
                    let is_last = (ci + 1) * 4 == raw.len();
                    let Some(v0) = dec(chunk[0]) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_from_base64 carácter inválido",
                        ));
                    };
                    let Some(v1) = dec(chunk[1]) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_from_base64 carácter inválido",
                        ));
                    };
                    if chunk[2] == b'=' {
                        if !is_last || chunk[3] != b'=' || (v1 & 0x0F) != 0 {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_from_base64 padding inválido",
                            ));
                        }
                        out.push((v0 << 2) | (v1 >> 4));
                    } else {
                        let Some(v2) = dec(chunk[2]) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_from_base64 carácter inválido",
                            ));
                        };
                        if chunk[3] == b'=' {
                            if !is_last || (v2 & 0x03) != 0 {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    span,
                                    "bytes_from_base64 padding inválido",
                                ));
                            }
                            out.push((v0 << 2) | (v1 >> 4));
                            out.push((v1 << 4) | (v2 >> 2));
                        } else {
                            let Some(v3) = dec(chunk[3]) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    span,
                                    "bytes_from_base64 carácter inválido",
                                ));
                            };
                            out.push((v0 << 2) | (v1 >> 4));
                            out.push((v1 << 4) | (v2 >> 2));
                            out.push((v2 << 6) | v3);
                        }
                    }
                }
                Ok(Value::Bytes(out))
            }
            BuiltinOp::BytesPush => {
                let Value::Bytes(mut bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_push espera Bytes"));
                };
                let Value::I64(v) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_push espera i64"));
                };
                let Ok(byte) = u8::try_from(v) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("valor de byte fuera de rango [0, 255]: {v}"),
                    ));
                };
                bs.push(byte);
                Ok(Value::Bytes(bs))
            }
            BuiltinOp::BytesGet => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_get espera Bytes"));
                };
                let Value::I64(idx) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_get espera índice i64",
                    ));
                };
                let out = usize::try_from(idx)
                    .ok()
                    .and_then(|u| bs.get(u).copied())
                    .map(i64::from);
                Ok(Value::OptionI64(out))
            }
            BuiltinOp::BytesSlice => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_slice espera Bytes"));
                };
                let Value::I64(start) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice espera start i64",
                    ));
                };
                let Value::I64(end) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice espera end i64",
                    ));
                };
                let (Ok(s), Ok(e)) = (usize::try_from(start), usize::try_from(end)) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("rango de bytes_slice negativo: [{start}, {end})"),
                    ));
                };
                if s > e || e > bs.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "rango de bytes_slice [{s}, {e}) fuera de límites (len={})",
                            bs.len()
                        ),
                    ));
                }
                Ok(Value::Bytes(bs[s..e].to_vec()))
            }
            BuiltinOp::BytesConcat => {
                let Value::Bytes(mut a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_concat espera Bytes",
                    ));
                };
                let Value::Bytes(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_concat espera Bytes",
                    ));
                };
                a.extend_from_slice(&b);
                Ok(Value::Bytes(a))
            }
            BuiltinOp::BytesXor => {
                let Value::Bytes(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_xor espera Bytes"));
                };
                let Value::Bytes(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_xor espera Bytes"));
                };
                if a.len() != b.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_xor requiere longitudes iguales ({} != {})",
                            a.len(),
                            b.len()
                        ),
                    ));
                }
                let out: Vec<u8> = a.iter().zip(b.iter()).map(|(x, y)| x ^ y).collect();
                Ok(Value::Bytes(out))
            }
            BuiltinOp::Sha256Hex => match self.eval_expr(&args[0], env)? {
                Value::String(s) => Ok(Value::String(sha256_hex_bytes(s.as_bytes()))),
                Value::Bytes(bs) => Ok(Value::String(sha256_hex_bytes(&bs))),
                _ => Err(Diagnostic::error(
                    "NX300",
                    span,
                    "sha256_hex espera String o Bytes",
                )),
            },
            BuiltinOp::BitAnd | BuiltinOp::BitOr | BuiltinOp::BitXor => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let res = match op {
                    BuiltinOp::BitAnd => a & b,
                    BuiltinOp::BitOr => a | b,
                    _ => a ^ b,
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::BitNot => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bit_not requiere i64"));
                };
                Ok(Value::I64(!a))
            }
            BuiltinOp::CountOnes | BuiltinOp::LeadingZeros | BuiltinOp::TrailingZeros => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "conteo de bits requiere i64",
                    ));
                };
                let count = match op {
                    BuiltinOp::CountOnes => a.count_ones() as i64,
                    BuiltinOp::LeadingZeros => a.leading_zeros() as i64,
                    _ => a.trailing_zeros() as i64,
                };
                Ok(Value::I64(count))
            }
            BuiltinOp::Shl
            | BuiltinOp::Shr
            | BuiltinOp::Sar
            | BuiltinOp::BitGet
            | BuiltinOp::BitSet
            | BuiltinOp::BitClear
            | BuiltinOp::BitToggle
            | BuiltinOp::RotateLeft
            | BuiltinOp::RotateRight => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(s) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "desplazamiento i64 requerido",
                    ));
                };
                if !(0..=63).contains(&s) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("desplazamiento/índice de bit fuera de rango [0, 63]: {s}"),
                    ));
                }
                let res = match op {
                    BuiltinOp::Shl => ((a as u64) << (s as u32)) as i64,
                    BuiltinOp::Shr => ((a as u64) >> (s as u32)) as i64,
                    BuiltinOp::Sar => a >> (s as u32),
                    BuiltinOp::BitGet => (((a as u64) >> (s as u32)) & 1) as i64,
                    BuiltinOp::BitSet => ((a as u64) | (1u64 << (s as u32))) as i64,
                    BuiltinOp::BitClear => ((a as u64) & !(1u64 << (s as u32))) as i64,
                    BuiltinOp::BitToggle => ((a as u64) ^ (1u64 << (s as u32))) as i64,
                    BuiltinOp::RotateLeft => (a as u64).rotate_left(s as u32) as i64,
                    _ => (a as u64).rotate_right(s as u32) as i64,
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::BitMask => {
                let Value::I64(n) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bit_mask espera i64"));
                };
                if !(0..=64).contains(&n) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bit_mask longitud fuera de rango [0, 64]: {n}"),
                    ));
                }
                let res = if n == 64 {
                    -1i64
                } else {
                    ((1u64 << (n as u32)) - 1) as i64
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::BitExtract => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bit_extract espera i64"));
                };
                let Value::I64(off) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_extract espera offset i64",
                    ));
                };
                let Value::I64(len) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_extract espera longitud i64",
                    ));
                };
                if !(0..=64).contains(&off) || !(0..=64).contains(&len) || off + len > 64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bit_extract rango inválido: offset={off}, len={len} (requiere 0 <= offset, len <= 64 y offset + len <= 64)"
                        ),
                    ));
                }
                let res = if len == 0 {
                    0i64
                } else if len == 64 {
                    a
                } else {
                    (((a as u64) >> (off as u32)) & ((1u64 << (len as u32)) - 1)) as i64
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::SaturatingPow => {
                let Value::I64(base) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "saturating_pow espera base i64",
                    ));
                };
                let Value::I64(exp) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "saturating_pow espera exponente i64",
                    ));
                };
                if exp < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("saturating_pow no admite exponente negativo: {exp}"),
                    ));
                }
                let mut acc: i64 = 1;
                let mut b: i64 = base;
                let mut e: i64 = exp;
                while e > 0 {
                    if (e & 1) != 0 {
                        acc = acc.saturating_mul(b);
                    }
                    e >>= 1;
                    if e > 0 {
                        b = b.saturating_mul(b);
                    }
                }
                Ok(Value::I64(acc))
            }
            BuiltinOp::BitReplace => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bit_replace espera i64"));
                };
                let Value::I64(off) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_replace espera offset i64",
                    ));
                };
                let Value::I64(width) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_replace espera ancho i64",
                    ));
                };
                let Value::I64(val) = self.eval_expr(&args[3], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_replace espera valor i64",
                    ));
                };
                if !(0..=64).contains(&off) || !(0..=64).contains(&width) || off + width > 64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bit_replace rango inválido: offset={off}, width={width} (requiere 0 <= offset, width <= 64 y offset + width <= 64)"
                        ),
                    ));
                }
                let res = if width == 0 {
                    x
                } else if width == 64 {
                    val
                } else {
                    let mask = (1u64 << (width as u32)) - 1;
                    let cleared = (x as u64) & !(mask << (off as u32));
                    let inserted = ((val as u64) & mask) << (off as u32);
                    (cleared | inserted) as i64
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::WrappingPow => {
                let Value::I64(base) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "wrapping_pow espera base i64",
                    ));
                };
                let Value::I64(exp) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "wrapping_pow espera exponente i64",
                    ));
                };
                if exp < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("wrapping_pow no admite exponente negativo: {exp}"),
                    ));
                }
                let mut acc: i64 = 1;
                let mut b: i64 = base;
                let mut e: i64 = exp;
                while e > 0 {
                    if (e & 1) != 0 {
                        acc = acc.wrapping_mul(b);
                    }
                    e >>= 1;
                    if e > 0 {
                        b = b.wrapping_mul(b);
                    }
                }
                Ok(Value::I64(acc))
            }
            BuiltinOp::SignExtend => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "sign_extend espera i64",
                    ));
                };
                let Value::I64(bits) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "sign_extend espera bits i64",
                    ));
                };
                if !(1..=64).contains(&bits) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("sign_extend requiere bits en 1..=64 (recibido {bits})"),
                    ));
                }
                let sh = (64 - bits) as u32;
                Ok(Value::I64(x.wrapping_shl(sh) >> sh))
            }
            BuiltinOp::ZeroExtend => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "zero_extend espera i64",
                    ));
                };
                let Value::I64(bits) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "zero_extend espera bits i64",
                    ));
                };
                if !(1..=64).contains(&bits) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("zero_extend requiere bits en 1..=64 (recibido {bits})"),
                    ));
                }
                let sh = (64 - bits) as u32;
                Ok(Value::I64((((x as u64).wrapping_shl(sh)) >> sh) as i64))
            }
            BuiltinOp::GcdI64 => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "gcd_i64 espera i64"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "gcd_i64 espera i64"));
                };
                let mut u = a.unsigned_abs();
                let mut v = b.unsigned_abs();
                while v != 0 {
                    let r = u % v;
                    u = v;
                    v = r;
                }
                if (u as i64) < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "gcd_i64 overflow: resultado 2^63 excede i64::MAX",
                    ));
                }
                Ok(Value::I64(u as i64))
            }
            BuiltinOp::SaturatingAdd | BuiltinOp::SaturatingSub | BuiltinOp::SaturatingMul => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let res = match op {
                    BuiltinOp::SaturatingAdd => a.saturating_add(b),
                    BuiltinOp::SaturatingSub => a.saturating_sub(b),
                    _ => a.saturating_mul(b),
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::WrappingAdd | BuiltinOp::WrappingSub | BuiltinOp::WrappingMul => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let res = match op {
                    BuiltinOp::WrappingAdd => a.wrapping_add(b),
                    BuiltinOp::WrappingSub => a.wrapping_sub(b),
                    _ => a.wrapping_mul(b),
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::CheckedAdd
            | BuiltinOp::CheckedSub
            | BuiltinOp::CheckedMul
            | BuiltinOp::CheckedDiv
            | BuiltinOp::CheckedRem
            | BuiltinOp::CheckedShl
            | BuiltinOp::CheckedShr
            | BuiltinOp::CheckedPow => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let res = match op {
                    BuiltinOp::CheckedAdd => a.checked_add(b),
                    BuiltinOp::CheckedSub => a.checked_sub(b),
                    BuiltinOp::CheckedMul => a.checked_mul(b),
                    BuiltinOp::CheckedDiv => a.checked_div(b),
                    BuiltinOp::CheckedRem => a.checked_rem(b),
                    BuiltinOp::CheckedShl => {
                        if (0..=63).contains(&b) {
                            Some(((a as u64) << (b as u32)) as i64)
                        } else {
                            None
                        }
                    }
                    BuiltinOp::CheckedShr => {
                        if (0..=63).contains(&b) {
                            Some(((a as u64) >> (b as u32)) as i64)
                        } else {
                            None
                        }
                    }
                    _ => {
                        if b < 0 {
                            None
                        } else if a == 1 {
                            Some(1)
                        } else if a == 0 {
                            Some(if b == 0 { 1 } else { 0 })
                        } else if a == -1 {
                            Some(if (b & 1) == 0 { 1 } else { -1 })
                        } else {
                            u32::try_from(b).ok().and_then(|e| a.checked_pow(e))
                        }
                    }
                };
                Ok(Value::OptionI64(res))
            }
            BuiltinOp::Signum => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "signum espera i64"));
                };
                Ok(Value::I64(a.signum()))
            }
            BuiltinOp::Midpoint => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "midpoint espera i64"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "midpoint espera i64"));
                };
                Ok(Value::I64((a & b).wrapping_add((a ^ b) >> 1)))
            }
            BuiltinOp::DivEuclid | BuiltinOp::RemEuclid => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let res = if op == BuiltinOp::DivEuclid {
                    a.checked_div_euclid(b)
                } else {
                    a.checked_rem_euclid(b)
                };
                match res {
                    Some(v) => Ok(Value::I64(v)),
                    None => Err(Diagnostic::error(
                        "NX300",
                        span,
                        "división/módulo euclidiano inválido (división por cero u overflow MIN/-1)",
                    )),
                }
            }
            BuiltinOp::PowI64 => {
                let Value::I64(base) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "pow_i64 espera base i64"));
                };
                let Value::I64(exp) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "pow_i64 espera exponente i64",
                    ));
                };
                if exp < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("pow_i64 no admite exponente negativo: {exp}"),
                    ));
                }
                let mut acc: i64 = 1;
                let mut b: i64 = base;
                let mut e: i64 = exp;
                while e > 0 {
                    if (e & 1) != 0 {
                        acc = acc.checked_mul(b).ok_or_else(|| {
                            Diagnostic::error("NX300", span, "desbordamiento entero en pow_i64")
                        })?;
                    }
                    e >>= 1;
                    if e > 0 {
                        b = b.checked_mul(b).ok_or_else(|| {
                            Diagnostic::error("NX300", span, "desbordamiento entero en pow_i64")
                        })?;
                    }
                }
                Ok(Value::I64(acc))
            }
            BuiltinOp::IsPowerOfTwo => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_power_of_two espera i64",
                    ));
                };
                Ok(Value::Bool(x > 0 && (x & (x - 1)) == 0))
            }
            BuiltinOp::Ilog2 => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "ilog2 espera i64"));
                };
                if x <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("ilog2 requiere entero positivo > 0 (recibido {x})"),
                    ));
                }
                Ok(Value::I64(63 - (x.leading_zeros() as i64)))
            }
            BuiltinOp::NextPowerOfTwo => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "next_power_of_two espera i64",
                    ));
                };
                if x > (1i64 << 62) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("desbordamiento i64 en next_power_of_two({x})"),
                    ));
                }
                let res = if x <= 1 {
                    1i64
                } else {
                    1i64 << (64 - ((x - 1) as u64).leading_zeros())
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::AbsDiff => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "abs_diff espera i64"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "abs_diff espera i64"));
                };
                let hi = a.max(b);
                let lo = a.min(b);
                hi.checked_sub(lo).map(Value::I64).ok_or_else(|| {
                    Diagnostic::error("NX300", span, "desbordamiento i64 en abs_diff")
                })
            }
            BuiltinOp::SwapBytes => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "swap_bytes espera i64"));
                };
                Ok(Value::I64(x.swap_bytes()))
            }
            BuiltinOp::ReverseBits => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "reverse_bits espera i64"));
                };
                Ok(Value::I64(x.reverse_bits()))
            }
            BuiltinOp::Isqrt => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "isqrt espera i64"));
                };
                if x < 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("isqrt requiere entero no negativo >= 0 (recibido {x})"),
                    ));
                }
                Ok(Value::I64((x as u64).isqrt() as i64))
            }
            BuiltinOp::SaturatingAbs => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "saturating_abs espera i64",
                    ));
                };
                Ok(Value::I64(x.saturating_abs()))
            }
            BuiltinOp::SaturatingNeg => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "saturating_neg espera i64",
                    ));
                };
                Ok(Value::I64(x.saturating_neg()))
            }
            BuiltinOp::LeadingOnes => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "leading_ones espera i64"));
                };
                Ok(Value::I64(x.leading_ones() as i64))
            }
            BuiltinOp::TrailingOnes => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "trailing_ones espera i64"));
                };
                Ok(Value::I64(x.trailing_ones() as i64))
            }
            BuiltinOp::NextMultipleOf => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "next_multiple_of espera i64",
                    ));
                };
                let Value::I64(m) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "next_multiple_of espera múltiplo i64",
                    ));
                };
                if a < 0 || m <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("next_multiple_of requiere a >= 0 y m > 0 (recibido {a}, {m})"),
                    ));
                }
                let r = a % m;
                let res = if r == 0 {
                    a
                } else {
                    a.checked_add(m - r).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento i64 en next_multiple_of")
                    })?
                };
                Ok(Value::I64(res))
            }
            BuiltinOp::DivCeil | BuiltinOp::DivFloor => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "operando i64 requerido"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "divisor i64 requerido"));
                };
                if b == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "división por cero en div_ceil/div_floor",
                    ));
                }
                if a == i64::MIN && b == -1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "desbordamiento entero i64 en div_ceil/div_floor (MIN / -1)",
                    ));
                }
                let q = a / b;
                let r = a % b;
                let res = if op == BuiltinOp::DivCeil {
                    if r != 0 && (r ^ b) >= 0 {
                        q.checked_add(1).ok_or_else(|| {
                            Diagnostic::error("NX300", span, "desbordamiento i64 en div_ceil")
                        })?
                    } else {
                        q
                    }
                } else if r != 0 && (r ^ b) < 0 {
                    q.checked_sub(1).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento i64 en div_floor")
                    })?
                } else {
                    q
                };
                Ok(Value::I64(res))
            }
            _ => unreachable!(),
        }
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Pure-Rust FIPS 180-4 SHA-256 (`#![forbid(unsafe_code)]`, zero external deps).
fn sha256_hex_bytes(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let b = &chunk[i * 4..i * 4 + 4];
            *word = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut digest = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    encode_hex(&digest)
}

fn coerce_try_return_value(val: Value, ret_ty: TypeId) -> Value {
    match val {
        Value::OptionI64(None)
        | Value::OptionF64(None)
        | Value::OptionBool(None)
        | Value::OptionString(None)
        | Value::OptionStruct(None)
        | Value::OptionEnum(None) => match ret_ty {
            TypeId::OptionF64 => Value::OptionF64(None),
            TypeId::OptionBool => Value::OptionBool(None),
            TypeId::OptionString => Value::OptionString(None),
            TypeId::OptionStruct(_) => Value::OptionStruct(None),
            TypeId::OptionEnum(_) => Value::OptionEnum(None),
            _ => Value::OptionI64(None),
        },
        Value::ResultI64(Err(e))
        | Value::ResultF64(Err(e))
        | Value::ResultBool(Err(e))
        | Value::ResultString(Err(e))
        | Value::ResultStruct(Err(e))
        | Value::ResultEnum(Err(e)) => match ret_ty {
            TypeId::ResultF64 => Value::ResultF64(Err(e)),
            TypeId::ResultBool => Value::ResultBool(Err(e)),
            TypeId::ResultString => Value::ResultString(Err(e)),
            TypeId::ResultStruct(_) => Value::ResultStruct(Err(e)),
            TypeId::ResultEnum(_) => Value::ResultEnum(Err(e)),
            _ => Value::ResultI64(Err(e)),
        },
        other => other,
    }
}

fn collect_pattern_bindings(pattern: &HirPattern, out: &mut Vec<SymbolId>) {
    match pattern {
        HirPattern::Some(inner) | HirPattern::Ok(inner) | HirPattern::Err(inner) => {
            collect_pattern_bindings(inner, out);
        }
        HirPattern::Bind(sid)
        | HirPattern::EnumVariant {
            bind: Some(sid), ..
        } => out.push(*sid),
        HirPattern::Tuple { elems, .. } => {
            for e in elems {
                collect_pattern_bindings(e, out);
            }
        }
        HirPattern::Struct { fields, .. } => {
            for (_, _, fpat) in fields {
                collect_pattern_bindings(fpat, out);
            }
        }
        HirPattern::Or(alts) => {
            for a in alts {
                collect_pattern_bindings(a, out);
            }
        }
        _ => {}
    }
}

fn bind_match_pattern(
    val: &Value,
    pattern: &HirPattern,
    env: &mut HashMap<SymbolId, Value>,
) -> bool {
    match (val, pattern) {
        (Value::OptionI64(Some(v)), HirPattern::Some(inner)) => {
            bind_match_pattern(&Value::I64(*v), inner, env)
        }
        (Value::OptionI64(None), HirPattern::None) => true,
        (Value::OptionF64(Some(v)), HirPattern::Some(inner)) => {
            bind_match_pattern(&Value::F64(*v), inner, env)
        }
        (Value::OptionF64(None), HirPattern::None) => true,
        (Value::OptionBool(Some(v)), HirPattern::Some(inner)) => {
            bind_match_pattern(&Value::Bool(*v), inner, env)
        }
        (Value::OptionBool(None), HirPattern::None) => true,
        (Value::OptionString(Some(s)), HirPattern::Some(inner)) => {
            bind_match_pattern(&Value::String(s.clone()), inner, env)
        }
        (Value::OptionString(None), HirPattern::None) => true,
        (Value::OptionStruct(Some(v)), HirPattern::Some(inner))
        | (Value::OptionEnum(Some(v)), HirPattern::Some(inner)) => {
            bind_match_pattern(v, inner, env)
        }
        (Value::OptionStruct(None) | Value::OptionEnum(None), HirPattern::None) => true,
        (Value::ResultI64(Ok(v)), HirPattern::Ok(inner)) => {
            bind_match_pattern(&Value::I64(*v), inner, env)
        }
        (Value::ResultI64(Err(e)), HirPattern::Err(inner)) => {
            bind_match_pattern(&Value::String(e.clone()), inner, env)
        }
        (Value::ResultF64(Ok(v)), HirPattern::Ok(inner)) => {
            bind_match_pattern(&Value::F64(*v), inner, env)
        }
        (Value::ResultF64(Err(e)), HirPattern::Err(inner)) => {
            bind_match_pattern(&Value::String(e.clone()), inner, env)
        }
        (Value::ResultBool(Ok(v)), HirPattern::Ok(inner)) => {
            bind_match_pattern(&Value::Bool(*v), inner, env)
        }
        (Value::ResultBool(Err(e)), HirPattern::Err(inner)) => {
            bind_match_pattern(&Value::String(e.clone()), inner, env)
        }
        (Value::ResultString(Ok(s)), HirPattern::Ok(inner)) => {
            bind_match_pattern(&Value::String(s.clone()), inner, env)
        }
        (Value::ResultString(Err(e)), HirPattern::Err(inner)) => {
            bind_match_pattern(&Value::String(e.clone()), inner, env)
        }
        (Value::ResultStruct(Ok(v)) | Value::ResultEnum(Ok(v)), HirPattern::Ok(inner)) => {
            bind_match_pattern(v, inner, env)
        }
        (Value::ResultStruct(Err(e)) | Value::ResultEnum(Err(e)), HirPattern::Err(inner)) => {
            bind_match_pattern(&Value::String(e.clone()), inner, env)
        }
        (Value::Bool(b), HirPattern::Bool(p)) => b == p,
        (Value::I64(v), HirPattern::Int(p)) => v == p,
        (Value::I64(v), HirPattern::IntRange(lo, hi)) => (*lo..=*hi).contains(v),
        (v, HirPattern::Or(alts)) => alts.iter().any(|p| bind_match_pattern(v, p, env)),
        (
            Value::Enum {
                id: vid,
                variant_idx: vv,
                payload,
                ..
            },
            HirPattern::EnumVariant {
                enum_id: pid,
                variant_idx: pv,
                bind,
            },
        ) => {
            if vid == pid && vv == pv {
                if let (Some(sid), Some(pv_val)) = (bind, payload) {
                    env.insert(*sid, (**pv_val).clone());
                }
                true
            } else {
                false
            }
        }
        (v, HirPattern::Bind(sid)) => {
            env.insert(*sid, v.clone());
            true
        }
        (Value::Struct { id, fields, .. }, HirPattern::Tuple { struct_id, elems }) => {
            if id != struct_id || fields.len() != elems.len() {
                return false;
            }
            let mut local_binds = HashMap::new();
            for ((_, fval), pat) in fields.iter().zip(elems.iter()) {
                if !bind_match_pattern(fval, pat, &mut local_binds) {
                    return false;
                }
            }
            env.extend(local_binds);
            true
        }
        (
            Value::Struct {
                id,
                fields: vfields,
                ..
            },
            HirPattern::Struct {
                struct_id,
                fields: pfields,
                ..
            },
        ) => {
            if id != struct_id {
                return false;
            }
            let mut local_binds = HashMap::new();
            for (fname, _, pat) in pfields {
                let Some(fval) = vfields.get(fname) else {
                    return false;
                };
                if !bind_match_pattern(fval, pat, &mut local_binds) {
                    return false;
                }
            }
            env.extend(local_binds);
            true
        }
        (_, HirPattern::Wildcard) => true,
        _ => false,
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

    #[test]
    fn optimizer_preserves_traps_and_differential_semantics() {
        let src = r#"
let x = 21;
let y = ((x + 0) * 1 - 0) / 1;
let z = y * 0;
let f = !!true && (false || true);
if false {
    print("dead");
} else {
    print(y);
    print(z);
    print(f);
}
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let unopt = lower_and_check_with_fuel(&hir, 0).expect("unopt");
        let opt = lower_and_check_with_fuel(&hir, 256).expect("opt");
        assert!(opt.opt_stats.rewrites_applied >= 5);
        assert_eq!(opt.opt_stats.dead_branches_eliminated, 1);
        assert_eq!(
            evaluate(&unopt).expect("unopt eval"),
            evaluate(&opt).expect("opt eval")
        );

        // Crucial safety invariant: 0 * (1 / 0) MUST NOT optimize away the division-by-zero trap!
        let trap_src = "print(0 * (1 / 0));";
        let trap_hir = analyze(&parse(trap_src).expect("parse")).expect("sema");
        let trap_opt = lower_and_check_with_fuel(&trap_hir, 256).expect("mir");
        assert_eq!(
            evaluate(&trap_opt).expect_err("trap preserved").code,
            "NX300"
        );
    }

    #[test]
    fn structured_concurrency_channel_backpressure_and_deadlock_guards() {
        let ok_src = r#"
let ch = channel(4);
scope {
    spawn { chan_send(ch, 10); }
    spawn { chan_send(ch, 32); }
}
chan_close(ch);
let mut sum = 0;
let mut go = true;
while go {
    match chan_recv(ch) {
        Some(v) => { sum += v; }
        None => { go = false; }
    }
}
print(sum);
"#;
        let mir =
            lower_and_check(&analyze(&parse(ok_src).expect("parse")).expect("sema")).expect("mir");
        assert_eq!(evaluate(&mir).expect("eval"), vec!["42"]);

        let full_src = "let ch = channel(1); chan_send(ch, 1); chan_send(ch, 2);";
        let full_mir = lower_and_check(&analyze(&parse(full_src).expect("parse")).expect("sema"))
            .expect("mir");
        assert_eq!(
            evaluate(&full_mir).expect_err("backpressure full").code,
            "NX300"
        );

        let deadlock_src = "let ch = channel(2); let x = chan_recv(ch);";
        let dl_mir = lower_and_check(&analyze(&parse(deadlock_src).expect("parse")).expect("sema"))
            .expect("mir");
        assert_eq!(evaluate(&dl_mir).expect_err("deadlock").code, "NX300");
    }

    #[test]
    fn app_runtime_hot_reload_preserves_matching_state_and_initializes_new_fields() {
        let v1 = r#"
app Counter {
    state count: i64 = 0;
    state label: String = "v1";
    on "inc" {
        count += 1;
    }
    view {
        heading(label);
        text(count);
        button("+", "inc");
    }
}
"#;
        let mir1 = lower_and_check(&analyze(&parse(v1).expect("p1")).expect("s1")).expect("m1");
        let mut rt = AppRuntime::new(mir1, 0).expect("rt");
        for _ in 0..7 {
            assert!(rt.dispatch("inc").expect("inc"));
        }
        assert_eq!(
            rt.render_view().expect("v1 view")[1],
            RenderedViewItem::Text("7".to_string())
        );

        let v2 = r#"
app Counter {
    state count: i64 = 0;
    state label: String = "v2";
    state step: i64 = 10;
    on "inc" {
        count += step;
    }
    view {
        heading("Hot Reloaded UI");
        text(count);
        text(step);
        button("+10", "inc");
    }
}
"#;
        let mir2 = lower_and_check(&analyze(&parse(v2).expect("p2")).expect("s2")).expect("m2");
        let preserved = rt.reload_preserving_state(mir2).expect("hot reload");
        assert_eq!(preserved, 2); // `count` (= 7) and `label` (= "v1") preserved; `step` (= 10) newly initialized

        let rendered_after = rt.render_view().expect("v2 view");
        assert_eq!(
            rendered_after[0],
            RenderedViewItem::Heading("Hot Reloaded UI".to_string())
        );
        assert_eq!(rendered_after[1], RenderedViewItem::Text("7".to_string()));
        assert_eq!(rendered_after[2], RenderedViewItem::Text("10".to_string()));

        // New handler logic runs immediately against the preserved state!
        assert!(rt.dispatch("inc").expect("inc v2"));
        assert_eq!(
            rt.render_view().expect("v2 view after inc")[1],
            RenderedViewItem::Text("17".to_string())
        );
    }
}
