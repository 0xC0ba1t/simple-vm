use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileError {
    pub pos: Pos,
    pub msg: String,
}

impl CompileError {
    pub fn new(pos: Pos, msg: impl Into<String>) -> Self {
        CompileError { pos, msg: msg.into() }
    }

    /// Format with the offending source line and a caret.
    pub fn render(&self, file: &str, src: &str) -> String {
        let line = src.lines().nth(self.pos.line.saturating_sub(1) as usize).unwrap_or("");
        let gutter = self.pos.line.to_string();
        format!(
            "{}\n{pad}--> {}:{}:{}\n{pad} |\n{} | {}\n{pad} | {}^",
            self.msg,
            file,
            self.pos.line,
            self.pos.col,
            gutter,
            line,
            " ".repeat(self.pos.col.saturating_sub(1) as usize),
            pad = " ".repeat(gutter.len()),
        )
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.pos.line, self.pos.col, self.msg)
    }
}
impl std::error::Error for CompileError {}

pub type R<T> = Result<T, CompileError>;
