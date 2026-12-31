use super::*;

impl<'a> Runtime<'a> {
    #[inline(never)]
    pub(super) fn eval_builtin(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::ClockNow => Ok(Value::I64(self.clock.now_unix())),
            BuiltinOp::JsonGetStr
            | BuiltinOp::JsonGetI64
            | BuiltinOp::JsonGetF64
            | BuiltinOp::JsonGetBool
            | BuiltinOp::JsonGetRaw => self.eval_json_builtin(op, args, span, env),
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
            | BuiltinOp::Vec8u8Lane => self.eval_simd_builtin(op, args, span, env),
            BuiltinOp::ReadFile | BuiltinOp::WriteFile | BuiltinOp::ReadStdin | BuiltinOp::Args => {
                self.eval_host_io(op, args, span, env)
            }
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
            | BuiltinOp::ChanTryRecv
            | BuiltinOp::ChanLen
            | BuiltinOp::ChanIsClosed
            | BuiltinOp::CancelTokenNew
            | BuiltinOp::CancelChild
            | BuiltinOp::Cancel
            | BuiltinOp::IsCancelled
            | BuiltinOp::ChanClose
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
            | BuiltinOp::StrSplitOnce
            | BuiltinOp::StrRsplitOnce
            | BuiltinOp::ListChunk
            | BuiltinOp::ListWindowSum
            | BuiltinOp::MapFilterValues => {
                self.eval_builtin_part2_core(op, args, ret_ty, span, env)
            }
            BuiltinOp::F64Clamp
            | BuiltinOp::LerpF64
            | BuiltinOp::StrLinesCount
            | BuiltinOp::StrCapitalize
            | BuiltinOp::ListEnumerate
            | BuiltinOp::ListPartitionCount
            | BuiltinOp::MapInvertStr
            | BuiltinOp::BytesReverse
            | BuiltinOp::F64Signum
            | BuiltinOp::F64RemEuclid
            | BuiltinOp::StrTruncate
            | BuiltinOp::StrEnsurePrefix
            | BuiltinOp::StrEnsureSuffix
            | BuiltinOp::ListFlattenStr
            | BuiltinOp::ListInterleave
            | BuiltinOp::MapEntries
            | BuiltinOp::MapFromPairs
            | BuiltinOp::BytesPadLeft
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
            | BuiltinOp::F64Recip
            | BuiltinOp::F64NextUp
            | BuiltinOp::F64NextDown
            | BuiltinOp::StrBetween
            | BuiltinOp::ListPrefixSumI64
            | BuiltinOp::ListJoinI64
            | BuiltinOp::MapFilterKeysPrefix
            | BuiltinOp::MapCountValuesGe
            | BuiltinOp::BytesCountByte
            | BuiltinOp::BytesSliceEq
            | BuiltinOp::StrRsplitN
            | BuiltinOp::StrRemoveMatches
            | BuiltinOp::ListRunningMaxI64
            | BuiltinOp::ListDedupAdjacentStr
            | BuiltinOp::MapUpdateAddI64
            | BuiltinOp::MapSumValuesI64
            | BuiltinOp::BytesChunksHex
            | BuiltinOp::StrCommonPrefix
            | BuiltinOp::StrWrapWords
            | BuiltinOp::ListRunningMinI64
            | BuiltinOp::ListFrequenciesStr
            | BuiltinOp::MapKeysSortedByValI64
            | BuiltinOp::BytesStartsWithHex
            | BuiltinOp::BytesHammingDistance
            | BuiltinOp::StrCommonSuffix
            | BuiltinOp::StrEscapeJson
            | BuiltinOp::ListArgmaxI64
            | BuiltinOp::ListArgminI64
            | BuiltinOp::MapFilterMinI64
            | BuiltinOp::BytesEndsWithHex
            | BuiltinOp::BytesXorHex
            | BuiltinOp::StrIndentLines
            | BuiltinOp::StrDedentLines
            | BuiltinOp::ListMedianI64
            | BuiltinOp::ListWindowMaxI64
            | BuiltinOp::MapFilterMaxI64
            | BuiltinOp::BytesTrimZeroPrefix
            | BuiltinOp::BytesCrc32
            | BuiltinOp::StrStripAnsi
            | BuiltinOp::StrPadCenter
            | BuiltinOp::ListWindowMinI64
            | BuiltinOp::ListPercentileI64
            | BuiltinOp::MapFilterKeysSuffix => {
                self.eval_builtin_part2_mid(op, args, ret_ty, span, env)
            }
            BuiltinOp::BytesTrimZeroSuffix
            | BuiltinOp::BytesAdler32
            | BuiltinOp::F64MulAdd
            | BuiltinOp::F64IsSignPositive
            | BuiltinOp::F64IsSignNegative
            | BuiltinOp::StrSlugify
            | BuiltinOp::StrLevenshtein
            | BuiltinOp::ListRotateLeftI64
            | BuiltinOp::ListDotI64
            | BuiltinOp::MapPickKeysStr
            | BuiltinOp::BytesIsUtf8
            | BuiltinOp::BytesFnv1a64
            | BuiltinOp::F64IsInfinite
            | BuiltinOp::F64IsSubnormal
            | BuiltinOp::F64ClassifyStr
            | BuiltinOp::StrCamelToSnake
            | BuiltinOp::StrSnakeToCamel
            | BuiltinOp::StrIsNumeric
            | BuiltinOp::ListRotateRightI64
            | BuiltinOp::ListGcdI64
            | BuiltinOp::ListLcmI64
            | BuiltinOp::ListIsSortedI64
            | BuiltinOp::MapOmitKeysStr
            | BuiltinOp::MapMergeSumI64
            | BuiltinOp::MapRenameKeyStr
            | BuiltinOp::BytesToBase64
            | BuiltinOp::BytesFromBase64
            | BuiltinOp::BytesToBase64Url
            | BuiltinOp::BytesFromBase64Url
            | BuiltinOp::BytesPush
            | BuiltinOp::BytesGet
            | BuiltinOp::BytesSlice
            | BuiltinOp::BytesConcat
            | BuiltinOp::BytesXor
            | BuiltinOp::Sha256Hex => self.eval_builtin_part2_recent(op, args, ret_ty, span, env),
            BuiltinOp::BitAnd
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
            | BuiltinOp::GcdI64
            | BuiltinOp::LcmI64
            | BuiltinOp::IsMultipleOf => self.eval_builtin_bits(op, args, ret_ty, span, env),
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
            | BuiltinOp::BytesXorRepeat => self.eval_builtin_tier24(op, args, span, env),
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
            | BuiltinOp::BytesRleDecode => self.eval_builtin_tier25(op, args, span, env),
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
            | BuiltinOp::MapCountValuesGtI64 => self.eval_builtin_tier26(op, args, span, env),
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
            | BuiltinOp::BytesCrc16Ccitt => self.eval_builtin_tier27(op, args, span, env),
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
            | BuiltinOp::BytesReadU32Be => self.eval_builtin_tier28(op, args, span, env),
            _ => self.eval_builtin_part1(op, args, ret_ty, span, env),
        }
    }

    #[inline(never)]
    fn eval_host_io(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        let mut texts = Vec::with_capacity(args.len());
        for a in args {
            let Value::String(text) = self.eval_expr(a, env)? else {
                return Err(Diagnostic::error("NX300", span, "se esperaba String"));
            };
            texts.push(text);
        }
        Ok(match (op, texts.as_slice()) {
            (BuiltinOp::ReadFile, [path]) => Value::ResultString(self.io.read_file(path)),
            (BuiltinOp::WriteFile, [path, text]) => {
                Value::ResultI64(self.io.write_file(path, text).map(|()| text.len() as i64))
            }
            (BuiltinOp::ReadStdin, []) => Value::ResultString(self.io.read_stdin()),
            _ => Value::ListString(self.io.args()),
        })
    }

    #[inline(never)]
    fn eval_json_builtin(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        let Value::String(raw) = self.eval_expr(&args[0], env)? else {
            return Err(Diagnostic::error("NX300", span, "json_get_* espera String"));
        };
        let Value::String(key) = self.eval_expr(&args[1], env)? else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                "json_get_* espera clave String",
            ));
        };
        Ok(match op {
            BuiltinOp::JsonGetStr => Value::ResultString(nex_json_get_str(&raw, &key)),
            BuiltinOp::JsonGetI64 => Value::ResultI64(nex_json_get_i64(&raw, &key)),
            BuiltinOp::JsonGetF64 => {
                Value::ResultF64(nex_json_get_f64(&raw, &key).map(f64::to_bits))
            }
            BuiltinOp::JsonGetBool => Value::ResultBool(nex_json_get_bool(&raw, &key)),
            _ => Value::ResultString(nex_json_get_raw(&raw, &key)),
        })
    }

    #[inline(never)]
    fn eval_simd_builtin(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval_expr(a, env)?);
        }
        let f32_lanes = |v: &Value| -> Result<[f32; 4], Diagnostic> {
            let Value::Vec4f32(b) = v else {
                return Err(Diagnostic::error("NX300", span, "se esperaba Vec4f32"));
            };
            Ok([
                f32::from_bits(b[0]),
                f32::from_bits(b[1]),
                f32::from_bits(b[2]),
                f32::from_bits(b[3]),
            ])
        };
        let to_v4f32 = |fs: [f32; 4]| {
            Value::Vec4f32([
                fs[0].to_bits(),
                fs[1].to_bits(),
                fs[2].to_bits(),
                fs[3].to_bits(),
            ])
        };
        let i64_lanes = |v: &Value| -> Result<[i64; 4], Diagnostic> {
            let Value::Vec4i64(a) = v else {
                return Err(Diagnostic::error("NX300", span, "se esperaba Vec4i64"));
            };
            Ok(*a)
        };
        let u8_lanes = |v: &Value| -> Result<[u8; 8], Diagnostic> {
            let Value::Vec8u8(a) = v else {
                return Err(Diagnostic::error("NX300", span, "se esperaba Vec8u8"));
            };
            Ok(*a)
        };
        match op {
            BuiltinOp::Vec4f32Splat => {
                let Value::F32(b) = vals[0] else {
                    return Err(Diagnostic::error("NX300", span, "vec4f32_splat espera f32"));
                };
                Ok(Value::Vec4f32([b, b, b, b]))
            }
            BuiltinOp::Vec4f32New => {
                let (Value::F32(b0), Value::F32(b1), Value::F32(b2), Value::F32(b3)) =
                    (&vals[0], &vals[1], &vals[2], &vals[3])
                else {
                    return Err(Diagnostic::error("NX300", span, "vec4f32_new espera 4 f32"));
                };
                Ok(Value::Vec4f32([*b0, *b1, *b2, *b3]))
            }
            BuiltinOp::Vec4f32Add => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                Ok(to_v4f32([
                    a[0] + b[0],
                    a[1] + b[1],
                    a[2] + b[2],
                    a[3] + b[3],
                ]))
            }
            BuiltinOp::Vec4f32Sub => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                Ok(to_v4f32([
                    a[0] - b[0],
                    a[1] - b[1],
                    a[2] - b[2],
                    a[3] - b[3],
                ]))
            }
            BuiltinOp::Vec4f32Mul => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                Ok(to_v4f32([
                    a[0] * b[0],
                    a[1] * b[1],
                    a[2] * b[2],
                    a[3] * b[3],
                ]))
            }
            BuiltinOp::Vec4f32Div => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                Ok(to_v4f32([
                    a[0] / b[0],
                    a[1] / b[1],
                    a[2] / b[2],
                    a[3] / b[3],
                ]))
            }
            BuiltinOp::Vec4f32Min => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                Ok(to_v4f32([
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].min(b[2]),
                    a[3].min(b[3]),
                ]))
            }
            BuiltinOp::Vec4f32Max => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                Ok(to_v4f32([
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]))
            }
            BuiltinOp::Vec4f32Dot => {
                let (a, b) = (f32_lanes(&vals[0])?, f32_lanes(&vals[1])?);
                let s = ((a[0] * b[0]) + (a[1] * b[1])) + ((a[2] * b[2]) + (a[3] * b[3]));
                Ok(Value::F32(s.to_bits()))
            }
            BuiltinOp::Vec4f32Sum => {
                let a = f32_lanes(&vals[0])?;
                let s = (a[0] + a[1]) + (a[2] + a[3]);
                Ok(Value::F32(s.to_bits()))
            }
            BuiltinOp::Vec4f32Lane => {
                let Value::Vec4f32(b) = vals[0] else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "vec4f32_lane espera Vec4f32",
                    ));
                };
                let Value::I64(idx) = vals[1] else {
                    return Err(Diagnostic::error("NX300", span, "vec4f32_lane espera i64"));
                };
                if !(0..4).contains(&idx) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("vec4f32_lane índice fuera de rango: {idx} (esperado 0..4)"),
                    ));
                }
                Ok(Value::F32(b[idx as usize]))
            }
            BuiltinOp::Vec4i64Splat => {
                let Value::I64(v) = vals[0] else {
                    return Err(Diagnostic::error("NX300", span, "vec4i64_splat espera i64"));
                };
                Ok(Value::Vec4i64([v, v, v, v]))
            }
            BuiltinOp::Vec4i64New => {
                let (Value::I64(a), Value::I64(b), Value::I64(c), Value::I64(d)) =
                    (&vals[0], &vals[1], &vals[2], &vals[3])
                else {
                    return Err(Diagnostic::error("NX300", span, "vec4i64_new espera 4 i64"));
                };
                Ok(Value::Vec4i64([*a, *b, *c, *d]))
            }
            BuiltinOp::Vec4i64Add => {
                let (a, b) = (i64_lanes(&vals[0])?, i64_lanes(&vals[1])?);
                Ok(Value::Vec4i64([
                    a[0].wrapping_add(b[0]),
                    a[1].wrapping_add(b[1]),
                    a[2].wrapping_add(b[2]),
                    a[3].wrapping_add(b[3]),
                ]))
            }
            BuiltinOp::Vec4i64Sub => {
                let (a, b) = (i64_lanes(&vals[0])?, i64_lanes(&vals[1])?);
                Ok(Value::Vec4i64([
                    a[0].wrapping_sub(b[0]),
                    a[1].wrapping_sub(b[1]),
                    a[2].wrapping_sub(b[2]),
                    a[3].wrapping_sub(b[3]),
                ]))
            }
            BuiltinOp::Vec4i64Mul => {
                let (a, b) = (i64_lanes(&vals[0])?, i64_lanes(&vals[1])?);
                Ok(Value::Vec4i64([
                    a[0].wrapping_mul(b[0]),
                    a[1].wrapping_mul(b[1]),
                    a[2].wrapping_mul(b[2]),
                    a[3].wrapping_mul(b[3]),
                ]))
            }
            BuiltinOp::Vec4i64Dot => {
                let (a, b) = (i64_lanes(&vals[0])?, i64_lanes(&vals[1])?);
                let s = a[0]
                    .wrapping_mul(b[0])
                    .wrapping_add(a[1].wrapping_mul(b[1]))
                    .wrapping_add(a[2].wrapping_mul(b[2]))
                    .wrapping_add(a[3].wrapping_mul(b[3]));
                Ok(Value::I64(s))
            }
            BuiltinOp::Vec4i64Sum => {
                let a = i64_lanes(&vals[0])?;
                let s = a[0]
                    .wrapping_add(a[1])
                    .wrapping_add(a[2])
                    .wrapping_add(a[3]);
                Ok(Value::I64(s))
            }
            BuiltinOp::Vec4i64Lane => {
                let a = i64_lanes(&vals[0])?;
                let Value::I64(idx) = vals[1] else {
                    return Err(Diagnostic::error("NX300", span, "vec4i64_lane espera i64"));
                };
                if !(0..4).contains(&idx) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("vec4i64_lane índice fuera de rango: {idx} (esperado 0..4)"),
                    ));
                }
                Ok(Value::I64(a[idx as usize]))
            }
            BuiltinOp::Vec8u8Splat => {
                let Value::U8(b) = vals[0] else {
                    return Err(Diagnostic::error("NX300", span, "vec8u8_splat espera u8"));
                };
                Ok(Value::Vec8u8([b; 8]))
            }
            BuiltinOp::Vec8u8FromI64 => {
                let Value::I64(packed) = vals[0] else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "vec8u8_from_i64 espera i64",
                    ));
                };
                Ok(Value::Vec8u8(packed.to_le_bytes()))
            }
            BuiltinOp::Vec8u8AddSat => {
                let (a, b) = (u8_lanes(&vals[0])?, u8_lanes(&vals[1])?);
                let mut out = [0u8; 8];
                for i in 0..8 {
                    out[i] = a[i].saturating_add(b[i]);
                }
                Ok(Value::Vec8u8(out))
            }
            BuiltinOp::Vec8u8SubSat => {
                let (a, b) = (u8_lanes(&vals[0])?, u8_lanes(&vals[1])?);
                let mut out = [0u8; 8];
                for i in 0..8 {
                    out[i] = a[i].saturating_sub(b[i]);
                }
                Ok(Value::Vec8u8(out))
            }
            BuiltinOp::Vec8u8Xor => {
                let (a, b) = (u8_lanes(&vals[0])?, u8_lanes(&vals[1])?);
                let mut out = [0u8; 8];
                for i in 0..8 {
                    out[i] = a[i] ^ b[i];
                }
                Ok(Value::Vec8u8(out))
            }
            BuiltinOp::Vec8u8Sum => {
                let a = u8_lanes(&vals[0])?;
                let sum: i64 = a.iter().map(|&b| i64::from(b)).sum();
                Ok(Value::I64(sum))
            }
            BuiltinOp::Vec8u8Lane => {
                let a = u8_lanes(&vals[0])?;
                let Value::I64(idx) = vals[1] else {
                    return Err(Diagnostic::error("NX300", span, "vec8u8_lane espera i64"));
                };
                if !(0..8).contains(&idx) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("vec8u8_lane índice fuera de rango: {idx} (esperado 0..8)"),
                    ));
                }
                Ok(Value::U8(a[idx as usize]))
            }
            _ => unreachable!(),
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
    fn eval_builtin_part2_core(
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
                    Value::ResultBytes(r) => r.is_ok(),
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
                    Value::ResultBytes(Ok(bs)) => Ok(Value::Bytes(bs)),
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
                    | Value::ResultBytes(Err(_))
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
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_part2_mid(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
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
            | BuiltinOp::F64Atan
            | BuiltinOp::F64Recip
            | BuiltinOp::F64NextUp
            | BuiltinOp::F64NextDown => {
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
                    BuiltinOp::F64Recip => x.recip(),
                    BuiltinOp::F64NextUp => x.next_up(),
                    BuiltinOp::F64NextDown => x.next_down(),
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
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_part2_recent(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        _ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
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
            BuiltinOp::StrIsNumeric => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_numeric espera String",
                    ));
                };
                Ok(Value::Bool(
                    !s.is_empty() && s.chars().all(char::is_numeric),
                ))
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
            BuiltinOp::ListLcmI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_lcm_i64 espera List<i64>",
                    ));
                };
                if xs.contains(&0) {
                    return Ok(Value::I64(0));
                }
                let mut acc: u64 = 1;
                for x in xs {
                    let v = x.unsigned_abs();
                    let mut a = acc;
                    let mut b = v;
                    while b != 0 {
                        let r = a % b;
                        a = b;
                        b = r;
                    }
                    let q = acc / a;
                    if q > (i64::MAX as u64) / v {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "list_lcm_i64 overflow: resultado excede i64::MAX",
                        ));
                    }
                    acc = q * v;
                }
                Ok(Value::I64(acc as i64))
            }
            BuiltinOp::ListIsSortedI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_is_sorted_i64 espera List<i64>",
                    ));
                };
                Ok(Value::Bool(xs.windows(2).all(|w| w[0] <= w[1])))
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
            BuiltinOp::MapMergeSumI64 => {
                let Value::MapStringI64(mut a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_merge_sum_i64 espera Map<String, i64>",
                    ));
                };
                let Value::MapStringI64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_merge_sum_i64 espera Map<String, i64>",
                    ));
                };
                for (k, v) in b {
                    if let Some(cur) = a.get_mut(&k) {
                        let Some(sum) = cur.checked_add(v) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "map_merge_sum_i64 overflow: suma excede rango i64",
                            ));
                        };
                        *cur = sum;
                    } else {
                        a.insert(k, v);
                    }
                }
                Ok(Value::MapStringI64(a))
            }
            BuiltinOp::MapRenameKeyStr => {
                let Value::MapStringString(mut m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_rename_key_str espera Map<String, String>",
                    ));
                };
                let Value::String(old_key) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_rename_key_str espera clave anterior String",
                    ));
                };
                let Value::String(new_key) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_rename_key_str espera clave nueva String",
                    ));
                };
                if let Some(v) = m.remove(&old_key) {
                    m.insert(new_key, v);
                }
                Ok(Value::MapStringString(m))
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
            BuiltinOp::BytesToBase64Url => {
                let Value::Bytes(bs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_base64url espera Bytes",
                    ));
                };
                const B64U: &[u8; 64] =
                    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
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
                    out.push(B64U[((triple >> 18) & 0x3F) as usize] as char);
                    out.push(B64U[((triple >> 12) & 0x3F) as usize] as char);
                    if chunk.len() > 1 {
                        out.push(B64U[((triple >> 6) & 0x3F) as usize] as char);
                    }
                    if chunk.len() > 2 {
                        out.push(B64U[(triple & 0x3F) as usize] as char);
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::BytesFromBase64Url => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_base64url espera String",
                    ));
                };
                let raw = s.as_bytes();
                if raw.len() % 4 == 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_base64url longitud inválida (len % 4 == 1)",
                    ));
                }
                let dec = |c: u8| -> Option<u8> {
                    match c {
                        b'A'..=b'Z' => Some(c - b'A'),
                        b'a'..=b'z' => Some(c - b'a' + 26),
                        b'0'..=b'9' => Some(c - b'0' + 52),
                        b'-' => Some(62),
                        b'_' => Some(63),
                        _ => None,
                    }
                };
                let (chunks, rem) = raw.as_chunks::<4>();
                let mut out = Vec::with_capacity(chunks.len() * 3 + rem.len());
                for chunk in chunks.iter() {
                    let (Some(v0), Some(v1), Some(v2), Some(v3)) =
                        (dec(chunk[0]), dec(chunk[1]), dec(chunk[2]), dec(chunk[3]))
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_from_base64url carácter inválido",
                        ));
                    };
                    out.push((v0 << 2) | (v1 >> 4));
                    out.push((v1 << 4) | (v2 >> 2));
                    out.push((v2 << 6) | v3);
                }
                match rem {
                    [] => {}
                    [c0, c1] => {
                        let (Some(v0), Some(v1)) = (dec(*c0), dec(*c1)) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_from_base64url carácter inválido",
                            ));
                        };
                        if (v1 & 0x0F) != 0 {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_from_base64url bits finales distintos de cero",
                            ));
                        }
                        out.push((v0 << 2) | (v1 >> 4));
                    }
                    [c0, c1, c2] => {
                        let (Some(v0), Some(v1), Some(v2)) = (dec(*c0), dec(*c1), dec(*c2)) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_from_base64url carácter inválido",
                            ));
                        };
                        if (v2 & 0x03) != 0 {
                            return Err(Diagnostic::error(
                                "NX300",
                                span,
                                "bytes_from_base64url bits finales distintos de cero",
                            ));
                        }
                        out.push((v0 << 2) | (v1 >> 4));
                        out.push((v1 << 4) | (v2 >> 2));
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "bytes_from_base64url longitud inválida",
                        ));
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
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_bits(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        _ret_ty: TypeId,
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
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
                    return Err(Diagnostic::error("NX300", span, "sign_extend espera i64"));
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
                    return Err(Diagnostic::error("NX300", span, "zero_extend espera i64"));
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
            BuiltinOp::LcmI64 => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "lcm_i64 espera i64"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "lcm_i64 espera i64"));
                };
                if a == 0 || b == 0 {
                    return Ok(Value::I64(0));
                }
                let u = a.unsigned_abs();
                let v = b.unsigned_abs();
                let mut x = u;
                let mut y = v;
                while y != 0 {
                    let r = x % y;
                    x = y;
                    y = r;
                }
                let q = u / x;
                if q > (i64::MAX as u64) / v {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "lcm_i64 overflow: resultado excede i64::MAX",
                    ));
                }
                Ok(Value::I64((q * v) as i64))
            }
            BuiltinOp::IsMultipleOf => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_multiple_of espera i64",
                    ));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_multiple_of espera i64",
                    ));
                };
                let out = if b == 0 {
                    a == 0
                } else if b == -1 {
                    true
                } else {
                    a % b == 0
                };
                Ok(Value::Bool(out))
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
            BuiltinOp::Ilog10 => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "ilog10 espera i64"));
                };
                if x <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("ilog10 requiere entero positivo > 0 (recibido {x})"),
                    ));
                }
                Ok(Value::I64((x as u64).ilog10() as i64))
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

    #[inline(never)]
    fn eval_builtin_tier24(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::Ilog2Ceil => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "ilog2_ceil espera i64"));
                };
                if x <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("ilog2_ceil requiere entero positivo > 0 (recibido {x})"),
                    ));
                }
                if x == 1 {
                    Ok(Value::I64(0))
                } else {
                    Ok(Value::I64(64 - ((x - 1).leading_zeros() as i64)))
                }
            }
            BuiltinOp::MidpointCeil => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "midpoint_ceil espera i64"));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "midpoint_ceil espera i64"));
                };
                Ok(Value::I64((a | b).wrapping_sub((a ^ b) >> 1)))
            }
            BuiltinOp::BitParity => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bit_parity espera i64"));
                };
                Ok(Value::I64((x.count_ones() & 1) as i64))
            }
            BuiltinOp::F64LerpInv => {
                let Value::F64(ab) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_lerp_inv espera f64"));
                };
                let Value::F64(bb) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_lerp_inv espera f64"));
                };
                let Value::F64(vb) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_lerp_inv espera f64"));
                };
                let a = f64::from_bits(ab);
                let b = f64::from_bits(bb);
                let v = f64::from_bits(vb);
                let res = if a == b { 0.0 } else { (v - a) / (b - a) };
                Ok(Value::F64(res.to_bits()))
            }
            BuiltinOp::F64Smoothstep => {
                let Value::F64(e0b) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_smoothstep espera f64",
                    ));
                };
                let Value::F64(e1b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_smoothstep espera f64",
                    ));
                };
                let Value::F64(xb) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_smoothstep espera f64",
                    ));
                };
                let e0 = f64::from_bits(e0b);
                let e1 = f64::from_bits(e1b);
                let x = f64::from_bits(xb);
                let res = if e0 == e1 {
                    if x >= e1 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                Ok(Value::F64(res.to_bits()))
            }
            BuiltinOp::F64IsNormal => {
                let Value::F64(xb) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_is_normal espera f64"));
                };
                Ok(Value::Bool(f64::from_bits(xb).is_normal()))
            }
            BuiltinOp::StrHamming => {
                let Value::String(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_hamming espera String",
                    ));
                };
                let Value::String(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_hamming espera String",
                    ));
                };
                if a.chars().count() != b.chars().count() {
                    Ok(Value::ResultI64(Err(
                        "str_hamming: longitudes distintas".to_string()
                    )))
                } else {
                    let dist = a.chars().zip(b.chars()).filter(|(ca, cb)| ca != cb).count() as i64;
                    Ok(Value::ResultI64(Ok(dist)))
                }
            }
            BuiltinOp::StrTruncateWords => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate_words espera String",
                    ));
                };
                let Value::I64(max_words) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate_words espera i64",
                    ));
                };
                if max_words <= 0 {
                    Ok(Value::String(String::new()))
                } else {
                    let out = s
                        .split_whitespace()
                        .take(max_words as usize)
                        .collect::<Vec<&str>>()
                        .join(" ");
                    Ok(Value::String(out))
                }
            }
            BuiltinOp::ListIsStrictlySortedI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_is_strictly_sorted_i64 espera List<i64>",
                    ));
                };
                Ok(Value::Bool(xs.windows(2).all(|w| w[0] < w[1])))
            }
            BuiltinOp::ListUniqueI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_unique_i64 espera List<i64>",
                    ));
                };
                let mut seen = HashSet::new();
                let mut out = Vec::new();
                for v in xs {
                    if seen.insert(v) {
                        out.push(v);
                    }
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::MapFilterValuesGtI64 => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values_gt_i64 espera Map<String, i64>",
                    ));
                };
                let Value::I64(threshold) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values_gt_i64 espera i64",
                    ));
                };
                let out = m
                    .into_iter()
                    .filter(|(_, v)| *v > threshold)
                    .collect::<BTreeMap<String, i64>>();
                Ok(Value::MapStringI64(out))
            }
            BuiltinOp::MapDiffKeysStr => {
                let Value::MapStringString(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_diff_keys_str espera Map<String, String>",
                    ));
                };
                let Value::MapStringString(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_diff_keys_str espera Map<String, String>",
                    ));
                };
                let out = a
                    .keys()
                    .filter(|k| !b.contains_key(*k))
                    .cloned()
                    .collect::<Vec<String>>();
                Ok(Value::ListString(out))
            }
            BuiltinOp::BytesXorRepeat => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_repeat espera Bytes",
                    ));
                };
                let Value::Bytes(key) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_repeat espera Bytes",
                    ));
                };
                if key.is_empty() {
                    Ok(Value::ResultBytes(Err(
                        "bytes_xor_repeat: clave vacia".to_string()
                    )))
                } else {
                    let out = data
                        .iter()
                        .enumerate()
                        .map(|(i, &byte)| byte ^ key[i % key.len()])
                        .collect::<Vec<u8>>();
                    Ok(Value::ResultBytes(Ok(out)))
                }
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_tier25(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::BitExtractSigned => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_extract_signed espera i64",
                    ));
                };
                let Value::I64(start) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_extract_signed espera i64 en start",
                    ));
                };
                let Value::I64(width) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_extract_signed espera i64 en width",
                    ));
                };
                if !(0..=63).contains(&start) || !(1..=64).contains(&width) || start + width > 64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bit_extract_signed rango invalido (start={start}, width={width})"),
                    ));
                }
                let shl = (64 - start - width) as u32;
                let shr = (64 - width) as u32;
                Ok(Value::I64((((x as u64) << shl) as i64) >> shr))
            }
            BuiltinOp::IsPow2OrZero => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_pow2_or_zero espera i64",
                    ));
                };
                Ok(Value::Bool(x >= 0 && (x & x.wrapping_sub(1)) == 0))
            }
            BuiltinOp::CheckedMulAdd => {
                let Value::I64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "checked_mul_add espera i64",
                    ));
                };
                let Value::I64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "checked_mul_add espera i64",
                    ));
                };
                let Value::I64(c) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "checked_mul_add espera i64",
                    ));
                };
                a.checked_mul(b)
                    .and_then(|p| p.checked_add(c))
                    .map(Value::I64)
                    .ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento i64 en checked_mul_add")
                    })
            }
            BuiltinOp::F64Hypot => {
                let Value::F64(xb) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_hypot espera f64"));
                };
                let Value::F64(yb) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_hypot espera f64"));
                };
                Ok(Value::F64(
                    f64::from_bits(xb).hypot(f64::from_bits(yb)).to_bits(),
                ))
            }
            BuiltinOp::F64Log1p => {
                let Value::F64(xb) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_log1p espera f64"));
                };
                Ok(Value::F64(f64::from_bits(xb).ln_1p().to_bits()))
            }
            BuiltinOp::F64Expm1 => {
                let Value::F64(xb) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_expm1 espera f64"));
                };
                Ok(Value::F64(f64::from_bits(xb).exp_m1().to_bits()))
            }
            BuiltinOp::StrIsAsciiAlnum => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii_alnum espera String",
                    ));
                };
                Ok(Value::Bool(
                    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()),
                ))
            }
            BuiltinOp::StrCollapseSpaces => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_collapse_spaces espera String",
                    ));
                };
                Ok(Value::String(
                    s.split_whitespace().collect::<Vec<&str>>().join(" "),
                ))
            }
            BuiltinOp::ListCountGtI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_count_gt_i64 espera List<i64>",
                    ));
                };
                let Value::I64(threshold) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_count_gt_i64 espera i64",
                    ));
                };
                let count = xs.iter().filter(|&&v| v > threshold).count() as i64;
                Ok(Value::I64(count))
            }
            BuiltinOp::ListZipSumI64 => {
                let Value::ListI64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_sum_i64 espera List<i64>",
                    ));
                };
                let Value::ListI64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_sum_i64 espera List<i64>",
                    ));
                };
                let n = a.len().min(b.len());
                let mut out = Vec::with_capacity(n);
                for (&x, &y) in a.iter().zip(b.iter()) {
                    let sum = x.checked_add(y).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento i64 en list_zip_sum_i64")
                    })?;
                    out.push(sum);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::MapIntersectKeysStr => {
                let Value::MapStringString(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_intersect_keys_str espera Map<String, String>",
                    ));
                };
                let Value::MapStringString(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_intersect_keys_str espera Map<String, String>",
                    ));
                };
                let out = a
                    .keys()
                    .filter(|k| b.contains_key(*k))
                    .cloned()
                    .collect::<Vec<String>>();
                Ok(Value::ListString(out))
            }
            BuiltinOp::BytesRleEncode => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_rle_encode espera Bytes",
                    ));
                };
                let mut out = Vec::new();
                let mut i = 0usize;
                while i < data.len() {
                    let b = data[i];
                    let mut count = 1u8;
                    while i + (count as usize) < data.len()
                        && data[i + (count as usize)] == b
                        && count < 255
                    {
                        count += 1;
                    }
                    out.push(count);
                    out.push(b);
                    i += count as usize;
                }
                Ok(Value::Bytes(out))
            }
            BuiltinOp::BytesRleDecode => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_rle_decode espera Bytes",
                    ));
                };
                if data.len() % 2 != 0 {
                    return Ok(Value::ResultBytes(Err(
                        "bytes_rle_decode: longitud impar".to_string()
                    )));
                }
                let mut out = Vec::new();
                let mut total = 0usize;
                for &[count, byte] in data.as_chunks::<2>().0.iter() {
                    if count == 0 {
                        return Ok(Value::ResultBytes(Err(
                            "bytes_rle_decode: conteo cero".to_string()
                        )));
                    }
                    total = total.saturating_add(count as usize);
                    if total > 16_777_216 {
                        return Ok(Value::ResultBytes(Err(
                            "bytes_rle_decode: tamano maximo excedido".to_string(),
                        )));
                    }
                    out.resize(total, byte);
                }
                Ok(Value::ResultBytes(Ok(out)))
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_tier26(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::AlignUpPow2 => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "align_up_pow2 espera i64"));
                };
                let Value::I64(align) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "align_up_pow2 espera i64 en align",
                    ));
                };
                if x < 0 || align <= 0 || (align & (align - 1)) != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "align_up_pow2 requiere x >= 0 y align potencia de dos positiva",
                    ));
                }
                let mask = align - 1;
                let sum = x.checked_add(mask).ok_or_else(|| {
                    Diagnostic::error("NX300", span, "desbordamiento i64 en align_up_pow2")
                })?;
                Ok(Value::I64(sum & !mask))
            }
            BuiltinOp::AlignDownPow2 => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "align_down_pow2 espera i64",
                    ));
                };
                let Value::I64(align) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "align_down_pow2 espera i64 en align",
                    ));
                };
                if x < 0 || align <= 0 || (align & (align - 1)) != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "align_down_pow2 requiere x >= 0 y align potencia de dos positiva",
                    ));
                }
                Ok(Value::I64(x & !(align - 1)))
            }
            BuiltinOp::IsAlignedPow2 => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_aligned_pow2 espera i64",
                    ));
                };
                let Value::I64(align) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_aligned_pow2 espera i64 en align",
                    ));
                };
                if align <= 0 || (align & (align - 1)) != 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_aligned_pow2 requiere align potencia de dos positiva",
                    ));
                }
                Ok(Value::Bool((x & (align - 1)) == 0))
            }
            BuiltinOp::F64Fma => {
                let Value::F64(ab) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_fma espera f64"));
                };
                let Value::F64(bb) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_fma espera f64"));
                };
                let Value::F64(cb) = self.eval_expr(&args[2], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_fma espera f64"));
                };
                Ok(Value::F64(
                    f64::from_bits(ab)
                        .mul_add(f64::from_bits(bb), f64::from_bits(cb))
                        .to_bits(),
                ))
            }
            BuiltinOp::F64DivEuclid => {
                let Value::F64(ab) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_div_euclid espera f64",
                    ));
                };
                let Value::F64(bb) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_div_euclid espera f64",
                    ));
                };
                Ok(Value::F64(
                    f64::from_bits(ab).div_euclid(f64::from_bits(bb)).to_bits(),
                ))
            }
            BuiltinOp::F64Midpoint => {
                let Value::F64(ab) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_midpoint espera f64"));
                };
                let Value::F64(bb) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_midpoint espera f64"));
                };
                Ok(Value::F64(
                    f64::from_bits(ab).midpoint(f64::from_bits(bb)).to_bits(),
                ))
            }
            BuiltinOp::StrCountWords => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_count_words espera String",
                    ));
                };
                Ok(Value::I64(s.split_whitespace().count() as i64))
            }
            BuiltinOp::StrReverseWords => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_reverse_words espera String",
                    ));
                };
                Ok(Value::String(
                    s.split_whitespace().rev().collect::<Vec<&str>>().join(" "),
                ))
            }
            BuiltinOp::StrIsAsciiHex => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii_hex espera String",
                    ));
                };
                Ok(Value::Bool(
                    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()),
                ))
            }
            BuiltinOp::ListAllUniqueI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_all_unique_i64 espera List<i64>",
                    ));
                };
                let mut seen = HashSet::with_capacity(xs.len());
                Ok(Value::Bool(xs.iter().all(|&v| seen.insert(v))))
            }
            BuiltinOp::ListDeltasI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_deltas_i64 espera List<i64>",
                    ));
                };
                let mut out = Vec::with_capacity(xs.len().saturating_sub(1));
                for w in xs.windows(2) {
                    let d = w[1].checked_sub(w[0]).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento i64 en list_deltas_i64")
                    })?;
                    out.push(d);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::MapCountValuesGtI64 => {
                let Value::MapStringI64(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_gt_i64 espera Map<String, i64>",
                    ));
                };
                let Value::I64(threshold) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_gt_i64 espera i64",
                    ));
                };
                let count = m.values().filter(|&&v| v > threshold).count() as i64;
                Ok(Value::I64(count))
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_tier27(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        match op {
            BuiltinOp::BitClearLsb => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bit_clear_lsb espera i64"));
                };
                Ok(Value::I64(x & x.wrapping_sub(1)))
            }
            BuiltinOp::BitIsolateLsb => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_isolate_lsb espera i64",
                    ));
                };
                Ok(Value::I64(x.isolate_lowest_one()))
            }
            BuiltinOp::BitTrailingMask => {
                let Value::I64(x) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_trailing_mask espera i64",
                    ));
                };
                Ok(Value::I64(x ^ x.wrapping_sub(1)))
            }
            BuiltinOp::F64ToBitsI64 => {
                let Value::F64(bits) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_to_bits_i64 espera f64",
                    ));
                };
                Ok(Value::I64(bits as i64))
            }
            BuiltinOp::F64FromBitsI64 => {
                let Value::I64(bits) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_from_bits_i64 espera i64",
                    ));
                };
                Ok(Value::F64(f64::from_bits(bits as u64).to_bits()))
            }
            BuiltinOp::F64Signbit => {
                let Value::F64(bits) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error("NX300", span, "f64_signbit espera f64"));
                };
                Ok(Value::Bool(f64::from_bits(bits).is_sign_negative()))
            }
            BuiltinOp::StrIsAsciiBinary => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii_binary espera String",
                    ));
                };
                Ok(Value::Bool(
                    !s.is_empty() && s.bytes().all(|b| b == b'0' || b == b'1'),
                ))
            }
            BuiltinOp::StrDedupChars => {
                let Value::String(s) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_dedup_chars espera String",
                    ));
                };
                let mut out = String::with_capacity(s.len());
                let mut prev: Option<char> = None;
                for ch in s.chars() {
                    if prev != Some(ch) {
                        out.push(ch);
                        prev = Some(ch);
                    }
                }
                Ok(Value::String(out))
            }
            BuiltinOp::ListSlidingSumI64 => {
                let Value::ListI64(xs) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sliding_sum_i64 espera List<i64>",
                    ));
                };
                let Value::I64(window) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sliding_sum_i64 espera i64 en ventana",
                    ));
                };
                if window <= 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sliding_sum_i64 requiere ventana > 0",
                    ));
                }
                let w = window as usize;
                if xs.len() < w {
                    return Ok(Value::ListI64(Vec::new()));
                }
                let mut out = Vec::with_capacity(xs.len() - w + 1);
                for slice in xs.windows(w) {
                    let mut acc: i64 = 0;
                    for &v in slice {
                        acc = acc.checked_add(v).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                span,
                                "desbordamiento i64 en list_sliding_sum_i64",
                            )
                        })?;
                    }
                    out.push(acc);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::ListZipDiffI64 => {
                let Value::ListI64(a) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_diff_i64 espera List<i64>",
                    ));
                };
                let Value::ListI64(b) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_diff_i64 espera List<i64>",
                    ));
                };
                let mut out = Vec::with_capacity(a.len().min(b.len()));
                for (&x, &y) in a.iter().zip(b.iter()) {
                    let d = x.checked_sub(y).ok_or_else(|| {
                        Diagnostic::error("NX300", span, "desbordamiento i64 en list_zip_diff_i64")
                    })?;
                    out.push(d);
                }
                Ok(Value::ListI64(out))
            }
            BuiltinOp::MapHasAllKeysStr => {
                let Value::MapStringString(m) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_has_all_keys_str espera Map<String, String>",
                    ));
                };
                let Value::ListString(keys) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_has_all_keys_str espera List<String>",
                    ));
                };
                Ok(Value::Bool(keys.iter().all(|k| m.contains_key(k))))
            }
            BuiltinOp::BytesIndexOf => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_index_of espera Bytes",
                    ));
                };
                let Value::Bytes(needle) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_index_of espera Bytes en needle",
                    ));
                };
                if needle.is_empty() {
                    return Ok(Value::I64(0));
                }
                let found = data
                    .windows(needle.len())
                    .position(|w| w == needle.as_slice())
                    .map_or(-1_i64, |idx| idx as i64);
                Ok(Value::I64(found))
            }
            BuiltinOp::BytesCrc16Ccitt => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_crc16_ccitt espera Bytes",
                    ));
                };
                let mut crc: u16 = 0xFFFF;
                for &b in &data {
                    crc ^= u16::from(b) << 8;
                    for _ in 0..8 {
                        crc = if (crc & 0x8000) != 0 {
                            (crc << 1) ^ 0x1021
                        } else {
                            crc << 1
                        };
                    }
                }
                Ok(Value::I64(i64::from(crc)))
            }
            _ => unreachable!(),
        }
    }

    #[inline(never)]
    fn eval_builtin_tier28(
        &mut self,
        op: BuiltinOp,
        args: &[HirExpr],
        span: Span,
        env: &mut HashMap<SymbolId, Value>,
    ) -> Result<Value, Diagnostic> {
        let value_to_i128 = |v: &Value| -> Option<i128> {
            match v {
                Value::I8(x) => Some(i128::from(*x)),
                Value::I16(x) => Some(i128::from(*x)),
                Value::I32(x) => Some(i128::from(*x)),
                Value::I64(x) => Some(i128::from(*x)),
                Value::U8(x) => Some(i128::from(*x)),
                Value::U16(x) => Some(i128::from(*x)),
                Value::U32(x) => Some(i128::from(*x)),
                Value::U64(x) => Some(i128::from(*x)),
                _ => None,
            }
        };
        match op {
            BuiltinOp::ToU8 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_u8 espera entero"));
                };
                u8::try_from(n).map(Value::U8).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_u8 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToU16 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_u16 espera entero"));
                };
                u16::try_from(n).map(Value::U16).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_u16 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToU32 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_u32 espera entero"));
                };
                u32::try_from(n).map(Value::U32).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_u32 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToU64 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_u64 espera entero"));
                };
                u64::try_from(n).map(Value::U64).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_u64 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToI8 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_i8 espera entero"));
                };
                i8::try_from(n).map(Value::I8).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_i8 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToI16 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_i16 espera entero"));
                };
                i16::try_from(n).map(Value::I16).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_i16 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToI32 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_i32 espera entero"));
                };
                i32::try_from(n).map(Value::I32).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_i32 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToI64 => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "to_i64 espera entero"));
                };
                i64::try_from(n).map(Value::I64).map_err(|_| {
                    Diagnostic::error("NX300", span, format!("to_i64 fuera de rango: {n}"))
                })
            }
            BuiltinOp::ToF32 => {
                let v = self.eval_expr(&args[0], env)?;
                let f = match v {
                    Value::I8(x) => f32::from(x),
                    Value::I16(x) => f32::from(x),
                    Value::I32(x) => x as f32,
                    Value::I64(x) => x as f32,
                    Value::U8(x) => f32::from(x),
                    Value::U16(x) => f32::from(x),
                    Value::U32(x) => x as f32,
                    Value::U64(x) => x as f32,
                    Value::F32(b) => f32::from_bits(b),
                    Value::F64(b) => f64::from_bits(b) as f32,
                    _ => {
                        return Err(Diagnostic::error("NX300", span, "to_f32 espera número"));
                    }
                };
                Ok(Value::F32(f.to_bits()))
            }
            BuiltinOp::ToF64 => {
                let v = self.eval_expr(&args[0], env)?;
                let f = match v {
                    Value::I8(x) => f64::from(x),
                    Value::I16(x) => f64::from(x),
                    Value::I32(x) => f64::from(x),
                    Value::I64(x) => x as f64,
                    Value::U8(x) => f64::from(x),
                    Value::U16(x) => f64::from(x),
                    Value::U32(x) => f64::from(x),
                    Value::U64(x) => x as f64,
                    Value::F32(b) => f64::from(f32::from_bits(b)),
                    Value::F64(b) => f64::from_bits(b),
                    _ => {
                        return Err(Diagnostic::error("NX300", span, "to_f64 espera número"));
                    }
                };
                Ok(Value::F64(f.to_bits()))
            }
            BuiltinOp::AsU8Wrap => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error("NX300", span, "as_u8_wrap espera entero"));
                };
                Ok(Value::U8(n as u8))
            }
            BuiltinOp::AsU16Wrap => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "as_u16_wrap espera entero",
                    ));
                };
                Ok(Value::U16(n as u16))
            }
            BuiltinOp::AsU32Wrap => {
                let v = self.eval_expr(&args[0], env)?;
                let Some(n) = value_to_i128(&v) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "as_u32_wrap espera entero",
                    ));
                };
                Ok(Value::U32(n as u32))
            }
            BuiltinOp::AsU64Bits => match self.eval_expr(&args[0], env)? {
                Value::I64(x) => Ok(Value::U64(x as u64)),
                Value::U64(x) => Ok(Value::U64(x)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    span,
                    "as_u64_bits espera i64 o u64",
                )),
            },
            BuiltinOp::AsI64Bits => match self.eval_expr(&args[0], env)? {
                Value::U64(x) => Ok(Value::I64(x as i64)),
                Value::I64(x) => Ok(Value::I64(x)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    span,
                    "as_i64_bits espera u64 o i64",
                )),
            },
            BuiltinOp::BytesGetU8 => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_get_u8 espera Bytes",
                    ));
                };
                let Value::I64(idx) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_get_u8 espera i64"));
                };
                if idx < 0 || (idx as usize) >= data.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_get_u8 índice fuera de rango: {idx} (len={})",
                            data.len()
                        ),
                    ));
                }
                Ok(Value::U8(data[idx as usize]))
            }
            BuiltinOp::BytesPushU8 => {
                let Value::Bytes(mut data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_push_u8 espera Bytes",
                    ));
                };
                let Value::U8(byte) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error("NX300", span, "bytes_push_u8 espera u8"));
                };
                data.push(byte);
                Ok(Value::Bytes(data))
            }
            BuiltinOp::BytesReadU16Be => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_read_u16_be espera Bytes",
                    ));
                };
                let Value::I64(offset) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_read_u16_be espera i64",
                    ));
                };
                let Some(start) = usize::try_from(offset).ok() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_read_u16_be offset negativo: {offset}"),
                    ));
                };
                let Some(end) = start.checked_add(2) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_read_u16_be fuera de rango: offset={offset} (len={})",
                            data.len()
                        ),
                    ));
                };
                let Some(slice) = data.get(start..end) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_read_u16_be fuera de rango: offset={offset} (len={})",
                            data.len()
                        ),
                    ));
                };
                Ok(Value::U16(u16::from_be_bytes([slice[0], slice[1]])))
            }
            BuiltinOp::BytesReadU32Be => {
                let Value::Bytes(data) = self.eval_expr(&args[0], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_read_u32_be espera Bytes",
                    ));
                };
                let Value::I64(offset) = self.eval_expr(&args[1], env)? else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_read_u32_be espera i64",
                    ));
                };
                let Some(start) = usize::try_from(offset).ok() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("bytes_read_u32_be offset negativo: {offset}"),
                    ));
                };
                let Some(end) = start.checked_add(4) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_read_u32_be fuera de rango: offset={offset} (len={})",
                            data.len()
                        ),
                    ));
                };
                let Some(slice) = data.get(start..end) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_read_u32_be fuera de rango: offset={offset} (len={})",
                            data.len()
                        ),
                    ));
                };
                Ok(Value::U32(u32::from_be_bytes([
                    slice[0], slice[1], slice[2], slice[3],
                ])))
            }
            _ => unreachable!(),
        }
    }
}

