use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::{
    parser::Expr,
    runtime::environment::{
        function::Function,
        value::{EnvironmentValue, StructDef},
    },
    runtime::error::InterpreterError,
};

pub mod function;
pub mod value;

pub use function::{BuiltinFunction, UserFunction};
pub use value::Value;

/// The execution environment storing variables, functions and structs.
#[derive(Debug, Clone)]
pub struct Environment {
    parent: Option<Rc<RefCell<Environment>>>,
    locals: HashMap<String, EnvironmentValue>,
}

impl Environment {
    pub fn new_root() -> Self {
        let mut locals = HashMap::new();
        for builtin in BuiltinFunction::ALL {
            locals.insert(
                builtin.name().to_string(),
                EnvironmentValue::Function(Function::Builtin(*builtin)),
            );
        }
        Self {
            locals,
            parent: None,
        }
    }

    pub fn new_child(parent: Rc<RefCell<Environment>>) -> Self {
        Self {
            locals: HashMap::new(),
            parent: Some(parent),
        }
    }

    pub fn define(&mut self, name: String, value: Value) -> Result<(), InterpreterError> {
        if self.locals.contains_key(&name) {
            return Err(InterpreterError::RedefinedVariable(name));
        }
        self.locals.insert(name, EnvironmentValue::Variable(value));
        Ok(())
    }

    /// Assign to an existing variable in this scope or an enclosing scope.
    ///
    /// Assigning to an undefined name is an error; assign to a function or
    /// struct name is an error as well.
    pub fn assign(&mut self, name: &str, value: Value) -> Result<(), InterpreterError> {
        match self.locals.get_mut(name) {
            Some(EnvironmentValue::Variable(slot)) => {
                *slot = value;
                Ok(())
            }
            Some(EnvironmentValue::Function(_)) | Some(EnvironmentValue::Struct(_)) => {
                Err(InterpreterError::InvalidOperation(format!(
                    "Cannot assign to function or struct '{name}'"
                )))
            }
            None => match &self.parent {
                Some(parent) => parent.borrow_mut().assign(name, value),
                None => Err(InterpreterError::UndefinedVariable(name.to_string())),
            },
        }
    }

    pub fn define_function(
        &mut self,
        name: String,
        params: Vec<String>,
        body: Expr,
        closure: Rc<RefCell<Environment>>,
    ) -> Result<(), InterpreterError> {
        if self.locals.contains_key(&name) {
            return Err(InterpreterError::RedefinedVariable(name));
        }
        self.locals.insert(
            name.clone(),
            EnvironmentValue::Function(Function::User(UserFunction {
                name: Some(name.into_boxed_str()),
                params,
                body: Box::new(body),
                closure,
            })),
        );
        Ok(())
    }

    pub fn define_struct(
        &mut self,
        name: String,
        fields: Vec<(String, Option<Expr>)>,
        closure: Rc<RefCell<Environment>>,
    ) -> Result<(), InterpreterError> {
        if self.locals.contains_key(&name) {
            return Err(InterpreterError::RedefinedVariable(name));
        }
        self.locals.insert(
            name.clone(),
            EnvironmentValue::Struct(StructDef {
                name,
                fields,
                closure,
            }),
        );
        Ok(())
    }

    /// Look up any binding, walking enclosing scopes.
    pub fn get(&self, name: &str) -> Option<EnvironmentValue> {
        match self.locals.get(name) {
            Some(value) => Some(value.clone()),
            None => self
                .parent
                .as_ref()
                .and_then(|parent| parent.borrow().get(name)),
        }
    }

    pub fn get_struct(&self, name: &str) -> Option<StructDef> {
        match self.get(name) {
            Some(EnvironmentValue::Struct(def)) => Some(def),
            _ => None,
        }
    }

    /// Look up a value; functions are first-class values too.
    /// Values defined directly in this scope, excluding builtins. Used when a
    /// module finishes executing to build its exported object.
    pub fn exported_values(&self) -> Vec<(String, Value)> {
        let mut exports = Vec::new();
        for (name, value) in &self.locals {
            if BuiltinFunction::ALL
                .iter()
                .any(|builtin| builtin.name() == name)
            {
                continue;
            }
            let exported = match value {
                EnvironmentValue::Variable(value) => value.clone(),
                EnvironmentValue::Function(function) => Value::Function(function.clone()),
                EnvironmentValue::Struct(def) => Value::Function(Function::Struct(def.clone())),
            };
            exports.push((name.clone(), exported));
        }
        exports.sort_by(|a, b| a.0.cmp(&b.0));
        exports
    }

    pub fn get_value(&self, name: &str) -> Option<Value> {
        match self.get(name) {
            Some(EnvironmentValue::Variable(value)) => Some(value),
            Some(EnvironmentValue::Function(function)) => Some(Value::Function(function)),
            Some(EnvironmentValue::Struct(def)) => Some(Value::Function(Function::Struct(def))),
            None => None,
        }
    }

    pub fn get_function_recursive(&self, name: &str) -> Option<Function> {
        match self.get(name) {
            Some(EnvironmentValue::Function(function)) => Some(function),
            _ => None,
        }
    }
}
