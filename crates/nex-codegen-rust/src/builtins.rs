use super::*;

#[inline(never)]
pub(super) fn emit_builtin(
    op: BuiltinOp,
    args: &[HirExpr],
    ret_ty: TypeId,
    ctx: &EmitCtx,
) -> String {
    match op {
        BuiltinOp::ClockNow => "nex_clock_now()".to_string(),
        BuiltinOp::JsonGetStr => format!(
            "nex_json_get_str({}, {})",
            emit_ref(&args[0], ctx),
            emit_ref(&args[1], ctx)
        ),
        BuiltinOp::JsonGetI64 => format!(
            "nex_json_get_i64({}, {})",
            emit_ref(&args[0], ctx),
            emit_ref(&args[1], ctx)
        ),
        BuiltinOp::JsonGetF64 => format!(
            "nex_json_get_f64({}, {})",
            emit_ref(&args[0], ctx),
            emit_ref(&args[1], ctx)
        ),
        BuiltinOp::JsonGetBool => format!(
            "nex_json_get_bool({}, {})",
            emit_ref(&args[0], ctx),
            emit_ref(&args[1], ctx)
        ),
        BuiltinOp::JsonGetRaw => format!(
            "nex_json_get_raw({}, {})",
            emit_ref(&args[0], ctx),
            emit_ref(&args[1], ctx)
        ),
        BuiltinOp::Vec4f32Splat => format!("[{}; 4]", emit_expr(&args[0], false, ctx)),
        BuiltinOp::Vec4f32New => format!(
            "[{}, {}, {}, {}]",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx),
            emit_expr(&args[2], false, ctx),
            emit_expr(&args[3], false, ctx)
        ),
        BuiltinOp::Vec4f32Add => format!(
            "{{ let __a = {}; let __b = {}; [__a[0] + __b[0], __a[1] + __b[1], __a[2] + __b[2], __a[3] + __b[3]] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Sub => format!(
            "{{ let __a = {}; let __b = {}; [__a[0] - __b[0], __a[1] - __b[1], __a[2] - __b[2], __a[3] - __b[3]] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Mul => format!(
            "{{ let __a = {}; let __b = {}; [__a[0] * __b[0], __a[1] * __b[1], __a[2] * __b[2], __a[3] * __b[3]] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Div => format!(
            "{{ let __a = {}; let __b = {}; [__a[0] / __b[0], __a[1] / __b[1], __a[2] / __b[2], __a[3] / __b[3]] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Min => format!(
            "{{ let __a = {}; let __b = {}; [__a[0].min(__b[0]), __a[1].min(__b[1]), __a[2].min(__b[2]), __a[3].min(__b[3])] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Max => format!(
            "{{ let __a = {}; let __b = {}; [__a[0].max(__b[0]), __a[1].max(__b[1]), __a[2].max(__b[2]), __a[3].max(__b[3])] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Dot => format!(
            "{{ let __a = {}; let __b = {}; ((__a[0] * __b[0]) + (__a[1] * __b[1])) + ((__a[2] * __b[2]) + (__a[3] * __b[3])) }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4f32Sum => format!(
            "{{ let __a = {}; (__a[0] + __a[1]) + (__a[2] + __a[3]) }}",
            emit_expr(&args[0], false, ctx)
        ),
        BuiltinOp::Vec4f32Lane => format!(
            "{{ let __a = {}; let __i = {}; assert!((0..4).contains(&__i), \"vec4f32_lane out of bounds\"); __a[__i as usize] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4i64Splat => format!("[{}; 4]", emit_expr(&args[0], false, ctx)),
        BuiltinOp::Vec4i64New => format!(
            "[{}, {}, {}, {}]",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx),
            emit_expr(&args[2], false, ctx),
            emit_expr(&args[3], false, ctx)
        ),
        BuiltinOp::Vec4i64Add => format!(
            "{{ let __a = {}; let __b = {}; [__a[0].wrapping_add(__b[0]), __a[1].wrapping_add(__b[1]), __a[2].wrapping_add(__b[2]), __a[3].wrapping_add(__b[3])] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4i64Sub => format!(
            "{{ let __a = {}; let __b = {}; [__a[0].wrapping_sub(__b[0]), __a[1].wrapping_sub(__b[1]), __a[2].wrapping_sub(__b[2]), __a[3].wrapping_sub(__b[3])] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4i64Mul => format!(
            "{{ let __a = {}; let __b = {}; [__a[0].wrapping_mul(__b[0]), __a[1].wrapping_mul(__b[1]), __a[2].wrapping_mul(__b[2]), __a[3].wrapping_mul(__b[3])] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4i64Dot => format!(
            "{{ let __a = {}; let __b = {}; __a[0].wrapping_mul(__b[0]).wrapping_add(__a[1].wrapping_mul(__b[1])).wrapping_add(__a[2].wrapping_mul(__b[2])).wrapping_add(__a[3].wrapping_mul(__b[3])) }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec4i64Sum => format!(
            "{{ let __a = {}; __a[0].wrapping_add(__a[1]).wrapping_add(__a[2]).wrapping_add(__a[3]) }}",
            emit_expr(&args[0], false, ctx)
        ),
        BuiltinOp::Vec4i64Lane => format!(
            "{{ let __a = {}; let __i = {}; assert!((0..4).contains(&__i), \"vec4i64_lane out of bounds\"); __a[__i as usize] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec8u8Splat => format!("[{}; 8]", emit_expr(&args[0], false, ctx)),
        BuiltinOp::Vec8u8FromI64 => format!("({}).to_le_bytes()", emit_expr(&args[0], false, ctx)),
        BuiltinOp::Vec8u8AddSat => format!(
            "{{ let __a = {}; let __b = {}; let mut __o = [0u8; 8]; for __k in 0..8 {{ __o[__k] = __a[__k].saturating_add(__b[__k]); }} __o }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec8u8SubSat => format!(
            "{{ let __a = {}; let __b = {}; let mut __o = [0u8; 8]; for __k in 0..8 {{ __o[__k] = __a[__k].saturating_sub(__b[__k]); }} __o }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec8u8Xor => format!(
            "{{ let __a = {}; let __b = {}; let mut __o = [0u8; 8]; for __k in 0..8 {{ __o[__k] = __a[__k] ^ __b[__k]; }} __o }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::Vec8u8Sum => format!(
            "{{ let __a = {}; __a.iter().map(|&__x| i64::from(__x)).sum::<i64>() }}",
            emit_expr(&args[0], false, ctx)
        ),
        BuiltinOp::Vec8u8Lane => format!(
            "{{ let __a = {}; let __i = {}; assert!((0..8).contains(&__i), \"vec8u8_lane out of bounds\"); __a[__i as usize] }}",
            emit_expr(&args[0], false, ctx),
            emit_expr(&args[1], false, ctx)
        ),
        BuiltinOp::ReadFile => format!("nex_read_file({})", emit_ref(&args[0], ctx)),
        BuiltinOp::WriteFile => format!(
            "nex_write_file({}, {})",
            emit_ref(&args[0], ctx),
            emit_ref(&args[1], ctx)
        ),
        BuiltinOp::ReadStdin => "nex_read_stdin()".to_string(),
        BuiltinOp::Args => "std::env::args().skip(1).collect::<Vec<String>>()".to_string(),
        BuiltinOp::Abs
        | BuiltinOp::Sqrt
        | BuiltinOp::Floor
        | BuiltinOp::Ceil
        | BuiltinOp::Trunc
        | BuiltinOp::Round
        | BuiltinOp::CopysignF64
        | BuiltinOp::IsNanF64
        | BuiltinOp::IsFiniteF64
        | BuiltinOp::PowF64
        | BuiltinOp::SinF64
        | BuiltinOp::CosF64
        | BuiltinOp::LnF64
        | BuiltinOp::ExpF64
        | BuiltinOp::Log10F64
        | BuiltinOp::Atan2F64
        | BuiltinOp::HypotF64
        | BuiltinOp::F64Min
        | BuiltinOp::F64Max
        | BuiltinOp::I64ToF64
        | BuiltinOp::F64ToI64
        | BuiltinOp::F64ToI64Checked
        | BuiltinOp::Min
        | BuiltinOp::Max
        | BuiltinOp::Clamp
        | BuiltinOp::Contains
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
        | BuiltinOp::StrTrimStart
        | BuiltinOp::StrTrimEnd
        | BuiltinOp::StrCount
        | BuiltinOp::MapContainsKey
        | BuiltinOp::StrStripPrefix
        | BuiltinOp::StrStripSuffix
        | BuiltinOp::StrIsAscii
        | BuiltinOp::ListMinF64
        | BuiltinOp::ListMaxF64
        | BuiltinOp::ListCount
        | BuiltinOp::MapGetOr
        | BuiltinOp::MapMerge
        | BuiltinOp::MapIsEmpty
        | BuiltinOp::ListIndexOf
        | BuiltinOp::ListRange
        | BuiltinOp::ListSortDesc
        | BuiltinOp::ListZipStr
        | BuiltinOp::ListUniqueCount
        | BuiltinOp::I64ToHex
        | BuiltinOp::I64ToBin
        | BuiltinOp::ParseI64Radix
        | BuiltinOp::StrReverse
        | BuiltinOp::StrIsEmpty
        | BuiltinOp::StrTrimMatches => emit_builtin_part1(op, args, ctx),
        BuiltinOp::BytesPush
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
        | BuiltinOp::Sar
        | BuiltinOp::BitGet
        | BuiltinOp::BitSet
        | BuiltinOp::BitClear
        | BuiltinOp::BitToggle
        | BuiltinOp::BitMask
        | BuiltinOp::BitExtract
        | BuiltinOp::SaturatingPow
        | BuiltinOp::BitReplace
        | BuiltinOp::WrappingPow
        | BuiltinOp::SignExtend
        | BuiltinOp::ZeroExtend
        | BuiltinOp::GcdI64
        | BuiltinOp::LcmI64
        | BuiltinOp::IsMultipleOf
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
        | BuiltinOp::CheckedShl
        | BuiltinOp::CheckedShr
        | BuiltinOp::CheckedPow
        | BuiltinOp::Signum
        | BuiltinOp::Midpoint
        | BuiltinOp::DivEuclid
        | BuiltinOp::RemEuclid
        | BuiltinOp::PowI64
        | BuiltinOp::IsPowerOfTwo
        | BuiltinOp::Ilog2
        | BuiltinOp::Ilog10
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
        | BuiltinOp::DivFloor => emit_builtin_bits_and_bytes(op, args, ctx),
        BuiltinOp::Ilog2Ceil
        | BuiltinOp::MidpointCeil
        | BuiltinOp::BitParity
        | BuiltinOp::F64LerpInv
        | BuiltinOp::F64Smoothstep
        | BuiltinOp::F64IsNormal
        | BuiltinOp::StrHamming
        | BuiltinOp::StrTruncateWords
        | BuiltinOp::ListIsStrictlySortedI64
        | BuiltinOp::ListUniqueI64
        | BuiltinOp::MapFilterValuesGtI64
        | BuiltinOp::MapDiffKeysStr
        | BuiltinOp::BytesXorRepeat => emit_builtin_tier24(op, args, ctx),
        BuiltinOp::BitExtractSigned
        | BuiltinOp::IsPow2OrZero
        | BuiltinOp::CheckedMulAdd
        | BuiltinOp::F64Hypot
        | BuiltinOp::F64Log1p
        | BuiltinOp::F64Expm1
        | BuiltinOp::StrIsAsciiAlnum
        | BuiltinOp::StrCollapseSpaces
        | BuiltinOp::ListCountGtI64
        | BuiltinOp::ListZipSumI64
        | BuiltinOp::MapIntersectKeysStr
        | BuiltinOp::BytesRleEncode
        | BuiltinOp::BytesRleDecode => emit_builtin_tier25(op, args, ctx),
        BuiltinOp::AlignUpPow2
        | BuiltinOp::AlignDownPow2
        | BuiltinOp::IsAlignedPow2
        | BuiltinOp::F64Fma
        | BuiltinOp::F64DivEuclid
        | BuiltinOp::F64Midpoint
        | BuiltinOp::StrCountWords
        | BuiltinOp::StrReverseWords
        | BuiltinOp::StrIsAsciiHex
        | BuiltinOp::ListAllUniqueI64
        | BuiltinOp::ListDeltasI64
        | BuiltinOp::MapCountValuesGtI64 => emit_builtin_tier26(op, args, ctx),
        BuiltinOp::BitClearLsb
        | BuiltinOp::BitIsolateLsb
        | BuiltinOp::BitTrailingMask
        | BuiltinOp::F64ToBitsI64
        | BuiltinOp::F64FromBitsI64
        | BuiltinOp::F64Signbit
        | BuiltinOp::StrIsAsciiBinary
        | BuiltinOp::StrDedupChars
        | BuiltinOp::ListSlidingSumI64
        | BuiltinOp::ListZipDiffI64
        | BuiltinOp::MapHasAllKeysStr
        | BuiltinOp::BytesIndexOf
        | BuiltinOp::BytesCrc16Ccitt => emit_builtin_tier27(op, args, ctx),
        BuiltinOp::ToU8
        | BuiltinOp::ToU16
        | BuiltinOp::ToU32
        | BuiltinOp::ToU64
        | BuiltinOp::ToI8
        | BuiltinOp::ToI16
        | BuiltinOp::ToI32
        | BuiltinOp::ToI64
        | BuiltinOp::ToF32
        | BuiltinOp::ToF64
        | BuiltinOp::AsU8Wrap
        | BuiltinOp::AsU16Wrap
        | BuiltinOp::AsU32Wrap
        | BuiltinOp::AsU64Bits
        | BuiltinOp::AsI64Bits
        | BuiltinOp::BytesGetU8
        | BuiltinOp::BytesPushU8
        | BuiltinOp::BytesReadU16Be
        | BuiltinOp::BytesReadU32Be => emit_builtin_tier28(op, args, ctx),
        BuiltinOp::AsyncYield => "NexYieldNow(false)".to_string(),
        BuiltinOp::AsyncJoin2 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            if let TypeId::FutureStruct(sid) = ret_ty {
                format!(
                    "async move {{ let (__a, __b) = NexJoin2::new({a}, {b}).await; NexStruct{} {{ f__0: __a, f__1: __b }} }}",
                    sid.0
                )
            } else {
                "async move { compile_error!(\"async_join2 requiere Future<tupla>\") }".to_string()
            }
        }
        BuiltinOp::AsyncHttpGet => {
            let url = emit_expr(&args[0], true, ctx);
            format!("nex_async_http_get(({url}).to_string())")
        }
        BuiltinOp::AsyncTcpRoundtrip => {
            let host = emit_expr(&args[0], true, ctx);
            let port = emit_expr(&args[1], false, ctx);
            let payload = emit_expr(&args[2], true, ctx);
            format!(
                "nex_async_tcp_roundtrip(({host}).to_string(), {port}, ({payload}).to_string())"
            )
        }
        _ => emit_builtin_part2(op, args, ret_ty, ctx),
    }
}

