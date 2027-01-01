use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::{
    lexer::{Span, TokenKind, tokenize_with_errors},
    parser::{Expr, ExprKind, Stmt, StmtKind, parse_with_errors},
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
    /// Base directory used to resolve relative `import` paths.
    pub module_base_dir: Option<PathBuf>,
    /// Cache of loaded modules keyed by canonical path.
    pub module_cache: HashMap<PathBuf, Value>,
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
    eval_file_with_args(ast, script_args, None)
}

/// Evaluate a parsed file whose relative imports resolve against `base_dir`
/// (usually the directory containing the script).
pub fn eval_file_with_args(
    ast: Vec<Stmt>,
    script_args: Vec<String>,
    base_dir: Option<PathBuf>,
) -> Result<Value, InterpreterError> {
    let env = Rc::new(RefCell::new(Environment::new_root()));
    let mut ctx = EvalContext {
        script_args,
        module_base_dir: base_dir,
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

/// Evaluate `ast` in an existing environment while sharing `ctx` with previous
/// evaluations. Used by the REPL so module cache and base directory persist
/// across input lines.
pub fn eval_with_env_and_ctx(
    ast: Vec<Stmt>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    ctx.function_depth = 0;
    ctx.loop_depth = 0;
    ctx.struct_depth = 0;
    eval_program(&ast, env, ctx)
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
        StmtKind::Import { path, alias, .. } => eval_import_stmt(path, alias, env, ctx),
        StmtKind::Let { name, value, .. } => eval_let_stmt(name, value, env, ctx),
        StmtKind::Function {
            name, params, body, ..
        } => eval_function_stmt(name, params, body, env),
        StmtKind::Struct { name, fields, .. } => eval_struct_stmt(name, fields, env),
        StmtKind::Break => eval_break_stmt(ctx),
        StmtKind::Continue => eval_continue_stmt(ctx),
        StmtKind::Result(expr) => eval_expr_ctx(expr, env, ctx),
        StmtKind::Return(value) => eval_return_stmt(value.as_ref(), env, ctx),
    }
}

#[inline(never)]
fn eval_import_stmt(
    path: &str,
    alias: &str,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let module = load_module(path, ctx)?;
    env.borrow_mut().define(alias.to_string(), module)?;
    Ok(Value::Nil)
}

#[inline(never)]
fn load_module(path: &str, ctx: &mut EvalContext) -> Result<Value, InterpreterError> {
    let base = ctx
        .module_base_dir
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    let candidate = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        base.join(path)
    };
    let canonical = candidate.canonicalize().map_err(|error| {
        InterpreterError::InvalidOperation(format!("Cannot resolve import '{path}': {error}"))
    })?;
    if let Some(module) = ctx.module_cache.get(&canonical) {
        return Ok(module.clone());
    }
    // Register a shared placeholder before evaluation so cyclic imports see
    // the same module object, then populate it once evaluation completes.
    let preexisting: HashSet<PathBuf> = ctx.module_cache.keys().cloned().collect();
    let module_object = Rc::new(RefCell::new(ObjectData::new()));
    let placeholder = Value::Object(module_object.clone());
    ctx.module_cache
        .insert(canonical.clone(), placeholder.clone());
    let result = evaluate_module(&canonical, &module_object, ctx);
    match result {
        Ok(()) => {
            ctx.module_cache.insert(canonical, placeholder.clone());
            Ok(placeholder)
        }
        Err(error) => {
            // Roll back this load and any modules it loaded transitively so a
            // failed module never leaves cached dependents pointing at a
            // placeholder that will not be populated.
            ctx.module_cache.retain(|key, _| preexisting.contains(key));
            Err(error)
        }
    }
}

