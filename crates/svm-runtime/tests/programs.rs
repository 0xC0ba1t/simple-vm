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

