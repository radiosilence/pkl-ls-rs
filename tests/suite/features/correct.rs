//! Code in Apple's pkl-pantry that works, and in which nothing is to be reported.

use pkl_ls::diagnostics;

use crate::editor::Editor;

fn problems(text: &str) -> Vec<String> {
    let editor = Editor::with(text);
    let request = editor.request();
    diagnostics::check(&request.analysis, request.file)
        .into_iter()
        .map(|problem| problem.message)
        .collect()
}

#[track_caller]
fn assert_correct(text: &str) {
    assert_eq!(problems(text), Vec::<String>::new());
}

#[test]
fn a_function_for_what_is_not_null_need_not_take_null() {
    assert_correct(
        r"
id: String?
parse = (it: String) -> it.length
length: Int? = id?.ifNonNull(parse)
other: Int? = id.ifNonNull(parse)
",
    );
}

#[test]
fn map_non_null_leaves_out_null() {
    assert_correct(
        r#"
class Step {
  uses: String?
}
steps: List<Step>
isLocal = (it: String) -> it.startsWith("./")
local = steps.mapNonNull((it) -> it.uses).filter(isLocal)
first: String = steps.mapNonNull((it) -> it.uses).first
"#,
    );
}

#[test]
fn a_dynamic_object_is_converted_for_what_a_map_can_do() {
    assert_correct(
        r"
value: Mapping | Dynamic
count = value.toMap().fold(0, (sum, _, _) -> sum + 1)
",
    );
    assert_eq!(
        problems("value: Mapping\ncount = value.toMap().fold(0, (sum, _, _) -> sum + 1)"),
        ["`toMap()` conversion is redundant"]
    );
}

#[test]
fn the_parameters_of_a_function_fit_every_alternative() {
    assert_correct(
        r#"
value: Dynamic | Typed
names = value.toMap().fold("", (names, key, _) -> if (key is String) names + key else names)
"#,
    );
}
