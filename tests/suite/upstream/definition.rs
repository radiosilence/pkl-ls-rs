//! `GoToDefinitionTest`.

use pkl_ls::{syntax::Kind, workspace::Place};

use crate::editor::Editor;

fn definition(text: &str) -> String {
    Editor::with(text).definition()
}

/// The name of the class that the one definition is in, and its text.
fn member_definition(text: &str) -> (String, String) {
    Editor::with(text).definitions(|_, definitions| {
        let [definition] = definitions else {
            panic!("{definitions:?}")
        };
        let class = definition.enclosing(|kind| kind == Kind::Class);
        (
            class
                .and_then(|it| it.name())
                .unwrap_or_default()
                .to_owned(),
            definition.text().to_owned(),
        )
    })
}

fn is(class: &str, text: &str) -> (String, String) {
    (class.to_owned(), text.to_owned())
}

#[test]
fn a_property_in_scope() {
    assert_eq!(definition("prop = 42\n\nmyProp = prop<caret>"), "prop = 42");
}

#[test]
fn a_property_of_this() {
    let found = member_definition(
        r#"
        class MyClass {
          name: String
        }

        value: MyClass = new {
          name<caret> = "Bob"
        }
        "#,
    );
    assert_eq!(found, is("MyClass", "name: String"));
}

#[test]
fn an_annotation() {
    let annotated = |annotation: &str| {
        format!(
            "class MyAnnotation extends Annotation {{\n  name: String\n}}\n\n{annotation}\nvalue: String"
        )
    };
    let class = definition(&annotated("@MyAnnot<caret>ation { name = \"Bob\" }"));
    assert!(class.starts_with("class MyAnnotation"), "{class}");
    let property = member_definition(&annotated("@MyAnnotation { na<caret>me = \"Bob\" }"));
    assert_eq!(property, is("MyAnnotation", "name: String"));
}

#[test]
fn a_method_and_its_parameter() {
    let found = definition("function foo() = 42\n\nresult = fo<caret>o()");
    assert_eq!(found, "function foo() = 42");
    let found = definition("function foo(myParam: String) =\n  myParam<caret> + 5");
    assert_eq!(found, "myParam: String");
}

#[test]
fn a_class() {
    assert_eq!(
        definition("class Person\n\nperson: Person<caret>"),
        "class Person"
    );
    Editor::with("prop: String<caret>").definitions(|request, definitions| {
        assert_eq!(definitions, [request.analysis.base.string]);
    });
}

#[test]
fn an_imported_module() {
    let mut editor = Editor::empty();
    let library = editor.write("lib.pkl", "foo = 1");
    for (text, expected) in [
        (
            "import \"lib.pkl\"\n\nresult = lib.foo<caret>",
            Kind::ClassProperty,
        ),
        ("import \"lib<caret>.pkl\"", Kind::Module),
        ("import \"lib.pkl\"\n\nresult = lib<caret>", Kind::Module),
        ("import \"lib.pkl\"\n\nresult: lib<caret>", Kind::Module),
        ("import \"lib.pkl\" as li<caret>b", Kind::Module),
    ] {
        editor.write("main.pkl", text);
        editor.definitions(|request, definitions| {
            let [definition] = definitions else {
                panic!("{text}: {definitions:?}")
            };
            assert_eq!(definition.kind(), expected, "{text}");
            let file = request.analysis.file(*definition);
            assert_eq!(file.place, Place::disk(&library), "{text}");
        });
    }
}

#[test]
fn the_condition_of_a_when_is_outside_of_its_object() {
    let found = definition(
        r#"
        bar = "module level"
        foo {
          bar = "foo level"
          when (ba<caret>r == 5) { true }
        }
        "#,
    );
    assert_eq!(found, "bar = \"module level\"");
}

