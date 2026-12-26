//! `ModuleNameCompletionTest`.

use indexmap::IndexMap;
use pkl_ls::workspace::ProjectMetadata;

use crate::editor::Editor;

/// What completes a module's name, which is one item or none.
fn completed(editor: &Editor) -> Option<String> {
    let mut items = editor.completion();
    assert!(items.len() <= 1, "{items:?}");
    let item = items.pop()?;
    Some(item.insert_text.unwrap_or(item.label))
}

fn in_file(name: &str, text: &str) -> Option<String> {
    let mut editor = Editor::empty();
    editor.write(name, text);
    completed(&editor)
}

fn in_package(name: &str, text: &str) -> Option<String> {
    let mut editor = Editor::empty();
    editor.write("project/PklProject", "amends \"pkl:Project\"");
    editor.sync(
        "project",
        ProjectMetadata {
            package_name: Some("foo.bar".into()),
            package_uri: None,
            declared_dependencies: IndexMap::new(),
            evaluator_settings: None,
            resolved_evaluator_settings: None,
        },
    );
    editor.write(&format!("project/{name}"), text);
    completed(&editor)
}

#[test]
fn a_module_is_named_after_its_file() {
    for (name, text, expected) in [
        ("from-scratch.pkl", "module <caret>", "`from-scratch`"),
        ("from-scratch.pkl", "open module <caret>", "`from-scratch`"),
        ("prefix-match.pkl", "module p<caret>", "`prefix-match`"),
    ] {
        assert_eq!(in_file(name, text).as_deref(), Some(expected), "{text}");
    }
    assert_eq!(in_file("noprefix.pkl", "module x<caret>"), None);
}

#[test]
fn a_module_of_a_package_is_named_after_it() {
    for (name, text, expected) in [
        (
            "baz/from-scratch.pkl",
            "module <caret>",
            "foo.bar.baz.`from-scratch`",
        ),
        ("baz/prefix.pkl", "module f<caret>", "foo.bar.baz.prefix"),
        (
            "baz/partial-name.pkl",
            "module foo.<caret>",
            "bar.baz.`partial-name`",
        ),
        (
            "baz/partial-prefix.pkl",
            "module foo.b<caret>",
            "bar.baz.`partial-prefix`",
        ),
        (
            "baz/partial-file.pkl",
            "module foo.bar.baz.<caret>",
            "`partial-file`",
        ),
        (
            "baz/partial-file.pkl",
            "module foo.bar.baz.p<caret>",
            "`partial-file`",
        ),
    ] {
        assert_eq!(in_package(name, text).as_deref(), Some(expected), "{text}");
    }
    for text in [
        "module x<caret>",
        "module foo.x<caret>",
        "module foo.bar.baz.x<caret>",
    ] {
        assert_eq!(in_package("baz/noprefix.pkl", text), None, "{text}");
    }
}
