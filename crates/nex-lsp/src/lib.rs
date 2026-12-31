#![forbid(unsafe_code)]

//! `nex-lsp`: Servidor Language Server Protocol (JSON-RPC 2.0 sobre stdio, NX-023).
//! Provee diagnósticos en vivo (`NX100`–`NX600`), hover de tipos/efectos/stdlib, autocompletado,
//! go-to-definition, referencias (`references`), renombrado seguro (`rename`), pistas de tipo
//! (`inlayHint`), símbolos de documento (`documentSymbol`), acciones rápidas (`codeAction`)
//! y formateo canónico.

mod docs;

use nex_mir::lower_and_check;
use nex_sema::{analyze, HirProgram, TypeId};
use nex_syntax::{
    format_source, parse, resolve_import_path, Block, Diagnostic, Expr, ExprKind, FnDecl, Pattern,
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

        if let Some(doc) = docs::builtin_hover_doc(&word) {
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
                        .map(|(n, t)| format!("  {n}: {}", format_hir_type(*t, &hir)))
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
                            Some(p) => format!("  {}({})", v.name, format_hir_type(p, &hir)),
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
                        .map(|s| format!("  state {}: {}", s.name, format_hir_type(s.ty, &hir)))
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
        let mut items: Vec<Value> = docs::BUILTIN_COMPLETIONS
            .iter()
            .copied()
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
                            "detail": format!("-> {}", format_hir_type(f.return_type, &hir))
                        }));
                    }
                    for s in &hir.symbols {
                        items.push(json!({
                            "label": s.name,
                            "kind": 6,
                            "detail": format_hir_type(s.ty, &hir)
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
        if is_reserved_keyword(&word) || docs::builtin_hover_doc(&word).is_some() {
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
        if is_reserved_keyword(&word) || docs::builtin_hover_doc(&word).is_some() {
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
        if !is_valid_rename_ident(&word) || docs::builtin_hover_doc(&word).is_some() {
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
                if let Some(after) = d.message.split("identificador duplicado '").nth(1) {
                    if let Some(dup) = after.split('\'').next() {
                        if !dup.is_empty() && dup != "_" {
                            if let Some((line_idx, start_col, end_col)) =
                                find_duplicate_binding_range(src, d.span.line, dup)
                            {
                                actions.push(json!({
                                    "title": format!("Reemplazar enlace duplicado '{dup}' por '_'"),
                                    "kind": "quickfix",
                                    "isPreferred": true,
                                    "edit": {
                                        "changes": {
                                            uri: [{
                                                "range": {
                                                    "start": { "line": line_idx, "character": start_col },
                                                    "end": { "line": line_idx, "character": end_col }
                                                },
                                                "newText": "_"
                                            }]
                                        }
                                    }
                                }));
                            }
                        }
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
                if d.message.contains("espera enlace de datos") {
                    if let Some(ev_name) = d.message.split('\'').nth(1) {
                        if let Some((_, var_name)) = ev_name.split_once("::") {
                            if !var_name.is_empty() {
                                if let Some((ins_line, ins_col)) = find_enum_variant_end_col(
                                    src,
                                    d.span.line,
                                    d.span.col,
                                    ev_name,
                                    var_name,
                                ) {
                                    actions.push(json!({
                                        "title": format!("Añadir enlace '(_)' a la variante '{ev_name}'"),
                                        "kind": "quickfix",
                                        "isPreferred": true,
                                        "edit": {
                                            "changes": {
                                                uri: [{
                                                    "range": {
                                                        "start": { "line": ins_line, "character": ins_col },
                                                        "end": { "line": ins_line, "character": ins_col }
                                                    },
                                                    "newText": "(_)"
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
                    .contains("debe divergir (return, break o continue)")
                {
                    if let Some((ins_line, ins_col, insert_text)) =
                        find_let_else_return_insert(src, d.span.line, d.span.col)
                    {
                        actions.push(json!({
                            "title": "Añadir 'return 0;' al bloque 'else'",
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
            if matches!(d.code.as_str(), "NX100" | "NX200")
                && d.message
                    .contains("'else' en expresión condicional 'if let'")
            {
                if let Some((ins_line, ins_col)) = find_if_let_else_insert(src, d.span) {
                    actions.push(json!({
                        "title": "Añadir ' else { 0 }' a la expresión 'if let'",
                        "kind": "quickfix",
                        "isPreferred": true,
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": {
                                        "start": { "line": ins_line, "character": ins_col },
                                        "end": { "line": ins_line, "character": ins_col }
                                    },
                                    "newText": " else { 0 }"
                                }]
                            }
                        }
                    }));
                }
            }
            if matches!(d.code.as_str(), "NX100" | "NX200")
                && d.message
                    .contains("matches(expr, patrón) requiere una coma seguida de un patrón")
            {
                if let Some((ins_line, ins_col)) =
                    find_call_missing_arg_insert(src, d.span, "matches")
                {
                    actions.push(json!({
                        "title": "Añadir ', _' a matches(...)",
                        "kind": "quickfix",
                        "isPreferred": true,
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": {
                                        "start": { "line": ins_line, "character": ins_col },
                                        "end": { "line": ins_line, "character": ins_col }
                                    },
                                    "newText": ", _"
                                }]
                            }
                        }
                    }));
                }
            }
            if matches!(d.code.as_str(), "NX100" | "NX200")
                && d.message.contains(
                    "assert_ne(a, b) requiere exactamente dos argumentos separados por ','",
                )
            {
                if let Some((ins_line, ins_col)) =
                    find_call_missing_arg_insert(src, d.span, "assert_ne")
                {
                    actions.push(json!({
                        "title": "Añadir ', 0' a assert_ne(...)",
                        "kind": "quickfix",
                        "isPreferred": true,
                        "edit": {
                            "changes": {
                                uri: [{
                                    "range": {
                                        "start": { "line": ins_line, "character": ins_col },
                                        "end": { "line": ins_line, "character": ins_col }
                                    },
                                    "newText": ", 0"
                                }]
                            }
                        }
                    }));
                }
            }
        }

        if let Ok(formatted) = parse(src).and_then(|ast| format_source(src, &ast)) {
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
        let formatted = format_source(src, &ast).ok()?;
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
                        let prefix = if p.is_inout {
                            "inout "
                        } else if p.is_ref {
                            "ref "
                        } else {
                            ""
                        };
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
        let (label, doc, param_labels) = docs::builtin_signature_info(&callee)?;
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
        TypeId::U8 => "u8".to_string(),
        TypeId::U16 => "u16".to_string(),
        TypeId::U32 => "u32".to_string(),
        TypeId::U64 => "u64".to_string(),
        TypeId::I8 => "i8".to_string(),
        TypeId::I16 => "i16".to_string(),
        TypeId::I32 => "i32".to_string(),
        TypeId::F32 => "f32".to_string(),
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
            | "async"
            | "await"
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
            | "assert_ne"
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

fn should_collect_match_arm_pattern(pat: &Pattern) -> bool {
    matches!(pat, Pattern::Struct { .. })
        || matches!(
            pat,
            Pattern::EnumVariant {
                bind: Some(inner),
                ..
            } if matches!(inner.as_ref(), Pattern::Tuple(_) | Pattern::Struct { .. })
        )
}

fn collect_unannotated_pattern_binds(pat: &Pattern, span: Span, out: &mut Vec<(String, Span)>) {
    match pat {
        Pattern::Some(inner)
        | Pattern::Ok(inner)
        | Pattern::Err(inner)
        | Pattern::EnumVariant {
            bind: Some(inner), ..
        } => {
            collect_unannotated_pattern_binds(inner, span, out);
        }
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
                if should_collect_match_arm_pattern(&arm.pattern) {
                    collect_unannotated_pattern_binds(&arm.pattern, arm.span, out);
                }
                if let Some(guard) = &arm.guard {
                    collect_unannotated_lets_expr(guard, out);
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
        ExprKind::IfLetExpr {
            pattern,
            expr: scrutinee,
            then_expr,
            else_expr,
        } => {
            collect_unannotated_pattern_binds(pattern, expr.span, out);
            collect_unannotated_lets_expr(scrutinee, out);
            collect_unannotated_lets_expr(then_expr, out);
            collect_unannotated_lets_expr(else_expr, out);
        }
        ExprKind::Matches {
            expr: scrutinee,
            pattern,
            guard,
        } => {
            collect_unannotated_lets_expr(scrutinee, out);
            collect_unannotated_pattern_binds(pattern, expr.span, out);
            if let Some(g) = guard {
                collect_unannotated_lets_expr(g, out);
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
        | ExprKind::Await(operand)
        | ExprKind::FieldAccess {
            target: operand, ..
        }
        | ExprKind::Closure { body: operand, .. } => collect_unannotated_lets_expr(operand, out),
        ExprKind::Binary { left, right, .. }
        | ExprKind::Index {
            target: left,
            index: right,
        }
        | ExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_unannotated_lets_expr(left, out);
            collect_unannotated_lets_expr(right, out);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                collect_unannotated_lets_expr(a, out);
            }
        }
        ExprKind::MethodCall { receiver, args, .. } => {
            collect_unannotated_lets_expr(receiver, out);
            for a in args {
                collect_unannotated_lets_expr(a, out);
            }
        }
        ExprKind::ListLit(xs) | ExprKind::TupleLit(xs) => {
            for x in xs {
                collect_unannotated_lets_expr(x, out);
            }
        }
        ExprKind::MapLit(pairs) => {
            for (k, v) in pairs {
                collect_unannotated_lets_expr(k, out);
                collect_unannotated_lets_expr(v, out);
            }
        }
        ExprKind::StructInit { fields, .. } => {
            for (_, v) in fields {
                collect_unannotated_lets_expr(v, out);
            }
        }
        ExprKind::EnumVariant { payload, .. } => {
            if let Some(p) = payload {
                collect_unannotated_lets_expr(p, out);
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
            StmtKind::LetElse {
                pattern,
                expr,
                else_block,
            } => {
                collect_unannotated_pattern_binds(pattern, stmt.span, out);
                collect_unannotated_lets_expr(expr, out);
                collect_unannotated_lets_block(else_block, out);
            }
            StmtKind::LetStruct { fields, expr, .. } => {
                for (_, _, bname) in fields {
                    if bname != "_" {
                        out.push((bname.clone(), stmt.span));
                    }
                }
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::Assign { expr, .. }
            | StmtKind::FieldAssign { expr, .. }
            | StmtKind::Print(expr)
            | StmtKind::Assert(expr)
            | StmtKind::Return(Some(expr))
            | StmtKind::Expr(expr) => {
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::IndexAssign { index, expr, .. } => {
                collect_unannotated_lets_expr(index, out);
                collect_unannotated_lets_expr(expr, out);
            }
            StmtKind::AssertEq { left, right } | StmtKind::AssertNe { left, right } => {
                collect_unannotated_lets_expr(left, out);
                collect_unannotated_lets_expr(right, out);
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                collect_unannotated_lets_expr(cond, out);
                collect_unannotated_lets_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_unannotated_lets_block(eb, out);
                }
            }
            StmtKind::IfLet {
                pattern,
                expr,
                then_block,
                else_block,
            } => {
                collect_unannotated_pattern_binds(pattern, stmt.span, out);
                collect_unannotated_lets_expr(expr, out);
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
            StmtKind::WhileLet {
                pattern,
                expr,
                body,
            } => {
                collect_unannotated_pattern_binds(pattern, stmt.span, out);
                collect_unannotated_lets_expr(expr, out);
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::While { cond, body, .. } => {
                collect_unannotated_lets_expr(cond, out);
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::For { iter, body, .. } => {
                collect_unannotated_lets_expr(iter, out);
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_unannotated_lets_expr(start, out);
                collect_unannotated_lets_expr(end, out);
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::Scope(body) | StmtKind::Spawn(body) => {
                collect_unannotated_lets_block(body, out);
            }
            StmtKind::Match { scrutinee, arms } => {
                collect_unannotated_lets_expr(scrutinee, out);
                for arm in arms {
                    if should_collect_match_arm_pattern(&arm.pattern) {
                        collect_unannotated_pattern_binds(&arm.pattern, arm.span, out);
                    }
                    collect_unannotated_lets_block(&arm.body, out);
                }
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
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
    let mut paren_depth: usize = 0;
    let mut in_braces = false;
    while i < bytes.len() {
        let b = bytes[i];
        if !in_braces && b == b'(' && (saw_let || i == search_from) {
            saw_let = true;
            paren_depth += 1;
            i += 1;
            continue;
        }
        if !in_braces && b == b')' && paren_depth > 0 {
            paren_depth -= 1;
            if paren_depth == 0 {
                return None;
            }
            i += 1;
            continue;
        }
        if b == b'{' {
            in_braces = true;
            i += 1;
            continue;
        }
        if in_braces && b == b'}' {
            in_braces = false;
            if paren_depth == 0 {
                return None;
            }
            i += 1;
            continue;
        }
        if (paren_depth > 0 || in_braces) && b == b'=' {
            return None;
        }
        if is_id_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_id_cont(bytes[i]) {
                i += 1;
            }
            let tok = &line[start..i];
            if !in_braces && line[i..].trim_start().starts_with("::") {
                let ws = line[i..].len() - line[i..].trim_start().len();
                i += ws + 2;
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < bytes.len() && is_id_start(bytes[i]) {
                    while i < bytes.len() && is_id_cont(bytes[i]) {
                        i += 1;
                    }
                }
                if next_non_ws(i) == Some(b'(') {
                    saw_let = true;
                }
                continue;
            }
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
                } else if tok == "matches" && next_non_ws(i) == Some(b'(') {
                    while i < bytes.len() && bytes[i] != b'(' {
                        i += 1;
                    }
                    if i >= bytes.len() {
                        return None;
                    }
                    i += 1;
                    let mut p_depth = 1usize;
                    let mut b_depth = 0usize;
                    let mut c_depth = 0usize;
                    let mut found_comma = false;
                    while i < bytes.len() {
                        let ch = bytes[i];
                        if ch == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                            break;
                        }
                        if ch == b'"' {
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
                        match ch {
                            b'(' => p_depth += 1,
                            b')' => {
                                p_depth -= 1;
                                if p_depth == 0 {
                                    break;
                                }
                            }
                            b'[' => b_depth += 1,
                            b']' => b_depth = b_depth.saturating_sub(1),
                            b'{' => c_depth += 1,
                            b'}' => c_depth = c_depth.saturating_sub(1),
                            b',' if p_depth == 1 && b_depth == 0 && c_depth == 0 => {
                                i += 1;
                                found_comma = true;
                                break;
                            }
                            _ => {}
                        }
                        i += 1;
                    }
                    if !found_comma {
                        return None;
                    }
                    saw_let = true;
                    paren_depth = 1;
                }
            } else if tok == "mut" {
                continue;
            } else if next_non_ws(i) == Some(b'{') {
                // Struct name in `let StructName { ... }`
                continue;
            } else if matches!(tok, "Some" | "Ok" | "Err") && next_non_ws(i) == Some(b'(') {
                // Wrapper constructor in `if let Some((a, b)) = ...` / `while let Ok((a, b)) = ...`
                continue;
            } else if tok == name {
                return Some(line[..i].encode_utf16().count());
            } else if paren_depth == 0 {
                return None;
            }
        } else {
            i += 1;
        }
    }
    None
}

fn find_duplicate_binding_range(
    src: &str,
    line_1based: usize,
    dup: &str,
) -> Option<(u32, u32, u32)> {
    let line_idx = line_1based.saturating_sub(1);
    let line = src.lines().nth(line_idx)?;
    let bytes = line.as_bytes();
    let is_id_start = |b: u8| b.is_ascii_alphabetic() || b == b'_';
    let is_id_cont = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let next_non_ws = |mut idx: usize| -> Option<u8> {
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        bytes.get(idx).copied()
    };
    let mut i = 0usize;
    let mut seen = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            break;
        }
        if b == b'=' || b == b';' {
            break;
        }
        if is_id_start(b) {
            let start = i;
            i += 1;
            while i < bytes.len() && is_id_cont(bytes[i]) {
                i += 1;
            }
            let tok = &line[start..i];
            if tok == dup && next_non_ws(i) != Some(b':') {
                seen += 1;
                if seen == 2 {
                    let start_col = line[..start].encode_utf16().count() as u32;
                    let end_col = line[..i].encode_utf16().count() as u32;
                    return Some((line_idx as u32, start_col, end_col));
                }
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

fn find_fn_missing_return_insert(
    src: &str,
    line_1based: usize,
    col_1based: usize,
    ret_ty: &str,
) -> Option<(&'static str, u32, u32, String)> {
    let default_val = match ret_ty {
        "i64" | "i32" | "i16" | "i8" | "u64" | "u32" | "u16" | "u8" => "0",
        "f64" | "f32" => "0.0",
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

fn find_let_else_return_insert(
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

    let bytes = src.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut open_pos: Option<usize> = None;

    let mut probe = start_byte;
    while probe < bytes.len() && bytes[probe].is_ascii_whitespace() {
        probe += 1;
    }
    if bytes.get(probe) == Some(&b'{') {
        open_pos = Some(probe);
    } else {
        let mut i = start_byte;
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut brace_depth = 0usize;
        let mut in_str = false;
        let mut escape = false;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if escape {
                    escape = false;
                } else if b == b'\\' {
                    escape = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            match b {
                b'(' => paren_depth += 1,
                b')' => paren_depth = paren_depth.saturating_sub(1),
                b'[' => bracket_depth += 1,
                b']' => bracket_depth = bracket_depth.saturating_sub(1),
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                b';' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => break,
                b'e' if paren_depth == 0
                    && bracket_depth == 0
                    && brace_depth == 0
                    && bytes[i..].starts_with(b"else")
                    && (i == 0 || !is_id(bytes[i - 1]))
                    && !bytes.get(i + 4).copied().is_some_and(is_id) =>
                {
                    let mut j = i + 4;
                    while j < bytes.len() {
                        if bytes[j].is_ascii_whitespace() {
                            j += 1;
                        } else if bytes[j] == b'/' && bytes.get(j + 1) == Some(&b'/') {
                            while j < bytes.len() && bytes[j] != b'\n' {
                                j += 1;
                            }
                        } else {
                            break;
                        }
                    }
                    if bytes.get(j) == Some(&b'{') {
                        open_pos = Some(j);
                    }
                    i += 4;
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
    }

    let open_pos = open_pos?;
    let mut depth = 0usize;
    let mut close_pos = None;
    let mut in_str = false;
    let mut escape = false;
    let mut i = open_pos;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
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
        i += 1;
    }
    let close_pos = close_pos?;
    let close_line_start = src[..close_pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let before_close = &src[close_line_start..close_pos];
    if before_close.trim().is_empty() {
        let ins_line = src[..close_line_start]
            .bytes()
            .filter(|&b| b == b'\n')
            .count() as u32;
        Some((ins_line, 0, format!("{before_close}    return 0;\n")))
    } else {
        let prefix = &src[..close_pos];
        let ins_line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
        let ins_col = src[close_line_start..close_pos].encode_utf16().count() as u32;
        let text = if before_close.ends_with(' ') || before_close.ends_with('\t') {
            "return 0; ".to_string()
        } else {
            " return 0; ".to_string()
        };
        Some((ins_line, ins_col, text))
    }
}

fn find_if_let_else_insert(src: &str, span: Span) -> Option<(u32, u32)> {
    let bytes = src.as_bytes();
    let err_byte = if span.start > 0 || (span.line <= 1 && span.col <= 1) {
        span.start.min(bytes.len())
    } else {
        let target_line = span.line.saturating_sub(1);
        let mut line_start = 0usize;
        let mut cur_line = 0usize;
        for (idx, &b) in bytes.iter().enumerate() {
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
        (line_start + span.col.saturating_sub(1)).min(bytes.len())
    };

    let mut back = err_byte;
    while back > 0 && bytes[back - 1].is_ascii_whitespace() {
        back -= 1;
    }
    let insert_byte = if back > 0 && bytes[back - 1] == b'}' {
        back
    } else {
        let mut i = err_byte;
        let mut saw_eq = false;
        let mut paren_depth = 0usize;
        let mut bracket_depth = 0usize;
        let mut brace_depth = 0usize;
        let mut in_str = false;
        let mut escape = false;
        let mut found_close = None;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if escape {
                    escape = false;
                } else if b == b'\\' {
                    escape = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b == b'"' {
                in_str = true;
                i += 1;
                continue;
            }
            if !saw_eq {
                match b {
                    b'(' => paren_depth += 1,
                    b')' => paren_depth = paren_depth.saturating_sub(1),
                    b'[' => bracket_depth += 1,
                    b']' => bracket_depth = bracket_depth.saturating_sub(1),
                    b'{' => brace_depth += 1,
                    b'}' => brace_depth = brace_depth.saturating_sub(1),
                    b'=' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                        if bytes.get(i + 1) != Some(&b'=') && bytes.get(i + 1) != Some(&b'>') {
                            saw_eq = true;
                        } else {
                            i += 1;
                        }
                    }
                    _ => {}
                }
            } else if b == b'{' {
                brace_depth += 1;
            } else if b == b'}' && brace_depth > 0 {
                brace_depth -= 1;
                if brace_depth == 0 {
                    found_close = Some(i + 1);
                    break;
                }
            }
            i += 1;
        }
        found_close?
    };

    let prefix = &src[..insert_byte];
    let ins_line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
    let last_nl = prefix.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let ins_col = src[last_nl..insert_byte].encode_utf16().count() as u32;
    Some((ins_line, ins_col))
}

fn find_call_missing_arg_insert(src: &str, span: Span, fn_name: &str) -> Option<(u32, u32)> {
    let bytes = src.as_bytes();
    let err_byte = if span.start > 0 || (span.line <= 1 && span.col <= 1) {
        span.start.min(bytes.len())
    } else {
        let target_line = span.line.saturating_sub(1);
        let mut line_start = 0usize;
        let mut cur_line = 0usize;
        for (idx, &b) in bytes.iter().enumerate() {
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
        (line_start + span.col.saturating_sub(1)).min(bytes.len())
    };

    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let insert_byte = if bytes.get(err_byte) == Some(&b')') {
        err_byte
    } else {
        let mut i = err_byte;
        let mut depth = 1usize;
        let name_bytes = fn_name.as_bytes();
        if bytes.get(i..).is_some_and(|s| s.starts_with(name_bytes))
            && (i == 0 || !is_id(bytes[i - 1]))
            && !bytes.get(i + name_bytes.len()).copied().is_some_and(is_id)
        {
            i += name_bytes.len();
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if bytes.get(i) == Some(&b'(') {
                i += 1;
            } else {
                return None;
            }
        } else if bytes.get(i) == Some(&b'(') {
            i += 1;
        }
        let mut in_str = false;
        let mut escape = false;
        let mut found_close = None;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if escape {
                    escape = false;
                } else if b == b'\\' {
                    escape = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b == b'"' {
                in_str = true;
            } else if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 {
                    found_close = Some(i);
                    break;
                }
            }
            i += 1;
        }
        found_close?
    };

    let prefix = &src[..insert_byte];
    let ins_line = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
    let last_nl = prefix.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let ins_col = src[last_nl..insert_byte].encode_utf16().count() as u32;
    Some((ins_line, ins_col))
}

fn find_enum_variant_end_col(
    src: &str,
    line_1based: usize,
    col_1based: usize,
    ev_name: &str,
    var_name: &str,
) -> Option<(u32, u32)> {
    let line_idx = line_1based.saturating_sub(1);
    if let Some(line) = src.lines().nth(line_idx) {
        let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        let bytes = line.as_bytes();
        let find_ev_from = |start_byte: usize| -> Option<(u32, u32)> {
            let mut search = start_byte.min(line.len());
            while let Some(rel) = line[search..].find(ev_name) {
                let pos = search + rel;
                let end = pos + ev_name.len();
                let before_ok = pos == 0 || !is_id(bytes[pos - 1]);
                let after_ok = end >= bytes.len() || !is_id(bytes[end]);
                if before_ok && after_ok {
                    let e_utf16 = line[..end].encode_utf16().count() as u32;
                    return Some((line_idx as u32, e_utf16));
                }
                search = pos + 1;
            }
            None
        };
        let hint_col = col_1based.saturating_sub(1);
        if let Some(res) = find_ev_from(hint_col).or_else(|| find_ev_from(0)) {
            return Some(res);
        }
    }
    find_ident_token_range(src, line_1based, col_1based, var_name)
        .map(|(line, _start, end)| (line, end))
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
            StmtKind::LetElse {
                expr, else_block, ..
            } => {
                collect_calls_in_expr(expr, out);
                collect_calls_in_stmts(&else_block.statements, out);
            }
            StmtKind::IndexAssign { index, expr, .. } => {
                collect_calls_in_expr(index, out);
                collect_calls_in_expr(expr, out);
            }
            StmtKind::AssertEq { left, right } | StmtKind::AssertNe { left, right } => {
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
        | ExprKind::Await(operand)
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
        ExprKind::IfLetExpr {
            expr: scrutinee,
            then_expr,
            else_expr,
            ..
        } => {
            collect_calls_in_expr(scrutinee, out);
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
        ExprKind::Matches {
            expr: scrutinee,
            guard,
            ..
        } => {
            collect_calls_in_expr(scrutinee, out);
            if let Some(g) = guard {
                collect_calls_in_expr(g, out);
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
            StmtKind::LetElse {
                expr, else_block, ..
            } => {
                collect_call_sites_in_expr(expr, out);
                collect_call_sites_in_stmts(&else_block.statements, out);
            }
            StmtKind::IndexAssign { index, expr, .. } => {
                collect_call_sites_in_expr(index, out);
                collect_call_sites_in_expr(expr, out);
            }
            StmtKind::AssertEq { left, right } | StmtKind::AssertNe { left, right } => {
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
        | ExprKind::Await(operand)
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
        ExprKind::IfLetExpr {
            expr: scrutinee,
            then_expr,
            else_expr,
            ..
        } => {
            collect_call_sites_in_expr(scrutinee, out);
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
        ExprKind::Matches {
            expr: scrutinee,
            guard,
            ..
        } => {
            collect_call_sites_in_expr(scrutinee, out);
            if let Some(g) = guard {
                collect_call_sites_in_expr(g, out);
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
            ViewItemKind::MatrixGrid { title, cells } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(cells, out);
            }
            ViewItemKind::ActionBar {
                title,
                actions,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(actions, out);
                collect_call_sites_in_expr(active_idx, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::RangeBar { title, ranges } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(ranges, out);
            }
            ViewItemKind::SegmentControl {
                title,
                segments,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(segments, out);
                collect_call_sites_in_expr(active_idx, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::Candlestick { title, candles } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(candles, out);
            }
            ViewItemKind::RadioGroup {
                title,
                options,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(options, out);
                collect_call_sites_in_expr(active_idx, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::MeterBar { title, meters } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(meters, out);
            }
            ViewItemKind::TabStrip {
                title,
                tabs,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(tabs, out);
                collect_call_sites_in_expr(active_idx, out);
                collect_call_sites_in_expr(action_prefix, out);
            }
            ViewItemKind::DonutChart { title, slices } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(slices, out);
            }
            ViewItemKind::ChipBar {
                title,
                chips,
                active_idx,
                action_prefix,
            } => {
                collect_call_sites_in_expr(title, out);
                collect_call_sites_in_expr(chips, out);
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
                    || (word == "matches" && followed_by_paren)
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
                        | "i32"
                        | "i16"
                        | "i8"
                        | "u64"
                        | "u32"
                        | "u16"
                        | "u8"
                        | "Int"
                        | "f64"
                        | "f32"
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
                        | "Future"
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
mod tests;
