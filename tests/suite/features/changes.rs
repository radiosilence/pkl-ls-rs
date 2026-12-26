//! Changes that an editor asks for: formatting, and imports of files that move.

use lsp_types::{Position, Range};
use pkl_ls::{
    features::{Move, follow_moves},
    format::GrammarVersion,
    syntax::Kind,
    workspace::{Place, Project},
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
    let uri = editor.client.url(file).unwrap();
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
        "import \"box.pkl\" as cage\nimport \"pkl:json\""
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

/// A module after formatting from the start of one line to the start of another.
fn after_formatting_lines(text: &str, lines: std::ops::Range<u32>) -> String {
    let editor = Editor::with(text);
    let request = editor.request();
    let range = Range::new(Position::new(lines.start, 0), Position::new(lines.end, 0));
    let edits = request.formatting(Some(range), GrammarVersion::V2).unwrap();
    apply(request.file, &edits)
}

#[test]
fn formatting_one_import_sorts_them_all() {
    let text = "import \"b.pkl\"\nimport \"a.pkl\"\n\nc  =  1";
    let sorted = "import \"a.pkl\"\nimport \"b.pkl\"\n\nc  =  1";
    assert_eq!(after_formatting_lines(text, 0..1), sorted);
    assert_eq!(after_formatting_lines(text, 1..2), sorted);
}

#[test]
fn formatting_a_part_of_a_string_keeps_what_it_says() {
    let text = "a {\nb = \"\"\"\n      one\n\n      two\n      \"\"\"\n}\nc  =  1";
    let formatted = after_formatting_lines(text, 2..3);
    let value = |text: &str| {
        let editor = Editor::with(text);
        let mut nodes = editor.request().file.module().subtree();
        let string = nodes.find(|node| node.is(Kind::MultilineStringExpr));
        string.unwrap().string_value().unwrap()
    };
    assert_eq!(value(&formatted), "one\n\ntwo");
    assert!(formatted.ends_with("c  =  1"), "{formatted}");
}

#[test]
fn lines_beside_a_selection_are_left_alone() {
    assert_eq!(
        after_formatting_lines("a=1\nb=2\nc=3", 1..2),
        "a=1\nb = 2\nc=3"
    );
}

#[test]
fn an_import_keeps_its_name_when_its_file_gets_another() {
    let mut editor = Editor::empty();
    editor.write("cage.pkl", "class Cage");
    editor.write("main.pkl", "import \"cage.pkl\"\n\nx: cage.Cage");
    assert_eq!(
        after_moves(&editor, &[("cage.pkl", "box.pkl")], "main.pkl"),
        "import \"box.pkl\" as cage\n\nx: cage.Cage"
    );
    editor.write("main.pkl", "import \"cage.pkl\" as c");
    assert_eq!(
        after_moves(&editor, &[("cage.pkl", "box.pkl")], "main.pkl"),
        "import \"box.pkl\" as c"
    );
}

#[test]
fn imports_that_are_not_relative_follow_too() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["path"]);
    editor.write("path/lib/cage.pkl", "");
    editor.write("lib/cage.pkl", "");
    let folder = editor.folder().display().to_string();
    let import = |uri: &str| format!("import \"{uri}\" as cage");
    for (moves, old, new) in [
        (
            ("path/lib", "path/new lib"),
            "modulepath:/lib/cage.pkl".to_owned(),
            "modulepath:/new%20lib/cage.pkl".to_owned(),
        ),
        (
            ("path/lib", "elsewhere"),
            "modulepath:/lib/cage.pkl".to_owned(),
            "elsewhere/cage.pkl".to_owned(),
        ),
        (
            ("lib", "new lib"),
            format!("file://{folder}/lib/cage.pkl"),
            format!("file://{folder}/new%20lib/cage.pkl"),
        ),
        (
            ("lib", "new lib"),
            format!("{folder}/lib/cage.pkl"),
            format!("{folder}/new lib/cage.pkl"),
        ),
        // What does not move is still where it was.
        (
            ("main.pkl", "app/main.pkl"),
            format!("{folder}/lib/cage.pkl"),
            format!("{folder}/lib/cage.pkl"),
        ),
    ] {
        editor.write("main.pkl", &import(&old));
        assert_eq!(after_moves(&editor, &[moves], "main.pkl"), import(&new));
    }
}

