#![forbid(unsafe_code)]

//! `nex-mir`: Lowering de HIR a MIR (CFG de bloques básicos), validación de ownership/moves/mutabilidad
//! (`NX400`), optimizador algebraico acotado por fuel (`opt`) e intérprete de referencia.

mod builtins;
pub mod opt;
mod testing;

use nex_sema::{
    borrowed_root, BuiltinOp, EnumId, FnId, HirApp, HirExpr, HirExprKind, HirFn, HirPattern,
    HirProgram, HirStmt, HirStmtKind, HirTestMock, HirViewItem, StructId, SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, Diagnostic, Span, UnaryOp};
pub use opt::{optimize_hir, OptStats};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
pub use testing::{run_property_tests, PropertyTestResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockId(pub usize);

/// Summary metrics of mathematically certified check elisions attached to a [`MirProgram`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofElisionStats {
    pub proven_overflow_free_fns: usize,
    pub proven_arith_sites: usize,
    pub proven_div_sites: usize,
    pub proven_bounds_sites: usize,
}

/// Sound formal proof certificate produced by `nex-verify::certify_mir_proofs` and consumed
/// by `nex-cranelift`, `nex-wasm`, and `nex-codegen-rust` (`--proven-fast`) to elide redundant
/// runtime overflow, division-by-zero, and bounds checks without introducing UB.
///
/// Safety invariant: backends MUST still enforce `requires(...)` preconditions at function entry
/// and MUST NEVER elide checks inside contract expressions (`requires`/`ensures`) or unproven sites.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofAnnotations {
    /// Functions whose entire body has been universally proven free of integer overflow and
    /// division/remainder traps over all inputs satisfying `requires(...)`.
    pub proven_overflow_free_fns: BTreeSet<FnId>,
    /// Per-function expression spans `(start, end)` proven free of integer overflow (`+`, `-`, `*`, neg).
    pub proven_no_overflow_spans: BTreeMap<FnId, BTreeSet<(usize, usize)>>,
    /// Per-function expression spans `(start, end)` proven free of div-by-zero and `MIN / -1` (`/` / `%`).
    pub proven_non_zero_div_spans: BTreeMap<FnId, BTreeSet<(usize, usize)>>,
    /// Per-function expression/statement spans `(start, end)` where `List<i64>` index is proven `0 <= idx < len`.
    pub proven_in_bounds_index_spans: BTreeMap<FnId, BTreeSet<(usize, usize)>>,
    pub stats: ProofElisionStats,
}

impl ProofAnnotations {
    pub fn is_empty(&self) -> bool {
        self.proven_overflow_free_fns.is_empty()
            && self.proven_no_overflow_spans.is_empty()
            && self.proven_non_zero_div_spans.is_empty()
            && self.proven_in_bounds_index_spans.is_empty()
    }

    pub fn is_arith_proven_safe(&self, fn_id: FnId, span: Span) -> bool {
        if self.proven_overflow_free_fns.contains(&fn_id) {
            return true;
        }
        if span.end > span.start {
            if let Some(set) = self.proven_no_overflow_spans.get(&fn_id) {
                return set.contains(&(span.start, span.end));
            }
        }
        false
    }

    pub fn is_div_proven_safe(&self, fn_id: FnId, span: Span) -> bool {
        if self.proven_overflow_free_fns.contains(&fn_id) {
            return true;
        }
        if span.end > span.start {
            if let Some(set) = self.proven_non_zero_div_spans.get(&fn_id) {
                return set.contains(&(span.start, span.end));
            }
        }
        false
    }

