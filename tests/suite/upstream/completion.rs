//! `CompletionFeatureTest` and `ImplementMembersCompletionTest`.

use crate::editor::Editor;

const SCHEMES: [&str; 5] = ["pkl:", "file:///", "https://", "package://", "modulepath:/"];

fn labels(editor: &Editor) -> Vec<String> {
    let items = editor.completion();
    items.into_iter().map(|item| item.label).collect()
}

fn labels_in(text: &str) -> Vec<String> {
    labels(&Editor::with(text))
}

/// Whether some of the labels are exactly as given.
fn has(labels: &[String], wanted: &str) -> bool {
    labels.iter().any(|label| label == wanted)
}

#[test]
fn an_empty_uri_can_be_of_any_scheme_or_a_file() {
    for text in [
        "amends \"<caret>\"",
        "import \"<caret>\"",
        "res = import(\"<caret>\")",
    ] {
        let expected: Vec<_> = SCHEMES.into_iter().chain(["main.pkl"]).collect();
        assert_eq!(labels_in(text), expected, "{text}");
    }
}

#[test]
fn modules_on_the_module_path() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib"]);
    editor.write("lib/target.pkl", "");
    editor.write("main.pkl", "import \"modulepath:/<caret>\"");
    assert_eq!(labels(&editor), ["target.pkl"]);
}

#[test]
fn the_first_entry_of_the_module_path_wins() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["a", "b"]);
    let target = editor.write("a/target.pkl", "");
    editor.write("b/target.pkl", "");
    editor.write("main.pkl", "import \"modulepath:/<caret>\"");
    let items = editor.completion();
    assert_eq!(items.len(), 1);
    let data = items[0].data.as_ref().unwrap();
    assert_eq!(data["uri"], format!("file://{}", target.display()));
}

#[test]
fn modules_in_an_archive_on_the_module_path() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib.jar"]);
    editor.archive("lib.jar", &[("file.pkl", ""), ("dir/file2.pkl", "")]);
    editor.write("main.pkl", "import \"modulepath:/<caret>\"");
    assert_eq!(labels(&editor), ["dir", "file.pkl"]);
    editor.write("main.pkl", "import \"modulepath:/dir/<caret>\"");
    assert_eq!(labels(&editor), ["file2.pkl"]);
}

#[test]
fn an_absolute_path_on_the_module_path() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib"]);
    editor.write("lib/bar.pkl", "bar = 1");
    editor.write("lib/foo.pkl", "import \"/<caret>\"");
    assert_eq!(labels(&editor), ["bar.pkl", "foo.pkl"]);
}

#[test]
fn a_relative_path_on_the_module_path() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["a", "b"]);
    editor.write("a/bar/baz.pkl", "bar = 1");
    editor.write("b/bar/foo.pkl", "import \"./<caret>\"");
    assert_eq!(labels(&editor), ["baz.pkl", "foo.pkl"]);
}

fn labels_of_reference(referent: &str) -> Vec<String> {
    let labels = labels_in(&format!(
        r#"
        import "pkl:ref"

        class Person {{
          name: String
          age: Int
        }}

        foo: ref.Reference<ref.Domain, {referent}>

        res = foo.<caret>
        "#
    ));
    assert!(!labels.is_empty());
    labels
}

#[test]
fn a_reference_has_the_properties_of_what_it_refers_to() {
    let labels = labels_of_reference("Person");
    assert!(has(&labels, "name") && has(&labels, "age"));
}

#[test]
fn a_reference_does_not_have_what_pkl_does_not_let_it_go_through() {
    let labels = labels_of_reference("Duration");
    assert!(!has(&labels, "ns") && !has(&labels, "d"));
    assert!(!has(&labels_of_reference("Listing"), "default"));
    assert!(!has(&labels_of_reference("Listing<Int>"), "default"));
}

#[test]
fn a_reference_does_not_have_the_output_of_a_module() {
    let mut editor = Editor::empty();
    editor.write("MyModule.pkl", "name: String");
    editor.write(
        "main.pkl",
        r#"
        import "pkl:ref"
        import "MyModule.pkl"

        foo: ref.Reference<ref.Domain, MyModule>

        res = foo.<caret>
        "#,
    );
    let labels = labels(&editor);
    assert!(!has(&labels, "output"));
    assert!(has(&labels, "name"));
}

#[test]
fn the_properties_of_an_object_in_a_fixed_property() {
    let labels = labels_in(
        "
        class Person { name: String }

        open class Base {
          fixed person: Person
        }

        class Child extends Base {
          fixed person {
            n<caret>
          }
        }
        ",
    );
    assert!(has(&labels, "name = "));
}

#[test]
fn a_method_with_and_without_its_type_parameters() {
    let labels = labels_in(
        "
        function x<T>(y: T): String = y.toString()

        res = x<caret>
        ",
    );
    assert!(has(&labels, "x(T)"));
    assert!(has(&labels, "x<T>(T)"));
}

#[test]
fn an_abstract_method_to_implement() {
    let labels = labels_in(
        "
        abstract class Base {
          abstract function bar(): Int
        }

        class MyClass extends Base {
          b<caret>
        }
        ",
    );
    assert!(has(&labels, "function bar(): Int = …"));
}
