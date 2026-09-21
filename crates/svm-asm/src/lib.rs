//! Text assembler and disassembler for SVM bytecode.
//!
//! ```text
//! ; comment
//! .import println env.println 1      ; alias  module.name  nparams
//! .global counter
//! .func fib 1 4 export               ; name nparams nregs [export]
//!     loadi r1, 2
//!     lt    r2, r0, r1
//!     jf    r2, recurse              ; labels are function-local
//!     ret   r0
//! recurse:
//!     ...
//! .end
//! .start main
//! ```
//!
//! `loadk` takes an inline literal (`42`, `0x2a`, `3.14`, `"text"`); the
//! assembler builds the constant pool.

mod disasm;
mod lexer;

pub use disasm::disassemble;

use lexer::{parse_int, split_operands, strip_comment};
use std::collections::HashMap;
use std::fmt;
use svm_bytecode::{Const, Export, Format, Function, Import, Instr, Module, Op};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsmError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for AsmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}
impl std::error::Error for AsmError {}

fn e<T>(line: usize, msg: impl Into<String>) -> Result<T, AsmError> {
    Err(AsmError { line, msg: msg.into() })
}

struct FuncDecl {
    name: String,
    nparams: u8,
    nregs: u16,
    export: bool,
}

enum Pending {
    Done(Instr),
    Jump { op: Op, a: u8, label: String },
}

struct Builder {
    consts: Vec<Const>,
}

impl Builder {
    fn constant(&mut self, line: usize, lit: &str) -> Result<u16, AsmError> {
        let c = lexer::parse_literal(lit).map_err(|m| AsmError { line, msg: m })?;
        let idx = match self.consts.iter().position(|x| match (x, &c) {
            (Const::Float(a), Const::Float(b)) => a.to_bits() == b.to_bits(),
            _ => *x == c,
        }) {
            Some(i) => i,
            None => {
                self.consts.push(c);
                self.consts.len() - 1
            }
        };
        u16::try_from(idx).or_else(|_| e(line, "constant pool is full (65536 entries)"))
    }
}

