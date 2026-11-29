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

#[test]
fn nested_calls_do_not_clobber_live_values() {
    let src = r#"
fn add(a: int, b: int) -> int { return a + b; }
fn mul(a: int, b: int) -> int { return a * b; }
fn main() {
    let x = 5;
    let y = add(x, mul(add(1, 2), add(3, 4))) + mul(x, add(x, x)) * add(1, mul(2, 3));
    println(to_str(y) + " " + to_str(x));
}
"#;
    // 5 + 3*7 = 26;  5*10*7 = 350  => 376
    assert_eq!(run(src), "376 5\n");
}

#[test]
fn arrays_and_structs() {
    let src = r#"
struct P { x: int, y: int, tags: [str] }
fn main() {
    let ps = [P { x: 1, y: 2, tags: ["a", "b"] }, P { x: 3, y: 4, tags: [] as [str] }];
    ps[1].tags = ["z"];
    ps[0].x += 10;
    let s = 0;
    for i in 0..len(ps) { s += ps[i].x * ps[i].y; }
    println(to_str(s) + " " + ps[0].tags[1] + ps[1].tags[0] + " " + to_str(len(ps[0].tags)));
}
"#;
    // Without a hint `[]` cannot be inferred, so this program is rejected.
    assert!(compile(src).is_err());
    let src = src.replace("[] as [str]", "nil");
    assert_eq!(run(&src), "11*2+12 ".replace("11*2+12", "34") + "bz 2\n");
}

#[test]
fn array_repeat_and_swap_through_temporaries() {
    let src = r#"
fn main() {
    let a = [1, 2, 3];
    a = [a[2], a[1], a[0]];
    let grid = [[0; 3]; 2];
    grid[1][2] = 9;
    println(to_str(a[0]) + to_str(a[2]) + " " + to_str(grid[1][2]) + to_str(grid[0][2]));
}
"#;
    // note: [[0;3];2] shares the same inner array, so both rows alias
    assert_eq!(run(src), "31 99\n");
}

#[test]
fn logical_operators_short_circuit() {
    let src = r#"
global hits: int = 0;
fn t() -> bool { hits += 1; return true; }
fn f() -> bool { hits += 1; return false; }
fn main() {
    let a = f() && t();
    let b = t() || f();
    let c = f() || t();
    if t() && !f() { hits += 100; }
    println(to_str(hits));
}
"#;
    // f, t, f+t, t+f(!f evaluates f) => 1 + 1 + 2 + 2 = 6, +100
    assert_eq!(run(src), "106\n");
}

#[test]
fn loops_break_continue_and_nested_scopes() {
    let src = r#"
fn main() {
    let total = 0;
    for i in 0..10 {
        if i == 7 { break; }
        for j in 0..10 {
            if j > i { break; }
            if (i + j) % 2 == 0 { continue; }
            total += 1;
        }
    }
    let n = 0;
    while true {
        n += 1;
        if n >= 5 { break; }
    }
    {
        let n = 100;
        total += n;
    }
    println(to_str(total) + " " + to_str(n));
}
"#;
    // pairs (i,j) j<=i<7 with odd sum: sum over i of floor((i+1)/2)... compute: 0,1,1,2,2,3,3 = 12
    assert_eq!(run(src), "112 5\n");
}

#[test]
fn shadowing_and_scopes() {
    let src = r#"
fn main() {
    let x = 1;
    {
        let x = x + 1;
        println(to_str(x));
    }
    let x = x + 10;
    println(to_str(x));
}
"#;
    assert_eq!(run(src), "2\n11\n");
}

#[test]
fn strings() {
    let src = r#"
fn main() {
    let s = "ab" + "cd";
    println(s + to_str(len(s)));
    println(to_str(s == "abcd") + " " + to_str(s != "abcd") + " " + to_str(str_at(s, 1)));
    println(substr(s, 1, 2));
    let e: str = nil;
    println(to_str(e == nil));
}
"#;
    assert_eq!(run(src), "abcd4\ntrue false 98\nbc\ntrue\n");
}

