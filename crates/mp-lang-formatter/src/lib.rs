use std::collections::HashMap;

use mp_lang::lexer;
use mp_lang::lexer::TokenKind;
use mp_lang::parser;
use mp_lang::parser::{Expr, ExprKind, Stmt, StmtKind};

struct CommentItem {
    line: usize,
    column: usize,
    end_line: usize,
    text: String,
}

pub struct Formatter {
    indent: usize,
    output: String,
    comments: Vec<CommentItem>,
    next_comment: usize,
    last_emitted_line: usize,
    delimiter_close: HashMap<(usize, usize), (usize, usize)>,
    call_closes: HashMap<(usize, usize), (usize, usize)>,
    suppress_blank_lines: usize,
}

impl Default for Formatter {
    fn default() -> Self {
        Self::new()
    }
}

impl Formatter {
    pub fn new() -> Self {
        Self {
            indent: 0,
            output: String::new(),
            comments: Vec::new(),
            next_comment: 0,
            last_emitted_line: 0,
            delimiter_close: HashMap::new(),
            call_closes: HashMap::new(),
            suppress_blank_lines: 0,
        }
    }

    pub fn format(&mut self, source: &str) -> Result<String, String> {
        self.output.clear();
        self.indent = 0;
        self.suppress_blank_lines = 0;
        self.delimiter_close.clear();
        self.call_closes.clear();
        let (tokens, lexer_errors) = lexer::tokenize_with_errors(source);
        self.collect_comments(source, &tokens);
        self.collect_delimiters(&tokens);
        let (stmts, parser_errors) = parser::parse_with_errors(tokens);
        self.format_statements(&stmts, usize::MAX, 0);
        if !lexer_errors.is_empty() || !parser_errors.is_empty() {
            return Err(lexer_errors
                .iter()
                .map(|e| e.to_string())
                .chain(parser_errors.iter().map(|e| e.to_string()))
                .collect::<Vec<_>>()
                .join("\n"));
        }
        Ok(self.output.clone())
    }

    fn collect_comments(&mut self, source: &str, tokens: &[lexer::Token]) {
        self.comments.clear();
        self.next_comment = 0;
        self.last_emitted_line = 0;
        let lines: Vec<&str> = source.lines().collect();
        for token in tokens {
            if let TokenKind::Comment(content) = &token.kind {
                let line = token.span.line;
                let column = token.span.column;
                let is_line_comment = lines
                    .get(line.saturating_sub(1))
                    .map(|source_line| {
                        let char_index = utf16_column_to_char_index(
                            source_line,
                            column.saturating_sub(1) as u32,
                        );
                        let byte_index = source_line
                            .char_indices()
                            .nth(char_index)
                            .map_or(source_line.len(), |(index, _)| index);
                        source_line[byte_index..].starts_with("//")
                    })
                    .unwrap_or(true);
                let text = if is_line_comment {
                    format!("//{content}")
                } else {
                    format!("/*{content}*/")
                };
                let end_line = line + text.matches('\n').count();
                self.comments.push(CommentItem {
                    line,
                    column,
                    end_line,
                    text,
                });
            }
        }
    }

    fn collect_delimiters(&mut self, tokens: &[lexer::Token]) {
        self.delimiter_close.clear();
        self.call_closes.clear();
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for token in tokens {
            match token.kind {
                TokenKind::LeftBrace | TokenKind::LeftBracket | TokenKind::LeftParen => {
                    stack.push((token.span.line, token.span.column));
                }
                TokenKind::RightBrace | TokenKind::RightBracket | TokenKind::RightParen => {
                    if let Some(open) = stack.pop() {
                        self.delimiter_close
                            .insert(open, (token.span.line, token.span.column));
                    }
                }
                _ => {}
            }
        }

        // Map a direct call name position to its closing parenthesis so
        // `name(...)` can preserve comments inside the argument list.
        for (index, token) in tokens.iter().enumerate() {
            if !matches!(token.kind, TokenKind::Identifier(_)) {
                continue;
            }
            let key = (token.span.line, token.span.column);
            let mut cursor = index + 1;
            while cursor < tokens.len() && matches!(tokens[cursor].kind, TokenKind::Comment(_)) {
                cursor += 1;
            }
            if cursor < tokens.len() && matches!(tokens[cursor].kind, TokenKind::LeftParen) {
                let open = (tokens[cursor].span.line, tokens[cursor].span.column);
                if let Some(close) = self.delimiter_close.get(&open).copied() {
                    self.call_closes.insert(key, close);
                }
            }
        }
    }

