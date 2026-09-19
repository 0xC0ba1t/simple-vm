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

impl From<VmError> for RuntimeError {
    fn from(e: VmError) -> Self {
        RuntimeError::Vm(e)
    }
}

/// A loaded, linked, ready-to-run module.
pub struct Runtime {
    vm: Vm,
    exports: HashMap<String, u32>,
}

impl Runtime {
    /// Decode, verify, link and instantiate a binary module.
    pub fn load(bytes: &[u8], registry: &HostRegistry, cfg: VmConfig) -> Result<Runtime, RuntimeError> {
        let module = Module::decode(bytes).map_err(RuntimeError::Format)?;
        Runtime::from_module(module, registry, cfg)
    }

    pub fn from_module(module: Module, registry: &HostRegistry, cfg: VmConfig) -> Result<Runtime, RuntimeError> {
        svm_bytecode::verify(&module).map_err(RuntimeError::Verify)?;
        let hosts: Vec<HostFn> = module
            .imports
            .iter()
            .map(|i| registry.resolve(&i.module, &i.name, i.nparams))
            .collect::<Result<_, _>>()
            .map_err(RuntimeError::Link)?;
        let exports = module.exports.iter().map(|e| (e.name.clone(), e.func)).collect();
        let vm = Vm::new(module, hosts, cfg).map_err(|e| match e {
            VmInitError::Verify(v) => RuntimeError::Verify(v),
            other => RuntimeError::Init(other.to_string()),
        })?;
        Ok(Runtime { vm, exports })
    }

    pub fn vm(&self) -> &Vm {
        &self.vm
    }
    pub fn vm_mut(&mut self) -> &mut Vm {
        &mut self.vm
    }
    pub fn export_names(&self) -> impl Iterator<Item = &str> {
        self.exports.keys().map(String::as_str)
    }
    pub fn has_export(&self, name: &str) -> bool {
        self.exports.contains_key(name)
    }

    /// Call an exported function by name.
    pub fn call(&mut self, name: &str, args: &[Value]) -> Result<Value, RuntimeError> {
        let f = *self.exports.get(name).ok_or_else(|| RuntimeError::NoSuchExport(name.to_owned()))?;
        Ok(self.vm.call(f, args)?)
    }

    /// Run the module's start function, if it has one.
    pub fn run_start(&mut self) -> Result<Option<Value>, RuntimeError> {
        match self.vm.module().start {
            Some(f) => Ok(Some(self.vm.call(f, &[])?)),
            None => Ok(None),
        }
    }
}
