use super::*;

impl<'a> SemaCtx<'a> {
    #[inline(never)]
    pub(super) fn analyze_builtin_call(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "abs"
            | "abs_f64"
            | "sqrt"
            | "floor"
            | "ceil"
            | "trunc"
            | "round"
            | "copysign_f64"
            | "is_nan_f64"
            | "is_finite_f64"
            | "pow_f64"
            | "sin_f64"
            | "cos_f64"
            | "ln_f64"
            | "exp_f64"
            | "log10_f64"
            | "atan2_f64"
            | "hypot_f64"
            | "f64_min"
            | "f64_max"
            | "f64_clamp"
            | "lerp_f64"
            | "f64_signum"
            | "f64_rem_euclid"
            | "f64_fract"
            | "f64_to_radians"
            | "f64_to_degrees"
            | "f64_cbrt"
            | "f64_log2"
            | "f64_exp2"
            | "f64_tan"
            | "f64_asin"
            | "f64_acos"
            | "f64_sinh"
            | "f64_cosh"
            | "f64_tanh"
            | "f64_asinh"
            | "f64_acosh"
            | "f64_atanh"
            | "f64_exp_m1"
            | "f64_ln_1p"
            | "f64_atan"
            | "f64_mul_add"
            | "f64_is_sign_positive"
            | "f64_is_sign_negative"
            | "f64_is_infinite"
            | "f64_is_subnormal"
            | "f64_classify_str"
            | "f64_recip"
            | "f64_next_up"
            | "f64_next_down"
            | "f64_lerp_inv"
            | "f64_smoothstep"
            | "f64_is_normal"
            | "f64_hypot"
            | "f64_log1p"
            | "f64_expm1"
            | "f64_fma"
            | "f64_div_euclid"
            | "f64_midpoint"
            | "i64_to_f64"
            | "f64_to_i64"
            | "f64_to_i64_checked"
            | "min"
            | "max"
            | "clamp" => self.analyze_builtin_call_math(callee, args, span),
            "contains"
            | "trim"
            | "to_upper"
            | "to_lower"
            | "split"
            | "join"
            | "replace"
            | "append"
            | "list_slice"
            | "list_concat"
            | "list_take"
            | "list_drop"
            | "list_first"
            | "list_last"
            | "list_contains"
            | "str_lines"
            | "str_chars"
            | "str_split_whitespace"
            | "str_replace_first"
            | "list_dedup"
            | "list_sum_i64"
            | "list_sum_f64"
            | "list_min_i64"
            | "list_max_i64"
            | "str_trim_start"
            | "str_trim_end"
            | "str_count"
            | "map_contains_key" => self.analyze_builtin_call_collections(callee, args, span),
            "str_strip_prefix"
            | "str_strip_suffix"
            | "str_is_ascii"
            | "str_is_empty"
            | "str_trim_matches"
            | "str_reverse"
            | "str_split_once"
            | "str_rsplit_once"
            | "str_lines_count"
            | "str_capitalize"
            | "str_truncate"
            | "str_ensure_prefix"
            | "str_ensure_suffix"
            | "str_between"
            | "str_rsplit_n"
            | "str_remove_matches"
            | "str_common_prefix"
            | "str_wrap_words"
            | "str_common_suffix"
            | "str_escape_json"
            | "str_indent_lines"
            | "str_dedent_lines"
            | "str_strip_ansi"
            | "str_pad_center"
            | "str_slugify"
            | "str_levenshtein"
            | "str_camel_to_snake"
            | "str_snake_to_camel"
            | "str_is_numeric"
            | "str_hamming"
            | "str_truncate_words"
            | "str_is_ascii_alnum"
            | "str_collapse_spaces"
            | "str_count_words"
            | "str_reverse_words"
            | "str_is_ascii_hex"
            | "sort"
            | "reverse"
            | "starts_with"
            | "ends_with"
            | "parse_i64"
            | "parse_f64"
            | "parse_bool"
            | "parse_i64_radix"
            | "i64_to_hex"
            | "i64_to_bin"
            | "chars_len"
            | "str_slice"
            | "str_index_of"
            | "str_repeat"
            | "str_pad_left"
            | "str_pad_right" => self.analyze_builtin_call_str_ext(callee, args, span),
            "list_min_f64"
            | "list_max_f64"
            | "list_count"
            | "list_sort_desc"
            | "list_zip_str"
            | "list_unique_count"
            | "list_chunk"
            | "list_window_sum"
            | "list_enumerate"
            | "list_partition_count"
            | "list_flatten_str"
            | "list_interleave"
            | "list_prefix_sum_i64"
            | "list_join_i64"
            | "list_running_max_i64"
            | "list_dedup_adjacent_str"
            | "list_running_min_i64"
            | "list_frequencies_str"
            | "list_argmax_i64"
            | "list_argmin_i64"
            | "list_median_i64"
            | "list_window_max_i64"
            | "list_window_min_i64"
            | "list_percentile_i64"
            | "list_rotate_left_i64"
            | "list_dot_i64"
            | "list_rotate_right_i64"
            | "list_gcd_i64"
            | "list_lcm_i64"
            | "list_is_sorted_i64"
            | "list_is_strictly_sorted_i64"
            | "list_unique_i64"
            | "list_count_gt_i64"
            | "list_zip_sum_i64"
            | "list_all_unique_i64"
            | "list_deltas_i64"
            | "list_index_of"
            | "list_range" => self.analyze_builtin_call_list_ext(callee, args, span),
            "map_get_or"
            | "map_merge"
            | "map_is_empty"
            | "map_filter_values"
            | "map_invert_str"
            | "map_entries"
            | "map_from_pairs"
            | "map_filter_keys_prefix"
            | "map_count_values_ge"
            | "map_update_add_i64"
            | "map_sum_values_i64"
            | "map_keys_sorted_by_val_i64"
            | "map_filter_min_i64"
            | "map_filter_max_i64"
            | "map_filter_keys_suffix"
            | "map_pick_keys_str"
            | "map_omit_keys_str"
            | "map_merge_sum_i64"
            | "map_rename_key_str"
            | "map_filter_values_gt_i64"
            | "map_diff_keys_str"
            | "map_intersect_keys_str"
            | "map_count_values_gt_i64"
            | "map_keys"
            | "map_values"
            | "map_remove" => self.analyze_builtin_call_map_ext(callee, args, span),
            "list_map" | "list_filter" | "list_any" | "list_all" | "list_find" | "is_some"
            | "is_none" | "is_ok" | "is_err" | "unwrap_or" | "list_fold" => {
                self.analyze_builtin_call_hof_and_opt(callee, args, span)
            }
            "input_value" | "clear_input" | "channel" | "channel_str" | "chan_send"
            | "chan_try_send" | "chan_select_recv" | "chan_recv" | "chan_try_recv" | "chan_len"
            | "chan_is_closed" | "cancel_token" | "cancel_child" | "cancel" | "is_cancelled"
            | "chan_close" => self.analyze_builtin_call_runtime_and_bits(callee, args, span),
            "bytes_new"
            | "bytes_from_str"
            | "bytes_to_str"
            | "bytes_to_hex"
            | "bytes_starts_with"
            | "bytes_ends_with"
            | "bytes_eq"
            | "bytes_repeat"
            | "bytes_find"
            | "bytes_from_hex"
            | "bytes_reverse"
            | "bytes_pad_left"
            | "bytes_count_byte"
            | "bytes_slice_eq"
            | "bytes_chunks_hex"
            | "bytes_starts_with_hex"
            | "bytes_hamming_distance"
            | "bytes_ends_with_hex"
            | "bytes_xor_hex"
            | "bytes_trim_zero_prefix"
            | "bytes_crc32"
            | "bytes_trim_zero_suffix"
            | "bytes_adler32"
            | "bytes_is_utf8"
            | "bytes_fnv1a_64"
            | "bytes_fnv1a64"
            | "bytes_to_base64"
            | "bytes_from_base64" => self.analyze_builtin_call_bytes_and_bits(callee, args, span),
            "async_yield" | "async_join2" | "async_http_get" | "async_tcp_roundtrip" => {
                self.analyze_builtin_call_async(callee, args, span)
            }
            "read_file" | "write_file" | "read_stdin" | "args" | "clock_now" => {
                self.analyze_builtin_call_host_io(callee, args, span)
            }
            "json_get_str" | "json_get_i64" | "json_get_f64" | "json_get_bool" | "json_get_raw" => {
                self.analyze_builtin_call_json(callee, args, span)
            }
            "vec4f32_splat" | "vec4f32_new" | "vec4f32_add" | "vec4f32_sub" | "vec4f32_mul"
            | "vec4f32_div" | "vec4f32_min" | "vec4f32_max" | "vec4f32_dot" | "vec4f32_sum"
            | "vec4f32_lane" | "vec4i64_splat" | "vec4i64_new" | "vec4i64_add" | "vec4i64_sub"
            | "vec4i64_mul" | "vec4i64_dot" | "vec4i64_sum" | "vec4i64_lane" | "vec8u8_splat"
            | "vec8u8_from_i64" | "vec8u8_add_sat" | "vec8u8_sub_sat" | "vec8u8_xor"
            | "vec8u8_sum" | "vec8u8_lane" => self.analyze_builtin_call_simd(callee, args, span),
            _ => self.analyze_builtin_call_recent_tiers(callee, args, span),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_host_io(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        let (op, arity, ty, effect) = match callee {
            "read_file" => (BuiltinOp::ReadFile, 1, TypeId::ResultString, Effect::Fs),
            "write_file" => (BuiltinOp::WriteFile, 2, TypeId::ResultI64, Effect::Fs),
            "read_stdin" => (BuiltinOp::ReadStdin, 0, TypeId::ResultString, Effect::Io),
            "clock_now" => (BuiltinOp::ClockNow, 0, TypeId::I64, Effect::Clock),
            _ => (BuiltinOp::Args, 0, TypeId::ListString, Effect::Io),
        };
        if self.in_app_handler || self.in_app_view {
            return Err(Diagnostic::error(
                "NX500",
                span,
                format!("{callee} no está disponible dentro de 'app'"),
            ));
        }
        if !self.has_capability(effect) {
            let eff_name = effect.as_str();
            let mut diag = Diagnostic::error(
                "NX500",
                span,
                format!(
                    "{callee} requiere capacidad '{eff_name}' autorizada en manifest.json (deny-by-default)"
                ),
            )
            .with_help(format!(
                "declara 'capability {eff_name};' y autorízala en manifest.json (o usa mocks en bloques test)"
            ))
            .with_patch(nex_syntax::DiagnosticPatch {
                file: None,
                start: 0,
                end: 0,
                replacement: format!("capability {eff_name};\n"),
                description: format!("Declarar capability {eff_name}"),
            });
            if effect == Effect::Fs {
                diag = diag.with_suggested_command("nexary check <file> --allow-fs --json");
            }
            return Err(diag);
        }
        if args.len() != arity {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "{callee} espera {arity} argumento(s), se recibieron {}",
                    args.len()
                ),
            ));
        }
        let mut hir_args = Vec::with_capacity(arity);
        for a in args {
            let ha = self.analyze_expr(a)?;
            if ha.ty != TypeId::String {
                return Err(Diagnostic::error(
                    "NX300",
                    a.span,
                    format!(
                        "{callee} requiere String (recibido '{}')",
                        ha.ty.display_name()
                    ),
                ));
            }
            hir_args.push(ha);
        }
        self.record_effect(effect);
        Ok((HirExprKind::Builtin { op, args: hir_args }, ty))
    }

    #[inline(never)]
    fn analyze_builtin_call_json(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        if args.len() != 2 {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("{callee} espera 2 argumentos (json: String, key: String)"),
            ));
        }
        let h_json = self.analyze_expr(&args[0])?;
        let h_key = self.analyze_expr(&args[1])?;
        if h_json.ty != TypeId::String || h_key.ty != TypeId::String {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("{callee} requiere argumentos (String, String)"),
            ));
        }
        let (op, ret_ty) = match callee {
            "json_get_str" => (BuiltinOp::JsonGetStr, TypeId::ResultString),
            "json_get_i64" => (BuiltinOp::JsonGetI64, TypeId::ResultI64),
            "json_get_f64" => (BuiltinOp::JsonGetF64, TypeId::ResultF64),
            "json_get_bool" => (BuiltinOp::JsonGetBool, TypeId::ResultBool),
            _ => (BuiltinOp::JsonGetRaw, TypeId::ResultString),
        };
        Ok((
            HirExprKind::Builtin {
                op,
                args: vec![h_json, h_key],
            },
            ret_ty,
        ))
    }

    #[inline(never)]
    fn analyze_builtin_call_simd(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        let (op, expected_args, ret_ty): (BuiltinOp, &[TypeId], TypeId) = match callee {
            "vec4f32_splat" => (BuiltinOp::Vec4f32Splat, &[TypeId::F32], TypeId::Vec4f32),
            "vec4f32_new" => (
                BuiltinOp::Vec4f32New,
                &[TypeId::F32, TypeId::F32, TypeId::F32, TypeId::F32],
                TypeId::Vec4f32,
            ),
            "vec4f32_add" => (
                BuiltinOp::Vec4f32Add,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::Vec4f32,
            ),
            "vec4f32_sub" => (
                BuiltinOp::Vec4f32Sub,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::Vec4f32,
            ),
            "vec4f32_mul" => (
                BuiltinOp::Vec4f32Mul,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::Vec4f32,
            ),
            "vec4f32_div" => (
                BuiltinOp::Vec4f32Div,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::Vec4f32,
            ),
            "vec4f32_min" => (
                BuiltinOp::Vec4f32Min,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::Vec4f32,
            ),
            "vec4f32_max" => (
                BuiltinOp::Vec4f32Max,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::Vec4f32,
            ),
            "vec4f32_dot" => (
                BuiltinOp::Vec4f32Dot,
                &[TypeId::Vec4f32, TypeId::Vec4f32],
                TypeId::F32,
            ),
            "vec4f32_sum" => (BuiltinOp::Vec4f32Sum, &[TypeId::Vec4f32], TypeId::F32),
            "vec4f32_lane" => (
                BuiltinOp::Vec4f32Lane,
                &[TypeId::Vec4f32, TypeId::I64],
                TypeId::F32,
            ),
            "vec4i64_splat" => (BuiltinOp::Vec4i64Splat, &[TypeId::I64], TypeId::Vec4i64),
            "vec4i64_new" => (
                BuiltinOp::Vec4i64New,
                &[TypeId::I64, TypeId::I64, TypeId::I64, TypeId::I64],
                TypeId::Vec4i64,
            ),
            "vec4i64_add" => (
                BuiltinOp::Vec4i64Add,
                &[TypeId::Vec4i64, TypeId::Vec4i64],
                TypeId::Vec4i64,
            ),
            "vec4i64_sub" => (
                BuiltinOp::Vec4i64Sub,
                &[TypeId::Vec4i64, TypeId::Vec4i64],
                TypeId::Vec4i64,
            ),
            "vec4i64_mul" => (
                BuiltinOp::Vec4i64Mul,
                &[TypeId::Vec4i64, TypeId::Vec4i64],
                TypeId::Vec4i64,
            ),
            "vec4i64_dot" => (
                BuiltinOp::Vec4i64Dot,
                &[TypeId::Vec4i64, TypeId::Vec4i64],
                TypeId::I64,
            ),
            "vec4i64_sum" => (BuiltinOp::Vec4i64Sum, &[TypeId::Vec4i64], TypeId::I64),
            "vec4i64_lane" => (
                BuiltinOp::Vec4i64Lane,
                &[TypeId::Vec4i64, TypeId::I64],
                TypeId::I64,
            ),
            "vec8u8_splat" => (BuiltinOp::Vec8u8Splat, &[TypeId::U8], TypeId::Vec8u8),
            "vec8u8_from_i64" => (BuiltinOp::Vec8u8FromI64, &[TypeId::I64], TypeId::Vec8u8),
            "vec8u8_add_sat" => (
                BuiltinOp::Vec8u8AddSat,
                &[TypeId::Vec8u8, TypeId::Vec8u8],
                TypeId::Vec8u8,
            ),
            "vec8u8_sub_sat" => (
                BuiltinOp::Vec8u8SubSat,
                &[TypeId::Vec8u8, TypeId::Vec8u8],
                TypeId::Vec8u8,
            ),
            "vec8u8_xor" => (
                BuiltinOp::Vec8u8Xor,
                &[TypeId::Vec8u8, TypeId::Vec8u8],
                TypeId::Vec8u8,
            ),
            "vec8u8_sum" => (BuiltinOp::Vec8u8Sum, &[TypeId::Vec8u8], TypeId::I64),
            _ => (
                BuiltinOp::Vec8u8Lane,
                &[TypeId::Vec8u8, TypeId::I64],
                TypeId::U8,
            ),
        };
        if args.len() != expected_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "{callee} espera {} argumento(s), se recibieron {}",
                    expected_args.len(),
                    args.len()
                ),
            ));
        }
        let mut hir_args = Vec::with_capacity(args.len());
        for (a, &exp) in args.iter().zip(expected_args.iter()) {
            let mut ha = self.analyze_expr_with_hint(a, Some(exp))?;
            coerce_contextual_expr(&mut ha, exp);
            if ha.ty != exp {
                return Err(Diagnostic::error(
                    "NX300",
                    a.span,
                    format!(
                        "{callee} esperaba '{}', se encontró '{}'",
                        exp.display_name(),
                        ha.ty.display_name()
                    ),
                ));
            }
            hir_args.push(ha);
        }
        Ok((HirExprKind::Builtin { op, args: hir_args }, ret_ty))
    }

    #[inline(never)]
    fn analyze_builtin_call_math(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "abs" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error("NX300", span, "abs espera 1 argumento"));
                }
                let ha = self.analyze_expr(&args[0])?;
                if !matches!(ha.ty, TypeId::I64 | TypeId::F64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "abs requiere i64 o f64",
                    ));
                }
                let ty = ha.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Abs,
                        args: vec![ha],
                    },
                    ty,
                ))
            }
            "abs_f64" | "sqrt" | "floor" | "ceil" | "trunc" | "round" | "sin_f64" | "cos_f64"
            | "ln_f64" | "exp_f64" | "log10_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "abs_f64" => BuiltinOp::Abs,
                    "sqrt" => BuiltinOp::Sqrt,
                    "floor" => BuiltinOp::Floor,
                    "ceil" => BuiltinOp::Ceil,
                    "trunc" => BuiltinOp::Trunc,
                    "sin_f64" => BuiltinOp::SinF64,
                    "cos_f64" => BuiltinOp::CosF64,
                    "ln_f64" => BuiltinOp::LnF64,
                    "exp_f64" => BuiltinOp::ExpF64,
                    "log10_f64" => BuiltinOp::Log10F64,
                    _ => BuiltinOp::Round,
                };
                Ok((HirExprKind::Builtin { op, args: vec![ha] }, TypeId::F64))
            }
            "copysign_f64" | "pow_f64" | "atan2_f64" | "hypot_f64" | "f64_hypot" | "f64_min"
            | "f64_max" | "f64_rem_euclid" | "f64_div_euclid" | "f64_midpoint" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (f64, f64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::F64 || b.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere dos operandos f64"),
                    ));
                }
                let op = match callee {
                    "copysign_f64" => BuiltinOp::CopysignF64,
                    "pow_f64" => BuiltinOp::PowF64,
                    "atan2_f64" => BuiltinOp::Atan2F64,
                    "hypot_f64" => BuiltinOp::HypotF64,
                    "f64_hypot" => BuiltinOp::F64Hypot,
                    "f64_min" => BuiltinOp::F64Min,
                    "f64_max" => BuiltinOp::F64Max,
                    "f64_div_euclid" => BuiltinOp::F64DivEuclid,
                    "f64_midpoint" => BuiltinOp::F64Midpoint,
                    _ => BuiltinOp::F64RemEuclid,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::F64,
                ))
            }
            "f64_signum" | "f64_fract" | "f64_to_radians" | "f64_to_degrees" | "f64_cbrt"
            | "f64_log2" | "f64_exp2" | "f64_tan" | "f64_asin" | "f64_acos" | "f64_sinh"
            | "f64_cosh" | "f64_tanh" | "f64_asinh" | "f64_acosh" | "f64_atanh" | "f64_exp_m1"
            | "f64_expm1" | "f64_ln_1p" | "f64_log1p" | "f64_atan" | "f64_recip"
            | "f64_next_up" | "f64_next_down" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "f64_signum" => BuiltinOp::F64Signum,
                    "f64_fract" => BuiltinOp::F64Fract,
                    "f64_to_radians" => BuiltinOp::F64ToRadians,
                    "f64_to_degrees" => BuiltinOp::F64ToDegrees,
                    "f64_cbrt" => BuiltinOp::F64Cbrt,
                    "f64_log2" => BuiltinOp::F64Log2,
                    "f64_exp2" => BuiltinOp::F64Exp2,
                    "f64_tan" => BuiltinOp::F64Tan,
                    "f64_asin" => BuiltinOp::F64Asin,
                    "f64_acos" => BuiltinOp::F64Acos,
                    "f64_sinh" => BuiltinOp::F64Sinh,
                    "f64_cosh" => BuiltinOp::F64Cosh,
                    "f64_tanh" => BuiltinOp::F64Tanh,
                    "f64_asinh" => BuiltinOp::F64Asinh,
                    "f64_acosh" => BuiltinOp::F64Acosh,
                    "f64_atanh" => BuiltinOp::F64Atanh,
                    "f64_exp_m1" => BuiltinOp::F64ExpM1,
                    "f64_expm1" => BuiltinOp::F64Expm1,
                    "f64_ln_1p" => BuiltinOp::F64Ln1p,
                    "f64_log1p" => BuiltinOp::F64Log1p,
                    "f64_recip" => BuiltinOp::F64Recip,
                    "f64_next_up" => BuiltinOp::F64NextUp,
                    "f64_next_down" => BuiltinOp::F64NextDown,
                    _ => BuiltinOp::F64Atan,
                };
                Ok((HirExprKind::Builtin { op, args: vec![ha] }, TypeId::F64))
            }
            "f64_clamp" | "lerp_f64" | "f64_mul_add" | "f64_fma" | "f64_lerp_inv"
            | "f64_smoothstep" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 3 argumentos (f64, f64, f64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let c = self.analyze_expr(&args[2])?;
                if a.ty != TypeId::F64 || b.ty != TypeId::F64 || c.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere tres operandos f64"),
                    ));
                }
                let op = match callee {
                    "f64_clamp" => BuiltinOp::F64Clamp,
                    "lerp_f64" => BuiltinOp::LerpF64,
                    "f64_fma" => BuiltinOp::F64Fma,
                    "f64_lerp_inv" => BuiltinOp::F64LerpInv,
                    "f64_smoothstep" => BuiltinOp::F64Smoothstep,
                    _ => BuiltinOp::F64MulAdd,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b, c],
                    },
                    TypeId::F64,
                ))
            }
            "is_nan_f64"
            | "is_finite_f64"
            | "f64_is_sign_positive"
            | "f64_is_sign_negative"
            | "f64_is_infinite"
            | "f64_is_subnormal"
            | "f64_is_normal" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "is_nan_f64" => BuiltinOp::IsNanF64,
                    "is_finite_f64" => BuiltinOp::IsFiniteF64,
                    "f64_is_sign_positive" => BuiltinOp::F64IsSignPositive,
                    "f64_is_sign_negative" => BuiltinOp::F64IsSignNegative,
                    "f64_is_infinite" => BuiltinOp::F64IsInfinite,
                    "f64_is_normal" => BuiltinOp::F64IsNormal,
                    _ => BuiltinOp::F64IsSubnormal,
                };
                Ok((HirExprKind::Builtin { op, args: vec![ha] }, TypeId::Bool))
            }
            "f64_classify_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_classify_str espera 1 argumento f64",
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "f64_classify_str requiere operando f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::F64ClassifyStr,
                        args: vec![ha],
                    },
                    TypeId::String,
                ))
            }
            "i64_to_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "i64_to_f64 espera 1 argumento i64",
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "i64_to_f64 requiere i64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::I64ToF64,
                        args: vec![ha],
                    },
                    TypeId::F64,
                ))
            }
            "f64_to_i64" | "f64_to_i64_checked" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento f64"),
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                if ha.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere f64 (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                }
                if callee == "f64_to_i64" {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::F64ToI64,
                            args: vec![ha],
                        },
                        TypeId::I64,
                    ))
                } else {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::F64ToI64Checked,
                            args: vec![ha],
                        },
                        TypeId::OptionI64,
                    ))
                }
            }
            "min" | "max" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != b.ty || !matches!(a.ty, TypeId::I64 | TypeId::F64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere dos operandos homogéneos i64 o f64"),
                    ));
                }
                let ty = a.ty;
                let op = if callee == "min" {
                    BuiltinOp::Min
                } else {
                    BuiltinOp::Max
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    ty,
                ))
            }
            "clamp" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clamp espera 3 argumentos (valor, min, max)",
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                let lo = self.analyze_expr(&args[1])?;
                let hi = self.analyze_expr(&args[2])?;
                if x.ty != lo.ty || x.ty != hi.ty || !matches!(x.ty, TypeId::I64 | TypeId::F64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clamp requiere tres operandos homogéneos i64 o f64",
                    ));
                }
                let ty = x.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Clamp,
                        args: vec![x, lo, hi],
                    },
                    ty,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_collections(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "contains" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "contains espera 2 argumentos (objetivo, clave/subcadena)",
                    ));
                }
                let target = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if !matches!(
                    target.ty,
                    TypeId::String
                        | TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) || needle.ty != TypeId::String
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "contains requiere (String, String) o (Map<String, _>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Contains,
                        args: vec![target, needle],
                    },
                    TypeId::Bool,
                ))
            }
            "trim" | "to_upper" | "to_lower" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere String"),
                    ));
                }
                let op = match callee {
                    "trim" => BuiltinOp::Trim,
                    "to_upper" => BuiltinOp::ToUpper,
                    _ => BuiltinOp::ToLower,
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, TypeId::String))
            }
            "split" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "split espera 2 argumentos (String, String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "split requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Split,
                        args: vec![s, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "join" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "join espera 2 argumentos (List<String>, String)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if list.ty != TypeId::ListString || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "join requiere (List<String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Join,
                        args: vec![list, sep],
                    },
                    TypeId::String,
                ))
            }
            "replace" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "replace espera 3 argumentos (String, String, String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let from = self.analyze_expr(&args[1])?;
                let to = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || from.ty != TypeId::String || to.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "replace requiere (String, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Replace,
                        args: vec![s, from, to],
                    },
                    TypeId::String,
                ))
            }
            "append" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "append espera 2 argumentos (List<T>, T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let elem = self.analyze_expr(&args[1])?;
                let out_ty = match (list.ty, elem.ty) {
                    (TypeId::ListI64, TypeId::I64) => TypeId::ListI64,
                    (TypeId::ListF64, TypeId::F64) => TypeId::ListF64,
                    (TypeId::ListBool, TypeId::Bool) => TypeId::ListBool,
                    (TypeId::ListString, TypeId::String) => TypeId::ListString,
                    (TypeId::ListStruct(s1), TypeId::Struct(s2)) if s1 == s2 => {
                        TypeId::ListStruct(s1)
                    }
                    (TypeId::ListEnum(e1), TypeId::Enum(e2)) if e1 == e2 => TypeId::ListEnum(e1),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "append requiere (List<T>, T) homogéneo, se encontró ('{}', '{}')",
                                list.ty.display_name(),
                                elem.ty.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Append,
                        args: vec![list, elem],
                    },
                    out_ty,
                ))
            }
            "list_slice" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_slice espera 3 argumentos (List<T>, start: i64, end: i64)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let start = self.analyze_expr(&args[1])?;
                let end = self.analyze_expr(&args[2])?;
                if !matches!(
                    list.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_slice requiere List (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                if start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_slice requiere límites start y end de tipo i64",
                    ));
                }
                let out_ty = list.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSlice,
                        args: vec![list, start, end],
                    },
                    out_ty,
                ))
            }
            "list_concat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_concat espera 2 argumentos (List<T>, List<T>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if !matches!(
                    a.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                ) || a.ty != b.ty
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_concat requiere dos listas homogéneas del mismo tipo (recibido '{}' y '{}')",
                            a.ty.display_name(),
                            b.ty.display_name()
                        ),
                    ));
                }
                let out_ty = a.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListConcat,
                        args: vec![a, b],
                    },
                    out_ty,
                ))
            }
            "list_take" | "list_drop" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (List<T>, n: i64)"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if !matches!(
                    list.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                let n = self.analyze_expr(&args[1])?;
                if n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "{callee} requiere conteo i64 (recibido '{}')",
                            n.ty.display_name()
                        ),
                    ));
                }
                let out_ty = list.ty;
                let op = if callee == "list_take" {
                    BuiltinOp::ListTake
                } else {
                    BuiltinOp::ListDrop
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list, n],
                    },
                    out_ty,
                ))
            }
            "list_first" | "list_last" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<T>"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let out_ty = match list.ty {
                    TypeId::ListI64 => TypeId::OptionI64,
                    TypeId::ListF64 => TypeId::OptionF64,
                    TypeId::ListBool => TypeId::OptionBool,
                    TypeId::ListString => TypeId::OptionString,
                    TypeId::ListStruct(sid) => TypeId::OptionStruct(sid),
                    TypeId::ListEnum(eid) => TypeId::OptionEnum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "{callee} requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let op = if callee == "list_first" {
                    BuiltinOp::ListFirst
                } else {
                    BuiltinOp::ListLast
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    out_ty,
                ))
            }
            "list_contains" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_contains espera 2 argumentos (List<T>, item: T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let item = self.analyze_expr(&args[1])?;
                let ok = matches!(
                    (list.ty, item.ty),
                    (TypeId::ListI64, TypeId::I64)
                        | (TypeId::ListF64, TypeId::F64)
                        | (TypeId::ListBool, TypeId::Bool)
                        | (TypeId::ListString, TypeId::String)
                );
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_contains requiere (List<T>, T) homogéneo sobre i64/f64/bool/String (recibido '{}' y '{}')",
                            list.ty.display_name(),
                            item.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListContains,
                        args: vec![list, item],
                    },
                    TypeId::Bool,
                ))
            }
            "str_lines" | "str_chars" | "str_split_whitespace" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let op = match callee {
                    "str_lines" => BuiltinOp::StrLines,
                    "str_chars" => BuiltinOp::StrChars,
                    _ => BuiltinOp::StrSplitWhitespace,
                };
                Ok((
                    HirExprKind::Builtin { op, args: vec![s] },
                    TypeId::ListString,
                ))
            }
            "str_replace_first" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first espera 3 argumentos (String, from: String, to: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let from = self.analyze_expr(&args[1])?;
                let to = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || from.ty != TypeId::String || to.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_replace_first requiere (String, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrReplaceFirst,
                        args: vec![s, from, to],
                    },
                    TypeId::String,
                ))
            }
            "list_dedup" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dedup espera 1 argumento List<i64|bool|String>",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let out_ty = match list.ty {
                    TypeId::ListI64 | TypeId::ListBool | TypeId::ListString => list.ty,
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_dedup requiere List<i64>, List<bool> o List<String> (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListDedup,
                        args: vec![list],
                    },
                    out_ty,
                ))
            }
            "list_sum_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sum_i64 espera 1 argumento List<i64>",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_sum_i64 requiere List<i64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSumI64,
                        args: vec![list],
                    },
                    TypeId::I64,
                ))
            }
            "list_sum_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sum_f64 espera 1 argumento List<f64>",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListF64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_sum_f64 requiere List<f64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSumF64,
                        args: vec![list],
                    },
                    TypeId::F64,
                ))
            }
            "list_min_i64" | "list_max_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<i64>"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<i64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "list_min_i64" {
                    BuiltinOp::ListMinI64
                } else {
                    BuiltinOp::ListMaxI64
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    TypeId::OptionI64,
                ))
            }
            "str_trim_start" | "str_trim_end" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "str_trim_start" {
                    BuiltinOp::StrTrimStart
                } else {
                    BuiltinOp::StrTrimEnd
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, TypeId::String))
            }
            "str_count" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_count espera 2 argumentos (haystack: String, needle: String)",
                    ));
                }
                let hay = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if hay.ty != TypeId::String || needle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_count requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCount,
                        args: vec![hay, needle],
                    },
                    TypeId::I64,
                ))
            }
            "map_contains_key" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_contains_key espera 2 argumentos (Map<String, V>, key: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_contains_key requiere Map (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                if k.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "map_contains_key requiere clave String (recibido '{}')",
                            k.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapContainsKey,
                        args: vec![m, k],
                    },
                    TypeId::Bool,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_str_ext(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "str_strip_prefix" | "str_strip_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let pat = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || pat.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let op = if callee == "str_strip_prefix" {
                    BuiltinOp::StrStripPrefix
                } else {
                    BuiltinOp::StrStripSuffix
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, pat],
                    },
                    TypeId::OptionString,
                ))
            }
            "str_is_ascii" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_is_ascii requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIsAscii,
                        args: vec![s],
                    },
                    TypeId::Bool,
                ))
            }
            "i64_to_hex" | "i64_to_bin" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64"),
                    ));
                }
                let n = self.analyze_expr(&args[0])?;
                if n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere i64 (recibido '{}')", n.ty.display_name()),
                    ));
                }
                let op = if callee == "i64_to_hex" {
                    BuiltinOp::I64ToHex
                } else {
                    BuiltinOp::I64ToBin
                };
                Ok((HirExprKind::Builtin { op, args: vec![n] }, TypeId::String))
            }
            "parse_i64_radix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64_radix espera 2 argumentos (String, radix: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let r = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || r.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64_radix requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseI64Radix,
                        args: vec![s, r],
                    },
                    TypeId::ResultI64,
                ))
            }
            "str_split_once" | "str_rsplit_once" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::String, TypeId::String], span);
                let op = if callee == "str_split_once" {
                    BuiltinOp::StrSplitOnce
                } else {
                    BuiltinOp::StrRsplitOnce
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, sep],
                    },
                    TypeId::OptionStruct(pair_sid),
                ))
            }
            "str_lines_count" | "str_capitalize" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                if callee == "str_lines_count" {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::StrLinesCount,
                            args: vec![s],
                        },
                        TypeId::I64,
                    ))
                } else {
                    Ok((
                        HirExprKind::Builtin {
                            op: BuiltinOp::StrCapitalize,
                            args: vec![s],
                        },
                        TypeId::String,
                    ))
                }
            }
            "str_truncate" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate espera 2 argumentos (String, max_chars: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let n = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrTruncate,
                        args: vec![s, n],
                    },
                    TypeId::String,
                ))
            }
            "str_ensure_prefix" | "str_ensure_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let affix = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || affix.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let op = if callee == "str_ensure_prefix" {
                    BuiltinOp::StrEnsurePrefix
                } else {
                    BuiltinOp::StrEnsureSuffix
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, affix],
                    },
                    TypeId::String,
                ))
            }
            "str_between" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between espera 3 argumentos (String, start: String, end: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let st = self.analyze_expr(&args[1])?;
                let en = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || st.ty != TypeId::String || en.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_between requiere (String, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrBetween,
                        args: vec![s, st, en],
                    },
                    TypeId::OptionString,
                ))
            }
            "str_rsplit_n" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n espera 3 argumentos (String, sep: String, max_parts: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                let n = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || sep.ty != TypeId::String || n.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_rsplit_n requiere (String, String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrRsplitN,
                        args: vec![s, sep, n],
                    },
                    TypeId::ListString,
                ))
            }
            "str_remove_matches" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_remove_matches espera 2 argumentos (String, pat: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let pat = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || pat.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_remove_matches requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrRemoveMatches,
                        args: vec![s, pat],
                    },
                    TypeId::String,
                ))
            }
            "str_common_prefix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_prefix espera 2 argumentos (String, String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::String || b.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_prefix requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCommonPrefix,
                        args: vec![a, b],
                    },
                    TypeId::String,
                ))
            }
            "str_wrap_words" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_wrap_words espera 2 argumentos (String, max_width: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let w = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || w.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_wrap_words requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrWrapWords,
                        args: vec![s, w],
                    },
                    TypeId::ListString,
                ))
            }
            "str_common_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_suffix espera 2 argumentos (String, String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::String || b.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_common_suffix requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCommonSuffix,
                        args: vec![a, b],
                    },
                    TypeId::String,
                ))
            }
            "str_escape_json" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_escape_json espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_escape_json requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrEscapeJson,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "str_indent_lines" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_indent_lines espera 2 argumentos (String, prefix: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let p = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || p.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_indent_lines requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIndentLines,
                        args: vec![s, p],
                    },
                    TypeId::String,
                ))
            }
            "str_dedent_lines" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_dedent_lines espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_dedent_lines requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrDedentLines,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "str_strip_ansi" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_strip_ansi espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_strip_ansi requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrStripAnsi,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "str_pad_center" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_pad_center espera 3 argumentos (String, width: i64, pad: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let w = self.analyze_expr(&args[1])?;
                let p = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || w.ty != TypeId::I64 || p.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_pad_center requiere (String, i64, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrPadCenter,
                        args: vec![s, w, p],
                    },
                    TypeId::String,
                ))
            }
            "str_slugify" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_slugify espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_slugify requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrSlugify,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "str_levenshtein" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_levenshtein espera 2 argumentos (String, String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::String || b.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_levenshtein requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrLevenshtein,
                        args: vec![a, b],
                    },
                    TypeId::I64,
                ))
            }
            "str_camel_to_snake" | "str_snake_to_camel" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "str_camel_to_snake" {
                    BuiltinOp::StrCamelToSnake
                } else {
                    BuiltinOp::StrSnakeToCamel
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, TypeId::String))
            }
            "str_is_numeric" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_numeric espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_is_numeric requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIsNumeric,
                        args: vec![s],
                    },
                    TypeId::Bool,
                ))
            }
            "str_hamming" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_hamming espera 2 argumentos (String, String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::String || b.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_hamming requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrHamming,
                        args: vec![a, b],
                    },
                    TypeId::ResultI64,
                ))
            }
            "str_truncate_words" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate_words espera 2 argumentos (String, i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let max_words = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || max_words.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_truncate_words requiere (String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrTruncateWords,
                        args: vec![s, max_words],
                    },
                    TypeId::String,
                ))
            }
            "str_is_ascii_alnum" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_ascii_alnum espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_is_ascii_alnum requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIsAsciiAlnum,
                        args: vec![s],
                    },
                    TypeId::Bool,
                ))
            }
            "str_collapse_spaces" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_collapse_spaces espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_collapse_spaces requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrCollapseSpaces,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "str_count_words" | "str_reverse_words" | "str_is_ascii_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = match callee {
                    "str_count_words" => (BuiltinOp::StrCountWords, TypeId::I64),
                    "str_reverse_words" => (BuiltinOp::StrReverseWords, TypeId::String),
                    _ => (BuiltinOp::StrIsAsciiHex, TypeId::Bool),
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, ret_ty))
            }
            "str_is_empty" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_is_empty espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_is_empty requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIsEmpty,
                        args: vec![s],
                    },
                    TypeId::Bool,
                ))
            }
            "str_trim_matches" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_matches espera 2 argumentos (s: String, chars: String)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let ch = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || ch.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_trim_matches requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrTrimMatches,
                        args: vec![s, ch],
                    },
                    TypeId::String,
                ))
            }
            "str_reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_reverse espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_reverse requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrReverse,
                        args: vec![s],
                    },
                    TypeId::String,
                ))
            }
            "sort" | "reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let ok_ty = if callee == "reverse" {
                    matches!(
                        list.ty,
                        TypeId::ListI64
                            | TypeId::ListF64
                            | TypeId::ListBool
                            | TypeId::ListString
                            | TypeId::ListStruct(_)
                            | TypeId::ListEnum(_)
                    )
                } else {
                    matches!(
                        list.ty,
                        TypeId::ListI64 | TypeId::ListF64 | TypeId::ListBool | TypeId::ListString
                    )
                };
                if !ok_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} no soporta tipo '{}'", list.ty.display_name()),
                    ));
                }
                let out_ty = list.ty;
                let op = if callee == "sort" {
                    BuiltinOp::Sort
                } else {
                    BuiltinOp::Reverse
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    out_ty,
                ))
            }
            "starts_with" | "ends_with" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (String, String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let pat = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String || pat.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (String, String)"),
                    ));
                }
                let op = if callee == "starts_with" {
                    BuiltinOp::StartsWith
                } else {
                    BuiltinOp::EndsWith
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, pat],
                    },
                    TypeId::Bool,
                ))
            }
            "parse_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_i64 espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "parse_i64 requiere String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseI64,
                        args: vec![s],
                    },
                    TypeId::ResultI64,
                ))
            }
            "parse_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_f64 espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "parse_f64 requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseF64,
                        args: vec![s],
                    },
                    TypeId::ResultF64,
                ))
            }
            "parse_bool" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "parse_bool espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "parse_bool requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ParseBool,
                        args: vec![s],
                    },
                    TypeId::ResultBool,
                ))
            }
            "chars_len" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chars_len espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "chars_len requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CharsLen,
                        args: vec![s],
                    },
                    TypeId::I64,
                ))
            }
            "str_slice" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_slice espera 3 argumentos (String, start: i64, end: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_slice requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let start = self.analyze_expr(&args[1])?;
                let end = self.analyze_expr(&args[2])?;
                if start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_slice requiere índices start y end i64",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrSlice,
                        args: vec![s, start, end],
                    },
                    TypeId::String,
                ))
            }
            "str_index_of" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_index_of espera 2 argumentos (haystack: String, needle: String)",
                    ));
                }
                let hay = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if hay.ty != TypeId::String || needle.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_index_of requiere (String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrIndexOf,
                        args: vec![hay, needle],
                    },
                    TypeId::OptionI64,
                ))
            }
            "str_repeat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "str_repeat espera 2 argumentos (String, count: i64)",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let count = self.analyze_expr(&args[1])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "str_repeat requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                if count.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "str_repeat requiere count i64 (recibido '{}')",
                            count.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::StrRepeat,
                        args: vec![s, count],
                    },
                    TypeId::String,
                ))
            }
            "str_pad_left" | "str_pad_right" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 3 argumentos (String, width: i64, fill: String)"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                let width = self.analyze_expr(&args[1])?;
                let fill = self.analyze_expr(&args[2])?;
                if s.ty != TypeId::String || fill.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere String en texto y relleno"),
                    ));
                }
                if width.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!("{callee} requiere width i64"),
                    ));
                }
                let op = if callee == "str_pad_left" {
                    BuiltinOp::StrPadLeft
                } else {
                    BuiltinOp::StrPadRight
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![s, width, fill],
                    },
                    TypeId::String,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_list_ext(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "list_min_f64" | "list_max_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<f64>"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                if list.ty != TypeId::ListF64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<f64> (recibido '{}')",
                            list.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "list_min_f64" {
                    BuiltinOp::ListMinF64
                } else {
                    BuiltinOp::ListMaxF64
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![list],
                    },
                    TypeId::OptionF64,
                ))
            }
            "list_count" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_count espera 2 argumentos (List<T>, item: T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let item = self.analyze_expr(&args[1])?;
                let ok = matches!(
                    (list.ty, item.ty),
                    (TypeId::ListI64, TypeId::I64)
                        | (TypeId::ListF64, TypeId::F64)
                        | (TypeId::ListBool, TypeId::Bool)
                        | (TypeId::ListString, TypeId::String)
                );
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_count requiere (List<T>, T) homogéneo sobre i64/f64/bool/String (recibido '{}' y '{}')",
                            list.ty.display_name(),
                            item.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListCount,
                        args: vec![list, item],
                    },
                    TypeId::I64,
                ))
            }
            "list_unique_count" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_unique_count espera 1 argumento List",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if !matches!(
                    xs.ty,
                    TypeId::ListI64 | TypeId::ListF64 | TypeId::ListBool | TypeId::ListString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_unique_count requiere List<i64|f64|bool|String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListUniqueCount,
                        args: vec![xs],
                    },
                    TypeId::I64,
                ))
            }
            "list_chunk" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_chunk espera 3 argumentos (List<String>, size: i64, sep: String)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let sz = self.analyze_expr(&args[1])?;
                let sep = self.analyze_expr(&args[2])?;
                if xs.ty != TypeId::ListString || sz.ty != TypeId::I64 || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_chunk requiere (List<String>, i64, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListChunk,
                        args: vec![xs, sz, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "list_window_sum" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_sum espera 2 argumentos (List<i64>, window: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let win = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || win.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_sum requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListWindowSum,
                        args: vec![xs, win],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_enumerate" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_enumerate espera 1 argumento List<String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_enumerate requiere List<String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::I64, TypeId::String], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListEnumerate,
                        args: vec![xs],
                    },
                    TypeId::ListStruct(pair_sid),
                ))
            }
            "list_partition_count" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_partition_count espera 2 argumentos (List<i64>, threshold: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let thr = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || thr.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_partition_count requiere (List<i64>, i64)",
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::I64, TypeId::I64], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListPartitionCount,
                        args: vec![xs, thr],
                    },
                    TypeId::Struct(pair_sid),
                ))
            }
            "list_flatten_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_flatten_str espera 2 argumentos (List<String>, sep: String)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListString || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_flatten_str requiere (List<String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListFlattenStr,
                        args: vec![xs, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "list_interleave" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_interleave espera 2 argumentos (List<String>, List<String>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::ListString || b.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_interleave requiere (List<String>, List<String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListInterleave,
                        args: vec![a, b],
                    },
                    TypeId::ListString,
                ))
            }
            "list_prefix_sum_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_prefix_sum_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_prefix_sum_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListPrefixSumI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_join_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_join_i64 espera 2 argumentos (List<i64>, sep: String)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let sep = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || sep.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_join_i64 requiere (List<i64>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListJoinI64,
                        args: vec![xs, sep],
                    },
                    TypeId::String,
                ))
            }
            "list_running_max_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_running_max_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_running_max_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRunningMaxI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_dedup_adjacent_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dedup_adjacent_str espera 1 argumento List<String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_dedup_adjacent_str requiere List<String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListDedupAdjacentStr,
                        args: vec![xs],
                    },
                    TypeId::ListString,
                ))
            }
            "list_running_min_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_running_min_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_running_min_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRunningMinI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_frequencies_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_frequencies_str espera 1 argumento List<String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_frequencies_str requiere List<String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListFrequenciesStr,
                        args: vec![xs],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "list_argmax_i64" | "list_argmin_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<i64>"),
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "list_argmax_i64" {
                    BuiltinOp::ListArgmaxI64
                } else {
                    BuiltinOp::ListArgminI64
                };
                Ok((
                    HirExprKind::Builtin { op, args: vec![xs] },
                    TypeId::OptionI64,
                ))
            }
            "list_median_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_median_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_median_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListMedianI64,
                        args: vec![xs],
                    },
                    TypeId::OptionI64,
                ))
            }
            "list_window_max_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_max_i64 espera 2 argumentos (List<i64>, window: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || k.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_max_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListWindowMaxI64,
                        args: vec![xs, k],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_window_min_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_min_i64 espera 2 argumentos (List<i64>, window: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || k.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_window_min_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListWindowMinI64,
                        args: vec![xs, k],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_percentile_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_percentile_i64 espera 2 argumentos (List<i64>, percentile: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let p = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || p.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_percentile_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListPercentileI64,
                        args: vec![xs, p],
                    },
                    TypeId::OptionI64,
                ))
            }
            "list_rotate_left_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_left_i64 espera 2 argumentos (List<i64>, k: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || k.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_left_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRotateLeftI64,
                        args: vec![xs, k],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_dot_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dot_i64 espera 2 argumentos (List<i64>, List<i64>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::ListI64 || b.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_dot_i64 requiere (List<i64>, List<i64>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListDotI64,
                        args: vec![a, b],
                    },
                    TypeId::I64,
                ))
            }
            "list_rotate_right_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_right_i64 espera 2 argumentos (List<i64>, k: i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || k.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_rotate_right_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRotateRightI64,
                        args: vec![xs, k],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_gcd_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_gcd_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_gcd_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListGcdI64,
                        args: vec![xs],
                    },
                    TypeId::I64,
                ))
            }
            "list_lcm_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_lcm_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_lcm_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListLcmI64,
                        args: vec![xs],
                    },
                    TypeId::I64,
                ))
            }
            "list_is_sorted_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_is_sorted_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_is_sorted_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListIsSortedI64,
                        args: vec![xs],
                    },
                    TypeId::Bool,
                ))
            }
            "list_is_strictly_sorted_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_is_strictly_sorted_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_is_strictly_sorted_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListIsStrictlySortedI64,
                        args: vec![xs],
                    },
                    TypeId::Bool,
                ))
            }
            "list_unique_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_unique_i64 espera 1 argumento List<i64>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_unique_i64 requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListUniqueI64,
                        args: vec![xs],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_count_gt_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_count_gt_i64 espera 2 argumentos (List<i64>, i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let threshold = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || threshold.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_count_gt_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListCountGtI64,
                        args: vec![xs, threshold],
                    },
                    TypeId::I64,
                ))
            }
            "list_zip_sum_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_sum_i64 espera 2 argumentos (List<i64>, List<i64>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::ListI64 || b.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_sum_i64 requiere (List<i64>, List<i64>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListZipSumI64,
                        args: vec![a, b],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_all_unique_i64" | "list_deltas_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento List<i64>"),
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if xs.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere List<i64> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = if callee == "list_all_unique_i64" {
                    (BuiltinOp::ListAllUniqueI64, TypeId::Bool)
                } else {
                    (BuiltinOp::ListDeltasI64, TypeId::ListI64)
                };
                Ok((HirExprKind::Builtin { op, args: vec![xs] }, ret_ty))
            }
            "list_sort_desc" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sort_desc espera 1 argumento List<i64|f64|String>",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                if !matches!(
                    xs.ty,
                    TypeId::ListI64 | TypeId::ListF64 | TypeId::ListString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "list_sort_desc requiere List<i64|f64|String> (recibido '{}')",
                            xs.ty.display_name()
                        ),
                    ));
                }
                let ty = xs.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSortDesc,
                        args: vec![xs],
                    },
                    ty,
                ))
            }
            "list_zip_str" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str espera 3 argumentos (List<String>, List<String>, sep: String)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let sep = self.analyze_expr(&args[2])?;
                if a.ty != TypeId::ListString
                    || b.ty != TypeId::ListString
                    || sep.ty != TypeId::String
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_str requiere (List<String>, List<String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListZipStr,
                        args: vec![a, b, sep],
                    },
                    TypeId::ListString,
                ))
            }
            "list_index_of" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_index_of espera 2 argumentos (List<T>, item: T)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let item = self.analyze_expr(&args[1])?;
                let ok = matches!(
                    (list.ty, item.ty),
                    (TypeId::ListI64, TypeId::I64)
                        | (TypeId::ListF64, TypeId::F64)
                        | (TypeId::ListBool, TypeId::Bool)
                        | (TypeId::ListString, TypeId::String)
                );
                if !ok {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "list_index_of requiere (List<T>, T) homogéneo sobre i64/f64/bool/String (recibido '{}' y '{}')",
                            list.ty.display_name(),
                            item.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListIndexOf,
                        args: vec![list, item],
                    },
                    TypeId::OptionI64,
                ))
            }
            "list_range" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_range espera 2 argumentos (start: i64, end: i64)",
                    ));
                }
                let start = self.analyze_expr(&args[0])?;
                let end = self.analyze_expr(&args[1])?;
                if start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_range requiere (i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListRange,
                        args: vec![start, end],
                    },
                    TypeId::ListI64,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_map_ext(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "map_get_or" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_get_or espera 3 argumentos (Map<String, V>, key: String, default: V)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                let d = self.analyze_expr(&args[2])?;
                let val_ty = match m.ty {
                    TypeId::MapStringI64 => TypeId::I64,
                    TypeId::MapStringF64 => TypeId::F64,
                    TypeId::MapStringBool => TypeId::Bool,
                    TypeId::MapStringString => TypeId::String,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "map_get_or requiere Map (recibido '{}')",
                                m.ty.display_name()
                            ),
                        ));
                    }
                };
                if k.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "map_get_or requiere clave String (recibido '{}')",
                            k.ty.display_name()
                        ),
                    ));
                }
                if d.ty != val_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[2].span,
                        format!(
                            "map_get_or requiere valor por defecto '{}' compatible con el mapa (recibido '{}')",
                            val_ty.display_name(),
                            d.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapGetOr,
                        args: vec![m, k, d],
                    },
                    val_ty,
                ))
            }
            "map_merge" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_merge espera 2 argumentos (Map<String, V>, Map<String, V>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if !matches!(
                    a.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) || a.ty != b.ty
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "map_merge requiere dos Map homogéneos del mismo tipo (recibido '{}' y '{}')",
                            a.ty.display_name(),
                            b.ty.display_name()
                        ),
                    ));
                }
                let out_ty = a.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapMerge,
                        args: vec![a, b],
                    },
                    out_ty,
                ))
            }
            "map_is_empty" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_is_empty espera 1 argumento Map",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_is_empty requiere Map (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapIsEmpty,
                        args: vec![m],
                    },
                    TypeId::Bool,
                ))
            }
            "map_filter_values" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values espera 3 argumentos (Map<String, i64>, min: i64, max: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let lo = self.analyze_expr(&args[1])?;
                let hi = self.analyze_expr(&args[2])?;
                if m.ty != TypeId::MapStringI64 || lo.ty != TypeId::I64 || hi.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values requiere (Map<String, i64>, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterValues,
                        args: vec![m, lo, hi],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_invert_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_invert_str espera 1 argumento Map<String, String>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_invert_str requiere Map<String, String> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapInvertStr,
                        args: vec![m],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_entries" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_entries espera 1 argumento Map<String, String>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringString {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_entries requiere Map<String, String> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::String, TypeId::String], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapEntries,
                        args: vec![m],
                    },
                    TypeId::ListStruct(pair_sid),
                ))
            }
            "map_from_pairs" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_from_pairs espera 1 argumento List<(String, String)>",
                    ));
                }
                let pair_sid = self.intern_tuple_struct(&[TypeId::String, TypeId::String], span);
                let expected_ty = TypeId::ListStruct(pair_sid);
                let pairs = self.analyze_expr_with_hint(&args[0], Some(expected_ty))?;
                if pairs.ty != expected_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_from_pairs requiere List<(String, String)> (recibido '{}')",
                            pairs.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFromPairs,
                        args: vec![pairs],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_filter_keys_prefix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_prefix espera 2 argumentos (Map<String, String>, prefix: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let pref = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringString || pref.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_prefix requiere (Map<String, String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterKeysPrefix,
                        args: vec![m, pref],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_count_values_ge" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_ge espera 2 argumentos (Map<String, i64>, threshold: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let thr = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || thr.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "map_count_values_ge requiere (Map<String, i64>, i64) (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapCountValuesGe,
                        args: vec![m, thr],
                    },
                    TypeId::I64,
                ))
            }
            "map_update_add_i64" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 espera 3 argumentos (Map<String, i64>, key: String, delta: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                let d = self.analyze_expr(&args[2])?;
                if m.ty != TypeId::MapStringI64 || k.ty != TypeId::String || d.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_update_add_i64 requiere (Map<String, i64>, String, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapUpdateAddI64,
                        args: vec![m, k, d],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_sum_values_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_sum_values_i64 espera 1 argumento Map<String, i64>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_sum_values_i64 requiere Map<String, i64> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapSumValuesI64,
                        args: vec![m],
                    },
                    TypeId::I64,
                ))
            }
            "map_keys_sorted_by_val_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_keys_sorted_by_val_i64 espera 1 argumento Map<String, i64>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if m.ty != TypeId::MapStringI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_keys_sorted_by_val_i64 requiere Map<String, i64> (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapKeysSortedByValI64,
                        args: vec![m],
                    },
                    TypeId::ListString,
                ))
            }
            "map_filter_min_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_min_i64 espera 2 argumentos (Map<String, i64>, min_val: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let mv = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || mv.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_min_i64 requiere (Map<String, i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterMinI64,
                        args: vec![m, mv],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_filter_keys_suffix" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_suffix espera 2 argumentos (Map<String, String>, suffix: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let suf = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringString || suf.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_keys_suffix requiere (Map<String, String>, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterKeysSuffix,
                        args: vec![m, suf],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_pick_keys_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_pick_keys_str espera 2 argumentos (Map<String, String>, List<String>)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let ks = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringString || ks.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_pick_keys_str requiere (Map<String, String>, List<String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapPickKeysStr,
                        args: vec![m, ks],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_omit_keys_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_omit_keys_str espera 2 argumentos (Map<String, String>, List<String>)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let ks = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringString || ks.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_omit_keys_str requiere (Map<String, String>, List<String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapOmitKeysStr,
                        args: vec![m, ks],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_merge_sum_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_merge_sum_i64 espera 2 argumentos (Map<String, i64>, Map<String, i64>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::MapStringI64 || b.ty != TypeId::MapStringI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_merge_sum_i64 requiere (Map<String, i64>, Map<String, i64>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapMergeSumI64,
                        args: vec![a, b],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_rename_key_str" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_rename_key_str espera 3 argumentos (Map<String, String>, String, String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let old_k = self.analyze_expr(&args[1])?;
                let new_k = self.analyze_expr(&args[2])?;
                if m.ty != TypeId::MapStringString
                    || old_k.ty != TypeId::String
                    || new_k.ty != TypeId::String
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_rename_key_str requiere (Map<String, String>, String, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapRenameKeyStr,
                        args: vec![m, old_k, new_k],
                    },
                    TypeId::MapStringString,
                ))
            }
            "map_filter_values_gt_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values_gt_i64 espera 2 argumentos (Map<String, i64>, threshold: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let threshold = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || threshold.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_values_gt_i64 requiere (Map<String, i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterValuesGtI64,
                        args: vec![m, threshold],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_diff_keys_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_diff_keys_str espera 2 argumentos (Map<String, String>, Map<String, String>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::MapStringString || b.ty != TypeId::MapStringString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_diff_keys_str requiere (Map<String, String>, Map<String, String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapDiffKeysStr,
                        args: vec![a, b],
                    },
                    TypeId::ListString,
                ))
            }
            "map_intersect_keys_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_intersect_keys_str espera 2 argumentos (Map<String, String>, Map<String, String>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::MapStringString || b.ty != TypeId::MapStringString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_intersect_keys_str requiere (Map<String, String>, Map<String, String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapIntersectKeysStr,
                        args: vec![a, b],
                    },
                    TypeId::ListString,
                ))
            }
            "map_count_values_gt_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_gt_i64 espera 2 argumentos (Map<String, i64>, threshold: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let threshold = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || threshold.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_count_values_gt_i64 requiere (Map<String, i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapCountValuesGtI64,
                        args: vec![m, threshold],
                    },
                    TypeId::I64,
                ))
            }
            "map_filter_max_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_max_i64 espera 2 argumentos (Map<String, i64>, max_val: i64)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let mv = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringI64 || mv.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_filter_max_i64 requiere (Map<String, i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapFilterMaxI64,
                        args: vec![m, mv],
                    },
                    TypeId::MapStringI64,
                ))
            }
            "map_keys" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_keys espera 1 argumento Map<String, V>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("map_keys requiere Map (recibido '{}')", m.ty.display_name()),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapKeys,
                        args: vec![m],
                    },
                    TypeId::ListString,
                ))
            }
            "map_values" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_values espera 1 argumento Map<String, V>",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let out_ty = match m.ty {
                    TypeId::MapStringI64 => TypeId::ListI64,
                    TypeId::MapStringF64 => TypeId::ListF64,
                    TypeId::MapStringBool => TypeId::ListBool,
                    TypeId::MapStringString => TypeId::ListString,
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "map_values requiere Map (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapValues,
                        args: vec![m],
                    },
                    out_ty,
                ))
            }
            "map_remove" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_remove espera 2 argumentos (Map<String, V>, key: String)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let k = self.analyze_expr(&args[1])?;
                if !matches!(
                    m.ty,
                    TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "map_remove requiere Map (recibido '{}')",
                            m.ty.display_name()
                        ),
                    ));
                }
                if k.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "map_remove requiere clave String",
                    ));
                }
                let out_ty = m.ty;
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapRemove,
                        args: vec![m, k],
                    },
                    out_ty,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_hof_and_opt(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        let expanded = self.expand_function_names(args);
        let args = expanded.as_slice();
        match callee {
            "list_map" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_map espera 2 argumentos (lista, |x| expr)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let param_ty = match list.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_map requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "list_map requiere un closure '|x| ...' como segundo argumento",
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "el closure de list_map espera exactamente 1 parámetro",
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                let out_ty = match hbody.ty {
                    TypeId::I64 => TypeId::ListI64,
                    TypeId::F64 => TypeId::ListF64,
                    TypeId::Bool => TypeId::ListBool,
                    TypeId::String => TypeId::ListString,
                    TypeId::Struct(osid) => TypeId::ListStruct(osid),
                    TypeId::Enum(oeid) => TypeId::ListEnum(oeid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            body.span,
                            format!(
                                "list_map soporta resultados i64, f64, bool, String, struct o enum (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::ListMap {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    },
                    out_ty,
                ))
            }
            "list_filter" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_filter espera 2 argumentos (lista, |x| pred)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let (param_ty, out_ty) = match list.ty {
                    TypeId::ListI64 => (TypeId::I64, TypeId::ListI64),
                    TypeId::ListF64 => (TypeId::F64, TypeId::ListF64),
                    TypeId::ListBool => (TypeId::Bool, TypeId::ListBool),
                    TypeId::ListString => (TypeId::String, TypeId::ListString),
                    TypeId::ListStruct(sid) => (TypeId::Struct(sid), TypeId::ListStruct(sid)),
                    TypeId::ListEnum(eid) => (TypeId::Enum(eid), TypeId::ListEnum(eid)),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_filter requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "list_filter requiere un closure '|x| ...' como segundo argumento",
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "el closure de list_filter espera exactamente 1 parámetro",
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "el predicado de list_filter debe retornar bool (recibido '{}')",
                            hbody.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::ListFilter {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    },
                    out_ty,
                ))
            }
            "list_any" | "list_all" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (lista, |x| pred)"),
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let param_ty = match list.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "{callee} requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!("{callee} requiere un closure '|x| ...' como segundo argumento"),
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!("el closure de {callee} espera exactamente 1 parámetro"),
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "el predicado de {callee} debe retornar bool (recibido '{}')",
                            hbody.ty.display_name()
                        ),
                    ));
                }
                let kind = if callee == "list_any" {
                    HirExprKind::ListAny {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    }
                } else {
                    HirExprKind::ListAll {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    }
                };
                Ok((kind, TypeId::Bool))
            }
            "list_find" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_find espera 2 argumentos (lista, |x| pred)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let (param_ty, out_ty) = match list.ty {
                    TypeId::ListI64 => (TypeId::I64, TypeId::OptionI64),
                    TypeId::ListF64 => (TypeId::F64, TypeId::OptionF64),
                    TypeId::ListBool => (TypeId::Bool, TypeId::OptionBool),
                    TypeId::ListString => (TypeId::String, TypeId::OptionString),
                    TypeId::ListStruct(sid) => (TypeId::Struct(sid), TypeId::OptionStruct(sid)),
                    TypeId::ListEnum(eid) => (TypeId::Enum(eid), TypeId::OptionEnum(eid)),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_find requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let ExprKind::Closure { params, body } = &args[1].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "list_find requiere un closure '|x| ...' como segundo argumento",
                    ));
                };
                if params.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        "el closure de list_find espera exactamente 1 parámetro",
                    ));
                }
                self.push_scope();
                let sid = self.define_symbol(params[0].clone(), param_ty, false, args[1].span)?;
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "el predicado de list_find debe retornar bool (recibido '{}')",
                            hbody.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::ListFind {
                        list: Box::new(list),
                        param: sid,
                        param_ty,
                        body: Box::new(hbody),
                    },
                    out_ty,
                ))
            }
            "is_some" | "is_none" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento Option<T>"),
                    ));
                }
                let opt = self.analyze_expr(&args[0])?;
                if !matches!(
                    opt.ty,
                    TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere Option<T> (recibido '{}')",
                            opt.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "is_some" {
                    BuiltinOp::IsSome
                } else {
                    BuiltinOp::IsNone
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![opt],
                    },
                    TypeId::Bool,
                ))
            }
            "is_ok" | "is_err" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento Result<T, String>"),
                    ));
                }
                let res = self.analyze_expr(&args[0])?;
                if !matches!(
                    res.ty,
                    TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultBytes
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere Result<T, String> (recibido '{}')",
                            res.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "is_ok" {
                    BuiltinOp::IsOk
                } else {
                    BuiltinOp::IsErr
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![res],
                    },
                    TypeId::Bool,
                ))
            }
            "unwrap_or" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "unwrap_or espera 2 argumentos (Option/Result, valor_por_defecto)",
                    ));
                }
                let container = self.analyze_expr(&args[0])?;
                let inner_ty = match container.ty {
                    TypeId::OptionI64 | TypeId::ResultI64 => TypeId::I64,
                    TypeId::OptionF64 | TypeId::ResultF64 => TypeId::F64,
                    TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                    TypeId::OptionString | TypeId::ResultString => TypeId::String,
                    TypeId::ResultBytes => TypeId::Bytes,
                    TypeId::OptionStruct(sid) | TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                    TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "unwrap_or requiere Option<T> o Result<T, String> (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let default_val = self.analyze_expr_with_hint(&args[1], Some(inner_ty))?;
                if default_val.ty != inner_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "valor por defecto de unwrap_or incompatible: esperado '{}', recibido '{}'",
                            inner_ty.display_name(),
                            default_val.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::UnwrapOr,
                        args: vec![container, default_val],
                    },
                    inner_ty,
                ))
            }
            "list_fold" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_fold espera 3 argumentos (lista, inicial, |acc, x| expr)",
                    ));
                }
                let list = self.analyze_expr(&args[0])?;
                let elem_ty = match list.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!(
                                "list_fold requiere List (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                let init = self.analyze_expr(&args[1])?;
                let acc_ty = init.ty;
                let ExprKind::Closure { params, body } = &args[2].kind else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[2].span,
                        "list_fold requiere un closure '|acc, x| ...' como tercer argumento",
                    ));
                };
                if params.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[2].span,
                        "el closure de list_fold espera exactamente 2 parámetros (acc, elem)",
                    ));
                }
                self.push_scope();
                let acc_sid = self.define_symbol(params[0].clone(), acc_ty, false, args[2].span)?;
                let elem_sid =
                    match self.define_symbol(params[1].clone(), elem_ty, false, args[2].span) {
                        Ok(s) => s,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                let hbody = self.analyze_expr(body);
                self.pop_scope();
                let hbody = hbody?;
                if hbody.ty != acc_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        body.span,
                        format!(
                            "list_fold esperaba tipo de acumulador '{}', se encontró '{}'",
                            acc_ty.display_name(),
                            hbody.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::ListFold {
                        list: Box::new(list),
                        init: Box::new(init),
                        acc: acc_sid,
                        elem: elem_sid,
                        elem_ty,
                        body: Box::new(hbody),
                    },
                    acc_ty,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_runtime_and_bits(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "input_value" => {
                if !self.in_app_handler && !self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "input_value solo puede usarse dentro de un bloque 'app'",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "input_value espera 1 argumento String (input_id)",
                    ));
                }
                let id = self.analyze_expr(&args[0])?;
                if id.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "input_value requiere identificador String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::InputValue,
                        args: vec![id],
                    },
                    TypeId::String,
                ))
            }
            "clear_input" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "clear_input no está permitido dentro de 'view' (FR-03: render determinista puro)",
                    ));
                }
                if !self.in_app_handler {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clear_input solo puede usarse dentro de un manejador 'on' en un bloque 'app'",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "clear_input espera 1 argumento String (input_id)",
                    ));
                }
                let id = self.analyze_expr(&args[0])?;
                if id.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "clear_input requiere identificador String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ClearInput,
                        args: vec![id],
                    },
                    TypeId::Unit,
                ))
            }
            "channel" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "channel no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "channel espera 1 argumento i64 (capacidad acotada)",
                    ));
                }
                let cap = self.analyze_expr(&args[0])?;
                if cap.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "channel requiere capacidad i64",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChannelNew,
                        args: vec![cap],
                    },
                    TypeId::ChannelI64,
                ))
            }
            "channel_str" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "channel_str no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "channel_str espera 1 argumento i64 (capacidad acotada)",
                    ));
                }
                let cap = self.analyze_expr(&args[0])?;
                if cap.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "channel_str requiere capacidad i64",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChannelStrNew,
                        args: vec![cap],
                    },
                    TypeId::ChannelString,
                ))
            }
            "chan_send" | "chan_try_send" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        format!("{callee} no está permitido dentro de 'view' pura (FR-03)"),
                    ));
                }
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Channel<T>, T)"),
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                let val = self.analyze_expr(&args[1])?;
                let valid = matches!(
                    (ch.ty, val.ty),
                    (TypeId::ChannelI64, TypeId::I64) | (TypeId::ChannelString, TypeId::String)
                );
                if !valid {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "{callee} requiere (Channel<i64>, i64) o (Channel<String>, String), se encontró ('{}', '{}')",
                            ch.ty.display_name(),
                            val.ty.display_name()
                        ),
                    ));
                }
                let op = if callee == "chan_try_send" {
                    BuiltinOp::ChanTrySend
                } else {
                    BuiltinOp::ChanSend
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![ch, val],
                    },
                    TypeId::Bool,
                ))
            }
            "chan_select_recv" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_select_recv no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_select_recv espera 2 argumentos (Channel<T>, Channel<T>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let out_ty = match (a.ty, b.ty) {
                    (TypeId::ChannelI64, TypeId::ChannelI64) => TypeId::OptionI64,
                    (TypeId::ChannelString, TypeId::ChannelString) => TypeId::OptionString,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "chan_select_recv requiere dos canales homogéneos del mismo tipo (recibido '{}' y '{}')",
                                a.ty.display_name(),
                                b.ty.display_name()
                            ),
                        ));
                    }
                };
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanSelectRecv,
                        args: vec![a, b],
                    },
                    out_ty,
                ))
            }
            "chan_recv" | "chan_try_recv" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        format!("{callee} no está permitido dentro de 'view' pura (FR-03)"),
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento Channel<i64> o Channel<String>"),
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                let out_ty = match ch.ty {
                    TypeId::ChannelI64 => TypeId::OptionI64,
                    TypeId::ChannelString => TypeId::OptionString,
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            args[0].span,
                            format!("{callee} requiere Channel<i64> o Channel<String>"),
                        ));
                    }
                };
                let op = if callee == "chan_try_recv" {
                    BuiltinOp::ChanTryRecv
                } else {
                    BuiltinOp::ChanRecv
                };
                Ok((HirExprKind::Builtin { op, args: vec![ch] }, out_ty))
            }
            "chan_len" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_len no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_len espera 1 argumento Channel<i64> o Channel<String>",
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                if !matches!(ch.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "chan_len requiere Channel<i64> o Channel<String>",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanLen,
                        args: vec![ch],
                    },
                    TypeId::I64,
                ))
            }
            "chan_is_closed" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_is_closed no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_is_closed espera 1 argumento Channel<i64> o Channel<String>",
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                if !matches!(ch.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "chan_is_closed requiere Channel<i64> o Channel<String>",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanIsClosed,
                        args: vec![ch],
                    },
                    TypeId::Bool,
                ))
            }
            "cancel_token" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "cancel_token no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if !args.is_empty() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel_token no espera argumentos",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CancelTokenNew,
                        args: Vec::new(),
                    },
                    TypeId::CancelToken,
                ))
            }
            "cancel_child" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "cancel_child no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel_child espera 1 argumento CancelToken",
                    ));
                }
                let tok = self.analyze_expr(&args[0])?;
                if tok.ty != TypeId::CancelToken {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "cancel_child requiere CancelToken",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CancelChild,
                        args: vec![tok],
                    },
                    TypeId::CancelToken,
                ))
            }
            "cancel" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "cancel no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "cancel espera 1 argumento CancelToken",
                    ));
                }
                let tok = self.analyze_expr(&args[0])?;
                if tok.ty != TypeId::CancelToken {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "cancel requiere CancelToken",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Cancel,
                        args: vec![tok],
                    },
                    TypeId::Unit,
                ))
            }
            "is_cancelled" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "is_cancelled no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_cancelled espera 1 argumento CancelToken",
                    ));
                }
                let tok = self.analyze_expr(&args[0])?;
                if tok.ty != TypeId::CancelToken {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "is_cancelled requiere CancelToken",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::IsCancelled,
                        args: vec![tok],
                    },
                    TypeId::Bool,
                ))
            }
            "chan_close" => {
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "chan_close no está permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "chan_close espera 1 argumento Channel<i64> o Channel<String>",
                    ));
                }
                let ch = self.analyze_expr(&args[0])?;
                if !matches!(ch.ty, TypeId::ChannelI64 | TypeId::ChannelString) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "chan_close requiere Channel<i64> o Channel<String>",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ChanClose,
                        args: vec![ch],
                    },
                    TypeId::Unit,
                ))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!("función no definida: '{callee}'"),
            )),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_bytes_and_bits(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "bytes_new" => {
                if !args.is_empty() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_new no espera argumentos",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesNew,
                        args: Vec::new(),
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_from_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_str espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "bytes_from_str requiere String",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFromStr,
                        args: vec![s],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_to_str" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_str espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "bytes_to_str requiere Bytes",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesToStr,
                        args: vec![b],
                    },
                    TypeId::ResultString,
                ))
            }
            "bytes_to_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_hex espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "bytes_to_hex requiere Bytes",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesToHex,
                        args: vec![b],
                    },
                    TypeId::String,
                ))
            }
            "bytes_starts_with" | "bytes_ends_with" | "bytes_eq" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Bytes, Bytes)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::Bytes || b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (Bytes, Bytes)"),
                    ));
                }
                let op = match callee {
                    "bytes_starts_with" => BuiltinOp::BytesStartsWith,
                    "bytes_ends_with" => BuiltinOp::BytesEndsWith,
                    _ => BuiltinOp::BytesEq,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_repeat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_repeat espera 2 argumentos (Bytes, count: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let c = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || c.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_repeat requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesRepeat,
                        args: vec![b, c],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_find" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_find espera 2 argumentos (haystack: Bytes, needle: Bytes)",
                    ));
                }
                let hay = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if hay.ty != TypeId::Bytes || needle.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_find requiere (Bytes, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFind,
                        args: vec![hay, needle],
                    },
                    TypeId::OptionI64,
                ))
            }
            "bytes_from_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_hex espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_from_hex requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFromHex,
                        args: vec![s],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_reverse" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_reverse espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_reverse requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesReverse,
                        args: vec![b],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_pad_left" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left espera 3 argumentos (Bytes, target_len: i64, fill: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let target_len = self.analyze_expr(&args[1])?;
                let fill = self.analyze_expr(&args[2])?;
                if b.ty != TypeId::Bytes || target_len.ty != TypeId::I64 || fill.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_pad_left requiere (Bytes, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesPadLeft,
                        args: vec![b, target_len, fill],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_count_byte" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_count_byte espera 2 argumentos (Bytes, byte: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let byte = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || byte.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_count_byte requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesCountByte,
                        args: vec![b, byte],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_slice_eq" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq espera 3 argumentos (Bytes, offset: i64, needle: Bytes)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let off = self.analyze_expr(&args[1])?;
                let needle = self.analyze_expr(&args[2])?;
                if b.ty != TypeId::Bytes || off.ty != TypeId::I64 || needle.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice_eq requiere (Bytes, i64, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesSliceEq,
                        args: vec![b, off, needle],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_chunks_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_chunks_hex espera 2 argumentos (Bytes, chunk_size: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let csz = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || csz.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_chunks_hex requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesChunksHex,
                        args: vec![b, csz],
                    },
                    TypeId::ListString,
                ))
            }
            "bytes_starts_with_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex espera 2 argumentos (Bytes, hex_prefix: String)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let hp = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || hp.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_starts_with_hex requiere (Bytes, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesStartsWithHex,
                        args: vec![b, hp],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_hamming_distance" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_hamming_distance espera 2 argumentos (Bytes, Bytes)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::Bytes || b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_hamming_distance requiere (Bytes, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesHammingDistance,
                        args: vec![a, b],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_ends_with_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex espera 2 argumentos (Bytes, hex_suffix: String)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let hs = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || hs.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_ends_with_hex requiere (Bytes, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesEndsWithHex,
                        args: vec![b, hs],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_xor_hex" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex espera 2 argumentos (Bytes, hex_key: String)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let hk = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || hk.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_hex requiere (Bytes, String)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesXorHex,
                        args: vec![b, hk],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_trim_zero_prefix" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_trim_zero_prefix espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_trim_zero_prefix requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesTrimZeroPrefix,
                        args: vec![b],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_crc32" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_crc32 espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_crc32 requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesCrc32,
                        args: vec![b],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_trim_zero_suffix" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_trim_zero_suffix espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_trim_zero_suffix requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesTrimZeroSuffix,
                        args: vec![b],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_adler32" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_adler32 espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_adler32 requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesAdler32,
                        args: vec![b],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_is_utf8" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_is_utf8 espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_is_utf8 requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesIsUtf8,
                        args: vec![b],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_fnv1a_64" | "bytes_fnv1a64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_fnv1a_64 espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_fnv1a_64 requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFnv1a64,
                        args: vec![b],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_to_base64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_base64 espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_to_base64 requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesToBase64,
                        args: vec![b],
                    },
                    TypeId::String,
                ))
            }
            "bytes_from_base64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_base64 espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_from_base64 requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFromBase64,
                        args: vec![s],
                    },
                    TypeId::Bytes,
                ))
            }
            _ => Err(self.undefined_fn_error(span, callee)),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_recent_tiers(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "bytes_to_base64url" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_to_base64url espera 1 argumento Bytes",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                if b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_to_base64url requiere Bytes (recibido '{}')",
                            b.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesToBase64Url,
                        args: vec![b],
                    },
                    TypeId::String,
                ))
            }
            "bytes_from_base64url" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_from_base64url espera 1 argumento String",
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_from_base64url requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesFromBase64Url,
                        args: vec![s],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_xor_repeat" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_repeat espera 2 argumentos (Bytes, Bytes)",
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                let key = self.analyze_expr(&args[1])?;
                if data.ty != TypeId::Bytes || key.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_xor_repeat requiere (Bytes, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesXorRepeat,
                        args: vec![data, key],
                    },
                    TypeId::ResultBytes,
                ))
            }
            "bytes_rle_encode" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_rle_encode espera 1 argumento Bytes",
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                if data.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_rle_encode requiere Bytes (recibido '{}')",
                            data.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesRleEncode,
                        args: vec![data],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_rle_decode" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_rle_decode espera 1 argumento Bytes",
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                if data.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_rle_decode requiere Bytes (recibido '{}')",
                            data.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesRleDecode,
                        args: vec![data],
                    },
                    TypeId::ResultBytes,
                ))
            }
            "bytes_push" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_push espera 2 argumentos (Bytes, i64 en 0..=255)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let v = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || v.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_push requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesPush,
                        args: vec![b, v],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_get" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_get espera 2 argumentos (Bytes, i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let i = self.analyze_expr(&args[1])?;
                if b.ty != TypeId::Bytes || i.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_get requiere (Bytes, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesGet,
                        args: vec![b, i],
                    },
                    TypeId::OptionI64,
                ))
            }
            "bytes_slice" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice espera 3 argumentos (Bytes, start: i64, end: i64)",
                    ));
                }
                let b = self.analyze_expr(&args[0])?;
                let start = self.analyze_expr(&args[1])?;
                let end = self.analyze_expr(&args[2])?;
                if b.ty != TypeId::Bytes || start.ty != TypeId::I64 || end.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_slice requiere (Bytes, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesSlice,
                        args: vec![b, start, end],
                    },
                    TypeId::Bytes,
                ))
            }
            "bytes_concat" | "bytes_xor" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Bytes, Bytes)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::Bytes || b.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (Bytes, Bytes)"),
                    ));
                }
                let op = if callee == "bytes_concat" {
                    BuiltinOp::BytesConcat
                } else {
                    BuiltinOp::BytesXor
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::Bytes,
                ))
            }
            "sha256_hex" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "sha256_hex espera 1 argumento String o Bytes",
                    ));
                }
                let inp = self.analyze_expr(&args[0])?;
                if !matches!(inp.ty, TypeId::String | TypeId::Bytes) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        "sha256_hex requiere String o Bytes",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::Sha256Hex,
                        args: vec![inp],
                    },
                    TypeId::String,
                ))
            }
            "bit_not" | "bit_mask" | "count_ones" | "leading_zeros" | "trailing_zeros"
            | "leading_ones" | "trailing_ones" | "signum" | "ilog2" | "ilog2_ceil" | "ilog10"
            | "bit_parity" | "next_power_of_two" | "swap_bytes" | "reverse_bits" | "isqrt"
            | "saturating_abs" | "saturating_neg" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                if a.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere i64 (recibido '{}')", a.ty.display_name()),
                    ));
                }
                let op = match callee {
                    "bit_not" => BuiltinOp::BitNot,
                    "bit_mask" => BuiltinOp::BitMask,
                    "count_ones" => BuiltinOp::CountOnes,
                    "leading_zeros" => BuiltinOp::LeadingZeros,
                    "trailing_zeros" => BuiltinOp::TrailingZeros,
                    "leading_ones" => BuiltinOp::LeadingOnes,
                    "trailing_ones" => BuiltinOp::TrailingOnes,
                    "signum" => BuiltinOp::Signum,
                    "ilog2" => BuiltinOp::Ilog2,
                    "ilog2_ceil" => BuiltinOp::Ilog2Ceil,
                    "ilog10" => BuiltinOp::Ilog10,
                    "bit_parity" => BuiltinOp::BitParity,
                    "next_power_of_two" => BuiltinOp::NextPowerOfTwo,
                    "swap_bytes" => BuiltinOp::SwapBytes,
                    "reverse_bits" => BuiltinOp::ReverseBits,
                    "isqrt" => BuiltinOp::Isqrt,
                    "saturating_abs" => BuiltinOp::SaturatingAbs,
                    _ => BuiltinOp::SaturatingNeg,
                };
                Ok((HirExprKind::Builtin { op, args: vec![a] }, TypeId::I64))
            }
            "is_power_of_two" | "is_pow2_or_zero" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                if a.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere i64 (recibido '{}')", a.ty.display_name()),
                    ));
                }
                let op = if callee == "is_pow2_or_zero" {
                    BuiltinOp::IsPow2OrZero
                } else {
                    BuiltinOp::IsPowerOfTwo
                };
                Ok((HirExprKind::Builtin { op, args: vec![a] }, TypeId::Bool))
            }
            "align_up_pow2" | "align_down_pow2" | "is_aligned_pow2" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (x: i64, align: i64)"),
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                let align = self.analyze_expr(&args[1])?;
                if x.ty != TypeId::I64 || align.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (i64, i64)"),
                    ));
                }
                let (op, ret_ty) = match callee {
                    "align_up_pow2" => (BuiltinOp::AlignUpPow2, TypeId::I64),
                    "align_down_pow2" => (BuiltinOp::AlignDownPow2, TypeId::I64),
                    _ => (BuiltinOp::IsAlignedPow2, TypeId::Bool),
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![x, align],
                    },
                    ret_ty,
                ))
            }
            "bit_clear_lsb" | "bit_isolate_lsb" | "bit_trailing_mask" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64"),
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                if x.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!("{callee} requiere i64 (recibido '{}')", x.ty.display_name()),
                    ));
                }
                let op = match callee {
                    "bit_clear_lsb" => BuiltinOp::BitClearLsb,
                    "bit_isolate_lsb" => BuiltinOp::BitIsolateLsb,
                    _ => BuiltinOp::BitTrailingMask,
                };
                Ok((HirExprKind::Builtin { op, args: vec![x] }, TypeId::I64))
            }
            "f64_to_bits_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_to_bits_i64 espera 1 argumento f64",
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                if x.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "f64_to_bits_i64 requiere f64 (recibido '{}')",
                            x.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::F64ToBitsI64,
                        args: vec![x],
                    },
                    TypeId::I64,
                ))
            }
            "f64_from_bits_i64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_from_bits_i64 espera 1 argumento i64",
                    ));
                }
                let bits = self.analyze_expr(&args[0])?;
                if bits.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "f64_from_bits_i64 requiere i64 (recibido '{}')",
                            bits.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::F64FromBitsI64,
                        args: vec![bits],
                    },
                    TypeId::F64,
                ))
            }
            "f64_signbit" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "f64_signbit espera 1 argumento f64",
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                if x.ty != TypeId::F64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "f64_signbit requiere f64 (recibido '{}')",
                            x.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::F64Signbit,
                        args: vec![x],
                    },
                    TypeId::Bool,
                ))
            }
            "str_is_ascii_binary" | "str_dedup_chars" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento String"),
                    ));
                }
                let s = self.analyze_expr(&args[0])?;
                if s.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere String (recibido '{}')",
                            s.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = if callee == "str_is_ascii_binary" {
                    (BuiltinOp::StrIsAsciiBinary, TypeId::Bool)
                } else {
                    (BuiltinOp::StrDedupChars, TypeId::String)
                };
                Ok((HirExprKind::Builtin { op, args: vec![s] }, ret_ty))
            }
            "list_sliding_sum_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sliding_sum_i64 espera 2 argumentos (List<i64>, i64)",
                    ));
                }
                let xs = self.analyze_expr(&args[0])?;
                let window = self.analyze_expr(&args[1])?;
                if xs.ty != TypeId::ListI64 || window.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_sliding_sum_i64 requiere (List<i64>, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListSlidingSumI64,
                        args: vec![xs, window],
                    },
                    TypeId::ListI64,
                ))
            }
            "list_zip_diff_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_diff_i64 espera 2 argumentos (List<i64>, List<i64>)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::ListI64 || b.ty != TypeId::ListI64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "list_zip_diff_i64 requiere (List<i64>, List<i64>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::ListZipDiffI64,
                        args: vec![a, b],
                    },
                    TypeId::ListI64,
                ))
            }
            "map_has_all_keys_str" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_has_all_keys_str espera 2 argumentos (Map<String, String>, List<String>)",
                    ));
                }
                let m = self.analyze_expr(&args[0])?;
                let keys = self.analyze_expr(&args[1])?;
                if m.ty != TypeId::MapStringString || keys.ty != TypeId::ListString {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "map_has_all_keys_str requiere (Map<String, String>, List<String>)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::MapHasAllKeysStr,
                        args: vec![m, keys],
                    },
                    TypeId::Bool,
                ))
            }
            "bytes_index_of" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_index_of espera 2 argumentos (Bytes, Bytes)",
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                let needle = self.analyze_expr(&args[1])?;
                if data.ty != TypeId::Bytes || needle.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_index_of requiere (Bytes, Bytes)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesIndexOf,
                        args: vec![data, needle],
                    },
                    TypeId::I64,
                ))
            }
            "bytes_crc16_ccitt" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_crc16_ccitt espera 1 argumento Bytes",
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                if data.ty != TypeId::Bytes {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "bytes_crc16_ccitt requiere Bytes (recibido '{}')",
                            data.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesCrc16Ccitt,
                        args: vec![data],
                    },
                    TypeId::I64,
                ))
            }
            "bit_and" | "bit_or" | "bit_xor" | "shl" | "shr" | "sar" | "bit_get" | "bit_set"
            | "bit_clear" | "bit_toggle" | "rotate_left" | "rotate_right" | "saturating_add"
            | "saturating_sub" | "saturating_mul" | "saturating_pow" | "wrapping_add"
            | "wrapping_sub" | "wrapping_mul" | "wrapping_pow" | "pow_i64" | "midpoint"
            | "midpoint_ceil" | "div_euclid" | "rem_euclid" | "abs_diff" | "next_multiple_of"
            | "div_ceil" | "div_floor" | "sign_extend" | "zero_extend" | "gcd_i64" | "lcm_i64" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (i64, i64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::I64 || b.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (i64, i64)"),
                    ));
                }
                let op = match callee {
                    "bit_and" => BuiltinOp::BitAnd,
                    "bit_or" => BuiltinOp::BitOr,
                    "bit_xor" => BuiltinOp::BitXor,
                    "shl" => BuiltinOp::Shl,
                    "shr" => BuiltinOp::Shr,
                    "sar" => BuiltinOp::Sar,
                    "bit_get" => BuiltinOp::BitGet,
                    "bit_set" => BuiltinOp::BitSet,
                    "bit_clear" => BuiltinOp::BitClear,
                    "bit_toggle" => BuiltinOp::BitToggle,
                    "rotate_left" => BuiltinOp::RotateLeft,
                    "rotate_right" => BuiltinOp::RotateRight,
                    "saturating_add" => BuiltinOp::SaturatingAdd,
                    "saturating_sub" => BuiltinOp::SaturatingSub,
                    "saturating_mul" => BuiltinOp::SaturatingMul,
                    "saturating_pow" => BuiltinOp::SaturatingPow,
                    "wrapping_add" => BuiltinOp::WrappingAdd,
                    "wrapping_sub" => BuiltinOp::WrappingSub,
                    "wrapping_mul" => BuiltinOp::WrappingMul,
                    "wrapping_pow" => BuiltinOp::WrappingPow,
                    "pow_i64" => BuiltinOp::PowI64,
                    "midpoint" => BuiltinOp::Midpoint,
                    "midpoint_ceil" => BuiltinOp::MidpointCeil,
                    "div_euclid" => BuiltinOp::DivEuclid,
                    "rem_euclid" => BuiltinOp::RemEuclid,
                    "abs_diff" => BuiltinOp::AbsDiff,
                    "next_multiple_of" => BuiltinOp::NextMultipleOf,
                    "div_ceil" => BuiltinOp::DivCeil,
                    "sign_extend" => BuiltinOp::SignExtend,
                    "zero_extend" => BuiltinOp::ZeroExtend,
                    "gcd_i64" => BuiltinOp::GcdI64,
                    "lcm_i64" => BuiltinOp::LcmI64,
                    _ => BuiltinOp::DivFloor,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::I64,
                ))
            }
            "is_multiple_of" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_multiple_of espera 2 argumentos (i64, i64)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::I64 || b.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "is_multiple_of requiere (i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::IsMultipleOf,
                        args: vec![a, b],
                    },
                    TypeId::Bool,
                ))
            }
            "bit_extract" | "bit_extract_signed" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 3 argumentos (i64, i64, i64)"),
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                let off = self.analyze_expr(&args[1])?;
                let len = self.analyze_expr(&args[2])?;
                if x.ty != TypeId::I64 || off.ty != TypeId::I64 || len.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (i64, i64, i64)"),
                    ));
                }
                let op = if callee == "bit_extract_signed" {
                    BuiltinOp::BitExtractSigned
                } else {
                    BuiltinOp::BitExtract
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![x, off, len],
                    },
                    TypeId::I64,
                ))
            }
            "checked_mul_add" => {
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "checked_mul_add espera 3 argumentos (i64, i64, i64)",
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                let c = self.analyze_expr(&args[2])?;
                if a.ty != TypeId::I64 || b.ty != TypeId::I64 || c.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "checked_mul_add requiere (i64, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::CheckedMulAdd,
                        args: vec![a, b, c],
                    },
                    TypeId::I64,
                ))
            }
            "bit_replace" => {
                if args.len() != 4 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_replace espera 4 argumentos (i64, i64, i64, i64)",
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                let off = self.analyze_expr(&args[1])?;
                let width = self.analyze_expr(&args[2])?;
                let val = self.analyze_expr(&args[3])?;
                if x.ty != TypeId::I64
                    || off.ty != TypeId::I64
                    || width.ty != TypeId::I64
                    || val.ty != TypeId::I64
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bit_replace requiere (i64, i64, i64, i64)",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BitReplace,
                        args: vec![x, off, width, val],
                    },
                    TypeId::I64,
                ))
            }
            "checked_add" | "checked_sub" | "checked_mul" | "checked_div" | "checked_rem"
            | "checked_shl" | "checked_shr" | "checked_pow" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (i64, i64)"),
                    ));
                }
                let a = self.analyze_expr(&args[0])?;
                let b = self.analyze_expr(&args[1])?;
                if a.ty != TypeId::I64 || b.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} requiere (i64, i64)"),
                    ));
                }
                let op = match callee {
                    "checked_add" => BuiltinOp::CheckedAdd,
                    "checked_sub" => BuiltinOp::CheckedSub,
                    "checked_mul" => BuiltinOp::CheckedMul,
                    "checked_div" => BuiltinOp::CheckedDiv,
                    "checked_rem" => BuiltinOp::CheckedRem,
                    "checked_shl" => BuiltinOp::CheckedShl,
                    "checked_shr" => BuiltinOp::CheckedShr,
                    _ => BuiltinOp::CheckedPow,
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![a, b],
                    },
                    TypeId::OptionI64,
                ))
            }
            "to_u8" | "to_u16" | "to_u32" | "to_u64" | "to_i8" | "to_i16" | "to_i32" | "to_i64"
            | "as_u8_wrap" | "as_u16_wrap" | "as_u32_wrap" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento entero"),
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                if !x.ty.is_int() {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere un tipo entero (recibido '{}')",
                            x.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = match callee {
                    "to_u8" => (BuiltinOp::ToU8, TypeId::U8),
                    "to_u16" => (BuiltinOp::ToU16, TypeId::U16),
                    "to_u32" => (BuiltinOp::ToU32, TypeId::U32),
                    "to_u64" => (BuiltinOp::ToU64, TypeId::U64),
                    "to_i8" => (BuiltinOp::ToI8, TypeId::I8),
                    "to_i16" => (BuiltinOp::ToI16, TypeId::I16),
                    "to_i32" => (BuiltinOp::ToI32, TypeId::I32),
                    "to_i64" => (BuiltinOp::ToI64, TypeId::I64),
                    "as_u8_wrap" => (BuiltinOp::AsU8Wrap, TypeId::U8),
                    "as_u16_wrap" => (BuiltinOp::AsU16Wrap, TypeId::U16),
                    _ => (BuiltinOp::AsU32Wrap, TypeId::U32),
                };
                Ok((HirExprKind::Builtin { op, args: vec![x] }, ret_ty))
            }
            "to_f32" | "to_f64" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento numérico"),
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                if !(x.ty.is_int() || x.ty.is_float()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere un tipo entero o flotante (recibido '{}')",
                            x.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = if callee == "to_f32" {
                    (BuiltinOp::ToF32, TypeId::F32)
                } else {
                    (BuiltinOp::ToF64, TypeId::F64)
                };
                Ok((HirExprKind::Builtin { op, args: vec![x] }, ret_ty))
            }
            "as_u64_bits" | "as_i64_bits" => {
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 1 argumento i64 o u64"),
                    ));
                }
                let x = self.analyze_expr(&args[0])?;
                if !matches!(x.ty, TypeId::I64 | TypeId::U64) {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "{callee} requiere i64 o u64 (recibido '{}')",
                            x.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = if callee == "as_u64_bits" {
                    (BuiltinOp::AsU64Bits, TypeId::U64)
                } else {
                    (BuiltinOp::AsI64Bits, TypeId::I64)
                };
                Ok((HirExprKind::Builtin { op, args: vec![x] }, ret_ty))
            }
            "bytes_get_u8" | "bytes_read_u16_be" | "bytes_read_u32_be" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("{callee} espera 2 argumentos (Bytes, i64)"),
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                let idx = self.analyze_expr(&args[1])?;
                if data.ty != TypeId::Bytes || idx.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "{callee} requiere (Bytes, i64) (recibido '{}', '{}')",
                            data.ty.display_name(),
                            idx.ty.display_name()
                        ),
                    ));
                }
                let (op, ret_ty) = match callee {
                    "bytes_get_u8" => (BuiltinOp::BytesGetU8, TypeId::U8),
                    "bytes_read_u16_be" => (BuiltinOp::BytesReadU16Be, TypeId::U16),
                    _ => (BuiltinOp::BytesReadU32Be, TypeId::U32),
                };
                Ok((
                    HirExprKind::Builtin {
                        op,
                        args: vec![data, idx],
                    },
                    ret_ty,
                ))
            }
            "bytes_push_u8" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "bytes_push_u8 espera 2 argumentos (Bytes, u8)",
                    ));
                }
                let data = self.analyze_expr(&args[0])?;
                let val = self.analyze_expr_with_hint(&args[1], Some(TypeId::U8))?;
                if data.ty != TypeId::Bytes || val.ty != TypeId::U8 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "bytes_push_u8 requiere (Bytes, u8) (recibido '{}', '{}')",
                            data.ty.display_name(),
                            val.ty.display_name()
                        ),
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::BytesPushU8,
                        args: vec![data, val],
                    },
                    TypeId::Bytes,
                ))
            }
            _ => Err(self.undefined_fn_error(span, callee)),
        }
    }

    #[inline(never)]
    fn analyze_builtin_call_async(
        &mut self,
        callee: &str,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        match callee {
            "async_yield" => {
                if !args.is_empty() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "async_yield no espera argumentos",
                    ));
                }
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::AsyncYield,
                        args: Vec::new(),
                    },
                    TypeId::FutureUnit,
                ))
            }
            "async_join2" => {
                if args.len() != 2 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "async_join2 espera 2 argumentos (Future<A>, Future<B>)",
                    ));
                }
                let ha = self.analyze_expr(&args[0])?;
                let hb = self.analyze_expr(&args[1])?;
                let Some(ta) = ha.ty.future_inner() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "async_join2 requiere Future<A> como primer argumento (recibido '{}')",
                            ha.ty.display_name()
                        ),
                    ));
                };
                let Some(tb) = hb.ty.future_inner() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[1].span,
                        format!(
                            "async_join2 requiere Future<B> como segundo argumento (recibido '{}')",
                            hb.ty.display_name()
                        ),
                    ));
                };
                let tuple_sid = self.intern_tuple_struct(&[ta, tb], span);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::AsyncJoin2,
                        args: vec![ha, hb],
                    },
                    TypeId::FutureStruct(tuple_sid),
                ))
            }
            "async_http_get" => {
                if !self.policy.allowed_capabilities.contains(&Effect::Net) {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "async_http_get requiere capacidad 'net' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara network.allowed_hosts en manifest.json y 'capability net;'"));
                }
                if args.len() != 1 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "async_http_get espera 1 argumento String (url)",
                    ));
                }
                let hu = self.analyze_expr(&args[0])?;
                if hu.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        args[0].span,
                        format!(
                            "async_http_get requiere URL String (recibido '{}')",
                            hu.ty.display_name()
                        ),
                    ));
                }
                self.inferred_effects.insert(Effect::Net);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::AsyncHttpGet,
                        args: vec![hu],
                    },
                    TypeId::FutureResultString,
                ))
            }
            "async_tcp_roundtrip" => {
                if !self.policy.allowed_capabilities.contains(&Effect::Net) {
                    return Err(Diagnostic::error(
                        "NX500",
                        span,
                        "async_tcp_roundtrip requiere capacidad 'net' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara network.allowed_hosts en manifest.json y 'capability net;'"));
                }
                if args.len() != 3 {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        "async_tcp_roundtrip espera 3 argumentos (host: String, port: i64, payload: String)",
                    ));
                }
                let hh = self.analyze_expr(&args[0])?;
                let hp = self.analyze_expr(&args[1])?;
                let hl = self.analyze_expr(&args[2])?;
                if hh.ty != TypeId::String || hp.ty != TypeId::I64 || hl.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "async_tcp_roundtrip requiere (String, i64, String) (recibido '{}', '{}', '{}')",
                            hh.ty.display_name(),
                            hp.ty.display_name(),
                            hl.ty.display_name()
                        ),
                    ));
                }
                self.inferred_effects.insert(Effect::Net);
                Ok((
                    HirExprKind::Builtin {
                        op: BuiltinOp::AsyncTcpRoundtrip,
                        args: vec![hh, hp, hl],
                    },
                    TypeId::FutureResultString,
                ))
            }
            _ => Err(self.undefined_fn_error(span, callee)),
        }
    }
}