    fn emit_blank_lines_to(&mut self, line: usize) {
        if self.output.is_empty() || self.suppress_blank_lines > 0 {
            return;
        }
        let blank_lines = line.saturating_sub(self.last_emitted_line + 1);
        for _ in 0..blank_lines {
            self.output.push('\n');
        }
    }

    fn flush_comments_before(&mut self, line: usize, column: usize) {
        while let Some(comment) = self.comments.get(self.next_comment) {
            if comment.line < line || (comment.line == line && comment.column <= column) {
                let comment_line = comment.line;
                let end_line = comment.end_line;
                let text = comment.text.clone();
                if !self.output.is_empty() && !self.output.ends_with('\n') {
                    self.output.push('\n');
                    self.last_emitted_line = comment_line.saturating_sub(1);
                }
                self.emit_blank_lines_to(comment_line);
                self.add_indent();
                self.output.push_str(&text);
                self.output.push('\n');
                self.last_emitted_line = end_line;
                self.next_comment += 1;
            } else {
                break;
            }
        }
    }

    fn format_statements(&mut self, stmts: &[Stmt], end_line: usize, end_column: usize) {
        for stmt in stmts {
            self.flush_comments_before(stmt.span.line, stmt.span.column);
            self.emit_blank_lines_to(stmt.span.line);
            self.format_statement(stmt);
            if !self.output.ends_with('\n') {
                self.output.push('\n');
            }
            self.last_emitted_line = self.last_emitted_line.max(stmt_end_line(stmt));
        }
        self.flush_comments_before(end_line, end_column);
    }

