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

/// Install the `env` module:
///
/// | import | args | result |
/// |---|---|---|
/// | `env.print` / `env.println` | any | nil |
/// | `env.to_str` | any | string |
/// | `env.str_byte_at` | string, index | byte as int |
/// | `env.substr` | string, start, len | string |
/// | `env.sqrt` / `env.sin` / `env.cos` | number | float |
/// | `env.pow` | number, number | float |
/// | `env.clock_ms` | – | milliseconds since instantiation |
pub fn install_stdlib(reg: &mut HostRegistry, out: Out) {
    let o = out.clone();
    reg.register("env", "print", 1, move |heap, a| {
        let s = format_value(heap, a[0]);
        write!(o.borrow_mut(), "{s}").map_err(|e| Trap::Host(e.to_string()))?;
        Ok(Value::Nil)
    });
    let o = out;
    reg.register("env", "println", 1, move |heap, a| {
        let s = format_value(heap, a[0]);
        writeln!(o.borrow_mut(), "{s}").map_err(|e| Trap::Host(e.to_string()))?;
        Ok(Value::Nil)
    });
    reg.register("env", "to_str", 1, |heap, a| {
        let s = format_value(heap, a[0]);
        Ok(Value::Ref(heap.alloc_str(s)?))
    });
    reg.register("env", "str_byte_at", 2, |heap, a| {
        let s = heap.str(a[0])?;
        let i = int(a[1])?;
        match usize::try_from(i).ok().and_then(|i| s.as_bytes().get(i)) {
            Some(b) => Ok(Value::Int(*b as i64)),
            None => Err(Trap::OutOfBounds { index: i, len: s.len() }),
        }
    });
    reg.register("env", "substr", 3, |heap, a| {
        let (start, len) = (int(a[1])?, int(a[2])?);
        let s = heap.str(a[0])?;
        let sub = usize::try_from(start)
            .ok()
            .zip(usize::try_from(len).ok())
            .and_then(|(st, l)| s.get(st..st.checked_add(l)?))
            .ok_or_else(|| Trap::Host(format!("substr({start}, {len}) is not a valid range of a {}-byte string", s.len())))?
            .to_owned();
        Ok(Value::Ref(heap.alloc_str(sub)?))
    });
    reg.register("env", "sqrt", 1, |_, a| Ok(Value::Float(num(a[0])?.sqrt())));
    reg.register("env", "sin", 1, |_, a| Ok(Value::Float(num(a[0])?.sin())));
    reg.register("env", "cos", 1, |_, a| Ok(Value::Float(num(a[0])?.cos())));
    reg.register("env", "pow", 2, |_, a| Ok(Value::Float(num(a[0])?.powf(num(a[1])?))));
    let t0 = Instant::now();
    reg.register("env", "clock_ms", 0, move |_, _| Ok(Value::Int(t0.elapsed().as_millis() as i64)));
}
