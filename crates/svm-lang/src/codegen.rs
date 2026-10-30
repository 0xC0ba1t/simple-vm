//! Single-pass type checker + register-allocating code generator.
//!
//! Register discipline: parameters and `let` variables get fixed registers
//! (allocated stack-wise, released when their scope ends); expression
//! temporaries are allocated above them and released as soon as the
//! enclosing expression is done. Because a callee's register window starts at
//! the call register, a call is compiled by evaluating arguments into fresh
//! consecutive registers at the top of the stack: everything live is below the
//! window, so nothing is clobbered.

use crate::ast::*;
use crate::error::{CompileError, Pos, R};
use std::collections::{HashMap, HashSet};
use svm_bytecode::{Const, Export, Function, Import, Instr, Module, Op};

#[derive(Clone)]
struct FnSig {
    params: Vec<Ty>,
    ret: Ty,
    idx: u32,
}

#[derive(Clone)]
struct ExternSig {
    module: String,
    params: Vec<Ty>,
    ret: Ty,
}

#[derive(Default)]
struct Cx {
    structs: HashMap<String, Vec<(String, Ty)>>,
    funcs: HashMap<String, FnSig>,
    externs: HashMap<String, ExternSig>,
    globals: HashMap<String, (u16, Ty)>,
    consts: Vec<Const>,
    imports: Vec<Import>,
}

const INTRINSICS: &[&str] = &["len", "new_bytes"];

/// Host functions available without declaration: `(host name, params, ret)`.
/// They all live in the `env` module.
fn builtin(name: &str) -> Option<(&'static str, Vec<Ty>, Ty)> {
    use Ty::*;
    Some(match name {
        "println" => ("println", vec![Any], Void),
        "print" => ("print", vec![Any], Void),
        "to_str" => ("to_str", vec![Any], Str),
        "str_at" => ("str_byte_at", vec![Str, Int], Int),
        "substr" => ("substr", vec![Str, Int, Int], Str),
        "sqrt" => ("sqrt", vec![Float], Float),
        "sin" => ("sin", vec![Float], Float),
        "cos" => ("cos", vec![Float], Float),
        "pow" => ("pow", vec![Float, Float], Float),
        "clock_ms" => ("clock_ms", vec![], Int),
        _ => return None,
    })
}

impl Cx {
    fn konst(&mut self, pos: Pos, c: Const) -> R<u16> {
        let found = self.consts.iter().position(|x| match (x, &c) {
            (Const::Float(a), Const::Float(b)) => a.to_bits() == b.to_bits(),
            _ => *x == c,
        });
        let i = match found {
            Some(i) => i,
            None => {
                self.consts.push(c);
                self.consts.len() - 1
            }
        };
        u16::try_from(i).map_err(|_| CompileError::new(pos, "too many constants (limit 65536)"))
    }

    fn import(&mut self, module: &str, name: &str, nparams: usize) -> u16 {
        let i = match self.imports.iter().position(|i| i.module == module && i.name == name) {
            Some(i) => i,
            None => {
                self.imports.push(Import { module: module.into(), name: name.into(), nparams: nparams as u8 });
                self.imports.len() - 1
            }
        };
        i as u16
    }

    fn check_ty(&self, t: &Ty, pos: Pos, allow_any: bool, allow_void: bool) -> R<()> {
        match t {
            Ty::Struct(n) if !self.structs.contains_key(n) => {
                Err(CompileError::new(pos, format!("unknown type `{n}`")))
            }
            Ty::Array(e) => self.check_ty(e, pos, false, false),
            Ty::Any if !allow_any => Err(CompileError::new(pos, "`any` is only allowed in `extern` parameters")),
            Ty::Void if !allow_void => Err(CompileError::new(pos, "`void` is not a value type")),
            _ => Ok(()),
        }
    }
}

fn assignable(from: &Ty, to: &Ty) -> bool {
    match (from, to) {
        (Ty::Void, _) => false,
        (_, Ty::Any) => true,
        (Ty::Nil, t) => t.is_ref(),
        (a, b) => a == b,
    }
}

type Label = usize;

