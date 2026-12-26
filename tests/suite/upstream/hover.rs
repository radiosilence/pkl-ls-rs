//! `HoverTest`, `HoverSnippetTests`.

use std::path::Path;

use lsp_types::{HoverContents, Position};
use pkl_ls::{
    features::{Client, Request},
    syntax::Encoding,
    workspace::{Place, Workspace},
};

use super::snippets;
use crate::editor::Editor;

fn text_of(hover: lsp_types::Hover) -> String {
    match hover.contents {
        HoverContents::Markup(markup) => markup.value,
        other => panic!("{other:?}"),
    }
}

fn hover(text: &str) -> String {
    let editor = Editor::with(text);
    let hover = editor.request().hover(editor.caret).unwrap();
    text_of(hover)
}

/// Checks what is shown as code.
#[track_caller]
fn assert_code(text: &str, code: &str) {
    let hover = hover(text);
    let expected = format!("```pkl\n{code}\n```");
    assert!(hover.starts_with(&expected), "{hover}");
}

#[test]
fn what_is_under_the_caret_is_described() {
    snippets::check("hover", |path, text| {
        let caret = text.find("<caret>").unwrap();
        let text = text.replacen("<caret>", "", 1);
        let mut workspace = Workspace::new(Vec::new());
        let place = Place::disk(path);
        workspace.set_text(place.clone(), text, 1);
        let file = workspace.known(&place).unwrap();
        let position = file.position(caret, Encoding::Utf16);
        let client = Client::default();
        let hover = Request::new(&workspace, file, &client).hover(position);
        let directory = snippets::directory("hover").join("input");
        render(file.text(), position, &text_of(hover.unwrap()), &directory)
    });
}

fn render(source: &str, position: Position, hover: &str, directory: &Path) -> String {
    let directory = format!("{}/", Place::disk(directory).uri());
    let mut output = String::new();
    for (line, text) in source.split('\n').enumerate() {
        output += &format!(" {text}\n");
        if line == position.line as usize {
            let caret = " ".repeat(position.character as usize);
            let hover = hover.replace(&directory, "$snippetsDir/");
            let hover: Vec<_> = hover.lines().map(|line| format!("| {line}")).collect();
            // Upstream leaves out the line break after a hover.
            output += &format!("{caret}^\n{}", hover.join("\n"));
        }
    }
    output
}

#[test]
fn documentation_is_shown() {
    let hover = hover(
        "
        /// This is the docs for foo!
        class Fo<caret>o {
        }
        ",
    );
    assert!(hover.starts_with("```pkl\nclass Foo\n```"), "{hover}");
    assert!(hover.contains("This is the docs for foo!"), "{hover}");
}

#[test]
fn a_property_of_an_annotation_is_that_of_its_class() {
    let hover = hover(
        r#"
        class MyAnnotation extends Annotation {
          /// The name.
          name: String
        }

        @MyAnnotation { na<caret>me = "Bob" }
        value: String
        "#,
    );
    assert!(hover.contains("name: String"), "{hover}");
    assert!(hover.contains("The name."), "{hover}");
    assert!(!hover.contains("class MyAnnotation"), "{hover}");
}

#[test]
fn links_in_documentation_lead_somewhere() {
    let editor = Editor::with(
        r#"
        import "main.pkl"

        baz: String

        class Foo {
          /// [bar] [baz] [custom *link* text][Foo] [main] [main.Foo] [doFoo()] [main.doFoo()]
          b<caret>ar: String
        }

        function doFoo(): String = "foo"
        "#,
    );
    let hover = text_of(editor.request().hover(editor.caret).unwrap());
    let uri = Place::disk(&editor.path).uri();
    for (label, position) in [
        ("bar", "L7,C3"),
        ("baz", "L3,C1"),
        ("custom *link* text", "L5,C7"),
        ("main", "L1,C1"),
        ("main.Foo", "L5,C7"),
        ("doFoo()", "L10,C10"),
        ("main.doFoo()", "L10,C10"),
    ] {
        let link = format!("[`{label}`]({uri}#{position})");
        assert!(hover.contains(&link), "{link}\n\n{hover}");
    }
}

#[test]
fn links_to_keywords_are_shown_as_code() {
    let hover = hover("/// [true] [false] [null] [gone]\nmyPro<caret>p: Boolean");
    assert!(hover.contains("`true` `false` `null` `gone`"), "{hover}");
}

