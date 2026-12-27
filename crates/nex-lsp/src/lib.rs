#![forbid(unsafe_code)]

//! `nex-lsp`: Servidor Language Server Protocol (JSON-RPC 2.0 sobre stdio, NX-023).
//! Provee diagnósticos en vivo (`NX100`–`NX600`), hover de tipos/efectos/stdlib, autocompletado,
//! go-to-definition, referencias (`references`), renombrado seguro (`rename`), pistas de tipo
//! (`inlayHint`), símbolos de documento (`documentSymbol`), acciones rápidas (`codeAction`)
//! y formateo canónico.

use nex_mir::lower_and_check;
use nex_sema::{analyze, HirProgram, TypeId};
use nex_syntax::{format_program, parse, Block, Diagnostic, Span, Stmt, StmtKind};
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
                        "referencesProvider": true,
                        "renameProvider": true,
                        "inlayHintProvider": true,
                        "documentSymbolProvider": true,
                        "codeActionProvider": true,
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
            "textDocument/references" => {
                let res = self.compute_references(&params);
                vec![json_response(id, res)]
            }
            "textDocument/rename" => match self.compute_rename(&params) {
                Ok(res) => vec![json_response(id, res)],
                Err(msg) => vec![json!({
                    "jsonrpc": "2.0",
                    "id": id.unwrap_or(Value::Null),
                    "error": { "code": -32602, "message": msg }
                })],
            },
            "textDocument/inlayHint" => {
                let res = self.compute_inlay_hints(&params);
                vec![json_response(id, res)]
            }
            "textDocument/documentSymbol" => {
                let res = self.compute_document_symbols(&params);
                vec![json_response(id, res)]
            }
            "textDocument/codeAction" => {
                let res = self.compute_code_actions(&params);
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

        if let Some(doc) = builtin_hover_doc(&word) {
            return Some(json!({
                "contents": { "kind": "markdown", "value": doc }
            }));
        }

        let hir = compile_hir(&src).ok()?;

        for f in &hir.functions {
            if f.name == word {
                let effs: Vec<&str> = f.effects.effects.iter().map(|e| e.as_str()).collect();
                let sig = format!(
                    "fn {}(...) -> {} [effects: {}]",
                    f.name,
                    format_hir_type(f.return_type, &hir),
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
        for st in &hir.structs {
            if st.name == word {
                let fields: Vec<String> = st
                    .fields
                    .iter()
                    .map(|(n, t)| format!("  {n}: {}", t.display_name()))
                    .collect();
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!("```nex\nstruct {} {{\n{}\n}}\n```", st.name, fields.join(",\n"))
                    }
                }));
            }
        }
        for en in &hir.enums {
            if en.name == word {
                let vars: Vec<String> = en
                    .variants
                    .iter()
                    .map(|v| match v.payload {
                        Some(p) => format!("  {}({})", v.name, p.display_name()),
                        None => format!("  {}", v.name),
                    })
                    .collect();
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!("```nex\nenum {} {{\n{}\n}}\n```", en.name, vars.join(",\n"))
                    }
                }));
            }
        }
        for app in &hir.apps {
            if app.name == word {
                let states: Vec<String> = app
                    .states
                    .iter()
                    .map(|s| format!("  state {}: {}", s.name, s.ty.display_name()))
                    .collect();
                let actions: Vec<String> = app
                    .handlers
                    .iter()
                    .map(|h| format!("\"{}\"", h.action_id))
                    .collect();
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!(
                            "```nex\napp {} {{\n{}\n}}\n```\nAcciones: {}",
                            app.name,
                            states.join(";\n"),
                            if actions.is_empty() { "(ninguna)".to_string() } else { actions.join(", ") }
                        )
                    }
                }));
            }
        }
        for sym in &hir.symbols {
            if sym.name == word {
                let mut_str = if sym.mutable { "let mut" } else { "let" };
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!("```nex\n{mut_str} {}: {}\n```", sym.name, format_hir_type(sym.ty, &hir))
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
            (
                "inout",
                14,
                "Parámetro mutable exclusivo sin anotaciones de lifetime (MVS)",
            ),
            ("fn", 14, "Declaración de función"),
            (
                "struct",
                14,
                "Declaración de estructura tipada (soporta genéricos <T>)",
            ),
            (
                "enum",
                14,
                "Tipo suma algebraico con match exhaustivo (soporta genéricos <T>)",
            ),
            ("trait", 14, "Interfaz estática con despacho cero-overhead"),
            (
                "impl",
                14,
                "Bloque de métodos estáticos impl[<T>] [Trait for] Type[<T>]",
            ),
            ("self", 14, "Receptor actual dentro de método impl"),
            (
                "requires",
                14,
                "Precondición pura verificada en contrato de función",
            ),
            (
                "ensures",
                14,
                "Postcondición pura sobre result verificada al retornar",
            ),
            (
                "invariant",
                14,
                "Invariante inductivo de bucle while probado universalmente y verificado en ejecución",
            ),
            ("import", 14, "Importación segura de módulo .nex"),
            (
                "app",
                14,
                "Aplicación reactiva declarativa (state + on + view)",
            ),
            ("state", 14, "Estado reactivo dentro de bloque app"),
            ("on", 14, "Manejador de acción dentro de bloque app"),
            ("view", 14, "Vista UI declarativa pura (FR-03)"),
            (
                "row",
                14,
                "Contenedor horizontal Flexbox dentro de bloque view",
            ),
            (
                "card",
                14,
                "Tarjeta visual agrupada card(título) { ... } dentro de view",
            ),
            (
                "badge",
                3,
                "Insignia de estado badge(etiqueta) dentro de view",
            ),
            (
                "divider",
                3,
                "Separador horizontal divider() dentro de view",
            ),
            (
                "progress",
                3,
                "Barra de progreso accesible progress(etiqueta, porcentaje_0_100)",
            ),
            (
                "heading",
                3,
                "Encabezado declarativo heading(texto) dentro de view",
            ),
            ("text", 3, "Etiqueta declarativa text(valor) dentro de view"),
            (
                "button",
                3,
                "Botón declarativo button(etiqueta, accion_id) dentro de view",
            ),
            (
                "input",
                3,
                "Campo de entrada IME input(etiqueta, placeholder, id) en view",
            ),
            (
                "input_value",
                3,
                "Lee el texto actual de un campo input(id) dentro de un bloque app",
            ),
            (
                "clear_input",
                3,
                "Limpia el texto de un campo input(id) dentro de un manejador on",
            ),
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
            (
                "scope",
                14,
                "Bloque de concurrencia estructurada (join garantizado al salir)",
            ),
            (
                "spawn",
                14,
                "Tarea concurrente dentro de scope sin carreras de datos (NX400)",
            ),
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
            ("split", 3, "Divide String por separador -> List<String>"),
            ("join", 3, "Une List<String> con separador -> String"),
            (
                "replace",
                3,
                "Reemplaza todas las ocurrencias en String -> String",
            ),
            (
                "append",
                3,
                "Devuelve una nueva List<i64> o List<String> con el elemento añadido",
            ),
            (
                "sort",
                3,
                "Devuelve copia ordenada determinista de List<i64> o List<String>",
            ),
            (
                "reverse",
                3,
                "Devuelve copia invertida de List<i64> o List<String>",
            ),
            ("starts_with", 3, "Comprueba prefijo en String -> bool"),
            ("ends_with", 3, "Comprueba sufijo en String -> bool"),
            ("parse_i64", 3, "Parsea String a Result<i64, String>"),
            (
                "list_map",
                3,
                "Transforma una lista aplicando closure |x| expr",
            ),
            (
                "list_filter",
                3,
                "Filtra una lista aplicando predicado |x| bool",
            ),
            (
                "list_fold",
                3,
                "Reduce una lista con acumulador (lista, init, |acc, x| expr)",
            ),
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
            (
                "channel",
                3,
                "Crea un canal acotado tipado Channel<i64> o Channel<String>",
            ),
            (
                "channel_str",
                3,
                "Crea un canal acotado tipado Channel<String> con backpressure",
            ),
            (
                "chan_send",
                3,
                "Envía un valor al canal acotado Channel<T> -> bool",
            ),
            (
                "chan_recv",
                3,
                "Recibe Option<T> desde Channel<T> (None al cerrar y vaciar)",
            ),
            (
                "chan_try_recv",
                3,
                "Intenta recibir Option<T> sin bloquear desde Channel<T>",
            ),
            (
                "chan_len",
                3,
                "Devuelve la cantidad de mensajes pendientes en Channel<T> -> i64",
            ),
            (
                "chan_is_closed",
                3,
                "Indica si Channel<T> fue cerrado -> bool",
            ),
            (
                "chan_close",
                3,
                "Cierra un Channel<T> despertando receptores pendientes",
            ),
            (
                "cancel_token",
                3,
                "Crea un token raíz de cancelación cooperativa CancelToken",
            ),
            (
                "cancel_child",
                3,
                "Crea un CancelToken hijo jerárquico enlazado a un token padre",
            ),
            (
                "cancel",
                3,
                "Señala cancelación atómica sobre un CancelToken y sus descendientes",
            ),
            (
                "is_cancelled",
                3,
                "Consulta si el CancelToken o algún ancestro fue cancelado -> bool",
            ),
            ("bytes_new", 3, "Crea un buffer binario vacío Bytes"),
            (
                "bytes_from_str",
                3,
                "Convierte String UTF-8 a Bytes inmutable/afín",
            ),
            (
                "bytes_to_str",
                3,
                "Decodifica Bytes UTF-8 estricto -> Result<String, String>",
            ),
            (
                "bytes_to_hex",
                3,
                "Codifica Bytes en cadena hexadecimal minúscula",
            ),
            (
                "bytes_push",
                3,
                "Devuelve copia de Bytes añadiendo byte comprobado 0..=255",
            ),
            (
                "bytes_get",
                3,
                "Lee byte en índice i64 como Option<i64> sin panic",
            ),
            (
                "bytes_slice",
                3,
                "Devuelve sub-rango comprobado Bytes[start..end]",
            ),
            ("bytes_concat", 3, "Concatena dos buffers Bytes"),
            (
                "bytes_xor",
                3,
                "XOR byte a byte entre dos Bytes de igual longitud",
            ),
            (
                "sha256_hex",
                3,
                "Digest FIPS 180-4 SHA-256 puro en hexadecimal (String o Bytes)",
            ),
            ("bit_and", 3, "AND bit a bit sobre i64"),
            ("bit_or", 3, "OR bit a bit sobre i64"),
            ("bit_xor", 3, "XOR bit a bit sobre i64"),
            (
                "shl",
                3,
                "Desplazamiento izquierdo i64 comprobado (shift en 0..=63)",
            ),
            (
                "shr",
                3,
                "Desplazamiento derecho lógico i64 comprobado (shift en 0..=63)",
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
            (
                "Channel",
                25,
                "Canal concurrente acotado Channel<i64> para paso de mensajes seguro",
            ),
            (
                "Bytes",
                25,
                "Buffer binario seguro de bytes (Vec<u8>) con comprobación de límites",
            ),
        ]
        .into_iter()
        .map(|(label, kind, detail)| json!({ "label": label, "kind": kind, "detail": detail }))
        .collect();

        if let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) {
            if let Some(src) = self.docs.get(uri) {
                if let Ok(hir) = compile_hir(src) {
                    for st in &hir.structs {
                        items.push(json!({
                            "label": st.name,
                            "kind": 22,
                            "detail": "struct"
                        }));
                    }
                    for en in &hir.enums {
                        items.push(json!({
                            "label": en.name,
                            "kind": 13,
                            "detail": "enum"
                        }));
                    }
                    for app in &hir.apps {
                        items.push(json!({
                            "label": app.name,
                            "kind": 7,
                            "detail": "app"
                        }));
                    }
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

        for st in &hir.structs {
            if st.name == word {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(st.span)
                }));
            }
        }
        for en in &hir.enums {
            if en.name == word {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(en.span)
                }));
            }
        }
        for app in &hir.apps {
            if app.name == word {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(app.span)
                }));
            }
        }
        for v in &hir.views {
            if v.name == word {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(v.span)
                }));
            }
        }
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

    fn compute_references(&self, params: &Value) -> Value {
        let Some((uri, src, word)) = self.doc_and_word(params) else {
            return Value::Array(Vec::new());
        };
        if is_reserved_keyword(&word) {
            return Value::Array(Vec::new());
        }
        let include_decl = params
            .pointer("/context/includeDeclaration")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let decl_line = if !include_decl {
            self.compute_definition(params)
                .and_then(|d| d.pointer("/range/start/line").and_then(|v| v.as_u64()))
                .map(|l| l as usize)
        } else {
            None
        };

        let mut locs = Vec::new();
        for (line, start_col, end_col) in find_identifier_ranges(&src, &word) {
            if decl_line == Some(line) && !include_decl {
                continue;
            }
            locs.push(json!({
                "uri": uri,
                "range": {
                    "start": { "line": line, "character": start_col },
                    "end": { "line": line, "character": end_col }
                }
            }));
        }
        Value::Array(locs)
    }

    fn compute_rename(&self, params: &Value) -> Result<Value, String> {
        let Some(new_name) = params.pointer("/newName").and_then(|v| v.as_str()) else {
            return Err("falta parámetro 'newName' en textDocument/rename".to_string());
        };
        if !is_valid_rename_ident(new_name) {
            return Err(format!(
                "nombre de identificador inválido o palabra reservada para rename: '{new_name}'"
            ));
        }
        let Some((uri, src, word)) = self.doc_and_word(params) else {
            return Ok(Value::Null);
        };
        if is_reserved_keyword(&word) {
            return Err(format!("no se puede renombrar palabra reservada '{word}'"));
        }
        let edits: Vec<Value> = find_identifier_ranges(&src, &word)
            .into_iter()
            .map(|(line, start_col, end_col)| {
                json!({
                    "range": {
                        "start": { "line": line, "character": start_col },
                        "end": { "line": line, "character": end_col }
                    },
                    "newText": new_name
                })
            })
            .collect();
        if edits.is_empty() {
            return Ok(Value::Null);
        }
        Ok(json!({
            "changes": {
                uri: edits
            }
        }))
    }

    fn compute_inlay_hints(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return Value::Array(Vec::new());
        };
        let Some(src) = self.docs.get(uri) else {
            return Value::Array(Vec::new());
        };
        let Ok(ast) = parse(src) else {
            return Value::Array(Vec::new());
        };
        let Ok(hir) = analyze(&ast) else {
            return Value::Array(Vec::new());
        };

        let range_start = params
            .pointer("/range/start/line")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);
        let range_end = params
            .pointer("/range/end/line")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize);

        let mut unannotated = Vec::new();
        collect_unannotated_lets_stmts(&ast.statements, &mut unannotated);
        for f in &ast.functions {
            collect_unannotated_lets_block(&f.body, &mut unannotated);
        }
        for imp in &ast.impls {
            for m in &imp.methods {
                collect_unannotated_lets_block(&m.body, &mut unannotated);
            }
        }
        for app in &ast.apps {
            for h in &app.handlers {
                collect_unannotated_lets_block(&h.body, &mut unannotated);
            }
        }
        for t in &ast.tests {
            collect_unannotated_lets_block(&t.body, &mut unannotated);
        }

        let lines: Vec<&str> = src.lines().collect();
        let mut hints = Vec::new();
        for (name, stmt_span) in unannotated {
            let line_idx = stmt_span.line.saturating_sub(1);
            if let Some(rs) = range_start {
                if line_idx < rs {
                    continue;
                }
            }
            if let Some(re) = range_end {
                if line_idx > re {
                    continue;
                }
            }
            let Some(sym) = hir
                .symbols
                .iter()
                .find(|s| s.name == name && s.span.line == stmt_span.line)
                .or_else(|| hir.symbols.iter().find(|s| s.name == name))
            else {
                continue;
            };
            let Some(line_text) = lines.get(line_idx) else {
                continue;
            };
            let search_from = stmt_span.col.saturating_sub(1).min(line_text.len());
            let Some(end_col) = find_let_binding_end_col(line_text, search_from, &name) else {
                continue;
            };
            hints.push(json!({
                "position": { "line": line_idx, "character": end_col },
                "label": format!(": {}", format_hir_type(sym.ty, &hir)),
                "kind": 1,
                "paddingLeft": false,
                "paddingRight": false
            }));
        }
        Value::Array(hints)
    }

    fn compute_document_symbols(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return Value::Array(Vec::new());
        };
        let Some(src) = self.docs.get(uri) else {
            return Value::Array(Vec::new());
        };
        let Ok(ast) = parse(src) else {
            return Value::Array(Vec::new());
        };

        let mut symbols = Vec::new();
        for st in &ast.structs {
            let r = span_to_lsp_range(st.span);
            symbols.push(json!({
                "name": st.name,
                "kind": 23,
                "range": r,
                "selectionRange": r
            }));
        }
        for en in &ast.enums {
            let r = span_to_lsp_range(en.span);
            let children: Vec<Value> = en
                .variants
                .iter()
                .map(|v| {
                    let vr = span_to_lsp_range(v.span);
                    json!({
                        "name": v.name,
                        "kind": 22,
                        "range": vr,
                        "selectionRange": vr
                    })
                })
                .collect();
            symbols.push(json!({
                "name": en.name,
                "kind": 10,
                "range": r,
                "selectionRange": r,
                "children": children
            }));
        }
        for tr in &ast.traits {
            let r = span_to_lsp_range(tr.span);
            let children: Vec<Value> = tr
                .methods
                .iter()
                .map(|m| {
                    let mr = span_to_lsp_range(m.span);
                    json!({
                        "name": m.name,
                        "kind": 6,
                        "range": mr,
                        "selectionRange": mr
                    })
                })
                .collect();
            symbols.push(json!({
                "name": tr.name,
                "kind": 11,
                "range": r,
                "selectionRange": r,
                "children": children
            }));
        }
        for imp in &ast.impls {
            let r = span_to_lsp_range(imp.span);
            let children: Vec<Value> = imp
                .methods
                .iter()
                .map(|m| {
                    let mr = span_to_lsp_range(m.span);
                    json!({
                        "name": m.name,
                        "kind": 6,
                        "range": mr,
                        "selectionRange": mr
                    })
                })
                .collect();
            let title = match &imp.trait_name {
                Some(tr) => format!("impl {tr} for {}", imp.target_type),
                None => format!("impl {}", imp.target_type),
            };
            symbols.push(json!({
                "name": title,
                "kind": 5,
                "range": r,
                "selectionRange": r,
                "children": children
            }));
        }
        for f in &ast.functions {
            let r = span_to_lsp_range(f.span);
            symbols.push(json!({
                "name": f.name,
                "kind": 12,
                "range": r,
                "selectionRange": r
            }));
        }
        for v in &ast.views {
            let r = span_to_lsp_range(v.span);
            symbols.push(json!({
                "name": format!("view {}", v.name),
                "kind": 5,
                "range": r,
                "selectionRange": r
            }));
        }
        for app in &ast.apps {
            let r = span_to_lsp_range(app.span);
            let mut children = Vec::new();
            for st in &app.states {
                let sr = span_to_lsp_range(st.span);
                children.push(json!({
                    "name": format!("state {}", st.name),
                    "kind": 8,
                    "range": sr,
                    "selectionRange": sr
                }));
            }
            for h in &app.handlers {
                let hr = span_to_lsp_range(h.span);
                children.push(json!({
                    "name": format!("on \"{}\"", h.action_id),
                    "kind": 6,
                    "range": hr,
                    "selectionRange": hr
                }));
            }
            symbols.push(json!({
                "name": app.name,
                "kind": 5,
                "range": r,
                "selectionRange": r,
                "children": children
            }));
        }
        for t in &ast.tests {
            let r = span_to_lsp_range(t.span);
            symbols.push(json!({
                "name": format!("test \"{}\"", t.name),
                "kind": 12,
                "range": r,
                "selectionRange": r
            }));
        }
        Value::Array(symbols)
    }

    fn compute_code_actions(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return Value::Array(Vec::new());
        };
        let Some(src) = self.docs.get(uri) else {
            return Value::Array(Vec::new());
        };

        let mut actions = Vec::new();
        let diags = check_diagnostics(src);
        let insert_top = json!({
            "start": { "line": 0, "character": 0 },
            "end": { "line": 0, "character": 0 }
        });

        for d in &diags {
            if d.code == "NX500" && d.message.contains("'fs'") && !src.contains("capability fs;") {
                actions.push(json!({
                    "title": "Declarar 'capability fs;' en el encabezado",
                    "kind": "quickfix",
                    "edit": {
                        "changes": {
                            uri: [{ "range": insert_top, "newText": "capability fs;\n" }]
                        }
                    }
                }));
            }
            if d.code == "NX500" && d.message.contains("'net'") && !src.contains("capability net;")
            {
                actions.push(json!({
                    "title": "Declarar 'capability net;' en el encabezado",
                    "kind": "quickfix",
                    "edit": {
                        "changes": {
                            uri: [{ "range": insert_top, "newText": "capability net;\n" }]
                        }
                    }
                }));
            }
        }

        if let Ok(ast) = parse(src) {
            let formatted = format_program(&ast);
            if formatted != *src {
                let line_count = src.lines().count() as u32;
                actions.push(json!({
                    "title": "Formatear documento NEXARY",
                    "kind": "source.formatDocument",
                    "edit": {
                        "changes": {
                            uri: [{
                                "range": {
                                    "start": { "line": 0, "character": 0 },
                                    "end": { "line": line_count + 1, "character": 0 }
                                },
                                "newText": formatted
                            }]
                        }
                    }
                }));
            }
        }

        Value::Array(actions)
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

