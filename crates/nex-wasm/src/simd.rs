//! Portable SIMD lowering for `nex-wasm` (Etapa 5 — 100% `#![forbid(unsafe_code)]`):
//! - Universal Wasm 1.0 MVP fallback (`simd128 = false`, default in `emit_wasm_bytes`):
//!   executes on every Wasm 1.0 runtime (including `wasmi 2.0` without SIMD feature) with
//!   100% bit-exact parity against MIR, Rust AOT, and Cranelift hardware SIMD:
//!   * `Vec4f32`: 16-byte shadow-stack aggregate (`4 × f32`)
//!   * `Vec4i64`: 32-byte shadow-stack aggregate (`4 × i64`)
//!   * `Vec8u8`:  8-byte shadow-stack aggregate (`8 × u8`)
//! - Native W3C Wasm SIMD128 (`simd128 = true`, via `emit_wasm_simd128_bytes`):
//!   emits genuine `0xFD` SIMD128 instructions (`f32x4.*`, `i64x2.*`, `i8x16.*`, `v128.load/store/xor`)
//!   for browsers (V8/SpiderMonkey/JSC) and Wasmtime.

use crate::aggregates::write_memarg;
use crate::{
    write_sleb128_i32, write_sleb128_i64, write_uleb128, FnEmitter, WasmError, WASM_F32, WASM_I32,
    WASM_I64, WASM_V128,
};
use nex_sema::{BuiltinOp, HirExpr};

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

#[inline]
fn emit_simd_op(code: &mut Vec<u8>, opcode: u32) {
    code.push(0xFD);
    write_uleb128(code, u64::from(opcode));
}

#[inline]
fn emit_simd_lane_op(code: &mut Vec<u8>, opcode: u32, lane: u8) {
    emit_simd_op(code, opcode);
    code.push(lane);
}

#[inline]
fn emit_v128_load(code: &mut Vec<u8>, offset: u32) {
    emit_simd_op(code, 0);
    write_memarg(code, offset);
}

#[inline]
fn emit_v128_store(code: &mut Vec<u8>, offset: u32) {
    emit_simd_op(code, 11);
    write_memarg(code, offset);
}

pub(crate) fn emit_vec4f32_eq(emitter: &mut FnEmitter<'_>, lhs_loc: u32, rhs_loc: u32) {
    for lane in 0u32..4 {
        let off = lane * 4;
        emitter.emit_local_get(lhs_loc);
        emitter.code.push(0x2A); // f32.load
        write_memarg(&mut emitter.code, off);
        emitter.emit_local_get(rhs_loc);
        emitter.code.push(0x2A); // f32.load
        write_memarg(&mut emitter.code, off);
        emitter.code.push(0x5B); // f32.eq
        if lane > 0 {
            emitter.code.push(0x71); // i32.and
        }
    }
}

pub(crate) fn emit_vec4i64_eq(emitter: &mut FnEmitter<'_>, lhs_loc: u32, rhs_loc: u32) {
    for lane in 0u32..4 {
        let off = lane * 8;
        emitter.emit_local_get(lhs_loc);
        emitter.code.push(0x29); // i64.load
        write_memarg(&mut emitter.code, off);
        emitter.emit_local_get(rhs_loc);
        emitter.code.push(0x29); // i64.load
        write_memarg(&mut emitter.code, off);
        emitter.code.push(0x51); // i64.eq
        if lane > 0 {
            emitter.code.push(0x71); // i32.and
        }
    }
}

pub(crate) fn emit_vec8u8_eq(emitter: &mut FnEmitter<'_>, lhs_loc: u32, rhs_loc: u32) {
    emitter.emit_local_get(lhs_loc);
    emitter.code.push(0x29); // i64.load
    write_memarg(&mut emitter.code, 0);
    emitter.emit_local_get(rhs_loc);
    emitter.code.push(0x29); // i64.load
    write_memarg(&mut emitter.code, 0);
    emitter.code.push(0x51); // i64.eq
}

