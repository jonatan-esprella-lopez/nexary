use super::*;
use nex_mir::lower_and_check;
use nex_sema::analyze;
use nex_syntax::parse;
use wasmi::{Engine, Linker, Module, Store};

#[test]
fn emits_and_executes_valid_wasm_with_loops_recursion_f64_and_traps() {
    let src = r#"
fn fib(n: i64) -> i64 {
    if n <= 1 {
        return n;
    }
    return fib(n - 1) + fib(n - 2);
}

fn sum_even_up_to(n: i64) -> i64 {
    let mut i = 0;
    let mut acc = 0;
    while i <= n {
        i += 1;
        if i % 2 != 0 {
            continue;
        }
        if i > n {
            break;
        }
        acc += i;
    }
    return acc;
}

fn safe_add(a: i64, b: i64) -> i64 {
    return a + b;
}

fn scale_f64(x: f64, k: f64) -> f64 {
    return max(abs(x * k), 1.5);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    assert_eq!(&emitted.bytes[..8], &[0, b'a', b's', b'm', 1, 0, 0, 0]);
    assert_eq!(emitted.exported_functions.len(), 4);

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fib = instance
        .get_typed_func::<i64, i64>(&store, "fib")
        .expect("fib");
    assert_eq!(fib.call(&mut store, 10).expect("fib(10)"), 55);

    let sum_even = instance
        .get_typed_func::<i64, i64>(&store, "sum_even_up_to")
        .expect("sum_even");
    assert_eq!(sum_even.call(&mut store, 10).expect("sum_even(10)"), 30);

    let safe_add = instance
        .get_typed_func::<(i64, i64), i64>(&store, "safe_add")
        .expect("safe_add");
    assert_eq!(safe_add.call(&mut store, (20, 22)).expect("add"), 42);
    // Overflow must trap deterministically!
    assert!(safe_add.call(&mut store, (i64::MAX, 1)).is_err());

    let scale = instance
        .get_typed_func::<(f64, f64), f64>(&store, "scale_f64")
        .expect("scale_f64");
    assert_eq!(
        scale
            .call(&mut store, (-2.5, 3.0))
            .expect("scale")
            .to_bits(),
        7.5_f64.to_bits()
    );
    assert_eq!(
        scale
            .call(&mut store, (0.2, 1.0))
            .expect("scale min")
            .to_bits(),
        1.5_f64.to_bits()
    );
}

#[test]
fn wasm_enforces_requires_and_ensures_contracts() {
    let src = r#"
fn withdraw(balance: i64, amount: i64) -> i64
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn buggy_post(x: i64) -> i64
    ensures(result > x)
{
    return x;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let withdraw = instance
        .get_typed_func::<(i64, i64), i64>(&store, "withdraw")
        .expect("withdraw");
    assert_eq!(withdraw.call(&mut store, (500, 125)).expect("valid"), 375);
    assert!(
        withdraw.call(&mut store, (100, 150)).is_err(),
        "requires violation must trap in Wasm"
    );

    let buggy = instance
        .get_typed_func::<i64, i64>(&store, "buggy_post")
        .expect("buggy_post");
    assert!(
        buggy.call(&mut store, 10).is_err(),
        "ensures violation must trap in Wasm"
    );
}

#[test]
fn emits_wasi02_wit_with_records_variants_and_contracts() {
    let src = r#"
struct MetricPoint {
    label: String,
    value: f64,
}

enum Status {
    Healthy,
    Degraded,
}

enum Maybe<T> {
    Just(T),
    Nothing,
}

fn summarize(pt: MetricPoint, st: Status, extra: Maybe<i64>, raw: Bytes) -> Result<String, String>
    requires(len(raw) >= 0)
{
    match st {
        Status::Healthy => {
            match extra {
                Maybe::Just(v) => { return Ok(pt.label + ":" + to_string(v)); }
                Maybe::Nothing => { return Ok(pt.label); }
            }
        }
        Status::Degraded => {
            return Err("degraded");
        }
    }
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wit_interface(&mir, "telemetry_pkg", "metrics_api").expect("emit wit");
    assert_eq!(emitted.package, "nexary:telemetry-pkg@0.1.0");
    assert!(emitted.wit.contains("package nexary:telemetry-pkg@0.1.0;"));
    assert!(emitted.wit.contains("interface metrics-api {"));
    assert!(emitted.wit.contains("record metric-point {"));
    assert!(emitted.wit.contains("enum status {"));
    assert!(emitted.wit.contains("variant maybe {"));
    assert!(emitted.wit.contains("just(s64),"));
    assert!(emitted
        .wit
        .contains("/// effects: [], requires: 1, ensures: 0"));
    assert!(emitted.wit.contains(
        "summarize: func(pt: metric-point, st: status, extra: maybe, raw: list<u8>) -> result<string, string>;"
    ));
    assert!(emitted
        .wit
        .contains("world telemetry-pkg-world {\n    export metrics-api;\n}"));
}

#[test]
fn wasm_executes_ieee754_f64_math_builtins_bit_exact() {
    let src = r#"
fn math_pack(x: f64) -> f64 {
    return sqrt(abs_f64(x) + 1.0) + floor(x) + ceil(x) + trunc(x) + round(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");
    let f = instance
        .get_typed_func::<f64, f64>(&store, "math_pack")
        .expect("math_pack");

    for &x in &[-3.5_f64, -2.5, -0.25, 0.0, 2.5, 3.5, 8.0] {
        let expected =
            (x.abs() + 1.0).sqrt() + x.floor() + x.ceil() + x.trunc() + x.round_ties_even();
        let got = f.call(&mut store, x).expect("call math_pack");
        assert_eq!(got.to_bits(), expected.to_bits(), "mismatch for x={x}");
    }
}

#[test]
fn wasm_executes_for_range_continue_break_and_checked_casts() {
    let src = r#"
fn sum_odd_range(n: i64) -> i64 {
    let mut acc = 0;
    for i in 0..n {
        if i % 2 == 0 {
            continue;
        }
        if i >= 15 {
            break;
        }
        acc += i;
    }
    return acc;
}

fn scaled_int(n: i64) -> i64 {
    return f64_to_i64(i64_to_f64(n) * 1.5);
}

fn raw_cast(x: f64) -> i64 {
    return f64_to_i64(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let sum_odd = instance
        .get_typed_func::<i64, i64>(&store, "sum_odd_range")
        .expect("sum_odd_range");
    assert_eq!(sum_odd.call(&mut store, 20).expect("sum_odd(20)"), 49);
    assert_eq!(sum_odd.call(&mut store, 0).expect("empty"), 0);
    assert_eq!(sum_odd.call(&mut store, -3).expect("neg"), 0);

    let scaled = instance
        .get_typed_func::<i64, i64>(&store, "scaled_int")
        .expect("scaled_int");
    assert_eq!(scaled.call(&mut store, 10).expect("scaled(10)"), 15);
    assert_eq!(scaled.call(&mut store, -7).expect("scaled(-7)"), -10);

    let raw_cast = instance
        .get_typed_func::<f64, i64>(&store, "raw_cast")
        .expect("raw_cast");
    assert_eq!(raw_cast.call(&mut store, -42.9).expect("-42.9"), -42);
    assert!(raw_cast.call(&mut store, f64::NAN).is_err());
    assert!(raw_cast.call(&mut store, f64::INFINITY).is_err());
    assert!(raw_cast.call(&mut store, 1.0e20).is_err());
}

#[test]
fn wasm_executes_inclusive_range_bit_not_and_checked_pow() {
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
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let sum_inc = instance
        .get_typed_func::<i64, i64>(&store, "sum_inclusive")
        .expect("sum_inclusive");
    assert_eq!(sum_inc.call(&mut store, 5).expect("sum(5)"), 12);
    assert_eq!(sum_inc.call(&mut store, 0).expect("sum(0)"), 0);

    let max_tick = instance
        .get_typed_func::<i64, i64>(&store, "max_bound_tick")
        .expect("max_bound_tick");
    assert_eq!(
        max_tick
            .call(&mut store, i64::MAX)
            .expect("i64::MAX..=i64::MAX"),
        1
    );

    let mask_inv = instance
        .get_typed_func::<i64, i64>(&store, "mask_inv")
        .expect("mask_inv");
    assert_eq!(mask_inv.call(&mut store, 0).expect("bit_not(0)"), -1);
    assert_eq!(mask_inv.call(&mut store, 42).expect("bit_not(42)"), !42);

    let pow_fn = instance
        .get_typed_func::<(i64, i64), i64>(&store, "pow_checked")
        .expect("pow_checked");
    assert_eq!(pow_fn.call(&mut store, (2, 10)).expect("2^10"), 1024);
    assert_eq!(pow_fn.call(&mut store, (0, 0)).expect("0^0"), 1);
    assert_eq!(pow_fn.call(&mut store, (2, 62)).expect("2^62"), 1i64 << 62);
    assert_eq!(
        pow_fn.call(&mut store, (-2, 63)).expect("(-2)^63"),
        i64::MIN
    );
    assert!(pow_fn.call(&mut store, (2, 63)).is_err());
    assert!(pow_fn.call(&mut store, (3, -1)).is_err());
}

#[test]
fn wasm_executes_if_expr_short_circuit_and_clamp() {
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
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let safe_div = instance
        .get_typed_func::<(i64, i64), i64>(&store, "safe_div_or")
        .expect("safe_div_or");
    assert_eq!(safe_div.call(&mut store, (42, 0)).expect("div0"), -1);
    assert_eq!(safe_div.call(&mut store, (42, 6)).expect("div6"), 7);

    let clamp_i = instance
        .get_typed_func::<(i64, i64, i64), i64>(&store, "clamp_i64_demo")
        .expect("clamp_i64_demo");
    assert_eq!(clamp_i.call(&mut store, (150, 0, 100)).expect("hi"), 100);
    assert_eq!(clamp_i.call(&mut store, (-5, 0, 100)).expect("lo"), 0);
    assert_eq!(clamp_i.call(&mut store, (50, 0, 100)).expect("mid"), 50);
    assert!(clamp_i.call(&mut store, (50, 100, 0)).is_err());

    let clf = instance
        .get_typed_func::<f64, f64>(&store, "classify_f64")
        .expect("classify_f64");
    assert_eq!(clf.call(&mut store, -0.5).expect("-0.5"), 1.0);
    assert_eq!(clf.call(&mut store, -3.5).expect("-3.5"), 3.5);
    assert_eq!(clf.call(&mut store, 8.0).expect("8.0"), 10.0);
}

#[test]
fn wasm_executes_match_expr_and_hardware_bit_counts() {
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
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let bm = instance
        .get_typed_func::<i64, i64>(&store, "bit_metrics")
        .expect("bit_metrics");
    for &v in &[0i64, 1, -1, 8, 255, i64::MIN, i64::MAX, 0x0F0F_F0F0] {
        let expected = (v.count_ones() as i64) * 10000
            + (v.leading_zeros() as i64) * 100
            + (v.trailing_zeros() as i64);
        assert_eq!(bm.call(&mut store, v).expect("call"), expected);
    }

    let bmatch = instance
        .get_typed_func::<(i32, i64), i64>(&store, "bool_match_score")
        .expect("bool_match_score");
    assert_eq!(bmatch.call(&mut store, (1, 10)).expect("true"), 30);
    assert_eq!(bmatch.call(&mut store, (0, 10)).expect("false"), 17);
}

#[test]
fn wasm_executes_i64_match_and_bit_rotations() {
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

fn rot_left_val(x: i64, n: i64) -> i64 {
    return rotate_left(x, n);
}

fn rot_right_val(x: i64, n: i64) -> i64 {
    return rotate_right(x, n);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let hb = instance
        .get_typed_func::<i64, i64>(&store, "http_bucket")
        .expect("http_bucket");
    assert_eq!(hb.call(&mut store, -1).expect("-1"), 999);
    assert_eq!(hb.call(&mut store, 200).expect("200"), 1);
    assert_eq!(hb.call(&mut store, 404).expect("404"), 2);
    assert_eq!(hb.call(&mut store, 500).expect("500"), 3);
    assert_eq!(hb.call(&mut store, 301).expect("301"), 0);

    let sd = instance
        .get_typed_func::<i64, i64>(&store, "stmt_dispatch")
        .expect("stmt_dispatch");
    assert_eq!(sd.call(&mut store, 0).expect("0"), 10);
    assert_eq!(sd.call(&mut store, -5).expect("-5"), 50);
    assert_eq!(sd.call(&mut store, 7).expect("7"), 14);

    let rl = instance
        .get_typed_func::<(i64, i64), i64>(&store, "rot_left_val")
        .expect("rot_left_val");
    let rr = instance
        .get_typed_func::<(i64, i64), i64>(&store, "rot_right_val")
        .expect("rot_right_val");
    for &v in &[0i64, 1, -1, i64::MIN, i64::MAX, 0x0123_4567_89AB_CDEF] {
        for &n in &[0i64, 1, 7, 13, 32, 63] {
            let l = rl.call(&mut store, (v, n)).expect("rotl");
            assert_eq!(l, (v as u64).rotate_left(n as u32) as i64);
            assert_eq!(rr.call(&mut store, (l, n)).expect("rotr"), v);
        }
    }
    assert!(rl.call(&mut store, (1, -1)).is_err());
    assert!(rr.call(&mut store, (1, 64)).is_err());
}

#[test]
fn wasm_executes_match_ranges_or_patterns_and_saturating_math() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let hc = instance
        .get_typed_func::<i64, i64>(&store, "http_class")
        .expect("http_class");
    assert_eq!(hc.call(&mut store, -5).expect("-5"), -1);
    assert_eq!(hc.call(&mut store, 204).expect("204"), 2);
    assert_eq!(hc.call(&mut store, 304).expect("304"), 2);
    assert_eq!(hc.call(&mut store, 403).expect("403"), 4);
    assert_eq!(hc.call(&mut store, 503).expect("503"), 5);
    assert_eq!(hc.call(&mut store, 302).expect("302"), 0);

    let sa = instance
        .get_typed_func::<(i64, i64), i64>(&store, "sat_add")
        .expect("sat_add");
    let ss = instance
        .get_typed_func::<(i64, i64), i64>(&store, "sat_sub")
        .expect("sat_sub");
    let sm = instance
        .get_typed_func::<(i64, i64), i64>(&store, "sat_mul")
        .expect("sat_mul");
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
            assert_eq!(
                sa.call(&mut store, (a, b)).expect("add"),
                a.saturating_add(b),
                "add({a},{b})"
            );
            assert_eq!(
                ss.call(&mut store, (a, b)).expect("sub"),
                a.saturating_sub(b),
                "sub({a},{b})"
            );
            assert_eq!(
                sm.call(&mut store, (a, b)).expect("mul"),
                a.saturating_mul(b),
                "mul({a},{b})"
            );
        }
    }
}

#[test]
fn wasm_executes_match_guards_and_wrapping_math() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let gr = instance
        .get_typed_func::<(i64, i64), i64>(&store, "guarded_route")
        .expect("guarded_route");
    assert_eq!(gr.call(&mut store, (0, 1)).expect("0,1"), 32);
    assert_eq!(gr.call(&mut store, (5, 0)).expect("5,0"), 11);
    assert_eq!(gr.call(&mut store, (60, 1)).expect("60,1"), 25);
    assert_eq!(gr.call(&mut store, (61, 0)).expect("61,0"), 1);

    let wa = instance
        .get_typed_func::<(i64, i64), i64>(&store, "wrap_add")
        .expect("wrap_add");
    let ws = instance
        .get_typed_func::<(i64, i64), i64>(&store, "wrap_sub")
        .expect("wrap_sub");
    let wm = instance
        .get_typed_func::<(i64, i64), i64>(&store, "wrap_mul")
        .expect("wrap_mul");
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
            assert_eq!(wa.call(&mut store, (a, b)).expect("wa"), a.wrapping_add(b));
            assert_eq!(ws.call(&mut store, (a, b)).expect("ws"), a.wrapping_sub(b));
            assert_eq!(wm.call(&mut store, (a, b)).expect("wm"), a.wrapping_mul(b));
        }
    }
}

#[test]
fn wasm_executes_f64_copysign_nan_and_finite() {
    let src = r#"
fn signed_mag(mag: f64, sign: f64) -> f64 {
    return copysign_f64(mag, sign);
}

fn classify_f64(x: f64) -> i64 {
    if is_nan_f64(x) {
        return -1;
    }
    if is_finite_f64(x) {
        return 1;
    }
    return 0;
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm module");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let sm = instance
        .get_typed_func::<(f64, f64), f64>(&store, "signed_mag")
        .expect("signed_mag");
    assert_eq!(
        sm.call(&mut store, (3.5, -1.0)).expect("neg").to_bits(),
        (-3.5f64).to_bits()
    );
    assert_eq!(
        sm.call(&mut store, (-3.5, 2.0)).expect("pos").to_bits(),
        (3.5f64).to_bits()
    );
    assert_eq!(
        sm.call(&mut store, (0.0, -0.0)).expect("nz").to_bits(),
        (-0.0f64).to_bits()
    );

    let clf = instance
        .get_typed_func::<f64, i64>(&store, "classify_f64")
        .expect("classify_f64");
    assert_eq!(clf.call(&mut store, 42.25).expect("fin"), 1);
    assert_eq!(clf.call(&mut store, -0.0).expect("nz"), 1);
    assert_eq!(clf.call(&mut store, f64::INFINITY).expect("inf"), 0);
    assert_eq!(clf.call(&mut store, f64::NEG_INFINITY).expect("ninf"), 0);
    assert_eq!(clf.call(&mut store, f64::NAN).expect("nan"), -1);
}

#[test]
fn wasm_executes_module_consts_and_radix_literals() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");
    let f = instance
        .get_typed_func::<i64, i64>(&store, "mask_and_scale")
        .expect("mask_and_scale");
    assert_eq!(f.call(&mut store, 0xAB05).expect("low"), 5 + 36);
    assert_eq!(f.call(&mut store, 0xAB20).expect("hi"), 0x20 + 0o755 + 1255);
}

#[test]
fn wasm_executes_signum_midpoint_and_euclid_ops() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fs = instance
        .get_typed_func::<i64, i64>(&store, "test_signum")
        .expect("signum");
    assert_eq!(fs.call(&mut store, -99).expect("neg"), -1);
    assert_eq!(fs.call(&mut store, 0).expect("zero"), 0);
    assert_eq!(fs.call(&mut store, 42).expect("pos"), 1);

    let fm = instance
        .get_typed_func::<(i64, i64), i64>(&store, "test_mid")
        .expect("mid");
    assert_eq!(
        fm.call(&mut store, (i64::MAX, i64::MAX)).expect("mm"),
        i64::MAX
    );
    assert_eq!(
        fm.call(&mut store, (i64::MIN, i64::MIN)).expect("nn"),
        i64::MIN
    );
    assert_eq!(fm.call(&mut store, (i64::MAX, i64::MIN)).expect("mn"), -1);
    assert_eq!(fm.call(&mut store, (-5, -6)).expect("neg"), -6);

    let fd = instance
        .get_typed_func::<(i64, i64), i64>(&store, "test_div_e")
        .expect("div_e");
    let fr = instance
        .get_typed_func::<(i64, i64), i64>(&store, "test_rem_e")
        .expect("rem_e");
    assert_eq!(fd.call(&mut store, (-7, 3)).expect("d1"), -3);
    assert_eq!(fr.call(&mut store, (-7, 3)).expect("r1"), 2);
    assert_eq!(fd.call(&mut store, (-7, -3)).expect("d2"), 3);
    assert_eq!(fr.call(&mut store, (-7, -3)).expect("r2"), 2);
    assert_eq!(fr.call(&mut store, (-1, i64::MIN)).expect("r3"), i64::MAX);
    assert!(fd.call(&mut store, (7, 0)).is_err());
    assert!(fd.call(&mut store, (i64::MIN, -1)).is_err());
    assert!(fr.call(&mut store, (i64::MIN, -1)).is_err());
}

#[test]
fn wasm_executes_assert_assert_eq_and_type_aliases() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");
    let f = instance
        .get_typed_func::<i64, i64>(&store, "checked_step")
        .expect("checked_step");
    assert_eq!(f.call(&mut store, 0).expect("zero"), 0);
    assert_eq!(f.call(&mut store, 42).expect("42"), 84);
    assert!(f.call(&mut store, -1).is_err());
    assert!(f.call(&mut store, 101).is_err());
}

