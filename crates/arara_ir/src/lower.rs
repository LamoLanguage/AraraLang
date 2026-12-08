use arara_syntax::{BinaryOp, UnaryOp};
use arara_types::{
    LocalVarId, Type, TypedBlock, TypedExpr, TypedExprKind, TypedFunction, TypedProgram, TypedStmt,
};

use crate::ir::{
    BasicBlock, BlockId, Inst, IrBinOp, IrCmpOp, IrFunction, IrModule, IrType, Terminator,
    ValueId, VarId,
};

pub fn lower_program(program: &TypedProgram) -> IrModule {
    let functions = program.functions.iter().map(lower_function).collect();
    IrModule { functions }
}

fn lower_type(ty: Type) -> IrType {
    match ty {
        Type::Int => IrType::I64,
        Type::Bool => IrType::Bool,
        Type::Unit | Type::Never | Type::Error => IrType::Void,
    }
}

fn lower_function(func: &TypedFunction) -> IrFunction {
    let vars = func.local_types.iter().map(|t| lower_type(*t)).collect();
    let params = func
        .params
        .iter()
        .map(|p| (VarId(p.id.0), lower_type(p.ty)))
        .collect();
    let ret = lower_type(func.return_type);

    let mut lowerer = FunctionLowerer {
        next_val: 0,
        vars,
        blocks: Vec::new(),
        cur_block: None,
        loop_stack: Vec::new(),
    };

    let entry = lowerer.new_block();
    lowerer.cur_block = Some(entry);

    let body_val = lowerer.lower_block(&func.body, ret != IrType::Void);

    if lowerer.cur_block.is_some() {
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
        vars: lowerer.vars,
        blocks: lowerer.blocks,
    }
}

struct LoopTargets {
    continue_bb: BlockId,
    break_bb: BlockId,
}

struct FunctionLowerer {
    next_val: u32,
    vars: Vec<IrType>,
    blocks: Vec<BasicBlock>,
    cur_block: Option<BlockId>,
    loop_stack: Vec<LoopTargets>,
}

impl FunctionLowerer {
    fn fresh_val(&mut self) -> ValueId {
        let id = ValueId(self.next_val);
        self.next_val += 1;
        id
    }

    fn fresh_var(&mut self, ty: IrType) -> VarId {
        let id = VarId(self.vars.len() as u32);
        self.vars.push(ty);
        id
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

    fn lower_block(&mut self, block: &TypedBlock, expect_value: bool) -> Option<ValueId> {
        for stmt in &block.stmts {
            if self.cur_block.is_none() {
                break;
            }
            self.lower_stmt(stmt);
        }
        self.cur_block?;
        if let Some(tail) = &block.tail {
            let val = self.lower_expr(tail);
            if expect_value { val } else { None }
        } else {
            None
        }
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
                }
            }
            TypedStmt::Assign { var, op, value, .. } => {
                let target = map_var(*var);
                let Some(rhs) = self.lower_expr(value) else {
                    return;
                };
                if let Some(bin_op) = op {
                    let lhs = self.fresh_val();
                    self.emit(Inst::LoadVar {
                        dst: lhs,
                        var: target,
                    });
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
                } else {
                    self.emit(Inst::StoreVar {
                        var: target,
                        val: rhs,
                    });
                }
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

                self.loop_stack.push(LoopTargets {
                    continue_bb: header_bb,
                    break_bb: exit_bb,
                });
                self.cur_block = Some(body_bb);
                let _ = self.lower_block(body, false);
                if self.cur_block.is_some() {
                    self.terminate(Terminator::Jump(header_bb));
                }
                self.loop_stack.pop();

                self.cur_block = Some(exit_bb);
            }
            TypedStmt::Break { .. } => {
                if let Some(target) = self.loop_stack.last() {
                    let break_bb = target.break_bb;
                    self.terminate(Terminator::Jump(break_bb));
                }
            }
            TypedStmt::Continue { .. } => {
                if let Some(target) = self.loop_stack.last() {
                    let cont_bb = target.continue_bb;
                    self.terminate(Terminator::Jump(cont_bb));
                }
            }
            TypedStmt::Return { value, .. } => {
                let ret_val = value.as_ref().and_then(|v| self.lower_expr(v));
                if self.cur_block.is_some() {
                    self.terminate(Terminator::Return(ret_val));
                }
            }
            TypedStmt::Expr { expr, .. } => {
                let _ = self.lower_expr(expr);
            }
        }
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
            TypedExprKind::Var(var) => {
                let dst = self.fresh_val();
                self.emit(Inst::LoadVar {
                    dst,
                    var: map_var(*var),
                });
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
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                }
                Some(dst)
            }
            TypedExprKind::Call { callee, args } => {
                let mut arg_vals = Vec::with_capacity(args.len());
                for a in args {
                    arg_vals.push(self.lower_expr(a)?);
                }
                let dst = (lower_type(expr.ty) != IrType::Void).then(|| self.fresh_val());
                self.emit(Inst::Call {
                    dst,
                    func: callee.clone(),
                    args: arg_vals,
                });
                dst
            }
            TypedExprKind::BuiltinPrint { arg, arg_ty } => {
                let arg_val = self.lower_expr(arg)?;
                let extern_name = match arg_ty {
                    Type::Bool => "arara_print_bool",
                    _ => "arara_print_int",
                };
                self.emit(Inst::CallExtern {
                    dst: None,
                    name: extern_name.to_string(),
                    args: vec![arg_val],
                });
                None
            }
            TypedExprKind::If {
                cond,
                then_block,
                else_block,
            } => self.lower_if(cond, then_block, else_block.as_ref(), expr.ty),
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
        result_ty: Type,
    ) -> Option<ValueId> {
        let cond_val = self.lower_expr(cond)?;
        let ir_ty = lower_type(result_ty);
        let produces_val = ir_ty != IrType::Void;
        let result_var = produces_val.then(|| self.fresh_var(ir_ty));

        let then_bb = self.new_block();
        let else_bb = else_block.map(|_| self.new_block());
        let merge_bb = self.new_block();

        self.terminate(Terminator::Branch {
            cond: cond_val,
            then_bb,
            else_bb: else_bb.unwrap_or(merge_bb),
        });

        let mut merge_reached = else_bb.is_none();

        self.cur_block = Some(then_bb);
        let then_val = self.lower_block(then_block, produces_val);
        if self.cur_block.is_some() {
            merge_reached = true;
            if let (Some(var), Some(val)) = (result_var, then_val) {
                self.emit(Inst::StoreVar { var, val });
            }
            self.terminate(Terminator::Jump(merge_bb));
        }

        if let (Some(ebb), Some(eblk)) = (else_bb, else_block) {
            self.cur_block = Some(ebb);
            let else_val = self.lower_block(eblk, produces_val);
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
                dst
            })
        } else {
            // Neither branch reaches `merge_bb`; remove the unused trailing block if empty.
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
