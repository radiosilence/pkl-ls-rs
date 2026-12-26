//! What quick fixes leave as it was.

use lsp_types::{CodeAction, Position, Range};

use crate::editor::{Editor, apply};

fn actions(editor: &Editor) -> Vec<CodeAction> {
    let everywhere = Range::new(Position::default(), Position::new(u32::MAX, 0));
    editor.request().code_actions(everywhere)
}

/// The open module once it has the members it lacks.
fn implemented(editor: &Editor) -> String {
    let mut actions = actions(editor).into_iter();
    let action = actions.find(|it| it.title == "Implement members").unwrap();
    let changes = action.edit.unwrap().changes.unwrap();
    let edits: Vec<_> = changes.into_values().flatten().collect();
    apply(editor.request().file, &edits)
}

const BASE: &str = "abstract class Base {\n  abstract function sing(): Int\n}\n\n";
const MEMBER: &str = "function sing(): Int = TODO()";

#[track_caller]
fn assert_class_becomes(before: &str, after: &str) {
    let class = "class Child extends Base";
    let editor = Editor::with(&format!("{BASE}{class}{before}"));
    assert_eq!(implemented(&editor), format!("{BASE}{class}{after}"));
}

#[test]
fn comments_in_a_class_without_members_stay() {
    assert_class_becomes(
        " {\n  // In French.\n}",
        &format!(" {{\n  // In French.\n\n  {MEMBER}\n}}"),
    );
    assert_class_becomes(" {}", &format!(" {{\n  {MEMBER}\n}}"));
}

#[test]
fn a_comment_stays_beside_what_it_is_about() {
    assert_class_becomes(
        " {\n  name = \"Bob\" // the owner\n  // The end.\n}",
        &format!(" {{\n  name = \"Bob\" // the owner\n\n  {MEMBER}\n  // The end.\n}}"),
    );
    let mut editor = Editor::empty();
    editor.write("lib.pkl", "class Song");
    editor.write(
        "base.pkl",
        "abstract module base\n\nimport \"lib.pkl\"\n\nabstract function sing(): lib.Song",
    );
    let member = "function sing(): lib.Song = TODO()";
    editor.write("main.pkl", "extends \"base.pkl\" // the base");
    assert_eq!(
        implemented(&editor).trim_end(),
        format!("extends \"base.pkl\" // the base\n\nimport \"lib.pkl\"\n\n{member}")
    );
    editor.write(
        "main.pkl",
        "extends \"base.pkl\"\n\nimport \"a.pkl\" // another\n\nb = 1",
    );
    assert_eq!(
        implemented(&editor).trim_end(),
        format!(
            "extends \"base.pkl\"\n\nimport \"a.pkl\" // another\nimport \"lib.pkl\"\n\nb = 1\n\n{member}"
        )
    );
}

#[test]
fn an_added_import_takes_no_name_that_is_in_use() {
    let mut editor = Editor::empty();
    editor.write("bird.pkl", "class Bird");
    editor.write(
        "base.pkl",
        "import \"bird.pkl\" as b\n\nabstract class Base {\n  abstract function get(): b.Bird\n}",
    );
    for taken in [
        "bird = 1",
        "local bird = 1",
        "class bird",
        "typealias bird = Int",
    ] {
        let class = "class Child extends base.Base";
        editor.write(
            "main.pkl",
            &format!("import \"base.pkl\"\n\n{taken}\n\n{class}"),
        );
        assert_eq!(
            implemented(&editor),
            format!(
                "import \"base.pkl\"\nimport \"bird.pkl\" as bird2\n\n{taken}\n\n\
                 {class} {{\n  function get(): bird2.Bird = TODO()\n}}"
            )
        );
    }
}

#[test]
fn nothing_is_suppressed_by_the_text_of_a_string() {
    let titles = |text: &str| -> Vec<String> {
        let actions = actions(&Editor::with(text)).into_iter();
        let titles = actions.map(|action| action.title);
        titles
            .filter(|title| title.starts_with("Suppress"))
            .collect()
    };
    let class = "const baz: Int?\nclass Foo { bar: Int }\n";
    assert_eq!(
        titles(&format!(
            "{class}text = \"\"\"\n  value: \\(new Foo {{ bar = baz }}.bar)\n  \"\"\""
        )),
        ["Suppress 'TypeMismatch' for property 'text'"]
    );
    // A line of an interpolation is code.
    assert_eq!(
        titles(&format!(
            "{class}text = \"\"\"\n  value: \\(new Foo {{\n    bar = baz\n  }}.bar)\n  \"\"\""
        )),
        [
            "Suppress 'TypeMismatch' for property 'bar'",
            "Suppress 'TypeMismatch' for property 'text'"
        ]
    );
}
