//! Types.

use super::{Break, Builder, Doc, Node, NodeKind as K, T, indent_after_first_line};

impl<'s> Builder<'s, '_> {
    pub(super) fn constrained_type(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_by(children, |_, next| {
            if next.kind == K::ConstrainedTypeConstraint {
                Break::Never
            } else {
                self.space_or_line()
            }
        }))
    }

    pub(super) fn union_type(&self, children: &[Node]) -> Doc<'s> {
        let docs = self.join_by(children, |previous, next| {
            if next.is(T::Union) {
                self.space_or_line()
            } else if previous.is(T::Union) {
                Break::Space
            } else {
                Break::Never
            }
        });
        Doc::group(indent_after_first_line(docs, false))
    }

    pub(super) fn function_type(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |_, _| self.space_or_line(),
            |node, next| self.indented_if(next.is_none(), node),
        ))
    }
}
