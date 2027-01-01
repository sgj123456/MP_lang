use mp_lang_lsp::{
    code_actions::MpCodeActions, completion::MpCompleter, definition::MpDefinition,
    diagnostics::MpDiagnostics, hover::MpHover, inlay_hint::MpInlayHints, rename::MpRename,
    signature_help::MpSignatureHelp, symbols::MpSymbols,
};
use tower_lsp_server::ls_types::{
    CompletionTextEdit, DocumentChangeOperation, DocumentChanges, InlayHintLabel, NumberOrString,
    Position, ResourceOp, SymbolKind, Uri,
};

#[test]
fn diagnostics_do_not_duplicate_lexer_errors() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("let x = @");
    let lexer_errors = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP001".to_string())))
        .count();
    assert_eq!(lexer_errors, 1, "lexer errors: {items:?}");
}

#[test]
fn diagnostics_reject_undefined_assignment_and_top_level_return() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("x = 1\nreturn 1");
    let codes: Vec<_> = items
        .iter()
        .filter_map(|d| match &d.code {
            Some(NumberOrString::String(code)) => Some(code.as_str()),
            _ => None,
        })
        .collect();
    assert!(codes.contains(&"MP005"), "codes: {codes:?}");
    assert!(codes.contains(&"MP013"), "codes: {codes:?}");
}

#[test]
fn diagnostics_report_redefinition_inside_blocks() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("{ let x = 1; let x = 2 }");
    assert!(
        items
            .iter()
            .any(|d| d.code == Some(NumberOrString::String("MP003".to_string())))
    );
}

#[test]
fn inlay_hint_position_is_after_name() {
    let hints = MpInlayHints::new().provide("let x = 42");
    assert_eq!(hints.len(), 1);
    assert_eq!(
        hints[0].position,
        Position {
            line: 0,
            character: 5
        }
    );
}

#[test]
fn completion_handles_unicode_source_without_panicking() {
    let completer = MpCompleter::new();
    let content = "let 名字 = 1\n名";
    let items = completer.complete(
        content,
        Position {
            line: 1,
            character: 1,
        },
    );
    assert!(!items.is_empty());
}

#[test]
fn diagnostics_understand_lambdas() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("let f = fn(x) { x }; f(1);");
    let errors: Vec<_> = items
        .iter()
        .filter(|d| d.severity == Some(tower_lsp_server::ls_types::DiagnosticSeverity::ERROR))
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");

    let (items, _) = diagnostics.analyze("let f = fn(x) { break };");
    assert!(
        items
            .iter()
            .any(|d| d.code == Some(NumberOrString::String("MP011".to_string())))
    );
}

#[test]
fn parse_document_is_cached() {
    let first = mp_lang_lsp::shared::parse_document("let x = 1");
    let second = mp_lang_lsp::shared::parse_document("let x = 1");
    assert!(std::sync::Arc::ptr_eq(&first, &second));
}

#[test]
fn inlay_hints_use_scopes_for_shadowed_variables() {
    let content = "let x = \"s\";\n{\n  let x = 1;\n  x\n}\nx";
    let hints = MpInlayHints::new().provide(content);
    let labels: Vec<(u32, String)> = hints
        .into_iter()
        .map(|hint| {
            let label = match hint.label {
                tower_lsp_server::ls_types::InlayHintLabel::String(s) => s,
                _ => String::new(),
            };
            (hint.position.line, label)
        })
        .collect();
    assert!(labels.contains(&(0, ": string".to_string())), "{labels:?}");
    assert!(labels.contains(&(2, ": int".to_string())), "{labels:?}");
}

#[test]
fn type_inference_unifies_matching_if_branches() {
    let content = "let number = if true { 1 } else { 2 }\nlet text = if true { \"a\" } else { \"b\" }\nlet mixed = if true { 1 } else { \"b\" }\nmixed\n";
    let hints = MpInlayHints::new().provide(content);
    let label_for = |line: u32| {
        hints
            .iter()
            .find(|hint| hint.position.line == line)
            .map(|hint| match &hint.label {
                InlayHintLabel::String(text) => text.clone(),
                _ => String::new(),
            })
            .unwrap_or_default()
    };
    assert_eq!(label_for(0), ": int");
    assert_eq!(label_for(1), ": string");
    assert_eq!(label_for(2), "");

    let items = MpCompleter::new().complete(content, Position::new(4, 0));
    let mixed = items.iter().find(|item| item.label == "mixed").unwrap();
    assert_eq!(mixed.detail.as_deref(), Some("unknown"));
    let number = items.iter().find(|item| item.label == "number").unwrap();
    assert_eq!(number.detail.as_deref(), Some("int"));
}

#[test]
fn type_inference_tracks_string_variables_and_shadowed_builtins() {
    let content = "let prefix = \"mp\"\nlet text = prefix + \"!\"\n";
    let hints = MpInlayHints::new().provide(content);
    let text_hint = hints
        .iter()
        .find(|hint| hint.position.line == 1)
        .expect("text inlay hint");
    assert!(
        matches!(&text_hint.label, InlayHintLabel::String(text) if text == ": string"),
        "{:?}",
        text_hint.label
    );

    let completer = MpCompleter::new();
    let shadowed = "let len = 1\nlet result = len(\"x\")\nresult\n";
    let items = completer.complete(shadowed, Position::new(3, 0));
    let result = items.iter().find(|item| item.label == "result").unwrap();
    assert_eq!(result.detail.as_deref(), Some("unknown"));

    let plain = "let result = len(\"x\")\nresult\n";
    let items = completer.complete(plain, Position::new(2, 0));
    let result = items.iter().find(|item| item.label == "result").unwrap();
    assert_eq!(result.detail.as_deref(), Some("int"));
}

#[test]
fn inlay_hints_treat_named_functions_as_shadowing_bindings() {
    let content = "let len = \"s\"\nfn outer() {\n    fn len() { let x = len }\n    x\n}\n";
    let hints = MpInlayHints::new().provide(content);
    let x_hint = hints
        .iter()
        .find(|hint| hint.position.line == 2 && hint.position.character == 20)
        .expect("x inlay hint");
    assert!(
        matches!(&x_hint.label, InlayHintLabel::String(label) if label == ": function"),
        "{:?}",
        x_hint.label
    );
}

#[test]
fn unicode_inlay_hint_positions_use_utf16_columns() {
    let hints = MpInlayHints::new().provide("let 名字 = 1");
    assert_eq!(hints.len(), 1);
    // `let ` = 4 columns, `名字` = 2 UTF-16 code units -> column 6 (zero-based).
    assert_eq!(hints[0].position, Position::new(0, 6));
}

#[test]
fn struct_missing_required_field_is_error() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("struct S { x }; S();");
    let mp014 = items
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP014".to_string())));
    assert!(mp014.is_some());
    assert_eq!(
        mp014.unwrap().severity,
        Some(tower_lsp_server::ls_types::DiagnosticSeverity::ERROR)
    );
}

#[test]
fn struct_mp014_accounts_for_required_field_after_default() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("struct S { a = 1, b }; S(2);");
    let mp014 = items
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP014".to_string())));
    assert!(mp014.is_some(), "{items:?}");
    let (items, _) = diagnostics.analyze("struct S { a = 1, b }; S(2, 3);");
    assert!(
        items
            .iter()
            .all(|d| d.code != Some(NumberOrString::String("MP014".to_string()))),
        "{items:?}"
    );
}

fn diagnostic_codes(
    content: &str,
) -> Vec<(String, tower_lsp_server::ls_types::DiagnosticSeverity)> {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze(content);
    items
        .into_iter()
        .filter_map(|d| match d.code {
            Some(NumberOrString::String(code)) => Some((code, d.severity.unwrap())),
            _ => None,
        })
        .collect()
}

#[test]
fn nested_functions_are_not_visible_outside_their_block() {
    let codes = diagnostic_codes("{ fn inner() { 1 } }; inner()");
    assert!(codes.iter().any(|(code, _)| code == "MP007"), "{codes:?}");

    let valid = diagnostic_codes("{ fn inner(a) { a } inner(1) }");
    assert!(
        !valid
            .iter()
            .any(|(code, _)| matches!(code.as_str(), "MP004" | "MP005" | "MP007" | "MP008")),
        "{valid:?}"
    );
}

#[test]
fn nested_functions_require_definition_before_use() {
    let codes = diagnostic_codes("{ inner(1); fn inner(a) { a } }");
    assert!(codes.iter().any(|(code, _)| code == "MP007"), "{codes:?}");
}

#[test]
fn top_level_functions_are_hoisted_for_static_calls() {
    let codes = diagnostic_codes("let r = add(1, 2); fn add(a, b) { a + b }");
    assert!(
        !codes
            .iter()
            .any(|(code, _)| matches!(code.as_str(), "MP005" | "MP007" | "MP008")),
        "{codes:?}"
    );
}

#[test]
fn top_level_let_cannot_reuse_hoisted_declaration_names() {
    for source in [
        "let f = 1; fn f() { 1 }",
        "fn f() { 1 }; let f = 1",
        "let S = 1; struct S { x }",
        "struct S { x }; let S = 1",
    ] {
        let codes = diagnostic_codes(source);
        assert!(
            codes.iter().any(|(code, severity)| code == "MP003"
                && *severity == tower_lsp_server::ls_types::DiagnosticSeverity::ERROR),
            "{source}: {codes:?}"
        );
    }
}

#[test]
fn nested_declarations_may_shadow_outer_functions_and_builtins() {
    let shadow_fn = diagnostic_codes("fn f() { 1 }; { let f = 2; f }");
    assert!(
        !shadow_fn.iter().any(|(code, _)| code == "MP003"),
        "{shadow_fn:?}"
    );

    let nested_fn = diagnostic_codes("fn f() { 1 }; fn outer() { fn f() { 2 } f() }");
    assert!(
        !nested_fn
            .iter()
            .any(|(code, _)| matches!(code.as_str(), "MP004" | "MP005" | "MP007" | "MP008")),
        "{nested_fn:?}"
    );

    let shadow_builtin = diagnostic_codes("{ let print = 1; print() }");
    assert!(
        shadow_builtin.iter().any(|(code, _)| code == "MP007"),
        "{shadow_builtin:?}"
    );
}

#[test]
fn duplicate_parameters_are_reported() {
    let codes = diagnostic_codes("fn f(a, a) { a }");
    assert!(codes.iter().any(|(code, _)| code == "MP003"), "{codes:?}");

    let lambda_codes = diagnostic_codes("let f = fn(a, a) a;");
    assert!(
        lambda_codes.iter().any(|(code, _)| code == "MP003"),
        "{lambda_codes:?}"
    );
}

#[test]
fn duplicate_top_level_functions_and_structs_are_warned() {
    let codes = diagnostic_codes("fn f() { 1 }; fn f() { 2 }");
    assert!(codes.iter().any(|(code, _)| code == "MP004"), "{codes:?}");

    let struct_codes = diagnostic_codes("struct S { x }; struct S { y }");
    assert!(
        struct_codes.iter().any(|(code, _)| code == "MP009"),
        "{struct_codes:?}"
    );
}

