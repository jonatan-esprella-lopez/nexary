//! Native hardware SIMD lowering for `nex-cranelift` (Etapa 5 — zero new `unsafe`).
//!
//! Lowers NEXARY's explicit portable SIMD types directly onto hardware vector instructions:
//! - `Vec4f32` -> `types::F32X4` (`v128` SSE/AVX `addps`/`subps`/`mulps`/`divps`/`minps`/`maxps`, NEON `fadd.4s`)
//! - `Vec8u8`  -> `types::I8X16` (`v128` SSE/AVX `paddusb`/`psubusb`/`pxor`, NEON `uqadd.16b`)
//! - `Vec4i64` -> 32-byte stack aggregate of 2 × `types::I64X2` (`paddq`/`psubq`/vector `imul`)

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, Endianness, InstBuilder, MemFlags, Value};
use nex_sema::{BuiltinOp, HirExpr, TypeId};

use crate::aggregates::{alloc_agg_slot_handle, TypeLayout};
use crate::{ClifVal, CraneliftError, Lowerer};

pub(crate) const VEC4I64_LAYOUT: TypeLayout = TypeLayout {
    size: 32,
    align: 16,
};

pub(crate) fn is_simd_builtin(op: BuiltinOp) -> bool {
    matches!(
        op,
        BuiltinOp::Vec4f32Splat
            | BuiltinOp::Vec4f32New
            | BuiltinOp::Vec4f32Add
            | BuiltinOp::Vec4f32Sub
            | BuiltinOp::Vec4f32Mul
            | BuiltinOp::Vec4f32Div
            | BuiltinOp::Vec4f32Min
            | BuiltinOp::Vec4f32Max
            | BuiltinOp::Vec4f32Dot
            | BuiltinOp::Vec4f32Sum
            | BuiltinOp::Vec4f32Lane
            | BuiltinOp::Vec4i64Splat
            | BuiltinOp::Vec4i64New
            | BuiltinOp::Vec4i64Add
            | BuiltinOp::Vec4i64Sub
            | BuiltinOp::Vec4i64Mul
            | BuiltinOp::Vec4i64Dot
            | BuiltinOp::Vec4i64Sum
            | BuiltinOp::Vec4i64Lane
            | BuiltinOp::Vec8u8Splat
            | BuiltinOp::Vec8u8FromI64
            | BuiltinOp::Vec8u8AddSat
            | BuiltinOp::Vec8u8SubSat
            | BuiltinOp::Vec8u8Xor
            | BuiltinOp::Vec8u8Sum
            | BuiltinOp::Vec8u8Lane
    )
}

pub(crate) fn emit_vec4f32_eq(lowerer: &mut Lowerer<'_, '_>, l: Value, r: Value) -> Value {
    let mut acc: Option<Value> = None;
    for lane in 0u8..4 {
        let a = lowerer.builder.ins().extractlane(l, lane);
        let b = lowerer.builder.ins().extractlane(r, lane);
        let eq = lowerer.builder.ins().fcmp(FloatCC::Equal, a, b);
        acc = Some(match acc {
            None => eq,
            Some(prev) => lowerer.builder.ins().band(prev, eq),
        });
    }
    acc.unwrap_or_else(|| lowerer.builder.ins().iconst(types::I8, 1))
}

pub(crate) fn emit_vec8u8_eq(lowerer: &mut Lowerer<'_, '_>, l: Value, r: Value) -> Value {
    let le = MemFlags::new().with_endianness(Endianness::Little);
    let l64 = lowerer.builder.ins().bitcast(types::I64X2, le, l);
    let r64 = lowerer.builder.ins().bitcast(types::I64X2, le, r);
    let lo_l = lowerer.builder.ins().extractlane(l64, 0);
    let lo_r = lowerer.builder.ins().extractlane(r64, 0);
    lowerer.builder.ins().icmp(IntCC::Equal, lo_l, lo_r)
}

