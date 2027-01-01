use std::cell::RefCell;
use std::rc::Rc;

use crate::{
    lexer::{Span, TokenKind},
    parser::{Expr, ExprKind, Stmt, StmtKind},
    runtime::{
        environment::{
            Environment,
            function::{Fun, Function, UserFunction},
            value::{Number, ObjectData, StructDef, Value},
        },
        error::{CallFrame, InterpreterError},
    },
};

/// Shared interpreter state used for recursion limits and control-flow checks.
#[derive(Default)]
pub struct EvalContext {
    pub call_depth: usize,
    pub loop_depth: usize,
    pub function_depth: usize,
    pub struct_depth: usize,
    pub script_args: Vec<String>,
}

impl EvalContext {
    pub const MAX_CALL_DEPTH: usize = 128;
    pub const MAX_STRUCT_DEPTH: usize = 128;
}

pub fn eval(ast: Vec<Stmt>) -> Result<Value, InterpreterError> {
    let env = Rc::new(RefCell::new(Environment::new_root()));
    eval_with_env(ast, &env)
}

pub fn eval_with_args(ast: Vec<Stmt>, script_args: Vec<String>) -> Result<Value, InterpreterError> {
    let env = Rc::new(RefCell::new(Environment::new_root()));
    let mut ctx = EvalContext {
        script_args,
        ..Default::default()
    };
    eval_program(&ast, &env, &mut ctx)
}

pub fn eval_with_env(
    ast: Vec<Stmt>,
    env: &Rc<RefCell<Environment>>,
) -> Result<Value, InterpreterError> {
    let mut ctx = EvalContext::default();
    eval_program(&ast, env, &mut ctx)
}

fn eval_program(
    ast: &[Stmt],
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    // Top-level functions and structs are hoisted so they can be called before
    // their textual definition, matching the static analyzer's behaviour.
    for stmt in ast {
        match &stmt.kind {
            StmtKind::Function {
                name, params, body, ..
            } => {
                let closure = env.clone();
                env.borrow_mut().define_function(
                    name.clone(),
                    params.clone(),
                    body.clone(),
                    closure,
                )?;
            }
            StmtKind::Struct { name, fields, .. } => {
                let closure = env.clone();
                env.borrow_mut()
                    .define_struct(name.clone(), fields.clone(), closure)?;
            }
            _ => {}
        }
    }

    let mut result = Value::Nil;
    for stmt in ast {
        if matches!(
            stmt.kind,
            StmtKind::Function { .. } | StmtKind::Struct { .. }
        ) {
            // Already registered during hoisting.
            result = Value::Nil;
            continue;
        }
        result = eval_stmt_ctx(stmt, env, ctx)?;
    }
    Ok(result)
}

pub fn eval_stmt(stmt: &Stmt, env: &Rc<RefCell<Environment>>) -> Result<Value, InterpreterError> {
    let mut ctx = EvalContext::default();
    eval_stmt_ctx(stmt, env, &mut ctx)
}

pub fn eval_expr(expr: &Expr, env: &Rc<RefCell<Environment>>) -> Result<Value, InterpreterError> {
    let mut ctx = EvalContext::default();
    eval_expr_ctx(expr, env, &mut ctx)
}

fn is_control_flow(error: &InterpreterError) -> bool {
    matches!(
        error,
        InterpreterError::Return(_) | InterpreterError::Break | InterpreterError::Continue
    )
}

pub(crate) fn eval_stmt_ctx(
    stmt: &Stmt,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    match eval_stmt_inner(stmt, env, ctx) {
        Err(error) if !is_control_flow(&error) && error.source_span().is_none() => {
            Err(error.with_span(stmt.span))
        }
        other => other,
    }
}

