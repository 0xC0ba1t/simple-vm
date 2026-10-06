use std::cell::RefCell;
use std::rc::Rc;
use svm_asm::{assemble, disassemble};
use svm_runtime::*;

macro_rules! example {
    ($n:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/", $n))
    };
}

fn registry() -> (HostRegistry, CaptureBuffer) {
    let out = CaptureBuffer::new();
    let mut r = HostRegistry::new();
    install_stdlib(&mut r, Rc::new(RefCell::new(out.clone())));
    (r, out)
}

fn load(src: &str, cfg: VmConfig) -> (Runtime, CaptureBuffer) {
    let (reg, out) = registry();
    let m = assemble(src).unwrap_or_else(|e| panic!("assemble: {e}"));
    (Runtime::from_module(m, &reg, cfg).unwrap(), out)
}

fn run_main(src: &str) -> String {
    let (mut rt, out) = load(src, VmConfig::default());
    rt.call("main", &[]).unwrap();
    out.contents()
}

fn trap_of(src: &str, cfg: VmConfig) -> Trap {
    let (mut rt, _) = load(src, cfg);
    match rt.call("main", &[]) {
        Err(RuntimeError::Vm(e)) => e.trap,
        other => panic!("expected a trap, got {other:?}"),
    }
}

#[test]
fn fibonacci() {
    assert_eq!(run_main(example!("fib.svmasm")), "75025\n");
    let (mut rt, _) = load(example!("fib.svmasm"), VmConfig::default());
    assert_eq!(rt.call("fib", &[Value::Int(20)]).unwrap(), Value::Int(6765));
    assert_eq!(rt.call("fib", &[Value::Int(0)]).unwrap(), Value::Int(0));
}

#[test]
fn sieve() {
    assert_eq!(run_main(example!("sieve.svmasm")), "25\n");
    let (mut rt, _) = load(example!("sieve.svmasm"), VmConfig::default());
    assert_eq!(rt.call("count_primes", &[Value::Int(1000)]).unwrap(), Value::Int(168));
}

#[test]
fn strings_and_host_calls() {
    assert_eq!(run_main(example!("strings.svmasm")), "Hello, VM!\nthe answer is 42\n");
}

#[test]
fn records_and_linked_lists() {
    assert_eq!(run_main(example!("linked_list.svmasm")), "500500\n");
}

#[test]
fn first_class_functions() {
    assert_eq!(run_main(example!("funcref.svmasm")), "20\n");
}

#[test]
fn gc_reclaims_garbage_under_a_tight_heap_limit() {
    let cfg = VmConfig {
        heap: HeapConfig { initial_threshold: 100_000, limit: 2_000_000 },
        ..VmConfig::default()
    };
    let (mut rt, out) = load(example!("gc_stress.svmasm"), cfg);
    rt.run_start().unwrap();
    assert_eq!(out.contents(), "200000\n");
    let stats = rt.vm().heap().stats();
    assert!(stats.collections > 100, "expected many collections, got {}", stats.collections);
    assert!(rt.vm().heap().used_bytes() < 2_000_000);
}

#[test]
fn gc_keeps_reachable_data_alive() {
    // The linked list must survive many collections while it is built.
    let cfg = VmConfig { heap: HeapConfig { initial_threshold: 1_000, limit: 10_000_000 }, ..VmConfig::default() };
    let (mut rt, out) = load(example!("linked_list.svmasm"), cfg);
    rt.run_start().unwrap();
    assert_eq!(out.contents(), "500500\n");
    assert!(rt.vm().heap().stats().collections > 3);
}

#[test]
fn unreachable_heap_without_limit_pressure_is_not_collected_needlessly() {
    let (mut rt, _) = load(example!("linked_list.svmasm"), VmConfig::default());
    rt.run_start().unwrap();
    assert_eq!(rt.vm().heap().stats().collections, 0);
}