fn evaluate_module(
    canonical: &Path,
    module_object: &Rc<RefCell<ObjectData>>,
    ctx: &mut EvalContext,
) -> Result<(), InterpreterError> {
    let display_path = canonical.display();
    let source = std::fs::read_to_string(canonical).map_err(|error| {
        InterpreterError::InvalidOperation(format!("Cannot read module '{display_path}': {error}"))
    })?;
    let (tokens, lexer_errors) = tokenize_with_errors(&source);
    if !lexer_errors.is_empty() {
        let details: Vec<String> = lexer_errors.iter().map(ToString::to_string).collect();
        return Err(InterpreterError::InvalidOperation(format!(
            "Lexer error in module '{display_path}': {}",
            details.join("; ")
        )));
    }
    let (ast, parser_errors) = parse_with_errors(tokens);
    if !parser_errors.is_empty() {
        let details: Vec<String> = parser_errors.iter().map(ToString::to_string).collect();
        return Err(InterpreterError::InvalidOperation(format!(
            "Parser error in module '{display_path}': {}",
            details.join("; ")
        )));
    }
    let env = Rc::new(RefCell::new(Environment::new_root()));
    let previous_dir = ctx.module_base_dir.take();
    let previous_function_depth = ctx.function_depth;
    let previous_loop_depth = ctx.loop_depth;
    let previous_struct_depth = ctx.struct_depth;
    ctx.module_base_dir = canonical.parent().map(Path::to_path_buf);
    // A module executes as its own program: control-flow statements at module
    // top level must not observe the importer's function/loop/struct depth.
    ctx.function_depth = 0;
    ctx.loop_depth = 0;
    ctx.struct_depth = 0;
    let result = eval_program(&ast, &env, ctx);
    ctx.module_base_dir = previous_dir;
    ctx.function_depth = previous_function_depth;
    ctx.loop_depth = previous_loop_depth;
    ctx.struct_depth = previous_struct_depth;
    if let Err(error) = result {
        return Err(InterpreterError::InvalidOperation(format!(
            "Error in module '{display_path}': {error}"
        )));
    }
    let mut object = ObjectData::new();
    for (name, value) in env.borrow().exported_values() {
        object.insert(name, value);
    }
    *module_object.borrow_mut() = object;
    Ok(())
}

#[inline(never)]
fn eval_let_stmt(
    name: &str,
    value: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let value = eval_expr_ctx(value, env, ctx)?;
    env.borrow_mut().define(name.to_string(), value)?;
    Ok(Value::Nil)
}

#[inline(never)]
fn eval_function_stmt(
    name: &str,
    params: &[String],
    body: &Expr,
    env: &Rc<RefCell<Environment>>,
) -> Result<Value, InterpreterError> {
    let closure = env.clone();
    env.borrow_mut()
        .define_function(name.to_string(), params.to_vec(), body.clone(), closure)?;
    Ok(Value::Nil)
}

#[inline(never)]
fn eval_struct_stmt(
    name: &str,
    fields: &[(String, Option<Expr>)],
    env: &Rc<RefCell<Environment>>,
) -> Result<Value, InterpreterError> {
    let closure = env.clone();
    env.borrow_mut()
        .define_struct(name.to_string(), fields.to_vec(), closure)?;
    Ok(Value::Nil)
}

#[inline(never)]
fn eval_break_stmt(ctx: &EvalContext) -> Result<Value, InterpreterError> {
    if ctx.loop_depth == 0 {
        Err(InterpreterError::InvalidOperation(
            "'break' used outside of a loop".to_string(),
        ))
    } else {
        Err(InterpreterError::Break)
    }
}

#[inline(never)]
fn eval_continue_stmt(ctx: &EvalContext) -> Result<Value, InterpreterError> {
    if ctx.loop_depth == 0 {
        Err(InterpreterError::InvalidOperation(
            "'continue' used outside of a loop".to_string(),
        ))
    } else {
        Err(InterpreterError::Continue)
    }
}

#[inline(never)]
fn eval_return_stmt(
    value: Option<&Expr>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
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
        ExprKind::Variable(name) => eval_variable(name, env),
        ExprKind::Lambda { params, body } => eval_lambda(params, body, env),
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
    map_expr_error(result, expr)
}

#[inline(never)]
fn eval_variable(name: &str, env: &Rc<RefCell<Environment>>) -> Result<Value, InterpreterError> {
    match env.borrow().get_value(name) {
        Some(value) => Ok(value),
        None => Err(InterpreterError::UndefinedVariable(name.to_string())),
    }
}

#[inline(never)]
fn eval_lambda(
    params: &[String],
    body: &Expr,
    env: &Rc<RefCell<Environment>>,
) -> Result<Value, InterpreterError> {
    Ok(Value::Function(Function::User(UserFunction {
        name: None,
        params: params.to_vec(),
        body: Box::new(body.clone()),
        closure: env.clone(),
    })))
}

#[inline(never)]
fn map_expr_error(
    result: Result<Value, InterpreterError>,
    expr: &Expr,
) -> Result<Value, InterpreterError> {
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
        return eval_logical_and(left, right, env, ctx);
    }
    if matches!(op, TokenKind::LogicalOr) {
        return eval_logical_or(left, right, env, ctx);
    }

    let left_value = eval_expr_ctx(left, env, ctx)?;
    let right_value = eval_expr_ctx(right, env, ctx)?;
    apply_binary_op(op, left_value, right_value)
}

#[inline(never)]
fn eval_logical_and(
    left: &Expr,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let left_value = eval_expr_ctx(left, env, ctx)?;
    if !left_value.is_truthy() {
        return Ok(Value::Boolean(false));
    }
    let right_value = eval_expr_ctx(right, env, ctx)?;
    Ok(Value::Boolean(right_value.is_truthy()))
}

