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

mod disasm;
mod lexer;

pub use disasm::disassemble;

use lexer::{parse_int, split_operands, strip_comment};
use std::collections::HashMap;
use std::fmt;
use svm_bytecode::{Const, Export, Format, Function, Import, Instr, Module, Op};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsmError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for AsmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}
impl std::error::Error for AsmError {}

fn e<T>(line: usize, msg: impl Into<String>) -> Result<T, AsmError> {
    Err(AsmError { line, msg: msg.into() })
}

struct FuncDecl {
    name: String,
    nparams: u8,
    nregs: u16,
    export: bool,
}

enum Pending {
    Done(Instr),
    Jump { op: Op, a: u8, label: String },
}

struct Builder {
    consts: Vec<Const>,
}

impl Builder {
    fn constant(&mut self, line: usize, lit: &str) -> Result<u16, AsmError> {
        let c = lexer::parse_literal(lit).map_err(|m| AsmError { line, msg: m })?;
        let idx = match self.consts.iter().position(|x| match (x, &c) {
            (Const::Float(a), Const::Float(b)) => a.to_bits() == b.to_bits(),
            _ => *x == c,
        }) {
            Some(i) => i,
            None => {
                self.consts.push(c);
                self.consts.len() - 1
            }
        };
        u16::try_from(idx).or_else(|_| e(line, "constant pool is full (65536 entries)"))
    }
}

