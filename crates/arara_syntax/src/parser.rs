use crate::ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, Function, Item, Param, Program, Stmt, StrPart,
    StructDef, StructField, TypeRef, TypeRefKind, UnaryOp,
};
use crate::lexer::{Token, TokenKind, lex};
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

        if self.check(&TokenKind::Fn) || self.check(&TokenKind::Struct) {
            let mut items = Vec::new();
            while !self.is_eof() {
                if self.check(&TokenKind::Fn) {
                    items.push(Item::Function(self.parse_function()?));
                } else if self.check(&TokenKind::Struct) {
                    items.push(Item::Struct(self.parse_struct()?));
                } else {
                    let span = self.current_span();
                    return Err(ParseError {
                        message: "unexpected top-level statement outside of function".to_string(),
                        label: "expected `fn` or `struct` declaration here".to_string(),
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
                if self.check(&TokenKind::Fn) || self.check(&TokenKind::Struct) {
                    return Err(ParseError {
                        message: "cannot mix top-level statements and declarations".to_string(),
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

    fn parse_struct(&mut self) -> Result<StructDef, ParseError> {
        let kw = self.expect(&TokenKind::Struct, "expected `struct`")?;
        let (name, name_span) = self.expect_ident("expected struct name")?;
        self.skip_newlines();
        self.expect(&TokenKind::LBrace, "expected `{` after struct name")?;
        self.skip_newlines();

        let mut fields = Vec::new();
        while !self.check(&TokenKind::RBrace) {
            if self.is_eof() {
                return Err(ParseError {
                    message: "unclosed struct definition".to_string(),
                    label: "expected `}`".to_string(),
                    span: self.eof_span(),
                });
            }
            let (field_name, f_span) = self.expect_ident("expected field name")?;
            self.expect(&TokenKind::Colon, "expected `:` after field name")?;
            let ty = self.parse_type_ref()?;
            let span = f_span.merge(ty.span);
            fields.push(StructField {
                name: field_name,
                name_span: f_span,
                ty,
                span,
            });
            if self.check(&TokenKind::RBrace) {
                break;
            }
            if !self.eat_newlines() && !self.match_kind(&TokenKind::Comma) {
                return Err(ParseError {
                    message: "expected newline or `,` between struct fields".to_string(),
                    label: "expected newline or `}`".to_string(),
                    span: self.current_span(),
                });
            }
            self.skip_newlines();
        }

        let close = self.expect(&TokenKind::RBrace, "expected `}` after struct fields")?;
        Ok(StructDef {
            name,
            name_span,
            fields,
            span: kw.span.merge(close.span),
        })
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
        if self.check(&TokenKind::LBracket) {
            let open = self.expect(&TokenKind::LBracket, "expected `[`")?;
            let elem = self.parse_type_ref()?;
            let close = self.expect(&TokenKind::RBracket, "expected `]` after list element type")?;
            Ok(TypeRef {
                kind: TypeRefKind::List(Box::new(elem)),
                span: open.span.merge(close.span),
            })
        } else {
            let (name, span) = self.expect_ident("expected type name")?;
            Ok(TypeRef {
                kind: TypeRefKind::Named(name),
                span,
            })
        }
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
            TokenKind::For => self.parse_for(),
            TokenKind::Break => {
                self.advance();
                Ok(Stmt::Break { span: tok.span })
            }
            TokenKind::Continue => {
                self.advance();
                Ok(Stmt::Continue { span: tok.span })
            }
            TokenKind::Return => self.parse_return(),
            _ => {
                let lhs = self.parse_expr()?;
                if let Some(op) = self.peek_assign_op() {
                    self.advance();
                    self.skip_newlines();
                    let value = self.parse_expr()?;
                    let span = lhs.span.merge(value.span);
                    match lhs.kind {
                        ExprKind::Ident(target) => Ok(Stmt::Assign {
                            target,
                            target_span: lhs.span,
                            op,
                            value,
                            span,
                        }),
                        ExprKind::Field {
                            object,
                            field,
                            field_span,
                        } => {
                            let ExprKind::Ident(obj_name) = object.kind else {
                                return Err(ParseError {
                                    message: "field assignment target must be a variable"
                                        .to_string(),
                                    label: "assign to `<var>.field` directly".to_string(),
                                    span: object.span,
                                });
                            };
                            Ok(Stmt::FieldAssign {
                                object: obj_name,
                                object_span: object.span,
                                field,
                                field_span,
                                op,
                                value,
                                span,
                            })
                        }
                        ExprKind::Index { target, index } => {
                            let ExprKind::Ident(target_name) = target.kind else {
                                return Err(ParseError {
                                    message: "index assignment target must be a variable"
                                        .to_string(),
                                    label: "assign to `<var>[index]` directly".to_string(),
                                    span: target.span,
                                });
                            };
                            Ok(Stmt::IndexAssign {
                                target: target_name,
                                target_span: target.span,
                                index: *index,
                                op,
                                value,
                                span,
                            })
                        }
                        _ => Err(ParseError {
                            message: "invalid assignment target".to_string(),
                            label: "cannot assign to this expression".to_string(),
                            span: lhs.span,
                        }),
                    }
                } else {
                    let span = lhs.span;
                    Ok(Stmt::Expr { expr: lhs, span })
                }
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

    fn parse_while(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.expect(&TokenKind::While, "expected `while`")?;
        let cond = self.parse_expr()?;
        self.skip_newlines();
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(Stmt::While { cond, body, span })
    }

    fn parse_for(&mut self) -> Result<Stmt, ParseError> {
        let kw = self.expect(&TokenKind::For, "expected `for`")?;
        let (var, var_span) = self.expect_ident("expected loop variable name")?;
        self.expect(&TokenKind::In, "expected `in` after loop variable")?;
        let iter = self.parse_expr()?;
        self.skip_newlines();
        let body = self.parse_block()?;
        let span = kw.span.merge(body.span);
        Ok(Stmt::For {
            var,
            var_span,
            iter,
            body,
            span,
        })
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
                if 13 < min_bp {
                    break;
                }
                lhs = self.parse_call(lhs)?;
                continue;
            }

            if self.check(&TokenKind::LBracket) {
                if 13 < min_bp {
                    break;
                }
                lhs = self.parse_index(lhs)?;
                continue;
            }

            if self.check(&TokenKind::Dot) {
                if 13 < min_bp {
                    break;
                }
                lhs = self.parse_dot(lhs)?;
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
            TokenKind::String => {
                self.advance();
                self.parse_string_token(tok.slice, tok.span)
            }
            TokenKind::LBracket => self.parse_list_literal(),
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

    fn parse_list_literal(&mut self) -> Result<Expr, ParseError> {
        let open = self.expect(&TokenKind::LBracket, "expected `[`")?;
        self.skip_newlines();
        let mut items = Vec::new();
        if !self.check(&TokenKind::RBracket) {
            loop {
                self.skip_newlines();
                items.push(self.parse_expr()?);
                self.skip_newlines();
                if self.match_kind(&TokenKind::Comma) {
                    self.skip_newlines();
                    if self.check(&TokenKind::RBracket) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        let close = self.expect(&TokenKind::RBracket, "expected `]` after list items")?;
        Ok(Expr {
            kind: ExprKind::List(items),
            span: open.span.merge(close.span),
        })
    }

    fn parse_string_token(&self, slice: &str, span: Span) -> Result<Expr, ParseError> {
        let inner = &slice[1..slice.len() - 1];
        let base_offset = span.start + 1;
        let bytes = inner.as_bytes();
        let mut parts: Vec<StrPart> = Vec::new();
        let mut cur = String::new();
        let mut i = 0;

        while i < bytes.len() {
            let b = bytes[i];
            if b == b'\\' {
                if i + 1 >= bytes.len() {
                    return Err(ParseError {
                        message: "trailing backslash in string literal".to_string(),
                        label: "incomplete escape sequence".to_string(),
                        span,
                    });
                }
                let esc = bytes[i + 1];
                let ch = match esc {
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'\\' => '\\',
                    b'"' => '"',
                    b'{' => '{',
                    b'}' => '}',
                    other => {
                        return Err(ParseError {
                            message: format!("unknown escape sequence `\\{}`", other as char),
                            label: "invalid escape".to_string(),
                            span: Span::new(base_offset + i, base_offset + i + 2),
                        });
                    }
                };
                cur.push(ch);
                i += 2;
                continue;
            }

            if b == b'{' {
                if !cur.is_empty() {
                    parts.push(StrPart::Literal(std::mem::take(&mut cur)));
                }
                let expr_start = i + 1;
                let mut j = expr_start;
                let mut depth = 1usize;
                let mut in_str = false;
                while j < bytes.len() && depth > 0 {
                    let cb = bytes[j];
                    if in_str {
                        if cb == b'\\' {
                            j += 2;
                            continue;
                        }
                        if cb == b'"' {
                            in_str = false;
                        }
                        j += 1;
                    } else {
                        match cb {
                            b'"' => in_str = true,
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            _ => {}
                        }
                        if depth > 0 {
                            j += 1;
                        }
                    }
                }
                if depth != 0 {
                    return Err(ParseError {
                        message: "unclosed `{` in string interpolation".to_string(),
                        label: "missing `}`".to_string(),
                        span: Span::new(base_offset + i, span.end),
                    });
                }

                let expr_src = &inner[expr_start..j];
                let expr_abs_offset = base_offset + expr_start;
                if expr_src.trim().is_empty() {
                    return Err(ParseError {
                        message: "empty interpolation `{}` in string".to_string(),
                        label: "expected an expression inside `{}`".to_string(),
                        span: Span::new(base_offset + i, base_offset + j + 1),
                    });
                }
                let expr = parse_interpolated_expr(expr_src, expr_abs_offset)?;
                parts.push(StrPart::Expr(expr));
                i = j + 1;
                continue;
            }

            if b == b'}' {
                return Err(ParseError {
                    message: "unmatched `}` in string literal".to_string(),
                    label: "use `\\}` for a literal `}`".to_string(),
                    span: Span::new(base_offset + i, base_offset + i + 1),
                });
            }

            let ch = inner[i..].chars().next().expect("valid utf8 boundary");
            cur.push(ch);
            i += ch.len_utf8();
        }

        if parts.is_empty() {
            Ok(Expr {
                kind: ExprKind::Str(cur),
                span,
            })
        } else {
            if !cur.is_empty() {
                parts.push(StrPart::Literal(cur));
            }
            Ok(Expr {
                kind: ExprKind::StrInterp(parts),
                span,
            })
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
        let (args, close_span) = self.parse_arg_list()?;
        let span = callee.span.merge(close_span);
        Ok(Expr {
            kind: ExprKind::Call {
                callee: Box::new(callee),
                args,
            },
            span,
        })
    }

    fn parse_arg_list(&mut self) -> Result<(Vec<Expr>, Span), ParseError> {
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
        Ok((args, close.span))
    }

    fn parse_index(&mut self, target: Expr) -> Result<Expr, ParseError> {
        self.expect(&TokenKind::LBracket, "expected `[`")?;
        self.skip_newlines();
        let index = self.parse_expr()?;
        self.skip_newlines();
        let close = self.expect(&TokenKind::RBracket, "expected `]` after index")?;
        let span = target.span.merge(close.span);
        Ok(Expr {
            kind: ExprKind::Index {
                target: Box::new(target),
                index: Box::new(index),
            },
            span,
        })
    }

    fn parse_dot(&mut self, object: Expr) -> Result<Expr, ParseError> {
        self.expect(&TokenKind::Dot, "expected `.`")?;
        let (name, name_span) = self.expect_ident("expected field or method name after `.`")?;
        if self.check(&TokenKind::LParen) {
            let (args, close_span) = self.parse_arg_list()?;
            let span = object.span.merge(close_span);
            Ok(Expr {
                kind: ExprKind::MethodCall {
                    receiver: Box::new(object),
                    method: name,
                    method_span: name_span,
                    args,
                },
                span,
            })
        } else {
            let span = object.span.merge(name_span);
            Ok(Expr {
                kind: ExprKind::Field {
                    object: Box::new(object),
                    field: name,
                    field_span: name_span,
                },
                span,
            })
        }
    }

    fn peek_assign_op(&self) -> Option<Option<BinaryOp>> {
        let tok = self.peek()?;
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

fn parse_interpolated_expr(expr_src: &str, offset: usize) -> Result<Expr, ParseError> {
    let tokens = lex(expr_src).map_err(|errs| {
        let e = &errs[0];
        ParseError {
            message: e.message.clone(),
            label: e.message.clone(),
            span: e.span.offset(offset),
        }
    })?;
    let mut sub = Parser {
        tokens: &tokens,
        pos: 0,
        source_len: expr_src.len(),
    };
    sub.skip_newlines();
    let expr = sub.parse_expr().map_err(|e| ParseError {
        message: e.message,
        label: e.label,
        span: e.span.offset(offset),
    })?;
    sub.skip_newlines();
    if !sub.is_eof() {
        return Err(ParseError {
            message: "unexpected tokens inside string interpolation".to_string(),
            label: "expected `}` here".to_string(),
            span: sub.current_span().offset(offset),
        });
    }
    Ok(shift_expr_spans(expr, offset))
}

fn shift_expr_spans(mut expr: Expr, offset: usize) -> Expr {
    expr.span = expr.span.offset(offset);
    expr.kind = match expr.kind {
        ExprKind::Unary { op, expr: inner } => ExprKind::Unary {
            op,
            expr: Box::new(shift_expr_spans(*inner, offset)),
        },
        ExprKind::Binary { op, lhs, rhs } => ExprKind::Binary {
            op,
            lhs: Box::new(shift_expr_spans(*lhs, offset)),
            rhs: Box::new(shift_expr_spans(*rhs, offset)),
        },
        ExprKind::Call { callee, args } => ExprKind::Call {
            callee: Box::new(shift_expr_spans(*callee, offset)),
            args: args
                .into_iter()
                .map(|a| shift_expr_spans(a, offset))
                .collect(),
        },
        ExprKind::MethodCall {
            receiver,
            method,
            method_span,
            args,
        } => ExprKind::MethodCall {
            receiver: Box::new(shift_expr_spans(*receiver, offset)),
            method,
            method_span: method_span.offset(offset),
            args: args
                .into_iter()
                .map(|a| shift_expr_spans(a, offset))
                .collect(),
        },
        ExprKind::Field {
            object,
            field,
            field_span,
        } => ExprKind::Field {
            object: Box::new(shift_expr_spans(*object, offset)),
            field,
            field_span: field_span.offset(offset),
        },
        ExprKind::Index { target, index } => ExprKind::Index {
            target: Box::new(shift_expr_spans(*target, offset)),
            index: Box::new(shift_expr_spans(*index, offset)),
        },
        ExprKind::List(items) => ExprKind::List(
            items
                .into_iter()
                .map(|it| shift_expr_spans(it, offset))
                .collect(),
        ),
        ExprKind::StrInterp(parts) => ExprKind::StrInterp(
            parts
                .into_iter()
                .map(|p| match p {
                    StrPart::Literal(s) => StrPart::Literal(s),
                    StrPart::Expr(e) => StrPart::Expr(shift_expr_spans(e, offset)),
                })
                .collect(),
        ),
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => ExprKind::If {
            cond: Box::new(shift_expr_spans(*cond, offset)),
            then_block,
            else_branch,
        },
        ExprKind::Grouping(inner) => ExprKind::Grouping(Box::new(shift_expr_spans(*inner, offset))),
        other => other,
    };
    expr
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::Let { span, .. }
        | Stmt::Assign { span, .. }
        | Stmt::FieldAssign { span, .. }
        | Stmt::IndexAssign { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Return { span, .. }
        | Stmt::Expr { span, .. } => *span,
    }
}