fn builtin_hover_doc(word: &str) -> Option<&'static str> {
    match word {
        "split" => Some("```nex\nfn split(s: String, sep: String) -> List<String> [pure]\n```\nDivide una cadena UTF-8 usando el separador exacto."),
        "join" => Some("```nex\nfn join(xs: List<String>, sep: String) -> String [pure]\n```\nUne los elementos de una lista con el separador indicado."),
        "replace" => Some("```nex\nfn replace(s: String, from: String, to: String) -> String [pure]\n```\nReemplaza todas las ocurrencias de `from` por `to`."),
        "append" => Some("```nex\nfn append(xs: List<T>, elem: T) -> List<T> [pure]\n```\nDevuelve una nueva lista (`List<i64>` o `List<String>`) con `elem` añadido al final."),
        "contains" => Some("```nex\nfn contains(target: String | Map<String, i64>, needle: String) -> bool [pure]\n```\nVerifica si existe una subcadena en `String` o una clave en `Map<String, i64>`."),
        "trim" => Some("```nex\nfn trim(s: String) -> String [pure]\n```\nElimina espacios en blanco iniciales y finales."),
        "to_upper" => Some("```nex\nfn to_upper(s: String) -> String [pure]\n```\nConvierte la cadena a mayúsculas UTF-8."),
        "to_lower" => Some("```nex\nfn to_lower(s: String) -> String [pure]\n```\nConvierte la cadena a minúsculas UTF-8."),
        "to_string" => Some("```nex\nfn to_string(value: i64 | f64 | bool | String | enum) -> String [pure]\n```\nConvierte valores primitivos o enums a representación textual determinista."),
        "abs" => Some("```nex\nfn abs(n: i64 | f64) -> i64 | f64 [pure]\n```\nValor absoluto checked para `i64` o IEEE-754 para `f64`."),
        "min" => Some("```nex\nfn min(a: T, b: T) -> T [pure]\n```\nMínimo entre dos valores homogéneos `i64` o `f64`."),
        "max" => Some("```nex\nfn max(a: T, b: T) -> T [pure]\n```\nMáximo entre dos valores homogéneos `i64` o `f64`."),
        "len" => Some("```nex\nfn len(col: List<T> | Map<String, i64> | String) -> i64 [pure]\n```\nDevuelve la longitud de la colección o cadena en `i64`."),
        "db_put" => Some("```nex\nfn db_put(key: String, value: i64) -> i64 [effects: fs]\n```\nPersiste `(key, value)` en SQLite bajo `capability fs` y `FileGrant` de Shield."),
        "db_get" => Some("```nex\nfn db_get(key: String) -> Option<i64> [effects: fs]\n```\nLee `Option<i64>` desde SQLite bajo `capability fs`."),
        "http_status" => Some("```nex\nfn http_status(url: String) -> Result<i64, String> [effects: net]\n```\nEjecuta solicitud HTTPS/TLS 1.3 bajo `capability net` y `NetworkGrant`."),
        "row" => Some("```nex\nrow { ... }\n```\nContenedor Flexbox horizontal declarativo dentro de bloques `view` (layout `taffy`)."),
        "card" => Some("```nex\ncard(título) { ... }\n```\nContenedor visual con borde y rol accesible `Role::Group` en bloques `view`."),
        "badge" => Some("```nex\nbadge(etiqueta);\n```\nInsignia visual compacta para estados dentro de bloques `view`."),
        "divider" => Some("```nex\ndivider();\n```\nSeparador horizontal declarativo dentro de bloques `view`."),
        "progress" => Some("```nex\nprogress(etiqueta, porcentaje);\n```\nBarra de progreso accesible (`0..=100`, `Role::ProgressIndicator`) renderizada en CPU y GPU."),
        "heading" => Some("```nex\nheading(expr);\n```\nNodo UI declarativo de encabezado accesible (`Role::Heading`)."),
        "text" => Some("```nex\ntext(expr);\n```\nNodo UI declarativo de texto accesible (`Role::Label`)."),
        "button" => Some("```nex\nbutton(label, action_id);\n```\nBotón interactivo accesible que dispara `on \"<action_id>\"`."),
        "input" => Some("```nex\ninput(label, placeholder, input_id);\n```\nCampo de texto con soporte IME UTF-8 y foco por teclado."),
        "input_value" => Some("```nex\nfn input_value(input_id: String) -> String [pure in app]\n```\nLee el texto actual del campo `input` identificado por `input_id` dentro de un bloque `app`."),
        "clear_input" => Some("```nex\nfn clear_input(input_id: String) [handler-only]\n```\nLimpia el contenido del campo `input` tras procesarlo en un manejador `on`."),
        "impl" => Some("```nex\nimpl [Trait for] TypeName { fn method(self, ...) -> Ret { ... } }\n```\nDefine métodos con despacho estático cero-overhead para `struct` o `enum`."),
        "trait" => Some("```nex\ntrait Name { fn method(self, ...) -> Ret; }\n```\nDefine una interfaz estática comprobada en compilación para cotas genéricas `<T: Name>`."),
        "requires" => Some("```nex\nrequires(condición_booleana_pura)\n```\nPrecondición de contrato verificada en MIR, Rust AOT y WebAssembly (`NX300`)."),
        "ensures" => Some("```nex\nensures(condición_sobre_result)\n```\nPostcondición de contrato verificada antes de cada retorno en MIR, Rust AOT y WebAssembly."),
        "invariant" => Some("```nex\nwhile cond invariant(condición_pura) { ... }\n```\nInvariante inductivo de bucle `while`: probado universalmente por inducción relacional en `nex-verify` y comprobado en ejecución en MIR, Rust AOT, Cranelift y Wasm."),
        "list_map" => Some("```nex\nfn list_map(xs: List<T>, |x| expr) -> List<U> [pure]\n```\nAplica un closure a cada elemento sin mutar la lista original."),
        "list_filter" => Some("```nex\nfn list_filter(xs: List<T>, |x| pred) -> List<T> [pure]\n```\nConserva solo los elementos que satisfacen el predicado booleano."),
        "list_fold" => Some("```nex\nfn list_fold(xs: List<T>, init: A, |acc, x| expr) -> A [pure]\n```\nReduce una lista de izquierda a derecha de forma determinista."),
        "sort" => Some("```nex\nfn sort(xs: List<T>) -> List<T> [pure]\n```\nDevuelve una copia ordenada ascendentemente."),
        "reverse" => Some("```nex\nfn reverse(xs: List<T>) -> List<T> [pure]\n```\nDevuelve una copia con los elementos invertidos."),
        "starts_with" => Some("```nex\nfn starts_with(s: String, prefix: String) -> bool [pure]\n```\nComprueba si `s` comienza con `prefix`."),
        "ends_with" => Some("```nex\nfn ends_with(s: String, suffix: String) -> bool [pure]\n```\nComprueba si `s` termina con `suffix`."),
        "parse_i64" => Some("```nex\nfn parse_i64(s: String) -> Result<i64, String> [pure]\n```\nParsea un entero decimal de 64 bits con error tipado (compatible con `?`)."),
        "inout" => Some("```nex\nfn mutate(inout target: T) { ... } // llamada: mutate(inout x)\n```\nSemántica de valores mutables (MVS): préstamo mutable exclusivo sin anotaciones de lifetime, con verificación estática anti-alias `NX400`."),
        "scope" => Some("```nex\nscope { spawn { ... } }\n```\nConcurrencia estructurada: todas las tareas `spawn` finalizan (`std::thread::scope`) antes de salir del bloque."),
        "spawn" => Some("```nex\nspawn { ... }\n```\nLanza una tarea concurrente dentro de `scope { ... }`; impide estáticamente mutar variables externas (`NX400`)."),
        "channel" => Some("```nex\nfn channel(capacity: i64) -> Channel<i64> | Channel<String>\n```\nCrea un canal acotado con backpressure real entre tareas concurrentes (`capacity` en `1..=1_000_000`)."),
        "channel_str" => Some("```nex\nfn channel_str(capacity: i64) -> Channel<String>\n```\nCrea un canal acotado tipado para mensajes `String` entre tareas `spawn`."),
        "chan_send" => Some("```nex\nfn chan_send(ch: Channel<T>, value: T) -> bool\n```\nEnvía un valor (`i64` o `String`) al canal acotado; devuelve `false` si ya fue cerrado."),
        "chan_recv" => Some("```nex\nfn chan_recv(ch: Channel<T>) -> Option<T>\n```\nRecibe el siguiente elemento FIFO (`Option<i64>` u `Option<String>`) o `None` al cerrarse y vaciarse."),
        "chan_try_recv" => Some("```nex\nfn chan_try_recv(ch: Channel<T>) -> Option<T>\n```\nRecepción no bloqueante desde `Channel<T>`: devuelve `Some(v)` si hay elemento disponible o `None` si está vacío."),
        "chan_len" => Some("```nex\nfn chan_len(ch: Channel<T>) -> i64\n```\nDevuelve el número actual de elementos en cola dentro del canal acotado."),
        "chan_is_closed" => Some("```nex\nfn chan_is_closed(ch: Channel<T>) -> bool\n```\nDevuelve `true` si el canal fue cerrado con `chan_close`."),
        "chan_close" => Some("```nex\nfn chan_close(ch: Channel<T>)\n```\nCierra el canal acotado indicando que no habrá más envíos."),
        "CancelToken" => Some("```nex\nCancelToken\n```\nToken atómico jerárquico de cancelación cooperativa seguro entre hilos en bloques `scope { spawn { ... } }`."),
        "cancel_token" => Some("```nex\nfn cancel_token() -> CancelToken\n```\nCrea un token raíz de cancelación cooperativa compartible entre tareas `spawn`."),
        "cancel_child" => Some("```nex\nfn cancel_child(parent: CancelToken) -> CancelToken\n```\nDeriva un token hijo: cancelar `parent` cancela automáticamente todos sus descendientes sin afectar a los padres."),
        "cancel" => Some("```nex\nfn cancel(tok: CancelToken)\n```\nMarca atómicamente el token como cancelado."),
        "is_cancelled" => Some("```nex\nfn is_cancelled(tok: CancelToken) -> bool\n```\nComprueba atómicamente si `tok` o cualquiera de sus ancestros fue cancelado."),
        "bytes_new" => Some("```nex\nfn bytes_new() -> Bytes [pure]\n```\nCrea un buffer `Bytes` vacío con seguridad de límites."),
        "bytes_from_str" => Some("```nex\nfn bytes_from_str(s: String) -> Bytes [pure]\n```\nConvierte una cadena UTF-8 en su secuencia exacta de bytes."),
        "bytes_to_str" => Some("```nex\nfn bytes_to_str(b: Bytes) -> Result<String, String> [pure]\n```\nValida y decodifica `Bytes` a `String` UTF-8 estricto (compatible con operador `?`)."),
        "bytes_to_hex" => Some("```nex\nfn bytes_to_hex(b: Bytes) -> String [pure]\n```\nCodifica `Bytes` a cadena hexadecimal minúscula."),
        "bytes_push" => Some("```nex\nfn bytes_push(b: Bytes, byte: i64) -> Bytes [pure]\n```\nAñade un byte comprobado en `[0, 255]` (`NX300` si excede el rango, sin truncamiento silencioso)."),
        "bytes_get" => Some("```nex\nfn bytes_get(b: Bytes, idx: i64) -> Option<i64> [pure]\n```\nConsulta segura de byte por índice devolviendo `None` si está fuera de límites."),
        "bytes_slice" => Some("```nex\nfn bytes_slice(b: Bytes, start: i64, end: i64) -> Bytes [pure]\n```\nExtrae el sub-buffer comprobado `[start, end)`."),
        "bytes_concat" => Some("```nex\nfn bytes_concat(a: Bytes, b: Bytes) -> Bytes [pure]\n```\nConcatena dos buffers `Bytes`."),
        "bytes_xor" => Some("```nex\nfn bytes_xor(a: Bytes, b: Bytes) -> Bytes [pure]\n```\nAplica XOR byte a byte sobre dos buffers `Bytes` de igual longitud."),
        "sha256_hex" => Some("```nex\nfn sha256_hex(input: String | Bytes) -> String [pure]\n```\nCalcula el hash criptográfico FIPS 180-4 SHA-256 en hexadecimal (100% Rust puro sin dependencias externas)."),
        "bit_and" => Some("```nex\nfn bit_and(a: i64, b: i64) -> i64 [pure]\n```\nOperación AND bit a bit (soportada en MIR, Rust AOT, Cranelift y Wasm)."),
        "bit_or" => Some("```nex\nfn bit_or(a: i64, b: i64) -> i64 [pure]\n```\nOperación OR bit a bit (soportada en MIR, Rust AOT, Cranelift y Wasm)."),
        "bit_xor" => Some("```nex\nfn bit_xor(a: i64, b: i64) -> i64 [pure]\n```\nOperación XOR bit a bit (soportada en MIR, Rust AOT, Cranelift y Wasm)."),
        "shl" => Some("```nex\nfn shl(a: i64, shift: i64) -> i64 [pure]\n```\nDesplazamiento izquierdo comprobado (`shift` en `0..=63`; trap `NX300` fuera de rango en MIR/Rust/Cranelift/Wasm)."),
        "shr" => Some("```nex\nfn shr(a: i64, shift: i64) -> i64 [pure]\n```\nDesplazamiento derecho lógico comprobado (`shift` en `0..=63`; trap `NX300` fuera de rango en MIR/Rust/Cranelift/Wasm)."),
        _ => None,
    }
}

