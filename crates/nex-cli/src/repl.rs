//! Interactive stateful REPL for NEXARY (`nexary repl`).
//! Compiles and verifies every line through the full Forge pipeline
//! (`parse -> analyze -> lower_and_check -> evaluate`), rolling back any
//! invalid or trapping line so the session state is never corrupted.

use nex_mir::{evaluate, lower_and_check, MirProgram};
use nex_sema::{analyze, HirStmtKind, TypeId};
use nex_syntax::{parse, Diagnostic};
use serde::Serialize;
use std::io::{self, BufRead, Write};

#[derive(Debug, Clone, Serialize)]
pub struct ReplSummary {
    pub lines_evaluated: usize,
    pub declarations: usize,
    pub statements: usize,
    pub outputs: Vec<String>,
    pub errors: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub error_messages: Vec<String>,
}

#[derive(Debug, Default)]
pub struct ReplSession {
    declarations: Vec<String>,
    statements: Vec<String>,
    printed_count: usize,
    vars: Vec<(String, bool, String)>,
    functions: Vec<String>,
    types: Vec<String>,
    outputs: Vec<String>,
    error_messages: Vec<String>,
    lines_evaluated: usize,
    errors: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EvalOutcome {
    Continue(Vec<String>),
    Error(Vec<String>),
    Exit,
}

impl ReplSession {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn summary(&self) -> ReplSummary {
        ReplSummary {
            lines_evaluated: self.lines_evaluated,
            declarations: self.declarations.len(),
            statements: self.statements.len(),
            outputs: self.outputs.clone(),
            errors: self.errors,
            error_messages: self.error_messages.clone(),
        }
    }

    pub fn full_source(&self) -> String {
        let mut src = String::new();
        for d in &self.declarations {
            src.push_str(d);
            src.push('\n');
        }
        for s in &self.statements {
            src.push_str(s);
            src.push('\n');
        }
        src
    }

    fn build_candidate(&self, extra_decl: Option<&str>, extra_stmt: Option<&str>) -> String {
        let mut src = String::new();
        for d in &self.declarations {
            src.push_str(d);
            src.push('\n');
        }
        if let Some(d) = extra_decl {
            src.push_str(d);
            src.push('\n');
        }
        for s in &self.statements {
            src.push_str(s);
            src.push('\n');
        }
        if let Some(s) = extra_stmt {
            src.push_str(s);
            src.push('\n');
        }
        src
    }

    fn compile_and_eval(&self, src: &str) -> Result<(MirProgram, Vec<String>), Diagnostic> {
        let ast = parse(src)?;
        let hir = analyze(&ast)?;
        let mir = lower_and_check(&hir)?;
        let out = evaluate(&mir)?;
        Ok((mir, out))
    }

    fn sync_metadata(&mut self, mir: &MirProgram) {
        self.functions = mir.hir.functions.iter().map(|f| f.name.clone()).collect();
        self.types = mir
            .hir
            .structs
            .iter()
            .map(|s| format!("struct {}", s.name))
            .chain(mir.hir.enums.iter().map(|e| format!("enum {}", e.name)))
            .collect();
        self.vars.clear();
        for stmt in &mir.hir.main_stmts {
            if let HirStmtKind::Let {
                symbol,
                mutable,
                ty,
                ..
            } = &stmt.kind
            {
                let name = mir
                    .hir
                    .symbols
                    .get(symbol.0 as usize)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| format!("v{}", symbol.0));
                let ty_str = format_type_name(*ty, mir);
                self.vars.push((name, *mutable, ty_str));
            }
        }
    }

    pub fn eval_snippet(&mut self, raw: &str) -> EvalOutcome {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return EvalOutcome::Continue(Vec::new());
        }

        if let Some(cmd) = trimmed.strip_prefix(':') {
            return self.handle_meta_command(cmd.trim());
        }

        self.lines_evaluated += 1;

        // Top-level declarations (fn / struct / enum)
        if is_declaration(trimmed) {
            let candidate = self.build_candidate(Some(trimmed), None);
            return match self.compile_and_eval(&candidate) {
                Ok((mir, _)) => {
                    self.declarations.push(trimmed.to_string());
                    self.sync_metadata(&mir);
                    EvalOutcome::Continue(vec!["ok (declaracion)".to_string()])
                }
                Err(diag) => {
                    self.errors += 1;
                    let msg = diag.to_string();
                    self.error_messages.push(msg.clone());
                    EvalOutcome::Error(vec![msg])
                }
            };
        }

