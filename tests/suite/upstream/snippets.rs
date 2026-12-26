//! Runs the files in `tests/snippets`: each input has the output that is expected of it.
//!
//! Those files are pkl-lsp's own and are never edited. Where this server differs on purpose, the
//! output it should have is in `tests/deviations`, next to a README that says why.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// The files of one kind of snippet.
pub fn directory(kind: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snippets")
        .join(kind)
}

/// Compares what `render` makes of each input with its output, which has the
/// same path with another extension.
pub fn check(kind: &str, render: impl Fn(&Path, &str) -> String) {
    let directory = directory(kind);
    let inputs = files(&directory.join("input"));
    assert!(!inputs.is_empty(), "no {kind} snippets");
    let mut failures = Vec::new();
    for input in &inputs {
        let name = input.strip_prefix(directory.join("input")).unwrap();
        let output = directory.join("output").join(name).with_extension("txt");
        let deviation = deviations(kind).join(name).with_extension("txt");
        let expected =
            fs::read_to_string(deviation).unwrap_or_else(|_| fs::read_to_string(&output).unwrap());
        let actual = render(input, &fs::read_to_string(input).unwrap());
        if actual.trim_end() != expected.trim_end() {
            failures.push(format!(
                "{}\n{}",
                name.display(),
                difference(&expected, &actual)
            ));
        }
    }
    let (failed, all) = (failures.len(), inputs.len());
    assert!(
        failures.is_empty(),
        "{failed} of {all} differ:\n\n{}",
        failures.join("\n")
    );
}

fn deviations(kind: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/deviations")
        .join(kind)
}

/// Every file below a directory, in order.
fn files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(self::files(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// The lines from the first that differs to the last that does.
fn difference(expected: &str, actual: &str) -> String {
    let expected: Vec<_> = expected.trim_end().lines().collect();
    let actual: Vec<_> = actual.trim_end().lines().collect();
    let same = |(a, b): &(&&str, &&str)| a == b;
    let before = expected.iter().zip(&actual).take_while(same).count();
    let after = expected[before..]
        .iter()
        .rev()
        .zip(actual[before..].iter().rev())
        .take_while(same)
        .count();
    let side = |mark: char, lines: &[&str]| -> String {
        lines[before..lines.len() - after]
            .iter()
            .map(|line| format!("  {mark}{line}\n"))
            .collect()
    };
    format!(
        "  line {}\n{}{}",
        before + 1,
        side('-', &expected),
        side('+', &actual)
    )
}

#[test]
fn every_deviation_differs_from_upstream() {
    let deviations = deviations("diagnostics");
    for deviation in files(&deviations) {
        let name = deviation.strip_prefix(&deviations).unwrap();
        let output = directory("diagnostics").join("output").join(name);
        let upstream = fs::read_to_string(&output).unwrap();
        let own = fs::read_to_string(&deviation).unwrap();
        assert_ne!(upstream.trim_end(), own.trim_end(), "{}", name.display());
    }
}

#[test]
fn every_output_has_an_input() {
    for kind in ["diagnostics", "hover", "parser"] {
        let directory = directory(kind);
        for output in files(&directory.join("output")) {
            let name = output.strip_prefix(directory.join("output")).unwrap();
            let input = directory.join("input").join(name).with_extension("pkl");
            assert!(input.exists(), "{} has no input", output.display());
        }
    }
}
