//! Packages that Pkl has downloaded.

use std::ops::Range;

use lsp_types::{CompletionItem, CompletionItemKind};

use super::items::{Items, Rank};

impl Items<'_, '_> {
    /// Adds the packages there are, or for `package://example.com/foo@` its versions.
    pub fn add_packages(&mut self, typed: &str, range: Range<usize>) {
        let downloaded = self.request.analysis.workspace.downloaded_packages();
        let mut names: Vec<_> = downloaded.iter().map(|package| package.name()).collect();
        if let Some((name, _)) = typed.rsplit_once('@') {
            for package in downloaded.iter().filter(|package| package.name() == name) {
                let item = CompletionItem {
                    label: format!("{package}#/"),
                    kind: Some(CompletionItemKind::MODULE),
                    ..CompletionItem::default()
                };
                let text = item.label.clone();
                let item = self.replacing(item, range.clone(), text);
                self.push(Rank::Near, item);
            }
            return;
        }
        names.dedup();
        for name in names {
            let item = CompletionItem {
                label: name.clone(),
                kind: Some(CompletionItemKind::MODULE),
                ..CompletionItem::default()
            };
            let item = self.replacing(item, range.clone(), format!("{name}@"));
            self.push(Rank::Near, item);
        }
    }
}
