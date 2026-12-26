//! `UnqualifiedNameResolveTest`: what is in an object is not in scope where an expression in it is
//! evaluated before the object is: in an entry's key, in what a `for` goes through, in the
//! condition of a `when`, and in a spread.

use crate::editor::Editor;

/// The text of what the caret's name stands for, or nothing.
fn resolve(text: &str) -> String {
    Editor::with(text).definitions(|_, definitions| {
        let texts: Vec<_> = definitions.iter().map(|it| it.text()).collect();
        texts.join(" and ")
    })
}

const MEMBERS: [(&str, &str); 2] = [
    ("local foo = List(1)", "fo<caret>o"),
    ("local function foo() = List(1)", "fo<caret>o()"),
];

#[test]
fn an_entry_s_value_sees_the_members_of_its_object() {
    for (member, name) in MEMBERS {
        let resolved = resolve(&format!("res {{\n  {member}\n  [0] = {name}.length\n}}"));
        assert_eq!(resolved, member);
    }
}

#[test]
fn what_is_evaluated_first_does_not_see_the_members_of_its_object() {
    for (member, name) in MEMBERS {
        for around in [
            format!("[{name}.length] = 0"),
            format!("for (x in {name}) {{ x }}"),
            format!("when ({name}.isEmpty) {{ 1 }}"),
            format!("...{name}"),
        ] {
            let resolved = resolve(&format!("res {{\n  {member}\n  {around}\n}}"));
            assert_eq!(resolved, "", "{around}");
        }
    }
}

#[test]
fn what_is_evaluated_first_sees_what_is_around_its_object() {
    for (member, name) in MEMBERS {
        let outer = member.trim_start_matches("local ");
        let resolved = resolve(&format!(
            "{outer}\nres {{\n  {member}\n  [{name}.length] = 0\n}}"
        ));
        assert_eq!(resolved, outer);
    }
}

#[test]
fn an_object_in_a_spread_has_its_own_members() {
    for (member, name) in MEMBERS {
        let resolved = resolve(&format!(
            "res {{\n  ...new Listing {{ {member}; {name} }}\n}}"
        ));
        assert_eq!(resolved, member);
    }
}

/// How a listing has a member and what defines it, and what else can have the name.
const INHERITED: [(&str, &str, &str); 2] = [
    ("le<caret>ngth", "length: Int", "length = 1"),
    (
        "to<caret>List()",
        "function toList(): List<Element>",
        "function toList() = 1",
    ),
];

#[test]
fn an_entry_s_value_sees_what_its_object_inherits() {
    for (name, definition, _) in INHERITED {
        let resolved = resolve(&format!("res = new Listing<Int> {{\n  [0] = {name}\n}}"));
        assert!(resolved.contains(definition), "{resolved}");
    }
}

#[test]
fn what_is_evaluated_first_does_not_see_what_its_object_inherits() {
    for (name, _, outer) in INHERITED {
        for around in [
            format!("[{name}] = 0"),
            format!("for (x in List({name})) {{ x }}"),
            format!("when ({name} == 0) {{ 1 }}"),
            format!("...List({name})"),
        ] {
            let object = format!("res = new Listing<Int> {{\n  {around}\n}}");
            assert_eq!(resolve(&object), "", "{around}");
            let resolved = resolve(&format!("{outer}\n{object}"));
            assert_eq!(resolved, outer, "{around}");
        }
    }
}