fn codes(items: &[tower_lsp_server::ls_types::Diagnostic]) -> Vec<String> {
    items
        .iter()
        .filter_map(|d| match &d.code {
            Some(NumberOrString::String(code)) => Some(code.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn diagnostics_report_unreachable_code() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("fn f() { return 1; let y = 2; y }");
    assert!(
        codes(&items).iter().any(|code| code == "MP015"),
        "{items:?}"
    );
    let warnings = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP015".to_string())))
        .count();
    assert_eq!(warnings, 1, "warn once per unreachable region: {items:?}");

    let (items, _) = diagnostics.analyze("fn f() { let y = 2; y }");
    assert!(
        !codes(&items).iter().any(|code| code == "MP015"),
        "{items:?}"
    );
}

#[test]
fn diagnostics_report_unused_variables() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("let x = 1;");
    assert!(
        codes(&items).iter().any(|code| code == "MP016"),
        "{items:?}"
    );

    let (items, _) = diagnostics.analyze("let x = 1; print(x);");
    assert!(
        !codes(&items).iter().any(|code| code == "MP016"),
        "{items:?}"
    );

    let (items, _) = diagnostics.analyze("let x = 1; fn f() { print(x) }");
    assert!(
        !codes(&items).iter().any(|code| code == "MP016"),
        "{items:?}"
    );

    let (items, _) = diagnostics.analyze("fn f(a) { 1 }");
    assert!(
        !codes(&items).iter().any(|code| code == "MP016"),
        "{items:?}"
    );

    let (items, _) = diagnostics.analyze("let x = 1; { let x = 2; print(x); }");
    let unused = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP016".to_string())))
        .count();
    assert_eq!(unused, 1, "outer shadowed binding is unused: {items:?}");

    let (items, _) = diagnostics.analyze("let x = 1; x = 2;");
    assert!(
        !codes(&items).iter().any(|code| code == "MP016"),
        "{items:?}"
    );
}

#[test]
fn diagnostics_allow_struct_constructors_as_values() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("struct Point { x }; let mk = Point; let p = mk(1); p.x");
    assert!(
        !codes(&items).iter().any(|code| code == "MP005"),
        "{items:?}"
    );
    assert!(
        !codes(&items).iter().any(|code| code == "MP007"),
        "{items:?}"
    );
}

#[test]
fn workspace_symbols_search_across_open_documents() {
    let symbols = MpSymbols::new();
    let mut documents = std::collections::HashMap::new();
    documents.insert(
        "file:///a.mp".to_string(),
        "fn helper() { 1 } struct Point { x }".to_string(),
    );
    documents.insert(
        "file:///b.mp".to_string(),
        "fn help_more() { 2 } let p = Point(1)".to_string(),
    );

    let all = symbols.workspace_symbols(&documents, "");
    assert_eq!(all.len(), 4, "{all:?}");

    let filtered = symbols.workspace_symbols(&documents, "HELP");
    let names: Vec<&str> = filtered.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["help_more", "helper"]);
    assert_eq!(filtered[0].location.uri.as_str(), "file:///b.mp");
}

fn edit_ranges(edit: &tower_lsp_server::ls_types::WorkspaceEdit) -> Vec<(u32, u32)> {
    edit.changes
        .as_ref()
        .unwrap()
        .values()
        .flatten()
        .map(|e| (e.range.start.line, e.range.start.character))
        .collect()
}

fn rename_at(content: &str, line: u32, character: u32, new_name: &str) -> Option<Vec<(u32, u32)>> {
    let rename = MpRename::new();
    let edit = rename.rename(
        content,
        Position { line, character },
        new_name,
        "file:///test.mp",
    )?;
    assert!(
        edit.changes
            .as_ref()
            .unwrap()
            .values()
            .flatten()
            .all(|e| e.new_text == new_name)
    );
    Some(edit_ranges(&edit))
}

#[test]
fn rename_updates_declaration_and_references() {
    let source = "let x = 1;\nprint(x);\nx = x + 1;";
    let edits = rename_at(source, 0, 4, "count").unwrap();
    assert_eq!(edits, vec![(0, 4), (1, 6), (2, 0), (2, 4)]);
    assert!(rename_at(source, 0, 4, "not valid").is_none());
    assert!(rename_at(source, 0, 4, "let").is_none());
}

#[test]
fn rename_respects_block_and_lambda_scopes() {
    let alias = MpRename::new();
    let source = "let x = 1; { let x = 2; print(x); }; print(x);";
    let edit = alias
        .rename(
            source,
            Position {
                line: 0,
                character: 4,
            },
            "outer",
            "file:///test.mp",
        )
        .unwrap();
    assert_eq!(edit_ranges(&edit), vec![(0, 4), (0, 43)]);
    let edit = alias
        .rename(
            source,
            Position {
                line: 0,
                character: 17,
            },
            "inner",
            "file:///test.mp",
        )
        .unwrap();
    assert_eq!(edit_ranges(&edit), vec![(0, 17), (0, 30)]);

    let lambda_source = "let x = 1; let f = fn(x) x; print(x);";
    let edits = rename_at(lambda_source, 0, 4, "y").unwrap();
    assert_eq!(edits, vec![(0, 4), (0, 34)]);
}

#[test]
fn rename_handles_functions_parameters_and_ignores_fields() {
    let source = "fn add(a, b) { return a + b }; let r = add(1, 2);";
    assert_eq!(
        rename_at(source, 0, 3, "sum").unwrap(),
        vec![(0, 3), (0, 39)]
    );
    assert_eq!(
        rename_at(source, 0, 7, "left").unwrap(),
        vec![(0, 7), (0, 22)]
    );
    assert_eq!(
        rename_at(source, 0, 10, "right").unwrap(),
        vec![(0, 10), (0, 26)]
    );
    assert_eq!(
        rename_at(
            "struct S { x }; let s = S(1); let x = s.x; print(x);",
            0,
            34,
            "y"
        )
        .unwrap(),
        vec![(0, 34), (0, 49)]
    );
    assert!(rename_at("print(1)", 0, 0, "log").is_none());
    assert!(rename_at("struct S { x }; let s = S(1); let y = s.x;", 0, 40, "z").is_none());
    assert!(rename_at("struct S { x }; let s = S(1);", 0, 11, "z").is_none());
}

#[test]
fn prepare_rename_returns_range_for_bindings_only() {
    let rename = MpRename::new();
    let source = "let x = 1; print(x);";
    let prepared = rename
        .prepare_rename(
            source,
            Position {
                line: 0,
                character: 4,
            },
            "file:///test.mp",
        )
        .unwrap();
    let tower_lsp_server::ls_types::PrepareRenameResponse::Range(range) = prepared else {
        panic!("expected range response: {prepared:?}");
    };
    assert_eq!(
        range.start,
        Position {
            line: 0,
            character: 4
        }
    );
    assert_eq!(
        range.end,
        Position {
            line: 0,
            character: 5
        }
    );
    assert!(
        rename
            .prepare_rename(
                "print(1)",
                Position {
                    line: 0,
                    character: 1
                },
                "file:///test.mp",
            )
            .is_none()
    );
}

#[test]
fn signature_help_reports_functions_structs_and_builtins() {
    let help = MpSignatureHelp::new();

    let source = "fn add(a, b) { a + b };\nadd(1, ";
    let result = help
        .signature_help(
            source,
            Position {
                line: 1,
                character: 7,
            },
        )
        .unwrap();
    assert_eq!(result.signatures.len(), 1);
    assert_eq!(result.signatures[0].label, "add(a, b)");
    assert_eq!(result.active_parameter, Some(1));
    let params: Vec<_> = result.signatures[0]
        .parameters
        .as_ref()
        .unwrap()
        .iter()
        .map(|p| match &p.label {
            tower_lsp_server::ls_types::ParameterLabel::Simple(label) => label.clone(),
            tower_lsp_server::ls_types::ParameterLabel::LabelOffsets(_) => panic!("offsets"),
        })
        .collect();
    assert_eq!(params, vec!["a", "b"]);

    let nested = "fn f(a, b) { a };\nfn g(x) { x };\nf(g(1), ";
    let result = help
        .signature_help(
            nested,
            Position {
                line: 2,
                character: 8,
            },
        )
        .unwrap();
    assert_eq!(result.signatures[0].label, "f(a, b)");
    assert_eq!(result.active_parameter, Some(1));

    let struct_source = "struct Point { x, y };\nPoint(";
    let result = help
        .signature_help(
            struct_source,
            Position {
                line: 1,
                character: 6,
            },
        )
        .unwrap();
    assert_eq!(result.signatures[0].label, "Point(x, y)");
    assert_eq!(result.active_parameter, Some(0));

    let builtin_source = "len(";
    let result = help
        .signature_help(
            builtin_source,
            Position {
                line: 0,
                character: 4,
            },
        )
        .unwrap();
    assert_eq!(result.signatures[0].label, "len(collection)");
    assert!(result.signatures[0].documentation.is_some());

    assert!(
        help.signature_help(
            "let x = 1",
            Position {
                line: 0,
                character: 9,
            },
        )
        .is_none()
    );
    assert!(
        help.signature_help(
            "foo(",
            Position {
                line: 0,
                character: 4,
            },
        )
        .is_none()
    );
}

#[test]
fn completion_offers_argument_hints_for_new_builtins() {
    let completer = MpCompleter::new();
    let items = completer.complete(
        "slice(",
        Position {
            line: 0,
            character: 6,
        },
    );
    assert!(
        items.iter().any(|item| item.label == "value, start[, end]"),
        "{items:?}"
    );
}

#[test]
fn goto_definition_falls_back_to_other_open_documents() {
    let definition = MpDefinition::new();
    let mut documents = std::collections::HashMap::new();
    documents.insert("file:///a.mp".to_string(), "let shared = 1;".to_string());
    documents.insert("file:///b.mp".to_string(), "let x = shared;\nx".to_string());
    let result = definition
        .goto_definition_workspace(
            "let x = shared;\nx",
            Position {
                line: 0,
                character: 9,
            },
            "file:///b.mp",
            &documents,
        )
        .unwrap();
    let tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location) = result else {
        panic!("expected scalar location");
    };
    assert_eq!(location.uri.as_str(), "file:///a.mp");
    assert_eq!(location.range.start.line, 0);
    assert_eq!(location.range.start.character, 4);

    let mut other_property = std::collections::HashMap::new();
    other_property.insert("file:///a.mp".to_string(), "let x = 1;".to_string());
    let property_doc = "let obj = { \"x\": 2 };\nobj.x";
    assert!(
        definition
            .goto_definition_workspace(
                property_doc,
                Position {
                    line: 1,
                    character: 4,
                },
                "file:///b.mp",
                &other_property,
            )
            .is_none()
    );

    // A local declaration takes precedence over another document.
    documents.insert(
        "file:///b.mp".to_string(),
        "let shared = 2;\nlet x = shared;\nx".to_string(),
    );
    let result = definition
        .goto_definition_workspace(
            "let shared = 2;\nlet x = shared;\nx",
            Position {
                line: 1,
                character: 9,
            },
            "file:///b.mp",
            &documents,
        )
        .unwrap();
    let tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location) = result else {
        panic!("expected scalar location");
    };
    assert_eq!(location.uri.as_str(), "file:///b.mp");
    assert_eq!(location.range.start.line, 0);
}

#[test]
fn completion_suggests_properties_after_dot() {
    let completer = MpCompleter::new();

    let source = "let o = {\"name\": 1, \"age\": 2};\no.";
    let items = completer.complete(
        source,
        Position {
            line: 1,
            character: 2,
        },
    );
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, vec!["name", "age"]);

    let source = "struct Point { x, y };\nlet p = Point(1, 2);\nlet q = p;\nq.";
    let items = completer.complete(
        source,
        Position {
            line: 3,
            character: 2,
        },
    );
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, vec!["x", "y"]);
    assert!(
        items
            .iter()
            .all(|i| i.kind == Some(tower_lsp_server::ls_types::CompletionItemKind::FIELD))
    );
}

#[test]
fn code_action_prefixes_unused_variable_with_underscore() {
    let diagnostics = MpDiagnostics::new();
    let code_actions = MpCodeActions::new();
    let source = "let unused = 1;";
    let (items, _) = diagnostics.analyze(source);
    let actions = code_actions.code_actions(source, "file:///test.mp", &items);
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert!(
        actions[0].title.contains("unused"),
        "{:?}",
        actions[0].title
    );
    assert_eq!(
        actions[0].kind,
        Some(tower_lsp_server::ls_types::CodeActionKind::QUICKFIX)
    );
    let edits: Vec<_> = actions[0]
        .edit
        .as_ref()
        .unwrap()
        .changes
        .as_ref()
        .unwrap()
        .values()
        .flatten()
        .collect();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_text, "_unused");
    assert_eq!(
        edits[0].range.start,
        Position {
            line: 0,
            character: 4
        }
    );

    let source = "let used = 1; print(used);";
    let (items, _) = diagnostics.analyze(source);
    assert!(
        code_actions
            .code_actions(source, "file:///test.mp", &items)
            .is_empty()
    );
    let source = "let _ignored = 1;";
    let (items, _) = diagnostics.analyze(source);
    assert!(
        code_actions
            .code_actions(source, "file:///test.mp", &items)
            .is_empty()
    );
}