#[test]
fn wasm_executes_divmod_assign_and_pow2_ilog2_ops() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fr = instance
        .get_typed_func::<i64, i64>(&store, "reduce_divmod")
        .expect("reduce_divmod");
    assert_eq!(fr.call(&mut store, 100).expect("100"), 3);
    assert_eq!(fr.call(&mut store, 37).expect("37"), 2);

    let fp = instance
        .get_typed_func::<i64, i64>(&store, "check_pow2_score")
        .expect("check_pow2_score");
    assert_eq!(fp.call(&mut store, 1).expect("1"), 0);
    assert_eq!(fp.call(&mut store, 16).expect("16"), 4);
    assert_eq!(fp.call(&mut store, 1i64 << 62).expect("2^62"), 62);
    assert_eq!(fp.call(&mut store, 0).expect("0"), 1);
    assert_eq!(fp.call(&mut store, -5).expect("-5"), 1);
    assert_eq!(fp.call(&mut store, 17).expect("17"), 32);

    let fl = instance
        .get_typed_func::<i64, i64>(&store, "test_ilog2")
        .expect("test_ilog2");
    assert_eq!(fl.call(&mut store, i64::MAX).expect("max"), 62);
    assert!(fl.call(&mut store, 0).is_err());
    assert!(fl.call(&mut store, -8).is_err());

    let fn2 = instance
        .get_typed_func::<i64, i64>(&store, "test_next_p2")
        .expect("test_next_p2");
    assert_eq!(fn2.call(&mut store, i64::MIN).expect("min"), 1);
    assert_eq!(
        fn2.call(&mut store, 1i64 << 62).expect("max_p2"),
        1i64 << 62
    );
    assert!(fn2.call(&mut store, (1i64 << 62) + 1).is_err());
}

