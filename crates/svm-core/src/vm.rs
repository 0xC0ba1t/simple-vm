use crate::trap::{TraceEntry, Trap, VmError};
use std::fmt;
use std::rc::Rc;
use svm_bytecode::{verify, Const, Function, Instr, Module, Op, VerifyError};
use svm_memory::{Heap, HeapConfig, MemError, Object, Value};

/// A host (native) function callable from bytecode via `callh`.
///
/// It receives the heap and exactly `nparams` argument values and returns a
/// single value. Host functions must not hold on to `Value::Ref`s between
/// calls: only the VM's roots keep objects alive.
pub type HostFn = Rc<dyn Fn(&mut Heap, &[Value]) -> Result<Value, Trap>>;

#[derive(Debug, Clone)]
pub struct VmConfig {
    /// Maximum call depth.
    pub max_frames: usize,
    /// Maximum register-stack size in values.
    pub max_stack: usize,
    /// Instruction budget per `call` (None = unlimited).
    pub fuel: Option<u64>,
    pub heap: HeapConfig,
}

impl Default for VmConfig {
    fn default() -> Self {
        VmConfig { max_frames: 100_000, max_stack: 1 << 21, fuel: None, heap: HeapConfig::default() }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct VmStats {
    pub instructions: u64,
}

#[derive(Debug)]
pub enum VmInitError {
    Verify(VerifyError),
    HostCount { expected: usize, got: usize },
    Mem(MemError),
}

impl fmt::Display for VmInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmInitError::Verify(e) => write!(f, "{e}"),
            VmInitError::HostCount { expected, got } => {
                write!(f, "module declares {expected} imports but {got} host functions were supplied")
            }
            VmInitError::Mem(e) => write!(f, "could not allocate constants: {e}"),
        }
    }
}
impl std::error::Error for VmInitError {}

#[derive(Clone, Copy)]
struct Frame {
    func: u32,
    /// Saved program counter (next instruction) while a callee runs.
    pc: usize,
    /// Index into the stack of this frame's r0.
    base: usize,
    /// Stack slot that receives the return value.
    ret_slot: usize,
}

pub struct Vm {
    module: Module,
    hosts: Vec<HostFn>,
    heap: Heap,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    globals: Vec<Value>,
    consts: Vec<Value>,
    cfg: VmConfig,
    stats: VmStats,
}

fn index(v: Value, len: usize) -> Result<usize, Trap> {
    match v {
        Value::Int(i) if i >= 0 && (i as u64) < len as u64 => Ok(i as usize),
        Value::Int(index) => Err(Trap::OutOfBounds { index, len }),
        _ => Err(Trap::TypeMismatch("int index")),
    }
}

fn size_of(v: Value) -> Result<usize, Trap> {
    match v {
        Value::Int(i) if i >= 0 => Ok(usize::try_from(i).unwrap_or(usize::MAX)),
        Value::Int(_) => Err(Trap::NegativeSize),
        _ => Err(Trap::TypeMismatch("int size")),
    }
}

fn values_equal(heap: &Heap, x: Value, y: Value) -> bool {
    match (x, y) {
        (Value::Ref(a), Value::Ref(b)) => {
            a == b
                || matches!((heap.get(a), heap.get(b)), (Ok(Object::Str(s)), Ok(Object::Str(t))) if s == t)
        }
        _ => x == y,
    }
}

