use std::collections::HashMap;

use tower_lsp_server::ls_types::*;

use crate::shared::{
    builtin, find_import_path_for_alias_at, parse_document, resolve_import_path,
    visible_local_bindings_tolerant,
};
use mp_lang::lexer::{Token, TokenKind};
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

#[derive(Debug, Default)]
pub struct MpSignatureHelp;

impl MpSignatureHelp {
    pub fn new() -> Self {
        Self
    }

    pub fn signature_help(&self, content: &str, position: Position) -> Option<SignatureHelp> {
        self.signature_help_with_uri(content, position, None)
    }

    /// Like `signature_help`, but also resolves qualified calls on module
    /// aliases (`lib.fn(`) by reading the exported module file.
    pub fn signature_help_with_uri(
        &self,
        content: &str,
        position: Position,
        uri: Option<&str>,
    ) -> Option<SignatureHelp> {
        self.signature_help_with_uri_and_documents(content, position, uri, &HashMap::new())
    }

    /// Like `signature_help_with_uri`, but prefers unsaved contents of open
    /// module documents over reading module files from disk.
    pub fn signature_help_with_uri_and_documents(
        &self,
        content: &str,
        position: Position,
        uri: Option<&str>,
        documents: &HashMap<String, String>,
    ) -> Option<SignatureHelp> {
        let document = parse_document(content);
        let tolerant = !document.parser_errors.is_empty();
        let tokens: Vec<Token> = document
            .tokens
            .iter()
            .filter(|token| {
                !matches!(
                    token.kind,
                    TokenKind::Eof | TokenKind::Newline | TokenKind::Comment(_)
                )
            })
            .cloned()
            .collect();

        let line = position.line as usize + 1;
        let col = position.character as usize + 1;
        let before_cursor: Vec<&Token> = tokens
            .iter()
            .filter(|token| {
                token.span.line < line || (token.span.line == line && token.span.column < col)
            })
            .collect();

        let open_index = find_open_paren(&before_cursor)?;
        let active_parameter = count_active_parameter(&before_cursor[open_index + 1..]);
        let callee_token = before_cursor.get(open_index.checked_sub(1)?)?;
        let (name, qualified_receiver, indexed) = match &callee_token.kind {
            TokenKind::Identifier(name) => {
                let is_member = open_index >= 3
                    && matches!(
                        before_cursor[open_index - 2].kind,
                        TokenKind::Dot | TokenKind::Colon
                    );
                if !is_member
                    && !visible_local_bindings_tolerant(&document.ast, position, tolerant)
                        .contains(name)
                    && let Some(spec) = builtin(name)
                {
                    let label = spec
                        .doc
                        .split(" - ")
                        .next()
                        .unwrap_or(spec.name)
                        .to_string();
                    return Some(SignatureHelp {
                        signatures: vec![SignatureInformation {
                            label,
                            documentation: Some(Documentation::String(spec.doc.to_string())),
                            parameters: None,
                            active_parameter: None,
                        }],
                        active_signature: Some(0),
                        active_parameter: None,
                    });
                }
                let receiver = if is_member {
                    if open_index >= 4
                        && matches!(
                            before_cursor[open_index - 4].kind,
                            TokenKind::Dot | TokenKind::Colon
                        )
                    {
                        return None;
                    }
                    match &before_cursor[open_index - 3].kind {
                        TokenKind::Identifier(receiver)
                            if !visible_local_bindings_tolerant(
                                &document.ast,
                                position,
                                tolerant,
                            )
                            .contains(receiver) =>
                        {
                            Some(receiver.to_string())
                        }
                        _ => return None,
                    }
                } else {
                    None
                };
                (name.clone(), receiver, false)
            }
            TokenKind::RightBracket => {
                let bracket_index = open_index.checked_sub(1)?;
                if bracket_index < 3 {
                    return None;
                }
                let TokenKind::String(member) = &before_cursor[bracket_index - 1].kind else {
                    return None;
                };
                if !matches!(
                    before_cursor[bracket_index - 2].kind,
                    TokenKind::LeftBracket
                ) {
                    return None;
                }
                let TokenKind::Identifier(receiver) = &before_cursor[bracket_index - 3].kind else {
                    return None;
                };
                if bracket_index >= 4
                    && matches!(
                        before_cursor[bracket_index - 4].kind,
                        TokenKind::Dot | TokenKind::Colon
                    )
                {
                    return None;
                }
                if visible_local_bindings_tolerant(&document.ast, position, tolerant)
                    .contains(receiver)
                {
                    return None;
                }
                (member.clone(), Some(receiver.clone()), true)
            }
            _ => return None,
        };

        let params = if let Some(receiver) = qualified_receiver.as_deref() {
            module_function_params(&document.ast, receiver, &name, position, uri, documents)?
        } else {
            let mut signatures = HashMap::new();
            collect_signatures(&document.ast, &mut signatures);
            signatures.get(&name)?.clone()
        };
        let label = match qualified_receiver.as_deref() {
            Some(receiver) if indexed => format!("{receiver}[\"{name}\"]({})", params.join(", ")),
            Some(receiver) => format!("{receiver}.{name}({})", params.join(", ")),
            None => format!("{name}({})", params.join(", ")),
        };
        let parameters = params
            .iter()
            .map(|param| ParameterInformation {
                label: ParameterLabel::Simple(param.clone()),
                documentation: None,
            })
            .collect();
        let active = if active_parameter < params.len() {
            Some(active_parameter as u32)
        } else {
            None
        };
        Some(SignatureHelp {
            signatures: vec![SignatureInformation {
                label,
                documentation: None,
                parameters: Some(parameters),
                active_parameter: active,
            }],
            active_signature: Some(0),
            active_parameter: active,
        })
    }
}