#[test]
fn wasm_executes_abs_diff_swap_bytes_and_reverse_bits() {
    let src = r#"
fn dist(a: i64, b: i64) -> i64 {
    return abs_diff(a, b);
}

fn bswap_val(x: i64) -> i64 {
    return swap_bytes(x);
}

fn bitrev_val(x: i64) -> i64 {
    return reverse_bits(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fd = instance
        .get_typed_func::<(i64, i64), i64>(&store, "dist")
        .expect("dist");
    assert_eq!(fd.call(&mut store, (10, 3)).expect("d1"), 7);
    assert_eq!(fd.call(&mut store, (3, 10)).expect("d2"), 7);
    assert_eq!(fd.call(&mut store, (-5, 5)).expect("d3"), 10);
    assert_eq!(fd.call(&mut store, (i64::MIN, i64::MIN)).expect("d4"), 0);
    assert_eq!(fd.call(&mut store, (-1, i64::MIN)).expect("d5"), i64::MAX);
    assert!(fd.call(&mut store, (0, i64::MIN)).is_err());
    assert!(fd.call(&mut store, (i64::MAX, -1)).is_err());

    let fs = instance
        .get_typed_func::<i64, i64>(&store, "bswap_val")
        .expect("bswap");
    assert_eq!(
        fs.call(&mut store, 0x0102_0304_0506_0708).expect("s1"),
        0x0807_0605_0403_0201
    );
    assert_eq!(fs.call(&mut store, 0).expect("s0"), 0);

    let fr = instance
        .get_typed_func::<i64, i64>(&store, "bitrev_val")
        .expect("bitrev");
    assert_eq!(fr.call(&mut store, 1).expect("r1"), i64::MIN);
    assert_eq!(fr.call(&mut store, i64::MIN).expect("rmin"), 1);
    assert_eq!(
        fr.call(&mut store, 0x0123_4567_89AB_CDEF_u64 as i64)
            .expect("rhex"),
        (0x0123_4567_89AB_CDEF_u64 as i64).reverse_bits()
    );
}

#[test]
fn wasm_executes_isqrt_saturating_abs_and_saturating_neg() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fr = instance
        .get_typed_func::<i64, i64>(&store, "root")
        .expect("root");
    assert_eq!(fr.call(&mut store, 0).expect("r0"), 0);
    assert_eq!(fr.call(&mut store, 1).expect("r1"), 1);
    assert_eq!(fr.call(&mut store, 2).expect("r2"), 1);
    assert_eq!(fr.call(&mut store, 8).expect("r8"), 2);
    assert_eq!(fr.call(&mut store, 9).expect("r9"), 3);
    assert_eq!(fr.call(&mut store, 10_000).expect("r100"), 100);
    assert_eq!(fr.call(&mut store, i64::MAX).expect("rmax"), 3_037_000_499);
    assert!(fr.call(&mut store, -1).is_err());
    assert!(fr.call(&mut store, i64::MIN).is_err());

    let fa = instance
        .get_typed_func::<i64, i64>(&store, "sabs")
        .expect("sabs");
    assert_eq!(fa.call(&mut store, 0).expect("a0"), 0);
    assert_eq!(fa.call(&mut store, 42).expect("a42"), 42);
    assert_eq!(fa.call(&mut store, -42).expect("am42"), 42);
    assert_eq!(fa.call(&mut store, i64::MIN).expect("amin"), i64::MAX);
    assert_eq!(fa.call(&mut store, i64::MAX).expect("amax"), i64::MAX);

    let fn_neg = instance
        .get_typed_func::<i64, i64>(&store, "sneg")
        .expect("sneg");
    assert_eq!(fn_neg.call(&mut store, 0).expect("n0"), 0);
    assert_eq!(fn_neg.call(&mut store, 42).expect("n42"), -42);
    assert_eq!(fn_neg.call(&mut store, -42).expect("nm42"), 42);
    assert_eq!(fn_neg.call(&mut store, i64::MIN).expect("nmin"), i64::MAX);
    assert_eq!(fn_neg.call(&mut store, i64::MAX).expect("nmax"), -i64::MAX);
}

#[test]
fn wasm_executes_leading_trailing_ones_and_next_multiple_of() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fl = instance
        .get_typed_func::<i64, i64>(&store, "lones")
        .expect("lones");
    assert_eq!(fl.call(&mut store, 0).expect("l0"), 0);
    assert_eq!(fl.call(&mut store, -1).expect("lm1"), 64);
    assert_eq!(fl.call(&mut store, i64::MIN).expect("lmin"), 1);
    assert_eq!(fl.call(&mut store, i64::MAX).expect("lmax"), 0);

    let ft = instance
        .get_typed_func::<i64, i64>(&store, "tones")
        .expect("tones");
    assert_eq!(ft.call(&mut store, 0).expect("t0"), 0);
    assert_eq!(ft.call(&mut store, 7).expect("t7"), 3);
    assert_eq!(ft.call(&mut store, 0xFF).expect("tff"), 8);
    assert_eq!(ft.call(&mut store, -1).expect("tm1"), 64);

    let fa = instance
        .get_typed_func::<(i64, i64), i64>(&store, "align_up")
        .expect("align_up");
    assert_eq!(fa.call(&mut store, (0, 8)).expect("a0"), 0);
    assert_eq!(fa.call(&mut store, (1, 8)).expect("a1"), 8);
    assert_eq!(fa.call(&mut store, (8, 8)).expect("a8"), 8);
    assert_eq!(fa.call(&mut store, (13, 5)).expect("a13"), 15);
    assert_eq!(fa.call(&mut store, (i64::MAX, 1)).expect("amax1"), i64::MAX);
    assert!(fa.call(&mut store, (i64::MAX, 2)).is_err());
    assert!(fa.call(&mut store, (-1, 4)).is_err());
    assert!(fa.call(&mut store, (5, 0)).is_err());
    assert!(fa.call(&mut store, (5, -2)).is_err());
}

#[test]
fn wasm_executes_div_ceil_div_floor_and_sar() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fdc = instance
        .get_typed_func::<(i64, i64), i64>(&store, "dc")
        .expect("dc");
    assert_eq!(fdc.call(&mut store, (7, 3)).expect("dc1"), 3);
    assert_eq!(fdc.call(&mut store, (6, 3)).expect("dc2"), 2);
    assert_eq!(fdc.call(&mut store, (-7, 3)).expect("dc3"), -2);
    assert_eq!(fdc.call(&mut store, (7, -3)).expect("dc4"), -2);
    assert_eq!(fdc.call(&mut store, (-7, -3)).expect("dc5"), 3);
    assert_eq!(fdc.call(&mut store, (0, 5)).expect("dc6"), 0);
    assert_eq!(
        fdc.call(&mut store, (i64::MAX, 2)).expect("dc7"),
        1i64 << 62
    );
    assert!(fdc.call(&mut store, (5, 0)).is_err());
    assert!(fdc.call(&mut store, (i64::MIN, -1)).is_err());

    let fdf = instance
        .get_typed_func::<(i64, i64), i64>(&store, "df")
        .expect("df");
    assert_eq!(fdf.call(&mut store, (7, 3)).expect("df1"), 2);
    assert_eq!(fdf.call(&mut store, (6, 3)).expect("df2"), 2);
    assert_eq!(fdf.call(&mut store, (-7, 3)).expect("df3"), -3);
    assert_eq!(fdf.call(&mut store, (7, -3)).expect("df4"), -3);
    assert_eq!(fdf.call(&mut store, (-7, -3)).expect("df5"), 2);
    assert_eq!(
        fdf.call(&mut store, (i64::MIN, 2)).expect("df6"),
        -(1i64 << 62)
    );
    assert!(fdf.call(&mut store, (5, 0)).is_err());
    assert!(fdf.call(&mut store, (i64::MIN, -1)).is_err());

    let fs = instance
        .get_typed_func::<(i64, i64), i64>(&store, "ashr")
        .expect("ashr");
    assert_eq!(fs.call(&mut store, (16, 2)).expect("s1"), 4);
    assert_eq!(fs.call(&mut store, (-16, 2)).expect("s2"), -4);
    assert_eq!(fs.call(&mut store, (-7, 1)).expect("s3"), -4);
    assert_eq!(fs.call(&mut store, (-1, 63)).expect("s4"), -1);
    assert_eq!(fs.call(&mut store, (i64::MIN, 63)).expect("s5"), -1);
    assert!(fs.call(&mut store, (10, -1)).is_err());
    assert!(fs.call(&mut store, (10, 64)).is_err());
}

