//! Modules, classes, type aliases, properties and methods.

use super::{
    Break, Builder, Doc, Node, NodeKind as K, T, group_on_space, is_empty, join::push_break,
};

impl<'s> Builder<'s, '_> {
    pub(super) fn module(&self, children: &[Node]) -> Doc<'s> {
        Doc::Concat(self.join_by(children, |previous, next| {
            let is_header = matches!(previous.kind, K::ModuleDeclaration | K::ImportList);
            if is_header || previous.span.lines_to(next.span) > 1 {
                Break::BlankLine
            } else {
                Break::ForcedLine
            }
        }))
    }

    pub(super) fn module_definition(&self, children: &[Node]) -> Doc<'s> {
        self.after_prefixes(
            children,
            |node| node.kind.is_affix() || node.kind == K::DocComment,
            self.space_or_line(),
            |rest| {
                Doc::Concat(self.join_with(
                    rest,
                    |_, _| Break::Space,
                    |node, _| match node.kind {
                        // The name of a module is not broken up, however long it is.
                        K::QualifiedIdentifier => {
                            Doc::Concat(self.join(self.children(node), Break::Never))
                        }
                        _ => self.format(node),
                    },
                ))
            },
        )
    }

    /// `amends` or `extends` and what.
    pub(super) fn module_clause(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |_, _| self.space_or_line(),
            |node, next| self.indented_if(next.is_none(), node),
        ))
    }

    /// Lays out the nodes before a declaration, such as its doc comment and annotations, and then
    /// the `rest`, so that the length of the first does not wrap the second.
    fn after_prefixes(
        &self,
        children: &[Node],
        is_prefix: impl Fn(&Node) -> bool,
        separator: Break,
        rest: impl FnOnce(&[Node]) -> Doc<'s>,
    ) -> Doc<'s> {
        let first = children
            .iter()
            .position(|child| !is_prefix(child))
            .unwrap_or_default();
        let (prefixes, declaration) = children.split_at(first);
        let mut docs = self.join(prefixes, separator);
        if let Some(last) = prefixes.last()
            && !docs.is_empty()
        {
            push_break(&mut docs, self.separator(last, &declaration[0], separator));
        }
        docs.push(rest(declaration));
        Doc::Concat(docs)
    }

    /// Lays out a declaration whose header may have a doc comment and annotations.
    fn after_header(
        &self,
        children: &[Node],
        separator: Break,
        rest: impl FnOnce(&[Node]) -> Doc<'s>,
    ) -> Doc<'s> {
        self.after_prefixes(
            children,
            |node| node.kind.is_affix() || matches!(node.kind, K::DocComment | K::Annotation),
            separator,
            rest,
        )
    }

    pub(super) fn doc_comment_line(&self, node: &Node) -> Doc<'s> {
        let (slashes, comment) = self.text(node).split_at("///".len());
        let mut docs = vec![Doc::Text(slashes)];
        if !comment.trim_matches([' ', '\t']).is_empty() {
            if !comment.starts_with(' ') {
                docs.push(Doc::Break(Break::Space));
            }
            docs.push(Doc::Text(comment));
        }
        Doc::Concat(docs)
    }

    pub(super) fn modifier_list(&self, children: &[Node]) -> Doc<'s> {
        // A comment among modifiers goes before them, as sorting them leaves it no other place.
        let (affixes, mut modifiers): (Vec<Node>, Vec<Node>) =
            children.iter().partition(|child| child.kind.is_affix());
        modifiers.sort_by_key(|modifier| match self.text(modifier) {
            "abstract" | "open" => 0,
            "external" => 1,
            "local" | "hidden" => 2,
            _ => 3,
        });
        let mut docs = self.join(&affixes, self.space_or_line());
        if let Some(last) = affixes.iter().rfind(|affix| !affix.is(T::Semicolon)) {
            docs.push(Doc::Break(if last.is(T::LineComment) {
                Break::ForcedLine
            } else {
                Break::Space
            }));
        }
        docs.extend(self.join(&modifiers, Break::Space));
        Doc::Concat(docs)
    }

    pub(super) fn type_alias(&self, children: &[Node]) -> Doc<'s> {
        self.after_header(children, self.space_or_line(), |rest| {
            Doc::group(self.join(rest, self.space_or_line()))
        })
    }

    pub(super) fn class_body(&self, children: &[Node]) -> Doc<'s> {
        if is_empty(children) {
            return Doc::Text("{}");
        }
        Doc::group(self.join(children, self.soft_forced_line()))
    }

    pub(super) fn class_body_elements(&self, children: &[Node]) -> Doc<'s> {
        Doc::Indent(self.join_by(children, |previous, next| {
            if previous.span.lines_to(next.span) == 1 {
                self.soft_forced_line()
            } else {
                Break::BlankLine
            }
        }))
    }

    /// A property, or anything else that is a name and what it is assigned.
    pub(super) fn property(&self, children: &[Node]) -> Doc<'s> {
        let is_value = |node: &Node| node.kind.is_expression() || node.kind == K::PropertyBody;
        let hugs_name = children
            .iter()
            .rfind(|child| is_value(child))
            .is_some_and(|value| {
                let expression = match value.kind {
                    K::PropertyBody => self.children(value).last(),
                    _ => Some(value),
                };
                expression.is_some_and(|expression| expression.kind.hugs_previous())
            });
        let separator = if hugs_name {
            Break::Space
        } else {
            self.space_or_line()
        };
        self.after_header(children, self.space_or_line(), |rest| {
            group_on_space(self.join_with(
                rest,
                |_, _| separator,
                |node, _| self.indented_if(is_value(node) && !hugs_name, node),
            ))
        })
    }

    pub(super) fn method(&self, children: &[Node]) -> Doc<'s> {
        self.after_header(children, self.soft_forced_line(), |rest| {
            // A method without a body is only declared, to be defined elsewhere.
            let assign = rest.iter().position(|child| child.is(T::Assign));
            let (signature, body) = rest.split_at(assign.unwrap_or(rest.len()));
            // The parameters wrap with the signature and not alone, so their list is not a group.
            let signature_docs = self.join_with(
                signature,
                |_, _| self.space_or_line(),
                |node, _| match node.kind {
                    K::ParameterList => Doc::Concat(self.parameters(self.children(node))),
                    _ => self.format(node),
                },
            );
            let (Some(last), [assign, .., value]) = (signature.last(), body) else {
                return Doc::group(signature_docs);
            };
            let hugs_signature = self
                .children(value)
                .first()
                .is_some_and(|expression| expression.kind.hugs_previous());
            let body_docs = if hugs_signature {
                self.join(body, Break::Space)
            } else {
                self.join_with(
                    body,
                    |_, _| self.space_or_line(),
                    |node, next| self.indented_if(next.is_none(), node),
                )
            };
            let mut docs = vec![Doc::group(signature_docs)];
            push_break(&mut docs, self.separator(last, assign, Break::Space));
            docs.push(Doc::group(body_docs));
            Doc::group(docs)
        })
    }

    /// A node, indented if it `should_indent`.
    pub(super) fn indented_if(&self, should_indent: bool, node: &Node) -> Doc<'s> {
        let doc = self.format(node);
        if should_indent {
            Doc::Indent(vec![doc])
        } else {
            doc
        }
    }
}