fn nex_json_unescape(s: &str) -> Result<String, String> {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'"' || bytes[bytes.len() - 1] != b'"' {
        return Err(format!("json: se esperaba string, recibido '{s}'"));
    }
    let inner = &s[1..s.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('b') => out.push('\u{0008}'),
            Some('f') => out.push('\u{000C}'),
            Some('u') => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    match chars.next() {
                        Some(h) if h.is_ascii_hexdigit() => hex.push(h),
                        _ => return Err("json: escape \\uXXXX inválido".to_string()),
                    }
                }
                let code = u32::from_str_radix(&hex, 16)
                    .map_err(|_| "json: escape \\uXXXX inválido".to_string())?;
                let ch = char::from_u32(code)
                    .ok_or_else(|| "json: código Unicode inválido".to_string())?;
                out.push(ch);
            }
            _ => return Err("json: secuencia de escape inválida".to_string()),
        }
    }
    Ok(out)
}

fn nex_json_skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

fn nex_json_scan_string(b: &[u8], start: usize) -> Result<usize, String> {
    if start >= b.len() || b[start] != b'"' {
        return Err("json: se esperaba '\"'".to_string());
    }
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => {
                i += 2;
            }
            b'"' => return Ok(i + 1),
            _ => i += 1,
        }
    }
    Err("json: string sin cerrar".to_string())
}

