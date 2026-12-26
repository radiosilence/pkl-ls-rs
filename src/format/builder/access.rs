//! Names, and chains of member access and method calls.

use super::{
    Break, Builder, Doc, Node, NodeKind as K, T, indent_after_first_line, join::push_break,
};

impl<'s> Builder<'s, '_> {
    pub(super) fn qualified_identifier(&self, children: &[Node]) -> Doc<'s> {
        let (first, rest) = children.split_at(1);
        let mut docs = self.join(first, Break::Never);
        if !rest.is_empty() {
            push_break(&mut docs, self.line());
            docs.push(Doc::Indent(self.join_by(rest, |previous, _| {
                if previous.is(T::Dot) {
                    Break::Never
                } else {
                    self.line()
                }
            })));
        }
        Doc::group(docs)
    }

    pub(super) fn unqualified_access(&self, children: &[Node]) -> Doc<'s> {
        let is_map = children
            .first()
            .is_some_and(|name| self.text(name) == "Map");
        Doc::Concat(self.join_with(
            children,
            |_, _| Break::Never,
            |node, _| match node.kind {
                // The arguments of `Map` are keys and values by turns.
                K::ArgumentList => self.argument_list(node, is_map),
                _ => self.format(node),
            },
        ))
    }

    /// Lays out a chain of member access.
    ///
    /// If its only call is the last link, the arguments wrap before the chain does:
    ///
    /// ```pkl
    /// foo.bar.baz(
    ///   new { qux = 1 }
    /// )
    /// ```
    ///
    /// Otherwise what is before the first call stays together, and every link after it wraps,
    /// which it does whatever its length if two or more calls are given functions:
    ///
    /// ```pkl
    /// foo.bar
    ///   .map((it) -> it + 1)
    ///   .filter((it) -> it.isEven)
    /// ```
    pub(super) fn qualified_access(&self, node: &Node) -> Doc<'s> {
        let links = self.tree.flatten(node);
        let first_call = links.iter().position(|link| self.is_method_call(link));
        let calls = links.iter().filter(|link| self.is_method_call(link));
        let calls_with_function = calls
            .clone()
            .filter(|call| self.has_function_literal(call, 2))
            .count();
        let separate = |before_operator: Break| {
            move |previous: &Node, next: &Node| match (previous.kind, next.kind) {
                (K::Operator(_), _) => Break::Never,
                (_, K::Operator(_)) => before_operator,
                _ => self.space_or_line(),
            }
        };
        let before_first_call = separate(self.line());
        let after_first_call = separate(if calls_with_function > 1 {
            self.soft_forced_line()
        } else {
            self.line()
        });

        // The link before the first call is the operator that leads to it.
        let (head, tail) = links.split_at(first_call.unwrap_or_default().saturating_sub(1));
        let only_call = links
            .split_last()
            .filter(|(last, _)| self.is_method_call(last) && calls.count() == 1);
        let docs = if let Some((call, chain)) = only_call {
            self.chain_ending_in_call(chain, call, before_first_call)
        } else if let Some(last) = head.last() {
            let mut docs = indent_after_first_line(self.join_by(head, before_first_call), true);
            let between = if self.ends_in_line_comment(last) {
                self.separator(last, &tail[0], Break::ForcedLine)
            } else if self.would_fuse(last, &tail[0]) {
                Break::Space
            } else {
                self.line()
            };
            push_break(&mut docs, between);
            docs.extend(self.join_by(tail, after_first_call));
            docs
        } else {
            self.join_by(tail, after_first_call)
        };
        let is_whole_chain = self.children(node).len() == links.len();
        Doc::group(indent_after_first_line(docs, is_whole_chain))
    }

    /// A chain with the name of the `call` that ends it, and then the arguments of that call.
    fn chain_ending_in_call(
        &self,
        chain: &[Node],
        call: &Node,
        separator: impl Fn(&Node, &Node) -> Break,
    ) -> Vec<Doc<'s>> {
        let parts = self.children(call);
        let is_list = |part: &Node| matches!(part.kind, K::TypeArgumentList | K::ArgumentList);
        let lists = parts.iter().position(is_list).unwrap_or(parts.len());
        let (name, lists) = parts.split_at(lists);

        let chain = [chain, name].concat();
        let mut docs = indent_after_first_line(self.join_by(&chain, separator), true);
        for list in lists.chunk_by(|_, next| next.kind != K::ArgumentList) {
            if let (Some(last), Some(arguments)) = (chain.last(), lists.last()) {
                push_break(&mut docs, self.separator(last, arguments, Break::Never));
            }
            docs.extend(self.join(list, self.space_or_line()));
        }
        docs
    }

    fn is_method_call(&self, node: &Node) -> bool {
        node.kind == K::UnqualifiedAccessExpr
            && self
                .children(node)
                .iter()
                .any(|child| child.kind == K::ArgumentList)
    }

    /// Whether there is a function literal under `node`, looking `depth` levels past its children.
    fn has_function_literal(&self, node: &Node, depth: usize) -> bool {
        self.children(node).iter().any(|child| {
            child.kind == K::FunctionLiteralExpr
                || depth > 0 && self.has_function_literal(child, depth - 1)
        })
    }
}
