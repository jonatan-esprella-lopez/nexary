#![forbid(unsafe_code)]

//! `nex-lsp`: Servidor Language Server Protocol (JSON-RPC 2.0 sobre stdio, NX-023).
//! Provee diagnósticos en vivo (`NX100`–`NX600`), hover de tipos/efectos, autocompletado,
//! go-to-definition y formateo canónico.

use nex_mir::lower_and_check;
use nex_sema::{analyze, HirProgram};
use nex_syntax::{format_program, parse, Diagnostic, Span};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};

const MAX_LSP_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct LspServer {
    docs: HashMap<String, String>,
    shutdown_requested: bool,
}

impl LspServer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs the framed JSON-RPC 2.0 loop until EOF or `exit`.
    pub fn serve_io<R: BufRead, W: Write>(
        &mut self,
        reader: &mut R,
        writer: &mut W,
    ) -> Result<(), String> {
        while let Some(msg) = read_lsp_message(reader)? {
            let responses = self.handle_message(&msg);
            for resp in responses {
                write_lsp_message(writer, &resp)?;
            }
            if msg.get("method").and_then(|m| m.as_str()) == Some("exit") {
                break;
            }
        }
        Ok(())
    }

    /// Handles a single JSON-RPC message and returns zero or more outbound messages
    /// (responses and/or server notifications such as `publishDiagnostics`).
    pub fn handle_message(&mut self, msg: &Value) -> Vec<Value> {
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => {
                let result = json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "hoverProvider": true,
                        "definitionProvider": true,
                        "documentFormattingProvider": true,
                        "completionProvider": {
                            "triggerCharacters": [".", ":"]
                        }
                    },
                    "serverInfo": {
                        "name": "nexary-lsp",
                        "version": "0.1.0"
                    }
                });
                vec![json_response(id, result)]
            }
            "initialized" => Vec::new(),
            "shutdown" => {
                self.shutdown_requested = true;
                vec![json_response(id, Value::Null)]
            }
            "exit" => Vec::new(),
            "textDocument/didOpen" => {
                if let (Some(uri), Some(text)) = (
                    params.pointer("/textDocument/uri").and_then(|v| v.as_str()),
                    params
                        .pointer("/textDocument/text")
                        .and_then(|v| v.as_str()),
                ) {
                    self.docs.insert(uri.to_string(), text.to_string());
                    return vec![publish_diagnostics(uri, text)];
                }
                Vec::new()
            }
            "textDocument/didChange" => {
                if let (Some(uri), Some(text)) = (
                    params.pointer("/textDocument/uri").and_then(|v| v.as_str()),
                    params
                        .pointer("/contentChanges/0/text")
                        .and_then(|v| v.as_str()),
                ) {
                    self.docs.insert(uri.to_string(), text.to_string());
                    return vec![publish_diagnostics(uri, text)];
                }
                Vec::new()
            }
            "textDocument/didSave" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) {
                    if let Some(text) = self.docs.get(uri) {
                        return vec![publish_diagnostics(uri, text)];
                    }
                }
                Vec::new()
            }
            "textDocument/hover" => {
                let res = self.compute_hover(&params).unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "textDocument/completion" => {
                let res = self.compute_completion(&params);
                vec![json_response(id, res)]
            }
            "textDocument/definition" => {
                let res = self.compute_definition(&params).unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "textDocument/formatting" => {
                let res = self.compute_formatting(&params).unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            _ => {
                if let Some(req_id) = id {
                    vec![json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32601, "message": format!("method not found: {method}") }
                    })]
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn doc_and_word(&self, params: &Value) -> Option<(String, String, String)> {
        let uri = params.pointer("/textDocument/uri")?.as_str()?.to_string();
        let line = params.pointer("/position/line")?.as_u64()? as usize;
        let col = params.pointer("/position/character")?.as_u64()? as usize;
        let src = self.docs.get(&uri)?.clone();
        let word = word_at_position(&src, line, col)?;
        Some((uri, src, word))
    }

    fn compute_hover(&self, params: &Value) -> Option<Value> {
        let (_uri, src, word) = self.doc_and_word(params)?;
        let hir = compile_hir(&src).ok()?;

        for f in &hir.functions {
            if f.name == word {
                let effs: Vec<&str> = f.effects.effects.iter().map(|e| e.as_str()).collect();
                let sig = format!(
                    "fn {}(...) -> {} [effects: {}]",
                    f.name,
                    f.return_type.display_name(),
                    if effs.is_empty() {
                        "pure".to_string()
                    } else {
                        effs.join(", ")
                    }
                );
                return Some(json!({
                    "contents": { "kind": "markdown", "value": format!("```nex\n{sig}\n```") }
                }));
            }
        }
        for sym in &hir.symbols {
            if sym.name == word {
                let mut_str = if sym.mutable { "let mut" } else { "let" };
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!("```nex\n{mut_str} {}: {}\n```", sym.name, sym.ty.display_name())
                    }
                }));
            }
        }
        None
    }

    fn compute_completion(&self, params: &Value) -> Value {
        let mut items: Vec<Value> = [
            ("let", 14, "Declaración inmutable"),
            ("mut", 14, "Modificador mutable"),
            ("fn", 14, "Declaración de función"),
            ("struct", 14, "Declaración de estructura tipada"),
            ("enum", 14, "Tipo suma algebraico con match exhaustivo"),
            ("import", 14, "Importación segura de módulo .nex"),
            (
                "app",
                14,
                "Aplicación reactiva declarativa (state + on + view)",
            ),
            ("state", 14, "Estado reactivo dentro de bloque app"),
            ("on", 14, "Manejador de acción dentro de bloque app"),
            ("view", 14, "Vista UI declarativa pura (FR-03)"),
            ("capability", 14, "Declaración de capacidad Shield"),
            ("effects", 14, "Efectos estáticos de función"),
            ("if", 14, "Condicional"),
            ("else", 14, "Rama alternativa"),
            ("while", 14, "Bucle condicional"),
            ("for", 14, "Iteración acotada for x in coleccion"),
            ("in", 14, "Cláusula de iteración en for"),
            ("break", 14, "Finaliza el bucle actual"),
            ("continue", 14, "Salta a la siguiente iteración del bucle"),
            (
                "map",
                14,
                "Literal de mapa ordenado determinista map { k: v }",
            ),
            ("match", 14, "Coincidencia de patrones exhaustiva"),
            ("return", 14, "Retorno de función"),
            (
                "test",
                14,
                "Bloque de prueba unitaria integrada test \"nombre\" { ... }",
            ),
            ("print", 3, "Salida estándar (efecto io)"),
            (
                "assert",
                3,
                "Aserción booleana en tiempo de ejecución / tests",
            ),
            ("assert_eq", 3, "Aserción de igualdad estructural"),
            ("len", 3, "Longitud en i64 de List, Map o String"),
            (
                "to_string",
                3,
                "Convierte i64, f64, bool, String o enum a String",
            ),
            ("abs", 3, "Valor absoluto checked (i64/f64)"),
            ("min", 3, "Mínimo entre dos i64 o f64"),
            ("max", 3, "Máximo entre dos i64 o f64"),
            (
                "contains",
                3,
                "Comprueba subcadena en String o clave en Map<String, i64>",
            ),
            ("trim", 3, "Elimina espacios iniciales y finales de String"),
            ("to_upper", 3, "Convierte String a mayúsculas UTF-8"),
            ("to_lower", 3, "Convierte String a minúsculas UTF-8"),
            (
                "db_put",
                3,
                "Persiste (String, i64) en SQLite bajo capability fs",
            ),
            (
                "db_get",
                3,
                "Consulta Option<i64> en SQLite bajo capability fs",
            ),
            (
                "http_status",
                3,
                "Consulta HTTP/TLS 1.3 -> Result<i64, String> bajo capability net",
            ),
            ("i64", 25, "Entero checked de 64 bits"),
            ("f64", 25, "Flotante IEEE-754 binary64 (sin fast-math)"),
            ("Float", 25, "Alias de f64 IEEE-754 binary64"),
            ("bool", 25, "Booleano"),
            ("String", 25, "Cadena UTF-8 con ownership afín"),
            ("Option", 25, "Valor opcional algebraico Option<i64>"),
            ("Result", 25, "Resultado tipado Result<i64, String>"),
            (
                "List",
                25,
                "Colección acotada List<i64> / List<String> con índices comprobados",
            ),
            (
                "Map",
                25,
                "Mapa ordenado determinista Map<String, i64> con consultas Option<i64>",
            ),
        ]
        .into_iter()
        .map(|(label, kind, detail)| json!({ "label": label, "kind": kind, "detail": detail }))
        .collect();

        if let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) {
            if let Some(src) = self.docs.get(uri) {
                if let Ok(hir) = compile_hir(src) {
                    for f in &hir.functions {
                        items.push(json!({
                            "label": f.name,
                            "kind": 3,
                            "detail": format!("-> {}", f.return_type.display_name())
                        }));
                    }
                    for s in &hir.symbols {
                        items.push(json!({
                            "label": s.name,
                            "kind": 6,
                            "detail": s.ty.display_name()
                        }));
                    }
                }
            }
        }
        Value::Array(items)
    }

    fn compute_definition(&self, params: &Value) -> Option<Value> {
        let (uri, src, word) = self.doc_and_word(params)?;
        let hir = compile_hir(&src).ok()?;

        for f in &hir.functions {
            if f.name == word {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(f.span)
                }));
            }
        }
        for s in &hir.symbols {
            if s.name == word {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(s.span)
                }));
            }
        }
        None
    }

    fn compute_formatting(&self, params: &Value) -> Option<Value> {
        let uri = params.pointer("/textDocument/uri")?.as_str()?;
        let src = self.docs.get(uri)?;
        let ast = parse(src).ok()?;
        let formatted = format_program(&ast);
        let line_count = src.lines().count() as u32;
        Some(json!([{
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": line_count + 1, "character": 0 }
            },
            "newText": formatted
        }]))
    }
}

