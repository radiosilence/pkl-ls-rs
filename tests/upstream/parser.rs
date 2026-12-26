//! `ParserSnippetTests`: the shape of the tree.

use pkl_ls::syntax::{Kind, Node, Tree};

use crate::snippets;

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