fn format_hir_type(ty: TypeId, hir: &HirProgram) -> String {
    match ty {
        TypeId::Struct(sid) => hir
            .structs
            .get(sid.0 as usize)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "struct".to_string()),
        TypeId::ListStruct(sid) => hir
            .structs
            .get(sid.0 as usize)
            .map(|s| format!("List<{}>", s.name))
            .unwrap_or_else(|| "List<struct>".to_string()),
        TypeId::OptionStruct(sid) => hir
            .structs
            .get(sid.0 as usize)
            .map(|s| format!("Option<{}>", s.name))
            .unwrap_or_else(|| "Option<struct>".to_string()),
        TypeId::Enum(eid) => hir
            .enums
            .get(eid.0 as usize)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "enum".to_string()),
        other => other.display_name().to_string(),
    }
}

fn is_reserved_keyword(word: &str) -> bool {
    matches!(
        word,
        "let"
            | "mut"
            | "inout"
            | "fn"
            | "if"
            | "else"
            | "while"
            | "for"
            | "in"
            | "break"
            | "continue"
            | "map"
            | "match"
            | "return"
            | "scope"
            | "spawn"
            | "print"
            | "true"
            | "false"
            | "Some"
            | "None"
            | "Ok"
            | "Err"
            | "len"
            | "to_string"
            | "db_put"
            | "db_get"
            | "http_status"
            | "capability"
            | "effects"
            | "view"
            | "import"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "app"
            | "state"
            | "on"
            | "test"
            | "assert"
            | "assert_eq"
    )
}

