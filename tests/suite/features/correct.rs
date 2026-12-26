//! Code that works, much of it as Apple's pkl-pantry has it, and in which nothing is to be
//! reported.

use pkl_ls::diagnostics::{self, Severity};

use crate::editor::Editor;

pub(super) fn problems(text: &str) -> Vec<String> {
    problems_in(&Editor::with(text))
}

/// What is reported about the document written last.
fn problems_in(editor: &Editor) -> Vec<String> {
    let request = editor.request();
    diagnostics::check(request.analysis.workspace, request.file)
        .into_iter()
        .map(|problem| problem.message)
        .collect()
}

fn errors(text: &str) -> Vec<String> {
    let editor = Editor::with(text);
    let request = editor.request();
    diagnostics::check(request.analysis.workspace, request.file)
        .into_iter()
        .filter(|problem| problem.severity == Severity::Error)
        .map(|problem| problem.message)
        .collect()
}

#[track_caller]
fn assert_correct(text: &str) {
    assert_eq!(problems(text), Vec::<String>::new());
}

/// For what may fail when the program runs, so that a warning is in order.
#[track_caller]
fn assert_no_errors(text: &str) {
    assert_eq!(errors(text), Vec::<String>::new());
}

#[track_caller]
fn assert_errors(text: &str) {
    assert_ne!(errors(text), Vec::<String>::new());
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
files = steps.mapNonNull((it) -> it.uses).filter(isLocal)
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

#[test]
fn a_dynamic_object_may_have_any_property_whatever_else_a_value_may_be() {
    assert_correct(
        r"
open class Foo
typealias Anything = Dynamic
optional: Dynamic?
fromOptional = optional?.bar
aliased: Anything
fromAlias = aliased.bar
united: Dynamic | Foo
fromUnion = united.bar
amended = (united) {
  bar = 1
}
",
    );
}

#[test]
fn what_comes_from_a_module_that_is_not_there_yet_is_not_known() {
    // Nothing is downloaded in a test, so these stay on their way.
    assert_correct(
        r#"
amends "https://example.com/Template.pkl"

import "https://example.com/Library.pkl"

name = "x"
nested {
  size = List(own, other, module_, text)
}
local own: Inherited = new {}
local other: Library.Thing = new {}
local module_: Library = Library
local text = missing + name
"#,
    );
    assert_correct(
        r#"
import "https://example.com/Library.pkl"

@Library.Note
class Foo extends Library.Base {
  size = 1
  text = inherited
}

abstract class Holder {
  fixed foo: Foo
}

class Held extends Holder

foo: Foo = new { other = 1 }
name = foo.name
string: String | Foo = foo
fromUnion = if (string is Foo) string.name else string.length
base: Library.Base = foo
listed: Listing<Int> | Foo = foo
known: Held = foo
"#,
    );
}

#[test]
fn a_class_can_extend_another_by_an_alias() {
    assert_correct(
        r"
open class Base {
  size: Int
}
typealias Alias = Base
class Foo extends Alias {
  size = 1
}
base: Base = new Foo {}
size = new Foo {}.size
",
    );
}

#[test]
fn the_headers_of_nested_generators_are_outside_of_the_object() {
    let mut editor = Editor::empty();
    editor.write(
        "Template.pkl",
        r"
open module Template

regions: List<String>
isProd: Boolean
services: Mapping<String, Int>
",
    );
    editor.write(
        "main.pkl",
        r#"
amends "Template.pkl"

services {
  when (isProd) {
    for (r in regions) {
      when (regions.contains(r)) {
        [r + regions.first] = 1
        ...Map(regions.first, 1)
      }
    }
  }
}
"#,
    );
    assert_eq!(problems_in(&editor), Vec::<String>::new());
}

#[test]
fn an_object_is_skipped_with_all_the_generators_in_it() {
    let editor = Editor::with(
        r#"
name = "outer"
foo: Dynamic = new {
  name = 1
  when (true) {
    for (i in List(1)) {
      [<caret>name] = i
    }
  }
}
"#,
    );
    assert_eq!(editor.definition(), "name = \"outer\"");
}

#[test]
fn integers_can_be_spread_into_a_listing_of_anything_they_are() {
    assert_correct(
        r"
numbers: Listing<Number> = new { ...IntSeq(0, 3) }
anything: Listing<Any> = new { ...IntSeq(0, 3) }
united: Listing<Int | String> = new { ...IntSeq(0, 3) }
small: Listing<UInt8> = new { ...Bytes(0, 3) }
",
    );
    assert_eq!(
        problems("strings: Listing<String> = new { ...IntSeq(0, 3) }").len(),
        1
    );
}

#[test]
fn a_function_for_only_some_elements_is_no_error() {
    assert_no_errors(
        r"
open class Base
class Foo extends Base {
  name: String
}
xs: List<Base>
names = xs.filter((it) -> it is Foo).map((f: Foo) -> f.name)
",
    );
    assert_errors("xs: List<Int>\nnames = xs.map((it: String) -> it)");
}

#[test]
fn a_condition_that_tests_for_a_condition_is_not_decided() {
    assert_correct(
        r#"
foo: String(!(this is Char)) = "hello"
bar: Any(!(this is List<String>)) = List(1)
"#,
    );
    assert_errors(r#"foo: String(!(this is String)) = "hello""#);
    assert_errors(r#"foo: String(this is Int) = "hello""#);
}

#[test]
fn a_failed_test_for_a_condition_or_type_arguments_rules_out_nothing() {
    assert_correct(
        r"
function f(x: Int | String) = if (x is UInt) x else if (x is String) 0 else x.abs
function g(x: Int | String) = if (x is UInt) 0 else (x as Int)
function h(x: List | String): Any = if (x is List<String>) 0 else (x as List)
",
    );
}

#[test]
fn the_version_a_template_needs_is_not_that_of_what_amends_it() {
    let mut editor = Editor::empty();
    editor.write(
        "Template.pkl",
        r#"
@ModuleInfo { minPklVersion = "0.25.0" }
open module Template

foo: Dynamic
"#,
    );
    editor.write(
        "main.pkl",
        r#"
amends "Template.pkl"

foo {
  local const x = 1
  y = x
}
"#,
    );
    assert_eq!(problems_in(&editor), Vec::<String>::new());
}

#[test]
fn this_is_what_the_conditions_around_it_say() {
    assert_correct(
        r#"
typealias Id = Any(this is String && this.length > 0)
typealias Implicit = Any(this is String && length > 0)
typealias InOrder = Any(this is String, length > 0)
typealias Positive = Any(this is Int && this > 0)
typealias Either = Any(this is Null || !(this is String) || this.length > 0)
typealias Whole = (Int | String)(if (this is Int) this > 0 else this.length > 0)
class Foo {
  name: String
}
foos: Listing
named = (foos) {
  [[this is Foo && this.name == "a"]] {
    name = "b"
  }
}
"#,
    );
}

#[test]
fn an_object_has_a_this_of_its_own() {
    let editor = Editor::with(
        r"
class Foo {
  size: Int
}
foo = if (this is Dynamic) 0 else new Foo { size = this.<caret>size }
",
    );
    assert_eq!(editor.definition(), "size: Int");
}

#[test]
fn a_failed_test_narrows_an_alias_of_a_union() {
    assert_correct(
        r#"
typealias IntOrString = Int | String
function f(x: IntOrString) = if (x is Int) x + 1 else x + "a"
function g(x: IntOrString?) = if (x is Int) x + 1 else if (x is Null) 0 else x + "a"
"#,
    );
}

#[test]
fn a_power_has_the_type_of_its_base() {
    assert_correct(
        r"
size: Int = 2 ** 10
half: Float = 2 ** -1
time: Duration = 2.s ** 2
data: DataSize = 2.mb ** 2
float: Float = 2.0 ** 2
",
    );
    assert_errors("size: String = 2 ** 10");
}

#[test]
fn a_property_has_the_default_that_its_type_marks() {
    assert_correct(
        r"
typealias Ports = Int | *Listing<Int>
abstract class Base {
  fixed direct: Int | *Listing<Int>
  fixed third: Int | String | *Listing<Int>
  fixed aliased: Ports
  fixed constrained: (Int | *Listing<Int>)(this is Listing)
}
class Child extends Base
",
    );
    assert_errors(
        r"
abstract class Base {
  fixed port: Listing<Int> | *Int
}
class Child extends Base
",
    );
}

#[test]
fn what_is_not_null_fits_whatever_takes_more_than_null() {
    assert_correct(
        r"
x: NonNull
any: Any = x
maybe: String? = x
has = Map(1, 2).containsKey(x)
",
    );
    assert_eq!(problems("x: NonNull\nnone: Null = x").len(), 1);
}

#[test]
fn type_arguments_that_are_not_given_are_not_known_to_fit() {
    assert_correct(
        r"
function f(x: List) = x is List<String>
function g(x: List) = x as List<String>
function h(x: Map?) = x is Map<String, Int>?
",
    );
    assert_eq!(
        problems("function f(x: List<Int>) = x is List"),
        ["Expression is always 'true'"]
    );
}

#[test]
fn a_doc_comment_can_name_the_type_parameters_of_what_it_is_about() {
    assert_correct(
        r"
/// Maps names to [Value].
typealias ByName<Value> = Mapping<String, Value>
",
    );
}

/// Each function's parameter depends on all calls before it, which are only to be looked at once.
#[test]
fn a_long_chain_of_calls_is_followed() {
    let chain = ".map((it) -> it + 1)".repeat(100);
    let text = format!("local xs = List(1){chain}.map((it) -> it + 0.5)");
    assert_correct(&format!("{text}\nx: Float = xs.first"));
    assert_errors(&format!("{text}\nx: Int = xs.first"));
}

#[test]
fn every_argument_after_the_first_is_of_the_type_of_the_last_parameter() {
    assert_correct("local a: Listing<Int> = new { 1 }\nb = List(1, a, \"c\")\nc = Map(1, 2, 3, 4)");
    assert_correct("a = IntSeq(1, 2)\nb = \"c\".replaceAll(\"d\", \"e\")");
    assert_errors("b = \"c\".replaceAll(\"d\", 1)");
}

#[test]
fn a_test_for_something_wider_takes_nothing_away() {
    for text in [
        "name: String?(this is NonNull && this.length > 0)",
        "name: String?\nx = if (name is NonNull) name.length else 0",
        "name: String\nx = if (name is Any(this != \"\")) name.length else 0",
    ] {
        assert_correct(text);
    }
    let classes =
        "open class Animal { isAlive: Boolean }\nclass Dog extends Animal { name: String }";
    assert_correct(&format!(
        "{classes}\ndog: Dog\nx = if (dog is Animal(isAlive)) dog.name else \"\""
    ));
    // What is tested for still counts where it says more.
    assert_correct(&format!(
        "{classes}\nanimal: Animal\nx = if (animal is Dog(isAlive)) animal.name else \"\""
    ));
    assert_correct("xs: List\nx: Int = if (xs is List<String>) xs.first.length else 0");
}
