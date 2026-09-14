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

}
