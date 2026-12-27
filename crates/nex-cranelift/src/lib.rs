#![deny(unsafe_op_in_unsafe_fn)]

//! `nex-cranelift`: Prototipo de backend directo a código máquina nativo con Cranelift
//! (`NX-027`, `E11`, `arquitectura/02_compilador.md`).
//! - Compila funciones numéricas `i64`/`bool` de NEXARY MIR directamente a código máquina host.
//! - Mantiene semántica exacta de RFC-001: aritmética `i64` checked (overflow y div-by-zero
//!   retornan error estructurado sin UB ni wraparound silencioso).

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, AbiParam, Block, InstBuilder, MemFlags, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{Linkage, Module};
use nex_mir::MirProgram;
use nex_sema::{HirExpr, HirExprKind, HirFn, HirStmt, HirStmtKind, SymbolId, TypeId};
use nex_syntax::{BinaryOp, UnaryOp};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::time::Instant;

const STATUS_OK: i64 = 0;
const STATUS_OVERFLOW: i64 = 1;
const STATUS_DIV_ZERO: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CraneliftError {
    UnsupportedFeature(String),
    Backend(String),
    RuntimeOverflow,
    RuntimeDivByZero,
}

impl fmt::Display for CraneliftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFeature(m) => write!(f, "NX700 no soportado en spike Cranelift: {m}"),
            Self::Backend(m) => write!(f, "NX700 error Cranelift: {m}"),
            Self::RuntimeOverflow => write!(f, "NX300 overflow i64 en ejecución nativa Cranelift"),
            Self::RuntimeDivByZero => {
                write!(f, "NX300 división por cero en ejecución nativa Cranelift")
            }
        }
    }
}

impl std::error::Error for CraneliftError {}

pub struct CompiledUnaryI64 {
    _module: JITModule,
    code_ptr: *const u8,
    pub compile_us: f64,
}

impl fmt::Debug for CompiledUnaryI64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledUnaryI64")
            .field("compile_us", &self.compile_us)
            .finish()
    }
}

impl CompiledUnaryI64 {
    /// Invokes the compiled native machine-code function `fn(i64) -> Result<i64, CraneliftError>`.
    pub fn call(&self, arg: i64) -> Result<i64, CraneliftError> {
        // SAFETY: `self.code_ptr` was finalized by `JITModule` owned by `self` with ABI signature
        // `extern "C" fn(i64, *mut i64) -> i64` (arg0, out_result_ptr -> status_code).
        let func: unsafe extern "C" fn(i64, *mut i64) -> i64 =
            unsafe { std::mem::transmute(self.code_ptr) };
        let mut out_val: i64 = 0;
        let status = unsafe { func(arg, &mut out_val) };
        match status {
            STATUS_OK => Ok(out_val),
            STATUS_OVERFLOW => Err(CraneliftError::RuntimeOverflow),
            STATUS_DIV_ZERO => Err(CraneliftError::RuntimeDivByZero),
            other => Err(CraneliftError::Backend(format!(
                "unexpected status {other}"
            ))),
        }
    }
}