        // Pure expression probe (ephemeral — does not mutate session or consume affine bindings)
        if !looks_like_statement(trimmed) {
            let expr_body = trimmed.trim_end_matches(';').trim();
            let probe_stmt = format!("print({expr_body});");
            let candidate = self.build_candidate(None, Some(&probe_stmt));
            match self.compile_and_eval(&candidate) {
                Ok((_, out)) => {
                    let delta: Vec<String> = out.into_iter().skip(self.printed_count).collect();
                    self.outputs.extend(delta.clone());
                    return EvalOutcome::Continue(delta);
                }
                Err(expr_diag) => {
                    // Fallback: try executing as a statement (e.g., calling a Unit function)
                    let stmt_src = ensure_terminated(trimmed);
                    let stmt_candidate = self.build_candidate(None, Some(&stmt_src));
                    match self.compile_and_eval(&stmt_candidate) {
                        Ok((mir, out)) => {
                            let delta: Vec<String> =
                                out.iter().skip(self.printed_count).cloned().collect();
                            self.statements.push(stmt_src);
                            self.printed_count = out.len();
                            self.sync_metadata(&mir);
                            self.outputs.extend(delta.clone());
                            return EvalOutcome::Continue(delta);
                        }
                        Err(_) => {
                            self.errors += 1;
                            let msg = expr_diag.to_string();
                            self.error_messages.push(msg.clone());
                            return EvalOutcome::Error(vec![msg]);
                        }
                    }
                }
            }
        }

        // Statement execution with transactional rollback on any compile/runtime error
        let stmt_src = ensure_terminated(trimmed);
        let candidate = self.build_candidate(None, Some(&stmt_src));
        match self.compile_and_eval(&candidate) {
            Ok((mir, out)) => {
                let delta: Vec<String> = out.iter().skip(self.printed_count).cloned().collect();
                self.statements.push(stmt_src);
                self.printed_count = out.len();
                self.sync_metadata(&mir);
                self.outputs.extend(delta.clone());
                EvalOutcome::Continue(delta)
            }
            Err(diag) => {
                self.errors += 1;
                let msg = diag.to_string();
                self.error_messages.push(msg.clone());
                EvalOutcome::Error(vec![msg])
            }
        }
    }

    fn handle_meta_command(&mut self, cmd: &str) -> EvalOutcome {
        match cmd {
            "quit" | "exit" | "q" => EvalOutcome::Exit,
            "help" | "h" => EvalOutcome::Continue(vec![
                "Comandos NEXARY REPL:".to_string(),
                "  :help    Mostrar esta ayuda".to_string(),
                "  :vars    Listar variables, funciones y tipos activos".to_string(),
                "  :source  Mostrar el codigo .nex acumulado de la sesion".to_string(),
                "  :reset   Reiniciar la sesion vacia".to_string(),
                "  :quit    Salir del REPL".to_string(),
            ]),
            "reset" => {
                self.declarations.clear();
                self.statements.clear();
                self.printed_count = 0;
                self.vars.clear();
                self.functions.clear();
                self.types.clear();
                EvalOutcome::Continue(vec!["sesion reiniciada".to_string()])
            }
            "source" => {
                let src = self.full_source();
                if src.trim().is_empty() {
                    EvalOutcome::Continue(vec!["(sesion vacia)".to_string()])
                } else {
                    EvalOutcome::Continue(src.lines().map(ToString::to_string).collect())
                }
            }
            "vars" => {
                let mut lines = Vec::new();
                if !self.types.is_empty() {
                    lines.push(format!("tipos: {}", self.types.join(", ")));
                }
                if !self.functions.is_empty() {
                    lines.push(format!("funciones: {}", self.functions.join(", ")));
                }
                if !self.vars.is_empty() {
                    for (name, mutable, ty) in &self.vars {
                        let kw = if *mutable { "let mut" } else { "let" };
                        lines.push(format!("  {kw} {name}: {ty}"));
                    }
                }
                if lines.is_empty() {
                    lines.push("(sin simbolos declarados)".to_string());
                }
                EvalOutcome::Continue(lines)
            }
            other => {
                self.errors += 1;
                let msg = format!("comando REPL desconocido: ':{other}' (usa :help)");
                self.error_messages.push(msg.clone());
                EvalOutcome::Error(vec![msg])
            }
        }
    }
}

/// Runs the interactive NEXARY REPL loop over arbitrary `BufRead` / `Write` streams.
pub fn run_repl_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    interactive: bool,
) -> io::Result<ReplSummary> {
    let mut session = ReplSession::new();
    if interactive {
        writeln!(
            writer,
            "NEXARY 0.1.0 REPL — escribe codigo .nex o :help (:quit para salir)"
        )?;
    }

    let mut buffer = String::new();
    let mut line = String::new();

    loop {
        if interactive {
            if buffer.is_empty() {
                write!(writer, "nex> ")?;
            } else {
                write!(writer, "..> ")?;
            }
            writer.flush()?;
        }

        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            if !buffer.trim().is_empty() {
                emit_outcome(&mut session, &buffer, writer, interactive)?;
            }
            break;
        }

        let trimmed = line.trim();
        if buffer.is_empty() && trimmed.is_empty() {
            continue;
        }
        if buffer.is_empty() && trimmed.starts_with(':') {
            if emit_outcome(&mut session, trimmed, writer, interactive)? {
                break;
            }
            continue;
        }

        if !buffer.is_empty() {
            buffer.push('\n');
        }
        buffer.push_str(line.trim_end_matches(['\r', '\n']));

        if brace_balance(&buffer) > 0 {
            continue;
        }

        let snippet = std::mem::take(&mut buffer);
        if emit_outcome(&mut session, &snippet, writer, interactive)? {
            break;
        }
    }

    Ok(session.summary())
}

