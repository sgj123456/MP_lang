use std::cell::RefCell;
use std::rc::Rc;

use crate::runtime::{
    environment::{
        Environment,
        function::Fun,
        value::{Number, Value},
    },
    error::InterpreterError,
    eval::EvalContext,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinFunction {
    Print,
    Input,
    Int,
    Float,
    String,
    Random,
    Len,
    Type,
    Push,
    Pop,
    Time,
    Slice,
    Split,
    Join,
    Keys,
    Abs,
    Floor,
    Ceil,
    Sqrt,
    Min,
    Max,
    Args,
    Trim,
    Upper,
    Lower,
    Replace,
    Contains,
    Reverse,
    Map,
    Filter,
    Reduce,
    Sort,
}

impl BuiltinFunction {
    /// Single source of truth for builtin names at runtime.
    pub const ALL: &'static [BuiltinFunction] = &[
        BuiltinFunction::Print,
        BuiltinFunction::Input,
        BuiltinFunction::Int,
        BuiltinFunction::Float,
        BuiltinFunction::String,
        BuiltinFunction::Random,
        BuiltinFunction::Len,
        BuiltinFunction::Type,
        BuiltinFunction::Push,
        BuiltinFunction::Pop,
        BuiltinFunction::Time,
        BuiltinFunction::Slice,
        BuiltinFunction::Split,
        BuiltinFunction::Join,
        BuiltinFunction::Keys,
        BuiltinFunction::Abs,
        BuiltinFunction::Floor,
        BuiltinFunction::Ceil,
        BuiltinFunction::Sqrt,
        BuiltinFunction::Min,
        BuiltinFunction::Max,
        BuiltinFunction::Args,
        BuiltinFunction::Trim,
        BuiltinFunction::Upper,
        BuiltinFunction::Lower,
        BuiltinFunction::Replace,
        BuiltinFunction::Contains,
        BuiltinFunction::Reverse,
        BuiltinFunction::Map,
        BuiltinFunction::Filter,
        BuiltinFunction::Reduce,
        BuiltinFunction::Sort,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            BuiltinFunction::Print => "print",
            BuiltinFunction::Input => "input",
            BuiltinFunction::Int => "int",
            BuiltinFunction::Float => "float",
            BuiltinFunction::String => "str",
            BuiltinFunction::Random => "random",
            BuiltinFunction::Len => "len",
            BuiltinFunction::Type => "type",
            BuiltinFunction::Push => "push",
            BuiltinFunction::Pop => "pop",
            BuiltinFunction::Time => "time",
            BuiltinFunction::Slice => "slice",
            BuiltinFunction::Split => "split",
            BuiltinFunction::Join => "join",
            BuiltinFunction::Keys => "keys",
            BuiltinFunction::Abs => "abs",
            BuiltinFunction::Floor => "floor",
            BuiltinFunction::Ceil => "ceil",
            BuiltinFunction::Sqrt => "sqrt",
            BuiltinFunction::Min => "min",
            BuiltinFunction::Max => "max",
            BuiltinFunction::Args => "args",
            BuiltinFunction::Trim => "trim",
            BuiltinFunction::Upper => "upper",
            BuiltinFunction::Lower => "lower",
            BuiltinFunction::Replace => "replace",
            BuiltinFunction::Contains => "contains",
            BuiltinFunction::Reverse => "reverse",
            BuiltinFunction::Map => "map",
            BuiltinFunction::Filter => "filter",
            BuiltinFunction::Reduce => "reduce",
            BuiltinFunction::Sort => "sort",
        }
    }
}

fn print(args: Vec<Value>) -> Result<Value, InterpreterError> {
    for (i, argument) in args.iter().enumerate() {
        if i > 0 {
            print!(" ");
        }
        print!("{argument}");
    }
    println!();
    Ok(Value::Nil)
}

fn check_arity(args: &[Value], expected: usize, name: &str) -> Result<(), InterpreterError> {
    if args.len() != expected {
        return Err(InterpreterError::InvalidOperation(format!(
            "{name}() expects {expected} argument(s), got {}",
            args.len()
        )));
    }
    Ok(())
}

fn input(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 0, "input")?;
    let mut input = String::new();
    std::io::stdin()
        .read_line(&mut input)
        .map_err(|e| InterpreterError::InvalidOperation(format!("input() failed: {e}")))?;
    Ok(Value::String(input.trim().to_string()))
}

fn push(args: Vec<Value>) -> Result<Value, InterpreterError> {
    match args.as_slice() {
        [Value::Array(v), item] => {
            v.borrow_mut().push(item.clone());
            Ok(Value::Array(v.clone()))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "push() expects an array and an item".to_string(),
        )),
    }
}