    fn format_statement(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Import { path, alias, .. } => {
                self.add_indent();
                self.output.push_str("import \"");
                self.output.push_str(&escape_string(path));
                self.output.push_str("\" as ");
                self.output.push_str(alias);
            }
            StmtKind::Let { name, value, .. } => {
                self.add_indent();
                self.output.push_str("let ");
                self.output.push_str(name);
                self.output.push_str(" = ");
                self.format_expr(value);
                self.output.push(';');
            }
            StmtKind::Function {
                name, params, body, ..
            } => {
                self.add_indent();
                self.output.push_str("fn ");
                self.output.push_str(name);
                self.output.push('(');
                for (i, param) in params.iter().enumerate() {
                    if i > 0 {
                        self.output.push_str(", ");
                    }
                    self.output.push_str(param);
                }
                self.output.push_str(") ");
                self.format_expr(body);
            }
            StmtKind::Expr(expr) => {
                self.add_indent();
                self.format_expr(expr);
            }
            StmtKind::Result(expr) => {
                self.add_indent();
                self.format_expr(expr);
            }
            StmtKind::Return(value) => {
                self.add_indent();
                self.output.push_str("return");
                if let Some(expr) = value {
                    self.output.push(' ');
                    self.format_expr(expr);
                }
            }
            StmtKind::Break => {
                self.add_indent();
                self.output.push_str("break");
            }
            StmtKind::Continue => {
                self.add_indent();
                self.output.push_str("continue");
            }
            StmtKind::Struct { name, fields, .. } => {
                self.add_indent();
                self.output.push_str("struct ");
                self.output.push_str(name);
                self.output.push_str(" { ");
                for (i, (field_name, default_value)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.output.push_str(", ");
                    }
                    self.output.push_str(field_name);
                    if let Some(value) = default_value {
                        self.output.push_str(" = ");
                        self.format_expr(value);
                    }
                }
                self.output.push_str(" }");
            }
        }
    }

    fn format_expr(&mut self, expr: &Expr) {
        self.flush_comments_before_expr(expr);
        match &expr.kind {
            ExprKind::Number(n) => {
                self.output.push_str(&n.to_string());
            }
            ExprKind::Boolean(b) => {
                self.output.push_str(if *b { "true" } else { "false" });
            }
            ExprKind::String(s) => {
                self.output.push('"');
                self.output.push_str(&escape_string(s));
                self.output.push('"');
            }
            ExprKind::Nil => {
                self.output.push_str("nil");
            }
            ExprKind::Variable(name) => {
                self.output.push_str(name);
            }
            ExprKind::Array(elements) => {
                let open = (expr.span.line, expr.span.column);
                let close = self
                    .delimiter_close
                    .get(&open)
                    .copied()
                    .filter(|&close| self.has_comments_in_range(open, close));
                if let Some(close) = close {
                    self.output.push_str("[\n");
                    self.indent += 1;
                    self.suppress_blank_lines += 1;
                    self.last_emitted_line = self.last_emitted_line.max(open.0);
                    for (i, elem) in elements.iter().enumerate() {
                        self.flush_comments_before_expr(elem);
                        self.add_indent();
                        self.format_expr(elem);
                        if i + 1 < elements.len() {
                            self.output.push(',');
                        }
                        self.output.push('\n');
                        self.last_emitted_line = self.last_emitted_line.max(expr_end_line(elem));
                    }
                    self.flush_comments_before(close.0, close.1);
                    self.suppress_blank_lines -= 1;
                    self.indent -= 1;
                    self.add_indent();
                    self.output.push(']');
                    self.last_emitted_line = self.last_emitted_line.max(close.0);
                } else {
                    self.output.push('[');
                    for (i, elem) in elements.iter().enumerate() {
                        if i > 0 {
                            self.output.push_str(", ");
                        }
                        self.format_expr(elem);
                    }
                    self.output.push(']');
                }
            }
            ExprKind::Object(properties) => {
                let open = (expr.span.line, expr.span.column);
                let close = self
                    .delimiter_close
                    .get(&open)
                    .copied()
                    .filter(|&close| self.has_comments_in_range(open, close));
                if let Some(close) = close {
                    if properties.is_empty() {
                        self.output.push_str("{\n");
                        self.indent += 1;
                        self.suppress_blank_lines += 1;
                        self.last_emitted_line = self.last_emitted_line.max(open.0);
                        self.flush_comments_before(close.0, close.1);
                        self.suppress_blank_lines -= 1;
                        self.indent -= 1;
                        self.add_indent();
                        self.output.push('}');
                        self.last_emitted_line = self.last_emitted_line.max(close.0);
                        return;
                    }
                    self.output.push_str("{\n");
                    self.indent += 1;
                    self.suppress_blank_lines += 1;
                    self.last_emitted_line = self.last_emitted_line.max(open.0);
                    for (i, (key, value)) in properties.iter().enumerate() {
                        let (line, column) = expr_start_span(value);
                        self.flush_comments_before(line, column);
                        self.add_indent();
                        self.output.push('"');
                        self.output.push_str(&escape_string(key));
                        self.output.push_str("\": ");
                        self.format_expr(value);
                        if i + 1 < properties.len() {
                            self.output.push(',');
                        }
                        self.output.push('\n');
                        self.last_emitted_line = self.last_emitted_line.max(expr_end_line(value));
                    }
                    self.flush_comments_before(close.0, close.1);
                    self.suppress_blank_lines -= 1;
                    self.indent -= 1;
                    self.add_indent();
                    self.output.push('}');
                    self.last_emitted_line = self.last_emitted_line.max(close.0);
                    return;
                }
                if properties.is_empty() {
                    self.output.push_str("{}");
                    return;
                }
                self.output.push_str("{ ");
                for (i, (key, value)) in properties.iter().enumerate() {
                    if i > 0 {
                        self.output.push_str(", ");
                    }
                    self.output.push('"');
                    self.output.push_str(&escape_string(key));
                    self.output.push_str("\": ");
                    self.format_expr(value);
                }
                self.output.push_str(" }");
            }
            ExprKind::Parenthesized(expr) => {
                self.output.push('(');
                self.format_expr(expr);
                self.output.push(')');
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.output.push_str("if ");
                self.format_expr(condition);
                self.output.push(' ');
                self.format_expr(then_branch);
                if let Some(else_expr) = else_branch {
                    self.output.push_str(" else ");
                    self.format_expr(else_expr);
                }
            }
            ExprKind::While { condition, body } => {
                self.output.push_str("while ");
                self.format_expr(condition);
                self.output.push(' ');
                self.format_expr(body);
            }
            ExprKind::Block(statements) => {
                self.output.push_str("{\n");
                self.indent += 1;
                let first_line = statements
                    .first()
                    .map(|stmt| stmt.span.line)
                    .unwrap_or(expr.span.line);
                self.last_emitted_line = first_line.saturating_sub(1);
                self.format_statements(statements, expr.span.line, expr.span.column);
                self.indent -= 1;
                self.add_indent();
                self.output.push('}');
                self.last_emitted_line = self.last_emitted_line.max(expr.span.line);
            }
            ExprKind::BinaryOp { left, op, right } => {
                self.format_expr(left);
                self.output.push(' ');
                self.output.push_str(&token_kind_to_string(op));
                self.output.push(' ');
                self.format_expr(right);
            }
            ExprKind::UnaryOp { op, expr } => {
                self.output.push_str(&token_kind_to_string(op));
                self.format_expr(expr);
            }
            ExprKind::FunctionCall { name, args } => {
                let open = (expr.span.line, expr.span.column);
                let close = self
                    .call_closes
                    .get(&open)
                    .copied()
                    .filter(|&close| self.has_comments_in_range(open, close));
                self.output.push_str(name);
                if let Some(close) = close {
                    self.output.push_str("(\n");
                    self.indent += 1;
                    self.suppress_blank_lines += 1;
                    self.last_emitted_line = self.last_emitted_line.max(open.0);
                    for (i, arg) in args.iter().enumerate() {
                        self.flush_comments_before_expr(arg);
                        self.add_indent();
                        self.format_expr(arg);
                        if i + 1 < args.len() {
                            self.output.push(',');
                        }
                        self.output.push('\n');
                        self.last_emitted_line = self.last_emitted_line.max(expr_end_line(arg));
                    }
                    self.flush_comments_before(close.0, close.1);
                    self.suppress_blank_lines -= 1;
                    self.indent -= 1;
                    self.add_indent();
                    self.output.push(')');
                    self.last_emitted_line = self.last_emitted_line.max(close.0);
                } else {
                    self.output.push('(');
                    for (i, arg) in args.iter().enumerate() {
                        if i > 0 {
                            self.output.push_str(", ");
                        }
                        self.format_expr(arg);
                    }
                    self.output.push(')');
                }
            }
            ExprKind::Call { callee, args } => {
                let open = expr_start_span(callee);
                let close = (expr.span.line, expr.span.column);
                let multiline = self.has_comments_in_range(open, close);
                self.format_expr(callee);
                if multiline {
                    self.output.push_str("(\n");
                    self.indent += 1;
                    self.suppress_blank_lines += 1;
                    self.last_emitted_line = self.last_emitted_line.max(open.0);
                    for (i, arg) in args.iter().enumerate() {
                        self.flush_comments_before_expr(arg);
                        self.add_indent();
                        self.format_expr(arg);
                        if i + 1 < args.len() {
                            self.output.push(',');
                        }
                        self.output.push('\n');
                        self.last_emitted_line = self.last_emitted_line.max(expr_end_line(arg));
                    }
                    self.flush_comments_before(close.0, close.1);
                    self.suppress_blank_lines -= 1;
                    self.indent -= 1;
                    self.add_indent();
                    self.output.push(')');
                    self.last_emitted_line = self.last_emitted_line.max(close.0);
                } else {
                    self.output.push('(');
                    for (i, arg) in args.iter().enumerate() {
                        if i > 0 {
                            self.output.push_str(", ");
                        }
                        self.format_expr(arg);
                    }
                    self.output.push(')');
                }
            }
            ExprKind::Lambda { params, body } => {
                self.output.push_str("fn(");
                self.output.push_str(&params.join(", "));
                self.output.push_str(") ");
                self.format_expr(body);
            }
            ExprKind::Index { object, index } => {
                self.format_expr(object);
                self.output.push('[');
                self.format_expr(index);
                self.output.push(']');
            }
            ExprKind::GetProperty { object, property } => {
                self.format_expr(object);
                self.output.push('.');
                self.output.push_str(property);
            }
        }
    }

    fn flush_comments_before_expr(&mut self, expr: &Expr) {
        if matches!(
            expr.kind,
            ExprKind::Block(_) | ExprKind::If { .. } | ExprKind::While { .. }
        ) {
            return;
        }
        let (line, column) = expr_start_span(expr);
        self.flush_comments_before(line, column);
    }

    fn has_comments_in_range(&self, open: (usize, usize), close: (usize, usize)) -> bool {
        self.comments[self.next_comment..].iter().any(|comment| {
            let position = (comment.line, comment.column);
            position > open && position < close
        })
    }

    fn add_indent(&mut self) {
        for _ in 0..self.indent {
            self.output.push_str("    ");
        }
    }
}

