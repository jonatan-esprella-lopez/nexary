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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let fmir = lower_and_check(&analyze(&parse(fsrc).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");

    let sum_fn = compile_unary_i64_fn(&mir, "sum_odd_range").expect("compile sum_odd_range");
    assert_eq!(
        sum_fn.call(20).expect("sum_odd_range(20)").to_string(),
        mir_out[0]
    );
    assert_eq!(sum_fn.call(20).expect("val"), 49); // 1+3+5+7+9+11+13 = 49
    assert_eq!(sum_fn.call(0).expect("empty range"), 0);
    assert_eq!(sum_fn.call(-5).expect("neg range"), 0);

    let cast_fn = compile_unary_i64_fn(&mir, "round_trip_cast").expect("compile round_trip_cast");
    assert_eq!(cast_fn.call(10).expect("cast(10)").to_string(), mir_out[1]);
    assert_eq!(cast_fn.call(10).expect("val"), 15);
    assert_eq!(cast_fn.call(-7).expect("neg"), -10);

    // NaN / Inf / out-of-range f64_to_i64 traps cleanly as RuntimeOverflow!
    let bad_fn =
        compile_target_fn(&mir, "bad_cast", &[TypeId::F64], TypeId::I64).expect("compile bad_cast");
    let func: unsafe extern "C" fn(f64, *mut i64) -> i64 = unsafe { std::mem::transmute(bad_fn.1) };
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");

    let div_fn = compile_binary_i64_fn(&mir, "safe_div_or").expect("compile safe_div_or");
    assert_eq!(div_fn.call(42, 0).expect("div0").to_string(), mir_out[0]);
    assert_eq!(div_fn.call(42, 0).expect("div0"), -1);
    assert_eq!(div_fn.call(42, 6).expect("div6").to_string(), mir_out[1]);
    assert_eq!(div_fn.call(42, 6).expect("div6"), 7);

    let clamp_fn = compile_ternary_i64_fn(&mir, "clamp_i64_demo").expect("compile clamp_i64_demo");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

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
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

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

#[test]
fn cranelift_executes_bmi1_lsb_ops() {
    let src = r#"
fn bcl(x: i64) -> i64 {
    return bit_clear_lsb(x);
}

fn bis(x: i64) -> i64 {
    return bit_isolate_lsb(x);
}

fn btm(x: i64) -> i64 {
    return bit_trailing_mask(x);
}

fn ne_ok(a: i64, b: i64) -> i64 {
    assert_ne(a, b);
    return 1;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

    let fbcl = compile_unary_i64_fn(&mir, "bcl").expect("bcl");
    assert_eq!(fbcl.call(0), Ok(0));
    assert_eq!(fbcl.call(1), Ok(0));
    assert_eq!(fbcl.call(12), Ok(8));
    assert_eq!(fbcl.call(8), Ok(0));
    assert_eq!(fbcl.call(-1), Ok(-2));
    assert_eq!(fbcl.call(i64::MIN), Ok(0));
    assert_eq!(fbcl.call(i64::MAX), Ok(i64::MAX - 1));

    let fbis = compile_unary_i64_fn(&mir, "bis").expect("bis");
    assert_eq!(fbis.call(0), Ok(0));
    assert_eq!(fbis.call(1), Ok(1));
    assert_eq!(fbis.call(12), Ok(4));
    assert_eq!(fbis.call(8), Ok(8));
    assert_eq!(fbis.call(-1), Ok(1));
    assert_eq!(fbis.call(i64::MIN), Ok(i64::MIN));
    assert_eq!(fbis.call(i64::MAX), Ok(1));

    let fbtm = compile_unary_i64_fn(&mir, "btm").expect("btm");
    assert_eq!(fbtm.call(0), Ok(-1));
    assert_eq!(fbtm.call(1), Ok(1));
    assert_eq!(fbtm.call(12), Ok(7));
    assert_eq!(fbtm.call(8), Ok(15));
    assert_eq!(fbtm.call(-1), Ok(1));
    assert_eq!(fbtm.call(i64::MIN), Ok(-1));
    assert_eq!(fbtm.call(i64::MAX), Ok(1));

    let fne = compile_binary_i64_fn(&mir, "ne_ok").expect("ne_ok");
    assert_eq!(fne.call(12, 8), Ok(1));
    assert_eq!(fne.call(i64::MIN, i64::MAX), Ok(1));
    assert_eq!(fne.call(0, 0), Err(CraneliftError::RuntimeOverflow));
    assert_eq!(
        fne.call(i64::MIN, i64::MIN),
        Err(CraneliftError::RuntimeOverflow)
    );
}

#[test]
fn cranelift_executes_exact_width_systems_types_and_traps() {
    let src = r#"
fn u8_ops(a: i64, b: i64) -> i64 {
    let x: u8 = to_u8(a);
    let y: u8 = to_u8(b);
    let s: u8 = x + y;
    let d: u8 = s - y;
    let q: u8 = d / 2;
    let r: u8 = d % 2;
    let c200: u8 = 200;
    let c100: u8 = 100;
    assert(c200 > 100);
    assert(c100 < 200);
    return to_i64(q * 2 + r);
}

fn u16_u32_ops() -> i64 {
    let a: u16 = 60000;
    let b: u16 = 5000;
    let c: u16 = a + b;
    let d: u32 = 4000000000;
    let e: u32 = 200000000;
    let g: u32 = d + e;
    assert(a > 40000);
    assert(d > 3000000000);
    return to_i64(c) + to_i64(g);
}

fn u64_high_ops(a: i64, b: i64) -> i64 {
    let hi: u64 = 10000000000000000000;
    let res: u64 = hi + to_u64(a) - to_u64(b);
    assert(hi > 9000000000000000000);
    assert(hi / 2 == 5000000000000000000);
    assert(hi % 3 == 1);
    return as_i64_bits(res);
}

fn u64_add_checked(a: i64, b: i64) -> i64 {
    return as_i64_bits(as_u64_bits(a) + as_u64_bits(b));
}

fn u64_sub_checked(a: i64, b: i64) -> i64 {
    return as_i64_bits(as_u64_bits(a) - as_u64_bits(b));
}

fn u64_mul_checked(a: i64, b: i64) -> i64 {
    return as_i64_bits(as_u64_bits(a) * as_u64_bits(b));
}

fn signed_narrow_ops(x: i64) -> i64 {
    let a: i8 = -10;
    let b: i8 = to_i8(x);
    let c: i8 = a + b;
    let d: i16 = -30000;
    let e: i16 = d + 1000;
    let g: i32 = -2000000000;
    let h: i32 = g + 500000000;
    assert(a < 0);
    assert(d < -20000);
    assert(g < -1000000000);
    return to_i64(c) + to_i64(e) + to_i64(h);
}

fn f32_ops(a: i64) -> i64 {
    let x: f32 = to_f32(a) + 1.5;
    let y: f32 = x * 2.0;
    let z: f32 = (y - 1.0) / 2.0;
    let neg: f32 = -z;
    assert(z > x - 1.0);
    assert(neg < 0.0);
    assert_eq(to_f64(z), to_f64(a) + 1.0);
    return 1;
}

fn wrap_casts(x: i64) -> i64 {
    let w8: u8 = as_u8_wrap(x);
    let w16: u16 = as_u16_wrap(x);
    let w32: u32 = as_u32_wrap(x);
    return to_i64(w8) + to_i64(w16) + to_i64(w32);
}

fn trap_u8_add() -> i64 {
    let a: u8 = 255;
    let x: u8 = a + 1;
    return to_i64(x);
}

fn trap_u8_sub() -> i64 {
    let a: u8 = 0;
    let x: u8 = a - 1;
    return to_i64(x);
}

fn trap_i8_add() -> i64 {
    let a: i8 = 127;
    let x: i8 = a + 1;
    return to_i64(x);
}

fn trap_to_u8() -> i64 {
    let x: u8 = to_u8(300);
    return to_i64(x);
}

fn trap_u32_mul() -> i64 {
    let a: u32 = 65536;
    let x: u32 = a * 65536;
    return to_i64(x);
}

fn trap_u8_div0(d: i64) -> i64 {
    let a: u8 = 10;
    let x: u8 = a / to_u8(d);
    return to_i64(x);
}

fn trap_u64_div0(d: i64) -> i64 {
    let a: u64 = 10;
    let x: u64 = a / to_u64(d);
    return as_i64_bits(x);
}

fn trap_u64_to_i64() -> i64 {
    let x: u64 = 10000000000000000000;
    return to_i64(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");

    let fu8 = compile_binary_i64_fn(&mir, "u8_ops").expect("u8_ops");
    assert_eq!(fu8.call(200, 55), Ok(200));
    assert_eq!(fu8.call(200, 56), Err(CraneliftError::RuntimeOverflow));

    let fu16_32 = compile_nullary_i64_fn(&mir, "u16_u32_ops").expect("u16_u32_ops");
    assert_eq!(fu16_32.call(), Ok(4_200_065_000));

    let fhi = compile_binary_i64_fn(&mir, "u64_high_ops").expect("u64_high_ops");
    assert_eq!(
        fhi.call(500, 100).expect("u64 high") as u64,
        10_000_000_000_000_000_400u64
    );

    let fu64a = compile_binary_i64_fn(&mir, "u64_add_checked").expect("u64_add_checked");
    assert_eq!(
        fu64a.call(u64::MAX as i64, 1),
        Err(CraneliftError::RuntimeOverflow)
    );

    let fu64s = compile_binary_i64_fn(&mir, "u64_sub_checked").expect("u64_sub_checked");
    assert_eq!(fu64s.call(0, 1), Err(CraneliftError::RuntimeOverflow));

    let fu64m = compile_binary_i64_fn(&mir, "u64_mul_checked").expect("u64_mul_checked");
    assert_eq!(
        fu64m.call(10_000_000_000, 1_000_000_000).expect("u64 mul") as u64,
        10_000_000_000_000_000_000u64
    );
    assert_eq!(fu64m.call(u64::MAX as i64, 0), Ok(0));
    assert_eq!(
        fu64m.call(u64::MAX as i64, 2),
        Err(CraneliftError::RuntimeOverflow)
    );
    assert_eq!(
        fu64m.call(i64::MAX, 3),
        Err(CraneliftError::RuntimeOverflow)
    );

    let fsn = compile_unary_i64_fn(&mir, "signed_narrow_ops").expect("signed_narrow_ops");
    assert_eq!(fsn.call(15), Ok(-1_500_028_995));

    let ff32 = compile_unary_i64_fn(&mir, "f32_ops").expect("f32_ops");
    assert_eq!(ff32.call(3), Ok(1));
    assert_eq!(ff32.call(0), Ok(1));

    let fwrap = compile_unary_i64_fn(&mir, "wrap_casts").expect("wrap_casts");
    assert_eq!(fwrap.call(300), Ok(644));
    assert_eq!(fwrap.call(-1), Ok(4_295_033_085));

    assert_eq!(
        compile_nullary_i64_fn(&mir, "trap_u8_add")
            .expect("trap_u8_add")
            .call(),
        Err(CraneliftError::RuntimeOverflow)
    );
    assert_eq!(
        compile_nullary_i64_fn(&mir, "trap_u8_sub")
            .expect("trap_u8_sub")
            .call(),
        Err(CraneliftError::RuntimeOverflow)
    );
    assert_eq!(
        compile_nullary_i64_fn(&mir, "trap_i8_add")
            .expect("trap_i8_add")
            .call(),
        Err(CraneliftError::RuntimeOverflow)
    );
    assert_eq!(
        compile_nullary_i64_fn(&mir, "trap_to_u8")
            .expect("trap_to_u8")
            .call(),
        Err(CraneliftError::RuntimeOverflow)
    );
    assert_eq!(
        compile_nullary_i64_fn(&mir, "trap_u32_mul")
            .expect("trap_u32_mul")
            .call(),
        Err(CraneliftError::RuntimeOverflow)
    );
    assert_eq!(
        compile_unary_i64_fn(&mir, "trap_u8_div0")
            .expect("trap_u8_div0")
            .call(0),
        Err(CraneliftError::RuntimeDivByZero)
    );
    assert_eq!(
        compile_unary_i64_fn(&mir, "trap_u64_div0")
            .expect("trap_u64_div0")
            .call(0),
        Err(CraneliftError::RuntimeDivByZero)
    );
    assert_eq!(
        compile_nullary_i64_fn(&mir, "trap_u64_to_i64")
            .expect("trap_u64_to_i64")
            .call(),
        Err(CraneliftError::RuntimeOverflow)
    );
}

#[test]
fn cranelift_compiles_structs_tuples_field_mutation_inout_and_aot_obj() {
    let src = r#"
struct Header {
    ver: u8,
    flags: u16,
    scale: f32,
    tag: i64,
}

struct Packet {
    hdr: Header,
    payload: (i64, bool),
}

fn bump_header_val(h: Header) -> i64 {
    let mut local_h = h;
    local_h.ver = 99;
    local_h.tag = 777;
    return local_h.tag + to_i64(local_h.ver);
}

fn bump_packet(inout p: Packet, delta: i64) {
    let mut h = p.hdr;
    h.tag = h.tag + delta;
    h.flags = h.flags + 1;
    h.scale = h.scale + 1.0;
    p.hdr = h;
}

fn make_packet(base: i64, flag: bool) -> Packet {
    let h = Header {
        ver: 3,
        flags: 512,
        scale: 2.5,
        tag: base,
    };
    return Packet {
        hdr: h,
        payload: (base * 2, flag),
    };
}

fn packet_score(a: i64, b: i64) -> i64 {
    let mut pkt = make_packet(a, b > 0);
    let snap = make_packet(a, b > 0);
    assert(pkt == snap);
    assert_eq(pkt, snap);

    let iso = bump_header_val(pkt.hdr);
    assert(pkt == snap);
    assert_eq(iso, 876);

    bump_packet(inout pkt, b);
    assert(pkt != snap);
    let pair = pkt.payload;
    let first = pair.0;
    let active = pair.1;
    let bonus = if active { to_i64(pkt.hdr.flags) } else { 0 };
    return pkt.hdr.tag + first + bonus + to_i64(pkt.hdr.ver);
}

fn helper_map(m: Map<String, f64>) -> Map<String, f64> {
    return m;
}

print(packet_score(10, 5));
print(packet_score(10, 0));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let exp0: i64 = mir_out[0].parse().expect("i64");
    let exp1: i64 = mir_out[1].parse().expect("i64");

    let score_fn = compile_binary_i64_fn(&mir, "packet_score").expect("compile packet_score");
    assert_eq!(score_fn.call(10, 5).expect("call(10,5)"), exp0);
    assert_eq!(score_fn.call(10, 0).expect("call(10,0)"), exp1);
    assert_eq!(exp0, 551); // tag=15 + first=20 + flags=513 + ver=3
    assert_eq!(exp1, 33); // tag=10 + first=20 + bonus=0 + ver=3

    let obj = emit_object_bytes(&mir, "nexary_adt_struct_aot").expect("emit ADT object");
    assert!(obj
        .exported_symbols
        .contains(&"nex_packet_score".to_string()));
    assert!(obj
        .exported_symbols
        .contains(&"nex_bump_packet".to_string()));
    assert!(
        !obj.exported_symbols.contains(&"nex_helper_map".to_string()),
        "non-native helper_map must be excluded from AOT object"
    );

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
        exported_names.iter().any(|n| n == "nex_packet_score"),
        "missing nex_packet_score in symbol table: {exported_names:?}"
    );
}

#[test]
fn cranelift_compiles_options_and_unit_payload_enums_with_match_and_guards() {
    let src = r#"
struct Vec2 {
    x: i64,
    y: i64,
}

enum Mode {
    Idle,
    Fast,
    Safe,
}

enum Event {
    Empty,
    Tick(i64),
    Move(Vec2),
    Switch(Mode),
}

fn opt_struct_check(pick: i64) -> Option<Vec2> {
    if pick > 0 {
        return Some(Vec2 { x: pick, y: pick * 2 });
    }
    return None;
}

fn opt_enum_check(pick: i64) -> Option<Mode> {
    if pick == 1 {
        return Some(Mode::Fast);
    }
    if pick == 2 {
        return Some(Mode::Safe);
    }
    return None;
}

fn opt_f64_eval(flag: i64) -> f64 {
    let ov: Option<f64> = if flag > 0 { Some(3.5) } else { None };
    return unwrap_or(ov, 1.25);
}

fn dispatch_event(ev: Event) -> i64 {
    return match ev {
        Event::Empty => 0,
        Event::Tick(n) if n > 10 => n * 2,
        Event::Tick(n) => n + 1,
        Event::Move(Vec2 { x, y }) => x + y,
        Event::Switch(Mode::Fast) => 77,
        Event::Switch(Mode::Safe) => 77,
        Event::Switch(Mode::Idle) => -1,
        _ => -2,
    };
}

fn byte_bucket(b: u8) -> i64 {
    return match b {
        0..=9 => 1,
        10 | 20 | 30 => 2,
        200..=255 => 3,
        _ => 0,
    };
}

fn adt_driver(kind: i64, val: i64) -> i64 {
    let ov: Option<i64> = if val > 0 { Some(val) } else { None };
    let mut acc = 0;
    if is_some(ov) {
        acc = acc + unwrap_or(ov, 0);
    }
    if is_none(ov) {
        acc = acc + 5;
    }

    let op = opt_struct_check(val);
    let fallback_pt = Vec2 { x: 1, y: 2 };
    let chosen_pt = unwrap_or(op, fallback_pt);
    acc = acc + chosen_pt.x + chosen_pt.y;

    let om = opt_enum_check(kind);
    let empty_m: Option<Mode> = None;
    if om == empty_m {
        acc = acc + 100;
    }

    let ev = match kind {
        0 => Event::Empty,
        1 => Event::Tick(val),
        2 => Event::Move(Vec2 { x: val, y: 4 }),
        3 => Event::Switch(Mode::Fast),
        _ => Event::Switch(Mode::Idle),
    };
    acc = acc + dispatch_event(ev);

    let ev2 = match kind {
        0 => Event::Empty,
        1 => Event::Tick(val),
        2 => Event::Move(Vec2 { x: val, y: 4 }),
        3 => Event::Switch(Mode::Fast),
        _ => Event::Switch(Mode::Idle),
    };
    let mut bonus = 0;
    match ev2 {
        Event::Tick(t) if t >= 0 => { bonus = t; }
        _ => { bonus = 0; }
    }
    acc = acc + bonus;

    let ub = to_u8(if val < 0 { 220 } else { val });
    acc = acc + byte_bucket(ub);

    let fv = opt_f64_eval(val);
    if fv > 2.0 {
        acc = acc + 10;
    }
    return acc;
}

print(adt_driver(1, 12));
print(adt_driver(2, 5));
print(adt_driver(3, 0));
print(adt_driver(4, -3));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let f = compile_binary_i64_fn(&mir, "adt_driver").expect("compile adt_driver");

    let inputs = [(1, 12), (2, 5), (3, 0), (4, -3)];
    for (idx, &(k, v)) in inputs.iter().enumerate() {
        let exp: i64 = mir_out[idx].parse().expect("i64");
        assert_eq!(
            f.call(k, v).expect("native call"),
            exp,
            "mismatch for ({k},{v})"
        );
    }

    // Checked overflow trap inside an ADT helper
    assert_eq!(f.call(1, i64::MAX), Err(CraneliftError::RuntimeOverflow));
}

#[test]
fn cranelift_compiles_nested_adts_if_let_while_let_let_else_matches_and_recursion() {
    let src = r#"
struct Accum {
    total: i64,
    steps: i64,
}

enum Step {
    Stop,
    Add(i64),
    Pair((i64, i64)),
}

fn next_step(rem: i64) -> Option<i64> {
    if rem <= 0 {
        return None;
    }
    return Some(rem);
}

fn walk_steps(n: i64) -> Accum {
    if n <= 0 {
        return Accum { total: 0, steps: 0 };
    }
    let prev = walk_steps(n - 1);
    return Accum {
        total: prev.total + n * n,
        steps: prev.steps + 1,
    };
}

fn fold_step(s: Step) -> i64 {
    return match s {
        Step::Stop => 0,
        Step::Add(v) if v > 10 => 100,
        Step::Add(v) => v,
        Step::Pair((a, b)) => a + b,
    };
}

fn check_matches_flag(v: i64) -> i64 {
    let probe = if v == 0 { Step::Stop } else { Step::Add(v) };
    if matches(probe, Step::Stop) {
        return 10;
    }
    let probe2 = Step::Add(v);
    if matches(probe2, Step::Add(k) if k > 10) {
        return 100;
    }
    return 0;
}

fn nested_driver(n: i64, mode: i64) -> i64 {
    let mut rem = n;
    let mut sum = 0;
    while let Some(cur) = next_step(rem) {
        sum = sum + cur;
        rem = rem - 1;
    }

    let first_opt = next_step(n);
    let mut head_val = 0;
    if let Some(v) = first_opt {
        head_val = v;
    } else {
        head_val = -1;
    }

    let st = if mode == 0 {
        Step::Stop
    } else {
        if mode == 1 {
            Step::Add(n * 3)
        } else {
            Step::Pair((n, mode))
        }
    };
    let folded = fold_step(st);

    let Some(req) = next_step(mode + 1) else {
        return -99;
    };

    let rec = walk_steps(n);
    let Accum { total: rec_total, steps: rec_steps } = rec;
    let mflag = check_matches_flag(n);
    return sum + head_val + folded + req + rec_total + rec_steps + mflag;
}

print(nested_driver(4, 1));
print(nested_driver(3, 2));
print(nested_driver(0, 0));
print(nested_driver(2, -1));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let f = compile_binary_i64_fn(&mir, "nested_driver").expect("compile nested_driver");

    let inputs = [(4, 1), (3, 2), (0, 0), (2, -1)];
    for (idx, &(n, m)) in inputs.iter().enumerate() {
        let exp: i64 = mir_out[idx].parse().expect("i64");
        assert_eq!(
            f.call(n, m).expect("native call"),
            exp,
            "mismatch for ({n},{m})"
        );
    }
}

#[test]
fn cranelift_compiles_list_i64_ops_for_loop_index_assign_and_oob_traps() {
    let src = r#"
fn list_driver(n: i64, idx: i64) -> i64 {
    let mut xs: List<i64> = [30, 10, 20];
    xs[1] = n;
    let mut i: i64 = 0;
    while i < n {
        xs = append(xs, i * 2);
        i = i + 1;
    }
    let ys: List<i64> = [100, 200];
    let merged = list_concat(xs, ys);
    let rev = reverse(merged);
    let sorted = sort(rev);
    let mut loop_sum: i64 = 0;
    for v in sorted {
        if v == 200 {
            continue;
        }
        loop_sum = loop_sum + v;
    }
    let s1 = list_sum_i64([1, 2, 3, 4]);
    let probe = [10, 20, 30];
    assert_eq(probe, [10, 20, 30]);
    assert(probe != [10, 20, 31]);
    let picked = probe[idx];
    return loop_sum + s1 + picked + len([7, 8, 9]);
}

fn list_sum_overflow() -> i64 {
    let xs = [9223372036854775807, 1];
    return list_sum_i64(xs);
}

print(list_driver(4, 0));
print(list_driver(5, 2));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let f = compile_binary_i64_fn(&mir, "list_driver").expect("compile list_driver");
    assert_eq!(f.call(4, 0), Ok(mir_out[0].parse().expect("i64")));
    assert_eq!(f.call(5, 2), Ok(mir_out[1].parse().expect("i64")));

    // OOB index traps cleanly without UB or leaking arena
    assert_eq!(f.call(3, -1), Err(CraneliftError::RuntimeOverflow));
    assert_eq!(f.call(3, 3), Err(CraneliftError::RuntimeOverflow));

    // Checked overflow in list_sum_i64
    let fov = compile_nullary_i64_fn(&mir, "list_sum_overflow").expect("compile ov");
    assert_eq!(fov.call(), Err(CraneliftError::RuntimeOverflow));
}

#[test]
fn cranelift_compiles_bytes_protocol_framing_and_traps() {
    let src = r#"
fn bytes_driver(hi: i64, lo: i64) -> i64 {
    let mut b = bytes_new();
    b = bytes_push(b, hi);
    b = bytes_push(b, lo);
    b = bytes_push_u8(b, to_u8(0x12));
    b = bytes_push_u8(b, to_u8(0x34));
    let tail = bytes_from_str("OK");
    let frame = bytes_concat(b, tail);
    let rev = bytes_reverse(bytes_from_str("AB"));
    assert_eq(rev, bytes_from_str("BA"));
    assert(rev != bytes_from_str("AB"));
    let u16v = to_i64(bytes_read_u16_be(frame, 0));
    let u32v = to_i64(bytes_read_u32_be(frame, 0));
    let b4 = to_i64(bytes_get_u8(frame, 4));
    let b5 = to_i64(bytes_get_u8(frame, 5));
    return u16v + (u32v % 1000) + b4 + b5 + len(frame);
}

fn bytes_oob_read(off: i64) -> i64 {
    let b = bytes_from_str("ABC");
    return to_i64(bytes_read_u32_be(b, off));
}

print(bytes_driver(1, 2));
print(bytes_driver(255, 0));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let f = compile_binary_i64_fn(&mir, "bytes_driver").expect("compile bytes_driver");
    assert_eq!(f.call(1, 2), Ok(mir_out[0].parse().expect("i64")));
    assert_eq!(f.call(255, 0), Ok(mir_out[1].parse().expect("i64")));

    // Invalid byte value (>255 or <0) traps cleanly
    assert_eq!(f.call(256, 0), Err(CraneliftError::RuntimeOverflow));
    assert_eq!(f.call(-1, 0), Err(CraneliftError::RuntimeOverflow));

    // OOB u32 read traps cleanly
    let foob = compile_unary_i64_fn(&mir, "bytes_oob_read").expect("compile oob");
    assert_eq!(foob.call(0), Err(CraneliftError::RuntimeOverflow));
}

#[test]
fn cranelift_compiles_strings_concat_predicates_structs_with_heap_and_aot_obj() {
    let src = r#"
struct Packet {
    tag: String,
    data: List<i64>,
    raw: Bytes,
}

enum Msg {
    Empty,
    Text(String),
    Pack(Packet),
}

fn make_packet(k: i64) -> Packet {
    let mut name = "nex";
    name = name + "-v";
    let mut xs: List<i64> = [k, k + 1];
    xs = append(xs, k + 2);
    let raw = bytes_from_str("XY");
    return Packet { tag: name, data: xs, raw: raw };
}

fn heap_adt_driver(k: i64) -> i64 {
    let p1 = make_packet(k);
    let p2 = make_packet(k);
    assert_eq(p1, p2);

    let p3 = make_packet(k + 1);
    assert(p1 != p3);

    let mut s = "hello";
    s = s + " world";
    assert(contains(s, "lo wo"));
    assert(starts_with(s, "hel"));
    assert(ends_with(s, "rld"));
    assert(!contains(s, "xyz"));

    let opt_s: Option<String> = if k > 0 { Some("ok") } else { None };
    let chosen = unwrap_or(opt_s, "fallback");

    let m = if k > 0 {
        Msg::Pack(make_packet(k))
    } else {
        Msg::Text("zero")
    };
    let score = match m {
        Msg::Empty => 0,
        Msg::Text(t) => len(t),
        Msg::Pack(pk) => len(pk.tag) + list_sum_i64(pk.data) + len(pk.raw),
    };
    return score + len(s) + len(chosen);
}

print(heap_adt_driver(10));
print(heap_adt_driver(0));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let f = compile_unary_i64_fn(&mir, "heap_adt_driver").expect("compile heap_adt_driver");
    assert_eq!(f.call(10), Ok(mir_out[0].parse().expect("i64")));
    assert_eq!(f.call(0), Ok(mir_out[1].parse().expect("i64")));

    // Emit native host AOT relocatable object (.obj/.o) containing heap functions + .rodata
    let obj = emit_object_bytes(&mir, "heap_adt_mod").expect("emit_object_bytes");
    assert!(!obj.bytes.is_empty());
    assert!(obj
        .exported_symbols
        .contains(&"nex_heap_adt_driver".to_string()));
}

#[test]
fn cranelift_compiles_hardware_simd_vec4f32_vec4i64_vec8u8_and_traps_oob() {
    let src = r#"
fn simd_kernel(k: i64) -> i64 {
    let a = vec4f32_new(to_f32(k), to_f32(k + 1), to_f32(k + 2), to_f32(k + 3));
    let b = vec4f32_splat(to_f32(2));
    let c = vec4f32_add(vec4f32_mul(a, b), vec4f32_splat(to_f32(1)));
    let d = vec4f32_min(c, vec4f32_splat(to_f32(100)));
    let dot_f = vec4f32_dot(d, vec4f32_splat(to_f32(1)));
    assert_eq(dot_f, vec4f32_sum(d));
    assert_eq(d, d);

    let vi1 = vec4i64_new(k, k + 2, k + 4, k + 6);
    let vi2 = vec4i64_splat(3);
    let vi3 = vec4i64_add(vec4i64_mul(vi1, vi2), vec4i64_splat(1));
    assert_eq(vi3, vi3);
    let idot = vec4i64_dot(vi3, vec4i64_new(1, 1, 1, 1));
    assert_eq(idot, vec4i64_sum(vi3));

    let u1 = vec8u8_splat(to_u8(200));
    let u2 = vec8u8_splat(to_u8(100));
    let sat = vec8u8_add_sat(u1, u2);
    assert_eq(to_i64(vec8u8_lane(sat, 0)), 255);
    let sub = vec8u8_sub_sat(u2, u1);
    assert_eq(vec8u8_sum(sub), 0);
    let x = vec8u8_xor(vec8u8_from_i64(0x01020304), vec8u8_from_i64(0x01020304));
    assert_eq(vec8u8_sum(x), 0);

    return f64_to_i64(to_f64(dot_f)) + idot + vec8u8_sum(sat) + vec4i64_lane(vi3, 2);
}

fn simd_oob(idx: i64) -> i64 {
    let v = vec4i64_splat(7);
    return vec4i64_lane(v, idx);
}

print(simd_kernel(5));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let expected: i64 = mir_out[0].parse().expect("i64");
    let f = compile_unary_i64_fn(&mir, "simd_kernel").expect("compile simd_kernel");
    assert_eq!(f.call(5), Ok(expected));

    let foob = compile_unary_i64_fn(&mir, "simd_oob").expect("compile simd_oob");
    assert_eq!(foob.call(4), Err(CraneliftError::RuntimeOverflow));
    assert_eq!(foob.call(-1), Err(CraneliftError::RuntimeOverflow));

    let obj = emit_object_bytes(&mir, "simd_mod").expect("emit_object_bytes");
    assert!(obj
        .exported_symbols
        .contains(&"nex_simd_kernel".to_string()));
}

#[test]
fn cranelift_compiles_generics_traits_result_map_async_and_executable_obj() {
    let src = r#"
trait Scorable {
    fn score(self) -> i64;
}

struct Boxed<T> {
    val: T,
}

impl<T> Boxed<T> {
    fn unbox(self) -> T {
        return self.val;
    }
}

struct Item {
    weight: i64,
    code: String,
}

impl Scorable for Item {
    fn score(self) -> i64 {
        return self.weight * 10 + len(self.code);
    }
}

fn measure<T: Scorable>(x: T) -> i64 {
    return x.score();
}

fn safe_div(a: i64, b: i64) -> Result<i64, String> {
    if b == 0 {
        return Err("div_zero");
    }
    return Ok(a / b);
}

fn pipeline(a: i64, b: i64) -> Result<i64, String> {
    let q = safe_div(a, b)?;
    return Ok(q + 5);
}

async fn async_double(x: i64) -> i64 {
    await async_yield();
    return x * 2;
}

async fn async_pair_total(a: i64, b: i64) -> i64 {
    let fa = async_double(a);
    let fb = async_double(b);
    let (va, vb) = await async_join2(fa, fb);
    return va + vb;
}

async fn driver(b: i64) -> i64 {
    let bi: Boxed<i64> = Boxed { val: 7 };
    let it = Item { weight: bi.unbox(), code: "nex" };
    let sc = measure(it);

    let r = pipeline(40, b);
    let rv = match r {
        Ok(v) => v,
        Err(msg) => len(msg),
    };
    let ok_flag = if is_ok(safe_div(10, 2)) && is_err(safe_div(10, 0)) {
        1
    } else {
        0
    };
    let u = unwrap_or(safe_div(10, 0), 99);

    let mut m: Map<String, i64> = map { "alpha": 12, "beta": 8 };
    m["gamma"] = 5;
    let msum = map_sum_values_i64(m) + map_get_or(m, "missing", 3);
    assert_eq(m["gamma"], Some(5));
    assert_eq(m["nope"], None);
    assert(map_contains_key(m, "alpha"));

    let atot = await async_pair_total(3, 4);
    let label = "val=" + to_string(rv);
    return sc + rv + ok_flag + u + msum + atot + len(label);
}

print(await driver(4));
print(await driver(0));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = evaluate(&mir).expect("mir eval");
    let exp_ok: i64 = mir_out[0].parse().expect("i64 ok");
    let exp_err: i64 = mir_out[1].parse().expect("i64 err");

    let f = compile_unary_i64_fn(&mir, "driver").expect("compile driver");
    assert_eq!(f.call(4), Ok(exp_ok));
    assert_eq!(f.call(0), Ok(exp_err));

    let exe_obj = emit_executable_object_bytes(&mir, "stage6_exe").expect("emit_executable_object");
    assert!(!exe_obj.bytes.is_empty());
    assert!(exe_obj.exported_symbols.contains(&"main".to_string()));
}
