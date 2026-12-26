//! References and highlights.

use lsp_types::DocumentHighlightKind;
use pkl_ls::workspace::{File, Place};

use crate::editor::Editor;

/// Each reference as `file:line:column`, counted from one.
fn references(editor: &Editor) -> Vec<String> {
    let files: Vec<&File> = editor.workspace.files().collect();
    let mut found: Vec<_> = editor
        .request()
        .references(editor.caret, &files, true)
        .into_iter()
        .map(|location| {
            let place = Place::from_uri(location.uri.as_str());
            let start = location.range.start;
            format!(
                "{}:{}:{}",
                place.name(),
                start.line + 1,
                start.character + 1
            )
        })
        .collect();
    found.sort();
    found
}

#[test]
fn a_property_is_found_wherever_its_type_is_known() {
    let mut editor = Editor::empty();
    editor.write(
        "Bird.pkl",
        "
        open class Bird {
          /// The [name].
          name: String
        }

        open class Parrot extends Bird {
          name: String(!isEmpty)
        }
        ",
    );
    let main = |caret: &str| {
        format!(
            r#"
            import "Bird.pkl"

            /// Not this [name].
            name = "Pigeon"

            bird: Bird.Parrot = new {{
              {caret} = "Polly"
            }}

            shout = bird.name.toUpperCase() + name
            "#
        )
    };
    let expected = [
        "Bird.pkl:2:12",
        "Bird.pkl:3:3",
        "Bird.pkl:7:3",
        "main.pkl:7:3",
        "main.pkl:10:14",
    ];
    editor.write("main.pkl", &main("na<caret>me"));
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(references(&editor), expected);
}

#[test]
fn a_name_in_an_inner_scope_is_another() {
    let editor = Editor::with(
        "
        x = 1

        function f(x<caret>) = x + (let (x = 2) x)

        y = x
        ",
    );
    assert_eq!(references(&editor), ["main.pkl:3:12", "main.pkl:3:17"]);
}

#[test]
fn an_import_is_found_by_the_name_it_goes_by() {
    let mut editor = Editor::empty();
    editor.write("lib.pkl", "class Foo");
    editor.write(
        "main.pkl",
        "import \"lib.pkl\"\n\nfoo: li<caret>b.Foo = new lib.Foo {}\nall = lib",
    );
    assert_eq!(
        references(&editor),
        [
            "main.pkl:1:9",
            "main.pkl:3:20",
            "main.pkl:3:6",
            "main.pkl:4:7"
        ]
    );
}

#[test]
fn a_module_is_found_by_what_leads_to_it() {
    let mut editor = Editor::empty();
    editor.write("a.pkl", "amends \"lib.pkl\"");
    editor.write("b.pkl", "x = import(\"./lib.pkl\").foo");
    editor.write("lib.pkl", "module li<caret>b\n\nfoo = 1");
    assert_eq!(
        references(&editor),
        ["a.pkl:1:9", "b.pkl:1:13", "lib.pkl:1:8"]
    );
}

#[test]
fn highlights_tell_giving_a_value_from_using_it() {
    let editor = Editor::with(
        "
        class Foo {
          a: Int
        }

        foo: Foo = new { a = 1 }
        b = foo.a<caret>
        ",
    );
    let kinds: Vec<_> = editor
        .request()
        .highlights(editor.caret)
        .into_iter()
        .map(|highlight| (highlight.range.start.line, highlight.kind.unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [
            (1, DocumentHighlightKind::WRITE),
            (4, DocumentHighlightKind::WRITE),
            (5, DocumentHighlightKind::READ),
        ]
    );
}