fn expr_start_span(expr: &Expr) -> (usize, usize) {
    match &expr.kind {
        ExprKind::BinaryOp { left, .. } => expr_start_span(left),
        ExprKind::Index { object, .. } => expr_start_span(object),
        ExprKind::GetProperty { object, .. } => expr_start_span(object),
        ExprKind::Call { callee, .. } => expr_start_span(callee),
        ExprKind::Parenthesized(inner) => expr_start_span(inner),
        _ => (expr.span.line, expr.span.column),
    }
}

fn token_kind_to_string(kind: &TokenKind) -> String {
    match kind {
        TokenKind::Plus => "+".to_string(),
        TokenKind::Minus => "-".to_string(),
        TokenKind::Multiply => "*".to_string(),
        TokenKind::Divide => "/".to_string(),
        TokenKind::Modulo => "%".to_string(),
        TokenKind::Assign => "=".to_string(),
        TokenKind::Equal => "==".to_string(),
        TokenKind::NotEqual => "!=".to_string(),
        TokenKind::LogicalAnd => "&&".to_string(),
        TokenKind::LogicalOr => "||".to_string(),
        TokenKind::Not => "!".to_string(),
        TokenKind::GreaterThan => ">".to_string(),
        TokenKind::GreaterThanOrEqual => ">=".to_string(),
        TokenKind::LessThan => "<".to_string(),
        TokenKind::LessThanOrEqual => "<=".to_string(),
        _ => kind.to_string(),
    }
}

