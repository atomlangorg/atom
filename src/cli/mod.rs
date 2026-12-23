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

mod build;
mod files;

use std::{fmt, path::PathBuf, process::ExitCode};

use clap::{Parser, Subcommand};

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

/// Runs the `atom` command with the arguments it was run with.
pub fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Run { dir } => build::run(&dir),
        Command::Build { dir, output } => {
            let output = output.unwrap_or_else(|| build::default_output(&dir));
            build::build(&dir, &output).map(|()| {
                println!("built {}", output.display());
                ExitCode::SUCCESS
            })
        }
        Command::Check { dir } => build::host_machine()
            .and_then(|machine| build::load(&dir, &machine).map(|_| ExitCode::SUCCESS)),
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

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_cli_is_valid() {
        Cli::command().debug_assert();
    }
}
