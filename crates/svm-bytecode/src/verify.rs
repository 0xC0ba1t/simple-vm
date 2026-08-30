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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "verification failed")?;
        if let Some(n) = &self.function {
            write!(f, " in `{n}`")?;
        }
        if let Some(pc) = self.pc {
            write!(f, " at pc {pc}")?;
        }
        write!(f, ": {}", self.msg)
    }
}
impl std::error::Error for VerifyError {}

fn err<T>(function: Option<&str>, pc: Option<usize>, msg: impl Into<String>) -> Result<T, VerifyError> {
    Err(VerifyError { function: function.map(str::to_owned), pc, msg: msg.into() })
}

pub fn verify(m: &Module) -> Result<(), VerifyError> {
    if m.functions.len() > u16::MAX as usize + 1 {
        return err(None, None, "too many functions");
    }
    for (i, e) in m.exports.iter().enumerate() {
        if e.func as usize >= m.functions.len() {
            return err(None, None, format!("export `{}` refers to missing function {}", e.name, e.func));
        }
        if m.exports[..i].iter().any(|o| o.name == e.name) {
            return err(None, None, format!("duplicate export `{}`", e.name));
        }
    }
    if let Some(s) = m.start {
        match m.functions.get(s as usize) {
            None => return err(None, None, "start function does not exist"),
            Some(f) if f.nparams != 0 => return err(None, None, "start function must take no parameters"),
            _ => {}
        }
    }
    for f in 0..m.functions.len() {
        verify_function(m, f)?;
    }
    Ok(())
}