#[test]
fn live_data_beyond_limit_is_out_of_memory() {
    let src = r#"
.func main 0 4 export
    loadk r1, 100000
    loadi r2, 1000
    loadnil r0
    newarray r0, r2       ; first array is cheap
loop:
    newarray r3, r1       ; ~1.6MB each, keep chaining so everything stays live
    arrset r3, r2, r0     ; (index 1000 is in range)
    move r0, r3
    jmp loop
.end
"#;
    let cfg = VmConfig { heap: HeapConfig { initial_threshold: 100_000, limit: 20_000_000 }, ..VmConfig::default() };
    assert_eq!(trap_of(src, cfg), Trap::OutOfMemory);
}

#[test]
fn traps() {
    let div = ".func main 0 3 export\n loadi r0, 1\n loadi r1, 0\n div r2, r0, r1\n retnil\n.end";
    assert_eq!(trap_of(div, VmConfig::default()), Trap::DivideByZero);

    let ty = ".func main 0 3 export\n loadi r0, 1\n loadk r1, \"s\"\n add r2, r0, r1\n retnil\n.end";
    assert!(matches!(trap_of(ty, VmConfig::default()), Trap::TypeMismatch(_)));

    let oob = ".func main 0 3 export\n loadi r0, 3\n newarray r1, r0\n loadi r2, 3\n arrget r2, r1, r2\n retnil\n.end";
    assert_eq!(trap_of(oob, VmConfig::default()), Trap::OutOfBounds { index: 3, len: 3 });

    let neg = ".func main 0 3 export\n loadi r0, -1\n newarray r1, r0\n retnil\n.end";
    assert_eq!(trap_of(neg, VmConfig::default()), Trap::NegativeSize);

    let unr = ".func main 0 1 export\n unreachable\n.end";
    assert_eq!(trap_of(unr, VmConfig::default()), Trap::Unreachable);

    let field = ".func main 0 2 export\n newobj r0, 2\n getfield r1, r0, 2\n retnil\n.end";
    assert_eq!(trap_of(field, VmConfig::default()), Trap::OutOfBounds { index: 2, len: 2 });

    let bad_ind = ".func main 0 3 export\n loadi r0, 1\n calli r0, 0\n retnil\n.end";
    assert!(matches!(trap_of(bad_ind, VmConfig::default()), Trap::TypeMismatch(_)));

    let arity = ".func one 1 1\n ret r0\n.end\n.func main 0 3 export\n funcref r0, one\n calli r0, 0\n retnil\n.end";
    assert!(matches!(trap_of(arity, VmConfig::default()), Trap::InvalidCall(_)));
}

#[test]
fn infinite_recursion_overflows_instead_of_crashing() {
    let src = ".func f 0 4\n call r0, f\n ret r0\n.end\n.func main 0 1 export\n call r0, f\n retnil\n.end";
    assert_eq!(trap_of(src, VmConfig::default()), Trap::StackOverflow);
}

#[test]
fn fuel_stops_infinite_loops() {
    let src = ".func main 0 1 export\nl:\n jmp l\n.end";
    let cfg = VmConfig { fuel: Some(10_000), ..VmConfig::default() };
    assert_eq!(trap_of(src, cfg), Trap::FuelExhausted);
}

#[test]
fn traps_carry_a_backtrace() {
    let src = ".func bad 0 3\n loadi r0, 1\n loadi r1, 0\n div r2, r0, r1\n ret r2\n.end\n.func main 0 1 export\n call r0, bad\n retnil\n.end";
    let (mut rt, _) = load(src, VmConfig::default());
    let Err(RuntimeError::Vm(e)) = rt.call("main", &[]) else { panic!() };
    assert_eq!(e.trace.len(), 2);
    assert_eq!((e.trace[0].function.as_str(), e.trace[0].pc), ("bad", 2));
    assert_eq!((e.trace[1].function.as_str(), e.trace[1].pc), ("main", 0));
}

#[test]
fn byte_buffers_and_globals() {
    let src = r#"
.import println env.println 1
.global total
.func main 0 6 export
    loadi r0, 4
    newbytes r1, r0
    loadi r2, 2
    loadi r3, 300            ; stored modulo 256
    byteset r1, r2, r3
    byteget r4, r1, r2       ; 44
    len r5, r1               ; 4
    add r4, r4, r5
    setglobal r4, total
    loadnil r4
    getglobal r4, total
    callh r4, println
    retnil
.end
"#;
    assert_eq!(run_main(src), "48\n");
}

