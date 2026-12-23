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

//! Errors found in a program, and how they're shown.

use std::{io, ops::Range};

use ariadne::{Color, Config, IndexType, Label, Report, ReportKind, Source};

use crate::{SourceFile, syntax};

/// An error found in a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// The name of the file it's in, such as `/dir/other` or `stdlib/bool`.
    pub file: String,
    /// The range of bytes in the file's source that it's about, or `None` if
    /// it's about the whole file, which might not exist.
    pub span: Option<Range<usize>>,
    pub message: String,
}

impl Diagnostic {
    /// Writes the error to `out`, showing where it is in its file's source,
    /// which is one of `files` or part of the standard library. With `color`,
    /// it's coloured with ANSI escape codes.
    pub fn write(
        &self,
        files: &[SourceFile],
        color: bool,
        mut out: impl io::Write,
    ) -> io::Result<()> {
        let Some(span) = self.span.clone() else {
            return writeln!(out, "error in {}: {}", self.file, self.message);
        };
        let file = self.file.as_str();
        Report::build(ReportKind::Error, (file, span.clone()))
            .with_config(
                Config::new()
                    .with_index_type(IndexType::Byte)
                    .with_color(color),
            )
            .with_message(&self.message)
            .with_label(
                Label::new((file, span))
                    .with_message("here")
                    .with_color(Color::Red),
            )
            .finish()
            .write((file, Source::from(file_source(files, file))), out)
    }

    /// The error as it's shown, without colour.
    pub fn render(&self, files: &[SourceFile]) -> String {
        let mut out = vec![];
        self.write(files, false, &mut out)
            .expect("can write to a buffer");
        String::from_utf8(out).expect("reports are UTF-8")
    }
}

/// The source of the file named `file`, which is one of `files` or part of
/// the standard library.
fn file_source<'a>(files: &'a [SourceFile], file: &str) -> &'a str {
    files
        .iter()
        .find(|source| source.name() == file)
        .map(|source| source.src.as_str())
        .or_else(|| syntax::stdlib_source(file))
        .expect("errors with a span are in files that exist")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check, ir::IntWidth};

    fn main_file(src: &str) -> Vec<SourceFile> {
        vec![SourceFile {
            path: vec!["main".to_string()],
            src: src.to_string(),
        }]
    }

    /// Renders the first error found in `src`, which is `/main`.
    fn render(src: &str) -> String {
        let files = main_file(src);
        let errs = check(&files, IntWidth::Bits64).expect_err("source should have an error");
        errs[0].render(&files)
    }

    #[test]
    fn reports_show_the_location_of_a_check_error() {
        let output = render(
            "
            fn main() -> Int {
                return true
            }
        ",
        );
        assert!(output.contains("/main:3:24"));
        assert!(output.contains("here"));
    }

    #[test]
    fn reports_show_the_location_of_an_error() {
        let output = render("let x = )");
        assert!(output.contains("/main:1:9"));
        assert!(output.contains("here"));
    }

    #[test]
    fn reports_count_columns_after_non_ascii_text() {
        let output = render("/* é 日本語 */ let x = )");
        assert!(output.contains("/main:1:21"));
    }

    #[test]
    fn reports_show_errors_at_the_end_of_the_source() {
        let output = render("let x =");
        assert!(output.contains("/main:1:8"));
        assert!(output.contains("here"));
    }

    #[test]
    fn reports_without_a_span_name_the_file() {
        let output = render("let x = 1");
        assert_eq!(output, "error in /main: expected `fn main() -> Int`\n");
    }

    #[test]
    fn reports_without_color_have_no_escape_codes() {
        assert!(!render("let x = )").contains('\u{1b}'));
    }

    #[test]
    fn file_sources_are_found_in_files_and_the_standard_library() {
        let files = [SourceFile {
            path: vec!["dir".to_string(), "other".to_string()],
            src: "x".to_string(),
        }];
        assert_eq!(file_source(&files, "/dir/other"), "x");
        assert!(file_source(&files, "stdlib/bool").contains("primitive"));
    }
}