fn escape_string(s: &str) -> String {
    let mut result = String::new();
    for c in s.chars() {
        match c {
            '\n' => result.push_str("\\n"),
            '\t' => result.push_str("\\t"),
            '\r' => result.push_str("\\r"),
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            _ => result.push(c),
        }
    }
    result
}

fn utf16_column_to_char_index(line: &str, utf16_column: u32) -> usize {
    let mut units = 0u32;
    for (index, ch) in line.chars().enumerate() {
        if units >= utf16_column {
            return index;
        }
        units += ch.len_utf16() as u32;
    }
    line.chars().count()
}

fn expr_end_line(expr: &Expr) -> usize {
    match &expr.kind {
        ExprKind::Block(_) => expr.span.line,
        _ => expr
            .children()
            .into_iter()
            .map(expr_end_line)
            .max()
            .unwrap_or(expr.span.line)
            .max(expr.span.line),
    }
}

fn stmt_end_line(stmt: &Stmt) -> usize {
    let mut line = stmt.span.line;
    match &stmt.kind {
        StmtKind::Let { value, .. } => line = line.max(expr_end_line(value)),
        StmtKind::Function { body, .. } => line = line.max(expr_end_line(body)),
        StmtKind::Struct { fields, .. } => {
            for (_, default) in fields {
                if let Some(expr) = default {
                    line = line.max(expr_end_line(expr));
                }
            }
        }
        StmtKind::Expr(expr) | StmtKind::Result(expr) => {
            line = line.max(expr_end_line(expr));
        }
        StmtKind::Return(Some(expr)) => line = line.max(expr_end_line(expr)),
        _ => {}
    }
    line
}

pub fn format_code(source: &str) -> Result<String, String> {
    let mut formatter = Formatter::new();
    formatter.format(source)
}
