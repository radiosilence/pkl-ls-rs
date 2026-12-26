//! The links in doc comments.

use super::Checker;
use crate::syntax::{DocComment, Kind};

/// What a link can name that is shown as code.
const KEYWORDS: [&str; 6] = ["null", "true", "false", "this", "unknown", "nothing"];

impl Checker<'_, '_> {
    pub(super) fn check_docs(&mut self) {
        for comment in self
            .module
            .subtree()
            .filter(|node| node.is(Kind::DocComment))
        {
            // Only what a module declares has documentation.
            let documented = comment.parent();
            let Some(documented) = documented.filter(|it| !it.kind().is_object_member()) else {
                continue;
            };
            let contents = DocComment::of(comment);
            for link in contents.links() {
                if KEYWORDS.contains(&link.target()) {
                    continue;
                }
                for (path, range) in link.parts() {
                    if self.analysis.doc_target(path, documented).is_none() {
                        let name = path.rsplit('.').next().unwrap_or(path);
                        self.warning(comment, format!("Cannot resolve reference `{name}`"))
                            .at(range);
                    }
                }
            }
        }
    }
}
