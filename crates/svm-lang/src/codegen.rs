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