#[inline(never)]
pub(crate) fn emit_simd_builtin(
    emitter: &mut FnEmitter<'_>,
    op: BuiltinOp,
    args: &[HirExpr],
) -> Result<(), WasmError> {
    if emitter.simd128 {
        emit_simd_builtin_v128(emitter, op, args)
    } else {
        emit_simd_builtin_mvp(emitter, op, args)
    }
}

/// Wasm 1.0 MVP deterministic lowering (zero host imports, works in `wasmi 2.0` + every browser).
#[inline(never)]
fn emit_simd_builtin_mvp(
    emitter: &mut FnEmitter<'_>,
    op: BuiltinOp,
    args: &[HirExpr],
) -> Result<(), WasmError> {
    match op {
        BuiltinOp::Vec4f32Splat => {
            let x_loc = emitter.alloc_local(WASM_F32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(x_loc);
            for lane in 0u32..4 {
                emitter.emit_local_get(dst);
                emitter.emit_local_get(x_loc);
                emitter.code.push(0x38); // f32.store
                write_memarg(&mut emitter.code, lane * 4);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4f32New => {
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            for (lane, arg) in args.iter().enumerate() {
                emitter.emit_local_get(dst);
                emitter.emit_expr(arg)?;
                emitter.code.push(0x38); // f32.store
                write_memarg(&mut emitter.code, (lane as u32) * 4);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4f32Add
        | BuiltinOp::Vec4f32Sub
        | BuiltinOp::Vec4f32Mul
        | BuiltinOp::Vec4f32Div
        | BuiltinOp::Vec4f32Min
        | BuiltinOp::Vec4f32Max => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            let fop: u8 = match op {
                BuiltinOp::Vec4f32Add => 0x92, // f32.add
                BuiltinOp::Vec4f32Sub => 0x93, // f32.sub
                BuiltinOp::Vec4f32Mul => 0x94, // f32.mul
                BuiltinOp::Vec4f32Div => 0x95, // f32.div
                BuiltinOp::Vec4f32Min => 0x96, // f32.min
                _ => 0x97,                     // f32.max
            };
            for lane in 0u32..4 {
                let off = lane * 4;
                emitter.emit_local_get(dst);
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x2A); // f32.load
                write_memarg(&mut emitter.code, off);
                emitter.emit_local_get(b_ptr);
                emitter.code.push(0x2A);
                write_memarg(&mut emitter.code, off);
                emitter.code.push(fop);
                emitter.code.push(0x38); // f32.store
                write_memarg(&mut emitter.code, off);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4f32Dot => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            // ((a0*b0 + a1*b1) + (a2*b2 + a3*b3))
            for lane in 0u32..4 {
                let off = lane * 4;
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x2A);
                write_memarg(&mut emitter.code, off);
                emitter.emit_local_get(b_ptr);
                emitter.code.push(0x2A);
                write_memarg(&mut emitter.code, off);
                emitter.code.push(0x94); // f32.mul
                if lane == 1 || lane == 3 {
                    emitter.code.push(0x92); // f32.add
                }
            }
            emitter.code.push(0x92); // f32.add
            Ok(())
        }
        BuiltinOp::Vec4f32Sum => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            for lane in 0u32..4 {
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x2A);
                write_memarg(&mut emitter.code, lane * 4);
                if lane == 1 || lane == 3 {
                    emitter.code.push(0x92);
                }
            }
            emitter.code.push(0x92);
            Ok(())
        }
        BuiltinOp::Vec4f32Lane => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let idx_loc = emitter.alloc_local(WASM_I64);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(idx_loc);
            emitter.emit_local_get(idx_loc);
            emitter.code.push(0x42);
            write_sleb128_i64(&mut emitter.code, 4);
            emitter.code.push(0x5A); // i64.ge_u
            emitter.code.push(0x04);
            emitter.code.push(0x40);
            emitter.code.push(0x00); // unreachable
            emitter.code.push(0x0B);
            emitter.emit_local_get(a_ptr);
            emitter.emit_local_get(idx_loc);
            emitter.code.push(0xA7); // i32.wrap_i64
            emitter.code.push(0x41);
            write_sleb128_i32(&mut emitter.code, 2);
            emitter.code.push(0x74); // i32.shl
            emitter.code.push(0x6A); // i32.add
            emitter.code.push(0x2A); // f32.load
            write_memarg(&mut emitter.code, 0);
            Ok(())
        }
        BuiltinOp::Vec4i64Splat => {
            let x_loc = emitter.alloc_local(WASM_I64);
            let dst = emitter.alloc_slot_ptr_local(32, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(x_loc);
            for lane in 0u32..4 {
                emitter.emit_local_get(dst);
                emitter.emit_local_get(x_loc);
                emitter.code.push(0x37); // i64.store
                write_memarg(&mut emitter.code, lane * 8);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4i64New => {
            let dst = emitter.alloc_slot_ptr_local(32, 16);
            for (lane, arg) in args.iter().enumerate() {
                emitter.emit_local_get(dst);
                emitter.emit_expr(arg)?;
                emitter.code.push(0x37); // i64.store
                write_memarg(&mut emitter.code, (lane as u32) * 8);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4i64Add | BuiltinOp::Vec4i64Sub | BuiltinOp::Vec4i64Mul => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(32, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            let iop: u8 = match op {
                BuiltinOp::Vec4i64Add => 0x7C, // i64.add
                BuiltinOp::Vec4i64Sub => 0x7D, // i64.sub
                _ => 0x7E,                     // i64.mul
            };
            for lane in 0u32..4 {
                let off = lane * 8;
                emitter.emit_local_get(dst);
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x29); // i64.load
                write_memarg(&mut emitter.code, off);
                emitter.emit_local_get(b_ptr);
                emitter.code.push(0x29);
                write_memarg(&mut emitter.code, off);
                emitter.code.push(iop);
                emitter.code.push(0x37); // i64.store
                write_memarg(&mut emitter.code, off);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4i64Dot => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            for lane in 0u32..4 {
                let off = lane * 8;
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x29);
                write_memarg(&mut emitter.code, off);
                emitter.emit_local_get(b_ptr);
                emitter.code.push(0x29);
                write_memarg(&mut emitter.code, off);
                emitter.code.push(0x7E); // i64.mul
                if lane > 0 {
                    emitter.code.push(0x7C); // i64.add
                }
            }
            Ok(())
        }
        BuiltinOp::Vec4i64Sum => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            for lane in 0u32..4 {
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x29);
                write_memarg(&mut emitter.code, lane * 8);
                if lane > 0 {
                    emitter.code.push(0x7C);
                }
            }
            Ok(())
        }
        BuiltinOp::Vec4i64Lane => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let idx_loc = emitter.alloc_local(WASM_I64);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(idx_loc);
            emitter.emit_local_get(idx_loc);
            emitter.code.push(0x42);
            write_sleb128_i64(&mut emitter.code, 4);
            emitter.code.push(0x5A); // i64.ge_u
            emitter.code.push(0x04);
            emitter.code.push(0x40);
            emitter.code.push(0x00);
            emitter.code.push(0x0B);
            emitter.emit_local_get(a_ptr);
            emitter.emit_local_get(idx_loc);
            emitter.code.push(0xA7);
            emitter.code.push(0x41);
            write_sleb128_i32(&mut emitter.code, 3);
            emitter.code.push(0x74);
            emitter.code.push(0x6A);
            emitter.code.push(0x29);
            write_memarg(&mut emitter.code, 0);
            Ok(())
        }
        BuiltinOp::Vec8u8Splat => {
            let b_loc = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(b_loc);
            for lane in 0u32..8 {
                emitter.emit_local_get(dst);
                emitter.emit_local_get(b_loc);
                emitter.code.push(0x3A); // i32.store8
                write_memarg(&mut emitter.code, lane);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec8u8FromI64 => {
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_local_get(dst);
            emitter.emit_expr(&args[0])?;
            emitter.code.push(0x37); // i64.store (Wasm linear memory is little-endian!)
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec8u8AddSat => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let sum_loc = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            for lane in 0u32..8 {
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x2D); // i32.load8_u
                write_memarg(&mut emitter.code, lane);
                emitter.emit_local_get(b_ptr);
                emitter.code.push(0x2D);
                write_memarg(&mut emitter.code, lane);
                emitter.code.push(0x6A); // i32.add
                emitter.emit_local_set(sum_loc);
                emitter.emit_local_get(dst);
                emitter.code.push(0x41);
                write_sleb128_i32(&mut emitter.code, 255);
                emitter.emit_local_get(sum_loc);
                emitter.emit_local_get(sum_loc);
                emitter.code.push(0x41);
                write_sleb128_i32(&mut emitter.code, 255);
                emitter.code.push(0x4B); // i32.gt_u
                emitter.code.push(0x1B); // select(255, sum, sum > 255)
                emitter.code.push(0x3A); // i32.store8
                write_memarg(&mut emitter.code, lane);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec8u8SubSat => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let av_loc = emitter.alloc_local(WASM_I32);
            let bv_loc = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            for lane in 0u32..8 {
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x2D);
                write_memarg(&mut emitter.code, lane);
                emitter.emit_local_set(av_loc);
                emitter.emit_local_get(b_ptr);
                emitter.code.push(0x2D);
                write_memarg(&mut emitter.code, lane);
                emitter.emit_local_set(bv_loc);
                emitter.emit_local_get(dst);
                emitter.emit_local_get(av_loc);
                emitter.emit_local_get(bv_loc);
                emitter.code.push(0x6B); // i32.sub
                emitter.code.push(0x41);
                write_sleb128_i32(&mut emitter.code, 0);
                emitter.emit_local_get(av_loc);
                emitter.emit_local_get(bv_loc);
                emitter.code.push(0x4F); // i32.ge_u
                emitter.code.push(0x1B); // select(a-b, 0, a >= b)
                emitter.code.push(0x3A);
                write_memarg(&mut emitter.code, lane);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec8u8Xor => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            emitter.emit_local_get(dst);
            emitter.emit_local_get(a_ptr);
            emitter.code.push(0x29); // i64.load
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_get(b_ptr);
            emitter.code.push(0x29);
            write_memarg(&mut emitter.code, 0);
            emitter.code.push(0x85); // i64.xor
            emitter.code.push(0x37); // i64.store
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec8u8Sum => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.code.push(0x42);
            write_sleb128_i64(&mut emitter.code, 0);
            for lane in 0u32..8 {
                emitter.emit_local_get(a_ptr);
                emitter.code.push(0x2D); // i32.load8_u
                write_memarg(&mut emitter.code, lane);
                emitter.code.push(0xAD); // i64.extend_i32_u
                emitter.code.push(0x7C); // i64.add
            }
            Ok(())
        }
        BuiltinOp::Vec8u8Lane => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let idx_loc = emitter.alloc_local(WASM_I64);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(idx_loc);
            emitter.emit_local_get(idx_loc);
            emitter.code.push(0x42);
            write_sleb128_i64(&mut emitter.code, 8);
            emitter.code.push(0x5A); // i64.ge_u
            emitter.code.push(0x04);
            emitter.code.push(0x40);
            emitter.code.push(0x00);
            emitter.code.push(0x0B);
            emitter.emit_local_get(a_ptr);
            emitter.emit_local_get(idx_loc);
            emitter.code.push(0xA7); // i32.wrap_i64
            emitter.code.push(0x6A); // i32.add
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            Ok(())
        }
        other => Err(WasmError::Unsupported(format!(
            "SIMD builtin {other:?} no soportado en Wasm"
        ))),
    }
}

/// Native W3C WebAssembly SIMD128 (`0xFD`) lowering for V8 / SpiderMonkey / Wasmtime.
#[inline(never)]
fn emit_simd_builtin_v128(
    emitter: &mut FnEmitter<'_>,
    op: BuiltinOp,
    args: &[HirExpr],
) -> Result<(), WasmError> {
    match op {
        BuiltinOp::Vec4f32Add
        | BuiltinOp::Vec4f32Sub
        | BuiltinOp::Vec4f32Mul
        | BuiltinOp::Vec4f32Div
        | BuiltinOp::Vec4f32Min
        | BuiltinOp::Vec4f32Max => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            let simd_op: u32 = match op {
                BuiltinOp::Vec4f32Add => 228,
                BuiltinOp::Vec4f32Sub => 229,
                BuiltinOp::Vec4f32Mul => 230,
                BuiltinOp::Vec4f32Div => 231,
                BuiltinOp::Vec4f32Min => 232,
                _ => 233,
            };
            emitter.emit_local_get(dst);
            emitter.emit_local_get(a_ptr);
            emit_v128_load(&mut emitter.code, 0);
            emitter.emit_local_get(b_ptr);
            emit_v128_load(&mut emitter.code, 0);
            emit_simd_op(&mut emitter.code, simd_op);
            emit_v128_store(&mut emitter.code, 0);
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec4f32Dot => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let prod = emitter.alloc_local(WASM_V128);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            emitter.emit_local_get(a_ptr);
            emit_v128_load(&mut emitter.code, 0);
            emitter.emit_local_get(b_ptr);
            emit_v128_load(&mut emitter.code, 0);
            emit_simd_op(&mut emitter.code, 230); // f32x4.mul
            emitter.emit_local_set(prod);
            emitter.emit_local_get(prod);
            emit_simd_lane_op(&mut emitter.code, 31, 0);
            emitter.emit_local_get(prod);
            emit_simd_lane_op(&mut emitter.code, 31, 1);
            emitter.code.push(0x92);
            emitter.emit_local_get(prod);
            emit_simd_lane_op(&mut emitter.code, 31, 2);
            emitter.emit_local_get(prod);
            emit_simd_lane_op(&mut emitter.code, 31, 3);
            emitter.code.push(0x92);
            emitter.code.push(0x92);
            Ok(())
        }
        BuiltinOp::Vec4i64Add | BuiltinOp::Vec4i64Sub | BuiltinOp::Vec4i64Mul => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(32, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            let simd_op: u32 = match op {
                BuiltinOp::Vec4i64Add => 206, // i64x2.add
                BuiltinOp::Vec4i64Sub => 209, // i64x2.sub
                _ => 213,                     // i64x2.mul
            };
            for off in [0u32, 16u32] {
                emitter.emit_local_get(dst);
                emitter.emit_local_get(a_ptr);
                emit_v128_load(&mut emitter.code, off);
                emitter.emit_local_get(b_ptr);
                emit_v128_load(&mut emitter.code, off);
                emit_simd_op(&mut emitter.code, simd_op);
                emit_v128_store(&mut emitter.code, off);
            }
            emitter.emit_local_get(dst);
            Ok(())
        }
        BuiltinOp::Vec8u8AddSat | BuiltinOp::Vec8u8SubSat | BuiltinOp::Vec8u8Xor => {
            let a_ptr = emitter.alloc_local(WASM_I32);
            let b_ptr = emitter.alloc_local(WASM_I32);
            let dst = emitter.alloc_slot_ptr_local(16, 16);
            emitter.emit_expr(&args[0])?;
            emitter.emit_local_set(a_ptr);
            emitter.emit_expr(&args[1])?;
            emitter.emit_local_set(b_ptr);
            let simd_op: u32 = match op {
                BuiltinOp::Vec8u8AddSat => 112, // i8x16.add_sat_u
                BuiltinOp::Vec8u8SubSat => 115, // i8x16.sub_sat_u
                _ => 81,                        // v128.xor
            };
            emitter.emit_local_get(dst);
            emitter.emit_local_get(a_ptr);
            emit_v128_load(&mut emitter.code, 0);
            emitter.emit_local_get(b_ptr);
            emit_v128_load(&mut emitter.code, 0);
            emit_simd_op(&mut emitter.code, simd_op);
            emit_v128_store(&mut emitter.code, 0);
            emitter.emit_local_get(dst);
            Ok(())
        }
        _ => emit_simd_builtin_mvp(emitter, op, args),
    }
}
