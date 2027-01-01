use std::{error::Error, fmt};

use crate::lexer::Span;
use crate::runtime::environment::value::Value;

impl Error for InterpreterError {}

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub function: String,
    pub span: Span,
}

#[derive(Debug)]
pub enum InterpreterError {
    UndefinedVariable(String),
    RedefinedVariable(String),
    InvalidOperation(String),
    TypeMismatch(String),
    UnsupportedExpression(String),
    Return(Value),
    Break,
    Continue,
    WithSpan {
        error: Box<InterpreterError>,
        span: Span,
    },
    WithCallStack {
        error: Box<InterpreterError>,
        frames: Vec<CallFrame>,
    },
}

impl fmt::Display for InterpreterError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            InterpreterError::UndefinedVariable(name) => write!(f, "Undefined variable: {name}"),
            InterpreterError::RedefinedVariable(name) => write!(f, "Redefined variable: {name}"),
            InterpreterError::InvalidOperation(op) => write!(f, "Invalid operation: {op}"),
            InterpreterError::TypeMismatch(message) => write!(f, "Type mismatch: {message}"),
            InterpreterError::UnsupportedExpression(expression) => {
                write!(f, "Unsupported expression: {expression}")
            }
            InterpreterError::Return(value) => write!(f, "Function return value: {value}"),
            InterpreterError::Break => write!(f, "Break statement"),
            InterpreterError::Continue => write!(f, "Continue statement"),
            InterpreterError::WithSpan { error, span } => {
                write!(f, "Error at {}: {}", span, error)
            }
            InterpreterError::WithCallStack { error, frames } => {
                write!(f, "{error}")?;
                for frame in frames {
                    write!(f, "\n  in {} at {}", frame.function, frame.span)?;
                }
                Ok(())
            }
        }
    }
}

impl InterpreterError {
    pub fn with_span(self, span: Span) -> Self {
        InterpreterError::WithSpan {
            error: Box::new(self),
            span,
        }
    }

    /// Attach a call frame, keeping the outermost call first.
    pub fn with_call_frame(self, frame: CallFrame) -> Self {
        match self {
            InterpreterError::WithCallStack { error, mut frames } => {
                frames.insert(0, frame);
                InterpreterError::WithCallStack { error, frames }
            }
            InterpreterError::WithSpan { error, span } => match *error {
                InterpreterError::WithCallStack {
                    error: inner,
                    mut frames,
                } => {
                    frames.insert(0, frame);
                    InterpreterError::WithSpan {
                        error: Box::new(InterpreterError::WithCallStack {
                            error: inner,
                            frames,
                        }),
                        span,
                    }
                }
                other => InterpreterError::WithCallStack {
                    error: Box::new(InterpreterError::WithSpan {
                        error: Box::new(other),
                        span,
                    }),
                    frames: vec![frame],
                },
            },
            other => InterpreterError::WithCallStack {
                error: Box::new(other),
                frames: vec![frame],
            },
        }
    }

    pub fn root_cause(&self) -> &InterpreterError {
        match self {
            InterpreterError::WithSpan { error, .. }
            | InterpreterError::WithCallStack { error, .. } => error.root_cause(),
            other => other,
        }
    }

    /// Best source location for the error: the innermost expression span when
    /// available, otherwise the call-site span of the outermost frame.
    pub fn source_span(&self) -> Option<Span> {
        match self {
            InterpreterError::WithSpan { span, .. } => Some(*span),
            InterpreterError::WithCallStack { error, frames } => error
                .source_span()
                .or_else(|| frames.first().map(|frame| frame.span)),
            _ => None,
        }
    }

    pub fn call_stack(&self) -> &[CallFrame] {
        match self {
            InterpreterError::WithCallStack { frames, .. } => frames,
            InterpreterError::WithSpan { error, .. } => error.call_stack(),
            _ => &[],
        }
    }
}
