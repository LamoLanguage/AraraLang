use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LinkError {
    #[error("could not locate arara_runtime library ({0})")]
    RuntimeNotFound(String),

    #[error("could not locate system linker: {0}")]
    LinkerNotFound(String),

    #[error("failed to invoke linker: {0}")]
    Io(#[from] std::io::Error),

    #[error("linker failed with exit code {code:?}:\n{stderr}")]
    LinkFailed { code: Option<i32>, stderr: String },
}

pub fn link_executable(obj_path: &Path, out_path: &Path) -> Result<(), LinkError> {
    let runtime_lib = find_or_build_runtime_lib()?;

    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }

    #[cfg(target_os = "windows")]
    {
        link_windows_msvc(obj_path, &runtime_lib, out_path)
    }

    #[cfg(not(target_os = "windows"))]
    {
        link_unix(obj_path, &runtime_lib, out_path)
    }
}

#[cfg(target_os = "windows")]
fn link_windows_msvc(obj_path: &Path, runtime_lib: &Path, out_path: &Path) -> Result<(), LinkError> {
    let mut cmd = if let Some(tool) = cc::windows_registry::find_tool("x86_64-pc-windows-msvc", "link.exe") {
        tool.to_command()
    } else {
        Command::new("link.exe")
    };

    let out_arg = format!("/OUT:{}", out_path.display());
    cmd.arg("/NOLOGO")
        .arg("/SUBSYSTEM:CONSOLE")
        .arg(out_arg)
        .arg(obj_path)
        .arg(runtime_lib)
        .arg("kernel32.lib")
        .arg("ntdll.lib")
        .arg("userenv.lib")
        .arg("ws2_32.lib")
        .arg("dbghelp.lib")
        .arg("/DEFAULTLIB:msvcrt");

    let output = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            LinkError::LinkerNotFound(
                "MSVC link.exe was not found. Install Visual Studio Build Tools (C++ workload).".to_string(),
            )
        } else {
            LinkError::Io(e)
        }
    })?;

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(LinkError::LinkFailed {
            code: output.status.code(),
            stderr: format!("{stdout}{stderr}"),
        });
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn link_unix(obj_path: &Path, runtime_lib: &Path, out_path: &Path) -> Result<(), LinkError> {
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut cmd = Command::new(&cc);
    cmd.arg(obj_path)
        .arg(runtime_lib)
        .arg("-o")
        .arg(out_path);

    #[cfg(target_os = "linux")]
    cmd.args(["-lpthread", "-ldl", "-lm"]);

    let output = cmd.output()?;
    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(LinkError::LinkFailed {
            code: output.status.code(),
            stderr: format!("{stdout}{stderr}"),
        });
    }
    Ok(())
}

fn runtime_lib_filename() -> &'static str {
    if cfg!(target_os = "windows") {
        "arara_runtime.lib"
    } else {
        "libarara_runtime.a"
    }
}

fn find_or_build_runtime_lib() -> Result<PathBuf, LinkError> {
    let filename = runtime_lib_filename();
    let mut candidates = Vec::new();

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(filename));
        if let Some(parent) = dir.parent() {
            // Handles `cargo test` executables in `target/<profile>/deps/`
            candidates.push(parent.join(filename));
        }
    }

    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent());
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };

    if let Some(root) = workspace_root {
        candidates.push(root.join("target").join(profile).join(filename));
        candidates.push(root.join("target").join("debug").join(filename));
        candidates.push(root.join("target").join("release").join(filename));
    }

    for path in &candidates {
        if path.is_file() {
            return Ok(path.clone());
        }
    }

    // If running in the source workspace and runtime hasn't been built yet, build it now.
    if let Some(root) = workspace_root {
        let mut cmd = Command::new("cargo");
        cmd.arg("build")
            .arg("-p")
            .arg("arara_runtime")
            .current_dir(root);
        if !cfg!(debug_assertions) {
            cmd.arg("--release");
        }
        if let Ok(st) = cmd.status()
            && st.success()
        {
            let built = root.join("target").join(profile).join(filename);
            if built.is_file() {
                return Ok(built);
            }
        }
    }

    Err(LinkError::RuntimeNotFound(format!(
        "searched: {}",
        candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    )))
}
