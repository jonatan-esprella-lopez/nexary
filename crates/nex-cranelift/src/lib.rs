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

fn is_numeric_type(ty: TypeId) -> bool {
    matches!(
        ty,
        TypeId::I8
            | TypeId::I16
            | TypeId::I32
            | TypeId::I64
            | TypeId::U8
            | TypeId::U16
            | TypeId::U32
            | TypeId::U64
            | TypeId::F32
            | TypeId::F64
            | TypeId::Bool
    )
}

fn masked_int_imm(ty: TypeId, bits: u64) -> i64 {
    let masked = match ty {
        TypeId::I8 | TypeId::U8 => bits & u64::from(u8::MAX),
        TypeId::I16 | TypeId::U16 => bits & u64::from(u16::MAX),
        TypeId::I32 | TypeId::U32 => bits & u64::from(u32::MAX),
        _ => bits,
    };
    masked as i64
}

fn clif_type(ty: TypeId) -> Result<Type, CraneliftError> {
    match ty {
        TypeId::I8 | TypeId::U8 | TypeId::Bool => Ok(types::I8),
        TypeId::I16 | TypeId::U16 => Ok(types::I16),
        TypeId::I32 | TypeId::U32 => Ok(types::I32),
        TypeId::I64 | TypeId::U64 => Ok(types::I64),
        TypeId::F32 => Ok(types::F32),
        TypeId::F64 => Ok(types::F64),
        other => Err(CraneliftError::UnsupportedFeature(format!(
            "tipo '{:?}' no soportado en backend numérico Cranelift",
            other
        ))),
    }
}

