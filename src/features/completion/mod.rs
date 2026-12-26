//! What can be written where a caret is.

mod definitions;
mod docs;
mod items;
mod keywords;
mod lambdas;
mod module_names;
mod names;
mod packages;
mod strings;
mod types;
mod uris;

use lsp_types::{CompletionItem, Position};

use super::Request;
use crate::{
    format::is_identifier_part,
    syntax::{Kind, Node, Tree},
};

use items::Items;
pub use items::resolve_completion;

/// The name a caret is in or after, in a module that has one there even if none is written yet.
#[derive(Clone, Copy)]
struct Caret<'a> {
    offset: usize,
    /// The name, or the error it is in.
    token: Node<'a>,
    /// Where the name begins.
    start: usize,
    /// What comes after the name.
    after: &'a str,
}

impl<'a> Request<'a> {
    pub fn completion(&self, position: Position) -> Vec<CompletionItem> {
        let offset = self.offset(position);
        let Some(text) = self.text_at(offset) else {
            return self.complete_code(offset);
        };
        let mut items = Items::new(self, offset..offset);
        match text.kind() {
            Kind::DocComment => items.add_links(text, offset),
            Kind::StringConstant => items.add_uris(text, offset),
            Kind::StringExpr => items.add_strings(text),
            _ => {}
        }
        items.into_vec()
    }

    /// The comment or string that a caret is in the text of.
    fn text_at(&self, offset: usize) -> Option<Node<'a>> {
        let token = self.file.module().token_at(offset)?;
        if token.kind().is_comment() {
            let is_closed = token.is(Kind::BlockComment) && offset == token.end();
            return (token.start() < offset && !is_closed).then_some(token);
        }
        let string = token.upward().find(|node| {
            matches!(
                node.kind(),
                Kind::StringConstant | Kind::StringExpr | Kind::MultilineStringExpr
            )
        })?;
        let contents = string.string_contents();
        let is_inside = contents.start <= offset && offset <= contents.end;
        // Between the parentheses of an interpolation is code.
        let is_code = string.children().any(|part| part.kind().is_expr())
            && !matches!(token.kind(), Kind::StringPart | Kind::Escape);
        (is_inside && !is_code).then_some(string)
    }

    /// Finds what fits by looking at how the module is read with a name at the caret.
    fn complete_code(&self, offset: usize) -> Vec<CompletionItem> {
        let (before, after) = self.file.text().split_at(offset);
        let written = before.trim_end_matches(is_identifier_part);
        // `new Foo` is nothing yet without its braces.
        let is_new = written.trim_end().ends_with("new") && !after.trim_start().starts_with('{');
        let name = if is_new { "a {}" } else { "a" };
        let tree = Tree::parse(format!("{before}{name}{after}")).of(self.file.id());
        let request = Request::new(self.analysis.workspace, self.file, self.client);
        let mut token = tree.root();
        while let Some(child) = token
            .children()
            .find(|child| child.start() <= offset && offset < child.end())
        {
            token = child;
        }
        let caret = Caret {
            offset,
            token,
            start: written.len(),
            after: after.trim_start_matches(is_identifier_part),
        };
        let mut items = Items::new(&request, offset..offset + name.len());
        items.add_code(caret);
        items.into_vec()
    }
}

impl<'a> Items<'_, 'a> {
    fn add_code(&mut self, caret: Caret<'a>) {
        let token = caret.token;
        let Some(parent) = token.parent() else {
            return;
        };
        if token.is(Kind::Error) {
            return self.add_after_error(caret, parent);
        }
        match parent.kind() {
            Kind::QualifiedIdentifier => match parent.parent() {
                Some(clause) if clause.is(Kind::ModuleClause) => self.add_module_name(caret),
                Some(ty) if ty.is(Kind::DeclaredType) => self.add_types(ty),
                _ => {}
            },
            Kind::QualifiedAccess | Kind::SuperAccess => self.add_members(parent),
            Kind::UnqualifiedAccess => {
                let element = parent
                    .parent()
                    .filter(|it| it.is(Kind::ObjectElement) && parent.is_property_access());
                match element {
                    Some(element) if follows_expr(element) => self.add_infix_keywords(),
                    Some(element) => {
                        if self.add_definitions(caret, element) {
                            self.add_names(parent);
                        }
                    }
                    None => self.add_names(parent),
                }
            }
            kind if kind.is_property() => {
                self.add_definitions(caret, parent);
            }
            _ => {}
        }
    }

    /// Code that cannot be read yet is told by what is before the caret.
    fn add_after_error(&mut self, caret: Caret<'a>, parent: Node<'a>) {
        let error = caret.token;
        let before = &error.text()[..caret.start - error.start()];
        let is_first = before.split_whitespace().all(keywords::is_modifier);
        if follows_expr(error) {
            self.add_infix_keywords();
        } else if is_first && matches!(parent.kind(), Kind::Module | Kind::ClassBody) {
            self.add_definitions(caret, error);
        } else if !is_first || self.add_definitions(caret, error) {
            self.add_names(error);
        }
    }
}

/// Whether something is on the line that a value ends on, and so may go on with it.
fn follows_expr(node: Node<'_>) -> bool {
    node.previous_sibling().is_some_and(|previous| {
        let between = &node.tree().text()[previous.end()..node.start()];
        previous
            .value()
            .is_some_and(|value| value.end() == previous.end())
            && !between.contains(['\n', ';'])
    })
}