fn pop(args: Vec<Value>) -> Result<Value, InterpreterError> {
    match args.as_slice() {
        [Value::Array(v)] => {
            let mut v = v.borrow_mut();
            v.pop().ok_or_else(|| {
                InterpreterError::InvalidOperation("Cannot pop from empty array".to_string())
            })
        }
        _ => Err(InterpreterError::TypeMismatch(
            "pop() expects an array".to_string(),
        )),
    }
}

fn int(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "int")?;
    match args.first() {
        Some(Value::Number(n)) => Ok(Value::Number(Number::Int(n.to_int()))),
        Some(Value::String(s)) => {
            Ok(Value::Number(Number::Int(s.trim().parse().map_err(
                |e| InterpreterError::InvalidOperation(format!("int() failed: {e}")),
            )?)))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "int() expects a number or a string".to_string(),
        )),
    }
}

fn float(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "float")?;
    match args.first() {
        Some(Value::Number(n)) => Ok(Value::Number(Number::Float(n.to_float()))),
        Some(Value::String(s)) => {
            let parsed: f64 = s
                .trim()
                .parse()
                .map_err(|e| InterpreterError::InvalidOperation(format!("float() failed: {e}")))?;
            Ok(Value::Number(Number::Float(parsed)))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "float() expects a number or a string".to_string(),
        )),
    }
}

fn string(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "str")?;
    match args.first() {
        Some(value) => Ok(Value::String(value.to_string())),
        None => Ok(Value::String(String::new())),
    }
}

fn len(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "len")?;
    match args.first() {
        Some(Value::String(s)) => Ok(Value::Number(Number::Int(s.chars().count() as i128))),
        Some(Value::Array(arr)) => Ok(Value::Number(Number::Int(arr.borrow().len() as i128))),
        Some(Value::Object(obj)) => Ok(Value::Number(Number::Int(obj.borrow().len() as i128))),
        Some(Value::StructInstance { fields, .. }) => {
            Ok(Value::Number(Number::Int(fields.borrow().len() as i128)))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "len() expects a string, array, object, or struct".to_string(),
        )),
    }
}

fn type_of(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "type")?;
    let name = match args.first() {
        Some(Value::Number(Number::Int(_))) => "int",
        Some(Value::Number(Number::Float(_))) => "float",
        Some(Value::Boolean(_)) => "boolean",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
        Some(Value::StructInstance { name, .. }) => {
            return Ok(Value::String(name.clone()));
        }
        Some(Value::Function(_)) => "function",
        Some(Value::Nil) | None => "nil",
    };
    Ok(Value::String(name.to_string()))
}

fn random(args: Vec<Value>) -> Result<Value, InterpreterError> {
    match args.as_slice() {
        [] => Ok(Value::Number(Number::Int(rand::random()))),
        [Value::Number(n)] => match n {
            Number::Int(n) if *n > 0 => Ok(Value::Number(Number::Int(rand::random_range(0..*n)))),
            Number::Int(_) => Err(InterpreterError::InvalidOperation(
                "random() upper bound must be positive".to_string(),
            )),
            Number::Float(n) if n.is_finite() && *n > 0.0 => {
                Ok(Value::Number(Number::Float(rand::random_range(0.0..*n))))
            }
            Number::Float(_) => Err(InterpreterError::InvalidOperation(
                "random() upper bound must be a positive finite number".to_string(),
            )),
        },
        [Value::Number(a), Value::Number(b)] => match (a, b) {
            (Number::Int(a), Number::Int(b)) if a < b => {
                Ok(Value::Number(Number::Int(rand::random_range(*a..*b))))
            }
            (Number::Int(_), Number::Int(_)) => Err(InterpreterError::InvalidOperation(
                "random() expects min < max".to_string(),
            )),
            (a, b) if a.to_float().is_finite() && b.to_float().is_finite() => {
                let (a, b) = (a.to_float(), b.to_float());
                if a < b {
                    Ok(Value::Number(Number::Float(rand::random_range(a..b))))
                } else {
                    Err(InterpreterError::InvalidOperation(
                        "random() expects min < max".to_string(),
                    ))
                }
            }
            _ => Err(InterpreterError::InvalidOperation(
                "random() bounds must be finite".to_string(),
            )),
        },
        _ => Err(InterpreterError::InvalidOperation(
            "random() expects 0, 1 or 2 numeric arguments".to_string(),
        )),
    }
}

