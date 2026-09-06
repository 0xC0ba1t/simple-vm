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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemError {
    OutOfMemory,
    /// The handle does not refer to a live object.
    BadHandle,
    /// The value is not a reference to the expected kind of object.
    WrongKind(&'static str),
}

impl fmt::Display for MemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemError::OutOfMemory => write!(f, "out of memory"),
            MemError::BadHandle => write!(f, "dangling heap handle"),
            MemError::WrongKind(k) => write!(f, "expected {k}"),
        }
    }
}
impl std::error::Error for MemError {}

#[derive(Debug, Clone)]
pub struct HeapConfig {
    /// Allocated bytes that trigger the first collection.
    pub initial_threshold: usize,
    /// Hard cap on live bytes; allocations beyond it fail with `OutOfMemory`.
    pub limit: usize,
}

impl Default for HeapConfig {
    fn default() -> Self {
        HeapConfig { initial_threshold: 1 << 20, limit: 512 << 20 }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct HeapStats {
    pub collections: u64,
    pub total_allocations: u64,
    pub bytes_freed: u64,
}

struct Slot {
    obj: Option<Object>,
    marked: bool,
}

pub struct Heap {
    slots: Vec<Slot>,
    free: Vec<u32>,
    used: usize,
    threshold: usize,
    min_threshold: usize,
    limit: usize,
    live: usize,
    stats: HeapStats,
}

impl Default for Heap {
    fn default() -> Self {
        Heap::new(HeapConfig::default())
    }
}

impl Heap {
    pub fn new(cfg: HeapConfig) -> Heap {
        Heap {
            slots: Vec::new(),
            free: Vec::new(),
            used: 0,
            threshold: cfg.initial_threshold,
            min_threshold: cfg.initial_threshold,
            limit: cfg.limit,
            live: 0,
            stats: HeapStats::default(),
        }
    }

    pub fn used_bytes(&self) -> usize {
        self.used
    }
    pub fn live_objects(&self) -> usize {
        self.live
    }
    pub fn stats(&self) -> HeapStats {
        self.stats
    }
    pub fn should_collect(&self) -> bool {
        self.used >= self.threshold
    }

    /// Would an allocation of `bytes` fit under the limit?
    pub fn check(&self, bytes: usize) -> Result<(), MemError> {
        match self.used.checked_add(bytes) {
            Some(t) if t <= self.limit => Ok(()),
            _ => Err(MemError::OutOfMemory),
        }
    }

    fn insert(&mut self, obj: Object) -> Result<Handle, MemError> {
        self.check(obj.size())?;
        self.used += obj.size();
        self.live += 1;
        self.stats.total_allocations += 1;
        if let Some(i) = self.free.pop() {
            self.slots[i as usize] = Slot { obj: Some(obj), marked: false };
            return Ok(Handle(i));
        }
        if self.slots.len() >= u32::MAX as usize {
            return Err(MemError::OutOfMemory);
        }
        self.slots.push(Slot { obj: Some(obj), marked: false });
        Ok(Handle(self.slots.len() as u32 - 1))
    }

    pub fn alloc_str(&mut self, s: String) -> Result<Handle, MemError> {
        self.insert(Object::Str(s))
    }
    pub fn alloc_array(&mut self, len: usize) -> Result<Handle, MemError> {
        self.check(OBJ_OVERHEAD.saturating_add(len.saturating_mul(VALUE_SIZE)))?;
        self.insert(Object::Array(vec![Value::Nil; len]))
    }
    pub fn alloc_record(&mut self, fields: usize) -> Result<Handle, MemError> {
        self.check(OBJ_OVERHEAD.saturating_add(fields.saturating_mul(VALUE_SIZE)))?;
        self.insert(Object::Record(vec![Value::Nil; fields]))
    }
    pub fn alloc_bytes(&mut self, len: usize) -> Result<Handle, MemError> {
        self.check(OBJ_OVERHEAD.saturating_add(len))?;
        self.insert(Object::Bytes(vec![0; len]))
    }

    pub fn get(&self, h: Handle) -> Result<&Object, MemError> {
        self.slots.get(h.0 as usize).and_then(|s| s.obj.as_ref()).ok_or(MemError::BadHandle)
    }
    pub fn get_mut(&mut self, h: Handle) -> Result<&mut Object, MemError> {
        self.slots.get_mut(h.0 as usize).and_then(|s| s.obj.as_mut()).ok_or(MemError::BadHandle)
    }

    fn handle(v: Value, kind: &'static str) -> Result<Handle, MemError> {
        match v {
            Value::Ref(h) => Ok(h),
            _ => Err(MemError::WrongKind(kind)),
        }
    }

    pub fn str(&self, v: Value) -> Result<&str, MemError> {
        match self.get(Self::handle(v, "string")?)? {
            Object::Str(s) => Ok(s),
            _ => Err(MemError::WrongKind("string")),
        }
    }
    pub fn array(&self, v: Value) -> Result<&Vec<Value>, MemError> {
        match self.get(Self::handle(v, "array")?)? {
            Object::Array(a) => Ok(a),
            _ => Err(MemError::WrongKind("array")),
        }
    }
    pub fn array_mut(&mut self, v: Value) -> Result<&mut Vec<Value>, MemError> {
        match self.get_mut(Self::handle(v, "array")?)? {
            Object::Array(a) => Ok(a),
            _ => Err(MemError::WrongKind("array")),
        }
    }
    pub fn record(&self, v: Value) -> Result<&Vec<Value>, MemError> {
        match self.get(Self::handle(v, "record")?)? {
            Object::Record(a) => Ok(a),
            _ => Err(MemError::WrongKind("record")),
        }
    }
    pub fn record_mut(&mut self, v: Value) -> Result<&mut Vec<Value>, MemError> {
        match self.get_mut(Self::handle(v, "record")?)? {
            Object::Record(a) => Ok(a),
            _ => Err(MemError::WrongKind("record")),
        }
    }
    pub fn bytes(&self, v: Value) -> Result<&Vec<u8>, MemError> {
        match self.get(Self::handle(v, "bytes")?)? {
            Object::Bytes(a) => Ok(a),
            _ => Err(MemError::WrongKind("bytes")),
        }
    }
    pub fn bytes_mut(&mut self, v: Value) -> Result<&mut Vec<u8>, MemError> {
        match self.get_mut(Self::handle(v, "bytes")?)? {
            Object::Bytes(a) => Ok(a),
            _ => Err(MemError::WrongKind("bytes")),
        }
    }

    fn mark(&mut self, h: Handle, gray: &mut Vec<Handle>) {
        if let Some(s) = self.slots.get_mut(h.0 as usize) {
            if s.obj.is_some() && !s.marked {
                s.marked = true;
                gray.push(h);
            }
        }
    }

    /// Stop-the-world mark & sweep. Anything not reachable from `roots` is
    /// freed. Returns the number of bytes reclaimed.
    pub fn collect<I: IntoIterator<Item = Value>>(&mut self, roots: I) -> usize {
        let mut gray = Vec::new();
        for v in roots {
            if let Value::Ref(h) = v {
                self.mark(h, &mut gray);
            }
        }
        while let Some(h) = gray.pop() {
            let n = match &self.slots[h.0 as usize].obj {
                Some(Object::Array(v)) | Some(Object::Record(v)) => v.len(),
                _ => 0,
            };
            for i in 0..n {
                let child = match &self.slots[h.0 as usize].obj {
                    Some(Object::Array(v)) | Some(Object::Record(v)) => v[i],
                    _ => break,
                };
                if let Value::Ref(c) = child {
                    self.mark(c, &mut gray);
                }
            }
        }
        let mut freed = 0usize;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.marked {
                s.marked = false;
            } else if let Some(obj) = s.obj.take() {
                freed += obj.size();
                self.live -= 1;
                self.free.push(i as u32);
            }
        }
        self.used -= freed;
        self.stats.collections += 1;
        self.stats.bytes_freed += freed as u64;
        // Next collection once the heap has doubled, but never below the floor.
        self.threshold = self.used.saturating_mul(2).max(self.min_threshold);
        freed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreachable_objects_are_freed() {
        let mut h = Heap::default();
        let keep = h.alloc_array(4).unwrap();
        let _drop = h.alloc_str("garbage".into()).unwrap();
        let freed = h.collect([Value::Ref(keep)]);
        assert!(freed > 0);
        assert_eq!(h.live_objects(), 1);
        assert!(h.get(keep).is_ok());
    }

    #[test]
    fn reachability_is_transitive_and_handles_cycles() {
        let mut h = Heap::default();
        let a = h.alloc_array(1).unwrap();
        let b = h.alloc_array(2).unwrap();
        let s = h.alloc_str("x".into()).unwrap();
        h.array_mut(Value::Ref(a)).unwrap()[0] = Value::Ref(b);
        h.array_mut(Value::Ref(b)).unwrap()[0] = Value::Ref(a); // cycle
        let r = h.alloc_record(2).unwrap();
        h.record_mut(Value::Ref(r)).unwrap()[1] = Value::Ref(s);
        h.array_mut(Value::Ref(b)).unwrap()[1] = Value::Ref(r);
        h.collect([Value::Ref(a)]);
        assert_eq!(h.live_objects(), 4);
        h.collect([]);
        assert_eq!(h.live_objects(), 0);
        assert_eq!(h.used_bytes(), 0);
    }

    #[test]
    fn slots_are_reused() {
        let mut h = Heap::default();
        let a = h.alloc_bytes(8).unwrap();
        h.collect([]);
        let b = h.alloc_bytes(8).unwrap();
        assert_eq!(a, b);
        assert_eq!(h.get(a).unwrap(), &Object::Bytes(vec![0; 8]));
    }

    #[test]
    fn limit_is_enforced_before_allocating() {
        let mut h = Heap::new(HeapConfig { initial_threshold: 1024, limit: 4096 });
        assert_eq!(h.alloc_array(usize::MAX), Err(MemError::OutOfMemory));
        assert_eq!(h.alloc_bytes(1 << 40), Err(MemError::OutOfMemory));
        assert!(h.alloc_bytes(1000).is_ok());
        assert!(h.alloc_bytes(4000).is_err());
    }

    #[test]
    fn kind_checks() {
        let mut h = Heap::default();
        let s = Value::Ref(h.alloc_str("hi".into()).unwrap());
        assert_eq!(h.str(s).unwrap(), "hi");
        assert_eq!(h.array(s), Err(MemError::WrongKind("array")));
        assert_eq!(h.str(Value::Int(1)), Err(MemError::WrongKind("string")));
        assert_eq!(h.str(Value::Ref(Handle(99))), Err(MemError::BadHandle));
    }
}
