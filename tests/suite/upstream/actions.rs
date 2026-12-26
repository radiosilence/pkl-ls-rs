//! The tests of quick fixes, `SuppressWarningsTest` and `CodeActionFeatureTest`.

use lsp_types::{CodeAction, Position, Range};

use crate::editor::{Editor, apply};

const EVERYWHERE: Range = Range {
    start: Position {
        line: 0,
        character: 0,
    },
    end: Position {
        line: u32::MAX,
        character: 0,
    },
};

fn actions(editor: &Editor) -> Vec<CodeAction> {
    editor.request().code_actions(EVERYWHERE)
}

fn titles(editor: &Editor) -> Vec<String> {
    let actions = actions(editor).into_iter();
    actions.map(|action| action.title).collect()
}

/// The open module after an action of some title.
#[track_caller]
fn run(editor: &Editor, title: &str) -> String {
    let actions = actions(editor).into_iter();
    let action = actions
        .into_iter()
        .find(|action| action.title == title)
        .unwrap_or_else(|| panic!("no {title}: {:?}", titles(editor)));
    let changes = action.edit.unwrap().changes.unwrap();
    let edits: Vec<_> = changes.into_values().flatten().collect();
    apply(editor.request().file, &edits)
}

/// Asserts what an action makes of a module, both being indented as far as their first lines.
#[track_caller]
fn assert_becomes(title: &str, before: &str, after: &str) {
    assert_eq!(
        run(&Editor::with(before), title),
        Editor::with(after).request().file.text()
    );
}

/// Asserts what implementing members makes of the last of some modules.
#[track_caller]
fn assert_implements(modules: &[(&str, &str)], after: &str) {
    let mut editor = Editor::empty();
    for (name, text) in modules {
        editor.write(name, text);
    }
    assert_eq!(
        run(&editor, "Implement members").trim_end(),
        Editor::with(after).request().file.text()
    );
}

#[test]
fn a_missing_local_is_added() {
    assert_becomes(
        "Add modifier 'local'",
        r#"
        amends "pkl:test"

        foo: String = "Hello"
        "#,
        r#"
        amends "pkl:test"

        local foo: String = "Hello"
        "#,
    );
    assert_becomes(
        "Add modifier 'local'",
        r#"
        amends "pkl:test"

        const foo: String = "Hello"
        "#,
        r#"
        amends "pkl:test"

        local const foo: String = "Hello"
        "#,
    );
}

#[test]
fn an_abstract_method_is_implemented() {
    assert_becomes(
        "Implement members",
        "
        abstract module Foo

        abstract class Base {
          abstract function greet(): String
        }
        class Child extends Base {}
        ",
        "
        abstract module Foo

        abstract class Base {
          abstract function greet(): String
        }
        class Child extends Base {
          function greet(): String = TODO()
        }
        ",
    );
}

#[test]
fn a_fixed_property_is_given_a_value() {
    assert_becomes(
        "Implement members",
        "
        abstract module Foo

        abstract class Base {
          fixed name: String
        }
        class Child extends Base {}
        ",
        "
        abstract module Foo

        abstract class Base {
          fixed name: String
        }
        class Child extends Base {
          fixed name: String = TODO()
        }
        ",
    );
}

#[test]
fn an_abstract_property_is_not_implemented() {
    assert_becomes(
        "Implement members",
        "
        abstract module Foo

        abstract class Base {
          abstract name: String
          abstract function greet(): String
        }
        abstract class Base2 extends Base {}
        class Child extends Base2 {}
        ",
        "
        abstract module Foo

        abstract class Base {
          abstract name: String
          abstract function greet(): String
        }
        abstract class Base2 extends Base {}
        class Child extends Base2 {
          function greet(): String = TODO()
        }
        ",
    );
}

#[test]
fn a_fixed_property_that_has_a_value_is_left_alone() {
    assert_becomes(
        "Implement members",
        r#"
        abstract module Foo

        abstract class Base {
          fixed name: String = "default"
          abstract function greet(): String
        }

        class Child extends Base {}
        "#,
        r#"
        abstract module Foo

        abstract class Base {
          fixed name: String = "default"
          abstract function greet(): String
        }

        class Child extends Base {
          function greet(): String = TODO()
        }
        "#,
    );
}

#[test]
fn members_go_after_those_there_are() {
    assert_becomes(
        "Implement members",
        r#"
        abstract module Foo
        abstract class Base {
          abstract function name(): String
          abstract function age(): Int
        }
        class Child extends Base {
          function name(): String = "Bob"
        }
        "#,
        r#"
        abstract module Foo
        abstract class Base {
          abstract function name(): String
          abstract function age(): Int
        }
        class Child extends Base {
          function name(): String = "Bob"

          function age(): Int = TODO()
        }
        "#,
    );
}

#[test]
fn a_module_implements_members_too() {
    assert_implements(
        &[
            (
                "foo.pkl",
                "abstract module foo\n\nabstract function bar(): Int",
            ),
            ("test.pkl", "extends \"foo.pkl\""),
        ],
        r#"
        extends "foo.pkl"

        function bar(): Int = TODO()
        "#,
    );
}

const CHILD: &str = "import \"foo.pkl\"\n\nclass Child extends foo.Base";

