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

//! Reading a program's files from its root directory.

use std::{fs, io, path::Path};

use crate::{SourceFile, file_name};

/// What's found by reading a program's root directory.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct AtomFiles {
    /// Every `.atom` file, sorted by path.
    pub(super) files: Vec<SourceFile>,
    /// The path of each symlink that wasn't followed, such as `/dir/link`, if it
    /// looks like it could have led to `.atom` files.
    pub(super) symlinks: Vec<String>,
}

/// Reads every `.atom` file under `root`, without following symlinks.
pub(super) fn read_atom_files(root: &Path) -> io::Result<AtomFiles> {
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
}
