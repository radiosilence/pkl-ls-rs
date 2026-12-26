//! `ExternalReaderGoToDefinitionTest`, with a reader that is no process. Those are for the tests
//! of the server.

use indexmap::IndexMap;
use lsp_types::{CompletionItem, CompletionTextEdit};
use pkl_ls::{
    diagnostics,
    workspace::{
        Delivery, Element, Place, ProjectMetadata, ReaderCommand, Settings, Spec, Want, Workspace,
    },
};
use serde_json::json;

use crate::editor::Editor;

const MODULES: &[(&str, &str)] = &[
    (
        "/animals/cat.pkl",
        "module fixture.animals.cat\n\nsound: String = \"meow\"\n",
    ),
    (
        "/animals/dog.pkl",
        "open module fixture.animals.dog\n\nsound: String = \"woof\"\n",
    ),
    (
        "/animals/wild/fox.pkl",
        "module fixture.animals.wild.fox\n\nextends \".../dog.pkl\"\n",
    ),
    (
        "/animals/wild/wolf.pkl",
        "module fixture.animals.wild.wolf\n\nextends \"../dog.pkl\"\n",
    ),
];

/// A reader for a scheme. What is its executable here is the scheme that it does serve.
fn readers(scheme: &str, served: &str) -> IndexMap<String, ReaderCommand> {
    let command = ReaderCommand {
        executable: served.into(),
        arguments: None,
        working_dir: None,
    };
    IndexMap::from([(scheme.into(), command)])
}

fn with_settings(scheme: &str, served: &str) -> Editor {
    let mut editor = Editor::empty();
    editor.workspace.set_settings(Settings {
        readers: readers(scheme, served),
        ..Settings::default()
    });
    editor
}

fn add_project(editor: &mut Editor) {
    editor.write("PklProject", "amends \"pkl:Project\"");
    let metadata = json!({
        "declaredDependencies": {},
        "evaluatorSettings": { "externalModuleReaders": readers("fixture", "fixture") },
    });
    let metadata: ProjectMetadata = serde_json::from_value(metadata).unwrap();
    editor.sync("", metadata);
}

fn with_project() -> Editor {
    let mut editor = Editor::empty();
    add_project(&mut editor);
    editor
}

/// Answers whatever is wanted of readers.
fn answer(workspace: &mut Workspace) -> bool {
    let wanted = workspace.take_wanted();
    let is_any = !wanted.is_empty();
    for want in wanted {
        let reader = match &want {
            Want::Reader(reader) => reader.clone(),
            Want::Module(place) | Want::Listing(place) => place.reader().unwrap(),
        };
        let serves = workspace.reader_command(&reader).unwrap().executable == *reader.scheme;
        workspace.deliver(match want {
            Want::Reader(reader) => {
                let is_opaque = &*reader.scheme == "names";
                let spec = Spec {
                    has_hierarchical_uris: !is_opaque,
                    is_globbable: &*reader.scheme != "plain",
                };
                Delivery::Reader(reader, serves.then_some(spec).ok_or("It is not.".into()))
            }
            Want::Module(place) => {
                let Place::External { uri, .. } = &place else {
                    panic!("{place:?} is of no reader");
                };
                let module = MODULES
                    .iter()
                    .find(|(path, _)| serves && *path == &*uri.path);
                let text = module.map(|(_, text)| (*text).to_owned());
                Delivery::Module(place, text)
            }
            Want::Listing(directory) => {
                let Place::External { uri, .. } = &directory else {
                    panic!("{directory:?} is of no reader");
                };
                let elements = if uri.is_opaque() {
                    ["bird.eagle", "bird.owl", "fish.carp"]
                        .map(|name| element(name, false))
                        .to_vec()
                } else if &*uri.scheme == "odd" {
                    vec![element("big cat.pkl", false)]
                } else {
                    let paths = MODULES
                        .iter()
                        .filter_map(|(path, _)| path.strip_prefix(&*uri.path));
                    let mut elements: Vec<_> = paths
                        .map(|path| match path.split_once('/') {
                            Some((name, _)) => element(name, true),
                            None => element(path, false),
                        })
                        .collect();
                    elements.dedup();
                    elements
                };
                Delivery::Listing(directory, elements)
            }
        });
    }
    is_any
}

fn element(name: &str, is_directory: bool) -> Element {
    Element {
        name: name.into(),
        is_directory,
    }
}