/// Compiles a single `fn(x: i64) -> i64` from validated `MirProgram` directly to native host code.
pub fn compile_unary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledUnaryI64, CraneliftError> {
    let t0 = Instant::now();
    let func_hir = mir
        .hir
        .functions
        .iter()
        .find(|f| f.name == fn_name)
        .ok_or_else(|| {
            CraneliftError::UnsupportedFeature(format!("función '{fn_name}' no encontrada"))
        })?;

    if func_hir.params.len() != 1
        || func_hir.params[0].1 != TypeId::I64
        || func_hir.return_type != TypeId::I64
    {
        return Err(CraneliftError::UnsupportedFeature(
            "el prototipo E11 compila funciones fn(i64) -> i64".to_string(),
        ));
    }

    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", "speed")
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    let isa_builder =
        cranelift_native::builder().map_err(|e| CraneliftError::Backend(e.to_string()))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;

    let jit_builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    let mut module = JITModule::new(jit_builder);
    let ptr_type = module.target_config().pointer_type();

    let mut ctx = module.make_context();
    ctx.func.signature.params.push(AbiParam::new(types::I64));
    ctx.func.signature.params.push(AbiParam::new(ptr_type));
    ctx.func.signature.returns.push(AbiParam::new(types::I64));

    let func_id = module
        .declare_function(fn_name, Linkage::Export, &ctx.func.signature)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;

    let mut fb_ctx = FunctionBuilderContext::new();
    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
        let entry = builder.create_block();
        let overflow_bb = builder.create_block();
        let div_zero_bb = builder.create_block();

        builder.append_block_params_for_function_params(entry);
        builder.switch_to_block(entry);
        builder.seal_block(entry);

        let arg0 = builder.block_params(entry)[0];
        let out_ptr = builder.block_params(entry)[1];

        let mut lowerer = Lowerer {
            builder: &mut builder,
            vars: HashMap::new(),
            next_var: 0,
            out_ptr,
            overflow_bb,
            div_zero_bb,
            terminated: false,
        };

        lowerer.declare_and_init_param(func_hir)?;
        let param_var = lowerer.vars[&func_hir.params[0].0];
        lowerer.builder.def_var(param_var, arg0);

        lowerer.lower_stmts(&func_hir.body)?;
        if !lowerer.terminated {
            let zero = lowerer.builder.ins().iconst(types::I64, 0);
            lowerer
                .builder
                .ins()
                .store(MemFlags::new(), zero, out_ptr, 0);
            let ok = lowerer.builder.ins().iconst(types::I64, STATUS_OK);
            lowerer.builder.ins().return_(&[ok]);
        }

        // Structured checked-arithmetic trap blocks (no OS signal / no UB)
        lowerer.builder.switch_to_block(overflow_bb);
        lowerer.builder.seal_block(overflow_bb);
        let st_ov = lowerer.builder.ins().iconst(types::I64, STATUS_OVERFLOW);
        lowerer.builder.ins().return_(&[st_ov]);

        lowerer.builder.switch_to_block(div_zero_bb);
        lowerer.builder.seal_block(div_zero_bb);
        let st_dz = lowerer.builder.ins().iconst(types::I64, STATUS_DIV_ZERO);
        lowerer.builder.ins().return_(&[st_dz]);

        builder.finalize();
    }

    module
        .define_function(func_id, &mut ctx)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    module.clear_context(&mut ctx);
    module
        .finalize_definitions()
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;

    let code_ptr = module.get_finalized_function(func_id);
    let compile_us = t0.elapsed().as_secs_f64() * 1_000_000.0;

    Ok(CompiledUnaryI64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

struct Lowerer<'a, 'b> {
    builder: &'a mut FunctionBuilder<'b>,
    vars: HashMap<SymbolId, Variable>,
    next_var: u32,
    out_ptr: Value,
    overflow_bb: Block,
    div_zero_bb: Block,
    terminated: bool,
}

impl<'a, 'b> Lowerer<'a, 'b> {
    fn declare_var(&mut self, sym: SymbolId, ty: TypeId) -> Result<Variable, CraneliftError> {
        let clif_ty = match ty {
            TypeId::I64 => types::I64,
            TypeId::Bool => types::I8,
            other => {
                return Err(CraneliftError::UnsupportedFeature(format!(
                    "tipo '{:?}' no soportado en spike numérico Cranelift",
                    other
                )));
            }
        };
        let v = Variable::from_u32(self.next_var);
        self.next_var += 1;
        self.builder.declare_var(v, clif_ty);
        self.vars.insert(sym, v);
        Ok(v)
    }

    fn declare_and_init_param(&mut self, f: &HirFn) -> Result<(), CraneliftError> {
        for &(sid, ty) in &f.params {
            self.declare_var(sid, ty)?;
        }
        Ok(())
    }

    fn lower_stmts(&mut self, stmts: &[HirStmt]) -> Result<(), CraneliftError> {
        for s in stmts {
            if self.terminated {
                break;
            }
            self.lower_stmt(s)?;
        }
        Ok(())
    }

    fn lower_stmt(&mut self, stmt: &HirStmt) -> Result<(), CraneliftError> {
        match &stmt.kind {
            HirStmtKind::Let {
                symbol, ty, expr, ..
            } => {
                let val = self.lower_expr(expr)?;
                let var = self.declare_var(*symbol, *ty)?;
                self.builder.def_var(var, val);
            }
            HirStmtKind::Assign { symbol, expr } => {
                let val = self.lower_expr(expr)?;
                let var = *self.vars.get(symbol).ok_or_else(|| {
                    CraneliftError::Backend("variable no declarada en lowering".to_string())
                })?;
                self.builder.def_var(var, val);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                let c = self.lower_expr(cond)?;
                let then_bb = self.builder.create_block();
                let else_bb = self.builder.create_block();
                let merge_bb = self.builder.create_block();

                self.builder.ins().brif(c, then_bb, &[], else_bb, &[]);

                self.builder.switch_to_block(then_bb);
                self.builder.seal_block(then_bb);
                self.terminated = false;
                self.lower_stmts(then_stmts)?;
                let then_term = self.terminated;
                if !then_term {
                    self.builder.ins().jump(merge_bb, &[]);
                }

                self.builder.switch_to_block(else_bb);
                self.builder.seal_block(else_bb);
                self.terminated = false;
                self.lower_stmts(else_stmts)?;
                let else_term = self.terminated;
                if !else_term {
                    self.builder.ins().jump(merge_bb, &[]);
                }

                self.builder.switch_to_block(merge_bb);
                self.builder.seal_block(merge_bb);
                self.terminated = then_term && else_term;
            }
            HirStmtKind::While { cond, body } => {
                let header_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(header_bb, &[]);
                self.builder.switch_to_block(header_bb);
                let c = self.lower_expr(cond)?;
                self.builder.ins().brif(c, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                self.terminated = false;
                self.lower_stmts(body)?;
                if !self.terminated {
                    self.builder.ins().jump(header_bb, &[]);
                }

                self.builder.seal_block(header_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                self.terminated = false;
            }
            HirStmtKind::Return(Some(expr)) => {
                let val = self.lower_expr(expr)?;
                self.builder
                    .ins()
                    .store(MemFlags::new(), val, self.out_ptr, 0);
                let ok = self.builder.ins().iconst(types::I64, STATUS_OK);
                self.builder.ins().return_(&[ok]);
                self.terminated = true;
            }
            HirStmtKind::Expr(expr) => {
                let _ = self.lower_expr(expr)?;
            }
            other => {
                return Err(CraneliftError::UnsupportedFeature(format!(
                    "sentencia {other:?} no soportada en spike Cranelift"
                )));
            }
        }
        Ok(())
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> Result<Value, CraneliftError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(self.builder.ins().iconst(types::I64, *v)),
            HirExprKind::BoolLit(b) => Ok(self.builder.ins().iconst(types::I8, i64::from(*b))),
            HirExprKind::Var(sid) => {
                let var = *self.vars.get(sid).ok_or_else(|| {
                    CraneliftError::Backend("variable no encontrada en lowering".to_string())
                })?;
                Ok(self.builder.use_var(var))
            }
            HirExprKind::Unary { op, operand } => {
                let v = self.lower_expr(operand)?;
                match op {
                    UnaryOp::Neg => {
                        let zero = self.builder.ins().iconst(types::I64, 0);
                        let (res, ov) = self.builder.ins().ssub_overflow(zero, v);
                        self.branch_if_overflow(ov);
                        Ok(res)
                    }
                    UnaryOp::Not => {
                        let one = self.builder.ins().iconst(types::I8, 1);
                        Ok(self.builder.ins().bxor(v, one))
                    }
                }
            }
            HirExprKind::Binary { op, left, right } => {
                let l = self.lower_expr(left)?;
                let r = self.lower_expr(right)?;
                match op {
                    BinaryOp::Add => {
                        let (res, ov) = self.builder.ins().sadd_overflow(l, r);
                        self.branch_if_overflow(ov);
                        Ok(res)
                    }
                    BinaryOp::Sub => {
                        let (res, ov) = self.builder.ins().ssub_overflow(l, r);
                        self.branch_if_overflow(ov);
                        Ok(res)
                    }
                    BinaryOp::Mul => {
                        let (res, ov) = self.builder.ins().smul_overflow(l, r);
                        self.branch_if_overflow(ov);
                        Ok(res)
                    }
                    BinaryOp::Div | BinaryOp::Rem => {
                        // Guard rhs == 0
                        let zero = self.builder.ins().iconst(types::I64, 0);
                        let is_zero = self.builder.ins().icmp(IntCC::Equal, r, zero);
                        let non_zero_bb = self.builder.create_block();
                        self.builder
                            .ins()
                            .brif(is_zero, self.div_zero_bb, &[], non_zero_bb, &[]);
                        self.builder.switch_to_block(non_zero_bb);
                        self.builder.seal_block(non_zero_bb);

                        // Guard i64::MIN / -1 overflow
                        let min_v = self.builder.ins().iconst(types::I64, i64::MIN);
                        let neg_one = self.builder.ins().iconst(types::I64, -1);
                        let is_min = self.builder.ins().icmp(IntCC::Equal, l, min_v);
                        let is_neg1 = self.builder.ins().icmp(IntCC::Equal, r, neg_one);
                        let is_min_ov = self.builder.ins().band(is_min, is_neg1);
                        self.branch_if_overflow(is_min_ov);

                        if *op == BinaryOp::Div {
                            Ok(self.builder.ins().sdiv(l, r))
                        } else {
                            Ok(self.builder.ins().srem(l, r))
                        }
                    }
                    BinaryOp::Eq => Ok(self.builder.ins().icmp(IntCC::Equal, l, r)),
                    BinaryOp::Ne => Ok(self.builder.ins().icmp(IntCC::NotEqual, l, r)),
                    BinaryOp::Lt => Ok(self.builder.ins().icmp(IntCC::SignedLessThan, l, r)),
                    BinaryOp::Le => Ok(self.builder.ins().icmp(IntCC::SignedLessThanOrEqual, l, r)),
                    BinaryOp::Gt => Ok(self.builder.ins().icmp(IntCC::SignedGreaterThan, l, r)),
                    BinaryOp::Ge => {
                        Ok(self
                            .builder
                            .ins()
                            .icmp(IntCC::SignedGreaterThanOrEqual, l, r))
                    }
                    BinaryOp::And => Ok(self.builder.ins().band(l, r)),
                    BinaryOp::Or => Ok(self.builder.ins().bor(l, r)),
                }
            }
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "expresión {other:?} no soportada en spike Cranelift"
            ))),
        }
    }

    fn branch_if_overflow(&mut self, ov_flag: Value) {
        let cont_bb = self.builder.create_block();
        self.builder
            .ins()
            .brif(ov_flag, self.overflow_bb, &[], cont_bb, &[]);
        self.builder.switch_to_block(cont_bb);
        self.builder.seal_block(cont_bb);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct E11BackendReport {
    pub cranelift_compile_us: f64,
    pub cranelift_exec_us: f64,
    pub mir_eval_us: f64,
    pub result_value: i64,
    pub differential_match: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_mir::{evaluate, lower_and_check};
    use nex_sema::analyze;
    use nex_syntax::parse;

    #[test]
    fn e11_differential_cranelift_native_matches_mir_and_traps_overflow() {
        let src = r#"
fn sum_squares(n: i64) -> i64 {
    let mut acc = 0;
    let mut i = 1;
    while i <= n {
        acc = acc + i * i;
        i = i + 1;
    }
    return acc;
}
print(sum_squares(100));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");
        let expected: i64 = mir_out[0].parse().expect("i64");

        let compiled = compile_unary_i64_fn(&mir, "sum_squares").expect("cranelift compile");
        let native_val = compiled.call(100).expect("native call");
        assert_eq!(native_val, expected);
        assert_eq!(native_val, 338_350);

        // Checked overflow trap in native machine code (no silent wraparound!)
        let ov_src = "fn inc(x: i64) -> i64 { return x + 1; }\n";
        let ov_mir =
            lower_and_check(&analyze(&parse(ov_src).expect("parse")).expect("sema")).expect("mir");
        let ov_fn = compile_unary_i64_fn(&ov_mir, "inc").expect("compile");
        assert_eq!(ov_fn.call(i64::MAX), Err(CraneliftError::RuntimeOverflow));

        // Checked div-by-zero & MIN / -1 traps
        let div_src = "fn div_by(d: i64) -> i64 { return (-9223372036854775807 - 1) / d; }\n";
        let div_mir =
            lower_and_check(&analyze(&parse(div_src).expect("parse")).expect("sema")).expect("mir");
        let div_fn = compile_unary_i64_fn(&div_mir, "div_by").expect("compile");
        assert_eq!(div_fn.call(0), Err(CraneliftError::RuntimeDivByZero));
        assert_eq!(div_fn.call(-1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(div_fn.call(2), Ok(i64::MIN / 2));
    }
}
