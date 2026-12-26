//! What an editor shows of the shape of a module: its outline, folds, selections and links.

use lsp_types::{DocumentSymbol, FoldingRangeKind};
use pkl_ls::features::workspace_symbols;

use crate::editor::{Editor, trim_indent};

/// An outline with a line for each symbol, indented as far as it is nested.
fn outline(symbols: &[DocumentSymbol], indent: usize) -> String {
    let lines = symbols.iter().map(|symbol| {
        let detail = symbol.detail.as_ref().map(|detail| format!(" | {detail}"));
        format!(
            "{:indent$}{:?} {}{}\n{}",
            "",
            symbol.kind,
            symbol.name,
            detail.unwrap_or_default(),
            outline(symbol.children.as_deref().unwrap_or_default(), indent + 2)
        )
    });
    lines.collect()
}

#[test]
fn an_outline_has_what_objects_have_too() {
    let editor = Editor::with(
        r#"
        import "pkl:json"

        class Bird {
          name: String
          function sing(times: Int): String = "la"
        }

        typealias Birds = Listing<Bird>

        const birds: Birds = new {
          new { name = "Swift" }
          1
        }

        cages {
          ["big one"] {
            size = 1
          }
          when (true) {
            [[true]] { size = 2 }
            shut = false
          }
        }

        function count() = 1
        "#,
    );
    assert_eq!(
        outline(&editor.request().document_symbols(), 0),
        trim_indent(
            r#"
            Class Bird
              Property name | String
              Method sing | (times: Int): String
            Interface Birds | Listing<Bird>
            Constant birds | Birds
              Object [0]
                Property name
            Property cages
              Key "big one"
                Property size
              Property shut
            Function count | ()
            "#
        ) + "\n"
    );
}

#[test]
fn symbols_of_a_workspace_are_found_by_some_of_their_letters() {
    let mut editor = Editor::empty();
    editor.write("a.pkl", "class BirdCage { size: Int }\nlocal birds = 1");
    editor.write("b.pkl", "module cages.big\n\nfunction build() = 1");
    let names = |query: &str| -> Vec<_> {
        let workspace = &editor.workspace;
        let files = editor.files();
        workspace_symbols(workspace, &editor.client, &files, query)
            .into_iter()
            .map(|symbol| (symbol.name, symbol.container_name.unwrap_or_default()))
            .collect()
    };
    let named = |name: &str, container: &str| (name.to_owned(), container.to_owned());
    assert_eq!(
        names("bd"),
        [
            named("BirdCage", "a"),
            named("birds", "a"),
            named("build", "cages.big"),
        ]
    );
    assert_eq!(names("size"), [named("size", "BirdCage")]);
    assert_eq!(names("cb"), [named("cages.big", "")]);
}

#[test]
fn bodies_comments_and_imports_fold() {
    let editor = Editor::with(
        r#"
        // One
        // two

        import "pkl:json"
        import "pkl:yaml"

        /// Some
        /// documentation.
        class Bird {
          name: String
        }

        foo { bar = 1 }

        baz = """
          text
          """
        "#,
    );
    let ranges = editor.request().folding_ranges();
    let ranges: Vec<_> = ranges
        .into_iter()
        .map(|range| (range.start_line, range.end_line, range.kind))
        .collect();
    assert_eq!(
        ranges,
        [
            (0, 1, Some(FoldingRangeKind::Comment)),
            (3, 4, Some(FoldingRangeKind::Imports)),
            (6, 7, Some(FoldingRangeKind::Comment)),
            (8, 9, None),
            (14, 15, None),
        ]
    );
}

#[test]
fn a_selection_grows_with_the_source() {
    let editor = Editor::with("foo = List(1, \"a b<caret>\")");
    let request = editor.request();
    let selection = request.selection_ranges(&[editor.caret]).remove(0);
    let steps = std::iter::successors(Some(&selection), |step| step.parent.as_deref());
    let steps: Vec<_> = steps
        .map(|step| (step.range.start.character, step.range.end.character))
        .collect();
    assert_eq!(steps, [(15, 18), (14, 19), (10, 20), (6, 20), (0, 20)]);
}

#[test]
fn a_uri_links_to_its_module() {
    let mut editor = Editor::empty();
    let other = editor.write("other.pkl", "");
    editor.write(
        "main.pkl",
        "amends \"other.pkl\"\n\nimport \"nowhere.pkl\"\nimport \"pkl:json\"",
    );
    let links = editor.request().document_links();
    let links: Vec<_> = links
        .into_iter()
        .map(|link| (link.range.start.line, link.target.unwrap().to_string()))
        .collect();
    assert_eq!(
        links,
        [
            (0, format!("file://{}", other.display())),
            (3, "pkl-lsp://stdlib/json.pkl".to_owned()),
        ]
    );
}

#[test]
fn every_step_of_a_selection_is_in_the_next() {
    for text in [
        "foo = \"<caret>\"",
        "foo = \"<caret>\\(1)\"",
        "foo = \"\"\"<caret>\n\"\"\"",
    ] {
        let editor = Editor::with(text);
        let selection = editor.request().selection_ranges(&[editor.caret]).remove(0);
        let steps: Vec<_> = std::iter::successors(Some(&selection), |it| it.parent.as_deref())
            .map(|step| step.range)
            .collect();
        for step in steps.windows(2) {
            let is_inside = step[1].start <= step[0].start && step[0].end <= step[1].end;
            assert!(is_inside, "{text}: {steps:?}");
        }
    }
}

#[test]
fn what_has_no_name_yet_is_left_out_of_an_outline() {
    let editor = Editor::with("foo = 1\nfunction () = 1\nclass  {}\nbar { [ ] = 1 }");
    let symbols = editor.request().document_symbols();
    assert!(symbols.iter().any(|symbol| symbol.name == "foo"));
    fn names(symbols: &[DocumentSymbol]) -> Vec<&str> {
        let children = symbols.iter().filter_map(|it| it.children.as_deref());
        let own = symbols.iter().map(|symbol| &*symbol.name);
        own.chain(children.flat_map(names)).collect()
    }
    assert!(!names(&symbols).contains(&""), "{symbols:?}");
}
