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

