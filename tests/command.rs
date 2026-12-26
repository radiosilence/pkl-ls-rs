//! `pkls check` and `pkls fmt`, run as from a shell.

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use tempfile::TempDir;

const WRONG: &str = "foo: Int = \"é\"; bar: String = 1\n";
const WARNING: &str = "import \"gone.pkl\"\n\nfoo = gone\n";

fn folder(files: &[(&str, &str)]) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = folder.path().join("here").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

/// Runs the program in a folder, and returns its exit code, its output and its errors.
fn run(folder: &TempDir, arguments: &[&str], input: &str) -> (i32, String, String) {
    let mut process = Command::new(env!("CARGO_BIN_EXE_pkls"))
        .args(arguments)
        .current_dir(folder.path().join("here"))
        .env("HOME", folder.path())
        .env("XDG_CACHE_HOME", folder.path().join("cache"))
        .env("PATH", folder.path().join("bin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = process.stdin.take().unwrap();
    pipe.write_all(input.as_bytes()).unwrap();
    drop(pipe);
    let output = process.wait_with_output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    let code = output.status.code().unwrap();
    (code, text(output.stdout), text(output.stderr))
}

fn read(folder: &TempDir, name: impl AsRef<Path>) -> String {
    fs::read_to_string(folder.path().join("here").join(name)).unwrap()
}

#[test]
fn problems_are_reported_where_they_are() {
    let folder = folder(&[
        ("a.pkl", "foo = 1\n"),
        ("b/wrong.pkl", WRONG),
        (".gitignore", "ignored.pkl\n"),
        ("ignored.pkl", WRONG),
    ]);
    let expected = "b/wrong.pkl:1:12: error: Type mismatch.\n  Required: Int\n  Actual: \"é\"\n\
                    b/wrong.pkl:1:31: error: Type mismatch.\n  Required: String\n  Actual: Int\n";
    let summary = "2 errors, 0 warnings and 0 hints in 2 modules\n";
    assert_eq!(
        run(&folder, &["check"], ""),
        (1, expected.into(), summary.into())
    );
    let (code, output, _) = run(&folder, &["check", "a.pkl"], "");
    assert_eq!((code, output.as_str()), (0, ""));
    // What is named is meant, whoever ignores it.
    assert_eq!(run(&folder, &["check", "ignored.pkl"], "").0, 1);
}

#[test]
fn warnings_count_only_if_asked_to() {
    let folder = folder(&[("a.pkl", WARNING)]);
    let (code, output, _) = run(&folder, &["check"], "");
    assert!(output.starts_with("a.pkl:1:8: warning: "), "{output}");
    assert_eq!(code, 0);
    assert_eq!(run(&folder, &["check", "--strict"], "").0, 1);
}

#[test]
fn an_annotation_is_one_line() {
    let folder = folder(&[("a,b.pkl", WRONG)]);
    let (_, output, _) = run(&folder, &["check", "--annotate"], "");
    let expected = "::error file=a%2Cb.pkl,line=1,col=12::\
                    Type mismatch.%0ARequired: Int%0AActual: \"é\"\n";
    assert!(output.starts_with(expected), "{output}");
    assert_eq!(output.lines().count(), 2);
}

#[test]
fn a_project_that_is_not_synced_is_named() {
    let folder = folder(&[
        ("PklProject", "amends \"pkl:Project\"\n"),
        ("a.pkl", "foo = 1\n"),
    ]);
    let (code, _, errors) = run(&folder, &["check"], "");
    assert_eq!(code, 0);
    assert!(errors.starts_with("PklProject is not synced"), "{errors}");
    // There is no `pkl` in this test.
    let (code, _, errors) = run(&folder, &["check", "--sync"], "");
    assert_eq!(code, 2);
    assert!(errors.contains("no `pkl` on the PATH"), "{errors}");
}

#[test]
fn what_does_not_exist_is_no_success() {
    let folder = folder(&[("a.pkl", "")]);
    for command in ["check", "fmt"] {
        let (code, _, errors) = run(&folder, &[command, "b.pkl"], "");
        assert_eq!(
            (code, errors.as_str()),
            (2, "pkls: b.pkl does not exist\n"),
            "{command}"
        );
    }
}

#[test]
fn modules_are_formatted_in_place() {
    let folder = folder(&[
        ("a.pkl", "foo   =   1\n"),
        ("b.pkl", "foo = 1\n"),
        ("c.pkl", "foo = \n"),
    ]);
    let invalid = "c.pkl:1:5: error: ";
    let (code, output, errors) = run(&folder, &["fmt", "--check"], "");
    assert_eq!((code, output.as_str()), (1, "a.pkl\n"));
    assert!(errors.starts_with(invalid), "{errors}");
    assert_eq!(read(&folder, "a.pkl"), "foo   =   1\n");

    let (code, output, _) = run(&folder, &["fmt"], "");
    assert_eq!((code, output.as_str()), (1, "a.pkl\n"));
    assert_eq!(read(&folder, "a.pkl"), "foo = 1\n");
    assert_eq!(read(&folder, "c.pkl"), "foo = \n");
    assert_eq!(run(&folder, &["fmt", "a.pkl", "b.pkl"], "").0, 0);
}

#[test]
fn standard_input_is_formatted_to_standard_output() {
    let folder = folder(&[("a.pkl", "")]);
    let (code, output, _) = run(&folder, &["format", "-"], "foo   =   1");
    assert_eq!((code, output.as_str()), (0, "foo = 1\n"));
    let (code, output, errors) = run(&folder, &["fmt", "-"], "foo = ");
    assert_eq!((code, output.as_str()), (1, ""));
    assert!(errors.starts_with("<stdin>:1:"), "{errors}");
}
