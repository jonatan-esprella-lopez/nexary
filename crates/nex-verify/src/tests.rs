use super::*;

#[test]
fn all_formal_and_differential_invariants_pass() {
    let rep = run_all_invariants().expect("invariants must hold");
    assert!(rep.all_invariants_hold);
    assert_eq!(rep.three_way_programs_checked, 200);
    assert_eq!(rep.three_way_f64_programs_checked, 50);
    assert_eq!(rep.four_way_adt_programs_checked, 10);
    assert_eq!(rep.four_way_heap_programs_checked, 6);
    assert_eq!(rep.four_way_proof_elision_programs_checked, 5);
    assert_eq!(rep.four_way_simd_programs_checked, 4);
    assert_eq!(rep.four_way_stage6_programs_checked, 4);
    assert_eq!(rep.model_check_models_verified, 4);
    assert_eq!(rep.wasm_programs_checked, 279);
    assert!(rep.contracts_cases_verified >= 100);
    assert_eq!(rep.contracts_universally_proven, 31);
    assert_eq!(rep.capability_matrix_checked, 160);
    assert!(rep.path_traversal_cases_blocked >= 12);
    assert_eq!(rep.parser_fuzz_cases_survived, 500);
}

#[test]
fn bounded_contract_prover_verifies_sound_and_catches_counterexample() {
    let sound = r#"
fn safe_double(x: i64) -> i64
    requires(x >= -1000 && x <= 1000)
    ensures(result >= -2000 && result <= 2000)
{
    return x * 2;
}
"#;
    let mir_ok = lower_and_check(&analyze(&parse(sound).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir_ok).expect("sound contract must verify");
    assert_eq!(rep.functions_checked, 1);
    assert_eq!(rep.universally_proven_functions, 1);
    assert!(rep.functions[0].overflow_free_proven);
    assert_eq!(rep.functions[0].proof_level, "universally_proven");
    assert!(rep.total_admissible_verified >= 9);

    let buggy = r#"
fn broken(x: i64) -> i64
    requires(x >= 0)
    ensures(result > 0)
{
    return x;
}
"#;
    let mir_bad = lower_and_check(&analyze(&parse(buggy).expect("p")).expect("s")).expect("m");
    let err = verify_contracts_bounded(&mir_bad).expect_err("must find counterexample");
    assert!(err.contains("CONTRAEJEMPLO"));
    assert!(err.contains("broken(0)"));
}

#[test]
fn relational_linear_prover_proves_withdraw_max_abs_diff_and_rejects_unsound() {
    let src = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn max_two(a: i64, b: i64) -> i64
    ensures(result >= a && result >= b && (result == a || result == b))
{
    if a >= b {
        return a;
    }
    return b;
}

fn abs_diff_nonneg(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= 0)
    ensures(result >= 0 && (result == a - b || result == b - a))
{
    if a >= b {
        return a - b;
    }
    return b - a;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all relational contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    for f in &rep.functions {
        assert!(
            f.overflow_free_proven,
            "{} must be proven overflow-free",
            f.name
        );
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven",
            f.name
        );
    }

    // Soundness check: unbounded `a + b` with `a >= 0 && b >= 0` CAN overflow at i64::MAX!
    let ov_src = r#"
fn risky_add(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= 0)
    ensures(result >= a)
{
    return a + b;
}
"#;
    let ov_mir = lower_and_check(&analyze(&parse(ov_src).expect("p")).expect("s")).expect("m");
    let (ov_free, univ, _) = prove_fn_intervals_universally(&ov_mir.hir.functions[0]);
    assert!(!ov_free, "risky_add MUST NOT be marked overflow-free");
    assert!(!univ, "risky_add MUST NOT be marked universally proven");
}

#[test]
fn inductive_loop_prover_verifies_count_up_sum_range_and_rejects_broken_invariant() {
    let src = r#"
fn count_up(n: i64) -> i64
    requires(n >= 0 && n <= 1000000)
    ensures(result == n)
{
    let mut i = 0;
    while i < n
        invariant(i >= 0 && i <= n)
        decreases(n - i)
    {
        i += 1;
    }
    return i;
}

fn sum_range(n: i64) -> i64
    requires(n >= 0 && n <= 1000)
    ensures(result >= 0 && result <= 1000000)
{
    let mut i = 1;
    let mut acc = 0;
    while i <= n
        invariant(i >= 1 && i <= n + 1 && acc >= 0 && acc <= (i - 1) * 1000)
        decreases(n - i)
    {
        acc += i;
        i += 1;
    }
    return acc;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("inductive loops must verify");
    assert_eq!(rep.functions_checked, 2);
    assert_eq!(rep.universally_proven_functions, 2);
    assert_eq!(rep.termination_proven_functions, 2);
    for f in &rep.functions {
        assert!(f.overflow_free_proven, "{} must be overflow-free", f.name);
        assert!(
            f.termination_proven,
            "{} must prove total termination",
            f.name
        );
        assert_eq!(f.proof_level, "universally_proven");
    }

    // Broken invariant (fails inductive step when i increments to n) -> catches counterexample!
    let bad_inv = r#"
fn broken_loop(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n
        invariant(i < n)
    {
        i += 1;
    }
    return i;
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_inv).expect("p")).expect("s")).expect("m");
    let (ov, univ, term) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(!ov && !univ && !term, "broken invariant MUST NOT be proven");
    let err = verify_contracts_bounded(&bad_mir)
        .expect_err("broken invariant must produce runtime counterexample");
    assert!(err.contains("CONTRAEJEMPLO"));

    // Non-decreasing variant `decreases(i)` fails both formal prover and runtime counterexample!
    let bad_dec = r#"
fn non_decreasing(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n
        invariant(i >= 0 && i <= n)
        decreases(i)
    {
        i += 1;
    }
    return i;
}
"#;
    let bad_dec_mir =
        lower_and_check(&analyze(&parse(bad_dec).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, term2) = prove_fn_intervals_universally(&bad_dec_mir.hir.functions[0]);
    assert!(
        !ov2 && !univ2 && !term2,
        "increasing variant MUST NOT be proven terminating"
    );
    let err2 = verify_contracts_bounded(&bad_dec_mir)
        .expect_err("non-decreasing variant must trigger runtime counterexample");
    assert!(err2.contains("CONTRAEJEMPLO"));
}

#[test]
fn four_way_checked_bitwise_parity_across_mir_cranelift_and_wasm() {
    let src = r#"
fn mix(x: i64) -> i64 {
    let a = bit_xor(shl(x, 3), shr(x, 1));
    return bit_or(bit_and(a, 65535), 7);
}
fn shift_var(s: i64) -> i64 {
    return shl(-1, s);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let clif_mix = compile_unary_i64_fn(&mir, "mix").expect("clif mix");
    let clif_sh = compile_unary_i64_fn(&mir, "shift_var").expect("clif shift");
    let wasm = emit_wasm_bytes(&mir).expect("wasm");

    for &arg in &[-1024i64, -1, 0, 1, 42, 999_999] {
        let mir_res = match eval_fn_contract_case(&mir, mir.hir.functions[0].id, &[Value::I64(arg)])
        {
            ContractEvalOutcome::Verified(Value::I64(v)) => Outcome::Ok(v),
            _ => Outcome::Trap,
        };
        let clif_res = match clif_mix.call(arg) {
            Ok(v) => Outcome::Ok(v),
            Err(_) => Outcome::Trap,
        };
        let wasm_res = eval_wasm_unary_i64(&wasm.bytes, "mix", arg).expect("wasm mix");
        assert_eq!(mir_res, clif_res, "MIR vs Cranelift mismatch on arg={arg}");
        assert_eq!(mir_res, wasm_res, "MIR vs Wasm mismatch on arg={arg}");
    }

    // Shift bounds traps MUST agree across MIR, Cranelift, and Wasm!
    for &shift in &[-1i64, 0, 1, 63, 64] {
        let mir_res =
            match eval_fn_contract_case(&mir, mir.hir.functions[1].id, &[Value::I64(shift)]) {
                ContractEvalOutcome::Verified(Value::I64(v)) => Outcome::Ok(v),
                _ => Outcome::Trap,
            };
        let clif_res = match clif_sh.call(shift) {
            Ok(v) => Outcome::Ok(v),
            Err(_) => Outcome::Trap,
        };
        let wasm_res = eval_wasm_unary_i64(&wasm.bytes, "shift_var", shift).expect("wasm sh");
        assert_eq!(
            mir_res, clif_res,
            "shift MIR vs Cranelift mismatch on s={shift}"
        );
        assert_eq!(mir_res, wasm_res, "shift MIR vs Wasm mismatch on s={shift}");
        if !(0..=63).contains(&shift) {
            assert_eq!(
                mir_res,
                Outcome::Trap,
                "out-of-range shift {shift} must trap"
            );
        }
    }
}

#[test]
fn interprocedural_contract_prover_verifies_modular_composition_and_rejects_bad_callsite() {
    // Order-independent modular composition: caller declared BEFORE its callees!
    let src = r#"
fn double_debit(balance: i64, req1: i64, req2: i64) -> i64
    requires(balance >= 200 && balance <= 1000000)
    ensures(result >= 0 && result <= balance)
{
    let after1 = apply_safe_debit(balance, req1);
    let step2 = clamp_percent(req2);
    if step2 > 0 && step2 <= after1 {
        return withdraw(after1, step2);
    }
    return after1;
}

fn apply_safe_debit(balance: i64, raw_req: i64) -> i64
    requires(balance >= 100 && balance <= 1000000)
    ensures(result >= 0 && result <= balance)
{
    let bounded = clamp_percent(raw_req);
    if bounded > 0 {
        let after_debit = withdraw(balance, bounded);
        assert(after_debit >= 0 && after_debit < balance);
        return after_debit;
    }
    return balance;
}

fn clamp_percent(v: i64) -> i64
    ensures(result >= 0 && result <= 100)
{
    return max(0, min(v, 100));
}

fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("modular composition must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert!(f.overflow_free_proven, "{} must be overflow-free", f.name);
        assert!(f.termination_proven, "{} must be terminating", f.name);
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven",
            f.name
        );
    }

    // Unproven call-site precondition: balance >= 0 does NOT guarantee 50 <= balance!
    let bad_call = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn unsafe_caller(balance: i64) -> i64
    requires(balance >= 0 && balance <= 1000)
    ensures(result >= 0)
{
    return withdraw(balance, 50);
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_call).expect("p")).expect("s")).expect("m");
    let proofs = compute_modular_proofs(&bad_mir);
    let caller_id = bad_mir.hir.functions[1].id;
    let caller_res = proofs.get(&caller_id).expect("caller proof outcome");
    assert!(
        !caller_res.overflow_free && !caller_res.univ_proven && !caller_res.termination_proven,
        "unsafe_caller MUST NOT be universally proven when callee precondition can fail"
    );
    assert!(!caller_res.notes.is_empty());
    let err =
        verify_contracts_bounded(&bad_mir).expect_err("unsafe_caller must produce counterexample");
    assert!(err.contains("CONTRAEJEMPLO"));

    // Direct recursion MUST NOT assume its own contract circularly!
    let rec_src = r#"
