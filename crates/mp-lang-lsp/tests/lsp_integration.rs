use futures::StreamExt;
use mp_lang_lsp::MpLanguageServer;
use serde_json::{Value, json};
use tower::{Service, ServiceExt};
use tower_lsp_server::LspService;
use tower_lsp_server::jsonrpc::Request;
use tower_lsp_server::ls_types::InitializedParams;

type Lsp = LspService<MpLanguageServer>;

fn service_with_drained_client() -> Lsp {
    let (service, socket) = LspService::new(MpLanguageServer::new);
    let (mut requests, _responses) = socket.split();
    tokio::spawn(async move { while requests.next().await.is_some() {} });
    service
}

async fn request(service: &mut Lsp, method: &str, params: Value, id: i64) -> Value {
    let request = Request::build(method.to_string())
        .params(params)
        .id(id)
        .finish();
    let response = service
        .ready()
        .await
        .unwrap()
        .call(request)
        .await
        .unwrap()
        .expect("request should produce a response");
    let (_, result) = response.into_parts();
    result.unwrap_or_else(|error| panic!("{method} failed: {error:?}"))
}

async fn notify(service: &mut Lsp, method: &str, params: Value) {
    let request = Request::build(method.to_string()).params(params).finish();
    let response = service.ready().await.unwrap().call(request).await.unwrap();
    assert!(
        response.is_none(),
        "{method} notification should not respond"
    );
}

