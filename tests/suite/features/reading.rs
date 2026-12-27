//! What an editor shows among the code: hints, colours, and what a call takes.

use lsp_types::{HoverContents, InlayHintLabel, ParameterLabel, Position, Range};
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

/// The first line of the pop-up at the caret in the module written last.
fn hovered(modules: &[(&str, &str)]) -> String {
    let mut editor = Editor::empty();
    for (name, text) in modules {
        editor.write(name, text);
    }
    let hover = editor.request().hover(editor.caret).unwrap();
    let HoverContents::Markup(content) = hover.contents else {
        panic!("not Markdown");
    };
    content.value.lines().nth(1).unwrap().to_owned()
}

/// hk lists its steps like this, each in a module of its own.
#[test]
fn what_has_no_type_is_shown_with_that_of_its_value() {
    let step = ("Config.pkl", "class Step { glob: String }");
    let one = (
        "steps/one.pkl",
        "import \"../Config.pkl\"\none = new Config.Step { glob = \"*\" }",
    );
    let all = (
        "All.pkl",
        "import \"Config.pkl\"\none = import(\"steps/one.pkl\").one\n\
         two = (one) { glob = \"a\" }\nthree = if (true) two else one\n\
         steps = List(three)\nmore = import(\"steps/one.pkl\")\n\
         function make(n) = new Config.Step { glob = n }",
    );
    for (code, expected) in [
        ("a = All.on<caret>e", "one: Step"),
        ("a = All.tw<caret>o", "two: Step"),
        ("a = All.thre<caret>e", "three: Step"),
        ("a = All.step<caret>s", "steps: List<Step>"),
        ("a = import(\"All.pkl\").tw<caret>o", "two: Step"),
        ("a = All.more.on<caret>e", "one: Step"),
        ("a = All.steps.first.glo<caret>b", "glob: String"),
        ("a = All.make(\"b\").glo<caret>b", "glob: String"),
        (
            "a = All.steps\nb = a.map((it) -> it.glo<caret>b)",
            "glob: String",
        ),
        ("<caret>a = All.two", "a: Step"),
    ] {
        let main = format!("import \"All.pkl\"\n{code}");
        let hover = hovered(&[step, one, all, ("main.pkl", &main)]);
        assert_eq!(hover, expected, "{code}");
    }
}

const CLASSES: &str = "class Step { glob: String; u = 1 }\nclass Other { glob: Int }\n";

/// Modules that replace what others have.
fn late_bound(main: &str) -> String {
    let base = format!(
        "open module base\n{CLASSES}a = 1\nb = a\nc: Int|String = 1\nn = null\n\
         s = new Step {{ glob = \"q\" }}\nt = s\nfixed fs = new Step {{ glob = \"q\" }}\n\
         function f() = a\nlocal l = 1\nk = l"
    );
    let base_uri = "base.pkl";
    let amending = format!(
        "amends \"{base_uri}\"\na = \"x\"\ns = new Other {{ glob = 1 }}\nn = missing.thing"
    );
    let extending = format!("extends \"{base_uri}\"\na = 1.5\ne = a");
    let all = "more = import(\"am.pkl\")\nstep = (import(\"base.pkl\").s) { u = \"str\" }";
    hovered(&[
        ("base.pkl", &base),
        ("am.pkl", &amending),
        ("ex.pkl", &extending),
        ("All.pkl", all),
        ("main.pkl", main),
    ])
}

#[test]
fn a_value_counts_for_the_module_that_has_it() {
    for (main, expected) in [
        ("x = import(\"base.pkl\").<caret>a", "a: Int"),
        ("x = import(\"base.pkl\").<caret>b", "b: Int"),
        ("x = import(\"base.pkl\").<caret>c", "c: Int|String"),
        ("x = import(\"base.pkl\").<caret>f()", "function f(): Int"),
        ("x = import(\"am.pkl\").<caret>a", "a: \"x\""),
        ("x = import(\"am.pkl\").<caret>s", "s: Other"),
        ("x = import(\"am.pkl\").<caret>k", "k: Int"),
        ("x = import(\"ex.pkl\").<caret>a", "a: Float"),
        ("x = import(\"ex.pkl\").<caret>e", "e: Float"),
        ("import \"am.pkl\"\nx = am.<caret>a", "a: \"x\""),
        // However it is reached.
        ("local m = import(\"am.pkl\")\nx = m.<caret>a", "a: \"x\""),
        ("x = (import(\"am.pkl\")).<caret>a", "a: \"x\""),
        ("import \"All.pkl\"\nx = All.more.<caret>a", "a: \"x\""),
        ("a = 1\nx = module.<caret>a", "a: Int"),
        // Nothing can replace this null.
        ("const <caret>n = null", "const n: Null"),
        ("fixed <caret>n = null", "fixed n: Null"),
        // Where it is replaced.
        ("amends \"base.pkl\"\n<caret>a = true", "a: Boolean"),
        ("amends \"base.pkl\"\n<caret>c = 2", "c: Int|String"),
        ("extends \"base.pkl\"\na = true\nd = <caret>a", "a: Boolean"),
        (
            "extends \"base.pkl\"\nc = 2\nd = <caret>c",
            "c: Int | String",
        ),
        ("amends \"base.pkl\"\n<caret>s { glob = \"z\" }", "s: Step"),
        (
            "amends \"base.pkl\"\ns { <caret>glob = \"z\" }",
            "glob: String",
        ),
        (
            "extends \"base.pkl\"\nfixed fs { <caret>glob = \"z\" }",
            "glob: String",
        ),
    ] {
        assert_eq!(late_bound(main), expected, "{main}");
    }
}