#[test]
fn extern_functions_and_runtime_traps() {
    let src = r#"
extern "math" fn triple(x: int) -> int;
fn main() -> int { return triple(14); }
"#;
    let mut reg = HostRegistry::new();
    reg.register("math", "triple", 1, |_, a| match a[0] {
        Value::Int(i) => Ok(Value::Int(i * 3)),
        _ => Err(Trap::Host("int".into())),
    });
    let mut rt = Runtime::from_module(compile(src).unwrap(), &reg, VmConfig::default()).unwrap();
    assert_eq!(rt.run_start().unwrap(), Some(Value::Int(42)));

    let Err(e) = run_with("fn main() { let a = [1]; println(to_str(a[5])); }", VmConfig::default()) else { panic!() };
    assert!(e.to_string().contains("out of bounds"));
    let Err(e) = run_with("fn main() { let z = 0; println(to_str(1 / z)); }", VmConfig::default()) else { panic!() };
    assert!(e.to_string().contains("divide by zero"));
    let Err(e) = run_with("struct N { v: int } fn main() { let n: N = nil; println(to_str(n.v)); }", VmConfig::default()) else { panic!() };
    assert!(e.to_string().contains("trap"));
}

#[test]
fn deep_recursion_and_gc_inside_compiled_code() {
    let src = r#"
fn depth(n: int) -> int { if n == 0 { return 0; } return 1 + depth(n - 1); }
fn churn(n: int) -> int {
    let keep = [0; 10];
    for i in 0..n {
        let junk = [i; 100];
        keep[i % 10] = junk[50];
    }
    return keep[3];
}
fn main() { println(to_str(depth(5000)) + " " + to_str(churn(100000))); }
"#;
    let cfg = VmConfig {
        heap: HeapConfig { initial_threshold: 50_000, limit: 5_000_000 },
        ..VmConfig::default()
    };
    let (_, out) = run_with(src, cfg).unwrap();
    assert_eq!(out, "5000 99993\n");
}

#[test]
fn type_errors_are_reported() {
    assert!(err_of("fn main() { let x: int = \"a\"; }").contains("cannot initialise"));
    assert!(err_of("fn main() { let x = 1 + 2.0; }").contains("operator"));
    assert!(err_of("fn main() { if 1 { } }").contains("condition must be bool"));
    assert!(err_of("fn f() -> int { } fn main() {}").contains("does not return"));
    assert!(err_of("fn f(a: int) {} fn main() { f(); }").contains("takes 1"));
    assert!(err_of("fn f(a: int) {} fn main() { f(\"s\"); }").contains("passed where int"));
    assert!(err_of("fn main() { let x = y; }").contains("undefined variable"));
    assert!(err_of("fn main() { g(); }").contains("undefined function"));
    assert!(err_of("fn main() { break; }").contains("outside of a loop"));
    assert!(err_of("fn main() { let a = 1; a[0] = 2; }").contains("cannot index"));
    assert!(err_of("struct P { x: int } fn main() { let p = P { }; }").contains("missing field"));
    assert!(err_of("struct P { x: int } fn main() { let p = P { x: 1 }; p.z = 1; }").contains("no field"));
    assert!(err_of("fn main() { let x = nil; }").contains("annotation"));
    assert!(err_of("fn main() { let a = []; }").contains("empty array"));
    assert!(err_of("fn main(x: int) {}").contains("no parameters"));
    assert!(err_of("fn f() {} fn f() {}").contains("twice"));
    assert!(err_of("fn len() {}").contains("built-in"));
    assert!(err_of("fn f() { return 1; }").contains("cannot return"));
    assert!(err_of("fn f() -> int { return; }").contains("must return"));
    assert!(err_of("fn f(a: Missing) {}").contains("unknown type"));
    assert!(err_of("fn f(a: any) {}").contains("extern"));
    assert!(err_of("fn main() { let s = \"x\"; let c = s[0]; }").contains("str_at"));
}

#[test]
fn compile_errors_render_with_a_caret() {
    let src = "fn main() {\n    let x: int = true;\n}\n";
    let e = compile(src).unwrap_err();
    let r = e.render("a.svl", src);
    assert!(r.contains("a.svl:2:"), "{r}");
    assert!(r.contains("let x: int = true;"), "{r}");
    assert!(r.contains('^'));
}

#[test]
fn emitted_code_passes_the_verifier_and_roundtrips() {
    let m = compile(example!("sort.svl")).unwrap();
    svm_bytecode::verify(&m).unwrap();
    assert_eq!(svm_bytecode::Module::decode(&m.encode()).unwrap(), m);
}

#[test]
fn register_pressure_is_reported_not_crashed() {
    // 300 live variables need more than 256 registers
    let mut s = String::from("fn main() {\n");
    for i in 0..300 {
        s.push_str(&format!("let v{i} = {i};\n"));
    }
    s.push_str("}\n");
    assert!(err_of(&s).contains("registers"));
}
