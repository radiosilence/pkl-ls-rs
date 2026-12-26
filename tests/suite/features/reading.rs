//! What an editor shows among the code: hints, colours, and what a call takes.

use lsp_types::{InlayHintLabel, ParameterLabel, Position, Range};
use pkl_ls::features::legend;

use crate::editor::Editor;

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

/// A module with its hints written into it.
fn with_hints(text: &str) -> String {
    let editor = Editor::with(text);
    let request = editor.request();
    let mut text = request.file.text().to_owned();
    let mut hints = request.inlay_hints(EVERYWHERE);
    hints.sort_by_key(|hint| hint.position);
    for hint in hints.into_iter().rev() {
        let InlayHintLabel::String(label) = hint.label else {
            panic!("a label of parts");
        };
        let offset = request.file.offset(hint.position, editor.client.encoding);
        text.insert_str(offset, &format!("‹{label}›"));
    }
    text
}

#[test]
fn hints_name_parameters_and_types() {
    assert_eq!(
        with_hints("a = \"abc\".replaceAll(\"a\", \"b\")"),
        "a = \"abc\".replaceAll(‹pattern:›\"a\", ‹replacement:›\"b\")"
    );
    assert_eq!(
        with_hints("local a = List(1, 2)\nb { for (i, c in a) { c } }"),
        "local a‹: List<Int>› = List(1, 2)\nb { for (i‹: Int›, c‹: Int› in a) { c } }"
    );
    assert_eq!(
        with_hints("a = List(1).map((it) -> it + 1)"),
        "a = List(1).map((it‹: Int›) -> it + 1)"
    );
}

#[test]
fn hints_do_not_say_what_can_be_seen() {
    for text in [
        "local a = 1",
        "local a = new Listing<Int> {}",
        "local a: Int = 1 + 1",
        "a = 1 + 1",
        "a = \"abc\".contains(\"a\")",
        "a = List(1, 2)",
        "function f(foo: Int, bar: Int) = foo\nbar = 1\na = f(module.foo, bar)\nfoo = 1",
    ] {
        assert_eq!(with_hints(text), text);
    }
}

#[test]
fn hints_are_only_given_for_what_is_in_sight() {
    let editor = Editor::with("local a = 1 + 1\nlocal b = 1 + 1\nlocal c = 1 + 1");
    let second_line = Range::new(Position::new(1, 0), Position::new(1, 15));
    let hints = editor.request().inlay_hints(second_line);
    let lines: Vec<_> = hints.iter().map(|hint| hint.position.line).collect();
    assert_eq!(lines, [1]);
}

/// The signature at the caret, with the current parameter in brackets.
fn signature(text: &str) -> Option<String> {
    let editor = Editor::with(text);
    let help = editor.request().signature_help(editor.caret)?;
    let signature = &help.signatures[0];
    let active = help.active_parameter? as usize;
    let mut label = signature.label.clone();
    if let Some(parameter) = signature.parameters.as_ref()?.get(active) {
        let ParameterLabel::LabelOffsets([start, end]) = parameter.label else {
            panic!("a label of text");
        };
        label.insert(end as usize, ']');
        label.insert(start as usize, '[');
    }
    Some(label)
}

#[test]
fn a_call_shows_what_it_takes() {
    let replace = |parameters: &str| Some(format!("replaceAll({parameters}): String"));
    let (first, second) = ("pattern: String|Regex", "replacement: String");
    for text in [
        "a = \"\".replaceAll(<caret>)",
        "a = \"\".replaceAll(<caret>",
        "a = \"\".replaceAll(\"b<caret>\", \"c\")",
        "a { b = \"\".replaceAll(<caret> }\nc = 1",
    ] {
        assert_eq!(
            signature(text),
            replace(&format!("[{first}], {second}")),
            "{text}"
        );
    }
    for text in [
        "a = \"\".replaceAll(\"b\", <caret>)",
        "a = \"\".replaceAll(\"b\", <caret>",
        "a = \"\".replaceAll(\"b\",<caret>\"c\")",
    ] {
        assert_eq!(
            signature(text),
            replace(&format!("{first}, [{second}]")),
            "{text}"
        );
    }
}

#[test]
fn a_call_that_takes_any_number_stays_on_its_last_parameter() {
    let list = signature("a = List(1, 2, <caret>)").unwrap();
    assert!(list.contains("[elements: VarArgs<Element>]"), "{list}");
}

#[test]
fn there_is_no_signature_outside_of_a_call() {
    for text in [
        "a = <caret>\"\".contains(\"\")",
        "a = \"\".contains(\"\")<caret>",
        "a = 1<caret>",
        "function f(a) = 1\nb = f(new Dynamic { <caret> })",
    ] {
        assert_eq!(signature(text), None, "{text}");
    }
}

/// Each name of a module with what it is.
fn tokens(text: &str) -> Vec<String> {
    let editor = Editor::with(text);
    let request = editor.request();
    let legend = legend();
    let (mut line, mut character) = (0, 0);
    let tokens = request.semantic_tokens(None);
    let tokens = tokens.into_iter().map(|token| {
        line += token.delta_line;
        character = if token.delta_line == 0 {
            character + token.delta_start
        } else {
            token.delta_start
        };
        let offset = |character| {
            let position = Position::new(line, character);
            request.file.offset(position, editor.client.encoding)
        };
        let name = &request.file.text()[offset(character)..offset(character + token.length)];
        let kind = &legend.token_types[token.token_type as usize];
        let modifiers = legend.token_modifiers.iter().enumerate();
        let modifiers = modifiers
            .filter(|(bit, _)| token.token_modifiers_bitset & (1 << bit) != 0)
            .map(|(_, modifier)| format!(" {}", modifier.as_str()));
        format!("{name}: {}{}", kind.as_str(), modifiers.collect::<String>())
    });
    tokens.collect()
}

#[test]
fn names_are_coloured_by_what_they_are() {
    assert_eq!(
        tokens(
            r#"
            import "pkl:json" as js

            /// See [Bird].
            @Deprecated
            class Bird { fixed name: String = "a" }

            function f<A>(b: A): Bird = new { name = b }

            p = new js.Parser {}.parse("a")
            q = f(1).name
            "#
        ),
        [
            "js: namespace declaration",
            "Bird: property documentation",
            "Deprecated: decorator defaultLibrary",
            "Bird: class declaration deprecated",
            "name: property declaration readonly",
            "String: class defaultLibrary",
            "f: function declaration",
            "A: typeParameter declaration",
            "b: parameter declaration",
            "A: typeParameter",
            "Bird: class deprecated",
            "name: property readonly",
            "b: parameter",
            "p: property declaration",
            "js: namespace",
            "Parser: class defaultLibrary",
            "parse: method defaultLibrary",
            "q: property declaration",
            "f: function",
            "name: property readonly",
        ]
    );
}
