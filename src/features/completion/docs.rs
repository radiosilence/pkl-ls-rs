//! Links in doc comments.

use std::ops::ControlFlow;

use lsp_types::{CompletionItem, CompletionItemKind};

use super::items::{Items, Rank};
use crate::{
    analysis::Lookup,
    analysis::{Element, Step},
    features::subject::documented,
    render,
    syntax::{Kind, Node},
};

const KEYWORDS: &[&str] = &[
    "false", "module", "nothing", "null", "this", "true", "unknown",
];

impl<'a> Items<'_, 'a> {
    /// Adds what a link can name, for a caret between the brackets of one.
    pub fn add_links(&mut self, comment: Node<'a>, offset: usize) {
        let before = &comment.text()[..offset - comment.start()];
        let line = before.rsplit('\n').next().unwrap_or(before);
        let Some((_, path)) = line.rsplit_once('[') else {
            return;
        };
        let is_path = |char: char| char.is_alphanumeric() || "_$`.()".contains(char);
        let Some(documented) = documented(comment).filter(|_| path.chars().all(is_path)) else {
            return;
        };
        let analysis = &self.request.analysis;
        if let Some((owner, _)) = path.rsplit_once('.') {
            let Some(owner) = analysis.doc_target(owner, documented) else {
                return;
            };
            if matches!(owner.kind(), Kind::Class | Kind::Module) {
                let members = analysis.members(owner);
                for (name, member) in members.types_and_properties.iter().chain(&members.methods) {
                    self.add_link(Rank::Near, name, *member);
                }
            }
            return;
        }
        for is_property in [true, false] {
            let lookup = Lookup {
                is_property,
                includes_types: true,
                ..Lookup::default()
            };
            let _ = analysis.each_in_scope(documented, None, &lookup, &mut |step| {
                if let Step::Element {
                    name,
                    element: Element::Node(definition),
                    ..
                } = step
                {
                    self.add_link(self.rank_of(definition), name, definition);
                }
                ControlFlow::Continue(())
            });
        }
        let _ = analysis.each_type(documented, None, &mut |name, definition| {
            self.add_link(self.rank_of(definition), name, definition);
            ControlFlow::Continue(())
        });
        for keyword in KEYWORDS {
            let item = CompletionItem {
                label: (*keyword).into(),
                kind: Some(CompletionItemKind::KEYWORD),
                ..CompletionItem::default()
            };
            self.push(Rank::Keyword, item);
        }
    }

    fn rank_of(&self, definition: Node<'a>) -> Rank {
        if self.request.analysis.is_in_base(definition) {
            Rank::Base
        } else {
            Rank::Near
        }
    }

    fn add_link(&mut self, rank: Rank, name: &str, definition: Node<'a>) {
        let item = if definition.kind().is_method() {
            CompletionItem {
                label: format!("{}()", render::identifier(name)),
                kind: Some(CompletionItemKind::METHOD),
                ..CompletionItem::default()
            }
        } else {
            self.name(name, CompletionItemKind::REFERENCE)
        };
        self.push(rank, self.with_origin(item, definition));
    }
}
