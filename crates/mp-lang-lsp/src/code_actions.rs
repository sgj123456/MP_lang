use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use tower_lsp_server::ls_types::*;

use crate::modules::{module_exports, module_member_at};
use crate::rename::MpRename;
use crate::shared::{
    find_import_path_for_alias_at, parse_document, resolve_import_path, utf16_column_to_char_index,
};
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
        self.code_actions_with_documents(content, uri, diagnostics, &HashMap::new())
    }

    pub fn code_actions_with_documents(
        &self,
        content: &str,
        uri: &str,
        diagnostics: &[Diagnostic],
        documents: &HashMap<String, String>,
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
            if code == "MP017" {
                if let Some((title, edit)) = missing_module_edit(uri, diagnostic, &document) {
                    actions.push(CodeAction {
                        title,
                        kind: Some(CodeActionKind::QUICKFIX),
                        diagnostics: Some(vec![diagnostic.clone()]),
                        edit: Some(edit),
                        is_preferred: Some(true),
                        ..Default::default()
                    });
                }
                continue;
            }
            if code == "MP018" {
                if let Some((title, edit)) = member_typo_edit(uri, diagnostic, &document, documents)
                {
                    actions.push(CodeAction {
                        title,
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
            if let Some((title, edit)) = unused_import_edit(content, uri, diagnostic, &document) {
                actions.push(CodeAction {
                    title,
                    kind: Some(CodeActionKind::QUICKFIX),
                    diagnostics: Some(vec![diagnostic.clone()]),
                    edit: Some(edit),
                    is_preferred: Some(true),
                    ..Default::default()
                });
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

fn unused_import_edit(
    content: &str,
    uri: &str,
    diagnostic: &Diagnostic,
    document: &crate::shared::ParsedDocument,
) -> Option<(String, WorkspaceEdit)> {
    let line = diagnostic.range.start.line as usize + 1;
    let col = diagnostic.range.start.character as usize + 1;
    let alias = find_import_alias_at(&document.ast, line, col)?;
    let line_index = diagnostic.range.start.line as usize;
    let line_text = content.split('\n').nth(line_index)?;
    let trimmed = line_text.trim();
    let statement = trimmed
        .strip_suffix(';')
        .map(str::trim_end)
        .unwrap_or(trimmed);
    if !statement.starts_with("import \"") || !statement.ends_with(&format!(" as {alias}")) {
        return None;
    }
    let start = Position::new(diagnostic.range.start.line, 0);
    let has_newline = content.split('\n').nth(line_index + 1).is_some();
    let end = if has_newline {
        Position::new(diagnostic.range.start.line + 1, 0)
    } else {
        Position::new(
            diagnostic.range.start.line,
            line_text.encode_utf16().count() as u32,
        )
    };
    let parsed_uri: tower_lsp_server::ls_types::Uri = uri.parse().ok()?;
    let mut changes = HashMap::new();
    changes.insert(
        parsed_uri,
        vec![TextEdit {
            range: Range::new(start, end),
            new_text: String::new(),
        }],
    );
    Some((
        format!("Remove unused import '{alias}'"),
        WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        },
    ))
}

fn find_import_alias_at(ast: &[Stmt], line: usize, col: usize) -> Option<String> {
    fn in_expr(expr: &Expr, line: usize, col: usize) -> Option<String> {
        if let ExprKind::Block(stmts) = &expr.kind
            && let Some(alias) = find_import_alias_at(stmts, line, col)
        {
            return Some(alias);
        }
        expr.children()
            .into_iter()
            .find_map(|child| in_expr(child, line, col))
    }
    for stmt in ast {
        match &stmt.kind {
            StmtKind::Import {
                alias, alias_span, ..
            } if alias_span.line == line && alias_span.column == col => {
                return Some(alias.clone());
            }
            StmtKind::Let { value, .. } => {
                if let Some(alias) = in_expr(value, line, col) {
                    return Some(alias);
                }
            }
            StmtKind::Function { body, .. } => {
                if let Some(alias) = in_expr(body, line, col) {
                    return Some(alias);
                }
            }
            StmtKind::Struct { fields, .. } => {
                for (_, default) in fields {
                    if let Some(expr) = default
                        && let Some(alias) = in_expr(expr, line, col)
                    {
                        return Some(alias);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                if let Some(alias) = in_expr(expr, line, col) {
                    return Some(alias);
                }
            }
            _ => {}
        }
    }
    None
}

fn missing_module_edit(
    uri: &str,
    diagnostic: &Diagnostic,
    document: &crate::shared::ParsedDocument,
) -> Option<(String, WorkspaceEdit)> {
    let line = diagnostic.range.start.line as usize + 1;
    let col = diagnostic.range.start.character as usize + 1;
    let token = document
        .tokens
        .iter()
        .find(|token| token.span.line == line && token.span.column == col)?;
    let TokenKind::String(path) = &token.kind else {
        return None;
    };
    let source_uri: tower_lsp_server::ls_types::Uri = uri.parse().ok()?;
    let source_path = source_uri.to_file_path()?;
    let base = source_path.parent()?;
    let requested = Path::new(path);
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        base.join(requested)
    };
    let target = normalize_path(&candidate);
    if target.exists() || !target.parent()?.is_dir() {
        return None;
    }
    let target_uri = tower_lsp_server::ls_types::Uri::from_file_path(&target)?;
    Some((
        format!("Create module \"{path}\""),
        WorkspaceEdit {
            document_changes: Some(DocumentChanges::Operations(vec![
                DocumentChangeOperation::Op(ResourceOp::Create(CreateFile {
                    uri: target_uri,
                    options: None,
                    annotation_id: None,
                })),
            ])),
            ..Default::default()
        },
    ))
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn member_typo_edit(
    uri: &str,
    diagnostic: &Diagnostic,
    document: &crate::shared::ParsedDocument,
    documents: &HashMap<String, String>,
) -> Option<(String, WorkspaceEdit)> {
    let line = diagnostic.range.start.line as usize + 1;
    let col = diagnostic.range.start.character as usize + 1;
    let (alias, member) = module_member_at(&document.tokens, line, col)?;
    let member_token = document
        .tokens
        .iter()
        .find(|token| token.span.line == line && token.span.column == col)?;
    let (token_name, string_index) = match &member_token.kind {
        TokenKind::Identifier(name) => (name, false),
        TokenKind::String(name) => (name, true),
        _ => return None,
    };
    if token_name.as_str() != member.as_str() {
        return None;
    }
    let position = Position::new(
        diagnostic.range.start.line,
        diagnostic.range.start.character,
    );
    let import_path = find_import_path_for_alias_at(&document.ast, &alias, position)?;
    let resolved = resolve_import_path(&import_path, uri)?;
    let module_uri = tower_lsp_server::ls_types::Uri::from_file_path(&resolved)?.to_string();
    let source = documents
        .get(&module_uri)
        .cloned()
        .or_else(|| std::fs::read_to_string(&resolved).ok())?;
    let exports: HashSet<String> = module_exports(&source)?;
    let mut best: Option<(usize, &String)> = None;
    for export in &exports {
        if export == &member {
            continue;
        }
        let distance = levenshtein(&member, export);
        let better = match best {
            None => true,
            Some((best_distance, best_name)) => {
                distance < best_distance || (distance == best_distance && export < best_name)
            }
        };
        if better {
            best = Some((distance, export));
        }
    }
    let (distance, suggestion) = best?;
    let allowed = (member.chars().count() / 2).max(1);
    if distance > allowed {
        return None;
    }
    let end = Position::new(
        diagnostic.range.start.line,
        diagnostic.range.start.character + member_token.width() as u32,
    );
    let new_text = if string_index {
        format!("\"{suggestion}\"")
    } else {
        suggestion.clone()
    };
    let parsed_uri: tower_lsp_server::ls_types::Uri = uri.parse().ok()?;
    let mut changes = HashMap::new();
    changes.insert(
        parsed_uri,
        vec![TextEdit {
            range: Range::new(diagnostic.range.start, end),
            new_text,
        }],
    );
    Some((
        format!("Change '{member}' to '{suggestion}'"),
        WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        },
    ))
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            current[j + 1] = (previous[j] + cost)
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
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
