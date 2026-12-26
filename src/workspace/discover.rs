//! Finding the modules and projects that a folder has.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use regex_lite::Regex;

use super::PROJECT_FILE;

/// The directories that no one writes modules in, whether or not something says to ignore them.
const LEFT_OUT: [&str; 6] = [".git", ".hg", ".jj", ".svn", ".pkl-lsp", "node_modules"];

/// What a repository has at its root.
const REPOSITORY: [&str; 4] = [".git", ".hg", ".jj", ".svn"];

/// The roots of the repositories that a path is in, from the innermost outwards.
pub fn repositories_of(path: &Path) -> impl Iterator<Item = &Path> {
    let is_root = |folder: &&Path| REPOSITORY.iter().any(|name| folder.join(name).exists());
    path.ancestors().filter(is_root)
}

/// What there is to find in the folders of a workspace.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    /// Every file that is a module, `PklProject` files among them.
    pub modules: Vec<PathBuf>,
    /// The directories that are projects.
    pub projects: Vec<PathBuf>,
}

/// Looks for modules everywhere but in what version control ignores and in directories that match
/// one of some patterns, in which `*` stands for part of a name and `**` for any path.
pub fn discover(folders: &[PathBuf], excluded: &[String]) -> Found {
    let excluded: Vec<_> = excluded
        .iter()
        .filter_map(|pattern| pattern_of(pattern))
        .collect();
    let mut found = Found::default();
    for folder in folders {
        let excluded = excluded.clone();
        let root = folder.clone();
        let is_wanted = move |path: &Path| {
            let relative = path.strip_prefix(&root).unwrap_or(path);
            let name = path.file_name().unwrap_or_default();
            relative.as_os_str().is_empty()
                || !LEFT_OUT.iter().any(|left_out| name == *left_out)
                    && ![relative, path].iter().any(|path| {
                        let path = path.to_string_lossy().replace('\\', "/");
                        excluded.iter().any(|pattern| pattern.is_match(&path))
                    })
        };
        let files = WalkBuilder::new(folder)
            .hidden(false)
            .require_git(false)
            .sort_by_file_name(Ord::cmp)
            .filter_entry(move |entry| {
                !entry.file_type().is_some_and(|kind| kind.is_dir()) || is_wanted(entry.path())
            })
            .build();
        for path in files.flatten().map(ignore::DirEntry::into_path) {
            let is_project = path.file_name().is_some_and(|name| name == PROJECT_FILE);
            if !(is_project || path.extension().is_some_and(|it| it == "pkl")) || !path.is_file() {
                continue;
            }
            if let Some(directory) = path.parent().filter(|_| is_project) {
                found.projects.push(directory.to_owned());
            }
            found.modules.push(path);
        }
    }
    // A folder can be inside of another.
    for paths in [&mut found.modules, &mut found.projects] {
        paths.sort();
        paths.dedup();
    }
    found
}

fn pattern_of(pattern: &str) -> Option<Regex> {
    let mut regex = String::from("^");
    let mut rest = pattern.trim_end_matches('/');
    while let Some(at) = rest.find('*') {
        regex.push_str(&regex_lite::escape(&rest[..at]));
        rest = &rest[at + 1..];
        match rest.strip_prefix('*') {
            Some(after) => {
                regex.push_str(".*");
                rest = after;
            }
            None => regex.push_str("[^/]*"),
        }
    }
    regex.push_str(&regex_lite::escape(rest));
    regex.push_str("(/.*)?$");
    Regex::new(&regex).ok()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn modules_are_found_wherever_they_are_written() {
        let folder = tempfile::tempdir().unwrap();
        for file in [
            "a.pkl",
            "PklProject",
            "PklProject.deps.json",
            ".github/ci.pkl",
            ".git/no.pkl",
            "build/no.pkl",
            "lib/PklProject",
            "lib/b.pkl",
            "lib/gen/no.pkl",
            "old/x/no.pkl",
        ] {
            let path = folder.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        fs::write(folder.path().join(".gitignore"), "build\n").unwrap();
        let folders = [folder.path().to_owned(), folder.path().join("lib")];
        let found = discover(&folders, &["**/gen".into(), "o*".into()]);
        let names = |paths: &[PathBuf]| -> Vec<_> {
            let names = paths
                .iter()
                .map(|path| path.strip_prefix(folder.path()).unwrap());
            names
                .map(|name| name.to_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(
            names(&found.modules),
            [
                ".github/ci.pkl",
                "PklProject",
                "a.pkl",
                "lib/PklProject",
                "lib/b.pkl"
            ]
        );
        assert_eq!(names(&found.projects), ["", "lib"]);
    }

    #[test]
    fn a_pattern_leaves_out_all_that_is_below() {
        let is_match = |pattern: &str, path: &str| pattern_of(pattern).unwrap().is_match(path);
        assert!(is_match("a/b", "a/b"));
        assert!(is_match("a/b", "a/b/c"));
        assert!(is_match("*/b", "a/b"));
        assert!(is_match("**/b", "x/a/b"));
        assert!(!is_match("*/b", "x/a/b"));
        assert!(!is_match("a.b", "acb"));
        assert!(!is_match("a/b", "a/bc"));
    }
}
