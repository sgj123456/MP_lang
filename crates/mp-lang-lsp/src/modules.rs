use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use tower_lsp_server::ls_types::*;

use crate::rename::WorkspaceOccurrence;
use crate::shared::{find_import_path_for_alias, parse_document, resolve_import_path};
use mp_lang::lexer::{Span, Token, TokenKind};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

/// Parse a module source and return its top-level exported binding names.
/// Returns `None` when the module has lexical or syntax errors.
pub fn module_exports(source: &str) -> Option<HashSet<String>> {
    let document = parse_document(source);
    if !document.lexer_errors.is_empty() || !document.parser_errors.is_empty() {
        return None;
    }
    let mut exports = HashSet::new();
    for stmt in &document.ast {
        match &stmt.kind {
            StmtKind::Let { name, .. }
            | StmtKind::Function { name, .. }
            | StmtKind::Struct { name, .. } => {
                exports.insert(name.clone());
            }
            StmtKind::Import { alias, .. } => {
                exports.insert(alias.clone());
            }
            _ => {}
        }
    }
    Some(exports)
}

/// If `position` is on the member name of `alias.member`, return
/// `(alias, member)`.
pub fn module_member_at(tokens: &[Token], line: usize, col: usize) -> Option<(String, String)> {
    for (index, token) in tokens.iter().enumerate() {
        let width = token.width();
        if token.span.line != line
            || col < token.span.column
            || col >= token.span.column.saturating_add(width)
        {
            continue;
        }
        let TokenKind::Identifier(member) = &token.kind else {
            continue;
        };
        let mut previous = tokens[..index].iter().rev().filter(|token| {
            !matches!(
                token.kind,
                TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
            )
        });
        let dot = previous.next()?;
        if !matches!(dot.kind, TokenKind::Dot | TokenKind::Colon) {
            continue;
        }
        let receiver = previous.next()?;
        let TokenKind::Identifier(alias) = &receiver.kind else {
            continue;
        };
        return Some((alias.clone(), member.clone()));
    }
    None
}

/// Resolve a module member reference (`alias.member`) to every occurrence of
/// the exported member: declarations/usages in the module file plus
/// `alias.member` accesses in the current and other open documents that import
/// the same canonical module file.
pub fn module_member_occurrences(
    content: &str,
    position: Position,
    uri: &str,
    documents: &HashMap<String, String>,
) -> Option<(String, Vec<WorkspaceOccurrence>)> {
    let document = parse_document(content);
    if !document.lexer_errors.is_empty() {
        return None;
    }
    let line = position.line as usize + 1;
    let col = position.character as usize + 1;
    let (alias, member) = module_member_at(&document.tokens, line, col)?;
    let import_path = find_import_path_for_alias(&document.ast, &alias)?;
    let target = resolve_import_path(&import_path, uri)?;
    let module_uri = Uri::from_file_path(&target)?.to_string();
    let module_source = documents
        .get(&module_uri)
        .cloned()
        .or_else(|| std::fs::read_to_string(&target).ok())?;

    let mut occurrences = Vec::new();
    let mut seen: HashSet<(String, usize, usize)> = HashSet::new();
    let mut push = |doc_uri: &str, span: Span| {
        if seen.insert((doc_uri.to_string(), span.line, span.column)) {
            occurrences.push(WorkspaceOccurrence {
                uri: doc_uri.to_string(),
                span,
            });
        }
    };

    if let Some(spans) =
        crate::rename::MpRename::new().document_binding_occurrences(&module_source, &member)
    {
        for span in spans {
            push(&module_uri, span);
        }
    }

    let mut seen_home = false;
    for (doc_uri, doc_content) in documents {
        let doc_content = if doc_uri == uri {
            seen_home = true;
            content
        } else {
            doc_content.as_str()
        };
        collect_member_accesses(doc_uri, doc_content, &target, &member, &mut push);
    }
    if !seen_home {
        collect_member_accesses(uri, content, &target, &member, &mut push);
    }

    occurrences.sort_by(|a, b| {
        (a.uri.as_str(), a.span.line, a.span.column).cmp(&(
            b.uri.as_str(),
            b.span.line,
            b.span.column,
        ))
    });
    (!occurrences.is_empty()).then_some((member, occurrences))
}

fn collect_member_accesses(
    doc_uri: &str,
    doc_content: &str,
    target: &std::path::Path,
    member: &str,
    push: &mut impl FnMut(&str, Span),
) {
    let document = parse_document(doc_content);
    if !document.lexer_errors.is_empty() {
        return;
    }
    let mut aliases = HashSet::new();
    for (path, alias) in collect_import_bindings(&document.ast) {
        if let Some(resolved) = resolve_import_path(&path, doc_uri)
            && resolved == target
        {
            aliases.insert(alias);
        }
    }
    if aliases.is_empty() {
        return;
    }
    let significant: Vec<&Token> = document
        .tokens
        .iter()
        .filter(|token| {
            !matches!(
                token.kind,
                TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
            )
        })
        .collect();
    for (index, window) in significant.windows(3).enumerate() {
        let [receiver, separator, field] = window else {
            continue;
        };
        let receiver_is_property = index > 0
            && matches!(
                significant[index - 1].kind,
                TokenKind::Dot | TokenKind::Colon
            );
        if !receiver_is_property
            && let TokenKind::Identifier(alias) = &receiver.kind
            && aliases.contains(alias)
            && matches!(separator.kind, TokenKind::Dot | TokenKind::Colon)
            && matches!(&field.kind, TokenKind::Identifier(name) if name == member)
        {
            push(doc_uri, field.span);
        }
    }
}

/// Collect `(path, alias)` bindings for all `import` statements in `ast`.
pub fn collect_import_bindings(ast: &[Stmt]) -> Vec<(String, String)> {
    fn in_expr(expr: &Expr, out: &mut Vec<(String, String)>) {
        if let ExprKind::Block(stmts) = &expr.kind {
            for stmt in stmts {
                in_stmt(stmt, out);
            }
        }
        for child in expr.children() {
            in_expr(child, out);
        }
    }

    fn in_stmt(stmt: &Stmt, out: &mut Vec<(String, String)>) {
        match &stmt.kind {
            StmtKind::Import { path, alias, .. } => out.push((path.clone(), alias.clone())),
            StmtKind::Let { value, .. } => in_expr(value, out),
            StmtKind::Function { body, .. } => in_expr(body, out),
            StmtKind::Struct { fields, .. } => {
                for (_, default) in fields {
                    if let Some(expr) = default {
                        in_expr(expr, out);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                in_expr(expr, out);
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
        }
    }

    let mut out = Vec::new();
    for stmt in ast {
        in_stmt(stmt, &mut out);
    }
    out
}

/// Convert resolved occurrences into LSP locations using UTF-16 name ranges.
pub fn occurrence_locations(name: &str, occurrences: Vec<WorkspaceOccurrence>) -> Vec<Location> {
    occurrences
        .into_iter()
        .filter_map(|occurrence| {
            let uri = Uri::from_str(&occurrence.uri).ok()?;
            Some(Location {
                uri,
                range: crate::shared::name_range(occurrence.span, name),
            })
        })
        .collect()
}
