use std::collections::HashMap;

use arara_syntax::{
    BinaryOp, Block, Expr, ExprKind, Function, Item, Program, Span, Stmt, UnaryOp,
};

use crate::types::Type;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeError {
    pub message: String,
    pub label: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedProgram {
    pub functions: Vec<TypedFunction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedFunction {
    pub name: String,
    pub body: TypedBlock,
    pub return_type: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedBlock {
    pub stmts: Vec<TypedStmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypedStmt {
    Expr { expr: TypedExpr, span: Span },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedExpr {
    pub kind: TypedExprKind,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypedExprKind {
    Int(i64),
    Unary {
        op: UnaryOp,
        expr: Box<TypedExpr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<TypedExpr>,
        rhs: Box<TypedExpr>,
    },
    BuiltinPrint {
        arg: Box<TypedExpr>,
    },
}

pub fn check_program(program: &Program) -> Result<TypedProgram, Vec<TypeError>> {
    let mut checker = Checker::default();
    checker.check(program)
}

#[derive(Default)]
struct Checker {
    errors: Vec<TypeError>,
}

impl Checker {
    fn check(&mut self, program: &Program) -> Result<TypedProgram, Vec<TypeError>> {
        let mut seen_fns: HashMap<String, Span> = HashMap::new();
        let mut functions = Vec::new();
        let mut has_main = false;

        for item in &program.items {
            match item {
                Item::Function(func) => {
                    if let Some(prev) = seen_fns.insert(func.name.clone(), func.name_span) {
                        self.errors.push(TypeError {
                            message: format!("duplicate function `{}`", func.name),
                            label: format!("previously defined at bytes {}..{}", prev.start, prev.end),
                            span: func.name_span,
                        });
                        continue;
                    }
                    if func.name == "main" {
                        has_main = true;
                        if !func.params.is_empty() {
                            self.errors.push(TypeError {
                                message: "`main` cannot take parameters".to_string(),
                                label: "remove parameters from `main`".to_string(),
                                span: func.name_span,
                            });
                        }
                        if func.return_type.is_some() {
                            self.errors.push(TypeError {
                                message: "`main` cannot have a return type in milestone 1"
                                    .to_string(),
                                label: "remove `-> ...` from `main`".to_string(),
                                span: func.name_span,
                            });
                        }
                    } else {
                        self.errors.push(TypeError {
                            message: format!(
                                "custom function `{}` is not supported in milestone 1",
                                func.name
                            ),
                            label: "only `fn main()` is supported right now".to_string(),
                            span: func.name_span,
                        });
                    }
                    functions.push(self.check_function(func));
                }
            }
        }

        if !has_main {
            self.errors.push(TypeError {
                message: "missing `main` entry point".to_string(),
                label: "define `fn main() { ... }`".to_string(),
                span: Span::new(0, 0),
            });
        }

        if self.errors.is_empty() {
            Ok(TypedProgram { functions })
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    fn check_function(&mut self, func: &Function) -> TypedFunction {
        let body = self.check_block(&func.body);
        TypedFunction {
            name: func.name.clone(),
            body,
            return_type: Type::Unit,
            span: func.span,
        }
    }

    fn check_block(&mut self, block: &Block) -> TypedBlock {
        let stmts = block
            .stmts
            .iter()
            .map(|stmt| self.check_stmt(stmt))
            .collect();
        TypedBlock {
            stmts,
            span: block.span,
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> TypedStmt {
        match stmt {
            Stmt::Expr { expr, span } => TypedStmt::Expr {
                expr: self.check_expr(expr),
                span: *span,
            },
        }
    }

    fn check_expr(&mut self, expr: &Expr) -> TypedExpr {
        match &expr.kind {
            ExprKind::Int(v) => TypedExpr {
                kind: TypedExprKind::Int(*v),
                ty: Type::Int,
                span: expr.span,
            },
            ExprKind::Ident(name) => {
                self.errors.push(TypeError {
                    message: format!("undefined variable `{name}`"),
                    label: "not in scope".to_string(),
                    span: expr.span,
                });
                TypedExpr {
                    kind: TypedExprKind::Int(0),
                    ty: Type::Error,
                    span: expr.span,
                }
            }
            ExprKind::Grouping(inner) => self.check_expr(inner),
            ExprKind::Unary { op, expr: inner } => {
                let typed_inner = self.check_expr(inner);
                if typed_inner.ty != Type::Int && typed_inner.ty != Type::Error {
                    self.errors.push(TypeError {
                        message: format!("unary `-` expects `int`, found `{}`", typed_inner.ty),
                        label: "expected `int`".to_string(),
                        span: typed_inner.span,
                    });
                }
                TypedExpr {
                    kind: TypedExprKind::Unary {
                        op: *op,
                        expr: Box::new(typed_inner),
                    },
                    ty: Type::Int,
                    span: expr.span,
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let typed_lhs = self.check_expr(lhs);
                let typed_rhs = self.check_expr(rhs);
                for side in [&typed_lhs, &typed_rhs] {
                    if side.ty != Type::Int && side.ty != Type::Error {
                        self.errors.push(TypeError {
                            message: format!(
                                "binary arithmetic expects `int`, found `{}`",
                                side.ty
                            ),
                            label: "expected `int`".to_string(),
                            span: side.span,
                        });
                    }
                }
                TypedExpr {
                    kind: TypedExprKind::Binary {
                        op: *op,
                        lhs: Box::new(typed_lhs),
                        rhs: Box::new(typed_rhs),
                    },
                    ty: Type::Int,
                    span: expr.span,
                }
            }
            ExprKind::Call { callee, args } => {
                let ExprKind::Ident(name) = &callee.kind else {
                    self.errors.push(TypeError {
                        message: "callee must be a function name".to_string(),
                        label: "expected function identifier".to_string(),
                        span: callee.span,
                    });
                    return TypedExpr {
                        kind: TypedExprKind::Int(0),
                        ty: Type::Error,
                        span: expr.span,
                    };
                };

                if name != "print" {
                    self.errors.push(TypeError {
                        message: format!("unknown function `{name}`"),
                        label: "only `print` is built in right now".to_string(),
                        span: callee.span,
                    });
                    for arg in args {
                        self.check_expr(arg);
                    }
                    return TypedExpr {
                        kind: TypedExprKind::Int(0),
                        ty: Type::Error,
                        span: expr.span,
                    };
                }

                if args.len() != 1 {
                    self.errors.push(TypeError {
                        message: format!("`print` expects 1 argument, found {}", args.len()),
                        label: "expected 1 `int` argument".to_string(),
                        span: expr.span,
                    });
                    for arg in args {
                        self.check_expr(arg);
                    }
                    return TypedExpr {
                        kind: TypedExprKind::Int(0),
                        ty: Type::Unit,
                        span: expr.span,
                    };
                }

                let typed_arg = self.check_expr(&args[0]);
                if typed_arg.ty != Type::Int && typed_arg.ty != Type::Error {
                    self.errors.push(TypeError {
                        message: format!("`print` expects `int`, found `{}`", typed_arg.ty),
                        label: "expected `int`".to_string(),
                        span: typed_arg.span,
                    });
                }

                TypedExpr {
                    kind: TypedExprKind::BuiltinPrint {
                        arg: Box::new(typed_arg),
                    },
                    ty: Type::Unit,
                    span: expr.span,
                }
            }
        }
    }
}
