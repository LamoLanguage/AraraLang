use arara_syntax::{BinaryOp, UnaryOp};
use arara_types::{
    LocalVarId, Type, TypedBlock, TypedExpr, TypedExprKind, TypedFunction, TypedProgram, TypedStmt,
    TypedStrPart,
};

use crate::ir::{
    BasicBlock, BlockId, Inst, IrBinOp, IrCmpOp, IrFunction, IrModule, IrStructDef, IrType,
    Terminator, ValueId, VarId,
};

pub fn lower_program(program: &TypedProgram) -> IrModule {
    let structs = program
        .structs
        .iter()
        .map(|s| IrStructDef {
            name: s.name.clone(),
            rc_flags: s.fields.iter().map(|f| f.ty.is_rc()).collect(),
        })
        .collect();
    let functions = program
        .functions
        .iter()
        .map(|f| lower_function(program, f))
        .collect();
    IrModule { structs, functions }
}

fn lower_type(ty: &Type) -> IrType {
    match ty {
        Type::Int => IrType::I64,
        Type::Bool => IrType::Bool,
        Type::Str | Type::List(_) | Type::Struct(_) => IrType::Ptr,
        Type::Unit | Type::Never | Type::Error => IrType::Void,
    }
}

fn is_ptr(ty: IrType) -> bool {
    ty == IrType::Ptr
}

fn struct_rc_flags_ty(program: &TypedProgram, struct_id: arara_types::StructId) -> Vec<IrType> {
    program.structs[struct_id.0 as usize]
        .fields
        .iter()
        .map(|f| lower_type(&f.ty))
        .collect()
}

fn lower_function(program: &TypedProgram, func: &TypedFunction) -> IrFunction {
    let types: Vec<IrType> = func.local_types.iter().map(lower_type).collect();
    let params = func
        .params
        .iter()
        .map(|p| (VarId(p.id.0), lower_type(&p.ty)))
        .collect();
    let ret = lower_type(&func.return_type);

    let param_ids: Vec<u32> = func.params.iter().map(|p| p.id.0).collect();

    let mut lowerer = FunctionLowerer {
        program,
        next_val: 0,
        types,
        blocks: Vec::new(),
        cur_block: None,
        scopes: Vec::new(),
        loop_stack: Vec::new(),
    };

    let entry = lowerer.new_block();
    lowerer.cur_block = Some(entry);

    // Initialize every pointer-valued local to null so that scope teardown can
    // safely release uninitialized slots on early exits.
    for (idx, ty) in func.local_types.iter().enumerate() {
        if param_ids.contains(&(idx as u32)) {
            continue;
        }
        if lower_type(ty) == IrType::Ptr {
            let dst = lowerer.fresh_val();
            lowerer.emit(Inst::NullPtr { dst });
            lowerer.emit(Inst::StoreVar {
                var: VarId(idx as u32),
                val: dst,
            });
        }
    }

    let body_val = {
        lowerer.scopes.push(Vec::new());
        for p in &func.params {
            lowerer.declare(VarId(p.id.0));
        }
        lowerer.lower_block(&func.body, ret != IrType::Void)
    };

    if lowerer.cur_block.is_some() {
        // Release owned parameters before returning.
        lowerer.release_scope_frame();
        let term = if ret == IrType::Void {
            Terminator::Return(None)
        } else {
            Terminator::Return(body_val)
        };
        lowerer.terminate(term);
    }

    IrFunction {
        name: func.name.clone(),
        params,
        ret,
        vars: lowerer.types,
        blocks: lowerer.blocks,
    }
}

struct LoopTargets {
    continue_bb: BlockId,
    break_bb: BlockId,
    depth: usize,
}

struct FunctionLowerer<'a> {
    program: &'a TypedProgram,
    next_val: u32,
    types: Vec<IrType>,
    blocks: Vec<BasicBlock>,
    cur_block: Option<BlockId>,
    scopes: Vec<Vec<VarId>>,
    loop_stack: Vec<LoopTargets>,
}