async fn open_document(service: &mut Lsp, uri: &str, text: &str) {
    notify(
        service,
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": uri,
                "languageId": "mp",
                "version": 1,
                "text": text
            }
        }),
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn initialize_advertises_editor_capabilities() {
    let mut service = service_with_drained_client();
    let result = request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    let capabilities = &result["capabilities"];
    assert!(capabilities["hoverProvider"].as_bool().unwrap_or(false));
    assert!(capabilities["completionProvider"].is_object());
    assert!(capabilities["signatureHelpProvider"].is_object());
    assert!(
        capabilities["definitionProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(
        capabilities["referencesProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(
        capabilities["documentSymbolProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(
        capabilities["documentHighlightProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(capabilities["documentLinkProvider"].is_object());
    assert!(
        capabilities["foldingRangeProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(
        capabilities["workspaceSymbolProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(
        capabilities["documentFormattingProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(capabilities["inlayHintProvider"].as_bool().unwrap_or(false));
    assert!(
        capabilities["codeActionProvider"]
            .as_bool()
            .unwrap_or(false)
    );
    assert!(
        capabilities["renameProvider"]["prepareProvider"]
            .as_bool()
            .unwrap_or(false)
    );

    notify(&mut service, "initialized", json!(InitializedParams {})).await;
    request(&mut service, "shutdown", json!(null), 2).await;
}

#[tokio::test(flavor = "current_thread")]
async fn server_handles_document_features_over_jsonrpc() {
    let mut service = service_with_drained_client();
    request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    notify(&mut service, "initialized", json!(InitializedParams {})).await;

    let uri = "file:///integration.mp";
    let source = "fn add(a, b) {\n  return a + b\n}\nstruct Point { x, y }\nlet total = 1\nlet unused = 2\nlet p = Point(1, 2)\nprint(add(total, p.x))\n";
    open_document(&mut service, uri, source).await;

    let hover = request(
        &mut service,
        "textDocument/hover",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 0, "character": 4}
        }),
        2,
    )
    .await;
    let hover_text = hover["contents"]
        .as_str()
        .or_else(|| hover["contents"]["value"].as_str())
        .unwrap_or("");
    assert!(hover_text.contains("add"), "hover: {hover}");

    let definition = request(
        &mut service,
        "textDocument/definition",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 7, "character": 6}
        }),
        3,
    )
    .await;
    assert_eq!(
        definition["range"]["start"]["line"], 0,
        "definition: {definition}"
    );

    let folding = request(
        &mut service,
        "textDocument/foldingRange",
        json!({"textDocument": {"uri": uri}}),
        31,
    )
    .await;
    let folding = folding.as_array().expect("folding ranges array");
    assert!(
        folding.iter().any(|range| range["startLine"] == 0),
        "folding ranges: {folding:?}"
    );

    let highlights = request(
        &mut service,
        "textDocument/documentHighlight",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 0, "character": 4}
        }),
        30,
    )
    .await;
    let highlights = highlights.as_array().expect("document highlights array");
    assert!(
        highlights
            .iter()
            .any(|item| item["range"]["start"]["line"] == 0),
        "document highlights: {highlights:?}"
    );

    let signature = request(
        &mut service,
        "textDocument/signatureHelp",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 7, "character": 16}
        }),
        4,
    )
    .await;
    assert!(signature["signatures"].is_array(), "signature: {signature}");
    assert_eq!(signature["activeParameter"], 1, "signature: {signature}");

    let completion = request(
        &mut service,
        "textDocument/completion",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 7, "character": 19},
            "context": {"triggerKind": 1}
        }),
        5,
    )
    .await;
    let items = completion["items"]
        .as_array()
        .or_else(|| completion.as_array())
        .map_or(&[][..], Vec::as_slice);
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(labels.contains(&"x"), "field completion: {completion}");
    assert!(
        !labels.contains(&"add"),
        "field completion should be filtered: {completion}"
    );

    let prepare = request(
        &mut service,
        "textDocument/prepareRename",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 5, "character": 5}
        }),
        6,
    )
    .await;
    assert_eq!(prepare["start"]["line"], 5, "prepareRename: {prepare}");

    let empty = Vec::new();
    let rename = request(
        &mut service,
        "textDocument/rename",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 5, "character": 5},
            "newName": "unusedValue"
        }),
        7,
    )
    .await;
    let edits = rename["changes"][uri].as_array().unwrap_or(&empty);
    assert_eq!(edits.len(), 1, "rename edits: {rename}");
    assert!(edits[0]["newText"].as_str() == Some("unusedValue"));

    let actions = request(
        &mut service,
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": uri},
            "range": {
                "start": {"line": 5, "character": 0},
                "end": {"line": 5, "character": 20}
            },
            "context": {"diagnostics": []}
        }),
        8,
    )
    .await;
    let actions = actions.as_array().unwrap();
    assert!(
        actions.iter().any(|action| action["title"]
            .as_str()
            .is_some_and(|t| t.contains("unused"))),
        "code actions: {actions:?}"
    );

    let symbols = request(
        &mut service,
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": uri}}),
        9,
    )
    .await;
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(names.contains(&"add") && names.contains(&"Point"));

    let hints = request(
        &mut service,
        "textDocument/inlayHint",
        json!({
            "textDocument": {"uri": uri},
            "range": {
                "start": {"line": 0, "character": 0},
                "end": {"line": 8, "character": 0}
            }
        }),
        10,
    )
    .await;
    assert!(hints.is_array(), "inlay hints: {hints}");

    let formatted = request(
        &mut service,
        "textDocument/formatting",
        json!({
            "textDocument": {"uri": uri},
            "options": {"tabSize": 2, "insertSpaces": true}
        }),
        11,
    )
    .await;
    let edits = formatted.as_array().unwrap();
    assert!(!edits.is_empty(), "formatting: {formatted}");
    assert!(edits[0]["newText"].as_str().unwrap().ends_with('\n'));

    request(&mut service, "shutdown", json!(null), 12).await;
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_symbol_search_uses_open_documents() {
    let mut service = service_with_drained_client();
    request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    notify(&mut service, "initialized", json!(InitializedParams {})).await;
    open_document(
        &mut service,
        "file:///a.mp",
        "fn alpha() {\n  return 1\n}\n",
    )
    .await;
    open_document(&mut service, "file:///b.mp", "struct Beta {\n  value\n}\n").await;

    let symbols = request(
        &mut service,
        "workspace/symbol",
        json!({"query": "beta"}),
        2,
    )
    .await;
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert_eq!(names, vec!["Beta"]);

    let close = Request::build("textDocument/didClose".to_string())
        .params(json!({"textDocument": {"uri": "file:///a.mp"}}))
        .finish();
    service.ready().await.unwrap().call(close).await.unwrap();

    let symbols = request(
        &mut service,
        "workspace/symbol",
        json!({"query": "alpha"}),
        3,
    )
    .await;
    assert!(symbols.as_array().unwrap().is_empty());
    request(&mut service, "shutdown", json!(null), 4).await;
}

