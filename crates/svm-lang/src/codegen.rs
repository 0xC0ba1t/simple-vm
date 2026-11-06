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

    fn stmt(&mut self, s: &Stmt) -> R<()> {
        self.pos = s.pos;
        let mark = self.next;
        match &s.kind {
            StmtKind::Let(name, ann, init) => {
                if let Some(a) = ann {
                    self.cx.check_ty(a, s.pos, false, false)?;
                }
                let r = self.alloc()?;
                let t = self.expr(init, r, ann.as_ref())?;
                let vt = match ann {
                    Some(a) => {
                        if !assignable(&t, a) {
                            return self.err(init.pos, format!("cannot initialise `{name}: {a}` with a value of type {t}"));
                        }
                        a.clone()
                    }
                    None => {
                        if t == Ty::Nil {
                            return self.err(init.pos, format!("cannot infer a type for `{name}` from `nil`; add a type annotation"));
                        }
                        t
                    }
                };
                self.next = r as usize + 1;
                self.declare(name, r, vt);
                return Ok(());
            }
            StmtKind::Assign(target, rhs) => self.assign(target, rhs)?,
            StmtKind::Expr(e) => {
                if let ExprKind::Call(name, args) = &e.kind {
                    self.call_expr(name, args, e.pos)?;
                } else {
                    let t = self.alloc()?;
                    self.expr(e, t, None)?;
                }
            }
            StmtKind::If(c, then, els) => {
                let else_l = self.label();
                self.cond_jump(c, false, else_l)?;
                self.block(then)?;
                match els {
                    Some(eb) => {
                        let end_l = self.label();
                        self.jump(Op::Jmp, 0, end_l);
                        self.bind(else_l);
                        self.block(eb)?;
                        self.bind(end_l);
                    }
                    None => self.bind(else_l),
                }
            }
            StmtKind::While(c, body) => {
                let (top, end) = (self.label(), self.label());
                self.bind(top);
                if !matches!(c.kind, ExprKind::Bool(true)) {
                    self.cond_jump(c, false, end)?;
                }
                self.loops.push((end, top));
                self.block(body)?;
                self.loops.pop();
                self.jump(Op::Jmp, 0, top);
                self.bind(end);
            }
            StmtKind::For(var, start, end_e, body) => {
                self.push_scope();
                let i = self.alloc()?;
                let t = self.expr(start, i, None)?;
                if t != Ty::Int {
                    return self.err(start.pos, format!("range bounds must be int, found {t}"));
                }
                let lim = self.alloc()?;
                let t = self.expr(end_e, lim, None)?;
                if t != Ty::Int {
                    return self.err(end_e.pos, format!("range bounds must be int, found {t}"));
                }
                self.declare(var, i, Ty::Int);
                let (top, cont, end) = (self.label(), self.label(), self.label());
                self.bind(top);
                let c = self.alloc()?;
                self.abc(Op::Lt, c, i, lim);
                self.jump(Op::Jf, c, end);
                self.next = c as usize;
                self.loops.push((end, cont));
                self.block(body)?;
                self.loops.pop();
                self.bind(cont);
                let one = self.alloc()?;
                self.load_int(one, 1)?;
                self.abc(Op::Add, i, i, one);
                self.jump(Op::Jmp, 0, top);
                self.bind(end);
                self.pop_scope();
            }
            StmtKind::Return(v) => match (v, self.ret.clone()) {
                (None, Ty::Void) => self.emit(Instr::abc(Op::RetNil, 0, 0, 0)),
                (None, t) => return self.err(s.pos, format!("this function must return a value of type {t}")),
                (Some(e), Ty::Void) => return self.err(e.pos, "a function without a return type cannot return a value"),
                (Some(e), want) => {
                    let (r, t) = self.reg_of_hint(e, Some(&want))?;
                    if !assignable(&t, &want) {
                        return self.err(e.pos, format!("returning {t} from a function declared to return {want}"));
                    }
                    self.abc(Op::Ret, r, 0, 0);
                }
            },
            StmtKind::Break => match self.loops.last() {
                Some(&(end, _)) => self.jump(Op::Jmp, 0, end),
                None => return self.err(s.pos, "`break` outside of a loop"),
            },
            StmtKind::Continue => match self.loops.last() {
                Some(&(_, cont)) => self.jump(Op::Jmp, 0, cont),
                None => return self.err(s.pos, "`continue` outside of a loop"),
            },
            StmtKind::Block(b) => self.block(b)?,
        }
        self.next = mark;
        Ok(())
    }

    fn assign(&mut self, target: &Expr, rhs: &Expr) -> R<()> {
        // Forms that write `dst` before they finish reading their operands must
        // go through a temporary when `dst` is a live variable (`x = [x[0], 1]`).
        let risky = matches!(
            rhs.kind,
            ExprKind::ArrayLit(_)
                | ExprKind::ArrayRepeat(..)
                | ExprKind::StructLit(..)
                | ExprKind::Binary(BinOp::And | BinOp::Or, ..)
        );
        match &target.kind {
            ExprKind::Var(name) => {
                if let Some((reg, ty)) = self.lookup(name) {
                    let t = if risky {
                        let tmp = self.alloc()?;
                        let t = self.expr(rhs, tmp, Some(&ty))?;
                        self.mv(reg, tmp);
                        t
                    } else {
                        self.expr(rhs, reg, Some(&ty))?
                    };
                    if !assignable(&t, &ty) {
                        return self.err(rhs.pos, format!("cannot assign {t} to `{name}` of type {ty}"));
                    }
                } else if let Some((gi, ty)) = self.cx.globals.get(name).cloned() {
                    let tmp = self.alloc()?;
                    let t = self.expr(rhs, tmp, Some(&ty))?;
                    if !assignable(&t, &ty) {
                        return self.err(rhs.pos, format!("cannot assign {t} to global `{name}` of type {ty}"));
                    }
                    self.emit(Instr::abx(Op::SetGlobal, tmp, gi));
                } else {
                    return self.err(target.pos, format!("undefined variable `{name}`"));
                }
            }
            ExprKind::Index(arr, idx) => {
                let (a, at) = self.reg_of(arr)?;
                let (i, it) = self.reg_of(idx)?;
                if it != Ty::Int {
                    return self.err(idx.pos, format!("index must be int, found {it}"));
                }
                let elem = match &at {
                    Ty::Array(e) => (**e).clone(),
                    Ty::Bytes => Ty::Int,
                    other => return self.err(arr.pos, format!("cannot index into {other}")),
                };
                let v = self.alloc()?;
                let t = self.expr(rhs, v, Some(&elem))?;
                if !assignable(&t, &elem) {
                    return self.err(rhs.pos, format!("cannot store {t} in an element of type {elem}"));
                }
                self.abc(if at == Ty::Bytes { Op::ByteSet } else { Op::ArrSet }, a, i, v);
            }
            ExprKind::Field(obj, fname) => {
                let (o, ot) = self.reg_of(obj)?;
                let Ty::Struct(sn) = &ot else {
                    return self.err(obj.pos, format!("{ot} has no fields"));
                };
                let (fi, fty) = self.struct_field(sn, fname, target.pos)?;
                let v = self.alloc()?;
                let t = self.expr(rhs, v, Some(&fty))?;
                if !assignable(&t, &fty) {
                    return self.err(rhs.pos, format!("cannot assign {t} to field `{fname}` of type {fty}"));
                }
                self.abc(Op::SetField, o, v, fi);
            }
            _ => return self.err(target.pos, "invalid assignment target"),
        }
        Ok(())
    }

    // ================================================================ expressions

    /// Jump to `target` when the boolean `e` equals `when`.
    fn cond_jump(&mut self, e: &Expr, when: bool, target: Label) -> R<()> {
        self.pos = e.pos;
        match &e.kind {
            ExprKind::Unary(UnOp::Not, inner) => return self.cond_jump(inner, !when, target),
            ExprKind::Binary(BinOp::And, a, b) => {
                if !when {
                    self.cond_jump(a, false, target)?;
                    return self.cond_jump(b, false, target);
                }
                let skip = self.label();
                self.cond_jump(a, false, skip)?;
                self.cond_jump(b, true, target)?;
                self.bind(skip);
                return Ok(());
            }
            ExprKind::Binary(BinOp::Or, a, b) => {
                if when {
                    self.cond_jump(a, true, target)?;
                    return self.cond_jump(b, true, target);
                }
                let skip = self.label();
                self.cond_jump(a, true, skip)?;
                self.cond_jump(b, false, target)?;
                self.bind(skip);
                return Ok(());
            }
            _ => {}
        }
        let mark = self.next;
        let (r, t) = self.reg_of(e)?;
        if t != Ty::Bool {
            return self.err(e.pos, format!("condition must be bool, found {t}"));
        }
        self.jump(if when { Op::Jt } else { Op::Jf }, r, target);
        self.next = mark;
        Ok(())
    }

    fn reg_of(&mut self, e: &Expr) -> R<(u8, Ty)> {
        self.reg_of_hint(e, None)
    }

    /// Get `e` in some register without copying locals. Temporaries stay
    /// allocated until the caller resets `self.next`.
    fn reg_of_hint(&mut self, e: &Expr, hint: Option<&Ty>) -> R<(u8, Ty)> {
        self.pos = e.pos;
        match &e.kind {
            ExprKind::Var(n) => {
                if let Some((r, t)) = self.lookup(n) {
                    return Ok((r, t));
                }
            }
            ExprKind::Call(name, args) => {
                let (r, t) = self.call_expr(name, args, e.pos)?;
                if t == Ty::Void {
                    return self.err(e.pos, format!("`{name}` returns no value"));
                }
                return Ok((r, t));
            }
            _ => {}
        }
        let t = self.alloc()?;
        let ty = self.expr(e, t, hint)?;
        Ok((t, ty))
    }

    /// Compile `e` into register `dst`, leaving `self.next` unchanged.
    fn expr(&mut self, e: &Expr, dst: u8, hint: Option<&Ty>) -> R<Ty> {
        self.pos = e.pos;
        let mark = self.next;
        let r = self.expr_inner(e, dst, hint);
        self.next = mark;
        r
    }

    fn expr_inner(&mut self, e: &Expr, dst: u8, hint: Option<&Ty>) -> R<Ty> {
        match &e.kind {
            ExprKind::Int(v) => {
                self.load_int(dst, *v)?;
                Ok(Ty::Int)
            }
            ExprKind::Float(v) => {
                let k = self.cx.konst(e.pos, Const::Float(*v))?;
                self.emit(Instr::abx(Op::LoadK, dst, k));
                Ok(Ty::Float)
            }
            ExprKind::Str(s) => {
                let k = self.cx.konst(e.pos, Const::Str(s.clone()))?;
                self.emit(Instr::abx(Op::LoadK, dst, k));
                Ok(Ty::Str)
            }
            ExprKind::Bool(b) => {
                self.load_int(dst, *b as i64)?;
                Ok(Ty::Bool)
            }
            ExprKind::Nil => {
                self.abc(Op::LoadNil, dst, 0, 0);
                Ok(Ty::Nil)
            }
            ExprKind::Var(n) => {
                if let Some((r, t)) = self.lookup(n) {
                    self.mv(dst, r);
                    Ok(t)
                } else if let Some((gi, t)) = self.cx.globals.get(n).cloned() {
                    self.emit(Instr::abx(Op::GetGlobal, dst, gi));
                    Ok(t)
                } else {
                    self.err(e.pos, format!("undefined variable `{n}`"))
                }
            }
            ExprKind::Unary(op, inner) => {
                let (r, t) = self.reg_of(inner)?;
                match (op, &t) {
                    (UnOp::Neg, Ty::Int) => self.abc(Op::Neg, dst, r, 0),
                    (UnOp::Neg, Ty::Float) => self.abc(Op::FNeg, dst, r, 0),
                    (UnOp::Not, Ty::Bool) => self.abc(Op::Not, dst, r, 0),
                    (UnOp::BitNot, Ty::Int) => self.abc(Op::BNot, dst, r, 0),
                    _ => return self.err(e.pos, format!("operator cannot be applied to {t}")),
                }
                Ok(t)
            }
            ExprKind::Binary(BinOp::And | BinOp::Or, ..) => self.logical(e, dst),
            ExprKind::Binary(op, a, b) => self.binary(e.pos, *op, a, b, dst),
            ExprKind::Call(name, args) => {
                let (r, t) = self.call_expr(name, args, e.pos)?;
                if t == Ty::Void {
                    return self.err(e.pos, format!("`{name}` returns no value"));
                }
                self.mv(dst, r);
                Ok(t)
            }
            ExprKind::Index(arr, idx) => {
                let (a, at) = self.reg_of(arr)?;
                let (i, it) = self.reg_of(idx)?;
                if it != Ty::Int {
                    return self.err(idx.pos, format!("index must be int, found {it}"));
                }
                match at {
                    Ty::Array(elem) => {
                        self.abc(Op::ArrGet, dst, a, i);
                        Ok(*elem)
                    }
                    Ty::Bytes => {
                        self.abc(Op::ByteGet, dst, a, i);
                        Ok(Ty::Int)
                    }
                    Ty::Str => self.err(arr.pos, "strings cannot be indexed; use str_at(s, i)"),
                    other => self.err(arr.pos, format!("cannot index into {other}")),
                }
            }
            ExprKind::Field(obj, name) => {
                let (o, ot) = self.reg_of(obj)?;
                let Ty::Struct(sn) = &ot else {
                    return self.err(obj.pos, format!("{ot} has no fields"));
                };
                let (fi, fty) = self.struct_field(sn, name, e.pos)?;
                self.abc(Op::GetField, dst, o, fi);
                Ok(fty)
            }
            ExprKind::ArrayLit(items) => self.array_lit(e.pos, items, dst, hint),
            ExprKind::ArrayRepeat(v, n) => self.array_repeat(e.pos, v, n, dst, hint),
            ExprKind::StructLit(name, fields) => self.struct_lit(e.pos, name, fields, dst),
            ExprKind::Cast(inner, target) => {
                self.cx.check_ty(target, e.pos, false, false)?;
                let (r, t) = self.reg_of(inner)?;
                match (&t, target) {
                    (Ty::Int, Ty::Float) => self.abc(Op::I2F, dst, r, 0),
                    (Ty::Float, Ty::Int) => self.abc(Op::F2I, dst, r, 0),
                    (Ty::Int, Ty::Int) | (Ty::Float, Ty::Float) | (Ty::Bool, Ty::Int) | (Ty::Bool, Ty::Bool) => {
                        self.mv(dst, r)
                    }
                    _ => return self.err(e.pos, format!("cannot cast {t} to {target}")),
                }
                Ok(target.clone())
            }
        }
    }

    fn logical(&mut self, e: &Expr, dst: u8) -> R<Ty> {
        let ExprKind::Binary(op, a, b) = &e.kind else { unreachable!() };
        let end = self.label();
        let ta = self.expr(a, dst, None)?;
        if ta != Ty::Bool {
            return self.err(a.pos, format!("operands of `&&`/`||` must be bool, found {ta}"));
        }
        self.jump(if *op == BinOp::And { Op::Jf } else { Op::Jt }, dst, end);
        let tb = self.expr(b, dst, None)?;
        if tb != Ty::Bool {
            return self.err(b.pos, format!("operands of `&&`/`||` must be bool, found {tb}"));
        }
        self.bind(end);
        Ok(Ty::Bool)
    }

    fn binary(&mut self, pos: Pos, op: BinOp, a: &Expr, b: &Expr, dst: u8) -> R<Ty> {
        let (l, lt) = self.reg_of(a)?;
        let (r, rt) = self.reg_of(b)?;
        let bad = |this: &Self| -> R<Ty> {
            this.err(pos, format!("operator cannot be applied to {lt} and {rt}"))
        };
        use BinOp::*;
        match op {
            Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor | Shl | Shr => {
                if lt != rt {
                    return bad(self);
                }
                let o = match (&lt, op) {
                    (Ty::Int, Add) => Op::Add,
                    (Ty::Int, Sub) => Op::Sub,
                    (Ty::Int, Mul) => Op::Mul,
                    (Ty::Int, Div) => Op::Div,
                    (Ty::Int, Rem) => Op::Rem,
                    (Ty::Int, BitAnd) => Op::And,
                    (Ty::Int, BitOr) => Op::Or,
                    (Ty::Int, BitXor) => Op::Xor,
                    (Ty::Int, Shl) => Op::Shl,
                    (Ty::Int, Shr) => Op::Shr,
                    (Ty::Float, Add) => Op::FAdd,
                    (Ty::Float, Sub) => Op::FSub,
                    (Ty::Float, Mul) => Op::FMul,
                    (Ty::Float, Div) => Op::FDiv,
                    (Ty::Str, Add) => Op::Concat,
                    _ => return bad(self),
                };
                self.abc(o, dst, l, r);
                Ok(lt)
            }
            Lt | Le | Gt | Ge => {
                if lt != rt {
                    return bad(self);
                }
                match (&lt, op) {
                    (Ty::Int, Lt) => self.abc(Op::Lt, dst, l, r),
                    (Ty::Int, Le) => self.abc(Op::Le, dst, l, r),
                    (Ty::Int, Gt) => self.abc(Op::Gt, dst, l, r),
                    (Ty::Int, Ge) => self.abc(Op::Ge, dst, l, r),
                    (Ty::Float, Lt) => self.abc(Op::FLt, dst, l, r),
                    (Ty::Float, Le) => self.abc(Op::FLe, dst, l, r),
                    (Ty::Float, Gt) => self.abc(Op::FLt, dst, r, l),
                    (Ty::Float, Ge) => self.abc(Op::FLe, dst, r, l),
                    _ => return bad(self),
                }
                Ok(Ty::Bool)
            }
            Eq | Ne => {
                let comparable = lt == rt
                    || (lt == Ty::Nil && rt.is_ref())
                    || (rt == Ty::Nil && lt.is_ref());
                if !comparable || lt == Ty::Void {
                    return bad(self);
                }
                if lt == Ty::Float {
                    self.abc(Op::FEq, dst, l, r);
                    if op == Ne {
                        self.abc(Op::Not, dst, dst, 0);
                    }
                } else {
                    self.abc(if op == Eq { Op::Eq } else { Op::Ne }, dst, l, r);
                }
                Ok(Ty::Bool)
            }
            And | Or => unreachable!("handled by logical()"),
        }
    }

    fn array_lit(&mut self, pos: Pos, items: &[Expr], dst: u8, hint: Option<&Ty>) -> R<Ty> {
        let hint_elem = match hint {
            Some(Ty::Array(t)) => Some((**t).clone()),
            _ => None,
        };
        let n = self.alloc()?;
        self.load_int(n, items.len() as i64)?;
        self.abc(Op::NewArray, dst, n, 0);
        let mut elem = hint_elem.clone();
        for (k, it) in items.iter().enumerate() {
            let mark = self.next;
            let v = self.alloc()?;
            let t = self.expr(it, v, elem.as_ref())?;
            match &elem {
                None => {
                    if t == Ty::Nil {
                        return self.err(it.pos, "cannot infer the element type from `nil`; annotate the variable");
                    }
                    elem = Some(t);
                }
                Some(want) => {
                    if !assignable(&t, want) {
                        return self.err(it.pos, format!("array element has type {t}, expected {want}"));
                    }
                }
            }
            let i = self.alloc()?;
            self.load_int(i, k as i64)?;
            self.abc(Op::ArrSet, dst, i, v);
            self.next = mark;
        }
        match elem {
            Some(t) => Ok(Ty::Array(Box::new(t))),
            None => self.err(pos, "cannot infer the element type of an empty array; annotate the variable"),
        }
    }

    fn array_repeat(&mut self, pos: Pos, v: &Expr, n: &Expr, dst: u8, hint: Option<&Ty>) -> R<Ty> {
        let hint_elem = match hint {
            Some(Ty::Array(t)) => Some((**t).clone()),
            _ => None,
        };
        let (nr, nt) = self.reg_of(n)?;
        if nt != Ty::Int {
            return self.err(n.pos, format!("array length must be int, found {nt}"));
        }
        self.abc(Op::NewArray, dst, nr, 0);
        let tv = self.alloc()?;
        let vt = self.expr(v, tv, hint_elem.as_ref())?;
        let elem = match hint_elem {
            Some(w) => {
                if !assignable(&vt, &w) {
                    return self.err(v.pos, format!("array element has type {vt}, expected {w}"));
                }
                w
            }
            None if vt == Ty::Nil => return self.err(pos, "cannot infer the element type from `nil`; annotate the variable"),
            None => vt,
        };
        let (i, one, c) = (self.alloc()?, self.alloc()?, self.alloc()?);
        self.load_int(i, 0)?;
        self.load_int(one, 1)?;
        let (top, end) = (self.label(), self.label());
        self.bind(top);
        self.abc(Op::Lt, c, i, nr);
        self.jump(Op::Jf, c, end);
        self.abc(Op::ArrSet, dst, i, tv);
        self.abc(Op::Add, i, i, one);
        self.jump(Op::Jmp, 0, top);
        self.bind(end);
        Ok(Ty::Array(Box::new(elem)))
    }

    fn struct_lit(&mut self, pos: Pos, name: &str, fields: &[(String, Expr, Pos)], dst: u8) -> R<Ty> {
        let Some(decl) = self.cx.structs.get(name).cloned() else {
            return self.err(pos, format!("unknown struct `{name}`"));
        };
        let mut seen = HashSet::new();
        for (fname, _, fpos) in fields {
            if !decl.iter().any(|(n, _)| n == fname) {
                return self.err(*fpos, format!("struct `{name}` has no field `{fname}`"));
            }
            if !seen.insert(fname.as_str()) {
                return self.err(*fpos, format!("field `{fname}` given twice"));
            }
        }
        if let Some((missing, _)) = decl.iter().find(|(n, _)| !seen.contains(n.as_str())) {
            return self.err(pos, format!("missing field `{missing}` in `{name}` literal"));
        }
        self.emit(Instr::abx(Op::NewObj, dst, decl.len() as u16));
        for (fname, v, _) in fields {
            let mark = self.next;
            let (fi, fty) = self.struct_field(name, fname, pos)?;
            let tmp = self.alloc()?;
            let t = self.expr(v, tmp, Some(&fty))?;
            if !assignable(&t, &fty) {
                return self.err(v.pos, format!("field `{fname}` has type {fty}, found {t}"));
            }
            self.abc(Op::SetField, dst, tmp, fi);
            self.next = mark;
        }
        Ok(Ty::Struct(name.to_owned()))
    }

    /// Replace the bool in `r` (stored as int 0/1) by the string "true"/"false",
    /// so `println(x < y)` prints something readable.
    fn bool_to_str(&mut self, r: u8) -> R<()> {
        let kt = self.cx.konst(self.pos, Const::Str("true".into()))?;
        let kf = self.cx.konst(self.pos, Const::Str("false".into()))?;
        let (is_false, end) = (self.label(), self.label());
        self.jump(Op::Jf, r, is_false);
        self.emit(Instr::abx(Op::LoadK, r, kt));
        self.jump(Op::Jmp, 0, end);
        self.bind(is_false);
        self.emit(Instr::abx(Op::LoadK, r, kf));
        self.bind(end);
        Ok(())
    }

    /// Compile a call. Returns the register holding the result (`self.next`
    /// is left just above it).
    fn call_expr(&mut self, name: &str, args: &[Expr], pos: Pos) -> R<(u8, Ty)> {
        self.pos = pos;
        // intrinsics map straight onto instructions
        if name == "len" || name == "new_bytes" {
            if args.len() != 1 {
                return self.err(pos, format!("`{name}` takes 1 argument, got {}", args.len()));
            }
            let d = self.alloc()?;
            let (a, t) = self.reg_of(&args[0])?;
            let ret = if name == "len" {
                if !matches!(t, Ty::Str | Ty::Array(_) | Ty::Bytes | Ty::Struct(_)) {
                    return self.err(args[0].pos, format!("`len` expects a string, array, bytes or struct, found {t}"));
                }
                self.abc(Op::Len, d, a, 0);
                Ty::Int
            } else {
                if t != Ty::Int {
                    return self.err(args[0].pos, format!("`new_bytes` expects an int length, found {t}"));
                }
                self.abc(Op::NewBytes, d, a, 0);
                Ty::Bytes
            };
            self.next = d as usize + 1;
            return Ok((d, ret));
        }

        enum Callee {
            Func(u32),
            Host(u16),
        }
        let (callee, params, ret) = if let Some(sig) = self.cx.funcs.get(name).cloned() {
            (Callee::Func(sig.idx), sig.params, sig.ret)
        } else if let Some(x) = self.cx.externs.get(name).cloned() {
            let i = self.cx.import(&x.module, name, x.params.len());
            (Callee::Host(i), x.params, x.ret)
        } else if let Some((host, params, ret)) = builtin(name) {
            let i = self.cx.import("env", host, params.len());
            (Callee::Host(i), params, ret)
        } else {
            return self.err(pos, format!("undefined function `{name}`"));
        };
        if args.len() != params.len() {
            return self.err(pos, format!("`{name}` takes {} argument(s), got {}", params.len(), args.len()));
        }

        let base = self.next;
        if params.is_empty() {
            self.alloc()?; // reserve the result slot
        }
        for (a, want) in args.iter().zip(&params) {
            let r = self.alloc()?;
            let t = self.expr(a, r, Some(want))?;
            if !assignable(&t, want) {
                return self.err(a.pos, format!("argument of type {t} passed where {want} is expected"));
            }
            if *want == Ty::Any && t == Ty::Bool {
                self.bool_to_str(r)?;
            }
        }
        match callee {
            Callee::Func(i) => {
                let i = u16::try_from(i).map_err(|_| CompileError::new(pos, "too many functions"))?;
                self.emit(Instr::abx(Op::Call, base as u8, i));
            }
            Callee::Host(i) => self.emit(Instr::abx(Op::CallHost, base as u8, i)),
        }
        self.next = base + 1;
        Ok((base as u8, ret))
    }
}

