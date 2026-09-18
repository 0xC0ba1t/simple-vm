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
    pub fn contents(&self) -> String {
        String::from_utf8_lossy(&self.0.borrow()).into_owned()
    }
}

impl Write for CaptureBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn num(v: Value) -> Result<f64, Trap> {
    match v {
        Value::Float(f) => Ok(f),
        Value::Int(i) => Ok(i as f64),
        _ => Err(Trap::TypeMismatch("number")),
    }
}

fn int(v: Value) -> Result<i64, Trap> {
    match v {
        Value::Int(i) => Ok(i),
        _ => Err(Trap::TypeMismatch("int")),
    }
}

