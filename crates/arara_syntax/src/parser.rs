use crate::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, Function, Item, Param, Program, Stmt, TypeRef,
    UnaryOp,
};
use crate::lexer::{Token, TokenKind};
use crate::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub label: String,
    pub span: Span,
}

pub fn parse(tokens: &[Token<'_>], source_len: usize) -> Result<Program, ParseError> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        source_len,
    };
    parser.parse_program()
}

struct Parser<'a, 'src> {
    tokens: &'a [Token<'src>],
    pos: usize,
    source_len: usize,
}

impl<'a, 'src> Parser<'a, 'src> {
    fn parse_program(&mut self) -> Result<Program, ParseError> {
        self.skip_newlines();
        if self.is_eof() {
            return Ok(Program { items: Vec::new() });
        }

        if self.check(&TokenKind::Fn) {
            let mut items = Vec::new();
            while !self.is_eof() {
                if self.check(&TokenKind::Fn) {
                    items.push(Item::Function(self.parse_function()?));
                } else {
                    let span = self.current_span();
                    return Err(ParseError {
                        message: "unexpected top-level statement after function declaration"
                            .to_string(),
                        label: "expected `fn` declaration here".to_string(),
                        span,
                    });
                }
                self.skip_newlines();
            }
            Ok(Program { items })
        } else {
            let start = self.current_span();
            let mut stmts = Vec::new();
            while !self.is_eof() {
                if self.check(&TokenKind::Fn) {
                    return Err(ParseError {
                        message: "cannot mix top-level statements and `fn` declarations"
                            .to_string(),
                        label: "move top-level statements inside `fn main()`".to_string(),
                        span: self.current_span(),
                    });
                }
                stmts.push(self.parse_stmt()?);
                if !self.is_eof() && !self.eat_newlines() {
                    return Err(ParseError {
                        message: "expected newline between statements".to_string(),
                        label: "expected newline before this token".to_string(),
                        span: self.current_span(),
                    });
                }
                self.skip_newlines();
            }
            let end = stmts.last().map_or(start, stmt_span);
            let body_span = start.merge(end);
            Ok(Program {
                items: vec![Item::Function(Function {
                    name: "main".to_string(),
                    name_span: body_span,
                    params: Vec::new(),
                    return_type: None,
                    body: Block {
                        stmts,
                        span: body_span,
                    },
                    span: body_span,
                })],
            })
        }
    }

