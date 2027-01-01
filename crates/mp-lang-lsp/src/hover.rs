use crate::modules::module_member_at;
use crate::shared::{
    builtin, find_import_path_for_alias_at, parse_document, resolve_import_path,
    visible_local_bindings_tolerant,
};
use mp_lang::{lexer::TokenKind, parser::Stmt};
use tower_lsp_server::ls_types::*;

#[derive(Debug)]
pub struct MpHover;

impl Default for MpHover {
    fn default() -> Self {
        Self::new()
    }
}

impl MpHover {
    pub fn new() -> Self {
        Self
    }

    pub fn hover(&self, content: &str, position: Position) -> Option<Hover> {
        self.hover_with_uri(content, position, None)
    }

    /// Like `hover`, but resolves `import "path"` strings relative to the
    /// importing document when a `file://` URI is available.
    pub fn hover_with_uri(
        &self,
        content: &str,
        position: Position,
        uri: Option<&str>,
    ) -> Option<Hover> {
        let document = parse_document(content);
        let tokens = &document.tokens;

        let line = position.line as usize + 1;
        let col = position.character as usize + 1;

        for (index, token) in tokens.iter().enumerate() {
            let width = token.width();
            if width == 0 || token.span.line != line {
                continue;
            }
            let start = token.span.column;
            let end = start.saturating_add(width);
            if start <= col && col < end {
                return self.get_hover_for_token(
                    &document.ast,
                    tokens,
                    index,
                    uri,
                    !document.parser_errors.is_empty(),
                );
            }
        }

        None
    }

    fn get_hover_for_token(
        &self,
        ast: &[Stmt],
        tokens: &[mp_lang::lexer::Token],
        index: usize,
        uri: Option<&str>,
        tolerant: bool,
    ) -> Option<Hover> {
        let token = &tokens[index];
        let token_position = Position::new(
            token.span.line.saturating_sub(1) as u32,
            token.span.column.saturating_sub(1) as u32,
        );
        let text = match &token.kind {
            TokenKind::Identifier(name) => {
                let is_property = is_property_or_struct_field(tokens, index);
                let shadowed =
                    visible_local_bindings_tolerant(ast, token_position, tolerant).contains(name);
                if !is_property
                    && !shadowed
                    && let Some(spec) = builtin(name)
                {
                    format!("**{}**\n\n{}", name, spec.doc)
                } else if !is_property
                    && !shadowed
                    && let Some(path) = find_import_path_for_alias_at(ast, name, token_position)
                {
                    format!("**{name}** - Module imported from `{path}`")
                } else if let Some(receiver) =
                    module_member_at(tokens, token.span.line, token.span.column)
                        .filter(|(_, member)| member == name)
                        .map(|(receiver, _)| receiver)
                    && !visible_local_bindings_tolerant(ast, token_position, tolerant)
                        .contains(&receiver)
                    && let Some(import_path) =
                        find_import_path_for_alias_at(ast, &receiver, token_position)
                    && let Some(uri) = uri
                    && resolve_import_path(&import_path, uri).is_some()
                {
                    format!("**{name}** - Module export from `{import_path}`")
                } else {
                    format!("**{name}**")
                }
            }
            TokenKind::Number(n) => format!("**Number**: {n}"),
            TokenKind::Boolean(b) => format!("**Boolean**: {b}"),
            TokenKind::String(s) => {
                let is_import = tokens[..index]
                    .iter()
                    .rev()
                    .find(|prior| !matches!(prior.kind, TokenKind::Comment(_) | TokenKind::Newline))
                    .is_some_and(|prior| prior.kind == TokenKind::Import);
                if is_import {
                    match uri.and_then(|uri| resolve_import_path(s, uri)) {
                        Some(path) => format!("**Module**: `{}`", path.display()),
                        None => format!("**Module not found**: `{s}`"),
                    }
                } else if let Some(receiver) =
                    module_member_at(tokens, token.span.line, token.span.column)
                        .filter(|(_, member)| member == s)
                        .map(|(receiver, _)| receiver)
                    && !visible_local_bindings_tolerant(ast, token_position, tolerant)
                        .contains(&receiver)
                    && let Some(import_path) =
                        find_import_path_for_alias_at(ast, &receiver, token_position)
                    && let Some(uri) = uri
                    && resolve_import_path(&import_path, uri).is_some()
                {
                    format!("**{s}** - Module export from `{import_path}`")
                } else {
                    format!("**String**: \"{s}\"")
                }
            }
            TokenKind::Nil => "**nil** - The nil value".to_string(),
            TokenKind::Let => "**let** - Variable declaration keyword".to_string(),
            TokenKind::Fn => "**fn** - Function definition keyword".to_string(),
            TokenKind::If => "**if** - Conditional statement keyword".to_string(),
            TokenKind::Else => "**else** - Else branch keyword".to_string(),
            TokenKind::While => "**while** - Loop statement keyword".to_string(),
            TokenKind::Return => "**return** - Return statement keyword".to_string(),
            TokenKind::Break => "**break** - Break statement keyword".to_string(),
            TokenKind::Continue => "**continue** - Continue statement keyword".to_string(),
            TokenKind::Struct => "**struct** - Struct definition keyword".to_string(),
            TokenKind::Import => "**import** - Module import keyword".to_string(),
            TokenKind::As => "**as** - Import alias keyword".to_string(),
            TokenKind::Not => "**!** - Logical NOT operator".to_string(),
            TokenKind::Plus => "**+** - Addition / concatenation operator".to_string(),
            TokenKind::Minus => "**-** - Subtraction operator".to_string(),
            TokenKind::Multiply => "** * ** - Multiplication operator".to_string(),
            TokenKind::Divide => "**/** - Division operator".to_string(),
            TokenKind::Modulo => "**%** - Modulo operator".to_string(),
            TokenKind::Equal => "**==** - Equality comparison operator".to_string(),
            TokenKind::NotEqual => "**!=** - Inequality comparison operator".to_string(),
            TokenKind::LogicalAnd => "**&&** - Logical AND operator".to_string(),
            TokenKind::LogicalOr => "**||** - Logical OR operator".to_string(),
            TokenKind::GreaterThan => "**>** - Greater than operator".to_string(),
            TokenKind::LessThan => "**<** - Less than operator".to_string(),
            TokenKind::GreaterThanOrEqual => "**>=** - Greater than or equal operator".to_string(),
            TokenKind::LessThanOrEqual => "**<=** - Less than or equal operator".to_string(),
            TokenKind::Assign => "**=** - Assignment operator".to_string(),
            TokenKind::Dot | TokenKind::Colon => {
                "**.** / **:** - Property access operator".to_string()
            }
            _ => return None,
        };
        Some(Hover {
            contents: HoverContents::Scalar(MarkedString::String(text)),
            range: None,
        })
    }
}