fn find_open_paren(tokens: &[&Token]) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().rev() {
        match token.kind {
            TokenKind::RightParen => depth += 1,
            TokenKind::LeftParen => {
                if depth == 0 {
                    return Some(index);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

fn count_active_parameter(tokens: &[&Token]) -> usize {
    let mut depth = 0usize;
    let mut active = 0usize;
    for token in tokens {
        match token.kind {
            TokenKind::LeftParen | TokenKind::LeftBracket | TokenKind::LeftBrace => depth += 1,
            TokenKind::RightParen | TokenKind::RightBracket | TokenKind::RightBrace => {
                depth = depth.saturating_sub(1);
            }
            TokenKind::Comma if depth == 0 => active += 1,
            _ => {}
        }
    }
    active
}

fn collect_signatures(stmts: &[Stmt], signatures: &mut HashMap<String, Vec<String>>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Function {
                name, params, body, ..
            } => {
                signatures
                    .entry(name.clone())
                    .or_insert_with(|| params.clone());
                collect_expr_signatures(body, signatures);
            }
            StmtKind::Struct { name, fields, .. } => {
                signatures
                    .entry(name.clone())
                    .or_insert_with(|| fields.iter().map(|(field, _)| field.clone()).collect());
                for (_, default) in fields {
                    if let Some(expr) = default {
                        collect_expr_signatures(expr, signatures);
                    }
                }
            }
            StmtKind::Let { value, .. } => collect_expr_signatures(value, signatures),
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                collect_expr_signatures(expr, signatures);
            }
            StmtKind::Import { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None) => {}
        }
    }
}

fn collect_expr_signatures(expr: &Expr, signatures: &mut HashMap<String, Vec<String>>) {
    match &expr.kind {
        ExprKind::Lambda { params, body } => {
            collect_expr_signatures(body, signatures);
            let _ = params;
        }
        ExprKind::Block(stmts) => collect_signatures(stmts, signatures),
        _ => {
            for child in expr.children() {
                collect_expr_signatures(child, signatures);
            }
        }
    }
}

fn module_function_params(
    ast: &[Stmt],
    receiver: &str,
    function: &str,
    position: Position,
    uri: Option<&str>,
    documents: &HashMap<String, String>,
) -> Option<Vec<String>> {
    let uri = uri?;
    let import_path = find_import_path_for_alias_at(ast, receiver, position)?;
    let resolved = resolve_import_path(&import_path, uri)?;
    let module_uri = Uri::from_file_path(&resolved).map(|uri| uri.to_string());
    let source = module_uri
        .as_deref()
        .and_then(|module_uri| documents.get(module_uri).cloned())
        .or_else(|| std::fs::read_to_string(&resolved).ok())?;
    let document = parse_document(&source);
    let mut signatures = HashMap::new();
    collect_signatures(&document.ast, &mut signatures);
    signatures.get(function).cloned()
}
