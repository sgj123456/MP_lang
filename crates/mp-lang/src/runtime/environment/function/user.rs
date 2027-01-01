use std::cell::RefCell;
use std::rc::Rc;

use crate::{
    parser::Expr,
    runtime::{
        environment::{Environment, function::Fun, value::Value},
        error::InterpreterError,
        eval::{EvalContext, eval_expr_ctx},
    },
};

#[derive(Debug, Clone)]
pub struct UserFunction {
    pub name: Option<Box<str>>,
    pub params: Vec<String>,
    pub body: Box<Expr>,
    /// Lexical environment captured when the function was defined. This makes
    /// MP use lexical (not dynamic) scoping.
    pub closure: Rc<RefCell<Environment>>,
}

impl Fun for UserFunction {
    fn call(
        &self,
        args: Vec<Value>,
        _caller: &Rc<RefCell<Environment>>,
        ctx: &mut EvalContext,
    ) -> Result<Value, InterpreterError> {
        if args.len() != self.params.len() {
            return Err(InterpreterError::InvalidOperation(format!(
                "Function expects {} argument(s), got {}",
                self.params.len(),
                args.len()
            )));
        }
        if ctx.call_depth >= EvalContext::MAX_CALL_DEPTH {
            return Err(InterpreterError::InvalidOperation(
                "Maximum call depth exceeded".to_string(),
            ));
        }

        let env = bind_params(self, args)?;

        ctx.call_depth += 1;
        ctx.function_depth += 1;
        // Control flow cannot cross a function boundary: a loop in the caller
        // must not catch `break`/`continue` from inside this function body.
        let saved_loop_depth = ctx.loop_depth;
        ctx.loop_depth = 0;
        let result = run_body(&self.body, &env, ctx);
        ctx.loop_depth = saved_loop_depth;
        ctx.function_depth -= 1;
        ctx.call_depth -= 1;
        result
    }
}

fn bind_params(
    function: &UserFunction,
    args: Vec<Value>,
) -> Result<Rc<RefCell<Environment>>, InterpreterError> {
    let env = Rc::new(RefCell::new(Environment::new_child(
        function.closure.clone(),
    )));
    for (param, arg) in function.params.iter().zip(args) {
        env.borrow_mut().define(param.clone(), arg)?;
    }
    Ok(env)
}

#[inline(never)]
fn run_body(
    body: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    match eval_expr_ctx(body, env, ctx) {
        Err(InterpreterError::Return(value)) => Ok(value),
        other => other,
    }
}

impl UserFunction {
    pub fn new(params: Vec<String>, body: Expr, closure: Rc<RefCell<Environment>>) -> Self {
        Self {
            name: None,
            params,
            body: Box::new(body),
            closure,
        }
    }
}
