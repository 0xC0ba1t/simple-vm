use crate::opcode::Op;
use std::fmt;

/// One encoded 32-bit instruction word.
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub struct Instr(pub u32);

impl Instr {
    #[inline]
    pub fn abc(op: Op, a: u8, b: u8, c: u8) -> Instr {
        Instr(op as u32 | (a as u32) << 8 | (b as u32) << 16 | (c as u32) << 24)
    }
    #[inline]
    pub fn abx(op: Op, a: u8, bx: u16) -> Instr {
        Instr(op as u32 | (a as u32) << 8 | (bx as u32) << 16)
    }
    #[inline]
    pub fn asbx(op: Op, a: u8, sbx: i16) -> Instr {
        Instr::abx(op, a, sbx as u16)
    }
    #[inline]
    pub fn opcode(self) -> Option<Op> {
        Op::from_u8(self.0 as u8)
    }
    #[inline]
    pub fn a(self) -> u8 {
        (self.0 >> 8) as u8
    }
}
