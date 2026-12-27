//! Renaming.

use lsp_types::PrepareRenameResponse;
use pkl_ls::{features::RenameError, workspace::Place};

use crate::editor::{Editor, apply};

/// Renames what the caret is on, and gives the text of every file by its name.
fn rename(editor: &Editor, name: &str) -> Result<Vec<(String, String)>, RenameError> {
    let files = editor.files();
    let edit = editor.request().rename(editor.caret, name, &files)?;
    let mut renamed: Vec<_> = edit
        .changes
        .unwrap()
        .into_iter()
        .map(|(uri, edits)| {
            let place = Place::from_uri(uri.as_str());
            let file = editor.workspace.known(&place).unwrap();
            (place.name().to_owned(), apply(file, &edits))
        })
        .collect();
    renamed.sort();
    Ok(renamed)
}

#[track_caller]
fn assert_renamed(text: &str, name: &str, expected: &str) {
    let renamed = rename(&Editor::with(text), name).unwrap();
    assert_eq!(renamed, [("main.pkl".to_owned(), expected.to_owned())]);
}

#[track_caller]
fn assert_refused(text: &str, name: &str, message: &str) {
    let error = rename(&Editor::with(text), name).unwrap_err();
    assert_eq!(error.to_string(), message);
}

#[test]
fn every_mention_is_renamed() {
    assert_renamed(
        "/// See [foo].\nfo<caret>o = 1\nbar = foo + this.foo",
        "baz",
        "/// See [baz].\nbaz = 1\nbar = baz + this.baz",
    );
    assert_renamed(
        "function f(a) = a\n/// [f()]\nx = f<caret>(1)",
        "g",
        "function g(a) = a\n/// [g()]\nx = g(1)",
    );
}

#[test]
fn a_member_is_renamed_with_those_that_override_it() {
    let mut editor = Editor::empty();
    editor.write(
        "lib.pkl",
        "open class A {\n  x: Int\n}\n\nclass B extends A {\n  x: UInt\n}",
    );
    editor.write(
        "main.pkl",
        "import \"lib.pkl\"\n\nb: lib.B = new { x<caret> = 1 }\nc = b.x",
    );
    assert_eq!(
        rename(&editor, "y").unwrap(),
        [
            (
                "lib.pkl".to_owned(),
                "open class A {\n  y: Int\n}\n\nclass B extends A {\n  y: UInt\n}".to_owned()
            ),
            (
                "main.pkl".to_owned(),
                "import \"lib.pkl\"\n\nb: lib.B = new { y = 1 }\nc = b.y".to_owned()
            ),
        ]
    );
}

#[test]
fn an_import_is_given_a_name() {
    let mut editor = Editor::empty();
    editor.write("lib.pkl", "class Foo");
    editor.write("main.pkl", "import \"lib.pkl\"\n\nfoo: li<caret>b.Foo");
    let expected = "import \"lib.pkl\" as other\n\nfoo: other.Foo";
    assert_eq!(
        rename(&editor, "other").unwrap(),
        [("main.pkl".to_owned(), expected.to_owned())]
    );
}

#[test]
fn a_name_that_is_no_plain_word_is_quoted() {
    assert_renamed("fo<caret>o = 1\nbar = foo", "a b", "`a b` = 1\nbar = `a b`");
    assert_renamed("fo<caret>o = 1", "`class`", "`class` = 1");
    assert_refused("fo<caret>o = 1", "a`b", "`a`b` cannot be a name.");
}

#[test]
fn a_name_that_would_change_what_another_means_is_refused() {
    let taken = |line| format!("`b` already means something else in `main`, line {line}.");
    // A sibling.
    assert_refused("a<caret> = 1\nb = 2", "b", &taken(1));
    assert_refused("function f(a<caret>, b) = a", "b", &taken(1));
    // A use would mean what is nearer.
    assert_refused("a<caret> = 1\nfunction f(b) = a", "b", &taken(2));
    // What is further out would no longer be meant.
    assert_refused("b = 1\nfunction f(a<caret>) = b", "b", &taken(2));
    assert_refused("class b\nfunction f<a<caret>>(x: a): b = x", "b", &taken(2));
    // Nothing means anything else, though the name is taken elsewhere.
    assert_renamed(
        "b = 1\nfunction f(a<caret>) = a",
        "b",
        "b = 1\nfunction f(b) = b",
    );
}