fn nex_json_scan_value(b: &[u8], start: usize) -> Result<usize, String> {
    if start >= b.len() {
        return Err("json: valor inesperado al final".to_string());
    }
    match b[start] {
        b'"' => nex_json_scan_string(b, start),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = start;
            while i < b.len() {
                match b[i] {
                    b'"' => {
                        i = nex_json_scan_string(b, i)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            return Ok(i + 1);
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            Err("json: objeto o arreglo sin cerrar".to_string())
        }
        _ => {
            let mut i = start;
            while i < b.len() && !matches!(b[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
            {
                i += 1;
            }
            if i == start {
                Err("json: valor vacío".to_string())
            } else {
                Ok(i)
            }
        }
    }
}

fn nex_json_find_field<'a>(raw: &'a str, key: &str) -> Result<&'a str, String> {
    let trimmed = raw.trim();
    let b = trimmed.as_bytes();
    if b.len() < 2 || b[0] != b'{' || b[b.len() - 1] != b'}' {
        return Err("json: se esperaba objeto '{...}'".to_string());
    }
    let mut i = 1usize;
    loop {
        i = nex_json_skip_ws(b, i);
        if i >= b.len() || b[i] == b'}' {
            break;
        }
        let k_end = nex_json_scan_string(b, i)?;
        let k_str = nex_json_unescape(&trimmed[i..k_end])?;
        i = nex_json_skip_ws(b, k_end);
        if i >= b.len() || b[i] != b':' {
            return Err("json: se esperaba ':' tras clave".to_string());
        }
        i = nex_json_skip_ws(b, i + 1);
        let v_end = nex_json_scan_value(b, i)?;
        if k_str == key {
            return Ok(trimmed[i..v_end].trim());
        }
        i = nex_json_skip_ws(b, v_end);
        if i < b.len() && b[i] == b',' {
            i += 1;
            continue;
        }
        if i < b.len() && b[i] == b'}' {
            break;
        }
        return Err("json: se esperaba ',' o '}'".to_string());
    }
    Err(format!("json: clave no encontrada '{key}'"))
}

fn nex_json_get_raw(raw: &str, key: &str) -> Result<String, String> {
    nex_json_find_field(raw, key).map(ToString::to_string)
}

fn nex_json_get_str(raw: &str, key: &str) -> Result<String, String> {
    let val = nex_json_find_field(raw, key)?;
    nex_json_unescape(val)
}

fn nex_json_get_i64(raw: &str, key: &str) -> Result<i64, String> {
    let val = nex_json_find_field(raw, key)?;
    val.parse::<i64>()
        .map_err(|_| format!("json: entero i64 inválido para '{key}': '{val}'"))
}

fn nex_json_get_f64(raw: &str, key: &str) -> Result<f64, String> {
    let val = nex_json_find_field(raw, key)?;
    let parsed = val
        .parse::<f64>()
        .map_err(|_| format!("json: número f64 inválido para '{key}': '{val}'"))?;
    if !parsed.is_finite() {
        return Err(format!("json: número no finito para '{key}'"));
    }
    Ok(parsed)
}

fn nex_json_get_bool(raw: &str, key: &str) -> Result<bool, String> {
    let val = nex_json_find_field(raw, key)?;
    match val {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("json: booleano inválido para '{key}': '{val}'")),
    }
}
