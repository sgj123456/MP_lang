use std::fs;

use mp_lang::InterpreterError;

/// Format a source diagnostic with line, column and a caret under the source
/// snippet. Columns follow the lexer convention (1-based, UTF-16 units).
pub fn format_diagnostic(
    source: &str,
    filename: &str,
    line: usize,
    column: usize,
    message: &str,
) -> String {
    format_diagnostic_with_severity("error", source, filename, line, column, message)
}

/// Like `format_diagnostic`, with a configurable severity label such as
/// `warning` for lint output.
pub fn format_diagnostic_with_severity(
    severity: &str,
    source: &str,
    filename: &str,
    line: usize,
    column: usize,
    message: &str,
) -> String {
    let line = line.max(1);
    let column = column.max(1);
    let source_line = source.lines().nth(line - 1).unwrap_or("");
    let prefix = utf16_prefix(source_line, column - 1);
    let caret: String = prefix
        .chars()
        .map(|ch| if ch == '\t' { '\t' } else { ' ' })
        .collect();
    let width = line.to_string().len().max(2);
    let gutter = " ".repeat(width);
    format!(
        "{severity}: {message}\n --> {filename}:{line}:{column}\n{gutter} |\n{line:>width$} | {source_line}\n{gutter} | {caret}^"
    )
}

fn utf16_prefix(line: &str, units: usize) -> String {
    let mut used = 0usize;
    let mut prefix = String::new();
    for ch in line.chars() {
        if used >= units {
            break;
        }
        used += ch.len_utf16();
        prefix.push(ch);
    }
    prefix
}

fn format_runtime_error(source: &str, filename: &str, error: &InterpreterError) -> String {
    let message = error.root_cause().to_string();
    let mut output = match error.source_span() {
        Some(span) => format_diagnostic(source, filename, span.line, span.column, &message),
        None => format!("error: {message}"),
    };
    for frame in error.call_stack() {
        output.push_str(&format!(
            "\n  in {} (called at {filename}:{}:{})",
            frame.function, frame.span.line, frame.span.column
        ));
    }
    output
}

pub fn run_file(filename: &str) -> Result<(), String> {
    run_file_with_args(filename, Vec::new())
}

/// Run a source file, exposing `script_args` through the `args()` builtin.
pub fn run_file_with_args(filename: &str, script_args: Vec<String>) -> Result<(), String> {
    let source = fs::read_to_string(filename).map_err(|e| format!("error: {filename}: {e}"))?;
    let (tokens, lexer_errors) = mp_lang::lexer::tokenize_with_errors(&source);
    if !lexer_errors.is_empty() {
        let messages: Vec<String> = lexer_errors
            .iter()
            .map(|e| {
                format_diagnostic(
                    &source,
                    filename,
                    e.span.line,
                    e.span.column,
                    &e.to_string(),
                )
            })
            .collect();
        return Err(messages.join("\n"));
    }
    let (stmts, parser_errors) = mp_lang::parser::parse_with_errors(tokens);
    if !parser_errors.is_empty() {
        let messages: Vec<String> = parser_errors
            .iter()
            .map(|e| {
                let span = e.span();
                let message = if e.message().is_empty() {
                    e.kind().to_string()
                } else {
                    e.message().to_string()
                };
                format_diagnostic(&source, filename, span.line, span.column, &message)
            })
            .collect();
        return Err(messages.join("\n"));
    }
    let base_dir = std::path::Path::new(filename)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(std::path::Path::to_path_buf);
    mp_lang::runtime::eval::eval_file_with_args(stmts, script_args, base_dir)
        .map(|_| ())
        .map_err(|e| format_runtime_error(&source, filename, &e))
}

/// Format a runtime/lexer/parser error for a single REPL line.
pub fn format_repl_error(source: &str, error: &InterpreterError) -> String {
    format_runtime_error(source, "<repl>", error)
}

pub fn format_repl_lexer_error(source: &str, error: &mp_lang::lexer::LexerError) -> String {
    format_diagnostic(
        source,
        "<repl>",
        error.span.line,
        error.span.column,
        &error.to_string(),
    )
}

pub fn format_repl_parser_error(source: &str, error: &mp_lang::parser::ParserError) -> String {
    let span = error.span();
    let message = if error.message().is_empty() {
        error.kind().to_string()
    } else {
        error.message().to_string()
    };
    format_diagnostic(source, "<repl>", span.line, span.column, &message)
}
