# SVM: a small bytecode virtual machine and runtime

A register-based VM with its own instruction set, binary module format,
managed heap with garbage collection, bytecode verifier, host-function
linker, assembler and CLI. It is written in Rust with no external
dependencies, and is meant to be comparable in structure (not features) to
the Lua VM or a WebAssembly runtime.

```
cargo build --release
target/release/svm run examples/fib.svmasm --stats
target/release/svm asm examples/sieve.svmasm -o sieve.svm && target/release/svm run sieve.svm
target/release/svm dis sieve.svm
cargo test --workspace
```

## Components

```
svm-bytecode   ISA, 32-bit instruction encoding, module binary format, verifier
svm-memory     Value type, managed heap, mark & sweep GC, memory limits
svm-core       interpreter loop, call frames, traps, fuel, GC safe points
svm-runtime    loader + linker, host-function registry, `env` stdlib, embedding API
svm-asm        text assembler / disassembler
svm-lang       Svl: a statically typed language compiling to this ISA
svm-cli        `svm` binary: run / build / asm / dis / check
```

Dependency direction: `bytecode` and `memory` are leaves; `core` depends on both;
`runtime` on `core`; `asm` and `lang` only on `bytecode`; `cli` on everything.
The VM never touches the filesystem or knows what host functions exist.

