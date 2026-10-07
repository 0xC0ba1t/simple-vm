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
