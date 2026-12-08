pub mod ir;
pub mod lower;

pub use ir::{BasicBlock, BlockId, Inst, IrBinOp, IrFunction, IrModule, IrType, Terminator, ValueId};
pub use lower::lower_program;

#[cfg(test)]
mod tests {
    use arara_syntax::parse_source;
    use arara_types::check_program;

    use super::*;

    #[test]
    fn lowers_calculator_to_ir() {
        let program = parse_source("fn main() {\n    print(2 + 3 * 4)\n}").unwrap();
        let typed = check_program(&program).unwrap();
        let ir = lower_program(&typed);
        let rendered = ir.to_string();
        assert!(rendered.contains("mul.i64"));
        assert!(rendered.contains("add.i64"));
        assert!(rendered.contains("call arara_print_int"));
    }
}