pub(super) const KNOWN_BUILTINS: &[&str] = &[
    "print",
    "len",
    "to_string",
    "abs",
    "abs_f64",
    "sqrt",
    "floor",
    "ceil",
    "trunc",
    "round",
    "copysign_f64",
    "is_nan_f64",
    "is_finite_f64",
    "pow_f64",
    "sin_f64",
    "cos_f64",
    "ln_f64",
    "exp_f64",
    "log10_f64",
    "atan2_f64",
    "hypot_f64",
    "f64_min",
    "f64_max",
    "f64_clamp",
    "lerp_f64",
    "f64_signum",
    "f64_rem_euclid",
    "f64_fract",
    "f64_to_radians",
    "f64_to_degrees",
    "f64_cbrt",
    "f64_log2",
    "f64_exp2",
    "f64_tan",
    "f64_asin",
    "f64_acos",
    "f64_sinh",
    "f64_cosh",
    "f64_tanh",
    "f64_asinh",
    "f64_acosh",
    "f64_atanh",
    "f64_exp_m1",
    "f64_ln_1p",
    "f64_atan",
    "f64_mul_add",
    "f64_is_sign_positive",
    "f64_is_sign_negative",
    "f64_is_infinite",
    "f64_is_subnormal",
    "f64_classify_str",
    "f64_recip",
    "f64_next_up",
    "f64_next_down",
    "f64_lerp_inv",
    "f64_smoothstep",
    "f64_is_normal",
    "f64_hypot",
    "f64_log1p",
    "f64_expm1",
    "f64_fma",
    "f64_div_euclid",
    "f64_midpoint",
    "i64_to_f64",
    "f64_to_i64",
    "f64_to_i64_checked",
    "i64_to_hex",
    "i64_to_bin",
    "parse_i64_radix",
    "pow_i64",
    "signum",
    "midpoint",
    "midpoint_ceil",
    "div_euclid",
    "rem_euclid",
    "is_power_of_two",
    "is_pow2_or_zero",
    "align_up_pow2",
    "align_down_pow2",
    "is_aligned_pow2",
    "bit_clear_lsb",
    "bit_isolate_lsb",
    "bit_trailing_mask",
    "f64_to_bits_i64",
    "f64_from_bits_i64",
    "f64_signbit",
    "str_is_ascii_binary",
    "str_dedup_chars",
    "list_sliding_sum_i64",
    "list_zip_diff_i64",
    "map_has_all_keys_str",
    "bytes_index_of",
    "bytes_crc16_ccitt",
    "ilog2",
    "ilog2_ceil",
    "ilog10",
    "bit_parity",
    "next_power_of_two",
    "abs_diff",
    "swap_bytes",
    "reverse_bits",
    "isqrt",
    "saturating_abs",
    "saturating_neg",
    "checked_rem",
    "leading_ones",
    "trailing_ones",
    "next_multiple_of",
    "min",
    "max",
    "clamp",
    "saturating_add",
    "saturating_sub",
    "saturating_mul",
    "wrapping_add",
    "wrapping_sub",
    "wrapping_mul",
    "checked_add",
    "checked_sub",
    "checked_mul",
    "checked_mul_add",
    "checked_div",
    "contains",
    "trim",
    "to_upper",
    "to_lower",
    "chars_len",
    "str_slice",
    "str_index_of",
    "str_repeat",
    "str_pad_left",
    "str_pad_right",
    "str_lines",
    "str_lines_count",
    "str_capitalize",
    "str_truncate",
    "str_ensure_prefix",
    "str_ensure_suffix",
    "str_between",
    "str_rsplit_n",
    "str_remove_matches",
    "str_common_prefix",
    "str_wrap_words",
    "str_chars",
    "str_split_whitespace",
    "str_replace_first",
    "str_trim_start",
    "str_trim_end",
    "str_count",
    "str_strip_prefix",
    "str_strip_suffix",
    "str_is_ascii",
    "str_reverse",
    "str_is_empty",
    "str_trim_matches",
    "str_split_once",
    "str_rsplit_once",
    "split",
    "join",
    "replace",
    "append",
    "list_slice",
    "list_concat",
    "list_take",
    "list_drop",
    "list_first",
    "list_last",
    "list_contains",
    "list_dedup",
    "list_unique_count",
    "list_chunk",
    "list_window_sum",
    "list_enumerate",
    "list_partition_count",
    "list_flatten_str",
    "list_interleave",
    "list_prefix_sum_i64",
    "list_join_i64",
    "list_running_max_i64",
    "list_dedup_adjacent_str",
    "list_running_min_i64",
    "list_frequencies_str",
    "list_sum_i64",
    "list_sum_f64",
    "list_min_i64",
    "list_max_i64",
    "list_min_f64",
    "list_max_f64",
    "list_count",
    "list_index_of",
    "list_range",
    "list_sort_desc",
    "list_zip_str",
    "list_map",
    "list_filter",
    "list_fold",
    "list_any",
    "list_all",
    "list_find",
    "map_keys",
    "map_values",
    "map_remove",
    "map_contains_key",
    "map_get_or",
    "map_merge",
    "map_is_empty",
    "map_filter_values",
    "map_invert_str",
    "map_entries",
    "map_from_pairs",
    "map_filter_keys_prefix",
    "map_count_values_ge",
    "map_update_add_i64",
    "map_sum_values_i64",
    "map_keys_sorted_by_val_i64",
    "map_filter_min_i64",
    "str_common_suffix",
    "str_escape_json",
    "list_argmax_i64",
    "list_argmin_i64",
    "list_median_i64",
    "list_window_max_i64",
    "list_window_min_i64",
    "list_percentile_i64",
    "list_rotate_left_i64",
    "list_dot_i64",
    "list_rotate_right_i64",
    "list_gcd_i64",
    "list_lcm_i64",
    "list_is_sorted_i64",
    "list_is_strictly_sorted_i64",
    "list_unique_i64",
    "list_count_gt_i64",
    "list_zip_sum_i64",
    "list_all_unique_i64",
    "list_deltas_i64",
    "map_filter_max_i64",
    "map_filter_keys_suffix",
    "map_pick_keys_str",
    "map_omit_keys_str",
    "map_merge_sum_i64",
    "map_rename_key_str",
    "map_filter_values_gt_i64",
    "map_diff_keys_str",
    "map_intersect_keys_str",
    "map_count_values_gt_i64",
    "str_indent_lines",
    "str_dedent_lines",
    "str_strip_ansi",
    "str_pad_center",
    "str_slugify",
    "str_levenshtein",
    "str_camel_to_snake",
    "str_snake_to_camel",
    "str_is_numeric",
    "str_hamming",
    "str_truncate_words",
    "str_is_ascii_alnum",
    "str_collapse_spaces",
    "str_count_words",
    "str_reverse_words",
    "str_is_ascii_hex",
    "sort",
    "reverse",
    "starts_with",
    "ends_with",
    "parse_i64",
    "parse_f64",
    "parse_bool",
    "is_some",
    "is_none",
    "is_ok",
    "is_err",
    "unwrap_or",
    "input_value",
    "clear_input",
    "channel",
    "channel_str",
    "chan_send",
    "chan_try_send",
    "chan_recv",
    "chan_try_recv",
    "chan_select_recv",
    "chan_len",
    "chan_is_closed",
    "chan_close",
    "cancel_token",
    "cancel_child",
    "cancel",
    "is_cancelled",
    "bytes_new",
    "bytes_from_str",
    "bytes_to_str",
    "bytes_to_hex",
    "bytes_from_hex",
    "bytes_push",
    "bytes_get",
    "bytes_slice",
    "bytes_concat",
    "bytes_xor",
    "bytes_starts_with",
    "bytes_ends_with",
    "bytes_eq",
    "bytes_repeat",
    "bytes_find",
    "bytes_reverse",
    "bytes_pad_left",
    "bytes_count_byte",
    "bytes_slice_eq",
    "bytes_chunks_hex",
    "bytes_starts_with_hex",
    "bytes_hamming_distance",
    "bytes_ends_with_hex",
    "bytes_xor_hex",
    "bytes_trim_zero_prefix",
    "bytes_crc32",
    "bytes_trim_zero_suffix",
    "bytes_adler32",
    "bytes_is_utf8",
    "bytes_fnv1a_64",
    "bytes_fnv1a64",
    "bytes_to_base64",
    "bytes_from_base64",
    "bytes_to_base64url",
    "bytes_from_base64url",
    "bytes_xor_repeat",
    "bytes_rle_encode",
    "bytes_rle_decode",
    "to_u8",
    "to_u16",
    "to_u32",
    "to_u64",
    "to_i8",
    "to_i16",
    "to_i32",
    "to_i64",
    "to_f32",
    "to_f64",
    "as_u8_wrap",
    "as_u16_wrap",
    "as_u32_wrap",
    "as_u64_bits",
    "as_i64_bits",
    "bytes_get_u8",
    "bytes_push_u8",
    "bytes_read_u16_be",
    "bytes_read_u32_be",
    "sha256_hex",
    "bit_and",
    "bit_or",
    "bit_xor",
    "bit_not",
    "count_ones",
    "leading_zeros",
    "trailing_zeros",
    "rotate_left",
    "rotate_right",
    "shl",
    "shr",
    "sar",
    "div_ceil",
    "div_floor",
    "checked_shl",
    "checked_shr",
    "bit_get",
    "bit_set",
    "bit_clear",
    "bit_toggle",
    "bit_mask",
    "bit_extract",
    "bit_extract_signed",
    "bit_replace",
    "checked_pow",
    "saturating_pow",
    "wrapping_pow",
    "sign_extend",
    "zero_extend",
    "gcd_i64",
    "lcm_i64",
    "is_multiple_of",
    "assert",
    "assert_eq",
    "db_put",
    "db_get",
    "http_status",
    "async_yield",
    "async_join2",
    "async_http_get",
    "async_tcp_roundtrip",
    "read_file",
    "write_file",
    "read_stdin",
    "args",
    "clock_now",
    "json_get_str",
    "json_get_i64",
    "json_get_f64",
    "json_get_bool",
    "json_get_raw",
    "to_json",
    "vec4f32_splat",
    "vec4f32_new",
    "vec4f32_add",
    "vec4f32_sub",
    "vec4f32_mul",
    "vec4f32_div",
    "vec4f32_min",
    "vec4f32_max",
    "vec4f32_dot",
    "vec4f32_sum",
    "vec4f32_lane",
    "vec4i64_splat",
    "vec4i64_new",
    "vec4i64_add",
    "vec4i64_sub",
    "vec4i64_mul",
    "vec4i64_dot",
    "vec4i64_sum",
    "vec4i64_lane",
    "vec8u8_splat",
    "vec8u8_from_i64",
    "vec8u8_add_sat",
    "vec8u8_sub_sat",
    "vec8u8_xor",
    "vec8u8_sum",
    "vec8u8_lane",
];
