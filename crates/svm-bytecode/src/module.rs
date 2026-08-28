//! In-memory module representation and its binary (de)serialization.
//!
//! Binary layout (all integers little-endian):
//!
//! ```text
//! magic    "SVM\0"
//! version  u16
//! sections *  { id: u8, len: u32, payload: [u8; len] }
//! ```
//!
//! Section ids: 1 constants, 2 imports, 3 functions, 4 exports, 5 globals,
//! 6 start. Unknown sections are skipped, so the format can grow.

use crate::instr::Instr;
use std::fmt;

pub const MAGIC: [u8; 4] = *b"SVM\0";
pub const FORMAT_VERSION: u16 = 1;

const SEC_CONSTS: u8 = 1;
const SEC_IMPORTS: u8 = 2;
const SEC_FUNCS: u8 = 3;
const SEC_EXPORTS: u8 = 4;
const SEC_GLOBALS: u8 = 5;
const SEC_START: u8 = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Int(i64),
    Float(f64),
    Str(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub nparams: u8,
    /// Registers in the frame (1..=256). Parameters occupy `r0..nparams`.
    pub nregs: u16,
    pub code: Vec<Instr>,
}

/// A host function the module expects the runtime to provide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub module: String,
    pub name: String,
    pub nparams: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    pub func: u32,
}