fn bogus_rec(n: i64) -> i64
    requires(n >= 0 && n <= 10)
    ensures(result == 42)
{
    return bogus_rec(n);
}
"#;
    let rec_mir = lower_and_check(&analyze(&parse(rec_src).expect("p")).expect("s")).expect("m");
    let rec_proofs = compute_modular_proofs(&rec_mir);
    let rec_res = rec_proofs
        .get(&rec_mir.hir.functions[0].id)
        .expect("rec proof outcome");
    assert!(
        !rec_res.overflow_free && !rec_res.univ_proven && !rec_res.termination_proven,
        "recursive function MUST NOT assume its own contract circularly"
    );
}

#[test]
fn for_range_modulo_and_proof_notes_verifier() {
    let src = r#"
fn static_sum_5(base: i64) -> i64
    requires(base >= 0 && base <= 1000)
    ensures(result == base + 10)
{
    let mut acc = base;
    for i in 0..5 {
        acc += i;
    }
    return acc;
}

fn bucket_hash(x: i64, buckets: i64) -> i64
    requires(x >= 0 && buckets >= 1 && buckets <= 64)
    ensures(result >= 0 && result < 64)
{
    return x % buckets;
}

fn sum_bounded_for(n: i64) -> i64
    requires(n >= 0 && n <= 1000)
    ensures(result >= 0 && result <= 1000000)
{
    let mut acc = 0;
    for i in 0..n {
        acc += i;
    }
    return acc;
}

fn unannotated_while(n: i64) -> i64
    requires(n >= 0 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n {
        i += 1;
    }
    return i;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions[..3] {
        assert_eq!(f.proof_level, "universally_proven", "{} must prove", f.name);
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
        assert!(f.proof_notes.is_empty());
    }
    let unann = &rep.functions[3];
    assert_eq!(unann.name, "unannotated_while");
    assert_eq!(unann.proof_level, "bounded_grid_only");
    assert!(
        unann.proof_notes.iter().any(|n| n.contains("invariant")),
        "expected diagnostic note explaining missing while invariant: {:?}",
        unann.proof_notes
    );

    // Soundness: modulo by divisor that can be 0 MUST NOT be proven!
    let bad_mod = r#"
fn risky_mod(x: i64, d: i64) -> i64
    requires(x >= 0 && d >= 0 && d <= 10)
    ensures(result >= 0)
{
    return x % d;
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_mod).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        !ov && !univ,
        "modulo with possible 0 divisor MUST NOT prove"
    );
}

#[test]
fn square_monotonicity_bitnot_pow_and_inclusive_for_verifier() {
    let src = r#"
fn square_plus_one(x: i64) -> i64
    requires(x >= -10000 && x <= 10000)
    ensures(result >= 1 && result <= 100000001)
{
    return x * x + 1;
}

fn bit_not_involution(x: i64) -> i64
    ensures(result == x)
{
    return bit_not(bit_not(x));
}

fn even_power_nonneg(x: i64) -> i64
    requires(x >= -100 && x <= 100)
    ensures(result >= 0 && result <= 100000000)
{
    return pow_i64(x, 4);
}

fn sum_inclusive_cubes_like(n: i64) -> i64
    requires(n >= 0 && n <= 50)
    ensures(result >= 0 && result <= 125000)
{
    let mut acc = 0;
    for i in 1..=n {
        acc += i * i;
    }
    return acc;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: x * x without bounding x CAN overflow i64, so it MUST NOT prove universally!
    let ov_sq = r#"
fn risky_sq(x: i64) -> i64
    ensures(result >= 0)
{
    return x * x;
}
"#;
    let ov_mir = lower_and_check(&analyze(&parse(ov_sq).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&ov_mir.hir.functions[0]);
    assert!(
        !ov && !univ,
        "unbounded x * x can overflow and must NOT prove"
    );
}

#[test]
fn if_expr_and_clamp_relational_prover() {
    let src = r#"
fn max_expr(a: i64, b: i64) -> i64
    ensures(result >= a && result >= b && (result == a || result == b))
{
    return if a >= b { a } else { b };
}

fn safe_div_expr(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 10000 && b >= 0 && b <= 100)
    ensures(result >= 0 && result <= 10000)
{
    return if b > 0 { a / b } else { 0 };
}

fn clamp_symbolic(x: i64, lo: i64, hi: i64) -> i64
    requires(lo <= hi)
    ensures(result >= lo && result <= hi)
{
    return clamp(x, lo, hi);
}

fn clamp_and_classify(x: i64) -> i64
    ensures(result >= 1 && result <= 3)
{
    let c = clamp(x, 0, 100);
    return if c >= 80 { 3 } else if c >= 40 { 2 } else { 1 };
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: clamp without proving lo <= hi CAN trap at runtime, so MUST NOT prove!
    let bad_clamp = r#"
fn risky_clamp(x: i64, lo: i64, hi: i64) -> i64
    ensures(result >= lo)
{
    return clamp(x, lo, hi);
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_clamp).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        !ov && !univ,
        "clamp without proven lo <= hi can trap and must NOT prove"
    );
}

#[test]
fn bit_counts_match_expr_and_while_break_relational_prover() {
    let src = r#"
fn bit_bounds(x: i64) -> i64
    requires(x >= 1 && x <= 255)
    ensures(result >= 57 && result <= 190)
{
    return count_ones(x) + leading_zeros(x) + trailing_zeros(x);
}

fn match_max(a: i64, b: i64) -> i64
    ensures(result >= a && result >= b && (result == a || result == b))
{
    return match a >= b {
        true => a,
        false => b,
    };
}

fn capped_scan_break(n: i64, limit: i64) -> i64
    requires(n >= 0 && n <= 1000 && limit >= 0 && limit <= 1000)
    ensures(result >= 0 && result <= 1000)
{
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        if acc >= limit {
            break;
        }
        acc += 1;
        i += 1;
    }
    return acc;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: mutating `acc` BEFORE `break` outside the postcondition MUST NOT prove!
    let bad_break = r#"
fn unsafe_break_mutation(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result <= 10)
{
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        acc = 999;
        break;
    }
    return acc;
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_break).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        ov && !univ,
        "mutation before break violates ensures(result <= 10) and MUST NOT universally prove"
    );
}

#[test]
fn i64_match_rotations_and_while_continue_prover() {
    let src = r#"
fn safe_reciprocal_match(x: i64) -> i64
    requires(x >= 0 && x <= 1000)
    ensures(result >= 0 && result <= 1000)
{
    return match x {
        0 => 0,
        _ => 1000 / x,
    };
}

fn rotate_safe_weight(x: i64, shift: i64) -> i64
    requires(shift >= 0 && shift <= 63)
    ensures(result >= 0 && result <= 64)
{
    let r = rotate_left(x, shift);
    return count_ones(r);
}

fn skip_evens_continue(n: i64) -> i64
    requires(n >= 0 && n <= 500)
    ensures(result >= 0 && result <= 500)
{
    let mut i = 0;
    let mut acc = 0;
    while i < n
        invariant(i >= 0 && i <= n && acc >= 0 && acc <= i)
        decreases(n - i)
    {
        if i % 2 == 0 {
            i += 1;
            continue;
        }
        acc += 1;
        i += 1;
    }
    return acc;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: `continue` without decrementing `decreases(n - i)` (infinite loop!) MUST NOT prove!
    let bad_cont = r#"
fn infinite_continue(n: i64) -> i64
    requires(n >= 1 && n <= 10)
    ensures(result >= 0)
{
    let mut i = 0;
    while i < n
        invariant(i >= 0 && i <= n)
        decreases(n - i)
    {
        if i == 0 {
            continue;
        }
        i += 1;
    }
    return i;
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_cont).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        !ov && !univ,
        "continue without variant decrement MUST NOT prove"
    );

    // Soundness 2: `rotate_left` with unproven shift (could be < 0 or > 63) MUST NOT prove!
    let bad_rot = r#"
fn risky_rotate(x: i64, shift: i64) -> i64
    ensures(result >= 0)
{
    return count_ones(rotate_left(x, shift));
}
"#;
    let rot_mir = lower_and_check(&analyze(&parse(bad_rot).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&rot_mir.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "rotate_left without shift in [0, 63] can trap and MUST NOT prove"
    );
}

#[test]
fn match_ranges_saturating_and_for_break_continue_prover() {
    let src = r#"
fn safe_range_or_div(x: i64) -> i64
    requires(x >= -50 && x <= 200)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        -50..=-1 | 0 => 0,
        1..=10 | 20..=30 => 100 / x,
        _ => 100 / x,
    };
}

fn sat_math_never_overflows(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= 0)
    ensures(result >= 0)
{
    let s = saturating_add(a, b);
    let m = saturating_mul(s, 2);
    return saturating_sub(m, 0);
}

fn for_skip_and_break(n: i64) -> i64
    requires(n >= 0 && n <= 120)
    ensures(result >= 0 && result <= 120)
{
    let mut acc = 0;
    for i in 0..n {
        if i % 2 == 0 {
            continue;
        }
        if acc >= 50 {
            break;
        }
        acc += 1;
    }
    return acc;
}

fn small_const_for_break_continue(limit: i64) -> i64
    requires(limit >= 0 && limit <= 20)
    ensures(result >= 0 && result <= 20)
{
    let mut acc = 0;
    for i in 0..10 {
        if i % 2 == 0 {
            continue;
        }
        if acc >= limit {
            break;
        }
        acc += 1;
    }
    return acc;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-9 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: `for` break mutating `acc` beyond postcondition MUST NOT prove!
    let bad_break = r#"
fn bad_for_break(n: i64) -> i64
    requires(n >= 0 && n <= 10)
    ensures(result >= 0 && result <= 10)
{
    let mut acc = 0;
    for i in 0..n {
        if i == 5 {
            acc = 500;
            break;
        }
        acc += 1;
    }
    return acc;
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_break).expect("p")).expect("s")).expect("m");
    let (_, univ_bad, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        !univ_bad,
        "for loop with out-of-bounds break mutation MUST NOT universally prove"
    );
    let err = verify_contracts_bounded(&bad_mir)
        .expect_err("bounded checker must catch bad_for_break counterexample");
    assert!(err.contains("CONTRAEJEMPLO"));

    // Soundness 2: `match` range that fails to exclude `0` before `100 / x` MUST NOT prove!
    let bad_range = r#"
