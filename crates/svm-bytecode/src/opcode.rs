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

/// Operand layout of an instruction. This drives the assembler,
/// disassembler and verifier, so adding an opcode only needs one table row.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Format {
    /// no operands
    None,
    /// `a` register
    R,
    /// `a`, `b` registers
    RR,
    /// `a`, `b`, `c` registers
    RRR,
    /// `a`, `b` registers, `c` 8-bit immediate
    RRI,
    /// `a` register, `b` 8-bit immediate
    RI,
    /// `a` register, `bx` constant-pool index
    RK,
    /// `a` register, `sbx` signed 16-bit immediate
    RS,
    /// `sbx` relative jump offset
    J,
    /// `a` register, `sbx` relative jump offset
    RJ,
    /// `a` register, `bx` function index
    RF,
    /// `a` register, `bx` import index
    RH,
    /// `a` register, `bx` global index
    RG,
    /// `a` register, `bx` raw 16-bit count
    RN,
}

macro_rules! define_ops {
    ($($(#[$doc:meta])* $name:ident $mn:literal $fmt:ident;)*) => {
        /// An opcode.
        #[repr(u8)]
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
        pub enum Op { $($(#[$doc])* $name,)* }

        impl Op {
            /// Every opcode, indexed by its numeric value.
            pub const ALL: &'static [Op] = &[$(Op::$name,)*];

            pub fn from_u8(b: u8) -> Option<Op> { Self::ALL.get(b as usize).copied() }

            pub fn mnemonic(self) -> &'static str {
                match self { $(Op::$name => $mn,)* }
            }

            pub fn format(self) -> Format {
                match self { $(Op::$name => Format::$fmt,)* }
            }

            pub fn from_mnemonic(s: &str) -> Option<Op> {
                match s { $($mn => Some(Op::$name),)* _ => None }
            }
        }
    };
}

define_ops! {
    // ---- control / misc ----
    /// do nothing
    Nop "nop" None;
    /// stop the whole VM, result nil
    Halt "halt" None;
    /// always traps
    Unreachable "unreachable" None;

}
