use crate::lexer::escape;
use std::collections::BTreeSet;
use std::fmt::Write;
use svm_bytecode::{Const, Format, Module};

/// Render a module as assembly text that [`crate::assemble`] accepts.
pub fn disassemble(m: &Module) -> String {
    let mut o = String::new();
    for (i, imp) in m.imports.iter().enumerate() {
        let _ = writeln!(o, ".import imp{i} {}.{} {}", imp.module, imp.name, imp.nparams);
    }
    for g in 0..m.globals {
        let _ = writeln!(o, ".global g{g}");
    }
    for (fi, f) in m.functions.iter().enumerate() {
        let exported = m.exports.iter().any(|e| e.func as usize == fi);
        let _ = writeln!(o, "\n.func {} {} {}{}", f.name, f.nparams, f.nregs, if exported { " export" } else { "" });

        let mut targets = BTreeSet::new();
        for (pc, ins) in f.code.iter().enumerate() {
            if let Some(op) = ins.opcode() {
                if matches!(op.format(), Format::J | Format::RJ) {
                    targets.insert((pc as i64 + 1 + ins.sbx() as i64) as usize);
                }
            }
        }
        for (pc, ins) in f.code.iter().enumerate() {
            if targets.contains(&pc) {
                let _ = writeln!(o, "L{pc}:");
            }
            let Some(op) = ins.opcode() else {
                let _ = writeln!(o, "    ; invalid instruction {:#010x}", ins.0);
                continue;
            };
            let (a, b, c) = (ins.a(), ins.b(), ins.c());
            let operands = match op.format() {
                Format::None => String::new(),
                Format::R => format!("r{a}"),
                Format::RR => format!("r{a}, r{b}"),
                Format::RRR => format!("r{a}, r{b}, r{c}"),
                Format::RRI => format!("r{a}, r{b}, {c}"),
                Format::RI => format!("r{a}, {b}"),
                Format::RK => match m.consts.get(ins.bx() as usize) {
                    Some(Const::Int(v)) => format!("r{a}, {v}"),
                    Some(Const::Float(v)) => format!("r{a}, {v:?}"),
                    Some(Const::Str(s)) => format!("r{a}, {}", escape(s)),
                    None => format!("r{a}, <bad const {}>", ins.bx()),
                },
                Format::RS => format!("r{a}, {}", ins.sbx()),
                Format::J => format!("L{}", pc as i64 + 1 + ins.sbx() as i64),
                Format::RJ => format!("r{a}, L{}", pc as i64 + 1 + ins.sbx() as i64),
                Format::RF => match m.functions.get(ins.bx() as usize) {
                    Some(t) => format!("r{a}, {}", t.name),
                    None => format!("r{a}, <bad func {}>", ins.bx()),
                },
                Format::RH => format!("r{a}, imp{}", ins.bx()),
                Format::RG => format!("r{a}, g{}", ins.bx()),
                Format::RN => format!("r{a}, {}", ins.bx()),
            };
            let _ = writeln!(o, "    {:<10}{}", op.mnemonic(), operands);
        }
        let _ = writeln!(o, ".end");
    }
    if let Some(s) = m.start {
        if let Some(f) = m.functions.get(s as usize) {
            let _ = writeln!(o, "\n.start {}", f.name);
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use crate::{assemble, disassemble};

    const SRC: &str = r#"
.import println env.println 1
.global counter
.func helper 1 3
    loadk r1, "a;b\n\"q\""
    loadk r2, 2.5
    concat r0, r0, r1
    ret r0
.end
.func main 0 4 export
    loadi r0, 3
top:
    jf r0, out
    loadi r1, -1
    add r0, r0, r1
    setglobal r0, counter
    jmp top
out:
    funcref r1, helper
    calli r1, 0
    callh r0, println
    retnil
.end
.start main
"#;

    #[test]
    fn disassembly_reassembles_to_identical_module() {
        let m = assemble(SRC).unwrap();
        let text = disassemble(&m);
        let m2 = assemble(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(m.functions, m2.functions);
        assert_eq!(m.consts, m2.consts);
        assert_eq!(m.exports, m2.exports);
        assert_eq!(m.start, m2.start);
    }

    #[test]
    fn errors_carry_line_numbers() {
        let err = assemble(".func f 0 2\n  bogus r0\n.end").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(assemble(".func f 0 2\n  jmp nowhere\n.end").is_err());
        assert!(assemble(".func f 0 2\n  move r0\n.end").is_err());
        assert!(assemble(".func f 0 2\n  loadi r0, 70000\n.end").is_err());
        assert!(assemble(".func f 0 2\n  retnil").is_err());
        assert!(assemble("  retnil").is_err());
    }
}
