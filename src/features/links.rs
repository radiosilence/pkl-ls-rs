//! The modules that a module's strings lead to.

use lsp_types::DocumentLink;

use super::Request;

impl<'a> Request<'a> {
    /// The URI of each import, and each `extends` and `amends` clause, whose module is known.
    pub fn document_links(&self) -> Vec<DocumentLink> {
        self.file
            .module()
            .subtree()
            .filter(|node| node.kind().has_module_uri() && !node.is_glob())
            .filter_map(|node| {
                let module = self.analysis.import_target(node)?;
                let string = node.module_uri()?;
                Some(DocumentLink {
                    range: self.range(self.file, string.string_contents()),
                    target: Some(self.client.url(self.analysis.file(module))?),
                    tooltip: None,
                    data: None,
                })
            })
            .collect()
    }
}