fn time(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 0, "time")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| InterpreterError::InvalidOperation(format!("time() failed: {e}")))?
        .as_secs();
    Ok(Value::Number(Number::Int(now as i128)))
}

fn check_arity_range(
    args: &[Value],
    min: usize,
    max: usize,
    name: &str,
) -> Result<(), InterpreterError> {
    if args.len() < min || args.len() > max {
        let expected = if min == max {
            min.to_string()
        } else if max == usize::MAX {
            format!("at least {min}")
        } else {
            format!("{min} to {max}")
        };
        return Err(InterpreterError::InvalidOperation(format!(
            "{name}() expects {expected} argument(s), got {}",
            args.len()
        )));
    }
    Ok(())
}

fn slice_bound(index: i128, len: usize) -> usize {
    let len = len as i128;
    let actual = if index < 0 { len + index } else { index };
    actual.clamp(0, len) as usize
}

fn slice(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity_range(&args, 2, 3, "slice")?;
    let (Some(Value::Number(start)), Some(Value::Number(end_arg))) =
        (args.get(1), args.get(2).or(args.get(1)))
    else {
        return Err(InterpreterError::TypeMismatch(
            "slice() expects numeric start/end indices".to_string(),
        ));
    };
    let start_index = start.to_int();
    match &args[0] {
        Value::String(text) => {
            let chars: Vec<char> = text.chars().collect();
            let start = slice_bound(start_index, chars.len());
            let end = if args.len() == 3 {
                slice_bound(end_arg.to_int(), chars.len())
            } else {
                chars.len()
            };
            let result = if start >= end {
                String::new()
            } else {
                chars[start..end].iter().collect()
            };
            Ok(Value::String(result))
        }
        Value::Array(array) => {
            let borrowed = array.borrow();
            let start = slice_bound(start_index, borrowed.len());
            let end = if args.len() == 3 {
                slice_bound(end_arg.to_int(), borrowed.len())
            } else {
                borrowed.len()
            };
            let result = if start >= end {
                Vec::new()
            } else {
                borrowed[start..end].to_vec()
            };
            Ok(Value::Array(Rc::new(RefCell::new(result))))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "slice() expects a string or array".to_string(),
        )),
    }
}

fn split(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 2, "split")?;
    match args.as_slice() {
        [Value::String(text), Value::String(separator)] => {
            if separator.is_empty() {
                return Err(InterpreterError::InvalidOperation(
                    "split() separator must not be empty".to_string(),
                ));
            }
            let parts = text
                .split(separator.as_str())
                .map(|part| Value::String(part.to_string()))
                .collect();
            Ok(Value::Array(Rc::new(RefCell::new(parts))))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "split() expects two strings".to_string(),
        )),
    }
}

fn join(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 2, "join")?;
    match args.as_slice() {
        [Value::Array(array), Value::String(separator)] => {
            let borrowed = array.borrow();
            let parts: Vec<String> = borrowed.iter().map(ToString::to_string).collect();
            Ok(Value::String(parts.join(separator)))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "join() expects an array and a string separator".to_string(),
        )),
    }
}

fn keys(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "keys")?;
    let names: Vec<Value> = match &args[0] {
        Value::Object(object) => object
            .borrow()
            .iter()
            .map(|(key, _)| Value::String(key.clone()))
            .collect(),
        Value::StructInstance { fields, .. } => fields
            .borrow()
            .iter()
            .map(|(key, _)| Value::String(key.clone()))
            .collect(),
        _ => {
            return Err(InterpreterError::TypeMismatch(
                "keys() expects an object or struct".to_string(),
            ));
        }
    };
    Ok(Value::Array(Rc::new(RefCell::new(names))))
}

fn abs(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "abs")?;
    match &args[0] {
        Value::Number(Number::Int(value)) => value
            .checked_abs()
            .map(|v| Value::Number(Number::Int(v)))
            .ok_or_else(|| InterpreterError::InvalidOperation("Numeric overflow".to_string())),
        Value::Number(Number::Float(value)) => Ok(Value::Number(Number::Float(value.abs()))),
        _ => Err(InterpreterError::TypeMismatch(
            "abs() expects a number".to_string(),
        )),
    }
}

fn floor(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "floor")?;
    match &args[0] {
        Value::Number(Number::Int(value)) => Ok(Value::Number(Number::Int(*value))),
        Value::Number(Number::Float(value)) => Ok(Value::Number(Number::Float(value.floor()))),
        _ => Err(InterpreterError::TypeMismatch(
            "floor() expects a number".to_string(),
        )),
    }
}

