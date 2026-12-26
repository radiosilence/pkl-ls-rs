//! What an editor can offer to do about a problem.

use std::ops::Range;

use crate::{
    edit::Edit,
    render,
    syntax::{FileId, Kind, Node},
    workspace::PackageUri,
};

#[derive(Clone, Debug)]
pub struct Fix<'a> {
    pub title: String,
    pub change: Change<'a>,
}

#[derive(Clone, Debug)]
pub enum Change<'a> {
    Edits(FileId, Vec<Edit>),
    /// Adds what a class or module has to define but does not.
    ImplementMembers(Node<'a>),
    Download(PackageUri),
}

impl<'a> Fix<'a> {
    /// Changes the file that `node` is in.
    pub(super) fn edit(title: impl Into<String>, node: Node<'a>, edits: Vec<Edit>) -> Self {
        Self {
            title: title.into(),
            change: Change::Edits(node.tree().file(), edits),
        }
    }

    pub(super) fn delete(title: impl Into<String>, node: Node<'a>, range: Range<usize>) -> Self {
        Self::edit(title, node, vec![Edit::delete(range)])
    }

    pub(super) fn download(package: PackageUri) -> Self {
        Self {
            title: format!("Download package `{package}`"),
            change: Change::Download(package),
        }
    }

    pub(super) fn implement_members(definition: Node<'a>) -> Self {
        Self {
            title: "Implement members".into(),
            change: Change::ImplementMembers(definition),
        }
    }

    /// Adds a modifier to a definition, or to a module, which is called `name`.
    pub(super) fn add_modifier(
        title: impl Into<String>,
        definition: Node<'a>,
        name: &str,
        modifier: Kind,
    ) -> Self {
        let edit = match definition.modified() {
            Some(modified) => {
                let follows = |child: Node<'_>| {
                    !matches!(child.kind(), Kind::DocComment | Kind::Annotation)
                        && !child.kind().is_comment()
                        && order(child.kind()) >= order(modifier)
                };
                let next = modified.children().find(|child| follows(*child));
                let anchor = next.unwrap_or(modified).start();
                Edit::insert(anchor, format!("{} ", modifier.text()))
            }
            // The module does not say what it is called.
            None => {
                let first = definition
                    .extends_or_amends()
                    .or_else(|| definition.children().next());
                Edit::insert(
                    first.map_or(0, Node::start),
                    format!(
                        "{} module {}\n\n",
                        modifier.text(),
                        render::identifier(name)
                    ),
                )
            }
        };
        Self::edit(title, definition, vec![edit])
    }
}

/// Where the formatter puts a modifier among others, and what is no modifier after them all.
fn order(kind: Kind) -> u8 {
    match kind {
        Kind::Abstract | Kind::Open => 0,
        Kind::External => 1,
        Kind::Local | Kind::Hidden => 2,
        Kind::Fixed | Kind::Const => 3,
        _ => 4,
    }
}