/// The URIs of the modules that have the definitions at the caret, and what those are.
fn definitions(editor: &mut Editor, text: &str) -> Vec<(String, String)> {
    editor.write("main.pkl", text);
    loop {
        let found = editor.definitions(|request, definitions| {
            let found = definitions.iter().map(|definition| {
                let file = request.analysis.file(*definition);
                (file.place.uri(), definition.text().to_owned())
            });
            found.collect()
        });
        if !answer(&mut editor.workspace) {
            return found;
        }
    }
}

fn modules(editor: &mut Editor, text: &str) -> Vec<String> {
    let definitions = definitions(editor, text).into_iter();
    definitions.map(|(uri, _)| uri).collect()
}

/// Where `sound` is defined that an imported module inherits.
fn inherited(editor: &mut Editor, uri: &str) -> Vec<(String, String)> {
    let text = format!("import \"{uri}\" as animal\n\nsound = animal.so<caret>und");
    definitions(editor, &text)
}

const SOUND: &str = "sound: String = \"woof\"";

#[test]
fn an_import_leads_to_a_module_of_a_reader() {
    for mut editor in [with_settings("fixture", "fixture"), with_project()] {
        let text = "import \"fixture:/animals/d<caret>og.pkl\"";
        let found = modules(&mut editor, text);
        assert_eq!(found, ["fixture:/animals/dog.pkl"]);
    }
}

#[test]
fn a_member_of_an_imported_module_is_found() {
    let mut editor = with_settings("fixture", "fixture");
    assert_eq!(
        inherited(&mut editor, "fixture:/animals/dog.pkl"),
        [("fixture:/animals/dog.pkl".into(), SOUND.into())]
    );
}

#[test]
fn a_module_of_a_reader_can_name_others_by_relative_paths() {
    // The project is the only one to declare the second reader, which its modules use too.
    for mut editor in [with_settings("fixture", "fixture"), with_project()] {
        for name in ["wolf", "fox"] {
            assert_eq!(
                inherited(&mut editor, &format!("fixture:/animals/wild/{name}.pkl")),
                [("fixture:/animals/dog.pkl".into(), SOUND.into())],
                "{name}"
            );
        }
    }
}

#[test]
fn a_pattern_finds_every_module_that_it_matches() {
    for mut editor in [with_settings("fixture", "fixture"), with_project()] {
        for (pattern, expected) in [
            ("/animals/*.pkl", &["cat", "dog"][..]),
            ("/*/{wild/w*,cat}.pkl", &[]),
            ("/**.pkl", &["cat", "dog", "wild/fox", "wild/wolf"]),
            ("/animals/wild/*.pkl", &["wild/fox", "wild/wolf"]),
            ("/ani[m]als/../animals/c*", &["cat"]),
        ] {
            let text = format!("import* \"fixture:<caret>{pattern}\" as all");
            let expected: Vec<_> = expected
                .iter()
                .map(|name| format!("fixture:/animals/{name}.pkl"))
                .collect();
            assert_eq!(modules(&mut editor, &text), expected, "{pattern}");
        }
    }
}

#[test]
fn names_without_a_hierarchy_are_matched_whole() {
    let mut editor = with_settings("names", "names");
    let text = "import* \"names:bird.<caret>*\" as birds";
    // Such a module cannot be read here, so there is only the list to go by.
    let _ = modules(&mut editor, text);
    let request = editor.request();
    let import = request.file.module().imports().next().unwrap();
    let matches = request.analysis.glob_matches(import).unwrap();
    let uris: Vec<_> = matches.places.iter().map(Place::uri).collect();
    assert_eq!(uris, ["names:bird.eagle", "names:bird.owl"]);
}

#[test]
fn what_a_reader_does_not_have_is_not_found() {
    let mut editor = with_settings("fixture", "fixture");
    let text = "import \"fixture:/animals/no<caret>pe.pkl\"";
    assert!(modules(&mut editor, text).is_empty());
    let text = "nope = import(\"fixture:/animals/nope.pkl\")";
    assert_eq!(problems(&mut editor, text), ["Cannot resolve import."]);
}

#[test]
fn a_reader_that_serves_something_else_has_nothing() {
    let mut editor = with_settings("fixture", "other");
    let text = "import \"fixture:/animals/d<caret>og.pkl\"";
    assert!(modules(&mut editor, text).is_empty());
}