fn compile_hir(src: &str) -> Result<HirProgram, Diagnostic> {
    let ast = parse(src)?;
    analyze(&ast)
}

fn check_diagnostics(src: &str) -> Vec<Diagnostic> {
    let ast = match parse(src) {
        Ok(a) => a,
        Err(d) => return vec![d],
    };
    let hir = match analyze(&ast) {
        Ok(h) => h,
        Err(d) => return vec![d],
    };
    if let Err(d) = lower_and_check(&hir) {
        return vec![d];
    }
    Vec::new()
}

fn publish_diagnostics(uri: &str, src: &str) -> Value {
    let diags: Vec<Value> = check_diagnostics(src)
        .into_iter()
        .map(|d| {
            json!({
                "range": span_to_lsp_range(d.span),
                "severity": 1,
                "code": d.code,
                "source": "nexary",
                "message": d.message
            })
        })
        .collect();
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "diagnostics": diags
        }
    })
}

fn span_to_lsp_range(span: Span) -> Value {
    let line = span.line.saturating_sub(1);
    let start_col = span.col.saturating_sub(1);
    let len = span.end.saturating_sub(span.start).max(1);
    json!({
        "start": { "line": line, "character": start_col },
        "end": { "line": line, "character": start_col + len }
    })
}

fn word_at_position(src: &str, line: usize, col: usize) -> Option<String> {
    let target_line = src.lines().nth(line)?;
    let bytes = target_line.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let idx = col.min(bytes.len().saturating_sub(1));
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    if !is_id(bytes[idx]) {
        return None;
    }
    let mut start = idx;
    while start > 0 && is_id(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = idx + 1;
    while end < bytes.len() && is_id(bytes[end]) {
        end += 1;
    }
    Some(target_line[start..end].to_string())
}

fn json_response(id: Option<Value>, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "result": result
    })
}

