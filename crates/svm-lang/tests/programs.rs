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