fn ceil(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "ceil")?;
    match &args[0] {
        Value::Number(Number::Int(value)) => Ok(Value::Number(Number::Int(*value))),
        Value::Number(Number::Float(value)) => Ok(Value::Number(Number::Float(value.ceil()))),
        _ => Err(InterpreterError::TypeMismatch(
            "ceil() expects a number".to_string(),
        )),
    }
}

fn sqrt(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "sqrt")?;
    match &args[0] {
        Value::Number(number) => {
            let value = number.to_float();
            if value < 0.0 {
                return Err(InterpreterError::InvalidOperation(
                    "sqrt() requires a non-negative number".to_string(),
                ));
            }
            Ok(Value::Number(Number::Float(value.sqrt())))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "sqrt() expects a number".to_string(),
        )),
    }
}

fn min(args: Vec<Value>) -> Result<Value, InterpreterError> {
    min_max(args, "min", true)
}

fn max(args: Vec<Value>) -> Result<Value, InterpreterError> {
    min_max(args, "max", false)
}

fn min_max(args: Vec<Value>, name: &str, choose_min: bool) -> Result<Value, InterpreterError> {
    check_arity(&args, 2, name)?;
    let (Value::Number(a), Value::Number(b)) = (&args[0], &args[1]) else {
        return Err(InterpreterError::TypeMismatch(format!(
            "{name}() expects two numbers"
        )));
    };
    let select_a = match (a, b) {
        (Number::Int(x), Number::Int(y)) => {
            if choose_min {
                x <= y
            } else {
                x >= y
            }
        }
        _ => {
            let (x, y) = (a.to_float(), b.to_float());
            if choose_min { x <= y } else { x >= y }
        }
    };
    Ok(if select_a {
        args[0].clone()
    } else {
        args[1].clone()
    })
}

fn trim(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "trim")?;
    match &args[0] {
        Value::String(text) => Ok(Value::String(text.trim().to_string())),
        _ => Err(InterpreterError::TypeMismatch(
            "trim() expects a string".to_string(),
        )),
    }
}

fn upper(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "upper")?;
    match &args[0] {
        Value::String(text) => Ok(Value::String(text.to_uppercase())),
        _ => Err(InterpreterError::TypeMismatch(
            "upper() expects a string".to_string(),
        )),
    }
}

fn lower(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "lower")?;
    match &args[0] {
        Value::String(text) => Ok(Value::String(text.to_lowercase())),
        _ => Err(InterpreterError::TypeMismatch(
            "lower() expects a string".to_string(),
        )),
    }
}

fn replace(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 3, "replace")?;
    match args.as_slice() {
        [Value::String(text), Value::String(old), Value::String(new)] => {
            if old.is_empty() {
                return Err(InterpreterError::InvalidOperation(
                    "replace() search string must not be empty".to_string(),
                ));
            }
            Ok(Value::String(text.replace(old.as_str(), new)))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "replace() expects three strings".to_string(),
        )),
    }
}

fn contains(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 2, "contains")?;
    match (&args[0], &args[1]) {
        (Value::String(text), Value::String(needle)) => {
            Ok(Value::Boolean(text.contains(needle.as_str())))
        }
        (Value::Array(array), needle) => {
            let found = array.borrow().iter().any(|item| item == needle);
            Ok(Value::Boolean(found))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "contains() expects a string and substring or an array and item".to_string(),
        )),
    }
}

fn reverse(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "reverse")?;
    match &args[0] {
        Value::String(text) => Ok(Value::String(text.chars().rev().collect())),
        Value::Array(array) => {
            let reversed: Vec<Value> = array.borrow().iter().rev().cloned().collect();
            Ok(Value::Array(Rc::new(RefCell::new(reversed))))
        }
        _ => Err(InterpreterError::TypeMismatch(
            "reverse() expects a string or array".to_string(),
        )),
    }
}

fn map(
    args: Vec<Value>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    check_arity(&args, 2, "map")?;
    let (Value::Array(array), Value::Function(function)) = (&args[0], &args[1]) else {
        return Err(InterpreterError::TypeMismatch(
            "map() expects an array and a function".to_string(),
        ));
    };
    let items = array.borrow().clone();
    let mut results = Vec::with_capacity(items.len());
    for item in items {
        results.push(function.call(vec![item], env, ctx)?);
    }
    Ok(Value::Array(Rc::new(RefCell::new(results))))
}