    fn parse_function(&mut self) -> Result<Function, ParseError> {
        let fn_tok = self.expect(&TokenKind::Fn, "expected `fn`")?;
        let (name, name_span) = self.expect_ident("expected function name")?;
        self.expect(&TokenKind::LParen, "expected `(` after function name")?;

        let mut params = Vec::new();
        self.skip_newlines();
        if !self.check(&TokenKind::RParen) {
            loop {
                self.skip_newlines();
                let (param_name, p_start) = self.expect_ident("expected parameter name")?;
                self.expect(&TokenKind::Colon, "expected `:` after parameter name")?;
                let ty = self.parse_type_ref()?;
                let p_end = ty.span;
                params.push(Param {
                    name: param_name,
                    name_span: p_start,
                    ty,
                    span: p_start.merge(p_end),
                });
                self.skip_newlines();
                if self.match_kind(&TokenKind::Comma) {
                    self.skip_newlines();
                    if self.check(&TokenKind::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "expected `)` after parameters")?;

        let return_type = if self.match_kind(&TokenKind::Arrow) {
            Some(self.parse_type_ref()?)
        } else {
            None
        };

        self.skip_newlines();
        let body = self.parse_block()?;
        let span = fn_tok.span.merge(body.span);

        Ok(Function {
            name,
            name_span,
            params,
            return_type,
            body,
            span,
        })
    }

    fn parse_type_ref(&mut self) -> Result<TypeRef, ParseError> {
        let (name, span) = self.expect_ident("expected type name")?;
        Ok(TypeRef { name, span })
    }

    fn parse_block(&mut self) -> Result<Block, ParseError> {
        let open = self.expect(&TokenKind::LBrace, "expected `{`")?;
        self.skip_newlines();

        let mut stmts = Vec::new();
        while !self.check(&TokenKind::RBrace) {
            if self.is_eof() {
                return Err(ParseError {
                    message: "unclosed block".to_string(),
                    label: "expected `}` before end of file".to_string(),
                    span: self.eof_span(),
                });
            }

            stmts.push(self.parse_stmt()?);

            if self.check(&TokenKind::RBrace) {
                break;
            }
            if !self.eat_newlines() {
                return Err(ParseError {
                    message: "expected newline or `}` after statement".to_string(),
                    label: "unexpected token on same line".to_string(),
                    span: self.current_span(),
                });
            }
            self.skip_newlines();
        }

        let close = self.expect(&TokenKind::RBrace, "expected `}`")?;
        Ok(Block {
            stmts,
            span: open.span.merge(close.span),
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let Some(tok) = self.peek().cloned() else {
            return Err(ParseError {
                message: "unexpected end of input".to_string(),
                label: "expected a statement here".to_string(),
                span: self.eof_span(),
            });
        };

        match tok.kind {
            TokenKind::Let | TokenKind::Var => self.parse_let_or_var(),
            TokenKind::While => self.parse_while(),
            TokenKind::Break => {
                self.advance();
                Ok(Stmt::Break { span: tok.span })
            }
            TokenKind::Continue => {
                self.advance();
                Ok(Stmt::Continue { span: tok.span })
            }
            TokenKind::Return => self.parse_return(),
            TokenKind::Ident => {
                if let Some(assign_op) = self.peek_assign_op_at(1) {
                    self.parse_assign(assign_op)
                } else {
                    let expr = self.parse_expr()?;
                    let span = expr.span;
                    Ok(Stmt::Expr { expr, span })
                }
            }
            _ => {
                let expr = self.parse_expr()?;
                let span = expr.span;
                Ok(Stmt::Expr { expr, span })
            }
        }
    }

    fn parse_let_or_var(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.peek().cloned().expect("checked");
        let mutable = kw.kind == TokenKind::Var;
        self.advance();

        let (name, name_span) = self.expect_ident("expected variable name")?;
        let ty = if self.match_kind(&TokenKind::Colon) {
            Some(self.parse_type_ref()?)
        } else {
            None
        };

        self.expect(&TokenKind::Eq, "expected `=` in variable declaration")?;
        self.skip_newlines();
        let value = self.parse_expr()?;
        let span = kw.span.merge(value.span);

        Ok(Stmt::Let {
            name,
            name_span,
            mutable,
            ty,
            value,
            span,
        })
    }

    fn parse_assign(&mut self, op: Option<BinaryOp>) -> Result<Stmt, ParseError> {
        let (target, target_span) = self.expect_ident("expected variable name")?;
        self.advance(); // consume `=` or `+=`, etc.
        self.skip_newlines();
        let value = self.parse_expr()?;
        let span = target_span.merge(value.span);
        Ok(Stmt::Assign {
            target,
            target_span,
            op,
            value,
            span,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.expect(&TokenKind::While, "expected `while`")?;
        let cond = self.parse_expr()?;
        self.skip_newlines();
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(Stmt::While { cond, body, span })
    }

    fn parse_return(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.expect(&TokenKind::Return, "expected `return`")?;
        let value = if self.is_eof()
            || self.check(&TokenKind::Newline)
            || self.check(&TokenKind::RBrace)
        {
            None
        } else {
            Some(self.parse_expr()?)
        };
        let span = value.as_ref().map_or(kw.span, |v| kw.span.merge(v.span));
        Ok(Stmt::Return { value, span })
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.parse_expr_bp(0)
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_prefix()?;

        loop {
            if self.check(&TokenKind::LParen) {
                let l_bp = 13;
                if l_bp < min_bp {
                    break;
                }
                lhs = self.parse_call(lhs)?;
                continue;
            }

            let Some((op, l_bp, r_bp)) = self.peek_infix_op() else {
                break;
            };
            if l_bp < min_bp {
                break;
            }

            self.advance();
            self.skip_newlines();
            let rhs = self.parse_expr_bp(r_bp)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }

        Ok(lhs)
    }

    fn parse_prefix(&mut self) -> Result<Expr, ParseError> {
        let Some(tok) = self.peek().cloned() else {
            return Err(ParseError {
                message: "unexpected end of input".to_string(),
                label: "expected an expression here".to_string(),
                span: self.eof_span(),
            });
        };

        match &tok.kind {
            TokenKind::Int(value) => {
                let value = *value;
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Int(value),
                    span: tok.span,
                })
            }
            TokenKind::True => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Bool(true),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Bool(false),
                    span: tok.span,
                })
            }
            TokenKind::Ident => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Ident(tok.slice.to_string()),
                    span: tok.span,
                })
            }
            TokenKind::Minus | TokenKind::Bang => {
                let op = if tok.kind == TokenKind::Minus {
                    UnaryOp::Neg
                } else {
                    UnaryOp::Not
                };
                self.advance();
                self.skip_newlines();
                let rhs = self.parse_expr_bp(11)?;
                let span = tok.span.merge(rhs.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op,
                        expr: Box::new(rhs),
                    },
                    span,
                })
            }
            TokenKind::If => self.parse_if_expr(),
            TokenKind::LParen => {
                self.advance();
                self.skip_newlines();
                let inner = self.parse_expr()?;
                self.skip_newlines();
                let close = self.expect(&TokenKind::RParen, "expected `)` after expression")?;
                let span = tok.span.merge(close.span);
                Ok(Expr {
                    kind: ExprKind::Grouping(Box::new(inner)),
                    span,
                })
            }
            _ => Err(ParseError {
                message: format!("unexpected token `{}`", tok.slice),
                label: "expected an expression".to_string(),
                span: tok.span,
            }),
        }
    }

    fn parse_if_expr(&mut self) -> Result<Expr, ParseError> {
        let if_tok = self.expect(&TokenKind::If, "expected `if`")?;
        let cond = self.parse_expr()?;
        self.skip_newlines();
        let then_block = self.parse_block()?;

        let mut end_span = then_block.span;
        let else_branch = if self.peek_next_non_newline_is(&TokenKind::Else) {
            self.skip_newlines();
            self.expect(&TokenKind::Else, "expected `else`")?;
            self.skip_newlines();
            if self.check(&TokenKind::If) {
                let elif = self.parse_if_expr()?;
                end_span = elif.span;
                Some(Box::new(ElseBranch::If(elif)))
            } else {
                let else_blk = self.parse_block()?;
                end_span = else_blk.span;
                Some(Box::new(ElseBranch::Block(else_blk)))
            }
        } else {
            None
        };

        Ok(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_branch,
            },
            span: if_tok.span.merge(end_span),
        })
    }

    fn parse_call(&mut self, callee: Expr) -> Result<Expr, ParseError> {
        self.expect(&TokenKind::LParen, "expected `(`")?;
        self.skip_newlines();
        let mut args = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                self.skip_newlines();
                args.push(self.parse_expr()?);
                self.skip_newlines();
                if self.match_kind(&TokenKind::Comma) {
                    self.skip_newlines();
                    if self.check(&TokenKind::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        let close = self.expect(&TokenKind::RParen, "expected `)` after arguments")?;
        let span = callee.span.merge(close.span);
        Ok(Expr {
            kind: ExprKind::Call {
                callee: Box::new(callee),
                args,
            },
            span,
        })
    }

    fn peek_assign_op_at(&self, offset: usize) -> Option<Option<BinaryOp>> {
        let tok = self.tokens.get(self.pos + offset)?;
        match tok.kind {
            TokenKind::Eq => Some(None),
            TokenKind::PlusEq => Some(Some(BinaryOp::Add)),
            TokenKind::MinusEq => Some(Some(BinaryOp::Sub)),
            TokenKind::StarEq => Some(Some(BinaryOp::Mul)),
            TokenKind::SlashEq => Some(Some(BinaryOp::Div)),
            TokenKind::PercentEq => Some(Some(BinaryOp::Mod)),
            _ => None,
        }
    }

    fn peek_infix_op(&self) -> Option<(BinaryOp, u8, u8)> {
        let tok = self.peek()?;
        match tok.kind {
            TokenKind::OrOr => Some((BinaryOp::Or, 1, 2)),
            TokenKind::AndAnd => Some((BinaryOp::And, 3, 4)),
            TokenKind::EqEq => Some((BinaryOp::Eq, 5, 6)),
            TokenKind::BangEq => Some((BinaryOp::Neq, 5, 6)),
            TokenKind::Lt => Some((BinaryOp::Lt, 5, 6)),
            TokenKind::LtEq => Some((BinaryOp::Le, 5, 6)),
            TokenKind::Gt => Some((BinaryOp::Gt, 5, 6)),
            TokenKind::GtEq => Some((BinaryOp::Ge, 5, 6)),
            TokenKind::Plus => Some((BinaryOp::Add, 7, 8)),
            TokenKind::Minus => Some((BinaryOp::Sub, 7, 8)),
            TokenKind::Star => Some((BinaryOp::Mul, 9, 10)),
            TokenKind::Slash => Some((BinaryOp::Div, 9, 10)),
            TokenKind::Percent => Some((BinaryOp::Mod, 9, 10)),
            _ => None,
        }
    }

    fn peek_next_non_newline_is(&self, kind: &TokenKind) -> bool {
        let mut idx = self.pos;
        while let Some(tok) = self.tokens.get(idx) {
            if tok.kind == TokenKind::Newline {
                idx += 1;
                continue;
            }
            return &tok.kind == kind;
        }
        false
    }

    fn skip_newlines(&mut self) {
        while self.check(&TokenKind::Newline) {
            self.advance();
        }
    }

    fn eat_newlines(&mut self) -> bool {
        let mut ate = false;
        while self.check(&TokenKind::Newline) {
            self.advance();
            ate = true;
        }
        ate
    }

    fn expect(&mut self, kind: &TokenKind, msg: &str) -> Result<Token<'src>, ParseError> {
        match self.peek() {
            Some(tok) if &tok.kind == kind => {
                let tok = tok.clone();
                self.advance();
                Ok(tok)
            }
            Some(tok) => Err(ParseError {
                message: format!("{msg}, found `{}`", tok.slice),
                label: msg.to_string(),
                span: tok.span,
            }),
            None => Err(ParseError {
                message: format!("{msg}, reached end of file"),
                label: msg.to_string(),
                span: self.eof_span(),
            }),
        }
    }

    fn expect_ident(&mut self, msg: &str) -> Result<(String, Span), ParseError> {
        match self.peek() {
            Some(tok) if tok.kind == TokenKind::Ident => {
                let name = tok.slice.to_string();
                let span = tok.span;
                self.advance();
                Ok((name, span))
            }
            Some(tok) => Err(ParseError {
                message: format!("{msg}, found `{}`", tok.slice),
                label: msg.to_string(),
                span: tok.span,
            }),
            None => Err(ParseError {
                message: format!("{msg}, reached end of file"),
                label: msg.to_string(),
                span: self.eof_span(),
            }),
        }
    }

    fn match_kind(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn check(&self, kind: &TokenKind) -> bool {
        self.peek().is_some_and(|tok| &tok.kind == kind)
    }

    fn peek(&self) -> Option<&Token<'src>> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) {
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn current_span(&self) -> Span {
        self.peek().map_or_else(|| self.eof_span(), |t| t.span)
    }

    fn eof_span(&self) -> Span {
        Span::new(self.source_len, self.source_len)
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Return { span, .. }
        | Stmt::Expr { span, .. } => *span,
    }
}
