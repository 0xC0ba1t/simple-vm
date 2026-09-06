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

