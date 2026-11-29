//! `svm`: assemble, disassemble, verify and run SVM programs.

use std::cell::RefCell;
use std::io::Write;
use std::process::ExitCode;
use std::rc::Rc;
use svm_bytecode::{Module, MAGIC};
use svm_runtime::{format_value, install_stdlib, HeapConfig, HostRegistry, Runtime, Value, VmConfig};

const USAGE: &str = "\
svm - a small bytecode virtual machine

USAGE:
    svm run <file> [options] [args...]   run a .svm binary, .svmasm assembly or .svl source
    svm build <file.svl> [-o out.svm]    compile Svl source to a binary module
    svm asm <file.svmasm> [-o out.svm]   assemble to a binary module
    svm dis <file>                       disassemble (binary, assembly or Svl source)
    svm check <file>                     decode/compile + verify only

RUN OPTIONS:
    --entry <name>        exported function to call (default: start function, else `main`)
    --fuel <n>            abort after n instructions
    --heap-limit <bytes>  cap managed heap size
    --max-frames <n>      cap call depth
    --stats               print execution statistics to stderr

Trailing args are passed to the entry function (integers, floats, or strings).";

fn load_module(path: &str) -> Result<Module, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if bytes.starts_with(&MAGIC) {
        Module::decode(&bytes).map_err(|e| format!("{path}: {e}"))
    } else {
        let src = String::from_utf8(bytes).map_err(|_| format!("{path}: neither a module nor UTF-8 text"))?;
        if path.ends_with(".svl") {
            svm_lang::compile(&src).map_err(|e| e.render(path, &src))
        } else {
            svm_asm::assemble(&src).map_err(|e| format!("{path}: {e}"))
        }
    }
}

