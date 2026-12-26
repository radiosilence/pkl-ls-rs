//! Files for an editor that cannot ask for the text of what is in none.

use std::fs;

use pkl_ls::{
    features::Copies,
    workspace::{Delivery, Place, Uri, Workspace},
};

use crate::editor::Editor;

fn place() -> Place {
    Place::Https(Uri::parse("https://example.com/dog.pkl").unwrap())
}

fn deliver(workspace: &mut Workspace, text: &str) {
    workspace.deliver(Delivery::Module(place(), Some(text.into())));
}

fn copy(editor: &Editor) -> std::path::PathBuf {
    let file = editor.workspace.known(&place()).unwrap();
    let url = editor.client.url(file).unwrap();
    url.to_file_path().unwrap()
}

#[test]
fn a_copy_is_of_what_was_read_last() {
    let mut editor = Editor::empty();
    editor.client.copies = Some(Copies::new(editor.folder().join("copies")));
    for text in ["a = 1", "a = 2"] {
        deliver(&mut editor.workspace, text);
        assert_eq!(fs::read_to_string(copy(&editor)).unwrap(), text);
        editor.workspace.refresh(&place());
    }
}

#[test]
fn what_a_stopped_server_left_is_in_nobodys_way() {
    let mut editor = Editor::empty();
    editor.client.copies = Some(Copies::new(editor.folder().join("copies")));
    deliver(&mut editor.workspace, "a = 1");
    let path = copy(&editor);
    for extension in ["new".to_owned(), format!("{}.new", std::process::id())] {
        let left = path.with_extension(extension);
        fs::write(&left, "a =").unwrap();
        let mut permissions = fs::metadata(&left).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&left, permissions).unwrap();
    }
    editor.workspace.refresh(&place());
    deliver(&mut editor.workspace, "a = 2");
    assert_eq!(fs::read_to_string(copy(&editor)).unwrap(), "a = 2");
}
