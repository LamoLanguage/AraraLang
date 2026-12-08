pub mod ast;
pub mod diagnostics;
pub mod lexer;
pub mod parser;
pub mod span;

pub use ast::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, Function, Item, Param, Program, Stmt, StrPart,
    StructDef, StructField, TypeRef, TypeRefKind, UnaryOp,
};
pub use diagnostics::render_diagnostic;
pub use lexer::{LexError, Token, TokenKind, lex};
pub use parser::{ParseError, parse};
pub use span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyntaxError {
    Lex(LexError),
    Parse(ParseError),
}

impl SyntaxError {
    pub fn span(&self) -> Span {
        match self {
            Self::Lex(e) => e.span,
            Self::Parse(e) => e.span,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Lex(e) => &e.message,
            Self::Parse(e) => &e.message,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Lex(e) => &e.message,
            Self::Parse(e) => &e.label,
        }
    }
}

pub fn parse_source(source: &str) -> Result<Program, Vec<SyntaxError>> {
    let tokens =
        lex(source).map_err(|errs| errs.into_iter().map(SyntaxError::Lex).collect::<Vec<_>>())?;
    parse(&tokens, source.len()).map_err(|err| vec![SyntaxError::Parse(err)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use insta::assert_debug_snapshot;

    #[test]
    fn lex_and_parse_calculator_fn() {
        let src = "fn main() {\n    print(2 + 3 * 4)\n}\n";
        let program = parse_source(src).expect("should parse");
        assert_debug_snapshot!(program, @r#"
        Program {
            items: [
                Function(
                    Function {
                        name: "main",
                        name_span: Span {
                            start: 3,
                            end: 7,
                        },
                        params: [],
                        return_type: None,
                        body: Block {
                            stmts: [
                                Expr {
                                    expr: Expr {
                                        kind: Call {
                                            callee: Expr {
                                                kind: Ident(
                                                    "print",
                                                ),
                                                span: Span {
                                                    start: 16,
                                                    end: 21,
                                                },
                                            },
                                            args: [
                                                Expr {
                                                    kind: Binary {
                                                        op: Add,
                                                        lhs: Expr {
                                                            kind: Int(
                                                                2,
                                                            ),
                                                            span: Span {
                                                                start: 22,
                                                                end: 23,
                                                            },
                                                        },
                                                        rhs: Expr {
                                                            kind: Binary {
                                                                op: Mul,
                                                                lhs: Expr {
                                                                    kind: Int(
                                                                        3,
                                                                    ),
                                                                    span: Span {
                                                                        start: 26,
                                                                        end: 27,
                                                                    },
                                                                },
                                                                rhs: Expr {
                                                                    kind: Int(
                                                                        4,
                                                                    ),
                                                                    span: Span {
                                                                        start: 30,
                                                                        end: 31,
                                                                    },
                                                                },
                                                            },
                                                            span: Span {
                                                                start: 26,
                                                                end: 31,
                                                            },
                                                        },
                                                    },
                                                    span: Span {
                                                        start: 22,
                                                        end: 31,
                                                    },
                                                },
                                            ],
                                        },
                                        span: Span {
                                            start: 16,
                                            end: 32,
                                        },
                                    },
                                    span: Span {
                                        start: 16,
                                        end: 32,
                                    },
                                },
                            ],
                            span: Span {
                                start: 10,
                                end: 34,
                            },
                        },
                        span: Span {
                            start: 0,
                            end: 34,
                        },
                    },
                ),
            ],
        }
        "#);
    }

    #[test]
    fn parse_top_level_calculator() {
        let src = "print((2 + 3) * -4)";
        let program = parse_source(src).expect("should parse bare statement");
        assert_eq!(program.items.len(), 1);
        let Item::Function(f) = &program.items[0] else {
            panic!("expected Function");
        };
        assert_eq!(f.name, "main");
        assert_eq!(f.body.stmts.len(), 1);
    }

    #[test]
    fn parses_variables_control_flow_and_functions() {
        let src = r#"
fn fib(n: int) -> int {
    if n <= 1 {
        return n
    }
    fib(n - 1) + fib(n - 2)
}

fn main() {
    let limit = 7
    var i = 0
    while i < limit {
        print(fib(i))
        i += 1
    }
}
"#;
        let program = parse_source(src).expect("should parse milestone 2 syntax");
        assert_eq!(program.items.len(), 2);
    }

    #[test]
    fn parses_if_else_on_next_line() {
        let src = r#"
fn abs(x: int) -> int {
    if x < 0 {
        -x
    }
    else {
        x
    }
}
"#;
        let program = parse_source(src).expect("should parse else on newline");
        assert_eq!(program.items.len(), 1);
    }

    #[test]
    fn parses_structs_lists_for_and_string_interp() {
        let src = r#"
struct User {
    name: str
    age: int
}

fn greet(u: User) -> str {
    "Hello, {u.name}!"
}

fn main() {
    let users = [User("Ana", 30), User("Leo", 15)]
    var adults = 0

    for u in users {
        if u.age >= 18 {
            print(greet(u))
            adults += 1
        }
    }
    print("Adults: {adults}")
}
"#;
        let program = parse_source(src).expect("should parse milestone 3 syntax");
        assert_eq!(program.items.len(), 3);
    }

    #[test]
    fn reports_same_line_statements_error() {
        let src = "fn main() {\n    print(1) print(2)\n}";
        let err = parse_source(src).unwrap_err();
        assert_eq!(err.len(), 1);
        assert!(err[0].message().contains("newline"));
    }
}