impl Vm {
    /// Create a VM for `module`. The module is verified here; `hosts` must be
    /// parallel to `module.imports`.
    pub fn new(module: Module, hosts: Vec<HostFn>, cfg: VmConfig) -> Result<Vm, VmInitError> {
        verify(&module).map_err(VmInitError::Verify)?;
        if hosts.len() != module.imports.len() {
            return Err(VmInitError::HostCount { expected: module.imports.len(), got: hosts.len() });
        }
        let mut heap = Heap::new(cfg.heap.clone());
        let mut consts = Vec::with_capacity(module.consts.len());
        for c in &module.consts {
            consts.push(match c {
                Const::Int(i) => Value::Int(*i),
                Const::Float(f) => Value::Float(*f),
                Const::Str(s) => Value::Ref(heap.alloc_str(s.clone()).map_err(VmInitError::Mem)?),
            });
        }
        let globals = vec![Value::Nil; module.globals as usize];
        Ok(Vm { module, hosts, heap, stack: Vec::new(), frames: Vec::new(), globals, consts, cfg, stats: VmStats::default() })
    }

    pub fn module(&self) -> &Module {
        &self.module
    }
    pub fn heap(&self) -> &Heap {
        &self.heap
    }
    /// Allocate on the VM's heap (e.g. to build string arguments). The result
    /// is only guaranteed to stay alive if it is passed straight into `call`.
    pub fn heap_mut(&mut self) -> &mut Heap {
        &mut self.heap
    }
    pub fn stats(&self) -> VmStats {
        self.stats
    }
    pub fn global(&self, i: usize) -> Option<Value> {
        self.globals.get(i).copied()
    }

    /// Run function `func` with `args` to completion.
    ///
    /// Each call starts with a fresh stack and a fresh fuel budget; globals
    /// and the heap persist between calls. Heap references in the returned
    /// value are valid until the next call (a collection may free them
    /// unless they are passed back in as arguments).
    pub fn call(&mut self, func: u32, args: &[Value]) -> Result<Value, VmError> {
        let Some(f) = self.module.functions.get(func as usize) else {
            return Err(Trap::InvalidCall(format!("no function {func}")).into());
        };
        if args.len() != f.nparams as usize {
            return Err(Trap::InvalidCall(format!(
                "`{}` takes {} arguments, got {}",
                f.name,
                f.nparams,
                args.len()
            ))
            .into());
        }
        let nregs = f.nregs as usize;
        self.frames.clear();
        self.stack.clear();
        self.stack.resize(nregs, Value::Nil);
        self.stack[..args.len()].copy_from_slice(args);
        self.frames.push(Frame { func, pc: 0, base: 0, ret_slot: 0 });
        let r = self.exec();
        let out = match r {
            Ok(v) => Ok(v),
            Err(trap) => Err(VmError { trap, trace: self.backtrace() }),
        };
        self.frames.clear();
        out
    }

    fn backtrace(&self) -> Vec<TraceEntry> {
        self.frames
            .iter()
            .rev()
            .map(|f| TraceEntry {
                function: self.module.functions[f.func as usize].name.clone(),
                pc: f.pc.saturating_sub(1),
            })
            .collect()
    }

