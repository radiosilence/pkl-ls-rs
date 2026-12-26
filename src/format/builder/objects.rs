//! Object bodies, their members and generators.

use super::{Break, Builder, Doc, Node, NodeKind as K, T, is_empty};

impl<'s> Builder<'s, '_> {
    pub(super) fn object_body(&self, children: &[Node]) -> Doc<'s> {
        if is_empty(children) {
            return Doc::Text("{}");
        }
        Doc::group(self.join_by(children, |previous, next| {
            if next.kind == K::ObjectParameterList {
                // The list brings its own space.
                Break::Never
            } else if previous.is(T::LBrace) || next.is(T::RBrace) {
                self.kept_line(previous.span.lines_to(next.span) > 0)
            } else {
                self.space_or_line()
            }
        }))
    }

    /// Parameters and their arrow, indented past the members if they do not fit beside the brace.
    pub(super) fn object_parameter_list(&self, children: &[Node]) -> Doc<'s> {
        let mut docs = vec![Doc::Break(self.space_or_line())];
        docs.extend(self.join(children, self.space_or_line()));
        Doc::group(vec![Doc::Indent(vec![Doc::Indent(docs)])])
    }

    pub(super) fn object_members(&self, children: &[Node]) -> Doc<'s> {
        let separator = |previous: &Node, next: &Node| {
            let beside = self.soft(Break::SemicolonOrLine);
            if self.would_continue_member(children, previous, next) {
                return beside;
            }
            let otherwise = match previous.span.lines_to(next.span) {
                0 => beside,
                1 => Break::ForcedLine,
                _ => Break::BlankLine,
            };
            self.separator(previous, next, otherwise)
        };
        Doc::Indent(self.join_exactly(children, separator, |node, _| self.format(node)))
    }

    /// Whether `next` would be read as more of the member before the `comment`, if only a space
    /// were between them: a call, a subscript or a subtraction.
    fn would_continue_member(&self, members: &[Node], comment: &Node, next: &Node) -> bool {
        if !comment.is(T::BlockComment) {
            return false;
        }
        let opens_operand = self
            .tree
            .leading(next)
            .any(|node| node.is(T::LParen) || node.is(T::LBracket) || node.is(T::Minus));
        let before = members.partition_point(|member| member.span.start < comment.span.start);
        opens_operand
            && members[..before]
                .iter()
                .any(|member| !member.kind.is_affix())
    }

    pub(super) fn member_predicate(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |_, _| self.space_or_line(),
            |node, next| self.indented_if(next.is_none() && node.kind != K::ObjectBody, node),
        ))
    }

    pub(super) fn when_generator(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_by(children, |previous, next| {
            let is_beside = previous.kind == K::WhenGeneratorHeader
                || previous.is(T::When)
                || previous.is(T::Else)
                || next.is(T::Else);
            if is_beside {
                Break::Space
            } else {
                self.space_or_line()
            }
        }))
    }

    pub(super) fn when_generator_header(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |previous, next| self.padding(previous, next, self.space_or_line()),
            |node, _| self.indented_if(node.kind.is_proper(), node),
        ))
    }

    pub(super) fn for_generator(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_by(children, |previous, next| {
            if previous.kind == K::ForGeneratorHeader || next.kind == K::ForGeneratorHeader {
                Break::Space
            } else {
                self.space_or_line()
            }
        }))
    }

    pub(super) fn for_generator_header(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_by(children, |previous, next| {
            self.padding(previous, next, Break::Never)
        }))
    }

    pub(super) fn for_generator_definition(&self, children: &[Node]) -> Doc<'s> {
        let docs = self.join_with(
            children,
            |_, next| {
                if next.kind.hugs_previous() {
                    Break::Space
                } else {
                    self.space_or_line()
                }
            },
            |node, _| {
                let kind = node.kind;
                self.indented_if(kind.is_expression() && !kind.hugs_previous(), node)
            },
        );
        Doc::Indent(vec![Doc::group(docs)])
    }
}
