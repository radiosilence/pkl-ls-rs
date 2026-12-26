//! External readers, which are processes. Here it is this very test program that is one.

use std::{
    fs::{OpenOptions, Permissions},
    io::{Write, stdin},
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::client::{Client, Setup};

/// Runs as an external reader when a test starts it as one. Its answers go where the output of
/// tests does not.
#[test]
#[ignore = "other tests start this"]
fn serve() {
    let served = std::env::var("SERVED").expect("this is started by a test");
    let mut output = OpenOptions::new().write(true).open("/dev/fd/3").unwrap();
    let mut input = stdin().lock();
    while let Ok((code, question)) = rmp_serde::from_read::<_, (u8, Value)>(&mut input) {
        let uri = question["uri"].as_str().unwrap_or_default();
        let answer = match code {
            0x28 if uri == format!("{served}:/dog.pkl") => json!({ "contents": DOG }),
            0x28 if uri.ends_with("/slow.pkl") => {
                std::thread::sleep(Duration::from_secs(5));
                json!({ "contents": DOG })
            }
            0x28 if uri.ends_with("/crash.pkl") => std::process::exit(1),
            0x28 => json!({ "error": "there is no such module" }),
            0x2C => json!({ "pathElements": [{ "name": "dog.pkl", "isDirectory": false }] }),
            0x2E if question["scheme"] == *served => json!({ "spec": {
                "scheme": served,
                "hasHierarchicalUris": true,
                "isGlobbable": true,
                "isLocal": true,
            }}),
            0x2E | 0x30 => json!({}),
            0x32 => return,
            code => panic!("nobody sends {code:#x}"),
        };
        let mut answer = answer;
        answer["requestId"] = question["requestId"].clone();
        answer["evaluatorId"] = question["evaluatorId"].clone();
        let message = rmp_serde::to_vec_named(&(code + 1, answer)).unwrap();
        if output.write_all(&message).is_err() {
            return;
        }
    }
}

const DOG: &str = "/// It barks.\nsound: String = \"woof\"\n";
const MAIN: &str = "import \"animals:/dog.pkl\"\n\nfoo = dog.sound\n";

/// How to start this program as a reader for a scheme.
fn reader(served: &str) -> Value {
    let script = "SERVED=\"$1\" exec \"$0\" readers::serve --exact --ignored --nocapture \
                  3>&1 >/dev/null";
    let program = std::env::current_exe().unwrap();
    json!({ "executable": "/bin/sh", "arguments": ["-c", script, program, served] })
}

fn start(readers: Value) -> Client {
    let setup = Setup {
        settings: json!({ "pkl.externalModuleReaders": readers }),
        options: json!({ "extendedClientCapabilities": {} }),
        ..Setup::default()
    };
    setup.start()
}

#[test]
fn a_module_of_a_reader_is_like_any_other() {
    let mut client = start(json!({ "animals": reader("animals") }));
    let main = client.open("main.pkl", MAIN);
    assert_eq!(client.problems(&main), [""; 0]);
    let links = client.at("textDocument/definition", &main, 2, 12);
    let uri = &links[0]["targetUri"];
    assert_eq!(uri, "pkl-lsp://external_reader/animals%3A%2Fdog.pkl.pkl");
    let text = client.request("pkl/fileContents", json!({ "uri": uri }));
    assert_eq!(text, DOG);
    let hover = client.at("textDocument/hover", &main, 2, 12);
    assert!(hover.to_string().contains("It barks."), "{hover}");
}

#[test]
fn hk_reads_its_modules_where_it_is_installed() {
    let setup = || Setup {
        options: json!({ "extendedClientCapabilities": {} }),
        ..Setup::default()
    };
    let main = "import \"hk:/dog.pkl\"\n\nfoo = dog.sound\n";
    let mut client = setup().start();
    let without = client.open("main.pkl", main);
    client.expect_problems(&without, &["Cannot resolve import."]);

    let setup = setup();
    let starts = setup.folder.path().join("starts");
    let script = format!(
        "#!/bin/sh\n[ \"$*\" = read ] || exit 1\npwd -P >> '{}'\nSERVED=hk exec '{}' \
         readers::serve --exact --ignored --nocapture 3>&1 >/dev/null\n",
        starts.display(),
        std::env::current_exe().unwrap().display(),
    );
    add_program(&setup.path.join("hk"), &script);
    let mut client = setup.start();
    let other = client.open("other.pkl", "foo: Int = \"\"\nbar = import(\"\")\n");
    client.at("textDocument/completion", &other, 1, 14);
    assert!(!client.problems(&other).is_empty());
    assert!(!starts.exists(), "nothing needed it yet");
    let with = client.open("main.pkl", main);
    client.expect_problems(&with, &[]);
    let hover = client.at("textDocument/hover", &with, 2, 12);
    assert!(hover.to_string().contains("It barks."), "{hover}");
    // A version manager would look there for which hk to run.
    let home = starts.parent().unwrap().canonicalize().unwrap();
    let directory = std::fs::read_to_string(&starts).unwrap();
    assert_eq!(directory.trim_end(), home.to_str().unwrap());

    // What is declared comes first.
    client.settings = json!({ "pkl.externalModuleReaders": { "hk": reader("other") } });
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": null }),
    );
    client.expect_problems(&with, &["Cannot resolve import."]);
}

