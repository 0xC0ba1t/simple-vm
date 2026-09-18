//! The runtime: loads modules, links their imports against registered host
//! functions, instantiates a [`Vm`] and exposes a small embedding API.

mod host;
mod stdlib;

pub use host::HostRegistry;
pub use stdlib::{install_stdlib, CaptureBuffer, Out};

pub use svm_core::{format_value, Trap, VmConfig, VmError};
pub use svm_memory::{Handle, HeapConfig, Value};

use std::collections::HashMap;
use std::fmt;
use svm_bytecode::{FormatError, Module, VerifyError};
use svm_core::{HostFn, Vm, VmInitError};

#[derive(Debug)]
pub enum RuntimeError {
    Format(FormatError),
    Verify(VerifyError),
    /// An import could not be resolved against the host registry.
    Link(String),
    Init(String),
    NoSuchExport(String),
    Vm(VmError),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RuntimeError::Format(e) => write!(f, "{e}"),
            RuntimeError::Verify(e) => write!(f, "{e}"),
            RuntimeError::Link(m) => write!(f, "link error: {m}"),
            RuntimeError::Init(m) => write!(f, "{m}"),
            RuntimeError::NoSuchExport(n) => write!(f, "no exported function `{n}`"),
            RuntimeError::Vm(e) => write!(f, "{e}"),
        }
    }
}
impl std::error::Error for RuntimeError {}

