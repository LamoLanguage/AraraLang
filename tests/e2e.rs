use std::process::Command;

use arara_cli::driver::{
    BuildOptions, TempFileGuard, build_file, build_source, unique_temp_path,
};

fn exe_ext() -> &'static str {
    if cfg!(target_os = "windows") {
        "exe"
    } else {
        "out"
    }
}

fn build_and_run(source: &str) -> (String, String) {
    let exe = TempFileGuard::new(unique_temp_path(exe_ext()));
    build_source("test.arara", source, exe.path(), BuildOptions::default())
        .expect("compile should succeed");

    let output = Command::new(exe.path())
        .env("ARARA_CHECK_LEAKS", "1")
        .output()
        .expect("compiled binary should execute");
    assert!(
        output.status.success(),
        "binary exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n");
    assert!(
        !stderr.contains("leaked"),
        "reference counting leak detected:\n{stderr}"
    );
    (stdout, stderr)
}

fn compile_and_run_source(source: &str) -> String {
    build_and_run(source).0
}

fn compile_and_run_example(name: &str) -> String {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let example = manifest_dir.join("..").join("..").join("examples").join(name);
    let exe = TempFileGuard::new(unique_temp_path(exe_ext()));

    build_file(&example, exe.path(), BuildOptions::default()).expect("build example failed");
    let output = Command::new(exe.path())
        .env("ARARA_CHECK_LEAKS", "1")
        .output()
        .expect("run example failed");
    assert!(
        output.status.success(),
        "example `{name}` exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("leaked"),
        "reference counting leak detected in `{name}`:\n{stderr}"
    );
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

#[test]
fn compiles_and_runs_example_calc() {
    assert_eq!(compile_and_run_example("calc.arara"), "14\n");
}

#[test]
fn compiles_and_runs_example_fib() {
    assert_eq!(
        compile_and_run_example("fib.arara"),
        "0\n1\n1\n2\n3\n5\n8\n13\n"
    );
}

#[test]
fn compiles_and_runs_example_control_flow() {
    assert_eq!(
        compile_and_run_example("control_flow.arara"),
        "16\n-1\n0\n1\ntrue\n"
    );
}

#[test]
fn compiles_and_runs_example_data() {
    assert_eq!(
        compile_and_run_example("data.arara"),
        "Hello, Ana!\nHello, Mia!\nAdults: 2\nTotal age: 87\n2\n3\nc\ntrue\n"
    );
}

#[test]
fn compiles_and_runs_example_strings() {
    assert_eq!(
        compile_and_run_example("strings.arara"),
        "Hello, Arara!\nMilestone 3 with 5 features\nHello, world\n12\ntrue\nfalse\n"
    );
}

#[test]
fn compiles_and_runs_example_structs() {
    assert_eq!(
        compile_and_run_example("structs.arara"),
        "origin: (0, 0)\norigin: (5, -2)\norigin: (15, 8)\n"
    );
}

#[test]
fn compiles_and_runs_example_lists() {
    assert_eq!(
        compile_and_run_example("lists.arara"),
        "3\n4\n10\n2\n3\nalpha\nbeta\ngamma\n"
    );
}

#[test]
fn compiles_and_runs_bare_top_level_calc() {
    assert_eq!(compile_and_run_source("print(2 + 3 * 4)"), "14\n");
}

#[test]
fn compiles_complex_arithmetic_and_multiple_prints() {
    let src = r#"
fn main() {
    print((2 + 3) * 4)
    print(-10 + 25 / 5 - 1)
    print(17 % 5)
}
"#;
    assert_eq!(compile_and_run_source(src), "20\n-6\n2\n");
}

#[test]
fn compiles_variables_shadowing_and_if_expressions() {
    let src = r#"
fn max(a: int, b: int) -> int {
    if a > b {
        a
    } else {
        b
    }
}

fn main() {
    let x = 10
    var y = max(x, 25)
    print(y)
    let x = x + 5
    y -= x
    print(y)
    print(!false)
}
"#;
    assert_eq!(compile_and_run_source(src), "25\n10\ntrue\n");
}

#[test]
fn short_circuits_logical_and_or() {
    let src = r#"
fn main() {
    let x = 0
    print(x != 0 && 10 / x > 1)
    print(x == 0 || 10 / x > 1)
}
"#;
    assert_eq!(compile_and_run_source(src), "false\ntrue\n");
}

#[test]
fn strings_concatenate_compare_and_interpolate() {
    let src = r#"
fn main() {
    let greeting = "Hello" + ", " + "world"
    print(greeting)
    print(greeting.len())
    print(greeting == "Hello, world")
    print(greeting != "nope")
    print("[{greeting}] #{40 + 2} {true}")
    let empty = ""
    print(empty.is_empty())
}
"#;
    assert_eq!(
        compile_and_run_source(src),
        "Hello, world\n12\ntrue\ntrue\n[Hello, world] #42 true\ntrue\n"
    );
}

#[test]
fn struct_fields_use_copy_on_write() {
    let src = r#"
struct Point {
    label: str
    x: int
}

fn shift(p: Point, dx: int) -> Point {
    Point(p.label, p.x + dx)
}

fn main() {
    var a = Point("origin", 0)
    let snapshot = a
    a.x += 5
    a.label = "moved"
    print(snapshot.label)
    print(snapshot.x)
    print(a.label)
    print(a.x)
    print(shift(a, 10).x)
}
"#;
    assert_eq!(
        compile_and_run_source(src),
        "origin\n0\nmoved\n5\n15\n"
    );
}

#[test]
fn lists_use_copy_on_write() {
    let src = r#"
fn main() {
    var items = [1, 2, 3]
    let copy = items
    items[0] = 42
    items.push(4)
    print(copy[0])
    print(items[0])
    print(items.len())
    print(copy.len())
    let words = ["a", "b"]
    var alias = words
    alias.push("c")
    print(words.len())
    print(alias[2])
}
"#;
    assert_eq!(compile_and_run_source(src), "1\n42\n4\n3\n2\nc\n");
}

#[test]
fn nested_rc_data_does_not_leak_on_early_exit() {
    let src = r#"
struct Node {
    name: str
    next: [Node]
}

fn build(depth: int) -> Node {
    if depth <= 0 {
        return Node("leaf", [])
    }
    Node("node-{depth}", [build(depth - 1)])
}

fn visit(node: Node) {
    if node.next.is_empty() {
        print(node.name)
        return
    }
    for child in node.next {
        visit(child)
    }
}

fn main() {
    let tree = build(3)
    visit(tree)
    print("done")
}
"#;
    assert_eq!(
        compile_and_run_source(src),
        "leaf\ndone\n"
    );
}

#[test]
fn loops_release_locals_on_break_and_continue() {
    let src = r#"
fn main() {
    var total = 0
    var i = 0
    while i < 10 {
        i += 1
        let label = "iteration {i}"
        if i % 2 == 0 {
            continue
        }
        if i > 7 {
            break
        }
        total += label.len()
    }
    print(total)
}
"#;
    assert_eq!(compile_and_run_source(src), "44\n");
}

#[test]
fn surfaces_diagnostic_on_type_error() {
    let exe = TempFileGuard::new(unique_temp_path("exe"));
    let err = build_source("bad.arara", "print(print(1))", exe.path(), BuildOptions::default())
        .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("does not support type `()`"));
}

#[test]
fn surfaces_diagnostic_on_immutable_assign() {
    let exe = TempFileGuard::new(unique_temp_path("exe"));
    let err = build_source(
        "bad.arara",
        "fn main() {\n    let x = 1\n    x = 2\n}",
        exe.path(),
        BuildOptions::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("immutable variable `x`"));
}

#[test]
fn surfaces_diagnostic_on_unknown_struct_field() {
    let exe = TempFileGuard::new(unique_temp_path("exe"));
    let err = build_source(
        "bad.arara",
        "struct Point {\n    x: int\n}\n\nfn main() {\n    let p = Point(1)\n    print(p.y)\n}",
        exe.path(),
        BuildOptions::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("has no field `y`"));
}

#[test]
fn surfaces_diagnostic_on_unknown_list_method() {
    let exe = TempFileGuard::new(unique_temp_path("exe"));
    let err = build_source(
        "bad.arara",
        "fn main() {\n    var items = [1, 2]\n    items.pop()\n}",
        exe.path(),
        BuildOptions::default(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("has no method `pop`"));
}
