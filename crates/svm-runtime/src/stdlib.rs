//! The `env` host module: printing, string helpers, math, clock.

use crate::HostRegistry;
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::time::Instant;
use svm_core::{format_value, Trap};
use svm_memory::Value;

/// Shared output sink used by `env.print` / `env.println`.
pub type Out = Rc<RefCell<dyn Write>>;

/// An in-memory output sink, handy for tests and embedding.
#[derive(Clone, Default)]
pub struct CaptureBuffer(Rc<RefCell<Vec<u8>>>);

impl CaptureBuffer {
    pub fn new() -> Self {
        Self::default()
    }
}
