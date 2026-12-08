use std::collections::HashMap;

use arara_syntax::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, Function, Item, Program, Span, Stmt, TypeRef,
    UnaryOp,
};

use crate::types::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalVarId(pub u32);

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
pub struct TypedParam {
    pub id: LocalVarId,
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedFunction {
    pub name: String,
    pub params: Vec<TypedParam>,
    pub return_type: Type,
    pub local_types: Vec<Type>,
    pub body: TypedBlock,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedBlock {
    pub stmts: Vec<TypedStmt>,
    pub tail: Option<Box<TypedExpr>>,
    pub ty: Type,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypedStmt {
    Let {
        var: LocalVarId,
        value: TypedExpr,
        span: Span,
    },
    Assign {
        var: LocalVarId,
        op: Option<BinaryOp>,
        value: TypedExpr,
        span: Span,
    },
    While {
        cond: TypedExpr,
        body: TypedBlock,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    Return {
        value: Option<TypedExpr>,
        span: Span,
    },
    Expr {
        expr: TypedExpr,
        span: Span,
    },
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
    Bool(bool),
    Var(LocalVarId),
    Unary {
        op: UnaryOp,
        expr: Box<TypedExpr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<TypedExpr>,
        rhs: Box<TypedExpr>,
    },
    Call {
        callee: String,
        args: Vec<TypedExpr>,
    },
    BuiltinPrint {
        arg: Box<TypedExpr>,
        arg_ty: Type,
    },
    If {
        cond: Box<TypedExpr>,
        then_block: TypedBlock,
        else_block: Option<TypedBlock>,
    },
}

#[derive(Debug, Clone)]
struct FnSig {
    params: Vec<Type>,
    ret: Type,
    span: Span,
}

#[derive(Debug, Clone, Copy)]
struct VarBinding {
    id: LocalVarId,
    ty: Type,
    mutable: bool,
}

pub fn check_program(program: &Program) -> Result<TypedProgram, Vec<TypeError>> {
    let mut checker = Checker::default();
    checker.check(program)
}

#[derive(Default)]
struct Checker {
    errors: Vec<TypeError>,
    functions: HashMap<String, FnSig>,
    scopes: Vec<HashMap<String, VarBinding>>,
    local_types: Vec<Type>,
    current_ret: Option<Type>,
    loop_depth: usize,
}

impl Checker {
    fn check(&mut self, program: &Program) -> Result<TypedProgram, Vec<TypeError>> {
        let mut parsed_fns = Vec::new();
        for item in &program.items {
            match item {
                Item::Function(func) => parsed_fns.push(func),
            }
        }

        // Pass 1: collect all function signatures.
        for func in &parsed_fns {
            if func.name == "print" {
                self.errors.push(TypeError {
                    message: "cannot redefine built-in function `print`".to_string(),
                    label: "`print` is reserved".to_string(),
                    span: func.name_span,
                });
                continue;
            }
            if let Some(prev) = self.functions.get(&func.name) {
                self.errors.push(TypeError {
                    message: format!("duplicate function `{}`", func.name),
                    label: format!(
                        "previously defined at bytes {}..{}",
                        prev.span.start, prev.span.end
                    ),
                    span: func.name_span,
                });
                continue;
            }

            let params = func
                .params
                .iter()
                .map(|p| self.resolve_type_ref(&p.ty))
                .collect::<Vec<_>>();
            let ret = func
                .return_type
                .as_ref()
                .map_or(Type::Unit, |tr| self.resolve_type_ref(tr));

            if func.name == "main" {
                if !params.is_empty() {
                    self.errors.push(TypeError {
                        message: "`main` cannot take parameters".to_string(),
                        label: "remove parameters from `main`".to_string(),
                        span: func.name_span,
                    });
                }
                if ret != Type::Unit && ret != Type::Error {
                    self.errors.push(TypeError {
                        message: "`main` must not return a value".to_string(),
                        label: "remove return type from `main`".to_string(),
                        span: func.name_span,
                    });
                }
            }

            self.functions.insert(
                func.name.clone(),
                FnSig {
                    params,
                    ret,
                    span: func.name_span,
                },
            );
        }

        if !self.functions.contains_key("main") {
            self.errors.push(TypeError {
                message: "missing `main` entry point".to_string(),
                label: "define `fn main() { ... }`".to_string(),
                span: Span::new(0, 0),
            });
        }

        // Pass 2: type-check every function body.
        let mut typed_functions = Vec::with_capacity(parsed_fns.len());
        for func in &parsed_fns {
            typed_functions.push(self.check_function(func));
        }

        if self.errors.is_empty() {
            Ok(TypedProgram {
                functions: typed_functions,
            })
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    fn resolve_type_ref(&mut self, tr: &TypeRef) -> Type {
        match tr.name.as_str() {
            "int" => Type::Int,
            "bool" => Type::Bool,
            other => {
                self.errors.push(TypeError {
                    message: format!("unknown type `{other}`"),
                    label: "expected `int` or `bool`".to_string(),
                    span: tr.span,
                });
                Type::Error
            }
        }
    }

    fn check_function(&mut self, func: &Function) -> TypedFunction {
        self.scopes.clear();
        self.local_types.clear();
        self.loop_depth = 0;

        let ret_ty = self
            .functions
            .get(&func.name)
            .map_or(Type::Unit, |sig| sig.ret);
        self.current_ret = Some(ret_ty);

        self.push_scope();
        let mut typed_params = Vec::with_capacity(func.params.len());
        for (idx, param) in func.params.iter().enumerate() {
            let p_ty = self
                .functions
                .get(&func.name)
                .and_then(|s| s.params.get(idx).copied())
                .unwrap_or(Type::Error);

            if self
                .scopes
                .last()
                .is_some_and(|s| s.contains_key(&param.name))
            {
                self.errors.push(TypeError {
                    message: format!("duplicate parameter `{}`", param.name),
                    label: "parameter already declared".to_string(),
                    span: param.name_span,
                });
            }

            let id = self.alloc_local(param.name.clone(), p_ty, false);
            typed_params.push(TypedParam {
                id,
                name: param.name.clone(),
                ty: p_ty,
            });
        }

        let expect_value = ret_ty != Type::Unit;
        let body = self.check_block(&func.body, expect_value);

        if expect_value && !body.ty.is_compatible_with(ret_ty) {
            self.errors.push(TypeError {
                message: format!(
                    "function `{}` expects return type `{}`, found `{}`",
                    func.name, ret_ty, body.ty
                ),
                label: format!("expected `{ret_ty}`"),
                span: body.tail.as_ref().map_or(func.body.span, |e| e.span),
            });
        }

        self.pop_scope();
        self.current_ret = None;

        TypedFunction {
            name: func.name.clone(),
            params: typed_params,
            return_type: ret_ty,
            local_types: std::mem::take(&mut self.local_types),
            body,
            span: func.span,
        }
    }

    fn check_block(&mut self, block: &Block, expect_value: bool) -> TypedBlock {
        self.push_scope();

        let len = block.stmts.len();
        let mut typed_stmts = Vec::new();
        let mut tail = None;
        let mut block_ty = Type::Unit;

        for (idx, stmt) in block.stmts.iter().enumerate() {
            let is_last = idx + 1 == len;
            if is_last
                && expect_value
                && let Stmt::Expr { expr, .. } = stmt
            {
                let typed_expr = self.check_expr(expr, true);
                block_ty = typed_expr.ty;
                tail = Some(Box::new(typed_expr));
                continue;
            }

            let typed_stmt = self.check_stmt(stmt);
            let diverges = matches!(
                typed_stmt,
                TypedStmt::Return { .. } | TypedStmt::Break { .. } | TypedStmt::Continue { .. }
            ) || matches!(
                &typed_stmt,
                TypedStmt::Expr { expr, .. } if expr.ty == Type::Never
            );
            if is_last && diverges {
                block_ty = Type::Never;
            }
            typed_stmts.push(typed_stmt);
        }

        self.pop_scope();
        TypedBlock {
            stmts: typed_stmts,
            tail,
            ty: block_ty,
            span: block.span,
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> TypedStmt {
        match stmt {
            Stmt::Let {
                name,
                mutable,
                ty,
                value,
                span,
                ..
            } => {
                let annotated = ty.as_ref().map(|tr| self.resolve_type_ref(tr));
                let typed_val = self.check_expr(value, true);

                let final_ty = match annotated {
                    Some(ann) => {
                        if !typed_val.ty.is_compatible_with(ann) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "mismatched types for `{name}`: expected `{ann}`, found `{}`",
                                    typed_val.ty
                                ),
                                label: format!("expected `{ann}`"),
                                span: typed_val.span,
                            });
                        }
                        ann
                    }
                    None => {
                        if typed_val.ty == Type::Unit {
                            self.errors.push(TypeError {
                                message: format!("cannot bind `{name}` to a `()` value"),
                                label: "expression produces no value".to_string(),
                                span: typed_val.span,
                            });
                            Type::Error
                        } else {
                            typed_val.ty
                        }
                    }
                };

                let var = self.alloc_local(name.clone(), final_ty, *mutable);
                TypedStmt::Let {
                    var,
                    value: typed_val,
                    span: *span,
                }
            }
            Stmt::Assign {
                target,
                target_span,
                op,
                value,
                span,
            } => {
                let binding = self.lookup_var(target);
                let typed_val = self.check_expr(value, true);

                let var = match binding {
                    Some(b) => {
                        if !b.mutable {
                            self.errors.push(TypeError {
                                message: format!("cannot assign to immutable variable `{target}`"),
                                label: "declared with `let`; use `var` to make it mutable"
                                    .to_string(),
                                span: *target_span,
                            });
                        }
                        if let Some(bin_op) = op {
                            if b.ty != Type::Int && b.ty != Type::Error {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "compound assignment `{}` requires `int`, found `{}`",
                                        bin_op_symbol(*bin_op),
                                        b.ty
                                    ),
                                    label: "expected `int`".to_string(),
                                    span: *target_span,
                                });
                            }
                            if typed_val.ty != Type::Int && typed_val.ty != Type::Error {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "compound assignment requires `int`, found `{}`",
                                        typed_val.ty
                                    ),
                                    label: "expected `int`".to_string(),
                                    span: typed_val.span,
                                });
                            }
                        } else if !typed_val.ty.is_compatible_with(b.ty) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot assign `{}` to `{target}` of type `{}`",
                                    typed_val.ty, b.ty
                                ),
                                label: format!("expected `{}`", b.ty),
                                span: typed_val.span,
                            });
                        }
                        b.id
                    }
                    None => {
                        self.errors.push(TypeError {
                            message: format!("undefined variable `{target}`"),
                            label: "not declared in this scope".to_string(),
                            span: *target_span,
                        });
                        LocalVarId(0)
                    }
                };

                TypedStmt::Assign {
                    var,
                    op: *op,
                    value: typed_val,
                    span: *span,
                }
            }
            Stmt::While { cond, body, span } => {
                let typed_cond = self.check_expr(cond, true);
                if !typed_cond.ty.is_compatible_with(Type::Bool) {
                    self.errors.push(TypeError {
                        message: format!(
                            "`while` condition must be `bool`, found `{}`",
                            typed_cond.ty
                        ),
                        label: "expected `bool`".to_string(),
                        span: typed_cond.span,
                    });
                }
                self.loop_depth += 1;
                let typed_body = self.check_block(body, false);
                self.loop_depth -= 1;
                TypedStmt::While {
                    cond: typed_cond,
                    body: typed_body,
                    span: *span,
                }
            }
            Stmt::Break { span } => {
                if self.loop_depth == 0 {
                    self.errors.push(TypeError {
                        message: "`break` outside of a `while` loop".to_string(),
                        label: "must be inside a loop".to_string(),
                        span: *span,
                    });
                }
                TypedStmt::Break { span: *span }
            }
            Stmt::Continue { span } => {
                if self.loop_depth == 0 {
                    self.errors.push(TypeError {
                        message: "`continue` outside of a `while` loop".to_string(),
                        label: "must be inside a loop".to_string(),
                        span: *span,
                    });
                }
                TypedStmt::Continue { span: *span }
            }
            Stmt::Return { value, span } => {
                let expected = self.current_ret.unwrap_or(Type::Unit);
                let typed_val = match value {
                    Some(v) => {
                        let tv = self.check_expr(v, true);
                        if expected == Type::Unit {
                            self.errors.push(TypeError {
                                message: "cannot return a value from a function returning `()`"
                                    .to_string(),
                                label: "remove return expression".to_string(),
                                span: tv.span,
                            });
                        } else if !tv.ty.is_compatible_with(expected) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "mismatched return type: expected `{expected}`, found `{}`",
                                    tv.ty
                                ),
                                label: format!("expected `{expected}`"),
                                span: tv.span,
                            });
                        }
                        Some(tv)
                    }
                    None => {
                        if expected != Type::Unit && expected != Type::Error {
                            self.errors.push(TypeError {
                                message: format!(
                                    "missing return value: expected `{expected}`"
                                ),
                                label: format!("expected `{expected}` after `return`"),
                                span: *span,
                            });
                        }
                        None
                    }
                };
                TypedStmt::Return {
                    value: typed_val,
                    span: *span,
                }
            }
            Stmt::Expr { expr, span } => TypedStmt::Expr {
                expr: self.check_expr(expr, false),
                span: *span,
            },
        }
    }

    fn check_expr(&mut self, expr: &Expr, expect_value: bool) -> TypedExpr {
        match &expr.kind {
            ExprKind::Int(v) => TypedExpr {
                kind: TypedExprKind::Int(*v),
                ty: Type::Int,
                span: expr.span,
            },
            ExprKind::Bool(b) => TypedExpr {
                kind: TypedExprKind::Bool(*b),
                ty: Type::Bool,
                span: expr.span,
            },
            ExprKind::Ident(name) => match self.lookup_var(name) {
                Some(binding) => TypedExpr {
                    kind: TypedExprKind::Var(binding.id),
                    ty: binding.ty,
                    span: expr.span,
                },
                None => {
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
            },
            ExprKind::Grouping(inner) => self.check_expr(inner, expect_value),
            ExprKind::Unary { op, expr: inner } => {
                let typed_inner = self.check_expr(inner, true);
                let res_ty = match op {
                    UnaryOp::Neg => {
                        if !typed_inner.ty.is_compatible_with(Type::Int) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "unary `-` expects `int`, found `{}`",
                                    typed_inner.ty
                                ),
                                label: "expected `int`".to_string(),
                                span: typed_inner.span,
                            });
                        }
                        Type::Int
                    }
                    UnaryOp::Not => {
                        if !typed_inner.ty.is_compatible_with(Type::Bool) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "unary `!` expects `bool`, found `{}`",
                                    typed_inner.ty
                                ),
                                label: "expected `bool`".to_string(),
                                span: typed_inner.span,
                            });
                        }
                        Type::Bool
                    }
                };
                TypedExpr {
                    kind: TypedExprKind::Unary {
                        op: *op,
                        expr: Box::new(typed_inner),
                    },
                    ty: res_ty,
                    span: expr.span,
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let typed_lhs = self.check_expr(lhs, true);
                let typed_rhs = self.check_expr(rhs, true);
                let ty = match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => {
                        for side in [&typed_lhs, &typed_rhs] {
                            if !side.ty.is_compatible_with(Type::Int) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "arithmetic operator `{}` expects `int`, found `{}`",
                                        bin_op_symbol(*op),
                                        side.ty
                                    ),
                                    label: "expected `int`".to_string(),
                                    span: side.span,
                                });
                            }
                        }
                        Type::Int
                    }
                    BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                        for side in [&typed_lhs, &typed_rhs] {
                            if !side.ty.is_compatible_with(Type::Int) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "comparison `{}` expects `int`, found `{}`",
                                        bin_op_symbol(*op),
                                        side.ty
                                    ),
                                    label: "expected `int`".to_string(),
                                    span: side.span,
                                });
                            }
                        }
                        Type::Bool
                    }
                    BinaryOp::Eq | BinaryOp::Neq => {
                        if typed_lhs.ty.unify(typed_rhs.ty).is_none() {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot compare `{}` and `{}`",
                                    typed_lhs.ty, typed_rhs.ty
                                ),
                                label: "both sides must have the same type".to_string(),
                                span: expr.span,
                            });
                        } else if typed_lhs.ty == Type::Unit {
                            self.errors.push(TypeError {
                                message: "cannot compare `()` values".to_string(),
                                label: "comparison not supported for `()`".to_string(),
                                span: expr.span,
                            });
                        }
                        Type::Bool
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        for side in [&typed_lhs, &typed_rhs] {
                            if !side.ty.is_compatible_with(Type::Bool) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "logical operator `{}` expects `bool`, found `{}`",
                                        bin_op_symbol(*op),
                                        side.ty
                                    ),
                                    label: "expected `bool`".to_string(),
                                    span: side.span,
                                });
                            }
                        }
                        Type::Bool
                    }
                };
                TypedExpr {
                    kind: TypedExprKind::Binary {
                        op: *op,
                        lhs: Box::new(typed_lhs),
                        rhs: Box::new(typed_rhs),
                    },
                    ty,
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

                if name == "print" {
                    if args.len() != 1 {
                        self.errors.push(TypeError {
                            message: format!("`print` expects 1 argument, found {}", args.len()),
                            label: "expected 1 argument".to_string(),
                            span: expr.span,
                        });
                        for a in args {
                            self.check_expr(a, true);
                        }
                        return TypedExpr {
                            kind: TypedExprKind::Int(0),
                            ty: Type::Unit,
                            span: expr.span,
                        };
                    }

                    let typed_arg = self.check_expr(&args[0], true);
                    let arg_ty = typed_arg.ty;
                    if !matches!(arg_ty, Type::Int | Type::Bool | Type::Error) {
                        self.errors.push(TypeError {
                            message: format!("`print` does not support type `{arg_ty}`"),
                            label: "expected `int` or `bool`".to_string(),
                            span: typed_arg.span,
                        });
                    }
                    return TypedExpr {
                        kind: TypedExprKind::BuiltinPrint {
                            arg: Box::new(typed_arg),
                            arg_ty,
                        },
                        ty: Type::Unit,
                        span: expr.span,
                    };
                }

                let sig = self.functions.get(name).cloned();
                let mut typed_args = Vec::with_capacity(args.len());
                for a in args {
                    typed_args.push(self.check_expr(a, true));
                }

                match sig {
                    Some(sig) => {
                        if typed_args.len() != sig.params.len() {
                            self.errors.push(TypeError {
                                message: format!(
                                    "function `{name}` expects {} argument(s), found {}",
                                    sig.params.len(),
                                    typed_args.len()
                                ),
                                label: "wrong number of arguments".to_string(),
                                span: expr.span,
                            });
                        } else {
                            for (arg, expected_ty) in typed_args.iter().zip(&sig.params) {
                                if !arg.ty.is_compatible_with(*expected_ty) {
                                    self.errors.push(TypeError {
                                        message: format!(
                                            "argument to `{name}` has wrong type: expected `{expected_ty}`, found `{}`",
                                            arg.ty
                                        ),
                                        label: format!("expected `{expected_ty}`"),
                                        span: arg.span,
                                    });
                                }
                            }
                        }
                        TypedExpr {
                            kind: TypedExprKind::Call {
                                callee: name.clone(),
                                args: typed_args,
                            },
                            ty: sig.ret,
                            span: expr.span,
                        }
                    }
                    None => {
                        self.errors.push(TypeError {
                            message: format!("unknown function `{name}`"),
                            label: "function is not defined".to_string(),
                            span: callee.span,
                        });
                        TypedExpr {
                            kind: TypedExprKind::Int(0),
                            ty: Type::Error,
                            span: expr.span,
                        }
                    }
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let typed_cond = self.check_expr(cond, true);
                if !typed_cond.ty.is_compatible_with(Type::Bool) {
                    self.errors.push(TypeError {
                        message: format!(
                            "`if` condition must be `bool`, found `{}`",
                            typed_cond.ty
                        ),
                        label: "expected `bool`".to_string(),
                        span: typed_cond.span,
                    });
                }

                let typed_then = self.check_block(then_block, expect_value);
                let typed_else = else_branch.as_deref().map(|eb| match eb {
                    ElseBranch::Block(blk) => self.check_block(blk, expect_value),
                    ElseBranch::If(elif_expr) => {
                        let elif_span = elif_expr.span;
                        let checked = self.check_expr(elif_expr, expect_value);
                        let ty = checked.ty;
                        if expect_value {
                            TypedBlock {
                                stmts: Vec::new(),
                                tail: Some(Box::new(checked)),
                                ty,
                                span: elif_span,
                            }
                        } else {
                            TypedBlock {
                                stmts: vec![TypedStmt::Expr {
                                    expr: checked,
                                    span: elif_span,
                                }],
                                tail: None,
                                ty,
                                span: elif_span,
                            }
                        }
                    }
                });

                let ty = if expect_value {
                    match &typed_else {
                        Some(else_blk) => match typed_then.ty.unify(else_blk.ty) {
                            Some(unified) => unified,
                            None => {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "`if` and `else` branches have incompatible types: `{}` vs `{}`",
                                        typed_then.ty, else_blk.ty
                                    ),
                                    label: "branches must return the same type".to_string(),
                                    span: expr.span,
                                });
                                Type::Error
                            }
                        },
                        None => {
                            self.errors.push(TypeError {
                                message: "`if` without `else` cannot be used as a value"
                                    .to_string(),
                                label: "add an `else` branch".to_string(),
                                span: expr.span,
                            });
                            Type::Error
                        }
                    }
                } else {
                    match &typed_else {
                        Some(else_blk)
                            if typed_then.ty == Type::Never && else_blk.ty == Type::Never =>
                        {
                            Type::Never
                        }
                        _ => Type::Unit,
                    }
                };

                TypedExpr {
                    kind: TypedExprKind::If {
                        cond: Box::new(typed_cond),
                        then_block: typed_then,
                        else_block: typed_else,
                    },
                    ty,
                    span: expr.span,
                }
            }
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn alloc_local(&mut self, name: String, ty: Type, mutable: bool) -> LocalVarId {
        let id = LocalVarId(self.local_types.len() as u32);
        self.local_types.push(ty);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, VarBinding { id, ty, mutable });
        }
        id
    }

    fn lookup_var(&self, name: &str) -> Option<VarBinding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }
}

fn bin_op_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::Eq => "==",
        BinaryOp::Neq => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
    }
}
