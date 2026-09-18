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

