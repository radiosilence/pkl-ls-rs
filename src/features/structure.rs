//! What the shape of a module's source says: what can be folded, and what a selection grows to.

use std::ops::Range;

use lsp_types::{FoldingRange, FoldingRangeKind, Position, SelectionRange};

use super::{MAX_NESTING, Request};
use crate::syntax::{Kind, Node};

impl<'a> Request<'a> {
    pub fn folding_ranges(&self) -> Vec<FoldingRange> {
        let mut ranges = Vec::new();
        let mut last: Option<FoldingRange> = None;
        for node in self.file.module().subtree() {
            let kind = match node.kind() {
                Kind::Import => Some(FoldingRangeKind::Imports),
                kind if kind.is_comment() => Some(FoldingRangeKind::Comment),
                Kind::ClassBody
                | Kind::ObjectBody
                | Kind::ArgumentList
                | Kind::ParameterList
                | Kind::MultilineStringExpr => None,
                _ => continue,
            };
            let lines = self.range(self.file, node.range());
            let mut range = FoldingRange {
                start_line: lines.start.line,
                end_line: lines.end.line,
                kind,
                ..FoldingRange::default()
            };
            if range.kind.is_none() {
                // The closing brace stays in sight.
                range.end_line = range.end_line.saturating_sub(1);
            } else if let Some(previous) = last.as_mut().filter(|previous| {
                // Imports and line comments fold together with those right before them.
                previous.kind == range.kind
                    && range.start_line <= previous.end_line + 1
                    && !matches!(node.kind(), Kind::BlockComment | Kind::DocComment)
            }) {
                previous.end_line = range.end_line;
                continue;
            } else if let Some(previous) = last.replace(range.clone()) {
                ranges.push(previous);
                continue;
            } else {
                continue;
            }
            ranges.push(range);
        }
        ranges.extend(last);
        ranges.retain(|range| range.start_line < range.end_line);
        ranges.sort_by_key(|range| (range.start_line, range.end_line));
        ranges
    }

    /// What a selection grows to step by step, for each of some carets.
    pub fn selection_ranges(&self, positions: &[Position]) -> Vec<SelectionRange> {
        let ranges = positions.iter().map(|position| {
            let offset = self.offset(*position);
            let module = self.file.module();
            let token = module.token_at(offset).unwrap_or(module);
            let mut steps = Vec::new();
            for node in token.upward() {
                if is_string(node) {
                    let contents = node.string_contents();
                    if contents.start <= offset && offset <= contents.end {
                        // A caret after the opening quote touches it, but is not in it.
                        steps.retain(|step: &Range<usize>| {
                            contents.start <= step.start && step.end <= contents.end
                        });
                        steps.push(contents);
                    }
                }
                steps.push(node.range());
            }
            steps.dedup();
            steps.truncate(MAX_NESTING);
            steps.push(0..self.file.text().len());
            steps.dedup();
            let mut selection: Option<SelectionRange> = None;
            for step in steps.into_iter().rev() {
                selection = Some(SelectionRange {
                    range: self.range(self.file, step),
                    parent: selection.map(Box::new),
                });
            }
            selection.expect("the module itself is a step")
        });
        ranges.collect()
    }
}

fn is_string(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        Kind::StringConstant | Kind::StringExpr | Kind::MultilineStringExpr
    )
}
