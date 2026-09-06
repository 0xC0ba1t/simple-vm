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

fn fmt_into(heap: &Heap, v: Value, depth: usize, out: &mut String) {
    match v {
        Value::Nil => out.push_str("nil"),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => out.push_str(&fmt_float(f)),
        Value::Func(i) => out.push_str(&format!("<func {i}>")),
        Value::Ref(h) => match heap.get(h) {
            Err(_) => out.push_str("<dangling>"),
            Ok(Object::Str(s)) => out.push_str(s),
            Ok(Object::Bytes(b)) => out.push_str(&format!("<bytes {}>", b.len())),
            Ok(Object::Array(items)) | Ok(Object::Record(items)) => {
                let (open, close) = if matches!(heap.get(h), Ok(Object::Array(_))) { ('[', ']') } else { ('{', '}') };
                if depth >= 4 {
                    out.push_str("...");
                    return;
                }
                out.push(open);
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    if i >= 32 {
                        out.push_str("...");
                        break;
                    }
                    fmt_into(heap, *it, depth + 1, out);
                }
                out.push(close);
            }
        },
    }
}