fn previous_meaningful_token(
    tokens: &[mp_lang::lexer::Token],
    index: usize,
) -> Option<&mp_lang::lexer::Token> {
    tokens[..index].iter().rev().find(|token| {
        !matches!(
            token.kind,
            TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
        )
    })
}

/// Identifiers used as property accesses or struct field declarations are not
/// variable references, so builtin and import-alias hover must not describe them.
fn is_property_or_struct_field(tokens: &[mp_lang::lexer::Token], index: usize) -> bool {
    let Some(previous) = previous_meaningful_token(tokens, index) else {
        return false;
    };
    if matches!(previous.kind, TokenKind::Dot | TokenKind::Colon) {
        return true;
    }
    if !matches!(previous.kind, TokenKind::LeftBrace | TokenKind::Comma) {
        return false;
    }

    let mut depth = 0usize;
    for position in (0..index).rev() {
        let token = &tokens[position];
        if matches!(
            token.kind,
            TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
        ) {
            continue;
        }
        match &token.kind {
            TokenKind::RightBrace => depth += 1,
            TokenKind::LeftBrace => {
                if depth > 0 {
                    depth -= 1;
                    continue;
                }
                let Some(name_index) = (0..position).rev().find(|&candidate| {
                    !matches!(
                        tokens[candidate].kind,
                        TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
                    )
                }) else {
                    return false;
                };
                if !matches!(tokens[name_index].kind, TokenKind::Identifier(_)) {
                    return false;
                }
                let Some(keyword_index) = (0..name_index).rev().find(|&candidate| {
                    !matches!(
                        tokens[candidate].kind,
                        TokenKind::Comment(_) | TokenKind::Newline | TokenKind::Eof
                    )
                }) else {
                    return false;
                };
                return tokens[keyword_index].kind == TokenKind::Struct;
            }
            _ => {}
        }
    }
    false
}
