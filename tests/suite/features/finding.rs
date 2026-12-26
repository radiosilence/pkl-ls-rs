//! Which module a URI leads to, as files come and go.

use std::{
    fs,
    time::{Duration, SystemTime},
};

use lsp_types::Url;
use pkl_ls::workspace::Place;

use crate::editor::Editor;

/// The text of the module that `uri` leads to from `main.pkl`.
fn text(editor: &Editor, uri: &str) -> Option<String> {
    let request = editor.request();
    let project = editor.workspace.project_of(&request.file.place);
    let place = editor.workspace.locate(uri, request.file, project)?;
    Some(editor.workspace.module(&place)?.text().to_owned())
}

#[test]
fn an_archive_that_is_built_again_is_read_again() {
    let mut editor = Editor::with("");
    editor.archive("lib.jar", &[("a.pkl", "x = 1")]);
    editor.set_modulepath(&["lib.jar"]);
    assert_eq!(text(&editor, "modulepath:/a.pkl").unwrap(), "x = 1");
    assert_eq!(text(&editor, "modulepath:/b.pkl"), None);

    let path = editor.archive("lib.jar", &[("a.pkl", "x = 2"), ("b.pkl", "y = 1")]);
    let later = SystemTime::now() + Duration::from_secs(1);
    let archive = fs::File::options().write(true).open(path).unwrap();
    archive.set_modified(later).unwrap();
    assert!(editor.workspace.refresh_written(|_| false));
    assert_eq!(text(&editor, "modulepath:/a.pkl").unwrap(), "x = 2");
    assert_eq!(text(&editor, "modulepath:/b.pkl").unwrap(), "y = 1");
    assert!(!editor.workspace.refresh_written(|_| false));
}

#[test]
fn a_part_of_the_module_path_can_be_built_later() {
    let mut editor = Editor::with("");
    editor.set_modulepath(&["build", "lib.jar"]);
    assert_eq!(text(&editor, "modulepath:/a.pkl"), None);
    fs::create_dir(editor.folder().join("build")).unwrap();
    fs::write(editor.folder().join("build/a.pkl"), "x = 1").unwrap();
    editor.archive("lib.jar", &[("b.pkl", "y = 1")]);
    assert_eq!(text(&editor, "modulepath:/a.pkl").unwrap(), "x = 1");
    assert_eq!(text(&editor, "modulepath:/b.pkl").unwrap(), "y = 1");
}

#[test]
fn a_file_uri_leads_to_the_disk_from_the_module_path_too() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib"]);
    let target = editor.write("other/b.pkl", "x = 1");
    editor.write("lib/a.pkl", "");
    let uri = Url::from_file_path(target).unwrap();
    assert_eq!(text(&editor, uri.as_str()).unwrap(), "x = 1");
    assert_eq!(text(&editor, "file:other/b.pkl"), None);
}

#[test]
fn an_archive_of_a_project_has_the_module_path_of_that_project() {
    let mut editor = Editor::empty();
    editor.archive("lib.jar", &[("Foo.pkl", ""), ("Bar.pkl", "")]);
    fs::write(editor.folder().join("PklProject"), "").unwrap();
    editor.write("main.pkl", "");
    let metadata = serde_json::json!({
        "declaredDependencies": {},
        "evaluatorSettings": { "modulePath": ["lib.jar"] },
    });
    editor.sync("", serde_json::from_value(metadata).unwrap());
    let main = editor.request().file;
    let project = editor.workspace.project_of(&main.place);
    let locate = |uri, from| editor.workspace.locate(uri, from, project);
    let foo = locate("modulepath:/Foo.pkl", main).unwrap();
    let foo = editor.workspace.module(&foo).unwrap();
    let bar = locate("modulepath:/Bar.pkl", foo);
    assert!(matches!(bar, Some(Place::Archive { entry, .. }) if entry == "Bar.pkl"));
}

#[test]
fn a_whole_uri_is_encoded_whether_or_not_it_is_a_pattern() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib"]);
    let target = editor.write("lib/my birds/a b.pkl", "");
    editor.write("main.pkl", "");
    let main = editor.request().file;
    let target = Place::disk(&target);
    let uri = editor.workspace.uri_between(main, &target);
    assert_eq!(uri, "modulepath:/my%20birds/a%20b.pkl");
    assert_eq!(
        editor.workspace.locate(&uri, main, None),
        Some(target.clone())
    );
    let folder = Url::from_directory_path(editor.folder()).unwrap();
    for pattern in [
        "modulepath:/my%20birds/*.pkl".to_owned(),
        format!("{folder}lib/my%20birds/*.pkl"),
    ] {
        let matches = editor.workspace.locate_all(&pattern, main, None).unwrap();
        assert_eq!(matches.places, std::slice::from_ref(&target), "{pattern}");
    }
}

#[test]
fn a_pattern_finds_modules_among_thousands_of_files() {
    let mut editor = Editor::empty();
    let names: Vec<_> = (0..20_000).map(|index| format!("build/{index}")).collect();
    let files = names.iter().map(|name| (name.as_str(), ""));
    let entries: Vec<_> = files.chain([("src/a.pkl", "")]).collect();
    editor.archive("all.jar", &entries);
    editor.set_modulepath(&["all.jar"]);
    editor.write("main.pkl", "");
    let main = editor.request().file;
    let matches = editor
        .workspace
        .locate_all("modulepath:/**.pkl", main, None);
    let matches = matches.unwrap();
    assert_eq!(matches.places.len(), 1);
    assert!(!matches.exceeded);
}

/// What is no regular file may never end, or never begin.
#[cfg(unix)]
#[test]
fn a_device_is_no_module() {
    let editor = Editor::with("");
    std::os::unix::fs::symlink("/dev/zero", editor.folder().join("zero.pkl")).unwrap();
    assert_eq!(text(&editor, "zero.pkl"), None);
    assert_eq!(text(&editor, "/dev/zero"), None);
}
