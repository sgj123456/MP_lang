use std::collections::HashMap;
use std::str::FromStr;

use tower_lsp_server::ls_types::*;

use crate::modules::{module_member_at, module_member_occurrences};
use crate::rename::MpRename;
use crate::shared::{
    find_import_path_for_alias_at, is_builtin_function, name_range, parse_document,
    resolve_import_path, visible_local_bindings,
};
use crate::symbols::MpSymbols;
use mp_lang::lexer::{Span, TokenKind};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug)]
pub struct MpDefinition;

impl Default for MpDefinition {
    fn default() -> Self {
        Self::new()
    }
}

impl MpDefinition {
    pub fn new() -> Self {
        Self
    }

    pub fn goto_definition(
        &self,
        content: &str,
        position: Position,
        uri: &str,
    ) -> Option<GotoDefinitionResponse> {
        self.goto_definition_with_documents(content, position, uri, &HashMap::new())
    }

    /// Like `goto_definition`, but prefers unsaved contents of open module
    /// documents when resolving `alias.member` definitions.
    pub fn goto_definition_with_documents(
        &self,
        content: &str,
        position: Position,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<GotoDefinitionResponse> {
        let document = parse_document(content);
        if !document.lexer_errors.is_empty() {
            return None;
        }
        let tokens = &document.tokens;

        let line = position.line as usize + 1;
        let col = position.character as usize + 1;
        if let Some(path) = find_import_path_at(tokens, line, col) {
            return import_definition(&path, uri);
        }
        if let Some((receiver, member)) = module_member_at(tokens, line, col)
            && !visible_local_bindings(&document.ast, position).contains(&receiver)
            && let Some(import_path) =
                find_import_path_for_alias_at(&document.ast, &receiver, position)
            && let Some(definition) =
                module_member_definition(&import_path, &member, uri, documents)
        {
            return Some(definition);
        }
        let target_name = self.find_identifier_at(tokens, line, col)?;

        if let Some(location) = MpRename::new().binding_definition(content, position, uri) {
            return Some(GotoDefinitionResponse::Scalar(location));
        }
        if is_builtin_function(&target_name)
            && !visible_local_bindings(&document.ast, position).contains(&target_name)
        {
            return None;
        }

        let mut symbols: HashMap<String, Vec<Span>> = HashMap::new();
        collect_stmt_definitions(&document.ast, &mut symbols);

        let uri = Uri::from_str(uri).ok()?;
        let spans = symbols.get(&target_name)?;

        let mut candidates: Vec<Span> = spans
            .iter()
            .copied()
            .filter(|s| s.line < line || (s.line == line && s.column <= col))
            .collect();
        candidates.sort_by_key(|s| (s.line, s.column));

        let best = candidates.last().copied().or_else(|| {
            // Forward reference to a function/struct declared later.
            spans.iter().copied().min_by_key(|s| (s.line, s.column))
        })?;

        Some(GotoDefinitionResponse::Scalar(Location {
            uri,
            range: name_range(best, &target_name),
        }))
    }

    /// Like `goto_definition`, but falls back to matching top-level/declaration
    /// symbols in other open documents when the name is not defined locally.
    pub fn goto_definition_workspace(
        &self,
        content: &str,
        position: Position,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<GotoDefinitionResponse> {
        if let Some(local) = self.goto_definition_with_documents(content, position, uri, documents)
        {
            return Some(local);
        }
        let name = self.identifier_at(content, position)?;
        if is_builtin_function(&name) {
            return None;
        }
        let symbols = MpSymbols::new().workspace_symbols(documents, &name);
        symbols
            .into_iter()
            .find(|symbol| symbol.name == name && symbol.location.uri.as_str() != uri)
            .map(|symbol| GotoDefinitionResponse::Scalar(symbol.location))
    }

    pub fn identifier_at(&self, content: &str, position: Position) -> Option<String> {
        let document = parse_document(content);
        if !document.lexer_errors.is_empty() {
            return None;
        }
        let line = position.line as usize + 1;
        let col = position.character as usize + 1;
        self.find_identifier_at(&document.tokens, line, col)
    }

    pub fn references(
        &self,
        content: &str,
        position: Position,
        uri: &str,
    ) -> Option<Vec<Location>> {
        let document = parse_document(content);
        if !document.lexer_errors.is_empty() {
            return None;
        }
        let tokens = &document.tokens;

        let line = position.line as usize + 1;
        let col = position.character as usize + 1;
        let target_name = self.find_identifier_at(tokens, line, col)?;

        if is_builtin_function(&target_name)
            && !visible_local_bindings(&document.ast, position).contains(&target_name)
        {
            return None;
        }

        let uri = Uri::from_str(uri).ok()?;
        let locations: Vec<Location> = tokens
            .iter()
            .filter_map(|token| match &token.kind {
                TokenKind::Identifier(name) if name == &target_name => Some(Location {
                    uri: uri.clone(),
                    range: name_range(token.span, name),
                }),
                _ => None,
            })
            .collect();

        if locations.is_empty() {
            None
        } else {
            Some(locations)
        }
    }

    /// Scope-aware references that also follow workspace-global top-level
    /// symbols and unresolved references across open documents.
    pub fn references_workspace(
        &self,
        content: &str,
        position: Position,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<Vec<Location>> {
        if let Some((name, occurrences)) =
            module_member_occurrences(content, position, uri, documents)
        {
            let locations = crate::modules::occurrence_locations(&name, occurrences);
            return (!locations.is_empty()).then_some(locations);
        }
        let (name, occurrences) =
            MpRename::new().workspace_occurrences(content, position, uri, documents)?;
        let locations: Vec<Location> = occurrences
            .into_iter()
            .filter_map(|occurrence| {
                let uri = Uri::from_str(&occurrence.uri).ok()?;
                Some(Location {
                    uri,
                    range: name_range(occurrence.span, &name),
                })
            })
            .collect();
        if locations.is_empty() {
            None
        } else {
            Some(locations)
        }
    }

    pub fn is_builtin(&self, name: &str) -> bool {
        is_builtin_function(name)
    }

    fn find_identifier_at(
        &self,
        tokens: &[mp_lang::lexer::Token],
        line: usize,
        col: usize,
    ) -> Option<String> {
        for token in tokens {
            if token.span.line == line
                && let TokenKind::Identifier(name) = &token.kind
            {
                let width = name.encode_utf16().count();
                if token.span.column <= col && col < token.span.column + width {
                    return Some(name.clone());
                }
            }
        }
        None
    }
}

fn collect_stmt_definitions(stmts: &[Stmt], symbols: &mut HashMap<String, Vec<Span>>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                symbols.entry(name.clone()).or_default().push(*name_span);
                collect_expr_definitions(value, symbols);
            }
            StmtKind::Function {
                name,
                name_span,
                body,
                ..
            } => {
                symbols.entry(name.clone()).or_default().push(*name_span);
                collect_expr_definitions(body, symbols);
            }
            StmtKind::Import {
                alias, alias_span, ..
            } => {
                symbols.entry(alias.clone()).or_default().push(*alias_span);
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                symbols.entry(name.clone()).or_default().push(*name_span);
                for (_, default) in fields {
                    if let Some(expr) = default {
                        collect_expr_definitions(expr, symbols);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => {
                collect_expr_definitions(expr, symbols);
            }
            StmtKind::Return(Some(expr)) => collect_expr_definitions(expr, symbols),
            StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
        }
    }
}

fn collect_expr_definitions(expr: &Expr, symbols: &mut HashMap<String, Vec<Span>>) {
    match &expr.kind {
        ExprKind::Block(stmts) => collect_stmt_definitions(stmts, symbols),
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_expr_definitions(condition, symbols);
            collect_expr_definitions(then_branch, symbols);
            if let Some(else_b) = else_branch {
                collect_expr_definitions(else_b, symbols);
            }
        }
        ExprKind::While { condition, body } => {
            collect_expr_definitions(condition, symbols);
            collect_expr_definitions(body, symbols);
        }
        ExprKind::Lambda { body, .. } => {
            collect_expr_definitions(body, symbols);
        }
        _ => {
            for child in expr.children() {
                collect_expr_definitions(child, symbols);
            }
        }
    }
}

fn find_import_path_at(
    tokens: &[mp_lang::lexer::Token],
    line: usize,
    col: usize,
) -> Option<String> {
    for (index, token) in tokens.iter().enumerate() {
        let width = token.width();
        if token.span.line != line
            || col < token.span.column
            || col >= token.span.column.saturating_add(width)
        {
            continue;
        }
        let TokenKind::String(path) = &token.kind else {
            continue;
        };
        let previous = tokens[..index]
            .iter()
            .rev()
            .find(|prior| !matches!(prior.kind, TokenKind::Comment(_) | TokenKind::Newline));
        if previous.is_some_and(|prior| prior.kind == TokenKind::Import) {
            return Some(path.clone());
        }
    }
    None
}

fn import_definition(path: &str, uri: &str) -> Option<GotoDefinitionResponse> {
    let canonical = resolve_import_path(path, uri)?;
    let target = Uri::from_file_path(canonical)?;
    Some(GotoDefinitionResponse::Scalar(Location {
        uri: target,
        range: Range::new(Position::new(0, 0), Position::new(0, 0)),
    }))
}

fn module_member_definition(
    import_path: &str,
    member: &str,
    uri: &str,
    documents: &HashMap<String, String>,
) -> Option<GotoDefinitionResponse> {
    let canonical = resolve_import_path(import_path, uri)?;
    let module_uri = Uri::from_file_path(&canonical).map(|uri| uri.to_string());
    let source = module_uri
        .as_deref()
        .and_then(|module_uri| documents.get(module_uri).cloned())
        .or_else(|| std::fs::read_to_string(&canonical).ok())?;
    let document = parse_document(&source);
    if !document.lexer_errors.is_empty() {
        return None;
    }
    let mut symbols = HashMap::new();
    collect_stmt_definitions(&document.ast, &mut symbols);
    let span = symbols
        .get(member)?
        .iter()
        .copied()
        .min_by_key(|span| (span.line, span.column))?;
    let target_uri = Uri::from_file_path(canonical)?;
    Some(GotoDefinitionResponse::Scalar(Location {
        uri: target_uri,
        range: name_range(span, member),
    }))
}