#[tokio::test(flavor = "current_thread")]
async fn incremental_document_changes_update_analysis() {
    let mut service = service_with_drained_client();
    let init = request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    assert_eq!(
        init["capabilities"]["textDocumentSync"],
        json!(2),
        "server should advertise incremental sync: {init}"
    );
    notify(&mut service, "initialized", json!(InitializedParams {})).await;

    let uri = "file:///incremental.mp";
    open_document(&mut service, uri, "let value = 1\n").await;
    notify(
        &mut service,
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{
                "range": {
                    "start": {"line": 1, "character": 0},
                    "end": {"line": 1, "character": 0}
                },
                "text": "fn greet() { return value }\n"
            }]
        }),
    )
    .await;
    let symbols = request(
        &mut service,
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": uri}}),
        2,
    )
    .await;
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(
        names.contains(&"greet"),
        "symbols after incremental edit: {symbols}"
    );

    notify(
        &mut service,
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 3},
            "contentChanges": [
                {
                    "range": {
                        "start": {"line": 1, "character": 3},
                        "end": {"line": 1, "character": 8}
                    },
                    "text": "hello"
                },
                {
                    "range": {
                        "start": {"line": 0, "character": 4},
                        "end": {"line": 0, "character": 9}
                    },
                    "text": "count"
                }
            ]
        }),
    )
    .await;
    let hover = request(
        &mut service,
        "textDocument/hover",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 1, "character": 4}
        }),
        3,
    )
    .await;
    let hover_text = hover["contents"]
        .as_str()
        .or_else(|| hover["contents"]["value"].as_str())
        .unwrap_or("");
    assert!(
        hover_text.contains("hello"),
        "hover after second edit: {hover}"
    );

    notify(
        &mut service,
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 4},
            "contentChanges": [{"text": "let replaced = 1\n"}]
        }),
    )
    .await;
    let symbols = request(
        &mut service,
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": uri}}),
        4,
    )
    .await;
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(
        !names.contains(&"hello"),
        "symbols after full replacement: {symbols}"
    );

    request(&mut service, "shutdown", json!(null), 5).await;
}

#[tokio::test(flavor = "current_thread")]
async fn range_formatting_preserves_indentation_and_rejects_partial_syntax() {
    let mut service = service_with_drained_client();
    request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    notify(&mut service, "initialized", json!(InitializedParams {})).await;

    let uri = "file:///range_format.mp";
    let source = "fn add(a,b) {\n    let result=a+b\n    return result\n}\nlet x=1+2\n";
    open_document(&mut service, uri, source).await;

    let edits = request(
        &mut service,
        "textDocument/rangeFormatting",
        json!({
            "textDocument": {"uri": uri},
            "range": {
                "start": {"line": 1, "character": 0},
                "end": {"line": 3, "character": 0}
            },
            "options": {"tabSize": 4, "insertSpaces": true}
        }),
        2,
    )
    .await;
    let edits = edits.as_array().unwrap();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(
        edits[0]["range"]["start"],
        json!({"line": 1, "character": 0})
    );
    assert_eq!(edits[0]["range"]["end"], json!({"line": 3, "character": 0}));
    assert_eq!(
        edits[0]["newText"].as_str(),
        Some("    let result = a + b;\n    return result\n")
    );

    let invalid = request(
        &mut service,
        "textDocument/rangeFormatting",
        json!({
            "textDocument": {"uri": uri},
            "range": {
                "start": {"line": 0, "character": 0},
                "end": {"line": 0, "character": 10}
            },
            "options": {"tabSize": 4, "insertSpaces": true}
        }),
        3,
    )
    .await;
    assert!(invalid.is_null(), "partial syntax selection: {invalid}");

    request(&mut service, "shutdown", json!(null), 4).await;
}

