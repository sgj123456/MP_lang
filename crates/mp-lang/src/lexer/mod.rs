mod error;
mod token;

pub use error::LexerError;
pub use error::LexerErrorKind;
pub use token::Span;
pub use token::Token;
pub use token::TokenKind;

use crate::number::Number;

struct Cursor {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    column: usize,
    start_line: usize,
    start_column: usize,
    errors: Vec<LexerError>,
}

impl Cursor {
    fn new(input: &str) -> Self {
        Cursor {
            chars: input.chars().collect(),
            pos: 0,
            line: 1,
            column: 1,
            start_line: 1,
            start_column: 1,
            errors: Vec::new(),
        }
    }

    fn next(&mut self) -> Option<char> {
        let c = *self.chars.get(self.pos)?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += c.len_utf16();
        }
        Some(c)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_n(&self, n: usize) -> Option<char> {
        self.chars.get(self.pos + n).copied()
    }

    fn bump(&mut self) -> Option<char> {
        self.next()
    }

    fn start_token(&mut self) {
        self.start_line = self.line;
        self.start_column = self.column;
    }

    fn span(&self) -> Span {
        Span {
            line: self.start_line,
            column: self.start_column,
        }
    }

    fn error(&mut self, kind: LexerErrorKind, message: String) {
        self.errors
            .push(LexerError::new(self.span(), kind, message));
    }

    fn skip_whitespace(&mut self) -> Option<Token> {
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\r' => {
                    self.bump();
                }
                '\n' => {
                    self.start_token();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::Newline,
                        span: self.span(),
                    });
                }
                _ => break,
            }
        }
        None
    }

    fn skip_line_comment(&mut self) -> Option<Token> {
        if self.peek() == Some('/') && self.peek_n(1) == Some('/') {
            self.start_token();
            self.bump();
            self.bump();
            let mut comment = String::new();
            while let Some(c) = self.peek() {
                if c == '\n' {
                    break;
                }
                comment.push(self.bump()?);
            }
            return Some(Token {
                kind: TokenKind::Comment(comment),
                span: self.span(),
            });
        }
        None
    }

    fn skip_block_comment(&mut self) -> Option<Token> {
        if self.peek() == Some('/') && self.peek_n(1) == Some('*') {
            self.start_token();
            self.bump();
            self.bump();
            let mut comment = String::new();
            let mut depth = 1;
            while let Some(c) = self.bump() {
                if c == '/' && self.peek() == Some('*') {
                    self.bump();
                    depth += 1;
                    comment.push(c);
                    comment.push('*');
                } else if c == '*' && self.peek() == Some('/') {
                    self.bump();
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    comment.push(c);
                    comment.push('/');
                } else {
                    comment.push(c);
                }
            }
            if depth != 0 {
                self.error(
                    LexerErrorKind::UnclosedComment,
                    "Unclosed block comment".to_string(),
                );
            }
            return Some(Token {
                kind: TokenKind::Comment(comment),
                span: self.span(),
            });
        }
        None
    }

    fn read_number(&mut self) -> Option<Token> {
        if !self.peek()?.is_ascii_digit() {
            return None;
        }

        self.start_token();
        let mut num_str = String::new();
        let mut has_dot = false;
        let mut invalid = false;

        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                num_str.push(self.bump()?);
            } else if c == '.' {
                if has_dot {
                    // e.g. `12.34.56`: consume the malformed literal so the
                    // lexer reports a single, clear invalid-number error.
                    if self.peek_n(1).is_some_and(|n| n.is_ascii_digit()) {
                        invalid = true;
                        loop {
                            match self.peek() {
                                Some(ch) if ch.is_ascii_digit() || ch == '.' => {
                                    num_str.push(self.bump()?);
                                }
                                _ => break,
                            }
                        }
                    }
                    break;
                } else if self.peek_n(1).is_some_and(|n| n.is_ascii_digit()) {
                    has_dot = true;
                    num_str.push(self.bump()?);
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        if invalid {
            self.error(
                LexerErrorKind::InvalidNumber(num_str.clone()),
                format!("Invalid number literal: '{num_str}'"),
            );
            return Some(Token {
                kind: TokenKind::Number(Number::Float(0.0)),
                span: self.span(),
            });
        }

        match num_str.parse::<Number>() {
            Ok(n) => Some(Token {
                kind: TokenKind::Number(n),
                span: self.span(),
            }),
            Err(()) => {
                self.error(
                    LexerErrorKind::InvalidNumber(num_str.clone()),
                    format!("Invalid number literal: '{num_str}'"),
                );
                Some(Token {
                    kind: TokenKind::Number(Number::Float(0.0)),
                    span: self.span(),
                })
            }
        }
    }

    fn read_string(&mut self) -> Option<Token> {
        if self.peek() != Some('"') {
            return None;
        }

        self.start_token();
        self.bump();
        let mut s = String::new();

        while let Some(c) = self.peek() {
            if c == '"' {
                self.bump();
                return Some(Token {
                    kind: TokenKind::String(s),
                    span: self.span(),
                });
            } else if c == '\\' {
                self.bump();
                match self.peek() {
                    Some('n') => {
                        s.push('\n');
                        self.bump();
                    }
                    Some('t') => {
                        s.push('\t');
                        self.bump();
                    }
                    Some('r') => {
                        s.push('\r');
                        self.bump();
                    }
                    Some('\\') => {
                        s.push('\\');
                        self.bump();
                    }
                    Some('"') => {
                        s.push('"');
                        self.bump();
                    }
                    Some(other) => {
                        self.error(
                            LexerErrorKind::InvalidEscape(other),
                            format!("Invalid escape sequence: '\\{other}'"),
                        );
                        s.push('\\');
                        s.push(other);
                        self.bump();
                    }
                    None => {
                        self.error(
                            LexerErrorKind::UnclosedString,
                            "Unclosed string".to_string(),
                        );
                        return Some(Token {
                            kind: TokenKind::String(s),
                            span: self.span(),
                        });
                    }
                }
            } else if c == '\n' {
                self.error(
                    LexerErrorKind::UnclosedString,
                    "Unclosed string".to_string(),
                );
                return Some(Token {
                    kind: TokenKind::String(s),
                    span: self.span(),
                });
            } else {
                s.push(self.bump()?);
            }
        }

        self.error(
            LexerErrorKind::UnclosedString,
            "Unclosed string".to_string(),
        );
        Some(Token {
            kind: TokenKind::String(s),
            span: self.span(),
        })
    }

    fn read_identifier(&mut self) -> Option<Token> {
        if !self.peek()?.is_alphabetic() && self.peek() != Some('_') {
            return None;
        }

        self.start_token();
        let mut ident = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || c == '_' {
                ident.push(self.bump()?);
            } else {
                break;
            }
        }

        let kind = match ident.as_str() {
            "true" => TokenKind::Boolean(true),
            "false" => TokenKind::Boolean(false),
            "nil" => TokenKind::Nil,
            "let" => TokenKind::Let,
            "fn" => TokenKind::Fn,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "while" => TokenKind::While,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "return" => TokenKind::Return,
            "struct" => TokenKind::Struct,
            "import" => TokenKind::Import,
            "as" => TokenKind::As,
            _ => TokenKind::Identifier(ident),
        };

        Some(Token {
            kind,
            span: self.span(),
        })
    }

    fn read_punct(&mut self) -> Option<Token> {
        let c = self.peek()?;
        self.start_token();
        let kind = match c {
            ',' => TokenKind::Comma,
            ';' => TokenKind::Semicolon,
            '.' => TokenKind::Dot,
            '(' => TokenKind::LeftParen,
            ')' => TokenKind::RightParen,
            '[' => TokenKind::LeftBracket,
            ']' => TokenKind::RightBracket,
            '{' => TokenKind::LeftBrace,
            '}' => TokenKind::RightBrace,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Multiply,
            '/' => TokenKind::Divide,
            '%' => TokenKind::Modulo,
            '&' => {
                if self.peek_n(1) == Some('&') {
                    self.bump();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::LogicalAnd,
                        span: self.span(),
                    });
                }
                return None;
            }
            '|' => {
                if self.peek_n(1) == Some('|') {
                    self.bump();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::LogicalOr,
                        span: self.span(),
                    });
                }
                return None;
            }
            '=' => {
                if self.peek_n(1) == Some('=') {
                    self.bump();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::Equal,
                        span: self.span(),
                    });
                }
                TokenKind::Assign
            }
            '!' => {
                if self.peek_n(1) == Some('=') {
                    self.bump();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::NotEqual,
                        span: self.span(),
                    });
                }
                TokenKind::Not
            }
            '>' => {
                if self.peek_n(1) == Some('=') {
                    self.bump();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::GreaterThanOrEqual,
                        span: self.span(),
                    });
                }
                TokenKind::GreaterThan
            }
            '<' => {
                if self.peek_n(1) == Some('=') {
                    self.bump();
                    self.bump();
                    return Some(Token {
                        kind: TokenKind::LessThanOrEqual,
                        span: self.span(),
                    });
                }
                TokenKind::LessThan
            }
            ':' => TokenKind::Colon,
            _ => return None,
        };
        self.bump();
        Some(Token {
            kind,
            span: self.span(),
        })
    }
}

