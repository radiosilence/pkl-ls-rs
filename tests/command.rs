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
    run_in(folder, "", arguments, input)
}

fn run_in(
    folder: &TempDir,
    directory: &str,
    arguments: &[&str],
    input: &str,
) -> (i32, String, String) {
    let mut process = Command::new(env!("CARGO_BIN_EXE_pkls"))
        .args(arguments)
        .current_dir(folder.path().join("here").join(directory))
        .env("GITHUB_WORKSPACE", folder.path().join("here"))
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
fn an_annotation_names_its_file_from_the_root_of_the_repository() {
    let folder = folder(&[("sub/a.pkl", WRONG)]);
    let (_, output, _) = run_in(&folder, "sub", &["check", "--annotate"], "");
    let expected = "::error file=sub/a.pkl,line=1,";
    assert!(output.starts_with(expected), "{output}");
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let folder = folder(&[("a.pkl", "")]);
    fs::write(folder.path().join("here/a.pkl"), b"foo = \"\xff\"").unwrap();
    let (code, output, _) = run(&folder, &["check"], "");
    assert_eq!(
        (code, output.as_str()),
        (1, "a.pkl:1:1: error: It cannot be read.\n")
    );
}

#[test]
fn a_repository_can_have_its_own_standard_library() {
    let base = concat!(include_str!("../stdlib/base.pkl"), "\nclass Added\n");
    let folder = folder(&[
        (".git/HEAD", ""),
        ("stdlib/base.pkl", base),
        ("stdlib/a.pkl", "foo: Added = new {}\n"),
        ("b/b.pkl", "foo: Added = new {}\n"),
    ]);
    for path in ["b", "b/b.pkl", "stdlib/a.pkl"] {
        let (code, output, _) = run(&folder, &["check", path], "");
        assert_eq!((code, output.as_str()), (0, ""), "{path}");
    }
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
    // There is no `pkl` in this test, and no need for it without a project.
    let without = self::folder(&[("a.pkl", "foo = 1\n")]);
    assert_eq!(run(&without, &["check", "--sync"], "").0, 0);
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

#[test]
fn shells_can_complete_the_commands() {
    let folder = folder(&[("a.pkl", "")]);
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let (code, output, _) = run(&folder, &["completions", shell], "");
        assert_eq!(code, 0, "{shell}");
        for name in ["check", "fmt", "annotate", "grammar-version"] {
            assert!(output.contains(name), "{shell}: {name}");
        }
    }
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    /// Describes projects as `pkl` does those without dependencies.
    const PKL: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin
case "$1" in
  project)
    shift 4
    for directory in "$@"; do
      echo '{"schemaVersion":1,"resolvedDependencies":{}}' > "$directory/PklProject.deps.json"
    done ;;
  eval)
    shift 7
    for file in "$@"; do
      all="$all${all:+,}{\"file\":\"file://$file\",\"declaredDependencies\":{}}"
    done
    echo "$all" ;;
esac
"#;

    fn add_program(folder: &TempDir, path: &str, script: &str) {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_path_through_a_link_leads_where_the_system_says() {
        let folder = folder(&[("a.pkl", "foo   =   1\n"), ("../other/deep/b.pkl", "")]);
        let other = folder.path().join("other");
        fs::write(other.join("a.pkl"), "bar   =   1\n").unwrap();
        symlink(other.join("deep"), folder.path().join("here/link")).unwrap();
        assert_eq!(run(&folder, &["fmt", "link/../a.pkl"], "").0, 0);
        assert_eq!(read(&folder, "a.pkl"), "foo   =   1\n");
        assert_eq!(read(&folder, "../other/a.pkl"), "bar = 1\n");
    }

    /// Projects are found synced from wherever that was done, and what was learnt last counts.
    #[test]
    fn a_project_is_synced_for_every_folder() {
        const PROJECT: &str = "amends \"pkl:Project\"\n";
        let folder = folder(&[("in/PklProject", PROJECT), ("in/a.pkl", "foo = 1\n")]);
        add_program(&folder, "bin/pkl", PKL);
        let is_synced = |directory: &str| {
            let (code, _, errors) = run_in(&folder, directory, &["check"], "");
            assert_eq!(code, 0, "{errors}");
            !errors.contains("not synced")
        };
        assert!(!is_synced("in"));
        for (synced, text) in [("in", "// 1\n"), ("", "// 2\n"), ("in", "// 3\n")] {
            let file = folder.path().join("here/in/PklProject");
            fs::write(file, format!("{PROJECT}{text}")).unwrap();
            let (code, _, errors) = run_in(&folder, synced, &["check", "--sync"], "");
            assert_eq!(code, 0, "{errors}");
            assert!(is_synced("in") && is_synced(""), "{synced}: {text}");
        }
    }

    #[test]
    fn hk_is_not_run_from_the_repository() {
        let folder = folder(&[
            (".git/HEAD", ""),
            // What claims to be a repository does not hide the one around it.
            ("src/.hg/x", ""),
            ("src/a.pkl", "import \"hk:/x.pkl\"\n"),
        ]);
        let runs = folder.path().join("runs");
        let script = format!("#!/bin/sh\necho >> '{}'\n", runs.display());
        add_program(&folder, "here/bin/hk", &script);
        symlink("here/bin", folder.path().join("bin")).unwrap();
        for path in [".", "src", "src/a.pkl"] {
            run(&folder, &["check", path], "");
            assert!(!runs.exists(), "{path}");
        }
    }

    /// The home directory is around the user's programs, and is no repository's.
    #[test]
    fn hk_is_run_from_the_home_directory() {
        let folder = folder(&[("a.pkl", "import \"hk:/x.pkl\"\n")]);
        let runs = folder.path().join("runs");
        let script = format!("#!/bin/sh\necho >> '{}'\n", runs.display());
        add_program(&folder, "bin/hk", &script);
        for path in ["here", "."] {
            run_in(&folder, "..", &["check", path], "");
            assert!(runs.exists(), "{path}");
            fs::remove_file(&runs).unwrap();
        }
    }
}
