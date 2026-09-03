//! Value representation and the managed heap.
//!
//! Memory model:
//! * Registers, globals and constants hold [`Value`]s (16 bytes, `Copy`).
//! * Aggregates (strings, arrays, records, byte buffers) live in a [`Heap`]
//!   and are referred to by [`Handle`] indices, never raw pointers, so a
//!   buggy or malicious program cannot corrupt the host.
//! * The heap is garbage collected with stop-the-world mark & sweep. The
//!   heap never collects on its own: the VM calls [`Heap::collect`] at safe
//!   points, passing every root it knows about.
//! * A hard byte limit bounds total memory use.

use std::fmt;

/// Index of a heap object.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Handle(pub u32);

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Int(i64),
    Float(f64),
    Ref(Handle),
    /// A first-class reference to a function in the module's function table.
    Func(u32),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Nil => "nil",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Ref(_) => "ref",
            Value::Func(_) => "func",
        }
    }
    /// `nil` and `Int(0)` are falsy; everything else is truthy.
    pub fn truthy(&self) -> bool {
        !matches!(self, Value::Nil | Value::Int(0))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    Str(String),
    Array(Vec<Value>),
    /// Fixed-size record of fields.
    Record(Vec<Value>),
    /// Zero-initialised byte buffer: the VM's linear memory.
    Bytes(Vec<u8>),
}

const OBJ_OVERHEAD: usize = 32;
const VALUE_SIZE: usize = std::mem::size_of::<Value>();

impl Object {
    /// Approximate footprint in bytes, used for accounting.
    pub fn size(&self) -> usize {
        OBJ_OVERHEAD
            + match self {
                Object::Str(s) => s.len(),
                Object::Array(v) | Object::Record(v) => v.len() * VALUE_SIZE,
                Object::Bytes(b) => b.len(),
            }
    }
}