#[test]
fn float_math_and_conversions() {
    let src = r#"
.import println env.println 1
.func main 0 4 export
    loadk r0, 1.5
    loadk r1, 2.0
    fmul r2, r0, r1
    callh r2, println
    loadi r3, 7
    i2f r3, r3
    fdiv r3, r3, r1
    callh r3, println
    retnil
.end
"#;
    assert_eq!(run_main(src), "3.0\n3.5\n");
}

#[test]
fn string_equality_is_by_content() {
    let src = r#"
.import println env.println 1
.func main 0 5 export
    loadk r0, "ab"
    loadk r1, "a"
    loadk r2, "b"
    concat r1, r1, r2
    eq r3, r0, r1
    callh r3, println
    ne r4, r0, r1
    callh r4, println
    retnil
.end
"#;
    assert_eq!(run_main(src), "1\n0\n");
}

#[test]
fn binary_roundtrip_runs_identically() {
    let m = assemble(example!("fib.svmasm")).unwrap();
    let bytes = m.encode();
    let (reg, out) = registry();
    let mut rt = Runtime::load(&bytes, &reg, VmConfig::default()).unwrap();
    rt.run_start().unwrap();
    assert_eq!(out.contents(), "75025\n");

    // and via the disassembler
    let text = disassemble(&m);
    assert_eq!(run_main(&text), "75025\n");
}

#[test]
fn linking_errors() {
    let (reg, _) = registry();
    let m = assemble(".import nope env.does_not_exist 1\n.func main 0 1 export\n retnil\n.end").unwrap();
    assert!(matches!(Runtime::from_module(m, &reg, VmConfig::default()), Err(RuntimeError::Link(_))));

    let m = assemble(".import p env.println 2\n.func main 0 3 export\n retnil\n.end").unwrap();
    let Err(RuntimeError::Link(msg)) = Runtime::from_module(m, &reg, VmConfig::default()) else { panic!() };
    assert!(msg.contains("parameters"));
}

#[test]
fn verifier_rejects_hostile_modules_before_execution() {
    use svm_bytecode::{Function, Instr, Module, Op};
    let (reg, _) = registry();
    let m = Module {
        functions: vec![Function {
            name: "main".into(),
            nparams: 0,
            nregs: 1,
            code: vec![Instr::abc(Op::Move, 0, 200, 0), Instr::abc(Op::RetNil, 0, 0, 0)],
        }],
        ..Default::default()
    };
    assert!(matches!(Runtime::from_module(m, &reg, VmConfig::default()), Err(RuntimeError::Verify(_))));
    assert!(matches!(Runtime::load(b"garbage", &reg, VmConfig::default()), Err(RuntimeError::Format(_))));
}

#[test]
fn custom_host_functions() {
    let mut reg = HostRegistry::new();
    reg.register("math", "add3", 3, |_, a| match (a[0], a[1], a[2]) {
        (Value::Int(x), Value::Int(y), Value::Int(z)) => Ok(Value::Int(x + y + z)),
        _ => Err(Trap::Host("ints only".into())),
    });
    let src = r#"
.import add3 math.add3 3
.func main 0 3 export
    loadi r0, 1
    loadi r1, 2
    loadi r2, 3
    callh r0, add3
    ret r0
.end
"#;
    let mut rt = Runtime::from_module(assemble(src).unwrap(), &reg, VmConfig::default()).unwrap();
    assert_eq!(rt.call("main", &[]).unwrap(), Value::Int(6));
}

#[test]
fn call_argument_checking() {
    let (mut rt, _) = load(example!("fib.svmasm"), VmConfig::default());
    assert!(matches!(rt.call("fib", &[]), Err(RuntimeError::Vm(_))));
    assert!(matches!(rt.call("missing", &[]), Err(RuntimeError::NoSuchExport(_))));
}
