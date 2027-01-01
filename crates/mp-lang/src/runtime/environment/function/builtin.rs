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

impl Fun for BuiltinFunction {
    fn call(
        &self,
        args: Vec<Value>,
        _env: &Rc<RefCell<Environment>>,
        _ctx: &mut EvalContext,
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
        }
    }
}
