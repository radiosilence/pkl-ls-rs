//! Strings of which a type says what they can be.

use lsp_types::{CompletionItem, CompletionItemKind};

use super::items::{Items, Rank};
use crate::{
    analysis::{Bindings, Type, TypeKind},
    render,
    syntax::{Kind, Node},
};

impl<'a> Items<'_, 'a> {
    /// Adds what a string can say, for a caret in it.
    pub fn add_strings(&mut self, string: Node<'a>) {
        let expected = self
            .request
            .analysis
            .expected_type(string, &Bindings::default());
        let quote = string.child_of(Kind::Quote).map_or("\"", Node::text);
        let hashes = &quote[..quote.len() - 1];
        for (value, detail) in self.literals_of(&expected) {
            let contents = render::string_contents(&value, hashes);
            let item = CompletionItem {
                label: value,
                kind: Some(CompletionItemKind::ENUM_MEMBER),
                detail: Some(detail),
                ..CompletionItem::default()
            };
            let item = self.replacing(item, string.string_contents(), contents);
            self.push(Rank::Expected, item);
        }
    }

    /// Adds each string that a type allows, with its quotes.
    pub fn add_literals(&mut self, expected: &Type<'a>) {
        for (value, detail) in self.literals_of(expected) {
            let item = CompletionItem {
                label: format!("\"{}\"", render::string_contents(&value, "")),
                kind: Some(CompletionItemKind::ENUM_MEMBER),
                detail: Some(detail),
                ..CompletionItem::default()
            };
            self.push(Rank::Expected, item);
        }
    }

    /// The strings a type allows, each with the name of the type that lists it.
    pub fn literals_of(&self, ty: &Type<'a>) -> Vec<(String, String)> {
        let analysis = &self.request.analysis;
        let mut literals = Vec::new();
        for alternative in ty.alternatives() {
            match &alternative.kind {
                TypeKind::Literal(value) => literals.push((value.to_string(), "String".into())),
                TypeKind::Alias(..) => {
                    let listed = self.literals_of(&analysis.unaliased(alternative));
                    let alias = alternative.to_string();
                    literals.extend(listed.into_iter().map(|(value, _)| (value, alias.clone())));
                }
                _ => {}
            }
        }
        literals
    }
}
