use std::cell::RefCell;
use std::rc::Rc;
use svm_lang::compile;
use svm_runtime::*;

macro_rules! example {
    ($n:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/", $n))
    };
}

fn run_with(src: &str, cfg: VmConfig) -> Result<(Value, String), RuntimeError> {
    let out = CaptureBuffer::new();
    let mut reg = HostRegistry::new();
    install_stdlib(&mut reg, Rc::new(RefCell::new(out.clone())));
    let module = compile(src).unwrap_or_else(|e| panic!("{}", e.render("test.svl", src)));
    let mut rt = Runtime::from_module(module, &reg, cfg)?;
    let v = rt.run_start()?.unwrap_or(Value::Nil);
    Ok((v, out.contents()))
}

fn run(src: &str) -> String {
    run_with(src, VmConfig::default()).unwrap_or_else(|e| panic!("{e}")).1
}

fn err_of(src: &str) -> String {
    match compile(src) {
        Ok(_) => panic!("expected a compile error for:\n{src}"),
        Err(e) => e.msg,
    }
}

#[test]
fn fib_example() {
    assert_eq!(run(example!("fib.svl")), "fib(25) = 75025\n");
}

#[test]
fn sort_example() {
    let out = run(example!("sort.svl"));
    assert!(out.starts_with("sorted: true\n"), "{out}");
    assert!(out.contains("min 0"), "{out}");
}

#[test]
fn tree_example() {
    let out = run(example!("tree.svl"));
    assert!(out.starts_with("height = "), "{out}");
    assert!(out.contains("sum = "), "{out}");
}

#[test]
fn mandelbrot_example() {
    let out = run(example!("mandelbrot.svl"));
    assert_eq!(out.lines().count(), 24);
    assert!(out.contains('@') && out.contains(' '));
    assert!(out.lines().all(|l| l.chars().count() == 64));
}

#[test]
fn globals_example() {
    // bytes 0,3,6,...: even i <= 12 -> 0+6+12+18+24+30+36 = 126
    assert_eq!(run(example!("globals.svl")), "hello 126 2 false\n");
}

#[test]
fn main_return_value_is_the_result() {
    let (v, _) = run_with("fn main() -> int { return 6 * 7; }", VmConfig::default()).unwrap();
    assert_eq!(v, Value::Int(42));
}

#[test]
fn arithmetic_and_precedence() {
    let src = r#"
fn main() {
    println(to_str(1 + 2 * 3 - 4 / 2));
    println(to_str((1 + 2) * 3));
    println(to_str(7 % 4 + (1 << 4) | 1));
    println(to_str(-5 + 2));
    println(to_str(~0));
    println(to_str(10 - 3 - 2));
    println(to_str(1.5 + 2.25));
    println(to_str(-2.5 * 2.0));
    println(to_str(2 < 3 && 3 < 2 || true));
    println(to_str(!(1 == 2)));
}
"#;
    assert_eq!(run(src), "5\n9\n19\n-3\n-1\n5\n3.75\n-5.0\ntrue\ntrue\n");
}

#[test]
fn float_comparisons_and_casts() {
    let src = r#"
fn main() {
    let a = 1.5;
    let b = 2.5;
    println(to_str(a < b) + to_str(a <= b) + to_str(a > b) + to_str(a >= b) + to_str(a == b) + to_str(a != b));
    println(to_str(7 as float / 2.0));
    println(to_str(3.99 as int));
}
"#;
    assert_eq!(run(src), "truetruefalsefalsefalsetrue\n3.5\n3\n");
}

