/*
 * Copyright 2026 George Elsham
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! The `atom` command, which checks, builds and runs programs.

use std::{
    env, fmt, fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process::{self, ExitCode},
};

use atom::{SourceFile, codegen, file_name, ir};
use clap::{Parser, Subcommand};
use inkwell::{context::Context, targets::TargetMachine};

/// Checks, builds and runs programs written in Atom.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Builds a program and runs it, exiting with the code it exits with.
    Run {
        /// The program's root directory, which has `main.atom` in it.
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Builds a program into an executable.
    Build {
        /// The program's root directory, which has `main.atom` in it.
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Where to write the executable. By default, it's written to an
        /// `output` directory in the program's root directory, named after
        /// the root directory.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Checks a program for errors, without building it.
    Check {
        /// The program's root directory, which has `main.atom` in it.
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Run { dir } => run(&dir),
        Command::Build { dir, output } => {
            let output = output.unwrap_or_else(|| default_output(&dir));
            build(&dir, &output).map(|()| {
                println!("built {}", output.display());
                ExitCode::SUCCESS
            })
        }
        Command::Check { dir } => {
            host_machine().and_then(|machine| load(&dir, &machine).map(|_| ExitCode::SUCCESS))
        }
    };
    result.unwrap_or(ExitCode::FAILURE)
}

/// An error that's already been reported.
struct Failed;

/// Reports `err`, which isn't about a particular place in a program.
fn fail(err: impl fmt::Display) -> Failed {
    eprintln!("error: {err}");
    Failed
}

/// Builds the program in `dir` into a temporary directory, and runs it.
fn run(dir: &Path) -> Result<ExitCode, Failed> {
    let temp = env::temp_dir().join(format!("atom-run-{}", process::id()));
    let executable = temp.join(format!("main{}", env::consts::EXE_SUFFIX));
    let status = build(dir, &executable).and_then(|()| {
        process::Command::new(&executable)
            .status()
            .map_err(|err| fail(format!("couldn't run {}: {err}", executable.display())))
    });
    // The executable is only needed to run it once, so failing to remove it
    // doesn't matter.
    let _ = fs::remove_dir_all(&temp);
    let status = status?;

    match status.code() {
        // Only the low 8 bits of a code reach the parent process on Unix, so
        // codes are passed on the same way everywhere.
        Some(code) => Ok(ExitCode::from(code as u8)),
        None => {
            // A process only has no code on Unix, when a signal stopped it,
            // such as `SIGABRT` when arithmetic overflows. Shells exit with
            // 128 more than the signal's number when that happens.
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(signal) = status.signal() {
                    eprintln!("error: the program was stopped by signal {signal}");
                    return Ok(ExitCode::from(128u8.wrapping_add(signal as u8)));
                }
            }
            Err(fail(format!("the program stopped with {status}")))
        }
    }
}

/// Where `atom build` writes the executable for the program in `dir` if
/// it's not told where: in `dir`'s `output` directory, named after `dir`.
fn default_output(dir: &Path) -> PathBuf {
    let name = dir
        .canonicalize()
        .ok()
        .and_then(|dir| {
            dir.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "main".to_string());
    dir.join("output")
        .join(format!("{name}{}", env::consts::EXE_SUFFIX))
}

/// Builds the program in `dir` into an executable at `output`.
fn build(dir: &Path, output: &Path) -> Result<(), Failed> {
    let machine = host_machine()?;
    let program = load(dir, &machine)?;
    if output.is_dir() {
        return Err(fail(format!(
            "{} is a directory, so the executable can't be written there",
            output.display()
        )));
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| fail(format!("couldn't create {}: {err}", parent.display())))?;
    }

    let context = Context::create();
    let module = codegen::compile(&context, &program, &machine);
    codegen::optimize(&module, &machine).map_err(fail)?;
    codegen::write_executable(&module, &machine, output).map_err(fail)
}

/// The machine programs are built for, which is the one the compiler is
/// running on.
fn host_machine() -> Result<TargetMachine, Failed> {
    codegen::host_machine().map_err(fail)
}

/// Reads and checks the program in `dir`, for `machine`, since that decides
/// how wide some integers are. Reports every error found.
fn load(dir: &Path, machine: &TargetMachine) -> Result<ir::Program, Failed> {
    if !dir.join("main.atom").is_file() {
        return Err(fail(format!(
            "{} isn't a program's root directory, since it doesn't have `main.atom` in it",
            dir.display()
        )));
    }
    let AtomFiles { files, symlinks } = read_atom_files(dir)
        .map_err(|err| fail(format!("couldn't read {}: {err}", dir.display())))?;
    for symlink in &symlinks {
        eprintln!("warning: `{symlink}` is a symlink, so it won't be read");
    }

    atom::check(&files, codegen::pointer_width(machine)).map_err(|errs| {
        let color = io::stderr().is_terminal();
        for err in errs {
            err.write(&files, color, io::stderr())
                .expect("can write to stderr");
        }
        Failed
    })
}

/// What's found by reading a program's root directory.
#[derive(Debug, PartialEq, Eq)]
struct AtomFiles {
    /// Every `.atom` file, sorted by path.
    files: Vec<SourceFile>,
    /// The path of each symlink that wasn't followed, such as `/dir/link`, if it
    /// looks like it could have led to `.atom` files.
    symlinks: Vec<String>,
}

/// Reads every `.atom` file under `root`, without following symlinks.
fn read_atom_files(root: &Path) -> io::Result<AtomFiles> {
    let segments = |path: &Path| -> Vec<String> {
        path.strip_prefix(root)
            .expect("found under `root`")
            .iter()
            .map(|segment| segment.to_string_lossy().into_owned())
            .collect()
    };
    let is_atom = |path: &Path| path.extension().is_some_and(|ext| ext == "atom");
    let mut files = vec![];
    let mut symlinks = vec![];
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            // A symlink could lead outside `root`, or back into it forever.
            if file_type.is_symlink() {
                if path.is_dir() || is_atom(&path) {
                    symlinks.push(file_name(&segments(&path)));
                }
            } else if file_type.is_dir() {
                dirs.push(path);
            } else if is_atom(&path) {
                files.push(SourceFile {
                    path: segments(&path.with_extension("")),
                    src: fs::read_to_string(&path)?,
                });
            }
        }
    }

    // Sorted so that errors are always reported in the same order.
    files.sort();
    symlinks.sort();
    Ok(AtomFiles { files, symlinks })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn the_cli_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn reading_files_skips_symlinks_and_reports_them() {
        let temp = std::env::temp_dir().join(format!("atom-symlinks-{}", std::process::id()));
        let root = temp.join("root");
        let outside = temp.join("outside");
        fs::create_dir_all(root.join("dir")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("main.atom"), "main").unwrap();
        fs::write(root.join("dir/other.atom"), "other").unwrap();
        fs::write(outside.join("secret.atom"), "secret").unwrap();
        fs::write(outside.join("notes.txt"), "notes").unwrap();
        // A directory and a file that lead outside the root, and a directory
        // that leads back into it, which would never finish if it was followed.
        symlink(&outside, root.join("linked")).unwrap();
        symlink(outside.join("secret.atom"), root.join("linked.atom")).unwrap();
        symlink(&root, root.join("dir/loop")).unwrap();
        // A `.atom` file that no longer exists is still worth reporting.
        symlink(outside.join("gone.atom"), root.join("gone.atom")).unwrap();
        // These couldn't have led to any `.atom` files.
        symlink(outside.join("notes.txt"), root.join("notes.txt")).unwrap();
        symlink(outside.join("gone.txt"), root.join("gone.txt")).unwrap();

        let found = read_atom_files(&root);
        fs::remove_dir_all(&temp).unwrap();

        let files = [(vec!["dir", "other"], "other"), (vec!["main"], "main")]
            .map(|(path, src)| SourceFile {
                path: path.into_iter().map(str::to_string).collect(),
                src: src.to_string(),
            })
            .to_vec();
        let symlinks = ["/dir/loop", "/gone.atom", "/linked", "/linked.atom"]
            .map(str::to_string)
            .to_vec();
        assert_eq!(found.unwrap(), AtomFiles { files, symlinks });
    }

    #[test]
    fn executables_are_named_after_their_directory_by_default() {
        let dir = std::env::temp_dir().join(format!("atom-output-{}", std::process::id()));
        let program = dir.join("hello");
        fs::create_dir_all(&program).unwrap();
        let output = default_output(&program);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            output,
            program
                .join("output")
                .join(format!("hello{}", env::consts::EXE_SUFFIX))
        );
    }
}