pub(crate) fn emit_vec4i64_eq(
    lowerer: &mut Lowerer<'_, '_>,
    lhs_ptr: Value,
    rhs_ptr: Value,
) -> Value {
    let mut acc: Option<Value> = None;
    for lane in 0i32..4 {
        let off = lane * 8;
        let a = lowerer
            .builder
            .ins()
            .load(types::I64, MemFlags::new(), lhs_ptr, off);
        let b = lowerer
            .builder
            .ins()
            .load(types::I64, MemFlags::new(), rhs_ptr, off);
        let eq = lowerer.builder.ins().icmp(IntCC::Equal, a, b);
        acc = Some(match acc {
            None => eq,
            Some(prev) => lowerer.builder.ins().band(prev, eq),
        });
    }
    acc.unwrap_or_else(|| lowerer.builder.ins().iconst(types::I8, 1))
}

fn alloc_vec4i64_slot(lowerer: &mut Lowerer<'_, '_>) -> Value {
    let slot = alloc_agg_slot_handle(lowerer.builder, VEC4I64_LAYOUT);
    lowerer.builder.ins().stack_addr(lowerer.ptr_type, slot, 0)
}

#[inline(never)]
pub(crate) fn lower_simd_builtin(
    lowerer: &mut Lowerer<'_, '_>,
    op: BuiltinOp,
    args: &[HirExpr],
) -> Result<ClifVal, CraneliftError> {
    match op {
        BuiltinOp::Vec4f32Splat => {
            let x = lowerer.lower_expr(&args[0])?;
            Ok(ClifVal::Scalar(
                lowerer.builder.ins().splat(types::F32X4, x),
            ))
        }
        BuiltinOp::Vec4f32New => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            let c = lowerer.lower_expr(&args[2])?;
            let d = lowerer.lower_expr(&args[3])?;
            let v = lowerer.builder.ins().splat(types::F32X4, a);
            let v = lowerer.builder.ins().insertlane(v, b, 1);
            let v = lowerer.builder.ins().insertlane(v, c, 2);
            let v = lowerer.builder.ins().insertlane(v, d, 3);
            Ok(ClifVal::Scalar(v))
        }
        BuiltinOp::Vec4f32Add => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().fadd(a, b)))
        }
        BuiltinOp::Vec4f32Sub => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().fsub(a, b)))
        }
        BuiltinOp::Vec4f32Mul => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().fmul(a, b)))
        }
        BuiltinOp::Vec4f32Div => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().fdiv(a, b)))
        }
        BuiltinOp::Vec4f32Min => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().fmin(a, b)))
        }
        BuiltinOp::Vec4f32Max => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().fmax(a, b)))
        }
        BuiltinOp::Vec4f32Dot => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            let prod = lowerer.builder.ins().fmul(a, b);
            let l0 = lowerer.builder.ins().extractlane(prod, 0);
            let l1 = lowerer.builder.ins().extractlane(prod, 1);
            let l2 = lowerer.builder.ins().extractlane(prod, 2);
            let l3 = lowerer.builder.ins().extractlane(prod, 3);
            let s01 = lowerer.builder.ins().fadd(l0, l1);
            let s23 = lowerer.builder.ins().fadd(l2, l3);
            Ok(ClifVal::Scalar(lowerer.builder.ins().fadd(s01, s23)))
        }
        BuiltinOp::Vec4f32Sum => {
            let a = lowerer.lower_expr(&args[0])?;
            let l0 = lowerer.builder.ins().extractlane(a, 0);
            let l1 = lowerer.builder.ins().extractlane(a, 1);
            let l2 = lowerer.builder.ins().extractlane(a, 2);
            let l3 = lowerer.builder.ins().extractlane(a, 3);
            let s01 = lowerer.builder.ins().fadd(l0, l1);
            let s23 = lowerer.builder.ins().fadd(l2, l3);
            Ok(ClifVal::Scalar(lowerer.builder.ins().fadd(s01, s23)))
        }
        BuiltinOp::Vec4f32Lane => {
            let a = lowerer.lower_expr(&args[0])?;
            let idx = lowerer.lower_expr(&args[1])?;
            let oob = lowerer
                .builder
                .ins()
                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, idx, 4);
            lowerer.branch_if_overflow(oob);
            let l0 = lowerer.builder.ins().extractlane(a, 0);
            let l1 = lowerer.builder.ins().extractlane(a, 1);
            let l2 = lowerer.builder.ins().extractlane(a, 2);
            let l3 = lowerer.builder.ins().extractlane(a, 3);
            let is1 = lowerer.builder.ins().icmp_imm(IntCC::Equal, idx, 1);
            let is2 = lowerer.builder.ins().icmp_imm(IntCC::Equal, idx, 2);
            let is3 = lowerer.builder.ins().icmp_imm(IntCC::Equal, idx, 3);
            let v = lowerer.builder.ins().select(is1, l1, l0);
            let v = lowerer.builder.ins().select(is2, l2, v);
            let v = lowerer.builder.ins().select(is3, l3, v);
            Ok(ClifVal::Scalar(v))
        }
        BuiltinOp::Vec4i64Splat => {
            let x = lowerer.lower_expr(&args[0])?;
            let v = lowerer.builder.ins().splat(types::I64X2, x);
            let ptr = alloc_vec4i64_slot(lowerer);
            lowerer.builder.ins().store(MemFlags::new(), v, ptr, 0);
            lowerer.builder.ins().store(MemFlags::new(), v, ptr, 16);
            Ok(ClifVal::AggPtr(ptr))
        }
        BuiltinOp::Vec4i64New => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            let c = lowerer.lower_expr(&args[2])?;
            let d = lowerer.lower_expr(&args[3])?;
            let lo = lowerer.builder.ins().splat(types::I64X2, a);
            let lo = lowerer.builder.ins().insertlane(lo, b, 1);
            let hi = lowerer.builder.ins().splat(types::I64X2, c);
            let hi = lowerer.builder.ins().insertlane(hi, d, 1);
            let ptr = alloc_vec4i64_slot(lowerer);
            lowerer.builder.ins().store(MemFlags::new(), lo, ptr, 0);
            lowerer.builder.ins().store(MemFlags::new(), hi, ptr, 16);
            Ok(ClifVal::AggPtr(ptr))
        }
        BuiltinOp::Vec4i64Add | BuiltinOp::Vec4i64Sub | BuiltinOp::Vec4i64Mul => {
            let ap = lowerer.lower_expr_val(&args[0])?.expect_agg_ptr()?;
            let bp = lowerer.lower_expr_val(&args[1])?.expect_agg_ptr()?;
            let alo = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), ap, 0);
            let ahi = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), ap, 16);
            let blo = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), bp, 0);
            let bhi = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), bp, 16);
            let (rlo, rhi) = match op {
                BuiltinOp::Vec4i64Add => (
                    lowerer.builder.ins().iadd(alo, blo),
                    lowerer.builder.ins().iadd(ahi, bhi),
                ),
                BuiltinOp::Vec4i64Sub => (
                    lowerer.builder.ins().isub(alo, blo),
                    lowerer.builder.ins().isub(ahi, bhi),
                ),
                _ => (
                    lowerer.builder.ins().imul(alo, blo),
                    lowerer.builder.ins().imul(ahi, bhi),
                ),
            };
            let ptr = alloc_vec4i64_slot(lowerer);
            lowerer.builder.ins().store(MemFlags::new(), rlo, ptr, 0);
            lowerer.builder.ins().store(MemFlags::new(), rhi, ptr, 16);
            Ok(ClifVal::AggPtr(ptr))
        }
        BuiltinOp::Vec4i64Dot => {
            let ap = lowerer.lower_expr_val(&args[0])?.expect_agg_ptr()?;
            let bp = lowerer.lower_expr_val(&args[1])?.expect_agg_ptr()?;
            let alo = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), ap, 0);
            let ahi = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), ap, 16);
            let blo = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), bp, 0);
            let bhi = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), bp, 16);
            let plo = lowerer.builder.ins().imul(alo, blo);
            let phi = lowerer.builder.ins().imul(ahi, bhi);
            let sum2 = lowerer.builder.ins().iadd(plo, phi);
            let s0 = lowerer.builder.ins().extractlane(sum2, 0);
            let s1 = lowerer.builder.ins().extractlane(sum2, 1);
            Ok(ClifVal::Scalar(lowerer.builder.ins().iadd(s0, s1)))
        }
        BuiltinOp::Vec4i64Sum => {
            let ap = lowerer.lower_expr_val(&args[0])?.expect_agg_ptr()?;
            let alo = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), ap, 0);
            let ahi = lowerer
                .builder
                .ins()
                .load(types::I64X2, MemFlags::new(), ap, 16);
            let sum2 = lowerer.builder.ins().iadd(alo, ahi);
            let s0 = lowerer.builder.ins().extractlane(sum2, 0);
            let s1 = lowerer.builder.ins().extractlane(sum2, 1);
            Ok(ClifVal::Scalar(lowerer.builder.ins().iadd(s0, s1)))
        }
        BuiltinOp::Vec4i64Lane => {
            let ap = lowerer.lower_expr_val(&args[0])?.expect_agg_ptr()?;
            let idx = lowerer.lower_expr(&args[1])?;
            let oob = lowerer
                .builder
                .ins()
                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, idx, 4);
            lowerer.branch_if_overflow(oob);
            let byte_off = lowerer.builder.ins().ishl_imm(idx, 3);
            let elem_ptr = lowerer.builder.ins().iadd(ap, byte_off);
            let val = lowerer
                .builder
                .ins()
                .load(types::I64, MemFlags::new(), elem_ptr, 0);
            Ok(ClifVal::Scalar(val))
        }
        BuiltinOp::Vec8u8Splat => {
            let b = lowerer.lower_expr(&args[0])?;
            let all16 = lowerer.builder.ins().splat(types::I8X16, b);
            let le = MemFlags::new().with_endianness(Endianness::Little);
            let as64 = lowerer.builder.ins().bitcast(types::I64X2, le, all16);
            let zero = lowerer.builder.ins().iconst(types::I64, 0);
            let masked = lowerer.builder.ins().insertlane(as64, zero, 1);
            Ok(ClifVal::Scalar(lowerer.builder.ins().bitcast(
                types::I8X16,
                le,
                masked,
            )))
        }
        BuiltinOp::Vec8u8FromI64 => {
            let le = MemFlags::new().with_endianness(Endianness::Little);
            let packed = lowerer.lower_expr(&args[0])?;
            let zero = lowerer.builder.ins().iconst(types::I64, 0);
            let v64 = lowerer.builder.ins().splat(types::I64X2, zero);
            let v64 = lowerer.builder.ins().insertlane(v64, packed, 0);
            Ok(ClifVal::Scalar(lowerer.builder.ins().bitcast(
                types::I8X16,
                le,
                v64,
            )))
        }
        BuiltinOp::Vec8u8AddSat => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().uadd_sat(a, b)))
        }
        BuiltinOp::Vec8u8SubSat => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().usub_sat(a, b)))
        }
        BuiltinOp::Vec8u8Xor => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            Ok(ClifVal::Scalar(lowerer.builder.ins().bxor(a, b)))
        }
        BuiltinOp::Vec8u8Sum => {
            let a = lowerer.lower_expr(&args[0])?;
            let mut sum = lowerer.builder.ins().iconst(types::I64, 0);
            for lane in 0u8..8 {
                let b = lowerer.builder.ins().extractlane(a, lane);
                let ext = lowerer.builder.ins().uextend(types::I64, b);
                sum = lowerer.builder.ins().iadd(sum, ext);
            }
            Ok(ClifVal::Scalar(sum))
        }
        BuiltinOp::Vec8u8Lane => {
            let a = lowerer.lower_expr(&args[0])?;
            let idx = lowerer.lower_expr(&args[1])?;
            let oob = lowerer
                .builder
                .ins()
                .icmp_imm(IntCC::UnsignedGreaterThanOrEqual, idx, 8);
            lowerer.branch_if_overflow(oob);
            let mut cur = lowerer.builder.ins().extractlane(a, 0);
            for lane in 1u8..8 {
                let v = lowerer.builder.ins().extractlane(a, lane);
                let eq = lowerer
                    .builder
                    .ins()
                    .icmp_imm(IntCC::Equal, idx, i64::from(lane));
                cur = lowerer.builder.ins().select(eq, v, cur);
            }
            Ok(ClifVal::Scalar(cur))
        }
        other => Err(CraneliftError::UnsupportedFeature(format!(
            "SIMD builtin {other:?} no soportado"
        ))),
    }
}

pub(crate) fn is_simd_scalar_type(ty: TypeId) -> bool {
    matches!(ty, TypeId::Vec4f32 | TypeId::Vec8u8)
}
