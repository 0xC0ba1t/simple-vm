//! Static bytecode verifier.
//!
//! A module that passes verification can never make the interpreter index
//! outside a register window, constant pool, function table, import table or
//! global table, jump outside its function, or fall off the end of a
//! function. Type errors (e.g. adding a string) are still caught dynamically.

use crate::module::Module;
use crate::opcode::{Format, Op};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub function: Option<String>,
    pub pc: Option<usize>,
    pub msg: String,
}

impl fmt::Display for VerifyError {
}
