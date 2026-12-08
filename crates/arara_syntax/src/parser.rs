use crate::ast::{BinaryOp, Block, Expr, ExprKind, Function, Item, Param, Program, Stmt, UnaryOp};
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
            let end = stmts.last().map_or(start, |s| match s {
                Stmt::Expr { span, .. } => *span,
            });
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
                let (param_ty, p_end) = self.expect_ident("expected parameter type")?;
                params.push(Param {
                    name: param_name,
                    ty: param_ty,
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
            let (ty, _) = self.expect_ident("expected return type after `->`")?;
            Some(ty)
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
        let expr = self.parse_expr()?;
        let span = expr.span;
        Ok(Stmt::Expr { expr, span })
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.parse_expr_bp(0)
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_prefix()?;

        loop {
            if self.check(&TokenKind::LParen) {
                let l_bp = 7;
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
            TokenKind::Ident => {
                self.advance();
                Ok(Expr {
                    kind: ExprKind::Ident(tok.slice.to_string()),
                    span: tok.span,
                })
            }
            TokenKind::Minus => {
                self.advance();
                self.skip_newlines();
                let rhs = self.parse_expr_bp(5)?;
                let span = tok.span.merge(rhs.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(rhs),
                    },
                    span,
                })
            }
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

    fn peek_infix_op(&self) -> Option<(BinaryOp, u8, u8)> {
        let tok = self.peek()?;
        match tok.kind {
            TokenKind::Plus => Some((BinaryOp::Add, 1, 2)),
            TokenKind::Minus => Some((BinaryOp::Sub, 1, 2)),
            TokenKind::Star => Some((BinaryOp::Mul, 3, 4)),
            TokenKind::Slash => Some((BinaryOp::Div, 3, 4)),
            TokenKind::Percent => Some((BinaryOp::Mod, 3, 4)),
            _ => None,
        }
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
