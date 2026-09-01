//! Static bytecode verifier.
//!
//! A module that passes verification can never make the interpreter index
//! outside a register window, constant pool, function table, import table or
//! global table, jump outside its function, or fall off the end of a
//! function. Type errors (e.g. adding a string) are still caught dynamically.

use crate::module::Module;
use crate::opcode::{Format, Op};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub function: Option<String>,
    pub pc: Option<usize>,
    pub msg: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "verification failed")?;
        if let Some(n) = &self.function {
            write!(f, " in `{n}`")?;
        }
        if let Some(pc) = self.pc {
            write!(f, " at pc {pc}")?;
        }
        write!(f, ": {}", self.msg)
    }
}
impl std::error::Error for VerifyError {}

fn err<T>(function: Option<&str>, pc: Option<usize>, msg: impl Into<String>) -> Result<T, VerifyError> {
    Err(VerifyError { function: function.map(str::to_owned), pc, msg: msg.into() })
}

pub fn verify(m: &Module) -> Result<(), VerifyError> {
    if m.functions.len() > u16::MAX as usize + 1 {
        return err(None, None, "too many functions");
    }
    for (i, e) in m.exports.iter().enumerate() {
        if e.func as usize >= m.functions.len() {
            return err(None, None, format!("export `{}` refers to missing function {}", e.name, e.func));
        }
        if m.exports[..i].iter().any(|o| o.name == e.name) {
            return err(None, None, format!("duplicate export `{}`", e.name));
        }
    }
    if let Some(s) = m.start {
        match m.functions.get(s as usize) {
            None => return err(None, None, "start function does not exist"),
            Some(f) if f.nparams != 0 => return err(None, None, "start function must take no parameters"),
            _ => {}
        }
    }
    for f in 0..m.functions.len() {
        verify_function(m, f)?;
    }
    Ok(())
}

