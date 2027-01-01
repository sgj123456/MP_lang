mod builtin;
mod user;

pub use builtin::BuiltinFunction;
pub use user::UserFunction;

use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::{
    environment::{
        Environment,
        value::{StructDef, Value},
    },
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
    /// Struct constructor exposed as a first-class callable value.
    Struct(StructDef),
}

impl PartialEq for Function {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Function::Builtin(a), Function::Builtin(b)) => a == b,
            (Function::User(a), Function::User(b)) => {
                a.name == b.name
                    && a.params == b.params
                    && a.body == b.body
                    && Rc::ptr_eq(&a.closure, &b.closure)
            }
            (Function::Struct(a), Function::Struct(b)) => {
                a.name == b.name && a.fields == b.fields && Rc::ptr_eq(&a.closure, &b.closure)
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
            Function::Struct(def) => crate::runtime::eval::construct_struct(def, args, ctx),
        }
    }
}
