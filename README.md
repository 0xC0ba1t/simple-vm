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

