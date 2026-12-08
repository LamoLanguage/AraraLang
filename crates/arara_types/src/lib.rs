pub mod checker;
pub mod types;

pub use checker::{
    TypeError, TypedBlock, TypedExpr, TypedExprKind, TypedFunction, TypedProgram, TypedStmt,
    check_program,
};
pub use types::Type;

#[cfg(test)]
mod tests {
    use arara_syntax::parse_source;

    use super::*;

    #[test]
    fn checks_valid_calculator() {
        let program = parse_source("fn main() {\n    print(2 + 3 * 4)\n}").unwrap();
        let typed = check_program(&program).expect("should typecheck");
        assert_eq!(typed.functions.len(), 1);
    }

    #[test]
    fn rejects_print_of_unit() {
        let program = parse_source("print(print(1))").unwrap();
        let errs = check_program(&program).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("expects `int`, found `()`"));
    }

    #[test]
    fn rejects_unknown_function() {
        let program = parse_source("foo(1)").unwrap();
        let errs = check_program(&program).unwrap_err();
        assert!(errs.iter().any(|e| e.message.contains("unknown function `foo`")));
    }
}
