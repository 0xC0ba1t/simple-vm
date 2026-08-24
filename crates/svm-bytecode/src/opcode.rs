//! The instruction set.
//!
//! Every instruction is one 32-bit little-endian word:
//!
//! ```text
//!  31      24 23      16 15       8 7        0
//! +----------+----------+----------+----------+
//! |    C     |    B     |    A     |  opcode  |   (ABC)
//! +----------+----------+----------+----------+
//! |        Bx / sBx     |    A     |  opcode  |   (ABx / AsBx)
//! +---------------------+----------+----------+
//! ```
//!
//! `A`, `B`, `C` are 8-bit operands (usually register numbers); `Bx` is a
//! 16-bit unsigned operand and `sBx` the same bits as a signed value.

