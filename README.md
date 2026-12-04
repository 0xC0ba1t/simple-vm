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

## Execution model

* **Register machine.** Each function declares `nregs` (1–256). Parameters
  are `r0..nparams`. Fixed-width 32-bit instructions: `op:8 a:8 b:8 c:8`, or
  `op:8 a:8 bx:16` (`sbx` is the signed reading of `bx`; jumps are relative
  to the next instruction).
* **Overlapping register windows** (as in Lua). `call ra, f` makes the callee's
  `r0` the caller's `ra`, so arguments are passed without copying and the
  return value lands in `ra`. Registers *below* `ra` survive the call; those
  at or above it are clobbered. `calli ra, n` takes a function reference in
  `ra` and `n` arguments in `ra+1..`.
* **Values** are 16 bytes: `Nil | Int(i64) | Float(f64) | Ref(handle) | Func(index)`.
  Typing is dynamic; type errors are traps. `nil` and `Int(0)` are falsy.
* **Traps** (divide by zero, bad type, out of bounds, stack overflow, out of
  memory, fuel exhaustion, host errors) stop execution and return a
  `VmError` with a backtrace. They never panic or corrupt the host.
* **Fuel** (`VmConfig::fuel`) bounds executed instructions per call, which
  makes untrusted code safe to run.

## Memory model

* Registers, globals and constants hold `Value`s. Aggregates live on the heap
  and are addressed by `Handle` indices, never raw pointers: strings,
  arrays, fixed-size records, and zero-initialised byte buffers (the VM's
  linear memory).
* **GC:** stop-the-world mark & sweep. The heap never collects by itself.
  The VM collects at safe points (allocating instructions and host calls)
  when usage crosses a threshold that adapts to the live set (2x live
  bytes, with a floor). Roots are the live register window, globals and
  constants. Frames nil their non-parameter registers on entry, so stale
  values can never dangle.
* **Limits:** a hard heap byte limit (`HeapConfig::limit`), a call-depth limit
  and a stack-size limit. Allocation sizes are checked *before* allocating, so
  `newarray` with a huge length fails cleanly.

## Module format

`"SVM\0"`, `u16` version, then `{id:u8, len:u32, payload}` sections:
constants, imports, functions, exports, globals, start. Unknown sections are
skipped. Decoding is bounds-checked everywhere (truncated or hostile input
returns an error, never panics or over-allocates).

## Verifier

Run before any code executes (`Vm::new` always verifies). It guarantees that
every register operand is inside its frame, every constant, function, import
and global index is valid, every call window fits in the caller's frame, every
jump lands inside its function, no function can fall off its end, and exports
and the start function are well formed. Type safety is dynamic.

## Host interface

Imports are `(module, name, nparams)` triples. `HostRegistry` maps them to Rust
closures `Fn(&mut Heap, &[Value]) -> Result<Value, Trap>`. Linking fails with
a clear error on a missing import or an arity mismatch. `install_stdlib`
provides the `env` module: `print`, `println`, `to_str`, `str_byte_at`,
`substr`, `sqrt`, `sin`, `cos`, `pow`, `clock_ms`.

```rust
let mut reg = HostRegistry::new();
install_stdlib(&mut reg, Rc::new(RefCell::new(std::io::stdout())));
reg.register("my", "double", 1, |_, a| match a[0] {
    Value::Int(i) => Ok(Value::Int(i * 2)),
    _ => Err(Trap::Host("int expected".into())),
});
let mut rt = Runtime::load(&bytes, &reg, VmConfig::default())?;
let v = rt.call("main", &[])?;
```

## Assembly syntax

```
.import println env.println 1     ; alias  module.name  nparams
.global counter
.func fib 1 4 export              ; name nparams nregs [export]
    loadi r1, 2
    lt    r2, r0, r1
    jf    r2, recurse             ; function-local labels
    ret   r0
recurse: ...
.end
.start main
```

`loadk` takes an inline literal (`42`, `0x2a`, `-1`, `2.5`, `"text\n"`); the
assembler builds the constant pool. `loadi` takes a 16-bit signed immediate.

## Instruction set