fn bad_range_div(x: i64) -> i64
    requires(x >= -5 && x <= 5)
    ensures(result >= -100 && result <= 100)
{
    return match x {
        -5..=-1 => 0,
        _ => 100 / x,
    };
}
"#;
    let bad_range_mir =
        lower_and_check(&analyze(&parse(bad_range).expect("p")).expect("s")).expect("m");
    let (ov_bad, univ_r_bad, _) = prove_fn_intervals_universally(&bad_range_mir.hir.functions[0]);
    assert!(
        !ov_bad && !univ_r_bad,
        "range match leaving 0 in wildcard before division MUST NOT prove"
    );
}

#[test]
fn match_guards_and_wrapping_math_prover() {
    let src = r#"
fn guarded_div_i64(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        0..=100 if x > 0 => 100 / x,
        _ => 0,
    };
}

fn lazy_guard_under_range(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        1..=100 if 100 / x >= 10 => 100 / x,
        1..=100 => 100 / x,
        _ => 0,
    };
}

fn guarded_bool_stmt_match(x: i64, enable: i64) -> i64
    requires(x >= -10 && x <= 100 && enable >= 0 && enable <= 1)
    ensures(result >= 0 && result <= 100)
{
    let mut out = 0;
    match enable > 0 {
        true if x > 0 => {
            out = 100 / x;
        }
        true => {
            out = 0;
        }
        false => {
            out = 0;
        }
    }
    return out;
}

fn wrapping_unbounded_and_exact(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 50 && b >= 0 && b <= 50)
    ensures(result >= 0 && result <= 2600)
{
    let sum = wrapping_add(a, b);
    let diff = wrapping_sub(sum, b);
    let prod = wrapping_mul(diff, 50);
    return prod + sum;
}