#[inline(never)]
fn eval_logical_or(
    left: &Expr,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let left_value = eval_expr_ctx(left, env, ctx)?;
    if left_value.is_truthy() {
        return Ok(Value::Boolean(true));
    }
    let right_value = eval_expr_ctx(right, env, ctx)?;
    Ok(Value::Boolean(right_value.is_truthy()))
}

#[inline(never)]
fn apply_binary_op(
    op: &TokenKind,
    left_value: Value,
    right_value: Value,
) -> Result<Value, InterpreterError> {
    if matches!(op, TokenKind::Equal) {
        return Ok(Value::Boolean(left_value == right_value));
    }
    if matches!(op, TokenKind::NotEqual) {
        return Ok(Value::Boolean(left_value != right_value));
    }

    match (left_value, right_value) {
        (Value::Number(l), Value::Number(r)) => eval_number_op(op, l, r),
        (Value::String(l), Value::String(r)) => eval_string_op(op, l, r),
        _ => Err(InterpreterError::TypeMismatch(
            "Invalid operands for binary operation".to_string(),
        )),
    }
}

#[inline(never)]
fn eval_string_op(op: &TokenKind, l: String, r: String) -> Result<Value, InterpreterError> {
    match op {
        TokenKind::Plus => Ok(Value::String(l + &r)),
        TokenKind::GreaterThan => Ok(Value::Boolean(l > r)),
        TokenKind::GreaterThanOrEqual => Ok(Value::Boolean(l >= r)),
        TokenKind::LessThan => Ok(Value::Boolean(l < r)),
        TokenKind::LessThanOrEqual => Ok(Value::Boolean(l <= r)),
        _ => Err(InterpreterError::InvalidOperation(format!("{op}"))),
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

enum Callable {
    Function(Function),
    Struct(StructDef),
    Missing,
    NotAFunction,
}

#[inline(never)]
fn eval_named_call(
    name: &str,
    args: &[Expr],
    call_span: Span,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let args_values = eval_arguments(args, env, ctx)?;
    match lookup_callable(name, env) {
        Callable::Struct(def) => {
            let result = construct_struct(&def, args_values, ctx);
            attach_call_frame(result, def.name.clone(), call_span)
        }
        Callable::Function(function) => call_function(function, args_values, env, ctx, call_span),
        Callable::NotAFunction => Err(InterpreterError::TypeMismatch(format!(
            "'{name}' is not callable"
        ))),
        Callable::Missing => Err(InterpreterError::UndefinedVariable(name.to_string())),
    }
}

#[inline(never)]
fn eval_arguments(
    args: &[Expr],
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Vec<Value>, InterpreterError> {
    let mut args_values = Vec::with_capacity(args.len());
    for arg in args {
        args_values.push(eval_expr_ctx(arg, env, ctx)?);
    }
    Ok(args_values)
}

#[inline(never)]
fn lookup_callable(name: &str, env: &Rc<RefCell<Environment>>) -> Callable {
    match env.borrow().get(name) {
        Some(crate::runtime::environment::value::EnvironmentValue::Struct(def)) => {
            Callable::Struct(def)
        }
        Some(crate::runtime::environment::value::EnvironmentValue::Function(function)) => {
            Callable::Function(function)
        }
        Some(crate::runtime::environment::value::EnvironmentValue::Variable(Value::Function(
            function,
        ))) => Callable::Function(function),
        Some(crate::runtime::environment::value::EnvironmentValue::Variable(_)) => {
            Callable::NotAFunction
        }
        None => Callable::Missing,
    }
}

#[inline(never)]
fn call_function(
    function: Function,
    args_values: Vec<Value>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
    call_span: Span,
) -> Result<Value, InterpreterError> {
    let frame_name = function_display_name(&function);
    let result = function.call(args_values, env, ctx);
    attach_call_frame(result, frame_name, call_span)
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
    let args_values = eval_arguments(args, env, ctx)?;
    match callee_value {
        Value::Function(function) => call_function(function, args_values, env, ctx, call_span),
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

#[inline(never)]
fn eval_assignment(
    left: &Expr,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    match &left.kind {
        ExprKind::Variable(name) => eval_variable_assignment(name, right, env, ctx),
        ExprKind::Index { object, index } => eval_index_assignment(object, index, right, env, ctx),
        ExprKind::GetProperty { object, property } => {
            eval_property_assignment(object, property, right, env, ctx)
        }
        _ => Err(InterpreterError::InvalidOperation(
            "Invalid assignment target".to_string(),
        )),
    }
}

#[inline(never)]
fn eval_variable_assignment(
    name: &str,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let right_value = eval_expr_ctx(right, env, ctx)?;
    env.borrow_mut().assign(name, right_value.clone())?;
    Ok(right_value)
}

#[inline(never)]
fn eval_index_assignment(
    object: &Expr,
    index: &Expr,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let obj_value = eval_expr_ctx(object, env, ctx)?;
    let index_value = eval_expr_ctx(index, env, ctx)?;
    let right_value = eval_expr_ctx(right, env, ctx)?;
    apply_index_assignment(object, obj_value, index_value, right_value, env)
}

#[inline(never)]
fn apply_index_assignment(
    object: &Expr,
    obj_value: Value,
    index_value: Value,
    right_value: Value,
    env: &Rc<RefCell<Environment>>,
) -> Result<Value, InterpreterError> {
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

#[inline(never)]
fn eval_property_assignment(
    object: &Expr,
    property: &str,
    right: &Expr,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    let obj_value = eval_expr_ctx(object, env, ctx)?;
    let right_value = eval_expr_ctx(right, env, ctx)?;
    match obj_value {
        Value::Object(obj) => {
            obj.borrow_mut()
                .insert(property.to_string(), right_value.clone());
            Ok(right_value)
        }
        Value::StructInstance { fields, .. } => {
            let mut fields = fields.borrow_mut();
            if !fields.contains_key(property) {
                return Err(InterpreterError::InvalidOperation(format!(
                    "Struct property not found: {property}"
                )));
            }
            fields.insert(property.to_string(), right_value.clone());
            Ok(right_value)
        }
        _ => Err(InterpreterError::TypeMismatch(
            "Property assignment requires an object or struct".to_string(),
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

#[cfg(test)]
mod module_tests {
    use super::*;

    #[test]
    fn failed_module_load_rolls_back_dependencies_including_cycles() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mp-lang-module-rollback-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("a.mp"),
            "import \"b.mp\" as b\nlet name = \"a\"\nmissing_symbol\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("b.mp"),
            "import \"a.mp\" as a\nlet name = \"b\"\nfn a_name() { return a.name }\n",
        )
        .unwrap();

        let mut ctx = EvalContext {
            module_base_dir: Some(dir.clone()),
            ..Default::default()
        };
        let error = load_module("a.mp", &mut ctx).unwrap_err();
        assert!(error.to_string().contains("Error in module"), "{error}");
        assert!(
            ctx.module_cache.is_empty(),
            "failed load left modules cached: {:?}",
            ctx.module_cache.keys().collect::<Vec<_>>()
        );

        // Importing b directly must retry and fail because a still fails,
        // rather than returning a cached b that points at an empty placeholder.
        let error = load_module("b.mp", &mut ctx).unwrap_err();
        assert!(error.to_string().contains("Error in module"), "{error}");
        assert!(ctx.module_cache.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn module_execution_resets_control_flow_depths() {
        let dir =
            std::env::temp_dir().join(format!("mp-lang-module-depths-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("top_return.mp"), "return 1\n").unwrap();
        std::fs::write(dir.join("top_break.mp"), "break\n").unwrap();

        let mut ctx = EvalContext {
            module_base_dir: Some(dir.clone()),
            function_depth: 3,
            loop_depth: 2,
            struct_depth: 1,
            ..Default::default()
        };
        let error = load_module("top_return.mp", &mut ctx).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("Error in module"), "{text}");
        assert!(
            text.contains("'return' used outside of a function"),
            "{text}"
        );
        assert_eq!(ctx.function_depth, 3);
        assert_eq!(ctx.loop_depth, 2);
        assert_eq!(ctx.struct_depth, 1);

        let error = load_module("top_break.mp", &mut ctx).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("'break' used outside of a loop"), "{text}");
        assert_eq!(ctx.function_depth, 3);
        assert_eq!(ctx.loop_depth, 2);
        assert_eq!(ctx.struct_depth, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn persistent_context_reuses_module_cache_across_evaluations() {
        let dir = std::env::temp_dir().join(format!("mp-lang-repl-ctx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state.mp"), "let count = 1\n").unwrap();
        let parse = |source: &str| {
            let (tokens, errors) = crate::lexer::tokenize_with_errors(source);
            assert!(errors.is_empty(), "{errors:?}");
            let (ast, errors) = crate::parser::parse_with_errors(tokens);
            assert!(errors.is_empty(), "{errors:?}");
            ast
        };
        let env = Rc::new(RefCell::new(Environment::new_root()));
        let mut ctx = EvalContext {
            module_base_dir: Some(dir.clone()),
            ..Default::default()
        };

        eval_with_env_and_ctx(
            parse("import \"state.mp\" as first\nfirst.count = 9\n"),
            &env,
            &mut ctx,
        )
        .unwrap();
        let value = eval_with_env_and_ctx(
            parse("import \"state.mp\" as second\nsecond.count"),
            &env,
            &mut ctx,
        )
        .unwrap();
        assert_eq!(value, Value::Number(Number::Int(9)));
        assert_eq!(ctx.module_cache.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
