//! The execution engine: call frames, the interpreter loop, traps and GC
//! integration. It knows nothing about loading files or what host functions
//! exist; those are supplied by the runtime layer.
