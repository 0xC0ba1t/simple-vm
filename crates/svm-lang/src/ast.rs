use crate::error::Pos;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Bytes,
    /// Only valid as the parameter type of an `extern` function.
    Any,
    Void,
    /// The type of the `nil` literal; assignable to any reference type.
    Nil,
    Array(Box<Ty>),
    Struct(String),
}

impl Ty {
    pub fn is_ref(&self) -> bool {
        matches!(self, Ty::Str | Ty::Bytes | Ty::Array(_) | Ty::Struct(_))
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int => write!(f, "int"),
            Ty::Float => write!(f, "float"),
            Ty::Bool => write!(f, "bool"),
            Ty::Str => write!(f, "str"),
            Ty::Bytes => write!(f, "bytes"),
            Ty::Any => write!(f, "any"),
            Ty::Void => write!(f, "void"),
            Ty::Nil => write!(f, "nil"),
            Ty::Array(t) => write!(f, "[{t}]"),
            Ty::Struct(n) => write!(f, "{n}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Nil,
    Var(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Field(Box<Expr>, String),
    ArrayLit(Vec<Expr>),
    /// `[value; count]`
    ArrayRepeat(Box<Expr>, Box<Expr>),
    StructLit(String, Vec<(String, Expr, Pos)>),
    Cast(Box<Expr>, Ty),
}

pub type Block = Vec<Stmt>;

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Let(String, Option<Ty>, Expr),
    Assign(Expr, Expr),
    Expr(Expr),
    If(Expr, Block, Option<Block>),
    While(Expr, Block),
    /// `for name in start..end { }` (end exclusive)
    For(String, Expr, Expr, Block),
    Return(Option<Expr>),
    Break,
    Continue,
    Block(Block),
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Ty,
    pub pos: Pos,
}

#[derive(Debug, Clone)]
pub enum Item {
    Fn { name: String, params: Vec<Param>, ret: Ty, body: Block, public: bool, pos: Pos },
    Extern { module: String, name: String, params: Vec<Param>, ret: Ty, pos: Pos },
    Struct { name: String, fields: Vec<Param>, pos: Pos },
    Global { name: String, ty: Ty, init: Expr, pos: Pos },
}