#[test]
fn what_could_have_been_replaced_is_unknown() {
    for (main, expected) in [
        // These are made from what the module replaces.
        ("x = import(\"am.pkl\").<caret>b", "b: unknown"),
        ("x = import(\"am.pkl\").<caret>t", "t: unknown"),
        ("x = import(\"am.pkl\").<caret>f()", "function f(): unknown"),
        (
            "import \"am.pkl\"\nx = (am) { a = 1.5 }.<caret>a",
            "a: unknown",
        ),
        (
            "import \"base.pkl\"\nlocal m: base = import(\"am.pkl\")\nx = m.<caret>a",
            "a: \"x\"",
        ),
        (
            "import \"base.pkl\"\nfunction f(m: base) = m.<caret>a",
            "a: unknown",
        ),
        ("import \"All.pkl\"\nx = All.step.<caret>u", "u: unknown"),
        // A value that is not known hides the one it replaces.
        ("x = import(\"am.pkl\").<caret>n", "n: unknown"),
        (
            "amends \"base.pkl\"\n<caret>a = missing.thing",
            "a: unknown",
        ),
        // Null is there to be replaced.
        ("n = null\nz = if (n != null) <caret>n else 1", "n: unknown"),
        // An object is of the written type, of which there is none.
        (
            "amends \"base.pkl\"\n<caret>s = new { glob = 1 }",
            "s: unknown",
        ),
        ("amends \"am.pkl\"\na = super.<caret>a", "a: unknown"),
        (
            "open class A { x = 1 }\nclass B extends A { x = \"s\"; y = super.<caret>x }",
            "x: unknown",
        ),
    ] {
        assert_eq!(late_bound(main), expected, "{main}");
    }
}

#[test]
fn completion_knows_what_a_value_was_replaced_with() {
    let mut editor = Editor::empty();
    editor.write("base.pkl", "a = 1\nb = a");
    editor.write("am.pkl", "amends \"base.pkl\"\na = \"x\"");
    editor.write("main.pkl", "import \"am.pkl\"\nx = am.<caret>");
    let details: Vec<_> = editor
        .completion()
        .into_iter()
        .filter(|item| ["a", "b"].contains(&item.label.as_str()))
        .filter_map(|item| item.detail)
        .collect();
    assert_eq!(details, ["\"x\"", "unknown"]);
}

/// Another module could give it any other value.
#[test]
fn a_presumed_type_is_no_reason_to_report_anything() {
    let text = "a = 1\nb: String = a\nc = a.missing\nd = a ?? 2";
    assert_eq!(super::correct::problems(text), Vec::<String>::new());
}

#[test]
fn modules_that_are_made_of_each_other_are_no_trouble() {
    let a = ("a.pkl", "x = import(\"b.pkl\").x");
    let b = ("b.pkl", "x = import(\"a.pkl\").x");
    let c = ("c.pkl", "x = import(\"c.pkl\").x.x.x");
    for name in ["a", "c"] {
        let main = format!("a = import(\"{name}.pkl\").x.<caret>x\nb = b");
        let mut editor = Editor::empty();
        for (name, text) in [a, b, c, ("main.pkl", &main)] {
            editor.write(name, text);
        }
        editor.request().hover(editor.caret);
    }
}

#[test]
fn a_module_that_is_made_of_itself_over_and_over_is_followed_once() {
    let mut text = String::from("m0 = import(\"m.pkl\")\n");
    for i in 1..40 {
        text += &format!("m{i} = m{0}.m{0}\n", i - 1);
    }
    let main = "import \"m.pkl\"\na = 1\nx = m.m39.<caret>m0";
    assert_eq!(hovered(&[("m.pkl", &text), ("main.pkl", main)]), "m0: m");
}
