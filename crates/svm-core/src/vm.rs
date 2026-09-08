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

}
