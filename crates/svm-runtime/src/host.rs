use std::collections::HashMap;
use std::rc::Rc;
use svm_core::{HostFn, Trap};
use svm_memory::{Heap, Value};

/// Table of host functions, keyed by `(module, name)`.
#[derive(Default, Clone)]
pub struct HostRegistry {
    fns: HashMap<(String, String), (u8, HostFn)>,
}

impl HostRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `module.name` taking `nparams` arguments. Re-registering
    /// replaces the previous definition.
    pub fn register<F>(&mut self, module: &str, name: &str, nparams: u8, f: F)
    where
        F: Fn(&mut Heap, &[Value]) -> Result<Value, Trap> + 'static,
    {
        self.fns.insert((module.to_owned(), name.to_owned()), (nparams, Rc::new(f)));
    }

    pub(crate) fn resolve(&self, module: &str, name: &str, nparams: u8) -> Result<HostFn, String> {
        match self.fns.get(&(module.to_owned(), name.to_owned())) {
            None => Err(format!("unresolved import `{module}.{name}`")),
            Some((n, _)) if *n != nparams => Err(format!(
                "import `{module}.{name}` declared with {nparams} parameters but the host provides {n}"
            )),
            Some((_, f)) => Ok(f.clone()),
        }
    }
}
