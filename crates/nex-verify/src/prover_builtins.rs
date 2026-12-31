use super::*;

#[inline(never)]
pub(super) fn eval_rel_builtin(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitNot if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let res_iv = Interval {
                lo: (-a_iv.hi).checked_sub(1)?,
                hi: (-a_iv.lo).checked_sub(1)?,
            };
            let res_lin = a_lin
                .and_then(|al| al.scale(-1))
                .and_then(|neg| neg.add(&LinearExpr::from_const(-1)));
            let final_lin = match res_lin {
                Some(le) => Some(le),
                None => Some(LinearExpr::from_key(state.fresh_key(res_iv))),
            };
            res_iv.fits_i64().then_some((res_iv, final_lin))
        }
        BuiltinOp::CountOnes | BuiltinOp::LeadingZeros | BuiltinOp::TrailingZeros
            if args.len() == 1 && args[0].ty == TypeId::I64 =>
        {
            let (a_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let res_iv = if a_iv.lo == a_iv.hi {
                let c = i64::try_from(a_iv.lo).ok()?;
                let exact = match op {
                    BuiltinOp::CountOnes => i128::from(c.count_ones()),
                    BuiltinOp::LeadingZeros => i128::from(c.leading_zeros()),
                    BuiltinOp::TrailingZeros => i128::from(c.trailing_zeros()),
                    _ => unreachable!(),
                };
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            } else {
                match op {
                    BuiltinOp::CountOnes => {
                        let lo = if a_iv.lo > 0 || a_iv.hi < 0 { 1 } else { 0 };
                        let hi = if a_iv.lo >= 0 { 63 } else { 64 };
                        Interval { lo, hi }
                    }
                    BuiltinOp::LeadingZeros => {
                        if a_iv.hi < 0 {
                            return Some((
                                Interval { lo: 0, hi: 0 },
                                Some(LinearExpr::from_const(0)),
                            ));
                        } else if a_iv.lo >= 0 {
                            let lo_i64 = i64::try_from(a_iv.lo).ok()?;
                            let hi_i64 = i64::try_from(a_iv.hi).ok()?;
                            Interval {
                                lo: i128::from(hi_i64.leading_zeros()),
                                hi: i128::from(lo_i64.leading_zeros()),
                            }
                        } else {
                            Interval { lo: 0, hi: 64 }
                        }
                    }
                    BuiltinOp::TrailingZeros => {
                        let hi = if a_iv.lo > 0 || a_iv.hi < 0 { 63 } else { 64 };
                        Interval { lo: 0, hi }
                    }
                    _ => unreachable!(),
                }
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::RotateLeft | BuiltinOp::RotateRight
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (s_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if s_iv.lo < 0 || s_iv.hi > 63 {
                return None;
            }
            if s_iv.lo == 0 && s_iv.hi == 0 {
                return a_iv.fits_i64().then_some((a_iv, a_lin));
            }
            if a_iv.lo == a_iv.hi && s_iv.lo == s_iv.hi {
                let av = i64::try_from(a_iv.lo).ok()?;
                let sv = u32::try_from(s_iv.lo).ok()?;
                let exact = if op == BuiltinOp::RotateLeft {
                    i128::from((av as u64).rotate_left(sv) as i64)
                } else {
                    i128::from((av as u64).rotate_right(sv) as i64)
                };
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::SaturatingAdd | BuiltinOp::SaturatingSub | BuiltinOp::SaturatingMul
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (raw_lo, raw_hi) = match op {
                BuiltinOp::SaturatingAdd => {
                    (a_iv.lo.checked_add(b_iv.lo)?, a_iv.hi.checked_add(b_iv.hi)?)
                }
                BuiltinOp::SaturatingSub => {
                    (a_iv.lo.checked_sub(b_iv.hi)?, a_iv.hi.checked_sub(b_iv.lo)?)
                }
                BuiltinOp::SaturatingMul => {
                    let p1 = a_iv.lo.checked_mul(b_iv.lo)?;
                    let p2 = a_iv.lo.checked_mul(b_iv.hi)?;
                    let p3 = a_iv.hi.checked_mul(b_iv.lo)?;
                    let p4 = a_iv.hi.checked_mul(b_iv.hi)?;
                    (p1.min(p2).min(p3).min(p4), p1.max(p2).max(p3).max(p4))
                }
                _ => unreachable!(),
            };
            let res_iv = Interval {
                lo: raw_lo.clamp(Interval::I64_MIN, Interval::I64_MAX),
                hi: raw_hi.clamp(Interval::I64_MIN, Interval::I64_MAX),
            };
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            let no_saturation = raw_lo >= Interval::I64_MIN && raw_hi <= Interval::I64_MAX;
            let exact_lin = if no_saturation {
                match op {
                    BuiltinOp::SaturatingAdd => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.add(&bl),
                        _ => None,
                    },
                    BuiltinOp::SaturatingSub => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.sub(&bl),
                        _ => None,
                    },
                    BuiltinOp::SaturatingMul => {
                        if a_iv.lo == a_iv.hi {
                            b_lin.and_then(|bl| bl.scale(a_iv.lo))
                        } else if b_iv.lo == b_iv.hi {
                            a_lin.and_then(|al| al.scale(b_iv.lo))
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            } else {
                None
            };
            let final_lin =
                exact_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
            Some((res_iv, final_lin))
        }
        BuiltinOp::WrappingAdd | BuiltinOp::WrappingSub | BuiltinOp::WrappingMul
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            let (raw_lo, raw_hi) = match op {
                BuiltinOp::WrappingAdd => {
                    (a_iv.lo.checked_add(b_iv.lo)?, a_iv.hi.checked_add(b_iv.hi)?)
                }
                BuiltinOp::WrappingSub => {
                    (a_iv.lo.checked_sub(b_iv.hi)?, a_iv.hi.checked_sub(b_iv.lo)?)
                }
                BuiltinOp::WrappingMul => {
                    let p1 = a_iv.lo.checked_mul(b_iv.lo)?;
                    let p2 = a_iv.lo.checked_mul(b_iv.hi)?;
                    let p3 = a_iv.hi.checked_mul(b_iv.lo)?;
                    let p4 = a_iv.hi.checked_mul(b_iv.hi)?;
                    (p1.min(p2).min(p3).min(p4), p1.max(p2).max(p3).max(p4))
                }
                _ => unreachable!(),
            };
            let no_wrap = raw_lo >= Interval::I64_MIN && raw_hi <= Interval::I64_MAX;
            if no_wrap {
                let res_iv = Interval {
                    lo: raw_lo,
                    hi: raw_hi,
                };
                if res_iv.lo == res_iv.hi {
                    return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
                }
                let exact_lin = match op {
                    BuiltinOp::WrappingAdd => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.add(&bl),
                        _ => None,
                    },
                    BuiltinOp::WrappingSub => match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.sub(&bl),
                        _ => None,
                    },
                    BuiltinOp::WrappingMul => {
                        if a_iv.lo == a_iv.hi {
                            b_lin.and_then(|bl| bl.scale(a_iv.lo))
                        } else if b_iv.lo == b_iv.hi {
                            a_lin.and_then(|al| al.scale(b_iv.lo))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let final_lin =
                    exact_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return Some((res_iv, final_lin));
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let av = i64::try_from(a_iv.lo).ok()?;
                let bv = i64::try_from(b_iv.lo).ok()?;
                let exact = i128::from(match op {
                    BuiltinOp::WrappingAdd => av.wrapping_add(bv),
                    BuiltinOp::WrappingSub => av.wrapping_sub(bv),
                    BuiltinOp::WrappingMul => av.wrapping_mul(bv),
                    _ => unreachable!(),
                });
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::PowI64 if args.len() == 2 && args[0].ty == TypeId::I64 => {
            let (b_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (e_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if e_iv.lo < 0 || e_iv.hi > 62 {
                return None;
            }
            let mut acc_lo = i128::MAX;
            let mut acc_hi = i128::MIN;
            for exp_k in e_iv.lo..=e_iv.hi {
                let k = u32::try_from(exp_k).ok()?;
                let (k_lo, k_hi) = if k == 0 {
                    (1i128, 1i128)
                } else {
                    let p_lo = b_iv.lo.checked_pow(k)?;
                    let p_hi = b_iv.hi.checked_pow(k)?;
                    if k % 2 == 0 {
                        let lo = if b_iv.lo <= 0 && b_iv.hi >= 0 {
                            0
                        } else {
                            p_lo.min(p_hi)
                        };
                        (lo, p_lo.max(p_hi))
                    } else {
                        (p_lo.min(p_hi), p_lo.max(p_hi))
                    }
                };
                let k_iv = Interval { lo: k_lo, hi: k_hi };
                if !k_iv.fits_i64() {
                    return None;
                }
                acc_lo = acc_lo.min(k_lo);
                acc_hi = acc_hi.max(k_hi);
            }
            let res_iv = Interval {
                lo: acc_lo,
                hi: acc_hi,
            };
            let rk = state.fresh_key(res_iv);
            res_iv
                .fits_i64()
                .then_some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Abs if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if a_iv.lo <= Interval::I64_MIN {
                return None;
            }
            if a_iv.lo >= 0 {
                return a_iv.fits_i64().then_some((a_iv, a_lin));
            }
            let abs_lo = if a_iv.lo <= 0 && a_iv.hi >= 0 {
                0
            } else {
                a_iv.lo.abs().min(a_iv.hi.abs())
            };
            let abs_hi = a_iv.lo.abs().max(a_iv.hi.abs());
            let res_iv = Interval {
                lo: abs_lo,
                hi: abs_hi,
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if a_iv.hi <= 0 {
                let neg_lin = a_lin.and_then(|al| al.scale(-1));
                let final_lin =
                    neg_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return Some((res_iv, final_lin));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // Sound universal properties of abs(a): abs(a) >= a  AND  abs(a) >= -a
                if let Some(d1) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d1);
                }
                if let Some(neg_al) = al.scale(-1) {
                    if let Some(d2) = neg_al.sub(&rlin) {
                        state.assume_linear_le_zero(&d2);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::Min | BuiltinOp::Max if args.len() == 2 && args[0].ty == TypeId::I64 => {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let a_le_b = a_iv.hi <= b_iv.lo
                || match (&a_lin, &b_lin) {
                    (Some(al), Some(bl)) => al
                        .sub(bl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if a_le_b {
                return if op == BuiltinOp::Min {
                    a_iv.fits_i64().then_some((a_iv, a_lin))
                } else {
                    b_iv.fits_i64().then_some((b_iv, b_lin))
                };
            }
            let b_le_a = b_iv.hi <= a_iv.lo
                || match (&a_lin, &b_lin) {
                    (Some(al), Some(bl)) => bl
                        .sub(al)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if b_le_a {
                return if op == BuiltinOp::Min {
                    b_iv.fits_i64().then_some((b_iv, b_lin))
                } else {
                    a_iv.fits_i64().then_some((a_iv, a_lin))
                };
            }
            let res_iv = if op == BuiltinOp::Min {
                Interval {
                    lo: a_iv.lo.min(b_iv.lo),
                    hi: a_iv.hi.min(b_iv.hi),
                }
            } else {
                Interval {
                    lo: a_iv.lo.max(b_iv.lo),
                    hi: a_iv.hi.max(b_iv.hi),
                }
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                if op == BuiltinOp::Min {
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if let Some(d) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d);
                }
            }
            if let Some(bl) = b_lin {
                if op == BuiltinOp::Min {
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if let Some(d) = bl.sub(&rlin) {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::Clamp if args.len() == 3 && args[0].ty == TypeId::I64 => {
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (lo_iv, lo_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (hi_iv, hi_lin) =
                eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            let lo_le_hi = lo_iv.hi <= hi_iv.lo
                || match (&lo_lin, &hi_lin) {
                    (Some(ll), Some(hl)) => ll
                        .sub(hl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if !lo_le_hi {
                return None;
            }
            let x_le_lo = x_iv.hi <= lo_iv.lo
                || match (&x_lin, &lo_lin) {
                    (Some(xl), Some(ll)) => xl
                        .sub(ll)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if x_le_lo {
                return lo_iv.fits_i64().then_some((lo_iv, lo_lin));
            }
            let x_ge_hi = x_iv.lo >= hi_iv.hi
                || match (&x_lin, &hi_lin) {
                    (Some(xl), Some(hl)) => hl
                        .sub(xl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if x_ge_hi {
                return hi_iv.fits_i64().then_some((hi_iv, hi_lin));
            }
            let lo_le_x = lo_iv.hi <= x_iv.lo
                || match (&lo_lin, &x_lin) {
                    (Some(ll), Some(xl)) => ll
                        .sub(xl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            let x_le_hi = x_iv.hi <= hi_iv.lo
                || match (&x_lin, &hi_lin) {
                    (Some(xl), Some(hl)) => xl
                        .sub(hl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0),
                    _ => false,
                };
            if lo_le_x && x_le_hi {
                return x_iv.fits_i64().then_some((x_iv, x_lin));
            }
            let res_iv = Interval {
                lo: lo_iv.lo.max(x_iv.lo.min(hi_iv.lo)),
                hi: hi_iv.hi.min(x_iv.hi.max(lo_iv.hi)),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(ll) = lo_lin {
                if let Some(d) = ll.sub(&rlin) {
                    state.assume_linear_le_zero(&d);
                }
            }
            if let Some(hl) = hi_lin {
                if let Some(d) = rlin.sub(&hl) {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::BitAnd
        | BuiltinOp::Shr
        | BuiltinOp::Signum
        | BuiltinOp::Midpoint
        | BuiltinOp::DivEuclid
        | BuiltinOp::RemEuclid => {
            eval_rel_builtin_tier13(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Shl | BuiltinOp::BitOr | BuiltinOp::BitXor => {
            eval_rel_builtin_tier14(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Ilog2 | BuiltinOp::NextPowerOfTwo => {
            eval_rel_builtin_tier15(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::AbsDiff | BuiltinOp::SwapBytes | BuiltinOp::ReverseBits => {
            eval_rel_builtin_tier16(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Isqrt | BuiltinOp::SaturatingAbs | BuiltinOp::SaturatingNeg => {
            eval_rel_builtin_tier17(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::LeadingOnes | BuiltinOp::TrailingOnes | BuiltinOp::NextMultipleOf => {
            eval_rel_builtin_tier18(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::DivCeil | BuiltinOp::DivFloor | BuiltinOp::Sar => {
            eval_rel_builtin_tier19(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitGet | BuiltinOp::BitSet | BuiltinOp::BitClear => {
            eval_rel_builtin_tier20(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitToggle | BuiltinOp::BitMask | BuiltinOp::BitExtract => {
            eval_rel_builtin_tier21(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitReplace | BuiltinOp::WrappingPow => {
            eval_rel_builtin_tier22(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::SignExtend | BuiltinOp::ZeroExtend | BuiltinOp::GcdI64 => {
            eval_rel_builtin_tier23(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::LcmI64 | BuiltinOp::Ilog10 => {
            eval_rel_builtin_tier24(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::Ilog2Ceil | BuiltinOp::MidpointCeil | BuiltinOp::BitParity => {
            eval_rel_builtin_tier25(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitExtractSigned | BuiltinOp::IsPow2OrZero | BuiltinOp::CheckedMulAdd => {
            eval_rel_builtin_tier26(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::AlignUpPow2 | BuiltinOp::AlignDownPow2 | BuiltinOp::IsAlignedPow2 => {
            eval_rel_builtin_tier27(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::BitClearLsb | BuiltinOp::BitIsolateLsb | BuiltinOp::BitTrailingMask => {
            eval_rel_builtin_tier28(op, args, state, fn_map, proved, all_loops_terminating)
        }
        BuiltinOp::ToU8
        | BuiltinOp::ToU16
        | BuiltinOp::ToU32
        | BuiltinOp::ToU64
        | BuiltinOp::ToI8
        | BuiltinOp::ToI16
        | BuiltinOp::ToI32
        | BuiltinOp::ToI64
        | BuiltinOp::AsU8Wrap
        | BuiltinOp::AsU16Wrap
        | BuiltinOp::AsU32Wrap => {
            eval_rel_builtin_tier29(op, args, state, fn_map, proved, all_loops_terminating)
        }
        _ => None,
    }
}

#[inline(never)]
fn known_bits_from_interval(iv: Interval) -> (u64, u64) {
    if !iv.fits_i64() {
        return (0, 0);
    }
    if iv.lo == iv.hi {
        let v = iv.lo as i64 as u64;
        return (v, !v);
    }
    if (iv.lo >= 0 && iv.hi >= 0) || (iv.lo < 0 && iv.hi < 0) {
        let lo_u = iv.lo as i64 as u64;
        let hi_u = iv.hi as i64 as u64;
        let diff = lo_u ^ hi_u;
        let prefix_len = diff.leading_zeros();
        if prefix_len > 0 && prefix_len < 64 {
            let common_mask = !0u64 << (64 - prefix_len);
            return (lo_u & common_mask, (!lo_u) & common_mask);
        }
    }
    (0, 0)
}

#[inline(never)]
fn eval_rel_builtin_tier20(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (k_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    // Soundness: bit_get/bit_set/bit_clear trap NX300 unless 0 <= idx <= 63
    if !a_iv.fits_i64() || k_iv.lo < 0 || k_iv.hi > 63 {
        return None;
    }
    let (mut known_ones, mut known_zeros) = known_bits_from_interval(a_iv);
    if let Some(ref al) = a_lin {
        if al.constant == 0 && al.coeffs.len() == 1 {
            if let Some((&sk, &1)) = al.coeffs.iter().next() {
                if let Some(&(so, sz)) = state.sym_bits.get(&sk) {
                    known_ones |= so;
                    known_zeros |= sz;
                }
            }
        }
    }
    match op {
        BuiltinOp::BitGet => {
            eval_rel_bit_get_core(a_iv, a_lin.as_ref(), k_iv, known_ones, known_zeros, state)
        }
        BuiltinOp::BitSet => {
            if a_iv.lo == a_iv.hi && k_iv.lo == k_iv.hi {
                let exact = ((a_iv.lo as i64 as u64) | (1u64 << (k_iv.lo as u32))) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if k_iv.lo == k_iv.hi {
                let k = k_iv.lo as u32;
                let mask = 1u64 << k;
                // Idempotence: bit k already known 1 => bit_set(a, k) == a
                if (known_ones & mask) != 0 {
                    return Some((a_iv, a_lin));
                }
                let new_ones = known_ones | mask;
                let new_zeros = known_zeros & !mask;
                if k < 63 {
                    let delta = 1i128 << k;
                    let was_zero = (known_zeros & mask) != 0;
                    let res_iv = if was_zero {
                        Interval {
                            lo: a_iv.lo + delta,
                            hi: a_iv.hi + delta,
                        }
                    } else if a_iv.lo >= 0 {
                        Interval {
                            lo: a_iv.lo.max(delta),
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    } else {
                        Interval {
                            lo: a_iv.lo,
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    };
                    if !res_iv.fits_i64() {
                        return None;
                    }
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    state.sym_bits.insert(rk, (new_ones, new_zeros));
                    if let Some(al) = a_lin {
                        if was_zero {
                            // Exact equality: rk == al + 2^k
                            if let Some(al_plus) = al.add(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_plus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_plus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else {
                            // Monotonic bounds: al <= rk <= al + 2^k
                            if let Some(d1) = al.sub(&rlin) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = rlin
                                .sub(&al)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                // k == 63: sets sign bit => result strictly negative [-2^63, -1]
                let res_iv = Interval {
                    lo: Interval::I64_MIN,
                    hi: -1,
                };
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (new_ones, new_zeros));
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if k_iv.hi < 63 && a_iv.lo >= 0 {
                Interval {
                    lo: a_iv.lo,
                    hi: (a_iv.hi + (1i128 << (k_iv.hi as u32))).min(Interval::I64_MAX),
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitClear => {
            if a_iv.lo == a_iv.hi && k_iv.lo == k_iv.hi {
                let exact = ((a_iv.lo as i64 as u64) & !(1u64 << (k_iv.lo as u32))) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if k_iv.lo == k_iv.hi {
                let k = k_iv.lo as u32;
                let mask = 1u64 << k;
                // Idempotence: bit k already known 0 => bit_clear(a, k) == a
                if (known_zeros & mask) != 0 {
                    return Some((a_iv, a_lin));
                }
                let new_ones = known_ones & !mask;
                let new_zeros = known_zeros | mask;
                if k < 63 {
                    let delta = 1i128 << k;
                    let was_one = (known_ones & mask) != 0;
                    let res_iv = if was_one {
                        Interval {
                            lo: a_iv.lo - delta,
                            hi: a_iv.hi - delta,
                        }
                    } else if a_iv.lo >= 0 {
                        Interval {
                            lo: (a_iv.lo - delta).max(0),
                            hi: a_iv.hi,
                        }
                    } else {
                        Interval {
                            lo: (a_iv.lo - delta).max(Interval::I64_MIN),
                            hi: a_iv.hi,
                        }
                    };
                    if !res_iv.fits_i64() {
                        return None;
                    }
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    state.sym_bits.insert(rk, (new_ones, new_zeros));
                    if let Some(al) = a_lin {
                        if was_one {
                            // Exact equality: rk == al - 2^k
                            if let Some(al_minus) = al.sub(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_minus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_minus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else {
                            // Monotonic bounds: al - 2^k <= rk <= al
                            if let Some(d1) = rlin.sub(&al) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = al
                                .sub(&rlin)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                // k == 63: clears sign bit => non-negative [0, 2^63 - 1]
                let res_iv = Interval {
                    lo: 0,
                    hi: Interval::I64_MAX,
                };
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (new_ones, new_zeros));
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if k_iv.hi < 63 && a_iv.lo >= 0 {
                Interval {
                    lo: (a_iv.lo - (1i128 << (k_iv.hi as u32))).max(0),
                    hi: a_iv.hi,
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn single_sym_key(lin: Option<&LinearExpr>) -> Option<SymKey> {
    let al = lin?;
    if al.constant == 0 && al.coeffs.len() == 1 {
        if let Some((&sk, &1)) = al.coeffs.iter().next() {
            return Some(sk);
        }
    }
    None
}

#[inline(never)]
fn known_bits_of_val(iv: Interval, lin: Option<&LinearExpr>, state: &RelState) -> (u64, u64) {
    let (mut ones, mut zeros) = known_bits_from_interval(iv);
    if let Some(sk) = single_sym_key(lin) {
        if let Some(&(so, sz)) = state.sym_bits.get(&sk) {
            ones |= so;
            zeros |= sz;
        }
    }
    (ones, zeros)
}

#[inline(never)]
fn eval_rel_bit_get_core(
    a_iv: Interval,
    a_lin: Option<&LinearExpr>,
    k_iv: Interval,
    known_ones: u64,
    known_zeros: u64,
    state: &mut RelState,
) -> Option<(Interval, Option<LinearExpr>)> {
    if !a_iv.fits_i64() || k_iv.lo < 0 || k_iv.hi > 63 {
        return None;
    }
    if k_iv.lo == k_iv.hi {
        let k = k_iv.lo as u32;
        let mask = 1u64 << k;
        if (known_ones & mask) != 0 {
            return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
        }
        if (known_zeros & mask) != 0 {
            return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
        }
        if let Some(sk) = single_sym_key(a_lin) {
            let mut cur_sk = sk;
            for _ in 0..8 {
                let Some(rec) = state.sym_replace.get(&cur_sk).cloned() else {
                    break;
                };
                if k >= rec.off && k < rec.off + rec.width {
                    if rec.width == 1 && rec.val_iv.lo >= 0 && rec.val_iv.hi <= 1 {
                        return Some((rec.val_iv, rec.val_lin));
                    }
                    break;
                }
                if let Some(bsk) = single_sym_key(rec.base_lin.as_ref()) {
                    cur_sk = bsk;
                } else {
                    break;
                }
            }
            if let Some(&bk) = state.sym_bit_get.get(&(cur_sk, k)) {
                return Some((Interval { lo: 0, hi: 1 }, Some(LinearExpr::from_key(bk))));
            }
            if let Some((prev_k, _, orig_lin)) = state.sym_toggle_inv.get(&cur_sk).cloned() {
                if prev_k.coeffs.is_empty() && prev_k.constant == i128::from(k) {
                    if let Some(orig_sk) = single_sym_key(Some(&orig_lin)) {
                        let orig_bk = match state.sym_bit_get.get(&(orig_sk, k)).copied() {
                            Some(existing) => existing,
                            None => {
                                let bk = state.fresh_key(Interval { lo: 0, hi: 1 });
                                state.sym_bits.insert(bk, (0, !1u64));
                                state.sym_bit_get.insert((orig_sk, k), bk);
                                bk
                            }
                        };
                        let comp = LinearExpr::from_const(1).sub(&LinearExpr::from_key(orig_bk));
                        return Some((Interval { lo: 0, hi: 1 }, comp));
                    }
                }
            }
            let res_iv = Interval { lo: 0, hi: 1 };
            let rk = state.fresh_key(res_iv);
            state.sym_bits.insert(rk, (0, !1u64));
            state.sym_bit_get.insert((cur_sk, k), rk);
            return Some((res_iv, Some(LinearExpr::from_key(rk))));
        }
    }
    let res_iv = Interval { lo: 0, hi: 1 };
    let rk = state.fresh_key(res_iv);
    state.sym_bits.insert(rk, (0, !1u64));
    Some((res_iv, Some(LinearExpr::from_key(rk))))
}

#[inline(never)]
fn eval_rel_builtin_tier21(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitToggle => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (k_iv, k_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_toggle traps NX300 unless 0 <= k <= 63
            if !a_iv.fits_i64() || k_iv.lo < 0 || k_iv.hi > 63 {
                return None;
            }
            // Involution: bit_toggle(bit_toggle(x, k), k) == x (constant or symbolic k)
            if let Some(sk) = single_sym_key(a_lin.as_ref()) {
                if let Some((prev_k_lin, orig_iv, orig_lin)) =
                    state.sym_toggle_inv.get(&sk).cloned()
                {
                    let same_k = match &k_lin {
                        Some(kl) => {
                            *kl == prev_k_lin
                                || kl
                                    .sub(&prev_k_lin)
                                    .and_then(|d| d.bound_in(state))
                                    .is_some_and(|iv| iv.lo == 0 && iv.hi == 0)
                        }
                        None => false,
                    };
                    if same_k {
                        return Some((orig_iv, Some(orig_lin)));
                    }
                }
            }
            if a_iv.lo == a_iv.hi && k_iv.lo == k_iv.hi {
                let exact = ((a_iv.lo as i64 as u64) ^ (1u64 << (k_iv.lo as u32))) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            let (known_ones, known_zeros) = known_bits_of_val(a_iv, a_lin.as_ref(), state);
            if k_iv.lo == k_iv.hi {
                let k = k_iv.lo as u32;
                let mask = 1u64 << k;
                let was_one = (known_ones & mask) != 0;
                let was_zero = (known_zeros & mask) != 0;
                let (new_ones, new_zeros) = if was_one {
                    (known_ones & !mask, known_zeros | mask)
                } else if was_zero {
                    (known_ones | mask, known_zeros & !mask)
                } else {
                    (known_ones & !mask, known_zeros & !mask)
                };
                if k < 63 {
                    let delta = 1i128 << k;
                    let res_iv = if was_one {
                        Interval {
                            lo: a_iv.lo - delta,
                            hi: a_iv.hi - delta,
                        }
                    } else if was_zero {
                        Interval {
                            lo: a_iv.lo + delta,
                            hi: a_iv.hi + delta,
                        }
                    } else if a_iv.lo >= 0 {
                        Interval {
                            lo: (a_iv.lo - delta).max(0),
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    } else {
                        Interval {
                            lo: (a_iv.lo - delta).max(Interval::I64_MIN),
                            hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                        }
                    };
                    if !res_iv.fits_i64() {
                        return None;
                    }
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    state.sym_bits.insert(rk, (new_ones, new_zeros));
                    if let Some(al) = a_lin {
                        state.sym_toggle_inv.insert(
                            rk,
                            (LinearExpr::from_const(i128::from(k)), a_iv, al.clone()),
                        );
                        if was_one {
                            if let Some(al_minus) = al.sub(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_minus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_minus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else if was_zero {
                            if let Some(al_plus) = al.add(&LinearExpr::from_const(delta)) {
                                if let Some(d1) = rlin.sub(&al_plus) {
                                    state.assume_linear_le_zero(&d1);
                                }
                                if let Some(d2) = al_plus.sub(&rlin) {
                                    state.assume_linear_le_zero(&d2);
                                }
                            }
                        } else {
                            // al - 2^k <= rk <= al + 2^k
                            if let Some(d1) = al
                                .sub(&rlin)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = rlin
                                .sub(&al)
                                .and_then(|e| e.sub(&LinearExpr::from_const(delta)))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                // k == 63: toggles sign bit
                let res_iv = if was_one {
                    Interval {
                        lo: 0,
                        hi: Interval::I64_MAX,
                    }
                } else if was_zero {
                    Interval {
                        lo: Interval::I64_MIN,
                        hi: -1,
                    }
                } else {
                    Interval::full_i64()
                };
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (new_ones, new_zeros));
                if let Some(al) = a_lin {
                    state
                        .sym_toggle_inv
                        .insert(rk, (LinearExpr::from_const(63), a_iv, al));
                }
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if k_iv.hi < 63 && a_iv.lo >= 0 {
                let delta = 1i128 << (k_iv.hi as u32);
                Interval {
                    lo: (a_iv.lo - delta).max(0),
                    hi: (a_iv.hi + delta).min(Interval::I64_MAX),
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            if let (Some(kl), Some(al)) = (k_lin, a_lin) {
                state.sym_toggle_inv.insert(rk, (kl, a_iv, al));
            }
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitMask => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (n_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_mask traps NX300 unless 0 <= n <= 64
            if n_iv.lo < 0 || n_iv.hi > 64 {
                return None;
            }
            if n_iv.lo == n_iv.hi {
                let n = n_iv.lo as u32;
                let exact = if n == 64 {
                    -1i64
                } else {
                    ((1u64 << n) - 1) as i64
                };
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            let known_ones = if n_iv.lo == 0 {
                0u64
            } else {
                (1u64 << (n_iv.lo as u32)) - 1
            };
            if n_iv.hi <= 63 {
                let lo = (1i128 << (n_iv.lo as u32)) - 1;
                let hi = (1i128 << (n_iv.hi as u32)) - 1;
                let res_iv = Interval { lo, hi };
                let known_zeros = !((1u64 << (n_iv.hi as u32)) - 1);
                let rk = state.fresh_key(res_iv);
                state.sym_bits.insert(rk, (known_ones, known_zeros));
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = Interval {
                lo: -1,
                hi: Interval::I64_MAX,
            };
            let rk = state.fresh_key(res_iv);
            if known_ones != 0 {
                state.sym_bits.insert(rk, (known_ones, 0));
            }
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitExtract => {
            if args.len() != 3
                || args[0].ty != TypeId::I64
                || args[1].ty != TypeId::I64
                || args[2].ty != TypeId::I64
            {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (off_iv, _) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (w_iv, _) = eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_extract traps unless 0 <= off <= 64, 0 <= w <= 64, off + w <= 64
            if !x_iv.fits_i64()
                || off_iv.lo < 0
                || off_iv.hi > 64
                || w_iv.lo < 0
                || w_iv.hi > 64
                || off_iv.hi + w_iv.hi > 64
            {
                return None;
            }
            eval_rel_bit_extract_core(x_iv, x_lin, off_iv, w_iv, state)
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_bit_extract_core(
    x_iv: Interval,
    x_lin: Option<LinearExpr>,
    off_iv: Interval,
    w_iv: Interval,
    state: &mut RelState,
) -> Option<(Interval, Option<LinearExpr>)> {
    if w_iv.lo == 0 && w_iv.hi == 0 {
        return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
    }
    if w_iv.lo == 64 && w_iv.hi == 64 {
        return Some((x_iv, x_lin));
    }
    if x_iv.lo == x_iv.hi && off_iv.lo == off_iv.hi && w_iv.lo == w_iv.hi {
        let off = off_iv.lo as u32;
        let w = w_iv.lo as u32;
        let exact = (((x_iv.lo as i64 as u64) >> off) & ((1u64 << w) - 1)) as i64;
        return Some((
            Interval::point(exact),
            Some(LinearExpr::from_const(i128::from(exact))),
        ));
    }
    let (known_ones, known_zeros) = known_bits_of_val(x_iv, x_lin.as_ref(), state);
    if w_iv.lo == 1 && w_iv.hi == 1 {
        return eval_rel_bit_get_core(x_iv, x_lin.as_ref(), off_iv, known_ones, known_zeros, state);
    }
    if w_iv.hi <= 63 {
        if off_iv.lo == off_iv.hi && w_iv.lo == w_iv.hi {
            let off = off_iv.lo as u32;
            let w = w_iv.lo as u32;
            let m = (1u64 << w) - 1;
            // Walk `sym_replace` chain for exact round-trip or disjoint field preservation
            let mut cur_iv = x_iv;
            let mut cur_lin = x_lin.clone();
            for _ in 0..8 {
                let Some(sk) = single_sym_key(cur_lin.as_ref()) else {
                    break;
                };
                let Some(rec) = state.sym_replace.get(&sk).cloned() else {
                    break;
                };
                if off == rec.off && w == rec.width {
                    if rec.val_iv.lo >= 0 && rec.val_iv.hi <= i128::from(m) {
                        return Some((rec.val_iv, rec.val_lin));
                    }
                    break;
                }
                if off + w <= rec.off || rec.off + rec.width <= off {
                    cur_iv = rec.base_iv;
                    cur_lin = rec.base_lin;
                } else {
                    break;
                }
            }
            if off == 0 && cur_iv.lo >= 0 && cur_iv.hi <= i128::from(m) {
                return Some((cur_iv, cur_lin));
            }
            if let Some(csk) = single_sym_key(cur_lin.as_ref()) {
                if let Some(&ek) = state.sym_bit_extract.get(&(csk, off, w)) {
                    let eiv = state.sym_intervals.get(&ek).copied().unwrap_or(Interval {
                        lo: 0,
                        hi: i128::from(m),
                    });
                    return Some((eiv, Some(LinearExpr::from_key(ek))));
                }
            }
            let (ck_ones, ck_zeros) = known_bits_of_val(cur_iv, cur_lin.as_ref(), state);
            let eff_ones = known_ones | ck_ones;
            let eff_zeros = known_zeros | ck_zeros;
            let res_ones = (eff_ones >> off) & m;
            let res_zeros = ((eff_zeros >> off) & m) | !m;
            let lo = i128::from(res_ones);
            let hi = i128::from(!res_zeros);
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            state.sym_bits.insert(rk, (res_ones, res_zeros));
            if let Some(csk) = single_sym_key(cur_lin.as_ref()) {
                state.sym_bit_extract.insert((csk, off, w), rk);
            }
            return Some((res_iv, Some(LinearExpr::from_key(rk))));
        }
        let hi = (1i128 << (w_iv.hi as u32)) - 1;
        let res_iv = Interval { lo: 0, hi };
        let high_zeros = !((1u64 << (w_iv.hi as u32)) - 1);
        let rk = state.fresh_key(res_iv);
        state.sym_bits.insert(rk, (0, high_zeros));
        return Some((res_iv, Some(LinearExpr::from_key(rk))));
    }
    let res_iv = Interval::full_i64();
    let rk = state.fresh_key(res_iv);
    Some((res_iv, Some(LinearExpr::from_key(rk))))
}

#[inline(never)]
fn eval_rel_builtin_tier22(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitReplace => {
            if args.len() != 4
                || args[0].ty != TypeId::I64
                || args[1].ty != TypeId::I64
                || args[2].ty != TypeId::I64
                || args[3].ty != TypeId::I64
            {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (off_iv, _) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (w_iv, _) = eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            let (val_iv, val_lin) =
                eval_rel_expr(&args[3], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: bit_replace traps unless 0 <= off, w <= 64 and off + w <= 64
            if !x_iv.fits_i64()
                || !val_iv.fits_i64()
                || off_iv.lo < 0
                || off_iv.hi > 64
                || w_iv.lo < 0
                || w_iv.hi > 64
                || off_iv.hi + w_iv.hi > 64
            {
                return None;
            }
            if w_iv.lo == 0 && w_iv.hi == 0 {
                return Some((x_iv, x_lin));
            }
            if w_iv.lo == 64 && w_iv.hi == 64 {
                return Some((val_iv, val_lin));
            }
            if x_iv.lo == x_iv.hi
                && off_iv.lo == off_iv.hi
                && w_iv.lo == w_iv.hi
                && val_iv.lo == val_iv.hi
            {
                let off = off_iv.lo as u32;
                let w = w_iv.lo as u32;
                let m = (1u64 << w) - 1;
                let cleared = (x_iv.lo as i64 as u64) & !(m << off);
                let inserted = ((val_iv.lo as i64 as u64) & m) << off;
                let exact = (cleared | inserted) as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if off_iv.lo == off_iv.hi && w_iv.lo == w_iv.hi {
                let off = off_iv.lo as u32;
                let w = w_iv.lo as u32;
                let (x_o, x_z) = known_bits_of_val(x_iv, x_lin.as_ref(), state);
                let (v_o, v_z) = known_bits_of_val(val_iv, val_lin.as_ref(), state);
                let m = (1u64 << w) - 1;
                let field_mask = m << off;
                let res_ones = (x_o & !field_mask) | ((v_o & m) << off);
                let res_zeros = (x_z & !field_mask) | ((v_z & m) << off);
                let sign_bit = 1u64 << 63;
                let res_iv = if (res_zeros & sign_bit) != 0 {
                    let lo = i128::from(res_ones);
                    let hi = i128::from(!res_zeros);
                    if lo == hi {
                        return Some((
                            Interval::point(lo as i64),
                            Some(LinearExpr::from_const(lo)),
                        ));
                    }
                    Interval { lo, hi }
                } else if (res_ones & sign_bit) != 0 {
                    let lo = i128::from(res_ones as i64);
                    let hi = i128::from((!res_zeros) as i64);
                    if lo == hi {
                        return Some((
                            Interval::point(lo as i64),
                            Some(LinearExpr::from_const(lo)),
                        ));
                    }
                    Interval { lo, hi }
                } else {
                    Interval::full_i64()
                };
                let rk = state.fresh_key(res_iv);
                if res_ones != 0 || res_zeros != 0 {
                    state.sym_bits.insert(rk, (res_ones, res_zeros));
                }
                state.sym_replace.insert(
                    rk,
                    ReplaceRecord {
                        base_iv: x_iv,
                        base_lin: x_lin,
                        off,
                        width: w,
                        val_iv,
                        val_lin,
                    },
                );
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = Interval::full_i64();
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::WrappingPow => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (b_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (e_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: wrapping_pow traps NX300 if exp < 0
            if !b_iv.fits_i64() || !e_iv.fits_i64() || e_iv.lo < 0 {
                return None;
            }
            if e_iv.lo == 0 && e_iv.hi == 0 {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            if b_iv.lo == 1 && b_iv.hi == 1 {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            if b_iv.lo == 0 && b_iv.hi == 0 && e_iv.lo >= 1 {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            if b_iv.lo == b_iv.hi && e_iv.lo == e_iv.hi {
                let mut acc: i64 = 1;
                let mut b = b_iv.lo as i64;
                let mut e = e_iv.lo as i64;
                while e > 0 {
                    if (e & 1) != 0 {
                        acc = acc.wrapping_mul(b);
                    }
                    e >>= 1;
                    if e > 0 {
                        b = b.wrapping_mul(b);
                    }
                }
                return Some((
                    Interval::point(acc),
                    Some(LinearExpr::from_const(i128::from(acc))),
                ));
            }
            let res_iv = Interval::full_i64();
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier23(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::SignExtend => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: sign_extend traps unless 1 <= bits <= 64
            if !x_iv.fits_i64() || !b_iv.fits_i64() || b_iv.lo < 1 || b_iv.hi > 64 {
                return None;
            }
            if b_iv.lo == 64 && b_iv.hi == 64 {
                return Some((x_iv, x_lin));
            }
            if x_iv.lo == x_iv.hi && b_iv.lo == b_iv.hi {
                let sh = (64 - b_iv.lo) as u32;
                let exact = (x_iv.lo as i64).wrapping_shl(sh) >> sh;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if b_iv.lo == b_iv.hi {
                let b = b_iv.lo as u32;
                let min_b: i128 = -(1i128 << (b - 1));
                let max_b: i128 = (1i128 << (b - 1)) - 1;
                // Already within signed b-bit range => exact identity (gives idempotence & widening)
                if x_iv.lo >= min_b && x_iv.hi <= max_b {
                    return Some((x_iv, x_lin));
                }
                let (x_o, x_z) = known_bits_of_val(x_iv, x_lin.as_ref(), state);
                let low_mask = (1u64 << b) - 1;
                let sign_bit = 1u64 << (b - 1);
                let upper_mask = !low_mask;
                let (res_ones, res_zeros, res_iv) = if (x_z & sign_bit) != 0 {
                    let o = x_o & low_mask;
                    let z = (x_z & low_mask) | upper_mask;
                    let lo = i128::from(o).max(0);
                    let hi = i128::from(!z).min(max_b);
                    (o, z, Interval { lo, hi })
                } else if (x_o & sign_bit) != 0 {
                    let o = (x_o & low_mask) | upper_mask;
                    let z = x_z & low_mask;
                    let lo = i128::from(o as i64).max(min_b);
                    let hi = i128::from((!z) as i64).min(-1);
                    (o, z, Interval { lo, hi })
                } else {
                    (
                        x_o & low_mask,
                        x_z & low_mask,
                        Interval {
                            lo: min_b,
                            hi: max_b,
                        },
                    )
                };
                if res_iv.lo == res_iv.hi {
                    return Some((
                        Interval::point(res_iv.lo as i64),
                        Some(LinearExpr::from_const(res_iv.lo)),
                    ));
                }
                let rk = state.fresh_key(res_iv);
                if res_ones != 0 || res_zeros != 0 {
                    state.sym_bits.insert(rk, (res_ones, res_zeros));
                }
                return Some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = if b_iv.hi <= 63 {
                let bh = b_iv.hi as u32;
                Interval {
                    lo: -(1i128 << (bh - 1)),
                    hi: (1i128 << (bh - 1)) - 1,
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::ZeroExtend => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: zero_extend traps unless 1 <= bits <= 64
            if !x_iv.fits_i64() || !b_iv.fits_i64() || b_iv.lo < 1 || b_iv.hi > 64 {
                return None;
            }
            eval_rel_bit_extract_core(x_iv, x_lin, Interval::point(0), b_iv, state)
        }
        BuiltinOp::GcdI64 => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Soundness: gcd_i64 traps iff mathematical gcd == 2^63, i.e. (MIN, 0), (0, MIN), or (MIN, MIN)
            let a_can_be_min = a_iv.lo <= Interval::I64_MIN;
            let b_can_be_min = b_iv.lo <= Interval::I64_MIN;
            let a_can_be_zero = a_iv.lo <= 0 && a_iv.hi >= 0;
            let b_can_be_zero = b_iv.lo <= 0 && b_iv.hi >= 0;
            if (a_can_be_min && (b_can_be_zero || b_can_be_min)) || (b_can_be_min && a_can_be_zero)
            {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let mut u = (a_iv.lo as i64).unsigned_abs();
                let mut v = (b_iv.lo as i64).unsigned_abs();
                while v != 0 {
                    let r = u % v;
                    u = v;
                    v = r;
                }
                let exact = u as i64;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            // gcd(a, 0) == |a|
            if b_iv.lo == 0 && b_iv.hi == 0 {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            // gcd(0, b) == |b|
            if a_iv.lo == 0 && a_iv.hi == 0 {
                if b_iv.lo >= 0 {
                    return Some((b_iv, b_lin));
                }
                if b_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -b_iv.hi,
                            hi: -b_iv.lo,
                        },
                        b_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            // gcd(a, a) == |a|
            if a_lin.is_some() && a_lin == b_lin {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            // gcd(a, +-1) == 1, gcd(+-1, b) == 1
            if (b_iv.lo == 1 && b_iv.hi == 1)
                || (b_iv.lo == -1 && b_iv.hi == -1)
                || (a_iv.lo == 1 && a_iv.hi == 1)
                || (a_iv.lo == -1 && a_iv.hi == -1)
            {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            // Commutativity canonicalization on symbolic keys
            let sym_pair = match (
                single_sym_key(a_lin.as_ref()),
                single_sym_key(b_lin.as_ref()),
            ) {
                (Some(ka), Some(kb)) => {
                    let pair = if ka.0 <= kb.0 { (ka, kb) } else { (kb, ka) };
                    if let Some(&gk) = state.sym_gcd.get(&pair) {
                        let giv = state.sym_intervals.get(&gk).copied().unwrap_or(Interval {
                            lo: 0,
                            hi: Interval::I64_MAX,
                        });
                        return Some((giv, Some(LinearExpr::from_key(gk))));
                    }
                    Some(pair)
                }
                _ => None,
            };
            let abs_lo = |iv: Interval| -> i128 {
                if iv.lo >= 0 {
                    iv.lo
                } else if iv.hi <= 0 {
                    -iv.hi
                } else {
                    0
                }
            };
            let abs_hi = |iv: Interval| -> i128 { iv.lo.abs().max(iv.hi.abs()) };
            let alo = abs_lo(a_iv);
            let ahi = abs_hi(a_iv);
            let blo = abs_lo(b_iv);
            let bhi = abs_hi(b_iv);
            let lo = if alo > 0 || blo > 0 { 1 } else { 0 };
            let hi = if alo > 0 && blo > 0 {
                ahi.min(bhi)
            } else if alo > 0 {
                ahi
            } else if blo > 0 {
                bhi
            } else {
                ahi.max(bhi)
            }
            .min(Interval::I64_MAX);
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            if let Some(pair) = sym_pair {
                state.sym_gcd.insert(pair, rk);
            }
            // Relational upper bounds: gcd(a, b) <= |a| when a != 0, gcd(a, b) <= |b| when b != 0
            if a_iv.lo >= 1 {
                if let Some(ref al) = a_lin {
                    if let Some(diff) = LinearExpr::from_key(rk).sub(al) {
                        state.assume_linear_le_zero(&diff);
                    }
                }
            } else if a_iv.hi <= -1 && a_iv.lo > Interval::I64_MIN {
                if let Some(ref al) = a_lin {
                    if let Some(sum) = LinearExpr::from_key(rk).add(al) {
                        state.assume_linear_le_zero(&sum);
                    }
                }
            }
            if b_iv.lo >= 1 {
                if let Some(ref bl) = b_lin {
                    if let Some(diff) = LinearExpr::from_key(rk).sub(bl) {
                        state.assume_linear_le_zero(&diff);
                    }
                }
            } else if b_iv.hi <= -1 && b_iv.lo > Interval::I64_MIN {
                if let Some(ref bl) = b_lin {
                    if let Some(sum) = LinearExpr::from_key(rk).add(bl) {
                        state.assume_linear_le_zero(&sum);
                    }
                }
            }
            let tightened = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            Some((tightened, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier24(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::LcmI64 => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness gate: both operands must fit in i64.
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Constant fold with exact checked lcm (returns None on overflow).
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let ua = (a_iv.lo as i64).unsigned_abs();
                let ub = (b_iv.lo as i64).unsigned_abs();
                if ua == 0 || ub == 0 {
                    return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                }
                let mut u = ua;
                let mut v = ub;
                while v != 0 {
                    let r = u % v;
                    u = v;
                    v = r;
                }
                let lcm_u128 = u128::from(ua / u).checked_mul(u128::from(ub))?;
                let exact = i64::try_from(lcm_u128).ok()?;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            // lcm(a, 0) == 0 and lcm(0, b) == 0 (total even when the other operand is i64::MIN).
            if (b_iv.lo == 0 && b_iv.hi == 0) || (a_iv.lo == 0 && a_iv.hi == 0) {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            let a_is_unit = (a_iv.lo == 1 && a_iv.hi == 1) || (a_iv.lo == -1 && a_iv.hi == -1);
            let b_is_unit = (b_iv.lo == 1 && b_iv.hi == 1) || (b_iv.lo == -1 && b_iv.hi == -1);
            let same_lin = a_lin.is_some() && a_lin == b_lin;
            let unit_a_safe = a_is_unit && b_iv.lo > Interval::I64_MIN;
            let unit_b_safe = b_is_unit && a_iv.lo > Interval::I64_MIN;
            let self_safe = same_lin && a_iv.lo > Interval::I64_MIN;

            // Exact algebraic special cases when |result| <= i64::MAX is guaranteed.
            if unit_a_safe {
                if b_iv.lo >= 0 {
                    return Some((b_iv, b_lin));
                }
                if b_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -b_iv.hi,
                            hi: -b_iv.lo,
                        },
                        b_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            if unit_b_safe {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }
            if self_safe {
                if a_iv.lo >= 0 {
                    return Some((a_iv, a_lin));
                }
                if a_iv.hi <= 0 {
                    return Some((
                        Interval {
                            lo: -a_iv.hi,
                            hi: -a_iv.lo,
                        },
                        a_lin.and_then(|l| l.neg()),
                    ));
                }
            }

            // Compute |lo|, |hi| safely in i128 (i64::MIN.abs() == 1i128 << 63).
            let abs_lo = |iv: Interval| -> i128 {
                if iv.lo >= 0 {
                    iv.lo
                } else if iv.hi <= 0 {
                    -iv.hi
                } else {
                    0
                }
            };
            let abs_hi = |iv: Interval| -> i128 { iv.lo.abs().max(iv.hi.abs()) };
            let ahi = abs_hi(a_iv);
            let bhi = abs_hi(b_iv);

            // Sound overflow gate for non-constant cases.
            let prod_opt = ahi.checked_mul(bhi);
            let prod_safe = prod_opt.is_some_and(|p| p <= Interval::I64_MAX);
            if !prod_safe && !unit_a_safe && !unit_b_safe && !self_safe {
                return None;
            }

            // Commutativity canonicalization via sym_lcm on sorted (ka, kb).
            let sym_pair = match (
                single_sym_key(a_lin.as_ref()),
                single_sym_key(b_lin.as_ref()),
            ) {
                (Some(ka), Some(kb)) => {
                    let pair = if ka.0 <= kb.0 { (ka, kb) } else { (kb, ka) };
                    if let Some(&lk) = state.sym_lcm.get(&pair) {
                        let liv = state.sym_intervals.get(&lk).copied().unwrap_or(Interval {
                            lo: 0,
                            hi: Interval::I64_MAX,
                        });
                        return Some((liv, Some(LinearExpr::from_key(lk))));
                    }
                    Some(pair)
                }
                _ => None,
            };

            let alo = abs_lo(a_iv);
            let blo = abs_lo(b_iv);
            let both_nonzero = alo > 0 && blo > 0;
            let lo = if both_nonzero { alo.max(blo).max(1) } else { 0 };
            let hi = if unit_a_safe {
                bhi
            } else if unit_b_safe || self_safe {
                ahi
            } else {
                prod_opt.map_or(Interval::I64_MAX, |p| p.min(Interval::I64_MAX))
            };
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            if let Some(pair) = sym_pair {
                state.sym_lcm.insert(pair, rk);
            }
            // Relational lower bounds when both operands are definitely non-zero: lcm(a, b) >= |a| and >= |b|.
            if both_nonzero {
                let rlin = LinearExpr::from_key(rk);
                if a_iv.lo >= 1 {
                    if let Some(diff) = a_lin.as_ref().and_then(|al| al.sub(&rlin)) {
                        state.assume_linear_le_zero(&diff);
                    }
                } else if a_iv.hi <= -1 && a_iv.lo > Interval::I64_MIN {
                    if let Some(diff) = a_lin
                        .as_ref()
                        .and_then(|al| al.neg())
                        .and_then(|na| na.sub(&rlin))
                    {
                        state.assume_linear_le_zero(&diff);
                    }
                }
                if b_iv.lo >= 1 {
                    if let Some(diff) = b_lin.as_ref().and_then(|bl| bl.sub(&rlin)) {
                        state.assume_linear_le_zero(&diff);
                    }
                } else if b_iv.hi <= -1 && b_iv.lo > Interval::I64_MIN {
                    if let Some(diff) = b_lin
                        .as_ref()
                        .and_then(|bl| bl.neg())
                        .and_then(|nb| nb.sub(&rlin))
                    {
                        state.assume_linear_le_zero(&diff);
                    }
                }
            }
            let tightened = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            Some((tightened, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Ilog10 => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            // Soundness trap gate: ilog10 traps unless x >= 1.
            if !x_iv.fits_i64() || x_iv.lo < 1 {
                return None;
            }
            let lo = i128::from((x_iv.lo as u64).ilog10());
            let hi = i128::from((x_iv.hi as u64).ilog10());
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier25(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::Ilog2Ceil => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            // Soundness trap gate: ilog2_ceil traps unless x >= 1.
            if !x_iv.fits_i64() || x_iv.lo < 1 {
                return None;
            }
            let ilog2_ceil_i128 = |v: i128| -> i128 {
                if v <= 1 {
                    0
                } else {
                    64i128 - i128::from(((v - 1) as u64).leading_zeros())
                }
            };
            let lo = ilog2_ceil_i128(x_iv.lo);
            let hi = ilog2_ceil_i128(x_iv.hi);
            if lo == hi {
                return Some((Interval::point(lo as i64), Some(LinearExpr::from_const(lo))));
            }
            let res_iv = Interval { lo, hi };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = x_lin {
                // For all integer x >= 1: ilog2_ceil(x) <= x - 1 (rlin - al + 1 <= 0).
                if let Some(d) = rlin
                    .sub(&al)
                    .and_then(|e| e.add(&LinearExpr::from_const(1)))
                {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::MidpointCeil => {
            if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Exact overflow-free ceiling midpoint: (a | b) - ((a ^ b) >> 1) == ceil((a + b) / 2).
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = (a_iv.lo + b_iv.lo + 1).div_euclid(2);
                let iv = Interval {
                    lo: exact,
                    hi: exact,
                };
                return iv
                    .fits_i64()
                    .then_some((iv, Some(LinearExpr::from_const(exact))));
            }
            // Idempotence: midpoint_ceil(a, a) == a.
            if a_lin.is_some() && a_lin == b_lin {
                return Some((a_iv, a_lin));
            }
            // Commutativity canonicalization via sym_midpoint_ceil on sorted (ka, kb).
            let sym_pair = match (
                single_sym_key(a_lin.as_ref()),
                single_sym_key(b_lin.as_ref()),
            ) {
                (Some(ka), Some(kb)) => {
                    let pair = if ka.0 <= kb.0 { (ka, kb) } else { (kb, ka) };
                    if let Some(&mk) = state.sym_midpoint_ceil.get(&pair) {
                        let miv = state
                            .sym_intervals
                            .get(&mk)
                            .copied()
                            .unwrap_or_else(Interval::full_i64);
                        return miv
                            .fits_i64()
                            .then_some((miv, Some(LinearExpr::from_key(mk))));
                    }
                    Some(pair)
                }
                _ => None,
            };
            let res_iv = Interval {
                lo: (a_iv.lo + b_iv.lo + 1).div_euclid(2),
                hi: (a_iv.hi + b_iv.hi + 1).div_euclid(2),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(pair) = sym_pair {
                state.sym_midpoint_ceil.insert(pair, rk);
            }
            if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                if let (Some(two_m), Some(sum_ab)) = (rlin.scale(2), al.add(&bl)) {
                    // Exact ceiling midpoint bounds: a + b <= 2*m <= a + b + 1.
                    if let Some(d1) = sum_ab.sub(&two_m) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = two_m
                        .sub(&sum_ab)
                        .and_then(|e| e.add(&LinearExpr::from_const(-1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                let a_le_b = a_iv.hi <= b_iv.lo
                    || al
                        .sub(&bl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0);
                let b_le_a = b_iv.hi <= a_iv.lo
                    || bl
                        .sub(&al)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0);
                if a_le_b {
                    if let Some(d) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if b_le_a {
                    if let Some(d) = bl.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::BitParity => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !x_iv.fits_i64() {
                return None;
            }
            if x_iv.lo == x_iv.hi {
                let exact = i64::from((x_iv.lo as i64).count_ones() & 1);
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            // Idempotence: for x in [0, 1], bit_parity(x) == x.
            if x_iv.lo >= 0 && x_iv.hi <= 1 {
                return Some((x_iv, x_lin));
            }
            let res_iv = Interval { lo: 0, hi: 1 };
            let sym_key = single_sym_key(x_lin.as_ref());
            if let Some(kx) = sym_key {
                if let Some(&pk) = state.sym_parity.get(&kx) {
                    let piv = state.sym_intervals.get(&pk).copied().unwrap_or(res_iv);
                    return Some((piv, Some(LinearExpr::from_key(pk))));
                }
            }
            let rk = state.fresh_key(res_iv);
            state.sym_bits.insert(rk, (0, !1u64));
            if let Some(kx) = sym_key {
                state.sym_parity.insert(kx, rk);
            }
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier26(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitExtractSigned => {
            if args.len() != 3
                || args[0].ty != TypeId::I64
                || args[1].ty != TypeId::I64
                || args[2].ty != TypeId::I64
            {
                return None;
            }
            let (x_iv, x_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (s_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (w_iv, _) = eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: require proven 0 <= start <= 63, 1 <= width <= 64, start + width <= 64.
            if !x_iv.fits_i64()
                || s_iv.lo < 0
                || s_iv.hi > 63
                || w_iv.lo < 1
                || w_iv.hi > 64
                || s_iv.hi + w_iv.hi > 64
            {
                return None;
            }
            if w_iv.lo == 64 && w_iv.hi == 64 {
                return Some((x_iv, x_lin));
            }
            if x_iv.lo == x_iv.hi && s_iv.lo == s_iv.hi && w_iv.lo == w_iv.hi {
                let x_u = x_iv.lo as i64 as u64;
                let start = s_iv.lo as u32;
                let width = w_iv.lo as u32;
                let shift_up = 64 - width;
                let exact = ((x_u >> start) << shift_up) as i64 >> shift_up;
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            if s_iv.lo == 0 && s_iv.hi == 0 && w_iv.lo == w_iv.hi && w_iv.lo <= 63 {
                let half = 1i128 << ((w_iv.lo as u32) - 1);
                if x_iv.lo >= -half && x_iv.hi < half {
                    return Some((x_iv, x_lin));
                }
            }
            let res_iv = if w_iv.hi <= 63 {
                let half = 1i128 << ((w_iv.hi as u32) - 1);
                Interval {
                    lo: -half,
                    hi: half - 1,
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::IsPow2OrZero => {
            if args.len() != 1 || args[0].ty != TypeId::I64 {
                return None;
            }
            let (x_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !x_iv.fits_i64() {
                return None;
            }
            let known = if x_iv.hi < 0 || x_iv.lo > (1i128 << 62) {
                Some(false)
            } else if x_iv.lo == x_iv.hi {
                let v = x_iv.lo;
                Some(v == 0 || (v > 0 && (v & (v - 1)) == 0))
            } else if x_iv.lo >= 0 && x_iv.hi <= 2 {
                Some(true)
            } else {
                None
            };
            match known {
                Some(true) => Some((Interval::point(1), Some(LinearExpr::from_const(1)))),
                Some(false) => Some((Interval::point(0), Some(LinearExpr::from_const(0)))),
                None => {
                    let res_iv = Interval { lo: 0, hi: 1 };
                    let rk = state.fresh_key(res_iv);
                    Some((res_iv, Some(LinearExpr::from_key(rk))))
                }
            }
        }
        BuiltinOp::CheckedMulAdd => {
            if args.len() != 3
                || args[0].ty != TypeId::I64
                || args[1].ty != TypeId::I64
                || args[2].ty != TypeId::I64
            {
                return None;
            }
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            let (c_iv, c_lin) =
                eval_rel_expr(&args[2], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() || !c_iv.fits_i64() {
                return None;
            }
            // Soundness: all 4 corner i128 products must fit in [i64::MIN..=i64::MAX].
            let p1 = a_iv.lo.checked_mul(b_iv.lo)?;
            let p2 = a_iv.lo.checked_mul(b_iv.hi)?;
            let p3 = a_iv.hi.checked_mul(b_iv.lo)?;
            let p4 = a_iv.hi.checked_mul(b_iv.hi)?;
            let prod_lo = p1.min(p2).min(p3).min(p4);
            let prod_hi = p1.max(p2).max(p3).max(p4);
            let prod_iv = Interval {
                lo: prod_lo,
                hi: prod_hi,
            };
            if !prod_iv.fits_i64() {
                return None;
            }
            // Soundness: [prod_lo + c_lo, prod_hi + c_hi] must not overflow i128 or i64.
            let res_iv = Interval {
                lo: prod_lo.checked_add(c_iv.lo)?,
                hi: prod_hi.checked_add(c_iv.hi)?,
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            let exact_lin = if a_iv.lo == a_iv.hi {
                match (b_lin, c_lin) {
                    (Some(bl), Some(cl)) => bl.scale(a_iv.lo).and_then(|s| s.add(&cl)),
                    _ => None,
                }
            } else if b_iv.lo == b_iv.hi {
                match (a_lin, c_lin) {
                    (Some(al), Some(cl)) => al.scale(b_iv.lo).and_then(|s| s.add(&cl)),
                    _ => None,
                }
            } else {
                None
            };
            let final_lin =
                exact_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
            Some((res_iv, final_lin))
        }
        _ => None,
    }
}

#[inline(never)]
fn is_pow2_i128(v: i128) -> bool {
    (1..=(1i128 << 62)).contains(&v) && (v & (v - 1)) == 0
}

#[inline(never)]
pub(super) fn is_proven_pow2(iv: Interval, lin: Option<&LinearExpr>, state: &RelState) -> bool {
    if !iv.fits_i64() || iv.lo < 1 || iv.hi > (1i128 << 62) {
        return false;
    }
    if iv.lo == iv.hi {
        return is_pow2_i128(iv.lo);
    }
    if let Some(sk) = single_sym_key(lin) {
        if state.sym_pow2.contains(&sk) {
            return true;
        }
    }
    // Interval [1, 2] contains only powers of two (1 and 2).
    iv.lo >= 1 && iv.hi <= 2
}

#[inline(never)]
fn align_up_i128(x: i128, a: i128) -> i128 {
    let mask = a - 1;
    (x + mask) & !mask
}

#[inline(never)]
fn align_down_i128(x: i128, a: i128) -> i128 {
    x & !(a - 1)
}

#[inline(never)]
fn max_pow2_le_i128(v: i128) -> i128 {
    1i128 << (127 - v.leading_zeros())
}

#[inline(never)]
fn eval_rel_is_aligned_pow2_core(
    x_iv: Interval,
    x_lin: Option<&LinearExpr>,
    a_iv: Interval,
    a_lin: Option<&LinearExpr>,
    state: &RelState,
) -> Option<bool> {
    if !x_iv.fits_i64() || !is_proven_pow2(a_iv, a_lin, state) {
        return None;
    }
    if a_iv.lo == 1 && a_iv.hi == 1 {
        return Some(true);
    }
    if x_iv.lo == 0 && x_iv.hi == 0 {
        return Some(true);
    }
    if a_iv.lo == a_iv.hi {
        let a = a_iv.lo;
        let k = a.trailing_zeros();
        let mask = (a as u64) - 1;
        if x_iv.lo == x_iv.hi {
            return Some(((x_iv.lo as i64 as u64) & mask) == 0);
        }
        if let Some(xl) = x_lin {
            if let Some(div_bits) = linear_divisible_pow2_bits(xl) {
                if div_bits >= k {
                    return Some(true);
                }
            }
            if let Some(kx) = single_sym_key(Some(xl)) {
                if state
                    .sym_aligned_bits
                    .get(&kx)
                    .is_some_and(|&bits| bits >= k)
                {
                    return Some(true);
                }
            }
        }
        if x_iv.lo >= 0 {
            let lo_down = align_down_i128(x_iv.lo, a);
            let hi_down = align_down_i128(x_iv.hi, a);
            if lo_down == hi_down && x_iv.lo > lo_down {
                return Some(false);
            }
        }
        if (x_iv.lo >= 1 && x_iv.hi < a) || (x_iv.hi <= -1 && x_iv.lo > -a) {
            return Some(false);
        }
    }
    if let (Some(kx), Some(ka)) = (single_sym_key(x_lin), single_sym_key(a_lin)) {
        if state.sym_aligned_sym.contains(&(kx, ka)) {
            return Some(true);
        }
    }
    None
}

#[inline(never)]
pub(super) fn eval_rel_is_aligned_pow2(
    x_expr: &HirExpr,
    a_expr: &HirExpr,
    state: &RelState,
) -> Option<bool> {
    let empty_fns = HashMap::new();
    let empty_proved = HashMap::new();
    let mut st = state.clone();
    let mut term_dummy = true;
    let (x_iv, x_lin) = eval_rel_expr(x_expr, &mut st, &empty_fns, &empty_proved, &mut term_dummy)?;
    let (a_iv, a_lin) = eval_rel_expr(a_expr, &mut st, &empty_fns, &empty_proved, &mut term_dummy)?;
    eval_rel_is_aligned_pow2_core(x_iv, x_lin.as_ref(), a_iv, a_lin.as_ref(), &st)
}

#[inline(never)]
fn record_align_sym_fact(
    rk: SymKey,
    a_iv: Interval,
    a_lin: Option<&LinearExpr>,
    state: &mut RelState,
) {
    if a_iv.lo == a_iv.hi {
        let bits = a_iv.lo.trailing_zeros();
        let entry = state.sym_aligned_bits.entry(rk).or_insert(0);
        if bits > *entry {
            *entry = bits;
        }
    } else if let Some(ka) = single_sym_key(a_lin) {
        state.sym_aligned_sym.insert((rk, ka));
    }
}

#[inline(never)]
fn assume_align_up_facts(
    rk: SymKey,
    rlin: &LinearExpr,
    x_lin: Option<&LinearExpr>,
    a_iv: Interval,
    a_lin: Option<&LinearExpr>,
    state: &mut RelState,
) {
    record_align_sym_fact(rk, a_iv, a_lin, state);
    if let Some(xl) = x_lin {
        // Sound bound: res >= x  (x - res <= 0)
        if let Some(d_ge) = xl.sub(rlin) {
            state.assume_linear_le_zero(&d_ge);
        }
        // Sound bound: res - x <= align - 1  (res - x - align + 1 <= 0)
        if let Some(al) = a_lin {
            if let Some(d_ub) = rlin
                .sub(xl)
                .and_then(|e| e.sub(al))
                .and_then(|e| e.add(&LinearExpr::from_const(1)))
            {
                state.assume_linear_le_zero(&d_ub);
            }
        } else if let Some(d_ub) = rlin
            .sub(xl)
            .and_then(|e| e.sub(&LinearExpr::from_const(a_iv.hi - 1)))
        {
            state.assume_linear_le_zero(&d_ub);
        }
    }
}

#[inline(never)]
fn assume_align_down_facts(
    rk: SymKey,
    rlin: &LinearExpr,
    x_lin: Option<&LinearExpr>,
    a_iv: Interval,
    a_lin: Option<&LinearExpr>,
    state: &mut RelState,
) {
    record_align_sym_fact(rk, a_iv, a_lin, state);
    if let Some(xl) = x_lin {
        // Sound bound: res <= x  (res - x <= 0)
        if let Some(d_le) = rlin.sub(xl) {
            state.assume_linear_le_zero(&d_le);
        }
        // Sound bound: x - res <= align - 1  (x - res - align + 1 <= 0)
        if let Some(al) = a_lin {
            if let Some(d_ub) = xl
                .sub(rlin)
                .and_then(|e| e.sub(al))
                .and_then(|e| e.add(&LinearExpr::from_const(1)))
            {
                state.assume_linear_le_zero(&d_ub);
            }
        } else if let Some(d_ub) = xl
            .sub(rlin)
            .and_then(|e| e.sub(&LinearExpr::from_const(a_iv.hi - 1)))
        {
            state.assume_linear_le_zero(&d_ub);
        }
    }
}

#[inline(never)]
fn eval_rel_builtin_tier27(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (x_iv, x_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (a_iv, a_lin) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    // Soundness: all Tier-27 ops require proven align >= 1 && is_power_of_two(align).
    if !x_iv.fits_i64() || !is_proven_pow2(a_iv, a_lin.as_ref(), state) {
        return None;
    }
    match op {
        BuiltinOp::AlignUpPow2 => {
            if x_iv.lo < 0 {
                return None;
            }
            // Soundness: require x_hi + (align_hi - 1) <= i64::MAX in i128.
            let max_pad = a_iv.hi.checked_sub(1)?;
            let max_sum = x_iv.hi.checked_add(max_pad)?;
            if max_sum > Interval::I64_MAX {
                return None;
            }
            if (a_iv.lo == 1 && a_iv.hi == 1) || (x_iv.lo == 0 && x_iv.hi == 0) {
                return Some((x_iv, x_lin));
            }
            if eval_rel_is_aligned_pow2_core(x_iv, x_lin.as_ref(), a_iv, a_lin.as_ref(), state)
                == Some(true)
            {
                return Some((x_iv, x_lin));
            }
            let res_iv = if a_iv.lo == a_iv.hi {
                let a = a_iv.lo;
                Interval {
                    lo: align_up_i128(x_iv.lo, a),
                    hi: align_up_i128(x_iv.hi, a),
                }
            } else {
                Interval {
                    lo: x_iv.lo,
                    hi: max_sum,
                }
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            assume_align_up_facts(rk, &rlin, x_lin.as_ref(), a_iv, a_lin.as_ref(), state);
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::AlignDownPow2 => {
            if x_iv.lo < 0 {
                return None;
            }
            if (a_iv.lo == 1 && a_iv.hi == 1) || (x_iv.lo == 0 && x_iv.hi == 0) {
                return Some((x_iv, x_lin));
            }
            if eval_rel_is_aligned_pow2_core(x_iv, x_lin.as_ref(), a_iv, a_lin.as_ref(), state)
                == Some(true)
            {
                return Some((x_iv, x_lin));
            }
            let res_iv = if a_iv.lo == a_iv.hi {
                let a = a_iv.lo;
                Interval {
                    lo: align_down_i128(x_iv.lo, a),
                    hi: align_down_i128(x_iv.hi, a),
                }
            } else {
                let a_hi_pow2 = max_pow2_le_i128(a_iv.hi);
                Interval {
                    lo: align_down_i128(x_iv.lo, a_hi_pow2),
                    hi: x_iv.hi,
                }
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            assume_align_down_facts(rk, &rlin, x_lin.as_ref(), a_iv, a_lin.as_ref(), state);
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::IsAlignedPow2 => {
            match eval_rel_is_aligned_pow2_core(x_iv, x_lin.as_ref(), a_iv, a_lin.as_ref(), state) {
                Some(true) => Some((Interval::point(1), Some(LinearExpr::from_const(1)))),
                Some(false) => Some((Interval::point(0), Some(LinearExpr::from_const(0)))),
                None => {
                    let res_iv = Interval { lo: 0, hi: 1 };
                    let rk = state.fresh_key(res_iv);
                    Some((res_iv, Some(LinearExpr::from_key(rk))))
                }
            }
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier28(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 1 || args[0].ty != TypeId::I64 {
        return None;
    }
    let (x_iv, x_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    if !x_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::BitClearLsb => {
            if x_iv.lo == x_iv.hi {
                let u = x_iv.lo as i64 as u64;
                let exact = i128::from((u & u.wrapping_sub(1)) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if (x_iv.lo == 0 && x_iv.hi == 0)
                || is_proven_pow2(x_iv, x_lin.as_ref(), state)
                || (x_iv.lo >= 0 && x_iv.hi <= 2)
            {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            if x_iv.lo >= 1 {
                let res_iv = Interval {
                    lo: 0,
                    hi: x_iv.hi - 1,
                };
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(xl) = x_lin.as_ref() {
                    if let Some(d) = rlin.sub(xl).and_then(|e| e.add(&LinearExpr::from_const(1))) {
                        state.assume_linear_le_zero(&d);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            if x_iv.lo >= 0 {
                let res_iv = Interval { lo: 0, hi: x_iv.hi };
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(xl) = x_lin.as_ref() {
                    if let Some(d) = rlin.sub(xl) {
                        state.assume_linear_le_zero(&d);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let res_iv = Interval::full_i64();
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitIsolateLsb => {
            if x_iv.lo == x_iv.hi {
                let u = x_iv.lo as i64 as u64;
                let exact = i128::from((u.isolate_lowest_one()) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if is_proven_pow2(x_iv, x_lin.as_ref(), state) {
                return Some((x_iv, x_lin));
            }
            if x_iv.lo >= 1 {
                let res_iv = Interval {
                    lo: 1,
                    hi: x_iv.hi.min(1i128 << 62),
                };
                let rk = state.fresh_key(res_iv);
                state.sym_pow2.insert(rk);
                let rlin = LinearExpr::from_key(rk);
                if let Some(xl) = x_lin.as_ref() {
                    if let Some(d) = rlin.sub(xl) {
                        state.assume_linear_le_zero(&d);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            if x_iv.lo >= 0 {
                let res_iv = Interval {
                    lo: 0,
                    hi: x_iv.hi.min(1i128 << 62),
                };
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(xl) = x_lin.as_ref() {
                    if let Some(d) = rlin.sub(xl) {
                        state.assume_linear_le_zero(&d);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let res_iv = Interval::full_i64();
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitTrailingMask => {
            if x_iv.lo == x_iv.hi {
                let u = x_iv.lo as i64 as u64;
                let exact = i128::from((u ^ u.wrapping_sub(1)) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if x_iv.lo >= 1 {
                let hi = (max_pow2_le_i128(x_iv.hi) * 2 - 1).min(Interval::I64_MAX);
                let res_iv = Interval { lo: 1, hi };
                if is_proven_pow2(x_iv, x_lin.as_ref(), state) {
                    if let Some(lin) = x_lin
                        .as_ref()
                        .and_then(|xl| xl.scale(2))
                        .and_then(|e| e.add(&LinearExpr::from_const(-1)))
                    {
                        return res_iv.fits_i64().then_some((res_iv, Some(lin)));
                    }
                }
                let rk = state.fresh_key(res_iv);
                return res_iv
                    .fits_i64()
                    .then_some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            if x_iv.lo >= 0 {
                let hi = (max_pow2_le_i128(x_iv.hi) * 2 - 1).min(Interval::I64_MAX);
                let res_iv = Interval { lo: -1, hi };
                let rk = state.fresh_key(res_iv);
                return res_iv
                    .fits_i64()
                    .then_some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            let res_iv = Interval {
                lo: -1,
                hi: Interval::I64_MAX,
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
pub(super) fn exact_width_cast_target(op: BuiltinOp) -> Option<TypeId> {
    match op {
        BuiltinOp::ToU8 => Some(TypeId::U8),
        BuiltinOp::ToU16 => Some(TypeId::U16),
        BuiltinOp::ToU32 => Some(TypeId::U32),
        BuiltinOp::ToU64 => Some(TypeId::U64),
        BuiltinOp::ToI8 => Some(TypeId::I8),
        BuiltinOp::ToI16 => Some(TypeId::I16),
        BuiltinOp::ToI32 => Some(TypeId::I32),
        BuiltinOp::ToI64 => Some(TypeId::I64),
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier29(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 1 || !args[0].ty.is_int() {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_type(args[0].ty) {
        return None;
    }
    if let Some(target_ty) = exact_width_cast_target(op) {
        // Soundness: narrowing/signedness-changing casts MUST prove [lo, hi] ⊆ target.int_bounds().
        if !a_iv.fits_type(target_ty) {
            return None;
        }
        return Some((a_iv, a_lin));
    }
    let (max_val, modulus) = match op {
        BuiltinOp::AsU8Wrap => (i128::from(u8::MAX), 1i128 << 8),
        BuiltinOp::AsU16Wrap => (i128::from(u16::MAX), 1i128 << 16),
        BuiltinOp::AsU32Wrap => (i128::from(u32::MAX), 1i128 << 32),
        _ => return None,
    };
    if a_iv.lo == a_iv.hi {
        let exact = a_iv.lo.rem_euclid(modulus);
        return Some((
            Interval::point_i128(exact),
            Some(LinearExpr::from_const(exact)),
        ));
    }
    if a_iv.lo >= 0 && a_iv.hi <= max_val {
        return Some((a_iv, a_lin));
    }
    let res_iv = Interval { lo: 0, hi: max_val };
    let rk = state.fresh_key(res_iv);
    Some((res_iv, Some(LinearExpr::from_key(rk))))
}

#[inline(never)]
pub(super) fn eval_rel_is_pow2_or_zero(a_expr: &HirExpr, state: &RelState) -> Option<bool> {
    let eval_arg = |expr: &HirExpr| -> Option<Interval> {
        if let Some(lin) = eval_linear_expr(expr, state) {
            if let Some(iv) = lin.bound_in(state) {
                return Some(iv);
            }
        }
        let empty_fns = HashMap::new();
        let empty_proved = HashMap::new();
        let mut st = state.clone();
        let mut term_dummy = true;
        eval_rel_expr(expr, &mut st, &empty_fns, &empty_proved, &mut term_dummy).map(|(iv, _)| iv)
    };
    let a_iv = eval_arg(a_expr)?;
    if !a_iv.fits_i64() {
        return None;
    }
    if a_iv.hi < 0 || a_iv.lo > (1i128 << 62) {
        return Some(false);
    }
    if a_iv.lo == a_iv.hi {
        let v = a_iv.lo;
        return Some(v == 0 || (v > 0 && (v & (v - 1)) == 0));
    }
    if a_iv.lo >= 0 && a_iv.hi <= 2 {
        return Some(true);
    }
    None
}

#[inline(never)]
pub(super) fn eval_rel_is_multiple_of(
    a_expr: &HirExpr,
    b_expr: &HirExpr,
    state: &RelState,
) -> Option<bool> {
    let eval_arg = |expr: &HirExpr| -> Option<(Interval, Option<LinearExpr>)> {
        if let Some(lin) = eval_linear_expr(expr, state) {
            if let Some(iv) = lin.bound_in(state) {
                return Some((iv, Some(lin)));
            }
        }
        let empty_fns = HashMap::new();
        let empty_proved = HashMap::new();
        let mut st = state.clone();
        let mut term_dummy = true;
        eval_rel_expr(expr, &mut st, &empty_fns, &empty_proved, &mut term_dummy)
    };
    let (a_iv, a_lin) = eval_arg(a_expr)?;
    let (b_iv, _) = eval_arg(b_expr)?;
    // Constant fold (a, b) using exact total formula.
    if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
        let a = a_iv.lo;
        let b = b_iv.lo;
        let holds = if b == 0 {
            a == 0
        } else if b == 1 || b == -1 {
            true
        } else {
            a.rem_euclid(b) == 0
        };
        return Some(holds);
    }
    // b == 1 || b == -1 => true (even for a == i64::MIN).
    if (b_iv.lo == 1 && b_iv.hi == 1) || (b_iv.lo == -1 && b_iv.hi == -1) {
        return Some(true);
    }
    // a == 0 => true (including is_multiple_of(0, 0)).
    if a_iv.lo == 0 && a_iv.hi == 0 {
        return Some(true);
    }
    // b == 0 && a != 0 => false.
    if b_iv.lo == 0 && b_iv.hi == 0 && (a_iv.lo > 0 || a_iv.hi < 0) {
        return Some(false);
    }
    // Linear divisibility: for constant non-zero b, if constant and every coeff are multiples of b => true.
    if b_iv.lo == b_iv.hi && b_iv.lo != 0 {
        let b = b_iv.lo;
        if let Some(ref lin) = a_lin {
            if lin.constant.rem_euclid(b) == 0 && lin.coeffs.values().all(|c| c.rem_euclid(b) == 0)
            {
                return Some(true);
            }
        }
    }
    None
}

#[inline(never)]
fn i128_div_ceil_exact(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r != 0 && (r ^ b) >= 0 {
        q + 1
    } else {
        q
    }
}

#[inline(never)]
fn i128_div_floor_exact(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r != 0 && (r ^ b) < 0 {
        q - 1
    } else {
        q
    }
}

#[inline(never)]
fn eval_rel_builtin_tier19(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (b_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() || !b_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::DivCeil | BuiltinOp::DivFloor => {
            // Soundness: divisor must exclude 0, and (i64::MIN, -1) must be excluded.
            if b_iv.lo <= 0 && b_iv.hi >= 0 {
                return None;
            }
            if a_iv.lo == Interval::I64_MIN && b_iv.lo <= -1 && b_iv.hi >= -1 {
                return None;
            }
            let eval_fn = if op == BuiltinOp::DivCeil {
                i128_div_ceil_exact
            } else {
                i128_div_floor_exact
            };
            let c1 = eval_fn(a_iv.lo, b_iv.lo);
            let c2 = eval_fn(a_iv.lo, b_iv.hi);
            let c3 = eval_fn(a_iv.hi, b_iv.lo);
            let c4 = eval_fn(a_iv.hi, b_iv.hi);
            let res_iv = Interval {
                lo: c1.min(c2).min(c3).min(c4),
                hi: c1.max(c2).max(c3).max(c4),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            if b_iv.lo == b_iv.hi && b_iv.lo == 1 {
                return Some((a_iv, a_lin));
            }
            if b_iv.lo == b_iv.hi && b_iv.lo > 1 {
                let c = b_iv.lo;
                if let Some(ref al) = a_lin {
                    let mut q_coeffs = BTreeMap::new();
                    let mut r_coeffs = BTreeMap::new();
                    for (&k, &coeff) in &al.coeffs {
                        if coeff % c == 0 {
                            let q = coeff / c;
                            if q != 0 {
                                q_coeffs.insert(k, q);
                            }
                        } else {
                            r_coeffs.insert(k, coeff);
                        }
                    }
                    let quot_lin = LinearExpr {
                        constant: al.constant.div_euclid(c),
                        coeffs: q_coeffs,
                    };
                    let rem_lin = LinearExpr {
                        constant: al.constant.rem_euclid(c),
                        coeffs: r_coeffs,
                    };
                    if let Some(rem_iv) = rem_lin.bound_in(state) {
                        if op == BuiltinOp::DivFloor && rem_iv.lo >= 0 && rem_iv.hi < c {
                            let q_iv = quot_lin
                                .bound_in(state)
                                .map(|iv| iv.intersect(res_iv))
                                .unwrap_or(res_iv);
                            if !q_iv.is_empty() && q_iv.fits_i64() {
                                return Some((q_iv, Some(quot_lin)));
                            }
                        }
                        if op == BuiltinOp::DivCeil && rem_iv.lo == 0 && rem_iv.hi == 0 {
                            let q_iv = quot_lin
                                .bound_in(state)
                                .map(|iv| iv.intersect(res_iv))
                                .unwrap_or(res_iv);
                            if !q_iv.is_empty() && q_iv.fits_i64() {
                                return Some((q_iv, Some(quot_lin)));
                            }
                        }
                        if op == BuiltinOp::DivCeil && rem_iv.lo >= 1 && rem_iv.hi < c {
                            if let Some(q1_lin) = quot_lin.add(&LinearExpr::from_const(1)) {
                                let q_iv = q1_lin
                                    .bound_in(state)
                                    .map(|iv| iv.intersect(res_iv))
                                    .unwrap_or(res_iv);
                                if !q_iv.is_empty() && q_iv.fits_i64() {
                                    return Some((q_iv, Some(q1_lin)));
                                }
                            }
                        }
                    }
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let (Some(al), Some(cq)) = (a_lin, rlin.scale(c)) {
                    if op == BuiltinOp::DivCeil {
                        // a <= c * q <= a + (c - 1)
                        if let Some(d1) = al.sub(&cq) {
                            state.assume_linear_le_zero(&d1);
                        }
                        if let Some(d2) = cq
                            .sub(&al)
                            .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                        {
                            state.assume_linear_le_zero(&d2);
                        }
                    } else {
                        // a - (c - 1) <= c * q <= a
                        if let Some(d1) = cq.sub(&al) {
                            state.assume_linear_le_zero(&d1);
                        }
                        if let Some(d2) = al
                            .sub(&cq)
                            .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                        {
                            state.assume_linear_le_zero(&d2);
                        }
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Sar => {
            // Soundness: sar traps NX300 unless 0 <= shift <= 63
            if b_iv.lo < 0 || b_iv.hi > 63 {
                return None;
            }
            if b_iv.lo == 0 && b_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            let c1 = i128::from((a_iv.lo as i64) >> (b_iv.lo as u32));
            let c2 = i128::from((a_iv.lo as i64) >> (b_iv.hi as u32));
            let c3 = i128::from((a_iv.hi as i64) >> (b_iv.lo as u32));
            let c4 = i128::from((a_iv.hi as i64) >> (b_iv.hi as u32));
            let res_iv = Interval {
                lo: c1.min(c2).min(c3).min(c4),
                hi: c1.max(c2).max(c3).max(c4),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            if res_iv.lo == res_iv.hi {
                return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
            }
            if b_iv.lo == b_iv.hi && (1..=62).contains(&b_iv.lo) {
                let c = 1i128 << (b_iv.lo as u32);
                if let Some(ref al) = a_lin {
                    let mut q_coeffs = BTreeMap::new();
                    let mut r_coeffs = BTreeMap::new();
                    for (&k, &coeff) in &al.coeffs {
                        if coeff % c == 0 {
                            let q = coeff / c;
                            if q != 0 {
                                q_coeffs.insert(k, q);
                            }
                        } else {
                            r_coeffs.insert(k, coeff);
                        }
                    }
                    let quot_lin = LinearExpr {
                        constant: al.constant.div_euclid(c),
                        coeffs: q_coeffs,
                    };
                    let rem_lin = LinearExpr {
                        constant: al.constant.rem_euclid(c),
                        coeffs: r_coeffs,
                    };
                    if let Some(rem_iv) = rem_lin.bound_in(state) {
                        if rem_iv.lo >= 0 && rem_iv.hi < c {
                            let q_iv = quot_lin
                                .bound_in(state)
                                .map(|iv| iv.intersect(res_iv))
                                .unwrap_or(res_iv);
                            if !q_iv.is_empty() && q_iv.fits_i64() {
                                return Some((q_iv, Some(quot_lin)));
                            }
                        }
                    }
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let (Some(al), Some(cq)) = (a_lin, rlin.scale(c)) {
                    // Exact signed floor division by 2^s: a - (2^s - 1) <= 2^s * q <= a
                    if let Some(d1) = cq.sub(&al) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = al
                        .sub(&cq)
                        .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier18(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::LeadingOnes | BuiltinOp::TrailingOnes
            if args.len() == 1 && args[0].ty == TypeId::I64 =>
        {
            let (a_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi {
                let v = a_iv.lo as i64;
                let exact = if op == BuiltinOp::LeadingOnes {
                    v.leading_ones() as i64
                } else {
                    v.trailing_ones() as i64
                };
                return Some((
                    Interval::point(exact),
                    Some(LinearExpr::from_const(i128::from(exact))),
                ));
            }
            let res_iv = if op == BuiltinOp::LeadingOnes {
                if a_iv.lo >= 0 {
                    return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                } else if a_iv.hi < 0 {
                    Interval { lo: 1, hi: 64 }
                } else {
                    Interval { lo: 0, hi: 64 }
                }
            } else if a_iv.lo >= 0 {
                Interval { lo: 0, hi: 63 }
            } else {
                Interval { lo: 0, hi: 64 }
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::NextMultipleOf
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (m_iv, m_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !m_iv.fits_i64() {
                return None;
            }
            // Soundness: requires a >= 0 && m >= 1
            if a_iv.lo < 0 || m_iv.lo < 1 {
                return None;
            }
            if m_iv.lo == m_iv.hi {
                let c = m_iv.lo;
                let lo_q = (a_iv.lo + c - 1) / c;
                let hi_q = (a_iv.hi + c - 1) / c;
                let res_iv = Interval {
                    lo: lo_q * c,
                    hi: hi_q * c,
                };
                if !res_iv.fits_i64() {
                    return None;
                }
                if lo_q == hi_q {
                    return Some((res_iv, Some(LinearExpr::from_const(res_iv.lo))));
                }
                // Represent exact multiple as `c * qk` so `result % c == 0` is universally provable!
                let qk = state.fresh_key(Interval { lo: lo_q, hi: hi_q });
                let rlin = LinearExpr::from_key(qk).scale(c)?;
                if let Some(al) = a_lin {
                    if let Some(d1) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = rlin
                        .sub(&al)
                        .and_then(|e| e.sub(&LinearExpr::from_const(c - 1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                return Some((res_iv, Some(rlin)));
            }
            let res_iv = Interval {
                lo: a_iv.lo,
                hi: a_iv.hi + (m_iv.hi - 1),
            };
            if !res_iv.fits_i64() {
                return None;
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                if let Some(d1) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d1);
                }
                if let Some(ml) = m_lin {
                    if let Some(d2) = rlin
                        .sub(&al)
                        .and_then(|e| e.sub(&ml))
                        .and_then(|e| e.add(&LinearExpr::from_const(1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier17(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 1 || args[0].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::Isqrt => {
            // Soundness: isqrt traps NX300 for negative inputs
            if a_iv.lo < 0 {
                return None;
            }
            let lo_r = (a_iv.lo as u64).isqrt() as i64;
            let hi_r = (a_iv.hi as u64).isqrt() as i64;
            let res_iv = Interval {
                lo: i128::from(lo_r),
                hi: i128::from(hi_r),
            };
            if lo_r == hi_r {
                return Some((res_iv, Some(LinearExpr::from_const(i128::from(lo_r)))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // Universal relational axiom for x >= 0: isqrt(x) <= x
                if let Some(d) = rlin.sub(&al) {
                    state.assume_linear_le_zero(&d);
                }
                // Tighter sound linear bound when lo_r >= 2 (x >= 4): lo_r * r <= r * r <= x
                if (2..=1_000_000).contains(&lo_r) {
                    if let Some(scaled) = rlin.scale(i128::from(lo_r)) {
                        if let Some(d2) = scaled.sub(&al) {
                            state.assume_linear_le_zero(&d2);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::SaturatingAbs => {
            if a_iv.lo >= 0 {
                let rlin = a_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(a_iv))));
                return Some((a_iv, rlin));
            }
            if a_iv.hi <= 0 {
                let lo_r = (a_iv.hi as i64).saturating_abs();
                let hi_r = (a_iv.lo as i64).saturating_abs();
                let res_iv = Interval {
                    lo: i128::from(lo_r),
                    hi: i128::from(hi_r),
                };
                if a_iv.lo > i128::from(i64::MIN) {
                    let rlin = a_lin
                        .and_then(|al| al.neg())
                        .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                    return res_iv.fits_i64().then_some((res_iv, rlin));
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(al) = a_lin {
                    if let Some(d) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let hi_r = (a_iv.lo as i64)
                .saturating_abs()
                .max((a_iv.hi as i64).saturating_abs());
            let res_iv = Interval {
                lo: 0,
                hi: i128::from(hi_r),
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                if let Some(d1) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d1);
                }
                if a_iv.lo > i128::from(i64::MIN) {
                    if let Some(neg_a) = al.neg() {
                        if let Some(d2) = neg_a.sub(&rlin) {
                            state.assume_linear_le_zero(&d2);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::SaturatingNeg => {
            let lo_r = (a_iv.hi as i64).saturating_neg();
            let hi_r = (a_iv.lo as i64).saturating_neg();
            let res_iv = Interval {
                lo: i128::from(lo_r),
                hi: i128::from(hi_r),
            };
            if a_iv.lo > i128::from(i64::MIN) {
                let rlin = a_lin
                    .and_then(|al| al.neg())
                    .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return res_iv.fits_i64().then_some((res_iv, rlin));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            res_iv.fits_i64().then_some((res_iv, Some(rlin)))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier16(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::AbsDiff
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            let mut diff_iv = Interval {
                lo: a_iv.lo - b_iv.hi,
                hi: a_iv.hi - b_iv.lo,
            };
            if let (Some(ref al), Some(ref bl)) = (&a_lin, &b_lin) {
                if let Some(d_lin) = al.sub(bl) {
                    if let Some(rb) = d_lin.bound_in(state) {
                        diff_iv = diff_iv.intersect(rb);
                    }
                }
            }
            if diff_iv.is_empty() {
                return None;
            }
            // Soundness: checked abs_diff traps NX300 if |a - b| > i64::MAX
            let max_abs = diff_iv.lo.unsigned_abs().max(diff_iv.hi.unsigned_abs());
            if max_abs > i64::MAX as u128 {
                return None;
            }
            if diff_iv.lo >= 0 {
                let res_lin = match (a_lin, b_lin) {
                    (Some(al), Some(bl)) => al.sub(&bl),
                    _ => None,
                }
                .or_else(|| Some(LinearExpr::from_key(state.fresh_key(diff_iv))));
                return diff_iv.fits_i64().then_some((diff_iv, res_lin));
            }
            if diff_iv.hi <= 0 {
                let res_iv = Interval {
                    lo: -diff_iv.hi,
                    hi: -diff_iv.lo,
                };
                let res_lin = match (b_lin, a_lin) {
                    (Some(bl), Some(al)) => bl.sub(&al),
                    _ => None,
                }
                .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return res_iv.fits_i64().then_some((res_iv, res_lin));
            }
            let res_iv = Interval {
                lo: 0,
                hi: max_abs as i128,
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                // Universal relational axioms: abs_diff(a, b) >= a - b AND abs_diff(a, b) >= b - a
                if let Some(ab) = al.sub(&bl) {
                    if let Some(d1) = ab.sub(&rlin) {
                        state.assume_linear_le_zero(&d1);
                    }
                }
                if let Some(ba) = bl.sub(&al) {
                    if let Some(d2) = ba.sub(&rlin) {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                if a_iv.lo >= 0 && b_iv.lo >= 0 {
                    if let Some(sum_ab) = al.add(&bl) {
                        if let Some(d3) = rlin.sub(&sum_ab) {
                            state.assume_linear_le_zero(&d3);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::SwapBytes | BuiltinOp::ReverseBits
            if args.len() == 1 && args[0].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi {
                let v = a_iv.lo as i64;
                let exact_i64 = if op == BuiltinOp::SwapBytes {
                    v.swap_bytes()
                } else {
                    v.reverse_bits()
                };
                return Some((
                    Interval::point(exact_i64),
                    Some(LinearExpr::from_const(i128::from(exact_i64))),
                ));
            }
            // SSA involution cancellation: swap_bytes(swap_bytes(x)) == x, reverse_bits(reverse_bits(x)) == x
            if let Some(ref al) = a_lin {
                if al.constant == 0 && al.coeffs.len() == 1 {
                    if let Some((&k, &1)) = al.coeffs.iter().next() {
                        if let Some((prev_op, orig_iv, orig_lin)) = state.sym_involution.get(&k) {
                            if *prev_op == op {
                                return Some((*orig_iv, Some(orig_lin.clone())));
                            }
                        }
                    }
                }
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            if let Some(al) = a_lin {
                state.sym_involution.insert(rk, (op, a_iv, al));
            }
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier15(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 1 || args[0].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::Ilog2 => {
            // Soundness: ilog2 traps NX300 unless x >= 1
            if a_iv.lo <= 0 {
                return None;
            }
            let lo_log = 63i128 - i128::from((a_iv.lo as i64).leading_zeros());
            let hi_log = 63i128 - i128::from((a_iv.hi as i64).leading_zeros());
            let res_iv = Interval {
                lo: lo_log,
                hi: hi_log,
            };
            if lo_log == hi_log {
                return Some((res_iv, Some(LinearExpr::from_const(lo_log))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // For all integer a >= 1: ilog2(a) <= a - 1  (i.e. rlin - al + 1 <= 0)
                if let Some(d) = rlin
                    .sub(&al)
                    .and_then(|e| e.add(&LinearExpr::from_const(1)))
                {
                    state.assume_linear_le_zero(&d);
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::NextPowerOfTwo => {
            // Soundness: next_power_of_two traps NX300 unless x <= 2^62
            const MAX_POW2: i128 = 1i128 << 62;
            if a_iv.hi > MAX_POW2 {
                return None;
            }
            let next_p2 = |v: i128| -> i128 {
                if v <= 1 {
                    1
                } else {
                    1i128 << (64u32 - ((v as i64 - 1) as u64).leading_zeros())
                }
            };
            let lo_p2 = next_p2(a_iv.lo);
            let hi_p2 = next_p2(a_iv.hi);
            let res_iv = Interval {
                lo: lo_p2,
                hi: hi_p2,
            };
            if lo_p2 == hi_p2 {
                return Some((res_iv, Some(LinearExpr::from_const(lo_p2))));
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let Some(al) = a_lin {
                // Universal lower bound: next_power_of_two(a) >= a  (al - rlin <= 0)
                if let Some(d_ge) = al.sub(&rlin) {
                    state.assume_linear_le_zero(&d_ge);
                }
                // For a >= 1: next_power_of_two(a) <= 2*a - 1  (rlin - 2*al + 1 <= 0)
                if a_iv.lo >= 1 {
                    if let Some(two_a) = al.scale(2) {
                        if let Some(d_ub) = rlin
                            .sub(&two_a)
                            .and_then(|e| e.add(&LinearExpr::from_const(1)))
                        {
                            state.assume_linear_le_zero(&d_ub);
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        _ => None,
    }
}

fn linear_divisible_pow2_bits(lin: &LinearExpr) -> Option<u32> {
    let mut acc: u128 = lin.constant.unsigned_abs();
    for &coeff in lin.coeffs.values() {
        acc |= coeff.unsigned_abs();
    }
    if acc == 0 {
        return None;
    }
    let tz = acc.trailing_zeros().min(62);
    (tz >= 1).then_some(tz)
}

#[inline(never)]
fn eval_rel_builtin_tier14(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    if args.len() != 2 || args[0].ty != TypeId::I64 || args[1].ty != TypeId::I64 {
        return None;
    }
    let (a_iv, a_lin) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
    let (b_iv, b_lin) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
    if !a_iv.fits_i64() || !b_iv.fits_i64() {
        return None;
    }
    match op {
        BuiltinOp::Shl => {
            // Soundness: shl traps NX300 unless 0 <= shift <= 63
            if b_iv.lo < 0 || b_iv.hi > 63 {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = i128::from(((a_iv.lo as i64 as u64) << (b_iv.lo as u32)) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if b_iv.lo == 0 && b_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            // Soundness: unsigned shift `a << s` equals `a * 2^s` ONLY when a >= 0, s <= 62,
            // and `a_hi * 2^s_hi <= i64::MAX` (no bit shifts into sign bit 63 or overflows u64).
            if a_iv.lo >= 0 && b_iv.hi <= 62 {
                let lo_mul = a_iv.lo.checked_mul(1i128 << (b_iv.lo as u32));
                let hi_mul = a_iv.hi.checked_mul(1i128 << (b_iv.hi as u32));
                if let (Some(lo), Some(hi)) = (lo_mul, hi_mul) {
                    if hi <= Interval::I64_MAX {
                        let res_iv = Interval { lo, hi };
                        if b_iv.lo == b_iv.hi {
                            let scale = 1i128 << (b_iv.lo as u32);
                            let scaled_lin = a_lin
                                .and_then(|al| al.scale(scale))
                                .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                            return Some((res_iv, scaled_lin));
                        }
                        let rk = state.fresh_key(res_iv);
                        let rlin = LinearExpr::from_key(rk);
                        if let Some(al) = a_lin {
                            if let Some(d) = al.sub(&rlin) {
                                state.assume_linear_le_zero(&d);
                            }
                        }
                        let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                        return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                    }
                }
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::BitOr | BuiltinOp::BitXor => {
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = i128::from(if op == BuiltinOp::BitOr {
                    (a_iv.lo as i64) | (b_iv.lo as i64)
                } else {
                    (a_iv.lo as i64) ^ (b_iv.lo as i64)
                });
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if a_iv.lo == 0 && a_iv.hi == 0 {
                return Some((b_iv, b_lin));
            }
            if b_iv.lo == 0 && b_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            if let (Some(al), Some(bl)) = (&a_lin, &b_lin) {
                if al == bl {
                    return if op == BuiltinOp::BitXor {
                        Some((Interval::point(0), Some(LinearExpr::from_const(0))))
                    } else {
                        Some((a_iv, a_lin))
                    };
                }
            }
            if a_iv.lo >= 0 && b_iv.lo >= 0 {
                // Disjoint bit-range exactness: if a >= 0 is divisible by 2^k and 0 <= b < 2^k,
                // then a & b == 0 identically, so (a | b) == (a ^ b) == a + b!
                let disjoint_a_hi = a_lin
                    .as_ref()
                    .and_then(linear_divisible_pow2_bits)
                    .is_some_and(|k| b_iv.hi < (1i128 << k));
                let disjoint_b_hi = b_lin
                    .as_ref()
                    .and_then(linear_divisible_pow2_bits)
                    .is_some_and(|k| a_iv.hi < (1i128 << k));
                if (disjoint_a_hi || disjoint_b_hi)
                    && a_iv
                        .hi
                        .checked_add(b_iv.hi)
                        .is_some_and(|s| s <= Interval::I64_MAX)
                {
                    let res_iv = Interval {
                        lo: a_iv.lo + b_iv.lo,
                        hi: a_iv.hi + b_iv.hi,
                    };
                    let sum_lin = match (a_lin, b_lin) {
                        (Some(al), Some(bl)) => al.add(&bl),
                        _ => None,
                    }
                    .or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                    return Some((res_iv, sum_lin));
                }

                // General non-negative upper bound: next_pow2_mask(max(a_hi, b_hi)) capped by a_hi + b_hi
                let max_u = a_iv.hi.max(b_iv.hi) as u64;
                let mask_hi = if max_u == 0 {
                    0i128
                } else {
                    i128::from(u64::MAX >> max_u.leading_zeros())
                };
                let sum_hi = a_iv.hi.saturating_add(b_iv.hi);
                let res_hi = mask_hi.min(sum_hi).min(Interval::I64_MAX);
                let res_lo = if op == BuiltinOp::BitOr {
                    a_iv.lo.max(b_iv.lo)
                } else {
                    0
                };
                let res_iv = Interval {
                    lo: res_lo,
                    hi: res_hi,
                };
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if op == BuiltinOp::BitOr {
                    if let Some(ref al) = a_lin {
                        if let Some(d) = al.sub(&rlin) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                    if let Some(ref bl) = b_lin {
                        if let Some(d) = bl.sub(&rlin) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                }
                if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                    if let Some(sum_ab) = al.add(&bl) {
                        if let Some(d) = rlin.sub(&sum_ab) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let full = Interval::full_i64();
            let rk = state.fresh_key(full);
            Some((full, Some(LinearExpr::from_key(rk))))
        }
        _ => None,
    }
}

#[inline(never)]
fn eval_rel_builtin_tier13(
    op: BuiltinOp,
    args: &[HirExpr],
    state: &mut RelState,
    fn_map: &HashMap<FnId, &HirFn>,
    proved: &HashMap<FnId, ProvedFnSummary>,
    all_loops_terminating: &mut bool,
) -> Option<(Interval, Option<LinearExpr>)> {
    match op {
        BuiltinOp::BitAnd
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = i128::from((a_iv.lo as i64) & (b_iv.lo as i64));
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if b_iv.lo >= 0 && b_iv.lo == b_iv.hi {
                let m = b_iv.lo;
                if (m & (m + 1)) == 0 && a_iv.lo >= 0 {
                    if a_iv.hi <= m {
                        return Some((a_iv, a_lin));
                    }
                    // Exact Euclidean remainder decomposition for power-of-two mask m = 2^k - 1:
                    // if a >= 0 and a == c*Q + R with c = m + 1 and 0 <= R < c universally,
                    // then bit_and(a, m) == R identically!
                    if (1..(1i128 << 62)).contains(&m) {
                        if let Some(ref al) = a_lin {
                            let c = m + 1;
                            let mut r_coeffs = BTreeMap::new();
                            for (&k, &coeff) in &al.coeffs {
                                if coeff % c != 0 {
                                    r_coeffs.insert(k, coeff);
                                }
                            }
                            let rem_lin = LinearExpr {
                                constant: al.constant.rem_euclid(c),
                                coeffs: r_coeffs,
                            };
                            if let Some(rem_iv) = rem_lin.bound_in(state) {
                                if rem_iv.lo >= 0 && rem_iv.hi < c && rem_iv.fits_i64() {
                                    return Some((rem_iv, Some(rem_lin)));
                                }
                            }
                        }
                    }
                }
            }
            if a_iv.lo >= 0 && a_iv.lo == a_iv.hi {
                let m = a_iv.lo;
                if (m & (m + 1)) == 0 && b_iv.lo >= 0 {
                    if b_iv.hi <= m {
                        return Some((b_iv, b_lin));
                    }
                    if (1..(1i128 << 62)).contains(&m) {
                        if let Some(ref bl) = b_lin {
                            let c = m + 1;
                            let mut r_coeffs = BTreeMap::new();
                            for (&k, &coeff) in &bl.coeffs {
                                if coeff % c != 0 {
                                    r_coeffs.insert(k, coeff);
                                }
                            }
                            let rem_lin = LinearExpr {
                                constant: bl.constant.rem_euclid(c),
                                coeffs: r_coeffs,
                            };
                            if let Some(rem_iv) = rem_lin.bound_in(state) {
                                if rem_iv.lo >= 0 && rem_iv.hi < c && rem_iv.fits_i64() {
                                    return Some((rem_iv, Some(rem_lin)));
                                }
                            }
                        }
                    }
                }
            }
            let res_iv = if a_iv.lo >= 0 && b_iv.lo >= 0 {
                Interval {
                    lo: 0,
                    hi: a_iv.hi.min(b_iv.hi),
                }
            } else if b_iv.lo >= 0 {
                Interval { lo: 0, hi: b_iv.hi }
            } else if a_iv.lo >= 0 {
                Interval { lo: 0, hi: a_iv.hi }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if a_iv.lo >= 0 {
                if let Some(al) = a_lin {
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            if b_iv.lo >= 0 {
                if let Some(bl) = b_lin {
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::Shr
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (s_iv, _) = eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            // Soundness: shr traps NX300 unless 0 <= shift <= 63
            if !a_iv.fits_i64() || s_iv.lo < 0 || s_iv.hi > 63 {
                return None;
            }
            if a_iv.lo == a_iv.hi && s_iv.lo == s_iv.hi {
                let exact = i128::from(((a_iv.lo as i64 as u64) >> (s_iv.lo as u32)) as i64);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            if s_iv.lo == 0 && s_iv.hi == 0 {
                return Some((a_iv, a_lin));
            }
            if a_iv.lo >= 0 {
                let res_iv = Interval {
                    lo: a_iv.lo >> (s_iv.hi as u32),
                    hi: a_iv.hi >> (s_iv.lo as u32),
                };
                if s_iv.lo == s_iv.hi && (1..=62).contains(&s_iv.lo) {
                    if let Some(ref al) = a_lin {
                        let c = 1i128 << (s_iv.lo as u32);
                        // Exact Euclidean decomposition: al == c * quot_lin + rem_lin.
                        // If 0 <= rem_lin < c universally, then floor(al / c) == quot_lin identically.
                        let mut q_coeffs = BTreeMap::new();
                        let mut r_coeffs = BTreeMap::new();
                        for (&k, &coeff) in &al.coeffs {
                            if coeff % c == 0 {
                                let q = coeff / c;
                                if q != 0 {
                                    q_coeffs.insert(k, q);
                                }
                            } else {
                                r_coeffs.insert(k, coeff);
                            }
                        }
                        let quot_lin = LinearExpr {
                            constant: al.constant.div_euclid(c),
                            coeffs: q_coeffs,
                        };
                        let rem_lin = LinearExpr {
                            constant: al.constant.rem_euclid(c),
                            coeffs: r_coeffs,
                        };
                        if let Some(rem_iv) = rem_lin.bound_in(state) {
                            if rem_iv.lo >= 0 && rem_iv.hi < c {
                                let q_iv = quot_lin
                                    .bound_in(state)
                                    .map(|iv| iv.intersect(res_iv))
                                    .unwrap_or(res_iv);
                                if !q_iv.is_empty() && q_iv.fits_i64() {
                                    return Some((q_iv, Some(quot_lin)));
                                }
                            }
                        }
                    }
                }
                let rk = state.fresh_key(res_iv);
                let rlin = LinearExpr::from_key(rk);
                if let Some(al) = a_lin {
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                    if s_iv.lo == s_iv.hi && (1..=62).contains(&s_iv.lo) {
                        let c = 1i128 << (s_iv.lo as u32);
                        if let Some(cq) = rlin.scale(c) {
                            if let Some(d1) = cq.sub(&al) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = al
                                .sub(&cq)
                                .and_then(|e| e.add(&LinearExpr::from_const(-(c - 1))))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                }
                let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
            }
            let res_iv = if s_iv.lo >= 1 {
                Interval {
                    lo: 0,
                    hi: i128::from(u64::MAX >> (s_iv.lo as u32)),
                }
            } else {
                Interval::full_i64()
            };
            let rk = state.fresh_key(res_iv);
            res_iv
                .fits_i64()
                .then_some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Signum if args.len() == 1 && args[0].ty == TypeId::I64 => {
            let (a_iv, _) = eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() {
                return None;
            }
            if a_iv.lo > 0 {
                return Some((Interval::point(1), Some(LinearExpr::from_const(1))));
            }
            if a_iv.hi < 0 {
                return Some((Interval::point(-1), Some(LinearExpr::from_const(-1))));
            }
            if a_iv.lo == 0 && a_iv.hi == 0 {
                return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
            }
            let res_iv = Interval {
                lo: if a_iv.lo < 0 { -1 } else { 0 },
                hi: if a_iv.hi > 0 { 1 } else { 0 },
            };
            let rk = state.fresh_key(res_iv);
            Some((res_iv, Some(LinearExpr::from_key(rk))))
        }
        BuiltinOp::Midpoint
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = (a_iv.lo + b_iv.lo).div_euclid(2);
                return Some((
                    Interval {
                        lo: exact,
                        hi: exact,
                    },
                    Some(LinearExpr::from_const(exact)),
                ));
            }
            let res_iv = Interval {
                lo: (a_iv.lo + b_iv.lo).div_euclid(2),
                hi: (a_iv.hi + b_iv.hi).div_euclid(2),
            };
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if let (Some(al), Some(bl)) = (a_lin, b_lin) {
                if let (Some(two_m), Some(sum_ab)) = (rlin.scale(2), al.add(&bl)) {
                    // 2*m <= a + b  AND  a + b - 2*m <= 1
                    if let Some(d1) = two_m.sub(&sum_ab) {
                        state.assume_linear_le_zero(&d1);
                    }
                    if let Some(d2) = sum_ab
                        .sub(&two_m)
                        .and_then(|e| e.add(&LinearExpr::from_const(-1)))
                    {
                        state.assume_linear_le_zero(&d2);
                    }
                }
                let a_le_b = a_iv.hi <= b_iv.lo
                    || al
                        .sub(&bl)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0);
                let b_le_a = b_iv.hi <= a_iv.lo
                    || bl
                        .sub(&al)
                        .and_then(|d| d.bound_in(state))
                        .is_some_and(|b| b.hi <= 0);
                if a_le_b {
                    if let Some(d) = al.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                    if let Some(d) = rlin.sub(&bl) {
                        state.assume_linear_le_zero(&d);
                    }
                } else if b_le_a {
                    if let Some(d) = bl.sub(&rlin) {
                        state.assume_linear_le_zero(&d);
                    }
                    if let Some(d) = rlin.sub(&al) {
                        state.assume_linear_le_zero(&d);
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        BuiltinOp::DivEuclid | BuiltinOp::RemEuclid
            if args.len() == 2 && args[0].ty == TypeId::I64 && args[1].ty == TypeId::I64 =>
        {
            let (a_iv, a_lin) =
                eval_rel_expr(&args[0], state, fn_map, proved, all_loops_terminating)?;
            let (b_iv, b_lin) =
                eval_rel_expr(&args[1], state, fn_map, proved, all_loops_terminating)?;
            if !a_iv.fits_i64() || !b_iv.fits_i64() {
                return None;
            }
            // Soundness: traps on b == 0 or (a == i64::MIN && b == -1)
            if b_iv.lo <= 0 && b_iv.hi >= 0 {
                return None;
            }
            if a_iv.lo <= Interval::I64_MIN && b_iv.lo <= -1 && b_iv.hi >= -1 {
                return None;
            }
            if a_iv.lo == a_iv.hi && b_iv.lo == b_iv.hi {
                let exact = if op == BuiltinOp::DivEuclid {
                    a_iv.lo.div_euclid(b_iv.lo)
                } else {
                    a_iv.lo.rem_euclid(b_iv.lo)
                };
                let iv = Interval {
                    lo: exact,
                    hi: exact,
                };
                return iv
                    .fits_i64()
                    .then_some((iv, Some(LinearExpr::from_const(exact))));
            }
            if op == BuiltinOp::RemEuclid {
                if b_iv.lo == b_iv.hi && b_iv.lo >= 1 {
                    let c = b_iv.lo;
                    if let Some(ref al) = a_lin {
                        if al.constant % c == 0 && al.coeffs.values().all(|&k| k % c == 0) {
                            return Some((Interval::point(0), Some(LinearExpr::from_const(0))));
                        }
                    }
                }
                if b_iv.lo >= 1 {
                    let hi = if a_iv.lo >= 0 {
                        (b_iv.hi - 1).min(a_iv.hi)
                    } else {
                        b_iv.hi - 1
                    };
                    let res_iv = Interval { lo: 0, hi };
                    let rk = state.fresh_key(res_iv);
                    let rlin = LinearExpr::from_key(rk);
                    if let Some(bl) = b_lin {
                        // rem <= b - 1 for ALL signed a (even negative a!)
                        if let Some(d) = rlin
                            .sub(&bl)
                            .and_then(|e| e.add(&LinearExpr::from_const(1)))
                        {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                    if a_iv.lo >= 0 {
                        if let Some(al) = a_lin {
                            if let Some(d) = rlin.sub(&al) {
                                state.assume_linear_le_zero(&d);
                            }
                        }
                    }
                    let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
                    return final_iv.fits_i64().then_some((final_iv, Some(rlin)));
                }
                let max_abs_b = (-b_iv.lo).max(-b_iv.hi);
                let res_iv = Interval {
                    lo: 0,
                    hi: max_abs_b - 1,
                };
                let rk = state.fresh_key(res_iv);
                return res_iv
                    .fits_i64()
                    .then_some((res_iv, Some(LinearExpr::from_key(rk))));
            }
            // DivEuclid
            if b_iv.lo == 1 && b_iv.hi == 1 {
                return Some((a_iv, a_lin));
            }
            if b_iv.lo == -1 && b_iv.hi == -1 {
                let res_iv = Interval {
                    lo: -a_iv.hi,
                    hi: -a_iv.lo,
                };
                let neg_lin = a_lin.and_then(|al| al.scale(-1));
                let final_lin =
                    neg_lin.or_else(|| Some(LinearExpr::from_key(state.fresh_key(res_iv))));
                return res_iv.fits_i64().then_some((res_iv, final_lin));
            }
            let corners = [
                a_iv.lo.div_euclid(b_iv.lo),
                a_iv.lo.div_euclid(b_iv.hi),
                a_iv.hi.div_euclid(b_iv.lo),
                a_iv.hi.div_euclid(b_iv.hi),
            ];
            let res_iv = Interval {
                lo: *corners.iter().min()?,
                hi: *corners.iter().max()?,
            };
            if !res_iv.fits_i64() {
                return None;
            }
            let rk = state.fresh_key(res_iv);
            let rlin = LinearExpr::from_key(rk);
            if b_iv.lo >= 1 {
                if let Some(al) = a_lin {
                    if a_iv.lo >= 0 {
                        if let Some(d) = rlin.sub(&al) {
                            state.assume_linear_le_zero(&d);
                        }
                    }
                    if b_iv.lo == b_iv.hi {
                        let c = b_iv.lo;
                        if let Some(cq) = rlin.scale(c) {
                            // For Euclidean division by constant c >= 1, c*q <= a <= c*q + c - 1 holds for ALL signed a!
                            if let Some(d1) = cq.sub(&al) {
                                state.assume_linear_le_zero(&d1);
                            }
                            if let Some(d2) = al
                                .sub(&cq)
                                .and_then(|e| e.add(&LinearExpr::from_const(-(c - 1))))
                            {
                                state.assume_linear_le_zero(&d2);
                            }
                        }
                    }
                }
            }
            let final_iv = state.sym_intervals.get(&rk).copied().unwrap_or(res_iv);
            final_iv.fits_i64().then_some((final_iv, Some(rlin)))
        }
        _ => None,
    }
}
