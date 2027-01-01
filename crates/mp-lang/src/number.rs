use std::{
    cmp::Ordering,
    fmt::{self, Display},
    ops::{Add, Div, Mul, Neg, Rem, Sub},
    str::FromStr,
};

/// Numeric value shared by the lexer, the parser and the runtime.
///
/// Mixing `Int` and `Float` promotes the result to `Float`, so arithmetic and
/// comparisons never panic just because the two operands have different numeric
/// representations.
#[derive(Debug, Clone)]
pub enum Number {
    Int(i128),
    Float(f64),
}

impl Number {
    pub fn to_int(&self) -> i128 {
        match self {
            Number::Int(i) => *i,
            Number::Float(f) => *f as i128,
        }
    }

    pub fn to_float(&self) -> f64 {
        match self {
            Number::Int(i) => *i as f64,
            Number::Float(f) => *f,
        }
    }

    pub fn to_bool(&self) -> bool {
        match self {
            Number::Int(i) => *i != 0,
            Number::Float(f) => *f != 0.0,
        }
    }

    pub fn is_int(&self) -> bool {
        matches!(self, Number::Int(_))
    }

    pub fn is_zero(&self) -> bool {
        match self {
            Number::Int(i) => *i == 0,
            Number::Float(f) => *f == 0.0,
        }
    }
}

impl Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Number::Int(i) => write!(f, "{i}"),
            Number::Float(fl) => write!(f, "{fl:?}"),
        }
    }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Number::Int(a), Number::Int(b)) => a == b,
            (Number::Float(a), Number::Float(b)) => a == b,
            (Number::Int(a), Number::Float(b)) => (*a as f64) == *b,
            (Number::Float(a), Number::Int(b)) => *a == (*b as f64),
        }
    }
}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        match (self, other) {
            (Number::Int(a), Number::Int(b)) => a.partial_cmp(b),
            (Number::Float(a), Number::Float(b)) => a.partial_cmp(b),
            (Number::Int(a), Number::Float(b)) => (*a as f64).partial_cmp(b),
            (Number::Float(a), Number::Int(b)) => a.partial_cmp(&(*b as f64)),
        }
    }
}

/// Promote both operands to `f64` for mixed arithmetic.
fn as_f64_pair(a: &Number, b: &Number) -> (f64, f64) {
    (a.to_float(), b.to_float())
}

// The trait implementations are convenience wrappers; the interpreter performs
// checked arithmetic itself so that overflow and division by zero become
// runtime errors instead of panics.
impl Add for Number {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        match (&self, &other) {
            (Number::Int(a), Number::Int(b)) => Number::Int(a.wrapping_add(*b)),
            _ => {
                let (a, b) = as_f64_pair(&self, &other);
                Number::Float(a + b)
            }
        }
    }
}

impl Sub for Number {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        match (&self, &other) {
            (Number::Int(a), Number::Int(b)) => Number::Int(a.wrapping_sub(*b)),
            _ => {
                let (a, b) = as_f64_pair(&self, &other);
                Number::Float(a - b)
            }
        }
    }
}

impl Mul for Number {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        match (&self, &other) {
            (Number::Int(a), Number::Int(b)) => Number::Int(a.wrapping_mul(*b)),
            _ => {
                let (a, b) = as_f64_pair(&self, &other);
                Number::Float(a * b)
            }
        }
    }
}

impl Div for Number {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        match (&self, &other) {
            (Number::Int(a), Number::Int(b)) => Number::Int(a.wrapping_div(*b)),
            _ => {
                let (a, b) = as_f64_pair(&self, &other);
                Number::Float(a / b)
            }
        }
    }
}

impl Rem for Number {
    type Output = Self;

    fn rem(self, other: Self) -> Self {
        match (&self, &other) {
            (Number::Int(a), Number::Int(b)) => Number::Int(a.wrapping_rem(*b)),
            _ => {
                let (a, b) = as_f64_pair(&self, &other);
                Number::Float(a % b)
            }
        }
    }
}

impl Neg for Number {
    type Output = Self;

    fn neg(self) -> Self {
        match self {
            Number::Int(i) => Number::Int(-i),
            Number::Float(f) => Number::Float(-f),
        }
    }
}

impl Neg for &Number {
    type Output = Number;

    fn neg(self) -> Number {
        -self.clone()
    }
}

impl From<i128> for Number {
    fn from(i: i128) -> Self {
        Number::Int(i)
    }
}

impl From<f64> for Number {
    fn from(f: f64) -> Self {
        Number::Float(f)
    }
}

impl From<Number> for i128 {
    fn from(n: Number) -> Self {
        n.to_int()
    }
}

impl From<Number> for f64 {
    fn from(n: Number) -> Self {
        n.to_float()
    }
}

impl FromStr for Number {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(i) = s.parse::<i128>() {
            return Ok(Number::Int(i));
        }
        match s.parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(Number::Float(f)),
            _ => Err(()),
        }
    }
}
