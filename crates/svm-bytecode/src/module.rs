//! In-memory module representation and its binary (de)serialization.
//!
//! Binary layout (all integers little-endian):
//!
//! ```text
//! magic    "SVM\0"
//! version  u16
//! sections *  { id: u8, len: u32, payload: [u8; len] }
//! ```
//!
//! Section ids: 1 constants, 2 imports, 3 functions, 4 exports, 5 globals,
//! 6 start. Unknown sections are skipped, so the format can grow.

use crate::instr::Instr;
use std::fmt;

pub const MAGIC: [u8; 4] = *b"SVM\0";
pub const FORMAT_VERSION: u16 = 1;

const SEC_CONSTS: u8 = 1;
const SEC_IMPORTS: u8 = 2;
const SEC_FUNCS: u8 = 3;
const SEC_EXPORTS: u8 = 4;
const SEC_GLOBALS: u8 = 5;
const SEC_START: u8 = 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Int(i64),
    Float(f64),
    Str(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub nparams: u8,
    /// Registers in the frame (1..=256). Parameters occupy `r0..nparams`.
    pub nregs: u16,
    pub code: Vec<Instr>,
}

/// A host function the module expects the runtime to provide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub module: String,
    pub name: String,
    pub nparams: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    pub func: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Module {
    pub consts: Vec<Const>,
    pub imports: Vec<Import>,
    pub functions: Vec<Function>,
    pub exports: Vec<Export>,
    pub globals: u16,
    /// Optional zero-argument entry point.
    pub start: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    BadMagic,
    UnsupportedVersion(u16),
    Truncated,
    Invalid(String),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FormatError::BadMagic => write!(f, "not an SVM module (bad magic)"),
            FormatError::UnsupportedVersion(v) => write!(f, "unsupported module version {v}"),
            FormatError::Truncated => write!(f, "module is truncated"),
            FormatError::Invalid(m) => write!(f, "malformed module: {m}"),
        }
    }
}
impl std::error::Error for FormatError {}

// ---------------------------------------------------------------- writer

struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_bits().to_le_bytes())
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.0.extend_from_slice(s.as_bytes());
    }
}

fn section(out: &mut Vec<u8>, id: u8, payload: W) {
    out.push(id);
    out.extend_from_slice(&(payload.0.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload.0);
}

// ---------------------------------------------------------------- reader

struct R<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> R<'a> {
    fn new(buf: &'a [u8]) -> Self {
        R { buf, pos: 0 }
    }
    fn done(&self) -> bool {
        self.pos >= self.buf.len()
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self.pos.checked_add(n).ok_or(FormatError::Truncated)?;
        let s = self.buf.get(self.pos..end).ok_or(FormatError::Truncated)?;
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, FormatError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, FormatError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, FormatError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, FormatError> {
        Ok(f64::from_bits(u64::from_le_bytes(self.take(8)?.try_into().unwrap())))
    }
    fn str(&mut self) -> Result<String, FormatError> {
        let n = self.u32()? as usize;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| FormatError::Invalid("string is not utf-8".into()))
    }
    /// Read an element count, refusing counts that cannot possibly fit.
    fn count(&mut self, min_elem_bytes: usize) -> Result<usize, FormatError> {
        let n = self.u32()? as usize;
        if n.saturating_mul(min_elem_bytes) > self.buf.len() - self.pos {
            return Err(FormatError::Truncated);
        }
        Ok(n)
    }
}

impl Module {
    pub fn function_by_name(&self, name: &str) -> Option<u32> {
        self.functions.iter().position(|f| f.name == name).map(|i| i as u32)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());

        let mut w = W(Vec::new());
        w.u32(self.consts.len() as u32);
        for c in &self.consts {
            match c {
                Const::Int(v) => {
                    w.u8(0);
                    w.i64(*v)
                }
                Const::Float(v) => {
                    w.u8(1);
                    w.f64(*v)
                }
                Const::Str(s) => {
                    w.u8(2);
                    w.str(s)
                }
            }
        }
        section(&mut out, SEC_CONSTS, w);

        let mut w = W(Vec::new());
        w.u32(self.imports.len() as u32);
        for i in &self.imports {
            w.str(&i.module);
            w.str(&i.name);
            w.u8(i.nparams);
        }
        section(&mut out, SEC_IMPORTS, w);

        let mut w = W(Vec::new());
        w.u32(self.functions.len() as u32);
        for f in &self.functions {
            w.str(&f.name);
            w.u8(f.nparams);
            w.u16(f.nregs);
            w.u32(f.code.len() as u32);
            for i in &f.code {
                w.u32(i.0);
            }
        }
        section(&mut out, SEC_FUNCS, w);