// ==================================================================== analysis

fn contains_break(b: &Block) -> bool {
    b.iter().any(|s| match &s.kind {
        StmtKind::Break => true,
        StmtKind::If(_, t, e) => contains_break(t) || e.as_ref().map_or(false, contains_break),
        StmtKind::Block(b) => contains_break(b),
        _ => false, // breaks inside nested loops belong to those loops
    })
}

fn always_returns(b: &Block) -> bool {
    b.iter().any(|s| match &s.kind {
        StmtKind::Return(_) => true,
        StmtKind::If(_, t, Some(e)) => always_returns(t) && always_returns(e),
        StmtKind::Block(b) => always_returns(b),
        StmtKind::While(c, body) => matches!(c.kind, ExprKind::Bool(true)) && !contains_break(body),
        _ => false,
    })
}

// ==================================================================== driver

pub fn compile(items: &[Item]) -> R<Module> {
    let mut cx = Cx::default();

    for it in items {
        if let Item::Struct { name, pos, .. } = it {
            if cx.structs.insert(name.clone(), Vec::new()).is_some() {
                return Err(CompileError::new(*pos, format!("struct `{name}` is defined twice")));
            }
        }
    }
    for it in items {
        if let Item::Struct { name, fields, pos } = it {
            if fields.len() > 256 {
                return Err(CompileError::new(*pos, "a struct can have at most 256 fields"));
            }
            let mut out: Vec<(String, Ty)> = Vec::new();
            for f in fields {
                cx.check_ty(&f.ty, f.pos, false, false)?;
                if out.iter().any(|(n, _)| *n == f.name) {
                    return Err(CompileError::new(f.pos, format!("duplicate field `{}`", f.name)));
                }
                out.push((f.name.clone(), f.ty.clone()));
            }
            cx.structs.insert(name.clone(), out);
        }
    }

    let mut fns: Vec<&Item> = Vec::new();
    for it in items {
        match it {
            Item::Fn { name, params, ret, pos, .. } => {
                if INTRINSICS.contains(&name.as_str()) {
                    return Err(CompileError::new(*pos, format!("`{name}` is a built-in and cannot be redefined")));
                }
                if cx.funcs.contains_key(name) || cx.externs.contains_key(name) {
                    return Err(CompileError::new(*pos, format!("function `{name}` is defined twice")));
                }
                if params.len() > 255 {
                    return Err(CompileError::new(*pos, "too many parameters"));
                }
                for p in params {
                    cx.check_ty(&p.ty, p.pos, false, false)?;
                }
                cx.check_ty(ret, *pos, false, true)?;
                cx.funcs.insert(
                    name.clone(),
                    FnSig { params: params.iter().map(|p| p.ty.clone()).collect(), ret: ret.clone(), idx: fns.len() as u32 },
                );
                fns.push(it);
            }
            Item::Extern { module, name, params, ret, pos } => {
                if INTRINSICS.contains(&name.as_str()) || cx.funcs.contains_key(name) || cx.externs.contains_key(name) {
                    return Err(CompileError::new(*pos, format!("`{name}` is defined twice")));
                }
                if params.len() > 255 {
                    return Err(CompileError::new(*pos, "too many parameters"));
                }
                for p in params {
                    cx.check_ty(&p.ty, p.pos, true, false)?;
                }
                cx.check_ty(ret, *pos, false, true)?;
                cx.externs.insert(
                    name.clone(),
                    ExternSig { module: module.clone(), params: params.iter().map(|p| p.ty.clone()).collect(), ret: ret.clone() },
                );
            }
            Item::Global { name, ty, pos, .. } => {
                cx.check_ty(ty, *pos, false, false)?;
                let idx = cx.globals.len();
                if cx.globals.insert(name.clone(), (idx as u16, ty.clone())).is_some() {
                    return Err(CompileError::new(*pos, format!("global `{name}` is defined twice")));
                }
            }
            Item::Struct { .. } => {}
        }
    }
    if cx.globals.len() > u16::MAX as usize || fns.len() >= u16::MAX as usize {
        return Err(CompileError::new(Pos::default(), "program too large"));
    }

    let mut functions = Vec::new();
    let mut exports = Vec::new();
    for (idx, it) in fns.iter().enumerate() {
        let Item::Fn { name, params, ret, body, public, pos } = it else { unreachable!() };
        let mut fc = Fc::new(&mut cx, ret.clone());
        fc.pos = *pos;
        fc.push_scope();
        let mut seen = HashSet::new();
        for p in params {
            if !seen.insert(p.name.as_str()) {
                return Err(CompileError::new(p.pos, format!("duplicate parameter `{}`", p.name)));
            }
            let r = fc.alloc()?;
            fc.declare(&p.name, r, p.ty.clone());
        }
        fc.block(body)?;
        if *ret != Ty::Void && !always_returns(body) {
            return Err(CompileError::new(*pos, format!("function `{name}` does not return a value on every path")));
        }
        // Always terminate: also gives labels bound at the very end a target.
        fc.emit(Instr::abc(if *ret == Ty::Void { Op::RetNil } else { Op::Unreachable }, 0, 0, 0));
        functions.push(fc.finish(name, params.len())?);
        if *public || name == "main" {
            exports.push(Export { name: name.clone(), func: idx as u32 });
        }
    }

    // synthesized entry point: initialise globals, then run main
    let main = cx.funcs.get("main").cloned();
    if let Some(m) = &main {
        if !m.params.is_empty() {
            let pos = items
                .iter()
                .find_map(|i| match i {
                    Item::Fn { name, pos, .. } if name == "main" => Some(*pos),
                    _ => None,
                })
                .unwrap_or_default();
            return Err(CompileError::new(pos, "`main` must take no parameters"));
        }
    }
    let globals_init: Vec<&Item> = items.iter().filter(|i| matches!(i, Item::Global { .. })).collect();
    let mut start = None;
    if main.is_some() || !globals_init.is_empty() {
        let ret = main.as_ref().map_or(Ty::Void, |m| m.ret.clone());
        let mut fc = Fc::new(&mut cx, ret.clone());
        fc.push_scope();
        for g in globals_init {
            let Item::Global { name, ty, init, pos } = g else { unreachable!() };
            fc.pos = *pos;
            let tmp = fc.alloc()?;
            let t = fc.expr(init, tmp, Some(ty))?;
            if !assignable(&t, ty) {
                return Err(CompileError::new(init.pos, format!("global `{name}: {ty}` initialised with {t}")));
            }
            let gi = fc.cx.globals[name].0;
            fc.emit(Instr::abx(Op::SetGlobal, tmp, gi));
            fc.next = tmp as usize;
        }
        match &main {
            Some(m) => {
                let base = fc.alloc()?;
                fc.emit(Instr::abx(Op::Call, base, m.idx as u16));
                fc.emit(if ret == Ty::Void { Instr::abc(Op::RetNil, 0, 0, 0) } else { Instr::abc(Op::Ret, base, 0, 0) });
            }
            None => fc.emit(Instr::abc(Op::RetNil, 0, 0, 0)),
        }
        start = Some(functions.len() as u32);
        functions.push(fc.finish("__start", 0)?);
    }

    Ok(Module {
        consts: cx.consts,
        imports: cx.imports,
        functions,
        exports,
        globals: cx.globals.len() as u16,
        start,
    })
}
