//! Instruction set, bytecode container format and static verifier.
//!
//! This crate has no knowledge of how code is executed; it only defines what
//! a valid program *is*.

mod instr;
mod module;
mod opcode;
mod verify;

pub use instr::Instr;
pub use module::{Const, Export, FormatError, Function, Import, Module, FORMAT_VERSION, MAGIC};
pub use opcode::{Format, Op};
pub use verify::{verify, VerifyError};
