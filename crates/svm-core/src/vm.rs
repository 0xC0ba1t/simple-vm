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