#[test]
fn an_import_leads_back_to_the_module_path_from_outside_of_it() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["src"]);
    editor.write("src/b.pkl", "");
    editor.write("src/a.pkl", "import \"b.pkl\"");
    assert_eq!(
        after_moves(&editor, &[("src/a.pkl", "tools/a.pkl")], "src/a.pkl"),
        "import \"../src/b.pkl\""
    );
    // From inside, nothing outside can be reached by a path.
    assert_eq!(
        after_moves(&editor, &[("src/b.pkl", "b.pkl")], "src/a.pkl"),
        "import \"b.pkl\""
    );
}

#[test]
fn imports_from_a_dependency_follow_inside_of_it() {
    let mut editor = Editor::empty();
    editor.write("birds/PklProject", "amends \"pkl:Project\"");
    editor.write("birds/swift.pkl", "");
    editor.write("app/PklProject", "amends \"pkl:Project\"");
    editor.write("app/main.pkl", "import \"@birds/swift.pkl\" as bird");
    let uri = "package://example.com/birds@1.0.0";
    let metadata = serde_json::json!({ "declaredDependencies": { "birds": uri } });
    let resolved = serde_json::json!({ "type": "local", "uri": uri, "path": "../birds" });
    editor.workspace.set_projects([Project {
        text: String::new(),
        directory: editor.folder().join("app"),
        metadata: serde_json::from_value(metadata).unwrap(),
        resolved: [(
            "package://example.com/birds@1".to_owned(),
            serde_json::from_value(resolved).unwrap(),
        )]
        .into(),
    }]);
    assert_eq!(
        after_moves(
            &editor,
            &[("birds/swift.pkl", "birds/fast/swift.pkl")],
            "app/main.pkl"
        ),
        "import \"@birds/fast/swift.pkl\" as bird"
    );
    assert_eq!(
        after_moves(&editor, &[("birds/swift.pkl", "swift.pkl")], "app/main.pkl"),
        "import \"../swift.pkl\" as bird"
    );
}

#[test]
fn a_module_found_further_up_is_found_after_a_move() {
    let mut editor = Editor::empty();
    editor.write("base.pkl", "");
    editor.write("a/other.pkl", "");
    editor.write("a/b/main.pkl", "amends \".../base.pkl\"");
    let main = |moves: (&str, &str)| after_moves(&editor, &[moves], "a/b/main.pkl");
    assert_eq!(main(("base.pkl", "root.pkl")), "amends \".../root.pkl\"");
    assert_eq!(main(("base.pkl", "a/base.pkl")), "amends \".../base.pkl\"");
    // Another module of the name would be nearer, or the module is not further up.
    assert_eq!(
        main(("base.pkl", "other.pkl")),
        "amends \"../../other.pkl\""
    );
    assert_eq!(main(("a/b/main.pkl", "main.pkl")), "amends \"base.pkl\"");
    assert_eq!(
        main(("a/b/main.pkl", "a/c/main.pkl")),
        "amends \".../base.pkl\""
    );
}

#[test]
fn a_relative_pattern_matches_the_same_after_a_move() {
    let mut editor = Editor::empty();
    editor.write("birds/swift.pkl", "");
    editor.write("main.pkl", "import* \"birds/*.pkl\" as birds");
    for (moves, pattern) in [
        (("main.pkl", "app/main.pkl"), "../birds/*.pkl"),
        (("birds", "all [birds]"), r"all \\[birds]/*.pkl"),
        (("main.pkl", "birds/main.pkl"), "*.pkl"),
    ] {
        assert_eq!(
            after_moves(&editor, &[moves], "main.pkl"),
            format!("import* \"{pattern}\" as birds")
        );
    }
}