fn service_with_recorded_client() -> (Lsp, tokio::sync::mpsc::UnboundedReceiver<Value>) {
    let (service, socket) = LspService::new(MpLanguageServer::new);
    let (mut requests, _responses) = socket.split();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(message) = requests.next().await {
            if let Ok(value) = serde_json::to_value(message) {
                let _ = tx.send(value);
            }
        }
    });
    (service, rx)
}

async fn wait_for_diagnostics(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<Value>,
    uri: &str,
) -> Value {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let message = tokio::time::timeout(remaining, rx.recv())
            .await
            .expect("timed out waiting for publishDiagnostics")
            .expect("client channel closed");
        if message["method"] == "textDocument/publishDiagnostics" && message["params"]["uri"] == uri
        {
            return message;
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn watched_module_changes_revalidate_open_documents() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_watched_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    std::fs::write(&lib_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = tower_lsp_server::ls_types::Uri::from_file_path(&main_path)
        .unwrap()
        .to_string();
    let lib_uri = tower_lsp_server::ls_types::Uri::from_file_path(lib_path.canonicalize().unwrap())
        .unwrap()
        .to_string();

    let (mut service, mut messages) = service_with_recorded_client();
    request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    notify(&mut service, "initialized", json!(InitializedParams {})).await;
    open_document(
        &mut service,
        &main_uri,
        "import \"lib.mp\" as lib\nlib.missing",
    )
    .await;
    let initial = wait_for_diagnostics(&mut messages, &main_uri).await;
    let diagnostics = initial["params"]["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 1, "unexpected diagnostics: {initial}");
    assert_eq!(
        diagnostics[0]["code"], "MP018",
        "unexpected diagnostics: {initial}"
    );

    // Fix the module on disk; the watched-files notification must re-publish
    // diagnostics for the already-open importer without requiring an edit.
    std::fs::write(&lib_path, "let value = 1\nfn missing() { return 2 }\n").unwrap();
    notify(
        &mut service,
        "workspace/didChangeWatchedFiles",
        json!({"changes": [{"uri": lib_uri, "type": 2}]}),
    )
    .await;
    let updated = wait_for_diagnostics(&mut messages, &main_uri).await;
    assert!(
        updated["params"]["diagnostics"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "expected MP018 to clear after module update: {updated}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn open_module_changes_revalidate_open_importers() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_open_module_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    std::fs::write(&lib_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = tower_lsp_server::ls_types::Uri::from_file_path(&main_path)
        .unwrap()
        .to_string();
    let lib_uri = tower_lsp_server::ls_types::Uri::from_file_path(lib_path.canonicalize().unwrap())
        .unwrap()
        .to_string();

    let (mut service, mut messages) = service_with_recorded_client();
    request(&mut service, "initialize", json!({"capabilities": {}}), 1).await;
    notify(&mut service, "initialized", json!(InitializedParams {})).await;
    open_document(
        &mut service,
        &main_uri,
        "import \"lib.mp\" as lib\nlib.missing",
    )
    .await;
    let initial = wait_for_diagnostics(&mut messages, &main_uri).await;
    let diagnostics = initial["params"]["diagnostics"]
        .as_array()
        .expect("diagnostics array");
    assert_eq!(diagnostics.len(), 1, "unexpected diagnostics: {initial}");
    assert_eq!(
        diagnostics[0]["code"], "MP018",
        "unexpected diagnostics: {initial}"
    );

    // Opening the module with unsaved content that adds the export must clear
    // the importer's MP018 diagnostic without waiting for a disk event.
    open_document(
        &mut service,
        &lib_uri,
        "let value = 1\nfn missing() { return 2 }\n",
    )
    .await;
    let updated = wait_for_diagnostics(&mut messages, &main_uri).await;
    assert!(
        updated["params"]["diagnostics"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "expected MP018 to clear after opening updated module: {updated}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_symbols_include_disk_files_from_workspace_folders() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_ws_integration_{}", std::process::id()));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let module_path = src.join("lib.mp");
    std::fs::write(&module_path, "fn release_version() { return 1 }\n").unwrap();
    let root_uri = tower_lsp_server::ls_types::Uri::from_file_path(dir.canonicalize().unwrap())
        .unwrap()
        .to_string();

    let mut service = service_with_drained_client();
    request(
        &mut service,
        "initialize",
        json!({
            "capabilities": {},
            "workspaceFolders": [{"uri": root_uri, "name": "workspace"}]
        }),
        1,
    )
    .await;
    notify(&mut service, "initialized", json!(InitializedParams {})).await;

    let result = request(
        &mut service,
        "workspace/symbol",
        json!({"query": "release"}),
        2,
    )
    .await;
    let symbols = result.as_array().expect("workspace symbol list");
    assert_eq!(symbols.len(), 1, "{result}");
    assert_eq!(symbols[0]["name"], "release_version");
    assert_eq!(
        symbols[0]["location"]["uri"],
        tower_lsp_server::ls_types::Uri::from_file_path(module_path.canonicalize().unwrap())
            .unwrap()
            .to_string()
    );
    request(&mut service, "shutdown", json!(null), 3).await;
    std::fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn workspace_folders_capability_and_dynamic_changes_update_symbol_roots() {
    let base =
        std::env::temp_dir().join(format!("mp_lsp_ws_folders_dynamic_{}", std::process::id()));
    let first = base.join("first");
    let second = base.join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(first.join("a.mp"), "fn first_fn() { return 1 }\n").unwrap();
    std::fs::write(second.join("b.mp"), "fn second_fn() { return 2 }\n").unwrap();
    let first_uri = tower_lsp_server::ls_types::Uri::from_file_path(first.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let second_uri =
        tower_lsp_server::ls_types::Uri::from_file_path(second.canonicalize().unwrap())
            .unwrap()
            .to_string();

    let mut service = service_with_drained_client();
    let initialized = request(
        &mut service,
        "initialize",
        json!({
            "capabilities": {},
            "workspaceFolders": [{"uri": first_uri, "name": "first"}]
        }),
        1,
    )
    .await;
    assert_eq!(
        initialized["capabilities"]["workspace"]["workspaceFolders"]["supported"],
        true
    );
    assert_eq!(
        initialized["capabilities"]["workspace"]["workspaceFolders"]["changeNotifications"],
        true
    );
    notify(&mut service, "initialized", json!(InitializedParams {})).await;

    let initial = request(&mut service, "workspace/symbol", json!({"query": ""}), 2).await;
    let names: Vec<&str> = initial
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(
        names.contains(&"first_fn") && !names.contains(&"second_fn"),
        "{names:?}"
    );

    notify(
        &mut service,
        "workspace/didChangeWorkspaceFolders",
        json!({
            "event": {
                "added": [{"uri": second_uri, "name": "second"}],
                "removed": [{"uri": first_uri, "name": "first"}]
            }
        }),
    )
    .await;
    let updated = request(&mut service, "workspace/symbol", json!({"query": ""}), 3).await;
    let names: Vec<&str> = updated
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(
        names.contains(&"second_fn") && !names.contains(&"first_fn"),
        "{names:?}"
    );
    request(&mut service, "shutdown", json!(null), 4).await;
    std::fs::remove_dir_all(&base).unwrap();
}
