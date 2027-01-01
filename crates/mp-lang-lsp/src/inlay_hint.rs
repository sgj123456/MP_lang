use std::collections::HashMap;

use tower_lsp_server::ls_types::*;

use crate::shared::{infer_type_with_vars, parse_document};
use mp_lang::lexer::Span;
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug)]
pub struct MpInlayHints;

impl Default for MpInlayHints {
    fn default() -> Self {
        Self::new()
    }
}

impl MpInlayHints {
    pub fn new() -> Self {
        Self
    }

    pub fn provide(&self, content: &str) -> Vec<InlayHint> {
        let document = parse_document(content);
        let mut scopes: Vec<HashMap<String, String>> = vec![HashMap::new()];
        let mut hints = Vec::new();
        for stmt in &document.ast {
            self.extract_hints_from_stmt(stmt, &mut hints, &mut scopes);
        }
        hints
    }

    fn current_type(&self, scopes: &[HashMap<String, String>], name: &str) -> Option<String> {
        scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
    }

    fn push_scope(scopes: &mut Vec<HashMap<String, String>>) {
        scopes.push(HashMap::new());
    }

    fn pop_scope(scopes: &mut Vec<HashMap<String, String>>) {
        if scopes.len() > 1 {
            scopes.pop();
        }
    }

    fn extract_hints_from_ast(
        &self,
        ast: &[Stmt],
        hints: &mut Vec<InlayHint>,
        scopes: &mut Vec<HashMap<String, String>>,
    ) {
        for stmt in ast {
            self.extract_hints_from_stmt(stmt, hints, scopes);
        }
    }

    fn extract_hints_from_stmt(
        &self,
        stmt: &Stmt,
        hints: &mut Vec<InlayHint>,
        scopes: &mut Vec<HashMap<String, String>>,
    ) {
        match &stmt.kind {
            StmtKind::Let {
                name,
                name_span,
                value,
            } => {
                self.extract_hints_from_expr(value, hints, scopes);
                let type_label = infer_type_with_vars(value, &|n| self.current_type(scopes, n));
                if !type_label.is_empty() && type_label != "unknown" {
                    hints.push(InlayHint {
                        position: end_of_name_position(*name_span, name),
                        label: InlayHintLabel::String(format!(": {type_label}")),
                        kind: Some(InlayHintKind::TYPE),
                        text_edits: None,
                        tooltip: Some(InlayHintTooltip::String(type_label.clone())),
                        padding_left: Some(true),
                        padding_right: Some(false),
                        data: None,
                    });
                }
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone(), type_label);
                }
            }
            StmtKind::Function {
                name,
                name_span,
                params,
                body,
            } => {
                let param_types: Vec<String> = params.iter().map(|_| "_".to_string()).collect();
                Self::push_scope(scopes);
                for param in params {
                    if let Some(scope) = scopes.last_mut() {
                        scope.insert(param.clone(), "unknown".to_string());
                    }
                }
                let return_type = self.infer_return_type(body, scopes);
                self.extract_hints_from_expr(body, hints, scopes);
                Self::pop_scope(scopes);
                let type_label = if return_type.is_empty() || return_type == "unknown" {
                    format!("({})", param_types.join(", "))
                } else {
                    format!("({}) -> {}", param_types.join(", "), return_type)
                };
                hints.push(InlayHint {
                    position: end_of_name_position(*name_span, name),
                    label: InlayHintLabel::String(type_label),
                    kind: Some(InlayHintKind::TYPE),
                    text_edits: None,
                    tooltip: Some(InlayHintTooltip::String("Function signature".to_string())),
                    padding_left: Some(true),
                    padding_right: Some(false),
                    data: None,
                });
                if let Some(scope) = scopes.last_mut() {
                    scope.insert(name.clone(), "function".to_string());
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) => {
                self.extract_hints_from_expr(expr, hints, scopes);
            }
            StmtKind::Return(Some(expr)) => {
                self.extract_hints_from_expr(expr, hints, scopes);
            }
            StmtKind::Struct { .. }
            | StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }

    fn extract_hints_from_expr(
        &self,
        expr: &Expr,
        hints: &mut Vec<InlayHint>,
        scopes: &mut Vec<HashMap<String, String>>,
    ) {
        match &expr.kind {
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.extract_hints_from_expr(condition, hints, scopes);
                Self::push_scope(scopes);
                self.extract_hints_from_expr(then_branch, hints, scopes);
                Self::pop_scope(scopes);
                if let Some(else_b) = else_branch {
                    Self::push_scope(scopes);
                    self.extract_hints_from_expr(else_b, hints, scopes);
                    Self::pop_scope(scopes);
                }
            }
            ExprKind::While { condition, body } => {
                self.extract_hints_from_expr(condition, hints, scopes);
                Self::push_scope(scopes);
                self.extract_hints_from_expr(body, hints, scopes);
                Self::pop_scope(scopes);
            }
            ExprKind::Block(stmts) => {
                Self::push_scope(scopes);
                self.extract_hints_from_ast(stmts, hints, scopes);
                Self::pop_scope(scopes);
            }
            ExprKind::Lambda { params, body } => {
                Self::push_scope(scopes);
                for param in params {
                    if let Some(scope) = scopes.last_mut() {
                        scope.insert(param.clone(), "unknown".to_string());
                    }
                }
                self.extract_hints_from_expr(body, hints, scopes);
                Self::pop_scope(scopes);
            }
            _ => {
                for child in expr.children() {
                    self.extract_hints_from_expr(child, hints, scopes);
                }
            }
        }
    }

    fn infer_return_type(&self, body: &Expr, scopes: &[HashMap<String, String>]) -> String {
        match &body.kind {
            ExprKind::Block(statements) => {
                for stmt in statements {
                    if let StmtKind::Return(Some(expr)) = &stmt.kind {
                        return infer_type_with_vars(expr, &|n| self.current_type(scopes, n));
                    }
                }
                if let Some(last) = statements.last()
                    && let StmtKind::Result(expr) = &last.kind
                {
                    return infer_type_with_vars(expr, &|n| self.current_type(scopes, n));
                }
                "unknown".to_string()
            }
            _ => infer_type_with_vars(body, &|n| self.current_type(scopes, n)),
        }
    }
}

/// One-based lexer span -> zero-based LSP position immediately after `name`.
/// Lexer columns are counted in UTF-16 code units, matching LSP positions.
fn end_of_name_position(span: Span, name: &str) -> Position {
    Position {
        line: span.line.saturating_sub(1) as u32,
        character: span.column.saturating_sub(1) as u32 + name.encode_utf16().count() as u32,
    }
}
