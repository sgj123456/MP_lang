use std::collections::HashMap;

use tower_lsp_server::ls_types::*;

use crate::rename::MpRename;
use crate::shared::{parse_document, utf16_column_to_char_index};
use mp_lang::lexer::{Span, TokenKind};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug, Default)]
pub struct MpCodeActions;

impl MpCodeActions {
    pub fn new() -> Self {
        Self
    }

    pub fn code_actions(
        &self,
        content: &str,
        uri: &str,
        diagnostics: &[Diagnostic],
    ) -> Vec<CodeAction> {
        let document = parse_document(content);
        let rename = MpRename::new();
        let mut actions = Vec::new();
        for diagnostic in diagnostics {
            let Some(NumberOrString::String(code)) = &diagnostic.code else {
                continue;
            };
            if code == "MP015" {
                if let Some(edit) = unreachable_edit_for(content, uri, diagnostic) {
                    actions.push(CodeAction {
                        title: "Remove unreachable code".to_string(),
                        kind: Some(CodeActionKind::QUICKFIX),
                        diagnostics: Some(vec![diagnostic.clone()]),
                        edit: Some(edit),
                        is_preferred: Some(true),
                        ..Default::default()
                    });
                }
                continue;
            }
            if code != "MP016" {
                continue;
            }
            let line = diagnostic.range.start.line as usize + 1;
            let col = diagnostic.range.start.character as usize + 1;
            let Some(name) = document.tokens.iter().find_map(|token| {
                if token.span.line != line || token.span.column != col {
                    return None;
                }
                match &token.kind {
                    TokenKind::Identifier(name) => Some(name.clone()),
                    _ => None,
                }
            }) else {
                continue;
            };
            if name.starts_with('_') {
                continue;
            }
            let new_name = format!("_{name}");
            let Some(edit) = rename.rename(content, diagnostic.range.start, &new_name, uri) else {
                continue;
            };
            actions.push(CodeAction {
                title: format!("Prefix unused variable '{name}' with underscore"),
                kind: Some(CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![diagnostic.clone()]),
                edit: Some(edit),
                is_preferred: Some(true),
                ..Default::default()
            });
        }
        actions
    }
}

fn unreachable_edit_for(
    content: &str,
    uri: &str,
    diagnostic: &Diagnostic,
) -> Option<WorkspaceEdit> {
    let document = parse_document(content);
    if !document.lexer_errors.is_empty() || !document.parser_errors.is_empty() {
        return None;
    }
    let mut regions = Vec::new();
    scan_stmt_list(&document.ast, None, &mut regions);
    let key = (
        diagnostic.range.start.line,
        diagnostic.range.start.character,
    );
    let region = regions
        .into_iter()
        .find(|region| (region.span.line as u32 - 1, region.span.column as u32 - 1) == key)?;
    let start_line = region.span.line as u32 - 1;
    let closing_line = region.closing_line as u32 - 1;
    if closing_line <= start_line {
        return None;
    }
    let line_text = content.split_inclusive('\n').nth(start_line as usize)?;
    let char_index = utf16_column_to_char_index(line_text, diagnostic.range.start.character);
    let prefix: String = line_text.chars().take(char_index).collect();
    let trimmed = prefix.trim();
    if !trimmed.is_empty() && Some(trimmed) != region.keyword {
        return None;
    }
    let parsed_uri: tower_lsp_server::ls_types::Uri = uri.parse().ok()?;
    let edit = TextEdit {
        range: Range::new(Position::new(start_line, 0), Position::new(closing_line, 0)),
        new_text: String::new(),
    };
    let mut changes = HashMap::new();
    changes.insert(parsed_uri, vec![edit]);
    Some(WorkspaceEdit {
        changes: Some(changes),
        ..Default::default()
    })
}

struct UnreachableRegion {
    span: Span,
    closing_line: usize,
    keyword: Option<&'static str>,
}

fn scan_stmt_list(
    stmts: &[Stmt],
    closing_line: Option<usize>,
    regions: &mut Vec<UnreachableRegion>,
) {
    let mut terminated = false;
    for stmt in stmts {
        if terminated {
            if let Some(closing_line) = closing_line {
                let keyword = match stmt.kind {
                    StmtKind::Let { .. } => Some("let"),
                    StmtKind::Function { .. } => Some("fn"),
                    StmtKind::Struct { .. } => Some("struct"),
                    _ => None,
                };
                regions.push(UnreachableRegion {
                    span: stmt.span,
                    closing_line,
                    keyword,
                });
            }
            break;
        }
        scan_stmt(stmt, regions);
        if matches!(
            stmt.kind,
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue
        ) {
            terminated = true;
        }
    }
}

fn scan_stmt(stmt: &Stmt, regions: &mut Vec<UnreachableRegion>) {
    match &stmt.kind {
        StmtKind::Let { value, .. } => scan_expr(value, regions),
        StmtKind::Function { body, .. } => scan_expr(body, regions),
        StmtKind::Struct { fields, .. } => {
            for (_, default) in fields {
                if let Some(expr) = default {
                    scan_expr(expr, regions);
                }
            }
        }
        StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
            scan_expr(expr, regions);
        }
        StmtKind::Import { .. } | StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {
        }
    }
}

fn scan_expr(expr: &Expr, regions: &mut Vec<UnreachableRegion>) {
    if let ExprKind::Block(stmts) = &expr.kind {
        scan_stmt_list(stmts, Some(expr.span.line), regions);
        return;
    }
    for child in expr.children() {
        scan_expr(child, regions);
    }
}
