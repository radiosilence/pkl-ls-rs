//! Source that does not parse.

use super::Checker;
use crate::syntax::Kind;

impl Checker<'_, '_> {
    pub(super) fn check_syntax(&mut self) {
        for node in self.module.subtree() {
            if node.is(Kind::Error) {
                self.error(node, "Invalid syntax.");
            } else if node.is_missing() {
                self.error(node, format!("Missing `{}`.", node.kind().text()));
            }
        }
    }
}
