//! Lists of parameters, arguments and constraints.

use super::{Break, Builder, Doc, Node, NodeKind as K, T, is_empty, join::push_break};

impl<'s> Builder<'s, '_> {
    /// A delimited list, for the caller to group.
    pub(super) fn parameters(&self, children: &[Node]) -> Vec<Doc<'s>> {
        if is_empty(children) {
            return vec![Doc::Text("()")];
        }
        self.join_by(children, |previous, next| {
            if next.is(T::RParen) || next.is(T::Greater) {
                self.end_of_list()
            } else if previous.is(T::LParen) || previous.is(T::Less) {
                self.line()
            } else {
                self.space_or_line()
            }
        })
    }

    /// Arguments; `in_pairs` is whether each two of them belong together.
    pub(super) fn argument_list(&self, node: &Node, in_pairs: bool) -> Doc<'s> {
        let children = self.children(node);
        if is_empty(children) {
            return Doc::Text("()");
        }
        let hugs = self.has_hugging_argument(children);
        Doc::group(self.join_with(
            children,
            |previous, next| {
                if !(previous.is(T::LParen) || next.is(T::RParen)) {
                    self.space_or_line()
                } else if hugs {
                    Break::Never
                } else if next.is(T::RParen) {
                    self.end_of_list()
                } else {
                    self.line()
                }
            },
            |child, _| match child.kind {
                K::ArgumentListElements if in_pairs => self.argument_pairs(child),
                K::ArgumentListElements if hugs => self.hugging_arguments(self.children(child)),
                _ => self.format(child),
            },
        ))
    }

    pub(super) fn argument_list_elements(&self, children: &[Node]) -> Doc<'s> {
        Doc::Indent(self.join(children, self.after_comma(children)))
    }

    /// What separates arguments: they stay on lines of their own if any was on one.
    fn after_comma(&self, arguments: &[Node]) -> Break {
        self.kept_line(self.has_line_around(arguments, |node| node.is(T::Comma)))
    }

    /// Arguments of which the last opens on the line of the opening parenthesis and closes on that
    /// of the closing one.
    fn hugging_arguments(&self, arguments: &[Node]) -> Doc<'s> {
        let separator = self.after_comma(arguments);
        let split = arguments
            .iter()
            .rposition(|argument| argument.kind.hugs_previous())
            .unwrap_or_default();
        let (before, last) = arguments.split_at(split);
        let mut docs = Vec::new();
        if let Some(previous) = before.last() {
            docs.push(Doc::group(self.join(before, separator)));
            push_break(&mut docs, self.separator(previous, &last[0], Break::Space));
        }
        docs.push(Doc::group(self.join(last, separator)));
        let ends_in_brace = last
            .last()
            .is_some_and(|node| self.tree.last_leaf(node).is(T::RBrace));
        if !ends_in_brace {
            push_break(&mut docs, self.line());
        }
        Doc::group(docs)
    }

    /// Whether the last argument is a function or an object, and nothing is in the way of it
    /// opening on the line of the call: another such argument, a line comment beside it, or three
    /// or more arguments that are already on lines of their own.
    fn has_hugging_argument(&self, children: &[Node]) -> bool {
        let elements = children
            .iter()
            .find(|child| child.kind == K::ArgumentListElements)
            .map_or(&[][..], |elements| self.children(elements));
        let arguments = || elements.iter().filter(|element| element.kind.is_proper());
        let hugging = arguments().filter(|argument| argument.kind.hugs_previous());
        let Some(last) = elements
            .iter()
            .rposition(|element| element.kind.is_proper())
        else {
            return false;
        };
        let has_line_comment = elements
            .iter()
            .rfind(|node| !node.is(T::Semicolon))
            .is_some_and(|node| node.is(T::LineComment))
            || last > 0 && elements[last - 1].is(T::LineComment);
        elements[last].kind.hugs_previous()
            && !has_line_comment
            && hugging.count() == 1
            && (arguments().count() <= 2
                || !self.has_line_around(elements, |node| node.is(T::Comma)))
    }

    /// Arguments that are each a key and a value, which share a line if they can.
    fn argument_pairs(&self, elements: &Node) -> Doc<'s> {
        let separator = self.after_comma(self.children(elements));
        Doc::Indent(self.join_with(
            &self.pairs(elements),
            |_, _| separator,
            |node, _| match node.kind {
                K::ArgumentListElements => {
                    Doc::group(self.join(self.children(node), self.space_or_line()))
                }
                _ => self.format(node),
            },
        ))
    }

    /// The children of `elements` with each two arguments made one node, though not the comments
    /// around them or the comma after.
    fn pairs(&self, elements: &Node) -> Vec<Node> {
        let children = self.children(elements);
        let pair = |start, end| {
            self.tree
                .slice(K::ArgumentListElements, elements, start, end)
        };
        let mut pairs = Vec::new();
        let mut start = None;
        let mut has_comma = false;
        for (index, child) in children.iter().enumerate() {
            match start {
                None if child.kind.is_affix() => pairs.push(*child),
                None => start = Some(index),
                Some(first) if child.is(T::Comma) && has_comma => {
                    let comments = children[first..index]
                        .iter()
                        .rev()
                        .take_while(|child| child.kind.is_affix())
                        .count();
                    pairs.push(pair(first, index - comments));
                    pairs.extend(&children[index - comments..=index]);
                    start = None;
                    has_comma = false;
                }
                Some(_) => has_comma |= child.is(T::Comma),
            }
        }
        if let Some(first) = start {
            pairs.push(pair(first, children.len()));
        }
        pairs
    }
}
