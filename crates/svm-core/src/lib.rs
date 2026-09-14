//! The execution engine: call frames, the interpreter loop, traps and GC
//! integration. It knows nothing about loading files or what host functions
//! exist; those are supplied by the runtime layer.

mod trap;
mod value_fmt;
mod vm;

pub use trap::{Trap, TraceEntry, VmError};
pub use value_fmt::format_value;
pub use vm::{HostFn, Vm, VmConfig, VmInitError, VmStats};