#[test]
fn every_module_that_a_pattern_matches() {
    let mut editor = Editor::empty();
    editor.write("foo.pkl", "");
    editor.write("bar.pkl", "");
    for text in [
        "result = import*(\"*.pkl<caret>\")",
        "import* \"*.pkl<caret>\" as all",
        "import* \"*.pkl\" as all\n\nresult = al<caret>l",
    ] {
        editor.write("main.pkl", text);
        editor.definitions(|request, definitions| {
            let names: Vec<_> = definitions
                .iter()
                .map(|module| request.analysis.file(*module).place.name())
                .collect();
            assert_eq!(names, ["bar.pkl", "foo.pkl", "main.pkl"], "{text}");
        });
    }
}

#[test]
fn a_property_of_a_local_s_type() {
    let found = member_definition(
        r#"
        class Person {
            name: String
        }

        foo {
            ["bar"] {
                local r: Person = new {
                    name<caret> = "Bob"
                }
            }
        }
        "#,
    );
    assert_eq!(found, is("Person", "name: String"));
}

/// The places of what the caret is on in `main.pkl`, from the folder.
fn places(editor: &mut Editor, main: &str) -> Vec<String> {
    editor.write("main.pkl", main);
    let folder = Place::disk(editor.folder());
    let shown = |place: &Place| match place {
        Place::Archive { archive, entry } => {
            let archive = folder.path_to(&Place::disk(archive)).unwrap();
            format!("{archive}!/{entry}")
        }
        place => folder.path_to(place).unwrap(),
    };
    editor.definitions(|request, definitions| {
        definitions
            .iter()
            .map(|definition| shown(&request.analysis.file(*definition).place))
            .collect()
    })
}

#[test]
fn a_module_on_the_module_path() {
    let mut editor = Editor::empty();
    editor.write("lib/target.pkl", "");
    editor.write("lib2/target.pkl", "");
    let main = "import \"modulepath:/target<caret>.pkl\"";
    editor.set_modulepath(&["lib2"]);
    assert_eq!(places(&mut editor, main), ["lib2/target.pkl"]);
    editor.set_modulepath(&["lib", "lib2"]);
    assert_eq!(places(&mut editor, main), ["lib/target.pkl"]);
}

#[test]
fn what_modules_on_the_module_path_define() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib", "nested"]);
    editor.write("nested/Target.pkl", "module Target\n\nfield: String");
    let main = r#"
        import "modulepath:/Target.pkl"

        target: Target = new {
          field<caret> = "field"
        }
        "#;
    assert_eq!(places(&mut editor, main), ["nested/Target.pkl"]);

    for import in ["Target.pkl", "modulepath:/Target.pkl"] {
        let stopover = format!("module Stopover\n\nimport \"{import}\"\n\ntarget: Target");
        editor.write("lib/Stopover.pkl", &stopover);
        let main = r#"
            import "modulepath:/Stopover.pkl"

            stopover: Stopover = new {
              target {
                field<caret> = "field"
              }
            }
            "#;
        assert_eq!(places(&mut editor, main), ["nested/Target.pkl"], "{import}");
    }
}

#[test]
fn a_module_in_an_archive_on_the_module_path() {
    let mut editor = Editor::empty();
    editor.archive("lib.jar", &[("dir/target.pkl", "")]);
    editor.set_modulepath(&["lib.jar"]);
    let main = "import \"modulepath:/dir/target<caret>.pkl\"";
    assert_eq!(places(&mut editor, main), ["lib.jar!/dir/target.pkl"]);
}

#[test]
fn a_relative_import_goes_through_the_module_path_in_order() {
    let mut editor = Editor::empty();
    editor.archive("x/z.zip", &[("Bar.pkl", "baz = 1")]);
    editor.write("x/z/Bar.pkl", "baz = 0");
    for import in ["Bar.pkl", "./Bar.pkl"] {
        editor.write("x/y/Foo.pkl", &format!("import \"{import}\"\n\nbar: Bar"));
        let main = r#"
            import "modulepath:/Foo.pkl"

            foo = new Foo {
              bar {
                baz<caret> = 2
              }
            }
            "#;
        editor.set_modulepath(&["x/y", "x/z", "x/z.zip"]);
        assert_eq!(places(&mut editor, main), ["x/z/Bar.pkl"]);
        editor.set_modulepath(&["x/y", "x/z.zip", "x/z"]);
        assert_eq!(places(&mut editor, main), ["x/z.zip!/Bar.pkl"]);
    }
}

