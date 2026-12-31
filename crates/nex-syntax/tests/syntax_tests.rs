#![forbid(unsafe_code)]

use nex_syntax::lexer::lex_with_limits;
use nex_syntax::{
    format_program, format_source, lex, parse, BinaryOp, ExprKind, LexLimits, StmtKind,
};

#[test]
fn test_precedence_and_associativity() {
    let prog = parse("print(2 + 3 * 4); print(10 - 3 - 2);").expect("valid");
    assert_eq!(prog.statements.len(), 2);
    match &prog.statements[0].kind {
        StmtKind::Print(expr) => match &expr.kind {
            ExprKind::Binary {
                op: BinaryOp::Add,
                right,
                ..
            } => {
                assert!(matches!(
                    right.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Mul,
                        ..
                    }
                ));
            }
            other => panic!("unexpected expr: {other:?}"),
        },
        other => panic!("unexpected stmt: {other:?}"),
    }
}

#[test]
fn test_unicode_and_bad_surrogate() {
    let prog = parse(r#"print("\u00f1");"#).expect("valid unicode");
    match &prog.statements[0].kind {
        StmtKind::Print(e) => assert_eq!(e.kind, ExprKind::StringLit("ñ".to_string())),
        _ => panic!("expected print"),
    }

    let err = parse(r#"print("\ud800");"#).expect_err("surrogate must fail");
    assert_eq!(err.code, "NX100");
}

#[test]
fn test_depth_and_size_limits() {
    let deep = format!("print({}1{});", "(".repeat(100), ")".repeat(100));
    let err = parse(&deep).expect_err("must hit depth limit");
    assert_eq!(err.code, "NX200");

    let huge = " ".repeat(4_194_305);
    let err = lex(&huge).expect_err("must hit size limit");
    assert_eq!(err.code, "NX100");
}

#[test]
fn test_functions_control_flow_and_format_roundtrip() {
    let src = r#"capability io;

fn add(a: i64, b: i64) -> i64 {
    return a + b;
}

let mut x = 1;
while x < 4 {
    x = add(x, 1);
}
print(x);
"#;
    let ast1 = parse(src).expect("parse 1");
    let formatted = format_program(&ast1);
    let ast2 = parse(&formatted).expect("parse 2");
    assert_eq!(ast1.functions.len(), ast2.functions.len());
    assert_eq!(ast1.statements.len(), ast2.statements.len());
}

#[test]
fn test_adversarial_fuzz_corpus_no_panic() {
    let long_chain = "1+".repeat(100);
    let many_tokens = "let a = 1;".repeat(2000);
    let inputs = [
        "",
        "// only comment",
        "\"unterminated",
        "\"\\u123\"",
        "\"\\uD800\\u0041\"",
        "let = ;",
        "fn f(a: ) {}",
        "print(1 + + 2);",
        "(((((((",
        "}}}}}}}",
        long_chain.as_str(),
        many_tokens.as_str(),
    ];
    for sample in inputs {
        // Must NEVER panic regardless of input
        let _ = parse(sample);
    }
}

#[test]
fn test_format_keeps_comments() {
    let src = "// cabecera\n// segunda\n\nprint(f(1)); // uso\nfn f(x: i64) -> i64 {\n  // dentro \"no es texto\"\n  let u = \"http://x\"; // url\n  if x > 0 { // positivo\n    return x + 1 + 2;\n    // cola\n  }\n  return x;\n}\n// fin";
    let ast = parse(src).expect("parse");
    let once = format_source(src, &ast).expect("format");
    for c in [
        "// cabecera\n// segunda\n\nprint(f(1)); // uso\n",
        "    // dentro \"no es texto\"\n    let u = \"http://x\"; // url\n",
        "    if x > 0 { // positivo\n",
        "        // cola\n    }\n",
        "\n// fin\n",
    ] {
        assert!(once.contains(c), "missing {c:?} in:\n{once}");
    }
    let again = format_source(&once, &parse(&once).expect("reparse")).expect("reformat");
    assert_eq!(once, again);
}

#[test]
fn test_token_limit() {
    let limits = LexLimits {
        max_tokens: 10,
        ..LexLimits::default()
    };
    assert!(lex_with_limits("let a = 1;", limits).is_ok());
    let err = lex_with_limits(&"let a = 1;".repeat(3), limits).expect_err("token limit");
    assert_eq!(err.code, "NX100");
}