pub fn read_lsp_message<R: BufRead>(reader: &mut R) -> Result<Option<Value>, String> {
    let mut content_length: Option<usize> = None;
    let mut header = String::new();
    loop {
        header.clear();
        let n = reader.read_line(&mut header).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = header.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            let len: usize = rest
                .trim()
                .parse()
                .map_err(|_| "Content-Length inválido".to_string())?;
            if len > MAX_LSP_MESSAGE_BYTES {
                return Err("mensaje LSP excede tamaño máximo".to_string());
            }
            content_length = Some(len);
        }
    }
    let Some(len) = content_length else {
        return Ok(None);
    };
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).map_err(|e| e.to_string())?;
    let val: Value = serde_json::from_slice(&buf).map_err(|e| e.to_string())?;
    Ok(Some(val))
}

pub fn write_lsp_message<W: Write>(writer: &mut W, msg: &Value) -> Result<(), String> {
    let body = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer
        .write_all(header.as_bytes())
        .map_err(|e| e.to_string())?;
    writer.write_all(&body).map_err(|e| e.to_string())?;
    writer.flush().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(msg: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        write_lsp_message(&mut out, msg).expect("frame");
        out
    }

    #[test]
    fn lsp_lifecycle_diagnostics_hover_completion_definition_and_format() {
        let uri = "file:///demo.nex";
        let valid_src =
            "fn add(a: i64, b: i64) -> i64 {\nreturn a+b;\n}\nlet total=add(1,2);\nprint(total);\n";

        let mut input = Vec::new();
        input.extend(frame(
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        ));
        input.extend(frame(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":valid_src}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":3,"character":4}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/definition",
            "params":{"textDocument":{"uri":uri},"position":{"line":4,"character":7}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/completion",
            "params":{"textDocument":{"uri":uri},"position":{"line":4,"character":0}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/formatting",
            "params":{"textDocument":{"uri":uri}}
        })));
        input.extend(frame(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didChange",
            "params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":"print(true + 1);"}]}
        })));
        input.extend(frame(&json!({"jsonrpc":"2.0","id":6,"method":"shutdown"})));
        input.extend(frame(&json!({"jsonrpc":"2.0","method":"exit"})));

        let mut reader = Cursor::new(input);
        let mut output = Vec::new();
        let mut server = LspServer::new();
        server.serve_io(&mut reader, &mut output).expect("serve");

        // Decode all outbound LSP frames
        let mut out_reader = Cursor::new(output);
        let mut messages = Vec::new();
        while let Some(m) = read_lsp_message(&mut out_reader).expect("read out") {
            messages.push(m);
        }

        // 1. initialize response
        assert_eq!(messages[0]["id"], 1);
        assert_eq!(messages[0]["result"]["capabilities"]["hoverProvider"], true);
        // 2. didOpen clean diagnostics
        assert_eq!(messages[1]["method"], "textDocument/publishDiagnostics");
        assert_eq!(
            messages[1]["params"]["diagnostics"]
                .as_array()
                .map(|a| a.len()),
            Some(0)
        );
        // 3. hover on `total` shows `let total: i64`
        assert!(messages[2]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("let total: i64"));
        // 4. definition of `total` points to line 3
        assert_eq!(messages[3]["result"]["range"]["start"]["line"], 3);
        // 5. completion includes `add` and `total`
        let comp = messages[4]["result"].as_array().expect("comp");
        assert!(comp.iter().any(|c| c["label"] == "add"));
        assert!(comp.iter().any(|c| c["label"] == "total"));
        // 6. formatting returns canonical code
        assert!(messages[5]["result"][0]["newText"]
            .as_str()
            .unwrap_or("")
            .contains("let total = add(1, 2);"));
        // 7. didChange with type error emits NX300 diagnostic
        assert_eq!(messages[6]["params"]["diagnostics"][0]["code"], "NX300");
    }
}
