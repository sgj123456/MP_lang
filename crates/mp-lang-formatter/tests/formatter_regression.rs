use mp_lang::{lexer::tokenize_with_errors, parser::parse};
use mp_lang_formatter::format_code;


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
    assert!(formatted.contains("let x = 1;\n\n"), "blank line lost: {formatted}");
}

#[test]
fn formatter_normalizes_property_access_to_dot() {
    let formatted = format_code("let o = {\"a\": 1}; o:a").unwrap();
    assert!(formatted.contains("o.a"), "{formatted}");
}
