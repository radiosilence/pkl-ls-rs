//! Documentation as Markdown.

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use super::{Request, name_range, subject::documented};
use crate::syntax::{DocComment, Kind, Node};

impl<'a> Request<'a> {
    /// What the documentation of a definition says, or else that of what it overrides.
    pub(super) fn documentation(&self, definition: Node<'a>) -> Option<String> {
        let comment = definition
            .doc_comment()
            .or_else(|| self.inherited_doc_comment(definition))?;
        let documented = documented(comment)?;
        let doc = DocComment::of(comment);
        let mut markdown = String::with_capacity(doc.text.len());
        let mut end = 0;
        for link in doc.links() {
            markdown.push_str(&doc.text[end..link.range.start]);
            end = link.range.end;
            let label = &doc.text[link.label.clone()];
            let target = (!link.is_keyword())
                .then(|| self.analysis.doc_target(link.target(), documented))
                .flatten();
            match target {
                Some(target) => {
                    markdown.push_str(&format!("[`{label}`]({})", self.link(target)));
                }
                None => markdown.push_str(&format!("`{label}`")),
            }
        }
        markdown.push_str(&doc.text[end..]);
        Some(markdown)
    }

    fn inherited_doc_comment(&self, definition: Node<'a>) -> Option<Node<'a>> {
        if !matches!(definition.kind(), Kind::ClassProperty | Kind::ClassMethod) {
            return None;
        }
        let name = definition.name().filter(|_| !definition.is_local())?;
        self.analysis
            .with_ancestors(definition.owner()?)
            .into_iter()
            .skip(1)
            .find_map(|ancestor| {
                let members = self.analysis.members(ancestor);
                let named = if definition.kind().is_property() {
                    &members.latest_properties
                } else {
                    &members.methods
                };
                named.get(name)?.doc_comment()
            })
    }

    /// The URI that opens a definition from its documentation.
    pub(super) fn link(&self, definition: Node<'a>) -> String {
        let file = self.analysis.file(definition);
        let position = file.position(name_range(definition).start, self.client.encoding);
        let (line, column) = (position.line + 1, position.character + 1);
        let uri = match self.client.url(file) {
            Some(url) => url.into(),
            None => file.place.lsp_uri(),
        };
        if self.client.opens_files_by_command {
            let arguments = serde_json::json!([uri, line, column]).to_string();
            let arguments = utf8_percent_encode(&arguments, NON_ALPHANUMERIC);
            format!("command:pkl.open.file?{arguments}")
        } else {
            format!("{uri}#L{line},C{column}")
        }
    }
}
