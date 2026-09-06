use svm_memory::{Heap, Object, Value};

/// Human-readable rendering of a value (strings print raw, aggregates
/// print their contents, nesting is cut off at depth 4).
pub fn format_value(heap: &Heap, v: Value) -> String {
    let mut s = String::new();
    fmt_into(heap, v, 0, &mut s);
    s
}

fn fmt_float(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{f:.1}")
    } else {
        format!("{f}")
    }
}

