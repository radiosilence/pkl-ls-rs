//! What is offered where, and what accepting it does.

use lsp_types::{CompletionItem, CompletionItemTag, CompletionTextEdit, Documentation};
use pkl_ls::features::resolve_completion;

use crate::editor::{Editor, apply};

fn items(text: &str) -> Vec<CompletionItem> {
    Editor::with(text).completion()
}

fn labels(text: &str) -> Vec<String> {
    items(text).into_iter().map(|item| item.label).collect()
}

#[track_caller]
fn assert_offers(text: &str, expected: &[&str], unexpected: &[&str]) {
    let labels = labels(text);
    for label in expected {
        assert!(labels.iter().any(|it| it == label), "{label} of {labels:?}");
    }
    for label in unexpected {
        assert!(!labels.iter().any(|it| it == label), "{label}: {labels:?}");
    }
}

/// The code that an item with some label inserts.
#[track_caller]
fn code(text: &str, label: &str) -> String {
    let items = items(text);
    let item = items.into_iter().find(|item| item.label == label);
    let item = item.unwrap_or_else(|| panic!("no {label}"));
    item.insert_text.unwrap_or(item.label)
}

/// A module after accepting an item that says what it replaces.
#[track_caller]
fn accepted(editor: &Editor, label: &str) -> String {
    let items = editor.completion();
    let item = items.into_iter().find(|item| item.label == label);
    let item = item.unwrap_or_else(|| panic!("no {label}"));
    let Some(CompletionTextEdit::Edit(edit)) = item.text_edit else {
        panic!("{label} replaces nothing");
    };
    apply(editor.request().file, &[edit])
}

#[test]
fn what_is_nearer_comes_first_and_hides_what_is_further_away() {
    let items = items(
        "
        foo: Int = 1
        bar {
          local foo = \"a\"
          baz = <caret>
        }
        ",
    );
    let named: Vec<_> = items.iter().filter(|item| item.label == "foo").collect();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].detail.as_deref(), Some("\"a\""));
    let rank = |label: &str| {
        let item = items.iter().find(|item| item.label == label).unwrap();
        item.sort_text.clone().unwrap()
    };
    assert!(rank("foo") < rank("NaN") && rank("NaN") < rank("null"));
}

#[test]
fn an_expression_is_no_place_for_a_definition() {
    for text in [
        "foo = 1\nres = <caret>",
        "foo = 1\nres = <caret>\nbar = 2",
        "foo = 1\nres = List(1, <caret>)",
        "foo = 1\nres = if (<caret>) 1 else 2",
        "foo = 1\nres = \"a \\(<caret>) b\"",
        "foo = 1\nres = 1 + <caret>",
        "foo = 1\nfunction bar() = <caret>",
        "foo = 1\nbar { for (a in <caret>) { 1 } }",
    ] {
        assert_offers(
            text,
            &["foo", "true", "this"],
            &["class", "local", "foo = "],
        );
    }
}

#[test]
fn nothing_is_offered_in_text() {
    for text in [
        "foo = \"bar <caret>\"",
        "foo = \"\"\"\n  bar <caret>\n  \"\"\"",
        "// foo <caret>\nbar = 1",
        "/* <caret> */ bar = 1",
        "foo<caret>: Int = 1".replace("foo", "class A { b").as_str(),
    ] {
        let labels = labels(text);
        assert!(
            labels.iter().all(|label| label != "true"),
            "{text}: {labels:?}"
        );
    }
}

