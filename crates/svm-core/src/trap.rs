use std::fmt;
use svm_memory::MemError;

/// A runtime fault. Traps abort execution but never corrupt the host.
#[derive(Debug, Clone, PartialEq)]
pub enum Trap {
    DivideByZero,
    TypeMismatch(&'static str),
    OutOfBounds { index: i64, len: usize },
    NegativeSize,
    StackOverflow,
    OutOfMemory,
    BadHandle,
    Unreachable,
    FuelExhausted,
    InvalidCall(String),
    /// Raised by a host function.
    Host(String),
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trap::DivideByZero => write!(f, "integer divide by zero"),
            Trap::TypeMismatch(m) => write!(f, "type mismatch: expected {m}"),
            Trap::OutOfBounds { index, len } => write!(f, "index {index} out of bounds (length {len})"),
            Trap::NegativeSize => write!(f, "negative size"),
            Trap::StackOverflow => write!(f, "stack overflow"),
            Trap::OutOfMemory => write!(f, "out of memory"),
            Trap::BadHandle => write!(f, "dangling heap handle"),
            Trap::Unreachable => write!(f, "unreachable executed"),
            Trap::FuelExhausted => write!(f, "fuel exhausted"),
            Trap::InvalidCall(m) => write!(f, "invalid call: {m}"),
            Trap::Host(m) => write!(f, "host error: {m}"),
        }
    }
}
impl std::error::Error for Trap {}

impl From<MemError> for Trap {
    fn from(e: MemError) -> Trap {
        match e {
            MemError::OutOfMemory => Trap::OutOfMemory,
            MemError::BadHandle => Trap::BadHandle,
            MemError::WrongKind(k) => Trap::TypeMismatch(k),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEntry {
    pub function: String,
    pub pc: usize,
}

/// A trap plus the call stack at the moment it happened (innermost first).
#[derive(Debug, Clone, PartialEq)]
pub struct VmError {
    pub trap: Trap,
    pub trace: Vec<TraceEntry>,
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "trap: {}", self.trap)?;
        for t in &self.trace {
            write!(f, "\n    at {} (pc {})", t.function, t.pc)?;
        }
        Ok(())
    }
}
impl std::error::Error for VmError {}

impl From<Trap> for VmError {
    fn from(trap: Trap) -> VmError {
        VmError { trap, trace: Vec::new() }
    }
}