/// A repository could bring one, and then run anything as soon as it is opened.
#[test]
fn hk_is_not_run_from_the_repository_that_is_open() {
    // The folder that is open need not be all of the repository.
    for (repository, bin) in [("workspace", "workspace/bin"), (".", "bin")] {
        let mut setup = Setup {
            options: json!({ "extendedClientCapabilities": {} }),
            ..Setup::default()
        };
        let folder = setup.folder.path();
        let runs = folder.join("runs");
        let script = format!("#!/bin/sh\necho >> '{}'\n", runs.display());
        std::fs::create_dir_all(folder.join(repository).join(".git")).unwrap();
        setup.path = folder.join(bin);
        add_program(&setup.path.join("hk"), &script);
        let mut client = setup.start();
        let main = client.open("main.pkl", "import \"hk:/dog.pkl\"\n\nfoo = dog.sound\n");
        client.expect_problems(&main, &["Cannot resolve import."]);
        assert!(!runs.exists(), "{bin}");
    }
}

/// Nor is it if only a file of the repository is open.
#[test]
fn hk_is_not_run_from_around_a_document() {
    let mut setup = Setup {
        options: json!({ "extendedClientCapabilities": {} }),
        ..Setup::default()
    };
    let repository = setup.folder.path().join("elsewhere");
    let runs = setup.folder.path().join("runs");
    std::fs::create_dir_all(repository.join(".git")).unwrap();
    setup.path = repository.join("bin");
    let script = format!("#!/bin/sh\necho >> '{}'\n", runs.display());
    add_program(&setup.path.join("hk"), &script);
    let mut client = setup.start();
    let main = client.uri("main.pkl").replace("/workspace/", "/elsewhere/");
    client.open_uri(&main, "import \"hk:/dog.pkl\"\n\nfoo = dog\n");
    client.expect_problems(&main, &["Cannot resolve import."]);
    assert!(!runs.exists());
}

#[test]
fn an_hk_that_is_too_old_is_reported() {
    let setup = Setup {
        options: json!({ "extendedClientCapabilities": {} }),
        ..Setup::default()
    };
    add_program(&setup.path.join("hk"), "#!/bin/sh\nexit 2\n");
    let mut client = setup.start();
    client.open("main.pkl", "import \"hk:/dog.pkl\"\n\nfoo = dog\n");
    let message = client.expect("window/showMessage");
    let message = message["params"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("The installed hk cannot read modules"),
        "{message}"
    );
}

