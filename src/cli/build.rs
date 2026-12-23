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

//! Building programs into executables, and running them.

use std::{
    env, fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process::{self, ExitCode},
};

use inkwell::{context::Context, targets::TargetMachine};

use super::{
    Failed, fail,
    files::{AtomFiles, read_atom_files},
};
use crate::{codegen, ir};

/// Builds the program in `dir` into a temporary directory, and runs it.
pub(super) fn run(dir: &Path) -> Result<ExitCode, Failed> {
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
pub(super) fn default_output(dir: &Path) -> PathBuf {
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
pub(super) fn build(dir: &Path, output: &Path) -> Result<(), Failed> {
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
pub(super) fn host_machine() -> Result<TargetMachine, Failed> {
    codegen::host_machine().map_err(fail)
}

/// Reads and checks the program in `dir`, for `machine`, since that decides
/// how wide some integers are. Reports every error found.
pub(super) fn load(dir: &Path, machine: &TargetMachine) -> Result<ir::Program, Failed> {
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

    crate::check(&files, codegen::pointer_width(machine)).map_err(|errs| {
        let color = io::stderr().is_terminal();
        for err in errs {
            err.write(&files, color, io::stderr())
                .expect("can write to stderr");
        }
        Failed
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