fn verify_function(m: &Module, fi: usize) -> Result<(), VerifyError> {
    let f = &m.functions[fi];
    let name = Some(f.name.as_str());
    let nregs = f.nregs as usize;
    if nregs == 0 || nregs > 256 {
        return err(name, None, "nregs must be in 1..=256");
    }
    if f.nparams as usize > nregs {
        return err(name, None, "more parameters than registers");
    }
    if f.code.is_empty() {
        return err(name, None, "empty function body");
    }
    let len = f.code.len();

    for (pc, ins) in f.code.iter().enumerate() {
        let at = Some(pc);
        let Some(op) = ins.opcode() else {
            return err(name, at, format!("invalid opcode {:#04x}", ins.0 & 0xff));
        };
        let (a, b, c, bx) = (ins.a() as usize, ins.b() as usize, ins.c() as usize, ins.bx() as usize);

        let reg = |r: usize| -> Result<(), VerifyError> {
            if r >= nregs {
                err(name, at, format!("register r{r} out of range (nregs = {nregs})"))
            } else {
                Ok(())
            }
        };
        // a call window [a, a+n) must fit inside the caller's frame
        let window = |start: usize, n: usize| -> Result<(), VerifyError> {
            if start + n > nregs {
                err(name, at, format!("call window r{start}..r{} exceeds nregs = {nregs}", start + n))
            } else {
                Ok(())
            }
        };
        let target = |sbx: i16| -> Result<(), VerifyError> {
            let t = pc as i64 + 1 + sbx as i64;
            if t < 0 || t >= len as i64 {
                err(name, at, format!("jump target {t} outside function (0..{len})"))
            } else {
                Ok(())
            }
        };

        match op.format() {
            Format::None => {}
            Format::R | Format::RN | Format::RS => reg(a)?,
            Format::RR => {
                reg(a)?;
                reg(b)?
            }
            Format::RRR => {
                reg(a)?;
                reg(b)?;
                reg(c)?
            }
            Format::RRI => {
                reg(a)?;
                reg(b)?
            }
            Format::RI => {
                reg(a)?;
                if op == Op::CallInd {
                    window(a + 1, b)?;
                }
            }
            Format::RK => {
                reg(a)?;
                if bx >= m.consts.len() {
                    return err(name, at, format!("constant index {bx} out of range"));
                }
            }
            Format::J => target(ins.sbx())?,
            Format::RJ => {
                reg(a)?;
                target(ins.sbx())?
            }
            Format::RF => {
                reg(a)?;
                let Some(callee) = m.functions.get(bx) else {
                    return err(name, at, format!("function index {bx} out of range"));
                };
                if op == Op::Call {
                    window(a, callee.nparams as usize)?;
                }
            }
            Format::RH => {
                reg(a)?;
                let Some(imp) = m.imports.get(bx) else {
                    return err(name, at, format!("import index {bx} out of range"));
                };
                window(a, imp.nparams as usize)?;
            }
            Format::RG => {
                reg(a)?;
                if bx >= m.globals as usize {
                    return err(name, at, format!("global index {bx} out of range"));
                }
            }
        }
    }

    let last = f.code[len - 1].opcode().unwrap();
    if !matches!(last, Op::Ret | Op::RetNil | Op::Jmp | Op::Halt | Op::Unreachable) {
        return err(name, Some(len - 1), "function can fall off its end (last instruction must be ret/retnil/jmp/halt/unreachable)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Const, Export, Function, Import, Instr};

    fn one(code: Vec<Instr>, nregs: u16) -> Module {
        Module {
            functions: vec![Function { name: "f".into(), nparams: 0, nregs, code }],
            ..Default::default()
        }
    }
    fn ret() -> Instr {
        Instr::abc(Op::RetNil, 0, 0, 0)
    }

    #[test]
    fn accepts_minimal() {
        assert!(verify(&one(vec![ret()], 1)).is_ok());
    }

    #[test]
    fn rejects_bad_register() {
        let m = one(vec![Instr::abc(Op::Move, 0, 5, 0), ret()], 2);
        assert!(verify(&m).unwrap_err().msg.contains("r5"));
    }

    #[test]
    fn rejects_bad_jump() {
        let m = one(vec![Instr::asbx(Op::Jmp, 0, 10), ret()], 1);
        assert!(verify(&m).unwrap_err().msg.contains("jump target"));
        let m = one(vec![Instr::asbx(Op::Jmp, 0, -5), ret()], 1);
        assert!(verify(&m).is_err());
    }

    #[test]
    fn rejects_fall_off_end() {
        let m = one(vec![Instr::abc(Op::Nop, 0, 0, 0)], 1);
        assert!(verify(&m).unwrap_err().msg.contains("fall off"));
    }

    #[test]
    fn rejects_bad_tables() {
        assert!(verify(&one(vec![Instr::abx(Op::LoadK, 0, 0), ret()], 1)).is_err());
        assert!(verify(&one(vec![Instr::abx(Op::Call, 0, 3), ret()], 1)).is_err());
        assert!(verify(&one(vec![Instr::abx(Op::GetGlobal, 0, 0), ret()], 1)).is_err());
        assert!(verify(&one(vec![Instr::abx(Op::CallHost, 0, 0), ret()], 1)).is_err());
        assert!(verify(&one(vec![Instr(0xff), ret()], 1)).is_err());
    }

    #[test]
    fn checks_call_windows() {
        let mut m = one(vec![Instr::abx(Op::CallHost, 1, 0), ret()], 2);
        m.imports.push(Import { module: "e".into(), name: "n".into(), nparams: 2 });
        assert!(verify(&m).unwrap_err().msg.contains("window"));
        m.functions[0].nregs = 3;
        assert!(verify(&m).is_ok());
    }

    #[test]
    fn checks_exports_and_start() {
        let mut m = one(vec![ret()], 1);
        m.exports.push(Export { name: "x".into(), func: 4 });
        assert!(verify(&m).is_err());
        m.exports[0].func = 0;
        m.start = Some(0);
        m.consts.push(Const::Int(1));
        assert!(verify(&m).is_ok());
        m.functions[0].nparams = 1;
        assert!(verify(&m).is_err());
    }
}
