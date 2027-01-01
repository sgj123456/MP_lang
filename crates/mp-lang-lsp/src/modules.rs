use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::str::FromStr;

use tower_lsp_server::ls_types::*;

use crate::rename::WorkspaceOccurrence;
use crate::shared::{
    find_import_path_for_alias_at, parse_document, resolve_import_path,
    visible_local_bindings_tolerant,
};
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
        let previous: Vec<&Token> = tokens[..index]
            .iter()
            .rev()
            .filter(|token| {
                !matches!(
                    token.kind,
                    TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
                )
            })
            .collect();
        let receiver_is_property = previous
            .get(2)
            .is_some_and(|token| matches!(token.kind, TokenKind::Dot | TokenKind::Colon));
        if receiver_is_property {
            continue;
        }
        match &token.kind {
            TokenKind::Identifier(member) => {
                let Some(dot) = previous.first() else {
                    continue;
                };
                if !matches!(dot.kind, TokenKind::Dot | TokenKind::Colon) {
                    continue;
                }
                let Some(receiver) = previous.get(1) else {
                    continue;
                };
                let TokenKind::Identifier(alias) = &receiver.kind else {
                    continue;
                };
                return Some((alias.clone(), member.clone()));
            }
            TokenKind::String(member) => {
                let Some(bracket) = previous.first() else {
                    continue;
                };
                if !matches!(bracket.kind, TokenKind::LeftBracket) {
                    continue;
                }
                let Some(receiver) = previous.get(1) else {
                    continue;
                };
                let TokenKind::Identifier(alias) = &receiver.kind else {
                    continue;
                };
                let next = tokens[index + 1..].iter().find(|token| {
                    !matches!(
                        token.kind,
                        TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
                    )
                });
                if !next.is_some_and(|token| matches!(token.kind, TokenKind::RightBracket)) {
                    continue;
                }
                return Some((alias.clone(), member.clone()));
            }
            _ => continue,
        }
    }
    None
}

/// Resolved paths of modules imported by `content` (used to revalidate open
/// importers when an imported document changes in memory).
pub fn document_import_paths(content: &str, uri: &str) -> Vec<PathBuf> {
    let document = parse_document(content);
    let mut paths = Vec::new();
    for (index, token) in document.tokens.iter().enumerate() {
        if token.kind != TokenKind::Import {
            continue;
        }
        let Some(next) = document.tokens[index + 1..].iter().find(|candidate| {
            !matches!(
                candidate.kind,
                TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
            )
        }) else {
            continue;
        };
        if let TokenKind::String(path) = &next.kind
            && let Some(resolved) = resolve_import_path(path, uri)
        {
            paths.push(resolved);
        }
    }
    paths
}