        let mut w = W(Vec::new());
        w.u32(self.exports.len() as u32);
        for e in &self.exports {
            w.str(&e.name);
            w.u32(e.func);
        }
        section(&mut out, SEC_EXPORTS, w);

        let mut w = W(Vec::new());
        w.u16(self.globals);
        section(&mut out, SEC_GLOBALS, w);

        if let Some(s) = self.start {
            let mut w = W(Vec::new());
            w.u32(s);
            section(&mut out, SEC_START, w);
        }
        out
    }

    /// Parse a module. This checks the *format* only; run
    /// [`crate::verify`] before executing the result.
    pub fn decode(bytes: &[u8]) -> Result<Module, FormatError> {
        let mut r = R::new(bytes);
        if r.take(4).map_err(|_| FormatError::BadMagic)? != MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = r.u16()?;
        if version != FORMAT_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        let mut m = Module::default();
        let mut seen = [false; 256];
        while !r.done() {
            let id = r.u8()?;
            let len = r.u32()? as usize;
            let mut s = R::new(r.take(len)?);
            if std::mem::replace(&mut seen[id as usize], true) {
                return Err(FormatError::Invalid(format!("duplicate section {id}")));
            }
            match id {
                SEC_CONSTS => {
                    for _ in 0..s.count(2)? {
                        m.consts.push(match s.u8()? {
                            0 => Const::Int(s.i64()?),
                            1 => Const::Float(s.f64()?),
                            2 => Const::Str(s.str()?),
                            t => return Err(FormatError::Invalid(format!("bad constant tag {t}"))),
                        });
                    }
                }
                SEC_IMPORTS => {
                    for _ in 0..s.count(9)? {
                        m.imports.push(Import { module: s.str()?, name: s.str()?, nparams: s.u8()? });
                    }
                }
                SEC_FUNCS => {
                    for _ in 0..s.count(11)? {
                        let name = s.str()?;
                        let nparams = s.u8()?;
                        let nregs = s.u16()?;
                        let n = s.count(4)?;
                        let mut code = Vec::with_capacity(n);
                        for _ in 0..n {
                            code.push(Instr(s.u32()?));
                        }
                        m.functions.push(Function { name, nparams, nregs, code });
                    }
                }
                SEC_EXPORTS => {
                    for _ in 0..s.count(8)? {
                        m.exports.push(Export { name: s.str()?, func: s.u32()? });
                    }
                }
                SEC_GLOBALS => m.globals = s.u16()?,
                SEC_START => m.start = Some(s.u32()?),
                _ => continue, // unknown section: skipped
            }
            if !s.done() {
                return Err(FormatError::Invalid(format!("trailing bytes in section {id}")));
            }
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opcode::Op;

    fn sample() -> Module {
        Module {
            consts: vec![Const::Int(-7), Const::Float(2.5), Const::Str("héllo".into())],
            imports: vec![Import { module: "env".into(), name: "println".into(), nparams: 1 }],
            functions: vec![Function {
                name: "main".into(),
                nparams: 0,
                nregs: 4,
                code: vec![Instr::abx(Op::LoadK, 0, 2), Instr::abc(Op::RetNil, 0, 0, 0)],
            }],
            exports: vec![Export { name: "main".into(), func: 0 }],
            globals: 3,
            start: Some(0),
        }
    }

    #[test]
    fn roundtrip() {
        let m = sample();
        assert_eq!(Module::decode(&m.encode()).unwrap(), m);
    }

    #[test]
    fn rejects_garbage_without_panicking() {
        assert_eq!(Module::decode(b"nope"), Err(FormatError::BadMagic));
        let bytes = sample().encode();
        for cut in 0..bytes.len() {
            // every strict prefix must be an error, never a panic
            let _ = Module::decode(&bytes[..cut]);
        }
        let mut bad = bytes.clone();
        bad[4] = 99;
        assert!(matches!(Module::decode(&bad), Err(FormatError::UnsupportedVersion(_))));
    }

    #[test]
    fn huge_counts_do_not_allocate() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        bytes.push(SEC_FUNCS);
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(Module::decode(&bytes).is_err());
    }

    #[test]
    fn unknown_sections_are_skipped() {
        let mut bytes = sample().encode();
        bytes.extend_from_slice(&[200, 2, 0, 0, 0, 1, 2]);
        assert_eq!(Module::decode(&bytes).unwrap(), sample());
    }
}
