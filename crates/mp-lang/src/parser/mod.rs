mod ast;
mod error;

pub use ast::{Expr, ExprKind, Stmt, StmtKind};
pub use error::ParserError;

use crate::lexer::{Token, TokenKind};
use crate::number::Number;

pub struct Parser {
    tokens: Vec<Token>,
    current: usize,
    errors: Vec<ParserError>,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            current: 0,
            errors: Vec::new(),
        }
    }

    pub fn get_errors(&self) -> &[ParserError] {
        &self.errors
    }

    fn report_error(&mut self, error: ParserError) {
        self.errors.push(error);
    }

    fn peek_next(&self) -> Option<&Token> {
        self.tokens.get(self.current + 1)
    }

    pub fn parse(&mut self) -> Vec<Stmt> {
        self.tokens
            .retain(|token| !matches!(token.kind, TokenKind::Comment(_)));
        if self.tokens.is_empty() {
            self.tokens.push(Token {
                kind: TokenKind::Eof,
                span: crate::lexer::Span { line: 1, column: 1 },
            });
        }
        let mut statements = Vec::new();
        let mut previous_current = usize::MAX;
        while !self.is_at_end() {
            statements.push(self.statement());
            if self.current == previous_current {
                self.advance();
            }
            previous_current = self.current;
        }
        mark_last_result(&mut statements);
        statements
    }

    fn delete_empty_lines(&mut self) {
        self.delete_continuous_tokens(&TokenKind::Newline);
    }

    fn delete_empty_statements(&mut self) {
        loop {
            if !self.match_token(&TokenKind::Semicolon) && !self.match_token(&TokenKind::Newline) {
                break;
            }
        }
    }

    fn delete_continuous_tokens(&mut self, kind: &TokenKind) {
        while self.match_token(kind) {}
    }

    fn statement(&mut self) -> Stmt {
        self.delete_empty_statements();
        let stmt = if self.match_token(&TokenKind::Let) {
            self.let_statement()
        } else if self.match_token(&TokenKind::Import) {
            self.import_statement()
        } else if self.match_token(&TokenKind::Fn) {
            self.function_statement()
        } else if self.match_token(&TokenKind::Struct) {
            self.struct_statement()
        } else if self.match_token(&TokenKind::Continue) {
            Stmt {
                kind: StmtKind::Continue,
                span: self.previous().span,
            }
        } else if self.match_token(&TokenKind::Break) {
            Stmt {
                kind: StmtKind::Break,
                span: self.previous().span,
            }
        } else if self.match_token(&TokenKind::Return) {
            let return_span = self.previous().span;
            let value = if !self.check(&TokenKind::Semicolon) && !self.check(&TokenKind::Newline) {
                Some(self.expression())
            } else {
                None
            };
            Stmt {
                kind: StmtKind::Return(value),
                span: return_span,
            }
        } else {
            let expr = self.expression();
            let expr_span = expr.start_span();
            if !self.check(&TokenKind::Semicolon)
                && !self.check(&TokenKind::Newline)
                && !self.check(&TokenKind::RightBrace)
                && !self.is_at_end()
            {
                self.report_error(ParserError::new(
                    self.peek().span,
                    error::ParserErrorKind::UnexpectedToken(self.peek().clone()),
                    "Unexpected token. Expected a statement.".into(),
                ));
            }
            Stmt {
                kind: StmtKind::Expr(expr),
                span: expr_span,
            }
        };
        if !matches!(stmt.kind, StmtKind::Expr(_))
            && !self.match_token(&TokenKind::Semicolon)
            && !self.match_token(&TokenKind::Newline)
            && !self.is_at_end()
            && !self.check(&TokenKind::RightBrace)
        {
            self.report_error(ParserError::new(
                self.peek().span,
                error::ParserErrorKind::UnexpectedToken(self.peek().clone()),
                "Unexpected token. Expected ';' or newline".into(),
            ));
        }
        self.delete_empty_statements();
        stmt
    }

    fn while_expression(&mut self) -> Expr {
        let keyword_span = self.previous().span;
        self.delete_empty_lines();
        let condition = self.expression();
        self.delete_empty_lines();
        let body = self.expression();
        Expr {
            kind: ExprKind::While {
                condition: Box::new(condition),
                body: Box::new(body),
            },
            span: keyword_span,
        }
    }

    fn import_statement(&mut self) -> Stmt {
        let import_span = self.previous().span;
        let (path, path_span) = match &self.peek().kind {
            TokenKind::String(path) => {
                let path = path.clone();
                let span = self.peek().span;
                self.advance();
                (path, span)
            }
            _ => {
                let token = self.peek().clone();
                let span = token.span;
                self.report_error(ParserError::new(
                    span,
                    error::ParserErrorKind::UnexpectedToken(token),
                    "Expect string path after 'import'".into(),
                ));
                (String::new(), span)
            }
        };
        self.consume(&TokenKind::As, "Expect 'as' after import path");
        let alias = self.consume_identifier();
        let alias_span = self.previous().span;
        Stmt {
            kind: StmtKind::Import {
                path,
                path_span,
                alias,
                alias_span,
            },
            span: import_span,
        }
    }

    fn let_statement(&mut self) -> Stmt {
        let name = self.consume_identifier();
        let name_span = self.previous().span;
        self.consume(&TokenKind::Assign, "Expect '=' after variable name");
        self.delete_empty_lines();
        let value = self.expression();
        Stmt {
            kind: StmtKind::Let {
                name,
                name_span,
                value,
            },
            span: name_span,
        }
    }

    fn expression(&mut self) -> Expr {
        if self.match_token(&TokenKind::If) {
            self.if_expression()
        } else if self.match_token(&TokenKind::While) {
            self.while_expression()
        } else if self.match_token(&TokenKind::Fn) {
            self.lambda_expression()
        } else {
            self.assignment()
        }
    }

    fn lambda_expression(&mut self) -> Expr {
        let fn_span = self.previous().span;
        self.delete_empty_lines();
        self.consume(&TokenKind::LeftParen, "Expect '(' after 'fn'");
        let params = self.parse_param_list();
        self.delete_empty_lines();
        let body = self.expression();
        Expr {
            kind: ExprKind::Lambda {
                params,
                body: Box::new(body),
            },
            span: fn_span,
        }
    }

    fn parse_param_list(&mut self) -> Vec<String> {
        let mut params = Vec::new();
        if !self.match_token(&TokenKind::RightParen) {
            loop {
                self.delete_empty_lines();
                params.push(self.consume_identifier());
                self.delete_empty_lines();
                if !self.match_token(&TokenKind::Comma) {
                    break;
                }
            }
            self.delete_empty_lines();
            self.consume(&TokenKind::RightParen, "Expect ')' after parameters");
        }
        params
    }

    fn parse_call_args(&mut self) -> Vec<Expr> {
        let mut args = Vec::new();
        self.delete_empty_lines();
        if !self.match_token(&TokenKind::RightParen) {
            loop {
                self.delete_empty_lines();
                args.push(self.expression());
                self.delete_empty_lines();
                if !self.match_token(&TokenKind::Comma) {
                    break;
                }
            }
            self.delete_empty_lines();
            self.consume(&TokenKind::RightParen, "Expect ')' after arguments");
        }
        args
    }

    fn assignment(&mut self) -> Expr {
        let expr = self.equality();

        if self.match_token(&TokenKind::Assign) {
            self.delete_empty_lines();
            let value = self.assignment();
            let valid_target = matches!(
                &expr.kind,
                ExprKind::Variable(_) | ExprKind::Index { .. } | ExprKind::GetProperty { .. }
            );
            if valid_target {
                let span = expr.span;
                return Expr {
                    kind: ExprKind::BinaryOp {
                        left: Box::new(expr),
                        op: TokenKind::Assign,
                        right: Box::new(value),
                    },
                    span,
                };
            }
            self.report_error(ParserError::new(
                self.previous().span,
                error::ParserErrorKind::UnexpectedToken(self.previous().clone()),
                "Invalid assignment target: expected a variable, index or property".into(),
            ));
        }

        expr
    }

    /// Parse a left-associative binary level.
    fn binary_op(&mut self, next: fn(&mut Self) -> Expr, ops: &[TokenKind]) -> Expr {
        let mut expr = next(self);
        loop {
            let mut matched = None;
            for candidate in ops {
                if self.match_token(candidate) {
                    matched = Some(self.previous().kind.clone());
                    break;
                }
            }
            let Some(op) = matched else { break };
            self.delete_empty_lines();
            let right = next(self);
            let span = expr.span;
            expr = Expr {
                kind: ExprKind::BinaryOp {
                    left: Box::new(expr),
                    op,
                    right: Box::new(right),
                },
                span,
            };
        }
        expr
    }

    fn equality(&mut self) -> Expr {
        self.binary_op(Self::comparison, &[TokenKind::Equal, TokenKind::NotEqual])
    }

    fn comparison(&mut self) -> Expr {
        self.binary_op(
            Self::logical_or,
            &[
                TokenKind::GreaterThan,
                TokenKind::GreaterThanOrEqual,
                TokenKind::LessThan,
                TokenKind::LessThanOrEqual,
            ],
        )
    }

    fn logical_or(&mut self) -> Expr {
        self.binary_op(Self::logical_and, &[TokenKind::LogicalOr])
    }

    fn logical_and(&mut self) -> Expr {
        self.binary_op(Self::term, &[TokenKind::LogicalAnd])
    }

    fn term(&mut self) -> Expr {
        self.binary_op(Self::factor, &[TokenKind::Plus, TokenKind::Minus])
    }

    fn factor(&mut self) -> Expr {
        self.binary_op(
            Self::unary,
            &[TokenKind::Multiply, TokenKind::Divide, TokenKind::Modulo],
        )
    }

    fn unary(&mut self) -> Expr {
        if self.match_token(&TokenKind::Minus) || self.match_token(&TokenKind::Not) {
            let op = self.previous().kind.clone();
            let op_span = self.previous().span;
            self.delete_empty_lines();
            let expr = self.unary();
            return Expr {
                kind: ExprKind::UnaryOp {
                    op,
                    expr: Box::new(expr),
                },
                span: op_span,
            };
        }
        self.primary()
    }

    fn primary(&mut self) -> Expr {
        if self.is_at_end() {
            let span = self.previous().span;
            self.report_error(ParserError::new(
                span,
                error::ParserErrorKind::UnexpectedEOF,
                "Unexpected end of file. Expected expression.".into(),
            ));
            return Expr {
                kind: ExprKind::Number(Number::Float(0.0)),
                span,
            };
        }
        let expr = match &self.peek().kind {
            TokenKind::Number(n) => {
                let num = n.clone();
                let span = self.peek().span;
                self.advance();
                Expr {
                    kind: ExprKind::Number(num),
                    span,
                }
            }
            TokenKind::Boolean(b) => {
                let val = *b;
                let span = self.peek().span;
                self.advance();
                Expr {
                    kind: ExprKind::Boolean(val),
                    span,
                }
            }
            TokenKind::Nil => {
                let span = self.peek().span;
                self.advance();
                Expr {
                    kind: ExprKind::Nil,
                    span,
                }
            }
            TokenKind::String(s) => {
                let s = s.clone();
                let span = self.peek().span;
                self.advance();
                Expr {
                    kind: ExprKind::String(s),
                    span,
                }
            }
            TokenKind::Identifier(name) => {
                let name = name.clone();
                let span = self.peek().span;
                self.advance();

                if self.match_token(&TokenKind::LeftParen) {
                    let args = self.parse_call_args();
                    let call = Expr {
                        kind: ExprKind::FunctionCall { name, args },
                        span,
                    };
                    // A call expression is itself a primary, so allow chained
                    // property/index/call postfix operations such as f().x.
                    return self.postfix_expression(call);
                }
                Expr {
                    kind: ExprKind::Variable(name),
                    span,
                }
            }
            TokenKind::LeftParen => {
                self.advance();
                self.delete_empty_lines();
                let inner = self.expression();
                self.delete_empty_lines();
                self.consume(&TokenKind::RightParen, "Expect ')' after expression");
                Expr {
                    kind: ExprKind::Parenthesized(Box::new(inner)),
                    span: self.previous().span,
                }
            }
            TokenKind::LeftBrace => {
                let brace_span = self.peek().span;
                self.advance();
                self.delete_empty_lines();
                let is_empty_object = self.check(&TokenKind::RightBrace);
                let is_object = is_empty_object
                    || matches!(&self.peek().kind, TokenKind::String(_))
                        && matches!(
                            self.peek_next(),
                            Some(Token {
                                kind: TokenKind::Colon,
                                ..
                            })
                        );

                if is_object {
                    let mut properties = Vec::new();
                    let object_span = brace_span;
                    while !self.check(&TokenKind::RightBrace) && !self.is_at_end() {
                        self.delete_empty_lines();
                        if self.check(&TokenKind::RightBrace) {
                            break;
                        }
                        let key = if let TokenKind::String(name) = &self.peek().kind {
                            name.clone()
                        } else {
                            self.report_error(ParserError::new(
                                self.peek().span,
                                error::ParserErrorKind::UnexpectedToken(self.peek().clone()),
                                "Expect property name".into(),
                            ));
                            String::new()
                        };
                        self.advance();
                        self.consume(&TokenKind::Colon, "Expect ':' after property name");
                        let value = self.expression();
                        properties.push((key, value));

                        if !self.match_token(&TokenKind::Comma) {
                            self.delete_empty_lines();
                            break;
                        }
                        self.delete_empty_lines();
                    }
                    self.delete_empty_lines();
                    self.consume(&TokenKind::RightBrace, "Expect '}' after object properties");
                    return Expr {
                        kind: ExprKind::Object(properties),
                        span: object_span,
                    };
                }

                let mut statements = Vec::new();
                let mut previous_current = usize::MAX;
                while !self.check(&TokenKind::RightBrace) && !self.is_at_end() {
                    statements.push(self.statement());
                    if self.current == previous_current {
                        self.advance();
                    }
                    previous_current = self.current;
                }
                self.delete_empty_lines();
                self.consume(&TokenKind::RightBrace, "Expect '}' after block");
                mark_last_result(&mut statements);
                Expr {
                    kind: ExprKind::Block(statements),
                    span: self.previous().span,
                }
            }
            TokenKind::LeftBracket => {
                let array_span = self.peek().span;
                self.advance();
                self.delete_empty_lines();
                let mut elements = Vec::new();
                let mut previous_current = usize::MAX;
                while !self.check(&TokenKind::RightBracket) && !self.is_at_end() {
                    elements.push(self.expression());
                    self.delete_empty_lines();
                    if self.current == previous_current {
                        self.advance();
                    }
                    previous_current = self.current;
                    if !self.match_token(&TokenKind::Comma) {
                        break;
                    }
                    self.delete_empty_lines();
                }
                self.delete_empty_lines();
                self.consume(&TokenKind::RightBracket, "Expect ']' after array elements");
                Expr {
                    kind: ExprKind::Array(elements),
                    span: array_span,
                }
            }

            _ => {
                let token = self.peek();
                let span = token.span;
                self.report_error(ParserError::new(
                    span,
                    error::ParserErrorKind::UnexpectedToken(token.clone()),
                    "Expected an expression".into(),
                ));
                Expr {
                    kind: ExprKind::Number(Number::Float(0.0)),
                    span,
                }
            }
        };

        self.postfix_expression(expr)
    }

    fn postfix_expression(&mut self, mut expr: Expr) -> Expr {
        loop {
            if self.match_token(&TokenKind::LeftParen) {
                let args = self.parse_call_args();
                expr = Expr {
                    kind: ExprKind::Call {
                        callee: Box::new(expr),
                        args,
                    },
                    span: self.previous().span,
                };
            } else if self.match_token(&TokenKind::LeftBracket) {
                self.delete_empty_lines();
                let index = self.expression();
                self.delete_empty_lines();
                self.consume(&TokenKind::RightBracket, "Expect ']' after index");
                expr = Expr {
                    kind: ExprKind::Index {
                        object: Box::new(expr),
                        index: Box::new(index),
                    },
                    span: self.previous().span,
                };
            } else if self.match_token(&TokenKind::Colon) || self.match_token(&TokenKind::Dot) {
                if let TokenKind::Identifier(property) = &self.peek().kind {
                    let prop_name = property.clone();
                    let prop_span = self.peek().span;
                    self.advance();
                    expr = Expr {
                        kind: ExprKind::GetProperty {
                            object: Box::new(expr),
                            property: prop_name,
                        },
                        span: prop_span,
                    };
                } else {
                    self.report_error(ParserError::new(
                        self.peek().span,
                        error::ParserErrorKind::UnexpectedToken(self.peek().clone()),
                        "Expect property name after '.'".into(),
                    ));
                }
            } else {
                break;
            }
        }
        expr
    }

    fn match_token(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.current]
    }

    fn check(&self, kind: &TokenKind) -> bool {
        if self.is_at_end() {
            false
        } else {
            &self.peek().kind == kind
        }
    }

    fn consume(&mut self, kind: &TokenKind, message: &'static str) {
        if self.check(kind) {
            self.advance();
        } else {
            let token = self.peek().clone();
            self.report_error(ParserError::new(
                token.span,
                error::ParserErrorKind::UnexpectedToken(token),
                message.into(),
            ));
        }
    }

    fn advance(&mut self) -> &Token {
        if !self.is_at_end() {
            self.current += 1;
        }
        self.previous()
    }

    fn is_at_end(&self) -> bool {
        self.tokens
            .get(self.current)
            .map(|t| t.kind == TokenKind::Eof)
            .unwrap_or(true)
    }

    fn previous(&self) -> &Token {
        &self.tokens[self.current.saturating_sub(1)]
    }

    fn if_expression(&mut self) -> Expr {
        let keyword_span = self.previous().span;
        self.delete_empty_lines();
        let condition = Box::new(self.expression());
        self.delete_empty_lines();
        let then_branch = Box::new(self.expression());

        let else_branch = if self.match_token(&TokenKind::Else) {
            self.delete_empty_lines();
            Some(Box::new(self.expression()))
        } else {
            None
        };

        Expr {
            kind: ExprKind::If {
                condition,
                then_branch,
                else_branch,
            },
            span: keyword_span,
        }
    }

    fn function_statement(&mut self) -> Stmt {
        let name = self.consume_identifier();
        let name_span = self.previous().span;
        self.consume(&TokenKind::LeftParen, "Expect '(' after function name");

        let params = self.parse_param_list();
        self.delete_empty_lines();
        let body = self.expression();

        Stmt {
            kind: StmtKind::Function {
                name,
                name_span,
                params,
                body,
            },
            span: name_span,
        }
    }

    fn struct_statement(&mut self) -> Stmt {
        let name = self.consume_identifier();
        let name_span = self.previous().span;
        self.consume(&TokenKind::LeftBrace, "Expect '{' after struct name");

        let mut fields = Vec::new();
        let mut previous_current = usize::MAX;
        while !self.check(&TokenKind::RightBrace) && !self.is_at_end() {
            self.delete_empty_lines();
            if self.check(&TokenKind::RightBrace) {
                break;
            }
            let field_name = self.consume_identifier();
            self.delete_empty_lines();
            let default_value = if self.match_token(&TokenKind::Assign) {
                self.delete_empty_lines();
                let expr = Some(self.expression());
                self.delete_empty_lines();
                expr
            } else {
                None
            };
            fields.push((field_name, default_value));

            if self.current == previous_current {
                self.advance();
            }
            previous_current = self.current;
            if !self.match_token(&TokenKind::Comma) {
                break;
            }
            self.delete_empty_lines();
        }

        self.consume(&TokenKind::RightBrace, "Expect '}' after struct fields");

        Stmt {
            kind: StmtKind::Struct {
                name,
                name_span,
                fields,
            },
            span: name_span,
        }
    }

    fn consume_identifier(&mut self) -> String {
        if let TokenKind::Identifier(name) = &self.peek().kind {
            let name = name.clone();
            self.advance();
            name
        } else {
            let token = self.peek().clone();
            self.report_error(ParserError::new(
                token.span,
                error::ParserErrorKind::UnexpectedToken(token),
                "Expect identifier".into(),
            ));
            String::new()
        }
    }
}

fn mark_last_result(statements: &mut [Stmt]) {
    if let Some(last) = statements.last_mut() {
        let kind = std::mem::replace(&mut last.kind, StmtKind::Break);
        last.kind = match kind {
            StmtKind::Expr(expr) => StmtKind::Result(expr),
            other => other,
        };
    }
}

pub fn parse(tokens: Vec<Token>) -> Vec<Stmt> {
    let mut parser = Parser::new(tokens);
    parser.parse()
}

pub fn parse_with_errors(tokens: Vec<Token>) -> (Vec<Stmt>, Vec<ParserError>) {
    let mut parser = Parser::new(tokens);
    let stmts = parser.parse();
    (stmts, parser.get_errors().to_vec())
}
