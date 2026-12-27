//! Code that something is wrong with, and what is said about it.

use pkl_ls::diagnostics::{self, Change};

use super::correct::problems;
use crate::editor::Editor;

#[test]
fn a_type_alias_that_leads_back_to_itself_is_not_followed() {
    // Each of these takes for ever if it is, with so many ways back.
    problems(
        r"
typealias Json = Null | Boolean | Number | String | Listing<Json> | Mapping<String, Json> |
  List<Json> | Map<String, Json>
typealias Handler = (Handler, Handler, Handler) -> Handler
function isJson(value: Any) = value is Json
function isHandler(value: Any) = value is Handler
json: Json = new Listing { 1 }
",
    );
    problems(
        r"
typealias Odd = Any(!(this is Odd) && !(this is Odd) && !(this is Odd) && !(this is Odd))
odd: Odd = 1
function isOdd(value: Any) = value is Odd
",
    );
}

#[test]
fn a_type_alias_can_be_used_many_times_in_another() {
    let mut text = "typealias T0 = Int\n".to_owned();
    for index in 1..40 {
        let last = index - 1;
        text += &format!("typealias T{index} = T{last} | Pair<T{last}, T{last}>\n");
    }
    text += "function isLast(value: Any) = value is T39\n";
    assert_eq!(problems(&text), Vec::<String>::new());
}

#[test]
fn source_that_the_parser_gives_up_on_is_invalid() {
    for text in [
        "foo {\n  a = 1\nbar {\n  b = 2\n",
        "foo {\n a {\n b {\n}\nx = 1",
    ] {
        assert_eq!(problems(text), ["Invalid syntax."], "{text}");
    }
}

#[test]
fn a_modifier_is_given_to_a_module_with_its_name_in_backticks() {
    let mut editor = Editor::empty();
    let path = editor.write("my-base.pkl", "foo = 1");
    editor.write("main.pkl", r#"extends "my-base.pkl""#);
    let request = editor.request();
    let found = diagnostics::check(request.analysis.workspace, request.file);
    let edits: Vec<_> = found
        .iter()
        .flat_map(|problem| &problem.fixes)
        .filter_map(|fix| match &fix.change {
            Change::Edits(_, edits) => Some((&*fix.title, &*edits[0].text)),
            _ => None,
        })
        .collect();
    assert_eq!(
        edits,
        [
            ("Make 'my-base' open", "open module `my-base`\n\n"),
            ("Make 'my-base' abstract", "abstract module `my-base`\n\n"),
        ],
        "{}",
        path.display()
    );
}
