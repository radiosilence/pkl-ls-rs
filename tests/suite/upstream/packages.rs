//! `GoToDefinitionPackagesTest`, with packages of its own in place of downloaded ones, and
//! `ModulepathResolverTest`.

use pkl_ls::workspace::Place;

use crate::editor::Editor;

const CLUSTER: &str = "example.com/pantry/cluster@1.0.2";

/// An editor whose cache has a package that depends on another.
fn editor() -> Editor {
    let editor = Editor::empty();
    let kinds = "example.com/kinds@1.0.1";
    editor.package(
        CLUSTER,
        &[("kinds", kinds)],
        &[(
            "Cluster.pkl",
            "module cluster.Cluster\n\nimport \"@kinds/api/Deployment.pkl\"\n\n\
             deployments: Mapping<String, Deployment>\n",
        )],
    );
    editor.package(
        kinds,
        &[],
        &[(
            "api/Deployment.pkl",
            "module kinds.api.Deployment\n\nspec: Dynamic\n",
        )],
    );
    editor
}

#[test]
fn a_module_of_a_package_is_found() {
    let mut editor = editor();
    editor.write(
        "main.pkl",
        &format!("amends \"package://{CLUSTER}#/Cluster.pkl<caret>\""),
    );
    editor.definitions(|request, definitions| {
        let file = request.analysis.file(definitions[0]);
        assert!(matches!(file.place, Place::Archive { .. }));
        assert_eq!(file.module_name(), "cluster.Cluster");
        assert_eq!(definitions.len(), 1);
    });
}

#[test]
fn a_module_of_a_package_that_another_depends_on_is_found() {
    let mut editor = editor();
    editor.write(
        "main.pkl",
        &format!(
            r#"
            amends "package://{CLUSTER}#/Cluster.pkl"

            deployments {{
              ["foo"] {{
                spec<caret> {{}}
              }}
            }}
            "#
        ),
    );
    assert_eq!(editor.definition(), "spec: Dynamic");
    editor.definitions(|request, definitions| {
        let file = request.analysis.file(definitions[0]);
        assert_eq!(file.module_name(), "kinds.api.Deployment");
    });
}

#[test]
fn a_package_can_be_searched() {
    let mut editor = editor();
    editor.write(
        "main.pkl",
        &format!("import* \"package://{CLUSTER}#/*.pkl<caret>\""),
    );
    editor.definitions(|_, definitions| assert_eq!(definitions.len(), 1));
}

#[test]
fn the_first_root_of_the_module_path_to_have_a_name_has_it_for_all() {
    let mut editor = Editor::empty();
    for name in ["one/foo.pkl", "one/bar.pkl", "two/foo.pkl", "two/qaz.pkl"] {
        editor.write(name, "");
    }
    editor.set_modulepath(&["one", "two"]);
    let place = |name: &str| Place::disk(&editor.folder().join(name));
    assert_eq!(
        editor.workspace.children(&place("one")),
        ["one/bar.pkl", "one/foo.pkl", "two/qaz.pkl"].map(place)
    );
}
