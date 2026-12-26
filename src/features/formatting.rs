//! Formatting as changes to no more than what is not formatted yet.

use lsp_types::{Range, TextEdit};
use similar::{Algorithm, DiffOp, capture_diff_slices};

use super::Request;
use crate::{
    edit::Edit,
    format::{self, GrammarVersion, SyntaxError},
    syntax::{Kind, Node},
};

/// Bytes of a module's text.
type Bytes = std::ops::Range<usize>;

impl<'a> Request<'a> {
    /// Formats the module, or the lines of it that are in some range.
    ///
    /// Lines that only make sense together, such as those of a string, are formatted together. If
    /// even that would change what the module means, nothing is.
    ///
    /// # Errors
    ///
    /// If the module, wherever in it, is not valid.
    pub fn formatting(
        &self,
        range: Option<Range>,
        version: GrammarVersion,
    ) -> Result<Vec<TextEdit>, SyntaxError> {
        let text = self.file.text();
        let formatted = format::format(text, version)?;
        let mut edits = changes(text, &formatted);
        if let Some(range) = range {
            let lines = self.lines_in(range);
            let widened = self.with_inseparable(lines.clone());
            let candidates = [
                within(&by_line(text, &edits), &lines),
                within(&edits, &lines),
                within(&edits, &widened),
            ];
            edits = candidates
                .into_iter()
                .find(|edits| {
                    // Lines that were moved or indented only in part come out differently.
                    format::format(&applied(text, edits), version).is_ok_and(|it| it == formatted)
                })
                .unwrap_or_default();
        }
        let edits = edits.iter().map(|edit| self.text_edit(self.file, edit));
        Ok(edits.collect())
    }

    /// The whole lines of a selection. One that ends where a line starts has nothing of that line.
    fn lines_in(&self, range: Range) -> Bytes {
        let (start, end) = (self.offset(range.start), self.offset(range.end));
        let lines = self.whole_lines(start..end);
        let ends_at_line_start = start < end && self.file.text()[..end].ends_with('\n');
        lines.start..if ends_at_line_start { end } else { lines.end }
    }

    fn whole_lines(&self, range: Bytes) -> Bytes {
        let text = self.file.text();
        let start = text[..range.start].rfind('\n').map_or(0, |line| line + 1);
        let end = text[range.end..].find('\n');
        start..end.map_or(text.len(), |line| range.end + line + 1)
    }

    /// Some lines, with the rest of the imports, which are sorted, and of the strings in them.
    fn with_inseparable(&self, lines: Bytes) -> Bytes {
        let module = self.file.module();
        let imports: Vec<_> = module.imports().collect();
        let imports = imports
            .first()
            .zip(imports.last())
            .map(|(first, last)| first.start()..last.end());
        let strings = module
            .subtree()
            .filter(|node| node.is(Kind::MultilineStringExpr))
            .map(Node::range);
        let widened = imports
            .into_iter()
            .chain(strings)
            .filter(|unit| unit.start < lines.end && lines.start < unit.end)
            .fold(lines.clone(), |all, unit| {
                all.start.min(unit.start)..all.end.max(unit.end)
            });
        if widened == lines {
            lines
        } else {
            self.whole_lines(widened)
        }
    }
}

/// The same changes, with those that keep the number of lines taken apart into one for each.
fn by_line(text: &str, edits: &[Edit]) -> Vec<Edit> {
    let mut apart = Vec::new();
    for edit in edits {
        let old: Vec<_> = text[edit.range.clone()].split_inclusive('\n').collect();
        let new: Vec<_> = edit.text.split_inclusive('\n').collect();
        if old.len() != new.len() {
            apart.push(edit.clone());
            continue;
        }
        let mut start = edit.range.start;
        for (old, new) in old.into_iter().zip(new) {
            apart.push(Edit::replace(start..start + old.len(), new));
            start += old.len();
        }
    }
    apart
}

/// The changes to some lines, or right beside them for those that only add lines.
fn within(edits: &[Edit], lines: &Bytes) -> Vec<Edit> {
    let is_within = |edit: &&Edit| {
        let range = &edit.range;
        if range.is_empty() {
            lines.start <= range.start && range.start <= lines.end
        } else {
            range.start < lines.end && lines.start < range.end
        }
    };
    edits.iter().filter(is_within).cloned().collect()
}

/// A text after changes that are in the order of what they change.
fn applied(text: &str, edits: &[Edit]) -> String {
    let mut text = text.to_owned();
    for edit in edits.iter().rev() {
        text.replace_range(edit.range.clone(), &edit.text);
    }
    text
}

/// What makes one text the other, by lines.
fn changes(old: &str, new: &str) -> Vec<Edit> {
    let old_lines: Vec<_> = old.split_inclusive('\n').collect();
    let new_lines: Vec<_> = new.split_inclusive('\n').collect();
    let starts: Vec<_> = old_lines
        .iter()
        .scan(0, |end, line| {
            let start = *end;
            *end += line.len();
            Some(start)
        })
        .chain([old.len()])
        .collect();
    capture_diff_slices(Algorithm::Myers, &old_lines, &new_lines)
        .into_iter()
        .filter(|op| !matches!(op, DiffOp::Equal { .. }))
        .map(|op| {
            let (_, old, new) = op.as_tag_tuple();
            let range = starts[old.start]..starts[old.end];
            Edit::replace(range, new_lines[new].concat())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lines_that_change_are_replaced() {
        let edits = changes("a\n b\nc\nd", "a\nb\nc\nd\n");
        assert_eq!(
            edits,
            [Edit::replace(2..5, "b\n"), Edit::replace(7..8, "d\n")]
        );
        assert_eq!(changes("a\n", "a\n"), []);
        assert_eq!(changes("", "a\n"), [Edit::insert(0, "a\n")]);
    }
}
