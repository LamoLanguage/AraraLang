pub mod ir;
pub mod lower;

pub use ir::{
    BasicBlock, BlockId, Inst, IrBinOp, IrCmpOp, IrFunction, IrModule, IrType, Terminator,
    ValueId, VarId,
};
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
        assert!(rendered.contains("call extern arara_print_int"));
    }

    #[test]
    fn lowers_while_and_if_to_cfg() {
        let src = r#"
fn main() {
    var i = 0
    while i < 3 {
        if i == 1 {
            print(100)
        } else {
            print(i)
        }
        i += 1
    }
}
"#;
        let program = parse_source(src).unwrap();
        let typed = check_program(&program).unwrap();
        let ir = lower_program(&typed);
        let rendered = ir.to_string();
        assert!(rendered.contains("brif "));
        assert!(rendered.contains("jmp "));
    }
}
