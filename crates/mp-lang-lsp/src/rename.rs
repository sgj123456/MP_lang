use std::collections::HashMap;
use std::str::FromStr;

use tower_lsp_server::ls_types::*;

use crate::shared::{name_range, parse_document};
use mp_lang::lexer::{Span, Token, TokenKind, tokenize_with_errors};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug)]
struct Binding {
    name: String,
    renameable: bool,
    global: bool,
    top_level: bool,
    occurrences: Vec<Span>,
}

#[derive(Debug)]
struct RenameIndex {
    bindings: Vec<Binding>,
    spans: HashMap<(usize, usize), usize>,
    free_references: HashMap<String, Vec<Span>>,
}

/// A reference to a symbol located in a specific document URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceOccurrence {
    pub uri: String,
    pub span: Span,
}

type Scope = HashMap<String, usize>;

#[derive(Debug)]
pub struct MpRename;

impl Default for MpRename {
    fn default() -> Self {
        Self::new()
    }
}

impl MpRename {
    pub fn new() -> Self {
        Self
    }

    pub fn prepare_rename(
        &self,
        content: &str,
        position: Position,
        _uri: &str,
    ) -> Option<PrepareRenameResponse> {
        let index = build_index(content)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        let id = *index.spans.get(&(token.span.line, token.span.column))?;
        if !index.bindings[id].renameable {
            return None;
        }
        let TokenKind::Identifier(name) = &token.kind else {
            return None;
        };
        Some(PrepareRenameResponse::Range(name_range(token.span, name)))
    }

