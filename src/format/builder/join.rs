//! Puts nodes in a row, and decides what must go between any two of them.

use super::{Break, Builder, Doc, Node, NodeKind as K, T};

impl<'s> Builder<'s, '_> {
    /// `nodes` with `separator` between them, wherever nothing else is needed.
    pub(super) fn join(&self, nodes: &[Node], separator: Break) -> Vec<Doc<'s>> {
        self.join_by(nodes, |_, _| separator)
    }

    pub(super) fn join_by(
        &self,
        nodes: &[Node],
        separator: impl Fn(&Node, &Node) -> Break,
    ) -> Vec<Doc<'s>> {
        self.join_with(nodes, separator, |node, _| self.format(node))
    }

    /// `nodes` as `item` makes them, given each and the one after it. A node alone is only
    /// formatted: what `item` does to it is for the sake of its neighbours.
    pub(super) fn join_with(
        &self,
        nodes: &[Node],
        separator: impl Fn(&Node, &Node) -> Break,
        item: impl Fn(&Node, Option<&Node>) -> Doc<'s>,
    ) -> Vec<Doc<'s>> {
        self.join_exactly(
            nodes,
            |previous, next| self.separator(previous, next, separator(previous, next)),
            item,
        )
    }

    /// [`Self::join_with`], where `separator` has the last word.
    pub(super) fn join_exactly(
        &self,
        nodes: &[Node],
        separator: impl Fn(&Node, &Node) -> Break,
        item: impl Fn(&Node, Option<&Node>) -> Doc<'s>,
    ) -> Vec<Doc<'s>> {
        let mut nodes = nodes.iter().filter(|node| !node.is(T::Semicolon));
        let Some(mut node) = nodes.next() else {
            return Vec::new();
        };
        let mut next = nodes.next();
        if next.is_none() {
            return vec![self.format(node)];
        }
        let mut docs = Vec::with_capacity(2 * nodes.size_hint().0 + 3);
        while let Some(following) = next {
            docs.push(item(node, next));
            push_break(&mut docs, separator(node, following));
            node = following;
            next = nodes.next();
        }
        docs.push(item(node, None));
        docs
    }

    /// What goes between `previous` and `next`: what has to, or else `otherwise`.
    pub(super) fn separator(&self, previous: &Node, next: &Node, otherwise: Break) -> Break {
        self.required_separator(previous, next).unwrap_or(otherwise)
    }

    /// What has to go between two nodes, whatever they are part of.
    pub(super) fn required_separator(&self, previous: &Node, next: &Node) -> Option<Break> {
        let lines = previous.span.lines_to(next.span);
        let kept_lines = if lines > 1 {
            Break::BlankLine
        } else {
            Break::ForcedLine
        };
        if self.ends_in_line_comment(previous) {
            return Some(kept_lines);
        }
        if self.starts_with_comment_on_line_of(previous, next) {
            let starts_with_block = self.tree.leading(next).any(|node| node.is(T::BlockComment));
            return Some(if previous.is(T::LParen) && starts_with_block {
                self.line()
            } else {
                Break::Space
            });
        }
        if self.would_fuse(previous, next) {
            return Some(Break::Space);
        }
        match (previous.kind, next.kind) {
            (K::DocComment, _) => Some(Break::ForcedLine),
            (K::Annotation, _) => Some(self.soft_forced_line()),
            (K::DocCommentLine | K::Token(T::Semicolon | T::Shebang), _) => Some(kept_lines),
            (_, following) if following.is_affix() => Some(kept_lines),
            (K::Token(T::BlockComment), _) => Some(if lines > 0 && !self.is_single_line {
                Break::ForcedLine
            } else {
                Break::Space
            }),
            (
                _,
                K::TypeArgumentList
                | K::TypeAnnotation
                | K::TypeParameterList
                | K::ParameterList
                | K::Token(T::RBracket | T::Question | T::Comma),
            )
            | (K::Token(T::LBracket | T::Not | T::At | T::LPredicate), _) => Some(Break::Never),
            (K::Token(T::Class | T::Function | T::New) | K::ModifierList, _)
            | (_, K::Token(T::Assign | T::LBrace | T::Arrow | T::Class | T::Function))
            | (_, K::ObjectBody) => Some(Break::Space),
            (_, K::DocComment) => Some(Break::BlankLine),
            _ => None,
        }
    }

    /// Whether the last token of `previous` and the first of `next` would be read as another one
    /// with nothing between them: `!!`, `??` or `?.`.
    pub(super) fn would_fuse(&self, previous: &Node, next: &Node) -> bool {
        match self.tree.last_leaf(previous).kind {
            K::Token(T::Not) => self.tree.leading(next).any(|node| node.is(T::Not)),
            K::Token(T::Question) => matches!(
                next.kind,
                K::Token(T::Question) | K::Operator(T::Dot | T::QuestionDot)
            ),
            _ => false,
        }
    }

    /// A new line in code that may have one, and nothing where an interpolation is on one line.
    pub(super) fn soft_forced_line(&self) -> Break {
        if self.is_single_line {
            Break::Never
        } else {
            Break::ForcedLine
        }
    }

    pub(super) fn ends_in_line_comment(&self, node: &Node) -> bool {
        self.tree.last_leaf(node).is(T::LineComment)
    }

    /// Whether `next` starts with a comment on the line that `previous` ends on, which is about
    /// `previous` and stays there.
    fn starts_with_comment_on_line_of(&self, previous: &Node, next: &Node) -> bool {
        self.tree.leading(next).any(|node| {
            node.kind.is_affix()
                && !node.is(T::Semicolon)
                && previous.span.last_line == node.span.first_line
        })
    }

    /// Whether the source has a new line on either side of a node that is `wanted`.
    pub(super) fn has_line_around(&self, nodes: &[Node], wanted: impl Fn(&Node) -> bool) -> bool {
        nodes.windows(2).any(|pair| {
            (wanted(&pair[0]) || wanted(&pair[1])) && pair[0].span.lines_to(pair[1].span) > 0
        })
    }
}

/// Adds a break, unless it is one that prints nothing.
pub(super) fn push_break(docs: &mut Vec<Doc>, kind: Break) {
    if kind != Break::Never {
        docs.push(Doc::Break(kind));
    }
}
