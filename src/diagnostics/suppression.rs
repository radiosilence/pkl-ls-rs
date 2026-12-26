//! `// noinspection Foo, Bar`, which suppresses problems in what comes after it.

use super::{Diagnostic, Severity};
use crate::syntax::{Kind, Node};

/// What a comment before it can suppress problems in, and how to call that.
pub fn suppressible(node: Node<'_>) -> Option<&'static str> {
    Some(match node.kind() {
        Kind::Import => "import",
        Kind::Class => "class",
        Kind::TypeAlias => "type alias",
        Kind::ObjectElement => "element",
        Kind::ObjectEntry => "entry",
        Kind::MemberPredicate => "member predicate",
        Kind::ForGenerator => "for generator",
        kind if kind.is_property() => "property",
        kind if kind.is_method() => "method",
        _ => return None,
    })
}

/// The comment right before a node that suppresses something, and what it names.
pub fn noinspection(node: Node<'_>) -> Option<(Node<'_>, impl Iterator<Item = &str>)> {
    let comment = node
        .previous_sibling()
        .filter(|sibling| sibling.is(Kind::LineComment))?;
    let text = comment.text().strip_prefix("//")?.trim_start();
    let names = text
        .strip_prefix("noinspection")?
        .strip_prefix(char::is_whitespace)?;
    let names = names
        .split(',')
        .map_while(|name| name.split_whitespace().next());
    Some((comment, names))
}

impl Diagnostic<'_> {
    /// Whether a comment says not to report this. An error always is reported.
    pub(super) fn is_suppressed(&self) -> bool {
        let Some(group) = self.group.filter(|_| self.severity != Severity::Error) else {
            return false;
        };
        self.node
            .upward()
            .filter(|node| suppressible(*node).is_some())
            .filter_map(noinspection)
            .any(|(_, mut names)| names.any(|name| name == group.name()))
    }
}