impl FunctionLowerer<'_> {
    fn fresh_val(&mut self) -> ValueId {
        let id = ValueId(self.next_val);
        self.next_val += 1;
        id
    }

    fn fresh_var(&mut self, ty: IrType) -> VarId {
        let id = VarId(self.types.len() as u32);
        self.types.push(ty);
        id
    }

    fn var_ty(&self, var: VarId) -> IrType {
        self.types[var.0 as usize]
    }

    fn new_block(&mut self) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlock {
            id,
            insts: Vec::new(),
            term: Terminator::Unreachable,
        });
        id
    }

    fn emit(&mut self, inst: Inst) {
        if let Some(bb) = self.cur_block {
            self.blocks[bb.0 as usize].insts.push(inst);
        }
    }

    fn terminate(&mut self, term: Terminator) {
        if let Some(bb) = self.cur_block.take() {
            self.blocks[bb.0 as usize].term = term;
        }
    }

    fn declare(&mut self, var: VarId) {
        if let Some(frame) = self.scopes.last_mut() {
            frame.push(var);
        }
    }

    fn release_var(&mut self, var: VarId) {
        if self.var_ty(var) != IrType::Ptr {
            return;
        }
        let v = self.fresh_val();
        self.emit(Inst::LoadVar { dst: v, var });
        self.emit(Inst::Release { val: v });
        let null = self.fresh_val();
        self.emit(Inst::NullPtr { dst: null });
        self.emit(Inst::StoreVar { var, val: null });
    }

    /// Emits releases for every tracked variable in scopes deeper than `depth`,
    /// without modifying the compile-time scope stack. Used at `break`,
    /// `continue` and `return` where the enclosing blocks are abandoned but the
    /// compiler keeps walking sibling statements.
    fn emit_releases_above(&mut self, depth: usize) {
        let mut vars = Vec::new();
        for idx in (depth..self.scopes.len()).rev() {
            for var in self.scopes[idx].iter().rev() {
                vars.push(*var);
            }
        }
        for var in vars {
            self.release_var(var);
        }
    }

    /// Releases and drops the innermost scope frame.
    fn release_scope_frame(&mut self) {
        let depth = self.scopes.len().saturating_sub(1);
        self.release_to(depth);
    }

    /// Emits releases for scopes deeper than `depth` (only when the current
    /// block is still reachable) and truncates the scope stack back to `depth`.
    fn release_to(&mut self, depth: usize) {
        if self.cur_block.is_some() {
            self.emit_releases_above(depth);
        }
        self.scopes.truncate(depth);
    }

    fn lower_block(&mut self, block: &TypedBlock, expect_value: bool) -> Option<ValueId> {
        let base = self.scopes.len();
        self.scopes.push(Vec::new());
        for stmt in &block.stmts {
            if self.cur_block.is_none() {
                break;
            }
            self.lower_stmt(stmt);
        }

        let mut result = None;
        if self.cur_block.is_some()
            && let Some(tail) = &block.tail
        {
            let val = self.lower_expr(tail);
            if expect_value {
                result = val;
            } else if let Some(v) = val
                && lower_type(&tail.ty) == IrType::Ptr
            {
                self.emit(Inst::Release { val: v });
            }
        }

        self.release_to(base);
        result
    }

    fn lower_stmt(&mut self, stmt: &TypedStmt) {
        if self.cur_block.is_none() {
            return;
        }
        match stmt {
            TypedStmt::Let { var, value, .. } => {
                if let Some(val) = self.lower_expr(value) {
                    self.emit(Inst::StoreVar {
                        var: map_var(*var),
                        val,
                    });
                    self.declare(map_var(*var));
                }
            }
            TypedStmt::Assign { var, op, value, .. } => {
                let target = map_var(*var);
                match op {
                    Some(bin_op) => {
                        let Some(rhs) = self.lower_expr(value) else {
                            return;
                        };
                        let lhs = self.fresh_val();
                        self.emit(Inst::LoadVar { dst: lhs, var: target });
                        let dst = self.fresh_val();
                        self.emit(Inst::BinOp {
                            dst,
                            op: map_bin_op(*bin_op),
                            lhs,
                            rhs,
                        });
                        self.emit(Inst::StoreVar {
                            var: target,
                            val: dst,
                        });
                    }
                    None => {
                        let Some(rhs) = self.lower_expr(value) else {
                            return;
                        };
                        if self.var_ty(target) == IrType::Ptr {
                            let old = self.fresh_val();
                            self.emit(Inst::LoadVar {
                                dst: old,
                                var: target,
                            });
                            self.emit(Inst::Release { val: old });
                        }
                        self.emit(Inst::StoreVar {
                            var: target,
                            val: rhs,
                        });
                    }
                }
            }
            TypedStmt::FieldAssign {
                var,
                field_idx,
                field_ty,
                op,
                value,
                ..
            } => {
                let Some(rhs) = self.lower_expr(value) else {
                    return;
                };
                let target = map_var(*var);
                let ptr = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst: ptr,
                    var: target,
                });
                let owned = self.fresh_val();
                self.emit(Inst::StructCow {
                    dst: owned,
                    ptr,
                });
                self.emit(Inst::StoreVar {
                    var: target,
                    val: owned,
                });

                let field_ir = lower_type(field_ty);
                let final_val = match op {
                    Some(bin_op) => {
                        let lhs = self.fresh_val();
                        self.emit(Inst::StructGet {
                            dst: lhs,
                            ptr: owned,
                            field_idx: *field_idx,
                            field_ty: field_ir,
                        });
                        let dst = self.fresh_val();
                        self.emit(Inst::BinOp {
                            dst,
                            op: map_bin_op(*bin_op),
                            lhs,
                            rhs,
                        });
                        dst
                    }
                    None => rhs,
                };
                self.emit(Inst::StructSet {
                    ptr: owned,
                    field_idx: *field_idx,
                    val: final_val,
                    field_ty: field_ir,
                });
            }
            TypedStmt::IndexAssign {
                var,
                elem_ty,
                index,
                op,
                value,
                ..
            } => {
                let Some(idx_val) = self.lower_expr(index) else {
                    return;
                };
                let Some(rhs) = self.lower_expr(value) else {
                    return;
                };
                let target = map_var(*var);
                let ptr = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst: ptr,
                    var: target,
                });
                let owned = self.fresh_val();
                self.emit(Inst::ListCow {
                    dst: owned,
                    list: ptr,
                });
                self.emit(Inst::StoreVar {
                    var: target,
                    val: owned,
                });

                let elem_ir = lower_type(elem_ty);
                let final_val = match op {
                    Some(bin_op) => {
                        let lhs = self.fresh_val();
                        self.emit(Inst::ListGet {
                            dst: lhs,
                            list: owned,
                            index: idx_val,
                            elem_ty: elem_ir,
                        });
                        let dst = self.fresh_val();
                        self.emit(Inst::BinOp {
                            dst,
                            op: map_bin_op(*bin_op),
                            lhs,
                            rhs,
                        });
                        dst
                    }
                    None => rhs,
                };
                self.emit(Inst::ListSet {
                    list: owned,
                    index: idx_val,
                    val: final_val,
                    elem_ty: elem_ir,
                });
            }
            TypedStmt::While { cond, body, .. } => {
                let header_bb = self.new_block();
                let body_bb = self.new_block();
                let exit_bb = self.new_block();

                self.terminate(Terminator::Jump(header_bb));

                self.cur_block = Some(header_bb);
                if let Some(cond_val) = self.lower_expr(cond) {
                    self.terminate(Terminator::Branch {
                        cond: cond_val,
                        then_bb: body_bb,
                        else_bb: exit_bb,
                    });
                } else {
                    self.terminate(Terminator::Jump(exit_bb));
                }

                let depth = self.scopes.len();
                self.loop_stack.push(LoopTargets {
                    continue_bb: header_bb,
                    break_bb: exit_bb,
                    depth,
                });
                self.cur_block = Some(body_bb);
                let _ = self.lower_block(body, false);
                if self.cur_block.is_some() {
                    self.terminate(Terminator::Jump(header_bb));
                }
                self.loop_stack.pop();

                self.cur_block = Some(exit_bb);
            }
            TypedStmt::For {
                var,
                elem_ty,
                iter,
                body,
                ..
            } => {
                self.scopes.push(Vec::new());
                let Some(iter_val) = self.lower_expr(iter) else {
                    self.scopes.pop();
                    return;
                };
                let iter_var = self.fresh_var(IrType::Ptr);
                self.emit(Inst::StoreVar {
                    var: iter_var,
                    val: iter_val,
                });
                self.declare(iter_var);

                let idx_var = self.fresh_var(IrType::I64);
                let zero = self.fresh_val();
                self.emit(Inst::ConstInt { dst: zero, value: 0 });
                self.emit(Inst::StoreVar {
                    var: idx_var,
                    val: zero,
                });

                let header_bb = self.new_block();
                let body_bb = self.new_block();
                let step_bb = self.new_block();
                let exit_bb = self.new_block();

                self.terminate(Terminator::Jump(header_bb));

                self.cur_block = Some(header_bb);
                let list = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst: list,
                    var: iter_var,
                });
                let len = self.fresh_val();
                self.emit(Inst::ListLen {
                    dst: len,
                    list,
                });
                let idx = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst: idx,
                    var: idx_var,
                });
                let cond = self.fresh_val();
                self.emit(Inst::Cmp {
                    dst: cond,
                    op: IrCmpOp::Lt,
                    lhs: idx,
                    rhs: len,
                });
                self.terminate(Terminator::Branch {
                    cond,
                    then_bb: body_bb,
                    else_bb: exit_bb,
                });

                let depth = self.scopes.len();
                self.loop_stack.push(LoopTargets {
                    continue_bb: step_bb,
                    break_bb: exit_bb,
                    depth,
                });

                self.cur_block = Some(body_bb);
                self.scopes.push(Vec::new());
                let elem_ir = lower_type(elem_ty);
                if let Some(list_val) = self.load_if_reachable(iter_var) {
                    let cur_idx = self.fresh_val();
                    self.emit(Inst::LoadVar {
                        dst: cur_idx,
                        var: idx_var,
                    });
                    let elem = self.fresh_val();
                    self.emit(Inst::ListGet {
                        dst: elem,
                        list: list_val,
                        index: cur_idx,
                        elem_ty: elem_ir,
                    });
                    if is_ptr(elem_ir) {
                        self.emit(Inst::Retain { val: elem });
                    }
                    let loop_var = map_var(*var);
                    self.emit(Inst::StoreVar {
                        var: loop_var,
                        val: elem,
                    });
                    self.declare(loop_var);
                }
                let _ = self.lower_block(body, false);
                if self.cur_block.is_some() {
                    self.release_scope_frame();
                    self.terminate(Terminator::Jump(step_bb));
                }
                self.loop_stack.pop();

                self.cur_block = Some(step_bb);
                let one = self.fresh_val();
                self.emit(Inst::ConstInt { dst: one, value: 1 });
                let prev = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst: prev,
                    var: idx_var,
                });
                let next = self.fresh_val();
                self.emit(Inst::BinOp {
                    dst: next,
                    op: IrBinOp::Add,
                    lhs: prev,
                    rhs: one,
                });
                self.emit(Inst::StoreVar {
                    var: idx_var,
                    val: next,
                });
                self.terminate(Terminator::Jump(header_bb));

                // The iterator lives in this loop's own frame, released at exit.
                self.cur_block = Some(exit_bb);
                self.release_scope_frame();
            }
            TypedStmt::Break { .. } => {
                if let Some(target) = self.loop_stack.last() {
                    let break_bb = target.break_bb;
                    let depth = target.depth;
                    self.emit_releases_above(depth);
                    self.terminate(Terminator::Jump(break_bb));
                }
            }
            TypedStmt::Continue { .. } => {
                if let Some(target) = self.loop_stack.last() {
                    let cont_bb = target.continue_bb;
                    let depth = target.depth;
                    self.emit_releases_above(depth);
                    self.terminate(Terminator::Jump(cont_bb));
                }
            }
            TypedStmt::Return { value, .. } => {
                let ret_val = value.as_ref().and_then(|v| self.lower_expr(v));
                if self.cur_block.is_some() {
                    self.emit_releases_above(0);
                    self.terminate(Terminator::Return(ret_val));
                }
            }
            TypedStmt::Expr { expr, .. } => {
                if let Some(v) = self.lower_expr(expr)
                    && lower_type(&expr.ty) == IrType::Ptr
                {
                    self.emit(Inst::Release { val: v });
                }
            }
        }
    }

    fn load_if_reachable(&mut self, var: VarId) -> Option<ValueId> {
        self.cur_block?;
        let dst = self.fresh_val();
        self.emit(Inst::LoadVar { dst, var });
        Some(dst)
    }

    fn lower_expr(&mut self, expr: &TypedExpr) -> Option<ValueId> {
        self.cur_block?;
        match &expr.kind {
            TypedExprKind::Int(value) => {
                let dst = self.fresh_val();
                self.emit(Inst::ConstInt { dst, value: *value });
                Some(dst)
            }
            TypedExprKind::Bool(value) => {
                let dst = self.fresh_val();
                self.emit(Inst::ConstBool { dst, value: *value });
                Some(dst)
            }
            TypedExprKind::Str(value) => {
                let dst = self.fresh_val();
                self.emit(Inst::ConstStr {
                    dst,
                    value: value.clone(),
                });
                Some(dst)
            }
            TypedExprKind::StrInterp(parts) => self.lower_str_interp(parts),
            TypedExprKind::List { elem_ty, items } => {
                let elem_ir = lower_type(elem_ty);
                let dst = self.fresh_val();
                self.emit(Inst::ListNew {
                    dst,
                    cap: items.len(),
                    elem_is_rc: is_ptr(elem_ir),
                });
                for item in items {
                    let val = self.lower_expr(item)?;
                    self.emit(Inst::ListPush {
                        list: dst,
                        val,
                        elem_ty: elem_ir,
                    });
                }
                Some(dst)
            }
            TypedExprKind::Var(var) => {
                let dst = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst,
                    var: map_var(*var),
                });
                if lower_type(&expr.ty) == IrType::Ptr {
                    self.emit(Inst::Retain { val: dst });
                }
                Some(dst)
            }
            TypedExprKind::Unary { op, expr } => {
                let src = self.lower_expr(expr)?;
                let dst = self.fresh_val();
                match op {
                    UnaryOp::Neg => self.emit(Inst::Neg { dst, src }),
                    UnaryOp::Not => self.emit(Inst::Not { dst, src }),
                }
                Some(dst)
            }
            TypedExprKind::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                lhs,
                rhs,
            } => self.lower_short_circuit(*op, lhs, rhs),
            TypedExprKind::Binary { op, lhs, rhs } => {
                let lhs_val = self.lower_expr(lhs)?;
                let rhs_val = self.lower_expr(rhs)?;
                let dst = self.fresh_val();
                match op {
                    BinaryOp::Add if expr.ty == Type::Str => {
                        self.emit(Inst::StrConcat {
                            dst,
                            lhs: lhs_val,
                            rhs: rhs_val,
                        });
                        self.emit(Inst::Release { val: lhs_val });
                        self.emit(Inst::Release { val: rhs_val });
                    }
                    BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                        self.emit(Inst::BinOp {
                            dst,
                            op: map_bin_op(*op),
                            lhs: lhs_val,
                            rhs: rhs_val,
                        });
                    }
                    BinaryOp::Eq
                    | BinaryOp::Neq
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge => {
                        if lhs.ty == Type::Str {
                            self.emit(Inst::StrEq {
                                dst,
                                lhs: lhs_val,
                                rhs: rhs_val,
                            });
                            self.emit(Inst::Release { val: lhs_val });
                            self.emit(Inst::Release { val: rhs_val });
                            if *op == BinaryOp::Neq {
                                let flipped = self.fresh_val();
                                self.emit(Inst::Not {
                                    dst: flipped,
                                    src: dst,
                                });
                                return Some(flipped);
                            }
                        } else {
                            let cmp_op = match op {
                                BinaryOp::Eq => IrCmpOp::Eq,
                                BinaryOp::Neq => IrCmpOp::Neq,
                                BinaryOp::Lt => IrCmpOp::Lt,
                                BinaryOp::Le => IrCmpOp::Le,
                                BinaryOp::Gt => IrCmpOp::Gt,
                                BinaryOp::Ge => IrCmpOp::Ge,
                                _ => unreachable!(),
                            };
                            self.emit(Inst::Cmp {
                                dst,
                                op: cmp_op,
                                lhs: lhs_val,
                                rhs: rhs_val,
                            });
                        }
                    }
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                }
                Some(dst)
            }
            TypedExprKind::Call { callee, args } => {
                let mut arg_vals = Vec::with_capacity(args.len());
                for a in args {
                    arg_vals.push(self.lower_expr(a)?);
                }
                let dst = (lower_type(&expr.ty) != IrType::Void).then(|| self.fresh_val());
                self.emit(Inst::Call {
                    dst,
                    func: callee.clone(),
                    args: arg_vals,
                });
                dst
            }
            TypedExprKind::StructInit { struct_id, args } => {
                let mut arg_vals = Vec::with_capacity(args.len());
                for a in args {
                    arg_vals.push(self.lower_expr(a)?);
                }
                let dst = self.fresh_val();
                self.emit(Inst::StructNew {
                    dst,
                    struct_id: struct_id.0,
                });
                let field_types = struct_rc_flags_ty(self.program, *struct_id);
                for (idx, val) in arg_vals.into_iter().enumerate() {
                    self.emit(Inst::StructSet {
                        ptr: dst,
                        field_idx: idx,
                        val,
                        field_ty: field_types[idx],
                    });
                }
                Some(dst)
            }
            TypedExprKind::FieldGet {
                object,
                struct_id,
                field_idx,
            } => {
                let obj = self.lower_expr(object)?;
                let field_types = struct_rc_flags_ty(self.program, *struct_id);
                let field_ir = field_types[*field_idx];
                let dst = self.fresh_val();
                self.emit(Inst::StructGet {
                    dst,
                    ptr: obj,
                    field_idx: *field_idx,
                    field_ty: field_ir,
                });
                if is_ptr(field_ir) {
                    self.emit(Inst::Retain { val: dst });
                }
                self.emit(Inst::Release { val: obj });
                Some(dst)
            }
            TypedExprKind::ListGet { target, index } => {
                let list = self.lower_expr(target)?;
                let idx = self.lower_expr(index)?;
                let elem_ir = lower_type(&expr.ty);
                let dst = self.fresh_val();
                self.emit(Inst::ListGet {
                    dst,
                    list,
                    index: idx,
                    elem_ty: elem_ir,
                });
                if is_ptr(elem_ir) {
                    self.emit(Inst::Retain { val: dst });
                }
                self.emit(Inst::Release { val: list });
                Some(dst)
            }
            TypedExprKind::StrLen(target) => {
                let s = self.lower_expr(target)?;
                let dst = self.fresh_val();
                self.emit(Inst::StrLen { dst, src: s });
                self.emit(Inst::Release { val: s });
                Some(dst)
            }
            TypedExprKind::ListLen(target) => {
                let l = self.lower_expr(target)?;
                let dst = self.fresh_val();
                self.emit(Inst::ListLen { dst, list: l });
                self.emit(Inst::Release { val: l });
                Some(dst)
            }
            TypedExprKind::ListPush {
                var,
                elem_ty,
                value,
            } => {
                let val = self.lower_expr(value)?;
                let target = map_var(*var);
                let ptr = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst: ptr,
                    var: target,
                });
                let owned = self.fresh_val();
                self.emit(Inst::ListCow {
                    dst: owned,
                    list: ptr,
                });
                self.emit(Inst::StoreVar {
                    var: target,
                    val: owned,
                });
                self.emit(Inst::ListPush {
                    list: owned,
                    val,
                    elem_ty: lower_type(elem_ty),
                });
                None
            }
            TypedExprKind::BuiltinPrint { arg, arg_ty } => {
                let arg_val = self.lower_expr(arg)?;
                let extern_name = match arg_ty {
                    Type::Bool => "arara_print_bool",
                    Type::Int => "arara_print_int",
                    _ => "arara_print_str",
                };
                self.emit(Inst::CallExtern {
                    dst: None,
                    name: extern_name.to_string(),
                    args: vec![arg_val],
                });
                if lower_type(arg_ty) == IrType::Ptr {
                    self.emit(Inst::Release { val: arg_val });
                }
                None
            }
            TypedExprKind::If {
                cond,
                then_block,
                else_block,
            } => self.lower_if(cond, then_block, else_block.as_ref(), &expr.ty),
        }
    }

    fn lower_str_interp(&mut self, parts: &[TypedStrPart]) -> Option<ValueId> {
        let mut acc: Option<ValueId> = None;
        for part in parts {
            let owned = match part {
                TypedStrPart::Literal(text) => {
                    let dst = self.fresh_val();
                    self.emit(Inst::ConstStr {
                        dst,
                        value: text.clone(),
                    });
                    dst
                }
                TypedStrPart::Expr(e) => {
                    let raw = self.lower_expr(e)?;
                    match &e.ty {
                        Type::Str => raw,
                        Type::Int => {
                            let dst = self.fresh_val();
                            self.emit(Inst::IntToStr { dst, src: raw });
                            dst
                        }
                        Type::Bool => {
                            let dst = self.fresh_val();
                            self.emit(Inst::BoolToStr { dst, src: raw });
                            dst
                        }
                        _ => raw,
                    }
                }
            };
            acc = match acc {
                None => Some(owned),
                Some(prev) => {
                    let dst = self.fresh_val();
                    self.emit(Inst::StrConcat {
                        dst,
                        lhs: prev,
                        rhs: owned,
                    });
                    self.emit(Inst::Release { val: prev });
                    self.emit(Inst::Release { val: owned });
                    Some(dst)
                }
            };
        }
        match acc {
            Some(v) => Some(v),
            None => {
                let dst = self.fresh_val();
                self.emit(Inst::ConstStr {
                    dst,
                    value: String::new(),
                });
                Some(dst)
            }
        }
    }

    fn lower_short_circuit(
        &mut self,
        op: BinaryOp,
        lhs: &TypedExpr,
        rhs: &TypedExpr,
    ) -> Option<ValueId> {
        let lhs_val = self.lower_expr(lhs)?;
        let result_var = self.fresh_var(IrType::Bool);

        let rhs_bb = self.new_block();
        let short_bb = self.new_block();
        let merge_bb = self.new_block();

        let (then_bb, else_bb, short_val) = match op {
            BinaryOp::And => (rhs_bb, short_bb, false),
            BinaryOp::Or => (short_bb, rhs_bb, true),
            _ => unreachable!(),
        };

        self.terminate(Terminator::Branch {
            cond: lhs_val,
            then_bb,
            else_bb,
        });

        self.cur_block = Some(short_bb);
        let c = self.fresh_val();
        self.emit(Inst::ConstBool {
            dst: c,
            value: short_val,
        });
        self.emit(Inst::StoreVar {
            var: result_var,
            val: c,
        });
        self.terminate(Terminator::Jump(merge_bb));

        self.cur_block = Some(rhs_bb);
        if let Some(rhs_val) = self.lower_expr(rhs) {
            self.emit(Inst::StoreVar {
                var: result_var,
                val: rhs_val,
            });
            self.terminate(Terminator::Jump(merge_bb));
        } else if self.cur_block.is_some() {
            self.terminate(Terminator::Jump(merge_bb));
        }

        self.cur_block = Some(merge_bb);
        let dst = self.fresh_val();
        self.emit(Inst::LoadVar {
            dst,
            var: result_var,
        });
        Some(dst)
    }

    fn lower_if(
        &mut self,
        cond: &TypedExpr,
        then_block: &TypedBlock,
        else_block: Option<&TypedBlock>,
        result_ty: &Type,
    ) -> Option<ValueId> {
        let cond_val = self.lower_expr(cond)?;
        let ir_ty = lower_type(result_ty);
        let produces_val = ir_ty != IrType::Void && ir_ty != IrType::Ptr;
        let ptr_result = ir_ty == IrType::Ptr;
        let result_var = (ir_ty != IrType::Void).then(|| self.fresh_var(ir_ty));

        if let Some(var) = result_var
            && ptr_result
        {
            let null = self.fresh_val();
            self.emit(Inst::NullPtr { dst: null });
            self.emit(Inst::StoreVar { var, val: null });
        }

        let then_bb = self.new_block();
        let else_bb = else_block.map(|_| self.new_block());
        let merge_bb = self.new_block();

        self.terminate(Terminator::Branch {
            cond: cond_val,
            then_bb,
            else_bb: else_bb.unwrap_or(merge_bb),
        });

        // When there is no `else`, the false edge of the branch already targets
        // the merge block.
        let mut merge_reached = else_bb.is_none();

        self.cur_block = Some(then_bb);
        let then_val = self.lower_block(then_block, produces_val || ptr_result);
        if self.cur_block.is_some() {
            merge_reached = true;
            if let (Some(var), Some(val)) = (result_var, then_val) {
                self.emit(Inst::StoreVar { var, val });
            }
            self.terminate(Terminator::Jump(merge_bb));
        }

        if let (Some(ebb), Some(eblk)) = (else_bb, else_block) {
            self.cur_block = Some(ebb);
            let else_val = self.lower_block(eblk, produces_val || ptr_result);
            if self.cur_block.is_some() {
                merge_reached = true;
                if let (Some(var), Some(val)) = (result_var, else_val) {
                    self.emit(Inst::StoreVar { var, val });
                }
                self.terminate(Terminator::Jump(merge_bb));
            }
        }

        if merge_reached {
            self.cur_block = Some(merge_bb);
            result_var.map(|var| {
                let dst = self.fresh_val();
                self.emit(Inst::LoadVar { dst, var });
                if ptr_result {
                    let null = self.fresh_val();
                    self.emit(Inst::NullPtr { dst: null });
                    self.emit(Inst::StoreVar { var, val: null });
                }
                dst
            })
        } else {
            if self.blocks.last().is_some_and(|b| b.id == merge_bb) {
                self.blocks.pop();
            }
            self.cur_block = None;
            None
        }
    }
}

fn map_var(id: LocalVarId) -> VarId {
    VarId(id.0)
}

fn map_bin_op(op: BinaryOp) -> IrBinOp {
    match op {
        BinaryOp::Add => IrBinOp::Add,
        BinaryOp::Sub => IrBinOp::Sub,
        BinaryOp::Mul => IrBinOp::Mul,
        BinaryOp::Div => IrBinOp::SDiv,
        BinaryOp::Mod => IrBinOp::SRem,
        _ => unreachable!("non-arithmetic op"),
    }
}
