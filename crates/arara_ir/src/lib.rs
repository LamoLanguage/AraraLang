pub mod ir;
pub mod lower;

pub use ir::{
    BasicBlock, BlockId, Inst, IrBinOp, IrCmpOp, IrFunction, IrModule, IrStructDef, IrType,
    Terminator, ValueId, VarId,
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

    #[test]
    fn lowers_strings_lists_and_structs_with_rc() {
        let src = r#"
struct User {
    name: str
    age: int
}

fn greeting(u: User) -> str {
    "Hi {u.name} ({u.age})"
}

fn main() {
    var users = [User("Ana", 30)]
    users.push(User("Leo", 15))
    for u in users {
        print(greeting(u))
    }
}
"#;
        let program = parse_source(src).unwrap();
        let typed = check_program(&program).unwrap();
        let ir = lower_program(&typed);
        let rendered = ir.to_string();
        assert!(rendered.contains("struct.new"));
        assert!(rendered.contains("list.push"));
        assert!(rendered.contains("list.cow"));
        assert!(rendered.contains("retain "));
        assert!(rendered.contains("release "));
        assert!(rendered.contains("str.concat"));
    }
}
