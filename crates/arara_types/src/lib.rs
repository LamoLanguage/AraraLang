pub mod checker;
pub mod types;

pub use checker::{
    LocalVarId, TypeError, TypedBlock, TypedExpr, TypedExprKind, TypedFunction, TypedParam,
    TypedProgram, TypedStmt, TypedStrPart, TypedStructDef, TypedStructField, check_program,
};
pub use types::{StructId, Type};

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
    fn checks_milestone_3_users_example() {
        let src = r#"
struct User {
    name: str
    age: int
}

fn greet(u: User) -> str {
    "Hello, {u.name}!"
}

fn main() {
    let users = [User("Ana", 30), User("Leo", 15)]
    var adults = 0

    for u in users {
        if u.age >= 18 {
            print(greet(u))
            adults += 1
        }
    }
    print("Adults: {adults}")
}
"#;
        let program = parse_source(src).unwrap();
        let typed = check_program(&program).expect("should typecheck milestone 3 sample");
        assert_eq!(typed.structs.len(), 1);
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
    fn rejects_push_on_immutable_list() {
        let src = "fn main() {\n    let xs = [1, 2]\n    xs.push(3)\n}";
        let program = parse_source(src).unwrap();
        let errs = check_program(&program).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| e.message.contains("immutable list `xs`")));
    }

    #[test]
    fn rejects_break_outside_loop() {
        let src = "fn main() {\n    break\n}";
        let program = parse_source(src).unwrap();
        let errs = check_program(&program).unwrap_err();
        assert!(errs.iter().any(|e| e.message.contains("outside of a loop")));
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