#[test]
fn a_module_that_is_a_type_is_imported() {
    let foo = "
        abstract module foo

        import \"Bar.pkl\"

        abstract class Base {
          abstract function bar(): Bar
        }
        ";
    assert_implements(
        &[("foo.pkl", foo), ("Bar.pkl", ""), ("test.pkl", CHILD)],
        r#"
        import "Bar.pkl"
        import "foo.pkl"

        class Child extends foo.Base {
          function bar(): Bar = TODO()
        }
        "#,
    );
    let foo = "
        abstract module foo

        import \"Bar.pkl\"

        abstract class Base extends Bar
        ";
    let bar = "abstract function foo(): module";
    assert_implements(
        &[("foo.pkl", foo), ("Bar.pkl", bar), ("test.pkl", CHILD)],
        r#"
        import "Bar.pkl"
        import "foo.pkl"

        class Child extends foo.Base {
          function foo(): Bar = TODO()
        }
        "#,
    );
}

const FOO: &str = "
    abstract module foo

    import \"bar.pkl\"

    abstract class Base {
      abstract function bar(): bar.Qux
    }
    ";

#[test]
fn the_module_of_a_type_is_imported() {
    assert_implements(
        &[
            ("foo.pkl", FOO),
            ("bar.pkl", "class Qux"),
            ("test.pkl", CHILD),
        ],
        r#"
        import "bar.pkl"
        import "foo.pkl"

        class Child extends foo.Base {
          function bar(): bar.Qux = TODO()
        }
        "#,
    );
}

#[test]
fn an_import_is_given_another_name_if_its_own_is_taken() {
    assert_implements(
        &[
            ("foo.pkl", FOO),
            ("bar.pkl", "class Qux"),
            (
                "test.pkl",
                r#"
                import "foo.pkl"
                import "other.pkl" as bar

                class Child extends foo.Base
                "#,
            ),
        ],
        r#"
        import "bar.pkl" as bar2
        import "foo.pkl"
        import "other.pkl" as bar

        class Child extends foo.Base {
          function bar(): bar2.Qux = TODO()
        }
        "#,
    );
    assert_implements(
        &[
            ("foo.pkl", FOO),
            ("bar.pkl", "class Qux"),
            (
                "test.pkl",
                r#"
                import "aaa.pkl" as bar2
                import "foo.pkl"
                import "other.pkl" as bar

                class Child extends foo.Base
                "#,
            ),
        ],
        r#"
        import "aaa.pkl" as bar2
        import "bar.pkl" as bar3
        import "foo.pkl"
        import "other.pkl" as bar

        class Child extends foo.Base {
          function bar(): bar3.Qux = TODO()
        }
        "#,
    );
}

#[test]
fn a_comparison_that_reads_as_type_arguments_is_told_apart() {
    for (before, after) in [
        (
            "foo = 1\nbar = 2\nbaz = 3\nres = foo < bar > (baz)",
            "foo = 1\nbar = 2\nbaz = 3\nres = (foo) < bar > (baz)",
        ),
        (
            "foo = 1\nbar = 2\nbaz = 3\nres = module.foo < bar > (baz)",
            "foo = 1\nbar = 2\nbaz = 3\nres = (module.foo) < bar > (baz)",
        ),
        (
            "open class A { x = 1 }\nbar = 2\nbaz = 3\nclass B extends A { y = super.x < bar > (baz) }",
            "open class A { x = 1 }\nbar = 2\nbaz = 3\nclass B extends A { y = (super.x) < bar > (baz) }",
        ),
    ] {
        assert_becomes("Wrap left-hand side with parentheses", before, after);
    }
    assert_eq!(
        titles(&Editor::with("res = nope<String>(1)")),
        Vec::<String>::new()
    );
}

const MISMATCH: &str = "const bar: Int?\n\nclass Bar {\n  foo: Int = bar\n}";

#[test]
fn a_warning_is_suppressed_for_anything_around_it() {
    let editor = Editor::with(MISMATCH);
    let property = "Suppress 'TypeMismatch' for property 'foo'";
    let class = "Suppress 'TypeMismatch' for class 'Bar'";
    assert_eq!(titles(&editor), [property, class]);
    assert_eq!(
        run(&editor, property),
        "const bar: Int?\n\nclass Bar {\n  // noinspection TypeMismatch\n  foo: Int = bar\n}"
    );
    assert_eq!(
        run(&editor, class),
        "const bar: Int?\n\n// noinspection TypeMismatch\nclass Bar {\n  foo: Int = bar\n}"
    );
    let editor = Editor::with(&MISMATCH.replace("  foo", "  // noinspection FooBar\n  foo"));
    assert!(run(&editor, property).contains("  // noinspection FooBar,TypeMismatch\n  foo"));
}

#[test]
fn a_module_that_cannot_be_found_leaves_nothing_to_do_elsewhere() {
    let editor = Editor::with(
        r#"
        import "package://pkg.pkl-lang.org/pkl-k8s/k8s@1.2.1#/K8sResource.pkl"

        resources: Listing<K8sResource> = new {}

        output {
          value = resources
          renderer = (K8sResource.output.renderer as YamlRenderer) {
            isStream = true<caret>
          }
        }
        "#,
    );
    let caret = Range::new(editor.caret, editor.caret);
    assert_eq!(editor.request().code_actions(caret), []);
}
