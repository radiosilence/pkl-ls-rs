//! Formatting as changes to no more than what is not formatted yet.

use lsp_types::{Range, TextEdit};
use similar::{Algorithm, DiffOp, capture_diff_slices};

use super::Request;
use crate::{
    edit::Edit,
    format::{self, GrammarVersion, SyntaxError},
};

impl<'a> Request<'a> {
    /// Formats the module, or the lines of it that are in some range.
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
        let edits = changes(text, &formatted);
        let edits = edits
            .iter()
            .map(|edit| self.text_edit(self.file, edit))
            .filter(|edit| {
                range.is_none_or(|range| {
                    edit.range.start.line <= range.end.line
                        && range.start.line <= edit.range.end.line
                })
            });
        Ok(edits.collect())
    }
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
