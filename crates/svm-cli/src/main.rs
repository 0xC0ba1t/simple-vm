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

fn run(args: &[String]) -> Result<(), String> {
    let mut file = None;
    let mut entry = None;
    let mut cfg = VmConfig::default();
    let mut stats = false;
    let mut rest: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut num = |name: &str| -> Result<u64, String> {
            it.next().and_then(|v| v.parse().ok()).ok_or(format!("{name} needs a number"))
        };
        match a.as_str() {
            "--entry" => entry = Some(it.next().ok_or("--entry needs a name")?.clone()),
            "--fuel" => cfg.fuel = Some(num("--fuel")?),
            "--heap-limit" => {
                let limit = num("--heap-limit")? as usize;
                cfg.heap = HeapConfig { initial_threshold: (limit / 4).clamp(4096, 1 << 20), limit };
            }
            "--max-frames" => cfg.max_frames = num("--max-frames")? as usize,
            "--stats" => stats = true,
            _ if file.is_none() => file = Some(a.clone()),
            _ => rest.push(a.clone()),
        }
    }
    let file = file.ok_or("run: missing input file")?;
    let module = load_module(&file)?;

    let mut reg = HostRegistry::new();
    install_stdlib(&mut reg, Rc::new(RefCell::new(std::io::stdout())));
    let mut rt = Runtime::from_module(module, &reg, cfg).map_err(|e| e.to_string())?;

    let t0 = std::time::Instant::now();
    let result = match entry {
        Some(name) => {
            let mut vals = Vec::new();
            for a in &rest {
                vals.push(if let Ok(i) = a.parse::<i64>() {
                    Value::Int(i)
                } else if let Ok(f) = a.parse::<f64>() {
                    Value::Float(f)
                } else {
                    Value::Ref(rt.vm_mut().heap_mut().alloc_str(a.clone()).map_err(|e| e.to_string())?)
                });
            }
            Some(rt.call(&name, &vals).map_err(|e| e.to_string())?)
        }
        None if rt.vm().module().start.is_some() => rt.run_start().map_err(|e| e.to_string())?,
        None if rt.has_export("main") => Some(rt.call("main", &[]).map_err(|e| e.to_string())?),
        None => return Err("no entry point: module has no start function and no export `main` (use --entry)".into()),
    };
    let elapsed = t0.elapsed();
    let _ = std::io::stdout().flush();
    if let Some(v) = result {
        if v != Value::Nil {
            println!("=> {}", format_value(rt.vm().heap(), v));
        }
    }
    if stats {
        let h = rt.vm().heap().stats();
        let s = rt.vm().stats();
        eprintln!(
            "[stats] {} instructions in {:.1?} ({:.1} M instr/s), {} allocations, {} collections, {} bytes freed, {} live bytes",
            s.instructions,
            elapsed,
            s.instructions as f64 / elapsed.as_secs_f64().max(1e-9) / 1e6,
            h.total_allocations,
            h.collections,
            h.bytes_freed,
            rt.vm().heap().used_bytes()
        );
    }
    Ok(())
}

fn real_main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") => run(&args[1..]),
        Some(cmd @ ("asm" | "build")) => {
            let input = args.get(1).ok_or(format!("{cmd}: missing input file"))?;
            let out = match args.get(2).map(String::as_str) {
                Some("-o") => args.get(3).ok_or("-o needs a path")?.clone(),
                None => std::path::Path::new(input).with_extension("svm").to_string_lossy().into_owned(),
                Some(x) => return Err(format!("{cmd}: unexpected argument `{x}`")),
            };
            let m = load_module(input)?;
            svm_bytecode::verify(&m).map_err(|e| e.to_string())?;
            let bytes = m.encode();
            std::fs::write(&out, &bytes).map_err(|e| format!("{out}: {e}"))?;
            eprintln!("wrote {out} ({} bytes, {} functions)", bytes.len(), m.functions.len());
            Ok(())
        }
        Some("dis") => {
            print!("{}", svm_asm::disassemble(&load_module(args.get(1).ok_or("dis: missing input file")?)?));
            Ok(())
        }
        Some("check") => {
            let m = load_module(args.get(1).ok_or("check: missing input file")?)?;
            svm_bytecode::verify(&m).map_err(|e| e.to_string())?;
            println!(
                "ok: {} functions, {} imports, {} constants, {} globals",
                m.functions.len(),
                m.imports.len(),
                m.consts.len(),
                m.globals
            );
            Ok(())
        }
        Some("-h") | Some("--help") | Some("help") | None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(c) => Err(format!("unknown command `{c}`\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    match real_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