#[test]
fn a_relative_import_stays_on_or_off_the_module_path() {
    let mut editor = Editor::empty();
    editor.set_modulepath(&["lib"]);
    editor.write("lib/target.pkl", "value = 1");
    let main = "import \"./target<caret>.pkl\"";
    assert_eq!(places(&mut editor, main), Vec::<String>::new());

    editor.write("External.pkl", "value = 0");
    editor.write(
        "lib/Foo.pkl",
        "import \"../External.pkl\"\n\nother: External",
    );
    let main = r#"
        import "modulepath:/Foo.pkl"

        foo = new Foo {
          other {
            value<caret> = 1
          }
        }
        "#;
    assert_eq!(places(&mut editor, main), Vec::<String>::new());
}

#[test]
fn a_name_is_the_same_with_and_without_backticks() {
    let mut editor = Editor::empty();
    editor.write("module.pkl", "");
    let main = "import \"module.pkl\"\n\nres = `module`<caret>";
    assert_eq!(places(&mut editor, main), ["module.pkl"]);
    assert_eq!(definition("foo = 1\nres = `foo`<caret>"), "foo = 1");
    assert_eq!(definition("`foo` = 1\nres = foo<caret>"), "`foo` = 1");
}

#[test]
fn a_property_of_a_reference() {
    let found = member_definition(
        r#"
        import "pkl:ref"

        class Domain extends ref.Domain

        class Bird {
          name: String
        }

        r: ref.Reference<Domain, Bird>
        res = r.na<caret>me
        "#,
    );
    assert_eq!(found, is("Bird", "name: String"));
    let found = member_definition(
        r#"
        import "pkl:ref"

        typealias MyReference<T> = ref.Reference<Domain, T>

        class Domain extends ref.Domain

        class Bird {
          name: String
        }

        r: MyReference<Listing<Bird>>
        res = r[0].na<caret>me
        "#,
    );
    assert_eq!(found, is("Bird", "name: String"));
}

#[test]
fn what_a_link_in_documentation_names() {
    let linked = |link: &str| {
        format!(
            "/// This is [{link}]\nprop1: String\n\nprop2: String\n\nclass Person {{\n  name: String\n}}"
        )
    };
    assert_eq!(definition(&linked("prop2<caret>")), "prop2: String");
    let found = member_definition(&linked("Person.name<caret>"));
    assert_eq!(found, is("Person", "name: String"));
    let found = definition(&linked("Person<caret>.name"));
    assert!(found.starts_with("class Person"), "{found}");
}

#[test]
fn what_a_link_to_this_or_the_module_names() {
    let kind = |text: &str| {
        Editor::with(text).definitions(|_, definitions| {
            definitions.iter().map(|it| it.kind()).collect::<Vec<_>>()
        })
    };
    assert_eq!(
        kind("module MyModule\n\n/// This is [this<caret>]\nprop1: String"),
        [Kind::Module]
    );
    assert_eq!(
        kind("/// This is [this<caret>]\nclass MyClass"),
        [Kind::Class]
    );
    assert_eq!(
        kind("module MyModule\n\n/// This is like [module<caret>]\nclass MyClass"),
        [Kind::Module]
    );
    let found =
        definition("module MyModule\n\n/// This is like [module.MyClass<caret>]\nclass MyClass");
    assert!(found.ends_with("class MyClass"), "{found}");
    let found = definition(
        "
        module MyModule

        /// The name on MyModule
        name: String

        /// This is like [this.name<caret>]
        class MyClass {
          /// The name inside MyClass
          name: String
        }
        ",
    );
    assert!(found.contains("The name inside MyClass"), "{found}");
}
