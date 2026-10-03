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

