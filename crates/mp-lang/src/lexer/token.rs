use std::fmt;

use crate::number::Number;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

#[derive(Debug, PartialEq, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    /// Approximate source width in characters, used by LSP features when the
    /// exact source slice is not available.
    pub fn width(&self) -> usize {
        self.kind.width()
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.kind, self.span)
    }
}

#[derive(Debug, PartialEq, Clone)]
pub enum TokenKind {
    Number(Number),
    Boolean(bool),
    String(String),
    Comment(String),
    Comma,
    Dot,
    Plus,
    Minus,
    Multiply,
    Divide,
    Modulo,
    Assign,
    Equal,
    NotEqual,
    LogicalAnd,
    LogicalOr,
    Not,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,
    LeftBrace,
    RightBrace,
    Semicolon,
    Colon,
    Newline,
    Identifier(String),
    Let,
    Fn,
    If,
    Else,
    While,
    Break,
    Continue,
    Return,
    Struct,
    Import,
    As,
    Nil,
    Eof,
}

impl TokenKind {
    /// Approximate width in characters of the token's textual form.
    pub fn width(&self) -> usize {
        match self {
            TokenKind::Number(n) => n.to_string().encode_utf16().count(),
            TokenKind::Boolean(b) => {
                if *b {
                    4
                } else {
                    5
                }
            }
            TokenKind::String(s) => s.encode_utf16().count() + 2,
            TokenKind::Comment(s) => s.encode_utf16().count() + 4,
            TokenKind::Identifier(s) => s.encode_utf16().count(),
            TokenKind::Newline => 0,
            _ => self.to_string().encode_utf16().count(),
        }
    }
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Number(n) => write!(f, "{n}"),
            TokenKind::Boolean(b) => write!(f, "{b}"),
            TokenKind::String(s) => write!(f, "\"{s}\""),
            TokenKind::Comment(s) => write!(f, "/*{s}*/"),
            TokenKind::Comma => write!(f, ","),
            TokenKind::Dot => write!(f, "."),
            TokenKind::Plus => write!(f, "+"),
            TokenKind::Minus => write!(f, "-"),
            TokenKind::Multiply => write!(f, "*"),
            TokenKind::Divide => write!(f, "/"),
            TokenKind::Modulo => write!(f, "%"),
            TokenKind::Assign => write!(f, "="),
            TokenKind::Equal => write!(f, "=="),
            TokenKind::NotEqual => write!(f, "!="),
            TokenKind::LogicalAnd => write!(f, "&&"),
            TokenKind::LogicalOr => write!(f, "||"),
            TokenKind::Not => write!(f, "!"),
            TokenKind::GreaterThan => write!(f, ">"),
            TokenKind::GreaterThanOrEqual => write!(f, ">="),
            TokenKind::LessThan => write!(f, "<"),
            TokenKind::LessThanOrEqual => write!(f, "<="),
            TokenKind::LeftParen => write!(f, "("),
            TokenKind::RightParen => write!(f, ")"),
            TokenKind::LeftBracket => write!(f, "["),
            TokenKind::RightBracket => write!(f, "]"),
            TokenKind::LeftBrace => write!(f, "{{"),
            TokenKind::RightBrace => write!(f, "}}"),
            TokenKind::Semicolon => write!(f, ";"),
            TokenKind::Colon => write!(f, ":"),
            TokenKind::Newline => write!(f, "Newline"),
            TokenKind::Identifier(s) => write!(f, "{s}"),
            TokenKind::Let => write!(f, "let"),
            TokenKind::Fn => write!(f, "fn"),
            TokenKind::If => write!(f, "if"),
            TokenKind::Else => write!(f, "else"),
            TokenKind::While => write!(f, "while"),
            TokenKind::Break => write!(f, "break"),
            TokenKind::Continue => write!(f, "continue"),
            TokenKind::Return => write!(f, "return"),
            TokenKind::Struct => write!(f, "struct"),
            TokenKind::Import => write!(f, "import"),
            TokenKind::As => write!(f, "as"),
            TokenKind::Nil => write!(f, "nil"),
            TokenKind::Eof => write!(f, "End of file"),
        }
    }
}