| group | instructions |
|---|---|
| misc | `nop` `halt` `unreachable` |
| moves | `move ra,rb` · `loadk ra,lit` · `loadi ra,imm16` · `loadnil ra` |
| int | `add sub mul div rem and or xor shl shr` (`ra,rb,rc`) · `neg not bnot` (`ra,rb`) |
| float | `fadd fsub fmul fdiv` · `fneg` · `i2f` · `f2i` |
| compare | `eq ne lt le gt ge` · `feq flt fle` · `isnil` (result is `Int` 0/1) |
| jumps | `jmp L` · `jt ra,L` · `jf ra,L` |
| calls | `call ra,func` · `callh ra,import` · `calli ra,nargs` · `ret ra` · `retnil` · `funcref ra,func` |
| globals | `getglobal ra,g` · `setglobal ra,g` |
| arrays | `newarray ra,rlen` · `arrget ra,rarr,ridx` · `arrset rarr,ridx,rval` · `len ra,rb` |
| records | `newobj ra,nfields` · `getfield ra,robj,idx` · `setfield robj,rval,idx` |
| bytes | `newbytes ra,rlen` · `byteget ra,rbuf,ridx` · `byteset rbuf,ridx,rval` |
| strings | `concat ra,rb,rc` |

Integer arithmetic wraps. `div`/`rem` trap on zero. Shift counts are masked to
6 bits.

## The Svl language

`svm-lang` is a small statically typed language (lexer, parser, type checker and a
register-allocating code generator in one pass) that compiles to this ISA.

```
struct Node { key: int, left: Node, right: Node }

fn insert(root: Node, key: int) -> Node {
    if root == nil { return Node { key: key, left: nil, right: nil }; }
    if key < root.key { root.left = insert(root.left, key); }
    else if key > root.key { root.right = insert(root.right, key); }
    return root;
}

global seen: int = 0;

fn main() {
    let root: Node = nil;
    for i in 0..100 { root = insert(root, (i * 37) % 101); seen += 1; }
    println("inserted " + to_str(seen));
}
```

* **Types:** `int`, `float`, `bool`, `str`, `bytes`, `[T]` arrays, structs. No implicit
  conversions (`x as float`, `y as int`). `nil` is assignable to any reference type.
* **Statements:** `let`, assignment (`=`, `+=` ...), `if / else if / else`, `while`,
  `for i in a..b`, `break`, `continue`, `return`.
* **Expressions:** arithmetic, comparison, `&& ||` (short-circuit), `+` on strings,
  array literals `[1, 2]` and `[value; n]` (the repeated element is shared, so
  `[[0; 3]; 2]` aliases its rows), struct literals, indexing, field access, casts.
* **Items:** `fn`, `pub fn` (exported), `struct`, `global name: T = init;` and
  `extern "module" fn name(args) -> ret;` for host functions.
* **Built-ins:** `len`, `new_bytes`, plus the `env` host functions `print`, `println`,
  `to_str` (accept any value; bools print as `true`/`false`), `str_at`, `substr`,
  `sqrt`, `sin`, `cos`, `pow`, `clock_ms`.
* **Entry:** the compiler generates a `__start` that initialises globals and calls
  `main`. Compile errors point at the source with a caret.
* Calls pass arguments in fresh consecutive registers at the top of the frame,
  which is exactly the VM's overlapping-window calling convention, so there is no
  argument copying; locals live in fixed registers.

```
svm run examples/fib.svl
svm build examples/sort.svl -o sort.svm
svm dis examples/fib.svl        # see the bytecode the compiler produced
```

## Examples

`examples/` has assembly programs (`fib`, `sieve`, `strings`, `linked_list`, `funcref`,
`gc_stress`; try `svm run examples/gc_stress.svmasm --heap-limit 4000000 --stats`)
and Svl programs (`fib.svl`, `sort.svl`, `tree.svl`, `mandelbrot.svl`, `globals.svl`).

## Known limits / ideas for next steps

* Svl has no first-class functions, generics, modules or multiple return values yet,
  and no type inference across function boundaries (signatures are explicit).
* Single-threaded, non-incremental GC; no generations.
* One return value per function; no tail calls; no exceptions beyond traps.
* The verifier is structural, not a typed verifier like the JVM's or WASM's.
* Possible next steps: threaded dispatch / superinstructions, a typed
  verifier, an incremental GC, closures and methods in Svl.