pub fn assemble(src: &str) -> Result<Module, AsmError> {
    let lines: Vec<(usize, String)> = src
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, strip_comment(l).trim().to_owned()))
        .filter(|(_, l)| !l.is_empty())
        .collect();

    // ---- pass 1: declarations (so references may point forward) ----
    let mut imports: Vec<Import> = Vec::new();
    let mut import_ix: HashMap<String, usize> = HashMap::new();
    let mut global_ix: HashMap<String, usize> = HashMap::new();
    let mut decls: Vec<FuncDecl> = Vec::new();
    let mut func_ix: HashMap<String, usize> = HashMap::new();
    let mut start_name: Option<(usize, String)> = None;
    let mut open = false;

    for (ln, l) in &lines {
        let ln = *ln;
        if !l.starts_with('.') {
            if !open && !l.ends_with(':') {
                return e(ln, "instruction outside of a .func");
            }
            continue;
        }
        let t: Vec<&str> = l.split_whitespace().collect();
        match t[0] {
            ".import" => {
                if t.len() != 4 {
                    return e(ln, ".import expects: alias module.name nparams");
                }
                let (m, n) = t[2].split_once('.').ok_or(AsmError { line: ln, msg: "import path must be module.name".into() })?;
                let np: u8 = t[3].parse().or_else(|_| e(ln, "bad parameter count"))?;
                if import_ix.insert(t[1].to_owned(), imports.len()).is_some() {
                    return e(ln, format!("duplicate import alias `{}`", t[1]));
                }
                imports.push(Import { module: m.to_owned(), name: n.to_owned(), nparams: np });
            }
            ".global" => {
                if t.len() != 2 {
                    return e(ln, ".global expects a name");
                }
                let n = global_ix.len();
                if global_ix.insert(t[1].to_owned(), n).is_some() {
                    return e(ln, format!("duplicate global `{}`", t[1]));
                }
            }
            ".func" => {
                if open {
                    return e(ln, "nested .func (missing .end?)");
                }
                if !(4..=5).contains(&t.len()) || (t.len() == 5 && t[4] != "export") {
                    return e(ln, ".func expects: name nparams nregs [export]");
                }
                let nparams: u8 = t[2].parse().or_else(|_| e(ln, "bad parameter count"))?;
                let nregs: u16 = t[3].parse().or_else(|_| e(ln, "bad register count"))?;
                if func_ix.insert(t[1].to_owned(), decls.len()).is_some() {
                    return e(ln, format!("duplicate function `{}`", t[1]));
                }
                decls.push(FuncDecl { name: t[1].to_owned(), nparams, nregs, export: t.len() == 5 });
                open = true;
            }
            ".end" => {
                if !open {
                    return e(ln, ".end without .func");
                }
                open = false;
            }
            ".start" => {
                if t.len() != 2 {
                    return e(ln, ".start expects a function name");
                }
                start_name = Some((ln, t[1].to_owned()));
            }
            d => return e(ln, format!("unknown directive `{d}`")),
        }
    }
    if open {
        return e(lines.last().map_or(1, |l| l.0), "missing .end at end of file");
    }

    // ---- pass 2: function bodies ----
    let mut b = Builder { consts: Vec::new() };
    let mut functions: Vec<Function> = Vec::new();
    let mut fi = 0usize;
    let mut body: Option<(Vec<(usize, Pending)>, HashMap<String, usize>)> = None;

    for (ln, l) in &lines {
        let ln = *ln;
        if l.starts_with('.') {
            let t0 = l.split_whitespace().next().unwrap();
            match t0 {
                ".func" => body = Some((Vec::new(), HashMap::new())),
                ".end" => {
                    let (items, labels) = body.take().unwrap();
                    let d = &decls[fi];
                    let mut code = Vec::with_capacity(items.len());
                    for (pc, (iln, p)) in items.into_iter().enumerate() {
                        code.push(match p {
                            Pending::Done(i) => i,
                            Pending::Jump { op, a, label } => {
                                let Some(&t) = labels.get(&label) else {
                                    return e(iln, format!("undefined label `{label}`"));
                                };
                                let off = t as i64 - (pc as i64 + 1);
                                let off = i16::try_from(off).or_else(|_| e(iln, "jump too far"))?;
                                Instr::asbx(op, a, off)
                            }
                        });
                    }
                    functions.push(Function { name: d.name.clone(), nparams: d.nparams, nregs: d.nregs, code });
                    fi += 1;
                }
                _ => {}
            }
            continue;
        }
        let (items, labels) = body.as_mut().unwrap();
        let mut rest = l.as_str();
        // optional leading label
        if let Some(colon) = rest.find(':') {
            let name = &rest[..colon];
            if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$') {
                if labels.insert(name.to_owned(), items.len()).is_some() {
                    return e(ln, format!("duplicate label `{name}`"));
                }
                rest = rest[colon + 1..].trim();
                if rest.is_empty() {
                    continue;
                }
            }
        }
        let (mn, ops) = match rest.split_once(char::is_whitespace) {
            Some((m, o)) => (m, o.trim()),
            None => (rest, ""),
        };
        let Some(op) = Op::from_mnemonic(&mn.to_ascii_lowercase()) else {
            return e(ln, format!("unknown instruction `{mn}`"));
        };
        let args = split_operands(ops);
        let want = match op.format() {
            Format::None => 0,
            Format::R | Format::J => 1,
            Format::RR | Format::RI | Format::RK | Format::RS | Format::RJ | Format::RF | Format::RH | Format::RG | Format::RN => 2,
            Format::RRR | Format::RRI => 3,
        };
        if args.len() != want {
            return e(ln, format!("`{}` takes {} operand(s), got {}", op.mnemonic(), want, args.len()));
        }
        let reg = |s: &str| -> Result<u8, AsmError> {
            s.strip_prefix(['r', 'R'])
                .and_then(|n| n.parse::<u8>().ok())
                .map_or_else(|| e(ln, format!("expected a register (r0..r255), got `{s}`")), Ok)
        };
        let imm8 = |s: &str| -> Result<u8, AsmError> {
            parse_int(s).and_then(|v| u8::try_from(v).ok()).map_or_else(|| e(ln, format!("expected 0..255, got `{s}`")), Ok)
        };
        let lookup = |map: &HashMap<String, usize>, what: &str, s: &str| -> Result<u16, AsmError> {
            match map.get(s) {
                Some(&i) => u16::try_from(i).or_else(|_| e(ln, format!("{what} index too large"))),
                None => e(ln, format!("unknown {what} `{s}`")),
            }
        };

        let p = match op.format() {
            Format::None => Pending::Done(Instr::abc(op, 0, 0, 0)),
            Format::R => Pending::Done(Instr::abc(op, reg(&args[0])?, 0, 0)),
            Format::RR => Pending::Done(Instr::abc(op, reg(&args[0])?, reg(&args[1])?, 0)),
            Format::RRR => Pending::Done(Instr::abc(op, reg(&args[0])?, reg(&args[1])?, reg(&args[2])?)),
            Format::RRI => Pending::Done(Instr::abc(op, reg(&args[0])?, reg(&args[1])?, imm8(&args[2])?)),
            Format::RI => Pending::Done(Instr::abc(op, reg(&args[0])?, imm8(&args[1])?, 0)),
            Format::RK => Pending::Done(Instr::abx(op, reg(&args[0])?, b.constant(ln, &args[1])?)),
            Format::RS => {
                let v = parse_int(&args[1]).and_then(|v| i16::try_from(v).ok());
                let Some(v) = v else {
                    return e(ln, format!("immediate `{}` does not fit in 16 bits (use loadk)", args[1]));
                };
                Pending::Done(Instr::asbx(op, reg(&args[0])?, v))
            }
            Format::J => Pending::Jump { op, a: 0, label: args[0].clone() },
            Format::RJ => Pending::Jump { op, a: reg(&args[0])?, label: args[1].clone() },
            Format::RF => Pending::Done(Instr::abx(op, reg(&args[0])?, lookup(&func_ix, "function", &args[1])?)),
            Format::RH => Pending::Done(Instr::abx(op, reg(&args[0])?, lookup(&import_ix, "import", &args[1])?)),
            Format::RG => Pending::Done(Instr::abx(op, reg(&args[0])?, lookup(&global_ix, "global", &args[1])?)),
            Format::RN => {
                let v = parse_int(&args[1]).and_then(|v| u16::try_from(v).ok());
                let Some(v) = v else { return e(ln, format!("expected 0..65535, got `{}`", args[1])) };
                Pending::Done(Instr::abx(op, reg(&args[0])?, v))
            }
        };
        items.push((ln, p));
    }

    let exports = decls
        .iter()
        .enumerate()
        .filter(|(_, d)| d.export)
        .map(|(i, d)| Export { name: d.name.clone(), func: i as u32 })
        .collect();
    let start = match start_name {
        None => None,
        Some((ln, n)) => match func_ix.get(&n) {
            Some(&i) => Some(i as u32),
            None => return e(ln, format!("unknown start function `{n}`")),
        },
    };
    let globals = u16::try_from(global_ix.len()).or_else(|_| e(1, "too many globals"))?;
    Ok(Module { consts: b.consts, imports, functions, exports, globals, start })
}
