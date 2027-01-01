use crate::lexer::{Span, TokenKind};
use crate::number::Number;

#[derive(Debug, PartialEq, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, PartialEq, Clone)]
pub enum ExprKind {
    Number(Number),
    Boolean(bool),
    String(String),
    Nil,
    Variable(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Parenthesized(Box<Expr>),
    If {
        condition: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Option<Box<Expr>>,
    },
    Block(Vec<Stmt>),
    BinaryOp {
        left: Box<Expr>,
        op: TokenKind,
        right: Box<Expr>,
    },
    UnaryOp {
        op: TokenKind,
        expr: Box<Expr>,
    },
    /// Call to a named identifier (kept for compatibility and better tooling).
    FunctionCall {
        name: String,
        args: Vec<Expr>,
    },
    /// Call to an arbitrary expression, e.g. `f(1)` after `f` holds a
    /// function value, or `(get_fn())(1)`.
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    /// Anonymous function: `fn(a, b) { ... }`.
    Lambda {
        params: Vec<String>,
        body: Box<Expr>,
    },
    While {
        condition: Box<Expr>,
        body: Box<Expr>,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    GetProperty {
        object: Box<Expr>,
        property: String,
    },
}

impl Expr {
    /// Span of the first source token of this expression. Used for statement
    /// positions and diagnostics even when a construct's own span tracks its
    /// closing delimiter (Call/Block).
    pub fn start_span(&self) -> Span {
        match &self.kind {
            ExprKind::BinaryOp { left, .. } => left.start_span(),
            ExprKind::Index { object, .. } => object.start_span(),
            ExprKind::GetProperty { object, .. } => object.start_span(),
            ExprKind::Call { callee, .. } => callee.start_span(),
            ExprKind::Parenthesized(inner) => inner.start_span(),
            _ => self.span,
        }
    }

    pub fn span(&self) -> Span {
        self.span
    }

    /// All direct child expressions, including those nested inside statements
    /// of a block.
    pub fn children(&self) -> Vec<&Expr> {
        let mut children = Vec::new();
        match &self.kind {
            ExprKind::Number(_)
            | ExprKind::Boolean(_)
            | ExprKind::String(_)
            | ExprKind::Nil
            | ExprKind::Variable(_) => {}
            ExprKind::Array(items) => children.extend(items),
            ExprKind::Object(fields) => children.extend(fields.iter().map(|(_, v)| v)),
            ExprKind::Parenthesized(expr) => children.push(expr),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                children.push(condition);
                children.push(then_branch);
                if let Some(else_b) = else_branch {
                    children.push(else_b);
                }
            }
            ExprKind::Block(stmts) => {
                for stmt in stmts {
                    match &stmt.kind {
                        StmtKind::Expr(expr)
                        | StmtKind::Result(expr)
                        | StmtKind::Return(Some(expr)) => children.push(expr),
                        StmtKind::Let { value, .. } => children.push(value),
                        StmtKind::Function { body, .. } => children.push(body),
                        StmtKind::Struct { fields, .. } => {
                            children.extend(fields.iter().filter_map(|(_, v)| v.as_ref()));
                        }
                        StmtKind::Import { .. }
                        | StmtKind::Break
                        | StmtKind::Continue
                        | StmtKind::Return(None) => {}
                    }
                }
            }
            ExprKind::BinaryOp { left, right, .. } => {
                children.push(left);
                children.push(right);
            }
            ExprKind::UnaryOp { expr, .. } => {
                children.push(expr);
            }
            ExprKind::FunctionCall { args, .. } | ExprKind::Call { args, .. } => {
                children.extend(args);
                if let ExprKind::Call { callee, .. } = &self.kind {
                    children.insert(0, callee);
                }
            }
            ExprKind::Lambda { body, .. } => {
                children.push(body);
            }
            ExprKind::While { condition, body } => {
                children.push(condition);
                children.push(body);
            }
            ExprKind::Index { object, index } => {
                children.push(object);
                children.push(index);
            }
            ExprKind::GetProperty { object, .. } => {
                children.push(object);
            }
        }
        children
    }
}

#[derive(Debug, PartialEq, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, PartialEq, Clone)]
pub enum StmtKind {
    Import {
        path: String,
        path_span: Span,
        alias: String,
        alias_span: Span,
    },
    Expr(Expr),
    Let {
        name: String,
        name_span: Span,
        value: Expr,
    },
    Function {
        name: String,
        name_span: Span,
        params: Vec<String>,
        body: Expr,
    },
    Struct {
        name: String,
        name_span: Span,
        fields: Vec<(String, Option<Expr>)>,
    },
    Break,
    Continue,
    /// Final expression statement of a block or program; its value is the
    /// block's value. Determined by position, independent of semicolons.
    Result(Expr),
    Return(Option<Expr>),
}

impl Stmt {
    pub fn span(&self) -> Span {
        self.span
    }
}
