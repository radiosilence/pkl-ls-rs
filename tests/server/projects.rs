//! Projects, which take the `pkl` command. Here it is a script that writes down what it is asked.

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use serde_json::{Value, json};

use crate::client::{Client, Setup};

/// Resolves the one dependency of a project, and downloads it from the test's own folder. Like
/// Pkl, it has an order of its own for the projects that it describes.
const PKL: &str = r#"#!/bin/sh
PATH=/usr/bin:/bin
echo "$@" | tr '\n' ' ' >> "$HOME/calls"
echo >> "$HOME/calls"
case "$1" in
  project)
    shift 4
    for directory in "$@"; do
      if [ -f "$directory/broken" ]; then echo "It is broken." >&2; exit 1; fi
      cp "$HOME/deps.json" "$directory/PklProject.deps.json"
    done ;;
  eval)
    shift 7
    for file in "$@"; do
      own="$(dirname "$file")/metadata.json"
      if [ ! -f "$own" ]; then own="$HOME/metadata.json"; fi
      all="$(sed "s|^{|{\"file\":\"file://$file\",|" "$own")${all:+,$all}"
    done
    echo "$all" ;;
  download-package)
    if [ -f "$HOME/offline" ]; then echo "No network." >&2; exit 1; fi
    mkdir -p "$6"
    cp -R "$HOME/package-2" "$6/" ;;
esac
"#;

/// A folder that has a project with a dependency, and a `pkl` that knows it.
fn setup() -> Setup {
    let setup = Setup::default();
    let home = setup.folder.path();
    write_executable(
        &setup.path.join("pkl"),
        &PKL.replace("$HOME", &home.display().to_string()),
    );
    let write = |name: &str, value: Value| {
        fs::write(home.join(name), value.to_string()).unwrap();
    };
    write(
        "metadata.json",
        json!({
            "packageName": null,
            "packageUri": null,
            "declaredDependencies": { "birds": "package://example.com/birds@1.0.0" },
            "evaluatorSettings": { "modulePath": ["lib"] },
            "resolvedEvaluatorSettings": null,
        }),
    );
    write(
        "deps.json",
        json!({
            "schemaVersion": 1,
            "resolvedDependencies": {
                "package://example.com/birds@1": {
                    "type": "remote",
                    "uri": "projectpackage://example.com/birds@1.2.0",
                    "checksums": { "sha256": "abc" },
                },
            },
        }),
    );
    package(&home.join("package-2/example.com/birds@1.2.0"));
    setup.write("PklProject", "amends \"pkl:Project\"");
    setup.write("lib/shared.pkl", "x = 1");
    setup
}

fn package(directory: &Path) {
    use std::io::Write;

    fs::create_dir_all(directory).unwrap();
    let metadata = json!({
        "name": "birds",
        "packageUri": "package://example.com/birds@1.2.0",
        "version": "1.2.0",
        "packageZipUrl": "https://example.com/birds@1.2.0.zip",
        "dependencies": {},
    });
    fs::write(directory.join("birds@1.2.0.json"), metadata.to_string()).unwrap();
    let archive = fs::File::create(directory.join("birds@1.2.0.zip")).unwrap();
    let mut archive = zip::ZipWriter::new(archive);
    archive
        .start_file("Bird.pkl", zip::write::SimpleFileOptions::default())
        .unwrap();
    archive.write_all(b"name: String = \"Swift\"\n").unwrap();
    archive.finish().unwrap();
}

fn write_executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn calls(client: &Client) -> Vec<String> {
    let calls = fs::read_to_string(client.folder.path().join("calls")).unwrap_or_default();
    calls
        .lines()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

const MAIN: &str =
    "import \"@birds/Bird.pkl\"\nimport \"modulepath:/shared.pkl\"\n\nfoo = Bird.name\n";

/// The URI of what the only definition at a position is in.
fn target(client: &mut Client, uri: &str, line: u32, character: u32) -> String {
    let links = client.at("textDocument/definition", uri, line, character);
    links[0]["targetUri"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_project_is_synced_when_the_user_agrees_to() {
    let mut client = setup().start();
    let main = client.open("main.pkl", MAIN);
    let offer = client.expect("window/showMessageRequest");
    assert_eq!(offer["params"]["message"], "Project is out of sync.");
    assert_eq!(target(&mut client, &main, 0, 12), "");
    client.reply(&offer, offer["params"]["actions"][0].clone());
    let done = client.expect("window/showMessage");
    assert_eq!(done["params"]["message"], "Project sync successful");
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));
    assert!(target(&mut client, &main, 1, 12).ends_with("/lib/shared.pkl"));
    let calls = calls(&client);
    let workspace = client.folder.path().join("workspace");
    assert_eq!(
        calls[0],
        format!("project resolve --timeout 60 {}", workspace.display())
    );
    let cache = client.folder.path().join("cache/pkl");
    assert_eq!(
        calls.last().unwrap(),
        &format!(
            "download-package --timeout 60 --no-transitive --cache-dir {} package://example.com/birds@1.2.0::sha256:abc",
            cache.display()
        )
    );
}

#[test]
fn what_was_synced_is_known_the_next_time() {
    let mut client = setup().start();
    client.request(
        "workspace/executeCommand",
        json!({ "command": "pkl.syncProjects" }),
    );
    let mut client = client.restart();
    let main = client.open("main.pkl", MAIN);
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));
    assert!(!client.has_received("window/showMessageRequest"));
}

