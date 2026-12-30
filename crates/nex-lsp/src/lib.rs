#![forbid(unsafe_code)]

//! `nex-lsp`: Servidor Language Server Protocol (JSON-RPC 2.0 sobre stdio, NX-023).
//! Provee diagnósticos en vivo (`NX100`–`NX600`), hover de tipos/efectos/stdlib, autocompletado,
//! go-to-definition, referencias (`references`), renombrado seguro (`rename`), pistas de tipo
//! (`inlayHint`), símbolos de documento (`documentSymbol`), acciones rápidas (`codeAction`)
//! y formateo canónico.

use nex_mir::lower_and_check;
use nex_sema::{analyze, HirProgram, TypeId};
use nex_syntax::{
    format_program, parse, resolve_import_path, Block, Diagnostic, Expr, ExprKind, FnDecl, Pattern,
    Program, Span, Stmt, StmtKind, ViewItem, ViewItemKind,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Component, Path, PathBuf};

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
                        "typeDefinitionProvider": true,
                        "referencesProvider": true,
                        "renameProvider": {
                            "prepareProvider": true
                        },
                        "documentHighlightProvider": true,
                        "inlayHintProvider": true,
                        "documentSymbolProvider": true,
                        "workspaceSymbolProvider": true,
                        "selectionRangeProvider": true,
                        "codeLensProvider": {
                            "resolveProvider": false
                        },
                        "callHierarchyProvider": true,
                        "linkedEditingRangeProvider": true,
                        "documentLinkProvider": {
                            "resolveProvider": false
                        },
                        "codeActionProvider": true,
                        "documentFormattingProvider": true,
                        "foldingRangeProvider": true,
                        "signatureHelpProvider": {
                            "triggerCharacters": ["(", ","]
                        },
                        "semanticTokensProvider": {
                            "legend": {
                                "tokenTypes": [
                                    "keyword",
                                    "type",
                                    "function",
                                    "variable",
                                    "number",
                                    "string",
                                    "comment",
                                    "operator",
                                    "parameter",
                                    "struct",
                                    "enum"
                                ],
                                "tokenModifiers": ["declaration", "readonly"]
                            },
                            "full": true
                        },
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
                    return vec![self.publish_diagnostics_for(uri, text)];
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
                    return vec![self.publish_diagnostics_for(uri, text)];
                }
                Vec::new()
            }
            "textDocument/didSave" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) {
                    if let Some(text) = self.docs.get(uri).cloned() {
                        return vec![self.publish_diagnostics_for(uri, &text)];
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
            "textDocument/typeDefinition" => {
                let res = self.compute_type_definition(&params).unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "textDocument/codeLens" => {
                let res = self.compute_code_lenses(&params);
                vec![json_response(id, res)]
            }
            "textDocument/prepareCallHierarchy" => {
                let res = self
                    .compute_prepare_call_hierarchy(&params)
                    .unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "callHierarchy/incomingCalls" => {
                let res = self.compute_incoming_calls(&params);
                vec![json_response(id, res)]
            }
            "callHierarchy/outgoingCalls" => {
                let res = self.compute_outgoing_calls(&params);
                vec![json_response(id, res)]
            }
            "textDocument/linkedEditingRange" => {
                let res = self
                    .compute_linked_editing_ranges(&params)
                    .unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "textDocument/documentLink" => {
                let res = self.compute_document_links(&params);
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
            "textDocument/prepareRename" => {
                let res = self.compute_prepare_rename(&params).unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "textDocument/documentHighlight" => {
                let res = self.compute_document_highlights(&params);
                vec![json_response(id, res)]
            }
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
            "textDocument/signatureHelp" => {
                let res = self.compute_signature_help(&params).unwrap_or(Value::Null);
                vec![json_response(id, res)]
            }
            "textDocument/semanticTokens/full" => {
                let res = self.compute_semantic_tokens_full(&params);
                vec![json_response(id, res)]
            }
            "textDocument/foldingRange" => {
                let res = self.compute_folding_ranges(&params);
                vec![json_response(id, res)]
            }
            "workspace/symbol" => {
                let res = self.compute_workspace_symbols(&params);
                vec![json_response(id, res)]
            }
            "textDocument/selectionRange" => {
                let res = self.compute_selection_ranges(&params);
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
        let (uri, src, word) = self.doc_and_word(params)?;

        if let Some(doc) = builtin_hover_doc(&word) {
            return Some(json!({
                "contents": { "kind": "markdown", "value": doc }
            }));
        }

        if let Ok(hir) = self.compile_hir_for_uri(&uri, &src) {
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
        }
        if let Ok((entry_ast, imported)) = self.load_workspace_ast(&uri, &src) {
            if let Some(ta) = entry_ast
                .type_aliases
                .iter()
                .chain(imported.iter().flat_map(|(_, p)| p.type_aliases.iter()))
                .find(|t| t.name == word)
            {
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!(
                            "```nex\ntype {} = {};\n```",
                            ta.name,
                            format_type_ref_lsp(&ta.target)
                        )
                    }
                }));
            }
            if let Some(c) = entry_ast.consts.iter().find(|c| c.name == word) {
                let val_snip = src
                    .get(c.value.span.start..c.value.span.end)
                    .map(str::trim)
                    .unwrap_or("...");
                return Some(json!({
                    "contents": {
                        "kind": "markdown",
                        "value": format!(
                            "```nex\nconst {}: {} = {};\n```",
                            c.name,
                            format_type_ref_lsp(&c.ty),
                            val_snip
                        )
                    }
                }));
            }
            for (imp_path, imp_ast) in &imported {
                if let Some(c) = imp_ast.consts.iter().find(|c| c.name == word) {
                    let imp_uri = path_to_uri(imp_path);
                    let imp_src = self
                        .docs
                        .get(&imp_uri)
                        .cloned()
                        .or_else(|| fs::read_to_string(imp_path).ok());
                    let val_snip = imp_src
                        .as_deref()
                        .and_then(|s| s.get(c.value.span.start..c.value.span.end))
                        .map(str::trim)
                        .unwrap_or("...");
                    return Some(json!({
                        "contents": {
                            "kind": "markdown",
                            "value": format!(
                                "```nex\nconst {}: {} = {};\n```",
                                c.name,
                                format_type_ref_lsp(&c.ty),
                                val_snip
                            )
                        }
                    }));
                }
            }
        }
        None
    }

    fn compute_completion(&self, params: &Value) -> Value {
        let mut items: Vec<Value> = [
            ("let", 14, "Declaración inmutable"),
            ("mut", 14, "Modificador mutable"),
            ("type", 14, "Alias de tipo de módulo"),
            (
                "const",
                14,
                "Declaración de constante tipada evaluada en tiempo de compilación",
            ),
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
            (
                "decreases",
                14,
                "Variante entera >= 0 estrictamente decreciente que garantiza terminación total del bucle",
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
                "checkbox",
                3,
                "Casilla accesible checkbox(etiqueta, marcado_bool, accion_id) dentro de view",
            ),
            (
                "slider",
                3,
                "Control deslizable accesible slider(etiqueta, valor, min, max, accion_id) en view",
            ),
            (
                "tabs",
                3,
                "Barra de pestañas accesible tabs(etiquetas, activo, prefijo_accion) en view",
            ),
            (
                "virtual_list",
                3,
                "Lista virtualizada virtual_list(etiqueta, items, altura_px) en view",
            ),
            (
                "theme",
                14,
                "Configuración de tema reactivo theme high_contrast(...) / theme rtl(...) en app",
            ),
            ("i64_to_f64", 3, "Conversión explícita i64 -> f64 IEEE-754 (4-vías)"),
            (
                "f64_to_i64",
                3,
                "Conversión checked f64 -> i64 truncando hacia cero (4-vías)",
            ),
            (
                "f64_to_i64_checked",
                3,
                "Conversión segura f64 -> Option<i64> sin trap",
            ),
            (
                "parse_f64",
                3,
                "Parsea String a Result<f64, String> rechazando NaN/Inf",
            ),
            (
                "list_find",
                3,
                "Busca el primer elemento que cumple |x| pred -> Option<T>",
            ),
            (
                "map_values",
                3,
                "Devuelve List<V> con los valores del Map en orden determinista",
            ),
            (
                "chars_len",
                3,
                "Longitud en escalares Unicode UTF-8 (char count) de un String",
            ),
            (
                "str_slice",
                3,
                "Subcadena segura por índices de carácter UTF-8 [start..end)",
            ),
            ("abs_f64", 3, "Valor absoluto IEEE-754 sobre f64"),
            ("sqrt", 3, "Raíz cuadrada IEEE-754 f64 (MIR/Rust/Cranelift/Wasm)"),
            ("floor", 3, "Piso IEEE-754 f64 (MIR/Rust/Cranelift/Wasm)"),
            ("ceil", 3, "Techo IEEE-754 f64 (MIR/Rust/Cranelift/Wasm)"),
            ("trunc", 3, "Truncado IEEE-754 hacia cero f64 (MIR/Rust/Cranelift/Wasm)"),
            (
                "round",
                3,
                "Redondeo IEEE-754 ties-to-even f64 (MIR/Rust/Cranelift/Wasm)",
            ),
            ("is_some", 3, "Devuelve true si Option<T> contiene Some(...)"),
            ("is_none", 3, "Devuelve true si Option<T> es None"),
            ("is_ok", 3, "Devuelve true si Result<T, String> contiene Ok(...)"),
            ("is_err", 3, "Devuelve true si Result<T, String> contiene Err(...)"),
            (
                "unwrap_or",
                3,
                "Extrae el valor de Option<T>/Result<T, String> o usa valor por defecto",
            ),
            (
                "list_any",
                3,
                "Devuelve true si algún elemento cumple el predicado |x| pred",
            ),
            (
                "list_all",
                3,
                "Devuelve true si todos los elementos cumplen el predicado |x| pred",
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
                "Devuelve una nueva List<T> con el elemento añadido",
            ),
            (
                "list_slice",
                3,
                "Devuelve sub-lista acotada list_slice(lista, start, end)",
            ),
            (
                "list_concat",
                3,
                "Concatena dos listas homogéneas list_concat(a, b)",
            ),
            (
                "map_keys",
                3,
                "Devuelve claves ordenadas de Map<String, V> como List<String>",
            ),
            (
                "map_remove",
                3,
                "Devuelve copia de Map<String, V> eliminando la clave indicada",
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
                "chan_try_send",
                3,
                "Envío no bloqueante sobre Channel<T> (devuelve false si está lleno o cerrado)",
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
                "chan_select_recv",
                3,
                "Multiplexa recepción determinista entre dos canales homogéneos (ch_a, ch_b) -> Option<T>",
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
            ("i64_to_hex", 3, "Formatea i64 en hexadecimal minúscula"),
            ("i64_to_bin", 3, "Formatea i64 en binario (complemento a dos)"),
            (
                "parse_i64_radix",
                3,
                "Parsea String en base 2..=36 -> Result<i64, String>",
            ),
            (
                "list_unique_count",
                3,
                "Cuenta elementos distintos en List<T> -> i64",
            ),
            (
                "bytes_repeat",
                3,
                "Repite un buffer Bytes n veces comprobadas -> Bytes",
            ),
            (
                "bytes_find",
                3,
                "Busca subsecuencia Bytes devolviendo Option<i64>",
            ),
            ("pow_f64", 3, "Potencia IEEE-754 x^y -> f64"),
            ("sin_f64", 3, "Seno trigonométrico IEEE-754 en radianes -> f64"),
            (
                "cos_f64",
                3,
                "Coseno trigonométrico IEEE-754 en radianes -> f64",
            ),
            ("ln_f64", 3, "Logaritmo natural IEEE-754 -> f64"),
            (
                "gauge",
                3,
                "Medidor de telemetría accesible (Role::ProgressIndicator) en view",
            ),
            (
                "split_pane",
                3,
                "Panel dividido dual RTL-aware (Role::Group) en view",
            ),
            ("signum", 3, "Signo entero de i64 (-1, 0, 1) en 4 backends"),
            (
                "midpoint",
                3,
                "Punto medio floor((a + b) / 2) sin overflow en 4 backends",
            ),
            (
                "div_euclid",
                3,
                "División euclidiana comprobada i64 en 4 backends",
            ),
            (
                "rem_euclid",
                3,
                "Residuo euclidiano no negativo i64 en 4 backends",
            ),
            ("exp_f64", 3, "Exponencial natural e^x IEEE-754 -> f64"),
            ("log10_f64", 3, "Logaritmo base 10 IEEE-754 -> f64"),
            ("atan2_f64", 3, "Arcotangente de 2 argumentos IEEE-754 -> f64"),
            ("hypot_f64", 3, "Hipotenusa euclidiana sqrt(x^2+y^2) IEEE-754 -> f64"),
            (
                "str_split_once",
                3,
                "Divide cadena en la primera aparición -> Option<(String, String)>",
            ),
            (
                "str_rsplit_once",
                3,
                "Divide cadena en la última aparición -> Option<(String, String)>",
            ),
            (
                "list_chunk",
                3,
                "Agrupa List<String> en bloques unidos por separador -> List<String>",
            ),
            (
                "list_window_sum",
                3,
                "Sumas comprobadas en ventana deslizante sobre List<i64> -> List<i64>",
            ),
            (
                "map_filter_values",
                3,
                "Filtra entradas de Map<String, i64> por rango [min, max]",
            ),
            (
                "bytes_from_hex",
                3,
                "Decodifica cadena hexadecimal par comprobada -> Bytes",
            ),
            (
                "sparkline",
                3,
                "Gráfico de barras sparkline accesible (Role::Status) en view",
            ),
            (
                "tag_group",
                3,
                "Grupo horizontal de etiquetas seleccionables (Role::List + ArrowLeft/Right) en view",
            ),
            ("f64_min", 3, "Mínimo IEEE-754 entre dos f64"),
            ("f64_max", 3, "Máximo IEEE-754 entre dos f64"),
            ("f64_clamp", 3, "Acota un f64 al rango [lo, hi]"),
            ("lerp_f64", 3, "Interpolación lineal a + (b - a) * t en f64"),
            (
                "str_lines_count",
                3,
                "Cuenta las líneas lógicas de un String -> i64",
            ),
            (
                "str_capitalize",
                3,
                "Capitaliza el primer carácter UTF-8 y convierte el resto a minúsculas",
            ),
            (
                "list_enumerate",
                3,
                "Enumera List<String> en tuplas List<(i64, String)>",
            ),
            (
                "list_partition_count",
                3,
                "Cuenta (< umbral, >= umbral) en List<i64> -> (i64, i64)",
            ),
            (
                "map_invert_str",
                3,
                "Invierte claves y valores de Map<String, String>",
            ),
            (
                "bytes_reverse",
                3,
                "Invierte el orden de los bytes en un buffer Bytes",
            ),
            (
                "status_dot",
                3,
                "Indicador de estado compacto accesible (Role::Status, RTL-aware) en view",
            ),
            (
                "key_value_list",
                3,
                "Lista estructurada clave|valor accesible (Role::List + ListItem, RTL-aware) en view",
            ),
            (
                "is_power_of_two",
                3,
                "Comprueba si un i64 es potencia exacta de 2 (4-vías + probador Tier-15)",
            ),
            (
                "ilog2",
                3,
                "Logaritmo entero floor(log2(x)) para x > 0 (4-vías + probador Tier-15)",
            ),
            (
                "next_power_of_two",
                3,
                "Menor potencia de 2 >= x hasta 2^62 (4-vías + probador Tier-15)",
            ),
            (
                "f64_signum",
                3,
                "Signo IEEE-754 de 3 vías (-1.0, 0.0, 1.0; preserva NaN)",
            ),
            (
                "f64_rem_euclid",
                3,
                "Residuo euclidiano no negativo en IEEE-754 binary64",
            ),
            (
                "str_truncate",
                3,
                "Trunca String de forma segura por caracteres UTF-8 -> String",
            ),
            (
                "str_ensure_prefix",
                3,
                "Anteponer prefijo a String solo si no lo tiene ya",
            ),
            (
                "str_ensure_suffix",
                3,
                "Añadir sufijo a String solo si no lo tiene ya",
            ),
            (
                "list_flatten_str",
                3,
                "Divide cada elemento de List<String> por sep y aplana en List<String>",
            ),
            (
                "list_interleave",
                3,
                "Intercala elementos de dos List<String> alternadamente",
            ),
            (
                "map_entries",
                3,
                "Devuelve pares ordenados de Map<String, String> como List<(String, String)>",
            ),
            (
                "map_from_pairs",
                3,
                "Construye Map<String, String> determinista desde List<(String, String)>",
            ),
            (
                "bytes_pad_left",
                3,
                "Rellena Bytes por la izquierda con byte fill hasta target_len",
            ),
            (
                "progress_ring",
                3,
                "Anillo radial de progreso accesible (Role::ProgressBar, 1 draw-call, RTL) en view",
            ),
            (
                "timeline",
                3,
                "Línea temporal cronológica accesible (Role::List + ListItem, RTL) en view",
            ),
            (
                "abs_diff",
                3,
                "Diferencia absoluta comprobada |a - b| en i64 (paridad 4-vías + probador Tier-16)",
            ),
            (
                "swap_bytes",
                3,
                "Invierte el orden de los 8 bytes de un i64 (bswap nativo, involución Tier-16)",
            ),
            (
                "reverse_bits",
                3,
                "Invierte el orden de los 64 bits de un i64 (bitrev nativo, involución Tier-16)",
            ),
            (
                "f64_fract",
                3,
                "Parte fraccionaria IEEE-754 de un f64",
            ),
            (
                "f64_to_radians",
                3,
                "Convierte grados a radianes en IEEE-754 binary64",
            ),
            (
                "f64_to_degrees",
                3,
                "Convierte radianes a grados en IEEE-754 binary64",
            ),
            (
                "str_between",
                3,
                "Extrae la subcadena delimitada entre start y end devolviendo Option<String>",
            ),
            (
                "list_prefix_sum_i64",
                3,
                "Sumas acumuladas checked (prefix sum) sobre List<i64>",
            ),
            (
                "list_join_i64",
                3,
                "Formatea y une una List<i64> con separador String",
            ),
            (
                "map_filter_keys_prefix",
                3,
                "Filtra entradas de Map<String, String> cuyas claves inician con prefix",
            ),
            (
                "map_count_values_ge",
                3,
                "Cuenta entradas de Map<String, i64> con valor >= threshold",
            ),
            (
                "bytes_count_byte",
                3,
                "Cuenta apariciones de un byte (0..=255) dentro de Bytes",
            ),
            (
                "bytes_slice_eq",
                3,
                "Comprueba sin pánico si Bytes coincide con needle desde offset",
            ),
            (
                "bar_chart",
                3,
                "Gráfico de barras horizontales proporcionales accesible (Role::List + ListItem, 1 draw-call, RTL) en view",
            ),
            (
                "callout",
                3,
                "Panel callout destacado accesible (Role::Alert / Role::Status, barra lateral RTL) en view",
            ),
            (
                "isqrt",
                3,
                "Raíz cuadrada entera exacta floor(sqrt(x)) para x >= 0 (paridad 4-vías + probador Tier-17)",
            ),
            (
                "saturating_abs",
                3,
                "Valor absoluto saturado en i64 (i64::MIN -> i64::MAX sin overflow; paridad 4-vías + Tier-17)",
            ),
            (
                "saturating_neg",
                3,
                "Negación saturada en i64 (i64::MIN -> i64::MAX sin overflow; paridad 4-vías + Tier-17)",
            ),
            (
                "checked_rem",
                3,
                "Residuo entero comprobado que devuelve Option<i64> (None en /0 o MIN%-1)",
            ),
            (
                "f64_cbrt",
                3,
                "Raíz cúbica IEEE-754 binary64 de un f64",
            ),
            (
                "f64_log2",
                3,
                "Logaritmo en base 2 IEEE-754 binary64 de un f64",
            ),
            (
                "f64_exp2",
                3,
                "Exponencial base 2 (2^x) IEEE-754 binary64 de un f64",
            ),
            (
                "str_rsplit_n",
                3,
                "Divide String desde la derecha en hasta max_parts segmentos",
            ),
            (
                "str_remove_matches",
                3,
                "Elimina todas las apariciones del patrón pat en String",
            ),
            (
                "list_running_max_i64",
                3,
                "Calcula máximos acumulados (running max) sobre List<i64>",
            ),
            (
                "list_dedup_adjacent_str",
                3,
                "Colapsa duplicados consecutivos en List<String> preservando orden",
            ),
            (
                "map_update_add_i64",
                3,
                "Incrementa (checked) el valor asociado a key en Map<String, i64> por delta",
            ),
            (
                "map_sum_values_i64",
                3,
                "Suma comprobada de todos los valores de Map<String, i64>",
            ),
            (
                "bytes_chunks_hex",
                3,
                "Divide Bytes en bloques de chunk_size y los codifica en hexadecimal",
            ),
            (
                "metric_grid",
                3,
                "Cuadrícula KPI de 2 columnas accesible (Role::List + ListItem, 1 draw-call, RTL) en view",
            ),
            (
                "log_stream",
                3,
                "Flujo de logs con severidad cromática accesible (Role::List + ListItem, RTL) en view",
            ),
            (
                "leading_ones",
                3,
                "Cuenta los bits 1 iniciales en i64 (paridad 4-vías + probador Tier-18)",
            ),
            (
                "trailing_ones",
                3,
                "Cuenta los bits 1 finales en i64 (paridad 4-vías + probador Tier-18)",
            ),
            (
                "next_multiple_of",
                3,
                "Menor múltiplo de m >= a para a >= 0, m > 0 (checked, paridad 4-vías + probador Tier-18)",
            ),
            (
                "f64_tan",
                3,
                "Tangente trigonométrica IEEE-754 binary64 (en radianes)",
            ),
            (
                "f64_asin",
                3,
                "Arcoseno IEEE-754 binary64 (devuelve radianes)",
            ),
            (
                "f64_acos",
                3,
                "Arcocoseno IEEE-754 binary64 (devuelve radianes)",
            ),
            (
                "str_common_prefix",
                3,
                "Prefijo común Unicode más largo entre dos cadenas String",
            ),
            (
                "str_wrap_words",
                3,
                "Ajusta palabras de String en líneas de ancho máximo max_width > 0",
            ),
            (
                "list_running_min_i64",
                3,
                "Calcula mínimos prefijos acumulados sobre List<i64>",
            ),
            (
                "list_frequencies_str",
                3,
                "Cuenta frecuencias deterministas de List<String> en Map<String, i64>",
            ),
            (
                "map_keys_sorted_by_val_i64",
                3,
                "Ordena las claves de Map<String, i64> por valor descendente (desempate alfabético)",
            ),
            (
                "bytes_starts_with_hex",
                3,
                "Comprueba si Bytes comienza por el prefijo hexadecimal indicado",
            ),
            (
                "bytes_hamming_distance",
                3,
                "Distancia de Hamming en bits entre dos buffers Bytes de igual longitud",
            ),
            (
                "heatmap",
                3,
                "Mapa de calor matricial accesible (Role::List + ListItem, 1 draw-call, RTL) en view",
            ),
            (
                "diff_view",
                3,
                "Visor de diferencias unificado accesible (Role::List + ListItem, +/- coloreados, RTL) en view",
            ),
            (
                "div_ceil",
                3,
                "División entera con redondeo hacia +infinito comprobada (4-vías + probador Tier-19)",
            ),
            (
                "div_floor",
                3,
                "División entera con redondeo hacia -infinito comprobada (4-vías + probador Tier-19)",
            ),
            (
                "sar",
                3,
                "Desplazamiento aritmético derecho con signo comprobado (shift 0..=63; 4-vías + Tier-19)",
            ),
            (
                "checked_shl",
                3,
                "Desplazamiento izquierdo seguro devolviendo Option<i64> (None fuera de 0..=63)",
            ),
            (
                "checked_shr",
                3,
                "Desplazamiento derecho lógico seguro devolviendo Option<i64> (None fuera de 0..=63)",
            ),
            ("f64_sinh", 3, "Seno hiperbólico IEEE-754 f64"),
            ("f64_cosh", 3, "Coseno hiperbólico IEEE-754 f64"),
            ("f64_tanh", 3, "Tangente hiperbólica IEEE-754 f64"),
            (
                "str_common_suffix",
                3,
                "Sufijo común Unicode más largo entre dos cadenas String",
            ),
            (
                "str_escape_json",
                3,
                "Escapa comillas, barras invertidas y caracteres de control según RFC 8259",
            ),
            (
                "list_argmax_i64",
                3,
                "Índice del primer máximo de List<i64> como Option<i64>",
            ),
            (
                "list_argmin_i64",
                3,
                "Índice del primer mínimo de List<i64> como Option<i64>",
            ),
            (
                "map_filter_min_i64",
                3,
                "Filtra entradas de Map<String, i64> con valor >= min_val",
            ),
            (
                "bytes_ends_with_hex",
                3,
                "Comprueba si Bytes termina por el sufijo hexadecimal indicado",
            ),
            (
                "bytes_xor_hex",
                3,
                "Aplica XOR cíclico sobre Bytes con una clave hexadecimal no vacía",
            ),
            (
                "flamegraph",
                3,
                "Flamegraph apilado accesible (Role::List + ListItem, 'depth|label|pct', 1 draw-call, RTL) en view",
            ),
            (
                "command_palette",
                3,
                "Paleta de comandos interactiva accesible (ArrowUp/ArrowDown, 'label|atajo', RTL) en view",
            ),
            (
                "bit_get",
                3,
                "Lee el bit en la posición idx (0..=63) devolviendo 0 o 1 (4-vías + probador Tier-20)",
            ),
            (
                "bit_set",
                3,
                "Activa (pone a 1) el bit en la posición idx (0..=63; 4-vías + probador Tier-20)",
            ),
            (
                "bit_clear",
                3,
                "Limpia (pone a 0) el bit en la posición idx (0..=63; 4-vías + probador Tier-20)",
            ),
            (
                "checked_pow",
                3,
                "Potencia entera segura devolviendo Option<i64> (None si exp < 0 u overflow)",
            ),
            ("f64_asinh", 3, "Seno hiperbólico inverso IEEE-754 f64"),
            ("f64_acosh", 3, "Coseno hiperbólico inverso IEEE-754 f64"),
            ("f64_atanh", 3, "Tangente hiperbólica inversa IEEE-754 f64"),
            (
                "str_indent_lines",
                3,
                "Indenta cada línea no vacía de una cadena multilínea con el prefijo dado",
            ),
            (
                "str_dedent_lines",
                3,
                "Elimina la sangría común mínima de espacios/tabs en cadenas multilínea",
            ),
            (
                "list_median_i64",
                3,
                "Mediana ordenada segura sin overflow de List<i64> como Option<i64>",
            ),
            (
                "list_window_max_i64",
                3,
                "Máximo móvil por ventanas deslizantes de tamaño k > 0 sobre List<i64>",
            ),
            (
                "map_filter_max_i64",
                3,
                "Filtra entradas de Map<String, i64> con valor <= max_val",
            ),
            (
                "bytes_trim_zero_prefix",
                3,
                "Elimina los bytes 0x00 iniciales de un buffer Bytes",
            ),
            (
                "bytes_crc32",
                3,
                "Calcula la suma de verificación IEEE 802.3 CRC-32 determinista de Bytes",
            ),
            (
                "kanban_board",
                3,
                "Tablero Kanban multicolumna accesible (Role::List + ListItem, 1 draw-call, RTL) en view",
            ),
            (
                "alert_feed",
                3,
                "Bandeja de alertas interactiva con severidad (ArrowUp/ArrowDown, RTL) en view",
            ),
            (
                "bit_toggle",
                3,
                "Invierte (XOR) el bit en la posición idx (0..=63; 4-vías + involución Tier-21)",
            ),
            (
                "bit_mask",
                3,
                "Máscara con los n bits bajos en 1 (0..=64; 4-vías + probador Tier-21)",
            ),
            (
                "bit_extract",
                3,
                "Extrae width bits desde offset en x (0 <= offset, width <= 64, offset+width <= 64; 4-vías + Tier-21)",
            ),
            (
                "saturating_pow",
                3,
                "Potencia entera saturada i64 (trap si exp < 0; paridad 4-vías)",
            ),
            ("f64_exp_m1", 3, "Calcula e^x - 1 con precisión IEEE-754 cerca de 0"),
            ("f64_ln_1p", 3, "Calcula ln(1 + x) con precisión IEEE-754 cerca de 0"),
            ("f64_atan", 3, "Arcotangente IEEE-754 f64 en radianes"),
            (
                "str_strip_ansi",
                3,
                "Elimina secuencias de escape ANSI CSI (ESC[...m) de una cadena",
            ),
            (
                "str_pad_center",
                3,
                "Centra una cadena UTF-8 al ancho width usando el carácter de relleno pad",
            ),
            (
                "list_window_min_i64",
                3,
                "Mínimo móvil por ventanas deslizantes de tamaño k > 0 sobre List<i64>",
            ),
            (
                "list_percentile_i64",
                3,
                "Percentil entero determinista p (0..=100) sobre List<i64> como Option<i64>",
            ),
            (
                "map_filter_keys_suffix",
                3,
                "Filtra entradas de Map<String, String> cuyas claves terminan con suffix",
            ),
            (
                "bytes_trim_zero_suffix",
                3,
                "Elimina los bytes 0x00 finales de un buffer Bytes",
            ),
            (
                "bytes_adler32",
                3,
                "Calcula la suma de verificación RFC 1950 Adler-32 determinista de Bytes",
            ),
            (
                "gantt_chart",
                3,
                "Diagrama Gantt horizontal accesible (Role::List + ListItem, 1 draw-call, RTL) en view",
            ),
            (
                "checklist",
                3,
                "Lista de verificación interactiva accesible (ArrowUp/ArrowDown, RTL) en view",
            ),
            (
                "bit_replace",
                3,
                "Inserta los width bits bajos de val en x desde offset (4-vías + probador Tier-22)",
            ),
            (
                "wrapping_pow",
                3,
                "Potencia entera modular 2^64 para exp >= 0 (4-vías + probador Tier-22)",
            ),
            (
                "f64_mul_add",
                3,
                "Multiplicación-suma fusionada IEEE-754 FMA (a * b + c)",
            ),
            (
                "f64_is_sign_positive",
                3,
                "Comprueba si el bit de signo IEEE-754 de f64 es positivo (true para +0.0)",
            ),
            (
                "f64_is_sign_negative",
                3,
                "Comprueba si el bit de signo IEEE-754 de f64 es negativo (true para -0.0)",
            ),
            (
                "str_slugify",
                3,
                "Convierte una cadena en slug URL ASCII minúscula separada por guiones",
            ),
            (
                "str_levenshtein",
                3,
                "Distancia de edición de Levenshtein UTF-8 exacta entre dos cadenas",
            ),
            (
                "list_rotate_left_i64",
                3,
                "Rota circularmente a la izquierda List<i64> k posiciones (k >= 0)",
            ),
            (
                "list_dot_i64",
                3,
                "Producto escalar checked de dos listas List<i64> de igual longitud",
            ),
            (
                "map_pick_keys_str",
                3,
                "Proyecta Map<String, String> conservando solo las claves presentes en List<String>",
            ),
            (
                "bytes_is_utf8",
                3,
                "Comprueba si un buffer Bytes es UTF-8 estrictamente válido",
            ),
            (
                "bytes_fnv1a_64",
                3,
                "Calcula el hash estándar FNV-1a de 64 bits determinista de Bytes",
            ),
            (
                "spark_bar",
                3,
                "Gráfico compacto vertical de barras accesible ('Etiqueta|pct|tono', 1 draw-call, RTL) en view",
            ),
            (
                "step_log",
                3,
                "Bitácora interactiva de pasos de ejecución (ArrowUp/ArrowDown, RTL) en view",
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
                if let Ok((entry_ast, imported)) = self.load_workspace_ast(uri, src) {
                    for ta in entry_ast
                        .type_aliases
                        .iter()
                        .chain(imported.iter().flat_map(|(_, p)| p.type_aliases.iter()))
                    {
                        items.push(json!({
                            "label": ta.name,
                            "kind": 25,
                            "detail": format!("type {}", format_type_ref_lsp(&ta.target))
                        }));
                    }
                    for c in entry_ast
                        .consts
                        .iter()
                        .chain(imported.iter().flat_map(|(_, p)| p.consts.iter()))
                    {
                        items.push(json!({
                            "label": c.name,
                            "kind": 21,
                            "detail": format!("const {}", format_type_ref_lsp(&c.ty))
                        }));
                    }
                }
                if let Ok(hir) = self.compile_hir_for_uri(uri, src) {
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
        if let Ok((entry_ast, imported)) = self.load_workspace_ast(&uri, &src) {
            if let Some(span) = find_decl_span_in_program(&entry_ast, &word) {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(span)
                }));
            }
            for (imp_path, imp_ast) in &imported {
                if let Some(span) = find_decl_span_in_program(imp_ast, &word) {
                    return Some(json!({
                        "uri": path_to_uri(imp_path),
                        "range": span_to_lsp_range(span)
                    }));
                }
            }
        }
        let hir = self.compile_hir_for_uri(&uri, &src).ok()?;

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

    fn compute_type_definition(&self, params: &Value) -> Option<Value> {
        let (uri, src, word) = self.doc_and_word(params)?;
        let hir = self.compile_hir_for_uri(&uri, &src).ok()?;

        let nominal_from_ty = |ty: TypeId| -> Option<String> {
            match ty {
                TypeId::Struct(sid)
                | TypeId::ListStruct(sid)
                | TypeId::OptionStruct(sid)
                | TypeId::ResultStruct(sid) => {
                    hir.structs.get(sid.0 as usize).map(|s| s.name.clone())
                }
                TypeId::Enum(eid)
                | TypeId::ListEnum(eid)
                | TypeId::OptionEnum(eid)
                | TypeId::ResultEnum(eid) => hir.enums.get(eid.0 as usize).map(|e| e.name.clone()),
                _ => None,
            }
        };

        let mut target_type: Option<String> = None;
        for sym in &hir.symbols {
            if sym.name == word {
                target_type = nominal_from_ty(sym.ty);
                if target_type.is_some() {
                    break;
                }
            }
        }
        if target_type.is_none() {
            'apps: for app in &hir.apps {
                for st in &app.states {
                    if st.name == word {
                        target_type = nominal_from_ty(st.ty);
                        if target_type.is_some() {
                            break 'apps;
                        }
                    }
                }
            }
        }
        if target_type.is_none() {
            for f in &hir.functions {
                if f.name == word {
                    target_type = nominal_from_ty(f.return_type);
                    if target_type.is_some() {
                        break;
                    }
                }
            }
        }
        if target_type.is_none()
            && (hir.structs.iter().any(|s| s.name == word)
                || hir.enums.iter().any(|e| e.name == word)
                || self
                    .load_workspace_ast(&uri, &src)
                    .ok()
                    .is_some_and(|(entry, imported)| {
                        entry.type_aliases.iter().any(|ta| ta.name == word)
                            || imported
                                .iter()
                                .any(|(_, p)| p.type_aliases.iter().any(|ta| ta.name == word))
                    }))
        {
            target_type = Some(word.clone());
        }
        if target_type.is_none() {
            'fields: for st in &hir.structs {
                for (fname, fty) in &st.fields {
                    if fname == &word {
                        target_type = nominal_from_ty(*fty);
                        if target_type.is_some() {
                            break 'fields;
                        }
                    }
                }
            }
        }

        let resolved = target_type?;
        let base_name = resolved.split("__").next().unwrap_or(resolved.as_str());
        if let Ok((entry_ast, imported)) = self.load_workspace_ast(&uri, &src) {
            for candidate in [resolved.as_str(), base_name] {
                if let Some(span) = find_type_decl_span_in_program(&entry_ast, candidate) {
                    return Some(json!({
                        "uri": uri,
                        "range": span_to_lsp_range(span)
                    }));
                }
                for (imp_path, imp_ast) in &imported {
                    if let Some(span) = find_type_decl_span_in_program(imp_ast, candidate) {
                        return Some(json!({
                            "uri": path_to_uri(imp_path),
                            "range": span_to_lsp_range(span)
                        }));
                    }
                }
            }
        }
        for st in &hir.structs {
            if st.name == resolved || st.name == base_name {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(st.span)
                }));
            }
        }
        for en in &hir.enums {
            if en.name == resolved || en.name == base_name {
                return Some(json!({
                    "uri": uri,
                    "range": span_to_lsp_range(en.span)
                }));
            }
        }
        None
    }

    fn compute_code_lenses(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(src) = self.docs.get(uri) else {
            return json!([]);
        };
        let Ok(ast) = parse(src) else {
            return json!([]);
        };
        let mut lenses: Vec<Value> = Vec::new();
        for f in &ast.functions {
            if !f.requires.is_empty() || !f.ensures.is_empty() {
                lenses.push(json!({
                    "range": span_to_lsp_range(f.span),
                    "command": {
                        "title": "✓ Verify contracts",
                        "command": "nexary.verifyContracts",
                        "arguments": [uri, f.name]
                    }
                }));
            }
        }
        for app in &ast.apps {
            lenses.push(json!({
                "range": span_to_lsp_range(app.span),
                "command": {
                    "title": "▶ Preview app",
                    "command": "nexary.previewApp",
                    "arguments": [uri, app.name]
                }
            }));
        }
        for t in &ast.tests {
            lenses.push(json!({
                "range": span_to_lsp_range(t.span),
                "command": {
                    "title": "▶ Run test",
                    "command": "nexary.runTest",
                    "arguments": [uri, t.name]
                }
            }));
        }
        json!(lenses)
    }

    fn compute_prepare_call_hierarchy(&self, params: &Value) -> Option<Value> {
        let (uri, src, word) = self.doc_and_word(params)?;
        if is_reserved_keyword(&word) || builtin_hover_doc(&word).is_some() {
            return None;
        }
        let ws = self.collect_workspace_sources(&uri, &src);
        let mut fallback: Option<Value> = None;
        for (doc_uri, doc_src) in ws {
            let Ok(ast) = parse(&doc_src) else {
                continue;
            };
            let found_fn = ast.functions.iter().find(|f| f.name == word).or_else(|| {
                ast.impls
                    .iter()
                    .flat_map(|imp| imp.methods.iter())
                    .find(|m| m.name == word)
            });
            if let Some(f) = found_fn {
                let item = fn_decl_to_call_hierarchy_item(&doc_uri, &doc_src, f);
                if uris_refer_same_file(&doc_uri, &uri) {
                    return Some(json!([item]));
                }
                if fallback.is_none() {
                    fallback = Some(item);
                }
            }
        }
        fallback.map(|item| json!([item]))
    }

    fn compute_outgoing_calls(&self, params: &Value) -> Value {
        let Some(item_uri) = params.pointer("/item/uri").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(item_name) = params.pointer("/item/name").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(item_src) = self
            .docs
            .get(item_uri)
            .cloned()
            .or_else(|| uri_to_path(item_uri).and_then(|p| fs::read_to_string(p).ok()))
        else {
            return json!([]);
        };
        let ws = self.collect_workspace_sources(item_uri, &item_src);
        let mut parsed_ws: Vec<(String, String, Program)> = Vec::new();
        for (u, s) in ws {
            if let Ok(ast) = parse(&s) {
                parsed_ws.push((u, s, ast));
            }
        }
        let mut decl_map: HashMap<String, Value> = HashMap::new();
        for (doc_uri, doc_src, ast) in &parsed_ws {
            for f in ast
                .functions
                .iter()
                .chain(ast.impls.iter().flat_map(|i| i.methods.iter()))
            {
                let item = fn_decl_to_call_hierarchy_item(doc_uri, doc_src, f);
                if uris_refer_same_file(doc_uri, item_uri) {
                    decl_map.insert(f.name.clone(), item);
                } else {
                    decl_map.entry(f.name.clone()).or_insert(item);
                }
            }
        }
        let Some((_, _, caller_ast)) = parsed_ws
            .iter()
            .find(|(u, _, _)| uris_refer_same_file(u, item_uri))
        else {
            return json!([]);
        };
        let Some(caller_fn) = caller_ast
            .functions
            .iter()
            .chain(caller_ast.impls.iter().flat_map(|i| i.methods.iter()))
            .find(|f| f.name == item_name)
        else {
            return json!([]);
        };
        let mut calls: Vec<(String, Span)> = Vec::new();
        collect_calls_in_stmts(&caller_fn.body.statements, &mut calls);
        let mut grouped_order: Vec<String> = Vec::new();
        let mut grouped: HashMap<String, Vec<Value>> = HashMap::new();
        for (callee, span) in calls {
            if !decl_map.contains_key(&callee) {
                continue;
            }
            let entry = grouped.entry(callee.clone()).or_insert_with(|| {
                grouped_order.push(callee);
                Vec::new()
            });
            entry.push(span_to_lsp_range(span));
        }
        let mut out = Vec::new();
        for callee in grouped_order {
            if let (Some(to_item), Some(ranges)) = (decl_map.get(&callee), grouped.get(&callee)) {
                out.push(json!({
                    "to": to_item,
                    "fromRanges": ranges
                }));
            }
        }
        Value::Array(out)
    }

    fn compute_incoming_calls(&self, params: &Value) -> Value {
        let Some(item_uri) = params.pointer("/item/uri").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(item_name) = params.pointer("/item/name").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(item_src) = self
            .docs
            .get(item_uri)
            .cloned()
            .or_else(|| uri_to_path(item_uri).and_then(|p| fs::read_to_string(p).ok()))
        else {
            return json!([]);
        };
        let ws = self.collect_workspace_sources(item_uri, &item_src);
        let mut out = Vec::new();
        for (doc_uri, doc_src) in ws {
            let Ok(ast) = parse(&doc_src) else {
                continue;
            };
            for f in ast
                .functions
                .iter()
                .chain(ast.impls.iter().flat_map(|i| i.methods.iter()))
            {
                let mut calls: Vec<(String, Span)> = Vec::new();
                collect_calls_in_stmts(&f.body.statements, &mut calls);
                let from_ranges: Vec<Value> = calls
                    .into_iter()
                    .filter(|(name, _)| name == item_name)
                    .map(|(_, span)| span_to_lsp_range(span))
                    .collect();
                if !from_ranges.is_empty() {
                    out.push(json!({
                        "from": fn_decl_to_call_hierarchy_item(&doc_uri, &doc_src, f),
                        "fromRanges": from_ranges
                    }));
                }
            }
        }
        Value::Array(out)
    }

    fn compute_linked_editing_ranges(&self, params: &Value) -> Option<Value> {
        let line = params.pointer("/position/line")?.as_u64()? as usize;
        let (_uri, src, word) = self.doc_and_word(params)?;
        if is_reserved_keyword(&word) || builtin_hover_doc(&word).is_some() {
            return None;
        }
        let mut scope_bounds: Option<(usize, usize)> = None;
        if let Ok(ast) = parse(&src) {
            let is_top_level_decl = find_decl_span_in_program(&ast, &word).is_some();
            if !is_top_level_decl {
                let line1 = line + 1;
                let mut candidate_spans: Vec<Span> = Vec::new();
                for f in &ast.functions {
                    candidate_spans.push(f.span);
                }
                for imp in &ast.impls {
                    for m in &imp.methods {
                        candidate_spans.push(m.span);
                    }
                }
                for app in &ast.apps {
                    for h in &app.handlers {
                        candidate_spans.push(h.span);
                    }
                }
                for t in &ast.tests {
                    candidate_spans.push(t.span);
                }
                for sp in candidate_spans {
                    let end_line = byte_offset_to_line(&src, sp.end);
                    if line1 >= sp.line && line1 <= end_line {
                        scope_bounds =
                            Some((sp.line.saturating_sub(1), end_line.saturating_sub(1)));
                        break;
                    }
                }
            }
        }
        let ranges: Vec<Value> = find_identifier_ranges(&src, &word)
            .into_iter()
            .filter(|&(l, _, _)| match scope_bounds {
                Some((lo, hi)) => l >= lo && l <= hi,
                None => true,
            })
            .map(|(l, sc, ec)| {
                json!({
                    "start": { "line": l, "character": sc },
                    "end": { "line": l, "character": ec }
                })
            })
            .collect();
        if ranges.is_empty() {
            return None;
        }
        Some(json!({
            "ranges": ranges,
            "wordPattern": "[A-Za-z_][A-Za-z0-9_]*"
        }))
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
        let decl_loc = if !include_decl {
            self.compute_definition(params).and_then(|d| {
                let d_uri = d.get("uri")?.as_str()?.to_string();
                let d_line = d.pointer("/range/start/line")?.as_u64()? as usize;
                Some((d_uri, d_line))
            })
        } else {
            None
        };

        let targets = self.reference_target_sources(&uri, &src, &word);
        let mut locs = Vec::new();
        for (doc_uri, doc_src) in targets {
            for (line, start_col, end_col) in find_identifier_ranges(&doc_src, &word) {
                if !include_decl
                    && decl_loc
                        .as_ref()
                        .is_some_and(|(du, dl)| *dl == line && uris_refer_same_file(du, &doc_uri))
                {
                    continue;
                }
                locs.push(json!({
                    "uri": doc_uri,
                    "range": {
                        "start": { "line": line, "character": start_col },
                        "end": { "line": line, "character": end_col }
                    }
                }));
            }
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
        let targets = self.reference_target_sources(&uri, &src, &word);
        let mut changes = serde_json::Map::new();
        for (doc_uri, doc_src) in targets {
            let edits: Vec<Value> = find_identifier_ranges(&doc_src, &word)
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
            if !edits.is_empty() {
                changes.insert(doc_uri, Value::Array(edits));
            }
        }
        if changes.is_empty() {
            return Ok(Value::Null);
        }
        Ok(json!({ "changes": Value::Object(changes) }))
    }

    fn compute_prepare_rename(&self, params: &Value) -> Option<Value> {
        let uri = params.pointer("/textDocument/uri")?.as_str()?;
        let line = params.pointer("/position/line")?.as_u64()? as usize;
        let col = params.pointer("/position/character")?.as_u64()? as usize;
        let src = self.docs.get(uri)?;
        let word = word_at_position(src, line, col)?;
        if !is_valid_rename_ident(&word) || builtin_hover_doc(&word).is_some() {
            return None;
        }
        let (l, sc, ec) = find_identifier_ranges(src, &word)
            .into_iter()
            .find(|&(rl, rsc, rec)| rl == line && col >= rsc && col <= rec)?;
        Some(json!({
            "range": {
                "start": { "line": l, "character": sc },
                "end": { "line": l, "character": ec }
            },
            "placeholder": word
        }))
    }

    fn compute_document_highlights(&self, params: &Value) -> Value {
        let Some((_uri, src, word)) = self.doc_and_word(params) else {
            return json!([]);
        };
        if is_reserved_keyword(&word) {
            return json!([]);
        }
        let lines: Vec<&str> = src.lines().collect();
        let out: Vec<Value> = find_identifier_ranges(&src, &word)
            .into_iter()
            .map(|(line, start_col, end_col)| {
                let is_write = lines.get(line).is_some_and(|l| {
                    let before = l[..start_col.min(l.len())].trim_end();
                    let after = l[end_col.min(l.len())..].trim_start();
                    let is_decl = before.ends_with("let")
                        || before.ends_with("mut")
                        || before.ends_with("state")
                        || before.ends_with("fn")
                        || before.ends_with("struct")
                        || before.ends_with("enum")
                        || before.ends_with("trait")
                        || before.ends_with("app");
                    let is_assign = (after.starts_with('=')
                        && !after.starts_with("==")
                        && !after.starts_with("=>"))
                        || after.starts_with("+=")
                        || after.starts_with("-=")
                        || after.starts_with("*=");
                    is_decl || is_assign
                });
                json!({
                    "range": {
                        "start": { "line": line, "character": start_col },
                        "end": { "line": line, "character": end_col }
                    },
                    "kind": if is_write { 3 } else { 2 }
                })
            })
            .collect();
        json!(out)
    }

    fn reference_target_sources(&self, uri: &str, src: &str, word: &str) -> Vec<(String, String)> {
        let ws_docs = self.collect_workspace_sources(uri, src);
        let is_top_level_symbol = ws_docs.iter().any(|(_, doc_src)| {
            parse(doc_src)
                .ok()
                .and_then(|ast| find_decl_span_in_program(&ast, word))
                .is_some()
        });
        if is_top_level_symbol {
            ws_docs
        } else {
            vec![(uri.to_string(), src.to_string())]
        }
    }

    fn collect_workspace_sources(&self, uri: &str, src: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();

        let mut push_doc = |doc_uri: String, doc_src: String| {
            let dedup = canonical_uri_key(&doc_uri);
            if seen_keys.insert(dedup) {
                out.push((doc_uri, doc_src));
            }
        };

        push_doc(uri.to_string(), src.to_string());

        // 1. Transitively imported modules from the current document
        if let Ok((_, imported)) = self.load_workspace_ast(uri, src) {
            for (imp_path, _) in imported {
                let imp_uri = path_to_uri(&imp_path);
                let imp_src = self
                    .docs
                    .get(&imp_uri)
                    .cloned()
                    .or_else(|| fs::read_to_string(&imp_path).ok());
                if let Some(s) = imp_src {
                    push_doc(imp_uri, s);
                }
            }
        }

        // 2. Peer `.nex` files inside discovered workspace package roots
        if let Some(entry_path) = uri_to_path(uri) {
            let pkg_roots = discover_workspace_pkg_roots(&entry_path);
            let mut scanned = 0usize;
            for pkg_root in pkg_roots.values() {
                for scan_dir in [pkg_root.join("src"), pkg_root.clone()] {
                    if !scan_dir.is_dir() {
                        continue;
                    }
                    let Ok(rd) = fs::read_dir(&scan_dir) else {
                        continue;
                    };
                    let mut paths: Vec<PathBuf> = rd
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "nex"))
                        .collect();
                    paths.sort();
                    for p in paths {
                        if scanned >= 64 {
                            break;
                        }
                        scanned += 1;
                        let canon = fs::canonicalize(&p).unwrap_or(p);
                        let p_uri = path_to_uri(&canon);
                        let p_src = self
                            .docs
                            .get(&p_uri)
                            .cloned()
                            .or_else(|| fs::read_to_string(&canon).ok());
                        if let Some(s) = p_src {
                            push_doc(p_uri, s);
                        }
                    }
                }
            }
        }

        // 3. Any other open documents in the LSP session
        let mut open_uris: Vec<&String> = self.docs.keys().collect();
        open_uris.sort();
        for other_uri in open_uris {
            if let Some(other_src) = self.docs.get(other_uri) {
                push_doc(other_uri.clone(), other_src.clone());
            }
        }

        out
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
        let Ok(hir) = self.compile_hir_for_uri(uri, src) else {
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
            for p in &f.params {
                if let Some(pat) = &p.destructure {
                    for (_, _, bname) in &pat.fields {
                        if bname != "_" {
                            unannotated.push((bname.clone(), p.span));
                        }
                    }
                }
                if let Some(bindings) = &p.tuple_destructure {
                    for (_, bname) in bindings {
                        if bname != "_" {
                            unannotated.push((bname.clone(), p.span));
                        }
                    }
                }
            }
            collect_unannotated_lets_block(&f.body, &mut unannotated);
        }
        for imp in &ast.impls {
            for m in &imp.methods {
                for p in &m.params {
                    if let Some(pat) = &p.destructure {
                        for (_, _, bname) in &pat.fields {
                            if bname != "_" {
                                unannotated.push((bname.clone(), p.span));
                            }
                        }
                    }
                    if let Some(bindings) = &p.tuple_destructure {
                        for (_, bname) in bindings {
                            if bname != "_" {
                                unannotated.push((bname.clone(), p.span));
                            }
                        }
                    }
                }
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

        // Parameter-name inlay hints (`kind: 2`) at call sites of user-defined functions
        // (including cross-package workspace imports), skipping identical-identifier arguments.
        let mut fn_params: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok((merged_ast, _)) = self.load_workspace_ast(uri, src) {
            for f in &merged_ast.functions {
                fn_params.insert(
                    f.name.clone(),
                    f.params.iter().map(|p| p.name.clone()).collect(),
                );
            }
        }
        for f in &ast.functions {
            fn_params.insert(
                f.name.clone(),
                f.params.iter().map(|p| p.name.clone()).collect(),
            );
        }
        let mut call_sites: Vec<(String, Vec<Expr>)> = Vec::new();
        collect_call_sites_in_stmts(&ast.statements, &mut call_sites);
        for f in &ast.functions {
            collect_call_sites_in_stmts(&f.body.statements, &mut call_sites);
        }
        for imp in &ast.impls {
            for m in &imp.methods {
                collect_call_sites_in_stmts(&m.body.statements, &mut call_sites);
            }
        }
        for app in &ast.apps {
            for h in &app.handlers {
                collect_call_sites_in_stmts(&h.body.statements, &mut call_sites);
            }
            collect_call_sites_in_view_items(&app.view_items, &mut call_sites);
        }
        for t in &ast.tests {
            collect_call_sites_in_stmts(&t.body.statements, &mut call_sites);
        }
        for (callee, args) in call_sites {
            let Some(param_names) = fn_params.get(&callee) else {
                continue;
            };
            for (arg, pname) in args.iter().zip(param_names.iter()) {
                if pname.starts_with('_') {
                    continue;
                }
                if matches!(&arg.kind, ExprKind::Ident(id) if id == pname) {
                    continue;
                }
                let arg_line = arg.span.line.saturating_sub(1);
                if let Some(rs) = range_start {
                    if arg_line < rs {
                        continue;
                    }
                }
                if let Some(re) = range_end {
                    if arg_line > re {
                        continue;
                    }
                }
                let arg_col = arg.span.col.saturating_sub(1);
                hints.push(json!({
                    "position": { "line": arg_line, "character": arg_col },
                    "label": format!("{pname}:"),
                    "kind": 2,
                    "paddingLeft": false,
                    "paddingRight": true
                }));
            }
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
        for ta in &ast.type_aliases {
            let r = span_to_lsp_range(ta.span);
            symbols.push(json!({
                "name": ta.name,
                "kind": 26,
                "detail": format_type_ref_lsp(&ta.target),
                "range": r,
                "selectionRange": r
            }));
        }
        for c in &ast.consts {
            let r = span_to_lsp_range(c.span);
            symbols.push(json!({
                "name": c.name,
                "kind": 14,
                "detail": format_type_ref_lsp(&c.ty),
                "range": r,
                "selectionRange": r
            }));
        }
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
        let diags = self.check_diagnostics_for(uri, src);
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
            if d.code == "NX400" {
                if let Some(after) = d.message.split("inmutable '").nth(1) {
                    if let Some(var_name) = after.split('\'').next() {
                        if let Some((decl_line, insert_col)) =
                            find_immutable_let_insert_pos(src, var_name, d.span.line)
                        {
                            actions.push(json!({
                                "title": format!("Hacer mutable 'let mut {var_name}'"),
                                "kind": "quickfix",
                                "edit": {
                                    "changes": {
                                        uri: [{
                                            "range": {
                                                "start": { "line": decl_line, "character": insert_col },
                                                "end": { "line": decl_line, "character": insert_col }
                                            },
                                            "newText": "mut "
                                        }]
                                    }
                                }
                            }));
                        }
                    }
                }
                if d.message
                    .contains("requiere pasar 'inout <variable_mutable>'")
                {
                    let arg_line = d.span.line.saturating_sub(1) as u32;
                    let arg_col = d.span.col.saturating_sub(1) as u32;
                    actions.push(json!({
                        "title": "Insertar 'inout ' antes del argumento",
                        "kind": "quickfix",
                        "isPreferred": true,
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": {
                                        "start": { "line": arg_line, "character": arg_col },
                                        "end": { "line": arg_line, "character": arg_col }
                                    },
                                    "newText": "inout "
                                }]
                            }
                        }
                    }));
                }
            }
            if d.code == "NX300" {
                if let Some(help) = &d.help {
                    if let Some(suggestion) = help
                        .split("¿quisiste decir '")
                        .nth(1)
                        .and_then(|s| s.split('\'').next())
                    {
                        if let Some(typo) = d.message.split('\'').nth(1) {
                            if !typo.is_empty() && typo != suggestion {
                                if let Some((line_idx, start_col, end_col)) =
                                    find_ident_token_range(src, d.span.line, d.span.col, typo)
                                {
                                    actions.push(json!({
                                        "title": format!("Reemplazar '{typo}' por '{suggestion}'"),
                                        "kind": "quickfix",
                                        "isPreferred": true,
                                        "edit": {
                                            "changes": {
                                                uri: [{
                                                    "range": {
                                                        "start": { "line": line_idx, "character": start_col },
                                                        "end": { "line": line_idx, "character": end_col }
                                                    },
                                                    "newText": suggestion
                                                }]
                                            }
                                        }
                                    }));
                                }
                            }
                        }
                    }
                }
                if d.message
                    .contains("omite campos (especifica todos o añade '..')")
                {
                    if let Some((ins_line, ins_col, insert_text)) =
                        find_struct_pattern_rest_insert(src, d.span.line, d.span.col)
                    {
                        actions.push(json!({
                            "title": "Añadir '..' al patrón de struct",
                            "kind": "quickfix",
                            "isPreferred": true,
                            "edit": {
                                "changes": {
                                    uri: [{
                                        "range": {
                                            "start": { "line": ins_line, "character": ins_col },
                                            "end": { "line": ins_line, "character": ins_col }
                                        },
                                        "newText": insert_text
                                    }]
                                }
                            }
                        }));
                    }
                }
                if d.message.contains("match no exhaustivo sobre")
                    && d.message.contains("o añade '_'")
                {
                    if let Some((ins_line, ins_col, insert_text)) =
                        find_match_wildcard_insert(src, d.span.line, d.span.col)
                    {
                        actions.push(json!({
                            "title": "Añadir brazo '_ => {}' al match",
                            "kind": "quickfix",
                            "isPreferred": true,
                            "edit": {
                                "changes": {
                                    uri: [{
                                        "range": {
                                            "start": { "line": ins_line, "character": ins_col },
                                            "end": { "line": ins_line, "character": ins_col }
                                        },
                                        "newText": insert_text
                                    }]
                                }
                            }
                        }));
                    }
                }
                if let Some(after) = d.message.split("debe retornar '").nth(1) {
                    if let Some(ret_ty) = after.split('\'').next() {
                        if let Some((default_val, ins_line, ins_col, insert_text)) =
                            find_fn_missing_return_insert(src, d.span.line, d.span.col, ret_ty)
                        {
                            actions.push(json!({
                                "title": format!("Añadir 'return {default_val};' a la función"),
                                "kind": "quickfix",
                                "isPreferred": true,
                                "edit": {
                                    "changes": {
                                        uri: [{
                                            "range": {
                                                "start": { "line": ins_line, "character": ins_col },
                                                "end": { "line": ins_line, "character": ins_col }
                                            },
                                            "newText": insert_text
                                        }]
                                    }
                                }
                            }));
                        }
                    }
                }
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

    fn compute_signature_help(&self, params: &Value) -> Option<Value> {
        let uri = params.pointer("/textDocument/uri")?.as_str()?;
        let line = params.pointer("/position/line")?.as_u64()? as usize;
        let ch = params.pointer("/position/character")?.as_u64()? as usize;
        let src = self.docs.get(uri)?;
        let line_text = src.lines().nth(line)?;
        let (callee, active_param) = extract_call_context(line_text, ch)?;

        // 1. Search user functions across current document + imported workspace modules
        if let Ok((entry_ast, imported)) = self.load_workspace_ast(uri, src) {
            let mut all_fns = Vec::new();
            for f in &entry_ast.functions {
                all_fns.push(f);
            }
            for imp in &entry_ast.impls {
                for m in &imp.methods {
                    all_fns.push(m);
                }
            }
            for (_, imp_ast) in &imported {
                for f in &imp_ast.functions {
                    all_fns.push(f);
                }
                for imp in &imp_ast.impls {
                    for m in &imp.methods {
                        all_fns.push(m);
                    }
                }
            }
            if let Some(f) = all_fns.into_iter().find(|f| f.name == callee) {
                let param_labels: Vec<String> = f
                    .params
                    .iter()
                    .map(|p| {
                        let prefix = if p.is_inout { "inout " } else { "" };
                        format!("{prefix}{}: {}", p.name, format_type_ref_lsp(&p.ty))
                    })
                    .collect();
                let ret = match &f.return_type {
                    Some(rt) => format!(" -> {}", format_type_ref_lsp(rt)),
                    None => String::new(),
                };
                let label = format!("fn {}({}){}", f.name, param_labels.join(", "), ret);
                let params_json: Vec<Value> = param_labels
                    .iter()
                    .map(|pl| json!({ "label": pl }))
                    .collect();
                let clamped_active = if params_json.is_empty() {
                    0
                } else {
                    active_param.min((params_json.len() - 1) as u32)
                };
                return Some(json!({
                    "signatures": [{
                        "label": label,
                        "parameters": params_json
                    }],
                    "activeSignature": 0,
                    "activeParameter": clamped_active
                }));
            }
        }

        // 2. Fallback to builtin & declarative UI signatures
        let (label, doc, param_labels) = builtin_signature_info(&callee)?;
        let params_json: Vec<Value> = param_labels
            .iter()
            .map(|pl| json!({ "label": pl }))
            .collect();
        let clamped_active = if params_json.is_empty() {
            0
        } else {
            active_param.min((params_json.len() - 1) as u32)
        };
        Some(json!({
            "signatures": [{
                "label": label,
                "documentation": doc,
                "parameters": params_json
            }],
            "activeSignature": 0,
            "activeParameter": clamped_active
        }))
    }

    fn compute_semantic_tokens_full(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return json!({ "data": [] });
        };
        let Some(src) = self.docs.get(uri) else {
            return json!({ "data": [] });
        };

        // Best-effort AST symbol catalog so declarations/types/functions/consts highlight semantically
        let mut alias_names = HashSet::new();
        let mut const_names = HashSet::new();
        let mut struct_names = HashSet::new();
        let mut enum_names = HashSet::new();
        let mut fn_names = HashSet::new();
        let mut param_names = HashSet::new();
        if let Ok((entry_ast, imported)) = self.load_workspace_ast(uri, src) {
            for ta in &entry_ast.type_aliases {
                alias_names.insert(ta.name.clone());
            }
            for (_, imp_ast) in &imported {
                for ta in &imp_ast.type_aliases {
                    alias_names.insert(ta.name.clone());
                }
            }
            for c in &entry_ast.consts {
                const_names.insert(c.name.clone());
            }
            for (_, imp_ast) in &imported {
                for c in &imp_ast.consts {
                    const_names.insert(c.name.clone());
                }
            }
            for s in &entry_ast.structs {
                struct_names.insert(s.name.clone());
            }
            for e in &entry_ast.enums {
                enum_names.insert(e.name.clone());
            }
            for f in &entry_ast.functions {
                fn_names.insert(f.name.clone());
                for p in &f.params {
                    param_names.insert(p.name.clone());
                }
            }
            for imp in &entry_ast.impls {
                for m in &imp.methods {
                    fn_names.insert(m.name.clone());
                    for p in &m.params {
                        param_names.insert(p.name.clone());
                    }
                }
            }
            for app in &entry_ast.apps {
                struct_names.insert(app.name.clone());
            }
        }

        let data = encode_semantic_tokens(
            src,
            &alias_names,
            &const_names,
            &struct_names,
            &enum_names,
            &fn_names,
            &param_names,
        );
        json!({ "data": data })
    }

    fn compute_document_links(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return Value::Array(Vec::new());
        };
        let Some(src) = self.docs.get(uri) else {
            return Value::Array(Vec::new());
        };
        let Ok(ast) = parse(src) else {
            return Value::Array(Vec::new());
        };
        let Some(entry_path) = uri_to_path(uri) else {
            return Value::Array(Vec::new());
        };
        let base_dir = entry_path.parent().unwrap_or_else(|| Path::new("."));
        let pkg_roots = discover_workspace_pkg_roots(&entry_path);

        let mut links = Vec::new();
        for imp in &ast.imports {
            let Ok(resolved) = resolve_import_path(&imp.path, base_dir, imp.span, &pkg_roots)
            else {
                continue;
            };
            if !resolved.is_file() {
                continue;
            }
            let target_path = fs::canonicalize(&resolved).unwrap_or(resolved);
            let line_idx = imp.span.line.saturating_sub(1);
            let quoted = format!("\"{}\"", imp.path);
            let range = src
                .lines()
                .nth(line_idx)
                .and_then(|line| {
                    line.find(&quoted).map(|byte_pos| {
                        let start_ch = line[..byte_pos].encode_utf16().count() as u32;
                        let len_ch = quoted.encode_utf16().count() as u32;
                        json!({
                            "start": { "line": line_idx, "character": start_ch },
                            "end": { "line": line_idx, "character": start_ch + len_ch }
                        })
                    })
                })
                .unwrap_or_else(|| span_to_lsp_range(imp.span));
            links.push(json!({
                "range": range,
                "target": path_to_uri(&target_path),
                "tooltip": format!("Abrir {}", imp.path)
            }));
        }
        Value::Array(links)
    }

    fn compute_folding_ranges(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(src) = self.docs.get(uri) else {
            return json!([]);
        };
        let ranges = extract_folding_ranges(src);
        let out: Vec<Value> = ranges
            .into_iter()
            .map(|(start_line, end_line, kind)| {
                json!({
                    "startLine": start_line,
                    "endLine": end_line,
                    "kind": kind
                })
            })
            .collect();
        json!(out)
    }

    fn compute_workspace_symbols(&self, params: &Value) -> Value {
        let query = params
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();

        // Collect all open docs (deterministic order) plus workspace `.nex` files on disk.
        let mut sources: BTreeMap<String, String> = BTreeMap::new();
        let mut ws_roots: HashSet<PathBuf> = HashSet::new();
        for (uri, src) in &self.docs {
            sources.insert(uri.clone(), src.clone());
            if let Some(p) = uri_to_path(uri) {
                for root in discover_workspace_pkg_roots(&p).into_values() {
                    ws_roots.insert(root);
                }
            }
        }
        let mut discovered_files: Vec<PathBuf> = Vec::new();
        for root in ws_roots {
            collect_nex_files_bounded(&root, &mut discovered_files, 256);
        }
        discovered_files.sort();
        for path in discovered_files {
            let uri = path_to_uri(&path);
            if let std::collections::btree_map::Entry::Vacant(e) = sources.entry(uri) {
                if let Ok(text) = fs::read_to_string(&path) {
                    e.insert(text);
                }
            }
        }

        let mut results: Vec<Value> = Vec::new();
        for (uri, src) in &sources {
            let Ok(ast) = parse(src) else {
                continue;
            };
            let matches_query =
                |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
            for ta in &ast.type_aliases {
                if matches_query(&ta.name) {
                    results.push(json!({
                        "name": ta.name,
                        "kind": 26,
                        "location": { "uri": uri, "range": span_to_lsp_range(ta.span) }
                    }));
                }
            }
            for c in &ast.consts {
                if matches_query(&c.name) {
                    results.push(json!({
                        "name": c.name,
                        "kind": 14,
                        "location": { "uri": uri, "range": span_to_lsp_range(c.span) }
                    }));
                }
            }
            for st in &ast.structs {
                if matches_query(&st.name) {
                    results.push(json!({
                        "name": st.name,
                        "kind": 23,
                        "location": { "uri": uri, "range": span_to_lsp_range(st.span) }
                    }));
                }
            }
            for en in &ast.enums {
                if matches_query(&en.name) {
                    results.push(json!({
                        "name": en.name,
                        "kind": 10,
                        "location": { "uri": uri, "range": span_to_lsp_range(en.span) }
                    }));
                }
                for v in &en.variants {
                    if matches_query(&v.name) {
                        results.push(json!({
                            "name": v.name,
                            "kind": 22,
                            "containerName": en.name,
                            "location": { "uri": uri, "range": span_to_lsp_range(v.span) }
                        }));
                    }
                }
            }
            for tr in &ast.traits {
                if matches_query(&tr.name) {
                    results.push(json!({
                        "name": tr.name,
                        "kind": 11,
                        "location": { "uri": uri, "range": span_to_lsp_range(tr.span) }
                    }));
                }
            }
            for f in &ast.functions {
                if matches_query(&f.name) {
                    results.push(json!({
                        "name": f.name,
                        "kind": 12,
                        "location": { "uri": uri, "range": span_to_lsp_range(f.span) }
                    }));
                }
            }
            for imp in &ast.impls {
                for m in &imp.methods {
                    if matches_query(&m.name) {
                        results.push(json!({
                            "name": m.name,
                            "kind": 6,
                            "containerName": imp.target_type,
                            "location": { "uri": uri, "range": span_to_lsp_range(m.span) }
                        }));
                    }
                }
            }
            for app in &ast.apps {
                if matches_query(&app.name) {
                    results.push(json!({
                        "name": app.name,
                        "kind": 5,
                        "location": { "uri": uri, "range": span_to_lsp_range(app.span) }
                    }));
                }
            }
        }
        json!(results)
    }

    fn compute_selection_ranges(&self, params: &Value) -> Value {
        let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
            return json!([]);
        };
        let Some(src) = self.docs.get(uri) else {
            return json!([]);
        };
        let Some(positions) = params.get("positions").and_then(|v| v.as_array()) else {
            return json!([]);
        };
        let out: Vec<Value> = positions
            .iter()
            .filter_map(|p| {
                let line = p.get("line")?.as_u64()? as usize;
                let col = p.get("character")?.as_u64()? as usize;
                Some(build_selection_range_json(src, line, col))
            })
            .collect();
        json!(out)
    }

    fn load_workspace_ast(
        &self,
        uri: &str,
        src: &str,
    ) -> Result<(Program, Vec<(PathBuf, Program)>), Diagnostic> {
        let entry_ast = parse(src)?;
        if entry_ast.imports.is_empty() {
            return Ok((entry_ast, Vec::new()));
        }
        let Some(entry_path) = uri_to_path(uri) else {
            return Ok((entry_ast, Vec::new()));
        };
        let base_dir = entry_path.parent().unwrap_or_else(|| Path::new("."));
        if !base_dir.is_dir() {
            return Ok((entry_ast, Vec::new()));
        }
        let pkg_roots = discover_workspace_pkg_roots(&entry_path);
        let mut visiting = HashSet::new();
        let mut visited = HashSet::new();
        let entry_canon = fs::canonicalize(&entry_path).unwrap_or_else(|_| entry_path.clone());
        visiting.insert(entry_canon.clone());
        let mut imported = Vec::new();

        for imp in &entry_ast.imports {
            let child_path = resolve_import_path(&imp.path, base_dir, imp.span, &pkg_roots)?;
            self.load_imported_recursive(
                &child_path,
                &pkg_roots,
                &mut visiting,
                &mut visited,
                &mut imported,
            )?;
        }
        Ok((entry_ast, imported))
    }

    fn load_imported_recursive(
        &self,
        path: &Path,
        pkg_roots: &BTreeMap<String, PathBuf>,
        visiting: &mut HashSet<PathBuf>,
        visited: &mut HashSet<PathBuf>,
        imported: &mut Vec<(PathBuf, Program)>,
    ) -> Result<(), Diagnostic> {
        let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if visited.contains(&canon) {
            return Ok(());
        }
        if !visiting.insert(canon.clone()) {
            return Err(Diagnostic::error(
                "NX300",
                Span::zero(),
                format!("importación circular detectada en '{}'", path.display()),
            ));
        }
        let uri_key = path_to_uri(&canon);
        let src = if let Some(open_src) = self.docs.get(&uri_key) {
            open_src.clone()
        } else {
            fs::read_to_string(path).map_err(|e| {
                Diagnostic::error(
                    "NX100",
                    Span::zero(),
                    format!("no se pudo leer módulo '{}': {e}", path.display()),
                )
            })?
        };
        let prog = parse(&src)?;
        let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
        for imp in &prog.imports {
            let child_path = resolve_import_path(&imp.path, base_dir, imp.span, pkg_roots)?;
            self.load_imported_recursive(&child_path, pkg_roots, visiting, visited, imported)?;
        }
        visiting.remove(&canon);
        visited.insert(canon.clone());
        imported.push((canon, prog));
        Ok(())
    }

    fn compile_hir_for_uri(&self, uri: &str, src: &str) -> Result<HirProgram, Diagnostic> {
        let (entry_ast, imported) = self.load_workspace_ast(uri, src)?;
        if imported.is_empty() {
            return analyze(&entry_ast);
        }
        let merged = merge_workspace_programs(entry_ast, imported);
        analyze(&merged)
    }

    fn check_diagnostics_for(&self, uri: &str, src: &str) -> Vec<Diagnostic> {
        let hir = match self.compile_hir_for_uri(uri, src) {
            Ok(h) => h,
            Err(d) => return vec![d],
        };
        if let Err(d) = lower_and_check(&hir) {
            return vec![d];
        }
        Vec::new()
    }

    fn publish_diagnostics_for(&self, uri: &str, src: &str) -> Value {
        let diags: Vec<Value> = self
            .check_diagnostics_for(uri, src)
            .into_iter()
            .map(|d| {
                let message = match d.help {
                    Some(h) if !h.is_empty() => format!("{} ({h})", d.message),
                    _ => d.message,
                };
                json!({
                    "range": span_to_lsp_range(d.span),
                    "severity": 1,
                    "code": d.code,
                    "source": "nexary",
                    "message": message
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
        "checkbox" => Some("```nex\ncheckbox(etiqueta, marcado_bool, accion_id);\n```\nCasilla interactiva accesible (`Role::CheckBox`, `Toggled::True/False`) que dispara `on \"<accion_id>\"` con clic, `Space` o `Enter`."),
        "slider" => Some("```nex\nslider(etiqueta, valor, min, max, accion_id);\n```\nControl deslizable accesible (`Role::Slider`); soporta `ArrowRight` (`accion_id`) y `ArrowLeft` (`<accion_id>_dec`)."),
        "tabs" => Some("```nex\ntabs(etiquetas: List<String>, activo: i64, prefijo_accion: String);\n```\nBarra de pestañas accesible (`Role::TabList` / `Role::Tab`, `is_selected`) con navegación `ArrowRight`/`ArrowLeft` que dispara `on \"<prefijo><idx>\"`."),
        "virtual_list" => Some("```nex\nvirtual_list(etiqueta: String, items: List<String>, altura_px: i64);\n```\nLista virtualizada accesible (`Role::List`/`Role::ListItem`) que materializa únicamente las filas visibles en el viewport con scroll nativo."),
        "theme" => Some("```nex\ntheme high_contrast(bool_expr);\ntheme rtl(bool_expr);\n```\nConfiguración declarativa y reactiva de alto contraste WCAG 2.2 y dirección BiDi/RTL dentro de bloques `app`."),
        "i64_to_f64" => Some("```nex\nfn i64_to_f64(x: i64) -> f64 [pure]\n```\nConversión explícita `i64 -> f64` IEEE-754 con paridad 4-vías (MIR/Rust/Cranelift/Wasm)."),
        "f64_to_i64" => Some("```nex\nfn f64_to_i64(x: f64) -> i64 [pure]\n```\nTruncado checked `f64 -> i64` con trap en `NaN`/`Inf` o fuera de `[-2^63, 2^63)` en los 4 backends."),
        "f64_to_i64_checked" => Some("```nex\nfn f64_to_i64_checked(x: f64) -> Option<i64> [pure]\n```\nConversión total `f64 -> Option<i64>` devolviendo `None` ante `NaN`/`Inf` o desbordamiento."),
        "parse_f64" => Some("```nex\nfn parse_f64(s: String) -> Result<f64, String> [pure]\n```\nParsea un flotante IEEE-754 finito (rechazando `NaN`/`Inf`), compatible con el operador `?`."),
        "list_find" => Some("```nex\nfn list_find(xs: List<T>, |x| pred) -> Option<T> [pure]\n```\nDevuelve `Some(elem)` para el primer elemento que cumple el predicado, o `None`."),
        "map_values" => Some("```nex\nfn map_values(m: Map<String, V>) -> List<V> [pure]\n```\nDevuelve los valores del mapa en orden determinista de clave."),
        "chars_len" => Some("```nex\nfn chars_len(s: String) -> i64 [pure]\n```\nCuenta los escalares Unicode UTF-8 de `s` (a diferencia de `len(s)` en bytes)."),
        "str_slice" => Some("```nex\nfn str_slice(s: String, start: i64, end: i64) -> String [pure]\n```\nExtrae la subcadena UTF-8 segura por índices de carácter `[start, end)` sin panic en límites multibyte."),
        "abs_f64" => Some("```nex\nfn abs_f64(x: f64) -> f64 [pure]\n```\nValor absoluto IEEE-754 binary64 (paridad 4-vías MIR/Rust/Cranelift/Wasm)."),
        "sqrt" => Some("```nex\nfn sqrt(x: f64) -> f64 [pure]\n```\nRaíz cuadrada IEEE-754 binary64 nativa (`sqrtsd` / `f64.sqrt`, paridad 4-vías)."),
        "floor" => Some("```nex\nfn floor(x: f64) -> f64 [pure]\n```\nPiso IEEE-754 binary64 hacia -∞ (`f64.floor`, paridad 4-vías)."),
        "ceil" => Some("```nex\nfn ceil(x: f64) -> f64 [pure]\n```\nTecho IEEE-754 binary64 hacia +∞ (`f64.ceil`, paridad 4-vías)."),
        "trunc" => Some("```nex\nfn trunc(x: f64) -> f64 [pure]\n```\nTruncado IEEE-754 binary64 hacia cero (`f64.trunc`, paridad 4-vías)."),
        "round" => Some("```nex\nfn round(x: f64) -> f64 [pure]\n```\nRedondeo IEEE-754 *ties-to-even* (`round_ties_even` / `nearest` / `f64.nearest`, paridad 4-vías)."),
        "is_some" => Some("```nex\nfn is_some(opt: Option<T>) -> bool [pure]\n```\nDevuelve `true` si `opt` contiene `Some(_)` sin mover el valor."),
        "is_none" => Some("```nex\nfn is_none(opt: Option<T>) -> bool [pure]\n```\nDevuelve `true` si `opt` es `None` sin mover el valor."),
        "is_ok" => Some("```nex\nfn is_ok(res: Result<T, String>) -> bool [pure]\n```\nDevuelve `true` si `res` contiene `Ok(_)` sin mover el valor."),
        "is_err" => Some("```nex\nfn is_err(res: Result<T, String>) -> bool [pure]\n```\nDevuelve `true` si `res` contiene `Err(_)` sin mover el valor."),
        "unwrap_or" => Some("```nex\nfn unwrap_or(val: Option<T> | Result<T, String>, default: T) -> T [pure]\n```\nExtrae el valor interno o devuelve `default` si es `None`/`Err` sin hacer panic."),
        "list_any" => Some("```nex\nfn list_any(xs: List<T>, |x| pred) -> bool [pure]\n```\nComprueba con cortocircuito si algún elemento cumple el predicado booleano."),
        "list_all" => Some("```nex\nfn list_all(xs: List<T>, |x| pred) -> bool [pure]\n```\nComprueba con cortocircuito si todos los elementos cumplen el predicado booleano."),
        "list_slice" => Some("```nex\nfn list_slice(xs: List<T>, start: i64, end: i64) -> List<T> [pure]\n```\nDevuelve la sub-lista comprobada `[start, end)` sin mutar la original."),
        "list_concat" => Some("```nex\nfn list_concat(a: List<T>, b: List<T>) -> List<T> [pure]\n```\nConcatena dos listas homogéneas en una nueva lista."),
        "map_keys" => Some("```nex\nfn map_keys(m: Map<String, V>) -> List<String> [pure]\n```\nDevuelve las claves ordenadas deterministamente en una `List<String>`."),
        "map_remove" => Some("```nex\nfn map_remove(m: Map<String, V>, key: String) -> Map<String, V> [pure]\n```\nDevuelve copia del mapa sin la clave indicada."),
        "decreases" => Some("```nex\nwhile cond invariant(...) decreases(expr_i64) { ... }\n```\nVariante entera de terminación (`>= 0` y decreciente estricta) probada formalmente por `nex-verify` y verificada en MIR/Rust/Cranelift/Wasm."),
        "chan_try_send" => Some("```nex\nfn chan_try_send(ch: Channel<T>, value: T) -> bool\n```\nEnvío no bloqueante: devuelve `true` si se encoló o `false` si el canal está lleno o cerrado."),
        "chan_select_recv" => Some("```nex\nfn chan_select_recv(ch_a: Channel<T>, ch_b: Channel<T>) -> Option<T>\n```\nMultiplexación determinista entre dos canales homogéneos (`None` solo cuando ambos están cerrados y vacíos)."),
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
        "bit_not" => Some("```nex\nfn bit_not(x: i64) -> i64 [pure]\n```\nComplemento bit a bit (`!x` en complemento a dos, 4-vías + probado exacto `-x - 1` en `nex-verify`)."),
        "pow_i64" => Some("```nex\nfn pow_i64(base: i64, exp: i64) -> i64 [pure]\n```\nPotenciación entera comprobada en $O(\\log \\text{exp})$ (trap si `exp < 0` o overflow; paridad 4-vías MIR/Rust/Cranelift/Wasm)."),
        "str_index_of" => Some("```nex\nfn str_index_of(haystack: String, needle: String) -> Option<i64> [pure]\n```\nDevuelve el índice escalar Unicode de la primera aparición de `needle` (compatible con `str_slice`)."),
        "str_repeat" => Some("```nex\nfn str_repeat(s: String, count: i64) -> String [pure]\n```\nRepite `s` `count` veces con protección anti-OOM (máx. 16 MiB)."),
        "str_pad_left" => Some("```nex\nfn str_pad_left(s: String, width: i64, fill: String) -> String [pure]\n```\nRellena por la izquierda hasta `width` escalares Unicode."),
        "str_pad_right" => Some("```nex\nfn str_pad_right(s: String, width: i64, fill: String) -> String [pure]\n```\nRellena por la derecha hasta `width` escalares Unicode."),
        "list_take" => Some("```nex\nfn list_take(xs: List<T>, n: i64) -> List<T> [pure]\n```\nDevuelve los primeros `n` elementos (acotado de forma segura en `[0, len(xs)]`)."),
        "list_drop" => Some("```nex\nfn list_drop(xs: List<T>, n: i64) -> List<T> [pure]\n```\nOmite los primeros `n` elementos (acotado de forma segura en `[0, len(xs)]`)."),
        "list_first" => Some("```nex\nfn list_first(xs: List<T>) -> Option<T> [pure]\n```\nDevuelve `Some(primer_elemento)` o `None` si la lista está vacía."),
        "list_last" => Some("```nex\nfn list_last(xs: List<T>) -> Option<T> [pure]\n```\nDevuelve `Some(último_elemento)` o `None` si la lista está vacía."),
        "select" => Some("```nex\nselect(label: String, options: List<String>, selected: i64, action_prefix: String)\n```\nSelector accesible en bloque `view` (`Role::ComboBox`, navegación `ArrowDown`/`ArrowUp`/`Enter`/`Space`)."),
        "banner" => Some("```nex\nbanner(kind: String, text: String)\n```\nBanner de estado/alerta accesible en bloque `view` (`\"info\"`|`\"success\"` `Role::Status` `Live::Polite`, `\"warning\"`|`\"error\"` `Role::Alert` `Live::Assertive`)."),
        "stat" => Some("```nex\nstat(label: String, value: String, delta: String)\n```\nTarjeta métrica KPI compacta accesible (`Role::Group`) con delta coloreado en bloque `view`."),
        "toggle" => Some("```nex\ntoggle(label: String, on: bool, action_id: String)\n```\nInterruptor booleano accesible (`Role::Switch` + `Toggled`) conmutado por click/`Space`/`Enter`."),
        "clamp" => Some("```nex\nfn clamp(x: T, lo: T, hi: T) -> T [pure]\n```\nAcota `x` en `[lo, hi]` para `i64`/`f64` comprobando `lo <= hi` (paridad 4-vías + probado simbólico en `nex-verify`)."),
        "list_contains" => Some("```nex\nfn list_contains(xs: List<T>, item: T) -> bool [pure]\n```\nComprueba pertenencia homogénea en listas `i64`/`f64`/`bool`/`String`."),
        "str_lines" => Some("```nex\nfn str_lines(s: String) -> List<String> [pure]\n```\nDivide una cadena en líneas descartando `\\r\\n` o `\\n`."),
        "str_chars" => Some("```nex\nfn str_chars(s: String) -> List<String> [pure]\n```\nDivide una cadena UTF-8 en su lista de escalares Unicode individuales."),
        "count_ones" => Some("```nex\nfn count_ones(x: i64) -> i64 [pure]\n```\nConteo hardware de bits a 1 (`popcnt`, 4-vías MIR/Rust/Cranelift/Wasm + probado `[0, 64]` en `nex-verify`)."),
        "leading_zeros" => Some("```nex\nfn leading_zeros(x: i64) -> i64 [pure]\n```\nCeros líderes hardware (`clz`, 4-vías MIR/Rust/Cranelift/Wasm + probado en `nex-verify`)."),
        "trailing_zeros" => Some("```nex\nfn trailing_zeros(x: i64) -> i64 [pure]\n```\nCeros finales hardware (`ctz`, 4-vías MIR/Rust/Cranelift/Wasm + probado en `nex-verify`)."),
        "str_split_whitespace" => Some("```nex\nfn str_split_whitespace(s: String) -> List<String> [pure]\n```\nDivide la cadena por cualquier secuencia de espacios Unicode."),
        "str_replace_first" => Some("```nex\nfn str_replace_first(s: String, from: String, to: String) -> String [pure]\n```\nReemplaza únicamente la primera aparición de `from` por `to`."),
        "list_dedup" => Some("```nex\nfn list_dedup(xs: List<T>) -> List<T> [pure]\n```\nElimina duplicados preservando el orden de primera aparición (`i64`/`bool`/`String`)."),
        "list_sum_i64" => Some("```nex\nfn list_sum_i64(xs: List<i64>) -> i64 [pure]\n```\nSuma comprobada contra overflow de todos los elementos `i64` (trap `NX300` en overflow)."),
        "list_sum_f64" => Some("```nex\nfn list_sum_f64(xs: List<f64>) -> f64 [pure]\n```\nSuma IEEE-754 izquierda-a-derecha bit-exacta de `List<f64>`."),
        "table" => Some("```nex\ntable(headers: List<String>, rows: List<String>)\n```\nTabla accesible en bloque `view` (`Role::Table`/`Role::Row`/`Role::Cell`, filas separadas por `|`, soporte RTL)."),
        "code_block" => Some("```nex\ncode_block(text: String)\n```\nBloque de código de solo lectura con numeración de líneas en bloque `view` (`Role::Code`)."),
        "rotate_left" => Some("```nex\nfn rotate_left(x: i64, n: i64) -> i64 [pure]\n```\nRotación circular izquierda de 64 bits comprobada (`n` en `0..=63`; paridad 4-vías MIR/Rust/Cranelift `rotl`/Wasm `i64.rotl`)."),
        "rotate_right" => Some("```nex\nfn rotate_right(x: i64, n: i64) -> i64 [pure]\n```\nRotación circular derecha de 64 bits comprobada (`n` en `0..=63`; paridad 4-vías MIR/Rust/Cranelift `rotr`/Wasm `i64.rotr`)."),
        "list_min_i64" => Some("```nex\nfn list_min_i64(xs: List<i64>) -> Option<i64> [pure]\n```\nDevuelve `Some(mínimo)` o `None` si la lista está vacía."),
        "list_max_i64" => Some("```nex\nfn list_max_i64(xs: List<i64>) -> Option<i64> [pure]\n```\nDevuelve `Some(máximo)` o `None` si la lista está vacía."),
        "str_trim_start" => Some("```nex\nfn str_trim_start(s: String) -> String [pure]\n```\nElimina espacios Unicode al inicio de la cadena."),
        "str_trim_end" => Some("```nex\nfn str_trim_end(s: String) -> String [pure]\n```\nElimina espacios Unicode al final de la cadena."),
        "str_count" => Some("```nex\nfn str_count(haystack: String, needle: String) -> i64 [pure]\n```\nCuenta ocurrencias no solapadas de `needle` en `haystack` (`0` si `needle` es vacío)."),
        "map_contains_key" => Some("```nex\nfn map_contains_key(m: Map<String, V>, key: String) -> bool [pure]\n```\nComprueba si `key` existe en el mapa determinista `m`."),
        "chip" => Some("```nex\nchip(label: String, selected: bool, action_id: String)\n```\nPíldora de selección/filtro accesible (`Role::Button` + `Toggled`) en bloque `view`."),
        "modal" => Some("```nex\nmodal(title: String, visible: bool, close_action_id: String) { ... }\n```\nDiálogo modal accesible (`Role::Dialog`) cerrable con botón `[X]` o tecla `Escape`."),
        "saturating_add" => Some("```nex\nfn saturating_add(a: i64, b: i64) -> i64 [pure]\n```\nSuma `i64` saturada sin traps (satura en `i64::MIN`/`i64::MAX`; paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal `nex-verify`)."),
        "saturating_sub" => Some("```nex\nfn saturating_sub(a: i64, b: i64) -> i64 [pure]\n```\nResta `i64` saturada sin traps (satura en `i64::MIN`/`i64::MAX`; paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal `nex-verify`)."),
        "saturating_mul" => Some("```nex\nfn saturating_mul(a: i64, b: i64) -> i64 [pure]\n```\nMultiplicación `i64` saturada sin traps (satura en `i64::MIN`/`i64::MAX`; paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal `nex-verify`)."),
        "str_strip_prefix" => Some("```nex\nfn str_strip_prefix(s: String, prefix: String) -> Option<String> [pure]\n```\nElimina `prefix` al inicio de `s`, devolviendo `Some(resto)` o `None` si no coincide."),
        "str_strip_suffix" => Some("```nex\nfn str_strip_suffix(s: String, suffix: String) -> Option<String> [pure]\n```\nElimina `suffix` al final de `s`, devolviendo `Some(resto)` o `None` si no coincide."),
        "str_is_ascii" => Some("```nex\nfn str_is_ascii(s: String) -> bool [pure]\n```\nDevuelve `true` si todos los bytes UTF-8 de `s` son ASCII (0..=127)."),
        "list_min_f64" => Some("```nex\nfn list_min_f64(xs: List<f64>) -> Option<f64> [pure]\n```\nMínimo determinista de `List<f64>` usando `f64::total_cmp`, o `None` si está vacía."),
        "list_max_f64" => Some("```nex\nfn list_max_f64(xs: List<f64>) -> Option<f64> [pure]\n```\nMáximo determinista de `List<f64>` usando `f64::total_cmp`, o `None` si está vacía."),
        "list_count" => Some("```nex\nfn list_count(xs: List<T>, item: T) -> i64 [pure]\n```\nCuenta cuántas veces aparece `item` en `xs` (`i64`/`f64`/`bool`/`String`)."),
        "map_get_or" => Some("```nex\nfn map_get_or(m: Map<String, V>, key: String, default: V) -> V [pure]\n```\nObtiene `m[key]` o devuelve `default` si la clave no existe."),
        "accordion" => Some("```nex\naccordion(title: String, expanded: bool, toggle_action_id: String) { ... }\n```\nPanel desplegable accesible (`Role::Button` + `expanded`) en bloque `view`."),
        "toast" => Some("```nex\ntoast(kind: String, text: String, visible: bool, dismiss_action_id: String)\n```\nNotificación toast accesible (`Role::Alert`/`Role::Status`) descartable con `[x]` o tecla `Escape`."),
        "wrapping_add" => Some("```nex\nfn wrapping_add(a: i64, b: i64) -> i64 [pure]\n```\nSuma `i64` modular en complemento a dos sin traps (paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal Tier-10)."),
        "wrapping_sub" => Some("```nex\nfn wrapping_sub(a: i64, b: i64) -> i64 [pure]\n```\nResta `i64` modular en complemento a dos sin traps (paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal Tier-10)."),
        "wrapping_mul" => Some("```nex\nfn wrapping_mul(a: i64, b: i64) -> i64 [pure]\n```\nMultiplicación `i64` modular en complemento a dos sin traps (paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal Tier-10)."),
        "parse_bool" => Some("```nex\nfn parse_bool(s: String) -> Result<bool, String> [pure]\n```\nAnaliza `'true'`/`'false'` (ignorando espacios y mayúsculas), devolviendo `Ok(bool)` o `Err(...)`."),
        "str_reverse" => Some("```nex\nfn str_reverse(s: String) -> String [pure]\n```\nInvierte la cadena UTF-8 respetando valores escalares Unicode (`char`)."),
        "list_index_of" => Some("```nex\nfn list_index_of(xs: List<T>, item: T) -> Option<i64> [pure]\n```\nDevuelve `Some(índice)` de la primera ocurrencia de `item` en `xs` o `None`."),
        "list_range" => Some("```nex\nfn list_range(start: i64, end: i64) -> List<i64> [pure]\n```\nConstruye la lista `[start, start+1, ..., end-1]` (vacía si `start >= end`)."),
        "map_merge" => Some("```nex\nfn map_merge(base: Map<String, V>, overrides: Map<String, V>) -> Map<String, V> [pure]\n```\nCombina dos mapas inmutables; las claves de `overrides` prevalecen sobre `base`."),
        "bytes_starts_with" => Some("```nex\nfn bytes_starts_with(data: Bytes, prefix: Bytes) -> bool [pure]\n```\nComprueba si el buffer binario `data` comienza con la secuencia exacta `prefix`."),
        "bytes_ends_with" => Some("```nex\nfn bytes_ends_with(data: Bytes, suffix: Bytes) -> bool [pure]\n```\nComprueba si el buffer binario `data` termina con la secuencia exacta `suffix`."),
        "breadcrumb" => Some("```nex\nbreadcrumb(items: List<String>, action_prefix: String)\n```\nRuta de navegación accesible (`Role::Navigation`) con ancestros clicables y soporte RTL en `view`."),
        "pagination" => Some("```nex\npagination(page: i64, total_pages: i64, action_prefix: String)\n```\nBarra de paginación accesible (`Role::Navigation`) con botones Prev/Next y estados deshabilitados en AccessKit."),
        "checked_add" => Some("```nex\nfn checked_add(a: i64, b: i64) -> Option<i64> [pure]\n```\nSuma `i64` segura que devuelve `Some(a + b)` o `None` en caso de overflow."),
        "checked_sub" => Some("```nex\nfn checked_sub(a: i64, b: i64) -> Option<i64> [pure]\n```\nResta `i64` segura que devuelve `Some(a - b)` o `None` en caso de overflow."),
        "checked_mul" => Some("```nex\nfn checked_mul(a: i64, b: i64) -> Option<i64> [pure]\n```\nMultiplicación `i64` segura que devuelve `Some(a * b)` o `None` en caso de overflow."),
        "checked_div" => Some("```nex\nfn checked_div(a: i64, b: i64) -> Option<i64> [pure]\n```\nDivisión `i64` segura que devuelve `Some(a / b)` o `None` ante división por cero o `i64::MIN / -1`."),
        "copysign_f64" => Some("```nex\nfn copysign_f64(mag: f64, sign: f64) -> f64 [pure]\n```\nCombina la magnitud de `mag` con el signo IEEE-754 de `sign` (paridad bit-exacta 4-vías MIR/Rust/Cranelift/Wasm)."),
        "is_nan_f64" => Some("```nex\nfn is_nan_f64(x: f64) -> bool [pure]\n```\nDevuelve `true` si `x` es IEEE-754 `NaN` (paridad bit-exacta 4-vías MIR/Rust/Cranelift/Wasm)."),
        "is_finite_f64" => Some("```nex\nfn is_finite_f64(x: f64) -> bool [pure]\n```\nDevuelve `true` si `x` no es `NaN` ni infinito `±Inf` (paridad bit-exacta 4-vías MIR/Rust/Cranelift/Wasm)."),
        "str_is_empty" => Some("```nex\nfn str_is_empty(s: String) -> bool [pure]\n```\nDevuelve `true` si la cadena `s` tiene longitud cero."),
        "str_trim_matches" => Some("```nex\nfn str_trim_matches(s: String, chars: String) -> String [pure]\n```\nElimina en ambos extremos todos los caracteres presentes en `chars`."),
        "list_sort_desc" => Some("```nex\nfn list_sort_desc(xs: List<T>) -> List<T> [pure]\n```\nDevuelve copia ordenada descendentemente (`i64`, `f64` vía `total_cmp`, o `String`)."),
        "list_zip_str" => Some("```nex\nfn list_zip_str(a: List<String>, b: List<String>, sep: String) -> List<String> [pure]\n```\nEmpareja elementos de `a` y `b` hasta la longitud mínima uniéndolos con `sep`."),
        "map_is_empty" => Some("```nex\nfn map_is_empty(m: Map<String, V>) -> bool [pure]\n```\nDevuelve `true` si el mapa `m` no contiene entradas."),
        "bytes_eq" => Some("```nex\nfn bytes_eq(a: Bytes, b: Bytes) -> bool [pure]\n```\nComprueba igualdad exacta byte-a-byte entre dos buffers `Bytes`."),
        "stepper" => Some("```nex\nstepper(steps: List<String>, active_step: i64, action_prefix: String)\n```\nIndicador de flujo multipaso accesible (`Role::List` + botones `completed`/`current`/`upcoming`, soporte RTL) en `view`."),
        "tree_view" => Some("```nex\ntree_view(label: String, nodes: List<String>, selected: i64, action_prefix: String)\n```\nVista de árbol jerárquica accesible (`Role::Tree` + `Role::TreeItem`, formato `'nivel|texto'`, navegación `ArrowUp`/`ArrowDown`) en `view`."),
        "i64_to_hex" => Some("```nex\nfn i64_to_hex(x: i64) -> String [pure]\n```\nFormatea `x` en hexadecimal minúscula (`-1` -> `'ffffffffffffffff'`)."),
        "i64_to_bin" => Some("```nex\nfn i64_to_bin(x: i64) -> String [pure]\n```\nFormatea `x` en binario sin prefijo (`0b1010` -> `'1010'`)."),
        "parse_i64_radix" => Some("```nex\nfn parse_i64_radix(s: String, radix: i64) -> Result<i64, String> [pure]\n```\nAnaliza un entero con signo en base `2..=36` devolviendo `Ok(i64)` o `Err(...)`."),
        "list_unique_count" => Some("```nex\nfn list_unique_count(xs: List<T>) -> i64 [pure]\n```\nCuenta los elementos únicos de `xs` (`i64`/`f64`/`bool`/`String`)."),
        "bytes_repeat" => Some("```nex\nfn bytes_repeat(data: Bytes, n: i64) -> Bytes [pure]\n```\nRepite el buffer `data` `n` veces comprobando límites (`n >= 0`, máx. 1 MiB)."),
        "bytes_find" => Some("```nex\nfn bytes_find(haystack: Bytes, needle: Bytes) -> Option<i64> [pure]\n```\nBusca la primera subsecuencia exacta `needle` dentro de `haystack` devolviendo `Some(offset)` o `None`."),
        "pow_f64" => Some("```nex\nfn pow_f64(base: f64, exp: f64) -> f64 [pure]\n```\nCalcula `base.powf(exp)` en IEEE-754 binary64."),
        "sin_f64" => Some("```nex\nfn sin_f64(x: f64) -> f64 [pure]\n```\nSeno trigonométrico en radianes (IEEE-754 binary64)."),
        "cos_f64" => Some("```nex\nfn cos_f64(x: f64) -> f64 [pure]\n```\nCoseno trigonométrico en radianes (IEEE-754 binary64)."),
        "ln_f64" => Some("```nex\nfn ln_f64(x: f64) -> f64 [pure]\n```\nLogaritmo natural en IEEE-754 binary64."),
        "gauge" => Some("```nex\ngauge(label: String, value: i64, max: i64, unit: String)\n```\nMedidor de telemetría accesible (`Role::ProgressIndicator`) con lectura `value/max unit (pct%)` y soporte RTL en `view`."),
        "split_pane" => Some("```nex\nsplit_pane(ratio_pct: i64) { ... } { ... }\n```\nPanel dividido dual accesible (`Role::Group`, ratio acotado `20..=80%`, intercambio automático en modo RTL) en `view`."),
        "signum" => Some("```nex\nfn signum(x: i64) -> i64 [pure]\n```\nDevuelve `-1` si `x < 0`, `0` si `x == 0`, o `1` si `x > 0` (paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal Tier-13)."),
        "midpoint" => Some("```nex\nfn midpoint(a: i64, b: i64) -> i64 [pure]\n```\nCalcula `floor((a + b) / 2)` libre de overflow en todo `i64` (paridad 4-vías MIR/Rust/Cranelift/Wasm + probador formal Tier-13)."),
        "div_euclid" => Some("```nex\nfn div_euclid(a: i64, b: i64) -> i64 [pure]\n```\nDivisión euclidiana comprobada (trap `NX300` en `/0` o `MIN/-1`; paridad 4-vías + probador formal Tier-13)."),
        "rem_euclid" => Some("```nex\nfn rem_euclid(a: i64, b: i64) -> i64 [pure]\n```\nResiduo euclidiano siempre no negativo `0 <= r < |b|` (trap `NX300` en `/0` o `MIN/-1`; paridad 4-vías + probador formal Tier-13)."),
        "exp_f64" => Some("```nex\nfn exp_f64(x: f64) -> f64 [pure]\n```\nExponencial natural `e^x` en IEEE-754 binary64."),
        "log10_f64" => Some("```nex\nfn log10_f64(x: f64) -> f64 [pure]\n```\nLogaritmo decimal `log10(x)` en IEEE-754 binary64."),
        "atan2_f64" => Some("```nex\nfn atan2_f64(y: f64, x: f64) -> f64 [pure]\n```\nArcotangente de cuatro cuadrantes en radianes `atan2(y, x)` (IEEE-754 binary64)."),
        "hypot_f64" => Some("```nex\nfn hypot_f64(x: f64, y: f64) -> f64 [pure]\n```\nNorma euclidiana `sqrt(x^2 + y^2)` sin overflow intermedio (IEEE-754 binary64)."),
        "str_split_once" => Some("```nex\nfn str_split_once(s: String, sep: String) -> Option<(String, String)> [pure]\n```\nDivide `s` en la primera aparición de `sep`, devolviendo `Some((izq, der))` o `None`."),
        "str_rsplit_once" => Some("```nex\nfn str_rsplit_once(s: String, sep: String) -> Option<(String, String)> [pure]\n```\nDivide `s` en la última aparición de `sep`, devolviendo `Some((izq, der))` o `None`."),
        "list_chunk" => Some("```nex\nfn list_chunk(xs: List<String>, size: i64, sep: String) -> List<String> [pure]\n```\nAgrupa elementos consecutivos de `xs` en bloques de tamaño `size >= 1` unidos por `sep`."),
        "list_window_sum" => Some("```nex\nfn list_window_sum(xs: List<i64>, window: i64) -> List<i64> [pure]\n```\nCalcula sumas comprobadas en ventanas deslizantes de longitud `window >= 1` sobre `xs`."),
        "map_filter_values" => Some("```nex\nfn map_filter_values(m: Map<String, i64>, min: i64, max: i64) -> Map<String, i64> [pure]\n```\nFiltra el mapa conservando únicamente las entradas con `min <= valor <= max`."),
        "bytes_from_hex" => Some("```nex\nfn bytes_from_hex(hex: String) -> Bytes [pure]\n```\nDecodifica una cadena hexadecimal de longitud par en `Bytes` (trap `NX300` en longitud impar o dígito inválido)."),
        "sparkline" => Some("```nex\nsparkline(label: String, samples: List<i64>, unit: String)\n```\nGráfico sparkline accesible (`Role::Status`, hasta 64 muestras normalizadas en 1 draw-call, soporte RTL) en `view`."),
        "tag_group" => Some("```nex\ntag_group(label: String, tags: List<String>, active_idx: i64, action_prefix: String)\n```\nGrupo horizontal de etiquetas seleccionables accesible (`Role::List` + `Role::ToggleButton`, navegación `ArrowLeft`/`ArrowRight`, soporte RTL) en `view`."),
        "f64_min" => Some("```nex\nfn f64_min(a: f64, b: f64) -> f64 [pure]\n```\nDevuelve el mínimo IEEE-754 entre `a` y `b`."),
        "f64_max" => Some("```nex\nfn f64_max(a: f64, b: f64) -> f64 [pure]\n```\nDevuelve el máximo IEEE-754 entre `a` y `b`."),
        "f64_clamp" => Some("```nex\nfn f64_clamp(x: f64, lo: f64, hi: f64) -> f64 [pure]\n```\nAcota `x` al intervalo `[lo, hi]` en IEEE-754 binary64 (trap `NX300` si `lo > hi`)."),
        "lerp_f64" => Some("```nex\nfn lerp_f64(a: f64, b: f64, t: f64) -> f64 [pure]\n```\nInterpolación lineal `a + (b - a) * t` en IEEE-754 binary64."),
        "str_lines_count" => Some("```nex\nfn str_lines_count(s: String) -> i64 [pure]\n```\nCuenta las líneas lógicas UTF-8 de `s` (`0` si está vacía)."),
        "str_capitalize" => Some("```nex\nfn str_capitalize(s: String) -> String [pure]\n```\nConvierte el primer carácter Unicode de `s` a mayúsculas y el resto a minúsculas."),
        "list_enumerate" => Some("```nex\nfn list_enumerate(xs: List<String>) -> List<(i64, String)> [pure]\n```\nEmpareja cada elemento de `xs` con su índice base 0 en `List<(i64, String)>`."),
        "list_partition_count" => Some("```nex\nfn list_partition_count(xs: List<i64>, threshold: i64) -> (i64, i64) [pure]\n```\nCuenta elementos `(< threshold, >= threshold)` devolviendo la tupla `(i64, i64)`."),
        "map_invert_str" => Some("```nex\nfn map_invert_str(m: Map<String, String>) -> Map<String, String> [pure]\n```\nInvierte deterministamente claves y valores de un mapa ordenado `Map<String, String>`."),
        "bytes_reverse" => Some("```nex\nfn bytes_reverse(b: Bytes) -> Bytes [pure]\n```\nDevuelve una copia del buffer `Bytes` con el orden de bytes invertido."),
        "status_dot" => Some("```nex\nstatus_dot(label: String, level: String)\n```\nIndicador compacto de estado accesible (`Role::Status`, niveles `healthy`/`degraded`/`down`, soporte RTL) en `view`."),
        "key_value_list" => Some("```nex\nkey_value_list(title: String, pairs: List<String>)\n```\nLista estructurada clave-valor accesible (`Role::List` + `Role::ListItem`, formato `'clave|valor'`, soporte RTL) en `view`."),
        "is_power_of_two" => Some("```nex\nfn is_power_of_two(x: i64) -> bool [pure]\n```\nDevuelve `true` si `x > 0` y `(x & (x - 1)) == 0` (paridad 4-vías + refinamiento `x >= 1` en probador Tier-15)."),
        "ilog2" => Some("```nex\nfn ilog2(x: i64) -> i64 [pure]\n```\nLogaritmo binario entero `floor(log2(x))` para `x > 0` (trap `NX300` si `x <= 0`; paridad 4-vías + probador Tier-15)."),
        "next_power_of_two" => Some("```nex\nfn next_power_of_two(x: i64) -> i64 [pure]\n```\nMenor potencia de 2 `>= x` (`1` para `x <= 1`, trap `NX300` si `x > 2^62`; paridad 4-vías + probador Tier-15)."),
        "f64_signum" => Some("```nex\nfn f64_signum(x: f64) -> f64 [pure]\n```\nSigno matemático de 3 vías (`-1.0`, `0.0`, `1.0`, preservando `NaN`) en IEEE-754 binary64."),
        "f64_rem_euclid" => Some("```nex\nfn f64_rem_euclid(a: f64, b: f64) -> f64 [pure]\n```\nResiduo euclidiano no negativo `a.rem_euclid(b)` en IEEE-754 binary64."),
        "str_truncate" => Some("```nex\nfn str_truncate(s: String, max_chars: i64) -> String [pure]\n```\nTrunca `s` a un máximo de `max_chars >= 0` caracteres UTF-8 (trap `NX300` si es negativo)."),
        "str_ensure_prefix" => Some("```nex\nfn str_ensure_prefix(s: String, prefix: String) -> String [pure]\n```\nDevuelve `s` sin cambios si ya comienza por `prefix`, o `prefix + s` en caso contrario."),
        "str_ensure_suffix" => Some("```nex\nfn str_ensure_suffix(s: String, suffix: String) -> String [pure]\n```\nDevuelve `s` sin cambios si ya termina en `suffix`, o `s + suffix` en caso contrario."),
        "list_flatten_str" => Some("```nex\nfn list_flatten_str(xs: List<String>, sep: String) -> List<String> [pure]\n```\nDivide cada cadena de `xs` por `sep` y aplana los fragmentos en una sola `List<String>`."),
        "list_interleave" => Some("```nex\nfn list_interleave(a: List<String>, b: List<String>) -> List<String> [pure]\n```\nIntercala alternadamente los elementos de `a` y `b`, conservando el resto de la lista más larga."),
        "map_entries" => Some("```nex\nfn map_entries(m: Map<String, String>) -> List<(String, String)> [pure]\n```\nDevuelve todas las entradas ordenadas de `m` como lista determinista de tuplas `List<(String, String)>`."),
        "map_from_pairs" => Some("```nex\nfn map_from_pairs(pairs: List<(String, String)>) -> Map<String, String> [pure]\n```\nConstruye un mapa ordenado `Map<String, String>` a partir de `List<(String, String)>`."),
        "bytes_pad_left" => Some("```nex\nfn bytes_pad_left(b: Bytes, target_len: i64, fill: i64) -> Bytes [pure]\n```\nRellena `b` por la izquierda con el byte `fill` (`0..=255`) hasta alcanzar `target_len` (máx. 1 MiB)."),
        "progress_ring" => Some("```nex\nprogress_ring(label: String, percent: i64)\n```\nAnillo radial de progreso accesible (`Role::ProgressBar`, 12 segmentos en quads en 1 draw-call, soporte RTL) en `view`."),
        "timeline" => Some("```nex\ntimeline(title: String, events: List<String>)\n```\nLínea temporal cronológica accesible (`Role::List` + `Role::ListItem`, formato `'estado|titulo|detalle'`, soporte RTL) en `view`."),
        "abs_diff" => Some("```nex\nfn abs_diff(a: i64, b: i64) -> i64 [pure]\n```\nDiferencia absoluta comprobada `|a - b|` (trap `NX300` si desborda `i64::MAX`; paridad 4-vías + probador Tier-16)."),
        "swap_bytes" => Some("```nex\nfn swap_bytes(x: i64) -> i64 [pure]\n```\nInvierte el orden de los 8 bytes de `x` (`bswap` nativo en Cranelift, paridad 4-vías + cancelación universal `swap_bytes(swap_bytes(x)) == x` Tier-16)."),
        "reverse_bits" => Some("```nex\nfn reverse_bits(x: i64) -> i64 [pure]\n```\nInvierte el orden de los 64 bits de `x` (`bitrev` nativo en Cranelift, paridad 4-vías + cancelación universal `reverse_bits(reverse_bits(x)) == x` Tier-16)."),
        "f64_fract" => Some("```nex\nfn f64_fract(x: f64) -> f64 [pure]\n```\nParte fraccionaria IEEE-754 `x.fract()` en binary64."),
        "f64_to_radians" => Some("```nex\nfn f64_to_radians(deg: f64) -> f64 [pure]\n```\nConvierte grados `deg` a radianes en IEEE-754 binary64."),
        "f64_to_degrees" => Some("```nex\nfn f64_to_degrees(rad: f64) -> f64 [pure]\n```\nConvierte radianes `rad` a grados en IEEE-754 binary64."),
        "str_between" => Some("```nex\nfn str_between(s: String, start: String, end: String) -> Option<String> [pure]\n```\nExtrae el primer segmento comprendido entre `start` y `end`, devolviendo `Some(sub)` o `None`."),
        "list_prefix_sum_i64" => Some("```nex\nfn list_prefix_sum_i64(xs: List<i64>) -> List<i64> [pure]\n```\nCalcula las sumas acumuladas comprobadas (prefix sum) de `xs` (trap `NX300` en overflow)."),
        "list_join_i64" => Some("```nex\nfn list_join_i64(xs: List<i64>, sep: String) -> String [pure]\n```\nConvierte y concatena los enteros de `xs` separados por `sep`."),
        "map_filter_keys_prefix" => Some("```nex\nfn map_filter_keys_prefix(m: Map<String, String>, prefix: String) -> Map<String, String> [pure]\n```\nDevuelve un submapa ordenado con las claves de `m` que comienzan por `prefix`."),
        "map_count_values_ge" => Some("```nex\nfn map_count_values_ge(m: Map<String, i64>, threshold: i64) -> i64 [pure]\n```\nCuenta cuántas entradas de `m` satisfacen `valor >= threshold`."),
        "bytes_count_byte" => Some("```nex\nfn bytes_count_byte(b: Bytes, needle: i64) -> i64 [pure]\n```\nCuenta las ocurrencias del byte `needle` (`0..=255`; trap `NX300` fuera de rango) en `b`."),
        "bytes_slice_eq" => Some("```nex\nfn bytes_slice_eq(b: Bytes, offset: i64, needle: Bytes) -> bool [pure]\n```\nComprueba de forma segura (devolviendo `false` si `offset` está fuera de límites) si `b` coincide con `needle` a partir de `offset`."),
        "bar_chart" => Some("```nex\nbar_chart(title: String, entries: List<String>, unit: String)\n```\nGráfico de barras horizontales proporcionales accesible (`Role::List` + `Role::ListItem`, formato `'etiqueta|valor'`, 1 draw-call, soporte RTL) en `view`."),
        "callout" => Some("```nex\ncallout(kind: String, title: String, body: String)\n```\nPanel callout destacado accesible (`Role::Alert` para `warning`/`error`, `Role::Status` para `info`/`success`, barra lateral RTL) en `view`."),
        "isqrt" => Some("```nex\nfn isqrt(x: i64) -> i64 [pure]\n```\nRaíz cuadrada entera exacta `floor(sqrt(x))` para `x >= 0` (trap `NX300` si `x < 0`; paridad 4-vías + probador Tier-17)."),
        "saturating_abs" => Some("```nex\nfn saturating_abs(x: i64) -> i64 [pure]\n```\nValor absoluto saturado en `i64` (`i64::MIN -> i64::MAX`, sin trap; paridad 4-vías + probador Tier-17)."),
        "saturating_neg" => Some("```nex\nfn saturating_neg(x: i64) -> i64 [pure]\n```\nNegación saturada en `i64` (`i64::MIN -> i64::MAX`, sin trap; paridad 4-vías + probador Tier-17)."),
        "checked_rem" => Some("```nex\nfn checked_rem(a: i64, b: i64) -> Option<i64> [pure]\n```\nResiduo entero comprobado que devuelve `Some(a % b)` o `None` si `b == 0` o `(i64::MIN, -1)`."),
        "f64_cbrt" => Some("```nex\nfn f64_cbrt(x: f64) -> f64 [pure]\n```\nRaíz cúbica IEEE-754 `x.cbrt()` en binary64."),
        "f64_log2" => Some("```nex\nfn f64_log2(x: f64) -> f64 [pure]\n```\nLogaritmo binario IEEE-754 `x.log2()` en binary64."),
        "f64_exp2" => Some("```nex\nfn f64_exp2(x: f64) -> f64 [pure]\n```\nPotencia de 2 IEEE-754 `x.exp2()` en binary64."),
        "str_rsplit_n" => Some("```nex\nfn str_rsplit_n(s: String, sep: String, max_parts: i64) -> List<String> [pure]\n```\nDivide `s` por `sep` desde la derecha en un máximo de `max_parts >= 0` fragmentos."),
        "str_remove_matches" => Some("```nex\nfn str_remove_matches(s: String, pat: String) -> String [pure]\n```\nElimina todas las ocurrencias exactas de `pat` dentro de `s`."),
        "list_running_max_i64" => Some("```nex\nfn list_running_max_i64(xs: List<i64>) -> List<i64> [pure]\n```\nDevuelve los máximos prefijos acumulados de `xs`."),
        "list_dedup_adjacent_str" => Some("```nex\nfn list_dedup_adjacent_str(xs: List<String>) -> List<String> [pure]\n```\nElimina duplicados adyacentes consecutivos en `xs` preservando el orden."),
        "map_update_add_i64" => Some("```nex\nfn map_update_add_i64(m: Map<String, i64>, key: String, delta: i64) -> Map<String, i64> [pure]\n```\nDevuelve un mapa actualizado sumando `delta` (checked) al valor actual de `key` (0 si no existe)."),
        "map_sum_values_i64" => Some("```nex\nfn map_sum_values_i64(m: Map<String, i64>) -> i64 [pure]\n```\nSuma comprobada (checked) de todos los valores enteros de `m`."),
        "bytes_chunks_hex" => Some("```nex\nfn bytes_chunks_hex(b: Bytes, chunk_size: i64) -> List<String> [pure]\n```\nDivide `b` en bloques de `chunk_size > 0` bytes codificados en hexadecimal minúsculas."),
        "metric_grid" => Some("```nex\nmetric_grid(title: String, items: List<String>)\n```\nCuadrícula KPI de 2 columnas accesible (`Role::List` + `Role::ListItem`, formato `'etiqueta|valor|delta'`, 1 draw-call, soporte RTL) en `view`."),
        "log_stream" => Some("```nex\nlog_stream(title: String, lines: List<String>)\n```\nFlujo de logs estructurado con barras de severidad (`INFO`/`WARN`/`ERROR`/`OK`, `Role::List` + `Role::ListItem`, soporte RTL) en `view`."),
        "leading_ones" => Some("```nex\nfn leading_ones(x: i64) -> i64 [pure]\n```\nNúmero de bits `1` consecutivos desde el bit más significativo (`0..=64`; paridad 4-vías + probador Tier-18)."),
        "trailing_ones" => Some("```nex\nfn trailing_ones(x: i64) -> i64 [pure]\n```\nNúmero de bits `1` consecutivos desde el bit menos significativo (`0..=64`; paridad 4-vías + probador Tier-18)."),
        "next_multiple_of" => Some("```nex\nfn next_multiple_of(a: i64, m: i64) -> i64 [pure]\n```\nMenor múltiplo de `m` mayor o igual que `a` (`a >= 0`, `m > 0`, trap `NX300` en dominio/overflow; paridad 4-vías + divisibilidad exacta `result % m == 0` Tier-18)."),
        "f64_tan" => Some("```nex\nfn f64_tan(x: f64) -> f64 [pure]\n```\nTangente IEEE-754 `x.tan()` (argumento en radianes)."),
        "f64_asin" => Some("```nex\nfn f64_asin(x: f64) -> f64 [pure]\n```\nArcoseno IEEE-754 `x.asin()` en radianes."),
        "f64_acos" => Some("```nex\nfn f64_acos(x: f64) -> f64 [pure]\n```\nArcocoseno IEEE-754 `x.acos()` en radianes."),
        "str_common_prefix" => Some("```nex\nfn str_common_prefix(a: String, b: String) -> String [pure]\n```\nDevuelve el prefijo común Unicode carácter a carácter más largo entre `a` y `b`."),
        "str_wrap_words" => Some("```nex\nfn str_wrap_words(s: String, max_width: i64) -> List<String> [pure]\n```\nAjusta palabras separadas por espacio en líneas de longitud `<= max_width` (`max_width > 0`; trap `NX300` si no positivo)."),
        "list_running_min_i64" => Some("```nex\nfn list_running_min_i64(xs: List<i64>) -> List<i64> [pure]\n```\nDevuelve los mínimos prefijos acumulados de `xs`."),
        "list_frequencies_str" => Some("```nex\nfn list_frequencies_str(xs: List<String>) -> Map<String, i64> [pure]\n```\nCuenta las apariciones de cada cadena en `xs` devolviendo un mapa ordenado `Map<String, i64>`."),
        "map_keys_sorted_by_val_i64" => Some("```nex\nfn map_keys_sorted_by_val_i64(m: Map<String, i64>) -> List<String> [pure]\n```\nDevuelve las claves de `m` ordenadas por valor descendente con desempate alfabético ascendente."),
        "bytes_starts_with_hex" => Some("```nex\nfn bytes_starts_with_hex(b: Bytes, hex_prefix: String) -> bool [pure]\n```\nComprueba si `b` inicia por los bytes decodificados de `hex_prefix` (trap `NX300` si el hex es inválido)."),
        "bytes_hamming_distance" => Some("```nex\nfn bytes_hamming_distance(a: Bytes, b: Bytes) -> i64 [pure]\n```\nCuenta el número total de bits distintos entre `a` y `b` (trap `NX300` si sus longitudes difieren)."),
        "heatmap" => Some("```nex\nheatmap(title: String, rows: List<String>)\n```\nMapa de calor matricial accesible (`Role::List` + `Role::ListItem`, formato `'fila|v1,v2,...'`, 1 draw-call, soporte RTL) en `view`."),
        "diff_view" => Some("```nex\ndiff_view(title: String, lines: List<String>)\n```\nVisor de diferencias unificado accesible (`Role::List` + `Role::ListItem`, líneas `+`/`-`/contexto coloreadas, soporte RTL) en `view`."),
        "div_ceil" => Some("```nex\nfn div_ceil(a: i64, b: i64) -> i64 [pure]\n```\nDivisión entera con techo hacia `+∞` comprobada (`b != 0` y sin `i64::MIN / -1`; paridad 4-vías + probador formal Tier-19)."),
        "div_floor" => Some("```nex\nfn div_floor(a: i64, b: i64) -> i64 [pure]\n```\nDivisión entera con piso hacia `-∞` comprobada (`b != 0` y sin `i64::MIN / -1`; paridad 4-vías + probador formal Tier-19)."),
        "sar" => Some("```nex\nfn sar(a: i64, shift: i64) -> i64 [pure]\n```\nDesplazamiento aritmético derecho con signo comprobado (`shift` en `0..=63`, equivale a `div_floor(a, 2^shift)`; paridad 4-vías + probador formal Tier-19)."),
        "checked_shl" => Some("```nex\nfn checked_shl(a: i64, shift: i64) -> Option<i64> [pure]\n```\nDesplazamiento izquierdo seguro: devuelve `Some(shl(a, shift))` si `shift` está en `0..=63` o `None` en caso contrario."),
        "checked_shr" => Some("```nex\nfn checked_shr(a: i64, shift: i64) -> Option<i64> [pure]\n```\nDesplazamiento derecho lógico seguro: devuelve `Some(shr(a, shift))` si `shift` está en `0..=63` o `None` en caso contrario."),
        "f64_sinh" => Some("```nex\nfn f64_sinh(x: f64) -> f64 [pure]\n```\nSeno hiperbólico IEEE-754 `x.sinh()`."),
        "f64_cosh" => Some("```nex\nfn f64_cosh(x: f64) -> f64 [pure]\n```\nCoseno hiperbólico IEEE-754 `x.cosh()`."),
        "f64_tanh" => Some("```nex\nfn f64_tanh(x: f64) -> f64 [pure]\n```\nTangente hiperbólica IEEE-754 `x.tanh()`."),
        "str_common_suffix" => Some("```nex\nfn str_common_suffix(a: String, b: String) -> String [pure]\n```\nDevuelve el sufijo común Unicode carácter a carácter más largo entre `a` y `b`."),
        "str_escape_json" => Some("```nex\nfn str_escape_json(s: String) -> String [pure]\n```\nEscapa comillas, barras invertidas y caracteres de control de `s` conforme a RFC 8259."),
        "list_argmax_i64" => Some("```nex\nfn list_argmax_i64(xs: List<i64>) -> Option<i64> [pure]\n```\nDevuelve el índice `Some(i)` del primer máximo de `xs` o `None` si la lista está vacía."),
        "list_argmin_i64" => Some("```nex\nfn list_argmin_i64(xs: List<i64>) -> Option<i64> [pure]\n```\nDevuelve el índice `Some(i)` del primer mínimo de `xs` o `None` si la lista está vacía."),
        "map_filter_min_i64" => Some("```nex\nfn map_filter_min_i64(m: Map<String, i64>, min_val: i64) -> Map<String, i64> [pure]\n```\nDevuelve un mapa nuevo conservando solo las entradas cuyo valor sea `>= min_val`."),
        "bytes_ends_with_hex" => Some("```nex\nfn bytes_ends_with_hex(b: Bytes, hex_suffix: String) -> bool [pure]\n```\nComprueba si `b` termina con los bytes decodificados de `hex_suffix` (trap `NX300` si el hex es inválido)."),
        "bytes_xor_hex" => Some("```nex\nfn bytes_xor_hex(b: Bytes, hex_key: String) -> Bytes [pure]\n```\nAplica XOR cíclico byte a byte entre `b` y la clave decodificada de `hex_key` (trap `NX300` si la clave está vacía o es inválida)."),
        "flamegraph" => Some("```nex\nflamegraph(title: String, frames: List<String>)\n```\nFlamegraph apilado accesible (`Role::List` + `Role::ListItem`, formato `'depth|label|pct'`, 1 draw-call, soporte RTL) en `view`."),
        "command_palette" => Some("```nex\ncommand_palette(title: String, items: List<String>, selected: i64, action_prefix: String)\n```\nPaleta de comandos interactiva accesible (`Role::List` + `Role::ListItem` enfocables, formato `'etiqueta|atajo'`, navegación `ArrowUp`/`ArrowDown` y soporte RTL) en `view`."),
        "bit_get" => Some("```nex\nfn bit_get(a: i64, idx: i64) -> i64 [pure]\n```\nLee el bit en la posición `idx` (`0..=63`, trap `NX300` fuera de rango) devolviendo `0` o `1` (paridad 4-vías + probador SSA known-bits Tier-20)."),
        "bit_set" => Some("```nex\nfn bit_set(a: i64, idx: i64) -> i64 [pure]\n```\nActiva (pone a `1`) el bit en la posición `idx` (`0..=63`; paridad 4-vías + idempotencia y cotas probadas en Tier-20)."),
        "bit_clear" => Some("```nex\nfn bit_clear(a: i64, idx: i64) -> i64 [pure]\n```\nLimpia (pone a `0`) el bit en la posición `idx` (`0..=63`; paridad 4-vías + bit de signo y cotas probadas en Tier-20)."),
        "checked_pow" => Some("```nex\nfn checked_pow(base: i64, exp: i64) -> Option<i64> [pure]\n```\nPotencia entera segura: devuelve `Some(base^exp)` o `None` si `exp < 0` o hay desbordamiento `i64`."),
        "f64_asinh" => Some("```nex\nfn f64_asinh(x: f64) -> f64 [pure]\n```\nSeno hiperbólico inverso IEEE-754 `x.asinh()`."),
        "f64_acosh" => Some("```nex\nfn f64_acosh(x: f64) -> f64 [pure]\n```\nCoseno hiperbólico inverso IEEE-754 `x.acosh()`."),
        "f64_atanh" => Some("```nex\nfn f64_atanh(x: f64) -> f64 [pure]\n```\nTangente hiperbólica inversa IEEE-754 `x.atanh()`."),
        "str_indent_lines" => Some("```nex\nfn str_indent_lines(s: String, prefix: String) -> String [pure]\n```\nAnteponer `prefix` a cada línea no vacía de `s` preservando líneas en blanco."),
        "str_dedent_lines" => Some("```nex\nfn str_dedent_lines(s: String) -> String [pure]\n```\nElimina la sangría inicial común mínima (espacios/tabs) de todas las líneas no vacías de `s`."),
        "list_median_i64" => Some("```nex\nfn list_median_i64(xs: List<i64>) -> Option<i64> [pure]\n```\nDevuelve la mediana ordenada sin overflow de `xs` (o `None` si está vacía)."),
        "list_window_max_i64" => Some("```nex\nfn list_window_max_i64(xs: List<i64>, window: i64) -> List<i64> [pure]\n```\nCalcula el máximo de cada ventana deslizante contigua de tamaño `window > 0` (trap `NX300` si `window <= 0`)."),
        "map_filter_max_i64" => Some("```nex\nfn map_filter_max_i64(m: Map<String, i64>, max_val: i64) -> Map<String, i64> [pure]\n```\nDevuelve un mapa nuevo conservando solo las entradas con valor `<= max_val`."),
        "bytes_trim_zero_prefix" => Some("```nex\nfn bytes_trim_zero_prefix(b: Bytes) -> Bytes [pure]\n```\nElimina todos los bytes `0x00` al inicio de `b`."),
        "bytes_crc32" => Some("```nex\nfn bytes_crc32(b: Bytes) -> i64 [pure]\n```\nCalcula la suma de verificación IEEE 802.3 CRC-32 (`0xEDB88320`) de `b` como entero `i64` en `0..=0xFFFFFFFF`."),
        "kanban_board" => Some("```nex\nkanban_board(title: String, columns: List<String>)\n```\nTablero Kanban multicolumna accesible (`Role::List` + `Role::ListItem`, formato `'Columna|t1;t2'`, 1 draw-call, soporte RTL) en `view`."),
        "alert_feed" => Some("```nex\nalert_feed(title: String, alerts: List<String>, selected: i64, action_prefix: String)\n```\nBandeja interactiva de alertas con barras de severidad (`CRIT`/`WARN`/`INFO`/`OK`, navegación `ArrowUp`/`ArrowDown`, soporte RTL) en `view`."),
        "bit_toggle" => Some("```nex\nfn bit_toggle(a: i64, idx: i64) -> i64 [pure]\n```\nInvierte el bit en la posición `idx` (`0..=63`, trap `NX300` fuera de rango; paridad 4-vías + involución y complemento probados en Tier-21)."),
        "bit_mask" => Some("```nex\nfn bit_mask(n: i64) -> i64 [pure]\n```\nGenera una máscara con los `n` bits inferiores en `1` (`0..=64`, devuelve `-1` para `64`; paridad 4-vías + probador Tier-21)."),
        "bit_extract" => Some("```nex\nfn bit_extract(x: i64, offset: i64, width: i64) -> i64 [pure]\n```\nExtrae `width` bits de `x` comenzando en `offset` (`0 <= offset, width <= 64`, `offset + width <= 64`; paridad 4-vías + probador Tier-21)."),
        "saturating_pow" => Some("```nex\nfn saturating_pow(base: i64, exp: i64) -> i64 [pure]\n```\nPotencia entera saturada a `[i64::MIN, i64::MAX]` para `exp >= 0` (trap `NX300` si `exp < 0`; paridad 4-vías)."),
        "f64_exp_m1" => Some("```nex\nfn f64_exp_m1(x: f64) -> f64 [pure]\n```\nCalcula `e^x - 1` IEEE-754 con precisión extendida cerca de `0`."),
        "f64_ln_1p" => Some("```nex\nfn f64_ln_1p(x: f64) -> f64 [pure]\n```\nCalcula `ln(1 + x)` IEEE-754 con precisión extendida cerca de `0`."),
        "f64_atan" => Some("```nex\nfn f64_atan(x: f64) -> f64 [pure]\n```\nArcotangente IEEE-754 `x.atan()` en radianes."),
        "str_strip_ansi" => Some("```nex\nfn str_strip_ansi(s: String) -> String [pure]\n```\nElimina secuencias de escape ANSI CSI (`ESC[...<@-~>`) de `s` preservando el texto UTF-8."),
        "str_pad_center" => Some("```nex\nfn str_pad_center(s: String, width: i64, pad: String) -> String [pure]\n```\nCentra `s` al ancho `width >= 0` rellenando con el primer carácter de `pad` (por defecto espacio)."),
        "list_window_min_i64" => Some("```nex\nfn list_window_min_i64(xs: List<i64>, window: i64) -> List<i64> [pure]\n```\nCalcula el mínimo de cada ventana deslizante contigua de tamaño `window > 0` (trap `NX300` si `window <= 0`)."),
        "list_percentile_i64" => Some("```nex\nfn list_percentile_i64(xs: List<i64>, p: i64) -> Option<i64> [pure]\n```\nDevuelve el percentil entero determinista `p` (`0..=100`, trap `NX300` fuera de rango) de `xs`, o `None` si está vacía."),
        "map_filter_keys_suffix" => Some("```nex\nfn map_filter_keys_suffix(m: Map<String, String>, suffix: String) -> Map<String, String> [pure]\n```\nDevuelve un mapa nuevo conservando solo las entradas cuyas claves terminan con `suffix`."),
        "bytes_trim_zero_suffix" => Some("```nex\nfn bytes_trim_zero_suffix(b: Bytes) -> Bytes [pure]\n```\nElimina todos los bytes `0x00` al final de `b`."),
        "bytes_adler32" => Some("```nex\nfn bytes_adler32(b: Bytes) -> i64 [pure]\n```\nCalcula la suma de verificación RFC 1950 Adler-32 de `b` como entero `i64`."),
        "gantt_chart" => Some("```nex\ngantt_chart(title: String, tasks: List<String>)\n```\nDiagrama Gantt horizontal accesible (`Role::List` + `Role::ListItem`, formato `'Etiqueta|inicio|duracion|estado'`, 1 draw-call, soporte RTL) en `view`."),
        "checklist" => Some("```nex\nchecklist(title: String, items: List<String>, selected: i64, action_prefix: String)\n```\nLista de verificación interactiva accesible (`DONE|...` / `TODO|...`, navegación `ArrowUp`/`ArrowDown`, soporte RTL) en `view`."),
        "bit_replace" => Some("```nex\nfn bit_replace(x: i64, offset: i64, width: i64, val: i64) -> i64 [pure]\n```\nInserta los `width` bits inferiores de `val` en `x` desde `offset` (`0 <= offset, width <= 64`, `offset + width <= 64`; paridad 4-vías + preservación de campos disjuntos Tier-22)."),
        "wrapping_pow" => Some("```nex\nfn wrapping_pow(base: i64, exp: i64) -> i64 [pure]\n```\nPotencia entera modular `base^exp mod 2^64` para `exp >= 0` (trap `NX300` si `exp < 0`; paridad 4-vías + Tier-22)."),
        "f64_mul_add" => Some("```nex\nfn f64_mul_add(a: f64, b: f64, c: f64) -> f64 [pure]\n```\nMultiplicación-suma fusionada IEEE-754 `a.mul_add(b, c)` con un único redondeo."),
        "f64_is_sign_positive" => Some("```nex\nfn f64_is_sign_positive(x: f64) -> bool [pure]\n```\nDevuelve `true` si el bit de signo IEEE-754 de `x` es positivo (incluyendo `+0.0`)."),
        "f64_is_sign_negative" => Some("```nex\nfn f64_is_sign_negative(x: f64) -> bool [pure]\n```\nDevuelve `true` si el bit de signo IEEE-754 de `x` es negativo (incluyendo `-0.0`)."),
        "str_slugify" => Some("```nex\nfn str_slugify(s: String) -> String [pure]\n```\nNormaliza `s` a un slug URL ASCII en minúsculas separado por guiones `-`."),
        "str_levenshtein" => Some("```nex\nfn str_levenshtein(a: String, b: String) -> i64 [pure]\n```\nCalcula la distancia exacta de edición de Levenshtein sobre caracteres UTF-8 entre `a` y `b`."),
        "list_rotate_left_i64" => Some("```nex\nfn list_rotate_left_i64(xs: List<i64>, k: i64) -> List<i64> [pure]\n```\nRota circularmente a la izquierda `xs` en `k >= 0` posiciones (trap `NX300` si `k < 0`)."),
        "list_dot_i64" => Some("```nex\nfn list_dot_i64(a: List<i64>, b: List<i64>) -> i64 [pure]\n```\nCalcula el producto escalar `checked` de `a` y `b` (trap `NX300` si difieren en longitud o hay overflow)."),
        "map_pick_keys_str" => Some("```nex\nfn map_pick_keys_str(m: Map<String, String>, keys: List<String>) -> Map<String, String> [pure]\n```\nDevuelve un mapa proyectado únicamente sobre las claves de `keys` presentes en `m`."),
        "bytes_is_utf8" => Some("```nex\nfn bytes_is_utf8(b: Bytes) -> bool [pure]\n```\nValida estrictamente si `b` contiene una secuencia UTF-8 válida."),
        "bytes_fnv1a_64" => Some("```nex\nfn bytes_fnv1a_64(b: Bytes) -> i64 [pure]\n```\nCalcula el hash determinista estándar FNV-1a de 64 bits de `b` como `i64`."),
        "spark_bar" => Some("```nex\nspark_bar(title: String, bars: List<String>)\n```\nGráfico vertical compacto de barras accesible (`Role::List` + `Role::ListItem`, formato `'Etiqueta|pct|tono'`, 1 draw-call, soporte RTL) en `view`."),
        "step_log" => Some("```nex\nstep_log(title: String, steps: List<String>, selected: i64, action_prefix: String)\n```\nBitácora interactiva de pasos de ejecución (`PASS|paso|duracion`, navegación `ArrowUp`/`ArrowDown`, soporte RTL) en `view`."),
        "shl" => Some("```nex\nfn shl(a: i64, shift: i64) -> i64 [pure]\n```\nDesplazamiento izquierdo comprobado (`shift` en `0..=63`; trap `NX300` fuera de rango en MIR/Rust/Cranelift/Wasm + probador formal Tier-14)."),
        "shr" => Some("```nex\nfn shr(a: i64, shift: i64) -> i64 [pure]\n```\nDesplazamiento derecho lógico comprobado (`shift` en `0..=63`; trap `NX300` fuera de rango en MIR/Rust/Cranelift/Wasm + descomposición euclidiana exacta Tier-14)."),
        _ => None,
    }
}

fn format_hir_struct_name(idx: usize, hir: &HirProgram) -> String {
    let Some(s) = hir.structs.get(idx) else {
        return "struct".to_string();
    };
    if s.name.starts_with("__Tuple") {
        let parts: Vec<String> = s
            .fields
            .iter()
            .map(|(_, fty)| format_hir_type(*fty, hir))
            .collect();
        format!("({})", parts.join(", "))
    } else {
        s.name.clone()
    }
}

fn format_hir_type(ty: TypeId, hir: &HirProgram) -> String {
    match ty {
        TypeId::Struct(sid) => format_hir_struct_name(sid.0 as usize, hir),
        TypeId::ListStruct(sid) => format!("List<{}>", format_hir_struct_name(sid.0 as usize, hir)),
        TypeId::OptionStruct(sid) => {
            format!("Option<{}>", format_hir_struct_name(sid.0 as usize, hir))
        }
        TypeId::OptionEnum(eid) => hir
            .enums
            .get(eid.0 as usize)
            .map(|e| format!("Option<{}>", e.name))
            .unwrap_or_else(|| "Option<enum>".to_string()),
        TypeId::ResultStruct(sid) => format!(
            "Result<{}, String>",
            format_hir_struct_name(sid.0 as usize, hir)
        ),
        TypeId::ResultEnum(eid) => hir
            .enums
            .get(eid.0 as usize)
            .map(|e| format!("Result<{}, String>", e.name))
            .unwrap_or_else(|| "Result<enum, String>".to_string()),
        TypeId::ListEnum(eid) => hir
            .enums
            .get(eid.0 as usize)
            .map(|e| format!("List<{}>", e.name))
            .unwrap_or_else(|| "List<enum>".to_string()),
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
            | "const"
            | "type"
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

fn collect_unannotated_pattern_binds(pat: &Pattern, span: Span, out: &mut Vec<(String, Span)>) {
    match pat {
        Pattern::Bind(name) if name != "_" => {
            out.push((name.clone(), span));
        }
        Pattern::Tuple(elems) => {
            for e in elems {
                collect_unannotated_pattern_binds(e, span, out);
            }
        }
        Pattern::Struct { fields, .. } => {
            for (_, fpat) in fields {
                collect_unannotated_pattern_binds(fpat, span, out);
            }
        }
        _ => {}
    }
}

fn collect_unannotated_lets_expr(expr: &Expr, out: &mut Vec<(String, Span)>) {
    match &expr.kind {
        ExprKind::MatchExpr { scrutinee, arms } => {
            collect_unannotated_lets_expr(scrutinee, out);
            for arm in arms {
                if matches!(arm.pattern, Pattern::Struct { .. }) {
                    collect_unannotated_pattern_binds(&arm.pattern, arm.span, out);
                }
                collect_unannotated_lets_expr(&arm.body, out);
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_unannotated_lets_expr(cond, out);
            collect_unannotated_lets_expr(then_expr, out);
            collect_unannotated_lets_expr(else_expr, out);
        }
        _ => {}
    }
}

fn collect_unannotated_lets_stmts(stmts: &[Stmt], out: &mut Vec<(String, Span)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { name, ty, expr, .. } => {
                if ty.is_none() {
                    out.push((name.clone(), stmt.span));
                }
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::LetTuple { bindings, expr, .. } => {
                for (_, bname) in bindings {
                    if bname != "_" {
                        out.push((bname.clone(), stmt.span));
                    }
                }
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::LetStruct { fields, expr, .. } => {
                for (_, _, bname) in fields {
                    if bname != "_" {
                        out.push((bname.clone(), stmt.span));
                    }
                }
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::Return(Some(expr)) | StmtKind::Expr(expr) => {
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::If {
                then_block,
                else_block,
                ..
            }
            | StmtKind::IfLet {
                then_block,
                else_block,
                ..
            } => {
                collect_unannotated_lets_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_unannotated_lets_block(eb, out);
                }
            }
            StmtKind::ForTuple { vars, body, .. } => {
                for v in vars {
                    if v != "_" {
                        out.push((v.clone(), stmt.span));
                    }
                }
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::ForStruct { fields, body, .. } => {
                for (_, _, bname) in fields {
                    if bname != "_" {
                        out.push((bname.clone(), stmt.span));
                    }
                }
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::While { body, .. }
            | StmtKind::WhileLet { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::ForRange { body, .. }
            | StmtKind::Scope(body)
            | StmtKind::Spawn(body) => {
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::Match { arms, .. } => {
                for arm in arms {
                    if matches!(arm.pattern, Pattern::Struct { .. }) {
                        collect_unannotated_pattern_binds(&arm.pattern, arm.span, out);
                    }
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
    let next_non_ws = |mut idx: usize| -> Option<u8> {
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        bytes.get(idx).copied()
    };
    let mut i = search_from;
    let mut saw_let = false;
    let mut in_tuple = false;
    let mut in_braces = false;
    while i < bytes.len() {
        let b = bytes[i];
        if !in_braces && b == b'(' && (saw_let || i == search_from) {
            saw_let = true;
            in_tuple = true;
            i += 1;
            continue;
        }
        if !in_tuple && b == b'{' {
            in_braces = true;
            i += 1;
            continue;
        }
        if in_tuple && (b == b')' || b == b'=') {
            return None;
        }
        if in_braces && (b == b'}' || b == b'=') {
            return None;
        }
        if is_id_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_id_cont(bytes[i]) {
                i += 1;
            }
            let tok = &line[start..i];
            if in_braces {
                if tok == "mut" {
                    continue;
                }
                if next_non_ws(i) == Some(b':') {
                    // Field label in `field: binding`, not the binding identifier itself
                    continue;
                }
                if tok == name {
                    return Some(line[..i].encode_utf16().count());
                }
            } else if !saw_let {
                if tok == "let" || tok == "for" {
                    saw_let = true;
                }
            } else if tok == "mut" {
                continue;
            } else if next_non_ws(i) == Some(b'{') {
                // Struct name in `let StructName { ... }`
                continue;
            } else if tok == name {
                return Some(line[..i].encode_utf16().count());
            } else if !in_tuple {
                return None;
            }
        } else {
            i += 1;
        }
    }
    None
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let decoded = percent_decode(raw);
    let cleaned = if decoded.len() >= 3
        && decoded.as_bytes()[0] == b'/'
        && decoded.as_bytes()[1].is_ascii_alphabetic()
        && decoded.as_bytes()[2] == b':'
    {
        &decoded[1..]
    } else {
        decoded.as_str()
    };
    Some(PathBuf::from(cleaned))
}

fn path_to_uri(path: &Path) -> String {
    let norm = path.to_string_lossy().replace('\\', "/");
    let stripped = norm.strip_prefix("//?/").unwrap_or(&norm);
    if stripped.starts_with('/') {
        format!("file://{stripped}")
    } else {
        format!("file:///{stripped}")
    }
}

fn canonical_uri_key(uri: &str) -> String {
    if let Some(p) = uri_to_path(uri) {
        let canon = fs::canonicalize(&p).unwrap_or(p);
        let key = path_to_uri(&canon);
        if cfg!(windows) {
            key.to_ascii_lowercase()
        } else {
            key
        }
    } else {
        uri.to_string()
    }
}

fn uris_refer_same_file(a: &str, b: &str) -> bool {
    canonical_uri_key(a) == canonical_uri_key(b)
}

fn format_type_ref_lsp(tr: &nex_syntax::TypeRef) -> String {
    if tr.name == "__Tuple" {
        let args: Vec<String> = tr.args.iter().map(format_type_ref_lsp).collect();
        return format!("({})", args.join(", "));
    }
    if tr.args.is_empty() {
        tr.name.clone()
    } else {
        let args: Vec<String> = tr.args.iter().map(format_type_ref_lsp).collect();
        format!("{}<{}>", tr.name, args.join(", "))
    }
}

/// Walks backward from `col` on a source line to find the innermost enclosing call `callee(...`
/// and counts top-level commas separating arguments so far (ignoring string literals,
/// nested calls, `[...]` lists, and `{...}` blocks/maps).
fn extract_call_context(line: &str, col: usize) -> Option<(String, u32)> {
    let bytes = line.as_bytes();
    let limit = col.min(bytes.len());
    // Each stack entry tracks: (open_paren_offset, comma_count, bracket_depth, brace_depth)
    let mut stack: Vec<(usize, u32, usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < limit {
        if bytes[i] == b'/' && i + 1 < limit && bytes[i + 1] == b'/' {
            break;
        }
        if bytes[i] == b'"' {
            i += 1;
            while i < limit {
                if bytes[i] == b'\\' && i + 1 < limit {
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
        match bytes[i] {
            b'(' => stack.push((i, 0, 0, 0)),
            b')' => {
                let _ = stack.pop();
            }
            b'[' => {
                if let Some(top) = stack.last_mut() {
                    top.2 += 1;
                }
            }
            b']' => {
                if let Some(top) = stack.last_mut() {
                    top.2 = top.2.saturating_sub(1);
                }
            }
            b'{' => {
                if let Some(top) = stack.last_mut() {
                    top.3 += 1;
                }
            }
            b'}' => {
                if let Some(top) = stack.last_mut() {
                    top.3 = top.3.saturating_sub(1);
                }
            }
            b',' => {
                if let Some(top) = stack.last_mut() {
                    if top.2 == 0 && top.3 == 0 {
                        top.1 += 1;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    let (open_paren, active_param, _, _) = stack.pop()?;
    let mut end = open_paren;
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    if start == end {
        return None;
    }
    Some((line[start..end].to_string(), active_param))
}

fn builtin_signature_info(
    name: &str,
) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    match name {
        "str_slice" => Some((
            "fn str_slice(s: String, start: i64, end: i64) -> String",
            "Subcadena segura por índices de carácter UTF-8 [start, end).",
            &["s: String", "start: i64", "end: i64"],
        )),
        "chars_len" => Some((
            "fn chars_len(s: String) -> i64",
            "Devuelve la cantidad de escalares Unicode UTF-8.",
            &["s: String"],
        )),
        "list_slice" => Some((
            "fn list_slice(xs: List<T>, start: i64, end: i64) -> List<T>",
            "Extrae la sublista comprobada [start, end).",
            &["xs: List<T>", "start: i64", "end: i64"],
        )),
        "list_find" => Some((
            "fn list_find(xs: List<T>, pred: |x| -> bool) -> Option<T>",
            "Devuelve el primer elemento que cumple el predicado.",
            &["xs: List<T>", "pred: |x| -> bool"],
        )),
        "list_any" => Some((
            "fn list_any(xs: List<T>, pred: |x| -> bool) -> bool",
            "Comprueba con cortocircuito si algún elemento cumple el predicado.",
            &["xs: List<T>", "pred: |x| -> bool"],
        )),
        "list_all" => Some((
            "fn list_all(xs: List<T>, pred: |x| -> bool) -> bool",
            "Comprueba con cortocircuito si todos los elementos cumplen el predicado.",
            &["xs: List<T>", "pred: |x| -> bool"],
        )),
        "list_fold" => Some((
            "fn list_fold(xs: List<T>, init: A, f: |acc, x| -> A) -> A",
            "Reduce una lista de izquierda a derecha.",
            &["xs: List<T>", "init: A", "f: |acc, x| -> A"],
        )),
        "unwrap_or" => Some((
            "fn unwrap_or(val: Option<T> | Result<T, String>, default: T) -> T",
            "Extrae el valor interno o devuelve el valor por defecto.",
            &["val: Option<T> | Result<T, String>", "default: T"],
        )),
        "chan_select_recv" => Some((
            "fn chan_select_recv(ch_a: Channel<T>, ch_b: Channel<T>) -> Option<T>",
            "Recibe del primer canal homogéneo disponible.",
            &["ch_a: Channel<T>", "ch_b: Channel<T>"],
        )),
        "virtual_list" => Some((
            "virtual_list(label: String, items: List<String>, viewport_height: i64)",
            "Lista virtualizada accesible en bloque view.",
            &[
                "label: String",
                "items: List<String>",
                "viewport_height: i64",
            ],
        )),
        "tabs" => Some((
            "tabs(labels: List<String>, active: i64, action_prefix: String)",
            "Barra de pestañas accesible con navegación ArrowLeft/ArrowRight.",
            &[
                "labels: List<String>",
                "active: i64",
                "action_prefix: String",
            ],
        )),
        "slider" => Some((
            "slider(label: String, value: i64, min: i64, max: i64, action_id: String)",
            "Control deslizable accesible en bloque view.",
            &[
                "label: String",
                "value: i64",
                "min: i64",
                "max: i64",
                "action_id: String",
            ],
        )),
        "checkbox" => Some((
            "checkbox(label: String, checked: bool, action_id: String)",
            "Casilla interactiva accesible en bloque view.",
            &["label: String", "checked: bool", "action_id: String"],
        )),
        "min" => Some((
            "fn min(a: T, b: T) -> T",
            "Mínimo entre dos valores homogéneos i64 o f64.",
            &["a: T", "b: T"],
        )),
        "max" => Some((
            "fn max(a: T, b: T) -> T",
            "Máximo entre dos valores homogéneos i64 o f64.",
            &["a: T", "b: T"],
        )),
        "pow_i64" => Some((
            "fn pow_i64(base: i64, exp: i64) -> i64",
            "Potenciación entera comprobada contra overflow y exponentes negativos.",
            &["base: i64", "exp: i64"],
        )),
        "str_index_of" => Some((
            "fn str_index_of(haystack: String, needle: String) -> Option<i64>",
            "Índice escalar UTF-8 de la primera aparición de needle.",
            &["haystack: String", "needle: String"],
        )),
        "str_repeat" => Some((
            "fn str_repeat(s: String, count: i64) -> String",
            "Repite la cadena count veces con límite seguro anti-OOM.",
            &["s: String", "count: i64"],
        )),
        "str_pad_left" => Some((
            "fn str_pad_left(s: String, width: i64, fill: String) -> String",
            "Rellena por la izquierda hasta width escalares Unicode.",
            &["s: String", "width: i64", "fill: String"],
        )),
        "str_pad_right" => Some((
            "fn str_pad_right(s: String, width: i64, fill: String) -> String",
            "Rellena por la derecha hasta width escalares Unicode.",
            &["s: String", "width: i64", "fill: String"],
        )),
        "list_take" => Some((
            "fn list_take(xs: List<T>, n: i64) -> List<T>",
            "Extrae hasta los primeros n elementos sin pánicos.",
            &["xs: List<T>", "n: i64"],
        )),
        "list_drop" => Some((
            "fn list_drop(xs: List<T>, n: i64) -> List<T>",
            "Omite los primeros n elementos sin pánicos.",
            &["xs: List<T>", "n: i64"],
        )),
        "select" => Some((
            "select(label: String, options: List<String>, selected: i64, action_prefix: String)",
            "Selector accesible (Role::ComboBox) con soporte ArrowDown/ArrowUp.",
            &[
                "label: String",
                "options: List<String>",
                "selected: i64",
                "action_prefix: String",
            ],
        )),
        "banner" => Some((
            "banner(kind: String, text: String)",
            "Banner accesible (Role::Alert / Role::Status) en bloque view.",
            &["kind: String", "text: String"],
        )),
        "stat" => Some((
            "stat(label: String, value: String, delta: String)",
            "Tarjeta métrica KPI compacta accesible en bloque view.",
            &["label: String", "value: String", "delta: String"],
        )),
        "toggle" => Some((
            "toggle(label: String, on: bool, action_id: String)",
            "Interruptor accesible (Role::Switch) en bloque view.",
            &["label: String", "on: bool", "action_id: String"],
        )),
        "clamp" => Some((
            "fn clamp(x: T, lo: T, hi: T) -> T",
            "Acota x en [lo, hi] comprobando lo <= hi (4 backends + nex-verify).",
            &["x: T", "lo: T", "hi: T"],
        )),
        "list_contains" => Some((
            "fn list_contains(xs: List<T>, item: T) -> bool",
            "Comprueba si item pertenece a la lista homogénea xs.",
            &["xs: List<T>", "item: T"],
        )),
        "count_ones" => Some((
            "fn count_ones(x: i64) -> i64",
            "Conteo hardware popcnt de bits en 1 (4 backends + nex-verify).",
            &["x: i64"],
        )),
        "leading_zeros" => Some((
            "fn leading_zeros(x: i64) -> i64",
            "Conteo hardware clz de ceros iniciales (4 backends + nex-verify).",
            &["x: i64"],
        )),
        "trailing_zeros" => Some((
            "fn trailing_zeros(x: i64) -> i64",
            "Conteo hardware ctz de ceros finales (4 backends + nex-verify).",
            &["x: i64"],
        )),
        "str_split_whitespace" => Some((
            "fn str_split_whitespace(s: String) -> List<String>",
            "Divide s por espacios Unicode en lista de palabras.",
            &["s: String"],
        )),
        "str_replace_first" => Some((
            "fn str_replace_first(s: String, from: String, to: String) -> String",
            "Reemplaza la primera aparición de from por to.",
            &["s: String", "from: String", "to: String"],
        )),
        "list_dedup" => Some((
            "fn list_dedup(xs: List<T>) -> List<T>",
            "Elimina duplicados preservando orden de primera aparición.",
            &["xs: List<T>"],
        )),
        "list_sum_i64" => Some((
            "fn list_sum_i64(xs: List<i64>) -> i64",
            "Suma comprobada contra overflow de List<i64>.",
            &["xs: List<i64>"],
        )),
        "list_sum_f64" => Some((
            "fn list_sum_f64(xs: List<f64>) -> f64",
            "Suma IEEE-754 izquierda-a-derecha bit-exacta de List<f64>.",
            &["xs: List<f64>"],
        )),
        "table" => Some((
            "table(headers: List<String>, rows: List<String>)",
            "Tabla accesible (Role::Table/Row/Cell) con columnas separadas por '|'.",
            &["headers: List<String>", "rows: List<String>"],
        )),
        "code_block" => Some((
            "code_block(text: String)",
            "Bloque de código numerado de solo lectura (Role::Code) en view.",
            &["text: String"],
        )),
        "rotate_left" => Some((
            "fn rotate_left(x: i64, n: i64) -> i64",
            "Rotación circular izquierda de 64 bits con n en 0..=63 (4 backends).",
            &["x: i64", "n: i64"],
        )),
        "rotate_right" => Some((
            "fn rotate_right(x: i64, n: i64) -> i64",
            "Rotación circular derecha de 64 bits con n en 0..=63 (4 backends).",
            &["x: i64", "n: i64"],
        )),
        "list_min_i64" => Some((
            "fn list_min_i64(xs: List<i64>) -> Option<i64>",
            "Valor mínimo de List<i64> o None si está vacía.",
            &["xs: List<i64>"],
        )),
        "list_max_i64" => Some((
            "fn list_max_i64(xs: List<i64>) -> Option<i64>",
            "Valor máximo de List<i64> o None si está vacía.",
            &["xs: List<i64>"],
        )),
        "str_trim_start" => Some((
            "fn str_trim_start(s: String) -> String",
            "Elimina espacios Unicode iniciales.",
            &["s: String"],
        )),
        "str_trim_end" => Some((
            "fn str_trim_end(s: String) -> String",
            "Elimina espacios Unicode finales.",
            &["s: String"],
        )),
        "str_count" => Some((
            "fn str_count(haystack: String, needle: String) -> i64",
            "Cuenta apariciones no solapadas de needle en haystack.",
            &["haystack: String", "needle: String"],
        )),
        "map_contains_key" => Some((
            "fn map_contains_key(m: Map<String, V>, key: String) -> bool",
            "Comprueba si key existe en el mapa m.",
            &["m: Map<String, V>", "key: String"],
        )),
        "chip" => Some((
            "chip(label: String, selected: bool, action_id: String)",
            "Píldora interactiva accesible (Role::Button + Toggled) en view.",
            &["label: String", "selected: bool", "action_id: String"],
        )),
        "modal" => Some((
            "modal(title: String, visible: bool, close_action_id: String) { ... }",
            "Diálogo modal accesible (Role::Dialog) cerrable con Escape o botón [X].",
            &["title: String", "visible: bool", "close_action_id: String"],
        )),
        "saturating_add" => Some((
            "fn saturating_add(a: i64, b: i64) -> i64",
            "Suma saturada i64 libre de overflow/traps (4 backends).",
            &["a: i64", "b: i64"],
        )),
        "saturating_sub" => Some((
            "fn saturating_sub(a: i64, b: i64) -> i64",
            "Resta saturada i64 libre de overflow/traps (4 backends).",
            &["a: i64", "b: i64"],
        )),
        "saturating_mul" => Some((
            "fn saturating_mul(a: i64, b: i64) -> i64",
            "Multiplicación saturada i64 libre de overflow/traps (4 backends).",
            &["a: i64", "b: i64"],
        )),
        "str_strip_prefix" => Some((
            "fn str_strip_prefix(s: String, prefix: String) -> Option<String>",
            "Elimina prefijo devolviendo Option<String>.",
            &["s: String", "prefix: String"],
        )),
        "str_strip_suffix" => Some((
            "fn str_strip_suffix(s: String, suffix: String) -> Option<String>",
            "Elimina sufijo devolviendo Option<String>.",
            &["s: String", "suffix: String"],
        )),
        "str_is_ascii" => Some((
            "fn str_is_ascii(s: String) -> bool",
            "Comprueba si todos los caracteres de s son ASCII.",
            &["s: String"],
        )),
        "list_min_f64" => Some((
            "fn list_min_f64(xs: List<f64>) -> Option<f64>",
            "Mínimo determinista (total_cmp) de List<f64>.",
            &["xs: List<f64>"],
        )),
        "list_max_f64" => Some((
            "fn list_max_f64(xs: List<f64>) -> Option<f64>",
            "Máximo determinista (total_cmp) de List<f64>.",
            &["xs: List<f64>"],
        )),
        "list_count" => Some((
            "fn list_count(xs: List<T>, item: T) -> i64",
            "Cuenta ocurrencias de item en xs.",
            &["xs: List<T>", "item: T"],
        )),
        "map_get_or" => Some((
            "fn map_get_or(m: Map<String, V>, key: String, default: V) -> V",
            "Obtiene el valor de key en m o devuelve default.",
            &["m: Map<String, V>", "key: String", "default: V"],
        )),
        "accordion" => Some((
            "accordion(title: String, expanded: bool, toggle_action_id: String) { ... }",
            "Panel desplegable accesible (Role::Button + expanded) en view.",
            &[
                "title: String",
                "expanded: bool",
                "toggle_action_id: String",
            ],
        )),
        "toast" => Some((
            "toast(kind: String, text: String, visible: bool, dismiss_action_id: String)",
            "Notificación toast accesible (Role::Alert/Status) descartable con Escape o [x].",
            &[
                "kind: String",
                "text: String",
                "visible: bool",
                "dismiss_action_id: String",
            ],
        )),
        "wrapping_add" => Some((
            "fn wrapping_add(a: i64, b: i64) -> i64",
            "Suma modular i64 sin overflow/traps (4 backends).",
            &["a: i64", "b: i64"],
        )),
        "wrapping_sub" => Some((
            "fn wrapping_sub(a: i64, b: i64) -> i64",
            "Resta modular i64 sin overflow/traps (4 backends).",
            &["a: i64", "b: i64"],
        )),
        "wrapping_mul" => Some((
            "fn wrapping_mul(a: i64, b: i64) -> i64",
            "Multiplicación modular i64 sin overflow/traps (4 backends).",
            &["a: i64", "b: i64"],
        )),
        "parse_bool" => Some((
            "fn parse_bool(s: String) -> Result<bool, String>",
            "Parsea 'true'/'false' (case-insensitive) devolviendo Result<bool, String>.",
            &["s: String"],
        )),
        "str_reverse" => Some((
            "fn str_reverse(s: String) -> String",
            "Invierte los caracteres Unicode de la cadena s.",
            &["s: String"],
        )),
        "list_index_of" => Some((
            "fn list_index_of(xs: List<T>, item: T) -> Option<i64>",
            "Índice 0-based de la primera aparición de item en xs.",
            &["xs: List<T>", "item: T"],
        )),
        "list_range" => Some((
            "fn list_range(start: i64, end: i64) -> List<i64>",
            "Genera la secuencia semiabierta [start, end) como List<i64>.",
            &["start: i64", "end: i64"],
        )),
        "map_merge" => Some((
            "fn map_merge(base: Map<String, V>, overrides: Map<String, V>) -> Map<String, V>",
            "Fusiona dos mapas deterministas prevaleciendo overrides.",
            &["base: Map<String, V>", "overrides: Map<String, V>"],
        )),
        "bytes_starts_with" => Some((
            "fn bytes_starts_with(data: Bytes, prefix: Bytes) -> bool",
            "Comprueba si data inicia con los bytes de prefix.",
            &["data: Bytes", "prefix: Bytes"],
        )),
        "bytes_ends_with" => Some((
            "fn bytes_ends_with(data: Bytes, suffix: Bytes) -> bool",
            "Comprueba si data finaliza con los bytes de suffix.",
            &["data: Bytes", "suffix: Bytes"],
        )),
        "breadcrumb" => Some((
            "breadcrumb(items: List<String>, action_prefix: String)",
            "Ruta de navegación accesible (Role::Navigation) con botones ancestros y soporte RTL.",
            &["items: List<String>", "action_prefix: String"],
        )),
        "pagination" => Some((
            "pagination(page: i64, total_pages: i64, action_prefix: String)",
            "Control de paginación accesible (Role::Navigation) con Prev/Next.",
            &["page: i64", "total_pages: i64", "action_prefix: String"],
        )),
        "checked_add" => Some((
            "fn checked_add(a: i64, b: i64) -> Option<i64>",
            "Suma segura i64 devolviendo Option<i64> (None en overflow).",
            &["a: i64", "b: i64"],
        )),
        "checked_sub" => Some((
            "fn checked_sub(a: i64, b: i64) -> Option<i64>",
            "Resta segura i64 devolviendo Option<i64> (None en overflow).",
            &["a: i64", "b: i64"],
        )),
        "checked_mul" => Some((
            "fn checked_mul(a: i64, b: i64) -> Option<i64>",
            "Multiplicación segura i64 devolviendo Option<i64> (None en overflow).",
            &["a: i64", "b: i64"],
        )),
        "checked_div" => Some((
            "fn checked_div(a: i64, b: i64) -> Option<i64>",
            "División segura i64 devolviendo Option<i64> (None en /0 o MIN/-1).",
            &["a: i64", "b: i64"],
        )),
        "copysign_f64" => Some((
            "fn copysign_f64(mag: f64, sign: f64) -> f64",
            "Magnitud de mag con el signo IEEE-754 de sign (4 backends).",
            &["mag: f64", "sign: f64"],
        )),
        "is_nan_f64" => Some((
            "fn is_nan_f64(x: f64) -> bool",
            "Comprueba si x es IEEE-754 NaN (4 backends).",
            &["x: f64"],
        )),
        "is_finite_f64" => Some((
            "fn is_finite_f64(x: f64) -> bool",
            "Comprueba si x es finito (ni NaN ni ±Inf, 4 backends).",
            &["x: f64"],
        )),
        "str_is_empty" => Some((
            "fn str_is_empty(s: String) -> bool",
            "Devuelve true si la cadena s está vacía.",
            &["s: String"],
        )),
        "str_trim_matches" => Some((
            "fn str_trim_matches(s: String, chars: String) -> String",
            "Elimina caracteres de chars en ambos extremos de s.",
            &["s: String", "chars: String"],
        )),
        "list_sort_desc" => Some((
            "fn list_sort_desc(xs: List<T>) -> List<T>",
            "Ordena una copia de xs de mayor a menor.",
            &["xs: List<T>"],
        )),
        "list_zip_str" => Some((
            "fn list_zip_str(a: List<String>, b: List<String>, sep: String) -> List<String>",
            "Empareja dos listas de cadenas uniendo pares con sep.",
            &["a: List<String>", "b: List<String>", "sep: String"],
        )),
        "map_is_empty" => Some((
            "fn map_is_empty(m: Map<String, V>) -> bool",
            "Devuelve true si el mapa m está vacío.",
            &["m: Map<String, V>"],
        )),
        "bytes_eq" => Some((
            "fn bytes_eq(a: Bytes, b: Bytes) -> bool",
            "Comprueba igualdad exacta byte-a-byte entre buffers Bytes.",
            &["a: Bytes", "b: Bytes"],
        )),
        "stepper" => Some((
            "stepper(steps: List<String>, active_step: i64, action_prefix: String)",
            "Indicador de pasos accesible (Role::List + step buttons) en view.",
            &[
                "steps: List<String>",
                "active_step: i64",
                "action_prefix: String",
            ],
        )),
        "tree_view" => Some((
            "tree_view(label: String, nodes: List<String>, selected: i64, action_prefix: String)",
            "Árbol jerárquico accesible (Role::Tree/TreeItem) con navegación ArrowUp/Down.",
            &[
                "label: String",
                "nodes: List<String>",
                "selected: i64",
                "action_prefix: String",
            ],
        )),
        "i64_to_hex" => Some((
            "fn i64_to_hex(x: i64) -> String",
            "Formatea x en hexadecimal minúscula.",
            &["x: i64"],
        )),
        "i64_to_bin" => Some((
            "fn i64_to_bin(x: i64) -> String",
            "Formatea x en binario sin prefijo.",
            &["x: i64"],
        )),
        "parse_i64_radix" => Some((
            "fn parse_i64_radix(s: String, radix: i64) -> Result<i64, String>",
            "Parsea s en base 2..=36 devolviendo Result<i64, String>.",
            &["s: String", "radix: i64"],
        )),
        "list_unique_count" => Some((
            "fn list_unique_count(xs: List<T>) -> i64",
            "Cuenta los elementos distintos en xs.",
            &["xs: List<T>"],
        )),
        "bytes_repeat" => Some((
            "fn bytes_repeat(data: Bytes, n: i64) -> Bytes",
            "Repite data n veces comprobando límites.",
            &["data: Bytes", "n: i64"],
        )),
        "bytes_find" => Some((
            "fn bytes_find(haystack: Bytes, needle: Bytes) -> Option<i64>",
            "Busca subsecuencia needle en haystack devolviendo Option<i64>.",
            &["haystack: Bytes", "needle: Bytes"],
        )),
        "pow_f64" => Some((
            "fn pow_f64(base: f64, exp: f64) -> f64",
            "Potencia IEEE-754 base^exp.",
            &["base: f64", "exp: f64"],
        )),
        "sin_f64" => Some((
            "fn sin_f64(x: f64) -> f64",
            "Seno trigonométrico IEEE-754 en radianes.",
            &["x: f64"],
        )),
        "cos_f64" => Some((
            "fn cos_f64(x: f64) -> f64",
            "Coseno trigonométrico IEEE-754 en radianes.",
            &["x: f64"],
        )),
        "ln_f64" => Some((
            "fn ln_f64(x: f64) -> f64",
            "Logaritmo natural IEEE-754.",
            &["x: f64"],
        )),
        "gauge" => Some((
            "gauge(label: String, value: i64, max: i64, unit: String)",
            "Medidor de telemetría accesible (Role::ProgressIndicator) en view.",
            &["label: String", "value: i64", "max: i64", "unit: String"],
        )),
        "split_pane" => Some((
            "split_pane(ratio_pct: i64) { ... } { ... }",
            "Panel dividido dual RTL-aware (Role::Group) en view.",
            &["ratio_pct: i64"],
        )),
        "signum" => Some((
            "fn signum(x: i64) -> i64",
            "Signo entero (-1, 0, 1) en los 4 backends.",
            &["x: i64"],
        )),
        "midpoint" => Some((
            "fn midpoint(a: i64, b: i64) -> i64",
            "Punto medio floor((a + b) / 2) libre de overflow en los 4 backends.",
            &["a: i64", "b: i64"],
        )),
        "div_euclid" => Some((
            "fn div_euclid(a: i64, b: i64) -> i64",
            "División euclidiana comprobada i64 en los 4 backends.",
            &["a: i64", "b: i64"],
        )),
        "rem_euclid" => Some((
            "fn rem_euclid(a: i64, b: i64) -> i64",
            "Residuo euclidiano no negativo i64 en los 4 backends.",
            &["a: i64", "b: i64"],
        )),
        "exp_f64" => Some((
            "fn exp_f64(x: f64) -> f64",
            "Exponencial natural e^x IEEE-754.",
            &["x: f64"],
        )),
        "log10_f64" => Some((
            "fn log10_f64(x: f64) -> f64",
            "Logaritmo base 10 IEEE-754.",
            &["x: f64"],
        )),
        "atan2_f64" => Some((
            "fn atan2_f64(y: f64, x: f64) -> f64",
            "Arcotangente de 4 cuadrantes IEEE-754.",
            &["y: f64", "x: f64"],
        )),
        "hypot_f64" => Some((
            "fn hypot_f64(x: f64, y: f64) -> f64",
            "Hipotenusa euclidiana IEEE-754.",
            &["x: f64", "y: f64"],
        )),
        "str_split_once" => Some((
            "fn str_split_once(s: String, sep: String) -> Option<(String, String)>",
            "Divide s en la primera aparición de sep devolviendo una tupla opcional.",
            &["s: String", "sep: String"],
        )),
        "str_rsplit_once" => Some((
            "fn str_rsplit_once(s: String, sep: String) -> Option<(String, String)>",
            "Divide s en la última aparición de sep devolviendo una tupla opcional.",
            &["s: String", "sep: String"],
        )),
        "list_chunk" => Some((
            "fn list_chunk(xs: List<String>, size: i64, sep: String) -> List<String>",
            "Agrupa xs en bloques de longitud size unidos con sep.",
            &["xs: List<String>", "size: i64", "sep: String"],
        )),
        "list_window_sum" => Some((
            "fn list_window_sum(xs: List<i64>, window: i64) -> List<i64>",
            "Sumas comprobadas en ventanas deslizantes sobre xs.",
            &["xs: List<i64>", "window: i64"],
        )),
        "map_filter_values" => Some((
            "fn map_filter_values(m: Map<String, i64>, min: i64, max: i64) -> Map<String, i64>",
            "Filtra m conservando valores en el rango [min, max].",
            &["m: Map<String, i64>", "min: i64", "max: i64"],
        )),
        "bytes_from_hex" => Some((
            "fn bytes_from_hex(hex: String) -> Bytes",
            "Decodifica cadena hexadecimal par en Bytes.",
            &["hex: String"],
        )),
        "sparkline" => Some((
            "sparkline(label: String, samples: List<i64>, unit: String)",
            "Gráfico sparkline accesible (Role::Status, 1 draw-call) en view.",
            &["label: String", "samples: List<i64>", "unit: String"],
        )),
        "tag_group" => Some((
            "tag_group(label: String, tags: List<String>, active_idx: i64, action_prefix: String)",
            "Grupo horizontal de etiquetas seleccionables (Role::List + ArrowLeft/Right) en view.",
            &[
                "label: String",
                "tags: List<String>",
                "active_idx: i64",
                "action_prefix: String",
            ],
        )),
        "f64_min" => Some((
            "fn f64_min(a: f64, b: f64) -> f64",
            "Mínimo IEEE-754 entre a y b.",
            &["a: f64", "b: f64"],
        )),
        "f64_max" => Some((
            "fn f64_max(a: f64, b: f64) -> f64",
            "Máximo IEEE-754 entre a y b.",
            &["a: f64", "b: f64"],
        )),
        "f64_clamp" => Some((
            "fn f64_clamp(x: f64, lo: f64, hi: f64) -> f64",
            "Acota x al rango [lo, hi] en IEEE-754.",
            &["x: f64", "lo: f64", "hi: f64"],
        )),
        "lerp_f64" => Some((
            "fn lerp_f64(a: f64, b: f64, t: f64) -> f64",
            "Interpolación lineal a + (b - a) * t.",
            &["a: f64", "b: f64", "t: f64"],
        )),
        "str_lines_count" => Some((
            "fn str_lines_count(s: String) -> i64",
            "Cuenta las líneas lógicas UTF-8 de s.",
            &["s: String"],
        )),
        "str_capitalize" => Some((
            "fn str_capitalize(s: String) -> String",
            "Capitaliza el primer carácter Unicode y pasa el resto a minúsculas.",
            &["s: String"],
        )),
        "list_enumerate" => Some((
            "fn list_enumerate(xs: List<String>) -> List<(i64, String)>",
            "Devuelve pares (índice, texto) de xs.",
            &["xs: List<String>"],
        )),
        "list_partition_count" => Some((
            "fn list_partition_count(xs: List<i64>, threshold: i64) -> (i64, i64)",
            "Cuenta elementos menores y mayores/iguales al umbral.",
            &["xs: List<i64>", "threshold: i64"],
        )),
        "map_invert_str" => Some((
            "fn map_invert_str(m: Map<String, String>) -> Map<String, String>",
            "Invierte claves y valores del mapa ordenado.",
            &["m: Map<String, String>"],
        )),
        "bytes_reverse" => Some((
            "fn bytes_reverse(b: Bytes) -> Bytes",
            "Invierte el orden de bytes de b.",
            &["b: Bytes"],
        )),
        "status_dot" => Some((
            "status_dot(label: String, level: String)",
            "Indicador compacto de estado accesible (Role::Status, RTL-aware) en view.",
            &["label: String", "level: String"],
        )),
        "key_value_list" => Some((
            "key_value_list(title: String, pairs: List<String>)",
            "Lista clave|valor accesible (Role::List + ListItem, RTL-aware) en view.",
            &["title: String", "pairs: List<String>"],
        )),
        "is_power_of_two" => Some((
            "fn is_power_of_two(x: i64) -> bool",
            "Devuelve true si x es potencia exacta de 2 (x > 0).",
            &["x: i64"],
        )),
        "ilog2" => Some((
            "fn ilog2(x: i64) -> i64",
            "Logaritmo entero floor(log2(x)) para x > 0.",
            &["x: i64"],
        )),
        "next_power_of_two" => Some((
            "fn next_power_of_two(x: i64) -> i64",
            "Menor potencia de 2 >= x hasta 2^62.",
            &["x: i64"],
        )),
        "f64_signum" => Some((
            "fn f64_signum(x: f64) -> f64",
            "Signo de 3 vías (-1.0, 0.0, 1.0) en f64.",
            &["x: f64"],
        )),
        "f64_rem_euclid" => Some((
            "fn f64_rem_euclid(a: f64, b: f64) -> f64",
            "Residuo euclidiano no negativo en f64.",
            &["a: f64", "b: f64"],
        )),
        "str_truncate" => Some((
            "fn str_truncate(s: String, max_chars: i64) -> String",
            "Trunca s a un máximo de max_chars caracteres UTF-8.",
            &["s: String", "max_chars: i64"],
        )),
        "str_ensure_prefix" => Some((
            "fn str_ensure_prefix(s: String, prefix: String) -> String",
            "Asegura que s comience por prefix.",
            &["s: String", "prefix: String"],
        )),
        "str_ensure_suffix" => Some((
            "fn str_ensure_suffix(s: String, suffix: String) -> String",
            "Asegura que s termine en suffix.",
            &["s: String", "suffix: String"],
        )),
        "list_flatten_str" => Some((
            "fn list_flatten_str(xs: List<String>, sep: String) -> List<String>",
            "Divide cada cadena de xs por sep y aplana el resultado.",
            &["xs: List<String>", "sep: String"],
        )),
        "list_interleave" => Some((
            "fn list_interleave(a: List<String>, b: List<String>) -> List<String>",
            "Intercala alternadamente los elementos de a y b.",
            &["a: List<String>", "b: List<String>"],
        )),
        "map_entries" => Some((
            "fn map_entries(m: Map<String, String>) -> List<(String, String)>",
            "Devuelve las entradas ordenadas de m como List<(String, String)>.",
            &["m: Map<String, String>"],
        )),
        "map_from_pairs" => Some((
            "fn map_from_pairs(pairs: List<(String, String)>) -> Map<String, String>",
            "Construye Map<String, String> desde una lista de pares (clave, valor).",
            &["pairs: List<(String, String)>"],
        )),
        "bytes_pad_left" => Some((
            "fn bytes_pad_left(b: Bytes, target_len: i64, fill: i64) -> Bytes",
            "Rellena b por la izquierda con el byte fill (0..=255) hasta target_len.",
            &["b: Bytes", "target_len: i64", "fill: i64"],
        )),
        "progress_ring" => Some((
            "progress_ring(label: String, percent: i64)",
            "Anillo radial de progreso accesible (Role::ProgressBar, RTL-aware) en view.",
            &["label: String", "percent: i64"],
        )),
        "timeline" => Some((
            "timeline(title: String, events: List<String>)",
            "Línea temporal accesible (Role::List + ListItem, RTL-aware) en view.",
            &["title: String", "events: List<String>"],
        )),
        "abs_diff" => Some((
            "fn abs_diff(a: i64, b: i64) -> i64",
            "Diferencia absoluta comprobada |a - b| en i64 (paridad 4-vías).",
            &["a: i64", "b: i64"],
        )),
        "swap_bytes" => Some((
            "fn swap_bytes(x: i64) -> i64",
            "Invierte el orden de bytes de x (involución exacta).",
            &["x: i64"],
        )),
        "reverse_bits" => Some((
            "fn reverse_bits(x: i64) -> i64",
            "Invierte el orden de los 64 bits de x (involución exacta).",
            &["x: i64"],
        )),
        "f64_fract" => Some((
            "fn f64_fract(x: f64) -> f64",
            "Devuelve la parte fraccionaria IEEE-754 de x.",
            &["x: f64"],
        )),
        "f64_to_radians" => Some((
            "fn f64_to_radians(deg: f64) -> f64",
            "Convierte grados a radianes en f64.",
            &["deg: f64"],
        )),
        "f64_to_degrees" => Some((
            "fn f64_to_degrees(rad: f64) -> f64",
            "Convierte radianes a grados en f64.",
            &["rad: f64"],
        )),
        "str_between" => Some((
            "fn str_between(s: String, start: String, end: String) -> Option<String>",
            "Extrae el segmento delimitado entre start y end.",
            &["s: String", "start: String", "end: String"],
        )),
        "list_prefix_sum_i64" => Some((
            "fn list_prefix_sum_i64(xs: List<i64>) -> List<i64>",
            "Calcula sumas acumuladas checked sobre List<i64>.",
            &["xs: List<i64>"],
        )),
        "list_join_i64" => Some((
            "fn list_join_i64(xs: List<i64>, sep: String) -> String",
            "Une los enteros de xs separados por sep.",
            &["xs: List<i64>", "sep: String"],
        )),
        "map_filter_keys_prefix" => Some((
            "fn map_filter_keys_prefix(m: Map<String, String>, prefix: String) -> Map<String, String>",
            "Filtra claves de Map<String, String> que empiezan con prefix.",
            &["m: Map<String, String>", "prefix: String"],
        )),
        "map_count_values_ge" => Some((
            "fn map_count_values_ge(m: Map<String, i64>, threshold: i64) -> i64",
            "Cuenta valores >= threshold en Map<String, i64>.",
            &["m: Map<String, i64>", "threshold: i64"],
        )),
        "bytes_count_byte" => Some((
            "fn bytes_count_byte(b: Bytes, needle: i64) -> i64",
            "Cuenta apariciones de needle (0..=255) en Bytes.",
            &["b: Bytes", "needle: i64"],
        )),
        "bytes_slice_eq" => Some((
            "fn bytes_slice_eq(b: Bytes, offset: i64, needle: Bytes) -> bool",
            "Comprueba sin pánico si b coincide con needle en offset.",
            &["b: Bytes", "offset: i64", "needle: Bytes"],
        )),
        "bar_chart" => Some((
            "bar_chart(title: String, entries: List<String>, unit: String)",
            "Gráfico de barras horizontales proporcionales accesible (Role::List + ListItem, RTL) en view.",
            &["title: String", "entries: List<String>", "unit: String"],
        )),
        "callout" => Some((
            "callout(kind: String, title: String, body: String)",
            "Panel callout destacado accesible (Role::Alert / Role::Status, RTL) en view.",
            &["kind: String", "title: String", "body: String"],
        )),
        "isqrt" => Some((
            "fn isqrt(x: i64) -> i64",
            "Raíz cuadrada entera exacta floor(sqrt(x)) para x >= 0 (paridad 4-vías).",
            &["x: i64"],
        )),
        "saturating_abs" => Some((
            "fn saturating_abs(x: i64) -> i64",
            "Valor absoluto saturado en i64 sin overflow (paridad 4-vías).",
            &["x: i64"],
        )),
        "saturating_neg" => Some((
            "fn saturating_neg(x: i64) -> i64",
            "Negación saturada en i64 sin overflow (paridad 4-vías).",
            &["x: i64"],
        )),
        "checked_rem" => Some((
            "fn checked_rem(a: i64, b: i64) -> Option<i64>",
            "Residuo entero comprobado que devuelve None en división por cero o MIN % -1.",
            &["a: i64", "b: i64"],
        )),
        "f64_cbrt" => Some((
            "fn f64_cbrt(x: f64) -> f64",
            "Raíz cúbica IEEE-754 de x.",
            &["x: f64"],
        )),
        "f64_log2" => Some((
            "fn f64_log2(x: f64) -> f64",
            "Logaritmo en base 2 IEEE-754 de x.",
            &["x: f64"],
        )),
        "f64_exp2" => Some((
            "fn f64_exp2(x: f64) -> f64",
            "Exponencial base 2 IEEE-754 (2^x).",
            &["x: f64"],
        )),
        "str_rsplit_n" => Some((
            "fn str_rsplit_n(s: String, sep: String, max_parts: i64) -> List<String>",
            "Divide s desde la derecha por sep en hasta max_parts partes.",
            &["s: String", "sep: String", "max_parts: i64"],
        )),
        "str_remove_matches" => Some((
            "fn str_remove_matches(s: String, pat: String) -> String",
            "Elimina todas las ocurrencias de pat en s.",
            &["s: String", "pat: String"],
        )),
        "list_running_max_i64" => Some((
            "fn list_running_max_i64(xs: List<i64>) -> List<i64>",
            "Calcula los máximos prefijos acumulados sobre List<i64>.",
            &["xs: List<i64>"],
        )),
        "list_dedup_adjacent_str" => Some((
            "fn list_dedup_adjacent_str(xs: List<String>) -> List<String>",
            "Elimina duplicados adyacentes consecutivos en List<String>.",
            &["xs: List<String>"],
        )),
        "map_update_add_i64" => Some((
            "fn map_update_add_i64(m: Map<String, i64>, key: String, delta: i64) -> Map<String, i64>",
            "Suma delta (checked) a la clave key en Map<String, i64>.",
            &["m: Map<String, i64>", "key: String", "delta: i64"],
        )),
        "map_sum_values_i64" => Some((
            "fn map_sum_values_i64(m: Map<String, i64>) -> i64",
            "Suma comprobada de todos los valores de Map<String, i64>.",
            &["m: Map<String, i64>"],
        )),
        "bytes_chunks_hex" => Some((
            "fn bytes_chunks_hex(b: Bytes, chunk_size: i64) -> List<String>",
            "Divide Bytes en bloques de chunk_size > 0 codificados en hexadecimal.",
            &["b: Bytes", "chunk_size: i64"],
        )),
        "metric_grid" => Some((
            "metric_grid(title: String, items: List<String>)",
            "Cuadrícula KPI de 2 columnas accesible (Role::List + ListItem, RTL) en view.",
            &["title: String", "items: List<String>"],
        )),
        "log_stream" => Some((
            "log_stream(title: String, lines: List<String>)",
            "Flujo de logs con severidad accesible (Role::List + ListItem, RTL) en view.",
            &["title: String", "lines: List<String>"],
        )),
        "leading_ones" => Some((
            "fn leading_ones(x: i64) -> i64",
            "Cuenta los bits 1 iniciales en i64 (paridad 4-vías).",
            &["x: i64"],
        )),
        "trailing_ones" => Some((
            "fn trailing_ones(x: i64) -> i64",
            "Cuenta los bits 1 finales en i64 (paridad 4-vías).",
            &["x: i64"],
        )),
        "next_multiple_of" => Some((
            "fn next_multiple_of(a: i64, m: i64) -> i64",
            "Menor múltiplo de m >= a (a >= 0, m > 0, checked, paridad 4-vías).",
            &["a: i64", "m: i64"],
        )),
        "f64_tan" => Some((
            "fn f64_tan(x: f64) -> f64",
            "Tangente trigonométrica IEEE-754 de x (radianes).",
            &["x: f64"],
        )),
        "f64_asin" => Some((
            "fn f64_asin(x: f64) -> f64",
            "Arcoseno IEEE-754 de x (radianes).",
            &["x: f64"],
        )),
        "f64_acos" => Some((
            "fn f64_acos(x: f64) -> f64",
            "Arcocoseno IEEE-754 de x (radianes).",
            &["x: f64"],
        )),
        "str_common_prefix" => Some((
            "fn str_common_prefix(a: String, b: String) -> String",
            "Devuelve el prefijo común Unicode más largo entre a y b.",
            &["a: String", "b: String"],
        )),
        "str_wrap_words" => Some((
            "fn str_wrap_words(s: String, max_width: i64) -> List<String>",
            "Ajusta palabras de s en líneas de ancho máximo max_width > 0.",
            &["s: String", "max_width: i64"],
        )),
        "list_running_min_i64" => Some((
            "fn list_running_min_i64(xs: List<i64>) -> List<i64>",
            "Calcula los mínimos prefijos acumulados de xs.",
            &["xs: List<i64>"],
        )),
        "list_frequencies_str" => Some((
            "fn list_frequencies_str(xs: List<String>) -> Map<String, i64>",
            "Cuenta frecuencias deterministas de cadenas en Map<String, i64>.",
            &["xs: List<String>"],
        )),
        "map_keys_sorted_by_val_i64" => Some((
            "fn map_keys_sorted_by_val_i64(m: Map<String, i64>) -> List<String>",
            "Ordena las claves de Map<String, i64> por valor descendente.",
            &["m: Map<String, i64>"],
        )),
        "bytes_starts_with_hex" => Some((
            "fn bytes_starts_with_hex(b: Bytes, hex_prefix: String) -> bool",
            "Comprueba si b comienza por el prefijo hexadecimal dado.",
            &["b: Bytes", "hex_prefix: String"],
        )),
        "bytes_hamming_distance" => Some((
            "fn bytes_hamming_distance(a: Bytes, b: Bytes) -> i64",
            "Distancia de Hamming en bits entre dos buffers Bytes de igual longitud.",
            &["a: Bytes", "b: Bytes"],
        )),
        "heatmap" => Some((
            "heatmap(title: String, rows: List<String>)",
            "Mapa de calor matricial accesible (Role::List + ListItem, RTL) en view.",
            &["title: String", "rows: List<String>"],
        )),
        "diff_view" => Some((
            "diff_view(title: String, lines: List<String>)",
            "Visor de diferencias unificado accesible (Role::List + ListItem, RTL) en view.",
            &["title: String", "lines: List<String>"],
        )),
        "div_ceil" => Some((
            "fn div_ceil(a: i64, b: i64) -> i64",
            "División entera hacia +∞ comprobada (4-vías + Tier-19).",
            &["a: i64", "b: i64"],
        )),
        "div_floor" => Some((
            "fn div_floor(a: i64, b: i64) -> i64",
            "División entera hacia -∞ comprobada (4-vías + Tier-19).",
            &["a: i64", "b: i64"],
        )),
        "sar" => Some((
            "fn sar(a: i64, shift: i64) -> i64",
            "Desplazamiento aritmético derecho con signo comprobado (shift 0..=63).",
            &["a: i64", "shift: i64"],
        )),
        "checked_shl" => Some((
            "fn checked_shl(a: i64, shift: i64) -> Option<i64>",
            "Desplazamiento izquierdo seguro devolviendo Option<i64>.",
            &["a: i64", "shift: i64"],
        )),
        "checked_shr" => Some((
            "fn checked_shr(a: i64, shift: i64) -> Option<i64>",
            "Desplazamiento derecho lógico seguro devolviendo Option<i64>.",
            &["a: i64", "shift: i64"],
        )),
        "f64_sinh" => Some((
            "fn f64_sinh(x: f64) -> f64",
            "Seno hiperbólico IEEE-754.",
            &["x: f64"],
        )),
        "f64_cosh" => Some((
            "fn f64_cosh(x: f64) -> f64",
            "Coseno hiperbólico IEEE-754.",
            &["x: f64"],
        )),
        "f64_tanh" => Some((
            "fn f64_tanh(x: f64) -> f64",
            "Tangente hiperbólica IEEE-754.",
            &["x: f64"],
        )),
        "str_common_suffix" => Some((
            "fn str_common_suffix(a: String, b: String) -> String",
            "Sufijo común Unicode más largo entre a y b.",
            &["a: String", "b: String"],
        )),
        "str_escape_json" => Some((
            "fn str_escape_json(s: String) -> String",
            "Escapa caracteres especiales JSON conforme a RFC 8259.",
            &["s: String"],
        )),
        "list_argmax_i64" => Some((
            "fn list_argmax_i64(xs: List<i64>) -> Option<i64>",
            "Índice del primer máximo de List<i64>.",
            &["xs: List<i64>"],
        )),
        "list_argmin_i64" => Some((
            "fn list_argmin_i64(xs: List<i64>) -> Option<i64>",
            "Índice del primer mínimo de List<i64>.",
            &["xs: List<i64>"],
        )),
        "map_filter_min_i64" => Some((
            "fn map_filter_min_i64(m: Map<String, i64>, min_val: i64) -> Map<String, i64>",
            "Filtra entradas de Map<String, i64> con valor >= min_val.",
            &["m: Map<String, i64>", "min_val: i64"],
        )),
        "bytes_ends_with_hex" => Some((
            "fn bytes_ends_with_hex(b: Bytes, hex_suffix: String) -> bool",
            "Comprueba si b termina por el sufijo hexadecimal indicado.",
            &["b: Bytes", "hex_suffix: String"],
        )),
        "bytes_xor_hex" => Some((
            "fn bytes_xor_hex(b: Bytes, hex_key: String) -> Bytes",
            "Aplica XOR cíclico sobre b con la clave hexadecimal no vacía.",
            &["b: Bytes", "hex_key: String"],
        )),
        "flamegraph" => Some((
            "flamegraph(title: String, frames: List<String>)",
            "Flamegraph apilado accesible ('depth|label|pct', RTL) en view.",
            &["title: String", "frames: List<String>"],
        )),
        "command_palette" => Some((
            "command_palette(title: String, items: List<String>, selected: i64, action_prefix: String)",
            "Paleta de comandos interactiva accesible (ArrowUp/ArrowDown, RTL) en view.",
            &[
                "title: String",
                "items: List<String>",
                "selected: i64",
                "action_prefix: String",
            ],
        )),
        "bit_get" => Some((
            "fn bit_get(a: i64, idx: i64) -> i64",
            "Lee el bit en posición idx (0..=63) devolviendo 0 o 1.",
            &["a: i64", "idx: i64"],
        )),
        "bit_set" => Some((
            "fn bit_set(a: i64, idx: i64) -> i64",
            "Activa (pone a 1) el bit en posición idx (0..=63).",
            &["a: i64", "idx: i64"],
        )),
        "bit_clear" => Some((
            "fn bit_clear(a: i64, idx: i64) -> i64",
            "Limpia (pone a 0) el bit en posición idx (0..=63).",
            &["a: i64", "idx: i64"],
        )),
        "checked_pow" => Some((
            "fn checked_pow(base: i64, exp: i64) -> Option<i64>",
            "Potencia entera segura devolviendo Option<i64>.",
            &["base: i64", "exp: i64"],
        )),
        "f64_asinh" => Some((
            "fn f64_asinh(x: f64) -> f64",
            "Seno hiperbólico inverso IEEE-754.",
            &["x: f64"],
        )),
        "f64_acosh" => Some((
            "fn f64_acosh(x: f64) -> f64",
            "Coseno hiperbólico inverso IEEE-754.",
            &["x: f64"],
        )),
        "f64_atanh" => Some((
            "fn f64_atanh(x: f64) -> f64",
            "Tangente hiperbólica inversa IEEE-754.",
            &["x: f64"],
        )),
        "str_indent_lines" => Some((
            "fn str_indent_lines(s: String, prefix: String) -> String",
            "Indenta cada línea no vacía de s con prefix.",
            &["s: String", "prefix: String"],
        )),
        "str_dedent_lines" => Some((
            "fn str_dedent_lines(s: String) -> String",
            "Elimina la sangría común mínima de las líneas no vacías.",
            &["s: String"],
        )),
        "list_median_i64" => Some((
            "fn list_median_i64(xs: List<i64>) -> Option<i64>",
            "Mediana ordenada segura sin overflow de List<i64>.",
            &["xs: List<i64>"],
        )),
        "list_window_max_i64" => Some((
            "fn list_window_max_i64(xs: List<i64>, window: i64) -> List<i64>",
            "Máximo por ventanas deslizantes de tamaño window > 0.",
            &["xs: List<i64>", "window: i64"],
        )),
        "map_filter_max_i64" => Some((
            "fn map_filter_max_i64(m: Map<String, i64>, max_val: i64) -> Map<String, i64>",
            "Filtra entradas de Map<String, i64> con valor <= max_val.",
            &["m: Map<String, i64>", "max_val: i64"],
        )),
        "bytes_trim_zero_prefix" => Some((
            "fn bytes_trim_zero_prefix(b: Bytes) -> Bytes",
            "Elimina bytes 0x00 iniciales de b.",
            &["b: Bytes"],
        )),
        "bytes_crc32" => Some((
            "fn bytes_crc32(b: Bytes) -> i64",
            "Suma de verificación IEEE 802.3 CRC-32 de b.",
            &["b: Bytes"],
        )),
        "kanban_board" => Some((
            "kanban_board(title: String, columns: List<String>)",
            "Tablero Kanban multicolumna accesible ('Col|a;b', RTL) en view.",
            &["title: String", "columns: List<String>"],
        )),
        "alert_feed" => Some((
            "alert_feed(title: String, alerts: List<String>, selected: i64, action_prefix: String)",
            "Bandeja interactiva de alertas con severidad (ArrowUp/ArrowDown, RTL) en view.",
            &[
                "title: String",
                "alerts: List<String>",
                "selected: i64",
                "action_prefix: String",
            ],
        )),
        "bit_toggle" => Some((
            "fn bit_toggle(a: i64, idx: i64) -> i64",
            "Invierte el bit idx (0..=63) en a (4-vías + Tier-21).",
            &["a: i64", "idx: i64"],
        )),
        "bit_mask" => Some((
            "fn bit_mask(n: i64) -> i64",
            "Máscara de n bits bajos en 1 (0..=64; 4-vías + Tier-21).",
            &["n: i64"],
        )),
        "bit_extract" => Some((
            "fn bit_extract(x: i64, offset: i64, width: i64) -> i64",
            "Extrae width bits de x desde offset (4-vías + Tier-21).",
            &["x: i64", "offset: i64", "width: i64"],
        )),
        "saturating_pow" => Some((
            "fn saturating_pow(base: i64, exp: i64) -> i64",
            "Potencia entera saturada i64 para exp >= 0 (4-vías).",
            &["base: i64", "exp: i64"],
        )),
        "f64_exp_m1" => Some((
            "fn f64_exp_m1(x: f64) -> f64",
            "Calcula e^x - 1 con precisión IEEE-754.",
            &["x: f64"],
        )),
        "f64_ln_1p" => Some((
            "fn f64_ln_1p(x: f64) -> f64",
            "Calcula ln(1 + x) con precisión IEEE-754.",
            &["x: f64"],
        )),
        "f64_atan" => Some((
            "fn f64_atan(x: f64) -> f64",
            "Arcotangente IEEE-754 en radianes.",
            &["x: f64"],
        )),
        "str_strip_ansi" => Some((
            "fn str_strip_ansi(s: String) -> String",
            "Elimina secuencias ANSI CSI de s.",
            &["s: String"],
        )),
        "str_pad_center" => Some((
            "fn str_pad_center(s: String, width: i64, pad: String) -> String",
            "Centra s al ancho width usando pad.",
            &["s: String", "width: i64", "pad: String"],
        )),
        "list_window_min_i64" => Some((
            "fn list_window_min_i64(xs: List<i64>, window: i64) -> List<i64>",
            "Mínimo móvil por ventanas deslizantes de tamaño window > 0.",
            &["xs: List<i64>", "window: i64"],
        )),
        "list_percentile_i64" => Some((
            "fn list_percentile_i64(xs: List<i64>, p: i64) -> Option<i64>",
            "Percentil entero determinista p (0..=100) de xs.",
            &["xs: List<i64>", "p: i64"],
        )),
        "map_filter_keys_suffix" => Some((
            "fn map_filter_keys_suffix(m: Map<String, String>, suffix: String) -> Map<String, String>",
            "Filtra entradas cuyas claves terminan con suffix.",
            &["m: Map<String, String>", "suffix: String"],
        )),
        "bytes_trim_zero_suffix" => Some((
            "fn bytes_trim_zero_suffix(b: Bytes) -> Bytes",
            "Elimina bytes 0x00 finales de b.",
            &["b: Bytes"],
        )),
        "bytes_adler32" => Some((
            "fn bytes_adler32(b: Bytes) -> i64",
            "Suma de verificación RFC 1950 Adler-32 de b.",
            &["b: Bytes"],
        )),
        "gantt_chart" => Some((
            "gantt_chart(title: String, tasks: List<String>)",
            "Diagrama Gantt horizontal accesible ('Label|start|dur|status', RTL) en view.",
            &["title: String", "tasks: List<String>"],
        )),
        "checklist" => Some((
            "checklist(title: String, items: List<String>, selected: i64, action_prefix: String)",
            "Lista de verificación interactiva accesible (ArrowUp/ArrowDown, RTL) en view.",
            &[
                "title: String",
                "items: List<String>",
                "selected: i64",
                "action_prefix: String",
            ],
        )),
        "bit_replace" => Some((
            "fn bit_replace(x: i64, offset: i64, width: i64, val: i64) -> i64",
            "Inserta los width bits bajos de val en x desde offset (4-vías + Tier-22).",
            &["x: i64", "offset: i64", "width: i64", "val: i64"],
        )),
        "wrapping_pow" => Some((
            "fn wrapping_pow(base: i64, exp: i64) -> i64",
            "Potencia modular 2^64 para exp >= 0 (4-vías + Tier-22).",
            &["base: i64", "exp: i64"],
        )),
        "f64_mul_add" => Some((
            "fn f64_mul_add(a: f64, b: f64, c: f64) -> f64",
            "FMA IEEE-754 a.mul_add(b, c).",
            &["a: f64", "b: f64", "c: f64"],
        )),
        "f64_is_sign_positive" => Some((
            "fn f64_is_sign_positive(x: f64) -> bool",
            "Comprueba si el bit de signo IEEE-754 es positivo.",
            &["x: f64"],
        )),
        "f64_is_sign_negative" => Some((
            "fn f64_is_sign_negative(x: f64) -> bool",
            "Comprueba si el bit de signo IEEE-754 es negativo.",
            &["x: f64"],
        )),
        "str_slugify" => Some((
            "fn str_slugify(s: String) -> String",
            "Convierte s en slug URL ASCII minúscula.",
            &["s: String"],
        )),
        "str_levenshtein" => Some((
            "fn str_levenshtein(a: String, b: String) -> i64",
            "Distancia de edición de Levenshtein UTF-8 entre a y b.",
            &["a: String", "b: String"],
        )),
        "list_rotate_left_i64" => Some((
            "fn list_rotate_left_i64(xs: List<i64>, k: i64) -> List<i64>",
            "Rota circularmente xs a la izquierda k >= 0 posiciones.",
            &["xs: List<i64>", "k: i64"],
        )),
        "list_dot_i64" => Some((
            "fn list_dot_i64(a: List<i64>, b: List<i64>) -> i64",
            "Producto escalar checked de a y b.",
            &["a: List<i64>", "b: List<i64>"],
        )),
        "map_pick_keys_str" => Some((
            "fn map_pick_keys_str(m: Map<String, String>, keys: List<String>) -> Map<String, String>",
            "Proyecta m solo sobre las claves en keys.",
            &["m: Map<String, String>", "keys: List<String>"],
        )),
        "bytes_is_utf8" => Some((
            "fn bytes_is_utf8(b: Bytes) -> bool",
            "Valida si b es UTF-8 estricto.",
            &["b: Bytes"],
        )),
        "bytes_fnv1a_64" => Some((
            "fn bytes_fnv1a_64(b: Bytes) -> i64",
            "Hash estándar FNV-1a de 64 bits de b.",
            &["b: Bytes"],
        )),
        "spark_bar" => Some((
            "spark_bar(title: String, bars: List<String>)",
            "Gráfico vertical compacto de barras accesible ('Etiqueta|pct|tono', RTL) en view.",
            &["title: String", "bars: List<String>"],
        )),
        "step_log" => Some((
            "step_log(title: String, steps: List<String>, selected: i64, action_prefix: String)",
            "Bitácora interactiva de pasos de ejecución (ArrowUp/ArrowDown, RTL) en view.",
            &[
                "title: String",
                "steps: List<String>",
                "selected: i64",
                "action_prefix: String",
            ],
        )),
        _ => None,
    }
}

fn find_fn_missing_return_insert(
    src: &str,
    line_1based: usize,
    col_1based: usize,
    ret_ty: &str,
) -> Option<(&'static str, u32, u32, String)> {
    let default_val = match ret_ty {
        "i64" => "0",
        "f64" => "0.0",
        "bool" => "false",
        "String" => "\"\"",
        "Bytes" => "bytes_new()",
        t if t.starts_with("Option<") => "None",
        t if t.starts_with("List<") => "[]",
        _ => return None,
    };
    let target_line = line_1based.saturating_sub(1);
    let mut line_start = 0usize;
    let mut cur_line = 0usize;
    for (idx, b) in src.bytes().enumerate() {
        if cur_line == target_line {
            line_start = idx;
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            if cur_line == target_line {
                line_start = idx + 1;
                break;
            }
        }
    }
    let col_off = col_1based.saturating_sub(1);
    let mut start_byte = (line_start + col_off).min(src.len());
    while start_byte > 0 && !src.is_char_boundary(start_byte) {
        start_byte -= 1;
    }
    let open_rel = src[start_byte..].find('{')?;
    let open_pos = start_byte + open_rel;
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut close_pos = None;
    let mut in_str = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate().skip(open_pos) {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                close_pos = Some(i);
                break;
            }
        }
    }
    let close_pos = close_pos?;
    let close_line_start = src[..close_pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let before_close = &src[close_line_start..close_pos];
    if before_close.trim().is_empty() {
        let ins_line = src[..close_line_start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count() as u32;
        Some((
            default_val,
            ins_line,
            0,
            format!("{before_close}    return {default_val};\n"),
        ))
    } else {
        let prefix = &src[..close_pos];
        let ins_line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
        let ins_col = src[close_line_start..close_pos].encode_utf16().count() as u32;
        Some((
            default_val,
            ins_line,
            ins_col,
            format!(" return {default_val}; "),
        ))
    }
}

fn find_match_wildcard_insert(
    src: &str,
    line_1based: usize,
    col_1based: usize,
) -> Option<(u32, u32, String)> {
    let target_line = line_1based.saturating_sub(1);
    let mut line_start = 0usize;
    let mut cur_line = 0usize;
    for (idx, b) in src.bytes().enumerate() {
        if cur_line == target_line {
            line_start = idx;
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            if cur_line == target_line {
                line_start = idx + 1;
                break;
            }
        }
    }
    let col_off = col_1based.saturating_sub(1);
    let mut start_byte = (line_start + col_off).min(src.len());
    while start_byte > 0 && !src.is_char_boundary(start_byte) {
        start_byte -= 1;
    }
    let open_rel = src[start_byte..].find('{')?;
    let open_pos = start_byte + open_rel;
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut close_pos = None;
    let mut in_str = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate().skip(open_pos) {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                close_pos = Some(i);
                break;
            }
        }
    }
    let close_pos = close_pos?;
    let close_line_start = src[..close_pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let before_close = &src[close_line_start..close_pos];
    if before_close.trim().is_empty() {
        let ins_line = src[..close_line_start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count() as u32;
        Some((ins_line, 0, format!("{before_close}    _ => {{}}\n")))
    } else {
        let prefix = &src[..close_pos];
        let ins_line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
        let ins_col = src[close_line_start..close_pos].encode_utf16().count() as u32;
        Some((ins_line, ins_col, " _ => {} ".to_string()))
    }
}

fn find_struct_pattern_rest_insert(
    src: &str,
    line_1based: usize,
    col_1based: usize,
) -> Option<(u32, u32, String)> {
    let target_line = line_1based.saturating_sub(1);
    let mut line_start = 0usize;
    let mut cur_line = 0usize;
    for (idx, b) in src.bytes().enumerate() {
        if cur_line == target_line {
            line_start = idx;
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            if cur_line == target_line {
                line_start = idx + 1;
                break;
            }
        }
    }
    let col_off = col_1based.saturating_sub(1);
    let mut start_byte = (line_start + col_off).min(src.len());
    while start_byte > 0 && !src.is_char_boundary(start_byte) {
        start_byte -= 1;
    }
    let open_rel = src[start_byte..].find('{')?;
    let open_pos = start_byte + open_rel;
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut close_pos = None;
    for (i, &b) in bytes.iter().enumerate().skip(open_pos) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                close_pos = Some(i);
                break;
            }
        }
    }
    let close_pos = close_pos?;
    let inner = &src[open_pos + 1..close_pos];
    let trimmed = inner.trim();
    let (insert_byte, text) = if trimmed.is_empty() {
        if inner.is_empty() {
            (close_pos, " .. ".to_string())
        } else {
            (close_pos, ".. ".to_string())
        }
    } else {
        let trimmed_end_rel = inner.trim_end().len();
        let after_last = open_pos + 1 + trimmed_end_rel;
        if trimmed.ends_with(',') {
            (after_last, " ..".to_string())
        } else {
            (after_last, ", ..".to_string())
        }
    };
    let prefix = &src[..insert_byte];
    let ins_line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
    let last_nl = prefix.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let ins_col = src[last_nl..insert_byte].encode_utf16().count() as u32;
    Some((ins_line, ins_col, text))
}

fn find_ident_token_range(
    src: &str,
    line_1based: usize,
    col_1based: usize,
    ident: &str,
) -> Option<(u32, u32, u32)> {
    let line_idx = line_1based.saturating_sub(1);
    let line = src.lines().nth(line_idx)?;
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = line.as_bytes();
    let find_from = |start_byte: usize| -> Option<(u32, u32, u32)> {
        let mut search = start_byte.min(line.len());
        while let Some(rel) = line[search..].find(ident) {
            let pos = search + rel;
            let end = pos + ident.len();
            let before_ok = pos == 0 || !is_id(bytes[pos - 1]);
            let after_ok = end >= bytes.len() || !is_id(bytes[end]);
            if before_ok && after_ok {
                let s_utf16 = line[..pos].encode_utf16().count() as u32;
                let e_utf16 = line[..end].encode_utf16().count() as u32;
                return Some((line_idx as u32, s_utf16, e_utf16));
            }
            search = pos + 1;
        }
        None
    };
    let hint_col = col_1based.saturating_sub(1);
    find_from(hint_col).or_else(|| find_from(0))
}

fn find_immutable_let_insert_pos(
    src: &str,
    var_name: &str,
    err_line_1based: usize,
) -> Option<(u32, u32)> {
    let lines: Vec<&str> = src.lines().collect();
    let max_idx = err_line_1based
        .saturating_sub(1)
        .min(lines.len().saturating_sub(1));
    let needle = format!("let {var_name}");
    for line_idx in (0..=max_idx).rev() {
        let line = lines[line_idx];
        if let Some(pos) = line.find(&needle) {
            let before_ok = pos == 0
                || !line.as_bytes()[pos - 1].is_ascii_alphanumeric()
                    && line.as_bytes()[pos - 1] != b'_';
            let after_idx = pos + needle.len();
            let after_ok = after_idx >= line.len()
                || matches!(line.as_bytes()[after_idx], b' ' | b'\t' | b':' | b'=');
            if before_ok && after_ok {
                let insert_col = line[..pos + 4].encode_utf16().count() as u32;
                return Some((line_idx as u32, insert_col));
            }
        }
    }
    None
}

fn byte_offset_to_line(src: &str, offset: usize) -> usize {
    let clamped = offset.min(src.len());
    src[..clamped].bytes().filter(|&b| b == b'\n').count() + 1
}

fn fn_decl_to_call_hierarchy_item(uri: &str, src: &str, f: &FnDecl) -> Value {
    let range = span_to_lsp_range(f.span);
    let line_idx = f.span.line.saturating_sub(1);
    let selection_range = src
        .lines()
        .nth(line_idx)
        .and_then(|line| {
            find_identifier_ranges(line, &f.name)
                .into_iter()
                .next()
                .map(|(_, sc, ec)| {
                    json!({
                        "start": { "line": line_idx, "character": sc },
                        "end": { "line": line_idx, "character": ec }
                    })
                })
        })
        .unwrap_or_else(|| range.clone());
    let params_str = f
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty.name))
        .collect::<Vec<_>>()
        .join(", ");
    let ret_str = f
        .return_type
        .as_ref()
        .map(|t| format!(" -> {}", t.name))
        .unwrap_or_default();
    json!({
        "name": f.name,
        "kind": 12,
        "detail": format!("fn({params_str}){ret_str}"),
        "uri": uri,
        "range": range,
        "selectionRange": selection_range
    })
}

fn collect_calls_in_stmts(stmts: &[Stmt], out: &mut Vec<(String, Span)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { expr, .. }
            | StmtKind::LetTuple { expr, .. }
            | StmtKind::LetStruct { expr, .. }
            | StmtKind::Assign { expr, .. }
            | StmtKind::FieldAssign { expr, .. }
            | StmtKind::Print(expr)
            | StmtKind::Assert(expr)
            | StmtKind::Expr(expr) => collect_calls_in_expr(expr, out),
            StmtKind::IndexAssign { index, expr, .. } => {
                collect_calls_in_expr(index, out);
                collect_calls_in_expr(expr, out);
            }
            StmtKind::AssertEq { left, right } => {
                collect_calls_in_expr(left, out);
                collect_calls_in_expr(right, out);
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                collect_calls_in_expr(cond, out);
                collect_calls_in_stmts(&then_block.statements, out);
                if let Some(eb) = else_block {
                    collect_calls_in_stmts(&eb.statements, out);
                }
            }
            StmtKind::IfLet {
                expr,
                then_block,
                else_block,
                ..
            } => {
                collect_calls_in_expr(expr, out);
                collect_calls_in_stmts(&then_block.statements, out);
                if let Some(eb) = else_block {
                    collect_calls_in_stmts(&eb.statements, out);
                }
            }
            StmtKind::While { cond, body, .. } => {
                collect_calls_in_expr(cond, out);
                collect_calls_in_stmts(&body.statements, out);
            }
            StmtKind::WhileLet { expr, body, .. } => {
                collect_calls_in_expr(expr, out);
                collect_calls_in_stmts(&body.statements, out);
            }
            StmtKind::For { iter, body, .. }
            | StmtKind::ForTuple { iter, body, .. }
            | StmtKind::ForStruct { iter, body, .. } => {
                collect_calls_in_expr(iter, out);
                collect_calls_in_stmts(&body.statements, out);
            }
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_calls_in_expr(start, out);
                collect_calls_in_expr(end, out);
                collect_calls_in_stmts(&body.statements, out);
            }
            StmtKind::Match { scrutinee, arms } => {
                collect_calls_in_expr(scrutinee, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_calls_in_expr(g, out);
                    }
                    collect_calls_in_stmts(&arm.body.statements, out);
                }
            }
            StmtKind::Scope(b) | StmtKind::Spawn(b) => {
                collect_calls_in_stmts(&b.statements, out);
            }
            StmtKind::Return(Some(e)) => collect_calls_in_expr(e, out),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

fn collect_calls_in_expr(expr: &Expr, out: &mut Vec<(String, Span)>) {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            out.push((callee.clone(), expr.span));
            for a in args {
                collect_calls_in_expr(a, out);
            }
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
        } => {
            collect_calls_in_expr(receiver, out);
            out.push((method.clone(), expr.span));
            for a in args {
                collect_calls_in_expr(a, out);
            }
        }
        ExprKind::Unary { operand, .. }
        | ExprKind::Some(operand)
        | ExprKind::Ok(operand)
        | ExprKind::Err(operand)
        | ExprKind::Len(operand)
        | ExprKind::ToString(operand)
        | ExprKind::DbGet(operand)
        | ExprKind::HttpStatus(operand)
        | ExprKind::Try(operand)
        | ExprKind::FieldAccess {
            target: operand, ..
        }
        | ExprKind::Closure { body: operand, .. } => collect_calls_in_expr(operand, out),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Index {
            target: left,
            index: right,
        }
        | ExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_calls_in_expr(left, out);
            collect_calls_in_expr(right, out);
        }
        ExprKind::ListLit(xs) | ExprKind::TupleLit(xs) => {
            for x in xs {
                collect_calls_in_expr(x, out);
            }
        }
        ExprKind::MapLit(pairs) => {
            for (k, v) in pairs {
                collect_calls_in_expr(k, out);
                collect_calls_in_expr(v, out);
            }
        }
        ExprKind::StructInit { fields, .. } => {
            for (_, v) in fields {
                collect_calls_in_expr(v, out);
            }
        }
        ExprKind::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                collect_calls_in_expr(p, out);
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_calls_in_expr(cond, out);
            collect_calls_in_expr(then_expr, out);
            collect_calls_in_expr(else_expr, out);
        }
        ExprKind::MatchExpr { scrutinee, arms } => {
            collect_calls_in_expr(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_calls_in_expr(g, out);
                }
                collect_calls_in_expr(&arm.body, out);
            }
        }
        ExprKind::IntLit(_)
        | ExprKind::FloatLit(_)
        | ExprKind::BoolLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::Ident(_)
        | ExprKind::NoneLit
        | ExprKind::InoutArg(_) => {}
    }
}

fn collect_call_sites_in_stmts(stmts: &[Stmt], out: &mut Vec<(String, Vec<Expr>)>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let { expr, .. }
            | StmtKind::LetTuple { expr, .. }
            | StmtKind::LetStruct { expr, .. }
            | StmtKind::Assign { expr, .. }
            | StmtKind::FieldAssign { expr, .. }
            | StmtKind::Print(expr)
            | StmtKind::Assert(expr)
            | StmtKind::Expr(expr) => collect_call_sites_in_expr(expr, out),
            StmtKind::IndexAssign { index, expr, .. } => {
                collect_call_sites_in_expr(index, out);
                collect_call_sites_in_expr(expr, out);
            }
            StmtKind::AssertEq { left, right } => {
                collect_call_sites_in_expr(left, out);
                collect_call_sites_in_expr(right, out);
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                collect_call_sites_in_expr(cond, out);
                collect_call_sites_in_stmts(&then_block.statements, out);
                if let Some(eb) = else_block {
                    collect_call_sites_in_stmts(&eb.statements, out);
                }
            }
            StmtKind::IfLet {
                expr,
                then_block,
                else_block,
                ..
            } => {
                collect_call_sites_in_expr(expr, out);
                collect_call_sites_in_stmts(&then_block.statements, out);
                if let Some(eb) = else_block {
                    collect_call_sites_in_stmts(&eb.statements, out);
                }
            }
            StmtKind::While { cond, body, .. } => {
                collect_call_sites_in_expr(cond, out);
                collect_call_sites_in_stmts(&body.statements, out);
            }
            StmtKind::WhileLet { expr, body, .. } => {
                collect_call_sites_in_expr(expr, out);
                collect_call_sites_in_stmts(&body.statements, out);
            }
            StmtKind::For { iter, body, .. }
            | StmtKind::ForTuple { iter, body, .. }
            | StmtKind::ForStruct { iter, body, .. } => {
                collect_call_sites_in_expr(iter, out);
                collect_call_sites_in_stmts(&body.statements, out);
            }
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_call_sites_in_expr(start, out);
                collect_call_sites_in_expr(end, out);
                collect_call_sites_in_stmts(&body.statements, out);
            }
            StmtKind::Match { scrutinee, arms } => {
                collect_call_sites_in_expr(scrutinee, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_call_sites_in_expr(g, out);
                    }
                    collect_call_sites_in_stmts(&arm.body.statements, out);
                }
            }
            StmtKind::Scope(b) | StmtKind::Spawn(b) => {
                collect_call_sites_in_stmts(&b.statements, out);
            }
            StmtKind::Return(Some(e)) => collect_call_sites_in_expr(e, out),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

fn collect_call_sites_in_expr(expr: &Expr, out: &mut Vec<(String, Vec<Expr>)>) {
    match &expr.kind {
        ExprKind::Call { callee, args } => {
            if !args.is_empty() {
                out.push((callee.clone(), args.clone()));
            }
            for a in args {
                collect_call_sites_in_expr(a, out);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            collect_call_sites_in_expr(receiver, out);
            for a in args {
                collect_call_sites_in_expr(a, out);
            }
        }
        ExprKind::Unary { operand, .. }
        | ExprKind::Some(operand)
        | ExprKind::Ok(operand)
        | ExprKind::Err(operand)
        | ExprKind::Len(operand)
        | ExprKind::ToString(operand)
        | ExprKind::DbGet(operand)
        | ExprKind::HttpStatus(operand)
        | ExprKind::Try(operand)
        | ExprKind::FieldAccess {
            target: operand, ..
        }
        | ExprKind::Closure { body: operand, .. } => collect_call_sites_in_expr(operand, out),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Index {
            target: left,
            index: right,
        }
        | ExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_call_sites_in_expr(left, out);
            collect_call_sites_in_expr(right, out);
        }
        ExprKind::ListLit(xs) | ExprKind::TupleLit(xs) => {
            for x in xs {
                collect_call_sites_in_expr(x, out);
            }
        }
        ExprKind::MapLit(pairs) => {
            for (k, v) in pairs {
                collect_call_sites_in_expr(k, out);
                collect_call_sites_in_expr(v, out);
            }
        }
        ExprKind::StructInit { fields, .. } => {
            for (_, v) in fields {
                collect_call_sites_in_expr(v, out);
            }
        }
        ExprKind::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                collect_call_sites_in_expr(p, out);
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_call_sites_in_expr(cond, out);
            collect_call_sites_in_expr(then_expr, out);
            collect_call_sites_in_expr(else_expr, out);
        }
        ExprKind::MatchExpr { scrutinee, arms } => {
            collect_call_sites_in_expr(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_call_sites_in_expr(g, out);
                }
                collect_call_sites_in_expr(&arm.body, out);
            }
        }
        ExprKind::IntLit(_)
        | ExprKind::FloatLit(_)
        | ExprKind::BoolLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::Ident(_)
        | ExprKind::NoneLit
        | ExprKind::InoutArg(_) => {}
    }
}

fn collect_call_sites_in_view_items(items: &[ViewItem], out: &mut Vec<(String, Vec<Expr>)>) {
    for item in items {
        match &item.kind {
            ViewItemKind::Heading(e)
            | ViewItemKind::Text(e)
            | ViewItemKind::Badge(e)
            | ViewItemKind::CodeBlock(e) => collect_call_sites_in_expr(e, out),
            ViewItemKind::Button { label, action_id } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(action_id, out);
            }
            ViewItemKind::Input {
                label,
                placeholder,
                input_id,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(placeholder, out);
                collect_call_sites_in_expr(input_id, out);
            }
            ViewItemKind::Row(sub) => collect_call_sites_in_view_items(sub, out),
            ViewItemKind::Card { title, items } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_view_items(items, out);
            }
            ViewItemKind::If {
                cond,
                then_items,
                else_items,
            } => {
                collect_call_sites_in_expr(cond, out);
                collect_call_sites_in_view_items(then_items, out);
                collect_call_sites_in_view_items(else_items, out);
            }
            ViewItemKind::For { iter, items, .. } => {
                collect_call_sites_in_expr(iter, out);
                collect_call_sites_in_view_items(items, out);
            }
            ViewItemKind::Progress { label, percent } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(percent, out);
            }
            ViewItemKind::CheckBox {
                label,
                checked,
                action_id,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(checked, out);
                collect_call_sites_in_expr(action_id, out);
            }
            ViewItemKind::Slider {
                label,
                value,
                min,
                max,
                action_id,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(value, out);
                collect_call_sites_in_expr(min, out);
                collect_call_sites_in_expr(max, out);
                collect_call_sites_in_expr(action_id, out);
            }
            ViewItemKind::Tabs {
                labels,
                active,
                action_prefix,
            } => {
                collect_call_sites_in_expr(labels, out);
                collect_call_sites_in_expr(active, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::VirtualList {
                label,
                items,
                viewport_height,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(items, out);
                collect_call_sites_in_expr(viewport_height, out);
            }
            ViewItemKind::Select {
                label,
                options,
                selected,
                action_prefix,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(options, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::Banner { kind, text } => {
                collect_call_sites_in_expr(kind, out);
                collect_call_sites_in_expr(text, out);
            }
            ViewItemKind::Stat {
                label,
                value,
                delta,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(value, out);
                collect_call_sites_in_expr(delta, out);
            }
            ViewItemKind::Toggle {
                label,
                on,
                action_id,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(on, out);
                collect_call_sites_in_expr(action_id, out);
            }
            ViewItemKind::Table { headers, rows } => {
                collect_call_sites_in_expr(headers, out);
                collect_call_sites_in_expr(rows, out);
            }
            ViewItemKind::Chip {
                label,
                selected,
                action_id,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_id, out);
            }
            ViewItemKind::Modal {
                title,
                visible,
                close_action_id,
                items,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(visible, out);
                collect_call_sites_in_expr(close_action_id, out);
                collect_call_sites_in_view_items(items, out);
            }
            ViewItemKind::Accordion {
                title,
                expanded,
                toggle_action_id,
                items,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(expanded, out);
                collect_call_sites_in_expr(toggle_action_id, out);
                collect_call_sites_in_view_items(items, out);
            }
            ViewItemKind::Toast {
                kind,
                text,
                visible,
                dismiss_action_id,
            } => {
                collect_call_sites_in_expr(kind, out);
                collect_call_sites_in_expr(text, out);
                collect_call_sites_in_expr(visible, out);
                collect_call_sites_in_expr(dismiss_action_id, out);
            }
            ViewItemKind::Breadcrumb {
                items,
                action_prefix,
            } => {
                collect_call_sites_in_expr(items, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::Pagination {
                page,
                total_pages,
                action_prefix,
            } => {
                collect_call_sites_in_expr(page, out);
                collect_call_sites_in_expr(total_pages, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::Stepper {
                steps,
                active_step,
                action_prefix,
            } => {
                collect_call_sites_in_expr(steps, out);
                collect_call_sites_in_expr(active_step, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::TreeView {
                label,
                nodes,
                selected,
                action_prefix,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(nodes, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::Gauge {
                label,
                value,
                max,
                unit,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(value, out);
                collect_call_sites_in_expr(max, out);
                collect_call_sites_in_expr(unit, out);
            }
            ViewItemKind::Sparkline {
                label,
                samples,
                unit,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(samples, out);
                collect_call_sites_in_expr(unit, out);
            }
            ViewItemKind::TagGroup {
                label,
                tags,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(tags, out);
                collect_call_sites_in_expr(active_idx, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::StatusDot { label, level } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(level, out);
            }
            ViewItemKind::KeyValueList { title, pairs } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(pairs, out);
            }
            ViewItemKind::ProgressRing { label, percent } => {
                collect_call_sites_in_expr(label, out);
                collect_call_sites_in_expr(percent, out);
            }
            ViewItemKind::Timeline { title, events } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(events, out);
            }
            ViewItemKind::BarChart {
                title,
                entries,
                unit,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(entries, out);
                collect_call_sites_in_expr(unit, out);
            }
            ViewItemKind::Callout { kind, title, body } => {
                collect_call_sites_in_expr(kind, out);
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(body, out);
            }
            ViewItemKind::MetricGrid { title, items } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(items, out);
            }
            ViewItemKind::LogStream { title, lines } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(lines, out);
            }
            ViewItemKind::Heatmap { title, rows } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(rows, out);
            }
            ViewItemKind::DiffView { title, lines } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(lines, out);
            }
            ViewItemKind::Flamegraph { title, frames } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(frames, out);
            }
            ViewItemKind::CommandPalette {
                title,
                items,
                selected,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(items, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::KanbanBoard { title, columns } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(columns, out);
            }
            ViewItemKind::AlertFeed {
                title,
                alerts,
                selected,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(alerts, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::GanttChart { title, tasks } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(tasks, out);
            }
            ViewItemKind::Checklist {
                title,
                items,
                selected,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(items, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::SparkBar { title, bars } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(bars, out);
            }
            ViewItemKind::StepLog {
                title,
                steps,
                selected,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(steps, out);
                collect_call_sites_in_expr(selected, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::HexDump { title, rows } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(rows, out);
            }
            ViewItemKind::FilterBar {
                title,
                filters,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(filters, out);
                collect_call_sites_in_expr(active_idx, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::SplitPane {
                ratio_pct,
                left,
                right,
            } => {
                collect_call_sites_in_expr(ratio_pct, out);
                collect_call_sites_in_view_items(left, out);
                collect_call_sites_in_view_items(right, out);
            }
            ViewItemKind::Divider => {}
        }
    }
}

fn find_type_decl_span_in_program(ast: &Program, name: &str) -> Option<Span> {
    for ta in &ast.type_aliases {
        if ta.name == name {
            return Some(ta.span);
        }
    }
    for st in &ast.structs {
        if st.name == name {
            return Some(st.span);
        }
    }
    for en in &ast.enums {
        if en.name == name {
            return Some(en.span);
        }
    }
    None
}

fn collect_nex_files_bounded(dir: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            let skip = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| matches!(n, "target" | ".git" | "node_modules" | "dist"));
            if !skip {
                collect_nex_files_bounded(&path, out, limit);
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("nex") {
            out.push(path);
        }
    }
}

/// Builds a nested LSP `SelectionRange` chain expanding from identifier -> trimmed line ->
/// enclosing `{ ... }` blocks (innermost to outermost) -> full document.
fn build_selection_range_json(src: &str, line: usize, col: usize) -> Value {
    let lines: Vec<&str> = src.lines().collect();
    if lines.is_empty() {
        return json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 0 }
            }
        });
    }

    let mut ranges: Vec<((usize, usize), (usize, usize))> = Vec::new();
    let clamped_line = line.min(lines.len() - 1);
    let raw_line = lines[clamped_line];
    let bytes = raw_line.as_bytes();
    let clamped_col = col.min(bytes.len());

    // 1. Word/identifier token under cursor
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut w_start = clamped_col;
    if w_start == bytes.len() && w_start > 0 && is_word(bytes[w_start - 1]) {
        w_start -= 1;
    }
    if w_start < bytes.len() && is_word(bytes[w_start]) {
        let mut s = w_start;
        while s > 0 && is_word(bytes[s - 1]) {
            s -= 1;
        }
        let mut e = w_start + 1;
        while e < bytes.len() && is_word(bytes[e]) {
            e += 1;
        }
        ranges.push(((clamped_line, s), (clamped_line, e)));
    }

    // 2. Trimmed current line
    let lead = raw_line.len() - raw_line.trim_start().len();
    let trail_end = raw_line.trim_end().len();
    if trail_end > lead {
        ranges.push(((clamped_line, lead), (clamped_line, trail_end)));
    }

    // 3. Enclosing `{ ... }` blocks from innermost to outermost (ignoring strings & comments)
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut enclosing: Vec<((usize, usize), (usize, usize))> = Vec::new();
    let pos = (clamped_line, clamped_col);
    for (li, ltext) in lines.iter().enumerate() {
        let lb = ltext.as_bytes();
        let mut i = 0usize;
        while i < lb.len() {
            if lb[i] == b'/' && i + 1 < lb.len() && lb[i + 1] == b'/' {
                break;
            }
            if lb[i] == b'"' {
                i += 1;
                while i < lb.len() {
                    if lb[i] == b'\\' && i + 1 < lb.len() {
                        i += 2;
                        continue;
                    }
                    if lb[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            if lb[i] == b'{' {
                stack.push((li, i));
            } else if lb[i] == b'}' {
                if let Some(open) = stack.pop() {
                    let close = (li, i + 1);
                    if open <= pos && pos <= close {
                        enclosing.push((open, close));
                    }
                }
            }
            i += 1;
        }
    }
    // `enclosing` is already innermost-first because inner `}` closes before outer `}`!
    for r in enclosing {
        ranges.push(r);
    }

    // 4. Full document range
    let last_line = lines.len() - 1;
    ranges.push(((0, 0), (last_line, lines[last_line].len())));

    // Strictly dedup/monotonic filter (keep only strictly larger enclosing ranges)
    let mut chain: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for r in ranges {
        if let Some(&prev) = chain.last() {
            if r == prev {
                continue;
            }
            if r.0 <= prev.0 && r.1 >= prev.1 {
                chain.push(r);
            }
        } else {
            chain.push(r);
        }
    }

    // Build nested SelectionRange from outermost down to innermost
    let mut node: Option<Value> = None;
    for ((sl, sc), (el, ec)) in chain.into_iter().rev() {
        let range = json!({
            "start": { "line": sl, "character": sc },
            "end": { "line": el, "character": ec }
        });
        node = Some(match node {
            Some(parent) => json!({ "range": range, "parent": parent }),
            None => json!({ "range": range }),
        });
    }
    node.unwrap_or_else(|| {
        json!({
            "range": {
                "start": { "line": clamped_line, "character": clamped_col },
                "end": { "line": clamped_line, "character": clamped_col }
            }
        })
    })
}

/// Extracts LSP folding ranges for brace blocks (`region`), multi-line `import` runs (`imports`),
/// and multi-line `//` comment blocks (`comment`), ignoring braces inside strings and comments.
fn extract_folding_ranges(src: &str) -> Vec<(u32, u32, &'static str)> {
    let mut ranges: Vec<(u32, u32, &'static str)> = Vec::new();
    let mut brace_stack: Vec<u32> = Vec::new();
    let mut import_run: Option<(u32, u32)> = None;
    let mut comment_run: Option<(u32, u32)> = None;

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line = line_idx as u32;
        let trimmed = raw_line.trim();

        // Consecutive `import ...;` lines
        if trimmed.starts_with("import ") {
            match import_run {
                Some((_, ref mut end)) => *end = line,
                None => import_run = Some((line, line)),
            }
        } else if let Some((st, en)) = import_run.take() {
            if en > st {
                ranges.push((st, en, "imports"));
            }
        }

        // Consecutive `//` comment-only lines
        if trimmed.starts_with("//") {
            match comment_run {
                Some((_, ref mut end)) => *end = line,
                None => comment_run = Some((line, line)),
            }
        } else if let Some((st, en)) = comment_run.take() {
            if en > st {
                ranges.push((st, en, "comment"));
            }
        }

        // Brace matching ignoring comments and string literals
        let bytes = raw_line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                break;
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
            if bytes[i] == b'{' {
                brace_stack.push(line);
            } else if bytes[i] == b'}' {
                if let Some(open_line) = brace_stack.pop() {
                    if line > open_line {
                        ranges.push((open_line, line, "region"));
                    }
                }
            }
            i += 1;
        }
    }
    if let Some((st, en)) = import_run {
        if en > st {
            ranges.push((st, en, "imports"));
        }
    }
    if let Some((st, en)) = comment_run {
        if en > st {
            ranges.push((st, en, "comment"));
        }
    }
    ranges.sort_by_key(|&(st, en, _)| (st, en));
    ranges
}

/// Encodes LSP 3.17 delta-compressed semantic tokens `[deltaLine, deltaStart, length, tokenType, tokenModifiers]`.
fn encode_semantic_tokens(
    src: &str,
    alias_names: &HashSet<String>,
    const_names: &HashSet<String>,
    struct_names: &HashSet<String>,
    enum_names: &HashSet<String>,
    fn_names: &HashSet<String>,
    param_names: &HashSet<String>,
) -> Vec<u32> {
    const TOK_KEYWORD: u32 = 0;
    const TOK_TYPE: u32 = 1;
    const TOK_FUNCTION: u32 = 2;
    const TOK_VARIABLE: u32 = 3;
    const TOK_NUMBER: u32 = 4;
    const TOK_STRING: u32 = 5;
    const TOK_COMMENT: u32 = 6;
    const TOK_OPERATOR: u32 = 7;
    const TOK_PARAMETER: u32 = 8;
    const TOK_STRUCT: u32 = 9;
    const TOK_ENUM: u32 = 10;

    const MOD_DECLARATION: u32 = 1 << 0;
    const MOD_READONLY: u32 = 1 << 1;

    let mut data: Vec<u32> = Vec::new();
    let mut prev_line: u32 = 0;
    let mut prev_col: u32 = 0;

    let mut push_tok = |line: u32, col_u16: u32, len_u16: u32, ty: u32, mods: u32| {
        if len_u16 == 0 {
            return;
        }
        let delta_line = line - prev_line;
        let delta_start = if delta_line == 0 {
            col_u16.saturating_sub(prev_col)
        } else {
            col_u16
        };
        data.push(delta_line);
        data.push(delta_start);
        data.push(len_u16);
        data.push(ty);
        data.push(mods);
        prev_line = line;
        prev_col = col_u16;
    };

    for (line_idx, raw_line) in src.lines().enumerate() {
        let line = line_idx as u32;
        let bytes = raw_line.as_bytes();
        let mut i = 0usize;
        let mut prev_kw: Option<&str> = None;

        while i < bytes.len() {
            let b = bytes[i];
            if b.is_ascii_whitespace() {
                i += 1;
                continue;
            }
            let col_u16 = raw_line[..i].encode_utf16().count() as u32;

            // 1. Line comment `// ...`
            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                let len_u16 = raw_line[i..].encode_utf16().count() as u32;
                push_tok(line, col_u16, len_u16, TOK_COMMENT, 0);
                break;
            }

            // 2. String literal `"..."`
            if b == b'"' {
                let start = i;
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
                let len_u16 = raw_line[start..i].encode_utf16().count() as u32;
                push_tok(line, col_u16, len_u16, TOK_STRING, 0);
                prev_kw = None;
                continue;
            }

            // 3. Number literal (int / radix 0x/0b/0o / float with `_` separators)
            if b.is_ascii_digit() {
                let start = i;
                if b == b'0'
                    && i + 1 < bytes.len()
                    && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
                {
                    let prefix = bytes[i + 1];
                    i += 2;
                    while i < bytes.len()
                        && match prefix {
                            b'x' | b'X' => bytes[i].is_ascii_hexdigit() || bytes[i] == b'_',
                            b'b' | b'B' => matches!(bytes[i], b'0' | b'1' | b'_'),
                            _ => matches!(bytes[i], b'0'..=b'7' | b'_'),
                        }
                    {
                        i += 1;
                    }
                } else {
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                    }
                    if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                        i += 1;
                        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                            i += 1;
                        }
                    }
                }
                let len_u16 = (i - start) as u32;
                push_tok(line, col_u16, len_u16, TOK_NUMBER, 0);
                prev_kw = None;
                continue;
            }

            // 4. Multi-char operators (`..=`, `<<=`, `>>=`, `..`, `->`, `=>`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `==`, `!=`, `<=`, `>=`, `&&`, `||`)
            if i + 2 < bytes.len() && matches!(&bytes[i..i + 3], b"..=" | b"<<=" | b">>=") {
                push_tok(line, col_u16, 3, TOK_OPERATOR, 0);
                i += 3;
                prev_kw = None;
                continue;
            }
            if i + 1 < bytes.len()
                && matches!(
                    &bytes[i..i + 2],
                    b".."
                        | b"->"
                        | b"=>"
                        | b"+="
                        | b"-="
                        | b"*="
                        | b"/="
                        | b"%="
                        | b"&="
                        | b"|="
                        | b"^="
                        | b"=="
                        | b"!="
                        | b"<="
                        | b">="
                        | b"&&"
                        | b"||"
                )
            {
                push_tok(line, col_u16, 2, TOK_OPERATOR, 0);
                i += 2;
                prev_kw = None;
                continue;
            }

            // 5. Identifiers / Keywords / Types / Functions
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &raw_line[start..i];
                let len_u16 = (i - start) as u32;
                let mut look = i;
                while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                let followed_by_paren = look < bytes.len() && bytes[look] == b'(';

                if is_reserved_keyword(word)
                    || matches!(
                        word,
                        "theme"
                            | "requires"
                            | "ensures"
                            | "invariant"
                            | "decreases"
                            | "result"
                            | "trait"
                            | "impl"
                            | "self"
                    )
                {
                    push_tok(line, col_u16, len_u16, TOK_KEYWORD, 0);
                    prev_kw = Some(word);
                } else if matches!(
                    word,
                    "i64"
                        | "Int"
                        | "f64"
                        | "Float"
                        | "bool"
                        | "Bool"
                        | "String"
                        | "Bytes"
                        | "Unit"
                        | "Option"
                        | "Result"
                        | "List"
                        | "Map"
                        | "Channel"
                        | "CancelToken"
                ) {
                    push_tok(line, col_u16, len_u16, TOK_TYPE, 0);
                    prev_kw = None;
                } else if prev_kw == Some("type") || alias_names.contains(word) {
                    let mods = if prev_kw == Some("type") {
                        MOD_DECLARATION
                    } else {
                        0
                    };
                    push_tok(line, col_u16, len_u16, TOK_TYPE, mods);
                    prev_kw = None;
                } else if struct_names.contains(word) {
                    let mods = if matches!(prev_kw, Some("struct" | "app")) {
                        MOD_DECLARATION
                    } else {
                        0
                    };
                    push_tok(line, col_u16, len_u16, TOK_STRUCT, mods);
                    prev_kw = None;
                } else if enum_names.contains(word) {
                    let mods = if prev_kw == Some("enum") {
                        MOD_DECLARATION
                    } else {
                        0
                    };
                    push_tok(line, col_u16, len_u16, TOK_ENUM, mods);
                    prev_kw = None;
                } else if prev_kw == Some("fn") || fn_names.contains(word) || followed_by_paren {
                    let mods = if prev_kw == Some("fn") {
                        MOD_DECLARATION
                    } else {
                        0
                    };
                    push_tok(line, col_u16, len_u16, TOK_FUNCTION, mods);
                    prev_kw = None;
                } else if param_names.contains(word) {
                    push_tok(line, col_u16, len_u16, TOK_PARAMETER, 0);
                    prev_kw = None;
                } else if prev_kw == Some("const") || const_names.contains(word) {
                    let mods = MOD_READONLY
                        | if prev_kw == Some("const") {
                            MOD_DECLARATION
                        } else {
                            0
                        };
                    push_tok(line, col_u16, len_u16, TOK_VARIABLE, mods);
                    prev_kw = None;
                } else {
                    let mods = if matches!(prev_kw, Some("let" | "mut" | "state")) {
                        MOD_DECLARATION
                    } else {
                        0
                    };
                    push_tok(line, col_u16, len_u16, TOK_VARIABLE, mods);
                    prev_kw = None;
                }
                continue;
            }

            // Skip single punctuation / UTF-8 non-ASCII char cleanly
            let ch_len = raw_line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
            prev_kw = None;
        }
    }

    data
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn discover_workspace_pkg_roots(entry_path: &Path) -> BTreeMap<String, PathBuf> {
    let mut roots = BTreeMap::new();
    let start = entry_path.parent().unwrap_or_else(|| Path::new("."));
    let start = fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    let mut cur = Some(start.as_path());
    for _ in 0..6 {
        let Some(dir) = cur else { break };
        let toml = dir.join("nexary.toml");
        if toml.is_file() {
            if let Ok(raw) = fs::read_to_string(&toml) {
                if let Some(members) = parse_workspace_members_toml(&raw) {
                    for m in members {
                        let rel = Path::new(&m);
                        if rel.is_absolute()
                            || rel.components().any(|c| {
                                matches!(
                                    c,
                                    Component::ParentDir
                                        | Component::RootDir
                                        | Component::Prefix(_)
                                )
                            })
                        {
                            continue;
                        }
                        let mroot = dir.join(rel);
                        let mtoml = mroot.join("nexary.toml");
                        if let Ok(mraw) = fs::read_to_string(&mtoml) {
                            if let Some(name) = parse_package_name_toml(&mraw) {
                                roots.insert(name, mroot);
                            }
                        }
                    }
                    break;
                }
            }
        }
        cur = dir.parent();
    }
    roots
}

fn parse_workspace_members_toml(raw: &str) -> Option<Vec<String>> {
    let mut in_ws = false;
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_ws = trimmed == "[workspace]";
            continue;
        }
        if in_ws {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "members" {
                    let inner = v.trim().strip_prefix('[')?.strip_suffix(']')?;
                    let mut out = Vec::new();
                    for part in inner.split(',') {
                        let t = part.trim();
                        if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
                            out.push(t[1..t.len() - 1].to_string());
                        }
                    }
                    return Some(out);
                }
            }
        }
    }
    None
}

fn parse_package_name_toml(raw: &str) -> Option<String> {
    let mut in_pkg = false;
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_pkg = trimmed == "[package]";
            continue;
        }
        if in_pkg {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "name" {
                    let t = v.trim();
                    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
                        return Some(t[1..t.len() - 1].to_string());
                    }
                }
            }
        }
    }
    None
}

fn merge_workspace_programs(entry: Program, imported: Vec<(PathBuf, Program)>) -> Program {
    let mut merged = Program {
        imports: Vec::new(),
        capabilities: Vec::new(),
        type_aliases: Vec::new(),
        consts: Vec::new(),
        structs: Vec::new(),
        enums: Vec::new(),
        traits: Vec::new(),
        impls: Vec::new(),
        functions: Vec::new(),
        views: Vec::new(),
        apps: Vec::new(),
        tests: Vec::new(),
        statements: Vec::new(),
    };
    for (_, p) in imported {
        merged.capabilities.extend(p.capabilities);
        merged.type_aliases.extend(p.type_aliases);
        merged.consts.extend(p.consts);
        merged.structs.extend(p.structs);
        merged.enums.extend(p.enums);
        merged.traits.extend(p.traits);
        merged.impls.extend(p.impls);
        merged.functions.extend(p.functions);
        merged.views.extend(p.views);
        merged.apps.extend(p.apps);
    }
    merged.capabilities.extend(entry.capabilities);
    merged.type_aliases.extend(entry.type_aliases);
    merged.consts.extend(entry.consts);
    merged.structs.extend(entry.structs);
    merged.enums.extend(entry.enums);
    merged.traits.extend(entry.traits);
    merged.impls.extend(entry.impls);
    merged.functions.extend(entry.functions);
    merged.views.extend(entry.views);
    merged.apps.extend(entry.apps);
    merged.tests.extend(entry.tests);
    merged.statements.extend(entry.statements);
    merged
}

fn find_decl_span_in_program(prog: &Program, word: &str) -> Option<Span> {
    for ta in &prog.type_aliases {
        if ta.name == word {
            return Some(ta.span);
        }
    }
    for c in &prog.consts {
        if c.name == word {
            return Some(c.span);
        }
    }
    for st in &prog.structs {
        if st.name == word {
            return Some(st.span);
        }
    }
    for en in &prog.enums {
        if en.name == word {
            return Some(en.span);
        }
    }
    for tr in &prog.traits {
        if tr.name == word {
            return Some(tr.span);
        }
    }
    for app in &prog.apps {
        if app.name == word {
            return Some(app.span);
        }
    }
    for v in &prog.views {
        if v.name == word {
            return Some(v.span);
        }
    }
    for f in &prog.functions {
        if f.name == word {
            return Some(f.span);
        }
    }
    None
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
        assert_eq!(
            init[0]["result"]["capabilities"]["renameProvider"]["prepareProvider"],
            true
        );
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

    #[test]
    fn lsp_cross_file_workspace_at_pkg_diagnostics_hover_definition_and_inlay_hints() {
        let tmp = std::env::temp_dir().join(format!("nexary_lsp_ws_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pkg_a = tmp.join("pkg_a");
        let pkg_b = tmp.join("pkg_b");
        fs::create_dir_all(pkg_a.join("src")).expect("mkdir a");
        fs::create_dir_all(pkg_b.join("src")).expect("mkdir b");

        fs::write(
            tmp.join("nexary.toml"),
            "[workspace]\nmembers = [\"pkg_a\", \"pkg_b\"]\n",
        )
        .expect("ws toml");
        fs::write(
            pkg_a.join("nexary.toml"),
            "[package]\nname = \"pkg_a\"\nversion = \"0.1.0\"\nentry = \"src/lib.nex\"\n",
        )
        .expect("a toml");
        fs::write(
            pkg_b.join("nexary.toml"),
            "[package]\nname = \"pkg_b\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\n\n[dependencies]\npkg_a = \"^0.1.0\"\n",
        )
        .expect("b toml");

        let lib_path = pkg_a.join("src/lib.nex");
        let main_path = pkg_b.join("src/main.nex");
        fs::write(
            &lib_path,
            "// Shared math lib\nfn scale_score(x: i64) -> i64 {\n    return x * 10;\n}\n",
        )
        .expect("write lib");
        let main_src =
            "import \"@pkg_a/src/lib.nex\";\nlet result = scale_score(4);\nprint(result);\n";
        fs::write(&main_path, main_src).expect("write main");

        let main_uri = path_to_uri(&main_path);
        let mut server = LspServer::new();

        // 1. didOpen resolves `@pkg_a/src/lib.nex` cleanly -> 0 diagnostics!
        let open = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":main_uri,"languageId":"nexary","version":1,"text":main_src}}
        }));
        assert_eq!(
            open[0]["params"]["diagnostics"].as_array().map(|a| a.len()),
            Some(0),
            "cross-package @pkg_a import should produce 0 diagnostics: {:?}",
            open[0]
        );

        // 2. hover on `scale_score` (line 1, col 15) shows signature from @pkg_a
        let hover = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15}}
        }));
        assert!(hover[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("fn scale_score(...) -> i64"));

        // 3. definition on `scale_score` jumps directly to pkg_a/src/lib.nex line 1!
        let def = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/definition",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15}}
        }));
        let def_uri = def[0]["result"]["uri"].as_str().unwrap_or("");
        assert!(
            def_uri.ends_with("pkg_a/src/lib.nex"),
            "expected definition URI pointing to pkg_a/src/lib.nex, got {def_uri}"
        );
        assert_eq!(def[0]["result"]["range"]["start"]["line"], 1);

        // 4. inlayHint resolves `let result = scale_score(4);` -> `: i64` across packages!
        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/inlayHint",
            "params":{"textDocument":{"uri":main_uri},"range":{"start":{"line":0,"character":0},"end":{"line":5,"character":0}}}
        }));
        let hint_arr = hints[0]["result"].as_array().expect("inlay hints");
        assert!(hint_arr.iter().any(|h| h["label"] == ": i64"));

        // 5. Cross-file references on `scale_score` finds BOTH pkg_b/src/main.nex and pkg_a/src/lib.nex!
        let refs = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/references",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15},"context":{"includeDeclaration":true}}
        }));
        let ref_arr = refs[0]["result"].as_array().expect("cross-file refs");
        assert_eq!(ref_arr.len(), 2, "expected 2 cross-file refs: {ref_arr:?}");
        assert!(ref_arr.iter().any(|r| r["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("pkg_a/src/lib.nex")));
        assert!(ref_arr.iter().any(|r| r["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("pkg_b/src/main.nex")));

        // includeDeclaration: false omits the declaration in pkg_a/src/lib.nex
        let refs_no_decl = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/references",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15},"context":{"includeDeclaration":false}}
        }));
        let no_decl_arr = refs_no_decl[0]["result"].as_array().expect("refs no decl");
        assert_eq!(no_decl_arr.len(), 1);
        assert!(no_decl_arr[0]["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("pkg_b/src/main.nex"));

        // 6. Cross-file rename `scale_score` -> `boost_score` produces multi-file WorkspaceEdit!
        let lib_uri = path_to_uri(&lib_path);
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":lib_uri,"languageId":"nexary","version":1,"text":"// Shared math lib\nfn scale_score(x: i64) -> i64 {\n    return x * 10;\n}\n"}}
        }));
        let ren = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":lib_uri},"position":{"line":1,"character":5},"newName":"boost_score"}
        }));
        let changes = ren[0]["result"]["changes"]
            .as_object()
            .expect("multi-file workspace edit changes");
        assert_eq!(
            changes.len(),
            2,
            "expected edits across both pkg_a and pkg_b: {changes:?}"
        );
        assert!(changes.keys().any(|k| k.ends_with("pkg_a/src/lib.nex")));
        assert!(changes.keys().any(|k| k.ends_with("pkg_b/src/main.nex")));

        // Local variable rename (`result` in main.nex) stays strictly scoped to main.nex!
        let local_ren = server.handle_message(&json!({
            "jsonrpc":"2.0","id":8,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":5},"newName":"computed_val"}
        }));
        let local_changes = local_ren[0]["result"]["changes"]
            .as_object()
            .expect("local rename changes");
        assert_eq!(local_changes.len(), 1);
        assert!(local_changes.contains_key(&main_uri));

        // 5. Cross-file references on `scale_score` finds BOTH pkg_b/src/main.nex and pkg_a/src/lib.nex!
        let refs = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/references",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15},"context":{"includeDeclaration":true}}
        }));
        let ref_arr = refs[0]["result"].as_array().expect("cross-file refs");
        assert_eq!(ref_arr.len(), 2, "expected 2 cross-file refs: {ref_arr:?}");
        assert!(ref_arr.iter().any(|r| r["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("pkg_a/src/lib.nex")));
        assert!(ref_arr.iter().any(|r| r["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("pkg_b/src/main.nex")));

        // includeDeclaration: false omits the declaration in pkg_a/src/lib.nex
        let refs_no_decl = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/references",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":15},"context":{"includeDeclaration":false}}
        }));
        let no_decl_arr = refs_no_decl[0]["result"].as_array().expect("refs no decl");
        assert_eq!(no_decl_arr.len(), 1);
        assert!(no_decl_arr[0]["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("pkg_b/src/main.nex"));

        // 6. Cross-file rename `scale_score` -> `boost_score` produces multi-file WorkspaceEdit!
        let lib_uri = path_to_uri(&lib_path);
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":lib_uri,"languageId":"nexary","version":1,"text":"// Shared math lib\nfn scale_score(x: i64) -> i64 {\n    return x * 10;\n}\n"}}
        }));
        let ren = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":lib_uri},"position":{"line":1,"character":5},"newName":"boost_score"}
        }));
        let changes = ren[0]["result"]["changes"]
            .as_object()
            .expect("multi-file workspace edit changes");
        assert_eq!(
            changes.len(),
            2,
            "expected edits across both pkg_a and pkg_b: {changes:?}"
        );
        assert!(changes.keys().any(|k| k.ends_with("pkg_a/src/lib.nex")));
        assert!(changes.keys().any(|k| k.ends_with("pkg_b/src/main.nex")));

        // Local variable rename (`result` in main.nex) stays strictly scoped to main.nex!
        let local_ren = server.handle_message(&json!({
            "jsonrpc":"2.0","id":8,"method":"textDocument/rename",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":1,"character":5},"newName":"computed_val"}
        }));
        let local_changes = local_ren[0]["result"]["changes"]
            .as_object()
            .expect("local rename changes");
        assert_eq!(local_changes.len(), 1);
        assert!(local_changes.contains_key(&main_uri));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn lsp_signature_help_for_user_functions_and_builtins() {
        let uri = "file:///sig_help.nex";
        let src = "\
fn scale_pair(x: i64, factor: i64) -> i64 {
    return x * factor;
}
let a = scale_pair(max(1, 2), 4);
let b = str_slice(\"hola\", 0, 2);
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert!(
            init[0]["result"]["capabilities"]["signatureHelpProvider"]["triggerCharacters"]
                .as_array()
                .is_some_and(|a| a.len() == 2)
        );
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // Inside `scale_pair(max(1, 2), |` (line 3, col 30): skips nested max(1, 2), activeParameter == 1!
        let sig_user = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":3,"character":30}}
        }));
        assert_eq!(
            sig_user[0]["result"]["signatures"][0]["label"],
            "fn scale_pair(x: i64, factor: i64) -> i64"
        );
        assert_eq!(sig_user[0]["result"]["activeParameter"], 1);

        // Inside `str_slice("hola", 0, |` (line 4, col 29): builtin signature, activeParameter == 2!
        let sig_builtin = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":4,"character":29}}
        }));
        assert_eq!(
            sig_builtin[0]["result"]["signatures"][0]["label"],
            "fn str_slice(s: String, start: i64, end: i64) -> String"
        );
        assert_eq!(sig_builtin[0]["result"]["activeParameter"], 2);
    }

    #[test]
    fn lsp_semantic_tokens_full_delta_encoding() {
        let uri = "file:///sem_tokens.nex";
        let src = "\
// Header comment
struct Metric { val: i64 }
fn sum_to(n: i64) -> i64 {
    let mut acc = 0;
    for i in 1..=n {
        acc += pow_i64(i, 2);
    }
    return acc;
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        let token_types = init[0]["result"]["capabilities"]["semanticTokensProvider"]["legend"]
            ["tokenTypes"]
            .as_array()
            .expect("semantic token types legend");
        assert!(token_types.len() >= 11);
        assert_eq!(
            init[0]["result"]["capabilities"]["semanticTokensProvider"]["full"],
            json!(true)
        );

        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));
        let resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full",
            "params":{"textDocument":{"uri":uri}}
        }));
        let data = resp[0]["result"]["data"]
            .as_array()
            .expect("semantic tokens data array");
        assert!(data.len() % 5 == 0 && data.len() >= 10 * 5);

        // Decode 5-tuples back to (line, col, len, type, mods) and check key tokens
        let mut decoded = Vec::new();
        let mut cur_line = 0u64;
        let mut cur_col = 0u64;
        for chunk in data.chunks_exact(5) {
            let dl = chunk[0].as_u64().unwrap_or(0);
            let ds = chunk[1].as_u64().unwrap_or(0);
            let len = chunk[2].as_u64().unwrap_or(0);
            let ty = chunk[3].as_u64().unwrap_or(0);
            let mods = chunk[4].as_u64().unwrap_or(0);
            cur_line += dl;
            cur_col = if dl == 0 { cur_col + ds } else { ds };
            decoded.push((cur_line, cur_col, len, ty, mods));
        }
        // Line 0 col 0: comment (type 6)
        assert_eq!(decoded[0], (0, 0, 17, 6, 0));
        // Line 1: `struct` (keyword 0), `Metric` (struct 9, declaration mod 1), `i64` (type 1)
        assert!(decoded.contains(&(1, 0, 6, 0, 0)));
        assert!(decoded.contains(&(1, 7, 6, 9, 1)));
        assert!(decoded.contains(&(1, 21, 3, 1, 0)));
        // Line 2: `sum_to` (function 2, declaration mod 1), `n` (parameter 8)
        assert!(decoded.contains(&(2, 3, 6, 2, 1)));
        assert!(decoded.contains(&(2, 10, 1, 8, 0)));
        // Line 4: `..=` operator (type 7, len 3)
        assert!(decoded.contains(&(4, 14, 3, 7, 0)));
        // Line 5: `pow_i64` call (function 2, mod 0)
        assert!(decoded.contains(&(5, 15, 7, 2, 0)));
    }

    #[test]
    fn lsp_folding_ranges_for_imports_comments_and_blocks() {
        let uri = "file:///fold_demo.nex";
        let src = "\
// Doc line 1
// Doc line 2
import \"./a.nex\";
import \"./b.nex\";

fn demo(x: i64) -> String {
    let s = \"ignored { brace }\";
    if x > 0 {
        return s;
    }
    return \"ok\";
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["foldingRangeProvider"],
            json!(true)
        );

        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0",
            "method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));
        let resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/foldingRange",
            "params":{"textDocument":{"uri":uri}}
        }));
        let ranges = resp[0]["result"].as_array().expect("folding ranges");
        assert!(ranges
            .iter()
            .any(|r| r["startLine"] == 0 && r["endLine"] == 1 && r["kind"] == "comment"));
        assert!(ranges
            .iter()
            .any(|r| r["startLine"] == 2 && r["endLine"] == 3 && r["kind"] == "imports"));
        assert!(ranges
            .iter()
            .any(|r| r["startLine"] == 5 && r["endLine"] == 11 && r["kind"] == "region"));
        assert!(ranges
            .iter()
            .any(|r| r["startLine"] == 7 && r["endLine"] == 9 && r["kind"] == "region"));
    }

    #[test]
    fn lsp_workspace_symbols_and_selection_ranges() {
        let uri_a = "file:///ws_alpha.nex";
        let src_a = "\
struct AuditEntry {
    code: i64,
}
fn audit_score(x: i64) -> i64 {
    if x > 0 {
        let bonus = count_ones(x);
        return bonus;
    }
    return 0;
}
";
        let uri_b = "file:///ws_beta.nex";
        let src_b = "\
enum AuditLevel {
    Low,
    Critical,
}
app AuditConsole {
    state count: i64 = 0;
    view {
        heading(\"Audit\");
    }
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["workspaceSymbolProvider"],
            json!(true)
        );
        assert_eq!(
            init[0]["result"]["capabilities"]["selectionRangeProvider"],
            json!(true)
        );

        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri_a,"languageId":"nexary","version":1,"text":src_a}}
        }));
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri_b,"languageId":"nexary","version":1,"text":src_b}}
        }));

        // 1. workspace/symbol case-insensitive query across both documents
        let ws_resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"workspace/symbol",
            "params":{"query":"audit"}
        }));
        let syms = ws_resp[0]["result"]
            .as_array()
            .expect("workspace symbols array");
        let names: Vec<&str> = syms.iter().filter_map(|s| s["name"].as_str()).collect();
        assert!(names.contains(&"AuditEntry"));
        assert!(names.contains(&"audit_score"));
        assert!(names.contains(&"AuditLevel"));
        assert!(names.contains(&"AuditConsole"));

        // 2. textDocument/selectionRange at `count_ones` on line 5 col 22
        let sel_resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/selectionRange",
            "params":{
                "textDocument":{"uri":uri_a},
                "positions":[{"line":5,"character":22}]
            }
        }));
        let arr = sel_resp[0]["result"]
            .as_array()
            .expect("selectionRange array");
        assert_eq!(arr.len(), 1);
        // Innermost range must be `count_ones` (line 5, chars 20..30)
        assert_eq!(arr[0]["range"]["start"]["line"], 5);
        assert_eq!(arr[0]["range"]["start"]["character"], 20);
        assert_eq!(arr[0]["range"]["end"]["character"], 30);
        // Walk parents: trimmed line -> `if` block -> `fn` block -> full doc (depth >= 4)
        let mut depth = 1usize;
        let mut cur = &arr[0];
        while let Some(parent) = cur.get("parent") {
            depth += 1;
            cur = parent;
        }
        assert!(depth >= 4, "expected >=4 selection levels, got {depth}");
        assert_eq!(cur["range"]["start"]["line"], 0);
        assert_eq!(cur["range"]["end"]["line"], 9);
    }

    #[test]
    fn lsp_prepare_rename_and_document_highlight() {
        let uri = "file:///highlight_demo.nex";
        let src = "\
fn compute(seed: i64) -> i64 {
    let mut acc = rotate_left(seed, 3);
    // acc inside comment is ignored
    acc += 10;
    let label = \"acc inside string\";
    return acc;
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["renameProvider"]["prepareProvider"],
            json!(true)
        );
        assert_eq!(
            init[0]["result"]["capabilities"]["documentHighlightProvider"],
            json!(true)
        );

        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. prepareRename on user variable `acc` (line 1 col 13) -> range + placeholder
        let prep_ok = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/prepareRename",
            "params":{"textDocument":{"uri":uri},"position":{"line":1,"character":13}}
        }));
        assert_eq!(prep_ok[0]["result"]["placeholder"], "acc");
        assert_eq!(prep_ok[0]["result"]["range"]["start"]["line"], 1);
        assert_eq!(prep_ok[0]["result"]["range"]["start"]["character"], 12);
        assert_eq!(prep_ok[0]["result"]["range"]["end"]["character"], 15);

        // 2. prepareRename on reserved keyword `fn` (line 0 col 1) or builtin `rotate_left` (line 1 col 20) -> null
        let prep_kw = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/prepareRename",
            "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":1}}
        }));
        assert!(prep_kw[0]["result"].is_null());
        let prep_builtin = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/prepareRename",
            "params":{"textDocument":{"uri":uri},"position":{"line":1,"character":20}}
        }));
        assert!(prep_builtin[0]["result"].is_null());

        // 3. documentHighlight on `acc` (line 5 col 12) -> 3 occurrences (2 writes + 1 read), skipping comment & string!
        let hl = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/documentHighlight",
            "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":12}}
        }));
        let items = hl[0]["result"].as_array().expect("highlights array");
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["range"]["start"]["line"], 1);
        assert_eq!(items[0]["kind"], 3); // Write (let mut acc)
        assert_eq!(items[1]["range"]["start"]["line"], 3);
        assert_eq!(items[1]["kind"], 3); // Write (acc += 10)
        assert_eq!(items[2]["range"]["start"]["line"], 5);
        assert_eq!(items[2]["kind"], 2); // Read (return acc)
    }

    #[test]
    fn lsp_code_lens_and_type_definition() {
        let uri = "file:///codelens_typedef.nex";
        let src = "\
struct DeployConfig {
    replicas: i64,
}

enum DeployPhase {
    Canary,
    Live,
}

fn bounded_scale(n: i64) -> i64
    requires(n >= 0 && n <= 100)
    ensures(result >= 0)
{
    return saturating_add(n, 1);
}

fn plain_helper(x: i64) -> Result<DeployPhase, String> {
    let cfg = DeployConfig { replicas: x };
    let phase: Result<DeployPhase, String> = Ok(DeployPhase::Canary);
    let _r = cfg.replicas;
    return phase;
}

app MiniDeploy {
    state open: bool = true;
    on \"close\" {
        open = false;
    }
    view {
        accordion(\"Info\", open, \"close\") {
            toast(\"info\", \"ok\", open, \"close\");
        }
    }
}

test \"bounded_scale works\" {
    assert_eq(bounded_scale(5), 6);
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["typeDefinitionProvider"],
            json!(true)
        );
        assert_eq!(
            init[0]["result"]["capabilities"]["codeLensProvider"]["resolveProvider"],
            json!(false)
        );

        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. textDocument/codeLens -> 3 lenses (bounded_scale contract, MiniDeploy preview, test runner); plain_helper gets none!
        let lenses_resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/codeLens",
            "params":{"textDocument":{"uri":uri}}
        }));
        let lenses = lenses_resp[0]["result"].as_array().expect("codeLens array");
        assert_eq!(lenses.len(), 3);
        assert_eq!(lenses[0]["command"]["command"], "nexary.verifyContracts");
        assert_eq!(lenses[0]["command"]["arguments"][1], "bounded_scale");
        assert_eq!(lenses[1]["command"]["command"], "nexary.previewApp");
        assert_eq!(lenses[1]["command"]["arguments"][1], "MiniDeploy");
        assert_eq!(lenses[2]["command"]["command"], "nexary.runTest");
        assert_eq!(lenses[2]["command"]["arguments"][1], "bounded_scale works");

        // 2. textDocument/typeDefinition on `cfg` (line 19, col 14) -> jumps to `struct DeployConfig` (line 0)!
        let td_struct = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/typeDefinition",
            "params":{"textDocument":{"uri":uri},"position":{"line":19,"character":14}}
        }));
        assert_eq!(td_struct[0]["result"]["uri"], uri);
        assert_eq!(td_struct[0]["result"]["range"]["start"]["line"], 0);

        // 3. textDocument/typeDefinition on `phase` (line 20, col 12, `Result<DeployPhase, String>`) -> unwraps to `enum DeployPhase` (line 4)!
        let td_enum = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/typeDefinition",
            "params":{"textDocument":{"uri":uri},"position":{"line":20,"character":12}}
        }));
        assert_eq!(td_enum[0]["result"]["uri"], uri);
        assert_eq!(td_enum[0]["result"]["range"]["start"]["line"], 4);

        // 4. textDocument/typeDefinition on primitive `n` (line 13, col 27, `i64`) -> null
        let td_prim = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/typeDefinition",
            "params":{"textDocument":{"uri":uri},"position":{"line":13,"character":27}}
        }));
        assert!(td_prim[0]["result"].is_null());

        // 5. Hover on Sprint 15 builtins (`saturating_add`, `accordion`, `toast`)
        let h_sat = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":13,"character":14}}
        }));
        assert!(h_sat[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("saturating_add"));
        let h_acc = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":29,"character":11}}
        }));
        assert!(h_acc[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("accordion("));
    }

    #[test]
    fn lsp_call_hierarchy_and_param_inlay_hints() {
        let uri = "file:///call_hierarchy_demo.nex";
        let src = "\
fn normalize(raw: i64) -> i64 {
    return wrapping_add(raw, 1);
}

fn weight(scale: i64, bonus: i64) -> i64 {
    return wrapping_mul(scale, 2) + bonus;
}

fn compute_score(input: i64, scale: i64) -> i64 {
    let base = normalize(input + 5);
    let weighted = weight(scale, base);
    return weighted;
}

fn entry() -> i64 {
    return compute_score(10, 3);
}

app NavDemo {
    state page_num: i64 = 1;
    view {
        breadcrumb([\"Root\", \"Pkg\"], \"c_\");
        pagination(page_num, 3, \"p_\");
    }
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["callHierarchyProvider"],
            json!(true)
        );
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. prepareCallHierarchy on `compute_score` (line 8, col 5)
        let prep = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/prepareCallHierarchy",
            "params":{"textDocument":{"uri":uri},"position":{"line":8,"character":5}}
        }));
        let items = prep[0]["result"].as_array().expect("call hierarchy items");
        assert_eq!(items.len(), 1);
        let cs_item = items[0].clone();
        assert_eq!(cs_item["name"], "compute_score");
        assert_eq!(cs_item["kind"], 12);
        assert_eq!(cs_item["uri"], uri);

        // 2. outgoingCalls from `compute_score` -> `normalize` and `weight` (excludes builtin `wrapping_*`)
        let out_resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"callHierarchy/outgoingCalls",
            "params":{"item":cs_item}
        }));
        let out_calls = out_resp[0]["result"].as_array().expect("outgoing calls");
        let out_names: Vec<&str> = out_calls
            .iter()
            .filter_map(|c| c["to"]["name"].as_str())
            .collect();
        assert_eq!(out_names, vec!["normalize", "weight"]);

        // 3. incomingCalls into `compute_score` -> called by `entry`
        let in_resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"callHierarchy/incomingCalls",
            "params":{"item":cs_item}
        }));
        let in_calls = in_resp[0]["result"].as_array().expect("incoming calls");
        assert_eq!(in_calls.len(), 1);
        assert_eq!(in_calls[0]["from"]["name"], "entry");
        assert_eq!(
            in_calls[0]["fromRanges"].as_array().map(|a| a.len()),
            Some(1)
        );

        // 4. inlayHint emits both type hints (`kind: 1`) AND parameter hints (`kind: 2`),
        //    and skips identical-identifier arg `scale` in `weight(scale, base)`!
        let hints_resp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/inlayHint",
            "params":{"textDocument":{"uri":uri},"range":{"start":{"line":0,"character":0},"end":{"line":20,"character":0}}}
        }));
        let hints = hints_resp[0]["result"].as_array().expect("inlay hints");
        assert!(hints
            .iter()
            .any(|h| h["kind"] == 1 && h["label"] == ": i64"));
        assert!(hints
            .iter()
            .any(|h| h["kind"] == 2 && h["label"] == "raw:" && h["position"]["line"] == 9));
        assert!(hints
            .iter()
            .any(|h| h["kind"] == 2 && h["label"] == "bonus:" && h["position"]["line"] == 10));
        assert!(
            !hints
                .iter()
                .any(|h| h["kind"] == 2 && h["label"] == "scale:" && h["position"]["line"] == 10),
            "identical identifier arg `scale` in `weight(scale, base)` must not emit redundant hint"
        );
        assert!(hints
            .iter()
            .any(|h| h["kind"] == 2 && h["label"] == "input:" && h["position"]["line"] == 15));
        assert!(hints
            .iter()
            .any(|h| h["kind"] == 2 && h["label"] == "scale:" && h["position"]["line"] == 15));

        // 5. Hover on Sprint 16 builtins (`wrapping_add`, `breadcrumb`, `pagination`)
        let h_wrap = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":1,"character":14}}
        }));
        assert!(h_wrap[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("wrapping_add"));
        let h_bc = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":21,"character":10}}
        }));
        assert!(h_bc[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("breadcrumb("));
        let h_pg = server.handle_message(&json!({
            "jsonrpc":"2.0","id":8,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":22,"character":10}}
        }));
        assert!(h_pg[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("pagination("));
    }

    #[test]
    fn lsp_linked_editing_and_nested_bracket_signature_help() {
        let uri = "file:///linked_edit_demo.nex";
        let src = "\
fn first(x: i64) -> i64 {
    let mut acc = x;
    if let Some(v) = checked_div(acc, 2) {
        acc = v;
    }
    return acc;
}

fn second(y: i64) -> f64 {
    let acc = copysign_f64(i64_to_f64(y), -1.0);
    return acc;
}

app TreeDemo {
    state sel: i64 = 0;
    view {
        stepper([\"Lint\", \"Build\", \"Verify\"], sel, \"step_\");
        tree_view(\"Jobs\", [\"0|root\", \"1|a\", \"1|b\"], sel, \"node_\");
    }
}
";
        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["linkedEditingRangeProvider"],
            json!(true)
        );
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. linkedEditingRange on local `acc` inside `first` (line 1, col 13) links ONLY the 4 occurrences in `first` (lines 1, 2, 3, 5) — NOT `acc` in `second`!
        let linked = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/linkedEditingRange",
            "params":{"textDocument":{"uri":uri},"position":{"line":1,"character":13}}
        }));
        let ranges = linked[0]["result"]["ranges"]
            .as_array()
            .expect("linked ranges");
        let lines: Vec<u64> = ranges
            .iter()
            .filter_map(|r| r["start"]["line"].as_u64())
            .collect();
        assert_eq!(lines, vec![1, 2, 3, 5]);

        // 2. signatureHelp inside `tree_view("Jobs", ["0|root", "1|a", "1|b"], sel, "node_")`
        //    at `sel` (col 52) MUST report activeParameter == 2 (ignoring commas inside `[...]`)!
        let line17 = src.lines().nth(17).expect("line 17");
        let sel_col = line17.find("sel").expect("sel col");
        let sig_sel = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":17,"character":sel_col}}
        }));
        assert_eq!(sig_sel[0]["result"]["activeParameter"], json!(2));
        assert!(sig_sel[0]["result"]["signatures"][0]["label"]
            .as_str()
            .unwrap_or("")
            .starts_with("tree_view("));

        // At `"node_"` (param 3) -> activeParameter == 3!
        let node_col = line17.find("\"node_\"").expect("node_ col");
        let sig_pref = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":17,"character":node_col}}
        }));
        assert_eq!(sig_pref[0]["result"]["activeParameter"], json!(3));

        // 3. Hover on Sprint 17 builtins (`checked_div`, `copysign_f64`, `stepper`, `tree_view`)
        let h_cd = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":2,"character":24}}
        }));
        assert!(h_cd[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("checked_div"));
        let h_cs = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":9,"character":18}}
        }));
        assert!(h_cs[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("copysign_f64"));
        let h_st = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":16,"character":10}}
        }));
        assert!(h_st[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("stepper("));
        let h_tv = server.handle_message(&json!({
            "jsonrpc":"2.0","id":8,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":17,"character":10}}
        }));
        assert!(h_tv[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("tree_view("));
    }

    #[test]
    fn lsp_document_links_and_const_symbols() {
        let root =
            std::env::temp_dir().join(format!("nexary_lsp_doclink_const_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let pkg_a_src = root.join("packages").join("pkg_a").join("src");
        let app_b_src = root.join("packages").join("app_b").join("src");
        fs::create_dir_all(&pkg_a_src).expect("mkdir pkg_a");
        fs::create_dir_all(&app_b_src).expect("mkdir app_b");

        fs::write(
            root.join("nexary.toml"),
            "[workspace]\nmembers = [\"packages/pkg_a\", \"packages/app_b\"]\n",
        )
        .expect("write ws toml");
        fs::write(
            root.join("packages").join("pkg_a").join("nexary.toml"),
            "[package]\nname = \"pkg_a\"\nversion = \"0.1.0\"\n",
        )
        .expect("write pkg_a toml");
        fs::write(
            root.join("packages").join("app_b").join("nexary.toml"),
            "[package]\nname = \"app_b\"\nversion = \"0.1.0\"\n",
        )
        .expect("write app_b toml");

        let consts_path = pkg_a_src.join("consts.nex");
        let consts_src = "\
const MAX_RPS: i64 = 10_000;
const MASK: i64 = 0x00FF;
";
        fs::write(&consts_path, consts_src).expect("write consts.nex");

        let main_path = app_b_src.join("main.nex");
        let main_src = "\
import \"@pkg_a/src/consts.nex\";

fn inspect(v: i64) -> String {
    let parsed = unwrap_or(parse_i64_radix(\"ff\", 16), 0);
    let _off = bytes_find(bytes_repeat(bytes_from_str(\"AB\"), 2), bytes_from_str(\"BA\"));
    let _p = pow_f64(2.0, 8.0);
    return i64_to_hex(bit_and(v + MAX_RPS + parsed, MASK));
}

app MetricsMini {
    state rps: i64 = MAX_RPS;
    view {
        split_pane(40) {
            heading(\"Left\");
        } {
            gauge(\"Throughput\", rps, MAX_RPS, \"req/s\");
        }
    }
}
";
        fs::write(&main_path, main_src).expect("write main.nex");

        let consts_uri = path_to_uri(&consts_path);
        let main_uri = path_to_uri(&main_path);

        let mut server = LspServer::new();
        let init = server
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
        assert_eq!(
            init[0]["result"]["capabilities"]["documentLinkProvider"]["resolveProvider"],
            json!(false)
        );
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":consts_uri,"languageId":"nexary","version":1,"text":consts_src}}
        }));
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":main_uri,"languageId":"nexary","version":1,"text":main_src}}
        }));

        // 1. textDocument/documentLink resolves `@pkg_a/src/consts.nex` to a clickable file:// URI
        let links = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/documentLink",
            "params":{"textDocument":{"uri":main_uri}}
        }));
        let arr = links[0]["result"].as_array().expect("documentLink array");
        assert_eq!(arr.len(), 1);
        let target = arr[0]["target"].as_str().expect("link target");
        assert!(
            target
                .to_ascii_lowercase()
                .ends_with("/packages/pkg_a/src/consts.nex"),
            "unexpected link target: {target}"
        );
        assert_eq!(arr[0]["range"]["start"]["line"], json!(0));
        assert_eq!(arr[0]["range"]["start"]["character"], json!(7));

        // 2. documentSymbol on consts.nex lists MAX_RPS & MASK as SymbolKind::Constant (14)
        let dsyms = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/documentSymbol",
            "params":{"textDocument":{"uri":consts_uri}}
        }));
        let dsym_arr = dsyms[0]["result"].as_array().expect("doc symbols");
        assert!(dsym_arr
            .iter()
            .any(|s| s["name"] == json!("MAX_RPS") && s["kind"] == json!(14)));
        assert!(dsym_arr
            .iter()
            .any(|s| s["name"] == json!("MASK") && s["kind"] == json!(14)));

        // 3. workspace/symbol finds MAX_RPS across packages (kind 14)
        let wsyms = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"workspace/symbol",
            "params":{"query":"MAX_RPS"}
        }));
        let wsym_arr = wsyms[0]["result"].as_array().expect("ws symbols");
        assert!(wsym_arr
            .iter()
            .any(|s| s["name"] == json!("MAX_RPS") && s["kind"] == json!(14)));

        // 4. Cross-package go-to-definition & hover on `MAX_RPS` inside main.nex (line 6)
        let line6 = main_src.lines().nth(6).expect("line 6");
        let max_col = line6.find("MAX_RPS").expect("MAX_RPS col");
        let def = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/definition",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":6,"character":max_col}}
        }));
        let def_uri = def[0]["result"]["uri"].as_str().expect("def uri");
        assert!(
            def_uri
                .to_ascii_lowercase()
                .ends_with("/packages/pkg_a/src/consts.nex"),
            "expected cross-pkg def to consts.nex, got {def_uri}"
        );
        let h_const = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":6,"character":max_col}}
        }));
        assert!(h_const[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("const MAX_RPS: i64 = 10_000;"));

        // 5. Semantic tokens on consts.nex tag `MAX_RPS` with declaration+readonly (`3`) and `0x00FF` as a single number token!
        let sem = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/semanticTokens/full",
            "params":{"textDocument":{"uri":consts_uri}}
        }));
        let data = sem[0]["result"]["data"].as_array().expect("sem tokens");
        let chunks: Vec<[u64; 5]> = data
            .chunks_exact(5)
            .map(|c| {
                [
                    c[0].as_u64().unwrap_or(0),
                    c[1].as_u64().unwrap_or(0),
                    c[2].as_u64().unwrap_or(0),
                    c[3].as_u64().unwrap_or(0),
                    c[4].as_u64().unwrap_or(0),
                ]
            })
            .collect();
        // `MAX_RPS` (len 7, TOK_VARIABLE=3, MOD_DECLARATION|MOD_READONLY=3)
        assert!(chunks.iter().any(|c| c[2] == 7 && c[3] == 3 && c[4] == 3));
        // `0x00FF` (len 6, TOK_NUMBER=4)
        assert!(chunks.iter().any(|c| c[2] == 6 && c[3] == 4));

        // 6. Hover + signatureHelp on Sprint 18 builtins (`parse_i64_radix`, `bytes_find`, `gauge`, `split_pane`)
        let line3 = main_src.lines().nth(3).expect("line 3");
        let radix_col = line3.find("parse_i64_radix").expect("radix col");
        let h_radix = server.handle_message(&json!({
            "jsonrpc":"2.0","id":8,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":3,"character":radix_col}}
        }));
        assert!(h_radix[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("parse_i64_radix"));

        let line15 = main_src.lines().nth(15).expect("line 15");
        let gauge_col = line15.find("gauge").expect("gauge col");
        let h_gauge = server.handle_message(&json!({
            "jsonrpc":"2.0","id":9,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":15,"character":gauge_col}}
        }));
        assert!(h_gauge[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("gauge("));
        let unit_col = line15.find("\"req/s\"").expect("unit col");
        let sig_gauge = server.handle_message(&json!({
            "jsonrpc":"2.0","id":10,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":15,"character":unit_col}}
        }));
        assert_eq!(sig_gauge[0]["result"]["activeParameter"], json!(3));

        let line12 = main_src.lines().nth(12).expect("line 12");
        let sp_col = line12.find("split_pane").expect("split_pane col");
        let h_sp = server.handle_message(&json!({
            "jsonrpc":"2.0","id":11,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":12,"character":sp_col}}
        }));
        assert!(h_sp[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("split_pane("));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lsp_nx400_mut_quickfix_tuples_and_sprint19_docs() {
        let uri = "file:///sprint19_demo.nex";
        let src = "\
fn divmod(a: i64, b: i64) -> (i64, i64) {
    return (div_euclid(a, b), rem_euclid(a, b));
}

fn demo() {
    let count = 0;
    count = count + 1;
    let _p = divmod(17, 5);
    let _m = midpoint(10, 20);
    let _kv = str_split_once(\"a:b\", \":\");
    let _bs = bytes_from_hex(\"dead\");
}

app NetMini {
    state reg: i64 = 0;
    view {
        tag_group(\"Region\", [\"us\", \"eu\"], reg, \"r_\");
        sparkline(\"RTT\", [10, 20], \"ms\");
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. NX400 immutable reassignment triggers quick-fix `"Hacer mutable 'let mut count'"`!
        let acts = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/codeAction",
            "params":{"textDocument":{"uri":uri},"range":{"start":{"line":6,"character":0},"end":{"line":6,"character":18}},"context":{"diagnostics":[]}}
        }));
        let act_arr = acts[0]["result"].as_array().expect("codeAction array");
        let mut_fix = act_arr
            .iter()
            .find(|a| a["title"] == json!("Hacer mutable 'let mut count'"))
            .expect("expected NX400 let mut quickfix");
        let edit = &mut_fix["edit"]["changes"][uri][0];
        assert_eq!(edit["newText"], json!("mut "));
        assert_eq!(edit["range"]["start"]["line"], json!(5));
        assert_eq!(edit["range"]["start"]["character"], json!(8));

        // 2. signatureHelp on `divmod(17, 5)` formats tuple return cleanly as `-> (i64, i64)`!
        let line7 = src.lines().nth(7).expect("line 7");
        let arg2_col = line7.find('5').expect("arg2 col");
        let sig_div = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":7,"character":arg2_col}}
        }));
        assert_eq!(
            sig_div[0]["result"]["signatures"][0]["label"],
            json!("fn divmod(a: i64, b: i64) -> (i64, i64)")
        );
        assert_eq!(sig_div[0]["result"]["activeParameter"], json!(1));

        // 3. Hover on Sprint 19 builtins & UI widgets (`midpoint`, `str_split_once`, `bytes_from_hex`, `tag_group`, `sparkline`)
        for (line_idx, needle, expect_sub) in [
            (8usize, "midpoint", "midpoint(a: i64, b: i64)"),
            (9, "str_split_once", "Option<(String, String)>"),
            (10, "bytes_from_hex", "bytes_from_hex(hex: String)"),
            (16, "tag_group", "tag_group("),
            (17, "sparkline", "sparkline("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":10 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }
    }

    #[test]
    fn lsp_type_aliases_symbols_hover_def_tokens_and_sprint20_docs() {
        let root = std::env::temp_dir().join(format!(
            "nex_lsp_sprint20_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&root);
        let types_path = root.join("types_mod.nex");
        let main_path = root.join("main.nex");
        let types_src = "\
type Score = i64;
type Indexed = List<(i64, String)>;
";
        let main_src = "\
import \"./types_mod.nex\";

fn evaluate(x: Score) -> Score {
    let items: Indexed = list_enumerate([\"a\", \"b\"]);
    let _p = list_partition_count([1, 5], 3);
    let _v = lerp_f64(0.0, 10.0, 0.5);
    let _m = map_invert_str(map { \"k\": \"v\" });
    let _b = bytes_reverse(bytes_from_hex(\"0102\"));
    return x + len(items);
}

app MiniCockpit {
    view {
        status_dot(\"API\", \"healthy\");
        key_value_list(\"Info\", [\"A|1\"]);
    }
}
";
        fs::write(&types_path, types_src).expect("write types_mod");
        fs::write(&main_path, main_src).expect("write main");
        let types_uri = path_to_uri(&types_path);
        let main_uri = path_to_uri(&main_path);

        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"rootUri":path_to_uri(&root)}
        }));
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":types_uri,"languageId":"nexary","version":1,"text":types_src}}
        }));
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":main_uri,"languageId":"nexary","version":1,"text":main_src}}
        }));

        // 1. documentSymbol on types_mod.nex reports both type aliases with kind 26 & target detail
        let syms = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/documentSymbol",
            "params":{"textDocument":{"uri":types_uri}}
        }));
        let sym_arr = syms[0]["result"].as_array().expect("doc symbols");
        assert!(sym_arr.iter().any(|s| s["name"] == json!("Score")
            && s["kind"] == json!(26)
            && s["detail"] == json!("i64")));
        assert!(sym_arr.iter().any(|s| {
            s["name"] == json!("Indexed")
                && s["kind"] == json!(26)
                && s["detail"] == json!("List<(i64, String)>")
        }));

        // 2. workspace/symbol finds `Score`
        let wsyms = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"workspace/symbol",
            "params":{"query":"Score"}
        }));
        assert!(wsyms[0]["result"]
            .as_array()
            .expect("ws symbols")
            .iter()
            .any(|s| s["name"] == json!("Score") && s["kind"] == json!(26)));

        // 3. Cross-file hover, definition & typeDefinition on `Score` in main.nex
        let line2 = main_src.lines().nth(2).expect("line 2");
        let score_col = line2.find("Score").expect("Score col");
        let hov = server.handle_message(&json!({
            "jsonrpc":"2.0","id":4,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":2,"character":score_col}}
        }));
        assert!(hov[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("type Score = i64;"));

        let def = server.handle_message(&json!({
            "jsonrpc":"2.0","id":5,"method":"textDocument/definition",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":2,"character":score_col}}
        }));
        assert_eq!(def[0]["result"]["uri"], json!(types_uri));

        let tdef = server.handle_message(&json!({
            "jsonrpc":"2.0","id":6,"method":"textDocument/typeDefinition",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":2,"character":score_col}}
        }));
        assert_eq!(tdef[0]["result"]["uri"], json!(types_uri));

        // 4. semanticTokens/full marks `type` (TOK_KEYWORD=0) and `Score` (TOK_TYPE=1, MOD_DECLARATION=1)
        let sem = server.handle_message(&json!({
            "jsonrpc":"2.0","id":7,"method":"textDocument/semanticTokens/full",
            "params":{"textDocument":{"uri":types_uri}}
        }));
        let data = sem[0]["result"]["data"].as_array().expect("sem data");
        assert!(data.len() >= 10);
        // Token 0: `type` (len 4, TOK_KEYWORD=0, mods=0)
        assert_eq!(data[2], json!(4));
        assert_eq!(data[3], json!(0));
        // Token 1: `Score` (len 5, TOK_TYPE=1, MOD_DECLARATION=1)
        assert_eq!(data[7], json!(5));
        assert_eq!(data[8], json!(1));
        assert_eq!(data[9], json!(1));

        // 5. Hover & signatureHelp on Sprint 20 builtins & Canvas UI Tier-14 widgets
        for (line_idx, needle, expect_sub) in [
            (3usize, "list_enumerate", "List<(i64, String)>"),
            (4, "list_partition_count", "(i64, i64)"),
            (5, "lerp_f64", "lerp_f64(a: f64, b: f64, t: f64)"),
            (6, "map_invert_str", "map_invert_str("),
            (7, "bytes_reverse", "bytes_reverse(b: Bytes)"),
            (13, "status_dot", "status_dot("),
            (14, "key_value_list", "key_value_list("),
        ] {
            let line = main_src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":20 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":main_uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line4 = main_src.lines().nth(4).expect("line 4");
        let thr_col = line4.find("3)").expect("arg2 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":40,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":main_uri},"position":{"line":4,"character":thr_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("fn list_partition_count(xs: List<i64>, threshold: i64) -> (i64, i64)")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(1));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lsp_tuple_destructuring_inlay_hints_and_sprint21_docs() {
        let uri = "file:///sprint21_demo.nex";
        let src = "\
fn demo() -> i64 {
    let (label, mut count) = (\"ok\", 32);
    count /= 2;
    count %= 10;
    let mp = map_from_pairs([(\"a\", \"1\")]);
    let entries = map_entries(mp);
    let _p = bytes_pad_left(bytes_from_hex(\"ff\"), 4, 0);
    if is_power_of_two(count) {
        return ilog2(count) + len(entries);
    }
    return next_power_of_two(count);
}

app TimelineMini {
    view {
        progress_ring(\"Rollout\", 75);
        timeline(\"Steps\", [\"done|Build|ok\"]);
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. inlayHint emits `: String` and `: i64` on tuple destructuring `let (label, mut count) = ...;`
        //    AND pretty tuple type `: List<(String, String)>` on `let entries = map_entries(mp);`!
        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":0,"character":0},"end":{"line":12,"character":0}}
            }
        }));
        let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(1) && h["label"] == json!(": String")),
            "expected `: String` hint for `label`, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(1) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `count`, got {h_arr:?}"
        );
        assert!(
            h_arr.iter().any(|h| h["position"]["line"] == json!(5)
                && h["label"] == json!(": List<(String, String)>")),
            "expected pretty `: List<(String, String)>` hint for `entries`, got {h_arr:?}"
        );

        // 2. semanticTokens/full tokenizes `/=` and `%=` as TOK_OPERATOR (7) of length 2
        let sem = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/semanticTokens/full",
            "params":{"textDocument":{"uri":uri}}
        }));
        let data = sem[0]["result"]["data"].as_array().expect("sem data");
        let mut cur_line = 0u64;
        let mut op_lines = Vec::new();
        for chunk in data.chunks(5) {
            cur_line += chunk[0].as_u64().unwrap_or(0);
            if chunk[2] == json!(2) && chunk[3] == json!(7) {
                op_lines.push(cur_line);
            }
        }
        assert!(
            op_lines.contains(&2),
            "expected `/=` operator token on line 2"
        );
        assert!(
            op_lines.contains(&3),
            "expected `%=` operator token on line 3"
        );

        // 3. Hover & signatureHelp on Sprint 21 builtins & Canvas UI Tier-15 widgets
        for (line_idx, needle, expect_sub) in [
            (4usize, "map_from_pairs", "List<(String, String)>"),
            (5, "map_entries", "List<(String, String)>"),
            (6, "bytes_pad_left", "bytes_pad_left("),
            (7, "is_power_of_two", "is_power_of_two(x: i64)"),
            (8, "ilog2", "ilog2(x: i64)"),
            (10, "next_power_of_two", "next_power_of_two(x: i64)"),
            (15, "progress_ring", "progress_ring("),
            (16, "timeline", "timeline("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":20 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line6 = src.lines().nth(6).expect("line 6");
        let fill_col = line6.find("0);").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":40,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":6,"character":fill_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("fn bytes_pad_left(b: Bytes, target_len: i64, fill: i64) -> Bytes")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));
    }

    #[test]
    fn lsp_for_tuple_inlay_hints_did_you_mean_and_sprint22_docs() {
        let uri = "file:///sprint22_demo.nex";
        let src = "\
fn demo() -> i64 {
    let mut total = 0;
    for (idx, item) in list_enumerate([\"a\", \"b\"]) {
        total += idx + len(item);
    }
    let tag = unwrap_or(str_between(\"[k]\", \"[\", \"]\"), \"\");
    let ps = list_prefix_sum_i64([1, 2, 3]);
    let ok = bytes_slice_eq(bytes_from_hex(\"cafe\"), 0, bytes_from_hex(\"ca\"));
    let d = abs_diff(swap_bytes(1), reverse_bits(1));
    if ok { return total + len(tag) + len(ps) + d; }
    return total;
}

app CostMini {
    view {
        callout(\"info\", \"Resumen\", \"OK\");
        bar_chart(\"Gasto\", [\"CPU|40\"], \"USD\");
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. inlayHint emits `: i64` on `idx` and `: String` on `item` inside `for (idx, item) in ...`
        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":0,"character":0},"end":{"line":10,"character":0}}
            }
        }));
        let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(2) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `idx` in for-tuple, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(2) && h["label"] == json!(": String")),
            "expected `: String` hint for `item` in for-tuple, got {h_arr:?}"
        );

        // 2. publishDiagnostics surfaces Levenshtein "did you mean" hints on NX300 typos
        let typo_uri = "file:///sprint22_typo.nex";
        let typo_diags = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":typo_uri,"languageId":"nexary","version":1,"text":"let total = 1;\nprint(totla);\n"}}
        }));
        let msg = typo_diags[0]["params"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap_or("");
        assert!(
            msg.contains("¿quisiste decir 'total'?"),
            "expected Levenshtein ident hint in diagnostic, got: {msg}"
        );

        let fn_typo_uri = "file:///sprint22_fn_typo.nex";
        let fn_typo_diags = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":fn_typo_uri,"languageId":"nexary","version":1,"text":"print(abs_dif(10, 3));\n"}}
        }));
        let fn_msg = fn_typo_diags[0]["params"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap_or("");
        assert!(
            fn_msg.contains("¿quisiste decir 'abs_diff'?"),
            "expected Levenshtein fn hint in diagnostic, got: {fn_msg}"
        );

        // 3. Hover & signatureHelp on Sprint 22 builtins & Canvas UI Tier-16 widgets
        for (line_idx, needle, expect_sub) in [
            (5usize, "str_between", "Option<String>"),
            (6, "list_prefix_sum_i64", "list_prefix_sum_i64("),
            (7, "bytes_slice_eq", "bytes_slice_eq("),
            (8, "abs_diff", "abs_diff(a: i64, b: i64)"),
            (8, "swap_bytes", "swap_bytes(x: i64)"),
            (8, "reverse_bits", "reverse_bits(x: i64)"),
            (15, "callout", "callout("),
            (16, "bar_chart", "bar_chart("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":40 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line16 = src.lines().nth(16).expect("line 16");
        let unit_col = line16.find("\"USD\"").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":101,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":16,"character":unit_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("bar_chart(title: String, entries: List<String>, unit: String)")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));
    }

    #[test]
    fn lsp_levenshtein_quickfix_struct_match_and_sprint23_docs() {
        let mut server = LspServer::new();

        // 1. Levenshtein quick-fix codeAction on misspelled variable
        let var_uri = "file:///sprint23_var_typo.nex";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":var_uri,"languageId":"nexary","version":1,"text":"let total = 10;\nprint(totla);\n"}}
        }));
        let var_acts = server.handle_message(&json!({
            "jsonrpc":"2.0","id":1,"method":"textDocument/codeAction",
            "params":{"textDocument":{"uri":var_uri},"range":{"start":{"line":1,"character":6},"end":{"line":1,"character":11}},"context":{"diagnostics":[]}}
        }));
        let var_fix = var_acts[0]["result"]
            .as_array()
            .expect("actions")
            .iter()
            .find(|a| a["title"] == json!("Reemplazar 'totla' por 'total'"))
            .expect("expected Levenshtein variable quickfix");
        assert_eq!(var_fix["isPreferred"], json!(true));
        let var_edit = &var_fix["edit"]["changes"][var_uri][0];
        assert_eq!(var_edit["range"]["start"], json!({"line":1,"character":6}));
        assert_eq!(var_edit["range"]["end"], json!({"line":1,"character":11}));
        assert_eq!(var_edit["newText"], json!("total"));

        // 2. Levenshtein quick-fix codeAction on misspelled builtin `isqr` -> `isqrt`
        let fn_uri = "file:///sprint23_fn_typo.nex";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":fn_uri,"languageId":"nexary","version":1,"text":"print(isqr(9));\n"}}
        }));
        let fn_acts = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/codeAction",
            "params":{"textDocument":{"uri":fn_uri},"range":{"start":{"line":0,"character":6},"end":{"line":0,"character":10}},"context":{"diagnostics":[]}}
        }));
        let fn_fix = fn_acts[0]["result"]
            .as_array()
            .expect("fn actions")
            .iter()
            .find(|a| a["title"] == json!("Reemplazar 'isqr' por 'isqrt'"))
            .expect("expected Levenshtein builtin quickfix");
        let fn_edit = &fn_fix["edit"]["changes"][fn_uri][0];
        assert_eq!(fn_edit["range"]["start"], json!({"line":0,"character":6}));
        assert_eq!(fn_edit["range"]["end"], json!({"line":0,"character":10}));
        assert_eq!(fn_edit["newText"], json!("isqrt"));

        // 3. Levenshtein quick-fix codeAction on misspelled struct match field
        let st_uri = "file:///sprint23_struct_typo.nex";
        let st_src = "struct Metric { total: i64, count: i64 }\nlet m = Metric { total: 5, count: 1 };\nlet v = match m { Metric { totla, .. } => totla };\n";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":st_uri,"languageId":"nexary","version":1,"text":st_src}}
        }));
        let st_acts = server.handle_message(&json!({
            "jsonrpc":"2.0","id":3,"method":"textDocument/codeAction",
            "params":{"textDocument":{"uri":st_uri},"range":{"start":{"line":2,"character":27},"end":{"line":2,"character":32}},"context":{"diagnostics":[]}}
        }));
        assert!(
            st_acts[0]["result"]
                .as_array()
                .expect("st actions")
                .iter()
                .any(|a| a["title"] == json!("Reemplazar 'totla' por 'total'")),
            "expected struct match field quickfix"
        );

        // 4. Hover & signatureHelp on Sprint 23 builtins & Canvas UI Tier-17 widgets
        let uri = "file:///sprint23_docs.nex";
        let src = "\
fn demo(x: i64) -> i64 {
    let r = isqrt(saturating_abs(saturating_neg(x)));
    let rem = unwrap_or(checked_rem(r, 3), 0);
    let _f = f64_cbrt(27.0) + f64_log2(8.0) + f64_exp2(2.0);
    let _s = str_remove_matches(join(str_rsplit_n(\"a/b\", \"/\", 2), \":\"), \":\");
    let _rm = list_running_max_i64([1, 3, 2]);
    let _dd = list_dedup_adjacent_str([\"a\", \"a\"]);
    let m: Map<String, i64> = map { \"k\": 1 };
    let m2 = map_update_add_i64(m, \"k\", 2);
    let _ch = bytes_chunks_hex(bytes_from_hex(\"cafe\"), 2);
    return rem + map_sum_values_i64(m2);
}

app SloMini {
    view {
        metric_grid(\"KPIs\", [\"SLO|99.9%|+0.1%\"]);
        log_stream(\"Logs\", [\"INFO|ok\"]);
    }
}
";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));
        for (line_idx, needle, expect_sub) in [
            (1usize, "isqrt", "isqrt(x: i64)"),
            (1, "saturating_abs", "saturating_abs(x: i64)"),
            (1, "saturating_neg", "saturating_neg(x: i64)"),
            (2, "checked_rem", "Option<i64>"),
            (3, "f64_cbrt", "f64_cbrt(x: f64)"),
            (4, "str_rsplit_n", "str_rsplit_n("),
            (5, "list_running_max_i64", "list_running_max_i64("),
            (8, "map_update_add_i64", "map_update_add_i64("),
            (9, "bytes_chunks_hex", "bytes_chunks_hex("),
            (15, "metric_grid", "metric_grid("),
            (16, "log_stream", "log_stream("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":60 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line8 = src.lines().nth(8).expect("line 8");
        let delta_col = line8.find("2);").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":110,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":8,"character":delta_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("fn map_update_add_i64(m: Map<String, i64>, key: String, delta: i64) -> Map<String, i64>")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));
    }

    #[test]
    fn lsp_struct_destructuring_match_inlay_hints_and_sprint24_docs() {
        let uri = "file:///sprint24_demo.nex";
        let src = "\
struct Rect {
    w: i64,
    label: String,
}

fn demo(r: Rect) -> i64 {
    let Rect { mut w, label: title } = r;
    w = next_multiple_of(w, 8);
    let _p = str_common_prefix(title, \"nex\");
    let _w = str_wrap_words(\"a b c\", 3);
    let _m = list_running_min_i64([4, 2, 5]);
    let freq = list_frequencies_str([\"a\", \"b\", \"a\"]);
    let _keys = map_keys_sorted_by_val_i64(freq);
    let _ok = bytes_starts_with_hex(bytes_from_hex(\"cafe\"), \"ca\");
    let _hd = bytes_hamming_distance(bytes_from_hex(\"ff\"), bytes_from_hex(\"0f\"));
    let _tr = f64_tan(0.0) + f64_asin(0.0) + f64_acos(1.0);
    let r2 = Rect { w: w, label: \"ok\" };
    return match r2 {
        Rect { w: rw, label: rl } => rw + len(rl) + leading_ones(-1) + trailing_ones(7),
    };
}

app DiffMini {
    view {
        heatmap(\"Heat\", [\"r1|10,50,90\"]);
        diff_view(\"Diff\", [\"+new\", \"-old\"]);
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. inlayHint emits `: i64` on `w` & `: String` on `title` in `let Rect { mut w, label: title } = r;`
        //    AND `: i64` on `rw` & `: String` on `rl` inside `match` struct pattern!
        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":5,"character":0},"end":{"line":20,"character":0}}
            }
        }));
        let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `w` in let-struct, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": String")),
            "expected `: String` hint for `title` in let-struct, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(18) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `rw` in match struct pattern, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(18) && h["label"] == json!(": String")),
            "expected `: String` hint for `rl` in match struct pattern, got {h_arr:?}"
        );

        // 2. Hover & signatureHelp on Sprint 24 builtins & Canvas UI Tier-18 widgets
        for (line_idx, needle, expect_sub) in [
            (
                7usize,
                "next_multiple_of",
                "next_multiple_of(a: i64, m: i64)",
            ),
            (8, "str_common_prefix", "str_common_prefix("),
            (9, "str_wrap_words", "str_wrap_words("),
            (10, "list_running_min_i64", "list_running_min_i64("),
            (11, "list_frequencies_str", "Map<String, i64>"),
            (
                12,
                "map_keys_sorted_by_val_i64",
                "map_keys_sorted_by_val_i64(",
            ),
            (13, "bytes_starts_with_hex", "bytes_starts_with_hex("),
            (14, "bytes_hamming_distance", "bytes_hamming_distance("),
            (15, "f64_tan", "f64_tan(x: f64)"),
            (18, "leading_ones", "leading_ones(x: i64)"),
            (18, "trailing_ones", "trailing_ones(x: i64)"),
            (24, "heatmap", "heatmap("),
            (25, "diff_view", "diff_view("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":70 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line7 = src.lines().nth(7).expect("line 7");
        let m_col = line7.find("8);").expect("arg2 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":120,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":7,"character":m_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("fn next_multiple_of(a: i64, m: i64) -> i64")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(1));
    }

    #[test]
    fn lsp_for_struct_inlay_hints_missing_field_quickfix_and_sprint25_docs() {
        // 1. Inlay hints on `for Struct { mut items, label: title, .. } in jobs` + hover & signatureHelp
        let uri = "file:///sprint25_demo.nex";
        let src = "\
struct Job {
    items: i64,
    label: String,
    batch: i64,
}

fn demo(jobs: List<Job>) -> i64 {
    let mut acc = 0;
    for Job { mut items, label: title, .. } in jobs {
        items = div_ceil(items, 4) + div_floor(items, 4) + sar(items, 1);
        let _c1 = checked_shl(items, 2);
        let _c2 = checked_shr(items, 1);
        let _h = f64_sinh(0.0) + f64_cosh(0.0) + f64_tanh(0.0);
        let _sf = str_common_suffix(title, \"_job\");
        let _js = str_escape_json(\"ok\");
        let _mx = list_argmax_i64([1, 5, 2]);
        let _mn = list_argmin_i64([1, 5, 2]);
        let _mf = map_filter_min_i64(map { \"a\": 10 }, 5);
        let _ew = bytes_ends_with_hex(bytes_from_hex(\"cafe\"), \"fe\");
        let _xr = bytes_xor_hex(bytes_from_hex(\"cafe\"), \"ff\");
        acc = acc + items;
    }
    return acc;
}

app TraceMini {
    state sel: i64 = 0;
    view {
        command_palette(\"Cmds\", [\"Run|Ctrl+1\"], sel, \"cmd_\");
        flamegraph(\"CPU\", [\"0|main|100\"]);
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":6,"character":0},"end":{"line":12,"character":0}}
            }
        }));
        let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(8) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `items` in for-struct, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(8) && h["label"] == json!(": String")),
            "expected `: String` hint for `title` in for-struct, got {h_arr:?}"
        );

        for (line_idx, needle, expect_sub) in [
            (9usize, "div_ceil", "div_ceil(a: i64, b: i64)"),
            (9, "div_floor", "div_floor(a: i64, b: i64)"),
            (9, "sar", "sar(a: i64, shift: i64)"),
            (10, "checked_shl", "checked_shl(a: i64, shift: i64)"),
            (11, "checked_shr", "checked_shr(a: i64, shift: i64)"),
            (12, "f64_sinh", "f64_sinh(x: f64)"),
            (13, "str_common_suffix", "str_common_suffix("),
            (14, "str_escape_json", "str_escape_json("),
            (15, "list_argmax_i64", "list_argmax_i64("),
            (16, "list_argmin_i64", "list_argmin_i64("),
            (17, "map_filter_min_i64", "map_filter_min_i64("),
            (18, "bytes_ends_with_hex", "bytes_ends_with_hex("),
            (19, "bytes_xor_hex", "bytes_xor_hex("),
            (28, "command_palette", "command_palette("),
            (29, "flamegraph", "flamegraph("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":70 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line28 = src.lines().nth(28).expect("line 28");
        let sel_col = line28.find("sel,").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":28,"character":sel_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("command_palette(title: String, items: List<String>, selected: i64, action_prefix: String)")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

        // 2. Missing-field quick-fix `codeAction` inserting `, ..` in `for Job { items } in jobs`
        let qf_uri = "file:///sprint25_qf.nex";
        let qf_src = "\
struct Job {
    items: i64,
    batch: i64,
}
let jobs: List<Job> = [Job { items: 4, batch: 2 }];
for Job { items } in jobs {
    print(items);
}
";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":qf_uri,"languageId":"nexary","version":1,"text":qf_src}}
        }));
        let ca = server.handle_message(&json!({
            "jsonrpc":"2.0","id":140,"method":"textDocument/codeAction",
            "params":{
                "textDocument":{"uri":qf_uri},
                "range":{"start":{"line":5,"character":0},"end":{"line":5,"character":25}},
                "context":{"diagnostics":[]}
            }
        }));
        let actions = ca[0]["result"].as_array().expect("codeAction array");
        let rest_fix = actions
            .iter()
            .find(|a| a["title"] == json!("Añadir '..' al patrón de struct"))
            .expect("expected missing-field '..' quickfix");
        assert_eq!(rest_fix["isPreferred"], json!(true));
        let edit = &rest_fix["edit"]["changes"][qf_uri][0];
        assert_eq!(edit["newText"], json!(", .."));
        assert_eq!(edit["range"]["start"]["line"], json!(5));
        let expected_col = "for Job { items".len() as u64;
        assert_eq!(edit["range"]["start"]["character"], json!(expected_col));
    }

    #[test]
    fn lsp_param_struct_inlay_hints_match_wildcard_quickfix_and_sprint26_docs() {
        // 1. Inlay hints on destructured struct function parameter `fn score(Item { mut flags, name: tag, .. }: Item)`
        let uri = "file:///sprint26_demo.nex";
        let src = "\
struct Item {
    flags: i64,
    name: String,
    cost: i64,
}

fn score(Item { mut flags, name: tag, .. }: Item) -> i64 {
    flags = bit_set(flags, 2);
    let b = bit_get(flags, 2);
    let c = bit_clear(flags, 0);
    let _p = checked_pow(2, 8);
    let _h = f64_asinh(0.0) + f64_acosh(1.0) + f64_atanh(0.0);
    let _in = str_indent_lines(tag, \"  \");
    let _de = str_dedent_lines(\"  ok\");
    let _md = list_median_i64([3, 1, 2]);
    let _wm = list_window_max_i64([1, 4, 2], 2);
    let _mf = map_filter_max_i64(map { \"a\": 10 }, 20);
    let _tz = bytes_trim_zero_prefix(bytes_from_hex(\"00ab\"));
    let _cr = bytes_crc32(bytes_from_str(\"123456789\"));
    return b + c;
}

app BoardMini {
    state sel: i64 = 0;
    view {
        kanban_board(\"Board\", [\"TODO|A;B\"]);
        alert_feed(\"Alerts\", [\"CRIT|Down\"], sel, \"alrt_\");
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":5,"character":0},"end":{"line":9,"character":0}}
            }
        }));
        let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `flags` in param-struct, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": String")),
            "expected `: String` hint for `tag` in param-struct, got {h_arr:?}"
        );

        for (line_idx, needle, expect_sub) in [
            (7usize, "bit_set", "bit_set(a: i64, idx: i64)"),
            (8, "bit_get", "bit_get(a: i64, idx: i64)"),
            (9, "bit_clear", "bit_clear(a: i64, idx: i64)"),
            (10, "checked_pow", "checked_pow(base: i64, exp: i64)"),
            (11, "f64_asinh", "f64_asinh(x: f64)"),
            (12, "str_indent_lines", "str_indent_lines("),
            (13, "str_dedent_lines", "str_dedent_lines("),
            (14, "list_median_i64", "list_median_i64("),
            (15, "list_window_max_i64", "list_window_max_i64("),
            (16, "map_filter_max_i64", "map_filter_max_i64("),
            (17, "bytes_trim_zero_prefix", "bytes_trim_zero_prefix("),
            (18, "bytes_crc32", "bytes_crc32("),
            (25, "kanban_board", "kanban_board("),
            (26, "alert_feed", "alert_feed("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":70 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line26 = src.lines().nth(26).expect("line 26");
        let sel_col = line26.find("sel,").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":26,"character":sel_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("alert_feed(title: String, alerts: List<String>, selected: i64, action_prefix: String)")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

        // 2. Non-exhaustive match quick-fix `codeAction` inserting `_ => {}`
        let mf_uri = "file:///sprint26_match_qf.nex";
        let mf_src = "\
let x = 2;
match x {
    1 => { print(1); }
}
";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":mf_uri,"languageId":"nexary","version":1,"text":mf_src}}
        }));
        let ca = server.handle_message(&json!({
            "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
            "params":{
                "textDocument":{"uri":mf_uri},
                "range":{"start":{"line":1,"character":0},"end":{"line":3,"character":1}},
                "context":{"diagnostics":[]}
            }
        }));
        let actions = ca[0]["result"].as_array().expect("codeAction array");
        let match_fix = actions
            .iter()
            .find(|a| a["title"] == json!("Añadir brazo '_ => {}' al match"))
            .expect("expected non-exhaustive match wildcard quickfix");
        assert_eq!(match_fix["isPreferred"], json!(true));
        let edit = &match_fix["edit"]["changes"][mf_uri][0];
        assert_eq!(edit["newText"], json!("    _ => {}\n"));
        assert_eq!(edit["range"]["start"]["line"], json!(3));
        assert_eq!(edit["range"]["start"]["character"], json!(0));
    }

    #[test]
    fn lsp_param_tuple_inlay_hints_missing_return_quickfix_and_sprint27_docs() {
        // 1. Inlay hints on destructured tuple function parameter + Sprint 27 hover & signatureHelp
        let uri = "file:///sprint27_demo.nex";
        let src = "\
fn pair_score((mut count, tag): (i64, String)) -> i64 {
    count = bit_toggle(count, 2);
    let m = bit_mask(4);
    let ex = bit_extract(count, 0, 4);
    let sp = saturating_pow(2, 10);
    let _e = f64_exp_m1(0.0) + f64_ln_1p(0.0) + f64_atan(0.0);
    let _s1 = str_strip_ansi(tag);
    let _s2 = str_pad_center(\"hi\", 6, \"-\");
    let _wm = list_window_min_i64([4, 2, 5], 2);
    let _p = list_percentile_i64([10, 20, 30], 50);
    let _mf = map_filter_keys_suffix(map { \"a.nex\": \"1\" }, \".nex\");
    let _bt = bytes_trim_zero_suffix(bytes_from_hex(\"aa00\"));
    let _ad = bytes_adler32(bytes_from_str(\"Wikipedia\"));
    return m + ex + sp;
}

app RoadmapMini {
    state sel: i64 = 0;
    view {
        gantt_chart(\"Plan\", [\"Core|0|40|DONE\"]);
        checklist(\"Gates\", [\"DONE|Parity\"], sel, \"chk_\");
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        let hints = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
            "params":{
                "textDocument":{"uri":uri},
                "range":{"start":{"line":0,"character":0},"end":{"line":3,"character":0}}
            }
        }));
        let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(0) && h["label"] == json!(": i64")),
            "expected `: i64` hint for `count` in param-tuple, got {h_arr:?}"
        );
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(0) && h["label"] == json!(": String")),
            "expected `: String` hint for `tag` in param-tuple, got {h_arr:?}"
        );

        for (line_idx, needle, expect_sub) in [
            (1usize, "bit_toggle", "bit_toggle(a: i64, idx: i64)"),
            (2, "bit_mask", "bit_mask(n: i64)"),
            (
                3,
                "bit_extract",
                "bit_extract(x: i64, offset: i64, width: i64)",
            ),
            (4, "saturating_pow", "saturating_pow(base: i64, exp: i64)"),
            (5, "f64_exp_m1", "f64_exp_m1(x: f64)"),
            (6, "str_strip_ansi", "str_strip_ansi("),
            (7, "str_pad_center", "str_pad_center("),
            (8, "list_window_min_i64", "list_window_min_i64("),
            (9, "list_percentile_i64", "list_percentile_i64("),
            (10, "map_filter_keys_suffix", "map_filter_keys_suffix("),
            (11, "bytes_trim_zero_suffix", "bytes_trim_zero_suffix("),
            (12, "bytes_adler32", "bytes_adler32("),
            (19, "gantt_chart", "gantt_chart("),
            (20, "checklist", "checklist("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":70 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        let line20 = src.lines().nth(20).expect("line 20");
        let sel_col = line20.find("sel,").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":20,"character":sel_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("checklist(title: String, items: List<String>, selected: i64, action_prefix: String)")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

        // 2. Missing-return preferred quick-fix `codeAction` inserting `return 0;`
        let mr_uri = "file:///sprint27_missing_ret.nex";
        let mr_src = "\
fn compute(x: i64) -> i64 {
    let y = x + 1;
}
";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":mr_uri,"languageId":"nexary","version":1,"text":mr_src}}
        }));
        let ca = server.handle_message(&json!({
            "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
            "params":{
                "textDocument":{"uri":mr_uri},
                "range":{"start":{"line":0,"character":0},"end":{"line":2,"character":1}},
                "context":{"diagnostics":[]}
            }
        }));
        let actions = ca[0]["result"].as_array().expect("codeAction array");
        let ret_fix = actions
            .iter()
            .find(|a| a["title"] == json!("Añadir 'return 0;' a la función"))
            .expect("expected missing return quickfix");
        assert_eq!(ret_fix["isPreferred"], json!(true));
        let edit = &ret_fix["edit"]["changes"][mr_uri][0];
        assert_eq!(edit["newText"], json!("    return 0;\n"));
        assert_eq!(edit["range"]["start"]["line"], json!(2));
        assert_eq!(edit["range"]["start"]["character"], json!(0));
    }

    #[test]
    fn lsp_bitwise_assign_tokens_inout_quickfix_and_sprint28_docs() {
        let uri = "file:///sprint28_demo.nex";
        let src = "\
fn demo(a: i64) -> i64 {
    let mut x = a;
    x |= 3;
    x &= 255;
    x ^= 5;
    x <<= 2;
    x >>= 1;
    let r = bit_replace(x, 0, 4, 9);
    let w = wrapping_pow(2, 10);
    let _f = f64_mul_add(2.0, 3.0, 1.0);
    let _sp = f64_is_sign_positive(0.0) && f64_is_sign_negative(-0.0);
    let _sl = str_slugify(\"NEXARY v28\");
    let _lv = str_levenshtein(\"ab\", \"ac\");
    let _rl = list_rotate_left_i64([1, 2, 3], 1);
    let _dt = list_dot_i64([1, 2], [3, 4]);
    let _mp = map_pick_keys_str(map { \"a\": \"1\" }, [\"a\"]);
    let _u8 = bytes_is_utf8(bytes_from_str(\"ok\"));
    let _fnv = bytes_fnv1a_64(bytes_from_str(\"foobar\"));
    return r + w;
}

app LabMini {
    state sel: i64 = 0;
    view {
        spark_bar(\"Load\", [\"HDR|80|ok\"]);
        step_log(\"Log\", [\"PASS|Decode|2ms\"], sel, \"stp_\");
    }
}
";
        let mut server = LspServer::new();
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
        }));

        // 1. semanticTokens/full marks `|=`, `&=`, `^=` (len 2) and `<<=`, `>>=` (len 3) as TOK_OPERATOR (7)
        let st = server.handle_message(&json!({
            "jsonrpc":"2.0","id":2,"method":"textDocument/semanticTokens/full",
            "params":{"textDocument":{"uri":uri}}
        }));
        let data = st[0]["result"]["data"]
            .as_array()
            .expect("semanticTokens data");
        let mut decoded = Vec::new();
        let mut cur_line = 0u64;
        let mut cur_col = 0u64;
        for chunk in data.chunks(5) {
            let dl = chunk[0].as_u64().unwrap_or(0);
            let dc = chunk[1].as_u64().unwrap_or(0);
            let len = chunk[2].as_u64().unwrap_or(0);
            let ty = chunk[3].as_u64().unwrap_or(0);
            if dl > 0 {
                cur_line += dl;
                cur_col = dc;
            } else {
                cur_col += dc;
            }
            decoded.push((cur_line, cur_col, len, ty));
        }
        assert!(decoded
            .iter()
            .any(|&(l, _, len, ty)| l == 2 && len == 2 && ty == 7));
        assert!(decoded
            .iter()
            .any(|&(l, _, len, ty)| l == 3 && len == 2 && ty == 7));
        assert!(decoded
            .iter()
            .any(|&(l, _, len, ty)| l == 4 && len == 2 && ty == 7));
        assert!(decoded
            .iter()
            .any(|&(l, _, len, ty)| l == 5 && len == 3 && ty == 7));
        assert!(decoded
            .iter()
            .any(|&(l, _, len, ty)| l == 6 && len == 3 && ty == 7));

        // 2. Hover docs on Sprint 28 builtins & Canvas UI widgets
        for (line_idx, needle, expect_sub) in [
            (
                7usize,
                "bit_replace",
                "bit_replace(x: i64, offset: i64, width: i64, val: i64)",
            ),
            (8, "wrapping_pow", "wrapping_pow(base: i64, exp: i64)"),
            (9, "f64_mul_add", "f64_mul_add(a: f64, b: f64, c: f64)"),
            (10, "f64_is_sign_positive", "f64_is_sign_positive(x: f64)"),
            (11, "str_slugify", "str_slugify("),
            (12, "str_levenshtein", "str_levenshtein("),
            (13, "list_rotate_left_i64", "list_rotate_left_i64("),
            (14, "list_dot_i64", "list_dot_i64("),
            (15, "map_pick_keys_str", "map_pick_keys_str("),
            (16, "bytes_is_utf8", "bytes_is_utf8("),
            (17, "bytes_fnv1a_64", "bytes_fnv1a_64("),
            (24, "spark_bar", "spark_bar("),
            (25, "step_log", "step_log("),
        ] {
            let line = src.lines().nth(line_idx).expect("line");
            let col = line.find(needle).expect("needle col");
            let h = server.handle_message(&json!({
                "jsonrpc":"2.0","id":70 + line_idx,"method":"textDocument/hover",
                "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
            }));
            assert!(
                h[0]["result"]["contents"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .contains(expect_sub),
                "hover for {needle} must contain {expect_sub}"
            );
        }

        // 3. signatureHelp on `step_log`
        let line25 = src.lines().nth(25).expect("line 25");
        let sel_col = line25.find("sel,").expect("arg3 col");
        let sig = server.handle_message(&json!({
            "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
            "params":{"textDocument":{"uri":uri},"position":{"line":25,"character":sel_col}}
        }));
        assert_eq!(
            sig[0]["result"]["signatures"][0]["label"],
            json!("step_log(title: String, steps: List<String>, selected: i64, action_prefix: String)")
        );
        assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

        // 4. Missing `inout` preferred quick-fix `codeAction` inserting `"inout "` before arg
        let io_uri = "file:///sprint28_inout_qf.nex";
        let io_src = "\
fn bump(inout x: i64) {
    x += 1;
}
let mut n = 5;
bump(n);
";
        let _ = server.handle_message(&json!({
            "jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":io_uri,"languageId":"nexary","version":1,"text":io_src}}
        }));
        let ca = server.handle_message(&json!({
            "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
            "params":{
                "textDocument":{"uri":io_uri},
                "range":{"start":{"line":4,"character":0},"end":{"line":4,"character":8}},
                "context":{"diagnostics":[]}
            }
        }));
        let actions = ca[0]["result"].as_array().expect("codeAction array");
        let io_fix = actions
            .iter()
            .find(|a| a["title"] == json!("Insertar 'inout ' antes del argumento"))
            .expect("expected missing inout quickfix");
        assert_eq!(io_fix["isPreferred"], json!(true));
        let edit = &io_fix["edit"]["changes"][io_uri][0];
        assert_eq!(edit["newText"], json!("inout "));
        assert_eq!(edit["range"]["start"]["line"], json!(4));
        assert_eq!(edit["range"]["start"]["character"], json!(5));
    }
}