#[test]
fn the_name_of_something_new_is_nobodys_guess() {
    for text in [
        "class Fo<caret>",
        "typealias Fo<caret> = Int",
        "function fo<caret>() = 1",
        "function foo(ba<caret>) = 1",
        "import \"pkl:json\" as js<caret>",
    ] {
        assert_eq!(labels(text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn types_where_a_type_is_written() {
    let start = "import \"pkl:json\"\n\nopen class Bird\nclass Cage\n\n";
    assert_offers(
        &format!("{start}foo: <caret>"),
        &["Bird", "Cage", "Int", "json", "unknown"],
        &["true", "foo", "Bird = "],
    );
    assert_offers(
        &format!("{start}foo: List<<caret>>"),
        &["Bird", "String"],
        &["true"],
    );
    assert_offers(
        &format!("{start}foo: json.<caret>"),
        &["Parser"],
        &["Bird", "Int"],
    );
    assert_offers(
        &format!("{start}class Swallow extends <caret>"),
        &["Bird", "json"],
        &["Cage", "Int", "unknown"],
    );
    assert_offers(
        &format!("{start}@<caret>\nclass Swallow"),
        &["Deprecated", "json"],
        &["Bird", "Int"],
    );
    assert_offers(
        &format!("{start}foo = new <caret>"),
        &["Bird", "Cage", "Listing", "json"],
        &["Int", "unknown", "true"],
    );
    assert_offers(
        "function foo<Elem>(a: <caret>) = a",
        &["Elem", "Int"],
        &["true"],
    );
}

#[test]
fn the_class_that_is_asked_for_comes_first() {
    let items = items("class A\nclass B\nfoo: B = new <caret>");
    let first = items.iter().min_by_key(|item| &item.sort_text).unwrap();
    assert_eq!(first.label, "B");
}

#[test]
fn members_of_a_value() {
    assert_offers(
        "class Bird { name: String }\nbird: Bird?\nres = bird?.<caret>",
        &["name", "getClass()"],
        &["length", "true"],
    );
    assert_offers(
        "res = \"a\".<caret>",
        &["length", "toUpperCase()"],
        &["true"],
    );
    assert_offers(
        "open class A { a = 1 }\nclass B extends A { c = super.<caret> }",
        &["a"],
        &["true"],
    );
    let items = items("res = List(1).<caret>");
    let first = items.iter().find(|item| item.label == "first").unwrap();
    assert_eq!(first.detail.as_deref(), Some("Int"));
}

#[test]
fn members_that_a_class_or_module_can_define() {
    let start = "open class Bird { name: String; fixed legs: Int = 2 }\n";
    assert_offers(
        &format!("{start}class Swallow extends Bird {{\n  <caret>\n  age: Int\n}}"),
        &["name = ", "legs = ", "function", "hidden"],
        &["class", "true", "for", "age = "],
    );
    assert_offers(
        "<caret>",
        &["class", "import", "amends", "output {…}"],
        &["true"],
    );
    assert_offers(
        "foo = 1\n<caret>\nbar = 2",
        &["class"],
        &["import", "amends", "foo = "],
    );
    assert_offers("module foo\n<caret>", &["import"], &["module", "amends"]);
    assert_offers("local <caret>\nbar = 2", &["class", "function"], &["true"]);
}

#[test]
fn what_overrides_something_fixed_is_fixed_too() {
    let start = "open class A { fixed b: Int }\nclass C extends A {";
    assert_eq!(code(&format!("{start} <caret> }}"), "b = "), "fixed b = $1");
    assert_eq!(code(&format!("{start} fixed <caret> }}"), "b = "), "b = $1");
}

#[test]
fn a_definition_that_has_its_value_only_gets_a_name() {
    let text = "class A { bar: Int }\na: A = new {\n  ba<caret> = 1\n}";
    assert_offers(text, &["bar"], &["bar = "]);
}

#[test]
fn members_that_an_object_can_have() {
    let class = "class Bird { name: String; fixed legs = 2; cage: Listing<Int> }\n";
    assert_offers(
        &format!("{class}bird: Bird = new {{ <caret> }}"),
        &["name = ", "cage {…}", "when"],
        &["legs = ", "name {…}", "true", "hidden"],
    );
    assert_offers(
        "foo = new Dynamic {\n  <caret>\n}",
        &["for", "true", "foo"],
        &["class"],
    );
    assert_offers(
        &format!("{class}birds: Listing<Bird> = new {{ <caret> }}"),
        &["new {…}", "default {…}", "birds"],
        &["name = "],
    );
}

#[test]
fn entries_of_a_mapping() {
    assert_offers(
        "foo: Mapping<String, Int> = new { <caret> }",
        &["[\"key\"] = ", "default = "],
        &["[\"key\"] {…}", "true"],
    );
    let keys = "typealias Key = \"a\"|\"b\"\nfoo: Mapping<Key, Dynamic> = new { <caret> }";
    assert_offers(keys, &["[\"a\"] {…}", "[\"b\"] = "], &["[\"key\"] = "]);
    assert_eq!(code(keys, "[\"a\"] {…}"), "[\"a\"] {\n  $2\n}");
    assert_eq!(
        code("foo: Mapping<Int, Int> = new { <caret> }", "[123] = "),
        "[$1] = $2"
    );
}

#[test]
fn strings_that_a_type_lists() {
    let start = "typealias Colour = \"red\"|\"pale \\\"blue\\\"\"\nfoo: Colour? = ";
    assert_offers(
        &format!("{start}<caret>"),
        &["\"red\"", "\"pale \\\"blue\\\"\""],
        &["red"],
    );
    let editor = Editor::with(&format!("{start}\"r<caret>e\""));
    assert!(accepted(&editor, "red").ends_with("foo: Colour? = \"red\""));
    let text = accepted(&editor, "pale \"blue\"");
    assert!(
        text.ends_with("foo: Colour? = \"pale \\\"blue\\\"\""),
        "{text}"
    );
    let editor = Editor::with(&format!("{start}#\"<caret>\"#"));
    let text = accepted(&editor, "pale \"blue\"");
    assert!(
        text.ends_with("foo: Colour? = #\"pale \"blue\"\"#"),
        "{text}"
    );
}

#[test]
fn a_function_where_one_is_asked_for() {
    let text = "foo = List(1).fold(\"\", <caret>)";
    assert_eq!(
        code(text, "(result, element) -> …"),
        "(${1:result}, ${2:element}) -> ${3:body}"
    );
    assert_eq!(
        code(
            "foo: (Int, Int, String, String) -> Int = <caret>",
            "(i, j, string1, string2) -> …"
        ),
        "(${1:i}, ${2:j}, ${3:string1}, ${4:string2}) -> ${5:body}"
    );
}

#[test]
fn a_value_can_be_gone_on_with() {
    assert_offers("foo = 1 <caret>", &["is", "as"], &["class", "true"]);
    assert_offers(
        "foo {\n  bar = 1 <caret>\n}",
        &["is", "as"],
        &["for", "true"],
    );
}

#[test]
fn an_implemented_method_brings_the_imports_it_needs() {
    let mut editor = Editor::empty();
    editor.write("lib/Bar.pkl", "class Baz");
    editor.write(
        "lib/base.pkl",
        r#"
        abstract module base

        import "Bar.pkl"

        abstract function foo(a: Listing<Bar.Baz>, `b c`): module
        "#,
    );
    editor.write("main.pkl", "extends \"lib/base.pkl\"\n\nf<caret>\n");
    let items = editor.completion();
    let item = items
        .iter()
        .find(|item| item.label.contains("foo"))
        .unwrap();
    let code = "function foo(a: Listing<Bar.Baz>, `b c`): base = ";
    assert_eq!(item.label, format!("{code}…"));
    assert_eq!(
        item.insert_text.as_deref(),
        Some(&*format!("{code}${{1:TODO()}}"))
    );
    let edits = item.additional_text_edits.as_ref().unwrap();
    assert_eq!(
        apply(editor.request().file, edits),
        "extends \"lib/base.pkl\"\n\nimport \"lib/Bar.pkl\"\nimport \"lib/base.pkl\"\n\nf"
    );
}

#[test]
fn a_part_of_a_path_is_replaced() {
    let mut editor = Editor::empty();
    editor.write("lib/foo bar.pkl", "");
    editor.write("lib/@odd.pkl", "");
    editor.write("main.pkl", "import \"li<caret>c/foo.pkl\"");
    assert_eq!(accepted(&editor, "lib"), "import \"lib/foo.pkl\"");
    editor.write("main.pkl", "import \"li<caret>\"");
    assert_eq!(accepted(&editor, "lib"), "import \"lib/\"");
    editor.write("main.pkl", "import \"lib/f<caret>oo.pkl\"");
    assert_eq!(
        accepted(&editor, "foo bar.pkl"),
        "import \"lib/foo bar.pkl\""
    );
    editor.write("lib/main.pkl", "import \"<caret>\"");
    assert_eq!(accepted(&editor, "@odd.pkl"), "import \"./@odd.pkl\"");
    let uri = format!("file://{}/lib/", editor.folder().display());
    editor.write("main.pkl", &format!("import \"{uri}<caret>\""));
    assert_eq!(
        accepted(&editor, "foo bar.pkl"),
        format!("import \"{uri}foo%20bar.pkl\"")
    );
}

#[test]
fn directories_further_up() {
    let mut editor = Editor::empty();
    editor.write("a.pkl", "");
    editor.write("lib/b.pkl", "");
    editor.write("lib/deep/main.pkl", "amends \".../<caret>\"");
    let labels: Vec<_> = editor.completion().into_iter().map(|it| it.label).collect();
    assert!(labels.starts_with(&["b.pkl".into(), "deep".into(), "a.pkl".into()]));
}

#[test]
fn modules_of_the_standard_library() {
    let editor = Editor::with("import \"pkl:j<caret>x\"");
    assert_eq!(accepted(&editor, "pkl:json"), "import \"pkl:json\"");
    assert_offers("import* \"pkl:<caret>\"", &[], &["pkl:json"]);
}

#[test]
fn links_in_documentation() {
    let class = "class Bird {\n  name: String\n  function sing() = 1\n}\n\n";
    let with = |link: &str| format!("{class}/// See [{link}\nfoo: Int = 1");
    assert_offers(&with("<caret>"), &["Bird", "foo", "Int", "this"], &["for"]);
    assert_offers(&with("<caret>]"), &["Bird"], &[]);
    assert_offers(
        &with("Bird.<caret>]"),
        &["name", "sing()"],
        &["foo", "this"],
    );
    assert_offers(&with("Bird] <caret>"), &[], &["Bird"]);
}

#[test]
fn an_item_is_documented_when_it_is_looked_at() {
    let editor = Editor::with(
        "
        /// Sings.
        @Deprecated { message = \"Too loud.\" }
        function sing() = 1

        res = <caret>
        ",
    );
    let items = editor.completion();
    let item = items
        .into_iter()
        .find(|item| item.label == "sing()")
        .unwrap();
    assert_eq!(item.tags, Some(vec![CompletionItemTag::DEPRECATED]));
    assert_eq!(item.documentation, None);
    let item = resolve_completion(&editor.workspace, &editor.client, item);
    let Some(Documentation::MarkupContent(content)) = item.documentation else {
        panic!("no documentation");
    };
    for part in ["function sing(): Int", "Sings.", "Too loud."] {
        assert!(content.value.contains(part), "{}", content.value);
    }
}

#[test]
fn a_definition_after_the_caret_is_found_too() {
    let editor = Editor::with("res = <caret>\n\n/// A bird.\nbird = 1");
    let items = editor.completion();
    let item = items.into_iter().find(|item| item.label == "bird").unwrap();
    let item = resolve_completion(&editor.workspace, &editor.client, item);
    assert!(format!("{:?}", item.documentation).contains("A bird."));
}

#[test]
fn an_editor_without_snippets_gets_plain_code() {
    let mut editor = Editor::with("foo = <caret>");
    editor.client.snippets = false;
    let items = editor.completion();
    let item = items.iter().find(|item| item.label == "if").unwrap();
    assert_eq!(item.insert_text.as_deref(), Some("if ()  else "));
    assert_eq!(item.insert_text_format, None);
}

#[test]
fn a_function_in_an_object_is_local_once() {
    let function = "function $1($2) = $3";
    let text = "foo {\n  local fu<caret>\n}";
    assert_eq!(code(text, "function"), function);
    assert_offers(text, &[], &["local", "for", "when"]);
    assert_eq!(
        code("foo {\n  fu<caret>\n}", "function"),
        format!("local {function}")
    );
}

#[test]
fn a_method_keeps_its_name_whatever_is_in_it() {
    let text = "function $ref($a) = $a\nx = $r<caret>";
    assert_eq!(code(text, "$ref(unknown)"), r"\$ref(${1:\$a})");
    let mut editor = Editor::with(text);
    editor.client.snippets = false;
    let items = editor.completion();
    let item = items.iter().find(|item| item.label == "$ref(unknown)");
    assert_eq!(item.unwrap().insert_text.as_deref(), Some("$ref($a)"));
}

#[test]
fn no_parameter_is_called_after_a_keyword() {
    assert_eq!(
        code(
            "foo: (Class, Module) -> Int = <caret>",
            "(param1, param2) -> …"
        ),
        "(${1:param1}, ${2:param2}) -> ${3:body}"
    );
}

#[test]
fn a_string_with_hashes_does_not_end_early() {
    for (value, contents) in [
        (r##"say \"#1"##, r##"say \#"#1"##),
        (r#"\"\"x"#, r##"\#""x"##),
        (r#"\""#, r##"\#""##),
    ] {
        let start = format!("typealias T = \"{value}\"\nx: T = ");
        let editor = Editor::with(&format!("{start}#\"<caret>\"#"));
        let items = editor.completion();
        let text = accepted(&editor, &items[0].label);
        assert_eq!(text, format!("{start}#\"{contents}\"#"));
    }
}
