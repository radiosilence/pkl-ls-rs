//! Changes that an editor asks for: formatting, and imports of files that move.

use lsp_types::{Position, Range};
use pkl_ls::{
    features::{Move, follow_moves},
    format::GrammarVersion,
    workspace::Place,
};

use crate::editor::{Editor, apply};

#[test]
fn formatting_changes_only_the_lines_it_has_to() {
    let editor = Editor::with("a=1\n\n\nb = 2\nc  =  3");
    let request = editor.request();
    let edits = request.formatting(None, GrammarVersion::V2).unwrap();
    assert!(edits.iter().all(|edit| !edit.new_text.contains("b = 2")));
    assert_eq!(apply(request.file, &edits), "a = 1\n\nb = 2\nc = 3\n");
}

#[test]
fn some_lines_can_be_formatted_alone() {
    let editor = Editor::with("a=1\nb = 2\nc  =  3\n");
    let request = editor.request();
    let range = Range::new(Position::new(0, 0), Position::new(0, 3));
    let edits = request.formatting(Some(range), GrammarVersion::V2).unwrap();
    assert_eq!(apply(request.file, &edits), "a = 1\nb = 2\nc  =  3");
}

#[test]
fn a_module_that_is_not_valid_is_not_formatted() {
    let editor = Editor::with("a = ");
    let error = editor.request().formatting(None, GrammarVersion::V2);
    assert!(error.is_err());
}

/// The text of a file after some files move, each from one place in the folder to another.
fn after_moves(editor: &Editor, moves: &[(&str, &str)], name: &str) -> String {
    let place = |name: &str| Place::disk(&editor.folder().join(name));
    let moves: Vec<_> = moves
        .iter()
        .map(|(from, to)| Move {
            from: place(from),
            to: place(to),
        })
        .collect();
    let files = editor.files();
    let edit = follow_moves(&editor.workspace, &editor.client, &files, &moves).unwrap();
    let file = editor.workspace.known(&place(name)).unwrap();
    let uri = pkl_ls::features::url(file).unwrap();
    let changes = edit.changes.unwrap();
    apply(file, changes.get(&uri).map_or(&[], Vec::as_slice))
}

#[test]
fn imports_follow_the_files_they_name() {
    let mut editor = Editor::empty();
    editor.write("lib/bird.pkl", "import \"cage.pkl\"\nimport \"pkl:json\"");
    editor.write("lib/cage.pkl", "");
    editor.write(
        "main.pkl",
        "amends \"./lib/bird.pkl\"\n\nlocal a = import(\"lib/cage.pkl\")",
    );
    let renamed = [("lib/cage.pkl", "lib/box.pkl")];
    assert_eq!(
        after_moves(&editor, &renamed, "main.pkl"),
        "amends \"./lib/bird.pkl\"\n\nlocal a = import(\"lib/box.pkl\")"
    );
    assert_eq!(
        after_moves(&editor, &renamed, "lib/bird.pkl"),
        "import \"box.pkl\"\nimport \"pkl:json\""
    );
    // Those of a file that moves lead to where the others still are.
    assert_eq!(
        after_moves(&editor, &[("lib/bird.pkl", "bird.pkl")], "lib/bird.pkl"),
        "import \"lib/cage.pkl\"\nimport \"pkl:json\""
    );
    // Files that move together stay as they are to each other.
    let directory = [("lib", "src/birds")];
    assert_eq!(
        after_moves(&editor, &directory, "lib/bird.pkl"),
        "import \"cage.pkl\"\nimport \"pkl:json\""
    );
    assert_eq!(
        after_moves(&editor, &directory, "main.pkl"),
        "amends \"./src/birds/bird.pkl\"\n\nlocal a = import(\"src/birds/cage.pkl\")"
    );
}
