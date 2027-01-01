use mp_lang::{lexer::tokenize_with_errors, parser::parse};
use mp_lang_formatter::format_code;

#[test]
fn formatter_preserves_line_comments_after_unicode_content() {
    let source = "let s = \"你好\" // 注释\n/* 块注释 */\nlet t = s\n";
    let formatted = assert_formats_cleanly(source);
    assert!(formatted.contains("// 注释"), "{formatted}");
    assert!(formatted.contains("/* 块注释 */"), "{formatted}");
}

#[test]
fn formatter_can_be_reused_across_calls() {
    let mut formatter = mp_lang_formatter::Formatter::new();
    let first = formatter.format("let x=1").unwrap();
    let second = formatter.format("let y=2").unwrap();
    assert_eq!(first, "let x = 1;\n");
    assert_eq!(second, "let y = 2;\n");
}

#[test]
fn formatter_empty_object_roundtrip() {
    let formatted = format_code("let x = {}").unwrap();
    assert_eq!(formatted.trim(), "let x = {};");
    let (tokens, errors) = tokenize_with_errors(&formatted);
    assert!(errors.is_empty());
    let ast = parse(tokens);
    assert!(!ast.is_empty());
}

#[test]
fn formatter_preserves_comments_and_blank_lines() {
    let source = "// header\nlet x = 1;\n\n/* block */\nlet y = 2; // trailing\n";
    let formatted = format_code(source).unwrap();
    assert!(formatted.contains("// header"), "{formatted}");
    assert!(formatted.contains("/* block */"), "{formatted}");
    assert!(formatted.contains("// trailing"), "{formatted}");
    assert!(
        formatted.contains("let x = 1;\n\n"),
        "blank line lost: {formatted}"
    );
}

#[test]
fn formatter_normalizes_property_access_to_dot() {
    let formatted = format_code("let o = {\"a\": 1}; o:a").unwrap();
    assert!(formatted.contains("o.a"), "{formatted}");
}

fn assert_formats_cleanly(source: &str) -> String {
    let formatted = format_code(source).unwrap();
    let (tokens, lexer_errors) = tokenize_with_errors(&formatted);
    assert!(lexer_errors.is_empty(), "lexer errors: {lexer_errors:?}");
    let (_, parser_errors) = mp_lang::parser::parse_with_errors(tokens);
    assert!(parser_errors.is_empty(), "parser errors: {parser_errors:?}");
    let formatted_again = format_code(&formatted).unwrap();
    assert_eq!(formatted, formatted_again, "formatter is not idempotent");
    formatted
}

#[test]
fn formatting_is_idempotent_and_parseable_for_all_examples() {
    let examples_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut count = 0;
    for entry in std::fs::read_dir(examples_dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("mp") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        assert_formats_cleanly(&source);
        count += 1;
    }
    assert!(count > 0, "no example files found");
}

#[test]
fn comments_inside_expressions_remain_inside_constructs() {
    let source = r#"// top
let arr = [
    // first
    1, // after one
    /* second */ 2
]
let obj = {
    // key comment
    "a": 1,
    "b": 2 // trailing b
}
let r = add(
    // arg
    1,
    2
)
"#;
    let formatted = assert_formats_cleanly(source);
    let arr_start = formatted.find("let arr = [").unwrap();
    let arr_end = formatted.find("];").unwrap();
    let arr_body = &formatted[arr_start..arr_end];
    assert!(arr_body.contains("// first"), "{formatted}");
    assert!(arr_body.contains("// after one"), "{formatted}");
    assert!(arr_body.contains("/* second */"), "{formatted}");
    assert!(arr_body.contains("1,"), "{formatted}");
    assert!(arr_body.contains("2"), "{formatted}");

    let obj_start = formatted.find("let obj = {").unwrap();
    let obj_end = formatted.find("};").unwrap();
    let obj_body = &formatted[obj_start..obj_end];
    assert!(obj_body.contains("// key comment"), "{formatted}");
    assert!(obj_body.contains("// trailing b"), "{formatted}");

    let call_start = formatted.find("let r = add(").unwrap();
    let call_end = formatted.find(");").unwrap();
    let call_body = &formatted[call_start..call_end];
    assert!(call_body.contains("// arg"), "{formatted}");
}

#[test]
fn block_blank_lines_do_not_grow_between_format_runs() {
    let source =
        "fn f(x) {\n    return x\n}\nif true {\n    let y = 1\n    y\n}\nwhile false {\n    1\n}\n";
    let formatted = assert_formats_cleanly(source);
    assert!(!formatted.contains("{\n\n"), "{formatted}");
}

#[test]
fn import_statements_keep_comments_and_escape_paths() {
    let source = "// header\nimport   \"lib/\" as lib   // trailing\nimport \"a\\\"b.mp\" as ab\nlet x = lib.value\n";
    let formatted = assert_formats_cleanly(source);
    assert!(formatted.contains("// header\n"), "{formatted}");
    assert!(formatted.contains("import \"lib/\" as lib"), "{formatted}");
    assert!(formatted.contains("// trailing"), "{formatted}");
    assert!(
        formatted.contains("import \"a\\\"b.mp\" as ab"),
        "{formatted}"
    );
}
