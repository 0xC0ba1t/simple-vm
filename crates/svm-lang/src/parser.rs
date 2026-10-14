use crate::ast::*;
use crate::error::{CompileError, Pos, R};
use crate::lexer::{Tok, Token};

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
    /// Struct literals are not allowed directly in `if`/`while`/`for` heads.
    no_struct: bool,
}

pub fn parse(toks: Vec<Token>) -> R<Vec<Item>> {
    let mut p = Parser { toks, i: 0, no_struct: false };
    let mut items = Vec::new();
    while p.peek() != &Tok::Eof {
        items.push(p.item()?);
    }
    Ok(items)
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Ident(s) => format!("identifier `{s}`"),
        Tok::Int(v) => format!("`{v}`"),
        Tok::Float(v) => format!("`{v}`"),
        Tok::Str(_) => "a string literal".into(),
        Tok::Eof => "end of file".into(),
        other => format!("`{}`", token_text(other)),
    }
}

fn token_text(t: &Tok) -> &'static str {
    match t {
        Tok::Fn => "fn",
        Tok::Pub => "pub",
        Tok::Extern => "extern",
        Tok::Struct => "struct",
        Tok::Let => "let",
        Tok::Global => "global",
        Tok::If => "if",
        Tok::Else => "else",
        Tok::While => "while",
        Tok::For => "for",
        Tok::In => "in",
        Tok::Return => "return",
        Tok::Break => "break",
        Tok::Continue => "continue",
        Tok::True => "true",
        Tok::False => "false",
        Tok::Nil => "nil",
        Tok::As => "as",
        Tok::LParen => "(",
        Tok::RParen => ")",
        Tok::LBrace => "{",
        Tok::RBrace => "}",
        Tok::LBracket => "[",
        Tok::RBracket => "]",
        Tok::Comma => ",",
        Tok::Semi => ";",
        Tok::Colon => ":",
        Tok::Dot => ".",
        Tok::DotDot => "..",
        Tok::Arrow => "->",
        Tok::Assign => "=",
        Tok::PlusEq => "+=",
        Tok::MinusEq => "-=",
        Tok::StarEq => "*=",
        Tok::SlashEq => "/=",
        Tok::PercentEq => "%=",
        Tok::EqEq => "==",
        Tok::NotEq => "!=",
        Tok::Lt => "<",
        Tok::Le => "<=",
        Tok::Gt => ">",
        Tok::Ge => ">=",
        Tok::Plus => "+",
        Tok::Minus => "-",
        Tok::Star => "*",
        Tok::Slash => "/",
        Tok::Percent => "%",
        Tok::Amp => "&",
        Tok::Pipe => "|",
        Tok::Caret => "^",
        Tok::Tilde => "~",
        Tok::Shl => "<<",
        Tok::Shr => ">>",
        Tok::AndAnd => "&&",
        Tok::OrOr => "||",
        Tok::Bang => "!",
        _ => "?",
    }
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].pos
    }
    fn bump(&mut self) -> Token {
        let t = self.toks[self.i].clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == t {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: Tok, what: &str) -> R<Pos> {
        if self.peek() == &t {
            Ok(self.bump().pos)
        } else {
            Err(CompileError::new(self.pos(), format!("expected {what}, found {}", describe(self.peek()))))
        }
    }
    fn ident(&mut self, what: &str) -> R<(String, Pos)> {
        match self.peek().clone() {
            Tok::Ident(s) => {
                let p = self.bump().pos;
                Ok((s, p))
            }
            _ => Err(CompileError::new(self.pos(), format!("expected {what}, found {}", describe(self.peek())))),
        }
    }

    // ------------------------------------------------------------ items

    fn item(&mut self) -> R<Item> {
        let pos = self.pos();
        match self.peek() {
            Tok::Pub | Tok::Fn => {
                let public = self.eat(&Tok::Pub);
                self.expect(Tok::Fn, "`fn`")?;
                let (name, _) = self.ident("a function name")?;
                let params = self.params()?;
                let ret = self.ret_type()?;
                let body = self.block()?;
                Ok(Item::Fn { name, params, ret, body, public, pos })
            }
            Tok::Extern => {
                self.bump();
                let module = match self.bump().tok {
                    Tok::Str(s) => s,
                    _ => return Err(CompileError::new(pos, "expected a module name string after `extern`")),
                };
                self.expect(Tok::Fn, "`fn`")?;
                let (name, _) = self.ident("a function name")?;
                let params = self.params()?;
                let ret = self.ret_type()?;
                self.expect(Tok::Semi, "`;`")?;
                Ok(Item::Extern { module, name, params, ret, pos })
            }
            Tok::Struct => {
                self.bump();
                let (name, _) = self.ident("a struct name")?;
                self.expect(Tok::LBrace, "`{`")?;
                let mut fields = Vec::new();
                while self.peek() != &Tok::RBrace {
                    let (fname, fpos) = self.ident("a field name")?;
                    self.expect(Tok::Colon, "`:`")?;
                    let ty = self.ty()?;
                    fields.push(Param { name: fname, ty, pos: fpos });
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(Tok::RBrace, "`}`")?;
                Ok(Item::Struct { name, fields, pos })
            }
            Tok::Global => {
                self.bump();
                let (name, _) = self.ident("a global name")?;
                self.expect(Tok::Colon, "`:` (globals need a type)")?;
                let ty = self.ty()?;
                self.expect(Tok::Assign, "`=`")?;
                let init = self.expr()?;
                self.expect(Tok::Semi, "`;`")?;
                Ok(Item::Global { name, ty, init, pos })
            }
            other => Err(CompileError::new(
                pos,
                format!("expected `fn`, `struct`, `global` or `extern`, found {}", describe(other)),
            )),
        }
    }

    fn params(&mut self) -> R<Vec<Param>> {
        self.expect(Tok::LParen, "`(`")?;
        let mut ps = Vec::new();
        while self.peek() != &Tok::RParen {
            let (name, pos) = self.ident("a parameter name")?;
            self.expect(Tok::Colon, "`:`")?;
            let ty = self.ty()?;
            ps.push(Param { name, ty, pos });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen, "`)`")?;
        Ok(ps)
    }

    fn ret_type(&mut self) -> R<Ty> {
        if self.eat(&Tok::Arrow) {
            self.ty()
        } else {
            Ok(Ty::Void)
        }
    }

    fn ty(&mut self) -> R<Ty> {
        if self.eat(&Tok::LBracket) {
            let t = self.ty()?;
            self.expect(Tok::RBracket, "`]`")?;
            return Ok(Ty::Array(Box::new(t)));
        }
        let (n, _) = self.ident("a type")?;
        Ok(match n.as_str() {
            "int" => Ty::Int,
            "float" => Ty::Float,
            "bool" => Ty::Bool,
            "str" => Ty::Str,
            "bytes" => Ty::Bytes,
            "any" => Ty::Any,
            _ => Ty::Struct(n),
        })
    }

    // ------------------------------------------------------------ statements

    fn block(&mut self) -> R<Block> {
        self.expect(Tok::LBrace, "`{`")?;
        let saved = std::mem::replace(&mut self.no_struct, false);
        let mut stmts = Vec::new();
        while self.peek() != &Tok::RBrace {
            if self.peek() == &Tok::Eof {
                return Err(CompileError::new(self.pos(), "unexpected end of file, missing `}`"));
            }
            stmts.push(self.stmt()?);
        }
        self.bump();
        self.no_struct = saved;
        Ok(stmts)
    }

}
