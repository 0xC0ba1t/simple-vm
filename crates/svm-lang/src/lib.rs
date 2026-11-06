//! Svl: a small statically typed language that compiles to SVM bytecode.
//!
//! ```text
//! struct Point { x: int, y: int }
//!
//! fn fib(n: int) -> int {
//!     if n < 2 { return n; }
//!     return fib(n - 1) + fib(n - 2);
//! }
//!
//! fn main() {
//!     println("fib(20) = " + to_str(fib(20)));
//! }
//! ```
//!
//! Pipeline: [`lexer`] -> [`parser`] -> [`codegen`] (type check + register
//! allocation) -> `svm_bytecode::Module`.

mod ast;
mod codegen;
mod error;
mod lexer;
mod parser;

pub use error::{CompileError, Pos};
use svm_bytecode::Module;

/// Compile Svl source into a verified-shape bytecode module.
///
/// The module has a synthesized `__start` function (it initialises globals
/// and then calls `main`) and exports `main` plus every `pub fn`.
pub fn compile(src: &str) -> Result<Module, CompileError> {
    let toks = lexer::lex(src)?;
    let items = parser::parse(toks)?;
    codegen::compile(&items)
}
