//! What a caret is on.

use std::ops::Range;

use super::Request;
use crate::{
    analysis::{Bindings, Element, Type},
    syntax::{DocComment, Kind, Node},
    workspace::File,
};

/// Something that a module mentions or defines somewhere.
#[derive(Clone, Debug)]
pub struct Subject<'a> {
    /// What stands for it there.
    pub range: Range<usize>,
    /// The token or comment that it is in.
    pub token: Node<'a>,
    pub target: Target<'a>,
}

#[derive(Clone)]
pub enum Target<'a> {
    Element(Element<'a>),
    /// A value of which only the type is known, as `this`.
    Value(Type<'a>),
    /// The modules that a string names, with what it says.
    Modules(Vec<&'a File>),
}

impl std::fmt::Debug for Target<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Element(element) => write!(f, "{element:?}"),
            Self::Value(ty) => write!(f, "{ty}"),
            Self::Modules(files) => f
                .debug_list()
                .entries(files.iter().map(|file| file.module_name()))
                .finish(),
        }
    }
}

impl<'a> Request<'a> {
    pub fn subject(&self, offset: usize) -> Option<Subject<'a>> {
        let token = self.file.module().token_at(offset)?;
        if token.is(Kind::DocComment) {
            return self.subject_of_doc(token, offset);
        }
        let parent = token.parent()?;
        if parent.is(Kind::StringConstant) {
            let owner = parent.parent()?;
            return owner.kind().has_module_uri().then(|| Subject {
                range: parent.string_contents(),
                token,
                target: Target::Modules(self.imported(owner)),
            });
        }
        let target = match (token.kind(), parent.kind()) {
            (Kind::Identifier, _) => Target::Element(self.analysis.named(token)?),
            (Kind::This, _) => Target::Value(self.analysis.this_type(parent, &Bindings::default())),
            (Kind::ModuleKeyword, Kind::ModuleExpr | Kind::ModuleType) => {
                Target::Element(Element::Node(token.module()))
            }
            (Kind::Super, _) => Target::Element(Element::Node(self.superclass_of(parent)?)),
            (Kind::New, Kind::NewExpr) => Target::Value(self.analysis.expr_type(parent)),
            _ => return None,
        };
        Some(Subject {
            range: token.range(),
            token,
            target,
        })
    }

    /// The modules that an import, or an `extends` or `amends` clause, leads to.
    pub fn imported(&self, owner: Node<'a>) -> Vec<&'a File> {
        if !owner.is_glob() {
            let module = self.analysis.import_target(owner);
            return module
                .map(|it| self.analysis.file(it))
                .into_iter()
                .collect();
        }
        let Some(matches) = self.analysis.glob_matches(owner) else {
            return Vec::new();
        };
        matches
            .places
            .iter()
            .filter_map(|place| self.analysis.workspace.module(place))
            .collect()
    }

    /// What `super` leads to.
    fn superclass_of(&self, access: Node<'a>) -> Option<Node<'a>> {
        self.analysis.parent(access.owner()?)
    }

    fn subject_of_doc(&self, comment: Node<'a>, offset: usize) -> Option<Subject<'a>> {
        let documented = documented(comment)?;
        let text = DocComment::of(comment);
        let part = text
            .links()
            .flat_map(|link| link.parts())
            .find(|(_, range)| range.start <= offset && offset <= range.end);
        let (path, range) = part?;
        let target = self.analysis.doc_target(path, documented)?;
        Some(Subject {
            range,
            token: comment,
            target: Target::Element(Element::Node(target)),
        })
    }
}

/// What a doc comment is about.
pub(super) fn documented(comment: Node<'_>) -> Option<Node<'_>> {
    let parent = comment.parent()?;
    if parent.is(Kind::ModuleHeader) {
        parent.parent()
    } else {
        Some(parent)
    }
}