fn is_numeric_fn(f: &HirFn) -> bool {
    f.params.iter().all(|(_, ty)| is_numeric_type(*ty))
        && (is_numeric_type(f.return_type) || f.return_type == TypeId::Unit)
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
                        TypeId::F32 => lowerer.builder.ins().f32const(0.0),
                        other => lowerer.builder.ins().iconst(clif_type(other)?, 0),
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
                    TypeId::F32 | TypeId::F64 => self.builder.ins().fcmp(FloatCC::Equal, lv, rv),
                    ty if ty.is_int() || ty == TypeId::Bool => {
                        self.builder.ins().icmp(IntCC::Equal, lv, rv)
                    }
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
            HirExprKind::IntLit(v) => {
                let cty = clif_type(expr.ty)?;
                Ok(self
                    .builder
                    .ins()
                    .iconst(cty, masked_int_imm(expr.ty, *v as u64)))
            }
            HirExprKind::UIntLit(v) => {
                let cty = clif_type(expr.ty)?;
                Ok(self.builder.ins().iconst(cty, masked_int_imm(expr.ty, *v)))
            }
            HirExprKind::FloatLit(bits) => Ok(self.builder.ins().f64const(f64::from_bits(*bits))),
            HirExprKind::Float32Lit(bits) => Ok(self.builder.ins().f32const(f32::from_bits(*bits))),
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
                        if expr.ty.is_float() {
                            Ok(self.builder.ins().fneg(v))
                        } else if expr.ty == TypeId::I64 {
                            let zero = self.builder.ins().iconst(types::I64, 0);
                            let (res, ov) = self.builder.ins().ssub_overflow(zero, v);
                            self.branch_if_overflow(ov);
                            Ok(res)
                        } else if matches!(expr.ty, TypeId::I8 | TypeId::I16 | TypeId::I32) {
                            let w = self.widen_to_i64(v, expr.ty);
                            let zero = self.builder.ins().iconst(types::I64, 0);
                            let res = self.builder.ins().isub(zero, w);
                            self.check_i64_in_bounds_and_reduce(res, expr.ty)
                        } else {
                            Err(CraneliftError::UnsupportedFeature(format!(
                                "negación unaria no soportada para '{}'",
                                expr.ty.display_name()
                            )))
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

                if left.ty.is_float() {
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
                            "operador binario {other:?} no válido para '{}'",
                            left.ty.display_name()
                        ))),
                    };
                }

                if matches!(
                    left.ty,
                    TypeId::I8 | TypeId::U8 | TypeId::I16 | TypeId::U16 | TypeId::I32 | TypeId::U32
                ) {
                    let is_unsigned = left.ty.is_unsigned_int();
                    return match op {
                        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                            let lw = self.widen_to_i64(l, left.ty);
                            let rw = self.widen_to_i64(r, right.ty);
                            match op {
                                BinaryOp::Add => {
                                    let res = self.builder.ins().iadd(lw, rw);
                                    self.check_i64_in_bounds_and_reduce(res, left.ty)
                                }
                                BinaryOp::Sub => {
                                    let res = self.builder.ins().isub(lw, rw);
                                    self.check_i64_in_bounds_and_reduce(res, left.ty)
                                }
                                _ => {
                                    let res = self.builder.ins().imul(lw, rw);
                                    if is_unsigned {
                                        let Some((_, hi)) = left.ty.int_bounds() else {
                                            return Err(CraneliftError::Backend(
                                                "tipo entero sin cotas".to_string(),
                                            ));
                                        };
                                        let hi_v = self.builder.ins().iconst(types::I64, hi as i64);
                                        let ov = self.builder.ins().icmp(
                                            IntCC::UnsignedGreaterThan,
                                            res,
                                            hi_v,
                                        );
                                        self.branch_if_overflow(ov);
                                        Ok(self.builder.ins().ireduce(clif_type(left.ty)?, res))
                                    } else {
                                        self.check_i64_in_bounds_and_reduce(res, left.ty)
                                    }
                                }
                            }
                        }
                        BinaryOp::Div | BinaryOp::Rem => {
                            let lw = self.widen_to_i64(l, left.ty);
                            let rw = self.widen_to_i64(r, right.ty);
                            let zero = self.builder.ins().iconst(types::I64, 0);
                            let is_zero = self.builder.ins().icmp(IntCC::Equal, rw, zero);
                            let non_zero_bb = self.builder.create_block();
                            self.builder.ins().brif(
                                is_zero,
                                self.div_zero_bb,
                                &[],
                                non_zero_bb,
                                &[],
                            );
                            self.builder.switch_to_block(non_zero_bb);
                            self.builder.seal_block(non_zero_bb);

                            if is_unsigned {
                                let res = if *op == BinaryOp::Div {
                                    self.builder.ins().udiv(lw, rw)
                                } else {
                                    self.builder.ins().urem(lw, rw)
                                };
                                Ok(self.builder.ins().ireduce(clif_type(left.ty)?, res))
                            } else {
                                let Some((lo, _)) = left.ty.int_bounds() else {
                                    return Err(CraneliftError::Backend(
                                        "tipo entero sin cotas".to_string(),
                                    ));
                                };
                                let min_v = self.builder.ins().iconst(types::I64, lo as i64);
                                let neg_one = self.builder.ins().iconst(types::I64, -1);
                                let is_min = self.builder.ins().icmp(IntCC::Equal, lw, min_v);
                                let is_neg1 = self.builder.ins().icmp(IntCC::Equal, rw, neg_one);
                                let is_min_ov = self.builder.ins().band(is_min, is_neg1);
                                self.branch_if_overflow(is_min_ov);

                                let res = if *op == BinaryOp::Div {
                                    self.builder.ins().sdiv(lw, rw)
                                } else {
                                    self.builder.ins().srem(lw, rw)
                                };
                                self.check_i64_in_bounds_and_reduce(res, left.ty)
                            }
                        }
                        BinaryOp::Eq => Ok(self.builder.ins().icmp(IntCC::Equal, l, r)),
                        BinaryOp::Ne => Ok(self.builder.ins().icmp(IntCC::NotEqual, l, r)),
                        BinaryOp::Lt => Ok(self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedLessThan
                            } else {
                                IntCC::SignedLessThan
                            },
                            l,
                            r,
                        )),
                        BinaryOp::Le => Ok(self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedLessThanOrEqual
                            } else {
                                IntCC::SignedLessThanOrEqual
                            },
                            l,
                            r,
                        )),
                        BinaryOp::Gt => Ok(self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedGreaterThan
                            } else {
                                IntCC::SignedGreaterThan
                            },
                            l,
                            r,
                        )),
                        BinaryOp::Ge => Ok(self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedGreaterThanOrEqual
                            } else {
                                IntCC::SignedGreaterThanOrEqual
                            },
                            l,
                            r,
                        )),
                        other => Err(CraneliftError::UnsupportedFeature(format!(
                            "operador binario {other:?} no válido para '{}'",
                            left.ty.display_name()
                        ))),
                    };
                }

                if left.ty == TypeId::U64 {
                    return match op {
                        BinaryOp::Add => {
                            let sum = self.builder.ins().iadd(l, r);
                            let ov = self.builder.ins().icmp(IntCC::UnsignedLessThan, sum, l);
                            self.branch_if_overflow(ov);
                            Ok(sum)
                        }
                        BinaryOp::Sub => {
                            let ov = self.builder.ins().icmp(IntCC::UnsignedLessThan, l, r);
                            self.branch_if_overflow(ov);
                            Ok(self.builder.ins().isub(l, r))
                        }
                        BinaryOp::Mul => {
                            let hi = self.builder.ins().umulhi(l, r);
                            let zero = self.builder.ins().iconst(types::I64, 0);
                            let ov = self.builder.ins().icmp(IntCC::NotEqual, hi, zero);
                            self.branch_if_overflow(ov);
                            Ok(self.builder.ins().imul(l, r))
                        }
                        BinaryOp::Div | BinaryOp::Rem => {
                            let zero = self.builder.ins().iconst(types::I64, 0);
                            let is_zero = self.builder.ins().icmp(IntCC::Equal, r, zero);
                            let non_zero_bb = self.builder.create_block();
                            self.builder.ins().brif(
                                is_zero,
                                self.div_zero_bb,
                                &[],
                                non_zero_bb,
                                &[],
                            );
                            self.builder.switch_to_block(non_zero_bb);
                            self.builder.seal_block(non_zero_bb);
                            if *op == BinaryOp::Div {
                                Ok(self.builder.ins().udiv(l, r))
                            } else {
                                Ok(self.builder.ins().urem(l, r))
                            }
                        }
                        BinaryOp::Eq => Ok(self.builder.ins().icmp(IntCC::Equal, l, r)),
                        BinaryOp::Ne => Ok(self.builder.ins().icmp(IntCC::NotEqual, l, r)),
                        BinaryOp::Lt => Ok(self.builder.ins().icmp(IntCC::UnsignedLessThan, l, r)),
                        BinaryOp::Le => {
                            Ok(self
                                .builder
                                .ins()
                                .icmp(IntCC::UnsignedLessThanOrEqual, l, r))
                        }
                        BinaryOp::Gt => {
                            Ok(self.builder.ins().icmp(IntCC::UnsignedGreaterThan, l, r))
                        }
                        BinaryOp::Ge => {
                            Ok(self
                                .builder
                                .ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, l, r))
                        }
                        other => Err(CraneliftError::UnsupportedFeature(format!(
                            "operador binario {other:?} no válido para u64"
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
            BuiltinOp::BitClearLsb => {
                let x = self.lower_expr(&args[0])?;
                let xm1 = self.builder.ins().iadd_imm(x, -1);
                Ok(self.builder.ins().band(x, xm1))
            }
            BuiltinOp::BitIsolateLsb => {
                let x = self.lower_expr(&args[0])?;
                let neg_x = self.builder.ins().ineg(x);
                Ok(self.builder.ins().band(x, neg_x))
            }
            BuiltinOp::BitTrailingMask => {
                let x = self.lower_expr(&args[0])?;
                let xm1 = self.builder.ins().iadd_imm(x, -1);
                Ok(self.builder.ins().bxor(x, xm1))
            }
            BuiltinOp::ToU8
            | BuiltinOp::ToU16
            | BuiltinOp::ToU32
            | BuiltinOp::ToU64
            | BuiltinOp::ToI8
            | BuiltinOp::ToI16
            | BuiltinOp::ToI32
            | BuiltinOp::ToI64
            | BuiltinOp::ToF32
            | BuiltinOp::ToF64 => {
                let Some(arg0) = args.first() else {
                    return Err(CraneliftError::Backend(
                        "conversión numérica sin argumento".to_string(),
                    ));
                };
                let dst_ty = match op {
                    BuiltinOp::ToU8 => TypeId::U8,
                    BuiltinOp::ToU16 => TypeId::U16,
                    BuiltinOp::ToU32 => TypeId::U32,
                    BuiltinOp::ToU64 => TypeId::U64,
                    BuiltinOp::ToI8 => TypeId::I8,
                    BuiltinOp::ToI16 => TypeId::I16,
                    BuiltinOp::ToI32 => TypeId::I32,
                    BuiltinOp::ToI64 => TypeId::I64,
                    BuiltinOp::ToF32 => TypeId::F32,
                    _ => TypeId::F64,
                };
                let v = self.lower_expr(arg0)?;
                self.lower_checked_cast(v, arg0.ty, dst_ty)
            }
            BuiltinOp::AsU8Wrap
            | BuiltinOp::AsU16Wrap
            | BuiltinOp::AsU32Wrap
            | BuiltinOp::AsU64Bits
            | BuiltinOp::AsI64Bits => {
                let Some(arg0) = args.first() else {
                    return Err(CraneliftError::Backend(
                        "conversión wrapping/bits sin argumento".to_string(),
                    ));
                };
                let dst_ty = match op {
                    BuiltinOp::AsU8Wrap => TypeId::U8,
                    BuiltinOp::AsU16Wrap => TypeId::U16,
                    BuiltinOp::AsU32Wrap => TypeId::U32,
                    BuiltinOp::AsU64Bits => TypeId::U64,
                    _ => TypeId::I64,
                };
                let v = self.lower_expr(arg0)?;
                self.lower_wrap_or_bits_cast(v, arg0.ty, dst_ty)
            }
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "builtin {other:?} no soportado en backend Cranelift"
            ))),
        }
    }

    fn widen_to_i64(&mut self, val: Value, ty: TypeId) -> Value {
        match ty {
            TypeId::I8 | TypeId::I16 | TypeId::I32 => self.builder.ins().sextend(types::I64, val),
            TypeId::U8 | TypeId::U16 | TypeId::U32 | TypeId::Bool => {
                self.builder.ins().uextend(types::I64, val)
            }
            _ => val,
        }
    }

    fn check_i64_in_bounds_and_reduce(
        &mut self,
        val_i64: Value,
        target: TypeId,
    ) -> Result<Value, CraneliftError> {
        let Some((lo, hi)) = target.int_bounds() else {
            return Err(CraneliftError::UnsupportedFeature(format!(
                "tipo entero '{}' sin cotas",
                target.display_name()
            )));
        };
        let lo_v = self.builder.ins().iconst(types::I64, lo as i64);
        let hi_v = self.builder.ins().iconst(types::I64, hi as i64);
        let too_low = self
            .builder
            .ins()
            .icmp(IntCC::SignedLessThan, val_i64, lo_v);
        let too_high = self
            .builder
            .ins()
            .icmp(IntCC::SignedGreaterThan, val_i64, hi_v);
        let bad = self.builder.ins().bor(too_low, too_high);
        self.branch_if_overflow(bad);
        let cty = clif_type(target)?;
        if cty == types::I64 {
            Ok(val_i64)
        } else {
            Ok(self.builder.ins().ireduce(cty, val_i64))
        }
    }

    fn lower_checked_cast(
        &mut self,
        val: Value,
        src_ty: TypeId,
        dst_ty: TypeId,
    ) -> Result<Value, CraneliftError> {
        if src_ty == dst_ty {
            return Ok(val);
        }
        if dst_ty.is_float() {
            let dst_cty = clif_type(dst_ty)?;
            return match src_ty {
                TypeId::F32 => Ok(self.builder.ins().fpromote(types::F64, val)),
                TypeId::F64 => Ok(self.builder.ins().fdemote(types::F32, val)),
                ty if ty.is_signed_int() => {
                    let w = self.widen_to_i64(val, ty);
                    Ok(self.builder.ins().fcvt_from_sint(dst_cty, w))
                }
                ty if ty.is_unsigned_int() || ty == TypeId::Bool => {
                    let w = self.widen_to_i64(val, ty);
                    Ok(self.builder.ins().fcvt_from_uint(dst_cty, w))
                }
                other => Err(CraneliftError::UnsupportedFeature(format!(
                    "conversión '{}' -> '{}' no soportada en Cranelift",
                    other.display_name(),
                    dst_ty.display_name()
                ))),
            };
        }
        if src_ty.is_float() {
            let f = if src_ty == TypeId::F32 {
                self.builder.ins().fpromote(types::F64, val)
            } else {
                val
            };
            let one = self.builder.ins().iconst(types::I8, 1);
            return match dst_ty {
                TypeId::I64 => {
                    let lo = self.builder.ins().f64const(-9_223_372_036_854_775_808.0);
                    let hi = self.builder.ins().f64const(9_223_372_036_854_775_808.0);
                    let ge_lo = self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, f, lo);
                    let lt_hi = self.builder.ins().fcmp(FloatCC::LessThan, f, hi);
                    let in_range = self.builder.ins().band(ge_lo, lt_hi);
                    let bad = self.builder.ins().bxor(in_range, one);
                    self.branch_if_overflow(bad);
                    Ok(self.builder.ins().fcvt_to_sint_sat(types::I64, f))
                }
                TypeId::U64 => {
                    let lo = self.builder.ins().f64const(0.0);
                    let hi = self.builder.ins().f64const(18_446_744_073_709_551_616.0);
                    let ge_lo = self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, f, lo);
                    let lt_hi = self.builder.ins().fcmp(FloatCC::LessThan, f, hi);
                    let in_range = self.builder.ins().band(ge_lo, lt_hi);
                    let bad = self.builder.ins().bxor(in_range, one);
                    self.branch_if_overflow(bad);
                    Ok(self.builder.ins().fcvt_to_uint_sat(types::I64, f))
                }
                _ => {
                    let Some((lo, hi)) = dst_ty.int_bounds() else {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "conversión '{}' -> '{}' no soportada en Cranelift",
                            src_ty.display_name(),
                            dst_ty.display_name()
                        )));
                    };
                    let lo_f = self.builder.ins().f64const(lo as f64);
                    let hi_f = self.builder.ins().f64const(hi as f64);
                    let ge_lo = self
                        .builder
                        .ins()
                        .fcmp(FloatCC::GreaterThanOrEqual, f, lo_f);
                    let le_hi = self.builder.ins().fcmp(FloatCC::LessThanOrEqual, f, hi_f);
                    let in_range = self.builder.ins().band(ge_lo, le_hi);
                    let bad = self.builder.ins().bxor(in_range, one);
                    self.branch_if_overflow(bad);
                    let i = if dst_ty.is_unsigned_int() {
                        self.builder.ins().fcvt_to_uint_sat(types::I64, f)
                    } else {
                        self.builder.ins().fcvt_to_sint_sat(types::I64, f)
                    };
                    Ok(self.builder.ins().ireduce(clif_type(dst_ty)?, i))
                }
            };
        }
        // Integer / bool -> integer
        match src_ty {
            TypeId::U64 => {
                if dst_ty == TypeId::I64 {
                    let zero = self.builder.ins().iconst(types::I64, 0);
                    let too_big = self.builder.ins().icmp(IntCC::SignedLessThan, val, zero);
                    self.branch_if_overflow(too_big);
                    Ok(val)
                } else {
                    let Some((_, hi)) = dst_ty.int_bounds() else {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "conversión u64 -> '{}' no soportada",
                            dst_ty.display_name()
                        )));
                    };
                    let hi_v = self.builder.ins().iconst(types::I64, hi as i64);
                    let too_big = self
                        .builder
                        .ins()
                        .icmp(IntCC::UnsignedGreaterThan, val, hi_v);
                    self.branch_if_overflow(too_big);
                    Ok(self.builder.ins().ireduce(clif_type(dst_ty)?, val))
                }
            }
            TypeId::I64 => {
                if dst_ty == TypeId::U64 {
                    let zero = self.builder.ins().iconst(types::I64, 0);
                    let is_neg = self.builder.ins().icmp(IntCC::SignedLessThan, val, zero);
                    self.branch_if_overflow(is_neg);
                    Ok(val)
                } else {
                    self.check_i64_in_bounds_and_reduce(val, dst_ty)
                }
            }
            ty if ty.is_int() || ty == TypeId::Bool => {
                let w = self.widen_to_i64(val, ty);
                if dst_ty == TypeId::U64 {
                    if ty.is_signed_int() {
                        let zero = self.builder.ins().iconst(types::I64, 0);
                        let is_neg = self.builder.ins().icmp(IntCC::SignedLessThan, w, zero);
                        self.branch_if_overflow(is_neg);
                    }
                    Ok(w)
                } else if dst_ty == TypeId::I64 {
                    Ok(w)
                } else {
                    self.check_i64_in_bounds_and_reduce(w, dst_ty)
                }
            }
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "conversión '{}' -> '{}' no soportada en Cranelift",
                other.display_name(),
                dst_ty.display_name()
            ))),
        }
    }

    fn lower_wrap_or_bits_cast(
        &mut self,
        val: Value,
        src_ty: TypeId,
        dst_ty: TypeId,
    ) -> Result<Value, CraneliftError> {
        if matches!(dst_ty, TypeId::U64 | TypeId::I64) {
            return match src_ty {
                TypeId::U64 | TypeId::I64 => Ok(val),
                TypeId::F64 => Ok(self.builder.ins().bitcast(types::I64, MemFlags::new(), val)),
                TypeId::F32 => {
                    let b32 = self.builder.ins().bitcast(types::I32, MemFlags::new(), val);
                    Ok(self.builder.ins().uextend(types::I64, b32))
                }
                ty if ty.is_signed_int() => Ok(self.builder.ins().sextend(types::I64, val)),
                ty if ty.is_unsigned_int() || ty == TypeId::Bool => {
                    Ok(self.builder.ins().uextend(types::I64, val))
                }
                other => Err(CraneliftError::UnsupportedFeature(format!(
                    "bitcast '{}' -> '{}' no soportado en Cranelift",
                    other.display_name(),
                    dst_ty.display_name()
                ))),
            };
        }
        let dst_cty = clif_type(dst_ty)?;
        let Some(dst_bits) = dst_ty.int_bits() else {
            return Err(CraneliftError::UnsupportedFeature(format!(
                "destino wrap '{}' inválido en Cranelift",
                dst_ty.display_name()
            )));
        };
        match src_ty {
            TypeId::F32 | TypeId::F64 => {
                let i = self.builder.ins().fcvt_to_sint_sat(types::I64, val);
                Ok(self.builder.ins().ireduce(dst_cty, i))
            }
            TypeId::U64 | TypeId::I64 => Ok(self.builder.ins().ireduce(dst_cty, val)),
            TypeId::Bool => {
                if dst_cty == types::I8 {
                    Ok(val)
                } else {
                    Ok(self.builder.ins().uextend(dst_cty, val))
                }
            }
            ty if ty.is_int() => {
                let Some(src_bits) = ty.int_bits() else {
                    return Ok(val);
                };
                if src_bits == dst_bits {
                    Ok(val)
                } else if src_bits > dst_bits {
                    Ok(self.builder.ins().ireduce(dst_cty, val))
                } else if ty.is_signed_int() {
                    Ok(self.builder.ins().sextend(dst_cty, val))
                } else {
                    Ok(self.builder.ins().uextend(dst_cty, val))
                }
            }
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "wrap cast '{}' -> '{}' no soportado en Cranelift",
                other.display_name(),
                dst_ty.display_name()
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
mod tests;
