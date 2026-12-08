use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use arara_codegen::compile_to_object;
use arara_ir::lower_program;
use arara_syntax::{parse_source, render_diagnostic};
use arara_types::check_program;
use thiserror::Error;

use crate::linker::{LinkError, link_executable};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum CompileError {
    #[error("failed to read `{path}`: {source}")]
    ReadSource {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{0}")]
    Diagnostic(String),

    #[error("codegen error: {0}")]
    Codegen(#[from] arara_codegen::CodegenError),

    #[error("linker error: {0}")]
    Link(#[from] LinkError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Default, Clone, Copy)]
pub struct BuildOptions {
    pub emit_ir: bool,
}

pub fn build_file(input: &Path, output: &Path, opts: BuildOptions) -> Result<(), CompileError> {
    let source = std::fs::read_to_string(input).map_err(|source| CompileError::ReadSource {
        path: input.to_path_buf(),
        source,
    })?;
    let filename = input.to_string_lossy();
    build_source(&filename, &source, output, opts)
}

pub fn build_source(
    filename: &str,
    source: &str,
    output: &Path,
    opts: BuildOptions,
) -> Result<(), CompileError> {
    let program = parse_source(source).map_err(|errs| {
        let rendered = errs
            .iter()
            .map(|err| {
                render_diagnostic(filename, source, err.span(), err.message(), err.label())
            })
            .collect::<Vec<_>>()
            .join("\n");
        CompileError::Diagnostic(rendered)
    })?;

    let typed = check_program(&program).map_err(|errs| {
        let rendered = errs
            .iter()
            .map(|err| render_diagnostic(filename, source, err.span, &err.message, &err.label))
            .collect::<Vec<_>>()
            .join("\n");
        CompileError::Diagnostic(rendered)
    })?;

    let ir = lower_program(&typed);
    if opts.emit_ir {
        eprintln!("--- AraraIR ---\n{ir}");
    }

    let module_name = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("arara_module");
    let obj_bytes = compile_to_object(module_name, &ir)?;

    let obj_guard = TempFileGuard::new(unique_temp_path("obj"));
    std::fs::write(obj_guard.path(), obj_bytes)?;
    link_executable(obj_guard.path(), output)?;

    Ok(())
}

pub fn default_output_path(input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("a");
    let mut out = input.with_file_name(stem);
    if cfg!(target_os = "windows") {
        out.set_extension("exe");
    }
    out
}

pub fn unique_temp_path(ext: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("arara_{pid}_{id}.{ext}"))
}

pub struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