fn eval_stmt_inner(
    stmt: &Stmt,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    match &stmt.kind {
        StmtKind::Expr(expr) => {
            eval_expr_ctx(expr, env, ctx)?;
            Ok(Value::Nil)
        }
        StmtKind::Let { name, value, .. } => {
            let value = eval_expr_ctx(value, env, ctx)?;
            env.borrow_mut().define(name.clone(), value)?;
            Ok(Value::Nil)
        }
        StmtKind::Function {
            name, params, body, ..
        } => {
            let closure = env.clone();
            env.borrow_mut().define_function(
                name.clone(),
                params.clone(),
                body.clone(),
                closure,
            )?;
            Ok(Value::Nil)
        }
        StmtKind::Struct { name, fields, .. } => {
            let closure = env.clone();
            env.borrow_mut()
                .define_struct(name.clone(), fields.clone(), closure)?;
            Ok(Value::Nil)
        }
        StmtKind::Break => {
            if ctx.loop_depth == 0 {
                Err(InterpreterError::InvalidOperation(
                    "'break' used outside of a loop".to_string(),
                ))
            } else {
                Err(InterpreterError::Break)
            }
        }
        StmtKind::Continue => {
            if ctx.loop_depth == 0 {
                Err(InterpreterError::InvalidOperation(
                    "'continue' used outside of a loop".to_string(),
                ))
            } else {
                Err(InterpreterError::Continue)
            }
        }
        StmtKind::Result(expr) => eval_expr_ctx(expr, env, ctx),
        StmtKind::Return(value) => {
            if ctx.function_depth == 0 {
                return Err(InterpreterError::InvalidOperation(
                    "'return' used outside of a function".to_string(),
                ));
            }
            let value = match value {
                Some(expr) => eval_expr_ctx(expr, env, ctx)?,
                None => Value::Nil,
            };
            Err(InterpreterError::Return(value))
        }
    }
}

fn expression_error_span(expr: &Expr) -> Span {
    match &expr.kind {
        ExprKind::Parenthesized(inner) => expression_error_span(inner),
        ExprKind::Index { object, .. } => object.start_span(),
        ExprKind::Call { callee, .. } => callee.start_span(),
        _ => expr.span,
    }
}