    fn exec(&mut self) -> Result<Value, Trap> {
        let Vm { module, hosts, heap, stack, frames, globals, consts, cfg, stats } = self;
        let module: &Module = module;

        let mut fuel = cfg.fuel;
        let mut steps: u64 = 0;
        let top = *frames.last().unwrap();
        let mut base = top.base;
        let mut pc = top.pc;
        let mut func: &Function = &module.functions[top.func as usize];
        let mut code: &[Instr] = &func.code;

        let result: Result<Value, Trap> = 'run: loop {
            // Record the faulting pc in the innermost frame and leave the loop.
            macro_rules! throw {
                ($e:expr) => {{
                    let e = $e;
                    frames.last_mut().unwrap().pc = pc;
                    break 'run Err(e);
                }};
            }
            macro_rules! tri {
                ($e:expr) => {
                    match $e {
                        Ok(v) => v,
                        Err(e) => throw!(Trap::from(e)),
                    }
                };
            }

            if let Some(f) = fuel.as_mut() {
                if *f == 0 {
                    pc += 1;
                    throw!(Trap::FuelExhausted);
                }
                *f -= 1;
            }
            steps += 1;

            let ins = code[pc];
            pc += 1;
            let Some(op) = ins.opcode() else { throw!(Trap::Unreachable) };
            let (a, b, c) = (ins.a() as usize, ins.b() as usize, ins.c() as usize);
            let bx = ins.bx() as usize;

            macro_rules! int2 {
                (|$x:ident, $y:ident| $e:expr) => {{
                    match (stack[base + b], stack[base + c]) {
                        (Value::Int($x), Value::Int($y)) => {
                            let v = $e;
                            stack[base + a] = Value::Int(v);
                        }
                        _ => throw!(Trap::TypeMismatch("int operands")),
                    }
                }};
            }
            macro_rules! icmp {
                (|$x:ident, $y:ident| $e:expr) => {{
                    match (stack[base + b], stack[base + c]) {
                        (Value::Int($x), Value::Int($y)) => stack[base + a] = Value::Int(($e) as i64),
                        _ => throw!(Trap::TypeMismatch("int operands")),
                    }
                }};
            }
            macro_rules! fl2 {
                (|$x:ident, $y:ident| $e:expr) => {{
                    match (stack[base + b], stack[base + c]) {
                        (Value::Float($x), Value::Float($y)) => stack[base + a] = Value::Float($e),
                        _ => throw!(Trap::TypeMismatch("float operands")),
                    }
                }};
            }
            macro_rules! fcmp {
                (|$x:ident, $y:ident| $e:expr) => {{
                    match (stack[base + b], stack[base + c]) {
                        (Value::Float($x), Value::Float($y)) => stack[base + a] = Value::Int(($e) as i64),
                        _ => throw!(Trap::TypeMismatch("float operands")),
                    }
                }};
            }
            // Safe point: roots are the live register window, globals, constants.
            macro_rules! gc_point {
                () => {
                    if heap.should_collect() {
                        let top = base + func.nregs as usize;
                        heap.collect(stack[..top].iter().chain(globals.iter()).chain(consts.iter()).copied());
                    }
                };
            }
            macro_rules! push_frame {
                ($fi:expr, $nb:expr, $ret:expr) => {{
                    let fi: usize = $fi;
                    let nb: usize = $nb;
                    let ret: usize = $ret;
                    let callee = &module.functions[fi];
                    let need = nb + callee.nregs as usize;
                    if frames.len() >= cfg.max_frames || need > cfg.max_stack {
                        throw!(Trap::StackOverflow);
                    }
                    if stack.len() < need {
                        stack.resize(need, Value::Nil);
                    }
                    // Non-parameter registers start as nil so stale values from
                    // earlier frames can never be observed (or dangle).
                    for s in &mut stack[nb + callee.nparams as usize..need] {
                        *s = Value::Nil;
                    }
                    frames.last_mut().unwrap().pc = pc;
                    frames.push(Frame { func: fi as u32, pc: 0, base: nb, ret_slot: ret });
                    func = callee;
                    code = &callee.code;
                    base = nb;
                    pc = 0;
                }};
            }

            match op {
                Op::Nop => {}
                Op::Halt => break 'run Ok(Value::Nil),
                Op::Unreachable => throw!(Trap::Unreachable),

                Op::Move => stack[base + a] = stack[base + b],
                Op::LoadK => stack[base + a] = consts[bx],
                Op::LoadI => stack[base + a] = Value::Int(ins.sbx() as i64),
                Op::LoadNil => stack[base + a] = Value::Nil,

                Op::Add => int2!(|x, y| x.wrapping_add(y)),
                Op::Sub => int2!(|x, y| x.wrapping_sub(y)),
                Op::Mul => int2!(|x, y| x.wrapping_mul(y)),
                Op::Div => int2!(|x, y| {
                    if y == 0 {
                        throw!(Trap::DivideByZero)
                    }
                    x.wrapping_div(y)
                }),
                Op::Rem => int2!(|x, y| {
                    if y == 0 {
                        throw!(Trap::DivideByZero)
                    }
                    x.wrapping_rem(y)
                }),
                Op::And => int2!(|x, y| x & y),
                Op::Or => int2!(|x, y| x | y),
                Op::Xor => int2!(|x, y| x ^ y),
                Op::Shl => int2!(|x, y| x.wrapping_shl(y as u32)),
                Op::Shr => int2!(|x, y| x.wrapping_shr(y as u32)),
                Op::Neg => match stack[base + b] {
                    Value::Int(x) => stack[base + a] = Value::Int(x.wrapping_neg()),
                    _ => throw!(Trap::TypeMismatch("int operand")),
                },
                Op::Not => stack[base + a] = Value::Int(!stack[base + b].truthy() as i64),
                Op::BNot => match stack[base + b] {
                    Value::Int(x) => stack[base + a] = Value::Int(!x),
                    _ => throw!(Trap::TypeMismatch("int operand")),
                },

                Op::FAdd => fl2!(|x, y| x + y),
                Op::FSub => fl2!(|x, y| x - y),
                Op::FMul => fl2!(|x, y| x * y),
                Op::FDiv => fl2!(|x, y| x / y),
                Op::FNeg => match stack[base + b] {
                    Value::Float(x) => stack[base + a] = Value::Float(-x),
                    _ => throw!(Trap::TypeMismatch("float operand")),
                },
                Op::I2F => match stack[base + b] {
                    Value::Int(x) => stack[base + a] = Value::Float(x as f64),
                    _ => throw!(Trap::TypeMismatch("int operand")),
                },
                Op::F2I => match stack[base + b] {
                    Value::Float(x) => stack[base + a] = Value::Int(x as i64),
                    _ => throw!(Trap::TypeMismatch("float operand")),
                },

                Op::Eq => stack[base + a] = Value::Int(values_equal(heap, stack[base + b], stack[base + c]) as i64),
                Op::Ne => stack[base + a] = Value::Int(!values_equal(heap, stack[base + b], stack[base + c]) as i64),
                Op::Lt => icmp!(|x, y| x < y),
                Op::Le => icmp!(|x, y| x <= y),
                Op::Gt => icmp!(|x, y| x > y),
                Op::Ge => icmp!(|x, y| x >= y),
                Op::FEq => fcmp!(|x, y| x == y),
                Op::FLt => fcmp!(|x, y| x < y),
                Op::FLe => fcmp!(|x, y| x <= y),
                Op::IsNil => stack[base + a] = Value::Int(matches!(stack[base + b], Value::Nil) as i64),

                Op::Jmp => pc = (pc as isize + ins.sbx() as isize) as usize,
                Op::Jt => {
                    if stack[base + a].truthy() {
                        pc = (pc as isize + ins.sbx() as isize) as usize;
                    }
                }
                Op::Jf => {
                    if !stack[base + a].truthy() {
                        pc = (pc as isize + ins.sbx() as isize) as usize;
                    }
                }

                Op::Call => push_frame!(bx, base + a, base + a),
                Op::CallInd => {
                    let fi = match stack[base + a] {
                        Value::Func(i) => i as usize,
                        _ => throw!(Trap::TypeMismatch("function reference")),
                    };
                    let Some(callee) = module.functions.get(fi) else {
                        throw!(Trap::InvalidCall(format!("no function {fi}")))
                    };
                    if callee.nparams as usize != b {
                        throw!(Trap::InvalidCall(format!(
                            "`{}` takes {} arguments, called with {}",
                            callee.name, callee.nparams, b
                        )))
                    }
                    push_frame!(fi, base + a + 1, base + a);
                }
                Op::CallHost => {
                    gc_point!();
                    let n = module.imports[bx].nparams as usize;
                    let r = (*hosts[bx])(heap, &stack[base + a..base + a + n]);
                    stack[base + a] = tri!(r);
                }
                Op::Ret | Op::RetNil => {
                    let v = if op == Op::Ret { stack[base + a] } else { Value::Nil };
                    let done = frames.pop().unwrap();
                    stack[done.ret_slot] = v;
                    match frames.last() {
                        None => break 'run Ok(v),
                        Some(t) => {
                            base = t.base;
                            pc = t.pc;
                            func = &module.functions[t.func as usize];
                            code = &func.code;
                        }
                    }
                }
                Op::FuncRef => stack[base + a] = Value::Func(bx as u32),

                Op::GetGlobal => stack[base + a] = globals[bx],
                Op::SetGlobal => globals[bx] = stack[base + a],

                Op::NewArray => {
                    let n = tri!(size_of(stack[base + b]));
                    gc_point!();
                    let h = tri!(heap.alloc_array(n));
                    stack[base + a] = Value::Ref(h);
                }
                Op::ArrGet => {
                    let arr = tri!(heap.array(stack[base + b]));
                    let i = tri!(index(stack[base + c], arr.len()));
                    let v = arr[i];
                    stack[base + a] = v;
                }
                Op::ArrSet => {
                    let (iv, v) = (stack[base + b], stack[base + c]);
                    let arr = tri!(heap.array_mut(stack[base + a]));
                    let i = tri!(index(iv, arr.len()));
                    arr[i] = v;
                }
                Op::Len => {
                    let n = match stack[base + b] {
                        Value::Ref(h) => match tri!(heap.get(h)) {
                            Object::Str(s) => s.len(),
                            Object::Array(v) | Object::Record(v) => v.len(),
                            Object::Bytes(v) => v.len(),
                        },
                        _ => throw!(Trap::TypeMismatch("string, array, record or bytes")),
                    };
                    stack[base + a] = Value::Int(n as i64);
                }

                Op::NewObj => {
                    gc_point!();
                    let h = tri!(heap.alloc_record(bx));
                    stack[base + a] = Value::Ref(h);
                }
                Op::GetField => {
                    let rec = tri!(heap.record(stack[base + b]));
                    let Some(v) = rec.get(c).copied() else {
                        throw!(Trap::OutOfBounds { index: c as i64, len: rec.len() })
                    };
                    stack[base + a] = v;
                }
                Op::SetField => {
                    let v = stack[base + b];
                    let rec = tri!(heap.record_mut(stack[base + a]));
                    let len = rec.len();
                    let Some(slot) = rec.get_mut(c) else {
                        throw!(Trap::OutOfBounds { index: c as i64, len })
                    };
                    *slot = v;
                }

                Op::NewBytes => {
                    let n = tri!(size_of(stack[base + b]));
                    gc_point!();
                    let h = tri!(heap.alloc_bytes(n));
                    stack[base + a] = Value::Ref(h);
                }
                Op::ByteGet => {
                    let bs = tri!(heap.bytes(stack[base + b]));
                    let i = tri!(index(stack[base + c], bs.len()));
                    let v = bs[i];
                    stack[base + a] = Value::Int(v as i64);
                }
                Op::ByteSet => {
                    let (iv, v) = (stack[base + b], stack[base + c]);
                    let Value::Int(v) = v else { throw!(Trap::TypeMismatch("int value")) };
                    let bs = tri!(heap.bytes_mut(stack[base + a]));
                    let i = tri!(index(iv, bs.len()));
                    bs[i] = v as u8;
                }

                Op::Concat => {
                    gc_point!();
                    let s = {
                        let x = tri!(heap.str(stack[base + b]));
                        let y = tri!(heap.str(stack[base + c]));
                        tri!(heap.check(64 + x.len() + y.len()));
                        let mut s = String::with_capacity(x.len() + y.len());
                        s.push_str(x);
                        s.push_str(y);
                        s
                    };
                    let h = tri!(heap.alloc_str(s));
                    stack[base + a] = Value::Ref(h);
                }
            }
        };
        stats.instructions += steps;
        result
    }
}
