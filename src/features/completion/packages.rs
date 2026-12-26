//! Packages that Pkl has downloaded.

use lsp_types::{CompletionItem, CompletionItemKind};

use super::items::{Items, Rank};

impl Items<'_, '_> {
    /// Adds the packages there are, or for `package://example.com/foo@` its versions.
    ///
    /// `start` is where the URI begins, and `rest` is what it has after `typed`.
    pub fn add_packages(&mut self, typed: &str, start: usize, rest: &str) {
        let end = start + typed.len();
        let path = rest.find('#');
        let downloaded = self.request.analysis.workspace.downloaded_packages();
        let mut names: Vec<_> = downloaded.iter().map(|package| package.name()).collect();
        if let Some((name, _)) = typed.rsplit_once('@') {
            let range = start..end + path.unwrap_or(rest.len());
            for package in downloaded.iter().filter(|package| package.name() == name) {
                let item = CompletionItem {
                    label: format!("{package}#/"),
                    kind: Some(CompletionItemKind::MODULE),
                    ..CompletionItem::default()
                };
                let text = match path {
                    Some(_) => package.to_string(),
                    None => item.label.clone(),
                };
                let item = self.replacing(item, range.clone(), text);
                self.push(Rank::Near, item);
            }
            return;
        }
        names.dedup();
        // The version there is stays, as does the path.
        let version = rest[..path.unwrap_or(rest.len())].find('@');
        let range = start..end + version.or(path).unwrap_or(rest.len());
        let at = if version.is_some() { "" } else { "@" };
        for name in names {
            let item = CompletionItem {
                label: name.clone(),
                kind: Some(CompletionItemKind::MODULE),
                ..CompletionItem::default()
            };
            let item = self.replacing(item, range.clone(), format!("{name}{at}"));
            self.push(Rank::Near, item);
        }
    }
}
