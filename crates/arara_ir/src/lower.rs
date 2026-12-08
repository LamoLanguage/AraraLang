use arara_syntax::{BinaryOp, UnaryOp};
use arara_types::{TypedExpr, TypedExprKind, TypedFunction, TypedProgram, TypedStmt};

use crate::ir::{
    BasicBlock, BlockId, Inst, IrBinOp, IrFunction, IrModule, IrType, Terminator, ValueId,
};

pub fn lower_program(program: &TypedProgram) -> IrModule {
    let functions = program.functions.iter().map(lower_function).collect();
    IrModule { functions }
}

fn lower_function(func: &TypedFunction) -> IrFunction {
    let mut lowerer = FunctionLowerer {
        next_val: 0,
        insts: Vec::new(),
    };
    for stmt in &func.body.stmts {
        lowerer.lower_stmt(stmt);
    }

    IrFunction {
        name: func.name.clone(),
        ret: IrType::Void,
        blocks: vec![BasicBlock {
            id: BlockId(0),
            insts: lowerer.insts,
            term: Terminator::Return(None),
        }],
    }
}

struct FunctionLowerer {
    next_val: u32,
    insts: Vec<Inst>,
}

impl FunctionLowerer {
    fn fresh_val(&mut self) -> ValueId {
        let id = ValueId(self.next_val);
        self.next_val += 1;
        id
    }

    fn lower_stmt(&mut self, stmt: &TypedStmt) {
        match stmt {
            TypedStmt::Expr { expr, .. } => {
                let _ = self.lower_expr(expr);
            }
        }
    }

    fn lower_expr(&mut self, expr: &TypedExpr) -> Option<ValueId> {
        match &expr.kind {
            TypedExprKind::Int(value) => {
                let dst = self.fresh_val();
                self.insts.push(Inst::ConstInt { dst, value: *value });
                Some(dst)
            }
            TypedExprKind::Unary { op, expr } => {
                let src = self.lower_expr(expr)?;
                let dst = self.fresh_val();
                match op {
                    UnaryOp::Neg => self.insts.push(Inst::Neg { dst, src }),
                }
                Some(dst)
            }
            TypedExprKind::Binary { op, lhs, rhs } => {
                let lhs_val = self.lower_expr(lhs)?;
                let rhs_val = self.lower_expr(rhs)?;
                let dst = self.fresh_val();
                let ir_op = match op {
                    BinaryOp::Add => IrBinOp::Add,
                    BinaryOp::Sub => IrBinOp::Sub,
                    BinaryOp::Mul => IrBinOp::Mul,
                    BinaryOp::Div => IrBinOp::SDiv,
                    BinaryOp::Mod => IrBinOp::SRem,
                };
                self.insts.push(Inst::BinOp {
                    dst,
                    op: ir_op,
                    lhs: lhs_val,
                    rhs: rhs_val,
                });
                Some(dst)
            }
            TypedExprKind::BuiltinPrint { arg } => {
                let arg_val = self.lower_expr(arg)?;
                self.insts.push(Inst::CallExtern {
                    dst: None,
                    name: "arara_print_int".to_string(),
                    args: vec![arg_val],
                });
                None
            }
        }
    }
}