#[test]
fn wasm_executes_bit_get_bit_set_and_bit_clear() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fbg = instance
        .get_typed_func::<(i64, i64), i64>(&store, "bg")
        .expect("bg");
    assert_eq!(fbg.call(&mut store, (0b1010, 0)).expect("g0"), 0);
    assert_eq!(fbg.call(&mut store, (0b1010, 1)).expect("g1"), 1);
    assert_eq!(fbg.call(&mut store, (i64::MIN, 63)).expect("g63"), 1);
    assert_eq!(fbg.call(&mut store, (i64::MAX, 63)).expect("gmax"), 0);
    assert!(fbg.call(&mut store, (1, -1)).is_err());
    assert!(fbg.call(&mut store, (1, 64)).is_err());

    let fbs = instance
        .get_typed_func::<(i64, i64), i64>(&store, "bs")
        .expect("bs");
    assert_eq!(fbs.call(&mut store, (0, 0)).expect("s0"), 1);
    assert_eq!(fbs.call(&mut store, (0b1000, 1)).expect("s1"), 0b1010);
    assert_eq!(fbs.call(&mut store, (0, 63)).expect("s63"), i64::MIN);
    assert!(fbs.call(&mut store, (0, 64)).is_err());

    let fbc = instance
        .get_typed_func::<(i64, i64), i64>(&store, "bc")
        .expect("bc");
    assert_eq!(fbc.call(&mut store, (0b1010, 1)).expect("c1"), 0b1000);
    assert_eq!(fbc.call(&mut store, (i64::MIN, 63)).expect("c63"), 0);
    assert_eq!(fbc.call(&mut store, (-1, 63)).expect("cm1"), i64::MAX);
    assert!(fbc.call(&mut store, (0, -1)).is_err());
}

#[test]
fn wasm_executes_bit_toggle_mask_extract_and_saturating_pow() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fbt = instance
        .get_typed_func::<(i64, i64), i64>(&store, "bt")
        .expect("bt");
    assert_eq!(fbt.call(&mut store, (0b1010, 0)).expect("t0"), 0b1011);
    assert_eq!(fbt.call(&mut store, (0b1010, 1)).expect("t1"), 0b1000);
    assert_eq!(fbt.call(&mut store, (0, 63)).expect("t63"), i64::MIN);
    assert_eq!(fbt.call(&mut store, (i64::MIN, 63)).expect("tmin"), 0);
    assert!(fbt.call(&mut store, (1, -1)).is_err());
    assert!(fbt.call(&mut store, (1, 64)).is_err());

    let fbm = instance
        .get_typed_func::<i64, i64>(&store, "bm")
        .expect("bm");
    assert_eq!(fbm.call(&mut store, 0).expect("m0"), 0);
    assert_eq!(fbm.call(&mut store, 1).expect("m1"), 1);
    assert_eq!(fbm.call(&mut store, 8).expect("m8"), 255);
    assert_eq!(fbm.call(&mut store, 63).expect("m63"), i64::MAX);
    assert_eq!(fbm.call(&mut store, 64).expect("m64"), -1);
    assert!(fbm.call(&mut store, -1).is_err());
    assert!(fbm.call(&mut store, 65).is_err());

    let fbe = instance
        .get_typed_func::<(i64, i64, i64), i64>(&store, "be")
        .expect("be");
    assert_eq!(fbe.call(&mut store, (0xABCD, 4, 8)).expect("e1"), 0xBC);
    assert_eq!(fbe.call(&mut store, (0xABCD, 0, 0)).expect("e0"), 0);
    assert_eq!(fbe.call(&mut store, (0xABCD, 64, 0)).expect("e64_0"), 0);
    assert_eq!(fbe.call(&mut store, (-1, 0, 64)).expect("eall"), -1);
    assert_eq!(fbe.call(&mut store, (-1, 0, 63)).expect("e63"), i64::MAX);
    assert_eq!(fbe.call(&mut store, (i64::MIN, 63, 1)).expect("esgn"), 1);
    assert!(fbe.call(&mut store, (1, -1, 1)).is_err());
    assert!(fbe.call(&mut store, (1, 0, -1)).is_err());
    assert!(fbe.call(&mut store, (1, 60, 5)).is_err());

    let fsp = instance
        .get_typed_func::<(i64, i64), i64>(&store, "sp")
        .expect("sp");
    assert_eq!(fsp.call(&mut store, (0, 0)).expect("p00"), 1);
    assert_eq!(fsp.call(&mut store, (0, 10)).expect("p010"), 0);
    assert_eq!(fsp.call(&mut store, (2, 10)).expect("p210"), 1024);
    assert_eq!(fsp.call(&mut store, (2, 63)).expect("p263"), i64::MAX);
    assert_eq!(fsp.call(&mut store, (-2, 63)).expect("pm263"), i64::MIN);
    assert_eq!(fsp.call(&mut store, (-2, 64)).expect("pm264"), i64::MAX);
    assert_eq!(fsp.call(&mut store, (-2, 65)).expect("pm265"), i64::MIN);
    assert_eq!(fsp.call(&mut store, (1, i64::MAX)).expect("p1m"), 1);
    assert_eq!(fsp.call(&mut store, (-1, i64::MAX)).expect("pm1m"), -1);
    assert_eq!(
        fsp.call(&mut store, (i64::MIN, 2)).expect("pmin2"),
        i64::MAX
    );
    assert_eq!(
        fsp.call(&mut store, (i64::MIN, 3)).expect("pmin3"),
        i64::MIN
    );
    assert!(fsp.call(&mut store, (2, -1)).is_err());
}

#[test]
fn wasm_executes_bitwise_compound_assign_bit_replace_and_wrapping_pow() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fmix = instance
        .get_typed_func::<(i64, i64), i64>(&store, "mix")
        .expect("mix");
    assert_eq!(
        fmix.call(&mut store, (0x12, 0x04)).expect("m"),
        (((0x16 & 255) ^ 15) << 2) >> 1
    );

    let fbr = instance
        .get_typed_func::<(i64, i64, i64, i64), i64>(&store, "br")
        .expect("br");
    assert_eq!(
        fbr.call(&mut store, (0xABCD, 4, 8, 0x55)).expect("r1"),
        0xA55D
    );
    assert_eq!(
        fbr.call(&mut store, (0xABCD, 4, 8, 0xFF55)).expect("r2"),
        0xA55D
    );
    assert_eq!(fbr.call(&mut store, (0, 63, 1, 1)).expect("r3"), i64::MIN);
    assert_eq!(fbr.call(&mut store, (-1, 63, 1, 0)).expect("r4"), i64::MAX);
    assert_eq!(fbr.call(&mut store, (42, 64, 0, 999)).expect("r5"), 42);
    assert_eq!(fbr.call(&mut store, (42, 0, 64, -7)).expect("r6"), -7);
    assert!(fbr.call(&mut store, (1, -1, 1, 0)).is_err());
    assert!(fbr.call(&mut store, (1, 0, -1, 0)).is_err());
    assert!(fbr.call(&mut store, (1, 60, 5, 0)).is_err());

    let fwp = instance
        .get_typed_func::<(i64, i64), i64>(&store, "wp")
        .expect("wp");
    assert_eq!(fwp.call(&mut store, (0, 0)).expect("w0"), 1);
    assert_eq!(fwp.call(&mut store, (2, 10)).expect("w10"), 1024);
    assert_eq!(fwp.call(&mut store, (2, 63)).expect("w63"), i64::MIN);
    assert_eq!(fwp.call(&mut store, (2, 64)).expect("w64"), 0);
    assert_eq!(
        fwp.call(&mut store, (3, 40)).expect("w3_40"),
        3i64.wrapping_pow(40)
    );
    assert_eq!(fwp.call(&mut store, (-1, i64::MAX)).expect("wm1"), -1);
    assert!(fwp.call(&mut store, (2, -1)).is_err());
}

#[test]
fn wasm_executes_sign_extend_zero_extend_and_gcd_i64() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fsx = instance
        .get_typed_func::<(i64, i64), i64>(&store, "sx")
        .expect("sx");
    assert_eq!(fsx.call(&mut store, (0x7F, 8)).expect("s1"), 127);
    assert_eq!(fsx.call(&mut store, (0x80, 8)).expect("s2"), -128);
    assert_eq!(fsx.call(&mut store, (0xFF, 8)).expect("s3"), -1);
    assert_eq!(fsx.call(&mut store, (1, 1)).expect("s4"), -1);
    assert_eq!(fsx.call(&mut store, (2, 1)).expect("s5"), 0);
    assert_eq!(fsx.call(&mut store, (i64::MIN, 64)).expect("s6"), i64::MIN);
    assert!(fsx.call(&mut store, (42, 0)).is_err());
    assert!(fsx.call(&mut store, (42, 65)).is_err());

    let fzx = instance
        .get_typed_func::<(i64, i64), i64>(&store, "zx")
        .expect("zx");
    assert_eq!(fzx.call(&mut store, (-1, 8)).expect("z1"), 255);
    assert_eq!(fzx.call(&mut store, (-1, 1)).expect("z2"), 1);
    assert_eq!(fzx.call(&mut store, (-1, 63)).expect("z3"), i64::MAX);
    assert_eq!(fzx.call(&mut store, (-1, 64)).expect("z4"), -1);
    assert_eq!(fzx.call(&mut store, (i64::MIN, 63)).expect("z5"), 0);
    assert!(fzx.call(&mut store, (42, 0)).is_err());
    assert!(fzx.call(&mut store, (42, 65)).is_err());

    let fg = instance
        .get_typed_func::<(i64, i64), i64>(&store, "g")
        .expect("g");
    assert_eq!(fg.call(&mut store, (48, 18)).expect("g1"), 6);
    assert_eq!(fg.call(&mut store, (-48, 18)).expect("g2"), 6);
    assert_eq!(fg.call(&mut store, (0, 0)).expect("g3"), 0);
    assert_eq!(fg.call(&mut store, (0, -15)).expect("g4"), 15);
    assert_eq!(fg.call(&mut store, (15, 0)).expect("g5"), 15);
    assert_eq!(fg.call(&mut store, (i64::MIN, 2)).expect("g6"), 2);
    assert_eq!(fg.call(&mut store, (i64::MIN, 1)).expect("g7"), 1);
    assert_eq!(
        fg.call(&mut store, (i64::MIN, i64::MIN / 2)).expect("g8"),
        1i64 << 62
    );
    assert!(fg.call(&mut store, (i64::MIN, 0)).is_err());
    assert!(fg.call(&mut store, (0, i64::MIN)).is_err());
    assert!(fg.call(&mut store, (i64::MIN, i64::MIN)).is_err());
}

