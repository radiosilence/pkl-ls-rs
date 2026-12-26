//! Source that does not parse.

use super::Checker;
use crate::syntax::{Kind, Node};

impl Checker<'_, '_> {
    pub(super) fn check_syntax(&mut self) {
        if self.module.tree().is_broken() {
            // What was left open last is as near as can be told to where the mistake is.
            let is_loose = |node: &Node<'_>| node.kind().is_token();
            let loose = self.module.children().filter(is_loose).last();
            self.error(loose.unwrap_or(self.module), "Invalid syntax.");
        }
        for node in self.module.subtree() {
            if node.is(Kind::Error) {
                self.error(node, "Invalid syntax.");
            } else if node.is_missing() {
                self.error(node, format!("Missing `{}`.", node.kind().text()));
            }
        }
    }
}
