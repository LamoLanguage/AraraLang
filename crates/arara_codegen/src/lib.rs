pub mod backend;

pub use backend::{CodegenError, compile_to_object};

#[cfg(test)]
mod tests {
    use arara_ir::{
        BasicBlock, BlockId, Inst, IrBinOp, IrFunction, IrModule, IrType, Terminator, ValueId,
    };

    use super::*;

    #[test]
    fn emits_non_empty_object_file() {
        let ir = IrModule {
            structs: Vec::new(),
            functions: vec![IrFunction {
                name: "main".to_string(),
                params: Vec::new(),
                ret: IrType::Void,
                vars: Vec::new(),
                blocks: vec![BasicBlock {
                    id: BlockId(0),
                    insts: vec![
                        Inst::ConstInt {
                            dst: ValueId(0),
                            value: 2,
                        },
                        Inst::ConstInt {
                            dst: ValueId(1),
                            value: 3,
                        },
                        Inst::ConstInt {
                            dst: ValueId(2),
                            value: 4,
                        },
                        Inst::BinOp {
                            dst: ValueId(3),
                            op: IrBinOp::Mul,
                            lhs: ValueId(1),
                            rhs: ValueId(2),
                        },
                        Inst::BinOp {
                            dst: ValueId(4),
                            op: IrBinOp::Add,
                            lhs: ValueId(0),
                            rhs: ValueId(3),
                        },
                        Inst::CallExtern {
                            dst: None,
                            name: "arara_print_int".to_string(),
                            args: vec![ValueId(4)],
                        },
                    ],
                    term: Terminator::Return(None),
                }],
            }],
        };

        let obj = compile_to_object("calc", &ir).expect("codegen should succeed");
        assert!(!obj.is_empty());
    }
}