#[test]
fn code_action_removes_trailing_unreachable_block_statements() {
    let diagnostics = MpDiagnostics::new();
    let code_actions = MpCodeActions::new();
    let source = "fn f() {\n    return 1\n    let dead = 2\n    print(dead)\n}\nprint(f())\n";
    let (items, _) = diagnostics.analyze(source);
    let actions = code_actions.code_actions(source, "file:///test.mp", &items);
    let action = actions
        .iter()
        .find(|action| action.title == "Remove unreachable code")
        .unwrap_or_else(|| panic!("missing unreachable action: {actions:?}"));
    assert_eq!(
        action.kind,
        Some(tower_lsp_server::ls_types::CodeActionKind::QUICKFIX)
    );
    let edits: Vec<_> = action
        .edit
        .as_ref()
        .unwrap()
        .changes
        .as_ref()
        .unwrap()
        .values()
        .flatten()
        .collect();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_text, "");
    assert_eq!(
        edits[0].range.start,
        Position {
            line: 2,
            character: 0
        }
    );
    assert_eq!(
        edits[0].range.end,
        Position {
            line: 4,
            character: 0
        }
    );

    let inline = "fn f() {\n    return 1; print(2)\n}\n";
    let (items, _) = diagnostics.analyze(inline);
    let actions = code_actions.code_actions(inline, "file:///test.mp", &items);
    assert!(
        actions
            .iter()
            .all(|action| action.title != "Remove unreachable code"),
        "{actions:?}"
    );
}

#[test]
fn diagnostics_allow_deferred_closure_references_to_later_top_level_lets() {
    for source in [
        "fn f() { return x }; let x = 1; f()",
        "struct S { x = default_value }; let default_value = 3; S()",
        "let f = fn() { y }; let y = 2; f()",
    ] {
        let codes = diagnostic_codes(source);
        assert!(
            !codes
                .iter()
                .any(|(code, _)| matches!(code.as_str(), "MP005" | "MP007" | "MP016")),
            "{source}: {codes:?}"
        );
    }

    let codes = diagnostic_codes("print(x); let x = 1;");
    assert!(codes.iter().any(|(code, _)| code == "MP005"), "{codes:?}");

    let codes = diagnostic_codes("let x = 1; fn f() { return x };");
    assert!(!codes.iter().any(|(code, _)| code == "MP016"), "{codes:?}");
    let codes = diagnostic_codes("let unused = 1; fn f() { return 2 };");
    assert!(codes.iter().any(|(code, _)| code == "MP016"), "{codes:?}");
}

#[test]
fn workspace_rename_and_references_span_open_documents() {
    use std::collections::HashMap;
    use tower_lsp_server::ls_types::{PrepareRenameResponse, Uri};

    let a = "fn helper() { return 1 }\nhelper()\n";
    let b = "print(helper())\nfn shadow(helper) { return helper }\n";
    let c = "fn helper() { return 2 }\nlet doubled = helper()\n";
    let docs = HashMap::from([
        ("file:///a.mp".to_string(), a.to_string()),
        ("file:///b.mp".to_string(), b.to_string()),
        ("file:///c.mp".to_string(), c.to_string()),
    ]);
    let rename = MpRename::new();
    let definition_pos = Position {
        line: 0,
        character: a.lines().next().unwrap().find("helper").unwrap() as u32,
    };
    let edit = rename
        .rename_workspace(a, definition_pos, "util", "file:///a.mp", &docs)
        .unwrap();
    let changes = edit.changes.unwrap();
    assert_eq!(changes.len(), 3);
    let grouped: HashMap<String, Vec<(u32, u32)>> = changes
        .iter()
        .map(|(uri, edits)| {
            let mut ranges: Vec<_> = edits
                .iter()
                .map(|e| (e.range.start.line, e.range.start.character))
                .collect();
            ranges.sort();
            (uri.as_str().to_string(), ranges)
        })
        .collect();
    assert_eq!(grouped["file:///a.mp"], vec![(0, 3), (1, 0)]);
    // Only the unresolved top-level call is renamed; the parameter and its
    // local uses stay untouched.
    assert_eq!(grouped["file:///b.mp"], vec![(0, 6)]);
    assert_eq!(grouped["file:///c.mp"], vec![(0, 3), (1, 14)]);

    let free_pos = Position {
        line: 0,
        character: b.lines().next().unwrap().find("helper").unwrap() as u32,
    };
    let prepared = rename
        .prepare_rename_workspace(b, free_pos, "file:///b.mp", &docs)
        .unwrap();
    match prepared {
        PrepareRenameResponse::Range(range) => {
            assert_eq!(
                (range.start.line, range.start.character),
                (0, free_pos.character)
            );
        }
        other => panic!("unexpected prepare response: {other:?}"),
    }
    let free_edit = rename
        .rename_workspace(b, free_pos, "util", "file:///b.mp", &docs)
        .unwrap();
    assert_eq!(free_edit.changes.as_ref().unwrap().len(), 3);

    let shadow_pos = Position {
        line: 1,
        character: b.lines().nth(1).unwrap().find("helper").unwrap() as u32,
    };
    let shadow_edit = rename
        .rename_workspace(b, shadow_pos, "value", "file:///b.mp", &docs)
        .unwrap();
    assert_eq!(shadow_edit.changes.as_ref().unwrap().len(), 1);
    assert!(
        shadow_edit
            .changes
            .as_ref()
            .unwrap()
            .contains_key(&"file:///b.mp".parse::<Uri>().unwrap())
    );

    let definition = MpDefinition::new();
    let locations = definition
        .references_workspace(a, definition_pos, "file:///a.mp", &docs)
        .unwrap();
    assert_eq!(locations.len(), 5);
    let counts = locations.iter().fold(HashMap::new(), |mut counts, loc| {
        *counts.entry(loc.uri.as_str().to_string()).or_insert(0usize) += 1;
        counts
    });
    assert_eq!(counts["file:///a.mp"], 2);
    assert_eq!(counts["file:///b.mp"], 1);
    assert_eq!(counts["file:///c.mp"], 2);

    let shadow_locations = definition
        .references_workspace(b, shadow_pos, "file:///b.mp", &docs)
        .unwrap();
    assert_eq!(shadow_locations.len(), 2);
    assert!(
        shadow_locations
            .iter()
            .all(|loc| loc.uri.as_str() == "file:///b.mp")
    );
}

#[test]
fn diagnostics_understand_import_aliases() {
    let diagnostics = MpDiagnostics::new();
    let (items, _) = diagnostics.analyze("import \"lib.mp\" as lib\nlib.value");
    assert!(
        items
            .iter()
            .all(|d| d.code != Some(NumberOrString::String("MP005".to_string()))),
        "alias usage must not be undefined: {items:?}"
    );
    let (unused, _) = diagnostics.analyze("import \"lib.mp\" as lib\n1");
    let warnings = unused
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP016".to_string())))
        .count();
    assert_eq!(warnings, 1, "{unused:?}");
    let (duplicate, _) = diagnostics.analyze("import \"a.mp\" as lib\nimport \"b.mp\" as lib");
    assert!(
        duplicate
            .iter()
            .any(|d| d.code == Some(NumberOrString::String("MP003".to_string()))),
        "{duplicate:?}"
    );
}

#[test]
fn completion_definition_rename_and_symbols_support_import_aliases() {
    let content = "import \"lib.mp\" as lib\nlib.value";
    let completion = MpCompleter::new().complete(content, Position::new(1, 0));
    let labels: Vec<_> = completion.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"lib"), "{labels:?}");
    let lib_item = completion.iter().find(|item| item.label == "lib").unwrap();
    assert_eq!(lib_item.detail.as_deref(), Some("object"));

    let definition = MpDefinition::new();
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(content, Position::new(1, 0), "file:///main.mp")
    else {
        panic!("expected import alias definition");
    };
    assert_eq!(location.range.start.line, 0);
    assert_eq!(location.range.start.character, 19);

    let rename = MpRename::new();
    let edit = rename
        .rename(content, Position::new(1, 0), "module", "file:///main.mp")
        .unwrap();
    let ranges: Vec<_> = edit
        .changes
        .as_ref()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .iter()
        .map(|e| (e.range.start.line, e.range.start.character))
        .collect();
    assert_eq!(ranges, vec![(0, 19), (1, 0)]);

    let symbols = MpSymbols::new().symbols(content);
    assert_eq!(symbols.len(), 1);
    assert_eq!(symbols[0].name, "lib");
    assert_eq!(
        symbols[0].kind,
        tower_lsp_server::ls_types::SymbolKind::MODULE
    );
}

#[test]
fn hover_describes_import_keywords_and_module_aliases() {
    let content = "import \"lib.mp\" as lib\nlib.value";
    let hover = MpHover::new();
    let keyword = hover.hover(content, Position::new(0, 2)).unwrap();
    let tower_lsp_server::ls_types::HoverContents::Scalar(
        tower_lsp_server::ls_types::MarkedString::String(text),
    ) = keyword.contents
    else {
        panic!("expected scalar hover");
    };
    assert!(text.contains("import"), "{text}");

    for position in [Position::new(0, 19), Position::new(1, 0)] {
        let alias = hover.hover(content, position).unwrap();
        let tower_lsp_server::ls_types::HoverContents::Scalar(
            tower_lsp_server::ls_types::MarkedString::String(text),
        ) = alias.contents
        else {
            panic!("expected scalar hover");
        };
        assert!(text.contains("lib.mp"), "{text}");
    }
}