fn is_valid_rename_ident(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !is_reserved_keyword(name)
}

/// Finds all whole-identifier occurrences `(line_0based, start_col_0based, end_col_0based)`
/// of `target` in `src`, accurately skipping line comments (`// ...`) and string literals (`"..."`).
fn find_identifier_ranges(src: &str, target: &str) -> Vec<(usize, usize, usize)> {
    let mut results = Vec::new();
    if target.is_empty() {
        return results;
    }
    let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
    let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';

    for (line_idx, line) in src.lines().enumerate() {
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break; // Line comment
            }
            if bytes[i] == b'"' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            if is_id_start(bytes[i]) {
                let start = i;
                i += 1;
                while i < bytes.len() && is_id_cont(bytes[i]) {
                    i += 1;
                }
                if &line[start..i] == target {
                    results.push((line_idx, start, i));
                }
                continue;
            }
            i += 1;
        }
    }
    results
}

fn collect_unannotated_lets_block(block: &Block, out: &mut Vec<(String, Span)>) {
    collect_unannotated_lets_stmts(&block.statements, out);
}

fn collect_unannotated_lets_stmts(stmts: &[Stmt], out: &mut Vec<(String, Span)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { name, ty: None, .. } => {
                out.push((name.clone(), stmt.span));
            }
            StmtKind::If {
                then_block,
                else_block,
                ..
            } => {
                collect_unannotated_lets_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_unannotated_lets_block(eb, out);
                }
            }
            StmtKind::While { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::Scope(body)
            | StmtKind::Spawn(body) => {
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::Match { arms, .. } => {
                for arm in arms {
                    collect_unannotated_lets_block(&arm.body, out);
                }
            }
            _ => {}
        }
    }
}

