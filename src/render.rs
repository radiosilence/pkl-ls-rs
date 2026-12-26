//! Declarations as text, the way messages and documentation show them.
//!
//! The conditions in types are left out, and so are the modules that names are qualified with.

use std::borrow::Cow;

use crate::{
    format,
    syntax::{Kind, Node},
};

/// A name as it is written, which is with backticks if it is no plain word.
pub fn identifier(name: &str) -> Cow<'_, str> {
    if format::is_identifier(name) {
        name.into()
    } else {
        format!("`{name}`").into()
    }
}

/// What a string of one line has between its quotes, which `hashes` come before, to say something.
pub fn string_contents(value: &str, hashes: &str) -> String {
    let mut contents = String::with_capacity(value.len());
    let mut rest = value.chars().peekable();
    // Two quotes after the opening one would begin a string of several lines.
    let mut is_first = true;
    while let Some(char) = rest.next() {
        let is_at_start = std::mem::take(&mut is_first);
        let escaped = match char {
            '\n' => "n",
            '\r' => "r",
            '\t' => "t",
            // With hashes, these only mean something before others.
            '"' if hashes.is_empty() || is_at_start || rest.peek() == Some(&'#') => "\"",
            '\\' if hashes.is_empty() || rest.peek() == Some(&'#') => "\\",
            char => {
                contents.push(char);
                continue;
            }
        };
        contents.push('\\');
        contents.push_str(hashes);
        contents.push_str(escaped);
    }
    contents
}

/// The hashes that come before a string's quotes, and in its escapes.
pub fn hashes(string: Node<'_>) -> &str {
    let quote = string.child_of(Kind::Quote).map_or("", Node::text);
    quote.trim_end_matches('"')
}

/// `name: Type`, or `_`.
pub fn parameter(parameter: Node<'_>) -> String {
    match parameter.identifier() {
        Some(name) => format!("{}: {}", name.text(), ty(parameter.declared_type())),
        None => "_".into(),
    }
}

/// `(a: Int, b: String)`
pub fn parameters(owner: Node<'_>) -> String {
    format!("({})", join(owner.parameters().map(parameter)))
}

/// `<Key, Value>`, or nothing if there are none.
pub fn type_parameters(owner: Node<'_>) -> String {
    let names = join(owner.type_parameters().filter_map(Node::name));
    if names.is_empty() {
        names
    } else {
        format!("<{names}>")
    }
}

/// A type as it is written, which is unknown if it is not.
pub fn ty(written: Option<Node<'_>>) -> String {
    let Some(written) = written else {
        return "unknown".into();
    };
    let inner = || ty(written.type_child());
    match written.kind() {
        Kind::DeclaredType => {
            let name = written.identifier().map_or("", Node::text);
            let is_known = |argument: Node<'_>| !argument.is(Kind::UnknownType);
            if written.type_arguments().any(is_known) {
                let arguments = written.type_arguments().map(|argument| ty(Some(argument)));
                format!("{name}<{}>", join(arguments))
            } else {
                name.into()
            }
        }
        Kind::NullableType => {
            let is_compound = written
                .type_child()
                .is_some_and(|inner| matches!(inner.kind(), Kind::UnionType | Kind::FunctionType));
            if is_compound {
                format!("({})?", inner())
            } else {
                format!("{}?", inner())
            }
        }
        Kind::ConstrainedType => inner(),
        Kind::ParenthesizedType => format!("({})", inner()),
        Kind::DefaultUnionType => format!("*{}", inner()),
        Kind::UnionType => written
            .types()
            .map(|side| ty(Some(side)))
            .collect::<Vec<_>>()
            .join("|"),
        Kind::FunctionType => {
            let mut types: Vec<_> = written.types().map(|part| ty(Some(part))).collect();
            let result = types.pop().unwrap_or_default();
            format!("({}) -> {result}", types.join(", "))
        }
        _ => written.text().into(),
    }
}

fn join(parts: impl Iterator<Item = impl AsRef<str>>) -> String {
    let mut joined = String::new();
    for part in parts {
        if !joined.is_empty() {
            joined.push_str(", ");
        }
        joined.push_str(part.as_ref());
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Tree;

    #[test]
    fn types_are_shown_without_their_conditions() {
        let shown = |written: &str| {
            let tree = Tree::parse(format!("x: {written}"));
            let property = tree.root().properties().next().unwrap();
            ty(property.declared_type())
        };
        for (written, expected) in [
            ("foo.Bar", "Bar"),
            ("Int( isEven )?", "Int?"),
            ("(Int|String)?", "(Int|String)?"),
            ("*\"a\" | \"b\"", "*\"a\"|\"b\""),
            ("Map< String , unknown >", "Map<String, unknown>"),
            ("Map<unknown,unknown>", "Map"),
            ("(Int,String)->Boolean", "(Int, String) -> Boolean"),
            ("() -> module", "() -> module"),
        ] {
            assert_eq!(shown(written), expected, "{written}");
        }
        assert_eq!(ty(None), "unknown");
    }

    #[test]
    fn names_that_are_no_plain_words_are_quoted() {
        for (name, expected) in [
            ("foo", "foo"),
            ("$é1", "$é1"),
            ("1foo", "`1foo`"),
            ("foo-bar", "`foo-bar`"),
            ("class", "`class`"),
            ("record", "`record`"),
        ] {
            assert_eq!(identifier(name), expected);
        }
    }

    #[test]
    fn strings_are_escaped_as_their_quotes_need() {
        assert_eq!(string_contents("a\"b\\c\n", ""), r#"a\"b\\c\n"#);
        assert_eq!(string_contents("a\"b\\c\n", "#"), r##"a"b\c\#n"##);
    }

    #[test]
    fn methods_are_shown_with_what_they_take() {
        let tree = Tree::parse("function foo<A, B>(a: A, _, `if`) = 1");
        let method = tree.root().methods().next().unwrap();
        assert_eq!(type_parameters(method), "<A, B>");
        assert_eq!(parameters(method), "(a: A, _, `if`: unknown)");
    }
}
