#![deny(unsafe_op_in_unsafe_fn)]

//! `nex-cranelift`: Backend directo a código máquina nativo con Cranelift
//! (`NX-027`, `E11`, `arquitectura/02_compilador.md`).
//! - Compila funciones `i64`/`f64`/`bool` de NEXARY MIR directamente a código máquina host (x86_64/AArch64).
//! - Soporta variables locales/mutables, `if`/`else`, bucles `while`, lógica cortocircuito `&&`/`||`,
//!   llamadas entre funciones y recursión, e IEEE-754 `f64` sin fast-math.
//! - Mantiene semántica exacta de RFC-001: aritmética `i64` checked (overflow y div-by-zero
//!   retornan error estructurado sin UB ni wraparound silencioso).

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, InstBuilder, MemFlags, StackSlotData, StackSlotKind, Type,
    Value,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use nex_mir::MirProgram;
use nex_sema::{
    BuiltinOp, FnId, HirExpr, HirExprKind, HirFn, HirPattern, HirStmt, HirStmtKind, SymbolId,
    TypeId,
};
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
            Self::UnsupportedFeature(m) => {
                write!(f, "NX700 no soportado en backend Cranelift: {m}")
            }
            Self::Backend(m) => write!(f, "NX700 error Cranelift: {m}"),
            Self::RuntimeOverflow => write!(f, "NX300 overflow i64 en ejecución nativa Cranelift"),
            Self::RuntimeDivByZero => {
                write!(f, "NX300 división por cero en ejecución nativa Cranelift")
            }
        }
    }
}

impl std::error::Error for CraneliftError {}

pub struct CompiledNullaryI64 {
    _module: JITModule,
    code_ptr: *const u8,
    pub compile_us: f64,
}

impl fmt::Debug for CompiledNullaryI64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledNullaryI64")
            .field("compile_us", &self.compile_us)
            .finish()
    }
}

impl CompiledNullaryI64 {
    /// Invokes the compiled native machine-code function `fn() -> Result<i64, CraneliftError>`.
    pub fn call(&self) -> Result<i64, CraneliftError> {
        // SAFETY: `self.code_ptr` was finalized by `JITModule` owned by `self` with ABI signature
        // `extern "C" fn(*mut i64) -> i64` (out_result_ptr -> status_code).
        let func: unsafe extern "C" fn(*mut i64) -> i64 =
            unsafe { std::mem::transmute(self.code_ptr) };
        let mut out_val: i64 = 0;
        let status = unsafe { func(&mut out_val) };
        decode_status(status, out_val)
    }
}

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
        decode_status(status, out_val)
    }
}

pub struct CompiledBinaryI64 {
    _module: JITModule,
    code_ptr: *const u8,
    pub compile_us: f64,
}

impl fmt::Debug for CompiledBinaryI64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledBinaryI64")
            .field("compile_us", &self.compile_us)
            .finish()
    }
}

impl CompiledBinaryI64 {
    /// Invokes the compiled native machine-code function `fn(i64, i64) -> Result<i64, CraneliftError>`.
    pub fn call(&self, a: i64, b: i64) -> Result<i64, CraneliftError> {
        // SAFETY: `self.code_ptr` was finalized by `JITModule` owned by `self` with ABI signature
        // `extern "C" fn(i64, i64, *mut i64) -> i64`.
        let func: unsafe extern "C" fn(i64, i64, *mut i64) -> i64 =
            unsafe { std::mem::transmute(self.code_ptr) };
        let mut out_val: i64 = 0;
        let status = unsafe { func(a, b, &mut out_val) };
        decode_status(status, out_val)
    }
}

pub struct CompiledTernaryI64 {
    _module: JITModule,
    code_ptr: *const u8,
    pub compile_us: f64,
}

impl fmt::Debug for CompiledTernaryI64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledTernaryI64")
            .field("compile_us", &self.compile_us)
            .finish()
    }
}

impl CompiledTernaryI64 {
    /// Invokes the compiled native machine-code function `fn(i64, i64, i64) -> Result<i64, CraneliftError>`.
    pub fn call(&self, a: i64, b: i64, c: i64) -> Result<i64, CraneliftError> {
        // SAFETY: `self.code_ptr` was finalized by `JITModule` owned by `self` with ABI signature
        // `extern "C" fn(i64, i64, i64, *mut i64) -> i64`.
        let func: unsafe extern "C" fn(i64, i64, i64, *mut i64) -> i64 =
            unsafe { std::mem::transmute(self.code_ptr) };
        let mut out_val: i64 = 0;
        let status = unsafe { func(a, b, c, &mut out_val) };
        decode_status(status, out_val)
    }
}

pub struct CompiledQuaternaryI64 {
    _module: JITModule,
    code_ptr: *const u8,
    pub compile_us: f64,
}

impl fmt::Debug for CompiledQuaternaryI64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledQuaternaryI64")
            .field("compile_us", &self.compile_us)
            .finish()
    }
}

impl CompiledQuaternaryI64 {
    /// Invokes the compiled native machine-code function `fn(i64, i64, i64, i64) -> Result<i64, CraneliftError>`.
    pub fn call(&self, a: i64, b: i64, c: i64, d: i64) -> Result<i64, CraneliftError> {
        // SAFETY: `self.code_ptr` was finalized by `JITModule` owned by `self` with ABI signature
        // `extern "C" fn(i64, i64, i64, i64, *mut i64) -> i64`.
        let func: unsafe extern "C" fn(i64, i64, i64, i64, *mut i64) -> i64 =
            unsafe { std::mem::transmute(self.code_ptr) };
        let mut out_val: i64 = 0;
        let status = unsafe { func(a, b, c, d, &mut out_val) };
        decode_status(status, out_val)
    }
}

pub struct CompiledUnaryF64 {
    _module: JITModule,
    code_ptr: *const u8,
    pub compile_us: f64,
}

impl fmt::Debug for CompiledUnaryF64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CompiledUnaryF64")
            .field("compile_us", &self.compile_us)
            .finish()
    }
}

impl CompiledUnaryF64 {
    /// Invokes the compiled native machine-code function `fn(f64) -> Result<f64, CraneliftError>`.
    pub fn call(&self, arg: f64) -> Result<f64, CraneliftError> {
        // SAFETY: `self.code_ptr` was finalized by `JITModule` owned by `self` with ABI signature
        // `extern "C" fn(f64, *mut f64) -> i64` (IEEE-754 binary64 arg0, out_result_ptr -> status_code).
        let func: unsafe extern "C" fn(f64, *mut f64) -> i64 =
            unsafe { std::mem::transmute(self.code_ptr) };
        let mut out_val: f64 = 0.0;
        let status = unsafe { func(arg, &mut out_val) };
        decode_status(status, out_val)
    }
}

fn decode_status<T>(status: i64, val: T) -> Result<T, CraneliftError> {
    match status {
        STATUS_OK => Ok(val),
        STATUS_OVERFLOW => Err(CraneliftError::RuntimeOverflow),
        STATUS_DIV_ZERO => Err(CraneliftError::RuntimeDivByZero),
        other => Err(CraneliftError::Backend(format!(
            "unexpected status {other}"
        ))),
    }
}

fn clif_type(ty: TypeId) -> Result<Type, CraneliftError> {
    match ty {
        TypeId::I64 => Ok(types::I64),
        TypeId::F64 => Ok(types::F64),
        TypeId::Bool => Ok(types::I8),
        other => Err(CraneliftError::UnsupportedFeature(format!(
            "tipo '{:?}' no soportado en backend numérico Cranelift",
            other
        ))),
    }
}

fn is_numeric_fn(f: &HirFn) -> bool {
    f.params
        .iter()
        .all(|(_, ty)| matches!(ty, TypeId::I64 | TypeId::F64 | TypeId::Bool))
        && matches!(
            f.return_type,
            TypeId::I64 | TypeId::F64 | TypeId::Bool | TypeId::Unit
        )
}

fn build_host_isa() -> Result<std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>, CraneliftError>
{
    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", "speed")
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    let isa_builder =
        cranelift_native::builder().map_err(|e| CraneliftError::Backend(e.to_string()))?;
    isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| CraneliftError::Backend(e.to_string()))
}

type DeclaredFns = HashMap<FnId, (FuncId, TypeId)>;