#[test]
fn what_cannot_be_changed_is_not_renamed() {
    assert_refused(
        "a = List(1).fi<caret>rst",
        "b",
        "`first` is defined in `pkl.base`, which cannot be changed.",
    );
    assert_refused(
        "a = 1 <caret>+ 1",
        "b",
        "There is nothing here that can be renamed.",
    );
}

#[test]
fn renaming_starts_from_the_name_without_backticks() {
    let editor = Editor::with("`a b` = 1\nc = `a <caret>b`");
    let prepared = editor.request().prepare_rename(editor.caret).unwrap();
    let PrepareRenameResponse::RangeWithPlaceholder { range, placeholder } = prepared else {
        panic!("{prepared:?}")
    };
    assert_eq!(placeholder, "a b");
    assert_eq!((range.start.character, range.end.character), (4, 9));
}

#[test]
fn a_name_that_a_subclass_has_is_refused() {
    let start = "open class A {\n  x<caret>: Int\n}\n\nclass B extends A {\n  ";
    let taken = "`y` already means something else in `main`, line 6.";
    assert_refused(&format!("{start}y: String\n}}"), "y", taken);
    // What is local to the subclass hides nothing from others, and a method is no property.
    assert_renamed(
        &format!("{start}local y = 1\n  function y() = 1\n}}"),
        "y",
        "open class A {\n  y: Int\n}\n\nclass B extends A {\n  local y = 1\n  function y() = 1\n}",
    );
    let mut editor = Editor::empty();
    editor.write("sub.pkl", "extends \"main.pkl\"\n\ny: String");
    editor.write("main.pkl", "open module main\n\nx<caret>: Int");
    let error = rename(&editor, "y").unwrap_err();
    let expected = "`y` already means something else in `sub`, line 3.";
    assert_eq!(error.to_string(), expected);
}

#[test]
fn an_import_is_not_given_a_name_that_is_taken() {
    let mut editor = Editor::empty();
    editor.write("lib.pkl", "class Foo");
    editor.write("other.pkl", "");
    for taken in ["other = 1", "class other", "import \"other.pkl\""] {
        let text = format!("import \"lib.pkl\"\n{taken}\nfoo: li<caret>b.Foo");
        editor.write("main.pkl", &text);
        let error = rename(&editor, "other").unwrap_err();
        let expected = "`other` already means something else in `main`, line 1.";
        assert_eq!(error.to_string(), expected, "{taken}");
    }
}

#[test]
fn what_no_type_declares_is_not_renamed() {
    assert_refused(
        "foo = new Dynamic { ba<caret>r = 1 }\nx = foo.bar",
        "baz",
        "No type declares `bar`, so what reads it cannot all be found.",
    );
    assert_renamed(
        "foo = new Dynamic { local ba<caret>r = 1; b = bar }",
        "baz",
        "foo = new Dynamic { local baz = 1; b = baz }",
    );
}

#[test]
fn a_member_is_renamed_in_every_module_that_amends_its_object() {
    let mut editor = Editor::empty();
    editor.write(
        "base.pkl",
        "class Step { glob: String }\nclass Other { glob: Int }\ns = new Step { glob = \"q\" }\nt = s",
    );
    editor.write(
        "other.pkl",
        "amends \"base.pkl\"\ns = new Other { glob = 1 }",
    );
    editor.write("use.pkl", "x = import(\"other.pkl\").t.glob");
    for name in ["x.pkl", "y.pkl"] {
        editor.write(name, "amends \"base.pkl\"\ns { gl<caret>ob = \"z\" }");
    }
    let renamed = rename(&editor, "path").unwrap();
    let file = |name: &str, text: &str| (name.to_owned(), text.to_owned());
    assert_eq!(
        renamed,
        [
            file(
                "base.pkl",
                "class Step { path: String }\nclass Other { glob: Int }\n\
                 s = new Step { path = \"q\" }\nt = s"
            ),
            file("x.pkl", "amends \"base.pkl\"\ns { path = \"z\" }"),
            file("y.pkl", "amends \"base.pkl\"\ns { path = \"z\" }"),
        ]
    );
}
