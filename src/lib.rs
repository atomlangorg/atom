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

//! Atom's compiler.
//!
//! The front end, which parses and checks a program, builds for any target,
//! including WebAssembly, and so does `wasm`, which compiles a checked program
//! to a WebAssembly module. Compiling one to machine code needs LLVM, so
//! `codegen` is only built with the `llvm` feature, and the `atom` command, in
//! `cli`, only with the `cli` feature.

#[cfg(feature = "cli")]
pub mod cli;
#[cfg(feature = "llvm")]
pub mod codegen;
pub mod diagnostic;
pub mod ir;
pub mod syntax;
pub mod wasm;

pub use diagnostic::Diagnostic;

/// One of a program's `.atom` files.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourceFile {
    /// The file's path from the program's root directory without `.atom`,
    /// such as `["dir", "other"]` for `dir/other.atom`.
    pub path: Vec<String>,
    pub src: String,
}

impl SourceFile {
    /// The name the file is shown with, such as `/dir/other`.
    pub fn name(&self) -> String {
        file_name(&self.path)
    }
}

/// The name that the file at `path` is shown with, such as `/dir/other`.
pub fn file_name(path: &[String]) -> String {
    format!("/{}", path.join("/"))
}

/// Parses and checks the program made up of `files`, for a computer whose
/// pointers are `pointer_width` wide, which is how wide `IntS` and `IntU` are.
/// The program must have `fn main() -> Int` in `/main`, so it can be run.
///
/// Fails with every error found, in the same order each time for the same
/// files.
pub fn check(
    files: &[SourceFile],
    pointer_width: ir::IntWidth,
) -> Result<ir::Program, Vec<Diagnostic>> {
    let mut parsed = vec![];
    let mut errors = vec![];
    for file in files {
        match syntax::parse(&file.src) {
            Ok(program) => parsed.push(syntax::File {
                path: file.path.clone(),
                program,
            }),
            Err(errs) => errors.extend(errs.into_iter().map(|err| Diagnostic {
                file: file.name(),
                span: Some(err.span().into_range()),
                message: err.to_string(),
            })),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let program = syntax::check(&parsed, pointer_width).map_err(|errs| {
        errs.into_iter()
            .map(|err| Diagnostic {
                file: err.file,
                span: Some(err.span.start..err.span.end),
                message: err.error.to_string(),
            })
            .collect::<Vec<_>>()
    })?;
    if program.main.is_none() {
        return Err(vec![Diagnostic {
            file: file_name(&["main".to_string()]),
            span: None,
            message: "expected `fn main() -> Int`".to_string(),
        }]);
    }
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(files: &[(&str, &str)]) -> Vec<SourceFile> {
        files
            .iter()
            .map(|(path, src)| SourceFile {
                path: path.split('/').map(str::to_string).collect(),
                src: src.to_string(),
            })
            .collect()
    }

    #[test]
    fn file_names_start_at_the_root() {
        let file = &files(&[("dir/other", "")])[0];
        assert_eq!(file.name(), "/dir/other");
    }

    #[test]
    fn checking_finds_parse_errors_in_every_file() {
        let errs = check(
            &files(&[("main", "let x = )"), ("other", "let y = )")]),
            ir::IntWidth::Bits64,
        )
        .expect_err("neither file parses");
        let found: Vec<_> = errs
            .iter()
            .map(|err| (err.file.as_str(), err.span.clone()))
            .collect();
        assert_eq!(found, [("/main", Some(8..9)), ("/other", Some(8..9))]);
    }

    #[test]
    fn checking_finds_type_errors() {
        let src = "
            fn main() -> Int {
                return true
            }
        ";
        let errs = check(&files(&[("main", src)]), ir::IntWidth::Bits64)
            .expect_err("`true` isn't an `Int`");
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].file, "/main");
        assert!(errs[0].span.is_some());
    }

    #[test]
    fn checking_needs_a_main_function() {
        let errs = check(&files(&[("main", "let x = 1")]), ir::IntWidth::Bits64)
            .expect_err("there's no `main`");
        assert_eq!(
            errs,
            [Diagnostic {
                file: "/main".to_string(),
                span: None,
                message: "expected `fn main() -> Int`".to_string(),
            }]
        );
    }

    #[test]
    fn checking_a_program_with_main_succeeds() {
        let src = "
            fn main() -> Int {
                return 0
            }
        ";
        let program = check(&files(&[("main", src)]), ir::IntWidth::Bits64);
        assert!(program.expect("the program is valid").main.is_some());
    }
}
