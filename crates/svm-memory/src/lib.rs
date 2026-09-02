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