fn find_let_binding_end_col(line: &str, search_from: usize, name: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
    let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = search_from;
    let mut saw_let = false;
    while i < bytes.len() {
        if is_id_start(bytes[i]) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_id_cont(bytes[i]) {
                i += 1;
            }
            let tok = &line[start..i];
            if !saw_let {
                if tok == "let" {
                    saw_let = true;
                }
            } else if tok == "mut" {
                continue;
            } else if tok == name {
                return Some(i);
            } else {
                return None;
            }
        } else {
            i += 1;
        }
    }
    None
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

    #[test]
    fn lsp_document_symbols_builtin_hover_and_code_actions() {
        let uri = "file:///app.nex";
        let app_src = "\
enum Mode {
    Idle,
    Active(i64),
}
impl Mode {
    fn code(self) -> i64 {
        match self {
            Mode::Idle => { return 0; }
            Mode::Active(n) => { return n; }
        }
    }
}
app Board {
    state items: List<String> = [\"a\"];
    on \"add\" {
        let draft = trim(input_value(\"draft\"));
        items = append(items, draft);
        clear_input(\"draft\");
    }
    view {
        input(\"Item\", \"...\", \"draft\");
        row {
            button(\"Add\", \"add\");
        }
    }
}
test \"smoke\" {
    assert_eq(len(split(\"a,b\", \",\")), 2);
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["documentSymbolProvider"],
            true
        );
        assert_eq!(
            init[0]["result"]["capabilities"]["codeActionProvider"],
            true
        );

        let open = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":app_src}}
        }));
        assert_eq!(
            open[0]["params"]["diagnostics"].as_array().map(|a| a.len()),
            Some(0)
        );

        // documentSymbol returns Mode (with variants), impl Mode (with code), Board (with state & on), and test
        let syms = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/documentSymbol",
            "params":{"textDocument":{"uri":uri}}
        }));
        let arr = syms[0]["result"].as_array().expect("symbols");
        assert!(arr.iter().any(|s| s["name"] == "Mode"));
        let impl_sym = arr
            .iter()
            .find(|s| s["name"] == "impl Mode")
            .expect("impl Mode");
        assert!(impl_sym["children"]
            .as_array()
            .expect("impl children")
            .iter()
            .any(|c| c["name"] == "code"));
        let board = arr.iter().find(|s| s["name"] == "Board").expect("Board");
        let children = board["children"].as_array().expect("children");
        assert!(children.iter().any(|c| c["name"] == "state items"));
        assert!(children.iter().any(|c| c["name"] == "on \"add\""));
        assert!(arr.iter().any(|s| s["name"] == "test \"smoke\""));

        // Builtin hover on `input_value` (line 15, col 28)
        let hover = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":15,"character":28}}
        }));
        assert!(hover[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("fn input_value"));

        // Quick-fix codeAction on NX500 missing capability fs
        let fs_uri = "file:///missing_fs.nex";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":fs_uri,"languageId":"nexary","version":1,"text":"let x = db_put(\"k\", 1);\n"}}
        }));
        let actions = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/codeAction",
            "params":{"textDocument":{"uri":fs_uri},"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":10}},"context":{"diagnostics":[]}}
        }));
        let act_arr = actions[0]["result"].as_array().expect("code actions");
        assert!(act_arr
            .iter()
            .any(|a| a["title"] == "Declarar 'capability fs;' en el encabezado"));
    }

    #[test]
    fn lsp_references_rename_and_type_inlay_hints() {
        let uri = "file:///refactor.nex";
        let src = "\
struct Task {
    id: i64,
    label: String,
}
// total in comment must be ignored
fn compute(base: i64) -> i64 {
    let total = base + 10;
    let explicit: i64 = total * 2;
    let note = \"total inside string\";
    return explicit + len(note);
}
let item = Task { id: 1, label: \"build\" };
let list = [item];
print(compute(len(list)));
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["referencesProvider"],
            true
        );
        assert_eq!(init[0]["result"]["capabilities"]["renameProvider"], true);
        assert_eq!(init[0]["result"]["capabilities"]["inlayHintProvider"], true);

        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. references on `total` (line 6, col 8): finds declaration + usage on line 7, skips comment & string!
        let refs = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/references",
            "params":{"textDocument":{"uri":uri},"position":{"line":6,"character":8},"context":{"includeDeclaration":true}}
        }));
        let ref_arr = refs[0]["result"].as_array().expect("references array");
        assert_eq!(ref_arr.len(), 2);
        assert_eq!(ref_arr[0]["range"]["start"]["line"], 6);
        assert_eq!(ref_arr[1]["range"]["start"]["line"], 7);

        // includeDeclaration: false omits line 6
        let refs_no_decl = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/references",
            "params":{"textDocument":{"uri":uri},"position":{"line":6,"character":8},"context":{"includeDeclaration":false}}
        }));
        let no_decl_arr = refs_no_decl[0]["result"].as_array().expect("refs no decl");
        assert_eq!(no_decl_arr.len(), 1);
        assert_eq!(no_decl_arr[0]["range"]["start"]["line"], 7);

        // 2. rename `total` -> `subtotal` produces WorkspaceEdit with 2 text edits
        let ren = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":uri},"position":{"line":6,"character":8},"newName":"subtotal"}
        }));
        let edits = ren[0]["result"]["changes"][uri]
            .as_array()
            .expect("rename edits");
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0]["newText"], "subtotal");
        assert_eq!(edits[1]["newText"], "subtotal");

        // Invalid rename target (reserved keyword) returns JSON-RPC error -32602
        let bad_ren = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":uri},"position":{"line":6,"character":8},"newName":"while"}
        }));
        assert_eq!(bad_ren[0]["error"]["code"], -32602);

        // 3. inlayHint emits `: i64`, `: String`, `: Task`, `: List<Task>` and skips annotated `explicit`
        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/inlayHint",
            "params":{"textDocument":{"uri":uri},"range":{"start":{"line":0,"character":0},"end":{"line":20,"character":0}}}
        }));
        let hint_arr = hints[0]["result"].as_array().expect("inlay hints");
        let labels: Vec<&str> = hint_arr
            .iter()
            .filter_map(|h| h["label"].as_str())
            .collect();
        assert!(labels.contains(&": i64"), "expected : i64 in {labels:?}");
        assert!(
            labels.contains(&": String"),
            "expected : String in {labels:?}"
        );
        assert!(labels.contains(&": Task"), "expected : Task in {labels:?}");
        assert!(
            labels.contains(&": List<Task>"),
            "expected : List<Task> in {labels:?}"
        );
        assert!(
            !hint_arr.iter().any(|h| h["position"]["line"] == 7),
            "annotated `let explicit: i64` must not receive a redundant inlay hint"
        );
    }
}
