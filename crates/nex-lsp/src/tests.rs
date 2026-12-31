use super::*;
use std::io::Cursor;

fn frame(msg: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_lsp_message(&mut out, msg).expect("frame");
    out
}

/// The temporary directory without links or short names, as the server reports paths.
fn temp_root() -> std::path::PathBuf {
    let dir = std::env::temp_dir();
    fs::canonicalize(&dir).unwrap_or(dir)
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let tmp = temp_root().join(format!("nexary_lsp_ws_test_{}", std::process::id()));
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
    let main_src = "import \"@pkg_a/src/lib.nex\";\nlet result = scale_score(4);\nprint(result);\n";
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    assert!(data.len().is_multiple_of(5) && data.len() >= 10 * 5);

    // Decode 5-tuples back to (line, col, len, type, mods) and check key tokens
    let mut decoded = Vec::new();
    let mut cur_line = 0u64;
    let mut cur_col = 0u64;
    for chunk in data.as_chunks::<5>().0 {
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
    let root = temp_root().join(format!("nexary_lsp_doclink_const_{}", std::process::id()));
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
    let init =
        server.handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}));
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
        .as_chunks::<5>()
        .0
        .iter()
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
    let root = temp_root().join(format!(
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
        json!(
            "alert_feed(title: String, alerts: List<String>, selected: i64, action_prefix: String)"
        )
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
        json!(
            "checklist(title: String, items: List<String>, selected: i64, action_prefix: String)"
        )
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

#[test]
fn lsp_if_while_let_tuple_inlay_hints_dup_binding_quickfix_and_sprint29_docs() {
    let uri = "file:///sprint29_demo.nex";
    let src = "\
fn next_pair(idx: i64) -> Option<(i64, String)> {
    if idx == 0 {
        return Some((7, \"ok\"));
    }
    return None;
}

fn demo() -> i64 {
    let mut acc = 0;
    let mut i = 0;
    while let Some((code, tag)) = next_pair(i) {
        acc += code + len(tag);
        i += 1;
    }
    if let Some((num, label)) = next_pair(0) {
        acc += sign_extend(num, 8) + zero_extend(len(label), 8);
    }
    let _g = gcd_i64(48, 18);
    let _inf = f64_is_infinite(1.0 / 0.0) || f64_is_subnormal(1.0);
    let _cls = f64_classify_str(3.14);
    let _snk = str_camel_to_snake(\"CodecV29\");
    let _cml = str_snake_to_camel(\"codec_v29\");
    let _rr = list_rotate_right_i64([1, 2, 3], 1);
    let _lg = list_gcd_i64([48, 18]);
    let _mo = map_omit_keys_str(map { \"a\": \"1\", \"b\": \"2\" }, [\"b\"]);
    let _b64 = bytes_to_base64(bytes_from_str(\"foobar\"));
    let _dec = bytes_from_base64(_b64);
    return acc;
}

app CodecMini {
    state active: i64 = 0;
    view {
        filter_bar(\"Capas\", [\"All|2\", \"B64|1\"], active, \"flt_\");
        hex_dump(\"Frame\", [\"0000|66 6F 6F|foo\"]);
    }
}
";
    let mut server = LspServer::new();
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));

    // 1. inlayHint emits `: i64` and `: String` for nested tuple bindings in `while let` & `if let`
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":10,"character":0},"end":{"line":16,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(10) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `code` in while-let tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(10) && h["label"] == json!(": String")),
        "expected `: String` hint for `tag` in while-let tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(14) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `num` in if-let tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(14) && h["label"] == json!(": String")),
        "expected `: String` hint for `label` in if-let tuple, got {h_arr:?}"
    );

    // 2. Hover docs on Sprint 29 builtins & Canvas UI widgets
    for (line_idx, needle, expect_sub) in [
        (15usize, "sign_extend", "sign_extend(x: i64, bits: i64)"),
        (15, "zero_extend", "zero_extend(x: i64, bits: i64)"),
        (17, "gcd_i64", "gcd_i64(a: i64, b: i64)"),
        (18, "f64_is_infinite", "f64_is_infinite(x: f64)"),
        (18, "f64_is_subnormal", "f64_is_subnormal(x: f64)"),
        (19, "f64_classify_str", "f64_classify_str(x: f64)"),
        (20, "str_camel_to_snake", "str_camel_to_snake("),
        (21, "str_snake_to_camel", "str_snake_to_camel("),
        (22, "list_rotate_right_i64", "list_rotate_right_i64("),
        (23, "list_gcd_i64", "list_gcd_i64("),
        (24, "map_omit_keys_str", "map_omit_keys_str("),
        (25, "bytes_to_base64", "bytes_to_base64("),
        (26, "bytes_from_base64", "bytes_from_base64("),
        (33, "filter_bar", "filter_bar("),
        (34, "hex_dump", "hex_dump("),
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

    // 3. signatureHelp on `filter_bar`
    let line33 = src.lines().nth(33).expect("line 33");
    let act_col = line33.find("active,").expect("arg3 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":33,"character":act_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!("filter_bar(title: String, filters: List<String>, active_idx: i64, action_prefix: String)")
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

    // 4. Duplicate tuple binding preferred quick-fix `codeAction` replacing 2nd occurrence with `_`
    let dup_uri = "file:///sprint29_dup_qf.nex";
    let dup_src = "\
let opt: Option<(i64, i64)> = Some((1, 2));
if let Some((a, a)) = opt {
    print(a);
}
";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":dup_uri,"languageId":"nexary","version":1,"text":dup_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":dup_uri},
            "range":{"start":{"line":1,"character":0},"end":{"line":1,"character":26}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    let dup_fix = actions
        .iter()
        .find(|a| a["title"] == json!("Reemplazar enlace duplicado 'a' por '_'"))
        .expect("expected duplicate binding quickfix");
    assert_eq!(dup_fix["isPreferred"], json!(true));
    let edit = &dup_fix["edit"]["changes"][dup_uri][0];
    assert_eq!(edit["newText"], json!("_"));
    assert_eq!(edit["range"]["start"]["line"], json!(1));
    assert_eq!(edit["range"]["start"]["character"], json!(16));
    assert_eq!(edit["range"]["end"]["character"], json!(17));
}

#[test]
fn lsp_enum_nested_inlay_hints_missing_payload_quickfix_and_sprint30_docs() {
    let uri = "file:///sprint30_demo.nex";
    let src = "\
enum Event {
    Click((i64, String)),
    Idle,
}

fn demo(ev: Event) -> i64 {
    let mut acc = 0;
    match ev {
        Event::Click((px, tag)) => {
            acc += px + len(tag);
        }
        Event::Idle => {}
    }
    if let Event::Click((ax, label)) = ev {
        acc += ax + len(label);
    }
    let _lcm = lcm_i64(12, 18);
    let _mult = is_multiple_of(36, 12);
    let _l10 = ilog10(1000);
    let _rcp = f64_recip(4.0);
    let _up = f64_next_up(1.0);
    let _dn = f64_next_down(1.0);
    let _num = str_is_numeric(\"42\");
    let _ll = list_lcm_i64([4, 6, 10]);
    let _ls = list_is_sorted_i64([2, 4, 6]);
    let _ms = map_merge_sum_i64(map { \"a\": 1 }, map { \"a\": 2 });
    let _mr = map_rename_key_str(map { \"old\": \"v30\" }, \"old\", \"ver\");
    let _bu = bytes_to_base64url(bytes_from_str(\"subjects?_d\"));
    let _bd = bytes_from_base64url(_bu);
    return acc;
}

app MathMini {
    state active: i64 = 0;
    view {
        matrix_grid(\"Estado\", [\"Core|OK|ok\"]);
        action_bar(\"Acciones\", [\"Run|A\", \"Check|B\"], active, \"act_\");
    }
}
";
    let mut server = LspServer::new();
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));

    // 1. inlayHint emits `: i64` and `: String` for nested Enum::Variant((a, b)) in `match` & `if let`
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":7,"character":0},"end":{"line":16,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(8) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `px` in match Enum::Variant tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(8) && h["label"] == json!(": String")),
        "expected `: String` hint for `tag` in match Enum::Variant tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(13) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `ax` in if-let Enum::Variant tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(13) && h["label"] == json!(": String")),
        "expected `: String` hint for `label` in if-let Enum::Variant tuple, got {h_arr:?}"
    );

    // 2. Hover docs on all 15 Sprint 30 symbols
    for (line_idx, needle, expect_sub) in [
        (16usize, "lcm_i64", "lcm_i64(a: i64, b: i64)"),
        (17, "is_multiple_of", "is_multiple_of(a: i64, b: i64)"),
        (18, "ilog10", "ilog10(x: i64)"),
        (19, "f64_recip", "f64_recip(x: f64)"),
        (20, "f64_next_up", "f64_next_up(x: f64)"),
        (21, "f64_next_down", "f64_next_down(x: f64)"),
        (22, "str_is_numeric", "str_is_numeric(s: String)"),
        (23, "list_lcm_i64", "list_lcm_i64(xs: List<i64>)"),
        (24, "list_is_sorted_i64", "list_is_sorted_i64(xs: List<i64>)"),
        (25, "map_merge_sum_i64", "map_merge_sum_i64("),
        (26, "map_rename_key_str", "map_rename_key_str("),
        (27, "bytes_to_base64url", "bytes_to_base64url(b: Bytes)"),
        (28, "bytes_from_base64url", "bytes_from_base64url(s: String)"),
        (35, "matrix_grid", "matrix_grid(title: String, cells: List<String>)"),
        (36, "action_bar", "action_bar(title: String, actions: List<String>, active_idx: i64, action_prefix: String)"),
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

    // 3. signatureHelp on `action_bar` and `matrix_grid`
    let line36 = src.lines().nth(36).expect("line 36");
    let act_col = line36.find("active,").expect("arg3 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":36,"character":act_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!("action_bar(title: String, actions: List<String>, active_idx: i64, action_prefix: String)")
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

    let line35 = src.lines().nth(35).expect("line 35");
    let cells_col = line35.find("[\"Core").expect("arg2 col");
    let sig2 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":131,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":35,"character":cells_col}}
    }));
    assert_eq!(
        sig2[0]["result"]["signatures"][0]["label"],
        json!("matrix_grid(title: String, cells: List<String>)")
    );
    assert_eq!(sig2[0]["result"]["activeParameter"], json!(1));

    // 4. Completion includes Sprint 30 symbols
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":140,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":16,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "lcm_i64",
        "is_multiple_of",
        "ilog10",
        "f64_recip",
        "f64_next_up",
        "f64_next_down",
        "str_is_numeric",
        "list_lcm_i64",
        "list_is_sorted_i64",
        "map_merge_sum_i64",
        "map_rename_key_str",
        "bytes_to_base64url",
        "bytes_from_base64url",
        "matrix_grid",
        "action_bar",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing {sym}"
        );
    }

    // 5. Missing-payload preferred quick-fix `codeAction` inserting `(_)` after `<Var>`
    let mp_uri = "file:///sprint30_missing_payload_qf.nex";
    let mp_src = "\
enum Event {
    Click((i64, i64)),
    Idle,
}
fn handle(ev: Event) -> i64 {
    match ev {
        Event::Click => { return 1; }
        Event::Idle => { return 0; }
    }
}
";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":mp_uri,"languageId":"nexary","version":1,"text":mp_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":mp_uri},
            "range":{"start":{"line":6,"character":8},"end":{"line":6,"character":20}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    let mp_fix = actions
        .iter()
        .find(|a| a["title"] == json!("Añadir enlace '(_)' a la variante 'Event::Click'"))
        .expect("expected missing payload quickfix");
    assert_eq!(mp_fix["isPreferred"], json!(true));
    let edit = &mp_fix["edit"]["changes"][mp_uri][0];
    assert_eq!(edit["newText"], json!("(_)"));
    assert_eq!(edit["range"]["start"]["line"], json!(6));
    assert_eq!(edit["range"]["start"]["character"], json!(20));
    assert_eq!(edit["range"]["end"]["character"], json!(20));
}

#[test]
fn lsp_let_else_inlay_hints_diverging_quickfix_and_sprint32_docs() {
    let uri = "file:///sprint32_demo.nex";
    let src = "\
fn demo(opt: Option<i64>, pair_opt: Option<(i64, String)>) -> i64 {
    let Some(port) = opt else {
        return -1;
    };
    let Some((code, tag)) = pair_opt else {
        return 0;
    };
    let _ilc = ilog2_ceil(5);
    let _mpc = midpoint_ceil(1, 2);
    let _bp = bit_parity(7);
    let _linv = f64_lerp_inv(0.0, 10.0, 2.5);
    let _sm = f64_smoothstep(0.0, 1.0, 0.5);
    let _nrm = f64_is_normal(1.5);
    let _ham = str_hamming(\"abcd\", \"abxy\");
    let _tw = str_truncate_words(\"alpha beta gamma\", 10);
    let _ss = list_is_strictly_sorted_i64([1, 2, 3]);
    let _uq = list_unique_i64([1, 2, 2, 3]);
    let _mfv = map_filter_values_gt_i64(map { \"a\": 1, \"b\": 5 }, 2);
    let _mdk = map_diff_keys_str(map { \"a\": \"1\", \"b\": \"2\" }, map { \"b\": \"9\" });
    let _bxr = bytes_xor_repeat(bytes_from_str(\"hello\"), bytes_from_str(\"k\"));
    return port + code + len(tag) + _ilc + _mpc + _bp + unwrap_or(_ham, 0) + len(_tw) + len(_uq);
}

app RangeMini {
    state active: i64 = 0;
    view {
        range_bar(\"Latencia\", [\"P50|10|40|ok\", \"P99|40|85|warn\"]);
        segment_control(\"Modo\", [\"CPU|x64\", \"Wasm|mvp\"], active, \"seg_\");
    }
}
";
    let mut server = LspServer::new();
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));

    // 1. inlayHint emits `: i64` and `: String` for `let ... else` bindings
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":0,"character":0},"end":{"line":7,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(1) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `port` in let-else, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(4) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `code` in let-else tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(4) && h["label"] == json!(": String")),
        "expected `: String` hint for `tag` in let-else tuple, got {h_arr:?}"
    );

    // 2. Hover & go-to-definition on `port` bound via `let ... else`
    let line20 = src.lines().nth(20).expect("line 20");
    let port_col = line20.find("port").expect("port col");
    let port_hover = server.handle_message(&json!({
        "jsonrpc":"2.0","id":10,"method":"textDocument/hover",
        "params":{"textDocument":{"uri":uri},"position":{"line":20,"character":port_col}}
    }));
    assert!(
        port_hover[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("let port: i64"),
        "hover on `port` must show `let port: i64`: {:?}",
        port_hover[0]
    );
    let port_def = server.handle_message(&json!({
        "jsonrpc":"2.0","id":11,"method":"textDocument/definition",
        "params":{"textDocument":{"uri":uri},"position":{"line":20,"character":port_col}}
    }));
    assert_eq!(port_def[0]["result"]["range"]["start"]["line"], json!(1));

    // 3. Hover docs on all 15 Sprint 32 symbols
    for (line_idx, needle, expect_sub) in [
        (7usize, "ilog2_ceil", "ilog2_ceil(x: i64)"),
        (8, "midpoint_ceil", "midpoint_ceil(a: i64, b: i64)"),
        (9, "bit_parity", "bit_parity(x: i64)"),
        (10, "f64_lerp_inv", "f64_lerp_inv(a: f64, b: f64, v: f64)"),
        (11, "f64_smoothstep", "f64_smoothstep(edge0: f64, edge1: f64, x: f64)"),
        (12, "f64_is_normal", "f64_is_normal(x: f64)"),
        (13, "str_hamming", "str_hamming(a: String, b: String)"),
        (14, "str_truncate_words", "str_truncate_words(s: String, max_words: i64)"),
        (15, "list_is_strictly_sorted_i64", "list_is_strictly_sorted_i64(xs: List<i64>)"),
        (16, "list_unique_i64", "list_unique_i64(xs: List<i64>)"),
        (17, "map_filter_values_gt_i64", "map_filter_values_gt_i64("),
        (18, "map_diff_keys_str", "map_diff_keys_str("),
        (19, "bytes_xor_repeat", "bytes_xor_repeat(data: Bytes, key: Bytes)"),
        (26, "range_bar", "range_bar(title: String, ranges: List<String>)"),
        (27, "segment_control", "segment_control(title: String, segments: List<String>, active_idx: i64, action_prefix: String)"),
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

    // 4. signatureHelp on `segment_control` and `range_bar`
    let line27 = src.lines().nth(27).expect("line 27");
    let seg_col = line27.find("active,").expect("arg3 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":27,"character":seg_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!("segment_control(title: String, segments: List<String>, active_idx: i64, action_prefix: String)")
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

    let line26 = src.lines().nth(26).expect("line 26");
    let rng_col = line26.find("[\"P50").expect("arg2 col");
    let sig2 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":131,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":26,"character":rng_col}}
    }));
    assert_eq!(
        sig2[0]["result"]["signatures"][0]["label"],
        json!("range_bar(title: String, ranges: List<String>)")
    );
    assert_eq!(sig2[0]["result"]["activeParameter"], json!(1));

    // 5. Completion includes all 15 Sprint 32 symbols
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":140,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":7,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "ilog2_ceil",
        "midpoint_ceil",
        "bit_parity",
        "f64_lerp_inv",
        "f64_smoothstep",
        "f64_is_normal",
        "str_hamming",
        "str_truncate_words",
        "list_is_strictly_sorted_i64",
        "list_unique_i64",
        "map_filter_values_gt_i64",
        "map_diff_keys_str",
        "bytes_xor_repeat",
        "range_bar",
        "segment_control",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing {sym}"
        );
    }

    // 6. Non-diverging `let ... else` preferred NX300 quick-fix `codeAction`
    let bad_uri = "file:///sprint32_let_else_qf.nex";
    let bad_src = "\
fn bad_let_else(opt: Option<i64>) -> i64 {
    let Some(v) = opt else {
        let ignored = 1;
    };
    return 0;
}
";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":bad_uri,"languageId":"nexary","version":1,"text":bad_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":bad_uri},
            "range":{"start":{"line":1,"character":4},"end":{"line":3,"character":6}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    let le_fix = actions
        .iter()
        .find(|a| a["title"] == json!("Añadir 'return 0;' al bloque 'else'"))
        .expect("expected let-else diverging quickfix");
    assert_eq!(le_fix["isPreferred"], json!(true));
    let edit = &le_fix["edit"]["changes"][bad_uri][0];
    assert_eq!(edit["newText"], json!("        return 0;\n"));
    assert_eq!(edit["range"]["start"]["line"], json!(3));
    assert_eq!(edit["range"]["start"]["character"], json!(0));
    assert_eq!(edit["range"]["end"]["character"], json!(0));
}

#[test]
fn lsp_if_let_expr_inlay_hints_missing_else_quickfix_and_sprint33_docs() {
    let uri = "file:///sprint33_demo.nex";
    let src = "\
fn bump_val(n: i64) -> i64 {
    return n + 1;
}

fn demo(opt: Option<i64>, pair_opt: Option<(i64, String)>) -> i64 {
    let base = if let Some(val) = opt { bump_val(val) } else { 0 };
    let bonus = if let Some((code, tag)) = pair_opt {
        code + len(tag)
    } else {
        0
    };
    let _bes = bit_extract_signed(-16, 0, 8);
    let _p2 = is_pow2_or_zero(16);
    let _cma = checked_mul_add(3, 4, 5);
    let _hyp = f64_hypot(3.0, 4.0);
    let _l1p = f64_log1p(0.5);
    let _em1 = f64_expm1(0.5);
    let _aln = str_is_ascii_alnum(\"Nex33\");
    let _csp = str_collapse_spaces(\"a   b\");
    let _cgt = list_count_gt_i64([1, 5, 8], 4);
    let _zsm = list_zip_sum_i64([1, 2], [3, 4]);
    let _mik = map_intersect_keys_str(map { \"a\": \"1\", \"b\": \"2\" }, map { \"b\": \"9\" });
    let _rle_enc = bytes_rle_encode(bytes_from_str(\"aaab\"));
    let _rle_dec = bytes_rle_decode(_rle_enc);
    if is_ok(_rle_dec) && _p2 && _aln {
        return base + bonus + _bes + _cma + _cgt + len(_zsm) + len(_mik) + len(_csp);
    }
    return base + bonus;
}

app ChartMini {
    state sel: i64 = 0;
    view {
        candlestick(\"BTC\", [\"09:00|100|110|95|105\", \"10:00|105|112|102|108\"]);
        radio_group(\"Perfil\", [\"Fast|low\", \"Safe|strict\"], sel, \"rad_\");
    }
}
";
    let mut server = LspServer::new();
    let open = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));
    assert_eq!(
        open[0]["params"]["diagnostics"].as_array().map(|a| a.len()),
        Some(0),
        "sprint33_demo should produce 0 diagnostics: {:?}",
        open[0]
    );

    // 1. inlayHint emits `: i64` and `: String` for bindings in `if let` expressions + call-site param `n:`
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":4,"character":0},"end":{"line":10,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    assert!(
        h_arr.iter().any(|h| h["position"]["line"] == json!(5)
            && h["label"] == json!(": i64")
            && h["kind"] == json!(1)),
        "expected `: i64` hint on line 5 (`base` / `val`), got {h_arr:?}"
    );
    assert!(
        h_arr.iter().any(|h| h["position"]["line"] == json!(5)
            && h["label"] == json!("n:")
            && h["kind"] == json!(2)),
        "expected parameter hint `n:` inside `if let` expression on line 5, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `bonus` / `code` in if-let-expr tuple, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": String")),
        "expected `: String` hint for `tag` in if-let-expr tuple, got {h_arr:?}"
    );

    // 2. Hover, go-to-definition, and references on `val` bound inside `if let` expression
    let line5 = src.lines().nth(5).expect("line 5");
    let val_use_col = line5.find("bump_val(val)").expect("call") + "bump_val(".len();
    let val_hover = server.handle_message(&json!({
        "jsonrpc":"2.0","id":10,"method":"textDocument/hover",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":val_use_col}}
    }));
    assert!(
        val_hover[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("let val: i64"),
        "hover on `val` must show `let val: i64`: {:?}",
        val_hover[0]
    );
    let val_def = server.handle_message(&json!({
        "jsonrpc":"2.0","id":11,"method":"textDocument/definition",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":val_use_col}}
    }));
    assert_eq!(val_def[0]["result"]["range"]["start"]["line"], json!(5));
    let val_refs = server.handle_message(&json!({
        "jsonrpc":"2.0","id":12,"method":"textDocument/references",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":val_use_col},"context":{"includeDeclaration":true}}
    }));
    assert_eq!(
        val_refs[0]["result"].as_array().map(|a| a.len()),
        Some(2),
        "expected 2 references for `val` inside if-let-expr"
    );

    // 3. Hover docs on all 15 Sprint 33 symbols with exact signatures
    for (line_idx, needle, expect_sub) in [
        (11usize, "bit_extract_signed", "fn bit_extract_signed(x: i64, start: i64, width: i64) -> i64"),
        (12, "is_pow2_or_zero", "fn is_pow2_or_zero(x: i64) -> bool"),
        (13, "checked_mul_add", "fn checked_mul_add(a: i64, b: i64, c: i64) -> i64"),
        (14, "f64_hypot", "fn f64_hypot(x: f64, y: f64) -> f64"),
        (15, "f64_log1p", "fn f64_log1p(x: f64) -> f64"),
        (16, "f64_expm1", "fn f64_expm1(x: f64) -> f64"),
        (17, "str_is_ascii_alnum", "fn str_is_ascii_alnum(s: String) -> bool"),
        (18, "str_collapse_spaces", "fn str_collapse_spaces(s: String) -> String"),
        (19, "list_count_gt_i64", "fn list_count_gt_i64(xs: List<i64>, threshold: i64) -> i64"),
        (20, "list_zip_sum_i64", "fn list_zip_sum_i64(a: List<i64>, b: List<i64>) -> List<i64>"),
        (21, "map_intersect_keys_str", "fn map_intersect_keys_str(a: Map<String, String>, b: Map<String, String>) -> List<String>"),
        (22, "bytes_rle_encode", "fn bytes_rle_encode(data: Bytes) -> Bytes"),
        (23, "bytes_rle_decode", "fn bytes_rle_decode(data: Bytes) -> Result<Bytes, String>"),
        (33, "candlestick", "candlestick(title: String, candles: List<String>)"),
        (34, "radio_group", "radio_group(title: String, options: List<String>, active_idx: i64, action_prefix: String)"),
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

    // 4. signatureHelp on `radio_group` and `candlestick`
    let line34 = src.lines().nth(34).expect("line 34");
    let rad_col = line34.find("sel,").expect("arg3 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":34,"character":rad_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!("radio_group(title: String, options: List<String>, active_idx: i64, action_prefix: String)")
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

    let line33 = src.lines().nth(33).expect("line 33");
    let cnd_col = line33.find("[\"09:00").expect("arg2 col");
    let sig2 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":131,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":33,"character":cnd_col}}
    }));
    assert_eq!(
        sig2[0]["result"]["signatures"][0]["label"],
        json!("candlestick(title: String, candles: List<String>)")
    );
    assert_eq!(sig2[0]["result"]["activeParameter"], json!(1));

    // 5. Completion includes all 15 Sprint 33 symbols
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":140,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":11,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "bit_extract_signed",
        "is_pow2_or_zero",
        "checked_mul_add",
        "f64_hypot",
        "f64_log1p",
        "f64_expm1",
        "str_is_ascii_alnum",
        "str_collapse_spaces",
        "list_count_gt_i64",
        "list_zip_sum_i64",
        "map_intersect_keys_str",
        "bytes_rle_encode",
        "bytes_rle_decode",
        "candlestick",
        "radio_group",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing {sym}"
        );
    }

    // 6. Missing `else` in `if let` expression preferred quick-fix `codeAction`
    let bad_uri = "file:///sprint33_if_let_qf.nex";
    let bad_src = "\
fn bad_if_let(opt: Option<i64>) -> i64 {
    let x = if let Some(v) = opt { v };
    return x;
}
";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":bad_uri,"languageId":"nexary","version":1,"text":bad_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":bad_uri},
            "range":{"start":{"line":1,"character":4},"end":{"line":1,"character":39}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    let qf = actions
        .iter()
        .find(|a| a["title"] == json!("Añadir ' else { 0 }' a la expresión 'if let'"))
        .expect("expected missing else in if-let expr quickfix");
    assert_eq!(qf["isPreferred"], json!(true));
    let edit = &qf["edit"]["changes"][bad_uri][0];
    assert_eq!(edit["newText"], json!(" else { 0 }"));
    assert_eq!(edit["range"]["start"]["line"], json!(1));
    assert_eq!(edit["range"]["start"]["character"], json!(38));
    assert_eq!(edit["range"]["end"]["character"], json!(38));
}

#[test]
fn lsp_matches_expr_inlay_hints_missing_pattern_quickfix_and_sprint34_docs() {
    let uri = "file:///sprint34_demo.nex";
    let src = "\
fn check_pos(n: i64) -> bool {
    return n > 0;
}

fn demo(opt: Option<i64>, pair_opt: Option<(i64, String)>) -> bool {
    let ok_single = matches(opt, Some(val) if check_pos(val));
    let ok_pair = matches(pair_opt, Some((code, tag)) if code > 0 && len(tag) > 0);
    let _aup = align_up_pow2(13, 8);
    let _adn = align_down_pow2(13, 8);
    let _alg = is_aligned_pow2(16, 8);
    let _fma = f64_fma(2.0, 3.0, 4.0);
    let _deu = f64_div_euclid(7.5, 2.0);
    let _mid = f64_midpoint(1.0, 3.0);
    let _cw = str_count_words(\"nexary sprint 34\");
    let _rw = str_reverse_words(\"alpha beta\");
    let _hx = str_is_ascii_hex(\"deadBEEF\");
    let _au = list_all_unique_i64([1, 2, 3]);
    let _dl = list_deltas_i64([10, 14, 19]);
    let _mg = map_count_values_gt_i64(map { \"a\": 3, \"b\": 10 }, 5);
    let _fh = bytes_fnv1a64(bytes_from_str(\"nexary\"));
    return ok_single && ok_pair && _alg && _hx && _au && (_aup >= _adn) && (_cw > 0) && (_mg >= 0) && (_fh != 0) && (len(_dl) > 0) && (len(_rw) > 0) && (_fma > 0.0) && (_deu > 0.0) && (_mid > 0.0);
}

app MeterMini {
    state active: i64 = 0;
    view {
        meter_bar(\"CPU\", [\"Core0|65|ok\", \"Core1|82|warn\"]);
        tab_strip(\"Vistas\", [\"Resumen\", \"Métricas\", \"Logs\"], active, \"tab_\");
    }
}
";
    let mut server = LspServer::new();
    let open = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));
    assert_eq!(
        open[0]["params"]["diagnostics"].as_array().map(|a| a.len()),
        Some(0),
        "sprint34_demo should produce 0 diagnostics: {:?}",
        open[0]
    );

    // 1. inlayHint emits `: i64` and `: String` for pattern bindings inside `matches(...)` + call-site param `n:`
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":4,"character":0},"end":{"line":8,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    assert!(
        h_arr.iter().any(|h| h["position"]["line"] == json!(5)
            && h["label"] == json!(": bool")
            && h["kind"] == json!(1)),
        "expected `: bool` hint on line 5 (`ok_single`), got {h_arr:?}"
    );
    assert!(
        h_arr.iter().any(|h| h["position"]["line"] == json!(5)
            && h["label"] == json!(": i64")
            && h["kind"] == json!(1)),
        "expected `: i64` hint on line 5 (`val` inside matches), got {h_arr:?}"
    );
    assert!(
        h_arr.iter().any(|h| h["position"]["line"] == json!(5)
            && h["label"] == json!("n:")
            && h["kind"] == json!(2)),
        "expected parameter hint `n:` inside `matches` guard on line 5, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `code` in matches tuple pattern, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(6) && h["label"] == json!(": String")),
        "expected `: String` hint for `tag` in matches tuple pattern, got {h_arr:?}"
    );

    // 2. Hover, go-to-definition, and references on `val` bound inside `matches(...)`
    let line5 = src.lines().nth(5).expect("line 5");
    let val_use_col = line5.find("check_pos(val)").expect("call") + "check_pos(".len();
    let val_hover = server.handle_message(&json!({
        "jsonrpc":"2.0","id":10,"method":"textDocument/hover",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":val_use_col}}
    }));
    assert!(
        val_hover[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("let val: i64"),
        "hover on `val` must show `let val: i64`: {:?}",
        val_hover[0]
    );
    let val_def = server.handle_message(&json!({
        "jsonrpc":"2.0","id":11,"method":"textDocument/definition",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":val_use_col}}
    }));
    assert_eq!(val_def[0]["result"]["range"]["start"]["line"], json!(5));
    let val_refs = server.handle_message(&json!({
        "jsonrpc":"2.0","id":12,"method":"textDocument/references",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":val_use_col},"context":{"includeDeclaration":true}}
    }));
    assert_eq!(
        val_refs[0]["result"].as_array().map(|a| a.len()),
        Some(2),
        "expected 2 references for `val` inside matches(...)"
    );

    // 2b. Semantic tokens highlight `matches(` as keyword (type 0)
    let sem = server.handle_message(&json!({
        "jsonrpc":"2.0","id":15,"method":"textDocument/semanticTokens/full",
        "params":{"textDocument":{"uri":uri}}
    }));
    let sem_data = sem[0]["result"]["data"]
        .as_array()
        .expect("semantic tokens data");
    let mut decoded = Vec::new();
    let mut cur_line = 0u64;
    let mut cur_col = 0u64;
    for chunk in sem_data.as_chunks::<5>().0 {
        let dl = chunk[0].as_u64().unwrap_or(0);
        let ds = chunk[1].as_u64().unwrap_or(0);
        let len = chunk[2].as_u64().unwrap_or(0);
        let ty = chunk[3].as_u64().unwrap_or(0);
        cur_line += dl;
        cur_col = if dl == 0 { cur_col + ds } else { ds };
        decoded.push((cur_line, cur_col, len, ty));
    }
    let matches_col = line5.find("matches(").expect("matches col") as u64;
    assert!(
        decoded.contains(&(5, matches_col, 7, 0)),
        "expected `matches(` to be highlighted as keyword token (0): {decoded:?}"
    );

    // 3. Hover docs on all 15 Sprint 34 symbols with exact signatures
    for (line_idx, needle, expect_sub) in [
        (
            7usize,
            "align_up_pow2",
            "fn align_up_pow2(x: i64, align: i64) -> i64",
        ),
        (
            8,
            "align_down_pow2",
            "fn align_down_pow2(x: i64, align: i64) -> i64",
        ),
        (
            9,
            "is_aligned_pow2",
            "fn is_aligned_pow2(x: i64, align: i64) -> bool",
        ),
        (10, "f64_fma", "fn f64_fma(a: f64, b: f64, c: f64) -> f64"),
        (
            11,
            "f64_div_euclid",
            "fn f64_div_euclid(a: f64, b: f64) -> f64",
        ),
        (12, "f64_midpoint", "fn f64_midpoint(a: f64, b: f64) -> f64"),
        (
            13,
            "str_count_words",
            "fn str_count_words(s: String) -> i64",
        ),
        (
            14,
            "str_reverse_words",
            "fn str_reverse_words(s: String) -> String",
        ),
        (
            15,
            "str_is_ascii_hex",
            "fn str_is_ascii_hex(s: String) -> bool",
        ),
        (
            16,
            "list_all_unique_i64",
            "fn list_all_unique_i64(xs: List<i64>) -> bool",
        ),
        (
            17,
            "list_deltas_i64",
            "fn list_deltas_i64(xs: List<i64>) -> List<i64>",
        ),
        (
            18,
            "map_count_values_gt_i64",
            "fn map_count_values_gt_i64(m: Map<String, i64>, threshold: i64) -> i64",
        ),
        (19, "bytes_fnv1a64", "fn bytes_fnv1a64(data: Bytes) -> i64"),
        (
            26,
            "meter_bar",
            "meter_bar(title: String, meters: List<String>)",
        ),
        (
            27,
            "tab_strip",
            "tab_strip(title: String, tabs: List<String>, active_idx: i64, action_prefix: String)",
        ),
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

    // 4. signatureHelp on `tab_strip` and `meter_bar`
    let line27 = src.lines().nth(27).expect("line 27");
    let tab_col = line27.find("active,").expect("arg3 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":27,"character":tab_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!(
            "tab_strip(title: String, tabs: List<String>, active_idx: i64, action_prefix: String)"
        )
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

    let line26 = src.lines().nth(26).expect("line 26");
    let mtr_col = line26.find("[\"Core0").expect("arg2 col");
    let sig2 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":131,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":26,"character":mtr_col}}
    }));
    assert_eq!(
        sig2[0]["result"]["signatures"][0]["label"],
        json!("meter_bar(title: String, meters: List<String>)")
    );
    assert_eq!(sig2[0]["result"]["activeParameter"], json!(1));

    // 5. Completion includes all 15 Sprint 34 symbols + `matches`
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":140,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":7,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "matches",
        "align_up_pow2",
        "align_down_pow2",
        "is_aligned_pow2",
        "f64_fma",
        "f64_div_euclid",
        "f64_midpoint",
        "str_count_words",
        "str_reverse_words",
        "str_is_ascii_hex",
        "list_all_unique_i64",
        "list_deltas_i64",
        "map_count_values_gt_i64",
        "bytes_fnv1a64",
        "meter_bar",
        "tab_strip",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing {sym}"
        );
    }

    // 6. Missing pattern comma in `matches(expr)` preferred NX200 quick-fix `codeAction`
    let bad_uri = "file:///sprint34_matches_qf.nex";
    let bad_src = "\
fn bad_matches(opt: Option<i64>) -> bool {
    let ok = matches(opt);
    return ok;
}
";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":bad_uri,"languageId":"nexary","version":1,"text":bad_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":bad_uri},
            "range":{"start":{"line":1,"character":4},"end":{"line":1,"character":26}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    let qf = actions
        .iter()
        .find(|a| a["title"] == json!("Añadir ', _' a matches(...)"))
        .expect("expected missing pattern in matches(...) quickfix");
    assert_eq!(qf["isPreferred"], json!(true));
    let edit = &qf["edit"]["changes"][bad_uri][0];
    assert_eq!(edit["newText"], json!(", _"));
    assert_eq!(edit["range"]["start"]["line"], json!(1));
    assert_eq!(edit["range"]["start"]["character"], json!(24));
    assert_eq!(edit["range"]["end"]["character"], json!(24));
}

#[test]
fn lsp_assert_ne_quickfix_and_sprint36_docs() {
    let uri = "file:///sprint36_demo.nex";
    let src = "\
fn helper_val(v: i64) -> i64 {
    return v + 1;
}

fn demo(seed: i64) -> bool {
    let bcl = bit_clear_lsb(12);
    let bil = bit_isolate_lsb(12);
    let btm = bit_trailing_mask(12);
    let f2b = f64_to_bits_i64(1.5);
    let b2f = f64_from_bits_i64(f2b);
    let fsb = f64_signbit(-0.0);
    let sab = str_is_ascii_binary(\"10101\");
    let sdc = str_dedup_chars(\"aaabbbcc\");
    let lss = list_sliding_sum_i64([1, 2, 3, 4], 2);
    let lzd = list_zip_diff_i64([10, 20], [3, 5]);
    let mhk = map_has_all_keys_str(map { \"a\": \"1\", \"b\": \"2\" }, [\"a\", \"b\"]);
    let bio = bytes_index_of(bytes_from_str(\"nexary\"), bytes_from_str(\"xar\"));
    let crc = bytes_crc16_ccitt(bytes_from_str(\"123456789\"));
    assert_ne(helper_val(seed), 0);
    return fsb && sab && mhk && (bcl == 8) && (bil == 4) && (btm == 3) && (f2b != 0) && (b2f > 1.0) && (len(sdc) == 3) && (len(lss) == 3) && (len(lzd) == 2) && (bio == 2) && (crc > 0);
}

app DonutMini {
    state active: i64 = 0;
    view {
        donut_chart(\"Distribucion\", [\"API|60|ok\", \"Worker|40|warn\"]);
        chip_bar(\"Etiquetas\", [\"All|4\", \"Err|1\"], active, \"chip_\");
    }
}
";
    let mut server = LspServer::new();
    let open = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));
    assert_eq!(
        open[0]["params"]["diagnostics"].as_array().map(|a| a.len()),
        Some(0),
        "sprint36_demo should produce 0 diagnostics: {:?}",
        open[0]
    );

    // 1. inlayHint emits `: i64` / `: bool` and parameter hint `v:` inside `assert_ne(helper_val(seed), 0)`
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":4,"character":0},"end":{"line":20,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    assert!(
        h_arr.iter().any(|h| h["position"]["line"] == json!(18)
            && h["label"] == json!("v:")
            && h["kind"] == json!(2)),
        "expected parameter hint `v:` inside `assert_ne(...)` on line 18, got {h_arr:?}"
    );
    assert!(
        h_arr
            .iter()
            .any(|h| h["position"]["line"] == json!(5) && h["label"] == json!(": i64")),
        "expected `: i64` hint for `bcl` on line 5, got {h_arr:?}"
    );

    // 2. callHierarchy/outgoingCalls from `demo` includes `helper_val` inside `assert_ne`
    let line4 = src.lines().nth(4).expect("line 4");
    let demo_col = line4.find("demo").expect("demo col");
    let prep_ch = server.handle_message(&json!({
        "jsonrpc":"2.0","id":10,"method":"textDocument/prepareCallHierarchy",
        "params":{"textDocument":{"uri":uri},"position":{"line":4,"character":demo_col}}
    }));
    let item = prep_ch[0]["result"][0].clone();
    let out_calls = server.handle_message(&json!({
        "jsonrpc":"2.0","id":11,"method":"callHierarchy/outgoingCalls",
        "params":{"item":item}
    }));
    assert!(
        out_calls[0]["result"]
            .as_array()
            .expect("outgoingCalls")
            .iter()
            .any(|c| c["to"]["name"] == json!("helper_val")),
        "expected outgoingCalls from demo to include helper_val inside assert_ne: {:?}",
        out_calls[0]
    );

    // 3. Hover docs on all 16 Sprint 36 symbols with exact signatures
    for (line_idx, needle, expect_sub) in [
        (5usize, "bit_clear_lsb", "fn bit_clear_lsb(x: i64) -> i64"),
        (6, "bit_isolate_lsb", "fn bit_isolate_lsb(x: i64) -> i64"),
        (
            7,
            "bit_trailing_mask",
            "fn bit_trailing_mask(x: i64) -> i64",
        ),
        (8, "f64_to_bits_i64", "fn f64_to_bits_i64(x: f64) -> i64"),
        (
            9,
            "f64_from_bits_i64",
            "fn f64_from_bits_i64(bits: i64) -> f64",
        ),
        (10, "f64_signbit", "fn f64_signbit(x: f64) -> bool"),
        (
            11,
            "str_is_ascii_binary",
            "fn str_is_ascii_binary(s: String) -> bool",
        ),
        (
            12,
            "str_dedup_chars",
            "fn str_dedup_chars(s: String) -> String",
        ),
        (
            13,
            "list_sliding_sum_i64",
            "fn list_sliding_sum_i64(xs: List<i64>, window: i64) -> List<i64>",
        ),
        (
            14,
            "list_zip_diff_i64",
            "fn list_zip_diff_i64(a: List<i64>, b: List<i64>) -> List<i64>",
        ),
        (
            15,
            "map_has_all_keys_str",
            "fn map_has_all_keys_str(m: Map<String, String>, keys: List<String>) -> bool",
        ),
        (
            16,
            "bytes_index_of",
            "fn bytes_index_of(data: Bytes, needle: Bytes) -> i64",
        ),
        (
            17,
            "bytes_crc16_ccitt",
            "fn bytes_crc16_ccitt(data: Bytes) -> i64",
        ),
        (18, "assert_ne", "assert_ne(left, right)"),
        (
            25,
            "donut_chart",
            "donut_chart(title: String, slices: List<String>)",
        ),
        (
            26,
            "chip_bar",
            "chip_bar(title: String, chips: List<String>, active_idx: i64, action_prefix: String)",
        ),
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
            "hover for {needle} must contain {expect_sub}: {:?}",
            h[0]
        );
    }

    // 4. signatureHelp on `chip_bar` and `donut_chart`
    let line26 = src.lines().nth(26).expect("line 26");
    let chip_col = line26.find("active,").expect("arg3 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":26,"character":chip_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!(
            "chip_bar(title: String, chips: List<String>, active_idx: i64, action_prefix: String)"
        )
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(2));

    let line25 = src.lines().nth(25).expect("line 25");
    let dnt_col = line25.find("[\"API").expect("arg2 col");
    let sig2 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":131,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":25,"character":dnt_col}}
    }));
    assert_eq!(
        sig2[0]["result"]["signatures"][0]["label"],
        json!("donut_chart(title: String, slices: List<String>)")
    );
    assert_eq!(sig2[0]["result"]["activeParameter"], json!(1));

    // 5. Completion includes all 16 Sprint 36 symbols
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":140,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":5,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "assert_ne",
        "bit_clear_lsb",
        "bit_isolate_lsb",
        "bit_trailing_mask",
        "f64_to_bits_i64",
        "f64_from_bits_i64",
        "f64_signbit",
        "str_is_ascii_binary",
        "str_dedup_chars",
        "list_sliding_sum_i64",
        "list_zip_diff_i64",
        "map_has_all_keys_str",
        "bytes_index_of",
        "bytes_crc16_ccitt",
        "donut_chart",
        "chip_bar",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing {sym}"
        );
    }

    // 6. Missing second argument in `assert_ne(x)` preferred NX200 quick-fix `codeAction`
    let bad_uri = "file:///sprint36_assert_ne_qf.nex";
    let bad_src = "\
fn bad_assert_ne(x: i64) {
    assert_ne(x);
}
";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":bad_uri,"languageId":"nexary","version":1,"text":bad_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":145,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":bad_uri},
            "range":{"start":{"line":1,"character":4},"end":{"line":1,"character":17}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    let qf = actions
        .iter()
        .find(|a| a["title"] == json!("Añadir ', 0' a assert_ne(...)"))
        .expect("expected missing arg in assert_ne(...) quickfix");
    assert_eq!(qf["isPreferred"], json!(true));
    let edit = &qf["edit"]["changes"][bad_uri][0];
    assert_eq!(edit["newText"], json!(", 0"));
    assert_eq!(edit["range"]["start"]["line"], json!(1));
    assert_eq!(edit["range"]["start"]["character"], json!(15));
    assert_eq!(edit["range"]["end"]["character"], json!(15));
}

#[test]
fn lsp_exact_width_systems_types_and_sprint37_docs() {
    let uri = "file:///sprint37_systems.nex";
    let src = "\
fn pack_header(ver: u8, port: u16, seq: u32, ratio: f32) -> Bytes {
    let buf0 = bytes_new();
    let buf1 = bytes_push_u8(buf0, ver);
    let _p = to_i64(port);
    let _s = to_i64(seq);
    let _r = to_f64(ratio);
    return buf1;
}

fn demo(pkt: Bytes) -> bool {
    let hdr_u8 = bytes_get_u8(pkt, 0);
    let hdr_u16 = bytes_read_u16_be(pkt, 1);
    let hdr_u32 = bytes_read_u32_be(pkt, 3);
    let f32_v = to_f32(1.5);
    let c_u8 = to_u8(200);
    let c_u16 = to_u16(1024);
    let c_u32 = to_u32(70000);
    let c_u64 = to_u64(42);
    let c_i8 = to_i8(-5);
    let c_i16 = to_i16(-300);
    let c_i32 = to_i32(-100000);
    let c_i64 = to_i64(c_u8);
    let c_f64 = to_f64(f32_v);
    let w_u8 = as_u8_wrap(257);
    let w_u16 = as_u16_wrap(65537);
    let w_u32 = as_u32_wrap(4294967297);
    let b_u64 = as_u64_bits(-1);
    let b_i64 = as_i64_bits(b_u64);
    let out = pack_header(hdr_u8, hdr_u16, hdr_u32, f32_v);
    return (len(out) == 1)
        && (to_i64(c_u16) == 1024)
        && (to_i64(c_u32) == 70000)
        && (to_i64(c_u64) == 42)
        && (to_i64(c_i8) == -5)
        && (to_i64(c_i16) == -300)
        && (to_i64(c_i32) == -100000)
        && (c_i64 == 200)
        && (c_f64 > 1.0)
        && (to_i64(w_u8) == 1)
        && (to_i64(w_u16) == 1)
        && (to_i64(w_u32) == 1)
        && (b_i64 == -1);
}
";
    let mut server = LspServer::new();
    let open = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));
    assert_eq!(
        open[0]["params"]["diagnostics"].as_array().map(|a| a.len()),
        Some(0),
        "sprint37_systems should produce 0 diagnostics: {:?}",
        open[0]
    );

    // 1. inlayHint emits `: u8`, `: u16`, `: u32`, `: f32`, `: u64`, `: i8`, `: i16`, `: i32`
    let hints = server.handle_message(&json!({
        "jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint",
        "params":{
            "textDocument":{"uri":uri},
            "range":{"start":{"line":9,"character":0},"end":{"line":30,"character":0}}
        }
    }));
    let h_arr = hints[0]["result"].as_array().expect("inlayHint array");
    for (line_idx, expected_label) in [
        (10usize, ": u8"),
        (11, ": u16"),
        (12, ": u32"),
        (13, ": f32"),
        (17, ": u64"),
        (18, ": i8"),
        (19, ": i16"),
        (20, ": i32"),
    ] {
        assert!(
            h_arr
                .iter()
                .any(|h| h["position"]["line"] == json!(line_idx)
                    && h["label"] == json!(expected_label)),
            "expected `{expected_label}` inlay hint on line {line_idx}, got {h_arr:?}"
        );
    }

    // 2. Hover on `pack_header`, `hdr_u8`, and all 19 Sprint 37 builtins
    let line0 = src.lines().next().expect("line 0");
    let ph_col = line0.find("pack_header").expect("pack_header col");
    let h_fn = server.handle_message(&json!({
        "jsonrpc":"2.0","id":10,"method":"textDocument/hover",
        "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":ph_col}}
    }));
    assert!(
        h_fn[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("fn pack_header(...) -> Bytes"),
        "expected pack_header hover: {:?}",
        h_fn[0]
    );

    let line10 = src.lines().nth(10).expect("line 10");
    let hu8_col = line10.find("hdr_u8").expect("hdr_u8 col");
    let h_var = server.handle_message(&json!({
        "jsonrpc":"2.0","id":11,"method":"textDocument/hover",
        "params":{"textDocument":{"uri":uri},"position":{"line":10,"character":hu8_col}}
    }));
    assert!(
        h_var[0]["result"]["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("let hdr_u8: u8"),
        "expected hdr_u8 hover `let hdr_u8: u8`: {:?}",
        h_var[0]
    );

    for (line_idx, needle, expect_sub) in [
        (
            2usize,
            "bytes_push_u8",
            "fn bytes_push_u8(data: Bytes, byte: u8) -> Bytes",
        ),
        (
            10,
            "bytes_get_u8",
            "fn bytes_get_u8(data: Bytes, idx: i64) -> u8",
        ),
        (
            11,
            "bytes_read_u16_be",
            "fn bytes_read_u16_be(data: Bytes, offset: i64) -> u16",
        ),
        (
            12,
            "bytes_read_u32_be",
            "fn bytes_read_u32_be(data: Bytes, offset: i64) -> u32",
        ),
        (13, "to_f32", "fn to_f32(x: int | float) -> f32"),
        (14, "to_u8", "fn to_u8(x: int | float) -> u8"),
        (15, "to_u16", "fn to_u16(x: int | float) -> u16"),
        (16, "to_u32", "fn to_u32(x: int | float) -> u32"),
        (17, "to_u64", "fn to_u64(x: int | float) -> u64"),
        (18, "to_i8", "fn to_i8(x: int | float) -> i8"),
        (19, "to_i16", "fn to_i16(x: int | float) -> i16"),
        (20, "to_i32", "fn to_i32(x: int | float) -> i32"),
        (21, "to_i64", "fn to_i64(x: int | float) -> i64"),
        (22, "to_f64", "fn to_f64(x: int | float) -> f64"),
        (23, "as_u8_wrap", "fn as_u8_wrap(x: int) -> u8"),
        (24, "as_u16_wrap", "fn as_u16_wrap(x: int) -> u16"),
        (25, "as_u32_wrap", "fn as_u32_wrap(x: int) -> u32"),
        (26, "as_u64_bits", "fn as_u64_bits(x: i64) -> u64"),
        (27, "as_i64_bits", "fn as_i64_bits(x: u64) -> i64"),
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
            "hover for {needle} must contain {expect_sub}: {:?}",
            h[0]
        );
    }

    // 3. signatureHelp on `bytes_read_u16_be`, `bytes_push_u8`, and `to_u8`
    let line11 = src.lines().nth(11).expect("line 11");
    let offset_col = line11.find("1)").expect("offset col");
    let sig1 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":130,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":11,"character":offset_col}}
    }));
    assert_eq!(
        sig1[0]["result"]["signatures"][0]["label"],
        json!("fn bytes_read_u16_be(data: Bytes, offset: i64) -> u16")
    );
    assert_eq!(sig1[0]["result"]["activeParameter"], json!(1));

    let line2 = src.lines().nth(2).expect("line 2");
    let ver_col = line2.find("ver)").expect("ver col");
    let sig2 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":131,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":2,"character":ver_col}}
    }));
    assert_eq!(
        sig2[0]["result"]["signatures"][0]["label"],
        json!("fn bytes_push_u8(data: Bytes, byte: u8) -> Bytes")
    );
    assert_eq!(sig2[0]["result"]["activeParameter"], json!(1));

    let line14 = src.lines().nth(14).expect("line 14");
    let u8_arg_col = line14.find("200)").expect("200 col");
    let sig3 = server.handle_message(&json!({
        "jsonrpc":"2.0","id":132,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":14,"character":u8_arg_col}}
    }));
    assert_eq!(
        sig3[0]["result"]["signatures"][0]["label"],
        json!("fn to_u8(x: int | float) -> u8")
    );
    assert_eq!(sig3[0]["result"]["activeParameter"], json!(0));

    // 4. Completion includes all 8 exact-width types and all 19 Sprint 37 builtins
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":140,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":10,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "u8",
        "u16",
        "u32",
        "u64",
        "i8",
        "i16",
        "i32",
        "f32",
        "to_u8",
        "to_u16",
        "to_u32",
        "to_u64",
        "to_i8",
        "to_i16",
        "to_i32",
        "to_i64",
        "to_f32",
        "to_f64",
        "as_u8_wrap",
        "as_u16_wrap",
        "as_u32_wrap",
        "as_u64_bits",
        "as_i64_bits",
        "bytes_get_u8",
        "bytes_push_u8",
        "bytes_read_u16_be",
        "bytes_read_u32_be",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing {sym}"
        );
    }

    // 5. semanticTokens/full highlights `u8`, `u16`, `u32`, `f32` on line 0 as `TOK_TYPE` (1)
    let sem = server.handle_message(&json!({
        "jsonrpc":"2.0","id":150,"method":"textDocument/semanticTokens/full",
        "params":{"textDocument":{"uri":uri}}
    }));
    let raw_toks = sem[0]["result"]["data"]
        .as_array()
        .expect("semantic tokens data");
    let mut cur_line = 0u64;
    let mut cur_col = 0u64;
    let mut line0_types: Vec<&str> = Vec::new();
    for chunk in raw_toks.as_chunks::<5>().0 {
        let dl = chunk[0].as_u64().unwrap_or(0);
        let dc = chunk[1].as_u64().unwrap_or(0);
        let len_tok = chunk[2].as_u64().unwrap_or(0) as usize;
        let tok_ty = chunk[3].as_u64().unwrap_or(99);
        if dl > 0 {
            cur_line += dl;
            cur_col = dc;
        } else {
            cur_col += dc;
        }
        if cur_line == 0 && tok_ty == 1 {
            let start = cur_col as usize;
            if let Some(slice) = line0.get(start..start + len_tok) {
                line0_types.push(slice);
            }
        }
    }
    for ty_kw in ["u8", "u16", "u32", "f32"] {
        assert!(
            line0_types.contains(&ty_kw),
            "expected semantic token TOK_TYPE for `{ty_kw}`, got {line0_types:?}"
        );
    }

    // 6. Missing return quick-fix for `fn missing_u8() -> u8` suggests `return 0;`
    let bad_uri = "file:///sprint37_missing_u8.nex";
    let bad_src = "fn missing_u8() -> u8 {\n    let x = to_u8(1);\n}\n";
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":bad_uri,"languageId":"nexary","version":1,"text":bad_src}}
    }));
    let ca = server.handle_message(&json!({
        "jsonrpc":"2.0","id":160,"method":"textDocument/codeAction",
        "params":{
            "textDocument":{"uri":bad_uri},
            "range":{"start":{"line":0,"character":0},"end":{"line":2,"character":1}},
            "context":{"diagnostics":[]}
        }
    }));
    let actions = ca[0]["result"].as_array().expect("codeAction array");
    assert!(
        actions
            .iter()
            .any(|a| a["title"] == json!("Añadir 'return 0;' a la función")),
        "expected `Añadir 'return 0;' a la función` quickfix for u8, got {actions:?}"
    );
}

