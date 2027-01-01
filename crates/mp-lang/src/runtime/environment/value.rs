use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt,
    rc::Rc,
};

pub use crate::number::Number;

use crate::parser::Expr;
use crate::runtime::environment::{Environment, function::Function};

#[derive(Debug, Clone)]
pub enum EnvironmentValue {
    Variable(Value),
    Function(Function),
    Struct(StructDef),
}

/// Struct definition. Default value expressions are evaluated at instantiation
/// time in the defining environment, so each instance gets fresh values.
#[derive(Debug, Clone)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<(String, Option<Expr>)>,
    pub closure: Rc<RefCell<Environment>>,
}

impl fmt::Display for StructDef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "struct {} {{ ", self.name)?;
        for (i, (field_name, default_value)) in self.fields.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{field_name}")?;
            if default_value.is_some() {
                write!(f, " = <expr>")?;
            }
        }
        write!(f, " }}")
    }
}

/// Insertion-ordered associative map used by objects and struct instances so
/// that `print` and debugging output is deterministic.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ObjectData {
    entries: Vec<(String, Value)>,
}

impl ObjectData {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }

    pub fn insert(&mut self, key: String, value: Value) {
        if let Some((_, slot)) = self.entries.iter_mut().find(|(k, _)| *k == key) {
            *slot = value;
        } else {
            self.entries.push((key, value));
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }
}

/// Runtime values.
///
/// Arrays, objects and struct instances are shared, mutable references
/// (`Rc<RefCell<...>>`) so that `push`, index assignment and property
/// assignment all mutate the same value that variables hold. Functions are
/// first-class values as well.
#[derive(Debug, Clone)]
pub enum Value {
    Number(Number),
    Boolean(bool),
    String(String),
    Array(Rc<RefCell<Vec<Value>>>),
    Object(Rc<RefCell<ObjectData>>),
    StructInstance {
        name: String,
        fields: Rc<RefCell<ObjectData>>,
    },
    Function(Function),
    Nil,
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        let mut seen = HashSet::new();
        values_equal(self, other, &mut seen)
    }
}

fn values_equal(a: &Value, b: &Value, seen: &mut HashSet<(usize, usize)>) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::Boolean(x), Value::Boolean(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Nil, Value::Nil) => true,
        (Value::Function(x), Value::Function(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            let key = (Rc::as_ptr(x) as usize, Rc::as_ptr(y) as usize);
            if !seen.insert(key) {
                return true;
            }
            let (x, y) = (x.borrow(), y.borrow());
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(a, b)| values_equal(a, b, seen))
        }
        (Value::Object(x), Value::Object(y)) => {
            let key = (Rc::as_ptr(x) as usize, Rc::as_ptr(y) as usize);
            if !seen.insert(key) {
                return true;
            }
            object_equal(&x.borrow(), &y.borrow(), seen)
        }
        (
            Value::StructInstance {
                name: n1,
                fields: f1,
            },
            Value::StructInstance {
                name: n2,
                fields: f2,
            },
        ) => {
            if n1 != n2 {
                return false;
            }
            let key = (Rc::as_ptr(f1) as usize, Rc::as_ptr(f2) as usize);
            if !seen.insert(key) {
                return true;
            }
            object_equal(&f1.borrow(), &f2.borrow(), seen)
        }
        _ => false,
    }
}

fn object_equal(a: &ObjectData, b: &ObjectData, seen: &mut HashSet<(usize, usize)>) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|(key, value)| {
        b.get(key)
            .map(|other| values_equal(value, other, seen))
            .unwrap_or(false)
    })
}