fn declare_and_define_numeric_module<M: Module>(
    module: &mut M,
    mir: &MirProgram,
    export_all: bool,
    export_target: Option<FnId>,
) -> Result<(DeclaredFns, Vec<String>), CraneliftError> {
    let ptr_type = module.target_config().pointer_type();

    // 1. Declare all numeric functions in the program so calls & recursion work seamlessly.
    let mut declared: HashMap<FnId, (FuncId, TypeId)> = HashMap::new();
    let mut numeric_fns: Vec<&HirFn> = Vec::new();
    let mut exported_symbols: Vec<String> = Vec::new();

    for f in &mir.hir.functions {
        if !is_numeric_fn(f) {
            continue;
        }
        let mut sig = module.make_signature();
        for (idx, &(_, pty)) in f.params.iter().enumerate() {
            let is_inout = f.param_inouts.get(idx).copied().unwrap_or(false);
            let abi_ty = if is_inout { ptr_type } else { clif_type(pty)? };
            sig.params.push(AbiParam::new(abi_ty));
        }
        sig.params.push(AbiParam::new(ptr_type));
        sig.returns.push(AbiParam::new(types::I64));

        let is_export = export_all || export_target == Some(f.id);
        let linkage = if is_export {
            Linkage::Export
        } else {
            Linkage::Local
        };
        let sym_name = if export_all {
            format!("nex_{}", f.name)
        } else {
            format!("nex_clif_{}", f.id.0)
        };
        let fid = module
            .declare_function(&sym_name, linkage, &sig)
            .map_err(|e| CraneliftError::Backend(e.to_string()))?;
        if is_export {
            exported_symbols.push(sym_name);
        }
        declared.insert(f.id, (fid, f.return_type));
        numeric_fns.push(f);
    }

    // 2. Define every numeric function in the module.
    let mut ctx = Box::new(module.make_context());
    for f in numeric_fns {
        let (fid, ret_ty) = declared[&f.id];
        ctx.func.signature.params.clear();
        ctx.func.signature.returns.clear();
        for (idx, &(_, pty)) in f.params.iter().enumerate() {
            let is_inout = f.param_inouts.get(idx).copied().unwrap_or(false);
            let abi_ty = if is_inout { ptr_type } else { clif_type(pty)? };
            ctx.func.signature.params.push(AbiParam::new(abi_ty));
        }
        ctx.func.signature.params.push(AbiParam::new(ptr_type));
        ctx.func.signature.returns.push(AbiParam::new(types::I64));

        // Pre-declare FuncRefs for all known numeric functions inside this function
        let mut callees: HashMap<FnId, (FuncRef, TypeId)> = HashMap::new();
        for (&callee_hir_id, &(callee_fid, callee_ret)) in &declared {
            let fref = module.declare_func_in_func(callee_fid, &mut ctx.func);
            callees.insert(callee_hir_id, (fref, callee_ret));
        }

        let mut fb_ctx = Box::new(FunctionBuilderContext::new());
        {
            let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let entry = builder.create_block();
            let overflow_bb = builder.create_block();
            let div_zero_bb = builder.create_block();

            builder.append_block_params_for_function_params(entry);
            builder.switch_to_block(entry);
            builder.seal_block(entry);

            let block_params: Vec<Value> = builder.block_params(entry).to_vec();
            let out_ptr = *block_params
                .last()
                .ok_or_else(|| CraneliftError::Backend("falta parámetro out_ptr".to_string()))?;

            let mut lowerer = Lowerer {
                builder: &mut builder,
                vars: HashMap::new(),
                var_types: HashMap::new(),
                inout_ptrs: HashMap::new(),
                next_var: 0,
                out_ptr,
                ptr_type,
                callees,
                overflow_bb,
                div_zero_bb,
                loop_stack: Vec::new(),
                terminated: false,
            };

            for (idx, &(sid, pty)) in f.params.iter().enumerate() {
                let is_inout = f.param_inouts.get(idx).copied().unwrap_or(false);
                if is_inout {
                    let cty = clif_type(pty)?;
                    lowerer.inout_ptrs.insert(sid, (block_params[idx], cty));
                } else {
                    let var = lowerer.declare_var(sid, pty)?;
                    lowerer.builder.def_var(var, block_params[idx]);
                }
            }

            lowerer.lower_stmts(&f.body)?;
            if !lowerer.terminated {
                if ret_ty != TypeId::Unit {
                    let default_val = match ret_ty {
                        TypeId::F64 => lowerer.builder.ins().f64const(0.0),
                        TypeId::Bool => lowerer.builder.ins().iconst(types::I8, 0),
                        _ => lowerer.builder.ins().iconst(types::I64, 0),
                    };
                    lowerer
                        .builder
                        .ins()
                        .store(MemFlags::new(), default_val, out_ptr, 0);
                }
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
            .define_function(fid, &mut ctx)
            .map_err(|e| CraneliftError::Backend(e.to_string()))?;
        module.clear_context(&mut ctx);
    }

    Ok((declared, exported_symbols))
}

/// Native AOT relocatable object file (COFF `.obj` on Windows, ELF `.o` on Linux, Mach-O `.o` on macOS)
/// emitted directly by `nex-cranelift` without invoking `rustc`.
#[derive(Debug, Clone)]
pub struct EmittedObject {
    pub bytes: Vec<u8>,
    pub exported_symbols: Vec<String>,
    pub target_triple: String,
    pub compile_us: f64,
}

/// Compiles all numeric functions in `mir` directly to a native host object file (`.obj`/`.o`).
pub fn emit_object_bytes(
    mir: &MirProgram,
    module_name: &str,
) -> Result<EmittedObject, CraneliftError> {
    let t0 = Instant::now();
    let isa = build_host_isa()?;
    let target_triple = isa.triple().to_string();

    let obj_builder =
        ObjectBuilder::new(isa, module_name, cranelift_module::default_libcall_names())
            .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    let mut module = ObjectModule::new(obj_builder);

    let (_, exported_symbols) = declare_and_define_numeric_module(&mut module, mir, true, None)?;
    if exported_symbols.is_empty() {
        return Err(CraneliftError::UnsupportedFeature(
            "el programa no contiene funciones numéricas (i64/f64/bool) exportables a objeto nativo"
                .to_string(),
        ));
    }

    let product = module.finish();
    let bytes = product
        .emit()
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    let compile_us = t0.elapsed().as_secs_f64() * 1_000_000.0;

    Ok(EmittedObject {
        bytes,
        exported_symbols,
        target_triple,
        compile_us,
    })
}

fn compile_target_fn(
    mir: &MirProgram,
    fn_name: &str,
    expected_params: &[TypeId],
    expected_ret: TypeId,
) -> Result<(JITModule, *const u8, f64), CraneliftError> {
    let t0 = Instant::now();
    let target_hir = mir
        .hir
        .functions
        .iter()
        .find(|f| f.name == fn_name)
        .ok_or_else(|| {
            CraneliftError::UnsupportedFeature(format!("función '{fn_name}' no encontrada"))
        })?;

    if target_hir.param_inouts.iter().any(|&b| b) {
        return Err(CraneliftError::UnsupportedFeature(format!(
            "la función de entrada '{fn_name}' no puede tomar 'inout' directamente desde CLI (úsala desde una función envolvente)"
        )));
    }
    let actual_params: Vec<TypeId> = target_hir.params.iter().map(|(_, t)| *t).collect();
    if actual_params != expected_params || target_hir.return_type != expected_ret {
        return Err(CraneliftError::UnsupportedFeature(format!(
            "firma de '{}' ({:?} -> {:?}) no coincide con ({:?} -> {:?})",
            fn_name, actual_params, target_hir.return_type, expected_params, expected_ret
        )));
    }

    let isa = build_host_isa()?;
    let jit_builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    let mut module = JITModule::new(jit_builder);

    let (declared, _) =
        declare_and_define_numeric_module(&mut module, mir, false, Some(target_hir.id))?;
    module
        .finalize_definitions()
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;

    let (target_fid, _) = declared[&target_hir.id];
    let code_ptr = module.get_finalized_function(target_fid);
    let compile_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
    Ok((module, code_ptr, compile_us))
}

/// Compiles a `fn() -> i64` (plus any helper/recursive numeric functions it calls) to native code.
pub fn compile_nullary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledNullaryI64, CraneliftError> {
    let (module, code_ptr, compile_us) = compile_target_fn(mir, fn_name, &[], TypeId::I64)?;
    Ok(CompiledNullaryI64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

/// Compiles a `fn(x: i64) -> i64` (plus any helper/recursive numeric functions it calls) to native code.
pub fn compile_unary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledUnaryI64, CraneliftError> {
    let (module, code_ptr, compile_us) =
        compile_target_fn(mir, fn_name, &[TypeId::I64], TypeId::I64)?;
    Ok(CompiledUnaryI64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

/// Compiles a `fn(a: i64, b: i64) -> i64` (plus helper/recursive numeric functions) to native code.
pub fn compile_binary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledBinaryI64, CraneliftError> {
    let (module, code_ptr, compile_us) =
        compile_target_fn(mir, fn_name, &[TypeId::I64, TypeId::I64], TypeId::I64)?;
    Ok(CompiledBinaryI64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

/// Compiles a `fn(a: i64, b: i64, c: i64) -> i64` directly to native machine code.
pub fn compile_ternary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledTernaryI64, CraneliftError> {
    let (module, code_ptr, compile_us) = compile_target_fn(
        mir,
        fn_name,
        &[TypeId::I64, TypeId::I64, TypeId::I64],
        TypeId::I64,
    )?;
    Ok(CompiledTernaryI64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

/// Compiles a `fn(a: i64, b: i64, c: i64, d: i64) -> i64` directly to native machine code.
pub fn compile_quaternary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledQuaternaryI64, CraneliftError> {
    let (module, code_ptr, compile_us) = compile_target_fn(
        mir,
        fn_name,
        &[TypeId::I64, TypeId::I64, TypeId::I64, TypeId::I64],
        TypeId::I64,
    )?;
    Ok(CompiledQuaternaryI64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

/// Compiles a `fn(x: f64) -> f64` (IEEE-754 binary64, zero fast-math) directly to native code.
pub fn compile_unary_f64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledUnaryF64, CraneliftError> {
    let (module, code_ptr, compile_us) =
        compile_target_fn(mir, fn_name, &[TypeId::F64], TypeId::F64)?;
    Ok(CompiledUnaryF64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

struct Lowerer<'a, 'b> {
    builder: &'a mut FunctionBuilder<'b>,
    vars: HashMap<SymbolId, Variable>,
    var_types: HashMap<SymbolId, Type>,
    inout_ptrs: HashMap<SymbolId, (Value, Type)>,
    next_var: u32,
    out_ptr: Value,
    ptr_type: Type,
    callees: HashMap<FnId, (FuncRef, TypeId)>,
    overflow_bb: Block,
    div_zero_bb: Block,
    loop_stack: Vec<(Block, Block)>,
    terminated: bool,
}

impl<'a, 'b> Lowerer<'a, 'b> {
    fn declare_var(&mut self, sym: SymbolId, ty: TypeId) -> Result<Variable, CraneliftError> {
        let cty = clif_type(ty)?;
        let v = Variable::from_u32(self.next_var);
        self.next_var += 1;
        self.builder.declare_var(v, cty);
        self.vars.insert(sym, v);
        self.var_types.insert(sym, cty);
        Ok(v)
    }

    fn declare_tmp_i64(&mut self) -> Variable {
        let v = Variable::from_u32(self.next_var);
        self.next_var += 1;
        self.builder.declare_var(v, types::I64);
        v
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
                if let Some(&(ptr, _)) = self.inout_ptrs.get(symbol) {
                    self.builder.ins().store(MemFlags::new(), val, ptr, 0);
                } else {
                    let var = *self.vars.get(symbol).ok_or_else(|| {
                        CraneliftError::Backend("variable no declarada en lowering".to_string())
                    })?;
                    self.builder.def_var(var, val);
                }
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
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                let header_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(header_bb, &[]);
                self.builder.switch_to_block(header_bb);
                for inv in invariants {
                    let iv = self.lower_expr(inv)?;
                    let inv_ok_bb = self.builder.create_block();
                    self.builder
                        .ins()
                        .brif(iv, inv_ok_bb, &[], self.overflow_bb, &[]);
                    self.builder.switch_to_block(inv_ok_bb);
                    self.builder.seal_block(inv_ok_bb);
                }
                let c = self.lower_expr(cond)?;
                self.builder.ins().brif(c, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let dec_before = if let Some(dec) = decreases {
                    let vb = self.lower_expr(dec)?;
                    let ge0 = self
                        .builder
                        .ins()
                        .icmp_imm(IntCC::SignedGreaterThanOrEqual, vb, 0);
                    let run_bb = self.builder.create_block();
                    self.builder
                        .ins()
                        .brif(ge0, run_bb, &[], self.overflow_bb, &[]);
                    self.builder.switch_to_block(run_bb);
                    self.builder.seal_block(run_bb);
                    Some(vb)
                } else {
                    None
                };

                let latch_bb = if decreases.is_some() {
                    Some(self.builder.create_block())
                } else {
                    None
                };
                let cont_target = latch_bb.unwrap_or(header_bb);

                self.terminated = false;
                self.loop_stack.push((cont_target, exit_bb));
                self.lower_stmts(body)?;
                self.loop_stack.pop();
                if !self.terminated {
                    self.builder.ins().jump(cont_target, &[]);
                }

                if let (Some(lbb), Some(dec), Some(vb)) = (latch_bb, decreases, dec_before) {
                    self.builder.switch_to_block(lbb);
                    self.builder.seal_block(lbb);
                    let va = self.lower_expr(dec)?;
                    let lt = self.builder.ins().icmp(IntCC::SignedLessThan, va, vb);
                    self.builder
                        .ins()
                        .brif(lt, header_bb, &[], self.overflow_bb, &[]);
                }

                self.builder.seal_block(header_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                self.terminated = false;
            }
            HirStmtKind::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let start_v = self.lower_expr(start)?;
                let end_v = self.lower_expr(end)?;
                let ivar = self.declare_var(*var, TypeId::I64)?;
                self.builder.def_var(ivar, start_v);

                let header_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let step_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(header_bb, &[]);
                self.builder.switch_to_block(header_bb);
                let cur = self.builder.use_var(ivar);
                let cc = if *inclusive {
                    IntCC::SignedLessThanOrEqual
                } else {
                    IntCC::SignedLessThan
                };
                let cond = self.builder.ins().icmp(cc, cur, end_v);
                self.builder.ins().brif(cond, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                self.terminated = false;
                self.loop_stack.push((step_bb, exit_bb));
                self.lower_stmts(body)?;
                self.loop_stack.pop();
                if !self.terminated {
                    self.builder.ins().jump(step_bb, &[]);
                }

                self.builder.switch_to_block(step_bb);
                self.builder.seal_block(step_bb);
                let cur2 = self.builder.use_var(ivar);
                if *inclusive {
                    let is_last = self.builder.ins().icmp(IntCC::Equal, cur2, end_v);
                    let inc_bb = self.builder.create_block();
                    self.builder.ins().brif(is_last, exit_bb, &[], inc_bb, &[]);
                    self.builder.switch_to_block(inc_bb);
                    self.builder.seal_block(inc_bb);
                }
                let next = self.builder.ins().iadd_imm(cur2, 1);
                self.builder.def_var(ivar, next);
                self.builder.ins().jump(header_bb, &[]);

                self.builder.seal_block(header_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                self.terminated = false;
            }
            HirStmtKind::Match { scrutinee, arms }
                if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) =>
            {
                let sc = self.lower_expr(scrutinee)?;
                let merge_bb = self.builder.create_block();
                let mut any_reached_merge = false;
                let mut hit_wildcard = false;
                for arm in arms {
                    let is_wild = matches!(arm.pattern, HirPattern::Wildcard);
                    if is_wild && arm.guard.is_none() {
                        self.terminated = false;
                        self.lower_stmts(&arm.body)?;
                        if !self.terminated {
                            self.builder.ins().jump(merge_bb, &[]);
                            any_reached_merge = true;
                        }
                        hit_wildcard = true;
                        break;
                    }
                    let arm_bb = self.builder.create_block();
                    let next_bb = self.builder.create_block();
                    match (is_wild, &arm.guard) {
                        (true, Some(g)) => {
                            let gv = self.lower_expr(g)?;
                            self.builder.ins().brif(gv, arm_bb, &[], next_bb, &[]);
                        }
                        (false, None) => {
                            let cond = self.lower_pattern_cond(sc, &arm.pattern, scrutinee.ty)?;
                            self.builder.ins().brif(cond, arm_bb, &[], next_bb, &[]);
                        }
                        (false, Some(g)) => {
                            let cond = self.lower_pattern_cond(sc, &arm.pattern, scrutinee.ty)?;
                            let guard_bb = self.builder.create_block();
                            self.builder.ins().brif(cond, guard_bb, &[], next_bb, &[]);
                            self.builder.switch_to_block(guard_bb);
                            self.builder.seal_block(guard_bb);
                            let gv = self.lower_expr(g)?;
                            self.builder.ins().brif(gv, arm_bb, &[], next_bb, &[]);
                        }
                        (true, None) => unreachable!(),
                    }

                    self.builder.switch_to_block(arm_bb);
                    self.builder.seal_block(arm_bb);
                    self.terminated = false;
                    self.lower_stmts(&arm.body)?;
                    if !self.terminated {
                        self.builder.ins().jump(merge_bb, &[]);
                        any_reached_merge = true;
                    }

                    self.builder.switch_to_block(next_bb);
                    self.builder.seal_block(next_bb);
                }
                if !hit_wildcard {
                    self.builder.ins().jump(merge_bb, &[]);
                    any_reached_merge = true;
                }
                self.builder.switch_to_block(merge_bb);
                self.builder.seal_block(merge_bb);
                self.terminated = !any_reached_merge;
            }
            HirStmtKind::Break => {
                let Some(&(_, exit_bb)) = self.loop_stack.last() else {
                    return Err(CraneliftError::UnsupportedFeature(
                        "break fuera de bucle".to_string(),
                    ));
                };
                self.builder.ins().jump(exit_bb, &[]);
                self.terminated = true;
            }
            HirStmtKind::Continue => {
                let Some(&(header_bb, _)) = self.loop_stack.last() else {
                    return Err(CraneliftError::UnsupportedFeature(
                        "continue fuera de bucle".to_string(),
                    ));
                };
                self.builder.ins().jump(header_bb, &[]);
                self.terminated = true;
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
            HirStmtKind::Return(None) => {
                let ok = self.builder.ins().iconst(types::I64, STATUS_OK);
                self.builder.ins().return_(&[ok]);
                self.terminated = true;
            }
            HirStmtKind::Expr(expr) => {
                let _ = self.lower_expr(expr)?;
            }
            HirStmtKind::Assert(cond) => {
                let cv = self.lower_expr(cond)?;
                let ok_bb = self.builder.create_block();
                self.builder
                    .ins()
                    .brif(cv, ok_bb, &[], self.overflow_bb, &[]);
                self.builder.switch_to_block(ok_bb);
                self.builder.seal_block(ok_bb);
            }
            HirStmtKind::AssertEq { left, right } => {
                let lv = self.lower_expr(left)?;
                let rv = self.lower_expr(right)?;
                let is_eq = match left.ty {
                    TypeId::F64 => self.builder.ins().fcmp(FloatCC::Equal, lv, rv),
                    TypeId::I64 | TypeId::Bool => self.builder.ins().icmp(IntCC::Equal, lv, rv),
                    other => {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "assert_eq sobre '{}' no soportado en backend Cranelift",
                            other.display_name()
                        )));
                    }
                };
                let ok_bb = self.builder.create_block();
                self.builder
                    .ins()
                    .brif(is_eq, ok_bb, &[], self.overflow_bb, &[]);
                self.builder.switch_to_block(ok_bb);
                self.builder.seal_block(ok_bb);
            }
            other => {
                return Err(CraneliftError::UnsupportedFeature(format!(
                    "sentencia {other:?} no soportada en backend Cranelift"
                )));
            }
        }
        Ok(())
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> Result<Value, CraneliftError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(self.builder.ins().iconst(types::I64, *v)),
            HirExprKind::FloatLit(bits) => Ok(self.builder.ins().f64const(f64::from_bits(*bits))),
            HirExprKind::BoolLit(b) => Ok(self.builder.ins().iconst(types::I8, i64::from(*b))),
            HirExprKind::Var(sid) => {
                if let Some(&(ptr, cty)) = self.inout_ptrs.get(sid) {
                    Ok(self.builder.ins().load(cty, MemFlags::new(), ptr, 0))
                } else {
                    let var = *self.vars.get(sid).ok_or_else(|| {
                        CraneliftError::Backend("variable no encontrada en lowering".to_string())
                    })?;
                    Ok(self.builder.use_var(var))
                }
            }
            HirExprKind::Unary { op, operand } => {
                let v = self.lower_expr(operand)?;
                match op {
                    UnaryOp::Neg => {
                        if expr.ty == TypeId::F64 {
                            Ok(self.builder.ins().fneg(v))
                        } else {
                            let zero = self.builder.ins().iconst(types::I64, 0);
                            let (res, ov) = self.builder.ins().ssub_overflow(zero, v);
                            self.branch_if_overflow(ov);
                            Ok(res)
                        }
                    }
                    UnaryOp::Not => {
                        let one = self.builder.ins().iconst(types::I8, 1);
                        Ok(self.builder.ins().bxor(v, one))
                    }
                }
            }
            HirExprKind::Binary { op, left, right } => {
                // Exact short-circuit evaluation for `&&` and `||` (preserves trap semantics!)
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    let lv = self.lower_expr(left)?;
                    let rhs_bb = self.builder.create_block();
                    let short_bb = self.builder.create_block();
                    let merge_bb = self.builder.create_block();
                    self.builder.append_block_param(merge_bb, types::I8);

                    if *op == BinaryOp::And {
                        self.builder.ins().brif(lv, rhs_bb, &[], short_bb, &[]);
                    } else {
                        self.builder.ins().brif(lv, short_bb, &[], rhs_bb, &[]);
                    }

                    self.builder.switch_to_block(short_bb);
                    self.builder.seal_block(short_bb);
                    let short_val = self
                        .builder
                        .ins()
                        .iconst(types::I8, i64::from(*op == BinaryOp::Or));
                    self.builder.ins().jump(merge_bb, &[short_val]);

                    self.builder.switch_to_block(rhs_bb);
                    self.builder.seal_block(rhs_bb);
                    let rv = self.lower_expr(right)?;
                    self.builder.ins().jump(merge_bb, &[rv]);

                    self.builder.switch_to_block(merge_bb);
                    self.builder.seal_block(merge_bb);
                    return Ok(self.builder.block_params(merge_bb)[0]);
                }

                let l = self.lower_expr(left)?;
                let r = self.lower_expr(right)?;

                if left.ty == TypeId::F64 {
                    return match op {
                        BinaryOp::Add => Ok(self.builder.ins().fadd(l, r)),
                        BinaryOp::Sub => Ok(self.builder.ins().fsub(l, r)),
                        BinaryOp::Mul => Ok(self.builder.ins().fmul(l, r)),
                        BinaryOp::Div => Ok(self.builder.ins().fdiv(l, r)),
                        BinaryOp::Eq => Ok(self.builder.ins().fcmp(FloatCC::Equal, l, r)),
                        BinaryOp::Ne => Ok(self.builder.ins().fcmp(FloatCC::NotEqual, l, r)),
                        BinaryOp::Lt => Ok(self.builder.ins().fcmp(FloatCC::LessThan, l, r)),
                        BinaryOp::Le => Ok(self.builder.ins().fcmp(FloatCC::LessThanOrEqual, l, r)),
                        BinaryOp::Gt => Ok(self.builder.ins().fcmp(FloatCC::GreaterThan, l, r)),
                        BinaryOp::Ge => {
                            Ok(self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, l, r))
                        }
                        other => Err(CraneliftError::UnsupportedFeature(format!(
                            "operador binario {other:?} no válido para f64"
                        ))),
                    };
                }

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
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                }
            }
            HirExprKind::Call { callee, args } => {
                let &(fref, ret_ty) = self.callees.get(callee).ok_or_else(|| {
                    CraneliftError::UnsupportedFeature(
                        "llamada a función no numérica no soportada en backend Cranelift"
                            .to_string(),
                    )
                })?;
                let mut call_args = Vec::with_capacity(args.len() + 1);
                let mut writebacks: Vec<(Variable, Value, Type)> = Vec::new();
                for a in args {
                    if let HirExprKind::InoutVar(sid) = a.kind {
                        if let Some(&(ptr, _)) = self.inout_ptrs.get(&sid) {
                            call_args.push(ptr);
                        } else {
                            let var = *self.vars.get(&sid).ok_or_else(|| {
                                CraneliftError::Backend(
                                    "variable inout no encontrada en lowering".to_string(),
                                )
                            })?;
                            let cty = *self.var_types.get(&sid).ok_or_else(|| {
                                CraneliftError::Backend(
                                    "tipo de variable inout no encontrado".to_string(),
                                )
                            })?;
                            let cur_val = self.builder.use_var(var);
                            let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
                                StackSlotKind::ExplicitSlot,
                                8,
                                3,
                            ));
                            let addr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                            self.builder.ins().store(MemFlags::new(), cur_val, addr, 0);
                            call_args.push(addr);
                            writebacks.push((var, addr, cty));
                        }
                    } else {
                        call_args.push(self.lower_expr(a)?);
                    }
                }
                let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    8,
                    3,
                ));
                let slot_addr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                call_args.push(slot_addr);

                let inst = self.builder.ins().call(fref, &call_args);
                let status = self.builder.inst_results(inst)[0];
                let ok_const = self.builder.ins().iconst(types::I64, STATUS_OK);
                let is_ok = self.builder.ins().icmp(IntCC::Equal, status, ok_const);
                let ok_bb = self.builder.create_block();
                let err_bb = self.builder.create_block();
                self.builder.ins().brif(is_ok, ok_bb, &[], err_bb, &[]);

                self.builder.switch_to_block(err_bb);
                self.builder.seal_block(err_bb);
                self.builder.ins().return_(&[status]);

                self.builder.switch_to_block(ok_bb);
                self.builder.seal_block(ok_bb);
                for (var, addr, cty) in writebacks {
                    let updated = self.builder.ins().load(cty, MemFlags::new(), addr, 0);
                    self.builder.def_var(var, updated);
                }
                if ret_ty == TypeId::Unit {
                    Ok(self.builder.ins().iconst(types::I64, 0))
                } else {
                    let rty = clif_type(ret_ty)?;
                    Ok(self.builder.ins().load(rty, MemFlags::new(), slot_addr, 0))
                }
            }
            HirExprKind::Builtin { op, args } => self.lower_builtin(*op, args),
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let cty = clif_type(expr.ty)?;
                let res_var = Variable::from_u32(self.next_var);
                self.next_var += 1;
                self.builder.declare_var(res_var, cty);

                let c = self.lower_expr(cond)?;
                let then_bb = self.builder.create_block();
                let else_bb = self.builder.create_block();
                let merge_bb = self.builder.create_block();
                self.builder.ins().brif(c, then_bb, &[], else_bb, &[]);

                self.builder.switch_to_block(then_bb);
                self.builder.seal_block(then_bb);
                let tv = self.lower_expr(then_expr)?;
                self.builder.def_var(res_var, tv);
                self.builder.ins().jump(merge_bb, &[]);

                self.builder.switch_to_block(else_bb);
                self.builder.seal_block(else_bb);
                let ev = self.lower_expr(else_expr)?;
                self.builder.def_var(res_var, ev);
                self.builder.ins().jump(merge_bb, &[]);

                self.builder.switch_to_block(merge_bb);
                self.builder.seal_block(merge_bb);
                Ok(self.builder.use_var(res_var))
            }
            HirExprKind::MatchExpr { scrutinee, arms }
                if matches!(scrutinee.ty, TypeId::Bool | TypeId::I64) =>
            {
                let cty = clif_type(expr.ty)?;
                let res_var = Variable::from_u32(self.next_var);
                self.next_var += 1;
                self.builder.declare_var(res_var, cty);

                let sc = self.lower_expr(scrutinee)?;
                let merge_bb = self.builder.create_block();
                let mut hit_wildcard = false;
                for arm in arms {
                    let is_wild = matches!(arm.pattern, HirPattern::Wildcard);
                    if is_wild && arm.guard.is_none() {
                        let av = self.lower_expr(&arm.body)?;
                        self.builder.def_var(res_var, av);
                        self.builder.ins().jump(merge_bb, &[]);
                        hit_wildcard = true;
                        break;
                    }
                    let arm_bb = self.builder.create_block();
                    let next_bb = self.builder.create_block();
                    match (is_wild, &arm.guard) {
                        (true, Some(g)) => {
                            let gv = self.lower_expr(g)?;
                            self.builder.ins().brif(gv, arm_bb, &[], next_bb, &[]);
                        }
                        (false, None) => {
                            let cond = self.lower_pattern_cond(sc, &arm.pattern, scrutinee.ty)?;
                            self.builder.ins().brif(cond, arm_bb, &[], next_bb, &[]);
                        }
                        (false, Some(g)) => {
                            let cond = self.lower_pattern_cond(sc, &arm.pattern, scrutinee.ty)?;
                            let guard_bb = self.builder.create_block();
                            self.builder.ins().brif(cond, guard_bb, &[], next_bb, &[]);
                            self.builder.switch_to_block(guard_bb);
                            self.builder.seal_block(guard_bb);
                            let gv = self.lower_expr(g)?;
                            self.builder.ins().brif(gv, arm_bb, &[], next_bb, &[]);
                        }
                        (true, None) => unreachable!(),
                    }

                    self.builder.switch_to_block(arm_bb);
                    self.builder.seal_block(arm_bb);
                    let av = self.lower_expr(&arm.body)?;
                    self.builder.def_var(res_var, av);
                    self.builder.ins().jump(merge_bb, &[]);

                    self.builder.switch_to_block(next_bb);
                    self.builder.seal_block(next_bb);
                }
                if !hit_wildcard {
                    self.builder.ins().jump(self.overflow_bb, &[]);
                }
                self.builder.switch_to_block(merge_bb);
                self.builder.seal_block(merge_bb);
                Ok(self.builder.use_var(res_var))
            }
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "expresión {other:?} no soportada en backend Cranelift"
            ))),
        }
    }

    #[inline(never)]
    fn lower_builtin(&mut self, op: BuiltinOp, args: &[HirExpr]) -> Result<Value, CraneliftError> {
        match op {
            BuiltinOp::Abs => {
                let a = self.lower_expr(&args[0])?;
                if args[0].ty == TypeId::F64 {
                    Ok(self.builder.ins().fabs(a))
                } else {
                    let min_v = self.builder.ins().iconst(types::I64, i64::MIN);
                    let is_min = self.builder.ins().icmp(IntCC::Equal, a, min_v);
                    self.branch_if_overflow(is_min);
                    Ok(self.builder.ins().iabs(a))
                }
            }
            BuiltinOp::Sqrt => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().sqrt(a))
            }
            BuiltinOp::Floor => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().floor(a))
            }
            BuiltinOp::Ceil => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().ceil(a))
            }
            BuiltinOp::Trunc => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().trunc(a))
            }
            BuiltinOp::Round => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().nearest(a))
            }
            BuiltinOp::CopysignF64 => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().fcopysign(a, b))
            }
            BuiltinOp::IsNanF64 => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().fcmp(FloatCC::Unordered, a, a))
            }
            BuiltinOp::IsFiniteF64 => {
                let a = self.lower_expr(&args[0])?;
                let diff = self.builder.ins().fsub(a, a);
                let zero = self.builder.ins().f64const(0.0);
                Ok(self.builder.ins().fcmp(FloatCC::Equal, diff, zero))
            }
            BuiltinOp::I64ToF64 => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().fcvt_from_sint(types::F64, a))
            }
            BuiltinOp::F64ToI64 => {
                let a = self.lower_expr(&args[0])?;
                let lo = self.builder.ins().f64const(-9_223_372_036_854_775_808.0);
                let hi = self.builder.ins().f64const(9_223_372_036_854_775_808.0);
                let ge_lo = self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, a, lo);
                let lt_hi = self.builder.ins().fcmp(FloatCC::LessThan, a, hi);
                let in_range = self.builder.ins().band(ge_lo, lt_hi);
                let one = self.builder.ins().iconst(types::I8, 1);
                let bad = self.builder.ins().bxor(in_range, one);
                self.branch_if_overflow(bad);
                Ok(self.builder.ins().fcvt_to_sint_sat(types::I64, a))
            }
            BuiltinOp::Min => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                if args[0].ty == TypeId::F64 {
                    Ok(self.builder.ins().fmin(a, b))
                } else {
                    Ok(self.builder.ins().smin(a, b))
                }
            }
            BuiltinOp::Max => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                if args[0].ty == TypeId::F64 {
                    Ok(self.builder.ins().fmax(a, b))
                } else {
                    Ok(self.builder.ins().smax(a, b))
                }
            }
            BuiltinOp::Clamp => {
                let x = self.lower_expr(&args[0])?;
                let lo = self.lower_expr(&args[1])?;
                let hi = self.lower_expr(&args[2])?;
                if args[0].ty == TypeId::F64 {
                    let ok = self.builder.ins().fcmp(FloatCC::LessThanOrEqual, lo, hi);
                    let one = self.builder.ins().iconst(types::I8, 1);
                    let bad = self.builder.ins().bxor(ok, one);
                    self.branch_if_overflow(bad);
                    let lt_lo = self.builder.ins().fcmp(FloatCC::LessThan, x, lo);
                    let v1 = self.builder.ins().select(lt_lo, lo, x);
                    let gt_hi = self.builder.ins().fcmp(FloatCC::GreaterThan, v1, hi);
                    Ok(self.builder.ins().select(gt_hi, hi, v1))
                } else {
                    let bad = self.builder.ins().icmp(IntCC::SignedGreaterThan, lo, hi);
                    self.branch_if_overflow(bad);
                    let v1 = self.builder.ins().smax(x, lo);
                    Ok(self.builder.ins().smin(v1, hi))
                }
            }
            BuiltinOp::BitAnd => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().band(a, b))
            }
            BuiltinOp::BitOr => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().bor(a, b))
            }
            BuiltinOp::BitXor => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().bxor(a, b))
            }
            BuiltinOp::BitNot => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().bnot(a))
            }
            BuiltinOp::CountOnes => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().popcnt(a))
            }
            BuiltinOp::LeadingZeros => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().clz(a))
            }
            BuiltinOp::TrailingZeros => {
                let a = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().ctz(a))
            }
            BuiltinOp::LeadingOnes => {
                let a = self.lower_expr(&args[0])?;
                let inv = self.builder.ins().bnot(a);
                Ok(self.builder.ins().clz(inv))
            }
            BuiltinOp::TrailingOnes => {
                let a = self.lower_expr(&args[0])?;
                let inv = self.builder.ins().bnot(a);
                Ok(self.builder.ins().ctz(inv))
            }
            BuiltinOp::NextMultipleOf => {
                let a = self.lower_expr(&args[0])?;
                let m = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let a_neg = self.builder.ins().icmp(IntCC::SignedLessThan, a, zero);
                let m_nonpos = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, m, zero);
                let bad = self.builder.ins().bor(a_neg, m_nonpos);
                self.branch_if_overflow(bad);
                let rem = self.builder.ins().srem(a, m);
                let rem_zero = self.builder.ins().icmp(IntCC::Equal, rem, zero);
                let rem_nz = self.builder.ins().icmp(IntCC::NotEqual, rem, zero);
                let diff = self.builder.ins().isub(m, rem);
                let (added, ov) = self.builder.ins().sadd_overflow(a, diff);
                let ov_needed = self.builder.ins().band(ov, rem_nz);
                self.branch_if_overflow(ov_needed);
                Ok(self.builder.ins().select(rem_zero, a, added))
            }
            BuiltinOp::DivCeil | BuiltinOp::DivFloor => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let imin = self.builder.ins().iconst(types::I64, i64::MIN);
                let neg1 = self.builder.ins().iconst(types::I64, -1);
                let b_zero = self.builder.ins().icmp(IntCC::Equal, b, zero);
                let a_min = self.builder.ins().icmp(IntCC::Equal, a, imin);
                let b_neg1 = self.builder.ins().icmp(IntCC::Equal, b, neg1);
                let ov = self.builder.ins().band(a_min, b_neg1);
                let bad = self.builder.ins().bor(b_zero, ov);
                self.branch_if_overflow(bad);
                let q = self.builder.ins().sdiv(a, b);
                let r = self.builder.ins().srem(a, b);
                let r_nz = self.builder.ins().icmp(IntCC::NotEqual, r, zero);
                let rx = self.builder.ins().bxor(r, b);
                let sign_match = if op == BuiltinOp::DivCeil {
                    self.builder
                        .ins()
                        .icmp(IntCC::SignedGreaterThanOrEqual, rx, zero)
                } else {
                    self.builder.ins().icmp(IntCC::SignedLessThan, rx, zero)
                };
                let adjust = self.builder.ins().band(r_nz, sign_match);
                let one = self.builder.ins().iconst(types::I64, 1);
                let adj_q = if op == BuiltinOp::DivCeil {
                    self.builder.ins().iadd(q, one)
                } else {
                    self.builder.ins().isub(q, one)
                };
                Ok(self.builder.ins().select(adjust, adj_q, q))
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
                let a = self.lower_expr(&args[0])?;
                let s = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let sixty_three = self.builder.ins().iconst(types::I64, 63);
                let too_low = self.builder.ins().icmp(IntCC::SignedLessThan, s, zero);
                let too_high = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThan, s, sixty_three);
                let bad = self.builder.ins().bor(too_low, too_high);
                self.branch_if_overflow(bad);
                match op {
                    BuiltinOp::Shl => Ok(self.builder.ins().ishl(a, s)),
                    BuiltinOp::Shr => Ok(self.builder.ins().ushr(a, s)),
                    BuiltinOp::Sar => Ok(self.builder.ins().sshr(a, s)),
                    BuiltinOp::BitGet => {
                        let shifted = self.builder.ins().ushr(a, s);
                        Ok(self.builder.ins().band_imm(shifted, 1))
                    }
                    BuiltinOp::BitSet => {
                        let one = self.builder.ins().iconst(types::I64, 1);
                        let mask = self.builder.ins().ishl(one, s);
                        Ok(self.builder.ins().bor(a, mask))
                    }
                    BuiltinOp::BitClear => {
                        let one = self.builder.ins().iconst(types::I64, 1);
                        let mask = self.builder.ins().ishl(one, s);
                        let inv = self.builder.ins().bnot(mask);
                        Ok(self.builder.ins().band(a, inv))
                    }
                    BuiltinOp::BitToggle => {
                        let one = self.builder.ins().iconst(types::I64, 1);
                        let mask = self.builder.ins().ishl(one, s);
                        Ok(self.builder.ins().bxor(a, mask))
                    }
                    BuiltinOp::RotateLeft => Ok(self.builder.ins().rotl(a, s)),
                    _ => Ok(self.builder.ins().rotr(a, s)),
                }
            }
            BuiltinOp::BitMask => {
                let n = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let too_low = self.builder.ins().icmp(IntCC::SignedLessThan, n, zero);
                let too_high = self.builder.ins().icmp(IntCC::SignedGreaterThan, n, c64);
                let bad = self.builder.ins().bor(too_low, too_high);
                self.branch_if_overflow(bad);
                let is_64 = self.builder.ins().icmp(IntCC::Equal, n, c64);
                let one = self.builder.ins().iconst(types::I64, 1);
                let shifted = self.builder.ins().ishl(one, n);
                let mask = self.builder.ins().iadd_imm(shifted, -1);
                let all_ones = self.builder.ins().iconst(types::I64, -1);
                Ok(self.builder.ins().select(is_64, all_ones, mask))
            }
            BuiltinOp::BitExtract => {
                let x = self.lower_expr(&args[0])?;
                let off = self.lower_expr(&args[1])?;
                let len = self.lower_expr(&args[2])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let off_lo = self.builder.ins().icmp(IntCC::SignedLessThan, off, zero);
                let off_hi = self.builder.ins().icmp(IntCC::SignedGreaterThan, off, c64);
                let len_lo = self.builder.ins().icmp(IntCC::SignedLessThan, len, zero);
                let len_hi = self.builder.ins().icmp(IntCC::SignedGreaterThan, len, c64);
                let b1 = self.builder.ins().bor(off_lo, off_hi);
                let b2 = self.builder.ins().bor(len_lo, len_hi);
                let bad_rng = self.builder.ins().bor(b1, b2);
                self.branch_if_overflow(bad_rng);
                let sum = self.builder.ins().iadd(off, len);
                let bad_sum = self.builder.ins().icmp(IntCC::SignedGreaterThan, sum, c64);
                self.branch_if_overflow(bad_sum);
                let is_zero = self.builder.ins().icmp(IntCC::Equal, len, zero);
                let is_64 = self.builder.ins().icmp(IntCC::Equal, len, c64);
                let shifted = self.builder.ins().ushr(x, off);
                let one = self.builder.ins().iconst(types::I64, 1);
                let mask_sh = self.builder.ins().ishl(one, len);
                let mask = self.builder.ins().iadd_imm(mask_sh, -1);
                let normal = self.builder.ins().band(shifted, mask);
                let r1 = self.builder.ins().select(is_64, x, normal);
                Ok(self.builder.ins().select(is_zero, zero, r1))
            }
            BuiltinOp::SaturatingAdd => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let (sum, ov) = self.builder.ins().sadd_overflow(a, b);
                let a_neg = self.builder.ins().icmp_imm(IntCC::SignedLessThan, a, 0);
                let imin = self.builder.ins().iconst(types::I64, i64::MIN);
                let imax = self.builder.ins().iconst(types::I64, i64::MAX);
                let sat = self.builder.ins().select(a_neg, imin, imax);
                Ok(self.builder.ins().select(ov, sat, sum))
            }
            BuiltinOp::SaturatingSub => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let (diff, ov) = self.builder.ins().ssub_overflow(a, b);
                let a_neg = self.builder.ins().icmp_imm(IntCC::SignedLessThan, a, 0);
                let imin = self.builder.ins().iconst(types::I64, i64::MIN);
                let imax = self.builder.ins().iconst(types::I64, i64::MAX);
                let sat = self.builder.ins().select(a_neg, imin, imax);
                Ok(self.builder.ins().select(ov, sat, diff))
            }
            BuiltinOp::SaturatingMul => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let (prod, ov) = self.builder.ins().smul_overflow(a, b);
                let sign_xor = self.builder.ins().bxor(a, b);
                let neg = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedLessThan, sign_xor, 0);
                let imin = self.builder.ins().iconst(types::I64, i64::MIN);
                let imax = self.builder.ins().iconst(types::I64, i64::MAX);
                let sat = self.builder.ins().select(neg, imin, imax);
                Ok(self.builder.ins().select(ov, sat, prod))
            }
            BuiltinOp::WrappingAdd => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().iadd(a, b))
            }
            BuiltinOp::WrappingSub => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().isub(a, b))
            }
            BuiltinOp::WrappingMul => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                Ok(self.builder.ins().imul(a, b))
            }
            BuiltinOp::Signum => {
                let a = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let is_pos = self.builder.ins().icmp(IntCC::SignedGreaterThan, a, zero);
                let is_neg = self.builder.ins().icmp(IntCC::SignedLessThan, a, zero);
                let pos_i = self.builder.ins().uextend(types::I64, is_pos);
                let neg_i = self.builder.ins().uextend(types::I64, is_neg);
                Ok(self.builder.ins().isub(pos_i, neg_i))
            }
            BuiltinOp::IsPowerOfTwo => {
                let x = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let is_pos = self.builder.ins().icmp(IntCC::SignedGreaterThan, x, zero);
                let xm1 = self.builder.ins().iadd_imm(x, -1);
                let masked = self.builder.ins().band(x, xm1);
                let is_zero = self.builder.ins().icmp(IntCC::Equal, masked, zero);
                Ok(self.builder.ins().band(is_pos, is_zero))
            }
            BuiltinOp::Ilog2 => {
                let x = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let non_pos = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, x, zero);
                self.branch_if_overflow(non_pos);
                let clz = self.builder.ins().clz(x);
                let c63 = self.builder.ins().iconst(types::I64, 63);
                Ok(self.builder.ins().isub(c63, clz))
            }
            BuiltinOp::NextPowerOfTwo => {
                let x = self.lower_expr(&args[0])?;
                let max_p2 = self.builder.ins().iconst(types::I64, 1i64 << 62);
                let too_big = self.builder.ins().icmp(IntCC::SignedGreaterThan, x, max_p2);
                self.branch_if_overflow(too_big);
                let one = self.builder.ins().iconst(types::I64, 1);
                let le_one = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, x, one);
                let xm1 = self.builder.ins().iadd_imm(x, -1);
                let clz = self.builder.ins().clz(xm1);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let shift = self.builder.ins().isub(c64, clz);
                let p2 = self.builder.ins().ishl(one, shift);
                Ok(self.builder.ins().select(le_one, one, p2))
            }
            BuiltinOp::AbsDiff => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let hi = self.builder.ins().smax(a, b);
                let lo = self.builder.ins().smin(a, b);
                let (res, ov) = self.builder.ins().ssub_overflow(hi, lo);
                self.branch_if_overflow(ov);
                Ok(res)
            }
            BuiltinOp::SwapBytes => {
                let x = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().bswap(x))
            }
            BuiltinOp::ReverseBits => {
                let x = self.lower_expr(&args[0])?;
                Ok(self.builder.ins().bitrev(x))
            }
            BuiltinOp::Isqrt => {
                let x = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let is_neg = self.builder.ins().icmp(IntCC::SignedLessThan, x, zero);
                self.branch_if_overflow(is_neg);

                let max_r = self.builder.ins().iconst(types::I64, 3_037_000_499);
                let init_hi = self.builder.ins().smin(x, max_r);

                let lo_var = self.declare_tmp_i64();
                let hi_var = self.declare_tmp_i64();
                let ans_var = self.declare_tmp_i64();
                self.builder.def_var(lo_var, zero);
                self.builder.def_var(hi_var, init_hi);
                self.builder.def_var(ans_var, zero);

                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let le_bb = self.builder.create_block();
                let gt_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let lo_cur = self.builder.use_var(lo_var);
                let hi_cur = self.builder.use_var(hi_var);
                let cond = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, lo_cur, hi_cur);
                self.builder.ins().brif(cond, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                let sum = self.builder.ins().iadd(lo_cur, hi_cur);
                let mid = self.builder.ins().ushr_imm(sum, 1);
                let sq = self.builder.ins().imul(mid, mid);
                let ok = self.builder.ins().icmp(IntCC::SignedLessThanOrEqual, sq, x);
                self.builder.ins().brif(ok, le_bb, &[], gt_bb, &[]);

                self.builder.switch_to_block(le_bb);
                self.builder.def_var(ans_var, mid);
                let next_lo = self.builder.ins().iadd_imm(mid, 1);
                self.builder.def_var(lo_var, next_lo);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.switch_to_block(gt_bb);
                let next_hi = self.builder.ins().iadd_imm(mid, -1);
                self.builder.def_var(hi_var, next_hi);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(body_bb);
                self.builder.seal_block(le_bb);
                self.builder.seal_block(gt_bb);
                self.builder.seal_block(hdr_bb);
                self.builder.seal_block(exit_bb);
                self.builder.switch_to_block(exit_bb);
                Ok(self.builder.use_var(ans_var))
            }
            BuiltinOp::SaturatingAbs => {
                let x = self.lower_expr(&args[0])?;
                let min_v = self.builder.ins().iconst(types::I64, i64::MIN);
                let max_v = self.builder.ins().iconst(types::I64, i64::MAX);
                let is_min = self.builder.ins().icmp(IntCC::Equal, x, min_v);
                let abs_x = self.builder.ins().iabs(x);
                Ok(self.builder.ins().select(is_min, max_v, abs_x))
            }
            BuiltinOp::SaturatingNeg => {
                let x = self.lower_expr(&args[0])?;
                let min_v = self.builder.ins().iconst(types::I64, i64::MIN);
                let max_v = self.builder.ins().iconst(types::I64, i64::MAX);
                let is_min = self.builder.ins().icmp(IntCC::Equal, x, min_v);
                let neg_x = self.builder.ins().ineg(x);
                Ok(self.builder.ins().select(is_min, max_v, neg_x))
            }
            BuiltinOp::Midpoint => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let both = self.builder.ins().band(a, b);
                let diff = self.builder.ins().bxor(a, b);
                let half = self.builder.ins().sshr_imm(diff, 1);
                Ok(self.builder.ins().iadd(both, half))
            }
            BuiltinOp::DivEuclid | BuiltinOp::RemEuclid => {
                let l = self.lower_expr(&args[0])?;
                let r = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let is_zero = self.builder.ins().icmp(IntCC::Equal, r, zero);
                let non_zero_bb = self.builder.create_block();
                self.builder
                    .ins()
                    .brif(is_zero, self.div_zero_bb, &[], non_zero_bb, &[]);
                self.builder.switch_to_block(non_zero_bb);
                self.builder.seal_block(non_zero_bb);

                let min_v = self.builder.ins().iconst(types::I64, i64::MIN);
                let neg_one = self.builder.ins().iconst(types::I64, -1);
                let is_min = self.builder.ins().icmp(IntCC::Equal, l, min_v);
                let is_neg1 = self.builder.ins().icmp(IntCC::Equal, r, neg_one);
                let is_min_ov = self.builder.ins().band(is_min, is_neg1);
                self.branch_if_overflow(is_min_ov);

                let q = self.builder.ins().sdiv(l, r);
                let rem = self.builder.ins().srem(l, r);
                let r_neg = self.builder.ins().icmp(IntCC::SignedLessThan, rem, zero);
                let b_pos = self.builder.ins().icmp(IntCC::SignedGreaterThan, r, zero);
                if op == BuiltinOp::DivEuclid {
                    let q_minus = self.builder.ins().iadd_imm(q, -1);
                    let q_plus = self.builder.ins().iadd_imm(q, 1);
                    let q_adj = self.builder.ins().select(b_pos, q_minus, q_plus);
                    Ok(self.builder.ins().select(r_neg, q_adj, q))
                } else {
                    let r_plus = self.builder.ins().iadd(rem, r);
                    let r_minus = self.builder.ins().isub(rem, r);
                    let r_adj = self.builder.ins().select(b_pos, r_plus, r_minus);
                    Ok(self.builder.ins().select(r_neg, r_adj, rem))
                }
            }
            BuiltinOp::PowI64 => {
                let base_v = self.lower_expr(&args[0])?;
                let exp_v = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let neg_exp = self.builder.ins().icmp(IntCC::SignedLessThan, exp_v, zero);
                self.branch_if_overflow(neg_exp);

                let acc_var = self.declare_tmp_i64();
                let b_var = self.declare_tmp_i64();
                let e_var = self.declare_tmp_i64();
                let one = self.builder.ins().iconst(types::I64, 1);
                self.builder.def_var(acc_var, one);
                self.builder.def_var(b_var, base_v);
                self.builder.def_var(e_var, exp_v);

                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let mul_acc_bb = self.builder.create_block();
                let shift_bb = self.builder.create_block();
                let sq_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let e_cur = self.builder.use_var(e_var);
                let e_pos = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, e_cur, 0);
                self.builder.ins().brif(e_pos, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let e_b = self.builder.use_var(e_var);
                let odd = self.builder.ins().band_imm(e_b, 1);
                let is_odd = self.builder.ins().icmp_imm(IntCC::NotEqual, odd, 0);
                self.builder
                    .ins()
                    .brif(is_odd, mul_acc_bb, &[], shift_bb, &[]);

                self.builder.switch_to_block(mul_acc_bb);
                self.builder.seal_block(mul_acc_bb);
                let cur_acc = self.builder.use_var(acc_var);
                let cur_b = self.builder.use_var(b_var);
                let (new_acc, ov1) = self.builder.ins().smul_overflow(cur_acc, cur_b);
                self.branch_if_overflow(ov1);
                self.builder.def_var(acc_var, new_acc);
                self.builder.ins().jump(shift_bb, &[]);

                self.builder.switch_to_block(shift_bb);
                self.builder.seal_block(shift_bb);
                let e_s = self.builder.use_var(e_var);
                let next_e = self.builder.ins().sshr_imm(e_s, 1);
                self.builder.def_var(e_var, next_e);
                let still_pos = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, next_e, 0);
                self.builder.ins().brif(still_pos, sq_bb, &[], hdr_bb, &[]);

                self.builder.switch_to_block(sq_bb);
                self.builder.seal_block(sq_bb);
                let cur_b2 = self.builder.use_var(b_var);
                let (new_b, ov2) = self.builder.ins().smul_overflow(cur_b2, cur_b2);
                self.branch_if_overflow(ov2);
                self.builder.def_var(b_var, new_b);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(hdr_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                Ok(self.builder.use_var(acc_var))
            }
            BuiltinOp::SaturatingPow => {
                let base_v = self.lower_expr(&args[0])?;
                let exp_v = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let neg_exp = self.builder.ins().icmp(IntCC::SignedLessThan, exp_v, zero);
                self.branch_if_overflow(neg_exp);

                let acc_var = self.declare_tmp_i64();
                let b_var = self.declare_tmp_i64();
                let e_var = self.declare_tmp_i64();
                let one = self.builder.ins().iconst(types::I64, 1);
                self.builder.def_var(acc_var, one);
                self.builder.def_var(b_var, base_v);
                self.builder.def_var(e_var, exp_v);

                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let mul_acc_bb = self.builder.create_block();
                let shift_bb = self.builder.create_block();
                let sq_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let e_cur = self.builder.use_var(e_var);
                let e_pos = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, e_cur, 0);
                self.builder.ins().brif(e_pos, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let e_b = self.builder.use_var(e_var);
                let odd = self.builder.ins().band_imm(e_b, 1);
                let is_odd = self.builder.ins().icmp_imm(IntCC::NotEqual, odd, 0);
                self.builder
                    .ins()
                    .brif(is_odd, mul_acc_bb, &[], shift_bb, &[]);

                self.builder.switch_to_block(mul_acc_bb);
                self.builder.seal_block(mul_acc_bb);
                let cur_acc = self.builder.use_var(acc_var);
                let cur_b = self.builder.use_var(b_var);
                let (prod1, ov1) = self.builder.ins().smul_overflow(cur_acc, cur_b);
                let sx1 = self.builder.ins().bxor(cur_acc, cur_b);
                let neg1 = self.builder.ins().icmp_imm(IntCC::SignedLessThan, sx1, 0);
                let imin1 = self.builder.ins().iconst(types::I64, i64::MIN);
                let imax1 = self.builder.ins().iconst(types::I64, i64::MAX);
                let sat1 = self.builder.ins().select(neg1, imin1, imax1);
                let new_acc = self.builder.ins().select(ov1, sat1, prod1);
                self.builder.def_var(acc_var, new_acc);
                self.builder.ins().jump(shift_bb, &[]);

                self.builder.switch_to_block(shift_bb);
                self.builder.seal_block(shift_bb);
                let e_s = self.builder.use_var(e_var);
                let next_e = self.builder.ins().sshr_imm(e_s, 1);
                self.builder.def_var(e_var, next_e);
                let still_pos = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, next_e, 0);
                self.builder.ins().brif(still_pos, sq_bb, &[], hdr_bb, &[]);

                self.builder.switch_to_block(sq_bb);
                self.builder.seal_block(sq_bb);
                let cur_b2 = self.builder.use_var(b_var);
                let (prod2, ov2) = self.builder.ins().smul_overflow(cur_b2, cur_b2);
                let imax2 = self.builder.ins().iconst(types::I64, i64::MAX);
                let new_b = self.builder.ins().select(ov2, imax2, prod2);
                self.builder.def_var(b_var, new_b);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(hdr_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                Ok(self.builder.use_var(acc_var))
            }
            BuiltinOp::BitReplace => {
                let x = self.lower_expr(&args[0])?;
                let off = self.lower_expr(&args[1])?;
                let w = self.lower_expr(&args[2])?;
                let val = self.lower_expr(&args[3])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let off_lo = self.builder.ins().icmp(IntCC::SignedLessThan, off, zero);
                let off_hi = self.builder.ins().icmp(IntCC::SignedGreaterThan, off, c64);
                let w_lo = self.builder.ins().icmp(IntCC::SignedLessThan, w, zero);
                let w_hi = self.builder.ins().icmp(IntCC::SignedGreaterThan, w, c64);
                let b1 = self.builder.ins().bor(off_lo, off_hi);
                let b2 = self.builder.ins().bor(w_lo, w_hi);
                let bad_rng = self.builder.ins().bor(b1, b2);
                self.branch_if_overflow(bad_rng);
                let sum = self.builder.ins().iadd(off, w);
                let bad_sum = self.builder.ins().icmp(IntCC::SignedGreaterThan, sum, c64);
                self.branch_if_overflow(bad_sum);
                let is_zero = self.builder.ins().icmp(IntCC::Equal, w, zero);
                let is_64 = self.builder.ins().icmp(IntCC::Equal, w, c64);
                let one = self.builder.ins().iconst(types::I64, 1);
                let m_sh = self.builder.ins().ishl(one, w);
                let mask = self.builder.ins().iadd_imm(m_sh, -1);
                let shifted_mask = self.builder.ins().ishl(mask, off);
                let inv_mask = self.builder.ins().bnot(shifted_mask);
                let cleared = self.builder.ins().band(x, inv_mask);
                let val_masked = self.builder.ins().band(val, mask);
                let inserted = self.builder.ins().ishl(val_masked, off);
                let normal = self.builder.ins().bor(cleared, inserted);
                let r1 = self.builder.ins().select(is_64, val, normal);
                Ok(self.builder.ins().select(is_zero, x, r1))
            }
            BuiltinOp::WrappingPow => {
                let base_v = self.lower_expr(&args[0])?;
                let exp_v = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let neg_exp = self.builder.ins().icmp(IntCC::SignedLessThan, exp_v, zero);
                self.branch_if_overflow(neg_exp);

                let acc_var = self.declare_tmp_i64();
                let b_var = self.declare_tmp_i64();
                let e_var = self.declare_tmp_i64();
                let one = self.builder.ins().iconst(types::I64, 1);
                self.builder.def_var(acc_var, one);
                self.builder.def_var(b_var, base_v);
                self.builder.def_var(e_var, exp_v);

                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let mul_acc_bb = self.builder.create_block();
                let shift_bb = self.builder.create_block();
                let sq_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let e_cur = self.builder.use_var(e_var);
                let e_pos = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, e_cur, 0);
                self.builder.ins().brif(e_pos, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let e_b = self.builder.use_var(e_var);
                let odd = self.builder.ins().band_imm(e_b, 1);
                let is_odd = self.builder.ins().icmp_imm(IntCC::NotEqual, odd, 0);
                self.builder
                    .ins()
                    .brif(is_odd, mul_acc_bb, &[], shift_bb, &[]);

                self.builder.switch_to_block(mul_acc_bb);
                self.builder.seal_block(mul_acc_bb);
                let cur_acc = self.builder.use_var(acc_var);
                let cur_b = self.builder.use_var(b_var);
                let new_acc = self.builder.ins().imul(cur_acc, cur_b);
                self.builder.def_var(acc_var, new_acc);
                self.builder.ins().jump(shift_bb, &[]);

                self.builder.switch_to_block(shift_bb);
                self.builder.seal_block(shift_bb);
                let e_s = self.builder.use_var(e_var);
                let next_e = self.builder.ins().sshr_imm(e_s, 1);
                self.builder.def_var(e_var, next_e);
                let still_pos = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, next_e, 0);
                self.builder.ins().brif(still_pos, sq_bb, &[], hdr_bb, &[]);

                self.builder.switch_to_block(sq_bb);
                self.builder.seal_block(sq_bb);
                let cur_b2 = self.builder.use_var(b_var);
                let new_b = self.builder.ins().imul(cur_b2, cur_b2);
                self.builder.def_var(b_var, new_b);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(hdr_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                Ok(self.builder.use_var(acc_var))
            }
            BuiltinOp::SignExtend => {
                let x = self.lower_expr(&args[0])?;
                let bits = self.lower_expr(&args[1])?;
                let c1 = self.builder.ins().iconst(types::I64, 1);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let lo = self.builder.ins().icmp(IntCC::SignedLessThan, bits, c1);
                let hi = self.builder.ins().icmp(IntCC::SignedGreaterThan, bits, c64);
                let bad = self.builder.ins().bor(lo, hi);
                self.branch_if_overflow(bad);
                let sh = self.builder.ins().isub(c64, bits);
                let t = self.builder.ins().ishl(x, sh);
                Ok(self.builder.ins().sshr(t, sh))
            }
            BuiltinOp::ZeroExtend => {
                let x = self.lower_expr(&args[0])?;
                let bits = self.lower_expr(&args[1])?;
                let c1 = self.builder.ins().iconst(types::I64, 1);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let lo = self.builder.ins().icmp(IntCC::SignedLessThan, bits, c1);
                let hi = self.builder.ins().icmp(IntCC::SignedGreaterThan, bits, c64);
                let bad = self.builder.ins().bor(lo, hi);
                self.branch_if_overflow(bad);
                let sh = self.builder.ins().isub(c64, bits);
                let t = self.builder.ins().ishl(x, sh);
                Ok(self.builder.ins().ushr(t, sh))
            }
            BuiltinOp::GcdI64 => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let a_neg = self.builder.ins().icmp(IntCC::SignedLessThan, a, zero);
                let neg_a = self.builder.ins().isub(zero, a);
                let u_init = self.builder.ins().select(a_neg, neg_a, a);
                let b_neg = self.builder.ins().icmp(IntCC::SignedLessThan, b, zero);
                let neg_b = self.builder.ins().isub(zero, b);
                let v_init = self.builder.ins().select(b_neg, neg_b, b);

                let u_var = self.declare_tmp_i64();
                let v_var = self.declare_tmp_i64();
                self.builder.def_var(u_var, u_init);
                self.builder.def_var(v_var, v_init);

                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let v_cur = self.builder.use_var(v_var);
                let v_nz = self.builder.ins().icmp_imm(IntCC::NotEqual, v_cur, 0);
                self.builder.ins().brif(v_nz, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let u_b = self.builder.use_var(u_var);
                let v_b = self.builder.use_var(v_var);
                let rem = self.builder.ins().urem(u_b, v_b);
                self.builder.def_var(u_var, v_b);
                self.builder.def_var(v_var, rem);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(hdr_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                let res = self.builder.use_var(u_var);
                let ovf = self.builder.ins().icmp_imm(IntCC::SignedLessThan, res, 0);
                self.branch_if_overflow(ovf);
                Ok(res)
            }
            BuiltinOp::LcmI64 => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let a_zero = self.builder.ins().icmp(IntCC::Equal, a, zero);
                let b_zero = self.builder.ins().icmp(IntCC::Equal, b, zero);
                let either_zero = self.builder.ins().bor(a_zero, b_zero);

                let nz_bb = self.builder.create_block();
                let zero_bb = self.builder.create_block();
                let done_bb = self.builder.create_block();
                self.builder.append_block_param(done_bb, types::I64);

                self.builder
                    .ins()
                    .brif(either_zero, zero_bb, &[], nz_bb, &[]);

                self.builder.switch_to_block(zero_bb);
                self.builder.seal_block(zero_bb);
                self.builder.ins().jump(done_bb, &[zero]);

                self.builder.switch_to_block(nz_bb);
                self.builder.seal_block(nz_bb);
                let a_neg = self.builder.ins().icmp(IntCC::SignedLessThan, a, zero);
                let neg_a = self.builder.ins().isub(zero, a);
                let u_orig = self.builder.ins().select(a_neg, neg_a, a);
                let b_neg = self.builder.ins().icmp(IntCC::SignedLessThan, b, zero);
                let neg_b = self.builder.ins().isub(zero, b);
                let v_orig = self.builder.ins().select(b_neg, neg_b, b);

                let u_var = self.declare_tmp_i64();
                let v_var = self.declare_tmp_i64();
                self.builder.def_var(u_var, u_orig);
                self.builder.def_var(v_var, v_orig);

                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let v_cur = self.builder.use_var(v_var);
                let v_nz = self.builder.ins().icmp_imm(IntCC::NotEqual, v_cur, 0);
                self.builder.ins().brif(v_nz, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let u_b = self.builder.use_var(u_var);
                let v_b = self.builder.use_var(v_var);
                let rem = self.builder.ins().urem(u_b, v_b);
                self.builder.def_var(u_var, v_b);
                self.builder.def_var(v_var, rem);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(hdr_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                let g = self.builder.use_var(u_var);
                let q = self.builder.ins().udiv(u_orig, g);
                let max_i64 = self.builder.ins().iconst(types::I64, i64::MAX);
                let limit = self.builder.ins().udiv(max_i64, v_orig);
                let ovf = self
                    .builder
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThan, q, limit);
                self.branch_if_overflow(ovf);
                let prod = self.builder.ins().imul(q, v_orig);
                self.builder.ins().jump(done_bb, &[prod]);

                self.builder.switch_to_block(done_bb);
                self.builder.seal_block(done_bb);
                Ok(self.builder.block_params(done_bb)[0])
            }
            BuiltinOp::IsMultipleOf => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let neg1 = self.builder.ins().iconst(types::I64, -1);
                let b_zero = self.builder.ins().icmp(IntCC::Equal, b, zero);

                let z_bb = self.builder.create_block();
                let nz_bb = self.builder.create_block();
                let neg1_bb = self.builder.create_block();
                let rem_bb = self.builder.create_block();
                let done_bb = self.builder.create_block();
                self.builder.append_block_param(done_bb, types::I8);

                self.builder.ins().brif(b_zero, z_bb, &[], nz_bb, &[]);

                self.builder.switch_to_block(z_bb);
                self.builder.seal_block(z_bb);
                let a_zero = self.builder.ins().icmp(IntCC::Equal, a, zero);
                self.builder.ins().jump(done_bb, &[a_zero]);

                self.builder.switch_to_block(nz_bb);
                self.builder.seal_block(nz_bb);
                let b_neg1 = self.builder.ins().icmp(IntCC::Equal, b, neg1);
                self.builder.ins().brif(b_neg1, neg1_bb, &[], rem_bb, &[]);

                self.builder.switch_to_block(neg1_bb);
                self.builder.seal_block(neg1_bb);
                let t = self.builder.ins().iconst(types::I8, 1);
                self.builder.ins().jump(done_bb, &[t]);

                self.builder.switch_to_block(rem_bb);
                self.builder.seal_block(rem_bb);
                let rem = self.builder.ins().srem(a, b);
                let rem_zero = self.builder.ins().icmp(IntCC::Equal, rem, zero);
                self.builder.ins().jump(done_bb, &[rem_zero]);

                self.builder.switch_to_block(done_bb);
                self.builder.seal_block(done_bb);
                Ok(self.builder.block_params(done_bb)[0])
            }
            BuiltinOp::Ilog10 => {
                let x = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let non_pos = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, x, zero);
                self.branch_if_overflow(non_pos);

                let n_var = self.declare_tmp_i64();
                let k_var = self.declare_tmp_i64();
                self.builder.def_var(n_var, x);
                self.builder.def_var(k_var, zero);

                let ten = self.builder.ins().iconst(types::I64, 10);
                let hdr_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(hdr_bb, &[]);
                self.builder.switch_to_block(hdr_bb);
                let n_cur = self.builder.use_var(n_var);
                let ge10 = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, n_cur, ten);
                self.builder.ins().brif(ge10, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let n_b = self.builder.use_var(n_var);
                let next_n = self.builder.ins().sdiv(n_b, ten);
                self.builder.def_var(n_var, next_n);
                let k_b = self.builder.use_var(k_var);
                let next_k = self.builder.ins().iadd_imm(k_b, 1);
                self.builder.def_var(k_var, next_k);
                self.builder.ins().jump(hdr_bb, &[]);

                self.builder.seal_block(hdr_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                Ok(self.builder.use_var(k_var))
            }
            BuiltinOp::Ilog2Ceil => {
                let x = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let non_pos = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, x, zero);
                self.branch_if_overflow(non_pos);
                let one = self.builder.ins().iconst(types::I64, 1);
                let is_one = self.builder.ins().icmp(IntCC::Equal, x, one);
                let xm1 = self.builder.ins().iadd_imm(x, -1);
                let clz = self.builder.ins().clz(xm1);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let res = self.builder.ins().isub(c64, clz);
                Ok(self.builder.ins().select(is_one, zero, res))
            }
            BuiltinOp::MidpointCeil => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let either = self.builder.ins().bor(a, b);
                let diff = self.builder.ins().bxor(a, b);
                let half = self.builder.ins().sshr_imm(diff, 1);
                Ok(self.builder.ins().isub(either, half))
            }
            BuiltinOp::BitParity => {
                let x = self.lower_expr(&args[0])?;
                let cnt = self.builder.ins().popcnt(x);
                Ok(self.builder.ins().band_imm(cnt, 1))
            }
            BuiltinOp::BitExtractSigned => {
                let x = self.lower_expr(&args[0])?;
                let start = self.lower_expr(&args[1])?;
                let width = self.lower_expr(&args[2])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let c1 = self.builder.ins().iconst(types::I64, 1);
                let c63 = self.builder.ins().iconst(types::I64, 63);
                let c64 = self.builder.ins().iconst(types::I64, 64);
                let s_lo = self.builder.ins().icmp(IntCC::SignedLessThan, start, zero);
                let s_hi = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThan, start, c63);
                let w_lo = self.builder.ins().icmp(IntCC::SignedLessThan, width, c1);
                let w_hi = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThan, width, c64);
                let b1 = self.builder.ins().bor(s_lo, s_hi);
                let b2 = self.builder.ins().bor(w_lo, w_hi);
                let bad_rng = self.builder.ins().bor(b1, b2);
                self.branch_if_overflow(bad_rng);
                let sum = self.builder.ins().iadd(start, width);
                let bad_sum = self.builder.ins().icmp(IntCC::SignedGreaterThan, sum, c64);
                self.branch_if_overflow(bad_sum);
                let lsh = self.builder.ins().isub(c64, sum);
                let rsh = self.builder.ins().isub(c64, width);
                let shifted = self.builder.ins().ishl(x, lsh);
                Ok(self.builder.ins().sshr(shifted, rsh))
            }
            BuiltinOp::IsPow2OrZero => {
                let x = self.lower_expr(&args[0])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let is_non_neg = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, x, zero);
                let xm1 = self.builder.ins().iadd_imm(x, -1);
                let masked = self.builder.ins().band(x, xm1);
                let is_zero = self.builder.ins().icmp(IntCC::Equal, masked, zero);
                Ok(self.builder.ins().band(is_non_neg, is_zero))
            }
            BuiltinOp::CheckedMulAdd => {
                let a = self.lower_expr(&args[0])?;
                let b = self.lower_expr(&args[1])?;
                let c = self.lower_expr(&args[2])?;
                let (prod, ov_mul) = self.builder.ins().smul_overflow(a, b);
                self.branch_if_overflow(ov_mul);
                let (res, ov_add) = self.builder.ins().sadd_overflow(prod, c);
                self.branch_if_overflow(ov_add);
                Ok(res)
            }
            BuiltinOp::AlignUpPow2 => {
                let x = self.lower_expr(&args[0])?;
                let align = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let mask = self.builder.ins().iadd_imm(align, -1);
                let neg_x = self.builder.ins().icmp(IntCC::SignedLessThan, x, zero);
                let bad_align = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, align, zero);
                let masked = self.builder.ins().band(align, mask);
                let not_pow2 = self.builder.ins().icmp(IntCC::NotEqual, masked, zero);
                let b1 = self.builder.ins().bor(neg_x, bad_align);
                let bad = self.builder.ins().bor(b1, not_pow2);
                self.branch_if_overflow(bad);
                let (sum, ov_add) = self.builder.ins().sadd_overflow(x, mask);
                self.branch_if_overflow(ov_add);
                let inv_mask = self.builder.ins().bnot(mask);
                Ok(self.builder.ins().band(sum, inv_mask))
            }
            BuiltinOp::AlignDownPow2 => {
                let x = self.lower_expr(&args[0])?;
                let align = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let mask = self.builder.ins().iadd_imm(align, -1);
                let neg_x = self.builder.ins().icmp(IntCC::SignedLessThan, x, zero);
                let bad_align = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, align, zero);
                let masked = self.builder.ins().band(align, mask);
                let not_pow2 = self.builder.ins().icmp(IntCC::NotEqual, masked, zero);
                let b1 = self.builder.ins().bor(neg_x, bad_align);
                let bad = self.builder.ins().bor(b1, not_pow2);
                self.branch_if_overflow(bad);
                let inv_mask = self.builder.ins().bnot(mask);
                Ok(self.builder.ins().band(x, inv_mask))
            }
            BuiltinOp::IsAlignedPow2 => {
                let x = self.lower_expr(&args[0])?;
                let align = self.lower_expr(&args[1])?;
                let zero = self.builder.ins().iconst(types::I64, 0);
                let mask = self.builder.ins().iadd_imm(align, -1);
                let bad_align = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, align, zero);
                let masked = self.builder.ins().band(align, mask);
                let not_pow2 = self.builder.ins().icmp(IntCC::NotEqual, masked, zero);
                let bad = self.builder.ins().bor(bad_align, not_pow2);
                self.branch_if_overflow(bad);
                let rem = self.builder.ins().band(x, mask);
                Ok(self.builder.ins().icmp(IntCC::Equal, rem, zero))
            }
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "builtin {other:?} no soportado en backend Cranelift"
            ))),
        }
    }

    fn lower_pattern_cond(
        &mut self,
        sc: Value,
        pat: &HirPattern,
        sc_ty: TypeId,
    ) -> Result<Value, CraneliftError> {
        match pat {
            HirPattern::Bool(true) if sc_ty == TypeId::Bool => Ok(sc),
            HirPattern::Bool(false) if sc_ty == TypeId::Bool => {
                let one = self.builder.ins().iconst(types::I8, 1);
                Ok(self.builder.ins().bxor(sc, one))
            }
            HirPattern::Int(k) if sc_ty == TypeId::I64 => {
                let kval = self.builder.ins().iconst(types::I64, *k);
                Ok(self.builder.ins().icmp(IntCC::Equal, sc, kval))
            }
            HirPattern::IntRange(lo, hi) if sc_ty == TypeId::I64 => {
                let lov = self.builder.ins().iconst(types::I64, *lo);
                let hiv = self.builder.ins().iconst(types::I64, *hi);
                let ge = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, sc, lov);
                let le = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, sc, hiv);
                Ok(self.builder.ins().band(ge, le))
            }
            HirPattern::Or(alts) => {
                let mut acc = self.builder.ins().iconst(types::I8, 0);
                for alt in alts {
                    let c = self.lower_pattern_cond(sc, alt, sc_ty)?;
                    acc = self.builder.ins().bor(acc, c);
                }
                Ok(acc)
            }
            HirPattern::Wildcard => Ok(self.builder.ins().iconst(types::I8, 1)),
            _ => Err(CraneliftError::UnsupportedFeature(
                "patrón de match no soportado en Cranelift".to_string(),
            )),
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

    #[test]
    fn cranelift_compiles_recursion_helper_calls_short_circuit_and_f64() {
        // 1. Recursive Fibonacci + helper function + short-circuit safety (`false && (1/0 == 0)`)
        let src = r#"
fn add_pair(a: i64, b: i64) -> i64 {
    return a + b;
}
fn fib(n: i64) -> i64 {
    if n <= 1 || (false && (1 / 0 == 0)) {
        return n;
    }
    return add_pair(fib(n - 1), fib(n - 2));
}
print(fib(12));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let expected: i64 = evaluate(&mir).expect("eval")[0].parse().expect("i64");
        let fib_native = compile_unary_i64_fn(&mir, "fib").expect("compile fib");
        assert_eq!(fib_native.call(12).expect("fib(12)"), expected);
        assert_eq!(expected, 144);

        let add_native = compile_binary_i64_fn(&mir, "add_pair").expect("compile add_pair");
        assert_eq!(add_native.call(19, 23).expect("add"), 42);
        assert_eq!(
            add_native.call(i64::MAX, 1),
            Err(CraneliftError::RuntimeOverflow)
        );

        // 2. IEEE-754 f64 polynomial & comparison in native machine code
        let fsrc = r#"
fn poly(x: f64) -> f64 {
    let mut y = x * x + 2.5 * x - 1.25;
    if y < 0.0 {
        y = -y;
    }
    return y / 2.0;
}
print(poly(3.0));
print(poly(0.0));
"#;
        let fmir =
            lower_and_check(&analyze(&parse(fsrc).expect("parse")).expect("sema")).expect("mir");
        let fout = evaluate(&fmir).expect("feval");
        let poly_native = compile_unary_f64_fn(&fmir, "poly").expect("compile poly");
        assert_eq!(poly_native.call(3.0).expect("poly(3)").to_string(), fout[0]);
        assert_eq!(poly_native.call(0.0).expect("poly(0)").to_string(), fout[1]);
        assert_eq!(
            poly_native.call(3.0).expect("poly(3)").to_bits(),
            7.625_f64.to_bits()
        );
        assert_eq!(
            poly_native.call(0.0).expect("poly(0)").to_bits(),
            0.625_f64.to_bits()
        );
    }

    #[test]
    fn emits_valid_native_aot_object_file_without_rustc() {
        let src = r#"
fn add_pair(a: i64, b: i64) -> i64 {
    return a + b;
}
fn scale_f64(x: f64) -> f64 {
    return x * 2.5 + 1.0;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let obj = emit_object_bytes(&mir, "nexary_math_aot").expect("emit native object");
        assert!(
            obj.bytes.len() > 64,
            "object file must contain machine code"
        );
        assert_eq!(obj.exported_symbols, vec!["nex_add_pair", "nex_scale_f64"]);
        assert!(!obj.target_triple.is_empty());

        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        assert_eq!(
            &obj.bytes[0..2],
            &[0x64, 0x86],
            "expected x86_64 COFF magic"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(&obj.bytes[0..4], b"\x7FELF", "expected ELF object magic");

        // Parse the raw emitted binary using `object::File` to verify real executable sections & symbol table
        use object::{Object, ObjectSection, ObjectSymbol, SectionKind};
        let parsed = object::File::parse(obj.bytes.as_slice()).expect("valid COFF/ELF/Mach-O");
        let text_bytes: u64 = parsed
            .sections()
            .filter(|s| s.kind() == SectionKind::Text)
            .map(|s| s.size())
            .sum();
        assert!(text_bytes > 16, "expected real native .text instructions");
        let exported_names: Vec<String> = parsed
            .symbols()
            .filter(|s| s.is_definition() && s.is_global())
            .filter_map(|s| s.name().ok().map(|n| n.trim_start_matches('_').to_string()))
            .collect();
        assert!(
            exported_names.iter().any(|n| n == "nex_add_pair"),
            "missing nex_add_pair in symbol table: {exported_names:?}"
        );
        assert!(
            exported_names.iter().any(|n| n == "nex_scale_f64"),
            "missing nex_scale_f64 in symbol table: {exported_names:?}"
        );
    }

    #[test]
    fn cranelift_compiles_inout_mutators_break_continue_and_4_arg_functions() {
        let src = r#"
fn add_in_place(inout target: i64, delta: i64) {
    target = target + delta;
}

fn nested_bump(inout acc: i64, step: i64) {
    add_in_place(inout acc, step);
    add_in_place(inout acc, abs(step));
}

fn compute_4(a: i64, b: i64, c: i64, d: i64) -> i64 {
    let mut acc = min(a, b);
    let mut i = 0;
    while i < 10 {
        i = i + 1;
        if i % 2 != 0 {
            continue;
        }
        if i > 6 {
            break;
        }
        nested_bump(inout acc, c);
    }
    return max(acc, d);
}

print(compute_4(10, 4, -3, 2));
print(compute_4(10, 4, 5, 2));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");
        let exp0: i64 = mir_out[0].parse().expect("i64");
        let exp1: i64 = mir_out[1].parse().expect("i64");

        let compiled = compile_quaternary_i64_fn(&mir, "compute_4").expect("compile 4-arg");
        assert_eq!(compiled.call(10, 4, -3, 2).expect("call 0"), exp0);
        assert_eq!(compiled.call(10, 4, 5, 2).expect("call 1"), exp1);
        assert_eq!(exp0, 4);
        assert_eq!(exp1, 34);
        assert_eq!(
            compiled.call(i64::MAX, i64::MAX, 1, 0),
            Err(CraneliftError::RuntimeOverflow)
        );

        let obj = emit_object_bytes(&mir, "nexary_inout_aot").expect("emit obj with inout");
        assert!(obj.exported_symbols.contains(&"nex_compute_4".to_string()));
        assert!(obj
            .exported_symbols
            .contains(&"nex_add_in_place".to_string()));
    }

    #[test]
    fn cranelift_compiles_ieee754_f64_math_builtins_jit_and_aot() {
        let src = r#"
fn math_kernel(x: f64) -> f64 {
    let a = abs_f64(x);
    return sqrt(a * a + 9.0) + floor(x) + ceil(x) + trunc(x) + round(x);
}
print(math_kernel(4.0));
print(math_kernel(-2.5));
print(math_kernel(3.5));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");
        let compiled = compile_unary_f64_fn(&mir, "math_kernel").expect("compile math_kernel");
        for (idx, &inp) in [4.0_f64, -2.5, 3.5].iter().enumerate() {
            let native_val = compiled.call(inp).expect("native f64 call");
            assert_eq!(native_val.to_string(), mir_out[idx]);
        }
        // Check IEEE-754 ties-to-even explicitly:
        // x = -2.5: abs=2.5, sqrt(6.25+9)=sqrt(15.25), floor=-3.0, ceil=-2.0, trunc=-2.0, round=-2.0
        let expected_neg25 = 15.25_f64.sqrt() + (-3.0) + (-2.0) + (-2.0) + (-2.0);
        assert_eq!(
            compiled.call(-2.5).expect("neg25").to_bits(),
            expected_neg25.to_bits()
        );
        // x = 4.0: sqrt(25)=5 + 4 + 4 + 4 + 4 = 21.0
        assert_eq!(
            compiled.call(4.0).expect("4.0").to_bits(),
            21.0_f64.to_bits()
        );

        let obj = emit_object_bytes(&mir, "nexary_f64_math_aot").expect("emit f64 math obj");
        assert!(obj
            .exported_symbols
            .contains(&"nex_math_kernel".to_string()));
    }

    #[test]
    fn cranelift_compiles_for_range_with_continue_break_and_numeric_casts() {
        let src = r#"
fn sum_odd_range(n: i64) -> i64 {
    let mut total = 0;
    for i in 0..n {
        if i % 2 == 0 {
            continue;
        }
        if i >= 15 {
            break;
        }
        total += i;
    }
    return total;
}

fn round_trip_cast(x: i64) -> i64 {
    let f = i64_to_f64(x) * 1.5;
    return f64_to_i64(f);
}

fn bad_cast(x: f64) -> i64 {
    return f64_to_i64(x);
}
print(sum_odd_range(20));
print(round_trip_cast(10));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");

        let sum_fn = compile_unary_i64_fn(&mir, "sum_odd_range").expect("compile sum_odd_range");
        assert_eq!(
            sum_fn.call(20).expect("sum_odd_range(20)").to_string(),
            mir_out[0]
        );
        assert_eq!(sum_fn.call(20).expect("val"), 49); // 1+3+5+7+9+11+13 = 49
        assert_eq!(sum_fn.call(0).expect("empty range"), 0);
        assert_eq!(sum_fn.call(-5).expect("neg range"), 0);

        let cast_fn =
            compile_unary_i64_fn(&mir, "round_trip_cast").expect("compile round_trip_cast");
        assert_eq!(cast_fn.call(10).expect("cast(10)").to_string(), mir_out[1]);
        assert_eq!(cast_fn.call(10).expect("val"), 15);
        assert_eq!(cast_fn.call(-7).expect("neg"), -10);

        // NaN / Inf / out-of-range f64_to_i64 traps cleanly as RuntimeOverflow!
        let bad_fn = compile_target_fn(&mir, "bad_cast", &[TypeId::F64], TypeId::I64)
            .expect("compile bad_cast");
        let func: unsafe extern "C" fn(f64, *mut i64) -> i64 =
            unsafe { std::mem::transmute(bad_fn.1) };
        let mut out_v = 0i64;
        assert_eq!(
            decode_status(unsafe { func(f64::NAN, &mut out_v) }, out_v),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            decode_status(unsafe { func(f64::INFINITY, &mut out_v) }, out_v),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            decode_status(unsafe { func(1.0e20, &mut out_v) }, out_v),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            decode_status(unsafe { func(-42.9, &mut out_v) }, out_v),
            Ok(-42)
        );
    }

    #[test]
    fn cranelift_compiles_inclusive_range_bit_not_and_checked_pow() {
        let src = r#"
fn sum_inclusive(n: i64) -> i64 {
    let mut s = 0;
    for i in 1..=n {
        if i == 3 {
            continue;
        }
        s += i;
    }
    return s;
}

fn max_bound_tick(hi: i64) -> i64 {
    let mut c = 0;
    for i in hi..=hi {
        c += 1;
    }
    return c;
}

fn mask_inv(x: i64) -> i64 {
    return bit_not(x);
}

fn pow_checked(base: i64, exp: i64) -> i64 {
    return pow_i64(base, exp);
}
print(sum_inclusive(5));
print(mask_inv(0));
print(pow_checked(2, 10));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");

        let sum_fn = compile_unary_i64_fn(&mir, "sum_inclusive").expect("compile sum_inclusive");
        assert_eq!(sum_fn.call(5).expect("sum(5)").to_string(), mir_out[0]);
        assert_eq!(sum_fn.call(5).expect("val"), 12); // 1+2+4+5
        assert_eq!(sum_fn.call(0).expect("empty"), 0);

        // Inclusive range ending at i64::MAX must NOT overflow!
        let max_fn = compile_unary_i64_fn(&mir, "max_bound_tick").expect("compile max_bound_tick");
        assert_eq!(max_fn.call(i64::MAX).expect("i64::MAX..=i64::MAX"), 1);

        let inv_fn = compile_unary_i64_fn(&mir, "mask_inv").expect("compile mask_inv");
        assert_eq!(inv_fn.call(0).expect("bit_not(0)").to_string(), mir_out[1]);
        assert_eq!(inv_fn.call(0).expect("bit_not(0)"), -1);
        assert_eq!(inv_fn.call(-1).expect("bit_not(-1)"), 0);
        assert_eq!(inv_fn.call(42).expect("bit_not(42)"), !42);

        let pow_fn = compile_binary_i64_fn(&mir, "pow_checked").expect("compile pow_checked");
        assert_eq!(pow_fn.call(2, 10).expect("2^10").to_string(), mir_out[2]);
        assert_eq!(pow_fn.call(0, 0).expect("0^0"), 1);
        assert_eq!(pow_fn.call(2, 62).expect("2^62"), 1i64 << 62);
        assert_eq!(pow_fn.call(-2, 63).expect("(-2)^63"), i64::MIN);
        assert_eq!(pow_fn.call(2, 63), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(pow_fn.call(3, -1), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_compiles_if_expr_short_circuit_and_clamp() {
        let src = r#"
fn safe_div_or(a: i64, b: i64) -> i64 {
    return if b != 0 { a / b } else { -1 };
}

fn clamp_i64_demo(x: i64, lo: i64, hi: i64) -> i64 {
    return clamp(x, lo, hi);
}

fn classify_f64(x: f64) -> f64 {
    return clamp(if x < 0.0 { -x } else { x * 2.0 }, 1.0, 10.0);
}
print(safe_div_or(42, 0));
print(safe_div_or(42, 6));
print(clamp_i64_demo(150, 0, 100));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");

        let div_fn = compile_binary_i64_fn(&mir, "safe_div_or").expect("compile safe_div_or");
        assert_eq!(div_fn.call(42, 0).expect("div0").to_string(), mir_out[0]);
        assert_eq!(div_fn.call(42, 0).expect("div0"), -1);
        assert_eq!(div_fn.call(42, 6).expect("div6").to_string(), mir_out[1]);
        assert_eq!(div_fn.call(42, 6).expect("div6"), 7);

        let clamp_fn =
            compile_ternary_i64_fn(&mir, "clamp_i64_demo").expect("compile clamp_i64_demo");
        assert_eq!(
            clamp_fn.call(150, 0, 100).expect("clamp").to_string(),
            mir_out[2]
        );
        assert_eq!(clamp_fn.call(-5, 0, 100).expect("lo"), 0);
        assert_eq!(clamp_fn.call(50, 0, 100).expect("mid"), 50);
        assert_eq!(
            clamp_fn.call(50, 100, 0),
            Err(CraneliftError::RuntimeOverflow)
        );

        let cf = compile_target_fn(&mir, "classify_f64", &[TypeId::F64], TypeId::F64)
            .expect("compile classify_f64");
        let f: unsafe extern "C" fn(f64, *mut f64) -> i64 = unsafe { std::mem::transmute(cf.1) };
        let mut out_v = 0.0f64;
        assert_eq!(unsafe { f(-0.5, &mut out_v) }, 0);
        assert_eq!(out_v, 1.0);
        assert_eq!(unsafe { f(-3.5, &mut out_v) }, 0);
        assert_eq!(out_v, 3.5);
        assert_eq!(unsafe { f(8.0, &mut out_v) }, 0);
        assert_eq!(out_v, 10.0);
    }

    #[test]
    fn cranelift_compiles_match_expr_and_hardware_bit_counts() {
        let src = r#"
fn bit_metrics(x: i64) -> i64 {
    return count_ones(x) * 10000 + leading_zeros(x) * 100 + trailing_zeros(x);
}

fn bool_match_score(flag: bool, x: i64) -> i64 {
    return match flag {
        true => x * 3,
        false => x + 7,
    };
}
print(bit_metrics(0));
print(bit_metrics(-1));
print(bit_metrics(8));
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let mir_out = evaluate(&mir).expect("mir eval");

        let bm = compile_unary_i64_fn(&mir, "bit_metrics").expect("compile bit_metrics");
        assert_eq!(bm.call(0).expect("0").to_string(), mir_out[0]);
        assert_eq!(bm.call(-1).expect("-1").to_string(), mir_out[1]);
        assert_eq!(bm.call(8).expect("8").to_string(), mir_out[2]);
        for &v in &[0i64, 1, -1, 8, 255, i64::MIN, i64::MAX, 0x0F0F_F0F0] {
            let expected = (v.count_ones() as i64) * 10000
                + (v.leading_zeros() as i64) * 100
                + (v.trailing_zeros() as i64);
            assert_eq!(bm.call(v).expect("call"), expected, "mismatch for {v}");
        }

        let bmatch = compile_target_fn(
            &mir,
            "bool_match_score",
            &[TypeId::Bool, TypeId::I64],
            TypeId::I64,
        )
        .expect("compile bool_match_score");
        let f: unsafe extern "C" fn(i8, i64, *mut i64) -> i64 =
            unsafe { std::mem::transmute(bmatch.1) };
        let mut out_v = 0i64;
        assert_eq!(
            decode_status(unsafe { f(1, 10, &mut out_v) }, out_v),
            Ok(30)
        );
        assert_eq!(
            decode_status(unsafe { f(0, 10, &mut out_v) }, out_v),
            Ok(17)
        );
    }

    #[test]
    fn cranelift_compiles_i64_match_and_bit_rotations() {
        let src = r#"
fn http_bucket(code: i64) -> i64 {
    return match code {
        -1 => 999,
        200 => 1,
        404 => 2,
        500 => 3,
        _ => 0,
    };
}

fn stmt_dispatch(code: i64) -> i64 {
    let mut out = 0;
    match code {
        0 => { out = 10; }
        -5 => { out = 50; }
        _ => { out = code * 2; }
    }
    return out;
}

fn rot_roundtrip(x: i64, n: i64) -> i64 {
    let l = rotate_left(x, n);
    return rotate_right(l, n);
}

fn rot_left_val(x: i64, n: i64) -> i64 {
    return rotate_left(x, n);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let hb = compile_unary_i64_fn(&mir, "http_bucket").expect("http_bucket");
        assert_eq!(hb.call(-1), Ok(999));
        assert_eq!(hb.call(200), Ok(1));
        assert_eq!(hb.call(404), Ok(2));
        assert_eq!(hb.call(500), Ok(3));
        assert_eq!(hb.call(301), Ok(0));

        let sd = compile_unary_i64_fn(&mir, "stmt_dispatch").expect("stmt_dispatch");
        assert_eq!(sd.call(0), Ok(10));
        assert_eq!(sd.call(-5), Ok(50));
        assert_eq!(sd.call(7), Ok(14));

        let rr = compile_binary_i64_fn(&mir, "rot_roundtrip").expect("rot_roundtrip");
        let rl = compile_binary_i64_fn(&mir, "rot_left_val").expect("rot_left_val");
        for &v in &[0i64, 1, -1, i64::MIN, i64::MAX, 0x0123_4567_89AB_CDEF] {
            for &n in &[0i64, 1, 7, 13, 32, 63] {
                assert_eq!(rr.call(v, n), Ok(v));
                assert_eq!(rl.call(v, n), Ok((v as u64).rotate_left(n as u32) as i64));
            }
        }
        assert_eq!(rl.call(1, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(rl.call(1, 64), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_compiles_match_ranges_or_patterns_and_saturating_math() {
        let src = r#"
fn http_class(code: i64) -> i64 {
    return match code {
        -10..=-1 => -1,
        200..=299 | 304 => 2,
        400 | 401 | 403..=404 => 4,
        500..=599 => 5,
        _ => 0,
    };
}

fn sat_add(a: i64, b: i64) -> i64 { return saturating_add(a, b); }
fn sat_sub(a: i64, b: i64) -> i64 { return saturating_sub(a, b); }
fn sat_mul(a: i64, b: i64) -> i64 { return saturating_mul(a, b); }
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let hc = compile_unary_i64_fn(&mir, "http_class").expect("http_class");
        assert_eq!(hc.call(-5), Ok(-1));
        assert_eq!(hc.call(204), Ok(2));
        assert_eq!(hc.call(304), Ok(2));
        assert_eq!(hc.call(403), Ok(4));
        assert_eq!(hc.call(503), Ok(5));
        assert_eq!(hc.call(302), Ok(0));

        let sa = compile_binary_i64_fn(&mir, "sat_add").expect("sat_add");
        let ss = compile_binary_i64_fn(&mir, "sat_sub").expect("sat_sub");
        let sm = compile_binary_i64_fn(&mir, "sat_mul").expect("sat_mul");
        let edges = [
            i64::MIN,
            i64::MIN + 1,
            -100,
            -2,
            -1,
            0,
            1,
            2,
            100,
            i64::MAX - 1,
            i64::MAX,
        ];
        for &a in &edges {
            for &b in &edges {
                assert_eq!(sa.call(a, b), Ok(a.saturating_add(b)), "add({a},{b})");
                assert_eq!(ss.call(a, b), Ok(a.saturating_sub(b)), "sub({a},{b})");
                assert_eq!(sm.call(a, b), Ok(a.saturating_mul(b)), "mul({a},{b})");
            }
        }
    }

    #[test]
    fn cranelift_compiles_match_guards_and_wrapping_math() {
        let src = r#"
fn guarded_route(x: i64, flag: i64) -> i64 {
    let tag = match x {
        1..=100 if 100 / x >= 10 => 10,
        1..=100 if x % 2 == 0 => 20,
        _ if flag > 0 => 30,
        _ => 0,
    };
    let mut bonus = 0;
    match flag > 0 {
        true if x > 50 => { bonus = 5; }
        true => { bonus = 2; }
        false => { bonus = 1; }
    }
    return tag + bonus;
}

fn wrap_add(a: i64, b: i64) -> i64 { return wrapping_add(a, b); }
fn wrap_sub(a: i64, b: i64) -> i64 { return wrapping_sub(a, b); }
fn wrap_mul(a: i64, b: i64) -> i64 { return wrapping_mul(a, b); }
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let gr = compile_binary_i64_fn(&mir, "guarded_route").expect("guarded_route");
        // x=0: skips 1..=100 lazily (no div-by-zero!), flag=1 -> 30 + 2 = 32
        assert_eq!(gr.call(0, 1), Ok(32));
        // x=5: 100/5=20>=10 -> 10 + 1 = 11
        assert_eq!(gr.call(5, 0), Ok(11));
        // x=60: 100/60=1<10, 60%2==0 -> 20, flag=1 && x>50 -> +5 = 25
        assert_eq!(gr.call(60, 1), Ok(25));
        // x=61: skips both 1..=100 guards, flag=0 -> 0 + 1 = 1
        assert_eq!(gr.call(61, 0), Ok(1));

        let wa = compile_binary_i64_fn(&mir, "wrap_add").expect("wrap_add");
        let ws = compile_binary_i64_fn(&mir, "wrap_sub").expect("wrap_sub");
        let wm = compile_binary_i64_fn(&mir, "wrap_mul").expect("wrap_mul");
        let edges = [
            i64::MIN,
            i64::MIN + 1,
            -17,
            -1,
            0,
            1,
            17,
            i64::MAX - 1,
            i64::MAX,
        ];
        for &a in &edges {
            for &b in &edges {
                assert_eq!(wa.call(a, b), Ok(a.wrapping_add(b)));
                assert_eq!(ws.call(a, b), Ok(a.wrapping_sub(b)));
                assert_eq!(wm.call(a, b), Ok(a.wrapping_mul(b)));
            }
        }
    }

    #[test]
    fn cranelift_compiles_f64_copysign_nan_and_finite() {
        let src = r#"
fn neg_mag(x: f64) -> f64 {
    return copysign_f64(x, -1.0);
}

fn pos_mag(x: f64) -> f64 {
    return copysign_f64(x, 2.0);
}

fn classify_f64(x: f64) -> f64 {
    if is_nan_f64(x) {
        return -1.0;
    }
    if is_finite_f64(x) {
        return 1.0;
    }
    return 0.0;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let nm = compile_unary_f64_fn(&mir, "neg_mag").expect("neg_mag");
        let pm = compile_unary_f64_fn(&mir, "pos_mag").expect("pos_mag");
        assert_eq!(nm.call(3.5).expect("neg").to_bits(), (-3.5f64).to_bits());
        assert_eq!(pm.call(-3.5).expect("pos").to_bits(), (3.5f64).to_bits());
        assert_eq!(nm.call(0.0).expect("nz").to_bits(), (-0.0f64).to_bits());
        assert_eq!(pm.call(-0.0).expect("pz").to_bits(), (0.0f64).to_bits());

        let clf = compile_unary_f64_fn(&mir, "classify_f64").expect("classify_f64");
        assert_eq!(clf.call(42.25), Ok(1.0));
        assert_eq!(clf.call(-0.0), Ok(1.0));
        assert_eq!(clf.call(f64::INFINITY), Ok(0.0));
        assert_eq!(clf.call(f64::NEG_INFINITY), Ok(0.0));
        assert_eq!(clf.call(f64::NAN), Ok(-1.0));
    }

    #[test]
    fn cranelift_compiles_module_consts_and_radix_literals() {
        let src = r#"
const BASE_MASK: i64 = 0x00FF;
const STEP_BITS: i64 = 0b0010_0100;
const PERMS: i64 = 0o755;
const SCALE: i64 = 1_000 + BASE_MASK;

fn mask_and_scale(x: i64) -> i64 {
    let masked = bit_and(x, BASE_MASK);
    return match masked {
        0x00..=0x0F => masked + STEP_BITS,
        _ => masked + PERMS + SCALE,
    };
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let f = compile_unary_i64_fn(&mir, "mask_and_scale").expect("mask_and_scale");
        assert_eq!(f.call(0xAB05), Ok(5 + 36));
        assert_eq!(f.call(0xAB20), Ok(0x20 + 0o755 + 1255));
    }

    #[test]
    fn cranelift_compiles_signum_midpoint_and_euclid_ops() {
        let src = r#"
fn test_signum(x: i64) -> i64 {
    return signum(x);
}

fn test_mid(a: i64, b: i64) -> i64 {
    return midpoint(a, b);
}

fn test_div_e(a: i64, b: i64) -> i64 {
    return div_euclid(a, b);
}

fn test_rem_e(a: i64, b: i64) -> i64 {
    return rem_euclid(a, b);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fs = compile_unary_i64_fn(&mir, "test_signum").expect("signum");
        assert_eq!(fs.call(-99), Ok(-1));
        assert_eq!(fs.call(0), Ok(0));
        assert_eq!(fs.call(42), Ok(1));

        let fm = compile_binary_i64_fn(&mir, "test_mid").expect("mid");
        assert_eq!(fm.call(i64::MAX, i64::MAX), Ok(i64::MAX));
        assert_eq!(fm.call(i64::MIN, i64::MIN), Ok(i64::MIN));
        assert_eq!(fm.call(i64::MAX, i64::MIN), Ok(-1));
        assert_eq!(fm.call(5, 6), Ok(5));
        assert_eq!(fm.call(-5, -6), Ok(-6));

        let fd = compile_binary_i64_fn(&mir, "test_div_e").expect("div_e");
        let fr = compile_binary_i64_fn(&mir, "test_rem_e").expect("rem_e");
        assert_eq!(fd.call(-7, 3), Ok(-3));
        assert_eq!(fr.call(-7, 3), Ok(2));
        assert_eq!(fd.call(-7, -3), Ok(3));
        assert_eq!(fr.call(-7, -3), Ok(2));
        assert_eq!(fd.call(7, -3), Ok(-2));
        assert_eq!(fr.call(7, -3), Ok(1));
        assert_eq!(fr.call(-1, i64::MIN), Ok(i64::MAX));
        assert_eq!(fd.call(7, 0), Err(CraneliftError::RuntimeDivByZero));
        assert_eq!(fd.call(i64::MIN, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fr.call(i64::MIN, -1), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_compiles_assert_assert_eq_and_type_aliases() {
        let src = r#"
type Score = i64;
const LIMIT: Score = 100;

fn checked_step(x: Score) -> Score {
    assert(x >= 0 && x <= LIMIT);
    let doubled: Score = x + x;
    assert_eq(doubled, x * 2);
    return doubled;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let f = compile_unary_i64_fn(&mir, "checked_step").expect("checked_step");
        assert_eq!(f.call(0), Ok(0));
        assert_eq!(f.call(42), Ok(84));
        assert_eq!(f.call(-1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(f.call(101), Err(CraneliftError::RuntimeOverflow));

        let obj = emit_object_bytes(&mir, "nexary_assert_alias_aot").expect("emit obj");
        assert!(obj
            .exported_symbols
            .contains(&"nex_checked_step".to_string()));
    }

    #[test]
    fn cranelift_compiles_divmod_assign_and_pow2_ilog2_ops() {
        let src = r#"
fn reduce_divmod(x: i64) -> i64 {
    let mut v = x;
    v /= 3;
    v %= 10;
    return v;
}

fn check_pow2_score(x: i64) -> i64 {
    if is_power_of_two(x) {
        return ilog2(x);
    }
    return next_power_of_two(x);
}

fn test_ilog2(x: i64) -> i64 {
    return ilog2(x);
}

fn test_next_p2(x: i64) -> i64 {
    return next_power_of_two(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fr = compile_unary_i64_fn(&mir, "reduce_divmod").expect("reduce_divmod");
        assert_eq!(fr.call(100), Ok(3));
        assert_eq!(fr.call(37), Ok(2));

        let fp = compile_unary_i64_fn(&mir, "check_pow2_score").expect("check_pow2_score");
        assert_eq!(fp.call(1), Ok(0));
        assert_eq!(fp.call(16), Ok(4));
        assert_eq!(fp.call(1i64 << 62), Ok(62));
        assert_eq!(fp.call(0), Ok(1));
        assert_eq!(fp.call(-5), Ok(1));
        assert_eq!(fp.call(17), Ok(32));

        let fl = compile_unary_i64_fn(&mir, "test_ilog2").expect("test_ilog2");
        assert_eq!(fl.call(i64::MAX), Ok(62));
        assert_eq!(fl.call(0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fl.call(-8), Err(CraneliftError::RuntimeOverflow));

        let fn2 = compile_unary_i64_fn(&mir, "test_next_p2").expect("test_next_p2");
        assert_eq!(fn2.call(i64::MIN), Ok(1));
        assert_eq!(fn2.call(1i64 << 62), Ok(1i64 << 62));
        assert_eq!(
            fn2.call((1i64 << 62) + 1),
            Err(CraneliftError::RuntimeOverflow)
        );
    }

    #[test]
    fn cranelift_compiles_abs_diff_swap_bytes_and_reverse_bits() {
        let src = r#"
fn dist(a: i64, b: i64) -> i64 {
    return abs_diff(a, b);
}

fn bswap_roundtrip(x: i64) -> i64 {
    return swap_bytes(x);
}

fn bitrev_val(x: i64) -> i64 {
    return reverse_bits(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fd = compile_binary_i64_fn(&mir, "dist").expect("dist");
        assert_eq!(fd.call(10, 3), Ok(7));
        assert_eq!(fd.call(3, 10), Ok(7));
        assert_eq!(fd.call(-5, 5), Ok(10));
        assert_eq!(fd.call(i64::MIN, i64::MIN), Ok(0));
        assert_eq!(fd.call(-1, i64::MIN), Ok(i64::MAX));
        assert_eq!(fd.call(0, i64::MIN), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fd.call(i64::MAX, -1), Err(CraneliftError::RuntimeOverflow));

        let fs = compile_unary_i64_fn(&mir, "bswap_roundtrip").expect("bswap");
        assert_eq!(fs.call(0x0102_0304_0506_0708), Ok(0x0807_0605_0403_0201));
        assert_eq!(fs.call(0), Ok(0));

        let fr = compile_unary_i64_fn(&mir, "bitrev_val").expect("bitrev");
        assert_eq!(fr.call(1), Ok(i64::MIN));
        assert_eq!(fr.call(i64::MIN), Ok(1));
        assert_eq!(
            fr.call(0x0123_4567_89AB_CDEF_u64 as i64),
            Ok((0x0123_4567_89AB_CDEF_u64 as i64).reverse_bits())
        );
    }

    #[test]
    fn cranelift_executes_isqrt_saturating_abs_and_saturating_neg() {
        let src = r#"
fn root(x: i64) -> i64 {
    return isqrt(x);
}

fn sabs(x: i64) -> i64 {
    return saturating_abs(x);
}

fn sneg(x: i64) -> i64 {
    return saturating_neg(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fr = compile_unary_i64_fn(&mir, "root").expect("root");
        assert_eq!(fr.call(0), Ok(0));
        assert_eq!(fr.call(1), Ok(1));
        assert_eq!(fr.call(2), Ok(1));
        assert_eq!(fr.call(8), Ok(2));
        assert_eq!(fr.call(9), Ok(3));
        assert_eq!(fr.call(10_000), Ok(100));
        assert_eq!(fr.call(i64::MAX), Ok(3_037_000_499));
        assert_eq!(fr.call(-1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fr.call(i64::MIN), Err(CraneliftError::RuntimeOverflow));

        let fa = compile_unary_i64_fn(&mir, "sabs").expect("sabs");
        assert_eq!(fa.call(0), Ok(0));
        assert_eq!(fa.call(42), Ok(42));
        assert_eq!(fa.call(-42), Ok(42));
        assert_eq!(fa.call(i64::MIN), Ok(i64::MAX));
        assert_eq!(fa.call(i64::MAX), Ok(i64::MAX));

        let fn_neg = compile_unary_i64_fn(&mir, "sneg").expect("sneg");
        assert_eq!(fn_neg.call(0), Ok(0));
        assert_eq!(fn_neg.call(42), Ok(-42));
        assert_eq!(fn_neg.call(-42), Ok(42));
        assert_eq!(fn_neg.call(i64::MIN), Ok(i64::MAX));
        assert_eq!(fn_neg.call(i64::MAX), Ok(-i64::MAX));
    }

    #[test]
    fn cranelift_executes_leading_trailing_ones_and_next_multiple_of() {
        let src = r#"
fn lones(x: i64) -> i64 {
    return leading_ones(x);
}

fn tones(x: i64) -> i64 {
    return trailing_ones(x);
}

fn align_up(a: i64, m: i64) -> i64 {
    return next_multiple_of(a, m);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fl = compile_unary_i64_fn(&mir, "lones").expect("lones");
        assert_eq!(fl.call(0), Ok(0));
        assert_eq!(fl.call(-1), Ok(64));
        assert_eq!(fl.call(i64::MIN), Ok(1));
        assert_eq!(fl.call(i64::MAX), Ok(0));

        let ft = compile_unary_i64_fn(&mir, "tones").expect("tones");
        assert_eq!(ft.call(0), Ok(0));
        assert_eq!(ft.call(7), Ok(3));
        assert_eq!(ft.call(0xFF), Ok(8));
        assert_eq!(ft.call(-1), Ok(64));

        let fa = compile_binary_i64_fn(&mir, "align_up").expect("align_up");
        assert_eq!(fa.call(0, 8), Ok(0));
        assert_eq!(fa.call(1, 8), Ok(8));
        assert_eq!(fa.call(8, 8), Ok(8));
        assert_eq!(fa.call(13, 5), Ok(15));
        assert_eq!(fa.call(i64::MAX, 1), Ok(i64::MAX));
        assert_eq!(fa.call(i64::MAX, 2), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fa.call(-1, 4), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fa.call(5, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fa.call(5, -2), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_executes_div_ceil_div_floor_and_sar() {
        let src = r#"
fn dc(a: i64, b: i64) -> i64 {
    return div_ceil(a, b);
}

fn df(a: i64, b: i64) -> i64 {
    return div_floor(a, b);
}

fn ashr(a: i64, s: i64) -> i64 {
    return sar(a, s);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fdc = compile_binary_i64_fn(&mir, "dc").expect("dc");
        assert_eq!(fdc.call(7, 3), Ok(3));
        assert_eq!(fdc.call(6, 3), Ok(2));
        assert_eq!(fdc.call(-7, 3), Ok(-2));
        assert_eq!(fdc.call(7, -3), Ok(-2));
        assert_eq!(fdc.call(-7, -3), Ok(3));
        assert_eq!(fdc.call(0, 5), Ok(0));
        assert_eq!(fdc.call(i64::MAX, 2), Ok(1i64 << 62));
        assert_eq!(fdc.call(5, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fdc.call(i64::MIN, -1), Err(CraneliftError::RuntimeOverflow));

        let fdf = compile_binary_i64_fn(&mir, "df").expect("df");
        assert_eq!(fdf.call(7, 3), Ok(2));
        assert_eq!(fdf.call(6, 3), Ok(2));
        assert_eq!(fdf.call(-7, 3), Ok(-3));
        assert_eq!(fdf.call(7, -3), Ok(-3));
        assert_eq!(fdf.call(-7, -3), Ok(2));
        assert_eq!(fdf.call(i64::MIN, 2), Ok(-(1i64 << 62)));
        assert_eq!(fdf.call(5, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fdf.call(i64::MIN, -1), Err(CraneliftError::RuntimeOverflow));

        let fs = compile_binary_i64_fn(&mir, "ashr").expect("ashr");
        assert_eq!(fs.call(16, 2), Ok(4));
        assert_eq!(fs.call(-16, 2), Ok(-4));
        assert_eq!(fs.call(-7, 1), Ok(-4));
        assert_eq!(fs.call(-1, 63), Ok(-1));
        assert_eq!(fs.call(i64::MIN, 63), Ok(-1));
        assert_eq!(fs.call(10, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fs.call(10, 64), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_executes_bit_get_bit_set_and_bit_clear() {
        let src = r#"
fn bg(a: i64, k: i64) -> i64 {
    return bit_get(a, k);
}

fn bs(a: i64, k: i64) -> i64 {
    return bit_set(a, k);
}

fn bc(a: i64, k: i64) -> i64 {
    return bit_clear(a, k);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fbg = compile_binary_i64_fn(&mir, "bg").expect("bg");
        assert_eq!(fbg.call(0b1010, 0), Ok(0));
        assert_eq!(fbg.call(0b1010, 1), Ok(1));
        assert_eq!(fbg.call(0b1010, 3), Ok(1));
        assert_eq!(fbg.call(i64::MIN, 63), Ok(1));
        assert_eq!(fbg.call(i64::MAX, 63), Ok(0));
        assert_eq!(fbg.call(1, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbg.call(1, 64), Err(CraneliftError::RuntimeOverflow));

        let fbs = compile_binary_i64_fn(&mir, "bs").expect("bs");
        assert_eq!(fbs.call(0, 0), Ok(1));
        assert_eq!(fbs.call(0b1000, 1), Ok(0b1010));
        assert_eq!(fbs.call(0, 63), Ok(i64::MIN));
        assert_eq!(fbs.call(0, 64), Err(CraneliftError::RuntimeOverflow));

        let fbc = compile_binary_i64_fn(&mir, "bc").expect("bc");
        assert_eq!(fbc.call(0b1010, 1), Ok(0b1000));
        assert_eq!(fbc.call(0b1010, 0), Ok(0b1010));
        assert_eq!(fbc.call(i64::MIN, 63), Ok(0));
        assert_eq!(fbc.call(-1, 63), Ok(i64::MAX));
        assert_eq!(fbc.call(0, -1), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_executes_bit_toggle_mask_extract_and_saturating_pow() {
        let src = r#"
fn bt(a: i64, k: i64) -> i64 {
    return bit_toggle(a, k);
}

fn bm(n: i64) -> i64 {
    return bit_mask(n);
}

fn be(a: i64, off: i64, width: i64) -> i64 {
    return bit_extract(a, off, width);
}

fn sp(a: i64, e: i64) -> i64 {
    return saturating_pow(a, e);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fbt = compile_binary_i64_fn(&mir, "bt").expect("bt");
        assert_eq!(fbt.call(0b1010, 0), Ok(0b1011));
        assert_eq!(fbt.call(0b1010, 1), Ok(0b1000));
        assert_eq!(fbt.call(0, 63), Ok(i64::MIN));
        assert_eq!(fbt.call(i64::MIN, 63), Ok(0));
        assert_eq!(fbt.call(1, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbt.call(1, 64), Err(CraneliftError::RuntimeOverflow));

        let fbm = compile_unary_i64_fn(&mir, "bm").expect("bm");
        assert_eq!(fbm.call(0), Ok(0));
        assert_eq!(fbm.call(1), Ok(1));
        assert_eq!(fbm.call(8), Ok(255));
        assert_eq!(fbm.call(63), Ok(i64::MAX));
        assert_eq!(fbm.call(64), Ok(-1));
        assert_eq!(fbm.call(-1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbm.call(65), Err(CraneliftError::RuntimeOverflow));

        let fbe = compile_ternary_i64_fn(&mir, "be").expect("be");
        assert_eq!(fbe.call(0xABCD, 4, 8), Ok(0xBC));
        assert_eq!(fbe.call(0xABCD, 0, 0), Ok(0));
        assert_eq!(fbe.call(0xABCD, 64, 0), Ok(0));
        assert_eq!(fbe.call(-1, 0, 64), Ok(-1));
        assert_eq!(fbe.call(-1, 0, 63), Ok(i64::MAX));
        assert_eq!(fbe.call(i64::MIN, 63, 1), Ok(1));
        assert_eq!(fbe.call(1, -1, 1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbe.call(1, 0, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbe.call(1, 60, 5), Err(CraneliftError::RuntimeOverflow));

        let fsp = compile_binary_i64_fn(&mir, "sp").expect("sp");
        assert_eq!(fsp.call(0, 0), Ok(1));
        assert_eq!(fsp.call(0, 10), Ok(0));
        assert_eq!(fsp.call(2, 10), Ok(1024));
        assert_eq!(fsp.call(2, 63), Ok(i64::MAX));
        assert_eq!(fsp.call(-2, 63), Ok(i64::MIN));
        assert_eq!(fsp.call(-2, 64), Ok(i64::MAX));
        assert_eq!(fsp.call(-2, 65), Ok(i64::MIN));
        assert_eq!(fsp.call(1, i64::MAX), Ok(1));
        assert_eq!(fsp.call(-1, i64::MAX), Ok(-1));
        assert_eq!(fsp.call(i64::MIN, 2), Ok(i64::MAX));
        assert_eq!(fsp.call(i64::MIN, 3), Ok(i64::MIN));
        assert_eq!(fsp.call(2, -1), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_executes_bitwise_compound_assign_bit_replace_and_wrapping_pow() {
        let src = r#"
fn mix(a: i64, b: i64) -> i64 {
    let mut x = a;
    x |= b;
    x &= 255;
    x ^= 15;
    x <<= 2;
    x >>= 1;
    return x;
}

fn br(x: i64, off: i64, width: i64, val: i64) -> i64 {
    return bit_replace(x, off, width, val);
}

fn wp(a: i64, e: i64) -> i64 {
    return wrapping_pow(a, e);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fmix = compile_binary_i64_fn(&mir, "mix").expect("mix");
        assert_eq!(fmix.call(0x12, 0x04), Ok((((0x16 & 255) ^ 15) << 2) >> 1));

        let fbr = compile_quaternary_i64_fn(&mir, "br").expect("br");
        assert_eq!(fbr.call(0xABCD, 4, 8, 0x55), Ok(0xA55D));
        assert_eq!(fbr.call(0xABCD, 4, 8, 0xFF55), Ok(0xA55D));
        assert_eq!(fbr.call(0, 63, 1, 1), Ok(i64::MIN));
        assert_eq!(fbr.call(-1, 63, 1, 0), Ok(i64::MAX));
        assert_eq!(fbr.call(42, 64, 0, 999), Ok(42));
        assert_eq!(fbr.call(42, 0, 64, -7), Ok(-7));
        assert_eq!(fbr.call(1, -1, 1, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbr.call(1, 0, -1, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbr.call(1, 60, 5, 0), Err(CraneliftError::RuntimeOverflow));

        let fwp = compile_binary_i64_fn(&mir, "wp").expect("wp");
        assert_eq!(fwp.call(0, 0), Ok(1));
        assert_eq!(fwp.call(2, 10), Ok(1024));
        assert_eq!(fwp.call(2, 63), Ok(i64::MIN));
        assert_eq!(fwp.call(2, 64), Ok(0));
        assert_eq!(fwp.call(3, 40), Ok(3i64.wrapping_pow(40)));
        assert_eq!(fwp.call(-1, i64::MAX), Ok(-1));
        assert_eq!(fwp.call(2, -1), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_executes_sign_extend_zero_extend_and_gcd_i64() {
        let src = r#"
fn sx(x: i64, bits: i64) -> i64 {
    return sign_extend(x, bits);
}

fn zx(x: i64, bits: i64) -> i64 {
    return zero_extend(x, bits);
}

fn g(a: i64, b: i64) -> i64 {
    return gcd_i64(a, b);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fsx = compile_binary_i64_fn(&mir, "sx").expect("sx");
        assert_eq!(fsx.call(0x7F, 8), Ok(127));
        assert_eq!(fsx.call(0x80, 8), Ok(-128));
        assert_eq!(fsx.call(0xFF, 8), Ok(-1));
        assert_eq!(fsx.call(1, 1), Ok(-1));
        assert_eq!(fsx.call(2, 1), Ok(0));
        assert_eq!(fsx.call(i64::MIN, 64), Ok(i64::MIN));
        assert_eq!(fsx.call(42, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fsx.call(42, 65), Err(CraneliftError::RuntimeOverflow));

        let fzx = compile_binary_i64_fn(&mir, "zx").expect("zx");
        assert_eq!(fzx.call(-1, 8), Ok(255));
        assert_eq!(fzx.call(-1, 1), Ok(1));
        assert_eq!(fzx.call(-1, 63), Ok(i64::MAX));
        assert_eq!(fzx.call(-1, 64), Ok(-1));
        assert_eq!(fzx.call(i64::MIN, 63), Ok(0));
        assert_eq!(fzx.call(42, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fzx.call(42, 65), Err(CraneliftError::RuntimeOverflow));

        let fg = compile_binary_i64_fn(&mir, "g").expect("g");
        assert_eq!(fg.call(48, 18), Ok(6));
        assert_eq!(fg.call(-48, 18), Ok(6));
        assert_eq!(fg.call(0, 0), Ok(0));
        assert_eq!(fg.call(0, -15), Ok(15));
        assert_eq!(fg.call(15, 0), Ok(15));
        assert_eq!(fg.call(i64::MIN, 2), Ok(2));
        assert_eq!(fg.call(i64::MIN, 1), Ok(1));
        assert_eq!(fg.call(i64::MIN, i64::MIN / 2), Ok(1i64 << 62));
        assert_eq!(fg.call(i64::MIN, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fg.call(0, i64::MIN), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(
            fg.call(i64::MIN, i64::MIN),
            Err(CraneliftError::RuntimeOverflow)
        );
    }

    #[test]
    fn cranelift_executes_lcm_is_multiple_of_and_ilog10() {
        let src = r#"
fn l(a: i64, b: i64) -> i64 {
    return lcm_i64(a, b);
}

fn m(a: i64, b: i64) -> i64 {
    if is_multiple_of(a, b) {
        return 1;
    }
    return 0;
}

fn d(x: i64) -> i64 {
    return ilog10(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
        let fl = compile_binary_i64_fn(&mir, "l").expect("l");
        assert_eq!(fl.call(4, 6), Ok(12));
        assert_eq!(fl.call(-4, 6), Ok(12));
        assert_eq!(fl.call(4, -6), Ok(12));
        assert_eq!(fl.call(-4, -6), Ok(12));
        assert_eq!(fl.call(0, 0), Ok(0));
        assert_eq!(fl.call(0, 7), Ok(0));
        assert_eq!(fl.call(7, 0), Ok(0));
        assert_eq!(fl.call(0, i64::MIN), Ok(0));
        assert_eq!(fl.call(i64::MIN, 0), Ok(0));
        assert_eq!(fl.call(i64::MAX, 1), Ok(i64::MAX));
        assert_eq!(fl.call(1i64 << 40, 1i64 << 40), Ok(1i64 << 40));
        assert_eq!(fl.call(i64::MIN, 1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fl.call(i64::MIN, 2), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(
            fl.call(i64::MIN, i64::MIN),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fl.call(1i64 << 40, (1i64 << 40) + 1),
            Err(CraneliftError::RuntimeOverflow)
        );

        let fm = compile_binary_i64_fn(&mir, "m").expect("m");
        assert_eq!(fm.call(0, 0), Ok(1));
        assert_eq!(fm.call(5, 0), Ok(0));
        assert_eq!(fm.call(-5, 0), Ok(0));
        assert_eq!(fm.call(i64::MIN, -1), Ok(1));
        assert_eq!(fm.call(i64::MAX, -1), Ok(1));
        assert_eq!(fm.call(12, 4), Ok(1));
        assert_eq!(fm.call(13, 4), Ok(0));
        assert_eq!(fm.call(-12, 4), Ok(1));
        assert_eq!(fm.call(12, -4), Ok(1));
        assert_eq!(fm.call(-12, -4), Ok(1));
        assert_eq!(fm.call(i64::MIN, i64::MIN), Ok(1));
        assert_eq!(fm.call(0, 7), Ok(1));
        assert_eq!(fm.call(1, i64::MIN), Ok(0));

        let fd = compile_unary_i64_fn(&mir, "d").expect("d");
        assert_eq!(fd.call(1), Ok(0));
        assert_eq!(fd.call(9), Ok(0));
        assert_eq!(fd.call(10), Ok(1));
        assert_eq!(fd.call(99), Ok(1));
        assert_eq!(fd.call(100), Ok(2));
        assert_eq!(fd.call(999), Ok(2));
        assert_eq!(fd.call(1000), Ok(3));
        assert_eq!(fd.call(1_000_000_000_000_000_000), Ok(18));
        assert_eq!(fd.call(i64::MAX), Ok(18));
        assert_eq!(fd.call(0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fd.call(-5), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fd.call(i64::MIN), Err(CraneliftError::RuntimeOverflow));
    }

    #[test]
    fn cranelift_executes_ilog2_ceil_midpoint_ceil_and_bit_parity() {
        let src = r#"
fn c(x: i64) -> i64 {
    return ilog2_ceil(x);
}

fn mc(a: i64, b: i64) -> i64 {
    return midpoint_ceil(a, b);
}

fn bp(x: i64) -> i64 {
    return bit_parity(x);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

        let fc = compile_unary_i64_fn(&mir, "c").expect("c");
        assert_eq!(fc.call(1), Ok(0));
        assert_eq!(fc.call(2), Ok(1));
        assert_eq!(fc.call(3), Ok(2));
        assert_eq!(fc.call(4), Ok(2));
        assert_eq!(fc.call(5), Ok(3));
        assert_eq!(fc.call(16), Ok(4));
        assert_eq!(fc.call(17), Ok(5));
        assert_eq!(fc.call(1i64 << 62), Ok(62));
        assert_eq!(fc.call((1i64 << 62) + 1), Ok(63));
        assert_eq!(fc.call(i64::MAX), Ok(63));
        assert_eq!(fc.call(0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fc.call(-1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fc.call(i64::MIN), Err(CraneliftError::RuntimeOverflow));

        let fmc = compile_binary_i64_fn(&mir, "mc").expect("mc");
        assert_eq!(fmc.call(0, 0), Ok(0));
        assert_eq!(fmc.call(1, 2), Ok(2));
        assert_eq!(fmc.call(2, 2), Ok(2));
        assert_eq!(fmc.call(-1, 0), Ok(0));
        assert_eq!(fmc.call(-3, -2), Ok(-2));
        assert_eq!(fmc.call(-5, 2), Ok(-1));
        assert_eq!(fmc.call(i64::MAX, i64::MAX), Ok(i64::MAX));
        assert_eq!(fmc.call(i64::MAX, i64::MAX - 1), Ok(i64::MAX));
        assert_eq!(fmc.call(i64::MIN, i64::MIN), Ok(i64::MIN));
        assert_eq!(fmc.call(i64::MIN, i64::MIN + 1), Ok(i64::MIN + 1));
        assert_eq!(fmc.call(i64::MIN, i64::MAX), Ok(0));

        let fbp = compile_unary_i64_fn(&mir, "bp").expect("bp");
        assert_eq!(fbp.call(0), Ok(0));
        assert_eq!(fbp.call(1), Ok(1));
        assert_eq!(fbp.call(3), Ok(0));
        assert_eq!(fbp.call(7), Ok(1));
        assert_eq!(fbp.call(-1), Ok(0));
        assert_eq!(fbp.call(i64::MIN), Ok(1));
        assert_eq!(fbp.call(i64::MAX), Ok(1));
    }

    #[test]
    fn cranelift_executes_bit_extract_signed_pow2_or_zero_and_checked_mul_add() {
        let src = r#"
fn bes(x: i64, start: i64, width: i64) -> i64 {
    return bit_extract_signed(x, start, width);
}

fn p2(x: i64) -> i64 {
    if is_pow2_or_zero(x) {
        return 1;
    }
    return 0;
}

fn cma(a: i64, b: i64, c: i64) -> i64 {
    return checked_mul_add(a, b, c);
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

        let fbes = compile_ternary_i64_fn(&mir, "bes").expect("bes");
        assert_eq!(fbes.call(0b101100, 2, 4), Ok(-5));
        assert_eq!(fbes.call(0b011100, 2, 4), Ok(7));
        assert_eq!(fbes.call(0xABCD, 4, 8), Ok(-68));
        assert_eq!(fbes.call(0, 0, 1), Ok(0));
        assert_eq!(fbes.call(1, 0, 1), Ok(-1));
        assert_eq!(fbes.call(-1, 0, 1), Ok(-1));
        assert_eq!(fbes.call(i64::MIN, 63, 1), Ok(-1));
        assert_eq!(fbes.call(i64::MAX, 63, 1), Ok(0));
        assert_eq!(
            fbes.call(0x0123_4567_89AB_CDEF, 0, 64),
            Ok(0x0123_4567_89AB_CDEF)
        );
        assert_eq!(fbes.call(i64::MIN, 0, 64), Ok(i64::MIN));
        assert_eq!(fbes.call(-1, 0, 64), Ok(-1));
        assert_eq!(fbes.call(0, -1, 1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbes.call(0, 64, 1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbes.call(0, 0, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbes.call(0, 0, -1), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbes.call(0, 0, 65), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbes.call(0, 63, 2), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fbes.call(0, 32, 33), Err(CraneliftError::RuntimeOverflow));

        let fp2 = compile_unary_i64_fn(&mir, "p2").expect("p2");
        assert_eq!(fp2.call(0), Ok(1));
        assert_eq!(fp2.call(1), Ok(1));
        assert_eq!(fp2.call(2), Ok(1));
        assert_eq!(fp2.call(3), Ok(0));
        assert_eq!(fp2.call(4), Ok(1));
        assert_eq!(fp2.call(1i64 << 62), Ok(1));
        assert_eq!(fp2.call((1i64 << 62) + 1), Ok(0));
        assert_eq!(fp2.call(i64::MAX), Ok(0));
        assert_eq!(fp2.call(-1), Ok(0));
        assert_eq!(fp2.call(-2), Ok(0));
        assert_eq!(fp2.call(i64::MIN), Ok(0));

        let fcma = compile_ternary_i64_fn(&mir, "cma").expect("cma");
        assert_eq!(fcma.call(3, 4, 5), Ok(17));
        assert_eq!(fcma.call(-3, 4, 5), Ok(-7));
        assert_eq!(fcma.call(-3, -4, -5), Ok(7));
        assert_eq!(fcma.call(0, i64::MAX, i64::MIN), Ok(i64::MIN));
        assert_eq!(fcma.call(i64::MAX, 1, 0), Ok(i64::MAX));
        assert_eq!(fcma.call(i64::MIN, 1, i64::MAX), Ok(-1));
        assert_eq!(fcma.call(-(1i64 << 32), 1i64 << 31, 0), Ok(i64::MIN));
        assert_eq!(
            fcma.call(i64::MAX, 2, 0),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fcma.call(i64::MIN, -1, 0),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fcma.call(1i64 << 32, 1i64 << 31, 0),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fcma.call(i64::MAX, 1, 1),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fcma.call(i64::MIN, 1, -1),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fcma.call(-(1i64 << 32), 1i64 << 31, -1),
            Err(CraneliftError::RuntimeOverflow)
        );
        assert_eq!(
            fcma.call(i64::MAX, 2, -i64::MAX),
            Err(CraneliftError::RuntimeOverflow)
        );
    }

    #[test]
    fn cranelift_executes_align_up_down_and_is_aligned_pow2() {
        let src = r#"
fn aup(x: i64, align: i64) -> i64 {
    return align_up_pow2(x, align);
}

fn adn(x: i64, align: i64) -> i64 {
    return align_down_pow2(x, align);
}

fn ia(x: i64, align: i64) -> i64 {
    if is_aligned_pow2(x, align) {
        return 1;
    }
    return 0;
}
"#;
        let mir =
            lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

        let faup = compile_binary_i64_fn(&mir, "aup").expect("aup");
        assert_eq!(faup.call(0, 1), Ok(0));
        assert_eq!(faup.call(1, 1), Ok(1));
        assert_eq!(faup.call(8, 1), Ok(8));
        assert_eq!(faup.call(9, 1), Ok(9));
        assert_eq!(faup.call(0, 8), Ok(0));
        assert_eq!(faup.call(1, 8), Ok(8));
        assert_eq!(faup.call(8, 8), Ok(8));
        assert_eq!(faup.call(9, 8), Ok(16));
        assert_eq!(faup.call(0, 4096), Ok(0));
        assert_eq!(faup.call(1, 4096), Ok(4096));
        assert_eq!(faup.call(8, 4096), Ok(4096));
        assert_eq!(faup.call(9, 4096), Ok(4096));
        assert_eq!(faup.call(4096, 4096), Ok(4096));
        assert_eq!(faup.call(4097, 4096), Ok(8192));
        assert_eq!(faup.call(i64::MAX - 7, 8), Ok(i64::MAX - 7));
        assert_eq!(faup.call(0, 6), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(faup.call(8, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(faup.call(8, -8), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(faup.call(8, i64::MIN), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(faup.call(-1, 8), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(faup.call(i64::MAX, 8), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(
            faup.call(i64::MAX - 6, 8),
            Err(CraneliftError::RuntimeOverflow)
        );

        let fadn = compile_binary_i64_fn(&mir, "adn").expect("adn");
        assert_eq!(fadn.call(0, 1), Ok(0));
        assert_eq!(fadn.call(1, 1), Ok(1));
        assert_eq!(fadn.call(8, 1), Ok(8));
        assert_eq!(fadn.call(9, 1), Ok(9));
        assert_eq!(fadn.call(0, 8), Ok(0));
        assert_eq!(fadn.call(1, 8), Ok(0));
        assert_eq!(fadn.call(8, 8), Ok(8));
        assert_eq!(fadn.call(9, 8), Ok(8));
        assert_eq!(fadn.call(0, 4096), Ok(0));
        assert_eq!(fadn.call(1, 4096), Ok(0));
        assert_eq!(fadn.call(8, 4096), Ok(0));
        assert_eq!(fadn.call(9, 4096), Ok(0));
        assert_eq!(fadn.call(4096, 4096), Ok(4096));
        assert_eq!(fadn.call(4097, 4096), Ok(4096));
        assert_eq!(fadn.call(i64::MAX, 8), Ok(i64::MAX - 7));
        assert_eq!(fadn.call(0, 6), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fadn.call(8, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fadn.call(8, -8), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fadn.call(8, i64::MIN), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fadn.call(-1, 8), Err(CraneliftError::RuntimeOverflow));

        let fia = compile_binary_i64_fn(&mir, "ia").expect("ia");
        assert_eq!(fia.call(0, 1), Ok(1));
        assert_eq!(fia.call(1, 1), Ok(1));
        assert_eq!(fia.call(-1, 1), Ok(1));
        assert_eq!(fia.call(0, 8), Ok(1));
        assert_eq!(fia.call(1, 8), Ok(0));
        assert_eq!(fia.call(8, 8), Ok(1));
        assert_eq!(fia.call(9, 8), Ok(0));
        assert_eq!(fia.call(-8, 8), Ok(1));
        assert_eq!(fia.call(-9, 8), Ok(0));
        assert_eq!(fia.call(0, 4096), Ok(1));
        assert_eq!(fia.call(1, 4096), Ok(0));
        assert_eq!(fia.call(8, 4096), Ok(0));
        assert_eq!(fia.call(9, 4096), Ok(0));
        assert_eq!(fia.call(4096, 4096), Ok(1));
        assert_eq!(fia.call(-4096, 4096), Ok(1));
        assert_eq!(fia.call(i64::MIN, 4096), Ok(1));
        assert_eq!(fia.call(0, 6), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fia.call(8, 0), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fia.call(8, -8), Err(CraneliftError::RuntimeOverflow));
        assert_eq!(fia.call(8, i64::MIN), Err(CraneliftError::RuntimeOverflow));
    }
}
