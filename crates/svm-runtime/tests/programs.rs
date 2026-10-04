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