#[test]
fn goto_definition_opens_imported_module_file() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_goto_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    std::fs::write(&main_path, "import \"lib.mp\" as lib\nlib.value\n").unwrap();
    let uri = Uri::from_file_path(&main_path).unwrap();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap()).unwrap();

    let definition = MpDefinition::new();
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) = definition
        .goto_definition(
            "import \"lib.mp\" as lib\nlib.value",
            Position::new(0, 8),
            uri.as_str(),
        )
    else {
        panic!("expected import path definition");
    };
    assert_eq!(location.uri, module_uri);

    let missing = definition.goto_definition(
        "import \"missing.mp\" as lib\nlib.value",
        Position::new(0, 8),
        uri.as_str(),
    );
    assert!(missing.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hover_on_import_path_shows_resolved_module() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_hover_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let canonical = module_path.canonicalize().unwrap();

    let content = "import \"lib.mp\" as lib\nlib.value";
    let hover = MpHover::new();
    let found = hover
        .hover_with_uri(content, Position::new(0, 8), Some(&uri))
        .expect("hover on existing import path");
    let tower_lsp_server::ls_types::HoverContents::Scalar(
        tower_lsp_server::ls_types::MarkedString::String(text),
    ) = found.contents
    else {
        panic!("expected scalar hover");
    };
    assert!(text.contains(&canonical.display().to_string()), "{text}");

    let missing = hover
        .hover_with_uri(
            "import \"missing.mp\" as lib\nlib.value",
            Position::new(0, 8),
            Some(&uri),
        )
        .expect("hover on missing import path");
    let tower_lsp_server::ls_types::HoverContents::Scalar(
        tower_lsp_server::ls_types::MarkedString::String(text),
    ) = missing.contents
    else {
        panic!("expected scalar hover");
    };
    assert!(text.contains("Module not found"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_report_missing_import_paths_only_with_file_uri() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_diag_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let diagnostics = MpDiagnostics::new();

    let content =
        "import \"lib.mp\" as lib\nlib.value\nimport \"missing.mp\" as missing\nmissing.value";
    let (items, _) = diagnostics.analyze_with_uri(content, Some(&uri));
    let missing: Vec<_> = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP017".to_string())))
        .collect();
    assert_eq!(missing.len(), 1, "{items:?}");
    assert_eq!(missing[0].range.start.line, 2);

    // Without a file URI there is no base directory, so path existence is skipped.
    let (plain, _) = diagnostics.analyze(content);
    assert!(
        plain
            .iter()
            .all(|d| d.code != Some(NumberOrString::String("MP017".to_string()))),
        "{plain:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_after_module_alias_suggests_module_exports() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_comp_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.mp"),
        "let answer = 42\nfn greet(name) { return name }\nstruct Point { x = 0 }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlib.";
    let items = MpCompleter::new().complete_with_uri(content, Position::new(1, 4), Some(&uri));
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["answer", "greet", "Point"]);
    assert!(
        items
            .iter()
            .all(|item| item.detail.as_deref() == Some("module export"))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn signature_help_works_for_qualified_module_functions() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_sig_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.mp"),
        "fn greet(name, prefix) { return prefix + name }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlib.greet(";
    let help = MpSignatureHelp::new()
        .signature_help_with_uri(content, Position::new(1, 10), Some(&uri))
        .expect("module function signature");
    assert_eq!(help.signatures[0].label, "lib.greet(name, prefix)");
    assert_eq!(help.active_parameter, Some(0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn signature_help_supports_string_index_module_members() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_sig_index_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.mp"),
        "fn greet(name, prefix) { return prefix + name }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let help = MpSignatureHelp::new();
    let content = "import \"lib.mp\" as lib\nlib[\"greet\"](";
    let result = help
        .signature_help_with_uri(content, Position::new(1, 13), Some(&uri))
        .expect("string-index module signature");
    assert_eq!(result.signatures[0].label, "lib[\"greet\"](name, prefix)");
    assert_eq!(result.active_parameter, Some(0));

    let with_argument = format!("{content}1, ");
    let result = help
        .signature_help_with_uri(&with_argument, Position::new(1, 16), Some(&uri))
        .expect("string-index module signature with argument");
    assert_eq!(result.active_parameter, Some(1));

    let shadowed = "import \"lib.mp\" as lib\nfn f(lib) {\n    lib[\"greet\"](";
    assert!(
        help.signature_help_with_uri(shadowed, Position::new(2, 17), Some(&uri))
            .is_none()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn goto_definition_resolves_module_member_access() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_member_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(
        &module_path,
        "let value = 1\nfn greet(name) { return name }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap()).unwrap();
    let content = "import \"lib.mp\" as lib\nlib.greet(\"mp\")";

    let definition = MpDefinition::new();
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(content, Position::new(1, 4), &uri)
    else {
        panic!("expected module member definition");
    };
    assert_eq!(location.uri, module_uri);
    assert_eq!(
        (location.range.start.line, location.range.start.character),
        (1, 3)
    );

    let indexed_content = "import \"lib.mp\" as lib\nlib[\"greet\"]";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(indexed)) =
        definition.goto_definition(indexed_content, Position::new(1, 6), &uri)
    else {
        panic!("expected string-index module member definition");
    };
    assert_eq!(indexed.uri, module_uri);
    assert_eq!(
        (indexed.range.start.line, indexed.range.start.character),
        (1, 3)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_member_references_and_rename_span_module_and_importers() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_rename_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(
        &module_path,
        "let value = 1\nfn greet(name) { return name }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let other_path = dir.join("other.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let other_uri = Uri::from_file_path(&other_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap()).unwrap();

    let main_content = "import \"lib.mp\" as lib\nlib.greet(\"mp\")";
    let other_content = "import \"lib.mp\" as m\nm.greet(\"other\")";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), main_content.to_string());
    docs.insert(other_uri.clone(), other_content.to_string());

    let definition = MpDefinition::new();
    let locations = definition
        .references_workspace(main_content, Position::new(1, 4), &main_uri, &docs)
        .expect("module member references");
    assert_eq!(locations.len(), 3, "{locations:?}");
    let module_refs = locations.iter().filter(|loc| loc.uri == module_uri).count();
    assert_eq!(module_refs, 1);

    let rename = MpRename::new();
    let prepared = rename
        .prepare_rename_workspace(main_content, Position::new(1, 4), &main_uri, &docs)
        .expect("prepare module member rename");
    let tower_lsp_server::ls_types::PrepareRenameResponse::Range(range) = prepared else {
        panic!("expected range response");
    };
    assert_eq!((range.start.line, range.start.character), (1, 4));
    assert_eq!((range.end.line, range.end.character), (1, 9));

    let edit = rename
        .rename_workspace(
            main_content,
            Position::new(1, 4),
            "welcome",
            &main_uri,
            &docs,
        )
        .expect("rename module member");
    let changes = edit.changes.unwrap();
    assert_eq!(changes.len(), 3);
    for (uri, edits) in &changes {
        assert_eq!(edits.len(), 1, "uri {uri:?}: {edits:?}");
        assert_eq!(edits[0].new_text, "welcome");
    }
    assert!(changes.contains_key(&module_uri));
    assert!(changes.contains_key(&main_uri.parse::<Uri>().unwrap()));
    assert!(changes.contains_key(&other_uri.parse::<Uri>().unwrap()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_member_analysis_prefers_open_document_contents() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_dirty_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "fn stale() { return 1 }\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let main_content = "import \"lib.mp\" as lib\nlib.fresh()";
    let dirty_module = "fn fresh() { return 2 }\n";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), main_content.to_string());
    docs.insert(module_uri.clone(), dirty_module.to_string());

    let locations = MpDefinition::new()
        .references_workspace(main_content, Position::new(1, 4), &main_uri, &docs)
        .expect("references from dirty module");
    let module_occurrences: Vec<_> = locations
        .iter()
        .filter(|loc| loc.uri.as_str() == module_uri)
        .collect();
    assert_eq!(module_occurrences.len(), 1, "{locations:?}");
    assert_eq!(module_occurrences[0].range.start.line, 0);
    assert_eq!(module_occurrences[0].range.start.character, 3);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hover_on_module_member_shows_export_origin() {
    let dir =
        std::env::temp_dir().join(format!("mp_lsp_import_member_hover_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "fn greet(name) { return name }\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlib.greet(\"mp\")";
    let hover = MpHover::new()
        .hover_with_uri(content, Position::new(1, 4), Some(&uri))
        .expect("module member hover");
    let tower_lsp_server::ls_types::HoverContents::Scalar(
        tower_lsp_server::ls_types::MarkedString::String(text),
    ) = hover.contents
    else {
        panic!("expected scalar hover");
    };
    assert!(text.contains("Module export from `lib.mp`"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_report_unknown_module_export_members() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_export_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.mp"),
        "let value = 1\nfn greet(name) { return name }\nstruct Point { x = 0 }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlet ok = lib.value\nlib.greet(\"x\")\nlib.missing\nlib[\"other\"]";
    let (items, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&uri));
    let missing: Vec<_> = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .collect();
    assert_eq!(missing.len(), 2, "{items:?}");
    assert_eq!(
        (
            missing[0].range.start.line,
            missing[0].range.start.character
        ),
        (3, 4)
    );
    assert_eq!(
        (
            missing[1].range.start.line,
            missing[1].range.start.character
        ),
        (4, 4)
    );
    assert!(
        missing[0]
            .message
            .contains("has no exported member 'missing'"),
        "{}",
        missing[0].message
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_diagnostics_inside_blocks_are_not_duplicated() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_nested_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nif true {\n    lib.missing\n}\nif false {\n    import \"nope.mp\" as nope\n    nope.value\n}";
    let (items, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&uri));
    let mp017 = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP017".to_string())))
        .count();
    let mp018 = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .count();
    assert_eq!(mp017, 1, "{items:?}");
    assert_eq!(mp018, 1, "{items:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_prefer_open_module_document_over_disk() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_diag_dirty_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "fn stale() { return 1 }\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let mut docs = std::collections::HashMap::new();
    docs.insert(module_uri, "fn fresh() { return 2 }\n".to_string());
    let content = "import \"lib.mp\" as lib\nlib.stale";
    let (items, _) =
        MpDiagnostics::new().analyze_with_uri_and_documents(content, Some(&uri), &docs);
    let missing: Vec<_> = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .collect();
    assert_eq!(missing.len(), 1, "{items:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_alias_rename_does_not_leak_to_other_documents() {
    let mut docs = std::collections::HashMap::new();
    let first = "import \"a.mp\" as lib\nlib.value";
    let second = "import \"b.mp\" as lib\nlib.value";
    docs.insert("file:///main1.mp".to_string(), first.to_string());
    docs.insert("file:///main2.mp".to_string(), second.to_string());
    let edit = MpRename::new()
        .rename_workspace(first, Position::new(1, 0), "mod", "file:///main1.mp", &docs)
        .expect("alias rename");
    let changes = edit.changes.unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(changes.contains_key(&"file:///main1.mp".parse::<Uri>().unwrap()));
    let edits = changes.values().next().unwrap();
    assert_eq!(edits.len(), 2);
}

#[test]
fn module_member_references_ignore_nested_property_with_alias_name() {
    let dir =
        std::env::temp_dir().join(format!("mp_lsp_import_nested_prop_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "fn greet() { return 1 }\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let main_content =
        "import \"lib.mp\" as lib\nlet obj = { \"lib\": {} }\nobj.lib.greet()\nlib.greet()";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), main_content.to_string());
    let locations = MpDefinition::new()
        .references_workspace(main_content, Position::new(3, 4), &main_uri, &docs)
        .expect("module references");
    // Module declaration + only the real `lib.greet()` access.
    assert_eq!(locations.len(), 2, "{locations:?}");
    let main_locations = locations
        .iter()
        .filter(|loc| loc.uri.as_str() == main_uri)
        .count();
    assert_eq!(main_locations, 1);
    let _ = module_path;
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_member_rename_ignores_shadowed_locals_in_module() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(
        &module_path,
        "fn greet() { return 1 }\nfn other() {\n    let greet = 2\n    return greet\n}\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap()).unwrap();
    let main_content = "import \"lib.mp\" as lib\nlib.greet()";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), main_content.to_string());

    let locations = MpDefinition::new()
        .references_workspace(main_content, Position::new(1, 4), &main_uri, &docs)
        .expect("module references");
    let module_refs = locations.iter().filter(|loc| loc.uri == module_uri).count();
    assert_eq!(module_refs, 1, "{locations:?}");

    let edit = MpRename::new()
        .rename_workspace(
            main_content,
            Position::new(1, 4),
            "welcome",
            &main_uri,
            &docs,
        )
        .expect("module rename");
    let changes = edit.changes.unwrap();
    let module_edits = &changes[&module_uri];
    assert_eq!(module_edits.len(), 1, "{module_edits:?}");
    assert_eq!(module_edits[0].range.start.line, 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_suppress_unused_exports_of_imported_module() {
    let dir =
        std::env::temp_dir().join(format!("mp_lsp_module_export_lint_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    let module_source = "let version = \"1.0\"\nlet hidden = 2\n";
    std::fs::write(&module_path, module_source).unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(module_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let mut docs = std::collections::HashMap::new();
    docs.insert(uri.clone(), module_source.to_string());
    docs.insert(
        main_uri,
        "import \"lib.mp\" as lib\nlib.version".to_string(),
    );

    let (items, _) =
        MpDiagnostics::new().analyze_with_uri_and_documents(module_source, Some(&uri), &docs);
    let unused: Vec<_> = items
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP016".to_string())))
        .collect();
    // All top-level lets of an imported module are potential exports, so
    // MP016 unused warnings are suppressed while an importer document is open.
    assert!(unused.is_empty(), "{items:?}");

    // Without an open importer, both top-level lets are reported unused.
    let (standalone, _) = MpDiagnostics::new().analyze_with_uri(module_source, Some(&uri));
    let unused = standalone
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP016".to_string())))
        .count();
    assert_eq!(unused, 2, "{standalone:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_inside_import_string_lists_module_files() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_files_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    std::fs::write(dir.join("util.mp"), "let value = 2\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "ignored\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();

    let all = MpCompleter::new().complete_with_uri("import \"", Position::new(0, 8), Some(&uri));
    let labels: Vec<_> = all.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["lib.mp", "util.mp"]);

    let filtered =
        MpCompleter::new().complete_with_uri("import \"ut", Position::new(0, 10), Some(&uri));
    let labels: Vec<_> = filtered.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["util.mp"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_ignore_shadowed_module_alias_in_member_access() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_shadow_alias_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    let main_path = dir.join("main.mp");
    std::fs::write(&lib_path, "let value = 1\n").unwrap();
    std::fs::write(
        &main_path,
        "import \"lib.mp\" as lib\nfn f(lib) {\n  return lib.missing\n}\nlet a = lib.missing\nlet lib2 = {}\nfn g() {\n  let lib = {}\n  return lib.missing\n}\n",
    )
    .unwrap();
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let diagnostics = MpDiagnostics::new().analyze_with_uri(
        &std::fs::read_to_string(&main_path).unwrap(),
        Some(&main_uri),
    );
    let alias_diags: Vec<_> = diagnostics
        .0
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .collect();
    assert_eq!(alias_diags.len(), 1);
    assert_eq!(alias_diags[0].range.start.line, 4);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn diagnostics_resolve_module_exports_by_innermost_import_scope() {
    let dir =
        std::env::temp_dir().join(format!("mp_lsp_diag_scoped_import_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.mp"), "let alpha = 1\n").unwrap();
    std::fs::write(dir.join("b.mp"), "let beta = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    std::fs::write(
        &main_path,
        "import \"a.mp\" as lib\nfn f() {\n    import \"b.mp\" as lib\n    let x = lib.beta\n    let y = lib.alpha\n}\nlet z = lib.alpha\n",
    )
    .unwrap();
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let diagnostics = MpDiagnostics::new().analyze_with_uri(
        &std::fs::read_to_string(&main_path).unwrap(),
        Some(&main_uri),
    );
    let member_diags: Vec<_> = diagnostics
        .0
        .iter()
        .filter(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .collect();
    assert_eq!(member_diags.len(), 1, "{member_diags:?}");
    assert_eq!(member_diags[0].range.start.line, 4);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_inside_import_string_supports_directories() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_dirs_{}", std::process::id()));
    let modules = dir.join("modules");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();

    let directories =
        MpCompleter::new().complete_with_uri("import \"./", Position::new(0, 10), Some(&uri));
    assert_eq!(directories.len(), 1);
    assert_eq!(directories[0].label, "modules/");
    let CompletionTextEdit::Edit(edit) = directories[0].text_edit.as_ref().unwrap() else {
        panic!("expected plain text edit");
    };
    assert_eq!(edit.new_text, "./modules/");
    assert_eq!(edit.range.start, Position::new(0, 8));
    assert_eq!(edit.range.end, Position::new(0, 10));

    let files = MpCompleter::new().complete_with_uri(
        "import \"./modules/",
        Position::new(0, 18),
        Some(&uri),
    );
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].label, "lib.mp");
    let CompletionTextEdit::Edit(edit) = files[0].text_edit.as_ref().unwrap() else {
        panic!("expected plain text edit");
    };
    assert_eq!(edit.new_text, "./modules/lib.mp");
    assert_eq!(edit.range.start, Position::new(0, 8));

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn code_action_fixes_misspelled_module_export() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_typo_fix_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    let main_path = dir.join("main.mp");
    std::fs::write(&lib_path, "let old = 1\n").unwrap();
    let content = "import \"lib.mp\" as lib\nlet x = lib.grte\n";
    std::fs::write(&main_path, content).unwrap();
    let main_uri = Uri::from_file_path(main_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let module_uri = Uri::from_file_path(lib_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let mut documents = std::collections::HashMap::new();
    documents.insert(module_uri, "let greet = 1\n".to_string());

    let (diagnostics, _) =
        MpDiagnostics::new().analyze_with_uri_and_documents(content, Some(&main_uri), &documents);
    let member = diagnostics
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .unwrap();
    let actions = MpCodeActions::new().code_actions_with_documents(
        content,
        &main_uri,
        std::slice::from_ref(member),
        &documents,
    );
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Change 'grte' to 'greet'");
    let edit = actions[0].edit.as_ref().unwrap();
    let edits = edit
        .changes
        .as_ref()
        .unwrap()
        .get(&main_uri.parse().unwrap())
        .unwrap();
    assert_eq!(edits[0].new_text, "greet");
    assert_eq!(edits[0].range.start, Position::new(1, 12));
    assert_eq!(edits[0].range.end, Position::new(1, 16));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn code_action_creates_missing_import_module() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_create_mod_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main_path = dir.join("main.mp");
    let content = "import \"missing.mp\" as lib\nlet x = lib.missing\n";
    std::fs::write(&main_path, content).unwrap();
    let main_uri = Uri::from_file_path(main_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&main_uri));
    let missing = diagnostics
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP017".to_string())))
        .unwrap();
    let actions = MpCodeActions::new().code_actions_with_documents(
        content,
        &main_uri,
        std::slice::from_ref(missing),
        &std::collections::HashMap::new(),
    );
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Create module \"missing.mp\"");
    let Some(DocumentChanges::Operations(operations)) =
        actions[0].edit.as_ref().unwrap().document_changes.as_ref()
    else {
        panic!("expected create file operation");
    };
    let DocumentChangeOperation::Op(ResourceOp::Create(create)) = &operations[0] else {
        panic!("expected create operation");
    };
    assert_eq!(
        create.uri,
        Uri::from_file_path(dir.canonicalize().unwrap().join("missing.mp")).unwrap()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_import_path_requires_import_keyword_boundary() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_word_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "let myimport = \"li";
    let items = MpCompleter::new().complete_with_uri(content, Position::new(0, 19), Some(&uri));
    assert!(items.iter().all(|item| item.label != "lib.mp"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_import_path_returns_empty_without_matches() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_import_empty_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let items =
        MpCompleter::new().complete_with_uri("import \"zz", Position::new(0, 10), Some(&uri));
    assert!(items.is_empty());
    let unsaved = MpCompleter::new().complete("import \"", Position::new(0, 8));
    assert!(unsaved.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_member_references_ignore_shadowed_alias_in_importer() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_importer_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap()).unwrap();
    let main_content = "import \"lib.mp\" as lib\nlet a = lib.value\nfn f(lib) {\n    return lib.value\n}\nfn g() {\n    let lib = { \"value\": 2 }\n    return lib.value\n}\n";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), main_content.to_string());

    let locations = MpDefinition::new()
        .references_workspace(main_content, Position::new(1, 12), &main_uri, &docs)
        .expect("module references");
    let main_refs: Vec<_> = locations
        .iter()
        .filter(|loc| loc.uri.to_string() == main_uri)
        .map(|loc| loc.range.start.line)
        .collect();
    assert_eq!(main_refs, vec![1], "{locations:?}");

    let edit = MpRename::new()
        .rename_workspace(
            main_content,
            Position::new(1, 12),
            "renamed",
            &main_uri,
            &docs,
        )
        .expect("module rename");
    let changes = edit.changes.unwrap();
    let main_edits = &changes[&main_uri.parse().unwrap()];
    assert_eq!(main_edits.len(), 1, "{main_edits:?}");
    assert_eq!(main_edits[0].range.start.line, 1);
    assert!(changes.contains_key(&module_uri));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_export_completion_prefers_open_document_contents() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_complete_open_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    let main_path = dir.join("main.mp");
    std::fs::write(&lib_path, "let old = 1\n").unwrap();
    let content = "import \"lib.mp\" as lib\nlib.";
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(lib_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let mut documents = std::collections::HashMap::new();
    documents.insert(module_uri, "let fresh = 1\n".to_string());
    let items = MpCompleter::new().complete_with_uri_and_documents(
        content,
        Position::new(1, 4),
        Some(&main_uri),
        &documents,
    );
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["fresh"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_definition_and_signature_prefer_open_documents() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_dirty_def_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    let main_path = dir.join("main.mp");
    std::fs::write(&lib_path, "fn old() { return 1 }\n").unwrap();
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(lib_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let mut documents = std::collections::HashMap::new();
    documents.insert(
        module_uri.clone(),
        "fn fresh(a, b) { return a }\n".to_string(),
    );

    let content = "import \"lib.mp\" as lib\nlib.fresh(1, 2)";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        MpDefinition::new().goto_definition_with_documents(
            content,
            Position::new(1, 6),
            &main_uri,
            &documents,
        )
    else {
        panic!("expected module member definition from open document");
    };
    assert_eq!(location.uri.to_string(), module_uri);

    let help = MpSignatureHelp::new()
        .signature_help_with_uri_and_documents(
            content,
            Position::new(1, 11),
            Some(&main_uri),
            &documents,
        )
        .expect("module function signature from open document");
    assert_eq!(help.signatures[0].label, "lib.fresh(a, b)");
    assert_eq!(help.active_parameter, Some(0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_member_rename_includes_string_index_accesses() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_rename_index_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlet a = lib.value\nlet b = lib[\"value\"]\n";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), content.to_string());
    let edit = MpRename::new()
        .rename_workspace(content, Position::new(1, 12), "renamed", &main_uri, &docs)
        .expect("module rename");
    let changes = edit.changes.unwrap();
    let edits = &changes[&main_uri.parse().unwrap()];
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert_eq!(edits[0].new_text, "renamed");
    assert_eq!(edits[1].new_text, "renamed");
    assert_eq!(edits[1].range.start, Position::new(2, 13));
    assert_eq!(edits[1].range.end, Position::new(2, 18));

    let from_index = MpRename::new()
        .rename_workspace(content, Position::new(2, 14), "renamed", &main_uri, &docs)
        .expect("module rename from string index");
    let changes = from_index.changes.unwrap();
    let edits = &changes[&main_uri.parse().unwrap()];
    assert_eq!(edits.len(), 2, "{edits:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nested_property_access_does_not_resolve_as_module_member_definition() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_nested_def_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "fn greet() { return 1 }\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlet obj = { \"lib\": { \"greet\": 1 } }\nlet a = obj.lib.greet\nlet b = obj.lib[\"greet\"]\n";
    let definition = MpDefinition::new();
    assert!(
        definition
            .goto_definition(content, Position::new(2, 17), &uri)
            .is_none()
    );
    assert!(
        definition
            .goto_definition(content, Position::new(3, 19), &uri)
            .is_none()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn code_action_fixes_misspelled_module_export_in_string_index() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_typo_index_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    let main_path = dir.join("main.mp");
    std::fs::write(&lib_path, "let greet = 1\n").unwrap();
    let content = "import \"lib.mp\" as lib\nlet x = lib[\"grte\"]\n";
    std::fs::write(&main_path, content).unwrap();
    let main_uri = Uri::from_file_path(main_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&main_uri));
    let member = diagnostics
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP018".to_string())))
        .unwrap();
    let actions =
        MpCodeActions::new().code_actions(content, &main_uri, std::slice::from_ref(member));
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].title, "Change 'grte' to 'greet'");
    let edit = actions[0].edit.as_ref().unwrap();
    let edits = edit
        .changes
        .as_ref()
        .unwrap()
        .get(&main_uri.parse().unwrap())
        .unwrap();
    assert_eq!(edits[0].new_text, "\"greet\"");
    assert_eq!(edits[0].range.start, Position::new(1, 12));
    assert_eq!(edits[0].range.end, Position::new(1, 18));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn workspace_symbols_scan_disk_files_and_prefer_open_documents() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_ws_symbols_{}", std::process::id()));
    let nested = dir.join("src");
    let ignored = dir.join("target");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(&ignored).unwrap();
    std::fs::write(nested.join("lib.mp"), "let fresh = 1\nlet keep = 2\n").unwrap();
    std::fs::write(dir.join("main.mp"), "fn stale() { return 1 }\n").unwrap();
    std::fs::write(ignored.join("ignored.mp"), "let ignored = 1\n").unwrap();
    let lib_uri = Uri::from_file_path(nested.join("lib.mp").canonicalize().unwrap())
        .unwrap()
        .to_string();
    let mut docs = std::collections::HashMap::new();
    docs.insert(
        lib_uri.clone(),
        "let keep = 2\nfn fresh() { return 1 }\n".to_string(),
    );
    let root = dir.canonicalize().unwrap();
    let all = MpSymbols::new().workspace_symbols_in_roots(&docs, std::slice::from_ref(&root), "");
    let names: Vec<_> = all.iter().map(|symbol| symbol.name.as_str()).collect();
    assert_eq!(names, vec!["fresh", "keep", "stale"], "{all:?}");
    let fresh = all.iter().find(|symbol| symbol.name == "fresh").unwrap();
    assert_eq!(fresh.kind, SymbolKind::FUNCTION);
    assert_eq!(fresh.location.uri.to_string(), lib_uri);

    let query = MpSymbols::new().workspace_symbols_in_roots(&docs, &[root], "FRESH");
    assert_eq!(query.len(), 1);
    assert_eq!(query[0].name, "fresh");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_export_completion_ignores_shadowed_local_bindings() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_comp_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let completer = MpCompleter::new();

    let param = "import \"lib.mp\" as lib\nfn f(lib) {\n    lib.\n}\n";
    let param_items = completer.complete_with_uri(param, Position::new(2, 8), Some(&uri));
    assert!(param_items.iter().all(|item| item.label != "value"));

    let local = "import \"lib.mp\" as lib\nlet lib = 42\nlib.";
    let local_items = completer.complete_with_uri(local, Position::new(2, 4), Some(&uri));
    assert!(local_items.iter().all(|item| item.label != "value"));

    let after_fn = "import \"lib.mp\" as lib\nfn f(lib) { return lib }\nlib.";
    let items = completer
        .complete_with_uri(after_fn, Position::new(2, 4), Some(&uri))
        .iter()
        .map(|item| item.label.clone())
        .collect::<Vec<_>>();
    assert_eq!(items, vec!["value"]);

    let after_lambda = "import \"lib.mp\" as lib\nlet f = fn(lib) { return lib }\nlib.";
    let items = completer
        .complete_with_uri(after_lambda, Position::new(2, 4), Some(&uri))
        .iter()
        .map(|item| item.label.clone())
        .collect::<Vec<_>>();
    assert_eq!(items, vec!["value"]);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hover_ignores_module_origin_for_shadowed_aliases() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_hover_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content =
        "import \"lib.mp\" as lib\nfn f(lib) {\n    return lib.value\n}\nlet x = lib.value\n";

    let param_hover = MpHover::new()
        .hover_with_uri(content, Position::new(1, 5), Some(&uri))
        .unwrap();
    let text = format!("{:?}", param_hover.contents);
    assert!(!text.contains("Module imported from"), "{text}");

    let shadowed_member = MpHover::new()
        .hover_with_uri(content, Position::new(2, 16), Some(&uri))
        .unwrap();
    let text = format!("{:?}", shadowed_member.contents);
    assert!(!text.contains("Module export from"), "{text}");

    let module_member = MpHover::new()
        .hover_with_uri(content, Position::new(4, 13), Some(&uri))
        .unwrap();
    let text = format!("{:?}", module_member.contents);
    assert!(text.contains("Module export from"), "{text}");

    let with_index = format!("{content}let y = lib[\"value\"]\n");
    let index_hover = MpHover::new()
        .hover_with_uri(&with_index, Position::new(5, 15), Some(&uri))
        .unwrap();
    let text = format!("{:?}", index_hover.contents);
    assert!(text.contains("Module export from"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hover_ignores_module_origin_for_expression_body_param_shadowing() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_hover_expr_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nfn f(lib) lib.value\nlet g = fn(lib) lib.value\nlet x = lib.value\n";

    for position in [Position::new(1, 14), Position::new(2, 20)] {
        let hover = MpHover::new()
            .hover_with_uri(content, position, Some(&uri))
            .unwrap();
        let text = format!("{:?}", hover.contents);
        assert!(!text.contains("Module export from"), "{position:?}: {text}");
    }

    let hover = MpHover::new()
        .hover_with_uri(content, Position::new(3, 12), Some(&uri))
        .unwrap();
    let text = format!("{:?}", hover.contents);
    assert!(text.contains("Module export from"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn binding_visibility_ends_after_function_and_lambda_bodies() {
    let hover = MpHover::new();
    for content in [
        "fn f(len) {\n    1\n}\n\nlen",
        "let g = fn(len) {\n    1\n}\n\nlen",
    ] {
        let Some(tower_lsp_server::ls_types::Hover {
            contents:
                tower_lsp_server::ls_types::HoverContents::Scalar(
                    tower_lsp_server::ls_types::MarkedString::String(text),
                ),
            ..
        }) = hover.hover(content, Position::new(4, 1))
        else {
            panic!("expected builtin hover");
        };
        assert!(text.contains("Length of a string"), "{text}");
    }

    let signature = MpSignatureHelp::new();
    for content in [
        "fn f(len) {\n    1\n}\nlen(",
        "let g = fn(len) {\n    1\n}\nlen(",
    ] {
        let help = signature
            .signature_help(content, Position::new(3, 4))
            .expect("builtin signature");
        assert!(
            help.signatures[0].label.starts_with("len("),
            "{:?}",
            help.signatures[0].label
        );
    }
}

#[test]
fn initializer_expressions_do_not_shadow_their_own_binding() {
    let hover = MpHover::new();
    let initializer = "let len = len(\"abc\")\n";
    let Some(tower_lsp_server::ls_types::Hover {
        contents:
            tower_lsp_server::ls_types::HoverContents::Scalar(
                tower_lsp_server::ls_types::MarkedString::String(text),
            ),
        ..
    }) = hover.hover(initializer, Position::new(0, 11))
    else {
        panic!("expected builtin hover");
    };
    assert!(text.contains("Length of a string"), "{text}");

    let help = MpSignatureHelp::new()
        .signature_help("let len = len(", Position::new(0, 14))
        .expect("builtin signature in initializer");
    assert!(
        help.signatures[0].label.starts_with("len("),
        "{:?}",
        help.signatures[0].label
    );

    let same_line = "let len = 1; len\n";
    let Some(tower_lsp_server::ls_types::Hover {
        contents:
            tower_lsp_server::ls_types::HoverContents::Scalar(
                tower_lsp_server::ls_types::MarkedString::String(text),
            ),
        ..
    }) = hover.hover(same_line, Position::new(0, 14))
    else {
        panic!("expected plain hover");
    };
    assert_eq!(text, "**len**");

    // Deferred closures can still reference the binding they initialize.
    let recursive = "let len = fn() { len() }\n";
    let Some(tower_lsp_server::ls_types::Hover {
        contents:
            tower_lsp_server::ls_types::HoverContents::Scalar(
                tower_lsp_server::ls_types::MarkedString::String(text),
            ),
        ..
    }) = hover.hover(recursive, Position::new(0, 18))
    else {
        panic!("expected shadowed hover");
    };
    assert!(!text.contains("Length of a string"), "{text}");
}

#[test]
fn hover_does_not_resolve_properties_as_builtins_or_aliases() {
    let hover = MpHover::new();
    let property = "let obj = { \"len\": 1 }\nobj.len\n";
    let result = hover.hover(property, Position::new(1, 4));
    let Some(tower_lsp_server::ls_types::Hover {
        contents:
            tower_lsp_server::ls_types::HoverContents::Scalar(
                tower_lsp_server::ls_types::MarkedString::String(text),
            ),
        ..
    }) = result
    else {
        panic!("expected property hover");
    };
    assert_eq!(text, "**len**");

    let alias_property = "import \"lib.mp\" as lib\nlet obj = { \"lib\": 1 }\nobj.lib\n";
    let result = hover.hover(alias_property, Position::new(2, 4));
    let Some(tower_lsp_server::ls_types::Hover {
        contents:
            tower_lsp_server::ls_types::HoverContents::Scalar(
                tower_lsp_server::ls_types::MarkedString::String(text),
            ),
        ..
    }) = result
    else {
        panic!("expected property hover");
    };
    assert_eq!(text, "**lib**");

    let struct_field = "struct Point { len }\n";
    let result = hover.hover(struct_field, Position::new(0, 15));
    let Some(tower_lsp_server::ls_types::Hover {
        contents:
            tower_lsp_server::ls_types::HoverContents::Scalar(
                tower_lsp_server::ls_types::MarkedString::String(text),
            ),
        ..
    }) = result
    else {
        panic!("expected field hover");
    };
    assert_eq!(text, "**len**");
}

#[test]
fn completion_does_not_duplicate_shadowed_builtin_names() {
    let content = "let len = 1\nle";
    let items = MpCompleter::new().complete(content, Position::new(1, 2));
    let len_items: Vec<_> = items.iter().filter(|item| item.label == "len").collect();
    assert_eq!(len_items.len(), 1, "{items:?}");
    assert_eq!(len_items[0].detail.as_deref(), Some("int"));

    let function = "fn print(x) { return x }\npri";
    let items = MpCompleter::new().complete(function, Position::new(1, 3));
    let print_items: Vec<_> = items.iter().filter(|item| item.label == "print").collect();
    assert_eq!(print_items.len(), 1, "{items:?}");
    assert!(
        print_items[0]
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("fn(x)"))
    );
}

#[test]
fn hover_does_not_describe_builtin_for_shadowed_local() {
    let content = "let print = 1\nprint(1)\n";
    let hover = MpHover::new()
        .hover(content, Position::new(1, 0))
        .expect("hover");
    let text = format!("{:?}", hover.contents);
    assert!(text.contains("**print**"), "{text}");
    assert!(!text.contains("Print values"), "{text}");
}

#[test]
fn module_aliases_resolve_innermost_import_in_scope() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_scoped_import_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a_path = dir.join("a.mp");
    let b_path = dir.join("b.mp");
    std::fs::write(&a_path, "let alpha = 1\n").unwrap();
    std::fs::write(&b_path, "let beta = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let a_uri = Uri::from_file_path(a_path.canonicalize().unwrap()).unwrap();
    let b_uri = Uri::from_file_path(b_path.canonicalize().unwrap()).unwrap();
    let content = "import \"a.mp\" as lib\nfn first() {\n    import \"b.mp\" as lib\n    lib.beta\n}\nfn second() {\n    import \"a.mp\" as lib\n    lib.alpha\n}\nlet x = lib.alpha\n";

    let hover = MpHover::new();
    let inner = hover
        .hover_with_uri(content, Position::new(3, 8), Some(&uri))
        .unwrap();
    let text = format!("{:?}", inner.contents);
    assert!(text.contains("b.mp"), "{text}");
    assert!(!text.contains("a.mp"), "{text}");
    let outer = hover
        .hover_with_uri(content, Position::new(9, 12), Some(&uri))
        .unwrap();
    let text = format!("{:?}", outer.contents);
    assert!(text.contains("a.mp"), "{text}");
    assert!(!text.contains("b.mp"), "{text}");

    let definition = MpDefinition::new();
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(content, Position::new(3, 8), &uri)
    else {
        panic!("expected inner module member definition");
    };
    assert_eq!(location.uri, b_uri);
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(content, Position::new(9, 12), &uri)
    else {
        panic!("expected outer module member definition");
    };
    assert_eq!(location.uri, a_uri);

    let completions = MpCompleter::new().complete_with_uri(
        "import \"a.mp\" as lib\nfn first() {\n    import \"b.mp\" as lib\n    lib.\n}\n",
        Position::new(3, 8),
        Some(&uri),
    );
    let labels: Vec<_> = completions.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["beta"], "{labels:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_member_references_ignore_imports_shadowed_in_nested_scope() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_nested_import_ref_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a_path = dir.join("a.mp");
    let b_path = dir.join("b.mp");
    std::fs::write(&a_path, "let value = 1\n").unwrap();
    std::fs::write(&b_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let a_uri = Uri::from_file_path(a_path.canonicalize().unwrap()).unwrap();
    let b_uri = Uri::from_file_path(b_path.canonicalize().unwrap()).unwrap();
    let content = "import \"a.mp\" as lib\nlib.value\nfn f() {\n    import \"b.mp\" as lib\n    lib.value\n}\n";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), content.to_string());

    let definition = MpDefinition::new();
    let outer_locations = definition
        .references_workspace(content, Position::new(1, 4), &main_uri, &docs)
        .expect("outer references");
    let outer_a = outer_locations
        .iter()
        .filter(|loc| loc.uri == a_uri)
        .count();
    let outer_main: Vec<_> = outer_locations
        .iter()
        .filter(|loc| loc.uri.to_string() == main_uri)
        .map(|loc| loc.range.start.line)
        .collect();
    assert_eq!(outer_a, 1, "{outer_locations:?}");
    assert_eq!(outer_main, vec![1], "{outer_locations:?}");

    let inner_locations = definition
        .references_workspace(content, Position::new(4, 8), &main_uri, &docs)
        .expect("inner references");
    let inner_b = inner_locations
        .iter()
        .filter(|loc| loc.uri == b_uri)
        .count();
    let inner_main: Vec<_> = inner_locations
        .iter()
        .filter(|loc| loc.uri.to_string() == main_uri)
        .map(|loc| loc.range.start.line)
        .collect();
    assert_eq!(inner_b, 1, "{inner_locations:?}");
    assert_eq!(inner_main, vec![4], "{inner_locations:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_module_exports_inside_closed_string_index() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_closed_index_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\nlet other = 2\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlet a = lib[\"va\"]\n";
    let items = MpCompleter::new().complete_with_uri(content, Position::new(1, 15), Some(&uri));
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].label, "value");
    let CompletionTextEdit::Edit(edit) = items[0].text_edit.as_ref().unwrap() else {
        panic!("expected text edit");
    };
    assert_eq!(edit.range.start, Position::new(1, 13));
    assert_eq!(edit.range.end, Position::new(1, 15));
    assert_eq!(edit.new_text, "value");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn references_respect_scopes_and_ignore_properties() {
    let definition = MpDefinition::new();
    let content =
        "let x = 1\nlet obj = { \"x\": 2 }\nfn f() {\n    let x = 2\n    x\n}\nx\nobj.x\n";
    let references = definition
        .references(content, Position::new(6, 0), "file:///main.mp")
        .expect("top-level references");
    assert_eq!(references.len(), 2, "{references:?}");
    assert!(
        definition
            .references(content, Position::new(7, 4), "file:///main.mp")
            .is_none()
    );
    let inner = definition
        .references(content, Position::new(4, 4), "file:///main.mp")
        .expect("inner references");
    assert_eq!(inner.len(), 2, "{inner:?}");
    assert!(
        inner
            .iter()
            .any(|location| location.range.start == Position::new(3, 8))
    );
    assert!(
        inner
            .iter()
            .any(|location| location.range.start == Position::new(4, 4))
    );
}

#[test]
fn goto_definition_ignores_non_binding_identifiers_and_resolves_deferred_lets() {
    let definition = MpDefinition::new();
    let property = "let x = 1\nlet obj = { \"x\": 2 }\nobj.x\n";
    assert!(
        definition
            .goto_definition(property, Position::new(2, 4), "file:///main.mp")
            .is_none()
    );
    let struct_field = "let x = 1\nstruct Point { x }\n";
    assert!(
        definition
            .goto_definition(struct_field, Position::new(1, 15), "file:///main.mp")
            .is_none()
    );

    let deferred = "let f = fn() { later }\nlet later = 42\n";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(deferred, Position::new(0, 17), "file:///main.mp")
    else {
        panic!("expected deferred top-level definition");
    };
    assert_eq!(location.range.start, Position::new(1, 4));
}

#[test]
fn goto_definition_resolves_locals_shadowing_builtins() {
    let definition = MpDefinition::new();
    let top = "let print = 1\nprint\n";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(top, Position::new(1, 2), "file:///main.mp")
    else {
        panic!("expected shadowed top-level definition");
    };
    assert_eq!(location.range.start, Position::new(0, 4));

    let nested = "fn f() {\n    let len = 1\n    len\n}\n";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(nested, Position::new(2, 5), "file:///main.mp")
    else {
        panic!("expected shadowed nested definition");
    };
    assert_eq!(location.range.start, Position::new(1, 8));

    assert!(
        definition
            .goto_definition("print(1)", Position::new(0, 2), "file:///main.mp")
            .is_none()
    );
    let references = definition
        .references(top, Position::new(1, 2), "file:///main.mp")
        .expect("shadowed references");
    assert_eq!(references.len(), 2, "{references:?}");
}

#[test]
fn goto_definition_respects_scopes_and_parameters() {
    let definition = MpDefinition::new();
    let content = "let x = 1\nfn f(x) {\n    return x\n}\nx\n";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(content, Position::new(2, 11), "file:///main.mp")
    else {
        panic!("expected parameter definition");
    };
    assert_eq!(location.range.start, Position::new(1, 5));
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(content, Position::new(4, 0), "file:///main.mp")
    else {
        panic!("expected outer variable definition");
    };
    assert_eq!(location.range.start, Position::new(0, 4));

    let block = "let x = 1\nfn f() {\n    let x = 2\n    x\n}\n";
    let Some(tower_lsp_server::ls_types::GotoDefinitionResponse::Scalar(location)) =
        definition.goto_definition(block, Position::new(3, 4), "file:///main.mp")
    else {
        panic!("expected block-local definition");
    };
    assert_eq!(location.range.start, Position::new(2, 8));
}

#[test]
fn argument_hints_ignore_shadowed_and_qualified_builtins() {
    let completer = MpCompleter::new();
    let plain = completer.complete("map(", Position::new(0, 4));
    assert!(
        plain
            .iter()
            .any(|item| item.detail.as_deref() == Some("Array and callback function")),
        "{plain:?}"
    );
    let shadowed = completer.complete("let map = 1\nmap(", Position::new(1, 4));
    assert!(
        shadowed
            .iter()
            .all(|item| { item.detail.as_deref() != Some("Array and callback function") })
    );
    let qualified = completer.complete("lib.map(", Position::new(0, 8));
    assert!(
        qualified
            .iter()
            .all(|item| { item.detail.as_deref() != Some("Array and callback function") })
    );
}

#[test]
fn module_member_definition_ignores_shadowed_alias() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_def_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content =
        "import \"lib.mp\" as lib\nfn f(lib) {\n    return lib.value\n}\nlet x = lib.value\n";
    let definition = MpDefinition::new();
    assert!(
        definition
            .goto_definition(content, Position::new(2, 17), &uri)
            .is_none()
    );
    assert!(
        definition
            .goto_definition(content, Position::new(4, 13), &uri)
            .is_some()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn module_signature_help_ignores_shadowed_alias() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_sig_shadow_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "fn greet(a, b) { return a }\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nfn f(lib) {\n    lib.greet(\n}\nlet x = lib.greet(\n";
    let help = MpSignatureHelp::new();
    assert!(
        help.signature_help_with_uri(content, Position::new(2, 14), Some(&uri))
            .is_none()
    );
    let module_help = help
        .signature_help_with_uri(content, Position::new(4, 18), Some(&uri))
        .expect("module signature");
    assert_eq!(module_help.signatures[0].label, "lib.greet(a, b)");

    let nested = "import \"lib.mp\" as lib\nlet obj = { \"lib\": 1 }\nobj.lib.greet(\n";
    assert!(
        help.signature_help_with_uri(nested, Position::new(2, 14), Some(&uri))
            .is_none()
    );
    let global = "fn greet(a) { return a }\nfn f(lib) {\n    lib.greet(\n}\n";
    assert!(
        help.signature_help_with_uri(global, Position::new(2, 14), Some(&uri))
            .is_none()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn signature_help_ignores_shadowed_builtin_calls() {
    let help = MpSignatureHelp::new();
    let param = "fn f(print) {\n    print(\n}\n";
    assert!(help.signature_help(param, Position::new(1, 10)).is_none());
    let local = "let print = 1\nprint(";
    assert!(help.signature_help(local, Position::new(1, 6)).is_none());
    let plain = help
        .signature_help("print(", Position::new(0, 6))
        .expect("builtin signature");
    assert_eq!(plain.signatures[0].label, "print(...values)");
}

#[test]
fn module_member_rename_ignores_shadowed_reference_position() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_rename_shadow_pos_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module_path = dir.join("lib.mp");
    std::fs::write(&module_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_uri = Uri::from_file_path(module_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let content =
        "import \"lib.mp\" as lib\nfn f(lib) {\n    let value = 2\n    return lib.value\n}\n";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), content.to_string());

    let references =
        MpDefinition::new().references_workspace(content, Position::new(3, 16), &main_uri, &docs);
    assert!(
        references.as_ref().is_none_or(|locations| locations
            .iter()
            .all(|loc| loc.uri.to_string() != module_uri)),
        "{references:?}"
    );

    if let Some(edit) =
        MpRename::new().rename_workspace(content, Position::new(3, 16), "renamed", &main_uri, &docs)
        && let Some(changes) = edit.changes
    {
        assert!(
            !changes.contains_key(&module_uri.parse().unwrap()),
            "{changes:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn field_completion_does_not_leak_bindings_across_scopes() {
    let content = "struct Point { x, y }\nfn f() {\n    let p = Point(1, 2)\n}\np.";
    let outside = MpCompleter::new().complete(content, Position::new(4, 2));
    assert!(
        outside
            .iter()
            .all(|item| item.label != "x" && item.label != "y")
    );

    let inside_content = "struct Point { x, y }\nfn f() {\n    let p = Point(1, 2)\n    p.\n}";
    let inside = MpCompleter::new().complete(inside_content, Position::new(3, 6));
    let labels: Vec<_> = inside.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"x") && labels.contains(&"y"), "{labels:?}");
}

#[test]
fn completion_keeps_parameters_visible_in_unclosed_blocks() {
    let content = "fn f(param) {\n    \n";
    let labels: Vec<String> = MpCompleter::new()
        .complete(content, Position::new(1, 4))
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(labels.iter().any(|label| label == "param"), "{labels:?}");
}

#[test]
fn field_completion_respects_parameter_shadowing() {
    let function_content = "struct Point { x, y }\nlet p = Point(1, 2)\nfn f(p) {\n    p.\n}\n";
    let function_items = MpCompleter::new().complete(function_content, Position::new(3, 6));
    let labels: Vec<_> = function_items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert!(
        !labels.contains(&"x") && !labels.contains(&"y"),
        "{labels:?}"
    );

    let lambda_content =
        "struct Point { x, y }\nlet p = Point(1, 2)\nlet take = fn(p) {\n    p.\n}\n";
    let lambda_items = MpCompleter::new().complete(lambda_content, Position::new(3, 6));
    let labels: Vec<_> = lambda_items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert!(
        !labels.contains(&"x") && !labels.contains(&"y"),
        "{labels:?}"
    );
}

#[test]
fn variable_completion_respects_parameters_and_scopes() {
    let content = "let outer = 1\nfn f(param) {\n    let inner = 2\n    \n}\nfn g(other) {\n    let hidden = 3\n}\nouter\n";
    let inside = MpCompleter::new().complete(content, Position::new(3, 4));
    let inside_labels: Vec<_> = inside.iter().map(|item| item.label.as_str()).collect();
    for expected in ["outer", "f", "param", "inner"] {
        assert!(
            inside_labels.contains(&expected),
            "missing {expected}: {inside_labels:?}"
        );
    }
    for leaked in ["other", "hidden"] {
        assert!(
            !inside_labels.contains(&leaked),
            "unexpected {leaked}: {inside_labels:?}"
        );
    }

    let outside = MpCompleter::new().complete(content, Position::new(8, 0));
    let outside_labels: Vec<_> = outside.iter().map(|item| item.label.as_str()).collect();
    for expected in ["outer", "f", "g"] {
        assert!(
            outside_labels.contains(&expected),
            "missing {expected}: {outside_labels:?}"
        );
    }
    for leaked in ["param", "inner", "other", "hidden"] {
        assert!(
            !outside_labels.contains(&leaked),
            "unexpected {leaked}: {outside_labels:?}"
        );
    }
}

#[test]
fn field_completion_respects_expression_body_parameter_shadowing() {
    let function_content = "struct Point { x, y }\nlet p = Point(1, 2)\nfn f(p) p.\n";
    let items = MpCompleter::new().complete(function_content, Position::new(2, 10));
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(
        !labels.contains(&"x") && !labels.contains(&"y"),
        "{labels:?}"
    );

    let lambda_content = "struct Point { x, y }\nlet p = Point(1, 2)\nlet take = fn(p) p.\n";
    let items = MpCompleter::new().complete(lambda_content, Position::new(2, 19));
    let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(
        !labels.contains(&"x") && !labels.contains(&"y"),
        "{labels:?}"
    );
}

#[test]
fn variable_completion_hides_let_binding_in_its_initializer() {
    let content = "let result = res";
    let labels: Vec<String> = MpCompleter::new()
        .complete(content, Position::new(0, 16))
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(!labels.iter().any(|label| label == "result"), "{labels:?}");
}

#[test]
fn variable_completion_does_not_leak_function_or_lambda_parameters() {
    let content = "fn f(param) {\n    let inner = 1\n}\n\n";
    let labels: Vec<String> = MpCompleter::new()
        .complete(content, Position::new(4, 0))
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(!labels.iter().any(|label| label == "param"), "{labels:?}");
    assert!(!labels.iter().any(|label| label == "inner"), "{labels:?}");
    assert!(labels.iter().any(|label| label == "f"), "{labels:?}");

    let lambda = "let fnv = fn(param) {\n    param\n}\n\n";
    let labels: Vec<String> = MpCompleter::new()
        .complete(lambda, Position::new(4, 0))
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(!labels.iter().any(|label| label == "param"), "{labels:?}");
    assert!(labels.iter().any(|label| label == "fnv"), "{labels:?}");
}

#[test]
fn completion_works_on_trailing_blank_line() {
    let completer = MpCompleter::new();
    for content in ["let value = 1\n", "let value = 1\r\n"] {
        let items = completer.complete(content, Position::new(1, 0));
        let labels: Vec<_> = items.iter().map(|item| item.label.as_str()).collect();
        assert!(labels.contains(&"value"), "{content:?}: {labels:?}");
    }
}

#[test]
fn nested_property_completion_does_not_resolve_module_alias() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_nested_comp_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nlet obj = { \"lib\": 1 }\nobj.lib.";
    let items = MpCompleter::new().complete_with_uri(content, Position::new(2, 8), Some(&uri));
    assert!(items.iter().all(|item| item.label != "value"), "{items:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn document_highlights_include_deferred_top_level_references() {
    let content = "let f = fn() { later }\nlet later = 42\nlater\n";
    let highlights = MpRename::new()
        .document_highlights(
            content,
            Position::new(0, 16),
            "file:///main.mp",
            &std::collections::HashMap::new(),
        )
        .expect("deferred highlights");
    assert_eq!(highlights.len(), 3, "{highlights:?}");
    assert_eq!(highlights[0].range.start, Position::new(0, 15));
    assert_eq!(highlights[1].range.start, Position::new(1, 4));
    assert_eq!(highlights[2].range.start, Position::new(2, 0));
}

#[test]
fn document_highlights_answer_local_and_module_member_occurrences() {
    let content = "let value = 1\nlet other = value + value\n";
    let highlights = MpRename::new()
        .document_highlights(
            content,
            Position::new(1, 14),
            "file:///main.mp",
            &std::collections::HashMap::new(),
        )
        .expect("local highlights");
    assert_eq!(highlights.len(), 3, "{highlights:?}");
    assert_eq!(highlights[0].range.start.line, 0);
    assert_eq!(highlights[1].range.start.line, 1);
    assert_eq!(highlights[2].range.start.line, 1);

    let dir = std::env::temp_dir().join(format!("mp_lsp_highlight_mod_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let main_uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let module_content = "import \"lib.mp\" as lib\nlet a = lib.value\nlet b = lib[\"value\"]\n";
    let mut docs = std::collections::HashMap::new();
    docs.insert(main_uri.clone(), module_content.to_string());
    let module_highlights = MpRename::new()
        .document_highlights(module_content, Position::new(1, 12), &main_uri, &docs)
        .expect("module highlights");
    assert_eq!(module_highlights.len(), 2, "{module_highlights:?}");
    assert_eq!(module_highlights[0].range.start, Position::new(1, 12));
    assert_eq!(module_highlights[1].range.start, Position::new(2, 13));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn completion_suggests_module_exports_inside_string_index() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_index_comp_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.mp"),
        "let value = 1\nfn other() { return 2 }\n",
    )
    .unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let completer = MpCompleter::new();

    let all = completer.complete_with_uri(
        "import \"lib.mp\" as lib\nlet a = lib[\"",
        Position::new(1, 13),
        Some(&uri),
    );
    let labels: Vec<_> = all.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, vec!["value", "other"]);

    let filtered = completer.complete_with_uri(
        "import \"lib.mp\" as lib\nlet a = lib[\"va",
        Position::new(1, 15),
        Some(&uri),
    );
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].label, "value");
    let CompletionTextEdit::Edit(edit) = filtered[0].text_edit.as_ref().unwrap() else {
        panic!("expected text edit");
    };
    assert_eq!(edit.range.start, Position::new(1, 13));
    assert_eq!(edit.range.end, Position::new(1, 15));
    assert_eq!(edit.new_text, "value");

    let shadowed = "import \"lib.mp\" as lib\nfn f(lib) {\n    let a = lib[\"";
    let items = completer.complete_with_uri(shadowed, Position::new(2, 17), Some(&uri));
    assert!(items.iter().all(|item| item.label != "value"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn document_links_resolve_import_paths() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_doc_links_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib_path = dir.join("lib.mp");
    std::fs::write(&lib_path, "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let uri = Uri::from_file_path(&main_path).unwrap().to_string();
    let content = "import \"lib.mp\" as lib\nimport \"missing.mp\" as gone\nlet x = lib.value\n";
    let links = mp_lang_lsp::modules::document_links(content, &uri);
    assert_eq!(links.len(), 1, "{links:?}");
    assert_eq!(
        links[0].target,
        Some(Uri::from_file_path(lib_path.canonicalize().unwrap()).unwrap())
    );
    assert_eq!(links[0].range.start, Position::new(0, 7));
    assert_eq!(links[0].range.end, Position::new(0, 15));
    assert_eq!(links[0].tooltip.as_deref(), Some("Open module \"lib.mp\""));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn folding_ranges_cover_multiline_brace_blocks() {
    use mp_lang_lsp::folding::MpFoldingRanges;
    let content = "fn f() {\n    if true {\n        return 1\n    }\n}\nstruct Point { x, y }\n";
    let ranges = MpFoldingRanges::new().folding_ranges(content);
    assert_eq!(ranges.len(), 2, "{ranges:?}");
    assert_eq!((ranges[0].start_line, ranges[0].end_line), (0, 4));
    assert_eq!((ranges[1].start_line, ranges[1].end_line), (1, 3));
}

#[test]
fn code_action_removes_unused_import() {
    let dir = std::env::temp_dir().join(format!("mp_lsp_remove_import_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let content = "import \"lib.mp\" as unused\nlet x = 1\n";
    std::fs::write(&main_path, content).unwrap();
    let main_uri = Uri::from_file_path(main_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&main_uri));
    let unused = diagnostics
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP016".to_string())))
        .unwrap();
    let actions =
        MpCodeActions::new().code_actions(content, &main_uri, std::slice::from_ref(unused));
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].title, "Remove unused import 'unused'");
    let edit = actions[0].edit.as_ref().unwrap();
    let edits = edit
        .changes
        .as_ref()
        .unwrap()
        .get(&main_uri.parse().unwrap())
        .unwrap();
    assert_eq!(edits[0].range.start, Position::new(0, 0));
    assert_eq!(edits[0].range.end, Position::new(1, 0));
    assert_eq!(edits[0].new_text, "");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn code_action_removes_unused_import_with_semicolon() {
    let dir =
        std::env::temp_dir().join(format!("mp_lsp_remove_import_semi_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let content = "import \"lib.mp\" as unused;\nlet x = 1\n";
    std::fs::write(&main_path, content).unwrap();
    let main_uri = Uri::from_file_path(main_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&main_uri));
    let unused = diagnostics
        .iter()
        .find(|d| d.code == Some(NumberOrString::String("MP016".to_string())))
        .unwrap();
    let actions =
        MpCodeActions::new().code_actions(content, &main_uri, std::slice::from_ref(unused));
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0].title, "Remove unused import 'unused'");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn code_action_removes_only_unused_import_statement() {
    let dir = std::env::temp_dir().join(format!(
        "mp_lsp_remove_import_partial_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.mp"), "let value = 1\n").unwrap();
    let main_path = dir.join("main.mp");
    let content = "import \"lib.mp\" as first; import \"lib.mp\" as second\nlet x = 1\n";
    std::fs::write(&main_path, content).unwrap();
    let main_uri = Uri::from_file_path(main_path.canonicalize().unwrap())
        .unwrap()
        .to_string();
    let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri(content, Some(&main_uri));
    let unused: Vec<_> = diagnostics
        .iter()
        .filter(|d| {
            d.code == Some(NumberOrString::String("MP016".to_string())) && d.range.start.line == 0
        })
        .collect();
    assert_eq!(unused.len(), 2, "{diagnostics:?}");
    let actions =
        MpCodeActions::new().code_actions(content, &main_uri, std::slice::from_ref(unused[0]));
    let edit = actions[0]
        .edit
        .as_ref()
        .unwrap()
        .changes
        .as_ref()
        .unwrap()
        .get(&main_uri.parse().unwrap())
        .unwrap()[0]
        .clone();
    assert_eq!(edit.range.start, Position::new(0, 0));
    assert_eq!(edit.range.end, Position::new(0, 25));
    let chars: Vec<char> = content.chars().collect();
    let start = edit.range.start.character as usize;
    let end = edit.range.end.character as usize;
    let edited: String = chars[..start]
        .iter()
        .chain(edit.new_text.chars().collect::<Vec<_>>().iter())
        .chain(chars[end..].iter())
        .collect();
    assert!(edited.contains("import \"lib.mp\" as second"), "{edited}");

    let comment_content = "import \"lib.mp\" as unused // keep\nlet x = 1\n";
    let (diagnostics, _) = MpDiagnostics::new().analyze_with_uri(comment_content, Some(&main_uri));
    let unused = diagnostics
        .iter()
        .find(|d| {
            d.code == Some(NumberOrString::String("MP016".to_string())) && d.range.start.line == 0
        })
        .unwrap();
    let actions =
        MpCodeActions::new().code_actions(comment_content, &main_uri, std::slice::from_ref(unused));
    let edit = actions[0]
        .edit
        .as_ref()
        .unwrap()
        .changes
        .as_ref()
        .unwrap()
        .get(&main_uri.parse().unwrap())
        .unwrap()[0]
        .clone();
    let chars: Vec<char> = comment_content.chars().collect();
    let start = edit.range.start.character as usize;
    let end = edit.range.end.character as usize;
    let edited: String = chars[..start]
        .iter()
        .chain(edit.new_text.chars().collect::<Vec<_>>().iter())
        .chain(chars[end..].iter())
        .collect();
    assert!(edited.contains("// keep"), "{edited}");
    assert!(!edited.contains("import"), "{edited}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn folding_ranges_include_multiline_comments() {
    use mp_lang_lsp::folding::MpFoldingRanges;
    let content = "/* first\nsecond\nthird */\nfn f() {\n    return 1\n}\n";
    let ranges = MpFoldingRanges::new().folding_ranges(content);
    assert_eq!(ranges.len(), 2, "{ranges:?}");
    assert_eq!((ranges[0].start_line, ranges[0].end_line), (0, 2));
    assert_eq!(
        ranges[0].kind,
        Some(tower_lsp_server::ls_types::FoldingRangeKind::Comment)
    );
    assert_eq!((ranges[1].start_line, ranges[1].end_line), (3, 5));
}
