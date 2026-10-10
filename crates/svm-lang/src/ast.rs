use crate::error::Pos;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Bytes,
    /// Only valid as the parameter type of an `extern` function.
    Any,
    Void,
    /// The type of the `nil` literal; assignable to any reference type.
    Nil,
    Array(Box<Ty>),
    Struct(String),
}

impl Ty {
    pub fn is_ref(&self) -> bool {
        matches!(self, Ty::Str | Ty::Bytes | Ty::Array(_) | Ty::Struct(_))
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int => write!(f, "int"),
            Ty::Float => write!(f, "float"),
            Ty::Bool => write!(f, "bool"),
            Ty::Str => write!(f, "str"),
            Ty::Bytes => write!(f, "bytes"),
            Ty::Any => write!(f, "any"),
            Ty::Void => write!(f, "void"),
            Ty::Nil => write!(f, "nil"),
            Ty::Array(t) => write!(f, "[{t}]"),
            Ty::Struct(n) => write!(f, "{n}"),
        }
    }
}