#[test]
fn links_in_documentation_can_run_a_command() {
    let mut editor = Editor::with("/// [b]\n<caret>a = 1\nb = 1");
    editor.client.opens_files_by_command = true;
    let hover = text_of(editor.request().hover(editor.caret).unwrap());
    assert!(
        hover.contains("[`b`](command:pkl.open.file?%5B%22file%3A%2F%2F"),
        "{hover}"
    );
    assert!(hover.contains("main%2Epkl%22%2C3%2C1%5D)"), "{hover}");
}

#[test]
fn a_method_that_calls_itself_has_a_result_that_is_not_known() {
    assert_code(
        "
        function fi<caret>b(num: UInt) =
          if (num == 0) 0
          else if (num <= 2) 1
          else fib(num - 1) + fib(num - 2)
        ",
        "function fib(num: UInt): unknown",
    );
    assert_code(
        "
        function fib(num: UInt) =
          if (num == 0) 0
          else if (num <= 2) 1
          else fib(num - 1) + fib(num - 2)

        local res<caret> = fib(5)
        ",
        "local res: unknown",
    );
}

#[test]
fn the_type_this_is_shown_as_what_it_is() {
    assert_code(
        "
        class Person {}

        obj: Person = new {
          local sel<caret>f: this = new {}
        }
        ",
        "local self: Person",
    );
    assert_code(
        "open class Person {\n  sel<caret>f: this\n}",
        "self: Person",
    );
}

#[test]
fn types_of_bytes_are_known() {
    let generator = |names| format!("foo {{\n  for ({names} in Bytes(1, 2, 3)) {{ byte }}\n}}");
    assert_code(&generator("idx<caret>, byte"), "idx: Int");
    assert_code(&generator("idx, byte<caret>"), "byte: UInt8");
    assert_code(
        "local foo<caret> = Bytes(1, 2) + Bytes(3, 4)",
        "local foo: Bytes",
    );
    assert_code(
        "local bytes = Bytes(1, 2, 3)\nlocal foo<caret> = bytes[0]",
        "local foo: UInt8",
    );
}

#[test]
fn a_property_transformer_is_given_objects_of_its_class() {
    let transformer = |entry: &str| {
        format!(
            r#"
/// this is foo
class Foo extends ConvertProperty {{
  /// this is bar
  bar: String = "bar"
  render = (_, _) -> Pair(bar, bar)
}}

output {{
  renderer {{
    convertPropertyTransformers {{
      {entry}
    }}
  }}
}}"#
        )
    };
    let hovers = [
        r#"[Foo] { b<caret>ar = "baz" }"#,
        // Disabled in pkl-lsp, where it does not work.
        r#"[Foo] = (it) -> (it) { b<caret>ar = "quux" }"#,
    ];
    for entry in hovers {
        let hover = hover(&transformer(entry));
        assert!(hover.contains("this is bar"), "{hover}");
    }
    assert_code(
        &transformer(r#"[Foo] = (it) -> (i<caret>t) { bar = "qux" }"#),
        "it: Foo",
    );
}

#[test]
fn the_class_of_a_value_is_known() {
    assert_code(
        "local foo = 0.getClass()\nlocal bar = f<caret>oo",
        "local foo: Class<Int>",
    );
}

#[test]
fn a_property_of_a_reference_has_the_documentation_of_the_real_one() {
    let hover = hover(
        r#"
        import "pkl:ref"

        class Domain extends ref.Domain

        class Bird {
          /// The name of the bird
          name: String
        }

        r: ref.Reference<Domain, Bird>
        res = r.na<caret>me
        "#,
    );
    // pkl-lsp qualifies the names of types in references, and nowhere else.
    assert!(hover.contains("name: Reference<Domain, String>"), "{hover}");
    assert!(hover.contains("The name of the bird"), "{hover}");
}

#[test]
fn a_link_is_shown_as_its_label() {
    for (link, label) in [
        ("[name][Person.name]", "name"),
        ("[Person.name]", "Person.name"),
    ] {
        let editor = Editor::with(&format!(
            "/// This is a person with a cool {link}\nclass Person<caret> {{\n  name: String\n}}"
        ));
        let hover = text_of(editor.request().hover(editor.caret).unwrap());
        let uri = Place::disk(&editor.path).uri();
        let expected = format!("This is a person with a cool [`{label}`]({uri}#L3,C3)");
        assert!(hover.contains(&expected), "{hover}");
    }
}