#[test]
fn a_projects_reader_comes_before_that_of_the_settings() {
    let mut editor = with_settings("fixture", "other");
    add_project(&mut editor);
    let text = "import \"fixture:/animals/d<caret>og.pkl\"";
    assert_eq!(modules(&mut editor, text), ["fixture:/animals/dog.pkl"]);
}

#[test]
fn the_editors_uri_of_a_module_is_that_of_the_same_file() {
    for (mut editor, query) in [
        (with_settings("fixture", "fixture"), None),
        (with_project(), Some("project=")),
    ] {
        editor.write("main.pkl", "");
        modules(&mut editor, "import \"fixture:/animals/d<caret>og.pkl\"");
        editor.definitions(|request, definitions| {
            let place = &request.analysis.file(definitions[0]).place;
            let uri = place.lsp_uri();
            assert_eq!(Place::from_uri(&uri), *place);
            let own_query = uri.split_once('?').map(|(_, query)| &query[..8]);
            assert_eq!(own_query, query);
        });
    }
}

fn problems(editor: &mut Editor, text: &str) -> Vec<String> {
    editor.write("main.pkl", text);
    loop {
        let request = editor.request();
        let problems = diagnostics::check(request.analysis.workspace, request.file);
        let problems: Vec<_> = problems.into_iter().map(|it| it.message).collect();
        if !answer(&mut editor.workspace) {
            return problems;
        }
        // Nothing is wrong with what is still on its way.
        assert!(problems.is_empty(), "{problems:?}");
    }
}

#[test]
fn problems_of_patterns_wait_for_the_reader() {
    let mut editor = with_settings("fixture", "fixture");
    let text = "all = import*(\"fixture:/animals/*.pkl\")";
    assert!(problems(&mut editor, text).is_empty());
    let text = "all = import*(\"fixture:/animals/*.yaml\")";
    assert_eq!(problems(&mut editor, text), ["Glob pattern has no matches"]);
    let mut editor = with_settings("plain", "plain");
    let text = "all = import*(\"plain:/*.pkl\")";
    assert_eq!(
        problems(&mut editor, text),
        ["Scheme plain is not globbable"]
    );
}

/// What is offered at the caret, as what is inserted.
fn offered(editor: &mut Editor, text: &str) -> Vec<String> {
    editor.write("main.pkl", text);
    loop {
        let items = editor.completion();
        if !answer(&mut editor.workspace) {
            return items.into_iter().map(inserted).collect();
        }
    }
}

fn inserted(item: CompletionItem) -> String {
    match item.text_edit {
        Some(CompletionTextEdit::Edit(edit)) => edit.new_text,
        other => panic!("{other:?} is no edit"),
    }
}

#[test]
fn schemes_and_paths_of_readers_are_offered() {
    let mut editor = with_settings("fixture", "fixture");
    let schemes = offered(&mut editor, "import \"<caret>\"");
    assert!(schemes.contains(&"fixture:/".into()), "{schemes:?}");
    for (typed, expected) in [
        ("fixture:/", &["animals/"][..]),
        ("fixture:/animals/", &["cat.pkl", "dog.pkl", "wild/"]),
        ("fixture:/animals/wild/w", &["fox.pkl", "wolf.pkl"]),
        ("fixture:", &[]),
    ] {
        let text = format!("import \"{typed}<caret>\"");
        assert_eq!(offered(&mut editor, &text), expected, "{typed}");
    }

    let mut editor = with_settings("odd", "odd");
    assert_eq!(
        offered(&mut editor, "import \"odd:/<caret>\""),
        ["big%20cat.pkl"]
    );
    assert_eq!(editor.completion()[0].label, "big cat.pkl");

    let mut editor = with_settings("names", "names");
    let schemes = offered(&mut editor, "import \"<caret>\"");
    assert!(schemes.contains(&"names:".into()), "{schemes:?}");
    assert_eq!(
        offered(&mut editor, "import \"names:bird.<caret>\""),
        ["names:bird.eagle", "names:bird.owl", "names:fish.carp"]
    );

    let mut editor = with_settings("plain", "plain");
    let schemes = offered(&mut editor, "import* \"<caret>\"");
    assert!(!schemes.contains(&"plain:/".into()), "{schemes:?}");
}
