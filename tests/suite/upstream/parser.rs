//! `ParserSnippetTests`, which is about the shape of the tree, and `ParserTest`.

use pkl_ls::syntax::{DocComment, Kind, Node, Tree};

use super::snippets;

#[test]
fn trees_have_the_expected_shape() {
    snippets::check("parser", |_, source| {
        let mut shape = String::new();
        render(Tree::parse(source).root(), 0, &mut shape);
        shape
    });
}

fn render(node: Node<'_>, depth: usize, shape: &mut String) {
    line(shape, depth, &class(node.kind()));
    for child in node.children().filter(|child| !child.kind().is_token()) {
        // pkl-lsp has a node around the name of a type.
        if node.is(Kind::DeclaredType) && child.is(Kind::QualifiedIdentifier) {
            line(shape, depth + 1, "TypeName");
            render(child, depth + 2, shape);
        } else {
            render(child, depth + 1, shape);
        }
    }
}

fn line(shape: &mut String, depth: usize, class: &str) {
    let indent = "  ".repeat(depth);
    shape.push_str(&format!("{indent}Pkl{class}Impl\n"));
}

/// What pkl-lsp calls a kind of node.
fn class(kind: Kind) -> String {
    match kind {
        Kind::AddExpr => "AdditiveExpr",
        Kind::CoalesceExpr => "NullCoalesceExpr",
        Kind::IntExpr => "IntLiteralExpr",
        Kind::MultilineStringExpr => "MultiLineStringLiteral",
        Kind::NotExpr => "LogicalNotExpr",
        Kind::OrExpr => "LogicalOrExpr",
        Kind::StringExpr => "SingleLineStringLiteral",
        Kind::TrueExpr => "TrueLiteralExpr",
        Kind::UnqualifiedAccess => "UnqualifiedAccessExpr",
        kind => return format!("{kind:?}"),
    }
    .to_owned()
}

/// The text of what a module has directly in it, without comments.
fn members(tree: &Tree) -> Vec<&str> {
    let members = tree.root().children().filter(|it| !it.kind().is_comment());
    members.map(Node::text).collect()
}

/// The value of the only member of a module.
fn value(tree: &Tree) -> Node<'_> {
    let property = tree.root().child_of(Kind::ClassProperty).unwrap();
    property.value().unwrap()
}

#[test]
fn text_need_not_be_ascii() {
    let tree = Tree::parse("// a©\nconst `fo©o` = 1\n\nbar = 3\n\n");
    assert_eq!(members(&tree), ["const `fo©o` = 1", "bar = 3"]);
}

#[test]
fn a_string_is_what_its_escapes_stand_for() {
    let string = |text: &str| value(&Tree::parse(text)).string_value();
    let escaped = string(r#"foo = "my \n \u{32} string""#);
    assert_eq!(escaped.as_deref(), Some("my \n 2 string"));
    assert_eq!(string(r#"foo = "my \(inter) string""#), None);
}

#[test]
fn a_multi_line_string_has_the_indentation_of_its_end() {
    let string = |text: &str| value(&Tree::parse(text)).string_value();
    let text = "foo = \"\"\"\n  \n   hello \\\n  world\n  \n  xyz\n  \n  \"\"\"";
    assert_eq!(string(text).as_deref(), Some("\n hello world\n\nxyz\n"));
    assert_eq!(
        string("bar = \"\"\"\n  hello \\\n  \\(inter)\n  \"\"\""),
        None
    );
}

#[test]
fn a_tree_can_be_read_by_another_thread() {
    let tree = Tree::parse("foo = 1");
    let text = std::thread::spawn(move || members(&tree).concat()).join();
    assert_eq!(text.unwrap(), "foo = 1");
}

#[test]
fn an_error_is_a_node() {
    let tree = Tree::parse("foo = bar.]");
    let error = tree.root().children().nth(1).unwrap();
    assert!(error.is(Kind::Error));
    assert_eq!(error.text(), ".]");
}

#[test]
fn a_doc_comment_is_part_of_what_it_is_about() {
    let tree = Tree::parse("/// A doc\n/// comment\nfoo = 1");
    let property = tree.root().children().next().unwrap();
    assert!(property.is(Kind::ClassProperty));
    let comment = property.doc_comment().unwrap();
    assert_eq!(DocComment::of(comment).text.trim_end(), "A doc\ncomment");
}

#[test]
fn an_error_can_be_inside_of_an_expression() {
    let tree = Tree::parse("prop1 = one.]\n  || two");
    let or = value(&tree);
    assert!(or.is(Kind::OrExpr));
    let operands: Vec<_> = or.exprs().map(|it| (it.kind(), it.text())).collect();
    assert_eq!(
        operands,
        [
            (Kind::UnqualifiedAccess, "one"),
            (Kind::UnqualifiedAccess, "two")
        ]
    );
    assert!(or.has(Kind::Or));
    assert_eq!(or.child_of(Kind::Error).unwrap().text(), ".]");
}

#[test]
fn a_comment_before_a_modifier_is_no_modifier() {
    let tree = Tree::parse("// some line comment\nabstract function foo()");
    let method = tree.root().child_of(Kind::ClassMethod).unwrap();
    let modifiers: Vec<_> = method.modifiers().map(Node::kind).collect();
    assert_eq!(modifiers, [Kind::Abstract]);
}