/// As one that is downloaded with a whole repository is.
#[test]
fn nothing_else_waits_for_a_module_that_takes_long() {
    let mut client = start(json!({ "animals": reader("animals") }));
    let text = "import \"animals:/slow.pkl\"\nimport \"animals:/dog.pkl\"\n\n\
                foo = dog.sound\nbar: Int = slow.sound\n";
    let begun = Instant::now();
    let main = client.open("main.pkl", text);
    let hover = client.at("textDocument/hover", &main, 3, 12);
    assert!(hover.to_string().contains("It barks."), "{hover}");
    assert!(
        begun.elapsed() < Duration::from_secs(5),
        "{:?}",
        begun.elapsed()
    );
    // It is not reported as missing, and is used once it is there.
    let problems = loop {
        let problems = client.problems(&main);
        if !problems.is_empty() {
            break problems;
        }
    };
    assert!(problems[0].starts_with("Type mismatch."), "{problems:?}");
}

fn add_program(path: &Path, script: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn what_a_reader_has_is_offered() {
    let mut client = start(json!({ "animals": reader("animals") }));
    let main = client.open("main.pkl", "import \"animals:/\"\n");
    let offered = client.at("textDocument/completion", &main, 0, 17);
    assert!(offered.to_string().contains("dog.pkl"), "{offered}");
}

#[test]
fn a_reader_that_does_not_work_is_reported() {
    let command = |executable: &str, arguments: Value| json!({ "gone": { "executable": executable, "arguments": arguments } });
    let is_none = "The executable isn't an external reader: ";
    for (readers, expected) in [
        (
            command("/nowhere/reader", json!([])),
            "The executable can't be started: ",
        ),
        (command(" ", json!([])), "The executable is empty."),
        (command("/bin/echo", json!(["hello"])), is_none),
        (command("/usr/bin/true", json!([])), is_none),
        (
            json!({ "gone": reader("other") }),
            "This reader does not support the scheme \"gone\".",
        ),
    ] {
        let mut client = start(readers);
        let message = client.expect("window/showMessage");
        let message = message["params"]["message"].as_str().unwrap();
        let expected = format!("Invalid external module reader for scheme \"gone\". {expected}");
        assert!(message.starts_with(&expected), "{message}");
    }
}

#[test]
fn a_reader_that_will_not_stop_is_not_started_for_every_module() {
    let folder = tempfile::tempdir().unwrap();
    let starts = folder.path().join("starts");
    let script = "echo >> \"$0\"; exec >&-; exec sleep 30";
    let mut client = start(json!({
        "gone": { "executable": "/bin/sh", "arguments": ["-c", script, starts] },
    }));
    let text = "a = import(\"gone:/a\")\nb = import(\"gone:/b\")\nc = import(\"gone:/c\")\n";
    let main = client.open("main.pkl", text);
    client.expect_problems(&main, &["Cannot resolve import."; 3]);
    assert_eq!(std::fs::read_to_string(starts).unwrap().lines().count(), 1);
}

#[test]
fn a_reader_that_crashed_is_started_again_later() {
    let mut client = start(json!({ "animals": reader("animals") }));
    let crash = client.open("crash.pkl", "foo = import(\"animals:/crash.pkl\")");
    client.expect_problems(&crash, &["Cannot resolve import."]);
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": crash } }),
    );
    std::thread::sleep(Duration::from_millis(2100));
    let main = client.open("main.pkl", MAIN);
    client.expect_problems(&main, &[]);
}

#[test]
fn readers_are_started_anew_when_the_settings_change() {
    let mut client = start(json!({ "animals": reader("other") }));
    let main = client.open("main.pkl", MAIN);
    client.expect_problems(&main, &["Cannot resolve import."]);
    client.settings = json!({ "pkl.externalModuleReaders": { "animals": reader("animals") } });
    client.notify(
        "workspace/didChangeConfiguration",
        json!({ "settings": null }),
    );
    client.expect_problems(&main, &[]);
}
