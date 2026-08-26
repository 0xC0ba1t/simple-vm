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

    // ---- moves & constants ----
    /// ra = rb
    Move "move" RR;
    /// ra = constants[bx]
    LoadK "loadk" RK;
    /// ra = sbx (integer)
    LoadI "loadi" RS;
    /// ra = nil
    LoadNil "loadnil" R;

    // ---- integer arithmetic (wrapping, 64-bit) ----
    Add "add" RRR;
    Sub "sub" RRR;
    Mul "mul" RRR;
    /// traps on division by zero
    Div "div" RRR;
    /// traps on division by zero
    Rem "rem" RRR;
    And "and" RRR;
    Or "or" RRR;
    Xor "xor" RRR;
    /// shift amounts are masked to 6 bits
    Shl "shl" RRR;
    /// arithmetic shift right
    Shr "shr" RRR;
    Neg "neg" RR;
    /// logical not: ra = 1 if rb is falsy else 0
    Not "not" RR;
    /// bitwise not
    BNot "bnot" RR;

    // ---- float arithmetic ----
    FAdd "fadd" RRR;
    FSub "fsub" RRR;
    FMul "fmul" RRR;
    FDiv "fdiv" RRR;
    FNeg "fneg" RR;
    /// int -> float
    I2F "i2f" RR;
    /// float -> int (saturating)
    F2I "f2i" RR;

    // ---- comparison (result is Int 0 or 1) ----
    /// generic equality (strings compare by content, other refs by identity)
    Eq "eq" RRR;
    Ne "ne" RRR;
    Lt "lt" RRR;
    Le "le" RRR;
    Gt "gt" RRR;
    Ge "ge" RRR;
    FEq "feq" RRR;
    FLt "flt" RRR;
    FLe "fle" RRR;
    /// ra = 1 if rb is nil
    IsNil "isnil" RR;

    // ---- jumps (offset relative to the next instruction) ----
    Jmp "jmp" J;
    /// jump if ra is truthy (anything except nil and Int 0)
    Jt "jt" RJ;
    /// jump if ra is falsy
    Jf "jf" RJ;

    // ---- calls ----
    /// call function bx; args in ra.., result in ra
    Call "call" RF;
    /// call import bx; args in ra.., result in ra
    CallHost "callh" RH;
    /// callee funcref in ra, b args in ra+1.., result in ra
    CallInd "calli" RI;
    /// return ra
    Ret "ret" R;
    /// return nil
    RetNil "retnil" None;
    /// ra = reference to function bx
    FuncRef "funcref" RF;

    // ---- globals ----
    GetGlobal "getglobal" RG;
    SetGlobal "setglobal" RG;

    // ---- heap: arrays ----
    /// ra = new array, length = rb
    NewArray "newarray" RR;
    /// ra = rb[rc]
    ArrGet "arrget" RRR;
    /// ra[rb] = rc
    ArrSet "arrset" RRR;
    /// ra = length of string/array/record/bytes rb
    Len "len" RR;

    // ---- heap: records ----
    /// ra = new record with bx fields (all nil)
    NewObj "newobj" RN;
    /// ra = rb.fields[c]
    GetField "getfield" RRI;
    /// ra.fields[c] = rb
    SetField "setfield" RRI;

    // ---- heap: byte buffers (linear memory) ----
    /// ra = new zeroed byte buffer, length = rb
    NewBytes "newbytes" RR;
    /// ra = rb[rc]
    ByteGet "byteget" RRR;
    /// ra[rb] = rc (low 8 bits)
    ByteSet "byteset" RRR;

    // ---- strings ----
    /// ra = rb ++ rc
    Concat "concat" RRR;
}
