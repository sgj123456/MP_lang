mod builtin;
mod user;

pub use builtin::BuiltinFunction;
pub use user::UserFunction;

use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::{
    environment::{Environment, value::Value},
    error::InterpreterError,
    eval::EvalContext,
};

/// Anything callable from MP code.
pub trait Fun {
    fn call(
        &self,
        args: Vec<Value>,
        env: &Rc<RefCell<Environment>>,
        ctx: &mut EvalContext,
    ) -> Result<Value, InterpreterError>;
}

#[derive(Debug, Clone)]
pub enum Function {
    Builtin(BuiltinFunction),
    User(UserFunction),
}

impl PartialEq for Function {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Function::Builtin(a), Function::Builtin(b)) => a == b,
            (Function::User(a), Function::User(b)) => {
                a.params == b.params
                    && a.body == b.body
                    && Rc::ptr_eq(&a.closure, &b.closure)
            }
            _ => false,
        }
    }
}

impl Fun for Function {
    fn call(
        &self,
        args: Vec<Value>,
        env: &Rc<RefCell<Environment>>,
        ctx: &mut EvalContext,
    ) -> Result<Value, InterpreterError> {
        match self {
            Function::Builtin(f) => f.call(args, env, ctx),
            Function::User(f) => f.call(args, env, ctx),
        }
    }
}
