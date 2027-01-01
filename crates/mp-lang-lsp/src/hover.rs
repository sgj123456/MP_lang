use crate::modules::module_member_at;
use crate::shared::{
    builtin, find_import_path_for_alias, parse_document, resolve_import_path,
    visible_local_bindings,
};
use mp_lang::{
    lexer::TokenKind,
    parser::{Expr, ExprKind, Stmt, StmtKind},
};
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
                return self.get_hover_for_token(&document.ast, tokens, index, uri);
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
    ) -> Option<Hover> {
        let token = &tokens[index];
        let token_position = Position::new(
            token.span.line.saturating_sub(1) as u32,
            token.span.column.saturating_sub(1) as u32,
        );
        let text = match &token.kind {
            TokenKind::Identifier(name) => {
                let shadowed = visible_local_bindings(ast, token_position).contains(name);
                if let Some(spec) = builtin(name) {
                    format!("**{}**\n\n{}", name, spec.doc)
                } else if !shadowed
                    && let Some(path) =
                        import_path_for_alias(ast, token.span.line, token.span.column)
                            .or_else(|| find_import_path_for_alias(ast, name))
                {
                    format!("**{name}** - Module imported from `{path}`")
                } else if let Some(receiver) =
                    module_member_at(tokens, token.span.line, token.span.column)
                        .filter(|(_, member)| member == name)
                        .map(|(receiver, _)| receiver)
                    && !visible_local_bindings(ast, token_position).contains(&receiver)
                    && let Some(import_path) = find_import_path_for_alias(ast, &receiver)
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
                    && !visible_local_bindings(ast, token_position).contains(&receiver)
                    && let Some(import_path) = find_import_path_for_alias(ast, &receiver)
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

fn import_path_for_alias(ast: &[Stmt], line: usize, column: usize) -> Option<String> {
    for stmt in ast {
        match &stmt.kind {
            StmtKind::Import {
                path, alias_span, ..
            } if alias_span.line == line && alias_span.column == column => {
                return Some(path.clone());
            }
            StmtKind::Let { value, .. } => {
                if let Some(path) = import_path_in_expr(value, line, column) {
                    return Some(path);
                }
            }
            StmtKind::Function { body, .. } => {
                if let Some(path) = import_path_in_expr(body, line, column) {
                    return Some(path);
                }
            }
            StmtKind::Struct { fields, .. } => {
                for (_, default) in fields {
                    if let Some(expr) = default
                        && let Some(path) = import_path_in_expr(expr, line, column)
                    {
                        return Some(path);
                    }
                }
            }
            StmtKind::Expr(expr) | StmtKind::Result(expr) | StmtKind::Return(Some(expr)) => {
                if let Some(path) = import_path_in_expr(expr, line, column) {
                    return Some(path);
                }
            }
            StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Return(None)
            | StmtKind::Import { .. } => {}
        }
    }
    None
}

fn import_path_in_expr(expr: &Expr, line: usize, column: usize) -> Option<String> {
    if let ExprKind::Block(stmts) = &expr.kind
        && let Some(path) = import_path_for_alias(stmts, line, column)
    {
        return Some(path);
    }
    for child in expr.children() {
        if let Some(path) = import_path_in_expr(child, line, column) {
            return Some(path);
        }
    }
    None
}