struct Fc<'a> {
    cx: &'a mut Cx,
    code: Vec<Instr>,
    labels: Vec<Option<usize>>,
    fixups: Vec<(usize, Op, u8, Label, Pos)>,
    scopes: Vec<(HashMap<String, (u8, Ty)>, usize)>,
    next: usize,
    max: usize,
    loops: Vec<(Label, Label)>,
    ret: Ty,
    pos: Pos,
}

impl<'a> Fc<'a> {
    fn new(cx: &'a mut Cx, ret: Ty) -> Self {
        Fc {
            cx,
            code: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            scopes: Vec::new(),
            next: 0,
            max: 1,
            loops: Vec::new(),
            ret,
            pos: Pos::default(),
        }
    }

    fn err<T>(&self, pos: Pos, msg: impl Into<String>) -> R<T> {
        Err(CompileError::new(pos, msg))
    }

    // ---- emission helpers ----
    fn emit(&mut self, i: Instr) {
        self.code.push(i);
    }
    fn abc(&mut self, op: Op, a: u8, b: u8, c: u8) {
        self.emit(Instr::abc(op, a, b, c));
    }
    fn label(&mut self) -> Label {
        self.labels.push(None);
        self.labels.len() - 1
    }
    fn bind(&mut self, l: Label) {
        self.labels[l] = Some(self.code.len());
    }
    fn jump(&mut self, op: Op, a: u8, l: Label) {
        self.fixups.push((self.code.len(), op, a, l, self.pos));
        self.emit(Instr::abc(op, a, 0, 0)); // patched in finish()
    }
    fn alloc(&mut self) -> R<u8> {
        if self.next >= 256 {
            return self.err(self.pos, "expression or function too complex: out of registers (limit 256)");
        }
        let r = self.next as u8;
        self.next += 1;
        self.max = self.max.max(self.next);
        Ok(r)
    }
    fn load_int(&mut self, dst: u8, v: i64) -> R<()> {
        if let Ok(s) = i16::try_from(v) {
            self.emit(Instr::asbx(Op::LoadI, dst, s));
        } else {
            let k = self.cx.konst(self.pos, Const::Int(v))?;
            self.emit(Instr::abx(Op::LoadK, dst, k));
        }
        Ok(())
    }
    fn mv(&mut self, dst: u8, src: u8) {
        if dst != src {
            self.abc(Op::Move, dst, src, 0);
        }
    }

    // ---- scopes ----
    fn push_scope(&mut self) {
        self.scopes.push((HashMap::new(), self.next));
    }
    fn pop_scope(&mut self) {
        let (_, saved) = self.scopes.pop().unwrap();
        self.next = saved;
    }
    fn declare(&mut self, name: &str, reg: u8, ty: Ty) {
        self.scopes.last_mut().unwrap().0.insert(name.to_owned(), (reg, ty));
    }
    fn lookup(&self, name: &str) -> Option<(u8, Ty)> {
        self.scopes.iter().rev().find_map(|(m, _)| m.get(name).cloned())
    }

    fn struct_field(&self, sname: &str, field: &str, pos: Pos) -> R<(u8, Ty)> {
        let fields = &self.cx.structs[sname];
        match fields.iter().position(|(n, _)| n == field) {
            Some(i) => Ok((i as u8, fields[i].1.clone())),
            None => self.err(pos, format!("struct `{sname}` has no field `{field}`")),
        }
    }

    // ---- finishing ----
    fn finish(mut self, name: &str, nparams: usize) -> R<Function> {
        for (pc, op, a, l, pos) in std::mem::take(&mut self.fixups) {
            let target = self.labels[l].expect("label bound");
            let off = target as i64 - (pc as i64 + 1);
            let off = i16::try_from(off).map_err(|_| CompileError::new(pos, "function too large: jump out of range"))?;
            self.code[pc] = Instr::asbx(op, a, off);
        }
        Ok(Function { name: name.to_owned(), nparams: nparams as u8, nregs: self.max as u16, code: self.code })
    }

    // ================================================================ statements

    fn block(&mut self, b: &Block) -> R<()> {
        self.push_scope();
        for s in b {
            self.stmt(s)?;
        }
        self.pop_scope();
        Ok(())
    }

}