    pub fn is_index_proven_safe(&self, fn_id: FnId, span: Span) -> bool {
        if span.end > span.start {
            if let Some(set) = self.proven_in_bounds_index_spans.get(&fn_id) {
                return set.contains(&(span.start, span.end));
            }
        }
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
    pub main_cfg: MirCfg,
    pub hir: HirProgram,
    pub opt_stats: OptStats,
    #[serde(default)]
    pub proofs: ProofAnnotations,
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
pub enum PendingFuture {
    Call {
        callee: FnId,
        args: Vec<Value>,
    },
    Yield,
    Join2 {
        left: Box<PendingFuture>,
        right: Box<PendingFuture>,
        tuple_sid: StructId,
    },
    HttpGet(String),
    TcpRoundtrip {
        host: String,
        port: i64,
        payload: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    I64(i64),
    I32(i32),
    I16(i16),
    I8(i8),
    U64(u64),
    U32(u32),
    U16(u16),
    U8(u8),
    F64(u64),
    F32(u32),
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
    ResultBytes(Result<Vec<u8>, String>),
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
    Vec4f32([u32; 4]),
    Vec4i64([i64; 4]),
    Vec8u8([u8; 8]),
    ChannelI64(usize),
    ChannelString(usize),
    CancelToken(usize),
    Future(Box<PendingFuture>),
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
            Value::I32(v) => v.to_string(),
            Value::I16(v) => v.to_string(),
            Value::I8(v) => v.to_string(),
            Value::U64(v) => v.to_string(),
            Value::U32(v) => v.to_string(),
            Value::U16(v) => v.to_string(),
            Value::U8(v) => v.to_string(),
            Value::F64(bits) => f64::from_bits(*bits).to_string(),
            Value::F32(bits) => f32::from_bits(*bits).to_string(),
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
            Value::ResultBytes(Ok(bs)) => format!("Ok({bs:?})"),
            Value::ResultBytes(Err(e)) => format!("Err({e:?})"),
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
            Value::Vec4f32(lanes) => {
                let fs = [
                    f32::from_bits(lanes[0]),
                    f32::from_bits(lanes[1]),
                    f32::from_bits(lanes[2]),
                    f32::from_bits(lanes[3]),
                ];
                format!("{fs:?}")
            }
            Value::Vec4i64(lanes) => format!("{lanes:?}"),
            Value::Vec8u8(lanes) => format!("{lanes:?}"),
            Value::ChannelI64(_) => "Channel<i64>".to_string(),
            Value::ChannelString(_) => "Channel<String>".to_string(),
            Value::CancelToken(_) => "CancelToken".to_string(),
            Value::Future(_) => "Future<pending>".to_string(),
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
        let cfg = {
            let borrowed: HashSet<SymbolId> = f
                .params
                .iter()
                .zip(&f.param_refs)
                .filter(|(_, &is_ref)| is_ref)
                .map(|(&(sid, _), _)| sid)
                .collect();
            check_and_build_cfg(&optimized_hir, &f.params, borrowed, &f.body)?
        };
        functions.push(MirFunction {
            id: f.id,
            name: f.name.clone(),
            cfg,
        });
    }

    for t in &optimized_hir.tests {
        let _ = check_and_build_cfg(&optimized_hir, &[], HashSet::new(), &t.body)?;
    }

    for p in &optimized_hir.properties {
        let params: Vec<(SymbolId, TypeId)> =
            p.params.iter().map(|pp| (pp.symbol, pp.ty)).collect();
        let _ = check_and_build_cfg(&optimized_hir, &params, HashSet::new(), &p.body)?;
    }

    let main_cfg = check_and_build_cfg(
        &optimized_hir,
        &[],
        HashSet::new(),
        &optimized_hir.main_stmts,
    )?;
    Ok(MirProgram {
        functions,
        main_cfg,
        hir: optimized_hir,
        opt_stats,
        proofs: ProofAnnotations::default(),
    })
}

fn check_and_build_cfg(
    hir: &HirProgram,
    params: &[(SymbolId, TypeId)],
    borrowed: HashSet<SymbolId>,
    stmts: &[HirStmt],
) -> Result<MirCfg, Diagnostic> {
    let mut state = MoveState {
        hir,
        initialized: HashSet::new(),
        moved: HashSet::new(),
        borrowed,
        inout_uses: Vec::new(),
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
    /// `ref` parameters: readable, but owned by the caller.
    borrowed: HashSet<SymbolId>,
    /// Every `inout` argument seen so far, in evaluation order.
    inout_uses: Vec<SymbolId>,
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
                    TypeId::ResultBytes => TypeId::Bytes,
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
                bind: Some(inner),
            } => {
                let pty = self.hir.enums[enum_id.0 as usize].variants[*variant_idx as usize]
                    .payload
                    .unwrap_or(TypeId::Unit);
                self.init_pattern_bindings(inner, pty);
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

    /// Matching on a `ref` parameter reads a copy of it instead of consuming it.
    fn scrutinee_mode(&self, scrutinee: &HirExpr) -> UseMode {
        match scrutinee.kind {
            HirExprKind::Var(sid) if self.borrowed.contains(&sid) => UseMode::BorrowRead,
            _ => UseMode::MoveOrCopy,
        }
    }

    /// `ref` arguments are read-only borrows that must outlive the evaluation of every other
    /// argument, so none of them may move or mutate the borrowed variable.
    fn check_call_args(&mut self, callee: FnId, args: &[HirExpr]) -> Result<(), Diagnostic> {
        let hir = self.hir;
        let refs = hir
            .functions
            .get(callee.0 as usize)
            .map_or(&[][..], |f| f.param_refs.as_slice());
        let first_inout = self.inout_uses.len();
        for (idx, arg) in args.iter().enumerate() {
            let mode = if refs.get(idx).copied().unwrap_or(false) {
                UseMode::BorrowRead
            } else {
                UseMode::MoveOrCopy
            };
            self.check_expr(arg, mode)?;
        }
        for (arg, _) in args.iter().zip(refs).filter(|(_, &is_ref)| is_ref) {
            let Some(sid) = borrowed_root(arg) else {
                continue;
            };
            if self.moved.contains(&sid) || self.inout_uses[first_inout..].contains(&sid) {
                return Err(Diagnostic::error(
                    "NX400",
                    arg.span,
                    format!(
                        "conflicto de préstamo: '{}' está prestada como 'ref' y se mueve o muta en la misma llamada",
                        hir.symbols[sid.0 as usize].name
                    ),
                ));
            }
        }
        Ok(())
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
                self.check_expr(scrutinee, self.scrutinee_mode(scrutinee))?;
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
            | HirExprKind::UIntLit(_)
            | HirExprKind::FloatLit(_)
            | HirExprKind::Float32Lit(_)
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
                if *op == BuiltinOp::AsyncJoin2 {
                    for a in args {
                        self.check_expr(a, UseMode::Move)?;
                    }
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
                    | BuiltinOp::ReadFile
                    | BuiltinOp::WriteFile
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
                    | BuiltinOp::AsyncYield
                    | BuiltinOp::AsyncHttpGet
                    | BuiltinOp::AsyncTcpRoundtrip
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
                    | BuiltinOp::BytesToBase64Url
                    | BuiltinOp::BytesFromBase64Url
                    | BuiltinOp::BytesXorRepeat
                    | BuiltinOp::BytesRleEncode
                    | BuiltinOp::BytesRleDecode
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
                    | BuiltinOp::StrIsNumeric
                    | BuiltinOp::StrHamming
                    | BuiltinOp::StrTruncateWords
                    | BuiltinOp::StrIsAsciiAlnum
                    | BuiltinOp::StrCollapseSpaces
                    | BuiltinOp::StrCountWords
                    | BuiltinOp::StrReverseWords
                    | BuiltinOp::StrIsAsciiHex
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
                    | BuiltinOp::ListLcmI64
                    | BuiltinOp::ListIsSortedI64
                    | BuiltinOp::ListIsStrictlySortedI64
                    | BuiltinOp::ListUniqueI64
                    | BuiltinOp::ListCountGtI64
                    | BuiltinOp::ListZipSumI64
                    | BuiltinOp::ListAllUniqueI64
                    | BuiltinOp::ListDeltasI64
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
                    | BuiltinOp::MapMergeSumI64
                    | BuiltinOp::MapRenameKeyStr
                    | BuiltinOp::MapFilterValuesGtI64
                    | BuiltinOp::MapDiffKeysStr
                    | BuiltinOp::MapIntersectKeysStr
                    | BuiltinOp::MapCountValuesGtI64
                    | BuiltinOp::StrIsAsciiBinary
                    | BuiltinOp::StrDedupChars
                    | BuiltinOp::ListSlidingSumI64
                    | BuiltinOp::ListZipDiffI64
                    | BuiltinOp::MapHasAllKeysStr
                    | BuiltinOp::BytesIndexOf
                    | BuiltinOp::BytesCrc16Ccitt
                    | BuiltinOp::BytesGetU8
                    | BuiltinOp::BytesPushU8
                    | BuiltinOp::BytesReadU16Be
                    | BuiltinOp::BytesReadU32Be
                    | BuiltinOp::Sha256Hex
                    | BuiltinOp::JsonGetStr
                    | BuiltinOp::JsonGetI64
                    | BuiltinOp::JsonGetF64
                    | BuiltinOp::JsonGetBool
                    | BuiltinOp::JsonGetRaw => UseMode::BorrowRead,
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
            HirExprKind::Await(inner) => self.check_expr(inner, UseMode::Move),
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
                self.check_expr(scrutinee, self.scrutinee_mode(scrutinee))?;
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
                self.inout_uses.push(*sid);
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
                    .with_help("los valores String tienen semántica de movimiento afín; para prestarlos sin moverlos, declara el parámetro como 'ref'"));
                }
                let is_copy = match info.ty {
                    TypeId::Enum(eid) => self.hir.enums[eid.0 as usize].is_unit_only(),
                    other => other.is_copy(),
                };
                if (!is_copy || mode == UseMode::Move) && mode != UseMode::BorrowRead {
                    if self.borrowed.contains(sid) {
                        return Err(Diagnostic::error(
                            "NX400",
                            expr.span,
                            format!("no se puede mover '{}': es un préstamo 'ref'", info.name),
                        )
                        .with_help("quita 'ref' del parámetro para recibirlo en propiedad"));
                    }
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
                self.check_call_args(*callee, args)?;
                self.push_op(MirOp::Call { callee: *callee });
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UseMode {
    Move,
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

/// Files, standard input and arguments backing `.nex` `read_file` / `write_file` /
/// `read_stdin` / `args`.
pub trait HostIo: std::fmt::Debug {
    fn read_file(&self, path: &str) -> Result<String, String>;
    fn write_file(&self, path: &str, contents: &str) -> Result<(), String>;
    fn read_stdin(&self) -> Result<String, String>;
    fn args(&self) -> Vec<String>;
}

/// Default `HostIo` without access to the outside world.
#[derive(Debug, Default, Clone)]
pub struct NoHostIo;

impl HostIo for NoHostIo {
    fn read_file(&self, _path: &str) -> Result<String, String> {
        Err("sin acceso a archivos en este host".to_string())
    }

    fn write_file(&self, _path: &str, _contents: &str) -> Result<(), String> {
        Err("sin acceso a archivos en este host".to_string())
    }

    fn read_stdin(&self) -> Result<String, String> {
        Ok(String::new())
    }

    fn args(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Capability-gated wall-clock provider backing `.nex` `clock_now() -> i64`.
pub trait ClockProvider: std::fmt::Debug {
    fn now_unix(&self) -> i64;
}

/// Default wall-clock provider backed by `std::time::SystemTime`.
#[derive(Debug, Default, Clone)]
pub struct SystemClock;

impl ClockProvider for SystemClock {
    fn now_unix(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    }
}

/// Deterministic fixed wall-clock used by `test "..." with mock_clock(ts)`.
#[derive(Debug, Clone, Copy)]
pub struct MockClock(pub i64);

impl ClockProvider for MockClock {
    fn now_unix(&self) -> i64 {
        self.0
    }
}

/// Deterministic in-memory network mock used by `test "..." with mock_net(url => status)`.
#[derive(Debug, Default, Clone)]
pub struct MockNetClient {
    responses: HashMap<String, i64>,
}

impl MockNetClient {
    pub fn new(responses: HashMap<String, i64>) -> Self {
        Self { responses }
    }
}

impl NetClient for MockNetClient {
    fn get_status(&self, url: &str) -> Result<i64, String> {
        self.responses
            .get(url)
            .copied()
            .ok_or_else(|| format!("mock_net: URL no registrada '{url}'"))
    }
}

/// Deterministic in-memory filesystem mock used by `test "..." with mock_fs(path => content)`.
#[derive(Debug, Default, Clone)]
pub struct MockHostIo {
    files: std::cell::RefCell<HashMap<String, String>>,
}

impl MockHostIo {
    pub fn new(files: HashMap<String, String>) -> Self {
        Self {
            files: std::cell::RefCell::new(files),
        }
    }
}

impl HostIo for MockHostIo {
    fn read_file(&self, path: &str) -> Result<String, String> {
        self.files
            .borrow()
            .get(path)
            .cloned()
            .ok_or_else(|| format!("mock_fs: archivo no encontrado '{path}'"))
    }

    fn write_file(&self, path: &str, contents: &str) -> Result<(), String> {
        self.files
            .borrow_mut()
            .insert(path.to_string(), contents.to_string());
        Ok(())
    }

    fn read_stdin(&self) -> Result<String, String> {
        Ok(String::new())
    }

    fn args(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Reference interpreter for differential testing against generated Rust binaries.
pub fn evaluate(mir: &MirProgram) -> Result<Vec<String>, Diagnostic> {
    evaluate_with_stats(mir).map(|(out, _)| out)
}

/// Evaluates `mir` and returns `(stdout, fbip_in_place_reuses)`.
pub fn evaluate_with_stats(mir: &MirProgram) -> Result<(Vec<String>, usize), Diagnostic> {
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
        io: &NoHostIo,
        clock: &SystemClock,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
        fbip_in_place_reuses: 0,
    };
    let mut env = HashMap::new();
    let _ = rt.exec_stmts(&mir.hir.main_stmts, &mut env)?;
    Ok((rt.output, rt.fbip_in_place_reuses))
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
        io: &NoHostIo,
        clock: &SystemClock,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
        fbip_in_place_reuses: 0,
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

/// Step budget of the reference interpreter in tests.
const DEFAULT_MAX_STEPS: usize = 100_000;

/// Evaluates `mir` against capability-scoped `KvStore` (fs) and `NetClient` (net/TLS).
pub fn evaluate_with_host(
    mir: &MirProgram,
    store: &mut dyn KvStore,
    net: &dyn NetClient,
) -> Result<Vec<String>, Diagnostic> {
    evaluate_with_host_io(mir, store, net, &NoHostIo, DEFAULT_MAX_STEPS)
}

/// Like [`evaluate_with_host`], with access to files, stdin and program arguments.
pub fn evaluate_with_host_io(
    mir: &MirProgram,
    store: &mut dyn KvStore,
    net: &dyn NetClient,
    io: &dyn HostIo,
    max_steps: usize,
) -> Result<Vec<String>, Diagnostic> {
    let mut inputs = HashMap::new();
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps,
        store,
        net,
        io,
        clock: &SystemClock,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
        fbip_in_place_reuses: 0,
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

/// Executes all built-in `test "..." { ... }` blocks in `mir` in isolated environments,
/// injecting deterministic in-memory mocks (`mock_net`, `mock_fs`, `mock_clock`) when declared.
pub fn run_unit_tests(mir: &MirProgram) -> Vec<UnitTestResult> {
    let mut results = Vec::with_capacity(mir.hir.tests.len());
    for t in &mir.hir.tests {
        let t0 = std::time::Instant::now();
        let mut store = MemoryKvStore::default();
        let mut net_map = HashMap::new();
        let mut fs_map = HashMap::new();
        let mut has_mock_net = false;
        let mut has_mock_fs = false;
        let mut mock_clock_val: Option<i64> = None;

        for m in &t.mocks {
            match m {
                HirTestMock::MockNet { url, status, .. } => {
                    has_mock_net = true;
                    net_map.insert(url.clone(), *status);
                }
                HirTestMock::MockFs { path, content, .. } => {
                    has_mock_fs = true;
                    fs_map.insert(path.clone(), content.clone());
                }
                HirTestMock::MockClock { timestamp, .. } => {
                    mock_clock_val = Some(*timestamp);
                }
            }
        }

        let mock_net = MockNetClient::new(net_map);
        let offline_net = OfflineNetClient;
        let net: &dyn NetClient = if has_mock_net {
            &mock_net
        } else {
            &offline_net
        };

        let mock_io = MockHostIo::new(fs_map);
        let no_io = NoHostIo;
        let io: &dyn HostIo = if has_mock_fs { &mock_io } else { &no_io };

        let mock_clock = MockClock(mock_clock_val.unwrap_or(0));
        let sys_clock = SystemClock;
        let clock: &dyn ClockProvider = if mock_clock_val.is_some() {
            &mock_clock
        } else {
            &sys_clock
        };

        let mut inputs = HashMap::new();
        let mut rt = Runtime {
            hir: &mir.hir,
            output: Vec::new(),
            steps: 0,
            max_steps: 100_000,
            store: &mut store,
            net,
            io,
            clock,
            inputs: &mut inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
            fbip_in_place_reuses: 0,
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
        io: &NoHostIo,
        clock: &SystemClock,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
        fbip_in_place_reuses: 0,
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
            HirViewItem::MatrixGrid { title, cells } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(cs) = rt.eval_expr(cells, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        cells.span,
                        "matrix_grid(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::MatrixGrid {
                    title: t,
                    cells: cs,
                });
            }
            HirViewItem::ActionBar {
                title,
                actions,
                active_idx,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(acts) = rt.eval_expr(actions, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        actions.span,
                        "action_bar(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "action_bar(...) requiere i64 en acción activa",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::ActionBar {
                    title: t,
                    actions: acts,
                    active_idx: act.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::RangeBar { title, ranges } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(rngs) = rt.eval_expr(ranges, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        ranges.span,
                        "range_bar(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::RangeBar {
                    title: t,
                    ranges: rngs,
                });
            }
            HirViewItem::SegmentControl {
                title,
                segments,
                active_idx,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(segs) = rt.eval_expr(segments, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        segments.span,
                        "segment_control(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "segment_control(...) requiere i64 en segmento activo",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::SegmentControl {
                    title: t,
                    segments: segs,
                    active_idx: act.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::Candlestick { title, candles } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(cndls) = rt.eval_expr(candles, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        candles.span,
                        "candlestick(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::Candlestick {
                    title: t,
                    candles: cndls,
                });
            }
            HirViewItem::RadioGroup {
                title,
                options,
                active_idx,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(opts) = rt.eval_expr(options, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        options.span,
                        "radio_group(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "radio_group(...) requiere i64 en opción activa",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::RadioGroup {
                    title: t,
                    options: opts,
                    active_idx: act.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::MeterBar { title, meters } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(mtrs) = rt.eval_expr(meters, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        meters.span,
                        "meter_bar(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::MeterBar {
                    title: t,
                    meters: mtrs,
                });
            }
            HirViewItem::TabStrip {
                title,
                tabs,
                active_idx,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(tbs) = rt.eval_expr(tabs, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        tabs.span,
                        "tab_strip(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "tab_strip(...) requiere i64 en pestaña activa",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::TabStrip {
                    title: t,
                    tabs: tbs,
                    active_idx: act.max(0) as usize,
                    action_prefix: pref,
                });
            }
            HirViewItem::DonutChart { title, slices } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(sls) = rt.eval_expr(slices, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        slices.span,
                        "donut_chart(...) requiere List<String>",
                    ));
                };
                out.push(RenderedViewItem::DonutChart {
                    title: t,
                    slices: sls,
                });
            }
            HirViewItem::ChipBar {
                title,
                chips,
                active_idx,
                action_prefix,
            } => {
                let t = rt.eval_expr(title, env)?.format_output();
                let Value::ListString(chs) = rt.eval_expr(chips, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        chips.span,
                        "chip_bar(...) requiere List<String>",
                    ));
                };
                let Value::I64(act) = rt.eval_expr(active_idx, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        active_idx.span,
                        "chip_bar(...) requiere i64 en índice activo",
                    ));
                };
                let pref = rt.eval_expr(action_prefix, env)?.format_output();
                out.push(RenderedViewItem::ChipBar {
                    title: t,
                    chips: chs,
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
        io: &NoHostIo,
        clock: &SystemClock,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
        fbip_in_place_reuses: 0,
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
    MatrixGrid {
        title: String,
        cells: Vec<String>,
    },
    ActionBar {
        title: String,
        actions: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    RangeBar {
        title: String,
        ranges: Vec<String>,
    },
    SegmentControl {
        title: String,
        segments: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    Candlestick {
        title: String,
        candles: Vec<String>,
    },
    RadioGroup {
        title: String,
        options: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    MeterBar {
        title: String,
        meters: Vec<String>,
    },
    TabStrip {
        title: String,
        tabs: Vec<String>,
        active_idx: usize,
        action_prefix: String,
    },
    DonutChart {
        title: String,
        slices: Vec<String>,
    },
    ChipBar {
        title: String,
        chips: Vec<String>,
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
                io: &NoHostIo,
                clock: &SystemClock,
                inputs: &mut inputs,
                channels: Vec::new(),
                cancel_tokens: Vec::new(),
                pending_return: None,
                fbip_in_place_reuses: 0,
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
            io: &NoHostIo,
            clock: &SystemClock,
            inputs: &mut inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
            fbip_in_place_reuses: 0,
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
                io: &NoHostIo,
                clock: &SystemClock,
                inputs: &mut self.inputs,
                channels: Vec::new(),
                cancel_tokens: Vec::new(),
                pending_return: None,
                fbip_in_place_reuses: 0,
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
            io: &NoHostIo,
            clock: &SystemClock,
            inputs: &mut self.inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
            fbip_in_place_reuses: 0,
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
            io: &NoHostIo,
            clock: &SystemClock,
            inputs: &mut view_inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
            fbip_in_place_reuses: 0,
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
    io: &'a dyn HostIo,
    clock: &'a dyn ClockProvider,
    inputs: &'a mut HashMap<String, String>,
    channels: Vec<ChannelState>,
    cancel_tokens: Vec<CancelTokenState>,
    pending_return: Option<Value>,
    fbip_in_place_reuses: usize,
}

#[derive(Debug)]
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
                    if !self.try_eval_fbip_assign(*symbol, expr, stmt.span, env)? {
                        let v = self.eval_expr(expr, env)?;
                        env.insert(*symbol, v);
                    }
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
    fn try_eval_fbip_assign(
        &mut self,
        symbol: SymbolId,
        expr: &HirExpr,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<bool, Diagnostic> {
        match &expr.kind {
            HirExprKind::Binary {
                op: BinaryOp::Add,
                left,
                right,
            } if left.ty == TypeId::String => {
                if !matches!(left.kind, HirExprKind::Var(s) if s == symbol) {
                    return Ok(false);
                }
                if !matches!(env.get(&symbol), Some(Value::String(_))) {
                    return Ok(false);
                }
                self.tick(expr.span)?;
                let rhs = self.eval_expr(right, env)?;
                let Value::String(r) = rhs else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "tipos incompatibles en operación binaria",
                    ));
                };
                let Some(Value::String(s)) = env.get_mut(&symbol) else {
                    return Err(Diagnostic::error(
                        "NX400",
                        span,
                        "variable sin valor en runtime",
                    ));
                };
                s.push_str(&r);
                self.fbip_in_place_reuses += 1;
                Ok(true)
            }
            HirExprKind::Builtin { op, args } => {
                let Some(first) = args.first() else {
                    return Ok(false);
                };
                if !matches!(first.kind, HirExprKind::Var(s) if s == symbol) {
                    return Ok(false);
                }
                match (*op, args.len()) {
                    (BuiltinOp::Append, 2) => {
                        if !matches!(
                            env.get(&symbol),
                            Some(
                                Value::ListI64(_)
                                    | Value::ListF64(_)
                                    | Value::ListBool(_)
                                    | Value::ListString(_)
                                    | Value::ListStruct(_)
                                    | Value::ListEnum(_)
                            )
                        ) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let elem = self.eval_expr(&args[1], env)?;
                        let Some(slot) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        match (slot, elem) {
                            (Value::ListI64(xs), Value::I64(v)) => xs.push(v),
                            (Value::ListF64(xs), Value::F64(v)) => xs.push(v),
                            (Value::ListBool(xs), Value::Bool(v)) => xs.push(v),
                            (Value::ListString(xs), Value::String(v)) => xs.push(v),
                            (Value::ListStruct(xs), v @ Value::Struct { .. }) => xs.push(v),
                            (Value::ListEnum(xs), v @ Value::Enum { .. }) => xs.push(v),
                            _ => {
                                return Err(Diagnostic::error("NX300", span, "append inválido"));
                            }
                        }
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::ListConcat, 2) => {
                        if !matches!(
                            env.get(&symbol),
                            Some(
                                Value::ListI64(_)
                                    | Value::ListF64(_)
                                    | Value::ListBool(_)
                                    | Value::ListString(_)
                                    | Value::ListStruct(_)
                                    | Value::ListEnum(_)
                            )
                        ) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let rhs = self.eval_expr(&args[1], env)?;
                        let Some(slot) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        match (slot, rhs) {
                            (Value::ListI64(x), Value::ListI64(y)) => x.extend(y),
                            (Value::ListF64(x), Value::ListF64(y)) => x.extend(y),
                            (Value::ListBool(x), Value::ListBool(y)) => x.extend(y),
                            (Value::ListString(x), Value::ListString(y)) => x.extend(y),
                            (Value::ListStruct(x), Value::ListStruct(y)) => x.extend(y),
                            (Value::ListEnum(x), Value::ListEnum(y)) => x.extend(y),
                            _ => {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    span,
                                    "list_concat inválido",
                                ));
                            }
                        }
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::Reverse, 1) => {
                        if !matches!(
                            env.get(&symbol),
                            Some(
                                Value::ListI64(_)
                                    | Value::ListF64(_)
                                    | Value::ListBool(_)
                                    | Value::ListString(_)
                                    | Value::ListStruct(_)
                                    | Value::ListEnum(_)
                            )
                        ) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let Some(slot) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        match slot {
                            Value::ListI64(xs) => xs.reverse(),
                            Value::ListF64(xs) => xs.reverse(),
                            Value::ListBool(xs) => xs.reverse(),
                            Value::ListString(xs) => xs.reverse(),
                            Value::ListStruct(xs) => xs.reverse(),
                            Value::ListEnum(xs) => xs.reverse(),
                            _ => {
                                return Err(Diagnostic::error("NX300", span, "reverse inválido"));
                            }
                        }
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::Sort, 1) => {
                        if !matches!(
                            env.get(&symbol),
                            Some(
                                Value::ListI64(_)
                                    | Value::ListF64(_)
                                    | Value::ListBool(_)
                                    | Value::ListString(_)
                            )
                        ) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let Some(slot) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        match slot {
                            Value::ListI64(xs) => xs.sort(),
                            Value::ListF64(xs) => {
                                xs.sort_by(|a, b| {
                                    f64::from_bits(*a).total_cmp(&f64::from_bits(*b))
                                });
                            }
                            Value::ListBool(xs) => xs.sort(),
                            Value::ListString(xs) => xs.sort(),
                            _ => {
                                return Err(Diagnostic::error("NX300", span, "sort inválido"));
                            }
                        }
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::ListSortDesc, 1) => {
                        if !matches!(
                            env.get(&symbol),
                            Some(Value::ListI64(_) | Value::ListF64(_) | Value::ListString(_))
                        ) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let Some(slot) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        match slot {
                            Value::ListI64(xs) => xs.sort_by(|a, b| b.cmp(a)),
                            Value::ListF64(xs) => {
                                xs.sort_by(|a, b| {
                                    f64::from_bits(*b).total_cmp(&f64::from_bits(*a))
                                });
                            }
                            Value::ListString(xs) => xs.sort_by(|a, b| b.cmp(a)),
                            _ => {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    span,
                                    "list_sort_desc requiere List<i64|f64|String>",
                                ));
                            }
                        }
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::BytesPush, 2) => {
                        if !matches!(env.get(&symbol), Some(Value::Bytes(_))) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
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
                        let Some(Value::Bytes(bs)) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        bs.push(byte);
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::BytesPushU8, 2) => {
                        if !matches!(env.get(&symbol), Some(Value::Bytes(_))) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let Value::U8(byte) = self.eval_expr(&args[1], env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_push_u8 espera u8",
                            ));
                        };
                        let Some(Value::Bytes(bs)) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        bs.push(byte);
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::BytesConcat, 2) => {
                        if !matches!(env.get(&symbol), Some(Value::Bytes(_))) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let Value::Bytes(rhs) = self.eval_expr(&args[1], env)? else {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_concat espera Bytes",
                            ));
                        };
                        let Some(Value::Bytes(bs)) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        bs.extend_from_slice(&rhs);
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    (BuiltinOp::BytesReverse, 1) => {
                        if !matches!(env.get(&symbol), Some(Value::Bytes(_))) {
                            return Ok(false);
                        }
                        self.tick(expr.span)?;
                        let Some(Value::Bytes(bs)) = env.get_mut(&symbol) else {
                            return Err(Diagnostic::error(
                                "NX400",
                                span,
                                "variable sin valor en runtime",
                            ));
                        };
                        bs.reverse();
                        self.fbip_in_place_reuses += 1;
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            _ => Ok(false),
        }
    }

    #[inline(never)]
    fn eval_expr(
        &mut self,
        expr: &HirExpr,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        self.tick(expr.span)?;
        match &expr.kind {
            HirExprKind::IntLit(v) => match expr.ty {
                TypeId::I8 => Ok(Value::I8(*v as i8)),
                TypeId::I16 => Ok(Value::I16(*v as i16)),
                TypeId::I32 => Ok(Value::I32(*v as i32)),
                _ => Ok(Value::I64(*v)),
            },
            HirExprKind::UIntLit(v) => match expr.ty {
                TypeId::U8 => Ok(Value::U8(*v as u8)),
                TypeId::U16 => Ok(Value::U16(*v as u16)),
                TypeId::U32 => Ok(Value::U32(*v as u32)),
                _ => Ok(Value::U64(*v)),
            },
            HirExprKind::FloatLit(bits) => Ok(Value::F64(*bits)),
            HirExprKind::Float32Lit(bits) => Ok(Value::F32(*bits)),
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
            HirExprKind::Builtin { op, args } => match op {
                BuiltinOp::AsyncYield => Ok(Value::Future(Box::new(PendingFuture::Yield))),
                BuiltinOp::AsyncJoin2 => {
                    let Value::Future(left) = self.eval_expr(&args[0], env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            "async_join2 requiere Future como primer argumento",
                        ));
                    };
                    let Value::Future(right) = self.eval_expr(&args[1], env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[1].span,
                            "async_join2 requiere Future como segundo argumento",
                        ));
                    };
                    let TypeId::FutureStruct(tuple_sid) = expr.ty else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            "async_join2 requiere tipo de retorno Future<tupla>",
                        ));
                    };
                    Ok(Value::Future(Box::new(PendingFuture::Join2 {
                        left,
                        right,
                        tuple_sid,
                    })))
                }
                BuiltinOp::AsyncHttpGet => {
                    let Value::String(u) = self.eval_expr(&args[0], env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            "async_http_get espera String",
                        ));
                    };
                    Ok(Value::Future(Box::new(PendingFuture::HttpGet(u))))
                }
                BuiltinOp::AsyncTcpRoundtrip => {
                    let Value::String(host) = self.eval_expr(&args[0], env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            "async_tcp_roundtrip espera host String",
                        ));
                    };
                    let Value::I64(port) = self.eval_expr(&args[1], env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[1].span,
                            "async_tcp_roundtrip espera port i64",
                        ));
                    };
                    let Value::String(payload) = self.eval_expr(&args[2], env)? else {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[2].span,
                            "async_tcp_roundtrip espera payload String",
                        ));
                    };
                    Ok(Value::Future(Box::new(PendingFuture::TcpRoundtrip {
                        host,
                        port,
                        payload,
                    })))
                }
                _ => self.eval_builtin(*op, args, expr.ty, expr.span, env),
            },
            HirExprKind::Await(inner) => {
                let Value::Future(pf) = self.eval_expr(inner, env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "operador 'await' requiere un valor Future",
                    ));
                };
                self.poll_pending_future(*pf, expr.span)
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
                    (UnaryOp::Neg, Value::I32(n)) => n
                        .checked_neg()
                        .map(Value::I32)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i32")),
                    (UnaryOp::Neg, Value::I16(n)) => n
                        .checked_neg()
                        .map(Value::I16)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i16")),
                    (UnaryOp::Neg, Value::I8(n)) => n
                        .checked_neg()
                        .map(Value::I8)
                        .ok_or_else(|| Diagnostic::error("NX300", expr.span, "overflow i8")),
                    (UnaryOp::Neg, Value::F64(bits)) => {
                        Ok(Value::F64((-f64::from_bits(bits)).to_bits()))
                    }
                    (UnaryOp::Neg, Value::F32(bits)) => {
                        Ok(Value::F32((-f32::from_bits(bits)).to_bits()))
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
                Value::Bytes(bs) => Ok(Value::ResultBytes(Ok(bs))),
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
                    TypeId::ResultBytes => Ok(Value::ResultBytes(Err(s))),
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
                Value::ResultBytes(Ok(bs)) => Ok(Value::Bytes(bs)),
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
                Value::ResultBytes(Err(e)) => {
                    self.pending_return = Some(Value::ResultBytes(Err(e)));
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

        macro_rules! eval_int_bin {
            ($op:expr, $a:expr, $b:expr, $wrap:ident, $ty_name:literal) => {
                match $op {
                    BinaryOp::Add => $a.checked_add($b).map(Value::$wrap).ok_or_else(|| {
                        Diagnostic::error("NX300", span, concat!("overflow ", $ty_name))
                    }),
                    BinaryOp::Sub => $a.checked_sub($b).map(Value::$wrap).ok_or_else(|| {
                        Diagnostic::error("NX300", span, concat!("overflow ", $ty_name))
                    }),
                    BinaryOp::Mul => $a.checked_mul($b).map(Value::$wrap).ok_or_else(|| {
                        Diagnostic::error("NX300", span, concat!("overflow ", $ty_name))
                    }),
                    BinaryOp::Div => {
                        if $b == 0 {
                            return Err(Diagnostic::error("NX300", span, "división por cero"));
                        }
                        $a.checked_div($b).map(Value::$wrap).ok_or_else(|| {
                            Diagnostic::error("NX300", span, concat!("overflow ", $ty_name))
                        })
                    }
                    BinaryOp::Rem => {
                        if $b == 0 {
                            return Err(Diagnostic::error("NX300", span, "módulo por cero"));
                        }
                        $a.checked_rem($b).map(Value::$wrap).ok_or_else(|| {
                            Diagnostic::error("NX300", span, concat!("overflow ", $ty_name))
                        })
                    }
                    BinaryOp::Lt => Ok(Value::Bool($a < $b)),
                    BinaryOp::Le => Ok(Value::Bool($a <= $b)),
                    BinaryOp::Gt => Ok(Value::Bool($a > $b)),
                    BinaryOp::Ge => Ok(Value::Bool($a >= $b)),
                    BinaryOp::Eq => Ok(Value::Bool($a == $b)),
                    BinaryOp::Ne => Ok(Value::Bool($a != $b)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        span,
                        "tipos incompatibles en operación binaria",
                    )),
                }
            };
        }

        let lv = self.eval_expr(left, env)?;
        let rv = self.eval_expr(right, env)?;
        match (op, lv, rv) {
            (op, Value::I64(a), Value::I64(b)) => eval_int_bin!(op, a, b, I64, "i64"),
            (op, Value::I32(a), Value::I32(b)) => eval_int_bin!(op, a, b, I32, "i32"),
            (op, Value::I16(a), Value::I16(b)) => eval_int_bin!(op, a, b, I16, "i16"),
            (op, Value::I8(a), Value::I8(b)) => eval_int_bin!(op, a, b, I8, "i8"),
            (op, Value::U64(a), Value::U64(b)) => eval_int_bin!(op, a, b, U64, "u64"),
            (op, Value::U32(a), Value::U32(b)) => eval_int_bin!(op, a, b, U32, "u32"),
            (op, Value::U16(a), Value::U16(b)) => eval_int_bin!(op, a, b, U16, "u16"),
            (op, Value::U8(a), Value::U8(b)) => eval_int_bin!(op, a, b, U8, "u8"),
            (BinaryOp::Add, Value::String(a), Value::String(b)) => {
                Ok(Value::String(format!("{a}{b}")))
            }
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
            (BinaryOp::Add, Value::F32(a), Value::F32(b)) => Ok(Value::F32(
                (f32::from_bits(a) + f32::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Sub, Value::F32(a), Value::F32(b)) => Ok(Value::F32(
                (f32::from_bits(a) - f32::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Mul, Value::F32(a), Value::F32(b)) => Ok(Value::F32(
                (f32::from_bits(a) * f32::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Div, Value::F32(a), Value::F32(b)) => Ok(Value::F32(
                (f32::from_bits(a) / f32::from_bits(b)).to_bits(),
            )),
            (BinaryOp::Lt, Value::F32(a), Value::F32(b)) => {
                Ok(Value::Bool(f32::from_bits(a) < f32::from_bits(b)))
            }
            (BinaryOp::Le, Value::F32(a), Value::F32(b)) => {
                Ok(Value::Bool(f32::from_bits(a) <= f32::from_bits(b)))
            }
            (BinaryOp::Gt, Value::F32(a), Value::F32(b)) => {
                Ok(Value::Bool(f32::from_bits(a) > f32::from_bits(b)))
            }
            (BinaryOp::Ge, Value::F32(a), Value::F32(b)) => {
                Ok(Value::Bool(f32::from_bits(a) >= f32::from_bits(b)))
            }
            (BinaryOp::Eq, Value::F32(a), Value::F32(b)) => {
                Ok(Value::Bool(f32::from_bits(a) == f32::from_bits(b)))
            }
            (BinaryOp::Ne, Value::F32(a), Value::F32(b)) => {
                Ok(Value::Bool(f32::from_bits(a) != f32::from_bits(b)))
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
        let is_async = func.is_async;
        let mut arg_vals = Vec::with_capacity(args.len());
        let mut inout_writebacks: Vec<(SymbolId, SymbolId)> = Vec::new();
        for ((param_id, _), arg_expr) in func.params.iter().zip(args.iter()) {
            if let HirExprKind::InoutVar(caller_sid) = arg_expr.kind {
                inout_writebacks.push((*param_id, caller_sid));
            }
            let val = self.eval_expr(arg_expr, env)?;
            arg_vals.push(val);
        }
        if is_async {
            return Ok(Value::Future(Box::new(PendingFuture::Call {
                callee,
                args: arg_vals,
            })));
        }
        let (ret, fn_env) = self.eval_fn_with_values(callee, arg_vals)?;
        for (param_id, caller_sid) in inout_writebacks {
            if let Some(updated) = fn_env.get(&param_id) {
                env.insert(caller_sid, updated.clone());
            }
        }
        Ok(ret)
    }

    #[inline(never)]
    fn eval_fn_with_values(
        &mut self,
        callee: FnId,
        arg_vals: Vec<Value>,
    ) -> Result<(Value, HashMap<SymbolId, Value>), Diagnostic> {
        let func: &HirFn = &self.hir.functions[callee.0 as usize];
        let mut fn_env = HashMap::new();
        for ((param_id, _), val) in func.params.iter().zip(arg_vals) {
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
        Ok((ret, fn_env))
    }

    #[inline(never)]
    fn poll_pending_future(&mut self, pf: PendingFuture, span: Span) -> Result<Value, Diagnostic> {
        self.tick(span)?;
        match pf {
            PendingFuture::Call { callee, args } => {
                let (ret, _) = self.eval_fn_with_values(callee, args)?;
                Ok(ret)
            }
            PendingFuture::Yield => Ok(Value::Unit),
            PendingFuture::Join2 {
                left,
                right,
                tuple_sid,
            } => {
                let va = self.poll_pending_future(*left, span)?;
                let vb = self.poll_pending_future(*right, span)?;
                let mut fields = BTreeMap::new();
                fields.insert("_0".to_string(), va);
                fields.insert("_1".to_string(), vb);
                Ok(Value::Struct {
                    id: tuple_sid,
                    fields,
                })
            }
            PendingFuture::HttpGet(url) => {
                let res = self.net.get_status(&url).map(|code| format!("HTTP {code}"));
                Ok(Value::ResultString(res))
            }
            PendingFuture::TcpRoundtrip {
                host,
                port,
                payload: _,
            } => Ok(Value::ResultString(Err(format!(
                "tcp://{host}:{port} requiere host runtime"
            )))),
        }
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
        | Value::ResultBytes(Err(e))
        | Value::ResultStruct(Err(e))
        | Value::ResultEnum(Err(e)) => match ret_ty {
            TypeId::ResultF64 => Value::ResultF64(Err(e)),
            TypeId::ResultBool => Value::ResultBool(Err(e)),
            TypeId::ResultString => Value::ResultString(Err(e)),
            TypeId::ResultBytes => Value::ResultBytes(Err(e)),
            TypeId::ResultStruct(_) => Value::ResultStruct(Err(e)),
            TypeId::ResultEnum(_) => Value::ResultEnum(Err(e)),
            _ => Value::ResultI64(Err(e)),
        },
        other => other,
    }
}

fn collect_pattern_bindings(pattern: &HirPattern, out: &mut Vec<SymbolId>) {
    match pattern {
        HirPattern::Some(inner)
        | HirPattern::Ok(inner)
        | HirPattern::Err(inner)
        | HirPattern::EnumVariant {
            bind: Some(inner), ..
        } => {
            collect_pattern_bindings(inner, out);
        }
        HirPattern::Bind(sid) => out.push(*sid),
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
        (Value::ResultBytes(Ok(bs)), HirPattern::Ok(inner)) => {
            bind_match_pattern(&Value::Bytes(bs.clone()), inner, env)
        }
        (Value::ResultBytes(Err(e)), HirPattern::Err(inner)) => {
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
        (Value::I32(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::I32(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
        (Value::I16(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::I16(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
        (Value::I8(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::I8(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
        (Value::U64(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::U64(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
        (Value::U32(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::U32(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
        (Value::U16(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::U16(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
        (Value::U8(v), HirPattern::Int(p)) => i128::from(*v) == i128::from(*p),
        (Value::U8(v), HirPattern::IntRange(lo, hi)) => {
            (i128::from(*lo)..=i128::from(*hi)).contains(&i128::from(*v))
        }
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
            if vid != pid || vv != pv {
                return false;
            }
            match (bind, payload) {
                (Some(inner), Some(pv_val)) => {
                    let mut local_binds = HashMap::new();
                    if !bind_match_pattern(pv_val, inner, &mut local_binds) {
                        return false;
                    }
                    env.extend(local_binds);
                    true
                }
                (None, None) => true,
                _ => false,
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

    #[test]
    fn optimizer_tier2_folds_builtins_identities_and_dead_code_preserving_traps() {
        let src = r#"
fn calc(val: i64) -> i64 {
    let a = abs(-9);
    let b = min(10, 4);
    let c = max(3, 8);
    let d = clamp(15, 0, 10);
    let e = signum(-42);
    let g = gcd_i64(24, 36);
    let h = lcm_i64(4, 6);
    let p = bit_parity(7);
    let m = midpoint(3, 9);
    let mc = midpoint_ceil(3, 9);
    let ad = abs_diff(-5, 7);
    let au = align_up_pow2(10, 8);
    let adn = align_down_pow2(10, 8);
    let al = is_aligned_pow2(16, 8);
    let cma = checked_mul_add(6, 7, 2);
    let l2 = ilog2(16);
    let l2c = ilog2_ceil(17);
    let l10 = ilog10(1000);
    let bx = bit_extract_signed(240, 4, 4);
    let id_and = bit_and(val, -1);
    let id_and_z = bit_and(val, 0);
    let id_and_s = bit_and(val, val);
    let id_or = bit_or(val, 0);
    let id_or_m = bit_or(val, -1);
    let id_or_s = bit_or(val, val);
    let id_xor = bit_xor(val, 0);
    let id_xor_s = bit_xor(val, val);
    let id_sub_s = val - val;
    let id_eq_s = val == val;
    let id_ne_s = val != val;
    let cm = match 3 {
        1 => 10,
        2..=4 => 20,
        _ => 30,
    };
    let cb = match true {
        false => 1,
        true => 2,
    };
    let co = match 5 {
        1 | 5 | 9 => 77,
        _ => 0,
    };
    let s1 = a + b + c + d + e + g + h + p;
    let s2 = m + mc + ad + au + adn + cma + l2 + l2c;
    let s3 = l10 + bx + id_and + id_and_z + id_and_s + id_or;
    let s4 = id_or_m + id_or_s + id_xor + id_xor_s + id_sub_s + cm + cb + co;
    if is_aligned_pow2(16, 8) && (val == val) && !(val != val) {
        return s1 + s2 + s3 + s4;
    }
    return -1;
    print("dead_after_return");
}
let mut k = 0;
while k < 3 {
    k += 1;
    if k == 2 {
        continue;
        print("dead_after_continue");
    }
    if k == 3 {
        break;
        print("dead_after_break");
    }
}
print(calc(5));
print(k);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let unopt = lower_and_check_with_fuel(&hir, 0).expect("unopt");
        let opt = lower_and_check_with_fuel(&hir, 512).expect("opt");
        assert!(opt.opt_stats.rewrites_applied >= 30);
        assert!(opt.opt_stats.dead_branches_eliminated >= 4);
        assert_eq!(
            evaluate(&unopt).expect("unopt eval"),
            evaluate(&opt).expect("opt eval")
        );

        // Const match folding must leave no MatchExpr in calc's let bindings.
        let calc_fn = opt
            .hir
            .functions
            .iter()
            .find(|f| f.name == "calc")
            .expect("calc fn");
        assert!(
            !calc_fn.body.iter().any(|s| matches!(
                &s.kind,
                HirStmtKind::Let { expr, .. } if matches!(expr.kind, HirExprKind::MatchExpr { .. })
            )),
            "constant match expressions should be folded"
        );

        // Binding match & guarded match must NOT be folded away.
        let guard_bind_src = r#"
let bm = match Some(2) { Some(w) => w + 1, None => 0 };
let gm = match 2 { 2 if false => 10, _ => 20 };
print(bm);
print(gm);
"#;
        let gb_hir = analyze(&parse(guard_bind_src).expect("parse gb")).expect("sema gb");
        let gb_opt = lower_and_check_with_fuel(&gb_hir, 256).expect("opt gb");
        assert_eq!(evaluate(&gb_opt).expect("gb eval"), vec!["3", "20"]);

        // Trap-preserving invariant: illegal/overflowing builtins MUST stay intact and trap NX300.
        for bad in [
            "print(align_up_pow2(10, 6));",
            "print(checked_mul_add(9223372036854775807, 2, 1));",
            "print(ilog2_ceil(0));",
            "print(abs(-9223372036854775807 - 1));",
        ] {
            let bad_hir = analyze(&parse(bad).expect("parse bad")).expect("sema bad");
            let bad_opt = lower_and_check_with_fuel(&bad_hir, 256).expect("opt bad");
            assert!(
                matches!(
                    &bad_opt.hir.main_stmts[0].kind,
                    HirStmtKind::Print(expr) if matches!(expr.kind, HirExprKind::Builtin { .. })
                ),
                "trapping builtin must not be folded: {bad}"
            );
            assert_eq!(
                evaluate(&bad_opt).expect_err("must trap").code,
                "NX300",
                "trapping builtin must trap at runtime: {bad}"
            );
        }

        // IEEE-754 invariant: f64 `x == x` MUST NOT fold to `true` (NaN != NaN).
        let nan_src = "let n = 0.0 / 0.0; print(n == n);";
        let nan_hir = analyze(&parse(nan_src).expect("parse nan")).expect("sema nan");
        let nan_opt = lower_and_check_with_fuel(&nan_hir, 256).expect("opt nan");
        assert!(
            matches!(
                &nan_opt.hir.main_stmts[1].kind,
                HirStmtKind::Print(expr) if matches!(expr.kind, HirExprKind::Binary { op: BinaryOp::Eq, .. })
            ),
            "f64 equality x == x must not fold"
        );
        assert_eq!(evaluate(&nan_opt).expect("nan eval"), vec!["false"]);
    }

    #[test]
    fn optimizer_tier2_differential_parity_with_unoptimized_mir() {
        let cases = [
            "print(abs(-7)); print(abs(0)); print(abs(42));",
            "print(min(-5, 9)); print(max(-5, 9)); print(clamp(5, 0, 10)); print(clamp(-2, 0, 10));",
            "print(signum(-9223372036854775807 - 1)); print(signum(0)); print(signum(5));",
            "print(bit_and(15, 6)); print(bit_or(8, 3)); print(bit_xor(15, 6)); print(bit_not(0));",
            "print(count_ones(255)); print(leading_zeros(1)); print(trailing_zeros(16));",
            "print(leading_ones(-1)); print(trailing_ones(7)); print(bit_parity(13));",
            "print(is_power_of_two(8)); print(is_power_of_two(0)); print(is_pow2_or_zero(0)); print(is_pow2_or_zero(-1));",
            "print(midpoint(-5, 5)); print(midpoint_ceil(-5, 4)); print(abs_diff(-10, 4));",
            "print(swap_bytes(256)); print(reverse_bits(1));",
            "print(gcd_i64(0, 0)); print(gcd_i64(-12, 18)); print(lcm_i64(0, -5)); print(lcm_i64(6, 8));",
            "print(is_multiple_of(0, 0)); print(is_multiple_of(5, 0)); print(is_multiple_of(-9223372036854775807 - 1, -1)); print(is_multiple_of(12, 4));",
            "print(saturating_add(9223372036854775807, 10)); print(saturating_sub(-9223372036854775807 - 1, 10)); print(saturating_mul(9223372036854775807, 2));",
            "print(saturating_neg(-9223372036854775807 - 1)); print(saturating_abs(-9223372036854775807 - 1));",
            "print(wrapping_add(9223372036854775807, 1)); print(wrapping_sub(-9223372036854775807 - 1, 1)); print(wrapping_mul(9223372036854775807, 2));",
            "print(checked_mul_add(3, 4, 5)); print(ilog2(1)); print(ilog2(64)); print(ilog2_ceil(1)); print(ilog2_ceil(65)); print(ilog10(999)); print(ilog10(1000));",
            "print(bit_extract_signed(240, 4, 4)); print(bit_extract_signed(15, 0, 4));",
            "print(align_up_pow2(0, 8)); print(align_up_pow2(13, 8)); print(align_down_pow2(13, 8)); print(is_aligned_pow2(-8, 8)); print(is_aligned_pow2(7, 8));",
            "let x = 9; let s = \"ok\"; print(x - x); print(x == x); print(x != x); print(s == s); print(s != s); print(bit_and(x, x)); print(bit_or(x, x)); print(bit_xor(x, x));",
            "let r = match 4 { 1 => 10, 2 | 3 => 20, 4..=6 => 30, _ => 40 }; print(r); print(match false { true => 1, false => 2 });",
            "let n = 0.0 / 0.0; print(n == n); print(n != n);",
            // Trapping cases: both unoptimized and optimized must fail with NX300
            "print(abs(-9223372036854775807 - 1));",
            "print(abs_diff(9223372036854775807, -9223372036854775807 - 1));",
            "print(gcd_i64(-9223372036854775807 - 1, 0));",
            "print(lcm_i64(9223372036854775807, 2));",
            "print(clamp(5, 10, 2));",
            "print(checked_mul_add(9223372036854775807, 2, 1));",
            "print(ilog2(0));",
            "print(ilog2_ceil(0));",
            "print(ilog10(-1));",
            "print(bit_extract_signed(1, 60, 8));",
            "print(align_up_pow2(10, 6));",
            "print(align_up_pow2(9223372036854775807, 2));",
            "print(align_down_pow2(-1, 4));",
            "print(is_aligned_pow2(4, 3));",
            "print(bit_and(1 / 0, 0));",
            "print(bit_or(1 / 0, -1));",
        ];
        for src in cases {
            let hir = analyze(&parse(src).expect("parse")).expect("sema");
            let unopt = lower_and_check_with_fuel(&hir, 0).expect("unopt");
            let opt = lower_and_check_with_fuel(&hir, 512).expect("opt");
            let r_unopt = evaluate(&unopt);
            let r_opt = evaluate(&opt);
            assert_eq!(
                r_unopt.is_ok(),
                r_opt.is_ok(),
                "parity mismatch for `{src}`: unopt={r_unopt:?}, opt={r_opt:?}"
            );
            match (r_unopt, r_opt) {
                (Ok(a), Ok(b)) => assert_eq!(a, b, "value mismatch for: {src}"),
                (Err(e1), Err(e2)) => {
                    assert_eq!(e1.code, "NX300", "unexpected unopt trap code for: {src}");
                    assert_eq!(e1.code, e2.code, "trap code mismatch for: {src}");
                }
                _ => {}
            }
        }
    }

    #[test]
    fn mir_fbip_reuses_list_bytes_and_string_in_place_matching_semantics() {
        let src = r#"
let mut xs = [3, 1];
xs = append(xs, len(xs));
xs = append(xs, 0);
xs = list_concat(xs, [4]);
xs = list_concat(xs, xs);
xs = reverse(xs);
xs = sort(xs);
xs = list_sort_desc(xs);
print(xs);

let mut bs = bytes_new();
bs = bytes_push(bs, 10);
bs = bytes_push_u8(bs, to_u8(11));
bs = bytes_concat(bs, bytes_from_hex("0c"));
bs = bytes_concat(bs, bs);
bs = bytes_reverse(bs);
print(bytes_to_hex(bs));

let chunk = "nex";
let mut s = "hi-";
s = s + chunk;
s = s + s;
print(s);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let (out, reuses) = evaluate_with_stats(&mir).expect("eval with stats");
        assert_eq!(
            out,
            vec![
                "[4, 4, 3, 3, 2, 2, 1, 1, 0, 0]",
                "0c0b0a0c0b0a",
                "hi-nexhi-nex",
            ]
        );
        assert_eq!(evaluate(&mir).expect("eval"), out);
        assert!(reuses > 0);
        assert_eq!(reuses, 14);
    }

    #[test]
    fn mir_fbip_preserves_trap_atomicity_on_invalid_bytes_push() {
        let src = r#"
let mut bs = bytes_from_hex("0102");
bs = bytes_push(bs, 999);
print(bytes_to_hex(bs));
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let err = evaluate_with_stats(&mir).expect_err("must trap on invalid byte");
        assert_eq!(err.code, "NX300");

        let HirStmtKind::Let { symbol: bs_sym, .. } = &mir.hir.main_stmts[0].kind else {
            panic!("expected let binding for bs");
        };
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
            io: &NoHostIo,
            clock: &SystemClock,
            inputs: &mut inputs,
            channels: Vec::new(),
            cancel_tokens: Vec::new(),
            pending_return: None,
            fbip_in_place_reuses: 0,
        };
        let mut env = HashMap::new();
        let err2 = rt
            .exec_stmts(&mir.hir.main_stmts, &mut env)
            .expect_err("exec_stmts must trap");
        assert_eq!(err2.code, "NX300");
        assert_eq!(env.get(bs_sym), Some(&Value::Bytes(vec![1, 2])));
        assert_eq!(rt.fbip_in_place_reuses, 0);
    }

    #[test]
    fn mir_evaluates_lazy_async_fn_await_yield_and_join2() {
        let src = r#"
async fn compute(n: i64) -> i64 {
    print("run:" + to_string(n));
    return n * 2;
}
let fa = compute(5);
let fb = compute(7);
print("created");
let fy = async_yield();
await fy;
let pair = await async_join2(fa, fb);
print(pair.0 + pair.1);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let out = evaluate(&mir).expect("eval");
        assert_eq!(out, vec!["created", "run:5", "run:7", "24"]);
    }

    #[test]
    fn mir_rejects_double_await_with_nx400() {
        let src = r#"
async fn fetch_val(n: i64) -> i64 {
    return n + 1;
}
let fut = fetch_val(10);
let first = await fut;
let second = await fut;
print(first + second);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let err = lower_and_check(&hir).expect_err("double await must fail NX400");
        assert_eq!(err.code, "NX400");
    }

    #[test]
    fn mir_executes_mocked_unit_tests_deterministically_without_host_io() {
        let src = r#"
test "mocked net fs and clock" with
    mock_net("https://api.nexary.test/health" => 200),
    mock_fs("/etc/nex.cfg" => "mode=fast"),
    mock_clock(1700000000)
{
    let status = unwrap_or(http_status("https://api.nexary.test/health"), 0);
    assert_eq(status, 200);
    let missing = http_status("https://api.nexary.test/unknown");
    assert(is_err(missing));

    let cfg = unwrap_or(read_file("/etc/nex.cfg"), "");
    assert_eq(cfg, "mode=fast");
    let written = unwrap_or(write_file("/tmp/out.txt", "ok"), 0);
    assert_eq(written, 2);
    assert_eq(unwrap_or(read_file("/tmp/out.txt"), ""), "ok");

    assert_eq(clock_now(), 1700000000);
}
print(1);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema must allow scoped mocks");
        assert!(
            !hir.inferred_effects
                .effects
                .contains(&nex_sema::Effect::Net)
                && !hir.inferred_effects.effects.contains(&nex_sema::Effect::Fs)
                && !hir
                    .inferred_effects
                    .effects
                    .contains(&nex_sema::Effect::Clock),
            "scoped test mocks must not pollute production inferred_effects: {:?}",
            hir.inferred_effects.effects
        );
        let mir = lower_and_check(&hir).expect("mir");
        let results = run_unit_tests(&mir);
        assert_eq!(results.len(), 1);
        assert!(
            results[0].passed,
            "mocked test failed: {:?}",
            results[0].error
        );
    }

    #[test]
    fn mir_rejects_unmocked_test_io_without_capability() {
        let src = r#"
test "unmocked clock fails deny-by-default" {
    let t = clock_now();
    assert(t >= 0);
}
print(1);
"#;
        let err =
            analyze(&parse(src).expect("parse")).expect_err("unmocked clock_now must fail NX500");
        assert_eq!(err.code, "NX500");
    }

    #[test]
    fn mir_property_tests_pass_and_shrink_counterexample_to_minimal() {
        let src = r#"
property "add commutes" (a: i64 in -500..=500, b: i64 in -500..=500) {
    assert_eq(a + b, b + a);
}

property "deliberate failure shrinks" (x: i64 in -1000..=1000, y: i64 in 0..=100, flag: bool) {
    assert(x < 10 || y < 5);
}

print(1);
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let results = run_property_tests(&mir, 64, 0x005E_ED44);
        assert_eq!(results.len(), 2);

        assert!(results[0].passed, "commutativity property should pass");
        assert_eq!(results[0].cases_tested, 64);

        let failing = &results[1];
        assert!(!failing.passed, "second property must fail");
        assert!(
            failing.shrink_steps > 0,
            "shrinker should reduce counterexample"
        );
        let shrunk = failing
            .shrunk_counterexample
            .as_ref()
            .expect("shrunk counterexample");
        assert_eq!(
            shrunk,
            &vec![
                ("x".to_string(), "10".to_string()),
                ("y".to_string(), "5".to_string()),
                ("flag".to_string(), "false".to_string()),
            ]
        );
    }

    #[test]
    fn mir_native_derive_json_debug_eq_default_roundtrip_and_nested() {
        let src = r#"
@derive(Json, Debug, Eq, Default)
struct Tag {
    key: String,
    weight: i64,
}

@derive(Json, Debug, Eq, Default)
struct User {
    name: String,
    age: i64,
    active: bool,
    note: Option<String>,
    tag: Tag,
}

let empty = User::default();
print(empty.to_debug());

let u = User {
    name: "Ada \"Lovelace\"",
    age: 36,
    active: true,
    note: Some("math\nengine"),
    tag: Tag { key: "core", weight: 9 },
};
let raw = u.to_json();
assert_eq(raw, to_json(u));
let decoded = User::from_json(raw);
match decoded {
    Ok(u2) => {
        assert(u.equals(u2));
        print(u2.name);
        print(u2.tag.key);
        print(u2.tag.weight);
    }
    Err(e) => {
        print("ERR:" + e);
    }
}
assert(is_err(User::from_json("{\"name\":\"broken\"}")));
"#;
        let hir = analyze(&parse(src).expect("parse")).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let out = evaluate(&mir).expect("eval");
        assert_eq!(
            out,
            vec![
                "User { name: \"\", age: 0, active: false, note: None, tag: Tag { key: \"\", weight: 0 } }",
                "Ada \"Lovelace\"",
                "core",
                "9",
            ]
        );
    }
}