#[test]
fn wasm_executes_lcm_is_multiple_of_and_ilog10() {
    let src = r#"
fn l(a: i64, b: i64) -> i64 {
    return lcm_i64(a, b);
}

fn m(a: i64, b: i64) -> bool {
    return is_multiple_of(a, b);
}

fn d(x: i64) -> i64 {
    return ilog10(x);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fl = instance
        .get_typed_func::<(i64, i64), i64>(&store, "l")
        .expect("l");
    assert_eq!(fl.call(&mut store, (4, 6)).expect("l1"), 12);
    assert_eq!(fl.call(&mut store, (-4, 6)).expect("l2"), 12);
    assert_eq!(fl.call(&mut store, (4, -6)).expect("l3"), 12);
    assert_eq!(fl.call(&mut store, (-4, -6)).expect("l4"), 12);
    assert_eq!(fl.call(&mut store, (0, 0)).expect("l5"), 0);
    assert_eq!(fl.call(&mut store, (0, 7)).expect("l6"), 0);
    assert_eq!(fl.call(&mut store, (7, 0)).expect("l7"), 0);
    assert_eq!(fl.call(&mut store, (0, i64::MIN)).expect("l8"), 0);
    assert_eq!(fl.call(&mut store, (i64::MIN, 0)).expect("l9"), 0);
    assert_eq!(fl.call(&mut store, (i64::MAX, 1)).expect("l10"), i64::MAX);
    assert_eq!(
        fl.call(&mut store, (1i64 << 40, 1i64 << 40)).expect("l11"),
        1i64 << 40
    );
    assert!(fl.call(&mut store, (i64::MIN, 1)).is_err());
    assert!(fl.call(&mut store, (i64::MIN, 2)).is_err());
    assert!(fl.call(&mut store, (i64::MIN, i64::MIN)).is_err());
    assert!(fl.call(&mut store, (1i64 << 40, (1i64 << 40) + 1)).is_err());

    let fm = instance
        .get_typed_func::<(i64, i64), i32>(&store, "m")
        .expect("m");
    assert_eq!(fm.call(&mut store, (0, 0)).expect("m1"), 1);
    assert_eq!(fm.call(&mut store, (5, 0)).expect("m2"), 0);
    assert_eq!(fm.call(&mut store, (-5, 0)).expect("m3"), 0);
    assert_eq!(fm.call(&mut store, (i64::MIN, -1)).expect("m4"), 1);
    assert_eq!(fm.call(&mut store, (i64::MAX, -1)).expect("m5"), 1);
    assert_eq!(fm.call(&mut store, (12, 4)).expect("m6"), 1);
    assert_eq!(fm.call(&mut store, (13, 4)).expect("m7"), 0);
    assert_eq!(fm.call(&mut store, (-12, 4)).expect("m8"), 1);
    assert_eq!(fm.call(&mut store, (12, -4)).expect("m9"), 1);
    assert_eq!(fm.call(&mut store, (-12, -4)).expect("m10"), 1);
    assert_eq!(fm.call(&mut store, (i64::MIN, i64::MIN)).expect("m11"), 1);
    assert_eq!(fm.call(&mut store, (0, 7)).expect("m12"), 1);
    assert_eq!(fm.call(&mut store, (1, i64::MIN)).expect("m13"), 0);

    let fd = instance.get_typed_func::<i64, i64>(&store, "d").expect("d");
    assert_eq!(fd.call(&mut store, 1).expect("d1"), 0);
    assert_eq!(fd.call(&mut store, 9).expect("d2"), 0);
    assert_eq!(fd.call(&mut store, 10).expect("d3"), 1);
    assert_eq!(fd.call(&mut store, 99).expect("d4"), 1);
    assert_eq!(fd.call(&mut store, 100).expect("d5"), 2);
    assert_eq!(fd.call(&mut store, 999).expect("d6"), 2);
    assert_eq!(fd.call(&mut store, 1000).expect("d7"), 3);
    assert_eq!(
        fd.call(&mut store, 1_000_000_000_000_000_000).expect("d8"),
        18
    );
    assert_eq!(fd.call(&mut store, i64::MAX).expect("d9"), 18);
    assert!(fd.call(&mut store, 0).is_err());
    assert!(fd.call(&mut store, -5).is_err());
    assert!(fd.call(&mut store, i64::MIN).is_err());
}

#[test]
fn wasm_executes_ilog2_ceil_midpoint_ceil_and_bit_parity() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fc = instance.get_typed_func::<i64, i64>(&store, "c").expect("c");
    assert_eq!(fc.call(&mut store, 1).expect("c1"), 0);
    assert_eq!(fc.call(&mut store, 2).expect("c2"), 1);
    assert_eq!(fc.call(&mut store, 3).expect("c3"), 2);
    assert_eq!(fc.call(&mut store, 4).expect("c4"), 2);
    assert_eq!(fc.call(&mut store, 5).expect("c5"), 3);
    assert_eq!(fc.call(&mut store, 16).expect("c6"), 4);
    assert_eq!(fc.call(&mut store, 17).expect("c7"), 5);
    assert_eq!(fc.call(&mut store, 1i64 << 62).expect("c8"), 62);
    assert_eq!(fc.call(&mut store, (1i64 << 62) + 1).expect("c9"), 63);
    assert_eq!(fc.call(&mut store, i64::MAX).expect("c10"), 63);
    assert!(fc.call(&mut store, 0).is_err());
    assert!(fc.call(&mut store, -1).is_err());
    assert!(fc.call(&mut store, i64::MIN).is_err());

    let fmc = instance
        .get_typed_func::<(i64, i64), i64>(&store, "mc")
        .expect("mc");
    assert_eq!(fmc.call(&mut store, (0, 0)).expect("mc1"), 0);
    assert_eq!(fmc.call(&mut store, (1, 2)).expect("mc2"), 2);
    assert_eq!(fmc.call(&mut store, (2, 2)).expect("mc3"), 2);
    assert_eq!(fmc.call(&mut store, (-1, 0)).expect("mc4"), 0);
    assert_eq!(fmc.call(&mut store, (-3, -2)).expect("mc5"), -2);
    assert_eq!(fmc.call(&mut store, (-5, 2)).expect("mc6"), -1);
    assert_eq!(
        fmc.call(&mut store, (i64::MAX, i64::MAX)).expect("mc7"),
        i64::MAX
    );
    assert_eq!(
        fmc.call(&mut store, (i64::MAX, i64::MAX - 1)).expect("mc8"),
        i64::MAX
    );
    assert_eq!(
        fmc.call(&mut store, (i64::MIN, i64::MIN)).expect("mc9"),
        i64::MIN
    );
    assert_eq!(
        fmc.call(&mut store, (i64::MIN, i64::MIN + 1))
            .expect("mc10"),
        i64::MIN + 1
    );
    assert_eq!(fmc.call(&mut store, (i64::MIN, i64::MAX)).expect("mc11"), 0);

    let fbp = instance
        .get_typed_func::<i64, i64>(&store, "bp")
        .expect("bp");
    assert_eq!(fbp.call(&mut store, 0).expect("bp1"), 0);
    assert_eq!(fbp.call(&mut store, 1).expect("bp2"), 1);
    assert_eq!(fbp.call(&mut store, 3).expect("bp3"), 0);
    assert_eq!(fbp.call(&mut store, 7).expect("bp4"), 1);
    assert_eq!(fbp.call(&mut store, -1).expect("bp5"), 0);
    assert_eq!(fbp.call(&mut store, i64::MIN).expect("bp6"), 1);
    assert_eq!(fbp.call(&mut store, i64::MAX).expect("bp7"), 1);
}

