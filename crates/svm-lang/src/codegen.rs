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