#[inline(never)]
fn emit_builtin_part1(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::Abs => {
            let a = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::F64 {
                format!("({a}).abs()")
            } else {
                format!("({a}).checked_abs().expect(\"i64 abs overflow\")")
            }
        }
        BuiltinOp::Sqrt => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).sqrt()")
        }
        BuiltinOp::Floor => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).floor()")
        }
        BuiltinOp::Ceil => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).ceil()")
        }
        BuiltinOp::Trunc => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).trunc()")
        }
        BuiltinOp::Round => {
            let a = emit_expr(&args[0], false, ctx);
            format!("({a}).round_ties_even()")
        }
        BuiltinOp::I64ToF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}) as f64)")
        }
        BuiltinOp::F64ToI64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __nex_f: f64 = ({a}); assert!(__nex_f.is_finite() && (-9223372036854775808.0..9223372036854775808.0).contains(&__nex_f), \"f64_to_i64 out of i64 range or NaN/Inf\"); __nex_f.trunc() as i64 }}"
            )
        }
        BuiltinOp::F64ToI64Checked => {
            let a = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __nex_f: f64 = ({a}); if __nex_f.is_finite() && (-9223372036854775808.0..9223372036854775808.0).contains(&__nex_f) {{ Some(__nex_f.trunc() as i64) }} else {{ None::<i64> }} }}"
            )
        }
        BuiltinOp::Min => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("({a}).min({b})")
        }
        BuiltinOp::Max => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("({a}).max({b})")
        }
        BuiltinOp::Clamp => {
            let x = emit_expr(&args[0], false, ctx);
            let lo = emit_expr(&args[1], false, ctx);
            let hi = emit_expr(&args[2], false, ctx);
            format!("({x}).clamp({lo}, {hi})")
        }
        BuiltinOp::Contains => {
            let t = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], true, ctx);
            if matches!(
                args[0].ty,
                TypeId::MapStringI64
                    | TypeId::MapStringF64
                    | TypeId::MapStringBool
                    | TypeId::MapStringString
            ) {
                format!("({t}).contains_key(({n}).as_str())")
            } else {
                format!("({t}).contains(({n}).as_str())")
            }
        }
        BuiltinOp::Trim => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).trim().to_string()")
        }
        BuiltinOp::ToUpper => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).to_uppercase()")
        }
        BuiltinOp::ToLower => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).to_lowercase()")
        }
        BuiltinOp::Split => {
            let s = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!(
                "({s}).split(({sep}).as_str()).map(|__p| __p.to_string()).collect::<Vec<String>>()"
            )
        }
        BuiltinOp::Join => {
            let xs = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!("({xs}).join(({sep}).as_str())")
        }
        BuiltinOp::Replace => {
            let s = emit_expr(&args[0], true, ctx);
            let from = emit_expr(&args[1], true, ctx);
            let to = emit_expr(&args[2], true, ctx);
            format!("({s}).replace(({from}).as_str(), ({to}).as_str())")
        }
        BuiltinOp::Append => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let elem = emit_expr(&args[1], true, ctx);
                format!("{{ let mut __v = ({xs}).to_vec(); __v.push(({elem}).to_string()); __v }}")
            } else if matches!(args[1].ty, TypeId::Struct(_) | TypeId::Enum(_)) {
                let elem = emit_expr(&args[1], true, ctx);
                format!("{{ let mut __v = ({xs}).to_vec(); __v.push(({elem}).clone()); __v }}")
            } else {
                let elem = emit_expr(&args[1], false, ctx);
                format!("{{ let mut __v = ({xs}).to_vec(); __v.push({elem}); __v }}")
            }
        }
        BuiltinOp::ListSlice => {
            let xs = emit_expr(&args[0], true, ctx);
            let s = emit_expr(&args[1], false, ctx);
            let e = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __src = {xs}; let __s = usize::try_from({s}).expect(\"list_slice start\"); let __e = usize::try_from({e}).expect(\"list_slice end\"); assert!(__s <= __e && __e <= __src.len(), \"list_slice bounds\"); __src[__s..__e].to_vec() }}"
            )
        }
        BuiltinOp::ListConcat => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let mut __out = ({a}).to_vec(); __out.extend_from_slice(({b}).as_slice()); __out }}"
            )
        }
        BuiltinOp::ListTake => {
            let xs = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __src = {xs}; let __n: i64 = ({n}); let __k = if __n <= 0 {{ 0 }} else {{ usize::try_from(__n).unwrap_or(__src.len()).min(__src.len()) }}; __src[..__k].to_vec() }}"
            )
        }
        BuiltinOp::ListDrop => {
            let xs = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __src = {xs}; let __n: i64 = ({n}); let __k = if __n <= 0 {{ 0 }} else {{ usize::try_from(__n).unwrap_or(__src.len()).min(__src.len()) }}; __src[__k..].to_vec() }}"
            )
        }
        BuiltinOp::ListFirst => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).first().cloned()")
        }
        BuiltinOp::ListLast => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).last().cloned()")
        }
        BuiltinOp::ListContains => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let v = emit_expr(&args[1], true, ctx);
                format!("({xs}).iter().any(|__el| __el.as_str() == ({v}).as_str())")
            } else {
                let v = emit_expr(&args[1], false, ctx);
                format!("({xs}).contains(&({v}))")
            }
        }
        BuiltinOp::ListDedup => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListString {
                format!(
                    "{{ let mut __seen = std::collections::BTreeSet::<String>::new(); let mut __out = Vec::<String>::new(); for __x in ({xs}).iter() {{ if __seen.insert(__x.clone()) {{ __out.push(__x.clone()); }} }} __out }}"
                )
            } else {
                format!(
                    "{{ let mut __seen = std::collections::BTreeSet::new(); let mut __out = Vec::new(); for &__x in ({xs}).iter() {{ if __seen.insert(__x) {{ __out.push(__x); }} }} __out }}"
                )
            }
        }
        BuiltinOp::ListSumI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!(
                "({xs}).iter().copied().try_fold(0i64, i64::checked_add).expect(\"list_sum_i64 overflow\")"
            )
        }
        BuiltinOp::ListSumF64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().fold(0.0_f64, |__acc, __x| __acc + __x)")
        }
        BuiltinOp::ListMinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().min()")
        }
        BuiltinOp::ListMaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().max()")
        }
        BuiltinOp::StrTrimStart => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).trim_start().to_string()")
        }
        BuiltinOp::StrTrimEnd => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).trim_end().to_string()")
        }
        BuiltinOp::StrCount => {
            let hay = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __h = {hay}; let __n = {needle}; if __n.is_empty() {{ 0i64 }} else {{ __h.matches(__n.as_str()).count() as i64 }} }}"
            )
        }
        BuiltinOp::MapContainsKey => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], true, ctx);
            format!("({m}).contains_key(({k}).as_str())")
        }
        BuiltinOp::StrStripPrefix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).strip_prefix(({p}).as_str()).map(str::to_string)")
        }
        BuiltinOp::StrStripSuffix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).strip_suffix(({p}).as_str()).map(str::to_string)")
        }
        BuiltinOp::StrIsAscii => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).is_ascii()")
        }
        BuiltinOp::ListMinF64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().min_by(f64::total_cmp)")
        }
        BuiltinOp::ListMaxF64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("({xs}).iter().copied().max_by(f64::total_cmp)")
        }
        BuiltinOp::ListCount => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let v = emit_expr(&args[1], true, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().filter(|__el| __el.as_str() == __t.as_str()).count() as i64 }}"
                )
            } else {
                let v = emit_expr(&args[1], false, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().filter(|&&__el| __el == __t).count() as i64 }}"
                )
            }
        }
        BuiltinOp::MapGetOr => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], true, ctx);
            let d = emit_expr(&args[2], false, ctx);
            format!("({m}).get(({k}).as_str()).cloned().unwrap_or({d})")
        }
        BuiltinOp::MapMerge => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let mut __m = ({a}).clone(); for (__k, __v) in ({b}).iter() {{ __m.insert(__k.clone(), __v.clone()); }} __m }}"
            )
        }
        BuiltinOp::ListIndexOf => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let v = emit_expr(&args[1], true, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().position(|__el| __el.as_str() == __t.as_str()).map(|__i| __i as i64) }}"
                )
            } else {
                let v = emit_expr(&args[1], false, ctx);
                format!(
                    "{{ let __t = {v}; ({xs}).iter().position(|&__el| __el == __t).map(|__i| __i as i64) }}"
                )
            }
        }
        BuiltinOp::ListRange => {
            let s = emit_expr(&args[0], false, ctx);
            let e = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s: i64 = ({s}); let __e: i64 = ({e}); if __e <= __s {{ Vec::<i64>::new() }} else {{ let __n = i128::from(__e) - i128::from(__s); assert!(__n <= 1_000_000, \"list_range limit exceeded\"); (__s..__e).collect::<Vec<i64>>() }} }}"
            )
        }
        BuiltinOp::StrReverse => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).chars().rev().collect::<String>()")
        }
        BuiltinOp::CopysignF64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).copysign({b}))")
        }
        BuiltinOp::IsNanF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).is_nan())")
        }
        BuiltinOp::IsFiniteF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).is_finite())")
        }
        BuiltinOp::StrIsEmpty => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).is_empty()")
        }
        BuiltinOp::StrTrimMatches => {
            let s = emit_expr(&args[0], true, ctx);
            let ch = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __pat = {ch}; ({s}).trim_matches(|__c| __pat.contains(__c)).to_string() }}"
            )
        }
        BuiltinOp::ListSortDesc => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListF64 {
                format!("{{ let mut __v = ({xs}).clone(); __v.sort_by(|__a, __b| __b.total_cmp(__a)); __v }}")
            } else {
                format!(
                    "{{ let mut __v = ({xs}).clone(); __v.sort_by(|__a, __b| __b.cmp(__a)); __v }}"
                )
            }
        }
        BuiltinOp::ListZipStr => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            let sep = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __sep = {sep}; ({a}).iter().zip(({b}).iter()).map(|(__x, __y)| format!(\"{{__x}}{{__sep}}{{__y}}\")).collect::<Vec<String>>() }}"
            )
        }
        BuiltinOp::MapIsEmpty => {
            let m = emit_expr(&args[0], true, ctx);
            format!("({m}).is_empty()")
        }
        BuiltinOp::PowF64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).powf({b}))")
        }
        BuiltinOp::SinF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).sin())")
        }
        BuiltinOp::CosF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).cos())")
        }
        BuiltinOp::LnF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).ln())")
        }
        BuiltinOp::ExpF64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).exp())")
        }
        BuiltinOp::Log10F64 => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).log10())")
        }
        BuiltinOp::Atan2F64 => {
            let y = emit_expr(&args[0], false, ctx);
            let x = emit_expr(&args[1], false, ctx);
            format!("(({y}).atan2({x}))")
        }
        BuiltinOp::HypotF64 => {
            let x = emit_expr(&args[0], false, ctx);
            let y = emit_expr(&args[1], false, ctx);
            format!("(({x}).hypot({y}))")
        }
        BuiltinOp::F64Min => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).min({b}))")
        }
        BuiltinOp::F64Max => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).max({b}))")
        }
        BuiltinOp::I64ToHex => {
            let n = emit_expr(&args[0], false, ctx);
            format!("format!(\"{{:x}}\", ({n}) as u64)")
        }
        BuiltinOp::I64ToBin => {
            let n = emit_expr(&args[0], false, ctx);
            format!("format!(\"{{:b}}\", ({n}) as u64)")
        }
        BuiltinOp::ParseI64Radix => {
            let s = emit_expr(&args[0], true, ctx);
            let r = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s = {s}; let __r: i64 = ({r}); if !(2..=36).contains(&__r) {{ Err::<i64, String>(format!(\"radix fuera de rango [2, 36]: {{__r}}\")) }} else {{ i64::from_str_radix(__s.trim(), __r as u32).map_err(|_| format!(\"no se pudo analizar '{{__s}}' en base {{__r}}\")) }} }}"
            )
        }
        BuiltinOp::ListUniqueCount => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListF64 {
                format!(
                    "{{ let __xs = {xs}; let __set: std::collections::HashSet<u64> = __xs.iter().map(|__f| __f.to_bits()).collect(); __set.len() as i64 }}"
                )
            } else {
                format!(
                    "{{ let __xs = {xs}; let __set: std::collections::HashSet<_> = __xs.iter().collect(); __set.len() as i64 }}"
                )
            }
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_part2(op: BuiltinOp, args: &[HirExpr], ret_ty: TypeId, ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::StrLines => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).lines().map(str::to_string).collect::<Vec<String>>()")
        }
        BuiltinOp::StrChars => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).chars().map(|__c| __c.to_string()).collect::<Vec<String>>()")
        }
        BuiltinOp::StrSplitWhitespace => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).split_whitespace().map(str::to_string).collect::<Vec<String>>()")
        }
        BuiltinOp::StrReplaceFirst => {
            let s = emit_expr(&args[0], true, ctx);
            let from = emit_expr(&args[1], true, ctx);
            let to = emit_expr(&args[2], true, ctx);
            format!("({s}).replacen(({from}).as_str(), ({to}).as_str(), 1)")
        }
        BuiltinOp::MapKeys => {
            let m = emit_expr(&args[0], true, ctx);
            format!("({m}).keys().cloned().collect::<Vec<String>>()")
        }
        BuiltinOp::MapValues => {
            let m = emit_expr(&args[0], true, ctx);
            match args[0].ty {
                TypeId::MapStringString => {
                    format!("({m}).values().cloned().collect::<Vec<String>>()")
                }
                TypeId::MapStringF64 => format!("({m}).values().copied().collect::<Vec<f64>>()"),
                TypeId::MapStringBool => format!("({m}).values().copied().collect::<Vec<bool>>()"),
                _ => format!("({m}).values().copied().collect::<Vec<i64>>()"),
            }
        }
        BuiltinOp::MapRemove => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], true, ctx);
            format!("{{ let mut __m = ({m}).clone(); __m.remove(({k}).as_str()); __m }}")
        }
        BuiltinOp::Sort => {
            let xs = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::ListF64 {
                format!("{{ let mut __v = ({xs}).to_vec(); __v.sort_by(f64::total_cmp); __v }}")
            } else {
                format!("{{ let mut __v = ({xs}).to_vec(); __v.sort(); __v }}")
            }
        }
        BuiltinOp::Reverse => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let mut __v = ({xs}).to_vec(); __v.reverse(); __v }}")
        }
        BuiltinOp::StartsWith => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).starts_with(({p}).as_str())")
        }
        BuiltinOp::EndsWith => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("({s}).ends_with(({p}).as_str())")
        }
        BuiltinOp::ParseI64 => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "({s}).trim().parse::<i64>().map_err(|_| String::from(\"entero i64 inválido\"))"
            )
        }
        BuiltinOp::ParseF64 => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "({s}).trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| String::from(\"flotante f64 inválido\"))"
            )
        }
        BuiltinOp::ParseBool => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ match ({s}).trim().to_ascii_lowercase().as_str() {{ \"true\" => Ok(true), \"false\" => Ok(false), _ => Err(String::from(\"booleano inválido\")) }} }}"
            )
        }
        BuiltinOp::CharsLen => {
            let s = emit_expr(&args[0], true, ctx);
            format!("(({s}).chars().count() as i64)")
        }
        BuiltinOp::StrSlice => {
            let s = emit_expr(&args[0], true, ctx);
            let st = emit_expr(&args[1], false, ctx);
            let en = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __s = {s}; let __st = usize::try_from({st}).expect(\"str_slice negative start\"); let __en = usize::try_from({en}).expect(\"str_slice negative end\"); let __n = __s.chars().count(); assert!(__st <= __en && __en <= __n, \"str_slice out of bounds\"); __s.chars().skip(__st).take(__en - __st).collect::<String>() }}"
            )
        }
        BuiltinOp::StrIndexOf => {
            let hay = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __h = {hay}; let __n = {needle}; __h.find(__n.as_str()).map(|__b| __h[..__b].chars().count() as i64) }}"
            )
        }
        BuiltinOp::StrRepeat => {
            let s = emit_expr(&args[0], true, ctx);
            let count = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s = {s}; let __c = usize::try_from({count}).expect(\"str_repeat negative count\"); assert!(__s.len().checked_mul(__c).is_some_and(|__n| __n <= 16 * 1024 * 1024), \"str_repeat limit exceeded\"); __s.repeat(__c) }}"
            )
        }
        BuiltinOp::StrPadLeft => {
            let s = emit_expr(&args[0], true, ctx);
            let w = emit_expr(&args[1], false, ctx);
            let fill = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __s = {s}; let __w = usize::try_from({w}).expect(\"str_pad_left negative width\"); assert!(__w <= 1_048_576, \"str_pad_left width limit\"); let __ch = ({fill}).chars().next().unwrap_or(' '); let __cur = __s.chars().count(); if __cur >= __w {{ __s.to_string() }} else {{ let mut __out = String::new(); for _ in 0..(__w - __cur) {{ __out.push(__ch); }} __out.push_str(__s.as_str()); __out }} }}"
            )
        }
        BuiltinOp::StrPadRight => {
            let s = emit_expr(&args[0], true, ctx);
            let w = emit_expr(&args[1], false, ctx);
            let fill = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __s = {s}; let __w = usize::try_from({w}).expect(\"str_pad_right negative width\"); assert!(__w <= 1_048_576, \"str_pad_right width limit\"); let __ch = ({fill}).chars().next().unwrap_or(' '); let __cur = __s.chars().count(); if __cur >= __w {{ __s.to_string() }} else {{ let mut __out = __s.to_string(); for _ in 0..(__w - __cur) {{ __out.push(__ch); }} __out }} }}"
            )
        }
        BuiltinOp::IsSome => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_some()")
        }
        BuiltinOp::IsNone => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_none()")
        }
        BuiltinOp::IsOk => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_ok()")
        }
        BuiltinOp::IsErr => {
            let a = emit_expr(&args[0], true, ctx);
            format!("({a}).is_err()")
        }
        BuiltinOp::UnwrapOr => {
            let a = emit_expr(&args[0], true, ctx);
            let d = emit_expr(&args[1], false, ctx);
            if matches!(
                args[0].ty,
                TypeId::ResultI64
                    | TypeId::ResultF64
                    | TypeId::ResultBool
                    | TypeId::ResultString
                    | TypeId::ResultBytes
                    | TypeId::ResultStruct(_)
                    | TypeId::ResultEnum(_)
            ) {
                format!("({a}).as_ref().ok().cloned().unwrap_or({d})")
            } else {
                format!("({a}).as_ref().cloned().unwrap_or({d})")
            }
        }
        BuiltinOp::InputValue => {
            let id = emit_expr(&args[0], true, ctx);
            format!("self.inputs.get(({id}).as_str()).cloned().unwrap_or_default()")
        }
        BuiltinOp::ClearInput => {
            let id = emit_expr(&args[0], true, ctx);
            format!("{{ self.inputs.remove(({id}).as_str()); }}")
        }
        BuiltinOp::ChannelNew => {
            let cap = emit_expr(&args[0], false, ctx);
            if ret_ty == TypeId::ChannelString {
                format!("NexChannel::<String>::new({cap})")
            } else {
                format!("NexChannel::<i64>::new({cap})")
            }
        }
        BuiltinOp::ChannelStrNew => {
            let cap = emit_expr(&args[0], false, ctx);
            format!("NexChannel::<String>::new({cap})")
        }
        BuiltinOp::ChanSend => {
            let ch = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let val = emit_expr(&args[1], true, ctx);
                format!("({ch}).send(({val}).to_string())")
            } else {
                let val = emit_expr(&args[1], false, ctx);
                format!("({ch}).send({val})")
            }
        }
        BuiltinOp::ChanTrySend => {
            let ch = emit_expr(&args[0], true, ctx);
            if args[1].ty == TypeId::String {
                let val = emit_expr(&args[1], true, ctx);
                format!("({ch}).try_send(({val}).to_string())")
            } else {
                let val = emit_expr(&args[1], false, ctx);
                format!("({ch}).try_send({val})")
            }
        }
        BuiltinOp::ChanSelectRecv => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("NexChannel::select_recv({a}, {b})")
        }
        BuiltinOp::ChanRecv => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).recv()")
        }
        BuiltinOp::ChanClose => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).close()")
        }
        BuiltinOp::ChanTryRecv => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).try_recv()")
        }
        BuiltinOp::ChanLen => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).len()")
        }
        BuiltinOp::ChanIsClosed => {
            let ch = emit_expr(&args[0], true, ctx);
            format!("({ch}).is_closed()")
        }
        BuiltinOp::CancelTokenNew => "NexCancelToken::new()".to_string(),
        BuiltinOp::CancelChild => {
            let tok = emit_expr(&args[0], true, ctx);
            format!("({tok}).child()")
        }
        BuiltinOp::Cancel => {
            let tok = emit_expr(&args[0], true, ctx);
            format!("({tok}).cancel()")
        }
        BuiltinOp::IsCancelled => {
            let tok = emit_expr(&args[0], true, ctx);
            format!("({tok}).is_cancelled()")
        }
        BuiltinOp::BytesNew => "Vec::<u8>::new()".to_string(),
        BuiltinOp::BytesFromStr => {
            let s = emit_expr(&args[0], true, ctx);
            format!("({s}).as_bytes().to_vec()")
        }
        BuiltinOp::BytesToStr => {
            let b = emit_expr(&args[0], true, ctx);
            format!(
                "String::from_utf8(({b}).to_vec()).map_err(|_| String::from(\"UTF-8 inválido\"))"
            )
        }
        BuiltinOp::BytesToHex => {
            let b = emit_expr(&args[0], true, ctx);
            format!(
                "{{ const __HEX: &[u8; 16] = b\"0123456789abcdef\"; let __src = {b}; let __bs: &[u8] = __src.as_slice(); let mut __out = String::with_capacity(__bs.len() * 2); for &__x in __bs {{ __out.push(__HEX[(__x >> 4) as usize] as char); __out.push(__HEX[(__x & 0x0f) as usize] as char); }} __out }}"
            )
        }
        BuiltinOp::BytesStartsWith => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("({a}).as_slice().starts_with(({b}).as_slice())")
        }
        BuiltinOp::BytesEndsWith => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("({a}).as_slice().ends_with(({b}).as_slice())")
        }
        BuiltinOp::BytesEq => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("(({a}).as_slice() == ({b}).as_slice())")
        }
        BuiltinOp::BytesRepeat => {
            let b = emit_expr(&args[0], true, ctx);
            let c = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __src = {b}; let __c = usize::try_from({c}).expect(\"bytes_repeat negative count\"); assert!(__src.len().checked_mul(__c).is_some_and(|__n| __n <= 16 * 1024 * 1024), \"bytes_repeat limit exceeded\"); __src.repeat(__c) }}"
            )
        }
        BuiltinOp::BytesFind => {
            let hay = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __h = {hay}; let __n = {needle}; if __n.is_empty() {{ Some(0i64) }} else {{ __h.windows(__n.len()).position(|__w| __w == __n.as_slice()).map(|__i| __i as i64) }} }}"
            )
        }
        BuiltinOp::BytesFromHex => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __raw = {s}; let __s = __raw.trim(); assert!(__s.len() % 2 == 0, \"bytes_from_hex odd length\"); let __bs = __s.as_bytes(); let mut __out = Vec::with_capacity(__bs.len() / 2); let mut __i = 0usize; while __i < __bs.len() {{ let __pair = std::str::from_utf8(&__bs[__i..__i + 2]).expect(\"bytes_from_hex ascii\"); __out.push(u8::from_str_radix(__pair, 16).expect(\"bytes_from_hex hex\")); __i += 2; }} __out }}"
            )
        }
        BuiltinOp::StrSplitOnce | BuiltinOp::StrRsplitOnce => {
            let s = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            let sid = match ret_ty {
                TypeId::OptionStruct(id) => id.0,
                _ => 0,
            };
            let method = if op == BuiltinOp::StrSplitOnce {
                "split_once"
            } else {
                "rsplit_once"
            };
            format!(
                "{{ let __s = {s}; let __sep = {sep}; __s.{method}(__sep.as_str()).map(|(__a, __b)| NexStruct{sid} {{ f__0: __a.to_string(), f__1: __b.to_string() }}) }}"
            )
        }
        BuiltinOp::ListChunk => {
            let xs = emit_expr(&args[0], true, ctx);
            let sz = emit_expr(&args[1], false, ctx);
            let sep = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __xs = {xs}; let __sz: i64 = ({sz}); let __sep = {sep}; assert!(__sz >= 1, \"list_chunk size >= 1\"); __xs.chunks(__sz as usize).map(|__c| __c.join(__sep.as_str())).collect::<Vec<String>>() }}"
            )
        }
        BuiltinOp::ListWindowSum => {
            let xs = emit_expr(&args[0], true, ctx);
            let win = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __xs = {xs}; let __w: i64 = ({win}); assert!(__w >= 1, \"list_window_sum window >= 1\"); let __wu = __w as usize; if __wu > __xs.len() {{ Vec::<i64>::new() }} else {{ __xs.windows(__wu).map(|__sl| {{ let mut __acc: i64 = 0; for &__v in __sl {{ __acc = __acc.checked_add(__v).expect(\"list_window_sum overflow\"); }} __acc }}).collect::<Vec<i64>>() }} }}"
            )
        }
        BuiltinOp::MapFilterValues => {
            let m = emit_expr(&args[0], true, ctx);
            let lo = emit_expr(&args[1], false, ctx);
            let hi = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __m = {m}; let __lo: i64 = ({lo}); let __hi: i64 = ({hi}); __m.iter().filter(|(_, &__v)| __v >= __lo && __v <= __hi).map(|(__k, &__v)| (__k.clone(), __v)).collect::<std::collections::BTreeMap<String, i64>>() }}"
            )
        }
        BuiltinOp::F64Clamp => {
            let x = emit_expr(&args[0], false, ctx);
            let lo = emit_expr(&args[1], false, ctx);
            let hi = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __x: f64 = ({x}); let __lo: f64 = ({lo}); let __hi: f64 = ({hi}); assert!(!__lo.is_nan() && !__hi.is_nan() && __lo <= __hi, \"f64_clamp invalid bounds\"); __x.clamp(__lo, __hi) }}"
            )
        }
        BuiltinOp::LerpF64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let t = emit_expr(&args[2], false, ctx);
            format!("{{ let __a: f64 = ({a}); let __b: f64 = ({b}); let __t: f64 = ({t}); __a + (__b - __a) * __t }}")
        }
        BuiltinOp::StrLinesCount => {
            let s = emit_expr(&args[0], true, ctx);
            format!("(({s}).lines().count() as i64)")
        }
        BuiltinOp::StrCapitalize => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; let mut __cs = __s.chars(); match __cs.next() {{ None => String::new(), Some(__f) => {{ let mut __out = __f.to_uppercase().to_string(); __out.push_str(&__cs.as_str().to_lowercase()); __out }} }} }}"
            )
        }
        BuiltinOp::ListEnumerate => {
            let xs = emit_expr(&args[0], true, ctx);
            let sid = match ret_ty {
                TypeId::ListStruct(id) => id.0,
                _ => 0,
            };
            format!(
                "{{ let __xs = {xs}; __xs.iter().enumerate().map(|(__i, __s)| NexStruct{sid} {{ f__0: __i as i64, f__1: __s.clone() }}).collect::<Vec<NexStruct{sid}>>() }}"
            )
        }
        BuiltinOp::ListPartitionCount => {
            let xs = emit_expr(&args[0], true, ctx);
            let thr = emit_expr(&args[1], false, ctx);
            let sid = match ret_ty {
                TypeId::Struct(id) => id.0,
                _ => 0,
            };
            format!(
                "{{ let __xs = {xs}; let __thr: i64 = ({thr}); let mut __lo: i64 = 0; let mut __hi: i64 = 0; for &__v in __xs.iter() {{ if __v < __thr {{ __lo += 1; }} else {{ __hi += 1; }} }} NexStruct{sid} {{ f__0: __lo, f__1: __hi }} }}"
            )
        }
        BuiltinOp::MapInvertStr => {
            let m = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __m = {m}; let mut __inv = std::collections::BTreeMap::<String, String>::new(); for (__k, __v) in __m.iter() {{ __inv.insert(__v.clone(), __k.clone()); }} __inv }}"
            )
        }
        BuiltinOp::BytesReverse => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let mut __v = ({b}).clone(); __v.reverse(); __v }}")
        }
        BuiltinOp::F64Signum => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: f64 = ({x}); if __x.is_nan() {{ f64::NAN }} else if __x > 0.0 {{ 1.0f64 }} else if __x < 0.0 {{ -1.0f64 }} else {{ 0.0f64 }} }}")
        }
        BuiltinOp::F64RemEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).rem_euclid({b}))")
        }
        BuiltinOp::StrTruncate => {
            let s = emit_expr(&args[0], true, ctx);
            let n = emit_expr(&args[1], false, ctx);
            format!("{{ let __n = usize::try_from({n}).expect(\"str_truncate negative len\"); ({s}).chars().take(__n).collect::<String>() }}")
        }
        BuiltinOp::StrEnsurePrefix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __p = {p}; if __s.starts_with(__p.as_str()) {{ __s.to_string() }} else {{ format!(\"{{__p}}{{__s}}\") }} }}")
        }
        BuiltinOp::StrEnsureSuffix => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __p = {p}; if __s.ends_with(__p.as_str()) {{ __s.to_string() }} else {{ format!(\"{{__s}}{{__p}}\") }} }}")
        }
        BuiltinOp::ListFlattenStr => {
            let xs = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!("{{ let __xs = {xs}; let __sep = {sep}; if __sep.is_empty() {{ __xs.clone() }} else {{ __xs.iter().flat_map(|__item| __item.split(__sep.as_str()).map(ToString::to_string)).collect::<Vec<String>>() }} }}")
        }
        BuiltinOp::ListInterleave => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; let __m = __a.len().max(__b.len()); let mut __out = Vec::with_capacity(__a.len() + __b.len()); for __i in 0..__m {{ if let Some(__x) = __a.get(__i) {{ __out.push(__x.clone()); }}; if let Some(__y) = __b.get(__i) {{ __out.push(__y.clone()); }}; }} __out }}")
        }
        BuiltinOp::MapEntries => {
            let m = emit_expr(&args[0], true, ctx);
            let sid = match ret_ty {
                TypeId::ListStruct(id) => id.0,
                _ => 0,
            };
            format!("{{ let __m = {m}; __m.iter().map(|(__k, __v)| NexStruct{sid} {{ f__0: __k.clone(), f__1: __v.clone() }}).collect::<Vec<NexStruct{sid}>>() }}")
        }
        BuiltinOp::MapFromPairs => {
            let pairs = emit_expr(&args[0], true, ctx);
            format!("{{ let __ps = {pairs}; let mut __out = std::collections::BTreeMap::<String, String>::new(); for __p in __ps.iter() {{ __out.insert(__p.f__0.clone(), __p.f__1.clone()); }} __out }}")
        }
        BuiltinOp::BytesPadLeft => {
            let b = emit_expr(&args[0], true, ctx);
            let tlen = emit_expr(&args[1], false, ctx);
            let fill = emit_expr(&args[2], false, ctx);
            format!("{{ let __src = {b}; let __tlen = usize::try_from({tlen}).expect(\"bytes_pad_left negative len\"); assert!(__tlen <= 1_048_576, \"bytes_pad_left limit\"); let __byte = u8::try_from({fill}).expect(\"bytes_pad_left fill 0..=255\"); if __src.len() >= __tlen {{ __src.clone() }} else {{ let mut __out = vec![__byte; __tlen - __src.len()]; __out.extend_from_slice(__src.as_slice()); __out }} }}")
        }
        BuiltinOp::F64Fract => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).fract())")
        }
        BuiltinOp::F64ToRadians => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).to_radians())")
        }
        BuiltinOp::F64ToDegrees => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).to_degrees())")
        }
        BuiltinOp::StrBetween => {
            let s = emit_expr(&args[0], true, ctx);
            let st = emit_expr(&args[1], true, ctx);
            let en = emit_expr(&args[2], true, ctx);
            format!("{{ let __s = {s}; let __st = {st}; let __en = {en}; if __st.is_empty() || __en.is_empty() {{ None }} else {{ __s.find(__st.as_str()).and_then(|__i| {{ let __after = &__s[__i + __st.len()..]; __after.find(__en.as_str()).map(|__j| __after[..__j].to_string()) }}) }} }}")
        }
        BuiltinOp::ListPrefixSumI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __acc: i64 = 0; let mut __out = Vec::with_capacity(__xs.len()); for &__v in __xs.iter() {{ __acc = __acc.checked_add(__v).expect(\"list_prefix_sum_i64 overflow\"); __out.push(__acc); }} __out }}")
        }
        BuiltinOp::ListJoinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            format!("{{ let __xs = {xs}; let __sep = {sep}; __xs.iter().map(ToString::to_string).collect::<Vec<String>>().join(__sep.as_str()) }}")
        }
        BuiltinOp::MapFilterKeysPrefix => {
            let m = emit_expr(&args[0], true, ctx);
            let pref = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __p = {pref}; __m.iter().filter(|(__k, _)| __k.starts_with(__p.as_str())).map(|(__k, __v)| (__k.clone(), __v.clone())).collect::<std::collections::BTreeMap<String, String>>() }}")
        }
        BuiltinOp::MapCountValuesGe => {
            let m = emit_expr(&args[0], true, ctx);
            let thr = emit_expr(&args[1], false, ctx);
            format!("{{ let __m = {m}; let __thr: i64 = ({thr}); __m.values().filter(|&&__v| __v >= __thr).count() as i64 }}")
        }
        BuiltinOp::BytesCountByte => {
            let b = emit_expr(&args[0], true, ctx);
            let bv = emit_expr(&args[1], false, ctx);
            format!("{{ let __byte = u8::try_from({bv}).expect(\"bytes_count_byte 0..=255\"); ({b}).iter().filter(|&&__x| __x == __byte).count() as i64 }}")
        }
        BuiltinOp::BytesSliceEq => {
            let b = emit_expr(&args[0], true, ctx);
            let off = emit_expr(&args[1], false, ctx);
            let needle = emit_expr(&args[2], true, ctx);
            format!("{{ let __src = {b}; let __n = {needle}; usize::try_from({off}).ok().and_then(|__o| __o.checked_add(__n.len()).and_then(|__e| __src.get(__o..__e))).is_some_and(|__sl| __sl == __n.as_slice()) }}")
        }
        BuiltinOp::F64Cbrt => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).cbrt())")
        }
        BuiltinOp::F64Log2 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).log2())")
        }
        BuiltinOp::F64Exp2 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).exp2())")
        }
        BuiltinOp::StrRsplitN => {
            let s = emit_expr(&args[0], true, ctx);
            let sep = emit_expr(&args[1], true, ctx);
            let max_p = emit_expr(&args[2], false, ctx);
            format!("{{ let __s = {s}; let __sep = {sep}; let __n = usize::try_from({max_p}).expect(\"str_rsplit_n negative max_parts\"); if __n == 0 {{ Vec::<String>::new() }} else {{ __s.rsplitn(__n, __sep.as_str()).map(ToString::to_string).collect::<Vec<String>>() }} }}")
        }
        BuiltinOp::StrRemoveMatches => {
            let s = emit_expr(&args[0], true, ctx);
            let pat = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __pat = {pat}; if __pat.is_empty() {{ __s.clone() }} else {{ __s.replace(__pat.as_str(), \"\") }} }}")
        }
        BuiltinOp::ListRunningMaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __out = Vec::with_capacity(__xs.len()); let mut __cur: i64 = i64::MIN; for (__i, &__v) in __xs.iter().enumerate() {{ __cur = if __i == 0 {{ __v }} else {{ __cur.max(__v) }}; __out.push(__cur); }} __out }}")
        }
        BuiltinOp::ListDedupAdjacentStr => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __out: Vec<String> = Vec::with_capacity(__xs.len()); for __s in __xs.iter() {{ if __out.last().is_none_or(|__p| __p != __s) {{ __out.push(__s.clone()); }} }} __out }}")
        }
        BuiltinOp::MapUpdateAddI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            let delta = emit_expr(&args[2], false, ctx);
            format!("{{ let mut __m = ({m}).clone(); let __k: String = {k}; let __d: i64 = ({delta}); let __prev = __m.get(&__k).copied().unwrap_or(0i64); let __next = __prev.checked_add(__d).expect(\"map_update_add_i64 overflow\"); __m.insert(__k, __next); __m }}")
        }
        BuiltinOp::MapSumValuesI64 => {
            let m = emit_expr(&args[0], true, ctx);
            format!("{{ let __m = {m}; let mut __acc: i64 = 0; for &__v in __m.values() {{ __acc = __acc.checked_add(__v).expect(\"map_sum_values_i64 overflow\"); }} __acc }}")
        }
        BuiltinOp::BytesChunksHex => {
            let b = emit_expr(&args[0], true, ctx);
            let csz = emit_expr(&args[1], false, ctx);
            format!("{{ let __bs = {b}; let __csz: i64 = ({csz}); assert!(__csz > 0, \"bytes_chunks_hex non-positive chunk_size\"); const __HEX: &[u8; 16] = b\"0123456789abcdef\"; __bs.chunks(__csz as usize).map(|__ch| {{ let mut __s = String::with_capacity(__ch.len() * 2); for &__b in __ch {{ __s.push(__HEX[(__b >> 4) as usize] as char); __s.push(__HEX[(__b & 0x0F) as usize] as char); }} __s }}).collect::<Vec<String>>() }}")
        }
        BuiltinOp::F64Tan => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).tan())")
        }
        BuiltinOp::F64Asin => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).asin())")
        }
        BuiltinOp::F64Acos => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).acos())")
        }
        BuiltinOp::StrCommonPrefix => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; __a.chars().zip(__b.chars()).take_while(|(__ca, __cb)| __ca == __cb).map(|(__ca, _)| __ca).collect::<String>() }}")
        }
        BuiltinOp::StrWrapWords => {
            let s = emit_expr(&args[0], true, ctx);
            let mw = emit_expr(&args[1], false, ctx);
            format!("{{ let __s = {s}; let __mw: i64 = ({mw}); assert!(__mw > 0, \"str_wrap_words non-positive width\"); let __max_w = __mw as usize; let mut __lines: Vec<String> = Vec::new(); let mut __cur = String::new(); let mut __cur_len: usize = 0; for __w in __s.split_whitespace() {{ let __wl = __w.chars().count(); if __cur.is_empty() {{ __cur.push_str(__w); __cur_len = __wl; }} else if __cur_len + 1 + __wl <= __max_w {{ __cur.push(' '); __cur.push_str(__w); __cur_len += 1 + __wl; }} else {{ __lines.push(std::mem::take(&mut __cur)); __cur.push_str(__w); __cur_len = __wl; }} }} if !__cur.is_empty() {{ __lines.push(__cur); }} __lines }}")
        }
        BuiltinOp::ListRunningMinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __out = Vec::with_capacity(__xs.len()); let mut __cur: i64 = i64::MAX; for (__i, &__v) in __xs.iter().enumerate() {{ __cur = if __i == 0 {{ __v }} else {{ __cur.min(__v) }}; __out.push(__cur); }} __out }}")
        }
        BuiltinOp::ListFrequenciesStr => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __freq = std::collections::BTreeMap::<String, i64>::new(); for __s in __xs.iter() {{ *__freq.entry(__s.clone()).or_insert(0i64) += 1i64; }} __freq }}")
        }
        BuiltinOp::MapKeysSortedByValI64 => {
            let m = emit_expr(&args[0], true, ctx);
            format!("{{ let __m = {m}; let mut __ps: Vec<(String, i64)> = __m.iter().map(|(__k, &__v)| (__k.clone(), __v)).collect(); __ps.sort_by(|(__ka, __va), (__kb, __vb)| __vb.cmp(__va).then_with(|| __ka.cmp(__kb))); __ps.into_iter().map(|(__k, _)| __k).collect::<Vec<String>>() }}")
        }
        BuiltinOp::BytesStartsWithHex => {
            let b = emit_expr(&args[0], true, ctx);
            let hp = emit_expr(&args[1], true, ctx);
            format!("{{ let __bs = {b}; let __hp = {hp}; let __hb = __hp.as_bytes(); assert!(__hb.len() % 2 == 0, \"bytes_starts_with_hex odd length\"); let mut __pref = Vec::with_capacity(__hb.len() / 2); for __p in __hb.as_chunks::<2>().0 {{ let __hi = (__p[0] as char).to_digit(16).expect(\"hex hi\"); let __lo = (__p[1] as char).to_digit(16).expect(\"hex lo\"); __pref.push(((__hi << 4) | __lo) as u8); }} __bs.starts_with(__pref.as_slice()) }}")
        }
        BuiltinOp::BytesHammingDistance => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; assert_eq!(__a.len(), __b.len(), \"bytes_hamming_distance length mismatch\"); __a.iter().zip(__b.iter()).map(|(&__x, &__y)| i64::from((__x ^ __y).count_ones())).sum::<i64>() }}")
        }
        BuiltinOp::F64Sinh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).sinh())")
        }
        BuiltinOp::F64Cosh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).cosh())")
        }
        BuiltinOp::F64Tanh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).tanh())")
        }
        BuiltinOp::StrCommonSuffix => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; let mut __rev: Vec<char> = __a.chars().rev().zip(__b.chars().rev()).take_while(|(__ca, __cb)| __ca == __cb).map(|(__ca, _)| __ca).collect(); __rev.reverse(); __rev.into_iter().collect::<String>() }}")
        }
        BuiltinOp::StrEscapeJson => {
            let s = emit_ref(&args[0], ctx);
            format!("{{ let __s: &str = {s}; let mut __out = String::with_capacity(__s.len()); for __c in __s.chars() {{ match __c {{ '\"' => __out.push_str(\"\\\\\\\"\"), '\\\\' => __out.push_str(\"\\\\\\\\\"), '\\n' => __out.push_str(\"\\\\n\"), '\\r' => __out.push_str(\"\\\\r\"), '\\t' => __out.push_str(\"\\\\t\"), '\\u{{08}}' => __out.push_str(\"\\\\b\"), '\\u{{0C}}' => __out.push_str(\"\\\\f\"), _ if (__c as u32) < 0x20 => __out.push_str(&format!(\"\\\\u{{:04x}}\", __c as u32)), _ => __out.push(__c), }} }} __out }}")
        }
        BuiltinOp::ListArgmaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __best: Option<(usize, i64)> = None; for (__i, &__v) in __xs.iter().enumerate() {{ match __best {{ None => __best = Some((__i, __v)), Some((_, __bv)) if __v > __bv => __best = Some((__i, __v)), _ => {{}} }} }} __best.map(|(__i, _)| __i as i64) }}")
        }
        BuiltinOp::ListArgminI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __best: Option<(usize, i64)> = None; for (__i, &__v) in __xs.iter().enumerate() {{ match __best {{ None => __best = Some((__i, __v)), Some((_, __bv)) if __v < __bv => __best = Some((__i, __v)), _ => {{}} }} }} __best.map(|(__i, _)| __i as i64) }}")
        }
        BuiltinOp::MapFilterMinI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let mv = emit_expr(&args[1], false, ctx);
            format!("{{ let __m = {m}; let __mv: i64 = ({mv}); __m.iter().filter(|(_, &__v)| __v >= __mv).map(|(__k, &__v)| (__k.clone(), __v)).collect::<std::collections::BTreeMap<String, i64>>() }}")
        }
        BuiltinOp::BytesEndsWithHex => {
            let b = emit_expr(&args[0], true, ctx);
            let hs = emit_expr(&args[1], true, ctx);
            format!("{{ let __bs = {b}; let __hs = {hs}; let __hb = __hs.as_bytes(); assert!(__hb.len() % 2 == 0, \"bytes_ends_with_hex odd length\"); let mut __suff = Vec::with_capacity(__hb.len() / 2); for __p in __hb.as_chunks::<2>().0 {{ let __hi = (__p[0] as char).to_digit(16).expect(\"hex hi\"); let __lo = (__p[1] as char).to_digit(16).expect(\"hex lo\"); __suff.push(((__hi << 4) | __lo) as u8); }} __bs.ends_with(__suff.as_slice()) }}")
        }
        BuiltinOp::BytesXorHex => {
            let b = emit_expr(&args[0], true, ctx);
            let hk = emit_expr(&args[1], true, ctx);
            format!("{{ let __bs = {b}; let __hk = {hk}; let __hb = __hk.as_bytes(); assert!(!__hb.is_empty() && __hb.len() % 2 == 0, \"bytes_xor_hex invalid key\"); let mut __key = Vec::with_capacity(__hb.len() / 2); for __p in __hb.as_chunks::<2>().0 {{ let __hi = (__p[0] as char).to_digit(16).expect(\"hex hi\"); let __lo = (__p[1] as char).to_digit(16).expect(\"hex lo\"); __key.push(((__hi << 4) | __lo) as u8); }} __bs.iter().enumerate().map(|(__i, &__x)| __x ^ __key[__i % __key.len()]).collect::<Vec<u8>>() }}")
        }
        BuiltinOp::F64Asinh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).asinh())")
        }
        BuiltinOp::F64Acosh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).acosh())")
        }
        BuiltinOp::F64Atanh => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).atanh())")
        }
        BuiltinOp::StrIndentLines => {
            let s = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], true, ctx);
            format!("{{ let __s = {s}; let __p = {p}; __s.split('\\n').map(|__l| if __l.is_empty() {{ String::new() }} else {{ format!(\"{{__p}}{{__l}}\") }}).collect::<Vec<String>>().join(\"\\n\") }}")
        }
        BuiltinOp::StrDedentLines => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let __ls: Vec<&str> = __s.split('\\n').collect(); let __mi = __ls.iter().filter(|__l| !__l.trim().is_empty()).map(|__l| __l.chars().take_while(|__c| *__c == ' ' || *__c == '\\t').count()).min().unwrap_or(0); __ls.into_iter().map(|__l| if __l.trim().is_empty() {{ String::new() }} else {{ __l.chars().skip(__mi).collect::<String>() }}).collect::<Vec<String>>().join(\"\\n\") }}")
        }
        BuiltinOp::ListMedianI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); if __xs.is_empty() {{ None }} else {{ __xs.sort_unstable(); let __n = __xs.len(); if __n % 2 == 1 {{ Some(__xs[__n / 2]) }} else {{ let __a = __xs[__n / 2 - 1]; let __b = __xs[__n / 2]; Some((__a & __b).wrapping_add((__a ^ __b) >> 1)) }} }} }}")
        }
        BuiltinOp::ListWindowMaxI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let __xs = {xs}; let __k: i64 = ({k}); assert!(__k > 0, \"list_window_max_i64 non-positive window\"); let __w = __k as usize; if __xs.len() < __w {{ Vec::<i64>::new() }} else {{ __xs.windows(__w).filter_map(|__win| __win.iter().copied().max()).collect::<Vec<i64>>() }} }}")
        }
        BuiltinOp::MapFilterMaxI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let mv = emit_expr(&args[1], false, ctx);
            format!("{{ let __m = {m}; let __mv: i64 = ({mv}); __m.iter().filter(|(_, &__v)| __v <= __mv).map(|(__k, &__v)| (__k.clone(), __v)).collect::<std::collections::BTreeMap<String, i64>>() }}")
        }
        BuiltinOp::BytesTrimZeroPrefix => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let __skip = __bs.iter().take_while(|&&__x| __x == 0).count(); __bs[__skip..].to_vec() }}")
        }
        BuiltinOp::BytesCrc32 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let mut __crc: u32 = 0xFFFF_FFFF; for &__byte in __bs.iter() {{ __crc ^= u32::from(__byte); for _ in 0..8 {{ let __mask = (__crc & 1).wrapping_neg(); __crc = (__crc >> 1) ^ (0xEDB8_8320 & __mask); }} }} i64::from(!__crc) }}")
        }
        BuiltinOp::F64ExpM1 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).exp_m1())")
        }
        BuiltinOp::F64Ln1p => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).ln_1p())")
        }
        BuiltinOp::F64Atan => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).atan())")
        }
        BuiltinOp::F64Recip => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).recip())")
        }
        BuiltinOp::F64NextUp => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).next_up())")
        }
        BuiltinOp::F64NextDown => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).next_down())")
        }
        BuiltinOp::StrStripAnsi => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __it = __s.chars().peekable(); while let Some(__c) = __it.next() {{ if __c == '\\x1b' && __it.peek() == Some(&'[') {{ __it.next(); for __nc in __it.by_ref() {{ if ('@'..='~').contains(&__nc) {{ break; }} }} }} else {{ __out.push(__c); }} }} __out }}")
        }
        BuiltinOp::StrPadCenter => {
            let s = emit_expr(&args[0], true, ctx);
            let w = emit_expr(&args[1], false, ctx);
            let p = emit_expr(&args[2], true, ctx);
            format!("{{ let __s = {s}; let __wi: i64 = ({w}); assert!(__wi >= 0, \"str_pad_center negative width\"); let __p = {p}; let __ch = __p.chars().next().unwrap_or(' '); let __w = __wi as usize; let __cur = __s.chars().count(); if __cur >= __w {{ (__s).to_string() }} else {{ let __tot = __w - __cur; let __l = __tot / 2; let __r = __tot - __l; let mut __res = String::with_capacity(__s.len() + __tot * __ch.len_utf8()); for _ in 0..__l {{ __res.push(__ch); }} __res.push_str(AsRef::<str>::as_ref(&__s)); for _ in 0..__r {{ __res.push(__ch); }} __res }} }}")
        }
        BuiltinOp::ListWindowMinI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let __xs = {xs}; let __k: i64 = ({k}); assert!(__k > 0, \"list_window_min_i64 non-positive window\"); let __w = __k as usize; if __xs.len() < __w {{ Vec::<i64>::new() }} else {{ __xs.windows(__w).filter_map(|__win| __win.iter().copied().min()).collect::<Vec<i64>>() }} }}")
        }
        BuiltinOp::ListPercentileI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let p = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); let __p: i64 = ({p}); assert!((0..=100).contains(&__p), \"list_percentile_i64 out of range 0..=100\"); if __xs.is_empty() {{ None }} else {{ __xs.sort_unstable(); let __idx = (((__p as u128) * ((__xs.len() - 1) as u128)) / 100) as usize; Some(__xs[__idx]) }} }}")
        }
        BuiltinOp::MapFilterKeysSuffix => {
            let m = emit_expr(&args[0], true, ctx);
            let suf = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __suf = {suf}; let __suf_s: &str = AsRef::<str>::as_ref(&__suf); __m.iter().filter(|(__k, _)| __k.ends_with(__suf_s)).map(|(__k, __v)| (__k.clone(), __v.clone())).collect::<std::collections::BTreeMap<String, String>>() }}")
        }
        BuiltinOp::BytesTrimZeroSuffix => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let __end = __bs.iter().rposition(|&__x| __x != 0).map_or(0, |__i| __i + 1); __bs[..__end].to_vec() }}")
        }
        BuiltinOp::BytesAdler32 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; const __MOD: u32 = 65521; let mut __s1: u32 = 1; let mut __s2: u32 = 0; for &__byte in __bs.iter() {{ __s1 = (__s1 + u32::from(__byte)) % __MOD; __s2 = (__s2 + __s1) % __MOD; }} i64::from((__s2 << 16) | __s1) }}")
        }
        BuiltinOp::F64MulAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let c = emit_expr(&args[2], false, ctx);
            format!("(({a}).mul_add({b}, {c}))")
        }
        BuiltinOp::F64IsSignPositive => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_sign_positive())")
        }
        BuiltinOp::F64IsSignNegative => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_sign_negative())")
        }
        BuiltinOp::StrSlugify => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __pd = true; for __c in __s.chars() {{ if __c.is_ascii_alphanumeric() {{ __out.push(__c.to_ascii_lowercase()); __pd = false; }} else if !__pd {{ __out.push('-'); __pd = true; }} }} if __out.ends_with('-') {{ __out.pop(); }} __out }}")
        }
        BuiltinOp::StrLevenshtein => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; let __av: Vec<char> = __a.chars().collect(); let __bv: Vec<char> = __b.chars().collect(); let __m = __av.len(); let __n = __bv.len(); let __d = if __m == 0 {{ __n }} else if __n == 0 {{ __m }} else {{ let mut __prev: Vec<usize> = (0..=__n).collect(); let mut __curr = vec![0usize; __n + 1]; for (__i, &__ac) in __av.iter().enumerate() {{ __curr[0] = __i + 1; for (__j, &__bc) in __bv.iter().enumerate() {{ let __cost = usize::from(__ac != __bc); __curr[__j + 1] = (__prev[__j + 1] + 1).min(__curr[__j] + 1).min(__prev[__j] + __cost); }} std::mem::swap(&mut __prev, &mut __curr); }} __prev[__n] }}; __d as i64 }}")
        }
        BuiltinOp::ListRotateLeftI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); let __k: i64 = ({k}); assert!(__k >= 0, \"list_rotate_left_i64 negative shift\"); if !__xs.is_empty() {{ let __sh = (__k as usize) % __xs.len(); __xs.rotate_left(__sh); }} __xs }}")
        }
        BuiltinOp::ListDotI64 => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!("{{ let __a = {a}; let __b = {b}; assert_eq!(__a.len(), __b.len(), \"list_dot_i64 length mismatch\"); let mut __acc: i64 = 0; for (&__x, &__y) in __a.iter().zip(__b.iter()) {{ __acc = __acc.checked_add(__x.checked_mul(__y).expect(\"list_dot_i64 overflow\")).expect(\"list_dot_i64 overflow\"); }} __acc }}")
        }
        BuiltinOp::MapPickKeysStr => {
            let m = emit_expr(&args[0], true, ctx);
            let ks = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __ks = {ks}; let mut __out = std::collections::BTreeMap::<String, String>::new(); for __k in __ks.iter() {{ if let Some(__v) = __m.get(__k) {{ __out.insert(__k.clone(), __v.clone()); }} }} __out }}")
        }
        BuiltinOp::BytesIsUtf8 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("std::str::from_utf8(&({b})).is_ok()")
        }
        BuiltinOp::BytesFnv1a64 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; let mut __h: u64 = 0xcbf2_9ce4_8422_2325; for &__byte in __bs.iter() {{ __h ^= u64::from(__byte); __h = __h.wrapping_mul(0x0000_0100_0000_01b3); }} __h as i64 }}")
        }
        BuiltinOp::F64IsInfinite => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_infinite())")
        }
        BuiltinOp::F64IsSubnormal => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_subnormal())")
        }
        BuiltinOp::F64ClassifyStr => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(match ({x}).classify() {{ std::num::FpCategory::Nan => \"nan\", std::num::FpCategory::Infinite => \"infinite\", std::num::FpCategory::Zero => \"zero\", std::num::FpCategory::Subnormal => \"subnormal\", std::num::FpCategory::Normal => \"normal\" }}).to_string()")
        }
        BuiltinOp::StrCamelToSnake => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let __cs: Vec<char> = __s.chars().collect(); let mut __out = String::with_capacity(__s.len() + 4); for (__i, &__ch) in __cs.iter().enumerate() {{ if __ch.is_ascii_uppercase() {{ if __i > 0 && !__out.ends_with('_') && (__cs[__i - 1].is_ascii_lowercase() || __cs[__i - 1].is_ascii_digit() || (__cs[__i - 1].is_ascii_uppercase() && __i + 1 < __cs.len() && __cs[__i + 1].is_ascii_lowercase())) {{ __out.push('_'); }} __out.push(__ch.to_ascii_lowercase()); }} else if __ch == '-' || __ch == ' ' {{ if !__out.is_empty() && !__out.ends_with('_') {{ __out.push('_'); }} }} else {{ __out.push(__ch); }} }} __out }}")
        }
        BuiltinOp::StrSnakeToCamel => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __cap = false; for __ch in __s.chars() {{ if __ch == '_' || __ch == '-' {{ if !__out.is_empty() {{ __cap = true; }} }} else if __cap {{ __out.push(__ch.to_ascii_uppercase()); __cap = false; }} else {{ __out.push(__ch.to_ascii_lowercase()); }} }} __out }}")
        }
        BuiltinOp::StrIsNumeric => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; !__s.is_empty() && __s.chars().all(char::is_numeric) }}")
        }
        BuiltinOp::ListRotateRightI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let k = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __xs = ({xs}).to_vec(); let __k: i64 = ({k}); assert!(__k >= 0, \"list_rotate_right_i64 negative shift\"); if !__xs.is_empty() {{ let __sh = ((__k as u64) % (__xs.len() as u64)) as usize; __xs.rotate_right(__sh); }} __xs }}")
        }
        BuiltinOp::ListGcdI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; let mut __acc: u64 = 0; for &__x in __xs.iter() {{ let mut __a = __acc; let mut __b = __x.unsigned_abs(); while __b != 0 {{ let __r = __a % __b; __a = __b; __b = __r; }} __acc = __a; }} assert!((__acc as i64) >= 0, \"list_gcd_i64 overflow\"); __acc as i64 }}")
        }
        BuiltinOp::ListLcmI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __xs = {xs}; if __xs.iter().any(|&__x| __x == 0) {{ 0i64 }} else {{ let mut __acc: u64 = 1; for &__x in __xs.iter() {{ let __v = __x.unsigned_abs(); let mut __a = __acc; let mut __b = __v; while __b != 0 {{ let __r = __a % __b; __a = __b; __b = __r; }} let __q = __acc / __a; assert!(__q <= (i64::MAX as u64) / __v, \"list_lcm_i64 overflow\"); __acc = __q * __v; }} __acc as i64 }} }}"
            )
        }
        BuiltinOp::ListIsSortedI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; __xs.windows(2).all(|__w| __w[0] <= __w[1]) }}")
        }
        BuiltinOp::MapOmitKeysStr => {
            let m = emit_expr(&args[0], true, ctx);
            let ks = emit_expr(&args[1], true, ctx);
            format!("{{ let __m = {m}; let __ks = {ks}; let __omit: std::collections::HashSet<&str> = __ks.iter().map(String::as_str).collect(); let mut __out = std::collections::BTreeMap::<String, String>::new(); for (__k, __v) in __m.iter() {{ if !__omit.contains(__k.as_str()) {{ __out.insert(__k.clone(), __v.clone()); }} }} __out }}")
        }
        BuiltinOp::MapMergeSumI64 => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __a = {a}; let __b = {b}; let mut __out = std::collections::BTreeMap::<String, i64>::new(); for (__k, __v) in __a.iter() {{ __out.insert(__k.clone(), *__v); }} for (__k, __v) in __b.iter() {{ if let Some(__cur) = __out.get_mut(__k) {{ *__cur = __cur.checked_add(*__v).expect(\"map_merge_sum_i64 overflow\"); }} else {{ __out.insert(__k.clone(), *__v); }} }} __out }}"
            )
        }
        BuiltinOp::MapRenameKeyStr => {
            let m = emit_expr(&args[0], true, ctx);
            let old_k = emit_expr(&args[1], true, ctx);
            let new_k = emit_expr(&args[2], true, ctx);
            format!(
                "{{ let __m = {m}; let __old = {old_k}; let __new = {new_k}; let mut __out = std::collections::BTreeMap::<String, String>::new(); for (__k, __v) in __m.iter() {{ __out.insert(__k.clone(), __v.clone()); }} if let Some(__v) = __out.remove(__old.as_str()) {{ __out.insert(__new.to_string(), __v); }} __out }}"
            )
        }
        BuiltinOp::BytesToBase64 => {
            let b = emit_expr(&args[0], true, ctx);
            format!("{{ let __bs = {b}; const __B64: &[u8; 64] = b\"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/\"; let mut __out = String::with_capacity(__bs.len().div_ceil(3) * 4); for __c in __bs.chunks(3) {{ let __b0 = u32::from(__c[0]); let __b1 = if __c.len() > 1 {{ u32::from(__c[1]) }} else {{ 0 }}; let __b2 = if __c.len() > 2 {{ u32::from(__c[2]) }} else {{ 0 }}; let __t = (__b0 << 16) | (__b1 << 8) | __b2; __out.push(__B64[((__t >> 18) & 0x3F) as usize] as char); __out.push(__B64[((__t >> 12) & 0x3F) as usize] as char); __out.push(if __c.len() > 1 {{ __B64[((__t >> 6) & 0x3F) as usize] as char }} else {{ '=' }}); __out.push(if __c.len() > 2 {{ __B64[(__t & 0x3F) as usize] as char }} else {{ '=' }}); }} __out }}")
        }
        BuiltinOp::BytesFromBase64 => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; let __raw = __s.as_bytes(); assert!(__raw.len() % 4 == 0, \"bytes_from_base64 length must be multiple of 4\"); let __dec = |__c: u8| -> Option<u8> {{ match __c {{ b'A'..=b'Z' => Some(__c - b'A'), b'a'..=b'z' => Some(__c - b'a' + 26), b'0'..=b'9' => Some(__c - b'0' + 52), b'+' => Some(62), b'/' => Some(63), _ => None }} }}; let mut __out = Vec::with_capacity((__raw.len() / 4) * 3); for (__ci, __c) in __raw.chunks_exact(4).enumerate() {{ let __last = (__ci + 1) * 4 == __raw.len(); let __v0 = __dec(__c[0]).expect(\"bytes_from_base64 invalid char\"); let __v1 = __dec(__c[1]).expect(\"bytes_from_base64 invalid char\"); if __c[2] == b'=' {{ assert!(__last && __c[3] == b'=' && (__v1 & 0x0F) == 0, \"bytes_from_base64 invalid padding\"); __out.push((__v0 << 2) | (__v1 >> 4)); }} else {{ let __v2 = __dec(__c[2]).expect(\"bytes_from_base64 invalid char\"); if __c[3] == b'=' {{ assert!(__last && (__v2 & 0x03) == 0, \"bytes_from_base64 invalid padding\"); __out.push((__v0 << 2) | (__v1 >> 4)); __out.push((__v1 << 4) | (__v2 >> 2)); }} else {{ let __v3 = __dec(__c[3]).expect(\"bytes_from_base64 invalid char\"); __out.push((__v0 << 2) | (__v1 >> 4)); __out.push((__v1 << 4) | (__v2 >> 2)); __out.push((__v2 << 6) | __v3); }} }} }} __out }}")
        }
        BuiltinOp::BytesToBase64Url => {
            let b = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __bs = {b}; const __B64U: &[u8; 64] = b\"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_\"; let mut __out = String::with_capacity(__bs.len().div_ceil(3) * 4); for __c in __bs.chunks(3) {{ let __b0 = u32::from(__c[0]); let __b1 = if __c.len() > 1 {{ u32::from(__c[1]) }} else {{ 0 }}; let __b2 = if __c.len() > 2 {{ u32::from(__c[2]) }} else {{ 0 }}; let __t = (__b0 << 16) | (__b1 << 8) | __b2; __out.push(__B64U[((__t >> 18) & 0x3F) as usize] as char); __out.push(__B64U[((__t >> 12) & 0x3F) as usize] as char); if __c.len() == 2 {{ __out.push(__B64U[((__t >> 6) & 0x3F) as usize] as char); }} else if __c.len() == 3 {{ __out.push(__B64U[((__t >> 6) & 0x3F) as usize] as char); __out.push(__B64U[(__t & 0x3F) as usize] as char); }} }} __out }}"
            )
        }
        BuiltinOp::BytesFromBase64Url => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; let __raw = __s.as_bytes(); assert!(__raw.len() % 4 != 1, \"bytes_from_base64url invalid length\"); let __dec = |__c: u8| -> Option<u8> {{ match __c {{ b'A'..=b'Z' => Some(__c - b'A'), b'a'..=b'z' => Some(__c - b'a' + 26), b'0'..=b'9' => Some(__c - b'0' + 52), b'-' => Some(62), b'_' => Some(63), _ => None }} }}; let (__chunks, __rem) = __raw.as_chunks::<4>(); let mut __out = Vec::with_capacity(__chunks.len() * 3 + __rem.len()); for __c in __chunks.iter() {{ let __v0 = __dec(__c[0]).expect(\"bytes_from_base64url invalid char\"); let __v1 = __dec(__c[1]).expect(\"bytes_from_base64url invalid char\"); let __v2 = __dec(__c[2]).expect(\"bytes_from_base64url invalid char\"); let __v3 = __dec(__c[3]).expect(\"bytes_from_base64url invalid char\"); __out.push((__v0 << 2) | (__v1 >> 4)); __out.push((__v1 << 4) | (__v2 >> 2)); __out.push((__v2 << 6) | __v3); }} match __rem {{ [] => {{}}, [__c0, __c1] => {{ let __v0 = __dec(*__c0).expect(\"bytes_from_base64url invalid char\"); let __v1 = __dec(*__c1).expect(\"bytes_from_base64url invalid char\"); assert!((__v1 & 0x0F) == 0, \"bytes_from_base64url non-zero trailing bits\"); __out.push((__v0 << 2) | (__v1 >> 4)); }}, [__c0, __c1, __c2] => {{ let __v0 = __dec(*__c0).expect(\"bytes_from_base64url invalid char\"); let __v1 = __dec(*__c1).expect(\"bytes_from_base64url invalid char\"); let __v2 = __dec(*__c2).expect(\"bytes_from_base64url invalid char\"); assert!((__v2 & 0x03) == 0, \"bytes_from_base64url non-zero trailing bits\"); __out.push((__v0 << 2) | (__v1 >> 4)); __out.push((__v1 << 4) | (__v2 >> 2)); }}, _ => panic!(\"bytes_from_base64url invalid length\"), }} __out }}"
            )
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_bits_and_bytes(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::BytesPush => {
            let b = emit_expr(&args[0], true, ctx);
            let v = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __bs = ({b}).to_vec(); let __byte = u8::try_from({v}).expect(\"byte out of range 0..=255\"); __bs.push(__byte); __bs }}"
            )
        }
        BuiltinOp::BytesGet => {
            let b = emit_expr(&args[0], true, ctx);
            let i = emit_expr(&args[1], false, ctx);
            format!(
                "usize::try_from({i}).ok().and_then(|__u| ({b}).get(__u).copied()).map(i64::from)"
            )
        }
        BuiltinOp::BytesSlice => {
            let b = emit_expr(&args[0], true, ctx);
            let s = emit_expr(&args[1], false, ctx);
            let e = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __src = {b}; let __bs: &[u8] = __src.as_slice(); let __s = usize::try_from({s}).expect(\"bytes_slice start\"); let __e = usize::try_from({e}).expect(\"bytes_slice end\"); assert!(__s <= __e && __e <= __bs.len(), \"bytes_slice bounds\"); __bs[__s..__e].to_vec() }}"
            )
        }
        BuiltinOp::BytesConcat => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let mut __out = ({a}).to_vec(); __out.extend_from_slice(({b}).as_slice()); __out }}"
            )
        }
        BuiltinOp::BytesXor => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __sa = {a}; let __sb = {b}; let __a: &[u8] = __sa.as_slice(); let __b: &[u8] = __sb.as_slice(); assert_eq!(__a.len(), __b.len(), \"bytes_xor length mismatch\"); __a.iter().zip(__b.iter()).map(|(__x, __y)| __x ^ __y).collect::<Vec<u8>>() }}"
            )
        }
        BuiltinOp::Sha256Hex => {
            let inp = emit_expr(&args[0], true, ctx);
            if args[0].ty == TypeId::String {
                format!("nex_sha256_hex(({inp}).as_bytes())")
            } else {
                format!("nex_sha256_hex(({inp}).as_slice())")
            }
        }
        BuiltinOp::BitAnd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}) & ({b}))")
        }
        BuiltinOp::BitOr => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}) | ({b}))")
        }
        BuiltinOp::BitXor => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}) ^ ({b}))")
        }
        BuiltinOp::BitNot => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(!({a}))")
        }
        BuiltinOp::CountOnes => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).count_ones() as i64)")
        }
        BuiltinOp::LeadingZeros => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).leading_zeros() as i64)")
        }
        BuiltinOp::TrailingZeros => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).trailing_zeros() as i64)")
        }
        BuiltinOp::Shl => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"shift out of range 0..=63\"); ((__a as u64) << (__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::Shr => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"shift out of range 0..=63\"); ((__a as u64) >> (__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::Sar => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"shift out of range 0..=63\"); __a >> (__s as u32) }}"
            )
        }
        BuiltinOp::BitGet => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); (((__a as u64) >> (__s as u32)) & 1) as i64 }}"
            )
        }
        BuiltinOp::BitSet => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); ((__a as u64) | (1u64 << (__s as u32))) as i64 }}"
            )
        }
        BuiltinOp::BitClear => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); ((__a as u64) & !(1u64 << (__s as u32))) as i64 }}"
            )
        }
        BuiltinOp::BitToggle => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); assert!((0..=63).contains(&__s), \"bit index out of range 0..=63\"); ((__a as u64) ^ (1u64 << (__s as u32))) as i64 }}"
            )
        }
        BuiltinOp::BitMask => {
            let n = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __n: i64 = ({n}); assert!((0..=64).contains(&__n), \"bit_mask length out of range 0..=64\"); if __n == 64 {{ -1i64 }} else {{ ((1u64 << (__n as u32)) - 1) as i64 }} }}"
            )
        }
        BuiltinOp::BitExtract => {
            let a = emit_expr(&args[0], false, ctx);
            let off = emit_expr(&args[1], false, ctx);
            let len = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __off: i64 = ({off}); let __len: i64 = ({len}); assert!((0..=64).contains(&__off) && (0..=64).contains(&__len) && __off + __len <= 64, \"bit_extract range out of bounds\"); if __len == 0 {{ 0i64 }} else if __len == 64 {{ __a }} else {{ (((__a as u64) >> (__off as u32)) & ((1u64 << (__len as u32)) - 1)) as i64 }} }}"
            )
        }
        BuiltinOp::SaturatingPow => {
            let base = emit_expr(&args[0], false, ctx);
            let exp = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __b: i64 = ({base}); let mut __e: i64 = ({exp}); assert!(__e >= 0, \"saturating_pow negative exponent\"); let mut __acc: i64 = 1; while __e > 0 {{ if (__e & 1) != 0 {{ __acc = __acc.saturating_mul(__b); }} __e >>= 1; if __e > 0 {{ __b = __b.saturating_mul(__b); }} }} __acc }}"
            )
        }
        BuiltinOp::BitReplace => {
            let x = emit_expr(&args[0], false, ctx);
            let off = emit_expr(&args[1], false, ctx);
            let width = emit_expr(&args[2], false, ctx);
            let val = emit_expr(&args[3], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __off: i64 = ({off}); let __w: i64 = ({width}); let __val: i64 = ({val}); assert!((0..=64).contains(&__off) && (0..=64).contains(&__w) && __off + __w <= 64, \"bit_replace range out of bounds\"); if __w == 0 {{ __x }} else if __w == 64 {{ __val }} else {{ let __m: u64 = (1u64 << (__w as u32)) - 1; (((__x as u64) & !(__m << (__off as u32))) | (((__val as u64) & __m) << (__off as u32))) as i64 }} }}"
            )
        }
        BuiltinOp::WrappingPow => {
            let base = emit_expr(&args[0], false, ctx);
            let exp = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __b: i64 = ({base}); let mut __e: i64 = ({exp}); assert!(__e >= 0, \"wrapping_pow negative exponent\"); let mut __acc: i64 = 1; while __e > 0 {{ if (__e & 1) != 0 {{ __acc = __acc.wrapping_mul(__b); }} __e >>= 1; if __e > 0 {{ __b = __b.wrapping_mul(__b); }} }} __acc }}"
            )
        }
        BuiltinOp::SignExtend => {
            let x = emit_expr(&args[0], false, ctx);
            let bits = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __b: i64 = ({bits}); assert!((1..=64).contains(&__b), \"sign_extend bits out of range 1..=64\"); let __sh: u32 = (64 - __b) as u32; __x.wrapping_shl(__sh) >> __sh }}"
            )
        }
        BuiltinOp::ZeroExtend => {
            let x = emit_expr(&args[0], false, ctx);
            let bits = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __b: i64 = ({bits}); assert!((1..=64).contains(&__b), \"zero_extend bits out of range 1..=64\"); let __sh: u32 = (64 - __b) as u32; (((__x as u64).wrapping_shl(__sh)) >> __sh) as i64 }}"
            )
        }
        BuiltinOp::GcdI64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __u: u64 = ({a} as i64).unsigned_abs(); let mut __v: u64 = ({b} as i64).unsigned_abs(); while __v != 0 {{ let __r = __u % __v; __u = __v; __v = __r; }} assert!((__u as i64) >= 0, \"gcd_i64 overflow\"); __u as i64 }}"
            )
        }
        BuiltinOp::LcmI64 => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); if __a == 0 || __b == 0 {{ 0i64 }} else {{ let __u = __a.unsigned_abs(); let __v = __b.unsigned_abs(); let mut __x = __u; let mut __y = __v; while __y != 0 {{ let __r = __x % __y; __x = __y; __y = __r; }} let __q = __u / __x; assert!(__q <= (i64::MAX as u64) / __v, \"lcm_i64 overflow\"); (__q * __v) as i64 }} }}"
            )
        }
        BuiltinOp::IsMultipleOf => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); if __b == 0 {{ __a == 0 }} else if __b == -1 {{ true }} else {{ __a % __b == 0 }} }}"
            )
        }
        BuiltinOp::RotateLeft => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"rotate out of range 0..=63\"); ((__a as u64).rotate_left(__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::RotateRight => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a = {a}; let __s = {s}; assert!((0..=63).contains(&__s), \"rotate out of range 0..=63\"); ((__a as u64).rotate_right(__s as u32)) as i64 }}"
            )
        }
        BuiltinOp::SaturatingAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).saturating_add({b}))")
        }
        BuiltinOp::SaturatingSub => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).saturating_sub({b}))")
        }
        BuiltinOp::SaturatingMul => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).saturating_mul({b}))")
        }
        BuiltinOp::WrappingAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).wrapping_add({b}))")
        }
        BuiltinOp::WrappingSub => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).wrapping_sub({b}))")
        }
        BuiltinOp::WrappingMul => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).wrapping_mul({b}))")
        }
        BuiltinOp::CheckedAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_add({b}))")
        }
        BuiltinOp::CheckedSub => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_sub({b}))")
        }
        BuiltinOp::CheckedMul => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_mul({b}))")
        }
        BuiltinOp::CheckedDiv => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_div({b}))")
        }
        BuiltinOp::CheckedRem => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_rem({b}))")
        }
        BuiltinOp::CheckedShl => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); if (0..=63).contains(&__s) {{ Some(((__a as u64) << (__s as u32)) as i64) }} else {{ None }} }}"
            )
        }
        BuiltinOp::CheckedShr => {
            let a = emit_expr(&args[0], false, ctx);
            let s = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __s: i64 = ({s}); if (0..=63).contains(&__s) {{ Some(((__a as u64) >> (__s as u32)) as i64) }} else {{ None }} }}"
            )
        }
        BuiltinOp::CheckedPow => {
            let a = emit_expr(&args[0], false, ctx);
            let e = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __e: i64 = ({e}); if __e < 0 {{ None }} else if __a == 1 {{ Some(1) }} else if __a == 0 {{ Some(if __e == 0 {{ 1 }} else {{ 0 }}) }} else if __a == -1 {{ Some(if (__e & 1) == 0 {{ 1 }} else {{ -1 }}) }} else {{ u32::try_from(__e).ok().and_then(|__u| __a.checked_pow(__u)) }} }}"
            )
        }
        BuiltinOp::Signum => {
            let a = emit_expr(&args[0], false, ctx);
            format!("(({a}).signum())")
        }
        BuiltinOp::Midpoint => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("{{ let __a: i64 = ({a}); let __b: i64 = ({b}); (__a & __b).wrapping_add((__a ^ __b) >> 1) }}")
        }
        BuiltinOp::DivEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_div_euclid({b}).expect(\"div_euclid trap\"))")
        }
        BuiltinOp::RemEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).checked_rem_euclid({b}).expect(\"rem_euclid trap\"))")
        }
        BuiltinOp::PowI64 => {
            let base = emit_expr(&args[0], false, ctx);
            let exp = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let mut __b: i64 = ({base}); let mut __e: i64 = ({exp}); assert!(__e >= 0, \"pow_i64 negative exponent\"); let mut __acc: i64 = 1; while __e > 0 {{ if (__e & 1) != 0 {{ __acc = __acc.checked_mul(__b).expect(\"pow_i64 overflow\"); }} __e >>= 1; if __e > 0 {{ __b = __b.checked_mul(__b).expect(\"pow_i64 overflow\"); }} }} __acc }}"
            )
        }
        BuiltinOp::IsPowerOfTwo => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); __x > 0 && (__x & (__x - 1)) == 0 }}")
        }
        BuiltinOp::Ilog2 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); assert!(__x > 0, \"ilog2 non-positive\"); 63i64 - (__x.leading_zeros() as i64) }}")
        }
        BuiltinOp::Ilog10 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); assert!(__x > 0, \"ilog10 non-positive\"); (__x as u64).ilog10() as i64 }}")
        }
        BuiltinOp::NextPowerOfTwo => {
            let x = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); assert!(__x <= (1i64 << 62), \"next_power_of_two overflow\"); if __x <= 1 {{ 1i64 }} else {{ 1i64 << (64u32 - ((__x - 1) as u64).leading_zeros()) }} }}"
            )
        }
        BuiltinOp::AbsDiff => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); __a.max(__b).checked_sub(__a.min(__b)).expect(\"abs_diff overflow\") }}"
            )
        }
        BuiltinOp::SwapBytes => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).swap_bytes())")
        }
        BuiltinOp::ReverseBits => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).reverse_bits())")
        }
        BuiltinOp::Isqrt => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); assert!(__x >= 0, \"isqrt negative\"); ((__x as u64).isqrt() as i64) }}")
        }
        BuiltinOp::SaturatingAbs => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).saturating_abs())")
        }
        BuiltinOp::SaturatingNeg => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).saturating_neg())")
        }
        BuiltinOp::LeadingOnes => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).leading_ones() as i64)")
        }
        BuiltinOp::TrailingOnes => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).trailing_ones() as i64)")
        }
        BuiltinOp::NextMultipleOf => {
            let a = emit_expr(&args[0], false, ctx);
            let m = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __m: i64 = ({m}); assert!(__a >= 0 && __m > 0, \"next_multiple_of domain\"); let __r = __a % __m; if __r == 0 {{ __a }} else {{ __a.checked_add(__m - __r).expect(\"next_multiple_of overflow\") }} }}"
            )
        }
        BuiltinOp::DivCeil => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); assert!(__b != 0 && !(__a == i64::MIN && __b == -1), \"div_ceil trap\"); let __q = __a / __b; let __r = __a % __b; if __r != 0 && (__r ^ __b) >= 0 {{ __q.checked_add(1).expect(\"div_ceil overflow\") }} else {{ __q }} }}"
            )
        }
        BuiltinOp::DivFloor => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); assert!(__b != 0 && !(__a == i64::MIN && __b == -1), \"div_floor trap\"); let __q = __a / __b; let __r = __a % __b; if __r != 0 && (__r ^ __b) < 0 {{ __q.checked_sub(1).expect(\"div_floor overflow\") }} else {{ __q }} }}"
            )
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_tier24(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::Ilog2Ceil => {
            let x = emit_expr(&args[0], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); assert!(__x > 0, \"ilog2_ceil non-positive\"); if __x == 1 {{ 0i64 }} else {{ 64i64 - ((__x - 1) as u64).leading_zeros() as i64 }} }}"
            )
        }
        BuiltinOp::MidpointCeil => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); (__a | __b).wrapping_sub((__a ^ __b) >> 1) }}"
            )
        }
        BuiltinOp::BitParity => {
            let x = emit_expr(&args[0], false, ctx);
            format!("((({x}).count_ones() & 1) as i64)")
        }
        BuiltinOp::F64LerpInv => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let v = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __a: f64 = ({a}); let __b: f64 = ({b}); let __v: f64 = ({v}); if __a == __b {{ 0.0f64 }} else {{ (__v - __a) / (__b - __a) }} }}"
            )
        }
        BuiltinOp::F64Smoothstep => {
            let e0 = emit_expr(&args[0], false, ctx);
            let e1 = emit_expr(&args[1], false, ctx);
            let x = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __e0: f64 = ({e0}); let __e1: f64 = ({e1}); let __x: f64 = ({x}); if __e0 == __e1 {{ if __x >= __e1 {{ 1.0f64 }} else {{ 0.0f64 }} }} else {{ let __t = ((__x - __e0) / (__e1 - __e0)).clamp(0.0, 1.0); __t * __t * (3.0 - 2.0 * __t) }} }}"
            )
        }
        BuiltinOp::F64IsNormal => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_normal())")
        }
        BuiltinOp::StrHamming => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __a = {a}; let __b = {b}; if __a.chars().count() != __b.chars().count() {{ Err::<i64, String>(String::from(\"str_hamming: longitudes distintas\")) }} else {{ Ok(__a.chars().zip(__b.chars()).filter(|(__x, __y)| __x != __y).count() as i64) }} }}"
            )
        }
        BuiltinOp::StrTruncateWords => {
            let s = emit_expr(&args[0], true, ctx);
            let max_w = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __s = {s}; let __n: i64 = ({max_w}); if __n <= 0 {{ String::new() }} else {{ __s.split_whitespace().take(__n as usize).collect::<Vec<&str>>().join(\" \") }} }}"
            )
        }
        BuiltinOp::ListIsStrictlySortedI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!("{{ let __xs = {xs}; __xs.windows(2).all(|__w| __w[0] < __w[1]) }}")
        }
        BuiltinOp::ListUniqueI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __xs = {xs}; let mut __seen = std::collections::HashSet::<i64>::new(); let mut __out = Vec::<i64>::new(); for &__v in __xs.iter() {{ if __seen.insert(__v) {{ __out.push(__v); }} }} __out }}"
            )
        }
        BuiltinOp::MapFilterValuesGtI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let thresh = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __m = {m}; let __t: i64 = ({thresh}); __m.iter().filter(|(_, __v)| **__v > __t).map(|(__k, __v)| (__k.clone(), *__v)).collect::<std::collections::BTreeMap<String, i64>>() }}"
            )
        }
        BuiltinOp::MapDiffKeysStr => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __a = {a}; let __b = {b}; __a.keys().filter(|__k| !__b.contains_key(__k.as_str())).cloned().collect::<Vec<String>>() }}"
            )
        }
        BuiltinOp::BytesXorRepeat => {
            let data = emit_expr(&args[0], true, ctx);
            let key = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __d = {data}; let __k = {key}; if __k.is_empty() {{ Err::<Vec<u8>, String>(String::from(\"bytes_xor_repeat: clave vacia\")) }} else {{ Ok(__d.iter().enumerate().map(|(__i, &__b)| __b ^ __k[__i % __k.len()]).collect::<Vec<u8>>()) }} }}"
            )
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_tier25(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::BitExtractSigned => {
            let x = emit_expr(&args[0], false, ctx);
            let start = emit_expr(&args[1], false, ctx);
            let width = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __s: i64 = ({start}); let __w: i64 = ({width}); assert!((0..=63).contains(&__s) && (1..=64).contains(&__w) && __s + __w <= 64, \"bit_extract_signed invalid range\"); let __shl = (64 - __s - __w) as u32; let __shr = (64 - __w) as u32; (((__x as u64) << __shl) as i64) >> __shr }}"
            )
        }
        BuiltinOp::IsPow2OrZero => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); __x >= 0 && (__x & __x.wrapping_sub(1)) == 0 }}")
        }
        BuiltinOp::CheckedMulAdd => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let c = emit_expr(&args[2], false, ctx);
            format!(
                "{{ let __a: i64 = ({a}); let __b: i64 = ({b}); let __c: i64 = ({c}); match __a.checked_mul(__b).and_then(|__p| __p.checked_add(__c)) {{ Some(__v) => __v, None => panic!(\"checked_mul_add overflow\") }} }}"
            )
        }
        BuiltinOp::F64Hypot => {
            let x = emit_expr(&args[0], false, ctx);
            let y = emit_expr(&args[1], false, ctx);
            format!("(({x}).hypot({y}))")
        }
        BuiltinOp::F64Log1p => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).ln_1p())")
        }
        BuiltinOp::F64Expm1 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).exp_m1())")
        }
        BuiltinOp::StrIsAsciiAlnum => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; !__s.is_empty() && __s.bytes().all(|__b| __b.is_ascii_alphanumeric()) }}"
            )
        }
        BuiltinOp::StrCollapseSpaces => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; __s.split_whitespace().collect::<Vec<&str>>().join(\" \") }}"
            )
        }
        BuiltinOp::ListCountGtI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let threshold = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __xs = {xs}; let __t: i64 = ({threshold}); __xs.iter().filter(|&&__v| __v > __t).count() as i64 }}"
            )
        }
        BuiltinOp::ListZipSumI64 => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __a = {a}; let __b = {b}; let mut __out = Vec::<i64>::with_capacity(__a.len().min(__b.len())); for (&__x, &__y) in __a.iter().zip(__b.iter()) {{ match __x.checked_add(__y) {{ Some(__s) => __out.push(__s), None => panic!(\"list_zip_sum_i64 overflow\"), }} }} __out }}"
            )
        }
        BuiltinOp::MapIntersectKeysStr => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __a = {a}; let __b = {b}; __a.keys().filter(|__k| __b.contains_key(__k.as_str())).cloned().collect::<Vec<String>>() }}"
            )
        }
        BuiltinOp::BytesRleEncode => {
            let data = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __d = {data}; let mut __out = Vec::<u8>::new(); let mut __i: usize = 0; while __i < __d.len() {{ let __b = __d[__i]; let mut __c: u8 = 1; while __i + (__c as usize) < __d.len() && __d[__i + (__c as usize)] == __b && __c < 255 {{ __c += 1; }} __out.push(__c); __out.push(__b); __i += __c as usize; }} __out }}"
            )
        }
        BuiltinOp::BytesRleDecode => {
            let data = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __d = {data}; if __d.len() % 2 != 0 {{ Err::<Vec<u8>, String>(String::from(\"bytes_rle_decode: longitud impar\")) }} else {{ let mut __out = Vec::<u8>::new(); let mut __total: usize = 0; let mut __err: Option<String> = None; for &[__c, __b] in __d.as_chunks::<2>().0.iter() {{ if __c == 0 {{ __err = Some(String::from(\"bytes_rle_decode: conteo cero\")); break; }} __total = __total.saturating_add(__c as usize); if __total > 16_777_216 {{ __err = Some(String::from(\"bytes_rle_decode: tamano maximo excedido\")); break; }} __out.resize(__total, __b); }} match __err {{ Some(__e) => Err::<Vec<u8>, String>(__e), None => Ok(__out) }} }} }}"
            )
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_tier26(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::AlignUpPow2 => {
            let x = emit_expr(&args[0], false, ctx);
            let align = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __a: i64 = ({align}); assert!(__x >= 0 && __a > 0 && (__a & (__a - 1)) == 0, \"align_up_pow2 invalid args\"); let __mask = __a - 1; match __x.checked_add(__mask) {{ Some(__s) => __s & !__mask, None => panic!(\"align_up_pow2 overflow\"), }} }}"
            )
        }
        BuiltinOp::AlignDownPow2 => {
            let x = emit_expr(&args[0], false, ctx);
            let align = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __a: i64 = ({align}); assert!(__x >= 0 && __a > 0 && (__a & (__a - 1)) == 0, \"align_down_pow2 invalid args\"); __x & !(__a - 1) }}"
            )
        }
        BuiltinOp::IsAlignedPow2 => {
            let x = emit_expr(&args[0], false, ctx);
            let align = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __x: i64 = ({x}); let __a: i64 = ({align}); assert!(__a > 0 && (__a & (__a - 1)) == 0, \"is_aligned_pow2 invalid align\"); (__x & (__a - 1)) == 0 }}"
            )
        }
        BuiltinOp::F64Fma => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            let c = emit_expr(&args[2], false, ctx);
            format!("(({a}).mul_add({b}, {c}))")
        }
        BuiltinOp::F64DivEuclid => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).div_euclid({b}))")
        }
        BuiltinOp::F64Midpoint => {
            let a = emit_expr(&args[0], false, ctx);
            let b = emit_expr(&args[1], false, ctx);
            format!("(({a}).midpoint({b}))")
        }
        BuiltinOp::StrCountWords => {
            let s = emit_expr(&args[0], true, ctx);
            format!("{{ let __s = {s}; __s.split_whitespace().count() as i64 }}")
        }
        BuiltinOp::StrReverseWords => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; __s.split_whitespace().rev().collect::<Vec<&str>>().join(\" \") }}"
            )
        }
        BuiltinOp::StrIsAsciiHex => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; !__s.is_empty() && __s.bytes().all(|__b| __b.is_ascii_hexdigit()) }}"
            )
        }
        BuiltinOp::ListAllUniqueI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __xs = {xs}; let mut __seen = std::collections::HashSet::<i64>::with_capacity(__xs.len()); __xs.iter().all(|&__v| __seen.insert(__v)) }}"
            )
        }
        BuiltinOp::ListDeltasI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __xs = {xs}; let mut __out = Vec::<i64>::with_capacity(__xs.len().saturating_sub(1)); for __w in __xs.windows(2) {{ match __w[1].checked_sub(__w[0]) {{ Some(__d) => __out.push(__d), None => panic!(\"list_deltas_i64 overflow\"), }} }} __out }}"
            )
        }
        BuiltinOp::MapCountValuesGtI64 => {
            let m = emit_expr(&args[0], true, ctx);
            let threshold = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __m = {m}; let __t: i64 = ({threshold}); __m.values().filter(|&&__v| __v > __t).count() as i64 }}"
            )
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_tier27(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::BitClearLsb => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); __x & __x.wrapping_sub(1) }}")
        }
        BuiltinOp::BitIsolateLsb => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); __x.isolate_lowest_one() }}")
        }
        BuiltinOp::BitTrailingMask => {
            let x = emit_expr(&args[0], false, ctx);
            format!("{{ let __x: i64 = ({x}); __x ^ __x.wrapping_sub(1) }}")
        }
        BuiltinOp::F64ToBitsI64 => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).to_bits() as i64)")
        }
        BuiltinOp::F64FromBitsI64 => {
            let bits = emit_expr(&args[0], false, ctx);
            format!("f64::from_bits(({bits}) as u64)")
        }
        BuiltinOp::F64Signbit => {
            let x = emit_expr(&args[0], false, ctx);
            format!("(({x}).is_sign_negative())")
        }
        BuiltinOp::StrIsAsciiBinary => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; !__s.is_empty() && __s.bytes().all(|__b| __b == b'0' || __b == b'1') }}"
            )
        }
        BuiltinOp::StrDedupChars => {
            let s = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __s = {s}; let mut __out = String::with_capacity(__s.len()); let mut __prev: Option<char> = None; for __ch in __s.chars() {{ if __prev != Some(__ch) {{ __out.push(__ch); __prev = Some(__ch); }} }} __out }}"
            )
        }
        BuiltinOp::ListSlidingSumI64 => {
            let xs = emit_expr(&args[0], true, ctx);
            let window = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __xs = {xs}; let __w_i64: i64 = ({window}); if __w_i64 <= 0 {{ panic!(\"list_sliding_sum_i64: ventana debe ser positiva\"); }} let __w = __w_i64 as usize; if __xs.len() < __w {{ Vec::<i64>::new() }} else {{ let mut __out = Vec::<i64>::with_capacity(__xs.len() - __w + 1); for __win in __xs.windows(__w) {{ let mut __acc: i64 = 0; for &__v in __win {{ match __acc.checked_add(__v) {{ Some(__s) => __acc = __s, None => panic!(\"list_sliding_sum_i64 overflow\"), }} }} __out.push(__acc); }} __out }} }}"
            )
        }
        BuiltinOp::ListZipDiffI64 => {
            let a = emit_expr(&args[0], true, ctx);
            let b = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __a = {a}; let __b = {b}; let mut __out = Vec::<i64>::with_capacity(__a.len().min(__b.len())); for (&__x, &__y) in __a.iter().zip(__b.iter()) {{ match __x.checked_sub(__y) {{ Some(__d) => __out.push(__d), None => panic!(\"list_zip_diff_i64 overflow\"), }} }} __out }}"
            )
        }
        BuiltinOp::MapHasAllKeysStr => {
            let m = emit_expr(&args[0], true, ctx);
            let keys = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __m = {m}; let __ks = {keys}; __ks.iter().all(|__k| __m.contains_key(__k.as_str())) }}"
            )
        }
        BuiltinOp::BytesIndexOf => {
            let data = emit_expr(&args[0], true, ctx);
            let needle = emit_expr(&args[1], true, ctx);
            format!(
                "{{ let __d = {data}; let __n = {needle}; if __n.is_empty() {{ 0_i64 }} else {{ __d.windows(__n.len()).position(|__w| __w == __n.as_slice()).map_or(-1_i64, |__i| __i as i64) }} }}"
            )
        }
        BuiltinOp::BytesCrc16Ccitt => {
            let data = emit_expr(&args[0], true, ctx);
            format!(
                "{{ let __d = {data}; let mut __crc: u16 = 0xFFFF; for &__b in __d.iter() {{ __crc ^= u16::from(__b) << 8; for _ in 0..8 {{ __crc = if (__crc & 0x8000) != 0 {{ (__crc << 1) ^ 0x1021 }} else {{ __crc << 1 }}; }} }} i64::from(__crc) }}"
            )
        }
        _ => unreachable!(),
    }
}

#[inline(never)]
fn emit_builtin_tier28(op: BuiltinOp, args: &[HirExpr], ctx: &EmitCtx) -> String {
    match op {
        BuiltinOp::ToU8
        | BuiltinOp::ToU16
        | BuiltinOp::ToU32
        | BuiltinOp::ToU64
        | BuiltinOp::ToI8
        | BuiltinOp::ToI16
        | BuiltinOp::ToI32
        | BuiltinOp::ToI64 => {
            let x = emit_expr(&args[0], false, ctx);
            let (target_ty, name) = match op {
                BuiltinOp::ToU8 => (TypeId::U8, "u8"),
                BuiltinOp::ToU16 => (TypeId::U16, "u16"),
                BuiltinOp::ToU32 => (TypeId::U32, "u32"),
                BuiltinOp::ToU64 => (TypeId::U64, "u64"),
                BuiltinOp::ToI8 => (TypeId::I8, "i8"),
                BuiltinOp::ToI16 => (TypeId::I16, "i16"),
                BuiltinOp::ToI32 => (TypeId::I32, "i32"),
                _ => (TypeId::I64, "i64"),
            };
            if args[0].ty == target_ty {
                format!("({x})")
            } else {
                format!(
                    "match {name}::try_from({x}) {{ Ok(__v) => __v, Err(_) => panic!(\"NX300: to_{name} out of range\") }}"
                )
            }
        }
        BuiltinOp::ToF32 => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::F32 {
                format!("({x})")
            } else {
                format!("(({x}) as f32)")
            }
        }
        BuiltinOp::ToF64 => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::F64 {
                format!("({x})")
            } else {
                format!("(({x}) as f64)")
            }
        }
        BuiltinOp::AsU8Wrap => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::U8 {
                format!("({x})")
            } else {
                format!("(({x}) as u8)")
            }
        }
        BuiltinOp::AsU16Wrap => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::U16 {
                format!("({x})")
            } else {
                format!("(({x}) as u16)")
            }
        }
        BuiltinOp::AsU32Wrap => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::U32 {
                format!("({x})")
            } else {
                format!("(({x}) as u32)")
            }
        }
        BuiltinOp::AsU64Bits => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::U64 {
                format!("({x})")
            } else {
                format!("(({x}) as u64)")
            }
        }
        BuiltinOp::AsI64Bits => {
            let x = emit_expr(&args[0], false, ctx);
            if args[0].ty == TypeId::I64 {
                format!("({x})")
            } else {
                format!("(({x}) as i64)")
            }
        }
        BuiltinOp::BytesGetU8 => {
            let data = emit_expr(&args[0], true, ctx);
            let idx = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __d = ({data}).as_slice(); let __i = {idx}; if __i < 0 || (__i as usize) >= __d.len() {{ panic!(\"NX300: bytes_get_u8 index out of bounds\"); }} __d[__i as usize] }}"
            )
        }
        BuiltinOp::BytesPushU8 => {
            let data = emit_expr(&args[0], true, ctx);
            let byte = emit_expr(&args[1], false, ctx);
            format!("{{ let mut __d = ({data}).to_vec(); __d.push({byte}); __d }}")
        }
        BuiltinOp::BytesReadU16Be => {
            let data = emit_expr(&args[0], true, ctx);
            let off = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __d = ({data}).as_slice(); let __off = {off}; let __s = match usize::try_from(__off) {{ Ok(__v) => __v, Err(_) => panic!(\"NX300: bytes_read_u16_be negative offset\") }}; let __e = match __s.checked_add(2) {{ Some(__v) => __v, None => panic!(\"NX300: bytes_read_u16_be overflow\") }}; match __d.get(__s..__e) {{ Some(__sl) => u16::from_be_bytes([__sl[0], __sl[1]]), None => panic!(\"NX300: bytes_read_u16_be out of bounds\") }} }}"
            )
        }
        BuiltinOp::BytesReadU32Be => {
            let data = emit_expr(&args[0], true, ctx);
            let off = emit_expr(&args[1], false, ctx);
            format!(
                "{{ let __d = ({data}).as_slice(); let __off = {off}; let __s = match usize::try_from(__off) {{ Ok(__v) => __v, Err(_) => panic!(\"NX300: bytes_read_u32_be negative offset\") }}; let __e = match __s.checked_add(4) {{ Some(__v) => __v, None => panic!(\"NX300: bytes_read_u32_be overflow\") }}; match __d.get(__s..__e) {{ Some(__sl) => u32::from_be_bytes([__sl[0], __sl[1], __sl[2], __sl[3]]), None => panic!(\"NX300: bytes_read_u32_be out of bounds\") }} }}"
            )
        }
        _ => unreachable!(),
    }
}