    pub fn rename(
        &self,
        content: &str,
        position: Position,
        new_name: &str,
        uri: &str,
    ) -> Option<WorkspaceEdit> {
        if !is_valid_identifier(new_name) {
            return None;
        }
        let index = build_index(content)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        let id = *index.spans.get(&(token.span.line, token.span.column))?;
        let binding = &index.bindings[id];
        if !binding.renameable || binding.occurrences.is_empty() {
            return None;
        }
        let uri = Uri::from_str(uri).ok()?;

        let mut spans: Vec<Span> = binding.occurrences.clone();
        spans.sort_by_key(|span| (span.line, span.column));
        spans.dedup_by_key(|span| (span.line, span.column));
        let edits = spans
            .into_iter()
            .map(|span| TextEdit {
                range: name_range(span, &binding.name),
                new_text: new_name.to_string(),
            })
            .collect();
        let mut changes = HashMap::new();
        changes.insert(uri, edits);
        Some(WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        })
    }

    /// Highlight occurrences of the symbol at `position` in the current
    /// document. Module member accesses (`alias.member` or `alias["member"]`)
    /// highlight only their occurrences in this document; otherwise scope-aware
    /// binding occurrences are used.
    pub fn document_highlights(
        &self,
        content: &str,
        position: Position,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<Vec<DocumentHighlight>> {
        if let Some((member, occurrences)) =
            crate::modules::module_member_occurrences(content, position, uri, documents)
        {
            let highlights: Vec<DocumentHighlight> = occurrences
                .into_iter()
                .filter(|occurrence| occurrence.uri == uri)
                .map(|occurrence| DocumentHighlight {
                    range: name_range(occurrence.span, &member),
                    kind: Some(DocumentHighlightKind::TEXT),
                })
                .collect();
            if !highlights.is_empty() {
                return Some(highlights);
            }
        }
        let index = build_index(content)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        let key = (token.span.line, token.span.column);
        let (name, mut spans) = if let Some(&id) = index.spans.get(&key) {
            let binding = &index.bindings[id];
            (binding.name.clone(), binding.occurrences.clone())
        } else {
            // A deferred closure may reference a later top-level `let` before
            // the declaration is visited; include both the declaration and the
            // unresolved reference occurrences in this document.
            let TokenKind::Identifier(name) = &token.kind else {
                return None;
            };
            if !index
                .free_references
                .get(name)
                .is_some_and(|spans| spans.contains(&token.span))
            {
                return None;
            }
            let binding = index
                .bindings
                .iter()
                .find(|binding| binding.global && binding.renameable && binding.name == *name)?;
            let mut spans = binding.occurrences.clone();
            if let Some(free) = index.free_references.get(name) {
                spans.extend(free.iter().copied());
            }
            (name.clone(), spans)
        };
        spans.sort_by_key(|span| (span.line, span.column));
        spans.dedup_by_key(|span| (span.line, span.column));
        if spans.is_empty() {
            return None;
        }
        Some(
            spans
                .into_iter()
                .map(|span| DocumentHighlight {
                    range: name_range(span, &name),
                    kind: Some(DocumentHighlightKind::TEXT),
                })
                .collect(),
        )
    }

    /// Occurrences of the top-level binding named `name` within a single
    /// document, respecting local shadowing. Used to rename module exports.
    pub fn document_binding_occurrences(&self, content: &str, name: &str) -> Option<Vec<Span>> {
        let index = build_index(content)?;
        index
            .bindings
            .iter()
            .find(|binding| binding.top_level && binding.renameable && binding.name == name)
            .map(|binding| binding.occurrences.clone())
    }

    /// Resolve the declaration of the binding referenced at `position`.
    /// Returns `None` for builtins, fields and unresolved references.
    pub fn binding_definition(
        &self,
        content: &str,
        position: Position,
        uri: &str,
    ) -> Option<Location> {
        let index = build_index(content)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        let TokenKind::Identifier(name) = &token.kind else {
            return None;
        };
        let binding = if let Some(&id) = index.spans.get(&(token.span.line, token.span.column)) {
            &index.bindings[id]
        } else {
            // Unresolved references (such as a deferred closure referring to a
            // later top-level `let`) may still resolve to a top-level binding.
            if !index
                .free_references
                .get(name)
                .is_some_and(|spans| spans.contains(&token.span))
            {
                return None;
            }
            index
                .bindings
                .iter()
                .find(|binding| binding.global && binding.renameable && binding.name == *name)?
        };
        let span = binding.occurrences.first().copied()?;
        let uri = Uri::from_str(uri).ok()?;
        Some(Location {
            uri,
            range: name_range(span, &binding.name),
        })
    }

    /// Return the identifier text when `position` refers to an unresolved
    /// free reference (eligible for workspace-wide resolution), ignoring
    /// resolved local bindings, properties, object keys and struct fields.
    pub fn unresolved_reference_name(&self, content: &str, position: Position) -> Option<String> {
        let index = build_index(content)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        if index
            .spans
            .contains_key(&(token.span.line, token.span.column))
        {
            return None;
        }
        let TokenKind::Identifier(name) = &token.kind else {
            return None;
        };
        index
            .free_references
            .get(name)
            .is_some_and(|spans| spans.contains(&token.span))
            .then(|| name.clone())
    }

    pub fn prepare_rename_workspace(
        &self,
        content: &str,
        position: Position,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<PrepareRenameResponse> {
        let (name, _) = self.workspace_occurrences(content, position, uri, documents)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        Some(PrepareRenameResponse::Range(name_range(token.span, &name)))
    }

    /// Resolve the symbol at `position` to every occurrence across open
    /// documents. Top-level bindings are workspace-global: definitions in
    /// other documents with the same name and unresolved references in any
    /// document are included, while locally shadowed references are not.
    pub fn workspace_occurrences(
        &self,
        content: &str,
        position: Position,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<(String, Vec<WorkspaceOccurrence>)> {
        if let Some(found) =
            crate::modules::module_member_occurrences(content, position, uri, documents)
        {
            return Some(found);
        }
        let index = build_index(content)?;
        let document = parse_document(content);
        let token = identifier_token_at(&document.tokens, position)?;
        let TokenKind::Identifier(name) = &token.kind else {
            return None;
        };
        let key = (token.span.line, token.span.column);
        if let Some(&id) = index.spans.get(&key) {
            let binding = &index.bindings[id];
            if !binding.renameable || binding.occurrences.is_empty() {
                return None;
            }
            if binding.global {
                let occurrences = collect_global_occurrences(name, uri, content, documents)?;
                return Some((name.clone(), occurrences));
            }
            let occurrences = binding
                .occurrences
                .iter()
                .map(|span| WorkspaceOccurrence {
                    uri: uri.to_string(),
                    span: *span,
                })
                .collect();
            return Some((name.clone(), occurrences));
        }
        if !index
            .free_references
            .get(name)
            .is_some_and(|spans| spans.contains(&token.span))
        {
            return None;
        }
        let occurrences = collect_global_occurrences(name, uri, content, documents)?;
        Some((name.clone(), occurrences))
    }

    pub fn rename_workspace(
        &self,
        content: &str,
        position: Position,
        new_name: &str,
        uri: &str,
        documents: &HashMap<String, String>,
    ) -> Option<WorkspaceEdit> {
        if !is_valid_identifier(new_name) {
            return None;
        }
        let (name, occurrences) = self.workspace_occurrences(content, position, uri, documents)?;
        let mut grouped: HashMap<String, Vec<Span>> = HashMap::new();
        for occurrence in occurrences {
            grouped
                .entry(occurrence.uri)
                .or_default()
                .push(occurrence.span);
        }
        let mut changes = HashMap::new();
        for (doc_uri, mut spans) in grouped {
            let Ok(parsed_uri) = Uri::from_str(&doc_uri) else {
                continue;
            };
            spans.sort_by_key(|span| (span.line, span.column));
            spans.dedup_by_key(|span| (span.line, span.column));
            let edits = spans
                .into_iter()
                .map(|span| TextEdit {
                    range: name_range(span, &name),
                    new_text: new_name.to_string(),
                })
                .collect();
            changes.insert(parsed_uri, edits);
        }
        if changes.is_empty() {
            return None;
        }
        Some(WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        })
    }
}

fn collect_global_occurrences(
    name: &str,
    home_uri: &str,
    home_content: &str,
    documents: &HashMap<String, String>,
) -> Option<Vec<WorkspaceOccurrence>> {
    let mut occurrences = Vec::new();
    let mut found_definition = false;
    let mut included_home = false;
    for (uri, content) in documents {
        let content = if uri == home_uri {
            included_home = true;
            home_content
        } else {
            content.as_str()
        };
        collect_global_from_document(uri, content, name, &mut occurrences, &mut found_definition);
    }
    if !included_home {
        collect_global_from_document(
            home_uri,
            home_content,
            name,
            &mut occurrences,
            &mut found_definition,
        );
    }
    if !found_definition || occurrences.is_empty() {
        return None;
    }
    occurrences.sort_by(|a, b| {
        a.uri
            .cmp(&b.uri)
            .then_with(|| (a.span.line, a.span.column).cmp(&(b.span.line, b.span.column)))
    });
    occurrences.dedup_by(|a, b| a.uri == b.uri && a.span == b.span);
    Some(occurrences)
}

fn collect_global_from_document(
    uri: &str,
    content: &str,
    name: &str,
    occurrences: &mut Vec<WorkspaceOccurrence>,
    found_definition: &mut bool,
) {
    let Some(index) = build_index(content) else {
        return;
    };
    if let Some(binding) = index
        .bindings
        .iter()
        .find(|binding| binding.global && binding.renameable && binding.name == name)
    {
        *found_definition = true;
        occurrences.extend(binding.occurrences.iter().map(|span| WorkspaceOccurrence {
            uri: uri.to_string(),
            span: *span,
        }));
    }
    if let Some(spans) = index.free_references.get(name) {
        occurrences.extend(spans.iter().map(|span| WorkspaceOccurrence {
            uri: uri.to_string(),
            span: *span,
        }));
    }
}

fn is_valid_identifier(text: &str) -> bool {
    let (tokens, errors) = tokenize_with_errors(text);
    let meaningful: Vec<_> = tokens
        .iter()
        .filter(|token| !matches!(token.kind, TokenKind::Eof))
        .collect();
    errors.is_empty()
        && meaningful.len() == 1
        && matches!(&meaningful[0].kind, TokenKind::Identifier(name) if name == text)
}

fn identifier_token_at(tokens: &[Token], position: Position) -> Option<&Token> {
    let line = position.line as usize + 1;
    let col = position.character as usize + 1;
    tokens.iter().find(|token| {
        if token.span.line != line {
            return false;
        }
        match &token.kind {
            TokenKind::Identifier(name) => {
                let width = name.encode_utf16().count();
                token.span.column <= col && col < token.span.column + width
            }
            _ => false,
        }
    })
}

fn build_index(content: &str) -> Option<RenameIndex> {
    let document = parse_document(content);
    if !document.lexer_errors.is_empty() || !document.parser_errors.is_empty() {
        return None;
    }
    let mut builder = IndexBuilder {
        tokens: &document.tokens,
        bindings: Vec::new(),
        spans: HashMap::new(),
        free_references: HashMap::new(),
        scopes: vec![HashMap::new()],
    };
    // Top-level functions and structs are hoisted, so pre-register their
    // bindings before traversing references.
    for stmt in &document.ast {
        match &stmt.kind {
            StmtKind::Function {
                name, name_span, ..
            }
            | StmtKind::Struct {
                name, name_span, ..
            } => {
                let exists = builder
                    .scopes
                    .last()
                    .is_some_and(|scope| scope.contains_key(name));
                if !exists {
                    builder.add_binding(name, *name_span, true, true);
                }
            }
            _ => {}
        }
    }
    for stmt in &document.ast {
        builder.traverse_stmt(stmt, true);
    }
    Some(RenameIndex {
        bindings: builder.bindings,
        spans: builder.spans,
        free_references: builder.free_references,
    })
}

struct IndexBuilder<'a> {
    tokens: &'a [Token],
    bindings: Vec<Binding>,
    spans: HashMap<(usize, usize), usize>,
    free_references: HashMap<String, Vec<Span>>,
    scopes: Vec<Scope>,
}