impl Value {
    /// MP truthiness used by conditions, `!`, `&&` and `||`.
    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Boolean(b) => *b,
            Value::Nil => false,
            Value::Number(n) => n.to_bool(),
            Value::String(s) => !s.is_empty(),
            Value::Array(a) => !a.borrow().is_empty(),
            Value::Object(o) => !o.borrow().is_empty(),
            Value::StructInstance { .. } => true,
            Value::Function(_) => true,
        }
    }

    /// Deep copy shared containers. Used when copying mutable structures so
    /// two independent values never share the same underlying container.
    pub fn deep_clone(&self) -> Self {
        let mut seen: HashMap<usize, Value> = HashMap::new();
        self.deep_clone_inner(&mut seen)
    }

    fn deep_clone_inner(&self, seen: &mut HashMap<usize, Value>) -> Self {
        match self {
            Value::Array(a) => {
                let key = Rc::as_ptr(a) as usize;
                if let Some(existing) = seen.get(&key) {
                    return existing.clone();
                }
                let copy = Rc::new(RefCell::new(Vec::new()));
                seen.insert(key, Value::Array(copy.clone()));
                let items: Vec<Value> = a
                    .borrow()
                    .iter()
                    .map(|v| v.deep_clone_inner(seen))
                    .collect();
                *copy.borrow_mut() = items;
                Value::Array(copy)
            }
            Value::Object(o) => {
                let key = Rc::as_ptr(o) as usize;
                if let Some(existing) = seen.get(&key) {
                    return existing.clone();
                }
                let copy = Rc::new(RefCell::new(ObjectData::new()));
                seen.insert(key, Value::Object(copy.clone()));
                let entries: Vec<(String, Value)> = o
                    .borrow()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.deep_clone_inner(seen)))
                    .collect();
                let mut data = ObjectData::new();
                for (k, v) in entries {
                    data.insert(k, v);
                }
                *copy.borrow_mut() = data;
                Value::Object(copy)
            }
            Value::StructInstance { name, fields } => {
                let key = Rc::as_ptr(fields) as usize;
                if let Some(existing) = seen.get(&key) {
                    return existing.clone();
                }
                let copy = Rc::new(RefCell::new(ObjectData::new()));
                seen.insert(
                    key,
                    Value::StructInstance {
                        name: name.clone(),
                        fields: copy.clone(),
                    },
                );
                let entries: Vec<(String, Value)> = fields
                    .borrow()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.deep_clone_inner(seen)))
                    .collect();
                let mut data = ObjectData::new();
                for (k, v) in entries {
                    data.insert(k, v);
                }
                *copy.borrow_mut() = data;
                Value::StructInstance {
                    name: name.clone(),
                    fields: copy,
                }
            }
            other => other.clone(),
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut visiting = HashSet::new();
        self.fmt_with_visiting(f, &mut visiting)
    }
}

impl Value {
    fn fmt_with_visiting(
        &self,
        f: &mut fmt::Formatter,
        visiting: &mut HashSet<usize>,
    ) -> fmt::Result {
        match self {
            Value::Number(n) => write!(f, "{n}"),
            Value::Boolean(b) => write!(f, "{b}"),
            Value::String(s) => write!(f, "{s}"),
            Value::Array(v) => {
                let key = Rc::as_ptr(v) as usize;
                if !visiting.insert(key) {
                    return write!(f, "[<cycle>]");
                }
                let v = v.borrow();
                write!(f, "[")?;
                for (i, item) in v.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    item.fmt_with_visiting(f, visiting)?;
                }
                write!(f, "]")?;
                visiting.remove(&key);
                Ok(())
            }
            Value::Object(o) => {
                let key = Rc::as_ptr(o) as usize;
                if !visiting.insert(key) {
                    return write!(f, "{{<cycle>}}");
                }
                write!(f, "{{")?;
                for (i, (k, v)) in o.borrow().iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: ")?;
                    v.fmt_with_visiting(f, visiting)?;
                }
                write!(f, "}}")?;
                visiting.remove(&key);
                Ok(())
            }
            Value::StructInstance { name, fields } => {
                let key = Rc::as_ptr(fields) as usize;
                if !visiting.insert(key) {
                    return write!(f, "{name} {{ <cycle> }}");
                }
                write!(f, "{name} {{ ")?;
                for (i, (k, v)) in fields.borrow().iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{k}: ")?;
                    v.fmt_with_visiting(f, visiting)?;
                }
                write!(f, " }}")?;
                visiting.remove(&key);
                Ok(())
            }
            Value::Function(_) => write!(f, "<function>"),
            Value::Nil => write!(f, "nil"),
        }
    }
}