pub(crate) fn eval_expr_ctx(
    expr: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let result = match &expr.kind {
        ExprKind::Number(n) => Ok(Value::Number(n.clone())),
        ExprKind::Boolean(b) => Ok(Value::Boolean(*b)),
        ExprKind::String(s) => Ok(Value::String(s.clone())),
        ExprKind::Nil => Ok(Value::Nil),
        ExprKind::Parenthesized(inner) => eval_expr_ctx(inner, env, ctx),
        ExprKind::Variable(name) => match env.borrow().get_value(name.as_str()) {
            Some(value) => Ok(value),
            None => Err(InterpreterError::UndefinedVariable(name.clone())),
        },
        ExprKind::Lambda { params, body } => Ok(Value::Function(Function::User(UserFunction {
            name: None,
            params: params.clone(),
            body: body.clone(),
            closure: env.clone(),
        }))),
        ExprKind::BinaryOp { left, op, right } => eval_binary_op(left, op, right, env, ctx),
        ExprKind::UnaryOp { op, expr } => eval_unary_op(op, expr, env, ctx),
        ExprKind::FunctionCall { name, args } => eval_named_call(name, args, expr.span, env, ctx),
        ExprKind::Call { callee, args } => {
            eval_dynamic_call(callee, args, callee.start_span(), env, ctx)
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => eval_if(condition, then_branch, else_branch.as_deref(), env, ctx),
        ExprKind::Block(statements) => eval_block_expr(statements, env, ctx),
        ExprKind::While { condition, body } => eval_while(condition, body, env, ctx),
        ExprKind::Array(values) => eval_array(values, env, ctx),
        ExprKind::Object(properties) => eval_object(properties, env, ctx),
        ExprKind::Index { object, index } => eval_index(object, index, env, ctx),
        ExprKind::GetProperty { object, property } => eval_get_property(object, property, env, ctx),
    };
    match result {
        Err(error) if !is_control_flow(&error) && error.source_span().is_none() => {
            Err(error.with_span(expression_error_span(expr)))
        }
        other => other,
    }
}

#[inline(never)]
fn eval_block_expr(
    statements: &[Stmt],
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let block_env = Rc::new(RefCell::new(Environment::new_child(env.clone())));
    let mut result = Value::Nil;
    for stmt in statements {
        result = eval_stmt_ctx(stmt, &block_env, ctx)?;
    }
    Ok(result)
}

#[inline(never)]
fn eval_if(
    condition: &Expr,
    then_branch: &Expr,
    else_branch: Option<&Expr>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let condition_value = eval_expr_ctx(condition, env, ctx)?;
    if condition_value.is_truthy() {
        eval_expr_ctx(then_branch, env, ctx)
    } else if let Some(else_branch) = else_branch {
        eval_expr_ctx(else_branch, env, ctx)
    } else {
        Ok(Value::Nil)
    }
}

#[inline(never)]
fn eval_while(
    condition: &Expr,
    body: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    ctx.loop_depth += 1;
    let result = loop {
        match eval_expr_ctx(condition, env, ctx) {
            Ok(value) if value.is_truthy() => {}
            Ok(_) => break Ok(Value::Nil),
            Err(err) => break Err(err),
        }
        match eval_expr_ctx(body, env, ctx) {
            Ok(_) => {}
            Err(InterpreterError::Break) => break Ok(Value::Nil),
            Err(InterpreterError::Continue) => continue,
            Err(err) => break Err(err),
        }
    };
    ctx.loop_depth -= 1;
    result
}

#[inline(never)]
fn eval_array(
    values: &[Expr],
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let mut evaluated = Vec::with_capacity(values.len());
    for value in values {
        evaluated.push(eval_expr_ctx(value, env, ctx)?);
    }
    Ok(Value::Array(Rc::new(RefCell::new(evaluated))))
}

#[inline(never)]
fn eval_object(
    properties: &[(String, Expr)],
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let mut object = ObjectData::new();
    for (key, value) in properties {
        let value = eval_expr_ctx(value, env, ctx)?;
        object.insert(key.clone(), value);
    }
    Ok(Value::Object(Rc::new(RefCell::new(object))))
}

#[inline(never)]
fn eval_unary_op(
    op: &TokenKind,
    expr: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let value = eval_expr_ctx(expr, env, ctx)?;
    match (op, value) {
        (TokenKind::Minus, Value::Number(Number::Int(i))) => i
            .checked_neg()
            .map(|v| Value::Number(Number::Int(v)))
            .ok_or_else(|| InterpreterError::InvalidOperation("Numeric overflow".into())),
        (TokenKind::Minus, Value::Number(Number::Float(f))) => Ok(Value::Number(Number::Float(-f))),
        (TokenKind::Not, value) => Ok(Value::Boolean(!value.is_truthy())),
        _ => Err(InterpreterError::InvalidOperation(format!("{op}"))),
    }
}

#[inline(never)]
fn eval_binary_op(
    left: &Expr,
    op: &TokenKind,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    if matches!(op, TokenKind::Assign) {
        return eval_assignment(left, right, env, ctx);
    }
    if matches!(op, TokenKind::LogicalAnd) {
        let left_value = eval_expr_ctx(left, env, ctx)?;
        if !left_value.is_truthy() {
            return Ok(Value::Boolean(false));
        }
        let right_value = eval_expr_ctx(right, env, ctx)?;
        return Ok(Value::Boolean(right_value.is_truthy()));
    }
    if matches!(op, TokenKind::LogicalOr) {
        let left_value = eval_expr_ctx(left, env, ctx)?;
        if left_value.is_truthy() {
            return Ok(Value::Boolean(true));
        }
        let right_value = eval_expr_ctx(right, env, ctx)?;
        return Ok(Value::Boolean(right_value.is_truthy()));
    }

    let left_value = eval_expr_ctx(left, env, ctx)?;
    let right_value = eval_expr_ctx(right, env, ctx)?;

    if matches!(op, TokenKind::Equal) {
        return Ok(Value::Boolean(left_value == right_value));
    }
    if matches!(op, TokenKind::NotEqual) {
        return Ok(Value::Boolean(left_value != right_value));
    }

    match (left_value, right_value) {
        (Value::Number(l), Value::Number(r)) => eval_number_op(op, l, r),
        (Value::String(l), Value::String(r)) => match op {
            TokenKind::Plus => Ok(Value::String(l + &r)),
            TokenKind::GreaterThan => Ok(Value::Boolean(l > r)),
            TokenKind::GreaterThanOrEqual => Ok(Value::Boolean(l >= r)),
            TokenKind::LessThan => Ok(Value::Boolean(l < r)),
            TokenKind::LessThanOrEqual => Ok(Value::Boolean(l <= r)),
            _ => Err(InterpreterError::InvalidOperation(format!("{op}"))),
        },
        _ => Err(InterpreterError::TypeMismatch(
            "Invalid operands for binary operation".to_string(),
        )),
    }
}

fn function_display_name(function: &Function) -> String {
    match function {
        Function::Builtin(builtin) => builtin.name().to_string(),
        Function::User(user) => user.name.as_deref().unwrap_or("<lambda>").to_string(),
        Function::Struct(def) => def.name.clone(),
    }
}

fn attach_call_frame(
    result: Result<Value, InterpreterError>,
    function: String,
    span: Span,
) -> Result<Value, InterpreterError> {
    match result {
        Err(error) if !is_control_flow(&error) => {
            Err(error.with_call_frame(CallFrame { function, span }))
        }
        other => other,
    }
}

#[inline(never)]
fn eval_named_call(
    name: &str,
    args: &[Expr],
    call_span: Span,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let mut args_values = Vec::with_capacity(args.len());
    for arg in args {
        args_values.push(eval_expr_ctx(arg, env, ctx)?);
    }
    let binding = env.borrow().get(name);
    match binding {
        Some(crate::runtime::environment::value::EnvironmentValue::Struct(def)) => {
            let result = construct_struct(&def, args_values, ctx);
            attach_call_frame(result, def.name.clone(), call_span)
        }
        Some(crate::runtime::environment::value::EnvironmentValue::Function(function)) => {
            let frame_name = function_display_name(&function);
            let result = function.call(args_values, env, ctx);
            attach_call_frame(result, frame_name, call_span)
        }
        Some(crate::runtime::environment::value::EnvironmentValue::Variable(Value::Function(
            function,
        ))) => {
            let frame_name = function_display_name(&function);
            let result = function.call(args_values, env, ctx);
            attach_call_frame(result, frame_name, call_span)
        }
        Some(crate::runtime::environment::value::EnvironmentValue::Variable(_)) => Err(
            InterpreterError::TypeMismatch(format!("'{name}' is not callable")),
        ),
        None => Err(InterpreterError::UndefinedVariable(name.to_string())),
    }
}

#[inline(never)]
fn eval_dynamic_call(
    callee: &Expr,
    args: &[Expr],
    call_span: Span,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let callee_value = eval_expr_ctx(callee, env, ctx)?;
    let mut args_values = Vec::with_capacity(args.len());
    for arg in args {
        args_values.push(eval_expr_ctx(arg, env, ctx)?);
    }
    match callee_value {
        Value::Function(function) => {
            let frame_name = function_display_name(&function);
            let result = function.call(args_values, env, ctx);
            attach_call_frame(result, frame_name, call_span)
        }
        other => Err(InterpreterError::TypeMismatch(format!(
            "Value of type '{}' is not callable",
            type_name(&other)
        ))),
    }
}

#[inline(never)]
fn eval_index(
    object: &Expr,
    index: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let obj_value = eval_expr_ctx(object, env, ctx)?;
    let index_value = eval_expr_ctx(index, env, ctx)?;

    match (obj_value, index_value) {
        (Value::Array(arr), Value::Number(num)) => {
            let raw_idx = num.to_int();
            let arr = arr.borrow();
            match normalize_index(raw_idx, arr.len()) {
                Some(idx) => Ok(arr[idx].clone()),
                None => Err(InterpreterError::InvalidOperation(format!(
                    "Array index out of bounds: {} (length: {})",
                    raw_idx,
                    arr.len()
                ))),
            }
        }
        (Value::String(s), Value::Number(num)) => {
            let raw_idx = num.to_int();
            let len = s.chars().count();
            match normalize_index(raw_idx, len) {
                Some(idx) => Ok(Value::String(s.chars().nth(idx).unwrap().to_string())),
                None => Err(InterpreterError::InvalidOperation(format!(
                    "String index out of bounds: {} (length: {})",
                    raw_idx, len
                ))),
            }
        }
        (Value::Object(obj), Value::String(key)) => {
            if let Some(value) = obj.borrow().get(&key) {
                Ok(value.clone())
            } else {
                Err(InterpreterError::InvalidOperation(format!(
                    "Object property not found: {key}"
                )))
            }
        }
        (Value::StructInstance { fields, .. }, Value::String(key)) => {
            if let Some(value) = fields.borrow().get(&key) {
                Ok(value.clone())
            } else {
                Err(InterpreterError::InvalidOperation(format!(
                    "Struct property not found: {key}"
                )))
            }
        }
        _ => Err(InterpreterError::TypeMismatch(
            "Index access requires array/string with numeric index or object/struct with string key"
                .to_string(),
        )),
    }
}

#[inline(never)]
fn eval_get_property(
    object: &Expr,
    property: &str,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let obj_value = eval_expr_ctx(object, env, ctx)?;
    match obj_value {
        Value::Object(obj) => {
            if let Some(value) = obj.borrow().get(property) {
                Ok(value.clone())
            } else {
                Err(InterpreterError::InvalidOperation(format!(
                    "Object property not found: {property}"
                )))
            }
        }
        Value::StructInstance { fields, .. } => {
            if let Some(value) = fields.borrow().get(property) {
                Ok(value.clone())
            } else {
                Err(InterpreterError::InvalidOperation(format!(
                    "Struct property not found: {property}"
                )))
            }
        }
        _ => Err(InterpreterError::TypeMismatch(
            "Property access requires an object or struct".to_string(),
        )),
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Number(Number::Int(_)) => "int",
        Value::Number(Number::Float(_)) => "float",
        Value::Boolean(_) => "bool",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::StructInstance { .. } => "struct",
        Value::Function(_) => "function",
        Value::Nil => "nil",
    }
}

pub(crate) fn construct_struct(
    struct_def: &StructDef,
    args: Vec<Value>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    if ctx.struct_depth >= EvalContext::MAX_STRUCT_DEPTH {
        return Err(InterpreterError::InvalidOperation(format!(
            "Maximum struct construction depth exceeded while constructing '{}'",
            struct_def.name
        )));
    }
    ctx.struct_depth += 1;
    let result = construct_struct_inner(struct_def, args, ctx);
    ctx.struct_depth -= 1;
    result
}

fn construct_struct_inner(
    struct_def: &StructDef,
    args: Vec<Value>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    if args.len() > struct_def.fields.len() {
        return Err(InterpreterError::InvalidOperation(format!(
            "Struct '{}' expects at most {} argument(s), got {}",
            struct_def.name,
            struct_def.fields.len(),
            args.len()
        )));
    }
    let mut fields = ObjectData::new();
    for (i, (field_name, default_value)) in struct_def.fields.iter().enumerate() {
        let value = if let Some(arg) = args.get(i) {
            arg.clone()
        } else if let Some(default_expr) = default_value {
            eval_expr_ctx(default_expr, &struct_def.closure, ctx)?
        } else {
            return Err(InterpreterError::InvalidOperation(format!(
                "Missing required field '{field_name}' for struct '{}'",
                struct_def.name
            )));
        };
        fields.insert(field_name.clone(), value);
    }
    Ok(Value::StructInstance {
        name: struct_def.name.clone(),
        fields: Rc::new(RefCell::new(fields)),
    })
}

fn eval_assignment(
    left: &Expr,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    match &left.kind {
        ExprKind::Variable(name) => {
            let right_value = eval_expr_ctx(right, env, ctx)?;
            env.borrow_mut()
                .assign(name.as_str(), right_value.clone())?;
            Ok(right_value)
        }
        ExprKind::Index { object, index } => {
            let obj_value = eval_expr_ctx(object, env, ctx)?;
            let index_value = eval_expr_ctx(index, env, ctx)?;
            let right_value = eval_expr_ctx(right, env, ctx)?;

            match (obj_value, index_value) {
                (Value::Array(arr), Value::Number(num)) => {
                    let raw_idx = num.to_int();
                    let mut arr = arr.borrow_mut();
                    match normalize_index(raw_idx, arr.len()) {
                        Some(idx) => {
                            arr[idx] = right_value.clone();
                            Ok(right_value)
                        }
                        None => Err(InterpreterError::InvalidOperation(format!(
                            "Array index out of bounds: {} (length: {})",
                            raw_idx,
                            arr.len()
                        ))),
                    }
                }
                (Value::String(s), Value::Number(num)) => {
                    let ExprKind::Variable(var_name) = &object.kind else {
                        return Err(InterpreterError::InvalidOperation(
                            "Cannot assign to string index of a temporary value".to_string(),
                        ));
                    };
                    let raw_idx = num.to_int();
                    let mut chars: Vec<char> = s.chars().collect();
                    match normalize_index(raw_idx, chars.len()) {
                        Some(idx) => {
                            let new_char = right_value.to_string().chars().next();
                            match new_char {
                                Some(c) => {
                                    chars[idx] = c;
                                    let new_string: String = chars.into_iter().collect();
                                    env.borrow_mut()
                                        .assign(var_name, Value::String(new_string))?;
                                    Ok(right_value)
                                }
                                None => Err(InterpreterError::InvalidOperation(
                                    "Cannot assign empty value to string index".to_string(),
                                )),
                            }
                        }
                        None => Err(InterpreterError::InvalidOperation(format!(
                            "String index out of bounds: {} (length: {})",
                            raw_idx,
                            chars.len()
                        ))),
                    }
                }
                (Value::Object(obj), Value::String(key)) => {
                    obj.borrow_mut().insert(key, right_value.clone());
                    Ok(right_value)
                }
                (Value::StructInstance { fields, .. }, Value::String(key)) => {
                    let mut fields = fields.borrow_mut();
                    if !fields.contains_key(&key) {
                        return Err(InterpreterError::InvalidOperation(format!(
                            "Struct property not found: {key}"
                        )));
                    }
                    fields.insert(key, right_value.clone());
                    Ok(right_value)
                }
                _ => Err(InterpreterError::TypeMismatch(
                    "Index assignment requires array, string, object or struct".to_string(),
                )),
            }
        }
        ExprKind::GetProperty { object, property } => {
            let obj_value = eval_expr_ctx(object, env, ctx)?;
            let right_value = eval_expr_ctx(right, env, ctx)?;
            match obj_value {
                Value::Object(obj) => {
                    obj.borrow_mut()
                        .insert(property.clone(), right_value.clone());
                    Ok(right_value)
                }
                Value::StructInstance { fields, .. } => {
                    let mut fields = fields.borrow_mut();
                    if !fields.contains_key(property) {
                        return Err(InterpreterError::InvalidOperation(format!(
                            "Struct property not found: {property}"
                        )));
                    }
                    fields.insert(property.clone(), right_value.clone());
                    Ok(right_value)
                }
                _ => Err(InterpreterError::TypeMismatch(
                    "Property assignment requires an object or struct".to_string(),
                )),
            }
        }
        _ => Err(InterpreterError::InvalidOperation(
            "Invalid assignment target".to_string(),
        )),
    }
}

fn normalize_index(index: i128, len: usize) -> Option<usize> {
    let len = len as i128;
    let actual = if index < 0 { len + index } else { index };
    if actual >= 0 && actual < len {
        Some(actual as usize)
    } else {
        None
    }
}

fn eval_number_op(op: &TokenKind, l: Number, r: Number) -> Result<Value, InterpreterError> {
    if let (Number::Int(a), Number::Int(b)) = (&l, &r) {
        let int_result = match op {
            TokenKind::Plus => a.checked_add(*b),
            TokenKind::Minus => a.checked_sub(*b),
            TokenKind::Multiply => a.checked_mul(*b),
            TokenKind::Divide => {
                if *b == 0 {
                    return Err(InterpreterError::InvalidOperation(
                        "Division by zero".to_string(),
                    ));
                }
                a.checked_div(*b)
            }
            TokenKind::Modulo => {
                if *b == 0 {
                    return Err(InterpreterError::InvalidOperation(
                        "Modulo by zero".to_string(),
                    ));
                }
                a.checked_rem(*b)
            }
            TokenKind::GreaterThan => return Ok(Value::Boolean(a > b)),
            TokenKind::GreaterThanOrEqual => return Ok(Value::Boolean(a >= b)),
            TokenKind::LessThan => return Ok(Value::Boolean(a < b)),
            TokenKind::LessThanOrEqual => return Ok(Value::Boolean(a <= b)),
            _ => return Err(InterpreterError::InvalidOperation(format!("{op}"))),
        };
        return int_result
            .map(|i| Value::Number(Number::Int(i)))
            .ok_or_else(|| InterpreterError::InvalidOperation("Numeric overflow".to_string()));
    }

    let a = l.to_float();
    let b = r.to_float();
    let float_result = match op {
        TokenKind::Plus => a + b,
        TokenKind::Minus => a - b,
        TokenKind::Multiply => a * b,
        TokenKind::Divide => {
            if b == 0.0 {
                return Err(InterpreterError::InvalidOperation(
                    "Division by zero".to_string(),
                ));
            }
            a / b
        }
        TokenKind::Modulo => {
            if b == 0.0 {
                return Err(InterpreterError::InvalidOperation(
                    "Modulo by zero".to_string(),
                ));
            }
            a % b
        }
        TokenKind::GreaterThan => return Ok(Value::Boolean(a > b)),
        TokenKind::GreaterThanOrEqual => return Ok(Value::Boolean(a >= b)),
        TokenKind::LessThan => return Ok(Value::Boolean(a < b)),
        TokenKind::LessThanOrEqual => return Ok(Value::Boolean(a <= b)),
        _ => return Err(InterpreterError::InvalidOperation(format!("{op}"))),
    };
    if !float_result.is_finite() {
        return Err(InterpreterError::InvalidOperation(
            "Numeric overflow".to_string(),
        ));
    }
    Ok(Value::Number(Number::Float(float_result)))
}
