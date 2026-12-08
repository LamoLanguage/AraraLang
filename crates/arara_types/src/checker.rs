use std::collections::HashMap;

use arara_syntax::{
    BinaryOp, Block, ElseBranch, Expr, ExprKind, Function, Item, Program, Span, Stmt, StrPart,
    StructDef, TypeRef, TypeRefKind, UnaryOp,
};

use crate::types::{StructId, Type};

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
    pub structs: Vec<TypedStructDef>,
    pub functions: Vec<TypedFunction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedStructDef {
    pub id: StructId,
    pub name: String,
    pub fields: Vec<TypedStructField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedStructField {
    pub name: String,
    pub ty: Type,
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
    FieldAssign {
        var: LocalVarId,
        struct_id: StructId,
        field_idx: usize,
        field_ty: Type,
        op: Option<BinaryOp>,
        value: TypedExpr,
        span: Span,
    },
    IndexAssign {
        var: LocalVarId,
        elem_ty: Type,
        index: TypedExpr,
        op: Option<BinaryOp>,
        value: TypedExpr,
        span: Span,
    },
    While {
        cond: TypedExpr,
        body: TypedBlock,
        span: Span,
    },
    For {
        var: LocalVarId,
        elem_ty: Type,
        iter: TypedExpr,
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
pub enum TypedStrPart {
    Literal(String),
    Expr(TypedExpr),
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
    Str(String),
    StrInterp(Vec<TypedStrPart>),
    List {
        elem_ty: Type,
        items: Vec<TypedExpr>,
    },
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
    StructInit {
        struct_id: StructId,
        args: Vec<TypedExpr>,
    },
    FieldGet {
        object: Box<TypedExpr>,
        struct_id: StructId,
        field_idx: usize,
    },
    ListGet {
        target: Box<TypedExpr>,
        index: Box<TypedExpr>,
    },
    StrLen(Box<TypedExpr>),
    ListLen(Box<TypedExpr>),
    ListPush {
        var: LocalVarId,
        elem_ty: Type,
        value: Box<TypedExpr>,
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

#[derive(Debug, Clone)]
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
    struct_ids: HashMap<String, (StructId, Span)>,
    struct_names: Vec<String>,
    structs: Vec<TypedStructDef>,
    functions: HashMap<String, FnSig>,
    scopes: Vec<HashMap<String, VarBinding>>,
    local_types: Vec<Type>,
    current_ret: Option<Type>,
    loop_depth: usize,
}

impl Checker {
    fn fmt_ty(&self, ty: &Type) -> String {
        ty.display_with(&self.struct_names)
    }

    fn check(&mut self, program: &Program) -> Result<TypedProgram, Vec<TypeError>> {
        let mut parsed_structs: Vec<&StructDef> = Vec::new();
        let mut parsed_fns: Vec<&Function> = Vec::new();
        for item in &program.items {
            match item {
                Item::Struct(s) => parsed_structs.push(s),
                Item::Function(f) => parsed_fns.push(f),
            }
        }

        // Pass 1A: register struct names.
        for s in &parsed_structs {
            if matches!(s.name.as_str(), "int" | "bool" | "str" | "print") {
                self.errors.push(TypeError {
                    message: format!("cannot define struct with reserved name `{}`", s.name),
                    label: "reserved name".to_string(),
                    span: s.name_span,
                });
                continue;
            }
            if let Some((_, prev)) = self.struct_ids.get(&s.name) {
                self.errors.push(TypeError {
                    message: format!("duplicate struct `{}`", s.name),
                    label: format!(
                        "previously defined at bytes {}..{}",
                        prev.start, prev.end
                    ),
                    span: s.name_span,
                });
                continue;
            }
            let id = StructId(self.structs.len() as u32);
            self.struct_ids.insert(s.name.clone(), (id, s.name_span));
            self.struct_names.push(s.name.clone());
            self.structs.push(TypedStructDef {
                id,
                name: s.name.clone(),
                fields: Vec::new(),
            });
        }

        // Pass 1B: resolve struct fields.
        for s in &parsed_structs {
            let Some((id, _)) = self.struct_ids.get(&s.name).copied() else {
                continue;
            };
            let mut seen_fields: HashMap<String, Span> = HashMap::new();
            let mut typed_fields = Vec::with_capacity(s.fields.len());
            for field in &s.fields {
                if let Some(prev) = seen_fields.insert(field.name.clone(), field.name_span) {
                    self.errors.push(TypeError {
                        message: format!(
                            "duplicate field `{}` in struct `{}`",
                            field.name, s.name
                        ),
                        label: format!(
                            "previously declared at bytes {}..{}",
                            prev.start, prev.end
                        ),
                        span: field.name_span,
                    });
                    continue;
                }
                let ty = self.resolve_type_ref(&field.ty);
                typed_fields.push(TypedStructField {
                    name: field.name.clone(),
                    ty,
                });
            }
            self.structs[id.0 as usize].fields = typed_fields;
        }

        // Pass 1C: collect all function signatures.
        for func in &parsed_fns {
            if func.name == "print" {
                self.errors.push(TypeError {
                    message: "cannot redefine built-in function `print`".to_string(),
                    label: "`print` is reserved".to_string(),
                    span: func.name_span,
                });
                continue;
            }
            if self.struct_ids.contains_key(&func.name) {
                self.errors.push(TypeError {
                    message: format!("function `{}` conflicts with struct of the same name", func.name),
                    label: "name already used by a struct".to_string(),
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
                structs: std::mem::take(&mut self.structs),
                functions: typed_functions,
            })
        } else {
            Err(std::mem::take(&mut self.errors))
        }
    }

    fn resolve_type_ref(&mut self, tr: &TypeRef) -> Type {
        match &tr.kind {
            TypeRefKind::Named(name) => match name.as_str() {
                "int" => Type::Int,
                "bool" => Type::Bool,
                "str" => Type::Str,
                other => {
                    if let Some((id, _)) = self.struct_ids.get(other) {
                        Type::Struct(*id)
                    } else {
                        self.errors.push(TypeError {
                            message: format!("unknown type `{other}`"),
                            label: "expected `int`, `bool`, `str`, `[T]`, or a struct name"
                                .to_string(),
                            span: tr.span,
                        });
                        Type::Error
                    }
                }
            },
            TypeRefKind::List(inner) => Type::List(Box::new(self.resolve_type_ref(inner))),
        }
    }

    fn check_function(&mut self, func: &Function) -> TypedFunction {
        self.scopes.clear();
        self.local_types.clear();
        self.loop_depth = 0;

        let ret_ty = self
            .functions
            .get(&func.name)
            .map_or(Type::Unit, |sig| sig.ret.clone());
        self.current_ret = Some(ret_ty.clone());

        self.push_scope();
        let mut typed_params = Vec::with_capacity(func.params.len());
        for (idx, param) in func.params.iter().enumerate() {
            let p_ty = self
                .functions
                .get(&func.name)
                .and_then(|s| s.params.get(idx).cloned())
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

            let id = self.alloc_local(param.name.clone(), p_ty.clone(), false);
            typed_params.push(TypedParam {
                id,
                name: param.name.clone(),
                ty: p_ty,
            });
        }

        let expect_value = ret_ty != Type::Unit;
        let body = self.check_block(&func.body, expect_value);

        if expect_value && !body.ty.is_compatible_with(&ret_ty) {
            self.errors.push(TypeError {
                message: format!(
                    "function `{}` expects return type `{}`, found `{}`",
                    func.name,
                    self.fmt_ty(&ret_ty),
                    self.fmt_ty(&body.ty)
                ),
                label: format!("expected `{}`", self.fmt_ty(&ret_ty)),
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
                let typed_expr = self.check_expr(expr, true, None);
                block_ty = typed_expr.ty.clone();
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
                let typed_val = self.check_expr(value, true, annotated.as_ref());

                let final_ty = match annotated {
                    Some(ann) => {
                        if !typed_val.ty.is_compatible_with(&ann) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "mismatched types for `{name}`: expected `{}`, found `{}`",
                                    self.fmt_ty(&ann),
                                    self.fmt_ty(&typed_val.ty)
                                ),
                                label: format!("expected `{}`", self.fmt_ty(&ann)),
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
                            typed_val.ty.clone()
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
                let expected = binding.as_ref().map(|b| &b.ty);
                let typed_val = self.check_expr(value, true, expected);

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
                            self.check_compound_assign(
                                *bin_op,
                                &b.ty,
                                &typed_val.ty,
                                *target_span,
                                typed_val.span,
                            );
                        } else if !typed_val.ty.is_compatible_with(&b.ty) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot assign `{}` to `{target}` of type `{}`",
                                    self.fmt_ty(&typed_val.ty),
                                    self.fmt_ty(&b.ty)
                                ),
                                label: format!("expected `{}`", self.fmt_ty(&b.ty)),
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
            Stmt::FieldAssign {
                object,
                object_span,
                field,
                field_span,
                op,
                value,
                span,
            } => {
                let binding = self.lookup_var(object);
                let mut struct_id = StructId(0);
                let mut field_idx = 0usize;
                let mut field_ty = Type::Error;

                let var = match &binding {
                    Some(b) => {
                        if !b.mutable {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot mutate field `{field}` of immutable variable `{object}`"
                                ),
                                label: "declared with `let`; use `var` to make it mutable"
                                    .to_string(),
                                span: *object_span,
                            });
                        }
                        if let Type::Struct(sid) = b.ty {
                            struct_id = sid;
                            let def = &self.structs[sid.0 as usize];
                            if let Some((idx, f)) =
                                def.fields.iter().enumerate().find(|(_, f)| f.name == *field)
                            {
                                field_idx = idx;
                                field_ty = f.ty.clone();
                            } else {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "struct `{}` has no field `{field}`",
                                        def.name
                                    ),
                                    label: "unknown field".to_string(),
                                    span: *field_span,
                                });
                            }
                        } else if b.ty != Type::Error {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot access field `{field}` on `{}`",
                                    self.fmt_ty(&b.ty)
                                ),
                                label: "expected a struct".to_string(),
                                span: *object_span,
                            });
                        }
                        b.id
                    }
                    None => {
                        self.errors.push(TypeError {
                            message: format!("undefined variable `{object}`"),
                            label: "not declared in this scope".to_string(),
                            span: *object_span,
                        });
                        LocalVarId(0)
                    }
                };

                let typed_val = self.check_expr(value, true, Some(&field_ty));
                if let Some(bin_op) = op {
                    self.check_compound_assign(
                        *bin_op,
                        &field_ty,
                        &typed_val.ty,
                        *field_span,
                        typed_val.span,
                    );
                } else if !typed_val.ty.is_compatible_with(&field_ty) {
                    self.errors.push(TypeError {
                        message: format!(
                            "cannot assign `{}` to field `{field}` of type `{}`",
                            self.fmt_ty(&typed_val.ty),
                            self.fmt_ty(&field_ty)
                        ),
                        label: format!("expected `{}`", self.fmt_ty(&field_ty)),
                        span: typed_val.span,
                    });
                }

                TypedStmt::FieldAssign {
                    var,
                    struct_id,
                    field_idx,
                    field_ty,
                    op: *op,
                    value: typed_val,
                    span: *span,
                }
            }
            Stmt::IndexAssign {
                target,
                target_span,
                index,
                op,
                value,
                span,
            } => {
                let binding = self.lookup_var(target);
                let typed_index = self.check_expr(index, true, Some(&Type::Int));
                if !typed_index.ty.is_compatible_with(&Type::Int) {
                    self.errors.push(TypeError {
                        message: format!(
                            "list index must be `int`, found `{}`",
                            self.fmt_ty(&typed_index.ty)
                        ),
                        label: "expected `int`".to_string(),
                        span: typed_index.span,
                    });
                }

                let mut elem_ty = Type::Error;
                let var = match &binding {
                    Some(b) => {
                        if !b.mutable {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot mutate elements of immutable list `{target}`"
                                ),
                                label: "declared with `let`; use `var` to make it mutable"
                                    .to_string(),
                                span: *target_span,
                            });
                        }
                        if let Type::List(et) = &b.ty {
                            elem_ty = (**et).clone();
                        } else if b.ty != Type::Error {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot index into `{}`",
                                    self.fmt_ty(&b.ty)
                                ),
                                label: "expected a list `[T]`".to_string(),
                                span: *target_span,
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

                let typed_val = self.check_expr(value, true, Some(&elem_ty));
                if let Some(bin_op) = op {
                    self.check_compound_assign(
                        *bin_op,
                        &elem_ty,
                        &typed_val.ty,
                        *target_span,
                        typed_val.span,
                    );
                } else if !typed_val.ty.is_compatible_with(&elem_ty) {
                    self.errors.push(TypeError {
                        message: format!(
                            "cannot assign `{}` into list of `{}`",
                            self.fmt_ty(&typed_val.ty),
                            self.fmt_ty(&elem_ty)
                        ),
                        label: format!("expected `{}`", self.fmt_ty(&elem_ty)),
                        span: typed_val.span,
                    });
                }

                TypedStmt::IndexAssign {
                    var,
                    elem_ty,
                    index: typed_index,
                    op: *op,
                    value: typed_val,
                    span: *span,
                }
            }
            Stmt::While { cond, body, span } => {
                let typed_cond = self.check_expr(cond, true, Some(&Type::Bool));
                if !typed_cond.ty.is_compatible_with(&Type::Bool) {
                    self.errors.push(TypeError {
                        message: format!(
                            "`while` condition must be `bool`, found `{}`",
                            self.fmt_ty(&typed_cond.ty)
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
            Stmt::For {
                var,
                iter,
                body,
                span,
                ..
            } => {
                let typed_iter = self.check_expr(iter, true, None);
                let elem_ty = match &typed_iter.ty {
                    Type::List(et) => (**et).clone(),
                    Type::Error => Type::Error,
                    other => {
                        self.errors.push(TypeError {
                            message: format!(
                                "`for .. in` expects a list `[T]`, found `{}`",
                                self.fmt_ty(other)
                            ),
                            label: "expected a list".to_string(),
                            span: typed_iter.span,
                        });
                        Type::Error
                    }
                };

                self.push_scope();
                let loop_var = self.alloc_local(var.clone(), elem_ty.clone(), false);
                self.loop_depth += 1;
                let typed_body = self.check_block(body, false);
                self.loop_depth -= 1;
                self.pop_scope();

                TypedStmt::For {
                    var: loop_var,
                    elem_ty,
                    iter: typed_iter,
                    body: typed_body,
                    span: *span,
                }
            }
            Stmt::Break { span } => {
                if self.loop_depth == 0 {
                    self.errors.push(TypeError {
                        message: "`break` outside of a loop".to_string(),
                        label: "must be inside `while` or `for`".to_string(),
                        span: *span,
                    });
                }
                TypedStmt::Break { span: *span }
            }
            Stmt::Continue { span } => {
                if self.loop_depth == 0 {
                    self.errors.push(TypeError {
                        message: "`continue` outside of a loop".to_string(),
                        label: "must be inside `while` or `for`".to_string(),
                        span: *span,
                    });
                }
                TypedStmt::Continue { span: *span }
            }
            Stmt::Return { value, span } => {
                let expected = self.current_ret.clone().unwrap_or(Type::Unit);
                let typed_val = match value {
                    Some(v) => {
                        let tv = self.check_expr(v, true, Some(&expected));
                        if expected == Type::Unit {
                            self.errors.push(TypeError {
                                message: "cannot return a value from a function returning `()`"
                                    .to_string(),
                                label: "remove return expression".to_string(),
                                span: tv.span,
                            });
                        } else if !tv.ty.is_compatible_with(&expected) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "mismatched return type: expected `{}`, found `{}`",
                                    self.fmt_ty(&expected),
                                    self.fmt_ty(&tv.ty)
                                ),
                                label: format!("expected `{}`", self.fmt_ty(&expected)),
                                span: tv.span,
                            });
                        }
                        Some(tv)
                    }
                    None => {
                        if expected != Type::Unit && expected != Type::Error {
                            self.errors.push(TypeError {
                                message: format!(
                                    "missing return value: expected `{}`",
                                    self.fmt_ty(&expected)
                                ),
                                label: format!("expected `{}` after `return`", self.fmt_ty(&expected)),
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
                expr: self.check_expr(expr, false, None),
                span: *span,
            },
        }
    }

    fn check_compound_assign(
        &mut self,
        bin_op: BinaryOp,
        target_ty: &Type,
        rhs_ty: &Type,
        target_span: Span,
        rhs_span: Span,
    ) {
        if *target_ty != Type::Int && *target_ty != Type::Error {
            self.errors.push(TypeError {
                message: format!(
                    "compound assignment `{}` requires `int`, found `{}`",
                    bin_op_symbol(bin_op),
                    self.fmt_ty(target_ty)
                ),
                label: "expected `int`".to_string(),
                span: target_span,
            });
        }
        if *rhs_ty != Type::Int && *rhs_ty != Type::Error {
            self.errors.push(TypeError {
                message: format!(
                    "compound assignment requires `int`, found `{}`",
                    self.fmt_ty(rhs_ty)
                ),
                label: "expected `int`".to_string(),
                span: rhs_span,
            });
        }
    }

    fn check_expr(
        &mut self,
        expr: &Expr,
        expect_value: bool,
        expected: Option<&Type>,
    ) -> TypedExpr {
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
            ExprKind::Str(s) => TypedExpr {
                kind: TypedExprKind::Str(s.clone()),
                ty: Type::Str,
                span: expr.span,
            },
            ExprKind::StrInterp(parts) => {
                let mut typed_parts = Vec::with_capacity(parts.len());
                for part in parts {
                    match part {
                        StrPart::Literal(s) => typed_parts.push(TypedStrPart::Literal(s.clone())),
                        StrPart::Expr(e) => {
                            let te = self.check_expr(e, true, None);
                            if !matches!(
                                te.ty,
                                Type::Int | Type::Bool | Type::Str | Type::Error
                            ) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "cannot interpolate value of type `{}` into string",
                                        self.fmt_ty(&te.ty)
                                    ),
                                    label: "expected `int`, `bool`, or `str`".to_string(),
                                    span: te.span,
                                });
                            }
                            typed_parts.push(TypedStrPart::Expr(te));
                        }
                    }
                }
                TypedExpr {
                    kind: TypedExprKind::StrInterp(typed_parts),
                    ty: Type::Str,
                    span: expr.span,
                }
            }
            ExprKind::List(items) => {
                let expected_elem = match expected {
                    Some(Type::List(et)) => Some((**et).clone()),
                    _ => None,
                };
                if items.is_empty() {
                    let elem_ty = match expected_elem {
                        Some(et) => et,
                        None => {
                            self.errors.push(TypeError {
                                message: "cannot infer type of empty list `[]`".to_string(),
                                label: "add a type annotation like `let xs: [int] = []`"
                                    .to_string(),
                                span: expr.span,
                            });
                            Type::Error
                        }
                    };
                    return TypedExpr {
                        kind: TypedExprKind::List {
                            elem_ty: elem_ty.clone(),
                            items: Vec::new(),
                        },
                        ty: Type::List(Box::new(elem_ty)),
                        span: expr.span,
                    };
                }

                let first = self.check_expr(&items[0], true, expected_elem.as_ref());
                let mut elem_ty = first.ty.clone();
                let mut typed_items = Vec::with_capacity(items.len());
                typed_items.push(first);

                for item in &items[1..] {
                    let ti = self.check_expr(item, true, Some(&elem_ty));
                    if let Some(unified) = elem_ty.unify(&ti.ty) {
                        elem_ty = unified;
                    } else {
                        self.errors.push(TypeError {
                            message: format!(
                                "list element has type `{}`, expected `{}`",
                                self.fmt_ty(&ti.ty),
                                self.fmt_ty(&elem_ty)
                            ),
                            label: format!("expected `{}`", self.fmt_ty(&elem_ty)),
                            span: ti.span,
                        });
                    }
                    typed_items.push(ti);
                }

                TypedExpr {
                    kind: TypedExprKind::List {
                        elem_ty: elem_ty.clone(),
                        items: typed_items,
                    },
                    ty: Type::List(Box::new(elem_ty)),
                    span: expr.span,
                }
            }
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
            ExprKind::Grouping(inner) => self.check_expr(inner, expect_value, expected),
            ExprKind::Unary { op, expr: inner } => {
                let expected_inner = match op {
                    UnaryOp::Neg => Type::Int,
                    UnaryOp::Not => Type::Bool,
                };
                let typed_inner = self.check_expr(inner, true, Some(&expected_inner));
                if !typed_inner.ty.is_compatible_with(&expected_inner) {
                    let sym = match op {
                        UnaryOp::Neg => "-",
                        UnaryOp::Not => "!",
                    };
                    self.errors.push(TypeError {
                        message: format!(
                            "unary `{sym}` expects `{}`, found `{}`",
                            self.fmt_ty(&expected_inner),
                            self.fmt_ty(&typed_inner.ty)
                        ),
                        label: format!("expected `{}`", self.fmt_ty(&expected_inner)),
                        span: typed_inner.span,
                    });
                }
                TypedExpr {
                    kind: TypedExprKind::Unary {
                        op: *op,
                        expr: Box::new(typed_inner),
                    },
                    ty: expected_inner,
                    span: expr.span,
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let typed_lhs = self.check_expr(lhs, true, None);
                let typed_rhs = self.check_expr(rhs, true, None);
                let ty = match op {
                    BinaryOp::Add if typed_lhs.ty == Type::Str || typed_rhs.ty == Type::Str => {
                        for side in [&typed_lhs, &typed_rhs] {
                            if !side.ty.is_compatible_with(&Type::Str) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "string concatenation `+` expects `str`, found `{}`",
                                        self.fmt_ty(&side.ty)
                                    ),
                                    label: "expected `str`".to_string(),
                                    span: side.span,
                                });
                            }
                        }
                        Type::Str
                    }
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => {
                        for side in [&typed_lhs, &typed_rhs] {
                            if !side.ty.is_compatible_with(&Type::Int) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "arithmetic operator `{}` expects `int`, found `{}`",
                                        bin_op_symbol(*op),
                                        self.fmt_ty(&side.ty)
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
                            if !side.ty.is_compatible_with(&Type::Int) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "comparison `{}` expects `int`, found `{}`",
                                        bin_op_symbol(*op),
                                        self.fmt_ty(&side.ty)
                                    ),
                                    label: "expected `int`".to_string(),
                                    span: side.span,
                                });
                            }
                        }
                        Type::Bool
                    }
                    BinaryOp::Eq | BinaryOp::Neq => {
                        if typed_lhs.ty.unify(&typed_rhs.ty).is_none() {
                            self.errors.push(TypeError {
                                message: format!(
                                    "cannot compare `{}` and `{}`",
                                    self.fmt_ty(&typed_lhs.ty),
                                    self.fmt_ty(&typed_rhs.ty)
                                ),
                                label: "both sides must have the same type".to_string(),
                                span: expr.span,
                            });
                        } else if !matches!(
                            typed_lhs.ty,
                            Type::Int | Type::Bool | Type::Str | Type::Error
                        ) {
                            self.errors.push(TypeError {
                                message: format!(
                                    "comparison `{}` is not supported for `{}`",
                                    bin_op_symbol(*op),
                                    self.fmt_ty(&typed_lhs.ty)
                                ),
                                label: "expected `int`, `bool`, or `str`".to_string(),
                                span: expr.span,
                            });
                        }
                        Type::Bool
                    }
                    BinaryOp::And | BinaryOp::Or => {
                        for side in [&typed_lhs, &typed_rhs] {
                            if !side.ty.is_compatible_with(&Type::Bool) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "logical operator `{}` expects `bool`, found `{}`",
                                        bin_op_symbol(*op),
                                        self.fmt_ty(&side.ty)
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
            ExprKind::Field {
                object,
                field,
                field_span,
            } => {
                let typed_obj = self.check_expr(object, true, None);
                let obj_ty = typed_obj.ty.clone();
                match &obj_ty {
                    Type::Struct(sid) => {
                        let sid = *sid;
                        let def = &self.structs[sid.0 as usize];
                        if let Some((idx, f)) =
                            def.fields.iter().enumerate().find(|(_, f)| f.name == *field)
                        {
                            let ty = f.ty.clone();
                            TypedExpr {
                                kind: TypedExprKind::FieldGet {
                                    object: Box::new(typed_obj),
                                    struct_id: sid,
                                    field_idx: idx,
                                },
                                ty,
                                span: expr.span,
                            }
                        } else {
                            self.errors.push(TypeError {
                                message: format!("struct `{}` has no field `{field}`", def.name),
                                label: "unknown field".to_string(),
                                span: *field_span,
                            });
                            TypedExpr {
                                kind: TypedExprKind::Int(0),
                                ty: Type::Error,
                                span: expr.span,
                            }
                        }
                    }
                    Type::Error => TypedExpr {
                        kind: TypedExprKind::Int(0),
                        ty: Type::Error,
                        span: expr.span,
                    },
                    other => {
                        self.errors.push(TypeError {
                            message: format!(
                                "cannot access field `{field}` on `{}`",
                                self.fmt_ty(other)
                            ),
                            label: "expected a struct".to_string(),
                            span: *field_span,
                        });
                        TypedExpr {
                            kind: TypedExprKind::Int(0),
                            ty: Type::Error,
                            span: expr.span,
                        }
                    }
                }
            }
            ExprKind::Index { target, index } => {
                let typed_target = self.check_expr(target, true, None);
                let typed_index = self.check_expr(index, true, Some(&Type::Int));
                if !typed_index.ty.is_compatible_with(&Type::Int) {
                    self.errors.push(TypeError {
                        message: format!(
                            "list index must be `int`, found `{}`",
                            self.fmt_ty(&typed_index.ty)
                        ),
                        label: "expected `int`".to_string(),
                        span: typed_index.span,
                    });
                }
                let elem_ty = match &typed_target.ty {
                    Type::List(et) => (**et).clone(),
                    Type::Error => Type::Error,
                    other => {
                        self.errors.push(TypeError {
                            message: format!("cannot index into `{}`", self.fmt_ty(other)),
                            label: "expected a list `[T]`".to_string(),
                            span: typed_target.span,
                        });
                        Type::Error
                    }
                };
                TypedExpr {
                    kind: TypedExprKind::ListGet {
                        target: Box::new(typed_target),
                        index: Box::new(typed_index),
                    },
                    ty: elem_ty,
                    span: expr.span,
                }
            }
            ExprKind::MethodCall {
                receiver,
                method,
                method_span,
                args,
            } => self.check_method_call(receiver, method, *method_span, args, expr.span),
            ExprKind::Call { callee, args } => {
                let ExprKind::Ident(name) = &callee.kind else {
                    self.errors.push(TypeError {
                        message: "callee must be a function or struct name".to_string(),
                        label: "expected identifier".to_string(),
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
                            self.check_expr(a, true, None);
                        }
                        return TypedExpr {
                            kind: TypedExprKind::Int(0),
                            ty: Type::Unit,
                            span: expr.span,
                        };
                    }

                    let typed_arg = self.check_expr(&args[0], true, None);
                    let arg_ty = typed_arg.ty.clone();
                    if !matches!(
                        arg_ty,
                        Type::Int | Type::Bool | Type::Str | Type::Error
                    ) {
                        self.errors.push(TypeError {
                            message: format!(
                                "`print` does not support type `{}`",
                                self.fmt_ty(&arg_ty)
                            ),
                            label: "expected `int`, `bool`, or `str`".to_string(),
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

                if let Some((struct_id, _)) = self.struct_ids.get(name).copied() {
                    let fields = self.structs[struct_id.0 as usize].fields.clone();
                    let mut typed_args = Vec::with_capacity(args.len());
                    for (idx, a) in args.iter().enumerate() {
                        let exp = fields.get(idx).map(|f| &f.ty);
                        typed_args.push(self.check_expr(a, true, exp));
                    }
                    if typed_args.len() != fields.len() {
                        self.errors.push(TypeError {
                            message: format!(
                                "struct `{name}` expects {} field(s), found {}",
                                fields.len(),
                                typed_args.len()
                            ),
                            label: "wrong number of constructor arguments".to_string(),
                            span: expr.span,
                        });
                    } else {
                        for (arg, field) in typed_args.iter().zip(&fields) {
                            if !arg.ty.is_compatible_with(&field.ty) {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "field `{}` of `{name}` expects `{}`, found `{}`",
                                        field.name,
                                        self.fmt_ty(&field.ty),
                                        self.fmt_ty(&arg.ty)
                                    ),
                                    label: format!("expected `{}`", self.fmt_ty(&field.ty)),
                                    span: arg.span,
                                });
                            }
                        }
                    }
                    return TypedExpr {
                        kind: TypedExprKind::StructInit {
                            struct_id,
                            args: typed_args,
                        },
                        ty: Type::Struct(struct_id),
                        span: expr.span,
                    };
                }

                let sig = self.functions.get(name).cloned();
                let mut typed_args = Vec::with_capacity(args.len());
                for (idx, a) in args.iter().enumerate() {
                    let exp = sig.as_ref().and_then(|s| s.params.get(idx));
                    typed_args.push(self.check_expr(a, true, exp));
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
                                if !arg.ty.is_compatible_with(expected_ty) {
                                    self.errors.push(TypeError {
                                        message: format!(
                                            "argument to `{name}` has wrong type: expected `{}`, found `{}`",
                                            self.fmt_ty(expected_ty),
                                            self.fmt_ty(&arg.ty)
                                        ),
                                        label: format!("expected `{}`", self.fmt_ty(expected_ty)),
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
                            label: "function or struct is not defined".to_string(),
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
                let typed_cond = self.check_expr(cond, true, Some(&Type::Bool));
                if !typed_cond.ty.is_compatible_with(&Type::Bool) {
                    self.errors.push(TypeError {
                        message: format!(
                            "`if` condition must be `bool`, found `{}`",
                            self.fmt_ty(&typed_cond.ty)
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
                        let checked = self.check_expr(elif_expr, expect_value, expected);
                        let ty = checked.ty.clone();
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
                        Some(else_blk) => match typed_then.ty.unify(&else_blk.ty) {
                            Some(unified) => unified,
                            None => {
                                self.errors.push(TypeError {
                                    message: format!(
                                        "`if` and `else` branches have incompatible types: `{}` vs `{}`",
                                        self.fmt_ty(&typed_then.ty),
                                        self.fmt_ty(&else_blk.ty)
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

    fn check_method_call(
        &mut self,
        receiver: &Expr,
        method: &str,
        method_span: Span,
        args: &[Expr],
        full_span: Span,
    ) -> TypedExpr {
        if method == "push" {
            let ExprKind::Ident(var_name) = &receiver.kind else {
                self.errors.push(TypeError {
                    message: "`.push(...)` must be called directly on a `var` list variable"
                        .to_string(),
                    label: "expected mutable list variable".to_string(),
                    span: receiver.span,
                });
                for a in args {
                    self.check_expr(a, true, None);
                }
                return TypedExpr {
                    kind: TypedExprKind::Int(0),
                    ty: Type::Unit,
                    span: full_span,
                };
            };

            let binding = self.lookup_var(var_name);
            let mut elem_ty = Type::Error;
            let var_id = match &binding {
                Some(b) => {
                    if !b.mutable {
                        self.errors.push(TypeError {
                            message: format!("cannot call `.push` on immutable list `{var_name}`"),
                            label: "declared with `let`; use `var` to mutate".to_string(),
                            span: receiver.span,
                        });
                    }
                    if let Type::List(et) = &b.ty {
                        elem_ty = (**et).clone();
                    } else if b.ty != Type::Error {
                        self.errors.push(TypeError {
                            message: format!(
                                "type `{}` has no method `push`",
                                self.fmt_ty(&b.ty)
                            ),
                            label: "expected a list `[T]`".to_string(),
                            span: method_span,
                        });
                    }
                    b.id
                }
                None => {
                    self.errors.push(TypeError {
                        message: format!("undefined variable `{var_name}`"),
                        label: "not in scope".to_string(),
                        span: receiver.span,
                    });
                    LocalVarId(0)
                }
            };

            if args.len() != 1 {
                self.errors.push(TypeError {
                    message: format!("`push` expects 1 argument, found {}", args.len()),
                    label: "expected 1 element".to_string(),
                    span: full_span,
                });
                for a in args {
                    self.check_expr(a, true, None);
                }
                return TypedExpr {
                    kind: TypedExprKind::Int(0),
                    ty: Type::Unit,
                    span: full_span,
                };
            }

            let typed_val = self.check_expr(&args[0], true, Some(&elem_ty));
            if !typed_val.ty.is_compatible_with(&elem_ty) {
                self.errors.push(TypeError {
                    message: format!(
                        "cannot push `{}` into list of `{}`",
                        self.fmt_ty(&typed_val.ty),
                        self.fmt_ty(&elem_ty)
                    ),
                    label: format!("expected `{}`", self.fmt_ty(&elem_ty)),
                    span: typed_val.span,
                });
            }

            return TypedExpr {
                kind: TypedExprKind::ListPush {
                    var: var_id,
                    elem_ty,
                    value: Box::new(typed_val),
                },
                ty: Type::Unit,
                span: full_span,
            };
        }

        let typed_recv = self.check_expr(receiver, true, None);
        match (&typed_recv.ty, method) {
            (Type::Str, "len") => {
                if !args.is_empty() {
                    self.errors.push(TypeError {
                        message: format!("`str.len()` expects 0 arguments, found {}", args.len()),
                        label: "unexpected argument".to_string(),
                        span: full_span,
                    });
                }
                TypedExpr {
                    kind: TypedExprKind::StrLen(Box::new(typed_recv)),
                    ty: Type::Int,
                    span: full_span,
                }
            }
            (Type::List(_), "len") => {
                if !args.is_empty() {
                    self.errors.push(TypeError {
                        message: format!("`list.len()` expects 0 arguments, found {}", args.len()),
                        label: "unexpected argument".to_string(),
                        span: full_span,
                    });
                }
                TypedExpr {
                    kind: TypedExprKind::ListLen(Box::new(typed_recv)),
                    ty: Type::Int,
                    span: full_span,
                }
            }
            (Type::Str, "is_empty") => {
                if !args.is_empty() {
                    self.errors.push(TypeError {
                        message: format!(
                            "`str.is_empty()` expects 0 arguments, found {}",
                            args.len()
                        ),
                        label: "unexpected argument".to_string(),
                        span: full_span,
                    });
                }
                let len_expr = TypedExpr {
                    kind: TypedExprKind::StrLen(Box::new(typed_recv)),
                    ty: Type::Int,
                    span: full_span,
                };
                TypedExpr {
                    kind: TypedExprKind::Binary {
                        op: BinaryOp::Eq,
                        lhs: Box::new(len_expr),
                        rhs: Box::new(TypedExpr {
                            kind: TypedExprKind::Int(0),
                            ty: Type::Int,
                            span: full_span,
                        }),
                    },
                    ty: Type::Bool,
                    span: full_span,
                }
            }
            (Type::List(_), "is_empty") => {
                if !args.is_empty() {
                    self.errors.push(TypeError {
                        message: format!(
                            "`list.is_empty()` expects 0 arguments, found {}",
                            args.len()
                        ),
                        label: "unexpected argument".to_string(),
                        span: full_span,
                    });
                }
                let len_expr = TypedExpr {
                    kind: TypedExprKind::ListLen(Box::new(typed_recv)),
                    ty: Type::Int,
                    span: full_span,
                };
                TypedExpr {
                    kind: TypedExprKind::Binary {
                        op: BinaryOp::Eq,
                        lhs: Box::new(len_expr),
                        rhs: Box::new(TypedExpr {
                            kind: TypedExprKind::Int(0),
                            ty: Type::Int,
                            span: full_span,
                        }),
                    },
                    ty: Type::Bool,
                    span: full_span,
                }
            }
            (Type::Error, _) => TypedExpr {
                kind: TypedExprKind::Int(0),
                ty: Type::Error,
                span: full_span,
            },
            (other, _) => {
                for a in args {
                    self.check_expr(a, true, None);
                }
                self.errors.push(TypeError {
                    message: format!("type `{}` has no method `{method}`", self.fmt_ty(other)),
                    label: "unknown method".to_string(),
                    span: method_span,
                });
                TypedExpr {
                    kind: TypedExprKind::Int(0),
                    ty: Type::Error,
                    span: full_span,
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
        self.local_types.push(ty.clone());
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, VarBinding { id, ty, mutable });
        }
        id
    }

    fn lookup_var(&self, name: &str) -> Option<VarBinding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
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
