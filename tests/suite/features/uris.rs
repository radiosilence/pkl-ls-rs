//! Completing a URI that has more after the caret.

use lsp_types::CompletionTextEdit;

use crate::editor::{Editor, apply};

/// `main.pkl` after accepting an item in it.
#[track_caller]
fn accepted(editor: &mut Editor, text: &str, label: &str) -> String {
    editor.write("main.pkl", text);
    let items = editor.completion();
    let labels: Vec<_> = items.iter().map(|item| item.label.clone()).collect();
    let item = items.into_iter().find(|item| item.label == label);
    let item = item.unwrap_or_else(|| panic!("no {label}: {labels:?}"));
    let Some(CompletionTextEdit::Edit(edit)) = item.text_edit else {
        panic!("{label} replaces nothing");
    };
    apply(editor.request().file, &[edit])
}

#[test]
fn another_version_of_a_package_keeps_the_path() {
    let mut editor = Editor::empty();
    for version in ["1.0.1", "1.1.0"] {
        editor.package(&format!("example.com/k8s@{version}"), &[], &[]);
    }
    let new = "package://example.com/k8s@1.1.0#/";
    assert_eq!(
        accepted(
            &mut editor,
            "import \"package://example.com/k8s@1.0<caret>.1#/api/Pod.pkl\"",
            new
        ),
        format!("import \"{new}api/Pod.pkl\"")
    );
    assert_eq!(
        accepted(
            &mut editor,
            "import \"package://example.com/k8s@1<caret>\"",
            new
        ),
        format!("import \"{new}\"")
    );
    assert_eq!(
        accepted(
            &mut editor,
            "import \"package://exam<caret>ple.com/k9s@1.0.1#/api/Pod.pkl\"",
            "package://example.com/k8s"
        ),
        "import \"package://example.com/k8s@1.0.1#/api/Pod.pkl\""
    );
}

#[test]
fn a_scheme_is_replaced_whole() {
    let mut editor = Editor::empty();
    for (text, label, expected) in [
        ("pack<caret>age://a.b/c", "package://", "package://a.b/c"),
        ("ht<caret>tps://a.b/c", "file:///", "file:///a.b/c"),
        ("pa<caret>", "package://", "package://"),
    ] {
        let text = format!("import \"{text}\"");
        let expected = format!("import \"{expected}\"");
        assert_eq!(accepted(&mut editor, &text, label), expected);
    }
}

#[test]
fn a_dependency_is_replaced_whole() {
    let mut editor = Editor::empty();
    editor.package("example.com/birds@1.0.0", &[], &[]);
    editor.write("PklProject", "amends \"pkl:Project\"");
    let uri = "package://example.com/birds@1.0.0";
    let metadata = serde_json::json!({ "declaredDependencies": { "birds": uri } });
    editor.sync("", serde_json::from_value(metadata).unwrap());
    let project = editor.workspace.projects().next().unwrap();
    let resolved = serde_json::json!({ "type": "remote", "uri": uri });
    let project = pkl_ls::workspace::Project {
        text: String::new(),
        directory: project.directory.clone(),
        metadata: project.metadata.clone(),
        resolved: [(uri.to_owned(), serde_json::from_value(resolved).unwrap())].into(),
    };
    editor.workspace.set_projects([project]);
    assert_eq!(
        accepted(&mut editor, "import \"@bi<caret>rds/Bird.pkl\"", "@birds"),
        "import \"@birds/Bird.pkl\""
    );
}

#[test]
fn a_name_in_a_pattern_means_itself() {
    let mut editor = Editor::empty();
    editor.write("a [b]/c.pkl", "");
    assert_eq!(
        accepted(&mut editor, "import* \"<caret>\"", "a [b]"),
        r#"import* "a \\[b]/""#
    );
    // Pkl decodes a pattern that has a scheme before it matches anything.
    let folder = format!("file://{}/", editor.folder().display());
    assert_eq!(
        accepted(
            &mut editor,
            &format!("import* \"{folder}<caret>\""),
            "a [b]"
        ),
        format!("import* \"{folder}a%20%5C%5Bb%5D/\"")
    );
}