impl<'a> IndexBuilder<'a> {
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    fn add_binding(&mut self, name: &str, span: Span, renameable: bool, global: bool) -> usize {
        let id = self.bindings.len();
        self.bindings.push(Binding {
            name: name.to_string(),
            renameable,
            global,
            top_level: self.scopes.len() == 1,
            occurrences: if renameable { vec![span] } else { Vec::new() },
        });
        if renameable {
            self.spans.insert((span.line, span.column), id);
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), id);
        }
        id
    }

    fn add_reference(&mut self, name: &str, span: Span) {
        let Some(&id) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) else {
            if !crate::shared::is_builtin_function(name) {
                self.free_references
                    .entry(name.to_string())
                    .or_default()
                    .push(span);
            }
            return;
        };
        if self.bindings[id].renameable {
            self.bindings[id].occurrences.push(span);
            self.spans.insert((span.line, span.column), id);
        }
    }

    fn function_param_spans(&self, name_span: Span, params: &[String]) -> Vec<Option<Span>> {
        let fallback = || params.iter().map(|_| None).collect::<Vec<_>>();
        let Some(name_index) = self.tokens.iter().position(|token| {
            token.span == name_span && matches!(token.kind, TokenKind::Identifier(_))
        }) else {
            return fallback();
        };
        let mut index = name_index + 1;
        while index < self.tokens.len() && !matches!(self.tokens[index].kind, TokenKind::LeftParen)
        {
            index += 1;
        }
        if index >= self.tokens.len() {
            return fallback();
        }
        let mut depth = 0usize;
        let mut spans = Vec::new();
        while index < self.tokens.len() {
            let token = &self.tokens[index];
            match &token.kind {
                TokenKind::LeftParen => depth += 1,
                TokenKind::RightParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                TokenKind::Identifier(name) if depth == 1 => {
                    spans.push((name.clone(), token.span));
                }
                _ => {}
            }
            index += 1;
        }
        if spans.len() != params.len()
            || spans
                .iter()
                .zip(params)
                .any(|((token_name, _), param)| token_name != param)
        {
            return fallback();
        }
        spans.into_iter().map(|(_, span)| Some(span)).collect()
    }

    fn traverse_stmt(&mut self, stmt: &Stmt, hoisted: bool) {
        match &stmt.kind {
            StmtKind::Import {
                alias, alias_span, ..
            } => {
                // Module aliases are document-local bindings: unlike ordinary
                // top-level declarations, same-named aliases in other files do
                // not refer to the same symbol.
                self.add_binding(alias, *alias_span, true, false);
            }
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                self.traverse_expr(value);
                self.add_binding(name, *name_span, true, hoisted);
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                if !hoisted {
                    self.add_binding(name, *name_span, true, false);
                }
                let param_spans = self.function_param_spans(*name_span, params);
                self.push_scope();
                for (param, span) in params.iter().zip(param_spans) {
                    match span {
                        Some(span) => {
                            self.add_binding(param, span, true, false);
                        }
                        None => {
                            self.add_binding(param, Span { line: 0, column: 0 }, false, false);
                        }
                    }
                }
                self.traverse_expr(body);
                self.pop_scope();
            }
            StmtKind::Struct {
                name,
                name_span,
                fields,
            } => {
                if !hoisted {
                    self.add_binding(name, *name_span, true, false);
                }
                for (_, default) in fields {
                    if let Some(expr) = default {
                        self.traverse_expr(expr);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => self.traverse_expr(expr),
            StmtKind::Return(Some(expr)) => self.traverse_expr(expr),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn traverse_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Number(_) | ExprKind::Boolean(_) | ExprKind::String(_) | ExprKind::Nil => {}
            ExprKind::Variable(name) => self.add_reference(name, expr.span),
            ExprKind::FunctionCall { name, args } => {
                self.add_reference(name, expr.span);
                for arg in args {
                    self.traverse_expr(arg);
                }
            }
            ExprKind::Call { callee, args } => {
                self.traverse_expr(callee);
                for arg in args {
                    self.traverse_expr(arg);
                }
            }
            ExprKind::Parenthesized(inner) | ExprKind::UnaryOp { expr: inner, .. } => {
                self.traverse_expr(inner);
            }
            ExprKind::BinaryOp { left, right, .. } => {
                self.traverse_expr(left);
                self.traverse_expr(right);
            }
            ExprKind::Array(items) => {
                for item in items {
                    self.traverse_expr(item);
                }
            }
            ExprKind::Object(properties) => {
                for (_, value) in properties {
                    self.traverse_expr(value);
                }
            }
            ExprKind::Index { object, index } => {
                self.traverse_expr(object);
                self.traverse_expr(index);
            }
            ExprKind::GetProperty { object, .. } => self.traverse_expr(object),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.traverse_expr(condition);
                self.traverse_expr(then_branch);
                if let Some(else_branch) = else_branch {
                    self.traverse_expr(else_branch);
                }
            }
            ExprKind::While { condition, body } => {
                self.traverse_expr(condition);
                self.traverse_expr(body);
            }
            ExprKind::Block(stmts) => {
                self.push_scope();
                for stmt in stmts {
                    self.traverse_stmt(stmt, false);
                }
                self.pop_scope();
            }
            ExprKind::Lambda { params, body } => {
                self.push_scope();
                for param in params {
                    // Lambda parameter spans are not stored in the AST, so
                    // keep them as non-renameable bindings that still shadow
                    // outer names during reference resolution.
                    self.add_binding(param, Span { line: 0, column: 0 }, false, false);
                }
                self.traverse_expr(body);
                self.pop_scope();
            }
        }
    }
}
