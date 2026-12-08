use std::path::PathBuf;
use std::process::{Command, ExitCode};

use arara_cli::driver::{
    BuildOptions, TempFileGuard, build_file, default_output_path, unique_temp_path,
};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "arara", version, about = "The AraraLang compiler")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Compile an AraraLang source file into a native executable
    Build {
        /// Path to the .arara source file
        input: PathBuf,

        /// Output executable path
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Print lowered AraraIR to stderr
        #[arg(long)]
        emit_ir: bool,
    },

    /// Compile and run an AraraLang source file
    Run {
        /// Path to the .arara source file
        input: PathBuf,

        /// Print lowered AraraIR to stderr
        #[arg(long)]
        emit_ir: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Commands::Build {
            input,
            output,
            emit_ir,
        } => {
            let out_path = output.unwrap_or_else(|| default_output_path(&input));
            match build_file(&input, &out_path, BuildOptions { emit_ir }) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("{err}");
                    ExitCode::FAILURE
                }
            }
        }
        Commands::Run { input, emit_ir } => {
            let exe_ext = if cfg!(target_os = "windows") {
                "exe"
            } else {
                "out"
            };
            let exe_guard = TempFileGuard::new(unique_temp_path(exe_ext));
            if let Err(err) = build_file(&input, exe_guard.path(), BuildOptions { emit_ir }) {
                eprintln!("{err}");
                return ExitCode::FAILURE;
            }

            match Command::new(exe_guard.path()).status() {
                Ok(status) => {
                    if status.success() {
                        ExitCode::SUCCESS
                    } else {
                        let code = status.code().unwrap_or(1).clamp(1, 255) as u8;
                        ExitCode::from(code)
                    }
                }
                Err(err) => {
                    eprintln!("failed to run compiled binary: {err}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
