//! What builds on what, and what calls what.

use crate::editor::Editor;

fn birds() -> Editor {
    let mut editor = Editor::empty();
    editor.write(
        "bird.pkl",
        "
        abstract class Bird {
          abstract function sing(): String
          legs: Int = 2
        }

        class Swift extends Bird {
          function sing(): String = shout(\"a\") + shout(\"b\")
        }

        local function shout(text: String): String = text.toUpperCase()
        ",
    );
    editor.write(
        "main.pkl",
        "
        import \"bird.pkl\"

        class Owl extends bird.Bird {
          function sing(): String = \"hoot\"
        }

        class BarnOwl extends Owl {
          legs = 3
        }

        class Cage

        song = new Owl {}.sing()
        ",
    );
    editor
}

/// Goes to some text in a file, just after its start.
fn at(editor: &mut Editor, name: &str, text: &str) {
    editor.open(name, text);
}

fn implementations(editor: &Editor) -> Vec<String> {
    let files = editor.files();
    editor
        .request()
        .implementations(editor.caret, &files)
        .into_iter()
        .map(|location| editor.name_of(&location.uri, location.range.start))
        .collect()
}

#[test]
fn a_class_is_implemented_by_all_that_extend_it() {
    let mut editor = birds();
    at(&mut editor, "bird.pkl", "Bird {");
    assert_eq!(
        implementations(&editor),
        ["bird.pkl:6:7", "main.pkl:3:7", "main.pkl:7:7"]
    );
    at(&mut editor, "main.pkl", "Cage");
    assert_eq!(implementations(&editor), Vec::<String>::new());
}

#[test]
fn a_member_is_implemented_where_it_is_defined_again() {
    let mut editor = birds();
    at(&mut editor, "bird.pkl", "sing(): String\n");
    assert_eq!(implementations(&editor), ["bird.pkl:7:12", "main.pkl:4:12"]);
    at(&mut editor, "bird.pkl", "legs");
    assert_eq!(implementations(&editor), ["main.pkl:8:3"]);
}

#[test]
fn a_module_is_implemented_by_those_that_amend_it() {
    let mut editor = Editor::empty();
    editor.write("base.pkl", "open module base\n\nfoo: Int");
    editor.write("a.pkl", "amends \"base.pkl\"\n\nfoo = 1");
    editor.write("b.pkl", "module b\n\nextends \"base.pkl\"");
    at(&mut editor, "base.pkl", "base\n");
    assert_eq!(implementations(&editor), ["a.pkl:1:1", "b.pkl:1:8"]);
    at(&mut editor, "base.pkl", "foo");
    assert_eq!(implementations(&editor), ["a.pkl:3:1"]);
}

#[test]
fn types_are_walked_up_and_down() {
    let mut editor = birds();
    at(&mut editor, "main.pkl", "Owl extends bird");
    let files = editor.files();
    let request = editor.request();
    let owl = request.type_hierarchy(editor.caret).unwrap();
    assert_eq!(owl.name, "Owl");
    assert_eq!(owl.detail.as_deref(), Some("main"));
    let names = |items: Vec<lsp_types::TypeHierarchyItem>| -> Vec<_> {
        items.into_iter().map(|item| item.name).collect()
    };
    let supertypes = request.supertypes(&owl);
    let subtypes = request.subtypes(&supertypes[0], &files);
    assert_eq!(names(supertypes), ["Bird"]);
    // Only what extends it itself.
    assert_eq!(names(subtypes), ["Swift", "Owl"]);
    assert_eq!(names(request.subtypes(&owl, &files)), ["BarnOwl"]);
}

#[test]
fn calls_are_walked_in_and_out() {
    let mut editor = birds();
    at(&mut editor, "bird.pkl", "shout(text");
    let files = editor.files();
    let request = editor.request();
    let shout = request.call_hierarchy(editor.caret).unwrap();
    assert_eq!(shout.name, "shout(text: String)");
    let calls = request.incoming_calls(&shout, &files);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].from.name, "sing()");
    assert_eq!(calls[0].from_ranges.len(), 2);
    let calls = request.outgoing_calls(&calls[0].from);
    let callees: Vec<_> = calls.iter().map(|call| call.to.name.as_str()).collect();
    assert_eq!(callees, ["shout(text: String)"]);
    let calls = request.outgoing_calls(&shout);
    assert_eq!(calls[0].to.name, "toUpperCase()");
}

#[test]
fn a_call_in_a_property_is_from_there() {
    let mut editor = birds();
    at(&mut editor, "main.pkl", "sing(): String = \"hoot");
    let files = editor.files();
    let request = editor.request();
    let sing = request.call_hierarchy(editor.caret).unwrap();
    let calls = request.incoming_calls(&sing, &files);
    let callers: Vec<_> = calls.iter().map(|call| call.from.name.as_str()).collect();
    assert_eq!(callers, ["song"]);
}