fn filter(
    args: Vec<Value>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    check_arity(&args, 2, "filter")?;
    let (Value::Array(array), Value::Function(function)) = (&args[0], &args[1]) else {
        return Err(InterpreterError::TypeMismatch(
            "filter() expects an array and a function".to_string(),
        ));
    };
    let items = array.borrow().clone();
    let mut results = Vec::new();
    for item in items {
        let keep = function.call(vec![item.clone()], env, ctx)?;
        if keep.is_truthy() {
            results.push(item);
        }
    }
    Ok(Value::Array(Rc::new(RefCell::new(results))))
}

fn reduce(
    args: Vec<Value>,
    env: &Rc<RefCell<Environment>>,
    ctx: &mut EvalContext,
) -> Result<Value, InterpreterError> {
    check_arity(&args, 3, "reduce")?;
    let (Value::Array(array), Value::Function(function), initial) = (&args[0], &args[1], &args[2])
    else {
        return Err(InterpreterError::TypeMismatch(
            "reduce() expects an array, a function and an initial value".to_string(),
        ));
    };
    let items = array.borrow().clone();
    let mut accumulator = initial.clone();
    for item in items {
        accumulator = function.call(vec![accumulator, item], env, ctx)?;
    }
    Ok(accumulator)
}

fn sort(args: Vec<Value>) -> Result<Value, InterpreterError> {
    check_arity(&args, 1, "sort")?;
    let Value::Array(array) = &args[0] else {
        return Err(InterpreterError::TypeMismatch(
            "sort() expects an array of numbers or strings".to_string(),
        ));
    };
    let items = array.borrow().clone();
    if items.is_empty() {
        return Ok(Value::Array(Rc::new(RefCell::new(items))));
    }
    let mut sorted = items.clone();
    if items.iter().all(|item| matches!(item, Value::Number(_))) {
        sorted.sort_by(|a, b| match (a, b) {
            (Value::Number(x), Value::Number(y)) => {
                x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
            }
            _ => std::cmp::Ordering::Equal,
        });
    } else if items.iter().all(|item| matches!(item, Value::String(_))) {
        sorted.sort_by(|a, b| match (a, b) {
            (Value::String(x), Value::String(y)) => x.cmp(y),
            _ => std::cmp::Ordering::Equal,
        });
    } else {
        return Err(InterpreterError::TypeMismatch(
            "sort() expects an array of numbers or strings".to_string(),
        ));
    }
    Ok(Value::Array(Rc::new(RefCell::new(sorted))))
}

fn script_args(args: Vec<Value>, ctx: &EvalContext) -> Result<Value, InterpreterError> {
    check_arity(&args, 0, "args")?;
    let values: Vec<Value> = ctx
        .script_args
        .iter()
        .map(|argument| Value::String(argument.clone()))
        .collect();
    Ok(Value::Array(Rc::new(RefCell::new(values))))
}

impl Fun for BuiltinFunction {
    fn call(
        &self,
        args: Vec<Value>,
        env: &Rc<RefCell<Environment>>,
        ctx: &mut EvalContext,
    ) -> Result<Value, InterpreterError> {
        match self {
            BuiltinFunction::Print => print(args),
            BuiltinFunction::Input => input(args),
            BuiltinFunction::Push => push(args),
            BuiltinFunction::Pop => pop(args),
            BuiltinFunction::Int => int(args),
            BuiltinFunction::Float => float(args),
            BuiltinFunction::String => string(args),
            BuiltinFunction::Len => len(args),
            BuiltinFunction::Type => type_of(args),
            BuiltinFunction::Random => random(args),
            BuiltinFunction::Time => time(args),
            BuiltinFunction::Slice => slice(args),
            BuiltinFunction::Split => split(args),
            BuiltinFunction::Join => join(args),
            BuiltinFunction::Keys => keys(args),
            BuiltinFunction::Abs => abs(args),
            BuiltinFunction::Floor => floor(args),
            BuiltinFunction::Ceil => ceil(args),
            BuiltinFunction::Sqrt => sqrt(args),
            BuiltinFunction::Min => min(args),
            BuiltinFunction::Max => max(args),
            BuiltinFunction::Args => script_args(args, ctx),
            BuiltinFunction::Trim => trim(args),
            BuiltinFunction::Upper => upper(args),
            BuiltinFunction::Lower => lower(args),
            BuiltinFunction::Replace => replace(args),
            BuiltinFunction::Contains => contains(args),
            BuiltinFunction::Reverse => reverse(args),
            BuiltinFunction::Map => map(args, env, ctx),
            BuiltinFunction::Filter => filter(args, env, ctx),
            BuiltinFunction::Reduce => reduce(args, env, ctx),
            BuiltinFunction::Sort => sort(args),
        }
    }
}
