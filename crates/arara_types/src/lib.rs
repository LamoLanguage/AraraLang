pub mod checker;
pub mod types;

pub use checker::{
    LocalVarId, TypeError, TypedBlock, TypedExpr, TypedExprKind, TypedFunction, TypedParam,
    TypedProgram, TypedStmt, check_program,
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
    fn checks_variables_if_while_and_functions() {
        let src = r#"
fn fib(n: int) -> int {
    if n <= 1 {
        return n
    }
    fib(n - 1) + fib(n - 2)
}

fn main() {
    let limit = 7
    var i = 0
    while i < limit {
        print(fib(i))
        i += 1
    }
}
"#;
        let program = parse_source(src).unwrap();
        let typed = check_program(&program).expect("should typecheck");
        assert_eq!(typed.functions.len(), 2);
    }

    #[test]
    fn rejects_assign_to_immutable_let() {
        let src = "fn main() {\n    let x = 1\n    x = 2\n}";
        let program = parse_source(src).unwrap();
        let errs = check_program(&program).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("immutable variable `x`")));
    }

    #[test]
    fn rejects_break_outside_loop() {
        let src = "fn main() {\n    break\n}";
        let program = parse_source(src).unwrap();
        let errs = check_program(&program).unwrap_err();
        assert!(errs.iter().any(|e| e.message.contains("outside of a `while` loop")));
    }

    #[test]
    fn rejects_print_of_unit() {
        let program = parse_source("print(print(1))").unwrap();
        let errs = check_program(&program).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("does not support type `()`"));
    }

    #[test]
    fn rejects_unknown_function() {
        let program = parse_source("foo(1)").unwrap();
        let errs = check_program(&program).unwrap_err();
        assert!(errs.iter().any(|e| e.message.contains("unknown function `foo`")));
    }
}
