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