/// The state of projects names programs to run, so it only counts if the server wrote it.
#[test]
fn a_folder_cannot_bring_the_state_of_its_projects() {
    let mut client = setup().start();
    client.request("pkl/syncProjects", Value::Null);
    let state = client.folder.path().join("cache/pkl-ls-rs/projects");
    let state = fs::read_dir(state).unwrap().next().unwrap().unwrap();
    let state = fs::read_to_string(state.path()).unwrap();
    assert!(state.contains("birds"), "{state}");

    let setup = setup();
    for name in [".pkl-lsp/projects.json", ".pkl-ls-rs/projects.json"] {
        setup.write(name, &state);
    }
    let mut client = setup.start();
    client.open("main.pkl", MAIN);
    let offer = client.expect("window/showMessageRequest");
    assert_eq!(offer["params"]["message"], "Project is out of sync.");
}

/// Whether a reader works is known by starting it.
#[test]
fn a_reader_that_does_not_work_is_a_problem_of_its_project() {
    let setup = setup();
    let metadata = setup.folder.path().join("metadata.json");
    let mut value: Value = serde_json::from_str(&fs::read_to_string(&metadata).unwrap()).unwrap();
    let reader = json!({ "executable": "bin/reader", "arguments": null });
    value["evaluatorSettings"] = json!({
        "externalModuleReaders": { "gone": reader, "quiet": reader },
        "externalResourceReaders": { "lost": reader },
    });
    fs::write(&metadata, value.to_string()).unwrap();
    let mut client = setup.start();
    client.request("pkl/syncProjects", Value::Null);
    let text = r#"
amends "pkl:Project"

evaluatorSettings {
  externalModuleReaders {
    ["gone"] { executable = "bin/reader" }
    // noinspection ExternalReaderError
    ["quiet"] { executable = "bin/reader" }
  }
  externalResourceReaders {
    ["lost"] { executable = "bin/reader" }
  }
}
"#;
    let project = client.open("PklProject", text);
    let problems = loop {
        let problems = client.problems(&project);
        if !problems.is_empty() {
            break problems;
        }
    };
    assert_eq!(problems.len(), 2, "{problems:?}");
    for problem in problems {
        assert!(problem.starts_with("The executable can't be started: "));
    }
}

#[test]
fn a_project_that_changed_can_be_synced_again() {
    let mut client = setup().start();
    client.request("pkl/syncProjects", Value::Null);
    let project = client.open("PklProject", "amends \"pkl:Project\"");
    let saved = json!({ "textDocument": { "uri": project } });
    client.notify("textDocument/didSave", saved.clone());
    assert!(!client.has_received("window/showMessageRequest"));
    client.change(&project, json!([{ "text": "amends \"pkl:Project\"\n\n" }]));
    client.notify("textDocument/didSave", saved);
    let offer = client.expect("window/showMessageRequest");
    assert_eq!(
        offer["params"]["message"],
        "A PklProject file was modified."
    );
}

#[test]
fn a_project_that_changed_meanwhile_is_offered_to_be_synced() {
    let mut client = setup().start();
    client.request("pkl/syncProjects", Value::Null);
    client.write("PklProject", "amends \"pkl:Project\"\n\n");
    let mut client = client.restart();
    client.open("main.pkl", MAIN);
    let offer = client.expect("window/showMessageRequest");
    assert_eq!(offer["params"]["message"], "Project is out of sync.");
}

#[test]
fn a_sync_that_fails_loses_nothing_that_was_known() {
    let mut client = setup().start();
    client.request("pkl/syncProjects", Value::Null);
    let broken = client.write("broken", "");
    client.write("PklProject", "amends");
    client.request("pkl/syncProjects", Value::Null);
    let main = client.open("main.pkl", MAIN);
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));
    client.expect("window/showMessageRequest");

    fs::remove_file(broken).unwrap();
    let mut client = client.restart();
    let main = client.open("main.pkl", MAIN);
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));
    client.expect("window/showMessageRequest");
}