fn wrapping_full_i64_never_traps(a: i64, b: i64) -> i64
    ensures(result >= 0 && result <= 100)
{
    let h = wrapping_add(wrapping_mul(a, 1315423911), wrapping_sub(b, 7));
    return clamp(h, 0, 100);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 5 Tier-10 contracts must verify");
    assert_eq!(rep.functions_checked, 5);
    assert_eq!(rep.universally_proven_functions, 5);
    assert_eq!(rep.termination_proven_functions, 5);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: guard itself can divide by zero when `x == 0` MUST NOT prove!
    let bad_guard = r#"
fn bad_guard_div(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 1)
{
    return match x {
        0..=100 if 100 / x >= 1 => 1,
        _ => 0,
    };
}
"#;
    let bad_guard_mir =
        lower_and_check(&analyze(&parse(bad_guard).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&bad_guard_mir.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "match guard that can divide by zero at x == 0 MUST NOT prove"
    );

    // Soundness 2: `x == 0` fails guard `x > 0` and falls into `_ => 100 / x` MUST NOT prove!
    let bad_fallthrough = r#"
fn bad_guard_fallthrough(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    return match x {
        0..=100 if x > 0 => 1,
        _ => 100 / x,
    };
}
"#;
    let bad_ft_mir =
        lower_and_check(&analyze(&parse(bad_fallthrough).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&bad_ft_mir.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "failing match guard falling through with x == 0 into 100 / x MUST NOT prove"
    );
}

#[test]
fn relational_abs_min_max_clamp_assert_and_if_let_prover() {
    let src = r#"
fn abs_straddling_zero_dominates(x: i64) -> i64
    requires(x >= -1000000 && x <= 1000000)
    ensures(result >= 0 && result >= x)
{
    let a = abs(x);
    assert(a >= x);
    assert(a + x >= 0);
    return a;
}

fn abs_neg_exact_identity(a: i64, b: i64) -> i64
    requires(a >= -500 && a <= 500 && b >= a && b <= 500)
    ensures(result == b - a)
{
    let diff = abs(a - b);
    assert_eq(diff, b - a);
    return diff;
}

fn ordered_min_max_clamp_exact(a: i64, b: i64, x: i64) -> i64
    requires(a >= -100 && a <= 100 && b >= a && b <= 100 && x >= a && x <= b)
    ensures(result == x)
{
    let lo = min(a, b);
    let hi = max(a, b);
    assert_eq(lo, a);
    assert_eq(hi, b);
    return clamp(x, lo, hi);
}

fn if_let_range_div_safe(x: i64) -> i64
    requires(x >= -20 && x <= 100)
    ensures(result >= 0 && result <= 100)
{
    let mut out = 0;
    if let 1..=100 = x {
        out = 100 / x;
    } else {
        out = 0;
    }
    return out;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-11 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: false `assert_eq(abs(x), x)` when x can be negative MUST NOT prove!
    let bad_assert = r#"
fn bad_abs_eq(x: i64) -> i64
    requires(x >= -10 && x <= 10)
    ensures(result >= 0)
{
    let a = abs(x);
    assert_eq(a, x);
    return a;
}
"#;
    let bad_mir = lower_and_check(&analyze(&parse(bad_assert).expect("p")).expect("s")).expect("m");
    let (_, univ_bad, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        !univ_bad,
        "assert_eq(abs(x), x) when x can be negative MUST NOT prove universally"
    );
}

#[test]
fn const_and_euclidean_div_rem_prover() {
    let src = r#"
const ALIGN: i64 = 16;
const LIMIT: i64 = 1_000_000;

fn align_down_remainder(n: i64) -> i64
    requires(n >= 0 && n <= LIMIT)
    ensures(result >= 0 && result < ALIGN)
{
    let blocks = n / ALIGN;
    let aligned = blocks * ALIGN;
    assert(aligned <= n);
    return n - aligned;
}

fn double_half_le_input(n: i64) -> i64
    requires(n >= 0 && n <= LIMIT)
    ensures(result >= 0 && result <= 1)
{
    let half = n / 2;
    assert(half + half <= n);
    return n - (half + half);
}

fn symbolic_mod_strictly_below_divisor(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= LIMIT && b >= 1 && b <= LIMIT)
    ensures(result >= 0 && result < b && result <= a)
{
    return a % b;
}

fn div_by_one_and_neg_one(x: i64) -> i64
    requires(x >= -1000 && x <= 1000)
    ensures(result == 0)
{
    let same = x / 1;
    let opp = x / -1;
    return same + opp;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-12 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: for negative `n`, `n / 2 <= n` is FALSE (-5 / 2 = -2 > -5) -> MUST NOT prove!
    let bad_neg_div = r#"
fn bad_neg_div_bound(n: i64) -> i64
    requires(n >= -100 && n <= 100)
    ensures(result <= n)
{
    return n / 2;
}
"#;
    let bad_mir =
        lower_and_check(&analyze(&parse(bad_neg_div).expect("p")).expect("s")).expect("m");
    let (_, univ_bad, _) = prove_fn_intervals_universally(&bad_mir.hir.functions[0]);
    assert!(
        !univ_bad,
        "n / 2 <= n when n can be negative MUST NOT prove universally"
    );
}

#[test]
fn bitmask_shr_midpoint_and_euclid_prover() {
    let src = r#"
const MASK_255: i64 = 0xFF;

fn unpack_u16_sum(x: i64) -> i64
    requires(x >= 0 && x <= 65_535)
    ensures(result >= 0 && result <= 510)
{
    let lo = bit_and(x, MASK_255);
    let hi = shr(x, 8);
    assert(hi * 256 <= x);
    assert(x - hi * 256 <= 255);
    return lo + hi;
}

fn binary_search_mid(lo: i64, hi: i64) -> i64
    requires(lo <= hi)
    ensures(result >= lo && result <= hi)
{
    return midpoint(lo, hi);
}

fn negative_euclid_bucket(x: i64, buckets: i64) -> i64
    requires(x >= -1_000_000 && x <= 1_000_000 && buckets >= 1 && buckets <= 64)
    ensures(result >= 0 && result < buckets)
{
    return rem_euclid(x, buckets);
}

fn signed_euclid_reconstruct(x: i64) -> i64
    requires(x >= -100_000 && x <= 100_000)
    ensures(result >= 0 && result <= 7)
{
    let q = div_euclid(x, 8);
    return x - q * 8;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-13 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness #1: shr with shift possibly >= 64 MUST NOT prove!
    let bad_shr = r#"
fn bad_shift(x: i64, s: i64) -> i64
    requires(x >= 0 && s >= 0 && s <= 64)
    ensures(result >= 0)
{
    return shr(x, s);
}
"#;
    let bad_shr_mir =
        lower_and_check(&analyze(&parse(bad_shr).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&bad_shr_mir.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "shr with s <= 64 (can trap at 64) MUST NOT prove"
    );

    // Soundness #2: rem_euclid with divisor possibly 0 MUST NOT prove!
    let bad_euclid = r#"
fn bad_rem_e(x: i64, b: i64) -> i64
    requires(x >= -10 && x <= 10 && b >= 0 && b <= 10)
    ensures(result >= 0)
{
    return rem_euclid(x, b);
}
"#;
    let bad_euclid_mir =
        lower_and_check(&analyze(&parse(bad_euclid).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&bad_euclid_mir.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "rem_euclid with b possibly 0 MUST NOT prove"
    );
}

#[test]
fn shl_bitor_and_bitxor_prover() {
    let src = r#"
fn pack_two_bytes(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 255 && lo >= 0 && lo <= 255)
    ensures(result == hi * 256 + lo && result >= 0 && result <= 65_535)
{
    let shifted = shl(hi, 8);
    let packed = bit_or(shifted, lo);
    assert_eq(shr(packed, 8), hi);
    return packed;
}

fn xor_disjoint_and_self(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 15 && lo >= 0 && lo <= 15)
    ensures(result == hi * 16 + lo)
{
    let zero = bit_xor(hi, hi);
    assert_eq(zero, 0);
    return bit_xor(shl(hi, 4), lo) + zero;
}

fn bitor_general_pow2_bound(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 10 && b >= 0 && b <= 12)
    ensures(result >= a && result >= b && result <= 15 && result <= a + b)
{
    return bit_or(a, b);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-14 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness #1: shl(x, 63) for x == 1 wraps to i64::MIN < 0 -> MUST NOT prove result >= 0!
    let bad_shl_sign = r#"
fn bad_shl63(x: i64) -> i64
    requires(x >= 0 && x <= 1)
    ensures(result >= 0)
{
    return shl(x, 63);
}
"#;
    let bad1 = lower_and_check(&analyze(&parse(bad_shl_sign).expect("p")).expect("s")).expect("m");
    let (_, univ1, _) = prove_fn_intervals_universally(&bad1.hir.functions[0]);
    assert!(!univ1, "shl(1, 63) == i64::MIN < 0 MUST NOT prove >= 0");

    // Soundness #2: shl with shift possibly >= 64 traps NX300 -> MUST NOT prove!
    let bad_shl_oob = r#"
fn bad_shl_oob(x: i64, s: i64) -> i64
    requires(x >= 0 && x <= 10 && s >= 0 && s <= 64)
    ensures(result >= 0)
{
    return shl(x, s);
}
"#;
    let bad2 = lower_and_check(&analyze(&parse(bad_shl_oob).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&bad2.hir.functions[0]);
    assert!(!ov2 && !univ2, "shl with s <= 64 MUST NOT prove");
}

#[test]
fn pow2_ilog2_and_bitand_unpack_prover() {
    let src = r#"
fn pack_unpack_both_bytes(hi: i64, lo: i64) -> i64
    requires(hi >= 0 && hi <= 255 && lo >= 0 && lo <= 255)
    ensures(result == hi + lo && result >= 0 && result <= 510)
{
    let packed = bit_or(shl(hi, 8), lo);
    let u_hi = shr(packed, 8);
    let u_lo = bit_and(packed, 255);
    assert_eq(u_hi, hi);
    assert_eq(u_lo, lo);
    return u_hi + u_lo;
}

fn guarded_pow2_log(x: i64) -> i64
    requires(x >= -100 && x <= 1024)
    ensures(result >= 0 && result <= 1024)
{
    if is_power_of_two(x) {
        return ilog2(x);
    }
    return next_power_of_two(x);
}

fn capacity_budget(n: i64) -> i64
    requires(n >= 1 && n <= 500)
    ensures(result >= n && result <= 2 * n - 1 && result <= 512)
{
    return next_power_of_two(n);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-15 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness #1: ilog2(0) traps NX300 -> x >= 0 MUST NOT prove!
    let bad_ilog = r#"
fn bad_ilog_zero(x: i64) -> i64
    requires(x >= 0 && x <= 16)
    ensures(result >= 0)
{
    return ilog2(x);
}
"#;
    let bad1 = lower_and_check(&analyze(&parse(bad_ilog).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&bad1.hir.functions[0]);
    assert!(!ov1 && !univ1, "ilog2(0) traps and MUST NOT prove");

    // Soundness #2: next_power_of_two(2^62 + 1) traps NX300 -> MUST NOT prove!
    let bad_p2 = r#"
fn bad_next_p2_ov(x: i64) -> i64
    requires(x >= 1 && x <= 4_611_686_018_427_387_905)
    ensures(result >= 1)
{
    return next_power_of_two(x);
}
"#;
    let bad2 = lower_and_check(&analyze(&parse(bad_p2).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&bad2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "next_power_of_two(2^62 + 1) traps and MUST NOT prove"
    );
}

#[test]
fn abs_diff_swap_bytes_and_reverse_bits_prover() {
    let src = r#"
fn ordered_abs_diff(a: i64, b: i64) -> i64
    requires(a >= b && b >= -10_000 && a <= 10_000)
    ensures(result == a - b && result >= 0)
{
    return abs_diff(a, b);
}

fn symmetric_nonneg_diff(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 5000 && b >= 0 && b <= 5000)
    ensures(result >= 0 && result >= a - b && result >= b - a && result <= a + b && result <= 5000)
{
    return abs_diff(a, b);
}

fn double_involution_roundtrip(x: i64) -> i64
    requires(x >= -1_000_000 && x <= 1_000_000)
    ensures(result == x)
{
    let s = swap_bytes(x);
    let back1 = swap_bytes(s);
    assert_eq(back1, x);
    let r = reverse_bits(back1);
    return reverse_bits(r);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-16 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: abs_diff(i64::MAX, -1) overflows i64 -> MUST NOT prove!
    let bad_diff = r#"
fn bad_abs_diff_ov(a: i64, b: i64) -> i64
    requires(a >= 0 && b >= -1 && b <= 0)
    ensures(result >= 0)
{
    return abs_diff(a, b);
}
"#;
    let bad = lower_and_check(&analyze(&parse(bad_diff).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&bad.hir.functions[0]);
    assert!(
        !ov && !univ,
        "abs_diff(i64::MAX, -1) traps overflow and MUST NOT prove"
    );
}

#[test]
fn isqrt_saturating_abs_and_saturating_neg_prover() {
    let src = r#"
fn safe_isqrt_norm(x: i64) -> i64
    requires(x >= 16 && x <= 10_000)
    ensures(result >= 4 && result <= 100 && result * 4 <= x)
{
    let r = isqrt(x);
    assert(r <= x);
    return r;
}

fn sat_abs_full_range(x: i64) -> i64
    requires(x <= 1000)
    ensures(result >= 0 && result >= x)
{
    return saturating_abs(x);
}

fn sat_neg_exact_involution(x: i64) -> i64
    requires(x >= -500_000 && x <= 500_000)
    ensures(result == x)
{
    let n = saturating_neg(x);
    assert_eq(n + x, 0);
    return saturating_neg(n);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-17 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: isqrt(-1) traps NX300 -> MUST NOT prove!
    let bad_sqrt = r#"
fn bad_neg_isqrt(x: i64) -> i64
    requires(x >= -1 && x <= 100)
    ensures(result >= 0)
{
    return isqrt(x);
}
"#;
    let bad = lower_and_check(&analyze(&parse(bad_sqrt).expect("p")).expect("s")).expect("m");
    let (ov, univ, _) = prove_fn_intervals_universally(&bad.hir.functions[0]);
    assert!(!ov && !univ, "isqrt(-1) traps NX300 and MUST NOT prove");
}

#[test]
fn leading_trailing_ones_and_next_multiple_of_prover() {
    let src = r#"
fn align_page_64(n: i64) -> i64
    requires(n >= 0 && n <= 1_000_000)
    ensures(result >= n && result <= n + 63 && result % 64 == 0)
{
    let aligned = next_multiple_of(n, 64);
    assert_eq(rem_euclid(aligned, 64), 0);
    return aligned;
}

fn align_dynamic(n: i64, stride: i64) -> i64
    requires(n >= 0 && n <= 10_000 && stride >= 1 && stride <= 256)
    ensures(result >= n && result <= n + stride - 1)
{
    return next_multiple_of(n, stride);
}

fn bit_ones_bounds(pos: i64, neg: i64) -> i64
    requires(pos >= 0 && pos <= 100_000 && neg <= -1 && neg >= -100_000)
    ensures(result >= 1 && result <= 127)
{
    assert_eq(leading_ones(pos), 0);
    let lp = leading_ones(neg);
    let tp = trailing_ones(pos);
    return lp + tp;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-18 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: negative input traps NX300 -> MUST NOT prove!
    let bad_neg = r#"
fn bad_nm_neg(a: i64) -> i64
    requires(a >= -1 && a <= 100)
    ensures(result >= 0)
{
    return next_multiple_of(a, 8);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_neg).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "next_multiple_of(-1, 8) traps and MUST NOT prove"
    );

    // Soundness 2: overflow near i64::MAX -> MUST NOT prove!
    let bad_ov = r#"
fn bad_nm_ov(a: i64) -> i64
    requires(a >= 0)
    ensures(result >= a)
{
    return next_multiple_of(a, 8);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_ov).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "next_multiple_of(i64::MAX, 8) traps overflow and MUST NOT prove"
    );
}

#[test]
fn div_ceil_div_floor_and_sar_prover() {
    let src = r#"
fn ceil_blocks(n: i64) -> i64
    requires(n >= -100_000 && n <= 100_000)
    ensures(result * 16 >= n && result * 16 <= n + 15)
{
    let q = div_ceil(n, 16);
    assert_eq(div_ceil(n * 16, 16), n);
    assert_eq(div_ceil(n * 16 + 3, 16), n + 1);
    return q;
}

fn floor_and_sar(x: i64) -> i64
    requires(x >= -100_000 && x <= 100_000)
    ensures(result * 8 <= x && result * 8 >= x - 7)
{
    let f = div_floor(x, 8);
    let s = sar(x, 3);
    assert(f * 8 <= x && f * 8 >= x - 7);
    assert_eq(div_floor(x * 8 + 7, 8), x);
    assert_eq(sar(x * 8 + 7, 3), x);
    return s;
}

fn sign_bit_mask(neg: i64, pos: i64) -> i64
    requires(neg <= -1 && neg >= -10_000 && pos >= 0 && pos <= 10_000)
    ensures(result == -1)
{
    assert_eq(sar(pos, 63), 0);
    return sar(neg, 63);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-19 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: divisor may be 0 -> MUST NOT prove!
    let bad_zero = r#"
fn bad_dc_zero(a: i64, b: i64) -> i64
    requires(a >= 0 && a <= 100 && b >= 0 && b <= 10)
    ensures(result >= 0)
{
    return div_ceil(a, b);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_zero).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(!ov1 && !univ1, "div_ceil(a, 0) traps and MUST NOT prove");

    // Soundness 2: i64::MIN / -1 overflows -> MUST NOT prove!
    let bad_min = r#"
fn bad_df_min(a: i64) -> i64
    requires(a <= 0)
    ensures(result >= 0)
{
    return div_floor(a, -1);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_min).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "div_floor(i64::MIN, -1) overflows and MUST NOT prove"
    );

    // Soundness 3: sar with shift > 63 traps -> MUST NOT prove!
    let bad_sar = r#"
fn bad_sar_range(a: i64, s: i64) -> i64
    requires(a >= 0 && a <= 100 && s >= 0 && s <= 64)
    ensures(result >= 0)
{
    return sar(a, s);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_sar).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(!ov3 && !univ3, "sar(a, 64) traps and MUST NOT prove");
}

#[test]
fn bit_get_bit_set_and_bit_clear_prover() {
    let src = r#"
fn flag_roundtrip(x: i64) -> i64
    requires(x >= 0 && x <= 100_000)
    ensures(result >= x && result <= x + 8)
{
    let s = bit_set(x, 3);
    assert_eq(bit_get(s, 3), 1);
    assert_eq(bit_set(s, 3), s);
    let c = bit_clear(s, 3);
    assert_eq(bit_get(c, 3), 0);
    assert_eq(bit_clear(c, 3), c);
    assert_eq(bit_set(c, 3), s);
    return s;
}

fn clear_sign_nonneg(x: i64) -> i64
    ensures(result >= 0)
{
    let pos = bit_clear(x, 63);
    assert_eq(bit_get(pos, 63), 0);
    let neg = bit_set(pos, 63);
    assert(neg < 0);
    assert_eq(bit_get(neg, 63), 1);
    return pos;
}

fn dynamic_bit_bounds(x: i64, k: i64) -> i64
    requires(k >= 0 && k <= 63)
    ensures(result >= 0 && result <= 1)
{
    return bit_get(x, k);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-20 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: bit index 64 or -1 traps NX300 -> MUST NOT prove!
    let bad_idx = r#"
fn bad_bit_idx(x: i64, k: i64) -> i64
    requires(k >= 0 && k <= 64)
    ensures(result >= 0 && result <= 1)
{
    return bit_get(x, k);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_idx).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(!ov1 && !univ1, "bit_get(x, 64) traps and MUST NOT prove");

    let bad_neg_idx = r#"
fn bad_bit_neg(x: i64, k: i64) -> i64
    requires(k >= -1 && k <= 63)
    ensures(result >= 0)
{
    return bit_clear(x, k);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_neg_idx).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(!ov2 && !univ2, "bit_clear(x, -1) traps and MUST NOT prove");
}

#[test]
fn bit_toggle_bit_mask_and_bit_extract_prover() {
    let src = r#"
fn toggle_involution_and_complement(x: i64, k: i64) -> i64
    requires(x >= 0 && x <= 100_000 && k >= 0 && k <= 63)
    ensures(result == x)
{
    let b0 = bit_get(x, 3);
    let t = bit_toggle(x, 3);
    let b1 = bit_get(t, 3);
    assert_eq(b0 + b1, 1);
    assert_eq(bit_toggle(t, 3), x);
    let td = bit_toggle(x, k);
    return bit_toggle(td, k);
}

fn mask_and_extract_exact_bounds(x: i64, n: i64) -> i64
    requires(x >= 0 && x <= 255 && n >= 2 && n <= 8)
    ensures(result >= 3 && result <= 255)
{
    assert_eq(bit_extract(x, 0, 8), x);
    assert_eq(bit_extract(x, 0, 64), x);
    assert_eq(bit_extract(x, 64, 0), 0);
    let s = bit_set(x, 4);
    assert_eq(bit_extract(s, 4, 1), 1);
    let f = bit_toggle(s, 4);
    assert_eq(bit_extract(f, 4, 1), 0);
    assert_eq(f, s - 16);
    return bit_mask(n);
}

fn extract_nibble_and_sign_flip(x: i64) -> i64
    ensures(result >= 0 && result <= 15)
{
    let neg = bit_set(x, 63);
    let pos = bit_toggle(neg, 63);
    assert(pos >= 0);
    assert_eq(bit_get(pos, 63), 0);
    return bit_extract(pos, 4, 4);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-21 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: trapping index/mask/extract bounds MUST NOT prove!
    let bad_toggle = r#"
fn bad_toggle(x: i64, k: i64) -> i64
    requires(k >= 0 && k <= 64)
    ensures(result == x)
{
    return bit_toggle(bit_toggle(x, k), k);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_toggle).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(!ov1 && !univ1, "bit_toggle(x, 64) traps and MUST NOT prove");

    let bad_mask = r#"
fn bad_mask(n: i64) -> i64
    requires(n >= 0 && n <= 65)
    ensures(result >= -1)
{
    return bit_mask(n);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_mask).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(!ov2 && !univ2, "bit_mask(65) traps and MUST NOT prove");

    let bad_extract = r#"
fn bad_extract(x: i64) -> i64
    ensures(result >= 0 && result <= 31)
{
    return bit_extract(x, 60, 5);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_extract).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "bit_extract(x, 60, 5) traps and MUST NOT prove"
    );
}

#[test]
fn bit_replace_wrapping_pow_and_compound_bitwise_prover() {
    let src = r#"
fn pack_header_noninterference(hdr: i64, ver: i64, port: i64) -> i64
    requires(ver >= 0 && ver <= 15 && port >= 0 && port <= 65535)
    ensures(result == port)
{
    let flags = ver + 16;
    let orig_hi = bit_extract(hdr, 40, 8);
    let orig_b39 = bit_get(hdr, 39);
    let p1 = bit_replace(hdr, 0, 4, ver);
    let p2 = bit_replace(p1, 8, 8, flags);
    let p3 = bit_replace(p2, 16, 16, port);
    assert_eq(bit_extract(p3, 0, 4), ver);
    assert_eq(bit_extract(p3, 8, 8), flags);
    assert_eq(bit_extract(p3, 16, 16), port);
    assert_eq(bit_extract(p3, 40, 8), orig_hi);
    assert_eq(bit_get(p3, 39), orig_b39);
    assert_eq(bit_replace(p3, 64, 0, 99), p3);
    assert_eq(bit_replace(p3, 0, 64, ver), ver);
    return bit_extract(p3, 16, 16);
}

fn compound_bitwise_pack_and_sign(a: i64) -> i64
    requires(a >= 0 && a <= 63)
    ensures(result >= 0 && result == a * 16 + 9)
{
    let mut reg = a;
    reg <<= 4;
    reg |= 9;
    let cleared = bit_replace(reg, 63, 1, 0);
    assert(cleared >= 0);
    assert_eq(wrapping_pow(2, 10), 1024);
    assert_eq(wrapping_pow(2, 64), 0);
    return reg;
}

fn replace_sets_and_clears_sign_bit(x: i64) -> i64
    ensures(result >= 0)
{
    let neg = bit_replace(x, 63, 1, 1);
    assert(neg < 0);
    let pos = bit_replace(neg, 63, 1, 0);
    assert_eq(bit_get(pos, 63), 0);
    return pos;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-22 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: trapping bit_replace range and negative wrapping_pow exp MUST NOT prove!
    let bad_rep = r#"
fn bad_replace(x: i64, v: i64) -> i64
    ensures(result >= 0 || result < 0)
{
    return bit_replace(x, 60, 5, v);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_rep).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "bit_replace(x, 60, 5, v) traps and MUST NOT prove"
    );

    let bad_wp = r#"
fn bad_wp(a: i64, e: i64) -> i64
    requires(e >= -1 && e <= 10)
    ensures(result >= 0 || result < 0)
{
    return wrapping_pow(a, e);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_wp).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "wrapping_pow(a, -1) traps and MUST NOT prove"
    );
}

#[test]
fn sign_zero_extend_and_gcd_prover() {
    let src = r#"
fn sign_extend_idempotent_and_sign_rep(x: i64, bits: i64) -> i64
    requires(bits >= 1 && bits <= 16)
    ensures(result >= -32768 && result <= 32767)
{
    let s8 = sign_extend(x, 8);
    assert(s8 >= -128 && s8 <= 127);
    assert_eq(sign_extend(s8, 8), s8);
    assert_eq(sign_extend(s8, 16), s8);
    assert_eq(sign_extend(x, 64), x);
    let pos_byte = bit_clear(x, 7);
    assert(sign_extend(pos_byte, 8) >= 0);
    let neg_byte = bit_set(x, 7);
    assert(sign_extend(neg_byte, 8) < 0);
    return sign_extend(x, bits);
}

fn zero_extend_extract_and_replace_laws(x: i64, v: i64) -> i64
    requires(v >= 0 && v <= 255)
    ensures(result == v)
{
    let z8 = zero_extend(x, 8);
    assert(z8 >= 0 && z8 <= 255);
    assert_eq(z8, bit_extract(x, 0, 8));
    assert_eq(zero_extend(z8, 8), z8);
    assert_eq(zero_extend(z8, 16), z8);
    assert_eq(zero_extend(x, 1), bit_get(x, 0));
    assert_eq(zero_extend(x, 64), x);
    let patched = bit_replace(x, 0, 8, v);
    return zero_extend(patched, 8);
}

fn gcd_algebraic_and_relational_bounds(a: i64, b: i64) -> i64
    requires(a >= 1 && b >= 1)
    ensures(result >= 1 && result <= a && result <= b)
{
    let g = gcd_i64(a, b);
    assert_eq(g, gcd_i64(b, a));
    assert_eq(gcd_i64(a, 0), a);
    assert_eq(gcd_i64(0, b), b);
    assert_eq(gcd_i64(a, a), a);
    assert_eq(gcd_i64(a, 1), 1);
    assert_eq(gcd_i64(-a, 0), a);
    assert_eq(gcd_i64(48, 18), 6);
    return g;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-23 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: sign_extend(x, 0), zero_extend(x, 65), gcd_i64(MIN, 0), gcd_i64(a, b) unconstrained MUST NOT prove!
    let bad_sx = r#"
fn bad_sx(x: i64, b: i64) -> i64
    requires(b >= 0 && b <= 8)
    ensures(result >= 0 || result < 0)
{
    return sign_extend(x, b);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_sx).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(!ov1 && !univ1, "sign_extend(x, 0) traps and MUST NOT prove");

    let bad_zx = r#"
fn bad_zx(x: i64) -> i64
    ensures(result >= 0 || result < 0)
{
    return zero_extend(x, 65);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_zx).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "zero_extend(x, 65) traps and MUST NOT prove"
    );

    let bad_gcd_min = r#"
fn bad_gcd(a: i64) -> i64
    ensures(result >= 0)
{
    return gcd_i64(a, 0);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_gcd_min).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "gcd_i64(i64::MIN, 0) traps and MUST NOT prove"
    );

    let bad_gcd_both = r#"
fn bad_gcd2(a: i64, b: i64) -> i64
    ensures(result >= 0)
{
    return gcd_i64(a, b);
}
"#;
    let b4 = lower_and_check(&analyze(&parse(bad_gcd_both).expect("p")).expect("s")).expect("m");
    let (ov4, univ4, _) = prove_fn_intervals_universally(&b4.hir.functions[0]);
    assert!(
        !ov4 && !univ4,
        "gcd_i64(i64::MIN, i64::MIN) traps and MUST NOT prove"
    );
}

#[test]
fn lcm_multiple_and_ilog10_prover() {
    let src = r#"
fn lcm_algebraic_and_relational_bounds(a: i64, b: i64) -> i64
    requires(a >= 1 && a <= 1000000 && b >= 1 && b <= 1000000)
    ensures(result >= a && result >= b && result <= 1000000000000)
{
    let l = lcm_i64(a, b);
    assert_eq(l, lcm_i64(b, a));
    assert_eq(lcm_i64(a, 0), 0);
    assert_eq(lcm_i64(0, b), 0);
    assert_eq(lcm_i64(a, a), a);
    assert_eq(lcm_i64(a, 1), a);
    assert_eq(lcm_i64(a, -1), a);
    assert_eq(lcm_i64(-a, 0), 0);
    assert_eq(lcm_i64(12, 18), 36);
    return l;
}

fn lcm_negative_relational_bounds(a: i64, b: i64) -> i64
    requires(a >= -1000 && a <= -1 && b >= 1 && b <= 1000)
    ensures(result >= -a && result >= b && result <= 1000000)
{
    let l = lcm_i64(a, b);
    assert_eq(l, lcm_i64(b, a));
    assert_eq(lcm_i64(a, -1), -a);
    assert_eq(lcm_i64(a, a), -a);
    return l;
}

fn is_multiple_of_divisibility_laws(x: i64, a: i64) -> i64
    requires(x >= 0 && x <= 100000 && a >= 1 && a <= 100000)
    ensures(result == 1)
{
    assert(is_multiple_of(x * 6, 3));
    assert(is_multiple_of(next_multiple_of(x, 8), 8));
    assert(is_multiple_of(x, 1));
    assert(is_multiple_of(x, -1));
    assert(is_multiple_of(0, x));
    assert(!is_multiple_of(a, 0));
    assert(is_multiple_of(18, 6));
    assert(!is_multiple_of(19, 6));
    assert(is_multiple_of(0, 0));
    return 1;
}

fn ilog10_monotonic_and_exact(x: i64) -> i64
    requires(x >= 1 && x <= 1000000)
    ensures(result >= 0 && result <= 6)
{
    assert_eq(ilog10(1), 0);
    assert_eq(ilog10(999), 2);
    assert_eq(ilog10(1000), 3);
    let y = ilog10(x);
    assert(y >= 0 && y <= 6);
    return y;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-24 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: ilog10(0) traps -> x >= 0 MUST NOT prove!
    let bad_ilog10 = r#"
fn bad_ilog10(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0)
{
    return ilog10(x);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_ilog10).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(!ov1 && !univ1, "ilog10(0) traps and MUST NOT prove");

    // Soundness: lcm_i64(i64::MIN, 1) overflows i64::MAX -> unconstrained a MUST NOT prove!
    let bad_lcm_min = r#"
fn bad_lcm_min(a: i64) -> i64
    ensures(result >= 0)
{
    return lcm_i64(a, 1);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_lcm_min).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "lcm_i64(i64::MIN, 1) overflows and MUST NOT prove"
    );

    // Soundness: unconstrained lcm_i64(a, b) overflows -> MUST NOT prove!
    let bad_lcm_unconstrained = r#"
fn bad_lcm_pair(a: i64, b: i64) -> i64
    ensures(result >= 0)
{
    return lcm_i64(a, b);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_lcm_unconstrained).expect("p")).expect("s"))
        .expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "unconstrained lcm_i64(a, b) overflows and MUST NOT prove"
    );
}

#[test]
fn ilog2_ceil_midpoint_ceil_and_parity_prover() {
    let ref_rep = verify_reference_contracts().expect("reference contracts must verify");
    assert_eq!(ref_rep.1, 31);

    let src = r#"
fn ilog2_ceil_bounds_and_exact(x: i64) -> i64
    requires(x >= 1 && x <= 1024)
    ensures(result >= 0 && result <= 10)
{
    assert_eq(ilog2_ceil(1), 0);
    assert_eq(ilog2_ceil(2), 1);
    assert_eq(ilog2_ceil(3), 2);
    assert_eq(ilog2_ceil(4), 2);
    assert_eq(ilog2_ceil(5), 3);
    assert_eq(ilog2_ceil(1024), 10);
    let y = ilog2_ceil(x);
    assert(y >= 0 && y <= 10);
    return y;
}

fn ilog2_ceil_full_positive(x: i64) -> i64
    requires(x >= 1)
    ensures(result >= 0 && result <= 63)
{
    return ilog2_ceil(x);
}

fn midpoint_ceil_commutative_and_bounds(a: i64, b: i64) -> i64
    requires(a <= b)
    ensures(result >= a && result <= b)
{
    let m = midpoint_ceil(a, b);
    assert_eq(m, midpoint_ceil(b, a));
    assert_eq(midpoint_ceil(a, a), a);
    assert_eq(midpoint_ceil(1, 2), 2);
    assert_eq(midpoint_ceil(-3, -2), -2);
    return m;
}

fn bit_parity_total_and_idempotent(x: i64) -> i64
    ensures(result >= 0 && result <= 1)
{
    assert_eq(bit_parity(0), 0);
    assert_eq(bit_parity(1), 1);
    assert_eq(bit_parity(6), 0);
    assert_eq(bit_parity(7), 1);
    assert_eq(bit_parity(-1), 0);
    let p = bit_parity(x);
    assert_eq(p, bit_parity(x));
    assert_eq(bit_parity(p), p);
    return p;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 4 Tier-25 contracts must verify");
    assert_eq!(rep.functions_checked, 4);
    assert_eq!(rep.universally_proven_functions, 4);
    assert_eq!(rep.termination_proven_functions, 4);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: ilog2_ceil(0) traps -> x >= 0 MUST NOT prove!
    let bad_zero = r#"
fn bad_ilog2_ceil_zero() -> i64
    ensures(result >= 0)
{
    return ilog2_ceil(0);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_zero).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(!ov1 && !univ1, "ilog2_ceil(0) traps and MUST NOT prove");

    // Soundness: unchecked x (without requires x >= 1) MUST NOT prove!
    let bad_unchecked = r#"
fn bad_ilog2_ceil_unchecked(x: i64) -> i64
    ensures(result >= 0)
{
    return ilog2_ceil(x);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_unchecked).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "ilog2_ceil(x) without x >= 1 traps and MUST NOT prove"
    );

    // Soundness: x >= 0 includes 0 and MUST NOT prove!
    let bad_nonneg = r#"
fn bad_ilog2_ceil_nonneg(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 0)
{
    return ilog2_ceil(x);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_nonneg).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "ilog2_ceil(x) with x >= 0 allows 0 and MUST NOT prove"
    );
}

#[test]
fn bit_extract_signed_pow2_or_zero_and_mul_add_prover() {
    let ref_rep = verify_reference_contracts().expect("reference contracts must verify");
    assert_eq!(ref_rep.1, 31);

    let src = r#"
fn bit_extract_signed_bounds_and_idempotence(x: i64, start: i64) -> i64
    requires(start >= 0 && start <= 56)
    ensures(result >= -128 && result <= 127)
{
    assert_eq(bit_extract_signed(255, 0, 8), -1);
    assert_eq(bit_extract_signed(127, 0, 8), 127);
    assert_eq(bit_extract_signed(128, 0, 8), -128);
    assert_eq(bit_extract_signed(240, 4, 4), -1);
    assert_eq(bit_extract_signed(112, 4, 4), 7);
    assert_eq(bit_extract_signed(128, 7, 1), -1);
    assert_eq(bit_extract_signed(127, 7, 1), 0);
    assert_eq(bit_extract_signed(x, 0, 64), x);
    let s8 = bit_extract_signed(x, start, 8);
    assert(s8 >= -128 && s8 <= 127);
    assert_eq(bit_extract_signed(s8, 0, 8), s8);
    return s8;
}

fn is_pow2_or_zero_total_laws(neg: i64, small: i64) -> i64
    requires(neg <= -1 && small >= 0 && small <= 2)
    ensures(result == 1)
{
    assert(is_pow2_or_zero(0));
    assert(is_pow2_or_zero(1));
    assert(is_pow2_or_zero(2));
    assert(is_pow2_or_zero(16));
    assert(!is_pow2_or_zero(3));
    assert(!is_pow2_or_zero(-1));
    assert(!is_pow2_or_zero(neg));
    assert(is_pow2_or_zero(small));
    return 1;
}

fn checked_mul_add_bounded_and_linear(a: i64, b: i64, c: i64) -> i64
    requires(a >= -1000 && a <= 1000 && b >= -1000 && b <= 1000 && c >= -500 && c <= 500)
    ensures(result >= -1000500 && result <= 1000500)
{
    assert_eq(checked_mul_add(3, 4, 5), 17);
    assert_eq(checked_mul_add(-3, 4, 5), -7);
    assert_eq(checked_mul_add(a, 2, c), a * 2 + c);
    let ma = checked_mul_add(a, b, c);
    assert(ma >= -1000500 && ma <= 1000500);
    return ma;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-26 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness: bit_extract_signed(x, 60, 8) exceeds 64 bits and MUST NOT prove!
    let bad_oob = r#"
fn bad_bit_extract_signed_oob(x: i64) -> i64
    ensures(result >= -128 && result <= 127)
{
    return bit_extract_signed(x, 60, 8);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_oob).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "bit_extract_signed(x, 60, 8) traps and MUST NOT prove"
    );

    // Soundness: bit_extract_signed(x, 0, 0) has zero width and MUST NOT prove!
    let bad_zero_w = r#"
fn bad_bit_extract_signed_zero_w(x: i64) -> i64
    ensures(result == 0)
{
    return bit_extract_signed(x, 0, 0);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_zero_w).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "bit_extract_signed(x, 0, 0) traps and MUST NOT prove"
    );

    // Soundness: unchecked checked_mul_add(a, b, c) can overflow and MUST NOT prove!
    let bad_cma = r#"
fn bad_checked_mul_add_overflow(a: i64, b: i64, c: i64) -> i64
    ensures(result >= 0 || result < 0)
{
    return checked_mul_add(a, b, c);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_cma).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "unchecked checked_mul_add(a, b, c) overflows and MUST NOT prove"
    );

    // Soundness: checked_mul_add where a * b fits i64 but + c overflows MUST NOT prove!
    let bad_cma_add = r#"
fn bad_checked_mul_add_sum_overflow(a: i64, c: i64) -> i64
    requires(a >= 9223372036854775800 && c >= 100)
    ensures(result >= 0 || result < 0)
{
    return checked_mul_add(a, 1, c);
}
"#;
    let b4 = lower_and_check(&analyze(&parse(bad_cma_add).expect("p")).expect("s")).expect("m");
    let (ov4, univ4, _) = prove_fn_intervals_universally(&b4.hir.functions[0]);
    assert!(
        !ov4 && !univ4,
        "checked_mul_add addition overflow MUST NOT prove"
    );
}

#[test]
fn align_pow2_prover() {
    let ref_rep = verify_reference_contracts().expect("reference contracts must verify");
    assert_eq!(ref_rep.1, 31);

    let src = r#"
fn align_up_down_const(x: i64) -> i64
    requires(x >= 0 && x <= 100000)
    ensures(result >= 0 && result <= 100000)
{
    assert_eq(align_up_pow2(0, 8), 0);
    assert_eq(align_up_pow2(1, 8), 8);
    assert_eq(align_up_pow2(8, 8), 8);
    assert_eq(align_up_pow2(13, 8), 16);
    assert_eq(align_up_pow2(x, 1), x);
    assert_eq(align_down_pow2(0, 8), 0);
    assert_eq(align_down_pow2(7, 8), 0);
    assert_eq(align_down_pow2(8, 8), 8);
    assert_eq(align_down_pow2(13, 8), 8);
    assert_eq(align_down_pow2(x, 1), x);
    let up = align_up_pow2(x, 8);
    assert(up >= x && up - x <= 7);
    assert(is_aligned_pow2(up, 8));
    assert_eq(align_up_pow2(up, 8), up);
    let dn = align_down_pow2(x, 8);
    assert(dn >= 0 && dn <= x && x - dn <= 7);
    assert(is_aligned_pow2(dn, 8));
    assert_eq(align_down_pow2(dn, 8), dn);
    return up;
}

fn align_symbolic_pow2(x: i64, a: i64) -> i64
    requires(x >= 0 && x <= 4096 && a >= 1 && a <= 64 && is_power_of_two(a))
    ensures(result >= 0 && result <= 4159)
{
    let up = align_up_pow2(x, a);
    assert(up >= x && up - x <= a - 1);
    assert(is_aligned_pow2(up, a));
    let dn = align_down_pow2(x, a);
    assert(dn >= 0 && dn <= x && x - dn <= a - 1);
    assert(is_aligned_pow2(dn, a));
    assert(is_aligned_pow2(0, a));
    assert(is_aligned_pow2(x, 1));
    assert(!is_aligned_pow2(13, 8));
    assert(is_aligned_pow2(-16, 8));
    assert(!is_aligned_pow2(-15, 8));
    return up;
}

fn align_guarded_branch(x: i64) -> i64
    requires(x >= 0 && x <= 10000)
    ensures(result >= x && result <= 10015)
{
    if is_aligned_pow2(x, 16) {
        assert_eq(align_up_pow2(x, 16), x);
        assert_eq(align_down_pow2(x, 16), x);
        return x;
    }
    return align_up_pow2(x, 16);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 3 Tier-27 contracts must verify");
    assert_eq!(rep.functions_checked, 3);
    assert_eq!(rep.universally_proven_functions, 3);
    assert_eq!(rep.termination_proven_functions, 3);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: align_up_pow2(x, 6) non-power-of-two MUST NOT prove!
    let bad_nonpow2 = r#"
fn bad_align_up_nonpow2(x: i64) -> i64
    requires(x >= 0 && x <= 1000)
    ensures(result >= 0)
{
    return align_up_pow2(x, 6);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_nonpow2).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "align_up_pow2(x, 6) traps (non-pow2) and MUST NOT prove"
    );

    // Soundness 2: align_down_pow2(-1, 8) negative x MUST NOT prove!
    let bad_neg = r#"
fn bad_align_down_neg(x: i64) -> i64
    ensures(result >= 0 || result < 0)
{
    return align_down_pow2(-1, 8);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_neg).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "align_down_pow2(-1, 8) traps (negative x) and MUST NOT prove"
    );

    // Soundness 3: unchecked overflow align_up_pow2(x, 4096) without upper bound MUST NOT prove!
    let bad_ov = r#"
fn bad_align_up_overflow(x: i64) -> i64
    requires(x >= 0)
    ensures(result >= x)
{
    return align_up_pow2(x, 4096);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_ov).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "align_up_pow2(x, 4096) without upper bound can overflow and MUST NOT prove"
    );

    // Soundness 4: is_aligned_pow2(x, 0) zero alignment MUST NOT prove!
    let bad_zero = r#"
fn bad_is_aligned_zero(x: i64) -> i64
    ensures(result == 0)
{
    if is_aligned_pow2(x, 0) {
        return 1;
    }
    return 0;
}
"#;
    let b4 = lower_and_check(&analyze(&parse(bad_zero).expect("p")).expect("s")).expect("m");
    let (ov4, univ4, _) = prove_fn_intervals_universally(&b4.hir.functions[0]);
    assert!(
        !ov4 && !univ4,
        "is_aligned_pow2(x, 0) traps (zero align) and MUST NOT prove"
    );
}

#[test]
fn bmi1_lsb_prover() {
    let ref_rep = verify_reference_contracts().expect("reference contracts must verify");
    assert_eq!(ref_rep.1, 31);

    let src = r#"
fn bmi1_const_and_pow2_laws(p: i64) -> i64
    requires(p >= 1 && p <= 1024 && is_power_of_two(p))
    ensures(result >= 1 && result <= 2047)
{
    assert_eq(bit_clear_lsb(0), 0);
    assert_eq(bit_clear_lsb(1), 0);
    assert_eq(bit_clear_lsb(6), 4);
    assert_eq(bit_clear_lsb(8), 0);
    assert_eq(bit_clear_lsb(-1), -2);
    assert_eq(bit_clear_lsb(p), 0);
    assert_eq(bit_isolate_lsb(0), 0);
    assert_eq(bit_isolate_lsb(6), 2);
    assert_eq(bit_isolate_lsb(12), 4);
    assert_eq(bit_isolate_lsb(-1), 1);
    assert_eq(bit_isolate_lsb(-2), 2);
    assert_eq(bit_isolate_lsb(p), p);
    assert_eq(bit_trailing_mask(0), -1);
    assert_eq(bit_trailing_mask(1), 1);
    assert_eq(bit_trailing_mask(6), 3);
    assert_eq(bit_trailing_mask(8), 15);
    assert_eq(bit_trailing_mask(-1), 1);
    assert_eq(bit_trailing_mask(p), p * 2 - 1);
    assert_ne(bit_trailing_mask(0), 0);
    assert_ne(bit_clear_lsb(6), 6);
    return bit_trailing_mask(p);
}

fn bmi1_positive_and_assert_ne(x: i64) -> i64
    requires(x >= 1 && x <= 10000)
    ensures(result >= 0 && result < x)
{
    let cleared = bit_clear_lsb(x);
    assert(cleared >= 0 && cleared < x);
    assert_ne(cleared, x);
    let iso = bit_isolate_lsb(x);
    assert(iso >= 1 && iso <= x);
    assert(is_power_of_two(iso));
    assert_ne(iso, 0);
    assert_eq(bit_clear_lsb(iso), 0);
    assert_eq(bit_trailing_mask(iso), iso * 2 - 1);
    let mask = bit_trailing_mask(x);
    assert(mask >= 1 && mask <= 16383);
    assert_ne(mask, 0);
    return cleared;
}

fn bmi1_nonneg_assert_ne_refine(x: i64) -> i64
    requires(x >= 0 && x <= 1000)
    ensures(result >= 0 && result <= 1000)
{
    let c0 = bit_clear_lsb(x);
    assert(c0 >= 0 && c0 <= x);
    if x != 0 {
        let c1 = bit_clear_lsb(x);
        assert(c1 >= 0 && c1 < x);
        assert_ne(c1, x);
        let iso = bit_isolate_lsb(x);
        assert(iso >= 1 && iso <= x);
        assert(is_power_of_two(iso));
        assert_ne(iso, 0);
        let mask = bit_trailing_mask(x);
        assert(mask >= 1 && mask <= 1023);
        assert_ne(mask, 0);
        return iso;
    }
    return 0;
}

fn bmi1_assert_ne_precond(x: i64) -> i64
    requires(x >= 0 && x != 0 && x <= 1000)
    ensures(result >= 1 && result <= 1000)
{
    let iso = bit_isolate_lsb(x);
    assert(is_power_of_two(iso));
    assert_ne(iso, 0);
    return iso;
}

fn bmi1_total_trailing_mask_lb(x: i64) -> i64
    ensures(result >= -1)
{
    return bit_trailing_mask(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 5 Tier-28 contracts must verify");
    assert_eq!(rep.functions_checked, 5);
    assert_eq!(rep.universally_proven_functions, 5);
    assert_eq!(rep.termination_proven_functions, 5);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: bit_clear_lsb(x) >= 0 without requires x >= 0 fails (bit_clear_lsb(-1) == -2).
    let bad_clear_neg = r#"
fn bad_bit_clear_lsb_nonneg(x: i64) -> i64
    ensures(result >= 0)
{
    return bit_clear_lsb(x);
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_clear_neg).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(
        ov1 && !univ1,
        "bit_clear_lsb(x) >= 0 without x >= 0 MUST NOT universally prove"
    );
    let err1 = verify_contracts_bounded(&b1).expect_err("must catch negative counterexample");
    assert!(err1.contains("CONTRAEJEMPLO"));

    // Soundness 2: bit_trailing_mask(x) >= 1 without requires x >= 1 fails (bit_trailing_mask(0) == -1).
    let bad_mask_no_req = r#"
fn bad_bit_trailing_mask_pos(x: i64) -> i64
    ensures(result >= 1)
{
    return bit_trailing_mask(x);
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_mask_no_req).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        ov2 && !univ2,
        "bit_trailing_mask(x) >= 1 without x >= 1 MUST NOT universally prove"
    );
    let err2 = verify_contracts_bounded(&b2).expect_err("must catch zero counterexample");
    assert!(err2.contains("CONTRAEJEMPLO"));

    // Soundness 3: bit_trailing_mask(x) >= 1 with requires x >= 0 still allows x == 0 -> -1!
    let bad_mask_nonneg = r#"
fn bad_bit_trailing_mask_nonneg(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 1)
{
    return bit_trailing_mask(x);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_mask_nonneg).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        ov3 && !univ3,
        "bit_trailing_mask(x) >= 1 with x >= 0 MUST NOT universally prove"
    );
    let err3 = verify_contracts_bounded(&b3).expect_err("must catch x == 0 counterexample");
    assert!(err3.contains("CONTRAEJEMPLO"));

    // Soundness 4: bit_isolate_lsb(x) >= 1 with requires x >= 0 allows x == 0 -> 0!
    let bad_iso_nonneg = r#"
fn bad_bit_isolate_lsb_nonneg(x: i64) -> i64
    requires(x >= 0 && x <= 100)
    ensures(result >= 1)
{
    return bit_isolate_lsb(x);
}
"#;
    let b4 = lower_and_check(&analyze(&parse(bad_iso_nonneg).expect("p")).expect("s")).expect("m");
    let (ov4, univ4, _) = prove_fn_intervals_universally(&b4.hir.functions[0]);
    assert!(
        ov4 && !univ4,
        "bit_isolate_lsb(x) >= 1 with x >= 0 MUST NOT universally prove"
    );
    let err4 = verify_contracts_bounded(&b4).expect_err("must catch x == 0 counterexample");
    assert!(err4.contains("CONTRAEJEMPLO"));

    // Soundness 5: bit_isolate_lsb(x) >= 0 without requires x >= 0 allows i64::MIN -> i64::MIN!
    let bad_iso_no_req = r#"
fn bad_bit_isolate_lsb_no_req(x: i64) -> i64
    ensures(result >= 0)
{
    return bit_isolate_lsb(x);
}
"#;
    let b5 = lower_and_check(&analyze(&parse(bad_iso_no_req).expect("p")).expect("s")).expect("m");
    let (ov5, univ5, _) = prove_fn_intervals_universally(&b5.hir.functions[0]);
    assert!(
        ov5 && !univ5,
        "bit_isolate_lsb(x) >= 0 without x >= 0 MUST NOT universally prove"
    );
    let err5 = verify_contracts_bounded(&b5).expect_err("must catch i64::MIN counterexample");
    assert!(err5.contains("CONTRAEJEMPLO"));
}

#[test]
fn exact_width_systems_types_prover() {
    let ref_rep = verify_reference_contracts().expect("reference contracts must verify");
    assert_eq!(ref_rep.1, 31);

    let src = r#"
fn safe_u8_add(a: u8, b: u8) -> u8
    requires(to_i64(a) <= 100 && to_i64(b) <= 100)
    ensures(to_i64(result) == to_i64(a) + to_i64(b) && to_i64(result) <= 200)
{
    return a + b;
}

fn safe_u8_sub(a: u8, b: u8) -> u8
    requires(a >= b)
    ensures(to_i64(result) == to_i64(a) - to_i64(b) && to_i64(result) >= 0)
{
    return a - b;
}

fn safe_u16_mul_and_widen(a: u8, b: u8) -> u16
    requires(to_i64(a) <= 200 && to_i64(b) <= 200)
    ensures(to_i64(result) >= 0 && to_i64(result) <= 40000)
{
    return to_u16(a) * to_u16(b);
}

fn safe_u32_add_and_wrap(x: i64, y: u16) -> u32
    requires(x >= 0 && x <= 1000000)
    ensures(to_i64(result) >= 0 && to_i64(result) <= 1065535)
{
    let wu8 = as_u8_wrap(x);
    assert(to_i64(wu8) >= 0 && to_i64(wu8) <= 255);
    assert_eq(to_i64(as_u8_wrap(256)), 0);
    assert_eq(to_i64(as_u16_wrap(65536)), 0);
    assert_eq(to_i64(as_u32_wrap(4294967296)), 0);
    return to_u32(x) + to_u32(y);
}

fn safe_i32_diff_and_neg(a: i32, b: i32) -> i32
    requires(to_i64(a) >= -1000 && to_i64(a) <= 1000 && to_i64(b) >= -1000 && to_i64(b) <= 1000)
    ensures(to_i64(result) >= -2000 && to_i64(result) <= 2000)
{
    return -(a - b);
}

fn safe_narrow_to_u8(x: i64) -> u8
    requires(x >= 0 && x <= 255)
    ensures(to_i64(result) == x)
{
    return to_u8(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    let rep = verify_contracts_bounded(&mir).expect("all 6 Tier-29 contracts must verify");
    assert_eq!(rep.functions_checked, 6);
    assert_eq!(rep.universally_proven_functions, 6);
    assert_eq!(rep.termination_proven_functions, 6);
    for f in &rep.functions {
        assert_eq!(
            f.proof_level, "universally_proven",
            "{} must be universally proven (notes: {:?})",
            f.name, f.proof_notes
        );
        assert!(f.overflow_free_proven);
        assert!(f.termination_proven);
    }

    // Soundness 1: unchecked u8 a + b can overflow [0, 255]!
    let bad_u8_add = r#"
fn bad_u8_add(a: u8, b: u8) -> u8
    ensures(to_i64(result) >= 0)
{
    return a + b;
}
"#;
    let b1 = lower_and_check(&analyze(&parse(bad_u8_add).expect("p")).expect("s")).expect("m");
    let (ov1, univ1, _) = prove_fn_intervals_universally(&b1.hir.functions[0]);
    assert!(
        !ov1 && !univ1,
        "unchecked u8 addition can overflow and MUST NOT prove"
    );
    let err1 = verify_contracts_bounded(&b1).expect_err("must catch u8 overflow counterexample");
    assert!(err1.contains("CONTRAEJEMPLO"));

    // Soundness 2: unchecked u8 a - b without a >= b can underflow below 0!
    let bad_u8_sub = r#"
fn bad_u8_sub(a: u8, b: u8) -> u8
    ensures(to_i64(result) >= 0)
{
    return a - b;
}
"#;
    let b2 = lower_and_check(&analyze(&parse(bad_u8_sub).expect("p")).expect("s")).expect("m");
    let (ov2, univ2, _) = prove_fn_intervals_universally(&b2.hir.functions[0]);
    assert!(
        !ov2 && !univ2,
        "unchecked u8 subtraction without a >= b can underflow and MUST NOT prove"
    );
    let err2 = verify_contracts_bounded(&b2).expect_err("must catch u8 underflow counterexample");
    assert!(err2.contains("CONTRAEJEMPLO"));

    // Soundness 3: unchecked to_u8(x) without 0 <= x <= 255 MUST NOT prove!
    let bad_to_u8 = r#"
fn bad_to_u8(x: i64) -> u8
    ensures(to_i64(result) >= 0)
{
    return to_u8(x);
}
"#;
    let b3 = lower_and_check(&analyze(&parse(bad_to_u8).expect("p")).expect("s")).expect("m");
    let (ov3, univ3, _) = prove_fn_intervals_universally(&b3.hir.functions[0]);
    assert!(
        !ov3 && !univ3,
        "unchecked to_u8(x) without bounds MUST NOT prove"
    );
    let err3 = verify_contracts_bounded(&b3).expect_err("must catch to_u8 counterexample");
    assert!(err3.contains("CONTRAEJEMPLO"));

    // Soundness 4: off-by-one to_u8(x) with 0 <= x <= 256 MUST NOT prove!
    let bad_to_u8_off = r#"
fn bad_to_u8_256(x: i64) -> u8
    requires(x >= 0 && x <= 256)
    ensures(to_i64(result) >= 0)
{
    return to_u8(x);
}
"#;
    let b4 = lower_and_check(&analyze(&parse(bad_to_u8_off).expect("p")).expect("s")).expect("m");
    let (ov4, univ4, _) = prove_fn_intervals_universally(&b4.hir.functions[0]);
    assert!(
        !ov4 && !univ4,
        "to_u8(x) with upper bound 256 MUST NOT prove"
    );

    // Soundness 5: unchecked i32 unary negation can overflow at i32::MIN!
    let bad_i32_neg = r#"
fn bad_i32_neg(a: i32) -> i32
    ensures(to_i64(result) >= -2147483648)
{
    return -a;
}
"#;
    let b5 = lower_and_check(&analyze(&parse(bad_i32_neg).expect("p")).expect("s")).expect("m");
    let (ov5, univ5, _) = prove_fn_intervals_universally(&b5.hir.functions[0]);
    assert!(
        !ov5 && !univ5,
        "unchecked i32 negation at i32::MIN can overflow and MUST NOT prove"
    );
    let err5 = verify_contracts_bounded(&b5).expect_err("must catch i32::MIN counterexample");
    assert!(err5.contains("CONTRAEJEMPLO"));
}

#[test]
fn four_way_adt_differential_cranelift_wasm_mir_matches() {
    let checked = verify_four_way_adt_differential()
        .expect("all 10 structured ADT programs must match across MIR/Cranelift/Wasm");
    assert_eq!(checked, 10);
}

fn contract_report(src: &str) -> ContractCheckReport {
    let mir = lower_and_check(&analyze(&parse(src).expect("p")).expect("s")).expect("m");
    verify_contracts_bounded(&mir).expect("no counterexample in the grid")
}

#[test]
fn false_contract_missed_by_grid_is_not_reported_as_holding() {
    let rep = contract_report(
        "fn f(x: i64) -> i64 requires(x >= 0 && x <= 1000000) ensures(result >= 0) { if x == 777123 { return -1; } return x; }",
    );
    assert_eq!(rep.functions_checked, 1);
    assert_eq!(rep.universally_proven_functions, 0);
    assert!(!rep.all_contracts_hold);
    assert_eq!(rep.unproven_descriptions().len(), 1);
}

#[test]
fn unsupported_contract_functions_are_reported_as_skipped() {
    let rep = contract_report(
        r#"
fn by_list(xs: List<i64>) -> i64 ensures(result <= 3) { return len(xs); }
fn by_inout(inout x: i64) -> i64 ensures(result >= 0) { x = 1; return x; }
fn by_arity(a: i64, b: i64, c: i64, d: i64) -> i64 ensures(result == 0) { return 0; }
"#,
    );
    let names: Vec<&str> = rep
        .skipped_functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["by_list", "by_inout", "by_arity"]);
    assert_eq!(rep.functions_with_contracts(), 3);
    assert!(!rep.all_contracts_hold);
}

#[test]
fn nullary_contracts_are_checked() {
    let rep = contract_report("fn one() -> i64 ensures(result == 1) { return 1; }");
    assert_eq!(rep.functions_checked, 1);
    assert!(rep.all_contracts_hold);

    let bad = "fn one() -> i64 ensures(result == 2) { return 1; }";
    let mir = lower_and_check(&analyze(&parse(bad).expect("p")).expect("s")).expect("m");
    assert!(verify_contracts_bounded(&mir)
        .expect_err("must find counterexample")
        .contains("CONTRAEJEMPLO"));
}

#[test]
fn uninstantiated_generic_contracts_are_reported_as_skipped() {
    let rep = contract_report(
        r#"
struct Cell<T> { v: T }
impl<T> Cell<T> { fn n(self) -> i64 ensures(result == 0) { return 1; } }
fn unused<T>(x: T, n: i64) -> i64 ensures(result == 0) { return n; }
fn used<T>(x: T, n: i64) -> i64 ensures(result == n) { return n; }
print(used(1, 2));
"#,
    );
    let names: Vec<&str> = rep
        .skipped_functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["unused", "Cell::n"]);
    assert_eq!(rep.functions_checked, 1);
    assert!(!rep.all_contracts_hold);
}

#[test]
fn loop_invariants_without_function_contracts_are_checked() {
    let loop_fn = |bound: &str| {
        format!(
            "fn g(n: i64) -> i64 {{ let mut i = 0; while i < 3 invariant(i >= 0 && i {bound} 3) decreases(3 - i) {{ i = i + 1; }} return i; }}"
        )
    };
    let rep = contract_report(&loop_fn("<="));
    assert_eq!(rep.functions_checked, 1);
    assert!(rep.all_contracts_hold);

    let mir = lower_and_check(&analyze(&parse(&loop_fn("<")).expect("p")).expect("s")).expect("m");
    assert!(verify_contracts_bounded(&mir).is_err());
}

#[test]
fn four_way_heap_differential_cranelift_wasm_mir_matches() {
    let checked = verify_four_way_heap_differential().expect("4-way heap differential must pass");
    assert_eq!(checked, 6);
}

#[test]
fn proof_driven_check_elision_matches_checked_and_preserves_soundness() {
    let checked =
        verify_proof_elision_differential().expect("proof-driven check elision must pass");
    assert_eq!(checked, 5);
}

#[test]
fn model_checker_proves_safe_and_catches_deadlock_and_invariant_violation() {
    let checked = verify_model_checker_invariants()
        .expect("all 4 finite-state concurrency model checks must pass");
    assert_eq!(checked, 4);
}

#[test]
fn four_way_simd_differential_cranelift_wasm_mir_matches() {
    let checked = verify_four_way_simd_differential().expect("4-way SIMD differential must pass");
    assert_eq!(checked, 4);
}

#[test]
fn four_way_stage6_generics_result_async_and_component_matches() {
    let checked = verify_four_way_generics_result_async_differential()
        .expect("4-way Stage 6 generics/traits/Result/async + WASI 0.2 component must pass");
    assert_eq!(checked, 4);
}
