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

    fn cond_expr(&mut self) -> R<Expr> {
        let saved = std::mem::replace(&mut self.no_struct, true);
        let e = self.expr();
        self.no_struct = saved;
        e
    }

    fn stmt(&mut self) -> R<Stmt> {
        let pos = self.pos();
        let kind = match self.peek() {
            Tok::Let => {
                self.bump();
                let (name, _) = self.ident("a variable name")?;
                let ty = if self.eat(&Tok::Colon) { Some(self.ty()?) } else { None };
                self.expect(Tok::Assign, "`=`")?;
                let init = self.expr()?;
                self.expect(Tok::Semi, "`;`")?;
                StmtKind::Let(name, ty, init)
            }
            Tok::If => return self.if_stmt(),
            Tok::While => {
                self.bump();
                let c = self.cond_expr()?;
                StmtKind::While(c, self.block()?)
            }
            Tok::For => {
                self.bump();
                let (name, _) = self.ident("a loop variable")?;
                self.expect(Tok::In, "`in`")?;
                let saved = std::mem::replace(&mut self.no_struct, true);
                let a = self.expr();
                let a = match a {
                    Ok(a) => a,
                    Err(e) => {
                        self.no_struct = saved;
                        return Err(e);
                    }
                };
                let r = self.expect(Tok::DotDot, "`..`");
                let b = if r.is_ok() { self.expr() } else { Err(r.unwrap_err()) };
                self.no_struct = saved;
                StmtKind::For(name, a, b?, self.block()?)
            }
            Tok::Return => {
                self.bump();
                let v = if self.peek() == &Tok::Semi { None } else { Some(self.expr()?) };
                self.expect(Tok::Semi, "`;`")?;
                StmtKind::Return(v)
            }
            Tok::Break => {
                self.bump();
                self.expect(Tok::Semi, "`;`")?;
                StmtKind::Break
            }
            Tok::Continue => {
                self.bump();
                self.expect(Tok::Semi, "`;`")?;
                StmtKind::Continue
            }
            Tok::LBrace => StmtKind::Block(self.block()?),
            _ => {
                let lhs = self.expr()?;
                let op = match self.peek() {
                    Tok::Assign => None,
                    Tok::PlusEq => Some(BinOp::Add),
                    Tok::MinusEq => Some(BinOp::Sub),
                    Tok::StarEq => Some(BinOp::Mul),
                    Tok::SlashEq => Some(BinOp::Div),
                    Tok::PercentEq => Some(BinOp::Rem),
                    _ => {
                        self.expect(Tok::Semi, "`;`")?;
                        return Ok(Stmt { kind: StmtKind::Expr(lhs), pos });
                    }
                };
                let opos = self.bump().pos;
                let rhs = self.expr()?;
                self.expect(Tok::Semi, "`;`")?;
                let rhs = match op {
                    None => rhs,
                    Some(op) => Expr {
                        kind: ExprKind::Binary(op, Box::new(lhs.clone()), Box::new(rhs)),
                        pos: opos,
                    },
                };
                StmtKind::Assign(lhs, rhs)
            }
        };
        Ok(Stmt { kind, pos })
    }

    fn if_stmt(&mut self) -> R<Stmt> {
        let pos = self.pos();
        self.expect(Tok::If, "`if`")?;
        let c = self.cond_expr()?;
        let then = self.block()?;
        let els = if self.eat(&Tok::Else) {
            if self.peek() == &Tok::If {
                Some(vec![self.if_stmt()?])
            } else {
                Some(self.block()?)
            }
        } else {
            None
        };
        Ok(Stmt { kind: StmtKind::If(c, then, els), pos })
    }

    // ------------------------------------------------------------ expressions

    pub fn expr(&mut self) -> R<Expr> {
        self.binary(0)
    }

    fn bin_op(t: &Tok) -> Option<(BinOp, u8)> {
        Some(match t {
            Tok::OrOr => (BinOp::Or, 1),
            Tok::AndAnd => (BinOp::And, 2),
            Tok::EqEq => (BinOp::Eq, 3),
            Tok::NotEq => (BinOp::Ne, 3),
            Tok::Lt => (BinOp::Lt, 4),
            Tok::Le => (BinOp::Le, 4),
            Tok::Gt => (BinOp::Gt, 4),
            Tok::Ge => (BinOp::Ge, 4),
            Tok::Pipe => (BinOp::BitOr, 5),
            Tok::Caret => (BinOp::BitXor, 6),
            Tok::Amp => (BinOp::BitAnd, 7),
            Tok::Shl => (BinOp::Shl, 8),
            Tok::Shr => (BinOp::Shr, 8),
            Tok::Plus => (BinOp::Add, 9),
            Tok::Minus => (BinOp::Sub, 9),
            Tok::Star => (BinOp::Mul, 10),
            Tok::Slash => (BinOp::Div, 10),
            Tok::Percent => (BinOp::Rem, 10),
            _ => return None,
        })
    }

    fn binary(&mut self, min_prec: u8) -> R<Expr> {
        let mut lhs = self.cast()?;
        while let Some((op, prec)) = Self::bin_op(self.peek()) {
            if prec <= min_prec {
                break;
            }
            let pos = self.bump().pos;
            let rhs = self.binary(prec)?;
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), pos };
        }
        Ok(lhs)
    }

    fn cast(&mut self) -> R<Expr> {
        let mut e = self.unary()?;
        while self.peek() == &Tok::As {
            let pos = self.bump().pos;
            let t = self.ty()?;
            e = Expr { kind: ExprKind::Cast(Box::new(e), t), pos };
        }
        Ok(e)
    }

    fn unary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let op = match self.peek() {
            Tok::Minus => UnOp::Neg,
            Tok::Bang => UnOp::Not,
            Tok::Tilde => UnOp::BitNot,
            _ => return self.postfix(),
        };
        self.bump();
        let e = self.unary()?;
        // fold `-literal` so i64::MIN and negative float literals work
        if op == UnOp::Neg {
            match e.kind {
                ExprKind::Int(v) => return Ok(Expr { kind: ExprKind::Int(v.wrapping_neg()), pos }),
                ExprKind::Float(v) => return Ok(Expr { kind: ExprKind::Float(-v), pos }),
                _ => {}
            }
        }
        Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), pos })
    }

    fn postfix(&mut self) -> R<Expr> {
        let mut e = self.primary()?;
        loop {
            let pos = self.pos();
            match self.peek() {
                Tok::LBracket => {
                    self.bump();
                    let saved = std::mem::replace(&mut self.no_struct, false);
                    let idx = self.expr();
                    self.no_struct = saved;
                    let idx = idx?;
                    self.expect(Tok::RBracket, "`]`")?;
                    e = Expr { kind: ExprKind::Index(Box::new(e), Box::new(idx)), pos };
                }
                Tok::Dot => {
                    self.bump();
                    let (name, _) = self.ident("a field name")?;
                    e = Expr { kind: ExprKind::Field(Box::new(e), name), pos };
                }
                _ => return Ok(e),
            }
        }
    }

    fn primary(&mut self) -> R<Expr> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Int(v) => {
                self.bump();
                ExprKind::Int(v)
            }
            Tok::Float(v) => {
                self.bump();
                ExprKind::Float(v)
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Str(s)
            }
            Tok::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::Nil => {
                self.bump();
                ExprKind::Nil
            }
            Tok::LParen => {
                self.bump();
                let saved = std::mem::replace(&mut self.no_struct, false);
                let e = self.expr();
                self.no_struct = saved;
                let e = e?;
                self.expect(Tok::RParen, "`)`")?;
                return Ok(e);
            }
            Tok::LBracket => {
                self.bump();
                let saved = std::mem::replace(&mut self.no_struct, false);
                let r = self.array_lit();
                self.no_struct = saved;
                r?
            }
            Tok::Ident(name) => {
                self.bump();
                if self.peek() == &Tok::LParen {
                    self.bump();
                    let saved = std::mem::replace(&mut self.no_struct, false);
                    let mut args = Vec::new();
                    let mut res = Ok(());
                    while self.peek() != &Tok::RParen {
                        match self.expr() {
                            Ok(a) => args.push(a),
                            Err(e) => {
                                res = Err(e);
                                break;
                            }
                        }
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.no_struct = saved;
                    res?;
                    self.expect(Tok::RParen, "`)`")?;
                    ExprKind::Call(name, args)
                } else if !self.no_struct
                    && self.peek() == &Tok::LBrace
                    && name.chars().next().map_or(false, |c| c.is_uppercase())
                {
                    self.bump();
                    let saved = std::mem::replace(&mut self.no_struct, false);
                    let mut fields = Vec::new();
                    let mut res: R<()> = Ok(());
                    while self.peek() != &Tok::RBrace {
                        let r = (|| {
                            let (fname, fpos) = self.ident("a field name")?;
                            self.expect(Tok::Colon, "`:`")?;
                            let v = self.expr()?;
                            fields.push((fname, v, fpos));
                            Ok(())
                        })();
                        if let Err(e) = r {
                            res = Err(e);
                            break;
                        }
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.no_struct = saved;
                    res?;
                    self.expect(Tok::RBrace, "`}`")?;
                    ExprKind::StructLit(name, fields)
                } else {
                    ExprKind::Var(name)
                }
            }
            other => {
                return Err(CompileError::new(pos, format!("expected an expression, found {}", describe(&other))));
            }
        };
        Ok(Expr { kind, pos })
    }

    fn array_lit(&mut self) -> R<ExprKind> {
        if self.eat(&Tok::RBracket) {
            return Ok(ExprKind::ArrayLit(Vec::new()));
        }
        let first = self.expr()?;
        if self.eat(&Tok::Semi) {
            let n = self.expr()?;
            self.expect(Tok::RBracket, "`]`")?;
            return Ok(ExprKind::ArrayRepeat(Box::new(first), Box::new(n)));
        }
        let mut items = vec![first];
        while self.eat(&Tok::Comma) {
            if self.peek() == &Tok::RBracket {
                break;
            }
            items.push(self.expr()?);
        }
        self.expect(Tok::RBracket, "`]`")?;
        Ok(ExprKind::ArrayLit(items))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn items(s: &str) -> R<Vec<Item>> {
        parse(lex(s)?)
    }

    #[test]
    fn parses_function_with_precedence() {
        let it = items("fn f(a: int) -> int { return 1 + 2 * a; }").unwrap();
        let Item::Fn { body, .. } = &it[0] else { panic!() };
        let StmtKind::Return(Some(e)) = &body[0].kind else { panic!() };
        let ExprKind::Binary(BinOp::Add, _, rhs) = &e.kind else { panic!("{e:?}") };
        assert!(matches!(rhs.kind, ExprKind::Binary(BinOp::Mul, _, _)));
    }

    #[test]
    fn struct_literals_not_allowed_in_conditions() {
        assert!(items("struct P { x: int } fn f(p: P) { if p == P { x: 1 } { } }").is_err());
        assert!(items("struct P { x: int } fn f() { let p = P { x: 1 }; }").is_ok());
        // parenthesised is fine
        assert!(items("struct P { x: int } fn f(p: P) { if p != nil { } while (p == P { x: 1 }) { } }").is_ok());
    }

    #[test]
    fn compound_assignment_desugars() {
        let it = items("fn f() { let x = 1; x += 2; }").unwrap();
        let Item::Fn { body, .. } = &it[0] else { panic!() };
        let StmtKind::Assign(_, rhs) = &body[1].kind else { panic!() };
        assert!(matches!(rhs.kind, ExprKind::Binary(BinOp::Add, _, _)));
    }

    #[test]
    fn syntax_errors_are_located() {
        let e = items("fn f( { }").unwrap_err();
        assert_eq!(e.pos.line, 1);
        assert!(e.msg.contains("expected"));
        assert!(items("fn f() { let x = ; }").is_err());
        assert!(items("let x = 1;").is_err());
    }

    #[test]
    fn ranges_arrays_and_casts() {
        assert!(items("fn f() { for i in 0..10 { let a = [i; 3]; let b = [1, 2, 3,]; let c = i as float; } }").is_ok());
    }
}