/// Build `DocumentLink`s for resolvable `import "path"` string tokens in
/// `content`, resolving relative paths against the importing document's URI.
pub fn document_links(content: &str, uri: &str) -> Vec<DocumentLink> {
    let document = parse_document(content);
    if !document.lexer_errors.is_empty() {
        return Vec::new();
    }
    let mut links = Vec::new();
    for (index, token) in document.tokens.iter().enumerate() {
        let TokenKind::String(path) = &token.kind else {
            continue;
        };
        let previous = document.tokens[..index]
            .iter()
            .rev()
            .find(|prior| !matches!(prior.kind, TokenKind::Comment(_) | TokenKind::Newline));
        if !previous.is_some_and(|prior| prior.kind == TokenKind::Import) {
            continue;
        }
        let Some(canonical) = resolve_import_path(path, uri) else {
            continue;
        };
        let Some(target) = Uri::from_file_path(&canonical) else {
            continue;
        };
        let start = Position::new(
            token.span.line.saturating_sub(1) as u32,
            token.span.column.saturating_sub(1) as u32,
        );
        let end = Position::new(start.line, start.character + token.width() as u32);
        links.push(DocumentLink {
            range: Range::new(start, end),
            target: Some(target),
            tooltip: Some(format!("Open module \"{path}\"")),
            data: None,
        });
    }
    links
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
    if visible_local_bindings_tolerant(&document.ast, position, !document.parser_errors.is_empty())
        .contains(&alias)
    {
        return None;
    }
    let import_path = find_import_path_for_alias_at(&document.ast, &alias, position)?;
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

    fn alias_refers_to_target(name: &str, scopes: &[HashMap<String, bool>]) -> bool {
        for scope in scopes.iter().rev() {
            if let Some(is_target) = scope.get(name) {
                return *is_target;
            }
        }
        false
    }

    fn walk_stmt_list(
        stmts: &[Stmt],
        doc_uri: &str,
        target: &std::path::Path,
        member: &str,
        scopes: &mut Vec<HashMap<String, bool>>,
        push: &mut impl FnMut(&str, Span),
    ) {
        let mut scope = HashMap::new();
        // Imports are declarations of the block: pre-register them so nested
        // function bodies can reference imports declared later in the block,
        // while imports in sibling blocks never leak into this scope.
        for stmt in stmts {
            if let StmtKind::Import { path, alias, .. } = &stmt.kind {
                let is_target =
                    resolve_import_path(path, doc_uri).is_some_and(|resolved| resolved == target);
                scope.insert(alias.clone(), is_target);
            }
        }
        scopes.push(scope);
        for stmt in stmts {
            walk_stmt(stmt, doc_uri, target, member, scopes, push);
        }
        scopes.pop();
    }

    fn walk_stmt(
        stmt: &Stmt,
        doc_uri: &str,
        target: &std::path::Path,
        member: &str,
        scopes: &mut Vec<HashMap<String, bool>>,
        push: &mut impl FnMut(&str, Span),
    ) {
        match &stmt.kind {
            StmtKind::Let { name, value, .. } => {
                walk_expr(value, doc_uri, target, member, scopes, push);
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone(), false);
                }
            }
            StmtKind::Function {
                name, params, body, ..
            } => {
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone(), false);
                }
                scopes.push(params.iter().map(|param| (param.clone(), false)).collect());
                walk_expr(body, doc_uri, target, member, scopes, push);
                scopes.pop();
            }
            StmtKind::Struct { name, fields, .. } => {
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone(), false);
                }
                for (_, default) in fields {
                    if let Some(expr) = default {
                        walk_expr(expr, doc_uri, target, member, scopes, push);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                walk_expr(expr, doc_uri, target, member, scopes, push);
            }
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }

    fn walk_expr(
        expr: &Expr,
        doc_uri: &str,
        target: &std::path::Path,
        member: &str,
        scopes: &mut Vec<HashMap<String, bool>>,
        push: &mut impl FnMut(&str, Span),
    ) {
        match &expr.kind {
            ExprKind::Block(stmts) => {
                walk_stmt_list(stmts, doc_uri, target, member, scopes, push);
                return;
            }
            ExprKind::Lambda { params, body } => {
                scopes.push(params.iter().map(|param| (param.clone(), false)).collect());
                walk_expr(body, doc_uri, target, member, scopes, push);
                scopes.pop();
                return;
            }
            _ => {}
        }
        if let ExprKind::GetProperty { object, property } = &expr.kind
            && property == member
            && let ExprKind::Variable(alias) = &object.kind
            && alias_refers_to_target(alias, scopes)
        {
            push(doc_uri, expr.span);
        } else if let ExprKind::Index { object, index } = &expr.kind
            && let ExprKind::Variable(alias) = &object.kind
            && alias_refers_to_target(alias, scopes)
            && let ExprKind::String(property) = &index.kind
            && property == member
        {
            let span = index.start_span();
            push(
                doc_uri,
                Span {
                    line: span.line,
                    column: span.column + 1,
                },
            );
        }
        for child in expr.children() {
            walk_expr(child, doc_uri, target, member, scopes, push);
        }
    }

    let mut scopes = Vec::new();
    walk_stmt_list(&document.ast, doc_uri, target, member, &mut scopes, push);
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
