#![deny(unsafe_op_in_unsafe_fn)]

//! `nex-cranelift`: Backend directo a código máquina nativo con Cranelift
//! (`NX-027`, `E11`, `arquitectura/02_compilador.md`).
//! - Compila funciones `i64`/`f64`/`bool` de NEXARY MIR directamente a código máquina host (x86_64/AArch64).
//! - Soporta variables locales/mutables, `if`/`else`, bucles `while`, lógica cortocircuito `&&`/`||`,
//!   llamadas entre funciones y recursión, e IEEE-754 `f64` sin fast-math.
//! - Mantiene semántica exacta de RFC-001: aritmética `i64` checked (overflow y div-by-zero
//!   retornan error estructurado sin UB ni wraparound silencioso).

mod aggregates;
mod runtime;
mod simd;

use aggregates::{
    align_shift, alloc_agg_slot, alloc_agg_slot_handle, collect_fn_callees, collect_stmts_callees,
    emit_agg_eq, emit_memcpy, emit_memzero, is_aggregate_type, is_option_type, is_result_type,
    lower_pattern_match, predeclare_pattern_bindings, unwrap_future_type, LayoutTable,
};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, FuncRef, GlobalValue, InstBuilder, MemFlags, StackSlot, StackSlotData,
    StackSlotKind, Type, Value,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use nex_mir::{MirProgram, ProofAnnotations};