fn emit_outcome<W: Write>(
    session: &mut ReplSession,
    snippet: &str,
    writer: &mut W,
    interactive: bool,
) -> io::Result<bool> {
    match session.eval_snippet(snippet) {
        EvalOutcome::Continue(lines) => {
            if interactive {
                for l in lines {
                    writeln!(writer, "{l}")?;
                }
            }
            Ok(false)
        }
        EvalOutcome::Error(errs) => {
            if interactive {
                for e in errs {
                    writeln!(writer, "error: {e}")?;
                }
            }
            Ok(false)
        }
        EvalOutcome::Exit => Ok(true),
    }
}

fn format_type_name(ty: TypeId, mir: &MirProgram) -> String {
    match ty {
        TypeId::Struct(sid) => mir
            .hir
            .structs
            .get(sid.0 as usize)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "struct".to_string()),
        TypeId::Enum(eid) => mir
            .hir
            .enums
            .get(eid.0 as usize)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "enum".to_string()),
        other => other.display_name().to_string(),
    }
}

fn is_declaration(s: &str) -> bool {
    s.starts_with("fn ")
        || s.starts_with("struct ")
        || s.starts_with("enum ")
        || s.starts_with("trait ")
        || s.starts_with("impl ")
}

fn looks_like_statement(s: &str) -> bool {
    s.starts_with("let ")
        || s.starts_with("if ")
        || s.starts_with("while ")
        || s.starts_with("for ")
        || s.starts_with("match ")
        || s.starts_with("scope ")
        || s.starts_with("print(")
        || s.starts_with("assert(")
        || s.starts_with("assert_eq(")
        || has_top_level_assignment(s)
}

fn ensure_terminated(s: &str) -> String {
    let t = s.trim();
    if t.ends_with(';') || t.ends_with('}') {
        t.to_string()
    } else {
        format!("{t};")
    }
}

fn brace_balance(s: &str) -> i32 {
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for ch in s.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
    }
    depth
}

fn has_top_level_assignment(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut in_string = false;
    let mut escaped = false;
    let mut paren_depth = 0i32;
    let mut brace_depth = 0i32;

    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'(' => paren_depth += 1,
            b')' => paren_depth -= 1,
            b'{' => brace_depth += 1,
            b'}' => brace_depth -= 1,
            b'=' if paren_depth == 0 && brace_depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if next == b'=' || next == b'>' {
                    i += 2;
                    continue;
                }
                if prev == b'!' || prev == b'<' || prev == b'>' || prev == b'=' {
                    i += 1;
                    continue;
                }
                return true;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn repl_persistent_vars_functions_and_bare_expressions() {
        let script = "\
let mut x = 10;
x += 5;
x * 2
fn square(n: i64) -> i64 {
    return n * n;
}
square(x)
:vars
:quit
";
        let mut reader = Cursor::new(script.as_bytes());
        let mut out = Vec::new();
        let summary = run_repl_io(&mut reader, &mut out, true).expect("repl run");
        let text = String::from_utf8(out).expect("utf8");

        assert_eq!(summary.declarations, 1);
        assert_eq!(summary.statements, 2);
        assert_eq!(summary.errors, 0);
        assert_eq!(summary.outputs, vec!["30", "225"]);
        assert!(text.contains("30"));
        assert!(text.contains("225"));
        assert!(text.contains("funciones: square"));
        assert!(text.contains("let mut x: i64"));
    }

    #[test]
    fn repl_rolls_back_errors_without_corrupting_session() {
        let script = "\
let msg = \"nexary\";
let bad = 1 + \"oops\";
to_upper(msg)
1 / 0
msg + \"!\"
:reset
:vars
:quit
";
        let mut reader = Cursor::new(script.as_bytes());
        let mut out = Vec::new();
        let summary = run_repl_io(&mut reader, &mut out, true).expect("repl run");
        let text = String::from_utf8(out).expect("utf8");

        assert_eq!(summary.errors, 2);
        assert_eq!(summary.outputs, vec!["NEXARY", "nexary!"]);
        assert!(text.contains("error:"));
        assert!(text.contains("sesion reiniciada"));
        assert!(text.contains("(sin simbolos declarados)"));
    }

    #[test]
    fn repl_handles_adt_enum_and_eof_cleanly() {
        let script = "\
enum Step {
    Idle,
    Done(i64),
}
let s = Step::Done(42);
s
";
        let mut reader = Cursor::new(script.as_bytes());
        let mut out = Vec::new();
        let summary = run_repl_io(&mut reader, &mut out, false).expect("repl run");

        assert_eq!(summary.errors, 0);
        assert_eq!(summary.declarations, 1);
        assert_eq!(summary.outputs, vec!["Step::Done(42)"]);
    }
}