/// Otherwise a host could serve another package than the one that the project was made with.
#[test]
fn a_package_of_a_project_is_downloaded_with_its_checksum() {
    let setup = setup();
    let offline = setup.folder.path().join("offline");
    fs::write(&offline, "").unwrap();
    let mut client = setup.start();
    client.request("pkl/syncProjects", Value::Null);
    let main = client.open("main.pkl", MAIN);
    let position = json!({ "line": 0, "character": 12 });
    let params = json!({
        "textDocument": { "uri": main },
        "range": { "start": position, "end": position },
        "context": { "diagnostics": [] },
    });
    let actions = client.request("textDocument/codeAction", params);
    assert_eq!(
        actions[0]["command"]["arguments"],
        json!(["package://example.com/birds@1.2.0::sha256:abc"])
    );
}

#[test]
fn a_project_that_cannot_be_evaluated_does_not_keep_others_from_it() {
    let setup = setup();
    setup.write("other/PklProject", "");
    setup.write("other/broken", "");
    let mut client = setup.start();
    client.request("pkl/syncProjects", Value::Null);
    let error = client.expect("window/showMessage");
    let message = error["params"]["message"].as_str().unwrap();
    assert!(message.contains("It is broken."), "{message}");
    let main = client.open("main.pkl", MAIN);
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));
}

#[test]
fn every_project_has_its_own_dependencies() {
    let setup = setup();
    let text = fs::read_to_string(setup.folder.path().join("metadata.json")).unwrap();
    let mut metadata: Value = serde_json::from_str(&text).unwrap();
    metadata["declaredDependencies"] = json!({});
    setup.write("none/PklProject", "");
    setup.write("none/metadata.json", &metadata.to_string());
    let mut client = setup.start();
    client.request("pkl/syncProjects", Value::Null);
    let text = "foo = import(\"@birds/Bird.pkl\").name";
    let main = client.open("main.pkl", text);
    client.expect_problems(&main, &[]);
    let other = client.open("none/main.pkl", text);
    client.expect_problems(&other, &["Cannot find dependency `birds`."]);
}

#[test]
fn a_pattern_finds_the_modules_of_a_dependency() {
    let mut client = setup().start();
    client.request("pkl/syncProjects", Value::Null);
    let main = client.open("main.pkl", "import* \"@birds/*.pkl\" as birds\n");
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));
}

#[test]
fn a_project_adds_to_the_module_path_that_is_set() {
    let mut setup = setup();
    setup.settings = json!({ "pkl.modulepath": ["set"] });
    setup.write("set/own.pkl", "");
    let mut client = setup.start();
    client.request("pkl/syncProjects", Value::Null);
    let text = "import \"modulepath:/own.pkl\"\nimport \"modulepath:/shared.pkl\"\n";
    let main = client.open("main.pkl", text);
    assert!(target(&mut client, &main, 0, 12).ends_with("/set/own.pkl"));
    assert!(target(&mut client, &main, 1, 12).ends_with("/lib/shared.pkl"));
}

#[test]
fn a_package_is_downloaded_to_go_on_with() {
    let mut client = setup().start();
    let uri = "package://example.com/birds@1.2.0";
    let main = client.open(
        "birds.pkl",
        &format!("import \"{uri}#/Bird.pkl\"\n\nfoo = Bird.name"),
    );
    let range =
        json!({ "start": { "line": 0, "character": 9 }, "end": { "line": 0, "character": 9 } });
    let params = json!({
        "textDocument": { "uri": main },
        "range": range,
        "context": { "diagnostics": [] },
    });
    let actions = client.request("textDocument/codeAction", params);
    let command = &actions[0]["command"];
    assert_eq!(command["command"], "pkl.downloadPackage");
    client.request("workspace/executeCommand", command.clone());
    assert!(target(&mut client, &main, 0, 12).ends_with("/Bird.pkl"));

    fs::write(client.folder.path().join("offline"), "").unwrap();
    client.request("pkl/downloadPackage", json!([uri]));
    let error = client.expect("window/showMessage");
    let message = error["params"]["message"].as_str().unwrap();
    assert!(message.contains("No network."), "{message}");
}

#[test]
fn it_says_once_that_there_is_no_pkl() {
    let mut setup = setup();
    setup.path = setup.folder.path().join("nowhere");
    let mut client = setup.start();
    client.open("main.pkl", MAIN);
    let message = client.expect("window/showMessage");
    assert!(
        message
            .to_string()
            .contains("Could not find Pkl CLI in PATH.")
    );
    client.open("other.pkl", MAIN);
    assert!(!client.has_received("window/showMessage"));
}
