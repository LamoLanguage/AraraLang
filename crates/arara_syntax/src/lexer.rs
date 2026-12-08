use logos::{Lexer, Logos};

use crate::span::Span;

#[derive(Logos, Debug, Clone, PartialEq, Eq)]
#[logos(skip r"[ \t\f]+")]
#[logos(skip(r"(?://|#)[^\r\n]*", allow_greedy = true))]
pub enum TokenKind {
    #[token("fn")]
    Fn,

    #[token("struct")]
    Struct,

    #[token("let")]
    Let,

    #[token("var")]
    Var,

    #[token("if")]
    If,

    #[token("else")]
    Else,

    #[token("while")]
    While,

    #[token("for")]
    For,

    #[token("in")]
    In,

    #[token("break")]
    Break,

    #[token("continue")]
    Continue,

    #[token("return")]
    Return,

    #[token("true")]
    True,

    #[token("false")]
    False,

    #[regex(r"[0-9]+", |lex| lex.slice().parse::<i64>().ok())]
    Int(i64),

    #[token("\"", lex_string_literal)]
    String,

    #[regex(r"[A-Za-z_][A-Za-z0-9_]*")]
    Ident,

    #[token("->")]
    Arrow,

    #[token("==")]
    EqEq,

    #[token("!=")]
    BangEq,

    #[token("<=")]
    LtEq,

    #[token(">=")]
    GtEq,

    #[token("&&")]
    AndAnd,

    #[token("||")]
    OrOr,

    #[token("+=")]
    PlusEq,

    #[token("-=")]
    MinusEq,

    #[token("*=")]
    StarEq,

    #[token("/=")]
    SlashEq,

    #[token("%=")]
    PercentEq,

    #[token("=")]
    Eq,

    #[token("<")]
    Lt,

    #[token(">")]
    Gt,

    #[token("!")]
    Bang,

    #[token("+")]
    Plus,

    #[token("-")]
    Minus,

    #[token("*")]
    Star,

    #[token("/")]
    Slash,

    #[token("%")]
    Percent,

    #[token("(")]
    LParen,

    #[token(")")]
    RParen,

    #[token("{")]
    LBrace,

    #[token("}")]
    RBrace,

    #[token("[")]
    LBracket,

    #[token("]")]
    RBracket,

    #[token(".")]
    Dot,

    #[token(",")]
    Comma,

    #[token(":")]
    Colon,

    #[regex(r"\r?\n")]
    Newline,
}

fn lex_string_literal(lex: &mut Lexer<'_, TokenKind>) -> bool {
    let bytes = lex.remainder().as_bytes();
    let mut i = 0;
    let mut brace_depth = 0usize;
    let mut in_nested_string = false;

    while i < bytes.len() {
        let b = bytes[i];
        if brace_depth == 0 {
            if b == b'\\' {
                if i + 1 >= bytes.len() {
                    lex.bump(bytes.len());
                    return false;
                }
                i += 2;
                continue;
            }
            if b == b'"' {
                lex.bump(i + 1);
                return true;
            }
            if b == b'{' {
                brace_depth = 1;
            }
            i += 1;
        } else if in_nested_string {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_nested_string = false;
            }
            i += 1;
        } else {
            match b {
                b'"' => in_nested_string = true,
                b'{' => brace_depth += 1,
                b'}' => brace_depth -= 1,
                _ => {}
            }
            i += 1;
        }
    }

    lex.bump(bytes.len());
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token<'src> {
    pub kind: TokenKind,
    pub span: Span,
    pub slice: &'src str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

pub fn lex(source: &str) -> Result<Vec<Token<'_>>, Vec<LexError>> {
    let mut lexer = TokenKind::lexer(source);
    let mut tokens = Vec::new();
    let mut errors = Vec::new();

    while let Some(result) = lexer.next() {
        let span = Span::from(lexer.span());
        let slice = lexer.slice();
        match result {
            Ok(kind) => tokens.push(Token { kind, span, slice }),
            Err(()) => {
                let message = if slice.starts_with('"') {
                    "unterminated string literal".to_string()
                } else if slice.chars().all(|c| c.is_ascii_digit()) {
                    format!("integer literal `{slice}` is out of range for 64-bit signed int")
                } else {
                    format!("unexpected character `{slice}`")
                };
                errors.push(LexError { message, span });
            }
        }
    }

    if errors.is_empty() {
        Ok(tokens)
    } else {
        Err(errors)
    }
}