#[test]
fn wasm_executes_bit_extract_signed_pow2_or_zero_and_checked_mul_add() {
    let src = r#"
fn bes(x: i64, start: i64, width: i64) -> i64 {
    return bit_extract_signed(x, start, width);
}

fn p2(x: i64) -> bool {
    return is_pow2_or_zero(x);
}

fn cma(a: i64, b: i64, c: i64) -> i64 {
    return checked_mul_add(a, b, c);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fbes = instance
        .get_typed_func::<(i64, i64, i64), i64>(&store, "bes")
        .expect("bes");
    assert_eq!(fbes.call(&mut store, (0b101100, 2, 4)).expect("bes1"), -5);
    assert_eq!(fbes.call(&mut store, (0b011100, 2, 4)).expect("bes2"), 7);
    assert_eq!(fbes.call(&mut store, (0xABCD, 4, 8)).expect("bes3"), -68);
    assert_eq!(fbes.call(&mut store, (0, 0, 1)).expect("bes4"), 0);
    assert_eq!(fbes.call(&mut store, (1, 0, 1)).expect("bes5"), -1);
    assert_eq!(fbes.call(&mut store, (-1, 0, 1)).expect("bes6"), -1);
    assert_eq!(fbes.call(&mut store, (i64::MIN, 63, 1)).expect("bes7"), -1);
    assert_eq!(fbes.call(&mut store, (i64::MAX, 63, 1)).expect("bes8"), 0);
    assert_eq!(
        fbes.call(&mut store, (0x0123_4567_89AB_CDEF, 0, 64))
            .expect("bes9"),
        0x0123_4567_89AB_CDEF
    );
    assert_eq!(
        fbes.call(&mut store, (i64::MIN, 0, 64)).expect("bes10"),
        i64::MIN
    );
    assert_eq!(fbes.call(&mut store, (-1, 0, 64)).expect("bes11"), -1);
    assert!(fbes.call(&mut store, (0, -1, 1)).is_err());
    assert!(fbes.call(&mut store, (0, 64, 1)).is_err());
    assert!(fbes.call(&mut store, (0, 0, 0)).is_err());
    assert!(fbes.call(&mut store, (0, 0, -1)).is_err());
    assert!(fbes.call(&mut store, (0, 0, 65)).is_err());
    assert!(fbes.call(&mut store, (0, 63, 2)).is_err());
    assert!(fbes.call(&mut store, (0, 32, 33)).is_err());

    let fp2 = instance
        .get_typed_func::<i64, i32>(&store, "p2")
        .expect("p2");
    assert_eq!(fp2.call(&mut store, 0).expect("p2_0"), 1);
    assert_eq!(fp2.call(&mut store, 1).expect("p2_1"), 1);
    assert_eq!(fp2.call(&mut store, 2).expect("p2_2"), 1);
    assert_eq!(fp2.call(&mut store, 3).expect("p2_3"), 0);
    assert_eq!(fp2.call(&mut store, 4).expect("p2_4"), 1);
    assert_eq!(fp2.call(&mut store, 1i64 << 62).expect("p2_62"), 1);
    assert_eq!(fp2.call(&mut store, (1i64 << 62) + 1).expect("p2_62p"), 0);
    assert_eq!(fp2.call(&mut store, i64::MAX).expect("p2_max"), 0);
    assert_eq!(fp2.call(&mut store, -1).expect("p2_m1"), 0);
    assert_eq!(fp2.call(&mut store, -2).expect("p2_m2"), 0);
    assert_eq!(fp2.call(&mut store, i64::MIN).expect("p2_min"), 0);

    let fcma = instance
        .get_typed_func::<(i64, i64, i64), i64>(&store, "cma")
        .expect("cma");
    assert_eq!(fcma.call(&mut store, (3, 4, 5)).expect("cma1"), 17);
    assert_eq!(fcma.call(&mut store, (-3, 4, 5)).expect("cma2"), -7);
    assert_eq!(fcma.call(&mut store, (-3, -4, -5)).expect("cma3"), 7);
    assert_eq!(
        fcma.call(&mut store, (0, i64::MAX, i64::MIN))
            .expect("cma4"),
        i64::MIN
    );
    assert_eq!(
        fcma.call(&mut store, (i64::MAX, 1, 0)).expect("cma5"),
        i64::MAX
    );
    assert_eq!(
        fcma.call(&mut store, (i64::MIN, 1, i64::MAX))
            .expect("cma6"),
        -1
    );
    assert_eq!(
        fcma.call(&mut store, (-(1i64 << 32), 1i64 << 31, 0))
            .expect("cma7"),
        i64::MIN
    );
    assert!(fcma.call(&mut store, (i64::MAX, 2, 0)).is_err());
    assert!(fcma.call(&mut store, (i64::MIN, -1, 0)).is_err());
    assert!(fcma.call(&mut store, (1i64 << 32, 1i64 << 31, 0)).is_err());
    assert!(fcma.call(&mut store, (i64::MAX, 1, 1)).is_err());
    assert!(fcma.call(&mut store, (i64::MIN, 1, -1)).is_err());
    assert!(fcma
        .call(&mut store, (-(1i64 << 32), 1i64 << 31, -1))
        .is_err());
    assert!(fcma.call(&mut store, (i64::MAX, 2, -i64::MAX)).is_err());
}

#[test]
fn wasm_executes_align_up_down_and_is_aligned_pow2() {
    let src = r#"
fn aup(x: i64, align: i64) -> i64 {
    return align_up_pow2(x, align);
}

fn adn(x: i64, align: i64) -> i64 {
    return align_down_pow2(x, align);
}

fn ia(x: i64, align: i64) -> bool {
    return is_aligned_pow2(x, align);
}
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let faup = instance
        .get_typed_func::<(i64, i64), i64>(&store, "aup")
        .expect("aup");
    assert_eq!(faup.call(&mut store, (0, 1)).expect("aup1"), 0);
    assert_eq!(faup.call(&mut store, (1, 1)).expect("aup2"), 1);
    assert_eq!(faup.call(&mut store, (8, 1)).expect("aup3"), 8);
    assert_eq!(faup.call(&mut store, (9, 1)).expect("aup4"), 9);
    assert_eq!(faup.call(&mut store, (0, 8)).expect("aup5"), 0);
    assert_eq!(faup.call(&mut store, (1, 8)).expect("aup6"), 8);
    assert_eq!(faup.call(&mut store, (8, 8)).expect("aup7"), 8);
    assert_eq!(faup.call(&mut store, (9, 8)).expect("aup8"), 16);
    assert_eq!(faup.call(&mut store, (0, 4096)).expect("aup9"), 0);
    assert_eq!(faup.call(&mut store, (1, 4096)).expect("aup10"), 4096);
    assert_eq!(faup.call(&mut store, (8, 4096)).expect("aup11"), 4096);
    assert_eq!(faup.call(&mut store, (9, 4096)).expect("aup12"), 4096);
    assert_eq!(faup.call(&mut store, (4096, 4096)).expect("aup13"), 4096);
    assert_eq!(faup.call(&mut store, (4097, 4096)).expect("aup14"), 8192);
    assert_eq!(
        faup.call(&mut store, (i64::MAX - 7, 8)).expect("aup15"),
        i64::MAX - 7
    );
    assert!(faup.call(&mut store, (0, 6)).is_err());
    assert!(faup.call(&mut store, (8, 0)).is_err());
    assert!(faup.call(&mut store, (8, -8)).is_err());
    assert!(faup.call(&mut store, (8, i64::MIN)).is_err());
    assert!(faup.call(&mut store, (-1, 8)).is_err());
    assert!(faup.call(&mut store, (i64::MAX, 8)).is_err());
    assert!(faup.call(&mut store, (i64::MAX - 6, 8)).is_err());

    let fadn = instance
        .get_typed_func::<(i64, i64), i64>(&store, "adn")
        .expect("adn");
    assert_eq!(fadn.call(&mut store, (0, 1)).expect("adn1"), 0);
    assert_eq!(fadn.call(&mut store, (1, 1)).expect("adn2"), 1);
    assert_eq!(fadn.call(&mut store, (8, 1)).expect("adn3"), 8);
    assert_eq!(fadn.call(&mut store, (9, 1)).expect("adn4"), 9);
    assert_eq!(fadn.call(&mut store, (0, 8)).expect("adn5"), 0);
    assert_eq!(fadn.call(&mut store, (1, 8)).expect("adn6"), 0);
    assert_eq!(fadn.call(&mut store, (8, 8)).expect("adn7"), 8);
    assert_eq!(fadn.call(&mut store, (9, 8)).expect("adn8"), 8);
    assert_eq!(fadn.call(&mut store, (0, 4096)).expect("adn9"), 0);
    assert_eq!(fadn.call(&mut store, (1, 4096)).expect("adn10"), 0);
    assert_eq!(fadn.call(&mut store, (8, 4096)).expect("adn11"), 0);
    assert_eq!(fadn.call(&mut store, (9, 4096)).expect("adn12"), 0);
    assert_eq!(fadn.call(&mut store, (4096, 4096)).expect("adn13"), 4096);
    assert_eq!(fadn.call(&mut store, (4097, 4096)).expect("adn14"), 4096);
    assert_eq!(
        fadn.call(&mut store, (i64::MAX, 8)).expect("adn15"),
        i64::MAX - 7
    );
    assert!(fadn.call(&mut store, (0, 6)).is_err());
    assert!(fadn.call(&mut store, (8, 0)).is_err());
    assert!(fadn.call(&mut store, (8, -8)).is_err());
    assert!(fadn.call(&mut store, (8, i64::MIN)).is_err());
    assert!(fadn.call(&mut store, (-1, 8)).is_err());

    let fia = instance
        .get_typed_func::<(i64, i64), i32>(&store, "ia")
        .expect("ia");
    assert_eq!(fia.call(&mut store, (0, 1)).expect("ia1"), 1);
    assert_eq!(fia.call(&mut store, (1, 1)).expect("ia2"), 1);
    assert_eq!(fia.call(&mut store, (-1, 1)).expect("ia3"), 1);
    assert_eq!(fia.call(&mut store, (0, 8)).expect("ia4"), 1);
    assert_eq!(fia.call(&mut store, (1, 8)).expect("ia5"), 0);
    assert_eq!(fia.call(&mut store, (8, 8)).expect("ia6"), 1);
    assert_eq!(fia.call(&mut store, (9, 8)).expect("ia7"), 0);
    assert_eq!(fia.call(&mut store, (-8, 8)).expect("ia8"), 1);
    assert_eq!(fia.call(&mut store, (-9, 8)).expect("ia9"), 0);
    assert_eq!(fia.call(&mut store, (0, 4096)).expect("ia10"), 1);
    assert_eq!(fia.call(&mut store, (1, 4096)).expect("ia11"), 0);
    assert_eq!(fia.call(&mut store, (8, 4096)).expect("ia12"), 0);
    assert_eq!(fia.call(&mut store, (9, 4096)).expect("ia13"), 0);
    assert_eq!(fia.call(&mut store, (4096, 4096)).expect("ia14"), 1);
    assert_eq!(fia.call(&mut store, (-4096, 4096)).expect("ia15"), 1);
    assert_eq!(fia.call(&mut store, (i64::MIN, 4096)).expect("ia16"), 1);
    assert!(fia.call(&mut store, (0, 6)).is_err());
    assert!(fia.call(&mut store, (8, 0)).is_err());
    assert!(fia.call(&mut store, (8, -8)).is_err());
    assert!(fia.call(&mut store, (8, i64::MIN)).is_err());
}

#[test]
fn wasm_executes_bmi1_lsb_ops() {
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fbcl = instance
        .get_typed_func::<i64, i64>(&store, "bcl")
        .expect("bcl");
    assert_eq!(fbcl.call(&mut store, 0).expect("bcl0"), 0);
    assert_eq!(fbcl.call(&mut store, 1).expect("bcl1"), 0);
    assert_eq!(fbcl.call(&mut store, 12).expect("bcl12"), 8);
    assert_eq!(fbcl.call(&mut store, 8).expect("bcl8"), 0);
    assert_eq!(fbcl.call(&mut store, -1).expect("bclm1"), -2);
    assert_eq!(fbcl.call(&mut store, i64::MIN).expect("bclmin"), 0);
    assert_eq!(
        fbcl.call(&mut store, i64::MAX).expect("bclmax"),
        i64::MAX - 1
    );

    let fbis = instance
        .get_typed_func::<i64, i64>(&store, "bis")
        .expect("bis");
    assert_eq!(fbis.call(&mut store, 0).expect("bis0"), 0);
    assert_eq!(fbis.call(&mut store, 1).expect("bis1"), 1);
    assert_eq!(fbis.call(&mut store, 12).expect("bis12"), 4);
    assert_eq!(fbis.call(&mut store, 8).expect("bis8"), 8);
    assert_eq!(fbis.call(&mut store, -1).expect("bism1"), 1);
    assert_eq!(fbis.call(&mut store, i64::MIN).expect("bismin"), i64::MIN);
    assert_eq!(fbis.call(&mut store, i64::MAX).expect("bismax"), 1);

    let fbtm = instance
        .get_typed_func::<i64, i64>(&store, "btm")
        .expect("btm");
    assert_eq!(fbtm.call(&mut store, 0).expect("btm0"), -1);
    assert_eq!(fbtm.call(&mut store, 1).expect("btm1"), 1);
    assert_eq!(fbtm.call(&mut store, 12).expect("btm12"), 7);
    assert_eq!(fbtm.call(&mut store, 8).expect("btm8"), 15);
    assert_eq!(fbtm.call(&mut store, -1).expect("btmm1"), 1);
    assert_eq!(fbtm.call(&mut store, i64::MIN).expect("btmmin"), -1);
    assert_eq!(fbtm.call(&mut store, i64::MAX).expect("btmmax"), 1);

    let fne = instance
        .get_typed_func::<(i64, i64), i64>(&store, "ne_ok")
        .expect("ne_ok");
    assert_eq!(fne.call(&mut store, (12, 8)).expect("ne1"), 1);
    assert_eq!(fne.call(&mut store, (i64::MIN, i64::MAX)).expect("ne2"), 1);
    assert!(fne.call(&mut store, (0, 0)).is_err());
    assert!(fne.call(&mut store, (i64::MIN, i64::MIN)).is_err());
}

#[test]
fn wasm_executes_exact_width_systems_types_and_traps() {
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

fn f32_ops(a: f32, b: f32) -> f32 {
    let s: f32 = a + b;
    let d: f32 = s - b;
    let p: f32 = d * 2.0;
    let q: f32 = p / 2.0;
    let n: f32 = -q;
    assert(q == d);
    assert(n == -d);
    return q;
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
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fu8 = instance
        .get_typed_func::<(i64, i64), i64>(&store, "u8_ops")
        .expect("u8_ops");
    assert_eq!(fu8.call(&mut store, (200, 55)).expect("u8 ok"), 200);
    assert!(fu8.call(&mut store, (200, 56)).is_err());

    let fu16_32 = instance
        .get_typed_func::<(), i64>(&store, "u16_u32_ops")
        .expect("u16_u32_ops");
    assert_eq!(fu16_32.call(&mut store, ()).expect("u16/32"), 4_200_065_000);

    let fhi = instance
        .get_typed_func::<(i64, i64), i64>(&store, "u64_high_ops")
        .expect("u64_high_ops");
    assert_eq!(
        fhi.call(&mut store, (500, 100)).expect("u64 high") as u64,
        10_000_000_000_000_000_400u64
    );

    let fu64a = instance
        .get_typed_func::<(i64, i64), i64>(&store, "u64_add_checked")
        .expect("u64_add_checked");
    assert!(fu64a.call(&mut store, (u64::MAX as i64, 1)).is_err());

    let fu64s = instance
        .get_typed_func::<(i64, i64), i64>(&store, "u64_sub_checked")
        .expect("u64_sub_checked");
    assert!(fu64s.call(&mut store, (0, 1)).is_err());

    let fu64m = instance
        .get_typed_func::<(i64, i64), i64>(&store, "u64_mul_checked")
        .expect("u64_mul_checked");
    assert_eq!(
        fu64m
            .call(&mut store, (10_000_000_000, 1_000_000_000))
            .expect("u64 mul") as u64,
        10_000_000_000_000_000_000u64
    );
    assert_eq!(
        fu64m
            .call(&mut store, (u64::MAX as i64, 0))
            .expect("u64 mul 0"),
        0
    );
    assert!(fu64m.call(&mut store, (u64::MAX as i64, 2)).is_err());
    assert!(fu64m.call(&mut store, (i64::MAX, 3)).is_err());

    let fsn = instance
        .get_typed_func::<i64, i64>(&store, "signed_narrow_ops")
        .expect("signed_narrow_ops");
    assert_eq!(
        fsn.call(&mut store, 15).expect("signed narrow"),
        -1_500_028_995
    );

    let ff32 = instance
        .get_typed_func::<(f32, f32), f32>(&store, "f32_ops")
        .expect("f32_ops");
    assert_eq!(
        ff32.call(&mut store, (3.5_f32, 1.25_f32))
            .expect("f32")
            .to_bits(),
        3.5_f32.to_bits()
    );

    let fwrap = instance
        .get_typed_func::<i64, i64>(&store, "wrap_casts")
        .expect("wrap_casts");
    assert_eq!(fwrap.call(&mut store, 300).expect("wrap 300"), 644);
    assert_eq!(fwrap.call(&mut store, -1).expect("wrap -1"), 4_295_033_085);

    for name in [
        "trap_u8_add",
        "trap_u8_sub",
        "trap_i8_add",
        "trap_to_u8",
        "trap_u32_mul",
        "trap_u64_to_i64",
    ] {
        let f = instance
            .get_typed_func::<(), i64>(&store, name)
            .expect(name);
        assert!(f.call(&mut store, ()).is_err(), "{name} must trap in Wasm");
    }

    let fdiv8 = instance
        .get_typed_func::<i64, i64>(&store, "trap_u8_div0")
        .expect("trap_u8_div0");
    assert!(fdiv8.call(&mut store, 0).is_err());

    let fdiv64 = instance
        .get_typed_func::<i64, i64>(&store, "trap_u64_div0")
        .expect("trap_u64_div0");
    assert!(fdiv64.call(&mut store, 0).is_err());
}

#[test]
fn wasm_compiles_structs_tuples_field_mutation_and_inout() {
    let src = r#"
struct Inner {
    tag: u8,
    count: u16,
    ratio: f32,
    val: i64,
}

struct Outer {
    inner: Inner,
    pair: (i64, bool),
}

fn bump_inout(inout s: Inner, delta: i64) {
    s.tag = s.tag + to_u8(1);
    s.count = s.count + to_u16(delta);
    s.val = s.val + delta;
}

fn bump_scalar(inout target: i64, delta: i64) {
    target = target + delta;
}

fn mutate_copy(s: Inner, delta: i64) -> Inner {
    let mut local_s = s;
    local_s.val = local_s.val + delta;
    return local_s;
}

fn make_outer(v: i64, flag: bool) -> Outer {
    return Outer {
        inner: Inner {
            tag: to_u8(5),
            count: to_u16(100),
            ratio: to_f32(2.5),
            val: v,
        },
        pair: (v, flag),
    };
}

fn check_structs_and_inout(v: i64) -> i64 {
    let mut a = Inner {
        tag: to_u8(5),
        count: to_u16(100),
        ratio: to_f32(2.5),
        val: v,
    };
    let a_copy = Inner {
        tag: a.tag,
        count: a.count,
        ratio: a.ratio,
        val: a.val,
    };
    let b = mutate_copy(a_copy, 50);
    assert_eq(a.val, v);
    assert_eq(b.val, v + 50);
    assert(a != b);

    bump_inout(inout a, 7);
    let expected = Inner {
        tag: to_u8(6),
        count: to_u16(107),
        ratio: to_f32(2.5),
        val: v + 7,
    };
    assert_eq(a, expected);

    let mut o = make_outer(v, true);
    o.pair = (v + 1, false);
    let (pv, pf) = o.pair;
    assert(!pf);

    return to_i64(a.tag) + to_i64(a.count) + a.val + b.val + pv;
}

fn check_scalar_inout(v: i64) -> i64 {
    let mut acc = v;
    bump_scalar(inout acc, 12);
    bump_scalar(inout acc, 3);
    return acc;
}

assert_eq(check_structs_and_inout(10), 201);
assert_eq(check_scalar_inout(20), 35);
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    nex_mir::evaluate(&mir).expect("mir eval matches");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    assert_eq!(&emitted.bytes[..8], &[0, b'a', b's', b'm', 1, 0, 0, 0]);

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fstruct = instance
        .get_typed_func::<i64, i64>(&store, "check_structs_and_inout")
        .expect("check_structs_and_inout");
    assert_eq!(fstruct.call(&mut store, 10).expect("structs"), 201);

    let fscalar = instance
        .get_typed_func::<i64, i64>(&store, "check_scalar_inout")
        .expect("check_scalar_inout");
    assert_eq!(fscalar.call(&mut store, 20).expect("scalar inout"), 35);
}

#[test]
fn wasm_compiles_options_and_unit_payload_enums_with_match_and_guards() {
    let src = r#"
struct Pt {
    x: i64,
    y: i64,
}

enum Color {
    Red,
    Green,
    Blue,
}

enum Event {
    Idle,
    Tick(i64),
    Move(Pt),
    Alert(u8),
}

fn color_code(c: Color) -> i64 {
    return match c {
        Color::Red => 1,
        Color::Green | Color::Blue => 2,
    };
}

fn eval_event(ev: Event) -> i64 {
    return match ev {
        Event::Idle => 0,
        Event::Tick(n) if n > 100 => n * 2,
        Event::Tick(n) => n,
        Event::Move(Pt { x, y }) => x + y,
        Event::Alert(code) => match code {
            1..=10 => 100,
            _ => to_i64(code),
        },
    };
}

fn check_options(x: i64) -> i64 {
    let empty_i: Option<i64> = None;
    let some_i: Option<i64> = Some(10);
    assert(is_none(empty_i));
    assert(is_some(some_i));
    let a = unwrap_or(some_i, 99);
    let b = unwrap_or(empty_i, 7);

    let f1: Option<f64> = Some(1.5);
    let f2: Option<f64> = Some(1.5);
    assert_eq(f1, f2);
    let empty_f: Option<f64> = None;
    assert(f1 != empty_f);

    let o_pt: Option<Pt> = Some(Pt { x: x, y: 2 });
    let got_pt = unwrap_or(o_pt, Pt { x: 0, y: 0 });
    let empty_pt: Option<Pt> = None;
    let def_pt = unwrap_or(empty_pt, Pt { x: 9, y: 8 });

    let o_col: Option<Color> = Some(Color::Green);
    let e = match o_col {
        Some(Color::Red | Color::Green) => 4,
        _ => 0,
    };
    let mut f = 0;
    match empty_i {
        Some(v) if v > 0 => {
            f = v;
        }
        _ => {
            f = 1;
        }
    }
    return a + b + got_pt.x + got_pt.y + def_pt.x + def_pt.y + e + f;
}

fn check_enums_and_guards(x: i64) -> i64 {
    let c1 = color_code(Color::Red);
    let c2 = color_code(Color::Green);
    let c3 = color_code(Color::Blue);
    let e0 = eval_event(Event::Idle);
    let e1 = eval_event(Event::Tick(50));
    let e2 = eval_event(Event::Tick(150));
    let e3 = eval_event(Event::Move(Pt { x: x, y: 4 }));
    let e4 = eval_event(Event::Alert(to_u8(5)));
    let e5 = eval_event(Event::Alert(to_u8(20)));
    return c1 + c2 + c3 + e0 + e1 + e2 + e3 + e4 + e5;
}

fn check_unwrap_or_lazy_wasm() -> i64 {
    let some_i: Option<i64> = Some(10);
    return unwrap_or(some_i, 1 / 0);
}

fn trap_adt_overflow(x: i64) -> i64 {
    let ev = Event::Tick(x);
    return match ev {
        Event::Tick(v) => v + 1,
        _ => 0,
    };
}

assert_eq(check_options(5), 46);
assert_eq(check_enums_and_guards(6), 485);
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    nex_mir::evaluate(&mir).expect("mir eval matches");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    assert_eq!(&emitted.bytes[..8], &[0, b'a', b's', b'm', 1, 0, 0, 0]);

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fopt = instance
        .get_typed_func::<i64, i64>(&store, "check_options")
        .expect("check_options");
    assert_eq!(fopt.call(&mut store, 5).expect("options"), 46);

    let fenum = instance
        .get_typed_func::<i64, i64>(&store, "check_enums_and_guards")
        .expect("check_enums_and_guards");
    assert_eq!(fenum.call(&mut store, 6).expect("enums"), 485);

    let flazy = instance
        .get_typed_func::<(), i64>(&store, "check_unwrap_or_lazy_wasm")
        .expect("check_unwrap_or_lazy_wasm");
    assert_eq!(flazy.call(&mut store, ()).expect("lazy unwrap_or"), 10);

    let ftrap = instance
        .get_typed_func::<i64, i64>(&store, "trap_adt_overflow")
        .expect("trap_adt_overflow");
    assert_eq!(ftrap.call(&mut store, 41).expect("no overflow"), 42);
    assert!(ftrap.call(&mut store, i64::MAX).is_err());
}

#[test]
fn wasm_compiles_nested_adts_if_let_while_let_let_else_matches_and_recursion() {
    let src = r#"
enum Mode {
    Fast,
    Safe,
}

struct Cfg {
    speed: i64,
    mode: Mode,
}

enum Step {
    Done,
    Next(Cfg),
}

fn next_step(cur: i64) -> Option<i64> {
    if cur > 0 {
        return Some(cur - 1);
    }
    return None;
}

fn countdown_cfg(cfg: Cfg, acc: i64) -> Cfg {
    if cfg.speed <= 0 {
        return Cfg {
            speed: acc,
            mode: Mode::Safe,
        };
    }
    return countdown_cfg(
        Cfg {
            speed: cfg.speed - 1,
            mode: cfg.mode,
        },
        acc + cfg.speed
    );
}

fn check_if_let_while_let(n: i64) -> i64 {
    let mut cur = n;
    let mut total = 0;
    while let Some(nxt) = next_step(cur) {
        cur = nxt;
        if let Some(v) = next_step(nxt + 1) {
            total = total + v;
        }
    }
    return total;
}

fn check_let_else_and_matches(x: i64) -> i64 {
    let Some(v) = next_step(x) else {
        return -1;
    };
    let cfg = Cfg {
        speed: v,
        mode: Mode::Fast,
    };
    let fast = matches(cfg, Cfg { mode: Mode::Fast, .. });
    let big = matches(next_step(x), Some(k) if k >= 5);
    let mut out = v * 10;
    if fast {
        out = out + 1;
    }
    if big {
        out = out + 100;
    }
    return out;
}

fn check_nested_destructure(x: i64) -> i64 {
    let st = Step::Next(Cfg {
        speed: x,
        mode: Mode::Safe,
    });
    return match st {
        Step::Next(Cfg { speed: s, mode: Mode::Safe }) => s * 3,
        Step::Next(Cfg { speed: s, .. }) => s,
        Step::Done => 0,
    };
}

fn check_recursion(n: i64) -> i64 {
    let res = countdown_cfg(
        Cfg {
            speed: n,
            mode: Mode::Fast,
        },
        0
    );
    assert_eq(res.mode, Mode::Safe);
    return res.speed;
}

assert_eq(check_if_let_while_let(4), 6);
assert_eq(check_let_else_and_matches(0), -1);
assert_eq(check_let_else_and_matches(3), 21);
assert_eq(check_let_else_and_matches(8), 171);
assert_eq(check_nested_destructure(7), 21);
assert_eq(check_recursion(5), 15);
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    nex_mir::evaluate(&mir).expect("mir eval matches");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    assert_eq!(&emitted.bytes[..8], &[0, b'a', b's', b'm', 1, 0, 0, 0]);

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate");

    let fw = instance
        .get_typed_func::<i64, i64>(&store, "check_if_let_while_let")
        .expect("check_if_let_while_let");
    assert_eq!(fw.call(&mut store, 4).expect("while let"), 6);

    let fl = instance
        .get_typed_func::<i64, i64>(&store, "check_let_else_and_matches")
        .expect("check_let_else_and_matches");
    assert_eq!(fl.call(&mut store, 0).expect("let else -1"), -1);
    assert_eq!(fl.call(&mut store, 3).expect("let else 21"), 21);
    assert_eq!(fl.call(&mut store, 8).expect("let else 171"), 171);

    let fd = instance
        .get_typed_func::<i64, i64>(&store, "check_nested_destructure")
        .expect("check_nested_destructure");
    assert_eq!(fd.call(&mut store, 7).expect("nested destructure"), 21);

    let fr = instance
        .get_typed_func::<i64, i64>(&store, "check_recursion")
        .expect("check_recursion");
    assert_eq!(fr.call(&mut store, 5).expect("recursion"), 15);
}

#[test]
fn wasm_compiles_list_i64_ops_for_loop_index_assign_and_oob_traps() {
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
    let mir_out = nex_mir::evaluate(&mir).expect("mir eval");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");
    assert_eq!(
        emitted.exported_functions,
        vec!["list_driver", "list_sum_overflow"]
    );

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate without host imports");

    let f = instance
        .get_typed_func::<(i64, i64), i64>(&store, "list_driver")
        .expect("list_driver");
    assert_eq!(
        f.call(&mut store, (4, 0)).expect("call"),
        mir_out[0].parse::<i64>().expect("i64")
    );
    assert_eq!(
        f.call(&mut store, (5, 2)).expect("call"),
        mir_out[1].parse::<i64>().expect("i64")
    );
    assert!(
        f.call(&mut store, (3, -1)).is_err(),
        "negative OOB must trap"
    );
    assert!(f.call(&mut store, (3, 3)).is_err(), "upper OOB must trap");

    let fov = instance
        .get_typed_func::<(), i64>(&store, "list_sum_overflow")
        .expect("list_sum_overflow");
    assert!(
        fov.call(&mut store, ()).is_err(),
        "list_sum_i64 overflow must trap"
    );
}

#[test]
fn wasm_compiles_bytes_protocol_framing_and_traps() {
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
    let mir_out = nex_mir::evaluate(&mir).expect("mir eval");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate without host imports");

    let f = instance
        .get_typed_func::<(i64, i64), i64>(&store, "bytes_driver")
        .expect("bytes_driver");
    assert_eq!(
        f.call(&mut store, (1, 2)).expect("call"),
        mir_out[0].parse::<i64>().expect("i64")
    );
    assert_eq!(
        f.call(&mut store, (255, 0)).expect("call"),
        mir_out[1].parse::<i64>().expect("i64")
    );
    assert!(f.call(&mut store, (256, 0)).is_err(), ">255 byte must trap");
    assert!(f.call(&mut store, (-1, 0)).is_err(), "<0 byte must trap");

    let foob = instance
        .get_typed_func::<i64, i64>(&store, "bytes_oob_read")
        .expect("bytes_oob_read");
    assert!(foob.call(&mut store, 0).is_err(), "OOB u32 read must trap");
}

#[test]
fn wasm_compiles_strings_concat_predicates_and_structs_with_heap() {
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
    let mir_out = nex_mir::evaluate(&mir).expect("mir eval");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm");

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate without host imports");

    let f = instance
        .get_typed_func::<i64, i64>(&store, "heap_adt_driver")
        .expect("heap_adt_driver");
    assert_eq!(
        f.call(&mut store, 10).expect("call(10)"),
        mir_out[0].parse::<i64>().expect("i64")
    );
    assert_eq!(
        f.call(&mut store, 0).expect("call(0)"),
        mir_out[1].parse::<i64>().expect("i64")
    );
}

#[test]
fn wasm_emits_simd128_vec4f32_vec4i64_vec8u8_matching_mir_and_traps_oob() {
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
    let mir_out = nex_mir::evaluate(&mir).expect("mir eval");
    let expected: i64 = mir_out[0].parse().expect("i64");
    let emitted = emit_wasm_bytes(&mir).expect("emit wasm mvp simd");
    let emitted_v128 = emit_wasm_simd128_bytes(&mir).expect("emit wasm simd128");
    // Verify genuine W3C Wasm SIMD128 `0xFD` opcodes are emitted in SIMD128 mode!
    assert!(emitted_v128.bytes.contains(&0xFD));
    assert!(emitted_v128
        .bytes
        .starts_with(&[0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]));

    let engine = Engine::default();
    let module = Module::new(&engine, &emitted.bytes).expect("valid wasm mvp simd");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate simd128 without host imports");

    let f = instance
        .get_typed_func::<i64, i64>(&store, "simd_kernel")
        .expect("simd_kernel");
    assert_eq!(f.call(&mut store, 5).expect("call(5)"), expected);

    let foob = instance
        .get_typed_func::<i64, i64>(&store, "simd_oob")
        .expect("simd_oob");
    assert!(foob.call(&mut store, 4).is_err());
    assert!(foob.call(&mut store, -1).is_err());
}

#[test]
fn wasm_executes_generics_traits_result_async_and_emits_wasi02_component() {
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
    let atot = await async_pair_total(3, 4);
    return sc + rv + ok_flag + u + atot;
}

print(await driver(4));
print(await driver(0));
"#;
    let mir = lower_and_check(&analyze(&parse(src).expect("parse")).expect("sema")).expect("mir");
    let mir_out = nex_mir::evaluate(&mir).expect("mir eval");
    let exp_ok: i64 = mir_out[0].parse().expect("i64 ok");
    let exp_err: i64 = mir_out[1].parse().expect("i64 err");

    // Emit and validate WASI 0.2 Component Model binary wrapping the core Wasm module!
    let comp = emit_wasm_component_bytes(&mir, "stage6", "compute").expect("emit component");
    assert!(comp.bytes.starts_with(&COMPONENT_MAGIC_HEADER));
    let verified = validate_wasm_component_bytes(&comp.bytes).expect("validate component");
    assert_eq!(verified.core_instance_count, 1);
    assert!(verified
        .wit_interface
        .as_deref()
        .is_some_and(|w| w.contains("interface compute")));

    // Execute the embedded core Wasm 1.0 module extracted from the Component binary in wasmi 2.0
    let engine = Engine::default();
    let module = Module::new(&engine, &verified.core_module_bytes).expect("valid core wasm");
    let mut store = Store::new(&engine, ());
    let linker = Linker::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .expect("instantiate without host imports");

    let f = instance
        .get_typed_func::<i64, i64>(&store, "driver")
        .expect("driver");
    assert_eq!(f.call(&mut store, 4).expect("call(4)"), exp_ok);
    assert_eq!(f.call(&mut store, 0).expect("call(0)"), exp_err);
}
