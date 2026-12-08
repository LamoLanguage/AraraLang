use std::process::Command;

use arara_cli::driver::{
    BuildOptions, TempFileGuard, build_file, build_source, unique_temp_path,
};

fn compile_and_run_source(source: &str) -> String {
    let ext = if cfg!(target_os = "windows") {
        "exe"
    } else {
        "out"
    };
    let exe = TempFileGuard::new(unique_temp_path(ext));
    build_source("test.arara", source, exe.path(), BuildOptions::default())
        .expect("compile should succeed");

    let output = Command::new(exe.path())
        .output()
        .expect("compiled binary should execute");
    assert!(
        output.status.success(),
        "binary exited with {:?}: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn compile_and_run_example(name: &str) -> String {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let example = manifest_dir.join("..").join("..").join("examples").join(name);
    let ext = if cfg!(target_os = "windows") {
        "exe"
    } else {
        "out"
    };
    let exe = TempFileGuard::new(unique_temp_path(ext));

    build_file(&example, exe.path(), BuildOptions::default()).expect("build example failed");
    let output = Command::new(exe.path()).output().expect("run example failed");
    assert!(output.status.success());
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
fn compiles_and_runs_bare_top_level_calc() {
    let stdout = compile_and_run_source("print(2 + 3 * 4)");
    assert_eq!(stdout, "14\n");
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
    let stdout = compile_and_run_source(src);
    assert_eq!(stdout, "20\n-6\n2\n");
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
    let stdout = compile_and_run_source(src);
    assert_eq!(stdout, "25\n10\ntrue\n");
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
    let stdout = compile_and_run_source(src);
    assert_eq!(stdout, "false\ntrue\n");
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