pub fn tokenize(input: &str) -> Vec<Token> {
    let (tokens, _) = tokenize_with_errors(input);
    tokens
}

pub fn tokenize_with_errors(input: &str) -> (Vec<Token>, Vec<LexerError>) {
    let mut cursor = Cursor::new(input);
    let mut tokens = Vec::new();

    while cursor.peek().is_some() {
        cursor.start_token();

        if let Some(newline_token) = cursor.skip_whitespace() {
            tokens.push(newline_token);
            continue;
        }

        if cursor.peek().is_none() {
            break;
        }

        if let Some(comment) = cursor.skip_line_comment() {
            tokens.push(comment);
            continue;
        }

        if let Some(token) = cursor.skip_block_comment() {
            tokens.push(token);
            continue;
        }

        if let Some(token) = cursor.read_number() {
            tokens.push(token);
            continue;
        }

        if let Some(token) = cursor.read_string() {
            tokens.push(token);
            continue;
        }

        if let Some(token) = cursor.read_identifier() {
            tokens.push(token);
            continue;
        }

        if let Some(token) = cursor.read_punct() {
            tokens.push(token);
            continue;
        }

        let c = cursor.peek().unwrap();
        cursor.error(
            LexerErrorKind::UnexpectedCharacter(c),
            format!("Unexpected character: '{c}'"),
        );
        cursor.bump();
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: cursor.span(),
    });

    (tokens, cursor.errors)
}