use nex_sema::{
    BuiltinOp, FnId, HirExpr, HirExprKind, HirFn, HirPattern, HirProgram, HirStmt, HirStmtKind,
    SymbolId, TypeId,
};
use nex_syntax::{BinaryOp, Span, UnaryOp};
use runtime::{
    emit_checked_out_call, emit_checked_status_call, emit_heap_eq, emit_string_lit,
    expr_references_symbol, is_heap_handle_type, lower_heap_builtin, RuntimeFuncIds,
    RuntimeFuncRefs,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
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
    pub elided_checks: usize,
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
        let _arena = runtime::enter_arena_scope();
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
    pub elided_checks: usize,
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
        let _arena = runtime::enter_arena_scope();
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
    pub elided_checks: usize,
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
        let _arena = runtime::enter_arena_scope();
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
    pub elided_checks: usize,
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
        let _arena = runtime::enter_arena_scope();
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
    pub elided_checks: usize,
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
        let _arena = runtime::enter_arena_scope();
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
        let _arena = runtime::enter_arena_scope();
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

#[derive(Debug, Clone, Copy)]
pub(crate) enum ClifVal {
    Scalar(Value),
    AggPtr(Value),
    Unit,
}

impl ClifVal {
    pub(crate) fn expect_scalar(self) -> Result<Value, CraneliftError> {
        match self {
            Self::Scalar(v) => Ok(v),
            Self::AggPtr(_) => Err(CraneliftError::Backend(
                "se esperaba valor escalar, se encontró puntero agregado".to_string(),
            )),
            Self::Unit => Err(CraneliftError::Backend(
                "se esperaba valor escalar, se encontró Unit".to_string(),
            )),
        }
    }

    pub(crate) fn expect_agg_ptr(self) -> Result<Value, CraneliftError> {
        match self {
            Self::AggPtr(p) => Ok(p),
            Self::Scalar(_) => Err(CraneliftError::Backend(
                "se esperaba puntero agregado, se encontró valor escalar".to_string(),
            )),
            Self::Unit => Err(CraneliftError::Backend(
                "se esperaba puntero agregado, se encontró Unit".to_string(),
            )),
        }
    }
}

pub(crate) fn masked_int_imm(ty: TypeId, bits: u64) -> i64 {
    let masked = match ty {
        TypeId::I8 | TypeId::U8 => bits & u64::from(u8::MAX),
        TypeId::I16 | TypeId::U16 => bits & u64::from(u16::MAX),
        TypeId::I32 | TypeId::U32 => bits & u64::from(u32::MAX),
        _ => bits,
    };
    masked as i64
}

pub(crate) fn clif_type(ty: TypeId) -> Result<Type, CraneliftError> {
    match unwrap_future_type(ty) {
        TypeId::I8 | TypeId::U8 | TypeId::Bool => Ok(types::I8),
        TypeId::I16 | TypeId::U16 => Ok(types::I16),
        TypeId::I32 | TypeId::U32 => Ok(types::I32),
        TypeId::I64
        | TypeId::U64
        | TypeId::ListI64
        | TypeId::Bytes
        | TypeId::String
        | TypeId::MapStringI64
        | TypeId::MapStringString => Ok(types::I64),
        TypeId::F32 => Ok(types::F32),
        TypeId::F64 => Ok(types::F64),
        TypeId::Vec4f32 => Ok(types::F32X4),
        TypeId::Vec8u8 => Ok(types::I8X16),
        other => Err(CraneliftError::UnsupportedFeature(format!(
            "tipo '{:?}' no soportado en backend Cranelift",
            other
        ))),
    }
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

fn build_fn_signature<M: Module>(
    module: &M,
    f: &HirFn,
    ptr_type: Type,
) -> Result<cranelift_codegen::ir::Signature, CraneliftError> {
    let mut sig = module.make_signature();
    for (idx, &(_, pty)) in f.params.iter().enumerate() {
        let is_inout = f.param_inouts.get(idx).copied().unwrap_or(false);
        let abi_ty = if is_inout || is_aggregate_type(pty) {
            ptr_type
        } else if unwrap_future_type(pty) == TypeId::Unit {
            types::I8
        } else {
            clif_type(pty)?
        };
        sig.params.push(AbiParam::new(abi_ty));
    }
    sig.params.push(AbiParam::new(ptr_type));
    sig.returns.push(AbiParam::new(types::I64));
    Ok(sig)
}

fn declare_and_define_numeric_module<M: Module>(
    module: &mut M,
    mir: &MirProgram,
    export_all: bool,
    export_target: Option<FnId>,
) -> Result<(DeclaredFns, Vec<String>, usize), CraneliftError> {
    let ptr_type = module.target_config().pointer_type();
    let layouts = LayoutTable::from_hir(&mir.hir);
    let by_id: HashMap<FnId, &HirFn> = mir.hir.functions.iter().map(|f| (f.id, f)).collect();

    let reachable: Option<HashSet<FnId>> = export_target.map(|root| {
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        while let Some(fid) = stack.pop() {
            if !seen.insert(fid) {
                continue;
            }
            if let Some(func) = by_id.get(&fid) {
                for callee in collect_fn_callees(func) {
                    if !seen.contains(&callee) {
                        stack.push(callee);
                    }
                }
            }
        }
        seen
    });

    let is_transitively_native = |root: FnId| -> bool {
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        while let Some(fid) = stack.pop() {
            if !seen.insert(fid) {
                continue;
            }
            let Some(func) = by_id.get(&fid) else {
                return false;
            };
            if !layouts.is_native_fn(func)
                || (export_all && runtime::fn_body_has_unsupported_stmt(&func.body))
            {
                return false;
            }
            for callee in collect_fn_callees(func) {
                if !seen.contains(&callee) {
                    stack.push(callee);
                }
            }
        }
        true
    };

    // 1. Declare all eligible native functions so calls & recursion work seamlessly.
    let mut declared: HashMap<FnId, (FuncId, TypeId)> = HashMap::new();
    let mut native_fns: Vec<&HirFn> = Vec::new();
    let mut exported_symbols: Vec<String> = Vec::new();

    for f in &mir.hir.functions {
        let include = if let Some(ref reach) = reachable {
            reach.contains(&f.id) && layouts.is_native_fn(f)
        } else {
            is_transitively_native(f.id)
        };
        if !include {
            continue;
        }
        let sig = build_fn_signature(module, f, ptr_type)?;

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
        native_fns.push(f);
    }

    let use_heap = runtime::funcs_use_heap(&native_fns);
    let rt_ids = if use_heap {
        Some(RuntimeFuncIds::declare_in(module, ptr_type)?)
    } else {
        None
    };
    let str_data = if use_heap {
        let str_lits = runtime::collect_string_literals(&native_fns);
        runtime::declare_string_data(module, &str_lits)?
    } else {
        HashMap::new()
    };

    // 2. Define every selected native function in the module.
    let mut total_elided_checks: usize = 0;
    let mut ctx = Box::new(module.make_context());
    for f in native_fns {
        let (fid, ret_ty) = declared[&f.id];
        ctx.func.signature = build_fn_signature(module, f, ptr_type)?;

        // Pre-declare FuncRefs for all known native functions inside this function
        let mut callees: HashMap<FnId, (FuncRef, TypeId)> = HashMap::new();
        for (&callee_hir_id, &(callee_fid, callee_ret)) in &declared {
            let fref = module.declare_func_in_func(callee_fid, &mut ctx.func);
            callees.insert(callee_hir_id, (fref, callee_ret));
        }
        let rt_refs = rt_ids.map(|ids| ids.import_into_func(module, &mut ctx.func));
        let mut string_globals: HashMap<String, (GlobalValue, usize)> =
            HashMap::with_capacity(str_data.len());
        for (lit, &(did, len)) in &str_data {
            let gv = module.declare_data_in_func(did, &mut ctx.func);
            string_globals.insert(lit.clone(), (gv, len));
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
                agg_slots: HashMap::new(),
                inout_agg_ptrs: HashMap::new(),
                unit_vars: HashSet::new(),
                hir: &mir.hir,
                layouts: &layouts,
                current_fn_id: f.id,
                current_ret_ty: ret_ty,
                proofs: &mir.proofs,
                in_contract: false,
                elided_checks: 0,
                next_var: 0,
                out_ptr,
                ptr_type,
                callees,
                rt: rt_refs,
                string_globals,
                overflow_bb,
                div_zero_bb,
                loop_stack: Vec::new(),
                terminated: false,
            };

            for (idx, &(sid, pty)) in f.params.iter().enumerate() {
                let is_inout = f.param_inouts.get(idx).copied().unwrap_or(false);
                if is_inout {
                    if is_aggregate_type(pty) {
                        lowerer.inout_agg_ptrs.insert(sid, (block_params[idx], pty));
                    } else {
                        let cty = clif_type(pty)?;
                        lowerer.inout_ptrs.insert(sid, (block_params[idx], cty));
                    }
                } else if is_aggregate_type(pty) {
                    let layout = lowerer.layouts.layout_of(pty)?;
                    let slot = alloc_agg_slot_handle(lowerer.builder, layout);
                    let dst_ptr = lowerer.builder.ins().stack_addr(lowerer.ptr_type, slot, 0);
                    emit_memcpy(lowerer.builder, dst_ptr, block_params[idx], layout.size);
                    lowerer.agg_slots.insert(sid, (slot, pty));
                } else if unwrap_future_type(pty) == TypeId::Unit {
                    lowerer.unit_vars.insert(sid);
                } else {
                    let var = lowerer.declare_var(sid, pty)?;
                    lowerer.builder.def_var(var, block_params[idx]);
                }
            }

            // Enforce `requires(...)` preconditions at function entry (always checked!)
            // so proof-driven check elision inside `f.body` remains 100% sound on direct calls.
            lowerer.in_contract = true;
            for req in &f.requires {
                let rv = lowerer.lower_expr(req)?;
                let ok_bb = lowerer.builder.create_block();
                lowerer.builder.ins().brif(rv, ok_bb, &[], overflow_bb, &[]);
                lowerer.builder.switch_to_block(ok_bb);
                lowerer.builder.seal_block(ok_bb);
            }
            lowerer.in_contract = false;

            lowerer.lower_stmts(&f.body)?;
            total_elided_checks += lowerer.elided_checks;
            if !lowerer.terminated {
                if is_aggregate_type(ret_ty) {
                    let layout = lowerer.layouts.layout_of(ret_ty)?;
                    emit_memzero(lowerer.builder, out_ptr, layout.size);
                } else if unwrap_future_type(ret_ty) != TypeId::Unit {
                    let default_val = match unwrap_future_type(ret_ty) {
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

    Ok((declared, exported_symbols, total_elided_checks))
}

/// Native AOT relocatable object file (COFF `.obj` on Windows, ELF `.o` on Linux, Mach-O `.o` on macOS)
/// emitted directly by `nex-cranelift` without invoking `rustc`.
#[derive(Debug, Clone)]
pub struct EmittedObject {
    pub bytes: Vec<u8>,
    pub exported_symbols: Vec<String>,
    pub target_triple: String,
    pub compile_us: f64,
    pub elided_checks: usize,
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

    let (_, exported_symbols, elided_checks) =
        declare_and_define_numeric_module(&mut module, mir, true, None)?;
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
        elided_checks,
    })
}

/// Compiles a complete NEXARY program (functions + top-level `main_stmts`) directly into a
/// standalone executable host object file (`.obj`/`.o`) exporting a C-ABI `main() -> i32`
/// entry point ready to link against `libnex_rt` (`nex_ffi`) without invoking `rustc`.
#[inline(never)]
pub fn emit_executable_object_bytes(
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
    let ptr_type = module.target_config().pointer_type();
    let layouts = LayoutTable::from_hir(&mir.hir);
    let by_id: HashMap<FnId, &HirFn> = mir.hir.functions.iter().map(|f| (f.id, f)).collect();

    let has_main_stmts = !mir.hir.main_stmts.is_empty();
    let mut seed_fns: Vec<FnId> = Vec::new();
    if has_main_stmts {
        collect_stmts_callees(&mir.hir.main_stmts, &mut seed_fns);
    } else if let Some(main_fn) = mir.hir.functions.iter().find(|f| f.name == "main") {
        seed_fns.push(main_fn.id);
    } else {
        return Err(CraneliftError::UnsupportedFeature(
            "el programa no tiene sentencias top-level ni función 'main' ejecutable".to_string(),
        ));
    }

    // Collect transitive closure of called functions.
    let mut reachable = HashSet::new();
    let mut stack = seed_fns;
    while let Some(fid) = stack.pop() {
        if !reachable.insert(fid) {
            continue;
        }
        if let Some(func) = by_id.get(&fid) {
            for callee in collect_fn_callees(func) {
                if !reachable.contains(&callee) {
                    stack.push(callee);
                }
            }
        }
    }

    let mut declared: HashMap<FnId, (FuncId, TypeId)> = HashMap::new();
    let mut native_fns: Vec<&HirFn> = Vec::new();
    let mut exported_symbols: Vec<String> = Vec::new();
    for f in &mir.hir.functions {
        if !reachable.contains(&f.id) {
            continue;
        }
        if !layouts.is_native_fn(f) {
            return Err(CraneliftError::UnsupportedFeature(format!(
                "función '{}' usa tipos no soportados por --native-fast",
                f.name
            )));
        }
        let sig = build_fn_signature(&module, f, ptr_type)?;
        let sym_name = format!("nex_fn_{}", f.id.0);
        let fid = module
            .declare_function(&sym_name, Linkage::Local, &sig)
            .map_err(|e| CraneliftError::Backend(e.to_string()))?;
        declared.insert(f.id, (fid, f.return_type));
        native_fns.push(f);
    }

    // Always declare runtime helpers in executable mode so arena lifecycle & print work seamlessly.
    let rt_ids = RuntimeFuncIds::declare_in(&mut module, ptr_type)?;
    let str_lits = runtime::collect_string_literals_with_extra(&native_fns, &mir.hir.main_stmts);
    let str_data = runtime::declare_string_data(&mut module, &str_lits)?;

    // Define all reachable functions.
    let mut total_elided_checks: usize = 0;
    let mut ctx = Box::new(module.make_context());
    for f in &native_fns {
        let (fid, ret_ty) = declared[&f.id];
        ctx.func.signature = build_fn_signature(&module, f, ptr_type)?;

        let mut callees: HashMap<FnId, (FuncRef, TypeId)> = HashMap::new();
        for (&callee_hir_id, &(callee_fid, callee_ret)) in &declared {
            let fref = module.declare_func_in_func(callee_fid, &mut ctx.func);
            callees.insert(callee_hir_id, (fref, callee_ret));
        }
        let rt_refs = rt_ids.import_into_func(&mut module, &mut ctx.func);
        let mut string_globals: HashMap<String, (GlobalValue, usize)> =
            HashMap::with_capacity(str_data.len());
        for (lit, &(did, len)) in &str_data {
            let gv = module.declare_data_in_func(did, &mut ctx.func);
            string_globals.insert(lit.clone(), (gv, len));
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
                agg_slots: HashMap::new(),
                inout_agg_ptrs: HashMap::new(),
                unit_vars: HashSet::new(),
                hir: &mir.hir,
                layouts: &layouts,
                current_fn_id: f.id,
                current_ret_ty: ret_ty,
                proofs: &mir.proofs,
                in_contract: false,
                elided_checks: 0,
                next_var: 0,
                out_ptr,
                ptr_type,
                callees,
                rt: Some(rt_refs),
                string_globals,
                overflow_bb,
                div_zero_bb,
                loop_stack: Vec::new(),
                terminated: false,
            };

            for (idx, &(sid, pty)) in f.params.iter().enumerate() {
                let is_inout = f.param_inouts.get(idx).copied().unwrap_or(false);
                if is_inout {
                    if is_aggregate_type(pty) {
                        lowerer.inout_agg_ptrs.insert(sid, (block_params[idx], pty));
                    } else {
                        let cty = clif_type(pty)?;
                        lowerer.inout_ptrs.insert(sid, (block_params[idx], cty));
                    }
                } else if is_aggregate_type(pty) {
                    let layout = lowerer.layouts.layout_of(pty)?;
                    let slot = alloc_agg_slot_handle(lowerer.builder, layout);
                    let dst_ptr = lowerer.builder.ins().stack_addr(lowerer.ptr_type, slot, 0);
                    emit_memcpy(lowerer.builder, dst_ptr, block_params[idx], layout.size);
                    lowerer.agg_slots.insert(sid, (slot, pty));
                } else if unwrap_future_type(pty) == TypeId::Unit {
                    lowerer.unit_vars.insert(sid);
                } else {
                    let var = lowerer.declare_var(sid, pty)?;
                    lowerer.builder.def_var(var, block_params[idx]);
                }
            }

            lowerer.in_contract = true;
            for req in &f.requires {
                let rv = lowerer.lower_expr(req)?;
                let ok_bb = lowerer.builder.create_block();
                lowerer.builder.ins().brif(rv, ok_bb, &[], overflow_bb, &[]);
                lowerer.builder.switch_to_block(ok_bb);
                lowerer.builder.seal_block(ok_bb);
            }
            lowerer.in_contract = false;

            lowerer.lower_stmts(&f.body)?;
            total_elided_checks += lowerer.elided_checks;
            if !lowerer.terminated {
                if is_aggregate_type(ret_ty) {
                    let layout = lowerer.layouts.layout_of(ret_ty)?;
                    emit_memzero(lowerer.builder, out_ptr, layout.size);
                } else if unwrap_future_type(ret_ty) != TypeId::Unit {
                    let default_val = match unwrap_future_type(ret_ty) {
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

    // Define internal `__nex_entry_main(out_ptr: *mut i64) -> i64`.
    let mut entry_sig = module.make_signature();
    entry_sig.params.push(AbiParam::new(ptr_type));
    entry_sig.returns.push(AbiParam::new(types::I64));
    let entry_fid = module
        .declare_function("__nex_entry_main", Linkage::Local, &entry_sig)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;

    ctx.func.signature = entry_sig;
    let mut callees: HashMap<FnId, (FuncRef, TypeId)> = HashMap::new();
    for (&callee_hir_id, &(callee_fid, callee_ret)) in &declared {
        let fref = module.declare_func_in_func(callee_fid, &mut ctx.func);
        callees.insert(callee_hir_id, (fref, callee_ret));
    }
    let rt_refs = rt_ids.import_into_func(&mut module, &mut ctx.func);
    let mut string_globals: HashMap<String, (GlobalValue, usize)> =
        HashMap::with_capacity(str_data.len());
    for (lit, &(did, len)) in &str_data {
        let gv = module.declare_data_in_func(did, &mut ctx.func);
        string_globals.insert(lit.clone(), (gv, len));
    }
    let mut fb_ctx = Box::new(FunctionBuilderContext::new());
    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
        let entry_bb = builder.create_block();
        let overflow_bb = builder.create_block();
        let div_zero_bb = builder.create_block();
        builder.append_block_params_for_function_params(entry_bb);
        builder.switch_to_block(entry_bb);
        builder.seal_block(entry_bb);
        let out_ptr = builder.block_params(entry_bb)[0];

        let mut lowerer = Lowerer {
            builder: &mut builder,
            vars: HashMap::new(),
            var_types: HashMap::new(),
            inout_ptrs: HashMap::new(),
            agg_slots: HashMap::new(),
            inout_agg_ptrs: HashMap::new(),
            unit_vars: HashSet::new(),
            hir: &mir.hir,
            layouts: &layouts,
            current_fn_id: FnId(u32::MAX),
            current_ret_ty: TypeId::Unit,
            proofs: &mir.proofs,
            in_contract: false,
            elided_checks: 0,
            next_var: 0,
            out_ptr,
            ptr_type,
            callees,
            rt: Some(rt_refs),
            string_globals,
            overflow_bb,
            div_zero_bb,
            loop_stack: Vec::new(),
            terminated: false,
        };

        if has_main_stmts {
            lowerer.lower_stmts(&mir.hir.main_stmts)?;
        } else if let Some(main_fn) = mir.hir.functions.iter().find(|f| f.name == "main") {
            let &(fref, _) = lowerer
                .callees
                .get(&main_fn.id)
                .ok_or_else(|| CraneliftError::Backend("función main no declarada".to_string()))?;
            let inst = lowerer.builder.ins().call(fref, &[out_ptr]);
            let st = lowerer.builder.inst_results(inst)[0];
            lowerer.builder.ins().return_(&[st]);
            lowerer.terminated = true;
        }
        total_elided_checks += lowerer.elided_checks;

        if !lowerer.terminated {
            let ok = lowerer.builder.ins().iconst(types::I64, STATUS_OK);
            lowerer.builder.ins().return_(&[ok]);
        }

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
        .define_function(entry_fid, &mut ctx)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    module.clear_context(&mut ctx);

    // Emit C-ABI `main() -> i32` wrapper that initializes/tears down the thread-local arena.
    let mut main_sig = module.make_signature();
    main_sig.returns.push(AbiParam::new(types::I32));
    let main_fid = module
        .declare_function("main", Linkage::Export, &main_sig)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    exported_symbols.push("main".to_string());

    ctx.func.signature = main_sig;
    let enter_ref = module.declare_func_in_func(rt_ids.enter_arena, &mut ctx.func);
    let exit_ref = module.declare_func_in_func(rt_ids.exit_arena, &mut ctx.func);
    let entry_ref = module.declare_func_in_func(entry_fid, &mut ctx.func);
    let mut main_fb_ctx = Box::new(FunctionBuilderContext::new());
    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, &mut main_fb_ctx);
        let bb = builder.create_block();
        builder.switch_to_block(bb);
        builder.seal_block(bb);

        builder.ins().call(enter_ref, &[]);
        let slot =
            builder.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
        let out_addr = builder.ins().stack_addr(ptr_type, slot, 0);
        let call_inst = builder.ins().call(entry_ref, &[out_addr]);
        let status = builder.inst_results(call_inst)[0];
        builder.ins().call(exit_ref, &[]);

        let ok_c = builder.ins().iconst(types::I64, STATUS_OK);
        let is_ok = builder.ins().icmp(IntCC::Equal, status, ok_c);
        let zero32 = builder.ins().iconst(types::I32, 0);
        let one32 = builder.ins().iconst(types::I32, 1);
        let exit_code = builder.ins().select(is_ok, zero32, one32);
        builder.ins().return_(&[exit_code]);
        builder.finalize();
    }
    module
        .define_function(main_fid, &mut ctx)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    module.clear_context(&mut ctx);

    // Emit CRT-free OS entry point `nex_crt_entry() -> !` (used with `/ENTRY:nex_crt_entry` on
    // Windows `lld-link` so native executables link directly against `nex_ffi.dll.lib` with zero
    // MSVC CRT/SDK dependencies in ~20 ms!).
    let crt_sig = module.make_signature();
    let crt_fid = module
        .declare_function("nex_crt_entry", Linkage::Export, &crt_sig)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    exported_symbols.push("nex_crt_entry".to_string());

    ctx.func.signature = crt_sig;
    let main_ref = module.declare_func_in_func(main_fid, &mut ctx.func);
    let exit_proc_ref = module.declare_func_in_func(rt_ids.exit_process, &mut ctx.func);
    let mut crt_fb_ctx = Box::new(FunctionBuilderContext::new());
    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, &mut crt_fb_ctx);
        let bb = builder.create_block();
        builder.switch_to_block(bb);
        builder.seal_block(bb);
        let inst = builder.ins().call(main_ref, &[]);
        let code = builder.inst_results(inst)[0];
        builder.ins().call(exit_proc_ref, &[code]);
        builder.ins().return_(&[]);
        builder.finalize();
    }
    module
        .define_function(crt_fid, &mut ctx)
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;
    module.clear_context(&mut ctx);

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
        elided_checks: total_elided_checks,
    })
}

fn compile_target_fn(
    mir: &MirProgram,
    fn_name: &str,
    expected_params: &[TypeId],
    expected_ret: TypeId,
) -> Result<(JITModule, *const u8, f64, usize), CraneliftError> {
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
    let mut jit_builder = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    runtime::register_runtime_symbols(&mut jit_builder);
    let mut module = JITModule::new(jit_builder);

    let (declared, _, elided_checks) =
        declare_and_define_numeric_module(&mut module, mir, false, Some(target_hir.id))?;
    module
        .finalize_definitions()
        .map_err(|e| CraneliftError::Backend(e.to_string()))?;

    let (target_fid, _) = declared[&target_hir.id];
    let code_ptr = module.get_finalized_function(target_fid);
    let compile_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
    Ok((module, code_ptr, compile_us, elided_checks))
}

/// Compiles a `fn() -> i64` (plus any helper/recursive numeric functions it calls) to native code.
pub fn compile_nullary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledNullaryI64, CraneliftError> {
    let (module, code_ptr, compile_us, elided_checks) =
        compile_target_fn(mir, fn_name, &[], TypeId::I64)?;
    Ok(CompiledNullaryI64 {
        _module: module,
        code_ptr,
        compile_us,
        elided_checks,
    })
}

/// Compiles a `fn(x: i64) -> i64` (plus any helper/recursive numeric functions it calls) to native code.
pub fn compile_unary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledUnaryI64, CraneliftError> {
    let (module, code_ptr, compile_us, elided_checks) =
        compile_target_fn(mir, fn_name, &[TypeId::I64], TypeId::I64)?;
    Ok(CompiledUnaryI64 {
        _module: module,
        code_ptr,
        compile_us,
        elided_checks,
    })
}

/// Compiles a `fn(a: i64, b: i64) -> i64` (plus helper/recursive numeric functions) to native code.
pub fn compile_binary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledBinaryI64, CraneliftError> {
    let (module, code_ptr, compile_us, elided_checks) =
        compile_target_fn(mir, fn_name, &[TypeId::I64, TypeId::I64], TypeId::I64)?;
    Ok(CompiledBinaryI64 {
        _module: module,
        code_ptr,
        compile_us,
        elided_checks,
    })
}

/// Compiles a `fn(a: i64, b: i64, c: i64) -> i64` directly to native machine code.
pub fn compile_ternary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledTernaryI64, CraneliftError> {
    let (module, code_ptr, compile_us, elided_checks) = compile_target_fn(
        mir,
        fn_name,
        &[TypeId::I64, TypeId::I64, TypeId::I64],
        TypeId::I64,
    )?;
    Ok(CompiledTernaryI64 {
        _module: module,
        code_ptr,
        compile_us,
        elided_checks,
    })
}

/// Compiles a `fn(a: i64, b: i64, c: i64, d: i64) -> i64` directly to native machine code.
pub fn compile_quaternary_i64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledQuaternaryI64, CraneliftError> {
    let (module, code_ptr, compile_us, elided_checks) = compile_target_fn(
        mir,
        fn_name,
        &[TypeId::I64, TypeId::I64, TypeId::I64, TypeId::I64],
        TypeId::I64,
    )?;
    Ok(CompiledQuaternaryI64 {
        _module: module,
        code_ptr,
        compile_us,
        elided_checks,
    })
}

/// Compiles a `fn(x: f64) -> f64` (IEEE-754 binary64, zero fast-math) directly to native code.
pub fn compile_unary_f64_fn(
    mir: &MirProgram,
    fn_name: &str,
) -> Result<CompiledUnaryF64, CraneliftError> {
    let (module, code_ptr, compile_us, _) =
        compile_target_fn(mir, fn_name, &[TypeId::F64], TypeId::F64)?;
    Ok(CompiledUnaryF64 {
        _module: module,
        code_ptr,
        compile_us,
    })
}

pub(crate) struct Lowerer<'a, 'b> {
    pub(crate) builder: &'a mut FunctionBuilder<'b>,
    pub(crate) vars: HashMap<SymbolId, Variable>,
    pub(crate) var_types: HashMap<SymbolId, Type>,
    pub(crate) inout_ptrs: HashMap<SymbolId, (Value, Type)>,
    pub(crate) agg_slots: HashMap<SymbolId, (StackSlot, TypeId)>,
    pub(crate) inout_agg_ptrs: HashMap<SymbolId, (Value, TypeId)>,
    pub(crate) unit_vars: HashSet<SymbolId>,
    pub(crate) hir: &'a HirProgram,
    pub(crate) layouts: &'a LayoutTable,
    pub(crate) current_fn_id: FnId,
    pub(crate) current_ret_ty: TypeId,
    pub(crate) proofs: &'a ProofAnnotations,
    pub(crate) in_contract: bool,
    pub(crate) elided_checks: usize,
    pub(crate) next_var: u32,
    pub(crate) out_ptr: Value,
    pub(crate) ptr_type: Type,
    pub(crate) callees: HashMap<FnId, (FuncRef, TypeId)>,
    pub(crate) rt: Option<RuntimeFuncRefs>,
    pub(crate) string_globals: HashMap<String, (GlobalValue, usize)>,
    pub(crate) overflow_bb: Block,
    pub(crate) div_zero_bb: Block,
    pub(crate) loop_stack: Vec<(Block, Block)>,
    pub(crate) terminated: bool,
}

impl<'a, 'b> Lowerer<'a, 'b> {
    fn arith_elided(&self, span: Span) -> bool {
        !self.in_contract && self.proofs.is_arith_proven_safe(self.current_fn_id, span)
    }

    fn div_elided(&self, span: Span) -> bool {
        !self.in_contract && self.proofs.is_div_proven_safe(self.current_fn_id, span)
    }

    fn index_elided(&self, span: Span) -> bool {
        !self.in_contract && self.proofs.is_index_proven_safe(self.current_fn_id, span)
    }

    pub(crate) fn declare_var(
        &mut self,
        sym: SymbolId,
        ty: TypeId,
    ) -> Result<Variable, CraneliftError> {
        let cty = clif_type(ty)?;
        let v = Variable::from_u32(self.next_var);
        self.next_var += 1;
        self.builder.declare_var(v, cty);
        self.vars.insert(sym, v);
        self.var_types.insert(sym, cty);
        Ok(v)
    }

    fn struct_display_name(&self, sid: nex_sema::StructId) -> &str {
        self.hir
            .structs
            .iter()
            .find(|s| s.id == sid)
            .map_or("<struct>", |s| s.name.as_str())
    }

    fn lookup_agg_ptr(&mut self, sym: &SymbolId) -> Result<Value, CraneliftError> {
        if let Some(&(ptr, _)) = self.inout_agg_ptrs.get(sym) {
            Ok(ptr)
        } else if let Some(&(slot, _)) = self.agg_slots.get(sym) {
            Ok(self.builder.ins().stack_addr(self.ptr_type, slot, 0))
        } else {
            Err(CraneliftError::Backend(
                "variable agregada no encontrada en lowering".to_string(),
            ))
        }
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
                let val = self.lower_expr_val(expr)?;
                if unwrap_future_type(*ty) == TypeId::Unit {
                    self.unit_vars.insert(*symbol);
                } else if is_aggregate_type(*ty) {
                    let layout = self.layouts.layout_of(*ty)?;
                    let slot = if let Some(&(existing, _)) = self.agg_slots.get(symbol) {
                        existing
                    } else {
                        let s = alloc_agg_slot_handle(self.builder, layout);
                        self.agg_slots.insert(*symbol, (s, *ty));
                        s
                    };
                    let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                    emit_memcpy(self.builder, dst_ptr, val.expect_agg_ptr()?, layout.size);
                } else {
                    let var = if let Some(&existing) = self.vars.get(symbol) {
                        existing
                    } else {
                        self.declare_var(*symbol, *ty)?
                    };
                    self.builder.def_var(var, val.expect_scalar()?);
                }
            }
            HirStmtKind::Assign { symbol, expr } => {
                // Perceus FBIP in-place fast path for owned variable updates (`xs = append(xs, v)`, etc.)
                if let (Some(rt), Some(&var)) = (self.rt, self.vars.get(symbol)) {
                    let fbip_res = match &expr.kind {
                        HirExprKind::Builtin {
                            op: BuiltinOp::Append,
                            args,
                        } if args.len() == 2
                            && args[0].ty == TypeId::ListI64
                            && matches!(args[0].kind, HirExprKind::Var(s) if s == *symbol)
                            && !expr_references_symbol(&args[1], *symbol) =>
                        {
                            let h = self.builder.use_var(var);
                            let v = self.lower_expr(&args[1])?;
                            let inst = self.builder.ins().call(rt.list_push_inplace, &[h, v]);
                            Some(self.builder.inst_results(inst)[0])
                        }
                        HirExprKind::Builtin {
                            op: BuiltinOp::BytesPushU8,
                            args,
                        } if args.len() == 2
                            && matches!(args[0].kind, HirExprKind::Var(s) if s == *symbol)
                            && !expr_references_symbol(&args[1], *symbol) =>
                        {
                            let h = self.builder.use_var(var);
                            let b = self.lower_expr(&args[1])?;
                            let inst = self.builder.ins().call(rt.bytes_push_u8_inplace, &[h, b]);
                            Some(self.builder.inst_results(inst)[0])
                        }
                        HirExprKind::Binary {
                            op: BinaryOp::Add,
                            left,
                            right,
                        } if left.ty == TypeId::String
                            && matches!(left.kind, HirExprKind::Var(s) if s == *symbol)
                            && !expr_references_symbol(right, *symbol) =>
                        {
                            let h = self.builder.use_var(var);
                            let r = self.lower_expr(right)?;
                            let inst = self.builder.ins().call(rt.str_append_inplace, &[h, r]);
                            Some(self.builder.inst_results(inst)[0])
                        }
                        _ => None,
                    };
                    if let Some(new_h) = fbip_res {
                        self.builder.def_var(var, new_h);
                        return Ok(());
                    }
                }
                let val = self.lower_expr_val(expr)?;
                if let Some(&(ptr, ty)) = self.inout_agg_ptrs.get(symbol) {
                    let layout = self.layouts.layout_of(ty)?;
                    emit_memcpy(self.builder, ptr, val.expect_agg_ptr()?, layout.size);
                } else if let Some(&(slot, ty)) = self.agg_slots.get(symbol) {
                    let layout = self.layouts.layout_of(ty)?;
                    let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                    emit_memcpy(self.builder, dst_ptr, val.expect_agg_ptr()?, layout.size);
                } else if let Some(&(ptr, _)) = self.inout_ptrs.get(symbol) {
                    self.builder
                        .ins()
                        .store(MemFlags::new(), val.expect_scalar()?, ptr, 0);
                } else if self.unit_vars.contains(symbol) {
                    // no-op
                } else {
                    let var = *self.vars.get(symbol).ok_or_else(|| {
                        CraneliftError::Backend("variable no declarada en lowering".to_string())
                    })?;
                    self.builder.def_var(var, val.expect_scalar()?);
                }
            }
            HirStmtKind::IndexAssign {
                symbol,
                target_ty,
                index,
                expr,
            } if *target_ty == TypeId::ListI64 => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend(
                        "runtime heap no inicializado para IndexAssign".to_string(),
                    )
                })?;
                let h = if let Some(&(ptr, cty)) = self.inout_ptrs.get(symbol) {
                    self.builder.ins().load(cty, MemFlags::new(), ptr, 0)
                } else {
                    let var = *self.vars.get(symbol).ok_or_else(|| {
                        CraneliftError::Backend(
                            "variable de lista no declarada en IndexAssign".to_string(),
                        )
                    })?;
                    self.builder.use_var(var)
                };
                let idx = self.lower_expr(index)?;
                let val = self.lower_expr(expr)?;
                if self.index_elided(stmt.span) {
                    self.elided_checks += 1;
                    self.builder
                        .ins()
                        .call(rt.list_set_unchecked, &[h, idx, val]);
                } else {
                    emit_checked_status_call(self, rt.list_set, &[h, idx, val]);
                }
            }
            HirStmtKind::IndexAssign {
                symbol,
                target_ty,
                index,
                expr,
            } if matches!(*target_ty, TypeId::MapStringI64 | TypeId::MapStringString) => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend(
                        "runtime heap no inicializado para IndexAssign en Map".to_string(),
                    )
                })?;
                let h = if let Some(&(ptr, cty)) = self.inout_ptrs.get(symbol) {
                    self.builder.ins().load(cty, MemFlags::new(), ptr, 0)
                } else {
                    let var = *self.vars.get(symbol).ok_or_else(|| {
                        CraneliftError::Backend(
                            "variable Map no declarada en IndexAssign".to_string(),
                        )
                    })?;
                    self.builder.use_var(var)
                };
                let k = self.lower_expr(index)?;
                let v = self.lower_expr(expr)?;
                let fref = if *target_ty == TypeId::MapStringI64 {
                    rt.map_i64_set
                } else {
                    rt.map_str_set
                };
                let inst = self.builder.ins().call(fref, &[h, k, v]);
                let new_h = self.builder.inst_results(inst)[0];
                if let Some(&(ptr, _)) = self.inout_ptrs.get(symbol) {
                    self.builder.ins().store(MemFlags::new(), new_h, ptr, 0);
                } else if let Some(&var) = self.vars.get(symbol) {
                    self.builder.def_var(var, new_h);
                }
            }
            HirStmtKind::For {
                var, iter, body, ..
            } if iter.ty == TypeId::ListI64 => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend("runtime heap no inicializado para for".to_string())
                })?;
                let h = self.lower_expr(iter)?;
                let len_inst = self.builder.ins().call(rt.list_len, &[h]);
                let len_v = self.builder.inst_results(len_inst)[0];
                let idx_var = self.declare_tmp_i64();
                let zero = self.builder.ins().iconst(types::I64, 0);
                self.builder.def_var(idx_var, zero);
                let elem_var = if let Some(&existing) = self.vars.get(var) {
                    existing
                } else {
                    self.declare_var(*var, TypeId::I64)?
                };
                self.builder.def_var(elem_var, zero);

                let header_bb = self.builder.create_block();
                let body_bb = self.builder.create_block();
                let step_bb = self.builder.create_block();
                let exit_bb = self.builder.create_block();

                self.builder.ins().jump(header_bb, &[]);
                self.builder.switch_to_block(header_bb);
                let cur_idx = self.builder.use_var(idx_var);
                let cond = self
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThan, cur_idx, len_v);
                self.builder.ins().brif(cond, body_bb, &[], exit_bb, &[]);

                self.builder.switch_to_block(body_bb);
                self.builder.seal_block(body_bb);
                let elem_val = emit_checked_out_call(self, rt.list_get, &[h, cur_idx], types::I64);
                self.builder.def_var(elem_var, elem_val);
                self.terminated = false;
                self.loop_stack.push((step_bb, exit_bb));
                self.lower_stmts(body)?;
                self.loop_stack.pop();
                if !self.terminated {
                    self.builder.ins().jump(step_bb, &[]);
                }

                self.builder.switch_to_block(step_bb);
                self.builder.seal_block(step_bb);
                let cur2 = self.builder.use_var(idx_var);
                let next = self.builder.ins().iadd_imm(cur2, 1);
                self.builder.def_var(idx_var, next);
                self.builder.ins().jump(header_bb, &[]);

                self.builder.seal_block(header_bb);
                self.builder.switch_to_block(exit_bb);
                self.builder.seal_block(exit_bb);
                self.terminated = false;
            }
            HirStmtKind::FieldAssign {
                symbol,
                struct_id,
                field,
                expr,
            } => {
                let (off, fty) = self
                    .layouts
                    .struct_layout(*struct_id)?
                    .field_by_name(field)
                    .ok_or_else(|| {
                        CraneliftError::Backend(format!(
                            "campo '{}.{}' no encontrado en layout",
                            self.struct_display_name(*struct_id),
                            field
                        ))
                    })?;
                let dst_ptr = self.lookup_agg_ptr(symbol)?;
                let val = self.lower_expr_val(expr)?;
                aggregates::store_to_mem(self, dst_ptr, off, fty, val)?;
            }
            HirStmtKind::Scope(body) => {
                self.lower_stmts(body)?;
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
            HirStmtKind::Match { scrutinee, arms } if self.layouts.is_native_type(scrutinee.ty) => {
                let sc = self.lower_expr_val(scrutinee)?;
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
                            predeclare_pattern_bindings(self, &arm.pattern, scrutinee.ty)?;
                            let cond = lower_pattern_match(self, sc, &arm.pattern, scrutinee.ty)?;
                            self.builder.ins().brif(cond, arm_bb, &[], next_bb, &[]);
                        }
                        (false, Some(g)) => {
                            predeclare_pattern_bindings(self, &arm.pattern, scrutinee.ty)?;
                            let cond = lower_pattern_match(self, sc, &arm.pattern, scrutinee.ty)?;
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
                let val = self.lower_expr_val(expr)?;
                aggregates::store_to_mem(self, self.out_ptr, 0, expr.ty, val)?;
                let ok = self.builder.ins().iconst(types::I64, STATUS_OK);
                self.builder.ins().return_(&[ok]);
                self.terminated = true;
            }
            HirStmtKind::Return(None) => {
                let ok = self.builder.ins().iconst(types::I64, STATUS_OK);
                self.builder.ins().return_(&[ok]);
                self.terminated = true;
            }
            HirStmtKind::Print(expr) => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend("runtime heap no inicializado para print".to_string())
                })?;
                let val = self.lower_expr_val(expr)?;
                let ty = unwrap_future_type(expr.ty);
                match ty {
                    TypeId::I64 => {
                        let s = val.expect_scalar()?;
                        self.builder.ins().call(rt.print_i64, &[s]);
                    }
                    TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                        let s = self.widen_to_i64(val.expect_scalar()?, ty);
                        self.builder.ins().call(rt.print_i64, &[s]);
                    }
                    TypeId::U64 => {
                        let s = val.expect_scalar()?;
                        self.builder.ins().call(rt.print_u64, &[s]);
                    }
                    TypeId::U8 | TypeId::U16 | TypeId::U32 => {
                        let s = self.builder.ins().uextend(types::I64, val.expect_scalar()?);
                        self.builder.ins().call(rt.print_u64, &[s]);
                    }
                    TypeId::F64 => {
                        let s = val.expect_scalar()?;
                        self.builder.ins().call(rt.print_f64, &[s]);
                    }
                    TypeId::F32 => {
                        let s = self
                            .builder
                            .ins()
                            .fpromote(types::F64, val.expect_scalar()?);
                        self.builder.ins().call(rt.print_f64, &[s]);
                    }
                    TypeId::Bool => {
                        let s = val.expect_scalar()?;
                        self.builder.ins().call(rt.print_bool, &[s]);
                    }
                    TypeId::String => {
                        let s = val.expect_scalar()?;
                        self.builder.ins().call(rt.print_str, &[s]);
                    }
                    _ if is_result_type(ty) => {
                        let rl = self.layouts.result_layout(ty)?;
                        let ptr = val.expect_agg_ptr()?;
                        let tag = self.builder.ins().load(types::I8, MemFlags::new(), ptr, 0);
                        let is_ok = self.builder.ins().icmp_imm(IntCC::Equal, tag, 0);
                        let ok_bb = self.builder.create_block();
                        let err_bb = self.builder.create_block();
                        let done_bb = self.builder.create_block();
                        self.builder.ins().brif(is_ok, ok_bb, &[], err_bb, &[]);

                        self.builder.switch_to_block(ok_bb);
                        self.builder.seal_block(ok_bb);
                        let ok_v =
                            aggregates::load_from_mem(self, ptr, rl.payload_offset, rl.ok_ty)?;
                        match rl.ok_ty {
                            TypeId::I64 => {
                                let sv = ok_v.expect_scalar()?;
                                self.builder.ins().call(rt.print_i64, &[sv]);
                            }
                            TypeId::String => {
                                let sv = ok_v.expect_scalar()?;
                                self.builder.ins().call(rt.print_str, &[sv]);
                            }
                            TypeId::Bool => {
                                let sv = ok_v.expect_scalar()?;
                                self.builder.ins().call(rt.print_bool, &[sv]);
                            }
                            _ => {}
                        }
                        self.builder.ins().jump(done_bb, &[]);

                        self.builder.switch_to_block(err_bb);
                        self.builder.seal_block(err_bb);
                        let err_v = aggregates::load_from_mem(
                            self,
                            ptr,
                            rl.payload_offset,
                            TypeId::String,
                        )?;
                        let ev = err_v.expect_scalar()?;
                        self.builder.ins().call(rt.print_str, &[ev]);
                        self.builder.ins().jump(done_bb, &[]);

                        self.builder.switch_to_block(done_bb);
                        self.builder.seal_block(done_bb);
                    }
                    other => {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "print sobre '{}' no soportado en backend Cranelift",
                            other.display_name()
                        )));
                    }
                }
            }
            HirStmtKind::Expr(expr) => {
                let _ = self.lower_expr_val(expr)?;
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
                let lv = self.lower_expr_val(left)?;
                let rv = self.lower_expr_val(right)?;
                let is_eq = if is_aggregate_type(left.ty) {
                    emit_agg_eq(self, lv.expect_agg_ptr()?, rv.expect_agg_ptr()?, left.ty)?
                } else if left.ty == TypeId::Unit {
                    self.builder.ins().iconst(types::I8, 1)
                } else if is_heap_handle_type(left.ty) {
                    emit_heap_eq(self, lv.expect_scalar()?, rv.expect_scalar()?, left.ty)?
                } else {
                    let ls = lv.expect_scalar()?;
                    let rs = rv.expect_scalar()?;
                    match left.ty {
                        TypeId::Vec4f32 => simd::emit_vec4f32_eq(self, ls, rs),
                        TypeId::Vec8u8 => simd::emit_vec8u8_eq(self, ls, rs),
                        TypeId::F32 | TypeId::F64 => {
                            self.builder.ins().fcmp(FloatCC::Equal, ls, rs)
                        }
                        ty if ty.is_int() || ty == TypeId::Bool => {
                            self.builder.ins().icmp(IntCC::Equal, ls, rs)
                        }
                        other => {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "assert_eq sobre '{}' no soportado en backend Cranelift",
                                other.display_name()
                            )));
                        }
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

    pub(crate) fn lower_expr(&mut self, expr: &HirExpr) -> Result<Value, CraneliftError> {
        self.lower_expr_val(expr)?.expect_scalar()
    }

    #[inline(never)]
    fn lower_expr_val(&mut self, expr: &HirExpr) -> Result<ClifVal, CraneliftError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                let cty = clif_type(expr.ty)?;
                Ok(ClifVal::Scalar(
                    self.builder
                        .ins()
                        .iconst(cty, masked_int_imm(expr.ty, *v as u64)),
                ))
            }
            HirExprKind::UIntLit(v) => {
                let cty = clif_type(expr.ty)?;
                Ok(ClifVal::Scalar(
                    self.builder.ins().iconst(cty, masked_int_imm(expr.ty, *v)),
                ))
            }
            HirExprKind::FloatLit(bits) => Ok(ClifVal::Scalar(
                self.builder.ins().f64const(f64::from_bits(*bits)),
            )),
            HirExprKind::Float32Lit(bits) => Ok(ClifVal::Scalar(
                self.builder.ins().f32const(f32::from_bits(*bits)),
            )),
            HirExprKind::BoolLit(b) => Ok(ClifVal::Scalar(
                self.builder.ins().iconst(types::I8, i64::from(*b)),
            )),
            HirExprKind::StringLit(s) => Ok(ClifVal::Scalar(emit_string_lit(self, s)?)),
            HirExprKind::ListLit(elems) if expr.ty == TypeId::ListI64 => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend("runtime heap no inicializado para ListLit".to_string())
                })?;
                let inst = self.builder.ins().call(rt.list_new, &[]);
                let mut h = self.builder.inst_results(inst)[0];
                for el in elems {
                    let v = self.lower_expr(el)?;
                    let push_inst = self.builder.ins().call(rt.list_push_inplace, &[h, v]);
                    h = self.builder.inst_results(push_inst)[0];
                }
                Ok(ClifVal::Scalar(h))
            }
            HirExprKind::Index { target, index } if target.ty == TypeId::ListI64 => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend("runtime heap no inicializado para Index".to_string())
                })?;
                let h = self.lower_expr(target)?;
                let idx = self.lower_expr(index)?;
                if self.index_elided(expr.span) {
                    self.elided_checks += 1;
                    let inst = self.builder.ins().call(rt.list_get_unchecked, &[h, idx]);
                    Ok(ClifVal::Scalar(self.builder.inst_results(inst)[0]))
                } else {
                    Ok(ClifVal::Scalar(emit_checked_out_call(
                        self,
                        rt.list_get,
                        &[h, idx],
                        types::I64,
                    )))
                }
            }
            HirExprKind::MapLit(entries)
                if matches!(expr.ty, TypeId::MapStringI64 | TypeId::MapStringString) =>
            {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend("runtime heap no inicializado para MapLit".to_string())
                })?;
                let (new_fn, set_fn) = if expr.ty == TypeId::MapStringI64 {
                    (rt.map_i64_new, rt.map_i64_set)
                } else {
                    (rt.map_str_new, rt.map_str_set)
                };
                let inst = self.builder.ins().call(new_fn, &[]);
                let mut h = self.builder.inst_results(inst)[0];
                for (ke, ve) in entries {
                    let k = self.lower_expr(ke)?;
                    let v = self.lower_expr(ve)?;
                    let s_inst = self.builder.ins().call(set_fn, &[h, k, v]);
                    h = self.builder.inst_results(s_inst)[0];
                }
                Ok(ClifVal::Scalar(h))
            }
            HirExprKind::Index { target, index }
                if matches!(target.ty, TypeId::MapStringI64 | TypeId::MapStringString) =>
            {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend(
                        "runtime heap no inicializado para Index en Map".to_string(),
                    )
                })?;
                let ol = self.layouts.option_layout(expr.ty)?;
                let opt_ptr = alloc_agg_slot(self.builder, self.ptr_type, ol.layout);
                emit_memzero(self.builder, opt_ptr, ol.layout.size);

                let h = self.lower_expr(target)?;
                let k = self.lower_expr(index)?;
                let get_fn = if target.ty == TypeId::MapStringI64 {
                    rt.map_i64_get
                } else {
                    rt.map_str_get
                };
                let val_slot = self.builder.create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    8,
                    3,
                ));
                let val_addr = self.builder.ins().stack_addr(self.ptr_type, val_slot, 0);
                let call_inst = self.builder.ins().call(get_fn, &[h, k, val_addr]);
                let status = self.builder.inst_results(call_inst)[0];
                let ok_c = self.builder.ins().iconst(types::I64, STATUS_OK);
                let found = self.builder.ins().icmp(IntCC::Equal, status, ok_c);

                let some_bb = self.builder.create_block();
                let done_bb = self.builder.create_block();
                self.builder.ins().brif(found, some_bb, &[], done_bb, &[]);

                self.builder.switch_to_block(some_bb);
                self.builder.seal_block(some_bb);
                let one = self.builder.ins().iconst(types::I8, 1);
                self.builder.ins().store(MemFlags::new(), one, opt_ptr, 0);
                let reload_addr = self.builder.ins().stack_addr(self.ptr_type, val_slot, 0);
                let loaded = self
                    .builder
                    .ins()
                    .load(types::I64, MemFlags::new(), reload_addr, 0);
                aggregates::store_to_mem(
                    self,
                    opt_ptr,
                    ol.payload_offset,
                    ol.payload_ty,
                    ClifVal::Scalar(loaded),
                )?;
                self.builder.ins().jump(done_bb, &[]);

                self.builder.switch_to_block(done_bb);
                self.builder.seal_block(done_bb);
                Ok(ClifVal::AggPtr(opt_ptr))
            }
            HirExprKind::Len(inner) if is_heap_handle_type(inner.ty) => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend("runtime heap no inicializado para Len".to_string())
                })?;
                let h = self.lower_expr(inner)?;
                let fref = match unwrap_future_type(inner.ty) {
                    TypeId::ListI64 => rt.list_len,
                    TypeId::Bytes => rt.bytes_len,
                    TypeId::String => rt.str_len,
                    TypeId::MapStringI64 => rt.map_i64_len,
                    TypeId::MapStringString => rt.map_str_len,
                    _ => unreachable!(),
                };
                let inst = self.builder.ins().call(fref, &[h]);
                Ok(ClifVal::Scalar(self.builder.inst_results(inst)[0]))
            }
            HirExprKind::ToString(inner) => {
                let rt = self.rt.ok_or_else(|| {
                    CraneliftError::Backend(
                        "runtime heap no inicializado para to_string".to_string(),
                    )
                })?;
                let v = self.lower_expr(inner)?;
                let ty = unwrap_future_type(inner.ty);
                let h = match ty {
                    TypeId::String => v,
                    TypeId::I64 => {
                        let inst = self.builder.ins().call(rt.i64_to_str, &[v]);
                        self.builder.inst_results(inst)[0]
                    }
                    TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                        let w = self.widen_to_i64(v, ty);
                        let inst = self.builder.ins().call(rt.i64_to_str, &[w]);
                        self.builder.inst_results(inst)[0]
                    }
                    TypeId::U64 => {
                        let inst = self.builder.ins().call(rt.u64_to_str, &[v]);
                        self.builder.inst_results(inst)[0]
                    }
                    TypeId::U8 | TypeId::U16 | TypeId::U32 => {
                        let w = self.builder.ins().uextend(types::I64, v);
                        let inst = self.builder.ins().call(rt.u64_to_str, &[w]);
                        self.builder.inst_results(inst)[0]
                    }
                    TypeId::F64 => {
                        let inst = self.builder.ins().call(rt.f64_to_str, &[v]);
                        self.builder.inst_results(inst)[0]
                    }
                    TypeId::F32 => {
                        let w = self.builder.ins().fpromote(types::F64, v);
                        let inst = self.builder.ins().call(rt.f64_to_str, &[w]);
                        self.builder.inst_results(inst)[0]
                    }
                    TypeId::Bool => {
                        let inst = self.builder.ins().call(rt.bool_to_str, &[v]);
                        self.builder.inst_results(inst)[0]
                    }
                    other => {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "to_string sobre '{}' no soportado en backend Cranelift",
                            other.display_name()
                        )));
                    }
                };
                Ok(ClifVal::Scalar(h))
            }
            HirExprKind::Var(sid) => {
                if let Some(&(ptr, _)) = self.inout_agg_ptrs.get(sid) {
                    Ok(ClifVal::AggPtr(ptr))
                } else if let Some(&(slot, _)) = self.agg_slots.get(sid) {
                    Ok(ClifVal::AggPtr(self.builder.ins().stack_addr(
                        self.ptr_type,
                        slot,
                        0,
                    )))
                } else if let Some(&(ptr, cty)) = self.inout_ptrs.get(sid) {
                    Ok(ClifVal::Scalar(self.builder.ins().load(
                        cty,
                        MemFlags::new(),
                        ptr,
                        0,
                    )))
                } else if self.unit_vars.contains(sid) {
                    Ok(ClifVal::Unit)
                } else {
                    let var = *self.vars.get(sid).ok_or_else(|| {
                        CraneliftError::Backend("variable no encontrada en lowering".to_string())
                    })?;
                    Ok(ClifVal::Scalar(self.builder.use_var(var)))
                }
            }
            HirExprKind::StructInit { struct_id, fields } => {
                let sl = self.layouts.struct_layout(*struct_id)?.clone();
                let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, sl.layout);
                emit_memzero(self.builder, slot_ptr, sl.layout.size);
                for (fname, fexpr) in fields {
                    let (off, fty) = sl.field_by_name(fname).ok_or_else(|| {
                        CraneliftError::Backend(format!(
                            "campo '{}.{}' no encontrado en layout",
                            self.struct_display_name(*struct_id),
                            fname
                        ))
                    })?;
                    let fv = self.lower_expr_val(fexpr)?;
                    aggregates::store_to_mem(self, slot_ptr, off, fty, fv)?;
                }
                Ok(ClifVal::AggPtr(slot_ptr))
            }
            HirExprKind::FieldAccess {
                target,
                struct_id,
                field,
            } => {
                let (off, fty) = self
                    .layouts
                    .struct_layout(*struct_id)?
                    .field_by_name(field)
                    .ok_or_else(|| {
                        CraneliftError::Backend(format!(
                            "campo '{}.{}' no encontrado en layout",
                            self.struct_display_name(*struct_id),
                            field
                        ))
                    })?;
                let ptr = self.lower_expr_val(target)?.expect_agg_ptr()?;
                aggregates::load_from_mem(self, ptr, off, fty)
            }
            HirExprKind::Some(inner) => {
                let ol = self.layouts.option_layout(expr.ty)?;
                let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, ol.layout);
                emit_memzero(self.builder, slot_ptr, ol.layout.size);
                let one = self.builder.ins().iconst(types::I8, 1);
                self.builder.ins().store(MemFlags::new(), one, slot_ptr, 0);
                let iv = self.lower_expr_val(inner)?;
                aggregates::store_to_mem(self, slot_ptr, ol.payload_offset, ol.payload_ty, iv)?;
                Ok(ClifVal::AggPtr(slot_ptr))
            }
            HirExprKind::NoneLit => {
                let ol = self.layouts.option_layout(expr.ty)?;
                let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, ol.layout);
                emit_memzero(self.builder, slot_ptr, ol.layout.size);
                Ok(ClifVal::AggPtr(slot_ptr))
            }
            HirExprKind::Ok(inner) => {
                let rl = self.layouts.result_layout(expr.ty)?;
                let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, rl.layout);
                emit_memzero(self.builder, slot_ptr, rl.layout.size);
                // tag = 0 (Ok)
                let iv = self.lower_expr_val(inner)?;
                aggregates::store_to_mem(self, slot_ptr, rl.payload_offset, rl.ok_ty, iv)?;
                Ok(ClifVal::AggPtr(slot_ptr))
            }
            HirExprKind::Err(msg) => {
                let rl = self.layouts.result_layout(expr.ty)?;
                let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, rl.layout);
                emit_memzero(self.builder, slot_ptr, rl.layout.size);
                let one = self.builder.ins().iconst(types::I8, 1);
                self.builder.ins().store(MemFlags::new(), one, slot_ptr, 0);
                let mv = self.lower_expr_val(msg)?;
                aggregates::store_to_mem(self, slot_ptr, rl.payload_offset, TypeId::String, mv)?;
                Ok(ClifVal::AggPtr(slot_ptr))
            }
            HirExprKind::Try(inner) => {
                let inner_ptr = self.lower_expr_val(inner)?.expect_agg_ptr()?;
                let tag = self
                    .builder
                    .ins()
                    .load(types::I8, MemFlags::new(), inner_ptr, 0);
                if is_result_type(inner.ty) {
                    let rl = self.layouts.result_layout(inner.ty)?;
                    let is_ok = self.builder.ins().icmp_imm(IntCC::Equal, tag, 0);
                    let ok_bb = self.builder.create_block();
                    let err_bb = self.builder.create_block();
                    self.builder.ins().brif(is_ok, ok_bb, &[], err_bb, &[]);

                    self.builder.switch_to_block(err_bb);
                    self.builder.seal_block(err_bb);
                    if is_result_type(self.current_ret_ty) {
                        let cur_rl = self.layouts.result_layout(self.current_ret_ty)?;
                        emit_memzero(self.builder, self.out_ptr, cur_rl.layout.size);
                        let one = self.builder.ins().iconst(types::I8, 1);
                        self.builder
                            .ins()
                            .store(MemFlags::new(), one, self.out_ptr, 0);
                        let err_h = self.builder.ins().load(
                            types::I64,
                            MemFlags::new(),
                            inner_ptr,
                            rl.payload_offset as i32,
                        );
                        self.builder.ins().store(
                            MemFlags::new(),
                            err_h,
                            self.out_ptr,
                            cur_rl.payload_offset as i32,
                        );
                    } else if is_option_type(self.current_ret_ty) {
                        let cur_ol = self.layouts.option_layout(self.current_ret_ty)?;
                        emit_memzero(self.builder, self.out_ptr, cur_ol.layout.size);
                    }
                    let ok_st = self.builder.ins().iconst(types::I64, STATUS_OK);
                    self.builder.ins().return_(&[ok_st]);

                    self.builder.switch_to_block(ok_bb);
                    self.builder.seal_block(ok_bb);
                    aggregates::load_from_mem(self, inner_ptr, rl.payload_offset, rl.ok_ty)
                } else if is_option_type(inner.ty) {
                    let ol = self.layouts.option_layout(inner.ty)?;
                    let is_some = self.builder.ins().icmp_imm(IntCC::Equal, tag, 1);
                    let some_bb = self.builder.create_block();
                    let none_bb = self.builder.create_block();
                    self.builder.ins().brif(is_some, some_bb, &[], none_bb, &[]);

                    self.builder.switch_to_block(none_bb);
                    self.builder.seal_block(none_bb);
                    if is_option_type(self.current_ret_ty) {
                        let cur_ol = self.layouts.option_layout(self.current_ret_ty)?;
                        emit_memzero(self.builder, self.out_ptr, cur_ol.layout.size);
                    } else if is_result_type(self.current_ret_ty) {
                        let cur_rl = self.layouts.result_layout(self.current_ret_ty)?;
                        emit_memzero(self.builder, self.out_ptr, cur_rl.layout.size);
                        let one = self.builder.ins().iconst(types::I8, 1);
                        self.builder
                            .ins()
                            .store(MemFlags::new(), one, self.out_ptr, 0);
                    }
                    let ok_st = self.builder.ins().iconst(types::I64, STATUS_OK);
                    self.builder.ins().return_(&[ok_st]);

                    self.builder.switch_to_block(some_bb);
                    self.builder.seal_block(some_bb);
                    aggregates::load_from_mem(self, inner_ptr, ol.payload_offset, ol.payload_ty)
                } else {
                    Err(CraneliftError::UnsupportedFeature(format!(
                        "operador '?' sobre '{}' no soportado en backend Cranelift",
                        inner.ty.display_name()
                    )))
                }
            }
            HirExprKind::Await(operand) => self.lower_expr_val(operand),
            HirExprKind::EnumVariant {
                enum_id,
                variant_idx,
                payload,
            } => {
                let el = self.layouts.enum_layout(*enum_id)?.clone();
                let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, el.layout);
                emit_memzero(self.builder, slot_ptr, el.layout.size);
                let tag = self
                    .builder
                    .ins()
                    .iconst(types::I32, i64::from(*variant_idx));
                self.builder.ins().store(MemFlags::new(), tag, slot_ptr, 0);
                if let Some(pe) = payload {
                    let pv = self.lower_expr_val(pe)?;
                    aggregates::store_to_mem(self, slot_ptr, el.payload_offset, pe.ty, pv)?;
                }
                Ok(ClifVal::AggPtr(slot_ptr))
            }
            HirExprKind::Unary { op, operand } => {
                let v = self.lower_expr(operand)?;
                let res = match op {
                    UnaryOp::Neg => {
                        if expr.ty.is_float() {
                            self.builder.ins().fneg(v)
                        } else if expr.ty == TypeId::I64 {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.builder.ins().ineg(v)
                            } else {
                                let zero = self.builder.ins().iconst(types::I64, 0);
                                let (res, ov) = self.builder.ins().ssub_overflow(zero, v);
                                self.branch_if_overflow(ov);
                                res
                            }
                        } else if matches!(expr.ty, TypeId::I8 | TypeId::I16 | TypeId::I32) {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.builder.ins().ineg(v)
                            } else {
                                let w = self.widen_to_i64(v, expr.ty);
                                let zero = self.builder.ins().iconst(types::I64, 0);
                                let res = self.builder.ins().isub(zero, w);
                                self.check_i64_in_bounds_and_reduce(res, expr.ty)?
                            }
                        } else {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "negación unaria no soportada para '{}'",
                                expr.ty.display_name()
                            )));
                        }
                    }
                    UnaryOp::Not => {
                        let one = self.builder.ins().iconst(types::I8, 1);
                        self.builder.ins().bxor(v, one)
                    }
                };
                Ok(ClifVal::Scalar(res))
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
                    return Ok(ClifVal::Scalar(self.builder.block_params(merge_bb)[0]));
                }

                if matches!(op, BinaryOp::Eq | BinaryOp::Ne)
                    && (is_aggregate_type(left.ty) || left.ty == TypeId::Unit)
                {
                    let lv = self.lower_expr_val(left)?;
                    let rv = self.lower_expr_val(right)?;
                    let eq = if left.ty == TypeId::Unit {
                        self.builder.ins().iconst(types::I8, 1)
                    } else {
                        emit_agg_eq(self, lv.expect_agg_ptr()?, rv.expect_agg_ptr()?, left.ty)?
                    };
                    let res = if *op == BinaryOp::Ne {
                        let one = self.builder.ins().iconst(types::I8, 1);
                        self.builder.ins().bxor(eq, one)
                    } else {
                        eq
                    };
                    return Ok(ClifVal::Scalar(res));
                }

                let l = self.lower_expr(left)?;
                let r = self.lower_expr(right)?;

                if is_heap_handle_type(left.ty) {
                    let res = match op {
                        BinaryOp::Add if left.ty == TypeId::String => {
                            let rt = self.rt.ok_or_else(|| {
                                CraneliftError::Backend(
                                    "runtime heap no inicializado para String +".to_string(),
                                )
                            })?;
                            let inst = self.builder.ins().call(rt.str_concat, &[l, r]);
                            self.builder.inst_results(inst)[0]
                        }
                        BinaryOp::Eq => emit_heap_eq(self, l, r, left.ty)?,
                        BinaryOp::Ne => {
                            let eq = emit_heap_eq(self, l, r, left.ty)?;
                            let one = self.builder.ins().iconst(types::I8, 1);
                            self.builder.ins().bxor(eq, one)
                        }
                        other => {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "operador binario {other:?} no válido para '{}'",
                                left.ty.display_name()
                            )));
                        }
                    };
                    return Ok(ClifVal::Scalar(res));
                }

                if simd::is_simd_scalar_type(left.ty) {
                    let eq = if left.ty == TypeId::Vec4f32 {
                        simd::emit_vec4f32_eq(self, l, r)
                    } else {
                        simd::emit_vec8u8_eq(self, l, r)
                    };
                    let res = match op {
                        BinaryOp::Eq => eq,
                        BinaryOp::Ne => {
                            let one = self.builder.ins().iconst(types::I8, 1);
                            self.builder.ins().bxor(eq, one)
                        }
                        other => {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "operador binario {other:?} no válido para '{}'",
                                left.ty.display_name()
                            )));
                        }
                    };
                    return Ok(ClifVal::Scalar(res));
                }

                if left.ty.is_float() {
                    let res = match op {
                        BinaryOp::Add => self.builder.ins().fadd(l, r),
                        BinaryOp::Sub => self.builder.ins().fsub(l, r),
                        BinaryOp::Mul => self.builder.ins().fmul(l, r),
                        BinaryOp::Div => self.builder.ins().fdiv(l, r),
                        BinaryOp::Eq => self.builder.ins().fcmp(FloatCC::Equal, l, r),
                        BinaryOp::Ne => self.builder.ins().fcmp(FloatCC::NotEqual, l, r),
                        BinaryOp::Lt => self.builder.ins().fcmp(FloatCC::LessThan, l, r),
                        BinaryOp::Le => self.builder.ins().fcmp(FloatCC::LessThanOrEqual, l, r),
                        BinaryOp::Gt => self.builder.ins().fcmp(FloatCC::GreaterThan, l, r),
                        BinaryOp::Ge => self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, l, r),
                        other => {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "operador binario {other:?} no válido para '{}'",
                                left.ty.display_name()
                            )));
                        }
                    };
                    return Ok(ClifVal::Scalar(res));
                }

                if matches!(
                    left.ty,
                    TypeId::I8 | TypeId::U8 | TypeId::I16 | TypeId::U16 | TypeId::I32 | TypeId::U32
                ) {
                    let is_unsigned = left.ty.is_unsigned_int();
                    let res = match op {
                        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                match op {
                                    BinaryOp::Add => self.builder.ins().iadd(l, r),
                                    BinaryOp::Sub => self.builder.ins().isub(l, r),
                                    _ => self.builder.ins().imul(l, r),
                                }
                            } else {
                                let lw = self.widen_to_i64(l, left.ty);
                                let rw = self.widen_to_i64(r, right.ty);
                                match op {
                                    BinaryOp::Add => {
                                        let res = self.builder.ins().iadd(lw, rw);
                                        self.check_i64_in_bounds_and_reduce(res, left.ty)?
                                    }
                                    BinaryOp::Sub => {
                                        let res = self.builder.ins().isub(lw, rw);
                                        self.check_i64_in_bounds_and_reduce(res, left.ty)?
                                    }
                                    _ => {
                                        let res = self.builder.ins().imul(lw, rw);
                                        if is_unsigned {
                                            let Some((_, hi)) = left.ty.int_bounds() else {
                                                return Err(CraneliftError::Backend(
                                                    "tipo entero sin cotas".to_string(),
                                                ));
                                            };
                                            let hi_v =
                                                self.builder.ins().iconst(types::I64, hi as i64);
                                            let ov = self.builder.ins().icmp(
                                                IntCC::UnsignedGreaterThan,
                                                res,
                                                hi_v,
                                            );
                                            self.branch_if_overflow(ov);
                                            self.builder.ins().ireduce(clif_type(left.ty)?, res)
                                        } else {
                                            self.check_i64_in_bounds_and_reduce(res, left.ty)?
                                        }
                                    }
                                }
                            }
                        }
                        BinaryOp::Div | BinaryOp::Rem => {
                            let lw = self.widen_to_i64(l, left.ty);
                            let rw = self.widen_to_i64(r, right.ty);
                            if self.div_elided(expr.span) {
                                self.elided_checks += 1;
                                let res = match (is_unsigned, op) {
                                    (true, BinaryOp::Div) => self.builder.ins().udiv(lw, rw),
                                    (true, _) => self.builder.ins().urem(lw, rw),
                                    (false, BinaryOp::Div) => self.builder.ins().sdiv(lw, rw),
                                    (false, _) => self.builder.ins().srem(lw, rw),
                                };
                                self.builder.ins().ireduce(clif_type(left.ty)?, res)
                            } else {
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
                                    self.builder.ins().ireduce(clif_type(left.ty)?, res)
                                } else {
                                    let Some((lo, _)) = left.ty.int_bounds() else {
                                        return Err(CraneliftError::Backend(
                                            "tipo entero sin cotas".to_string(),
                                        ));
                                    };
                                    let min_v = self.builder.ins().iconst(types::I64, lo as i64);
                                    let neg_one = self.builder.ins().iconst(types::I64, -1);
                                    let is_min = self.builder.ins().icmp(IntCC::Equal, lw, min_v);
                                    let is_neg1 =
                                        self.builder.ins().icmp(IntCC::Equal, rw, neg_one);
                                    let is_min_ov = self.builder.ins().band(is_min, is_neg1);
                                    self.branch_if_overflow(is_min_ov);

                                    let res = if *op == BinaryOp::Div {
                                        self.builder.ins().sdiv(lw, rw)
                                    } else {
                                        self.builder.ins().srem(lw, rw)
                                    };
                                    self.check_i64_in_bounds_and_reduce(res, left.ty)?
                                }
                            }
                        }
                        BinaryOp::Eq => self.builder.ins().icmp(IntCC::Equal, l, r),
                        BinaryOp::Ne => self.builder.ins().icmp(IntCC::NotEqual, l, r),
                        BinaryOp::Lt => self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedLessThan
                            } else {
                                IntCC::SignedLessThan
                            },
                            l,
                            r,
                        ),
                        BinaryOp::Le => self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedLessThanOrEqual
                            } else {
                                IntCC::SignedLessThanOrEqual
                            },
                            l,
                            r,
                        ),
                        BinaryOp::Gt => self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedGreaterThan
                            } else {
                                IntCC::SignedGreaterThan
                            },
                            l,
                            r,
                        ),
                        BinaryOp::Ge => self.builder.ins().icmp(
                            if is_unsigned {
                                IntCC::UnsignedGreaterThanOrEqual
                            } else {
                                IntCC::SignedGreaterThanOrEqual
                            },
                            l,
                            r,
                        ),
                        other => {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "operador binario {other:?} no válido para '{}'",
                                left.ty.display_name()
                            )));
                        }
                    };
                    return Ok(ClifVal::Scalar(res));
                }

                if left.ty == TypeId::U64 {
                    let res = match op {
                        BinaryOp::Add => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.builder.ins().iadd(l, r)
                            } else {
                                let sum = self.builder.ins().iadd(l, r);
                                let ov = self.builder.ins().icmp(IntCC::UnsignedLessThan, sum, l);
                                self.branch_if_overflow(ov);
                                sum
                            }
                        }
                        BinaryOp::Sub => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.builder.ins().isub(l, r)
                            } else {
                                let ov = self.builder.ins().icmp(IntCC::UnsignedLessThan, l, r);
                                self.branch_if_overflow(ov);
                                self.builder.ins().isub(l, r)
                            }
                        }
                        BinaryOp::Mul => {
                            if self.arith_elided(expr.span) {
                                self.elided_checks += 1;
                                self.builder.ins().imul(l, r)
                            } else {
                                let hi = self.builder.ins().umulhi(l, r);
                                let zero = self.builder.ins().iconst(types::I64, 0);
                                let ov = self.builder.ins().icmp(IntCC::NotEqual, hi, zero);
                                self.branch_if_overflow(ov);
                                self.builder.ins().imul(l, r)
                            }
                        }
                        BinaryOp::Div | BinaryOp::Rem => {
                            if self.div_elided(expr.span) {
                                self.elided_checks += 1;
                            } else {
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
                            }
                            if *op == BinaryOp::Div {
                                self.builder.ins().udiv(l, r)
                            } else {
                                self.builder.ins().urem(l, r)
                            }
                        }
                        BinaryOp::Eq => self.builder.ins().icmp(IntCC::Equal, l, r),
                        BinaryOp::Ne => self.builder.ins().icmp(IntCC::NotEqual, l, r),
                        BinaryOp::Lt => self.builder.ins().icmp(IntCC::UnsignedLessThan, l, r),
                        BinaryOp::Le => {
                            self.builder
                                .ins()
                                .icmp(IntCC::UnsignedLessThanOrEqual, l, r)
                        }
                        BinaryOp::Gt => self.builder.ins().icmp(IntCC::UnsignedGreaterThan, l, r),
                        BinaryOp::Ge => {
                            self.builder
                                .ins()
                                .icmp(IntCC::UnsignedGreaterThanOrEqual, l, r)
                        }
                        other => {
                            return Err(CraneliftError::UnsupportedFeature(format!(
                                "operador binario {other:?} no válido para u64"
                            )));
                        }
                    };
                    return Ok(ClifVal::Scalar(res));
                }

                let res = match op {
                    BinaryOp::Add => {
                        if self.arith_elided(expr.span) {
                            self.elided_checks += 1;
                            self.builder.ins().iadd(l, r)
                        } else {
                            let (res, ov) = self.builder.ins().sadd_overflow(l, r);
                            self.branch_if_overflow(ov);
                            res
                        }
                    }
                    BinaryOp::Sub => {
                        if self.arith_elided(expr.span) {
                            self.elided_checks += 1;
                            self.builder.ins().isub(l, r)
                        } else {
                            let (res, ov) = self.builder.ins().ssub_overflow(l, r);
                            self.branch_if_overflow(ov);
                            res
                        }
                    }
                    BinaryOp::Mul => {
                        if self.arith_elided(expr.span) {
                            self.elided_checks += 1;
                            self.builder.ins().imul(l, r)
                        } else {
                            let (res, ov) = self.builder.ins().smul_overflow(l, r);
                            self.branch_if_overflow(ov);
                            res
                        }
                    }
                    BinaryOp::Div | BinaryOp::Rem => {
                        if self.div_elided(expr.span) {
                            self.elided_checks += 1;
                        } else {
                            // Guard rhs == 0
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

                            // Guard i64::MIN / -1 overflow
                            let min_v = self.builder.ins().iconst(types::I64, i64::MIN);
                            let neg_one = self.builder.ins().iconst(types::I64, -1);
                            let is_min = self.builder.ins().icmp(IntCC::Equal, l, min_v);
                            let is_neg1 = self.builder.ins().icmp(IntCC::Equal, r, neg_one);
                            let is_min_ov = self.builder.ins().band(is_min, is_neg1);
                            self.branch_if_overflow(is_min_ov);
                        }

                        if *op == BinaryOp::Div {
                            self.builder.ins().sdiv(l, r)
                        } else {
                            self.builder.ins().srem(l, r)
                        }
                    }
                    BinaryOp::Eq => self.builder.ins().icmp(IntCC::Equal, l, r),
                    BinaryOp::Ne => self.builder.ins().icmp(IntCC::NotEqual, l, r),
                    BinaryOp::Lt => self.builder.ins().icmp(IntCC::SignedLessThan, l, r),
                    BinaryOp::Le => self.builder.ins().icmp(IntCC::SignedLessThanOrEqual, l, r),
                    BinaryOp::Gt => self.builder.ins().icmp(IntCC::SignedGreaterThan, l, r),
                    BinaryOp::Ge => self
                        .builder
                        .ins()
                        .icmp(IntCC::SignedGreaterThanOrEqual, l, r),
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                };
                Ok(ClifVal::Scalar(res))
            }
            HirExprKind::Call { callee, args } => {
                let &(fref, ret_ty) = self.callees.get(callee).ok_or_else(|| {
                    CraneliftError::UnsupportedFeature(
                        "llamada a función no nativa no soportada en backend Cranelift".to_string(),
                    )
                })?;
                let mut call_args = Vec::with_capacity(args.len() + 1);
                let mut writebacks: Vec<(Variable, StackSlot, Type)> = Vec::new();
                for a in args {
                    if let HirExprKind::InoutVar(sid) = a.kind {
                        if let Some(&(ptr, _)) = self.inout_agg_ptrs.get(&sid) {
                            call_args.push(ptr);
                        } else if let Some(&(slot, _)) = self.agg_slots.get(&sid) {
                            let addr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                            call_args.push(addr);
                        } else if let Some(&(ptr, _)) = self.inout_ptrs.get(&sid) {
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
                            writebacks.push((var, slot, cty));
                        }
                    } else {
                        let av = self.lower_expr_val(a)?;
                        if is_aggregate_type(a.ty) {
                            call_args.push(av.expect_agg_ptr()?);
                        } else if unwrap_future_type(a.ty) == TypeId::Unit {
                            call_args.push(self.builder.ins().iconst(types::I8, 0));
                        } else {
                            call_args.push(av.expect_scalar()?);
                        }
                    }
                }
                let ret_slot_data = if is_aggregate_type(ret_ty) {
                    let layout = self.layouts.layout_of(ret_ty)?;
                    StackSlotData::new(
                        StackSlotKind::ExplicitSlot,
                        layout.size.max(8),
                        align_shift(layout.align.max(8)),
                    )
                } else {
                    StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3)
                };
                let slot = self.builder.create_sized_stack_slot(ret_slot_data);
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
                for (var, wb_slot, cty) in writebacks {
                    let addr = self.builder.ins().stack_addr(self.ptr_type, wb_slot, 0);
                    let updated = self.builder.ins().load(cty, MemFlags::new(), addr, 0);
                    self.builder.def_var(var, updated);
                }
                if unwrap_future_type(ret_ty) == TypeId::Unit {
                    Ok(ClifVal::Unit)
                } else if is_aggregate_type(ret_ty) {
                    Ok(ClifVal::AggPtr(self.builder.ins().stack_addr(
                        self.ptr_type,
                        slot,
                        0,
                    )))
                } else {
                    let rty = clif_type(ret_ty)?;
                    let addr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                    Ok(ClifVal::Scalar(self.builder.ins().load(
                        rty,
                        MemFlags::new(),
                        addr,
                        0,
                    )))
                }
            }
            HirExprKind::Builtin { op, args } => match op {
                _ if simd::is_simd_builtin(*op) => simd::lower_simd_builtin(self, *op, args),
                BuiltinOp::IsSome | BuiltinOp::IsNone => {
                    let arg0 = args.first().ok_or_else(|| {
                        CraneliftError::Backend("is_some/is_none sin argumento".to_string())
                    })?;
                    if !is_option_type(arg0.ty) {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "is_some/is_none sobre '{}' no soportado en backend Cranelift",
                            arg0.ty.display_name()
                        )));
                    }
                    let ptr = self.lower_expr_val(arg0)?.expect_agg_ptr()?;
                    let tag = self.builder.ins().load(types::I8, MemFlags::new(), ptr, 0);
                    let expected = i64::from(*op == BuiltinOp::IsSome);
                    Ok(ClifVal::Scalar(self.builder.ins().icmp_imm(
                        IntCC::Equal,
                        tag,
                        expected,
                    )))
                }
                BuiltinOp::IsOk | BuiltinOp::IsErr => {
                    let arg0 = args.first().ok_or_else(|| {
                        CraneliftError::Backend("is_ok/is_err sin argumento".to_string())
                    })?;
                    if !is_result_type(arg0.ty) {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "is_ok/is_err sobre '{}' no soportado en backend Cranelift",
                            arg0.ty.display_name()
                        )));
                    }
                    let ptr = self.lower_expr_val(arg0)?.expect_agg_ptr()?;
                    let tag = self.builder.ins().load(types::I8, MemFlags::new(), ptr, 0);
                    let expected = i64::from(*op == BuiltinOp::IsErr);
                    Ok(ClifVal::Scalar(self.builder.ins().icmp_imm(
                        IntCC::Equal,
                        tag,
                        expected,
                    )))
                }
                BuiltinOp::AsyncYield => {
                    if let Some(rt) = self.rt {
                        self.builder.ins().call(rt.async_yield, &[]);
                    }
                    Ok(ClifVal::Unit)
                }
                BuiltinOp::AsyncJoin2 => {
                    if args.len() != 2 {
                        return Err(CraneliftError::Backend(
                            "async_join2 espera 2 argumentos".to_string(),
                        ));
                    }
                    let tuple_ty = unwrap_future_type(expr.ty);
                    let TypeId::Struct(sid) = tuple_ty else {
                        return Err(CraneliftError::Backend(
                            "async_join2 debe producir un struct tupla".to_string(),
                        ));
                    };
                    let sl = self.layouts.struct_layout(sid)?.clone();
                    let slot_ptr = alloc_agg_slot(self.builder, self.ptr_type, sl.layout);
                    emit_memzero(self.builder, slot_ptr, sl.layout.size);
                    let v0 = self.lower_expr_val(&args[0])?;
                    let v1 = self.lower_expr_val(&args[1])?;
                    if let Some((off0, ty0)) = sl.field_by_idx(0) {
                        aggregates::store_to_mem(self, slot_ptr, off0, ty0, v0)?;
                    }
                    if let Some((off1, ty1)) = sl.field_by_idx(1) {
                        aggregates::store_to_mem(self, slot_ptr, off1, ty1, v1)?;
                    }
                    Ok(ClifVal::AggPtr(slot_ptr))
                }
                BuiltinOp::UnwrapOr => {
                    let (Some(arg0), Some(arg1)) = (args.first(), args.get(1)) else {
                        return Err(CraneliftError::Backend(
                            "unwrap_or espera 2 argumentos".to_string(),
                        ));
                    };
                    let (payload_offset, payload_ty, success_tag) = if is_option_type(arg0.ty) {
                        let ol = self.layouts.option_layout(arg0.ty)?;
                        (ol.payload_offset, ol.payload_ty, 1i64)
                    } else if is_result_type(arg0.ty) {
                        let rl = self.layouts.result_layout(arg0.ty)?;
                        (rl.payload_offset, rl.ok_ty, 0i64)
                    } else {
                        return Err(CraneliftError::UnsupportedFeature(format!(
                            "unwrap_or sobre '{}' no soportado en backend Cranelift",
                            arg0.ty.display_name()
                        )));
                    };
                    let opt_ptr = self.lower_expr_val(arg0)?.expect_agg_ptr()?;
                    let tag = self
                        .builder
                        .ins()
                        .load(types::I8, MemFlags::new(), opt_ptr, 0);
                    let is_some = self.builder.ins().icmp_imm(IntCC::Equal, tag, success_tag);

                    let result_slot = if is_aggregate_type(payload_ty) {
                        let pl = self.layouts.layout_of(payload_ty)?;
                        Some((alloc_agg_slot_handle(self.builder, pl), pl.size))
                    } else {
                        None
                    };
                    let res_var = if !is_aggregate_type(payload_ty) && payload_ty != TypeId::Unit {
                        let cty = clif_type(payload_ty)?;
                        let v = Variable::from_u32(self.next_var);
                        self.next_var += 1;
                        self.builder.declare_var(v, cty);
                        Some(v)
                    } else {
                        None
                    };

                    let some_bb = self.builder.create_block();
                    let none_bb = self.builder.create_block();
                    let merge_bb = self.builder.create_block();
                    self.builder.ins().brif(is_some, some_bb, &[], none_bb, &[]);

                    self.builder.switch_to_block(some_bb);
                    self.builder.seal_block(some_bb);
                    let pv = aggregates::load_from_mem(self, opt_ptr, payload_offset, payload_ty)?;
                    if let Some((slot, size)) = result_slot {
                        let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                        emit_memcpy(self.builder, dst_ptr, pv.expect_agg_ptr()?, size);
                    } else if let Some(var) = res_var {
                        self.builder.def_var(var, pv.expect_scalar()?);
                    }
                    self.builder.ins().jump(merge_bb, &[]);

                    self.builder.switch_to_block(none_bb);
                    self.builder.seal_block(none_bb);
                    let dv = self.lower_expr_val(arg1)?;
                    if let Some((slot, size)) = result_slot {
                        let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                        emit_memcpy(self.builder, dst_ptr, dv.expect_agg_ptr()?, size);
                    } else if let Some(var) = res_var {
                        self.builder.def_var(var, dv.expect_scalar()?);
                    }
                    self.builder.ins().jump(merge_bb, &[]);

                    self.builder.switch_to_block(merge_bb);
                    self.builder.seal_block(merge_bb);
                    if let Some((slot, _)) = result_slot {
                        Ok(ClifVal::AggPtr(self.builder.ins().stack_addr(
                            self.ptr_type,
                            slot,
                            0,
                        )))
                    } else if let Some(var) = res_var {
                        Ok(ClifVal::Scalar(self.builder.use_var(var)))
                    } else {
                        Ok(ClifVal::Unit)
                    }
                }
                _ => {
                    if let Some(val) = lower_heap_builtin(self, *op, args)? {
                        Ok(ClifVal::Scalar(val))
                    } else {
                        self.lower_builtin(*op, args).map(ClifVal::Scalar)
                    }
                }
            },
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let result_slot = if is_aggregate_type(expr.ty) {
                    let layout = self.layouts.layout_of(expr.ty)?;
                    Some((alloc_agg_slot_handle(self.builder, layout), layout.size))
                } else {
                    None
                };
                let res_var = if !is_aggregate_type(expr.ty) && expr.ty != TypeId::Unit {
                    let cty = clif_type(expr.ty)?;
                    let v = Variable::from_u32(self.next_var);
                    self.next_var += 1;
                    self.builder.declare_var(v, cty);
                    Some(v)
                } else {
                    None
                };

                let c = self.lower_expr(cond)?;
                let then_bb = self.builder.create_block();
                let else_bb = self.builder.create_block();
                let merge_bb = self.builder.create_block();
                self.builder.ins().brif(c, then_bb, &[], else_bb, &[]);

                self.builder.switch_to_block(then_bb);
                self.builder.seal_block(then_bb);
                let tv = self.lower_expr_val(then_expr)?;
                if let Some((slot, size)) = result_slot {
                    let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                    emit_memcpy(self.builder, dst_ptr, tv.expect_agg_ptr()?, size);
                } else if let Some(var) = res_var {
                    self.builder.def_var(var, tv.expect_scalar()?);
                }
                self.builder.ins().jump(merge_bb, &[]);

                self.builder.switch_to_block(else_bb);
                self.builder.seal_block(else_bb);
                let ev = self.lower_expr_val(else_expr)?;
                if let Some((slot, size)) = result_slot {
                    let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                    emit_memcpy(self.builder, dst_ptr, ev.expect_agg_ptr()?, size);
                } else if let Some(var) = res_var {
                    self.builder.def_var(var, ev.expect_scalar()?);
                }
                self.builder.ins().jump(merge_bb, &[]);

                self.builder.switch_to_block(merge_bb);
                self.builder.seal_block(merge_bb);
                if let Some((slot, _)) = result_slot {
                    Ok(ClifVal::AggPtr(self.builder.ins().stack_addr(
                        self.ptr_type,
                        slot,
                        0,
                    )))
                } else if let Some(var) = res_var {
                    Ok(ClifVal::Scalar(self.builder.use_var(var)))
                } else {
                    Ok(ClifVal::Unit)
                }
            }
            HirExprKind::MatchExpr { scrutinee, arms }
                if self.layouts.is_native_type(scrutinee.ty) =>
            {
                let result_slot = if is_aggregate_type(expr.ty) {
                    let layout = self.layouts.layout_of(expr.ty)?;
                    Some((alloc_agg_slot_handle(self.builder, layout), layout.size))
                } else {
                    None
                };
                let res_var = if !is_aggregate_type(expr.ty) && expr.ty != TypeId::Unit {
                    let cty = clif_type(expr.ty)?;
                    let v = Variable::from_u32(self.next_var);
                    self.next_var += 1;
                    self.builder.declare_var(v, cty);
                    Some(v)
                } else {
                    None
                };

                let sc = self.lower_expr_val(scrutinee)?;
                let merge_bb = self.builder.create_block();
                let mut hit_wildcard = false;
                for arm in arms {
                    let is_wild = matches!(arm.pattern, HirPattern::Wildcard);
                    if is_wild && arm.guard.is_none() {
                        let av = self.lower_expr_val(&arm.body)?;
                        if let Some((slot, size)) = result_slot {
                            let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                            emit_memcpy(self.builder, dst_ptr, av.expect_agg_ptr()?, size);
                        } else if let Some(var) = res_var {
                            self.builder.def_var(var, av.expect_scalar()?);
                        }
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
                            predeclare_pattern_bindings(self, &arm.pattern, scrutinee.ty)?;
                            let cond = lower_pattern_match(self, sc, &arm.pattern, scrutinee.ty)?;
                            self.builder.ins().brif(cond, arm_bb, &[], next_bb, &[]);
                        }
                        (false, Some(g)) => {
                            predeclare_pattern_bindings(self, &arm.pattern, scrutinee.ty)?;
                            let cond = lower_pattern_match(self, sc, &arm.pattern, scrutinee.ty)?;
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
                    let av = self.lower_expr_val(&arm.body)?;
                    if let Some((slot, size)) = result_slot {
                        let dst_ptr = self.builder.ins().stack_addr(self.ptr_type, slot, 0);
                        emit_memcpy(self.builder, dst_ptr, av.expect_agg_ptr()?, size);
                    } else if let Some(var) = res_var {
                        self.builder.def_var(var, av.expect_scalar()?);
                    }
                    self.builder.ins().jump(merge_bb, &[]);

                    self.builder.switch_to_block(next_bb);
                    self.builder.seal_block(next_bb);
                }
                if !hit_wildcard {
                    self.builder.ins().jump(self.overflow_bb, &[]);
                }
                self.builder.switch_to_block(merge_bb);
                self.builder.seal_block(merge_bb);
                if let Some((slot, _)) = result_slot {
                    Ok(ClifVal::AggPtr(self.builder.ins().stack_addr(
                        self.ptr_type,
                        slot,
                        0,
                    )))
                } else if let Some(var) = res_var {
                    Ok(ClifVal::Scalar(self.builder.use_var(var)))
                } else {
                    Ok(ClifVal::Unit)
                }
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

    pub(crate) fn branch_if_overflow(&mut self, ov_flag: Value) {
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