#[test]
fn lsp_async_await_docs_hover_and_completion() {
    let uri = "file:///sprint40_async.nex";
    let src = "\
async fn fetch_pair() -> i64 {
    let _y = await async_yield();
    let f1 = async_yield();
    let f2 = async_yield();
    let (_a, _b) = await async_join2(f1, f2);
    let _h = async_http_get(\"https://example.com\");
    let _t = async_tcp_roundtrip(\"127.0.0.1:9000\", \"ping\");
    return 1;
}
";
    let mut server = LspServer::new();
    let _ = server.handle_message(&json!({
        "jsonrpc":"2.0","method":"textDocument/didOpen",
        "params":{"textDocument":{"uri":uri,"languageId":"nexary","version":1,"text":src}}
    }));

    // 1. Hover docs for async/await keywords and all async runtime builtins
    for (line_idx, needle, expected_sub) in [
        (0usize, "async", "async fn"),
        (1, "await", "await expr"),
        (1, "async_yield", "fn async_yield() -> Future<Unit>"),
        (
            4,
            "async_join2",
            "fn async_join2(a: Future<A>, b: Future<B>) -> Future<(A, B)>",
        ),
        (
            5,
            "async_http_get",
            "fn async_http_get(url: String) -> Future<Result<String, String>>",
        ),
        (
            6,
            "async_tcp_roundtrip",
            "fn async_tcp_roundtrip(addr: String, payload: String) -> Future<Result<String, String>>",
        ),
    ] {
        let line = src.lines().nth(line_idx).expect("line");
        let col = line.find(needle).expect("needle col");
        let h = server.handle_message(&json!({
            "jsonrpc":"2.0","id":200 + line_idx,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":line_idx,"character":col}}
        }));
        assert!(
            h[0]["result"]["contents"]["value"]
                .as_str()
                .unwrap_or("")
                .contains(expected_sub),
            "hover for `{needle}` must contain `{expected_sub}`, got {:?}",
            h[0]
        );
    }

    // 2. Completion includes async, await, and all async builtins
    let comp = server.handle_message(&json!({
        "jsonrpc":"2.0","id":220,"method":"textDocument/completion",
        "params":{"textDocument":{"uri":uri},"position":{"line":1,"character":4}}
    }));
    let comp_arr = comp[0]["result"].as_array().expect("completion array");
    for sym in [
        "async",
        "await",
        "async_yield",
        "async_join2",
        "async_http_get",
        "async_tcp_roundtrip",
    ] {
        assert!(
            comp_arr.iter().any(|c| c["label"] == json!(sym)),
            "completion missing `{sym}`"
        );
    }

    // 3. signatureHelp on `async_join2(f1, f2)` reports activeParameter == 1
    let line4 = src.lines().nth(4).expect("line 4");
    let f2_col = line4.find("f2)").expect("f2 col");
    let sig = server.handle_message(&json!({
        "jsonrpc":"2.0","id":230,"method":"textDocument/signatureHelp",
        "params":{"textDocument":{"uri":uri},"position":{"line":4,"character":f2_col}}
    }));
    assert_eq!(
        sig[0]["result"]["signatures"][0]["label"],
        json!("fn async_join2(a: Future<A>, b: Future<B>) -> Future<(A, B)>")
    );
    assert_eq!(sig[0]["result"]["activeParameter"], json!(1));

    // 4. semanticTokens/full highlights `async` (line 0) and `await` (line 1) as TOK_KEYWORD (0)
    let sem = server.handle_message(&json!({
        "jsonrpc":"2.0","id":240,"method":"textDocument/semanticTokens/full",
        "params":{"textDocument":{"uri":uri}}
    }));
    let raw_toks = sem[0]["result"]["data"]
        .as_array()
        .expect("semantic tokens data");
    let mut cur_line = 0u64;
    let mut cur_col = 0u64;
    let mut kw_hits: Vec<(u64, &str)> = Vec::new();
    for chunk in raw_toks.as_chunks::<5>().0 {
        let dl = chunk[0].as_u64().unwrap_or(0);
        let dc = chunk[1].as_u64().unwrap_or(0);
        let tok_len = chunk[2].as_u64().unwrap_or(0) as usize;
        let tok_ty = chunk[3].as_u64().unwrap_or(99);
        if dl > 0 {
            cur_line += dl;
            cur_col = dc;
        } else {
            cur_col += dc;
        }
        if tok_ty == 0 {
            if let Some(line_str) = src.lines().nth(cur_line as usize) {
                let start = cur_col as usize;
                if let Some(slice) = line_str.get(start..start + tok_len) {
                    kw_hits.push((cur_line, slice));
                }
            }
        }
    }
    assert!(
        kw_hits.contains(&(0, "async")),
        "expected TOK_KEYWORD for `async` on line 0, got {kw_hits:?}"
    );
    assert!(
        kw_hits.contains(&(1, "await")),
        "expected TOK_KEYWORD for `await` on line 1, got {kw_hits:?}"
    );
}
