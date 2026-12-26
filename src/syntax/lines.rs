//! Between byte offsets and an editor's lines and columns.

use lsp_types::{Position, Range};

/// What an editor counts columns in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    #[default]
    Utf16,
    Utf32,
}

impl Encoding {
    fn width(self, text: &str) -> usize {
        match self {
            Self::Utf8 => text.len(),
            Self::Utf16 => text.chars().map(char::len_utf16).sum(),
            Self::Utf32 => text.chars().count(),
        }
    }
}

/// Where each line of a text starts.
pub struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let breaks = memchr::memchr_iter(b'\n', text.as_bytes());
        let starts = std::iter::once(0)
            .chain(breaks.map(|offset| offset + 1))
            .map(|start| u32::try_from(start).expect("a module is smaller than 4 GiB"))
            .collect();
        Self { starts }
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// The line an offset is on, counted from 0.
    pub fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|start| *start as usize <= offset)
            - 1
    }

    /// The bytes of a line, without its line break.
    pub fn line_range(&self, text: &str, line: usize) -> std::ops::Range<usize> {
        let start = self
            .starts
            .get(line)
            .map_or(text.len(), |start| *start as usize);
        let end = self
            .starts
            .get(line + 1)
            .map_or(text.len(), |next| *next as usize - 1);
        let line = &text[start..end];
        start..start + line.strip_suffix('\r').unwrap_or(line).len()
    }

    pub fn position(&self, text: &str, offset: usize, encoding: Encoding) -> Position {
        let line = self.line_of(offset);
        let start = self.starts[line] as usize;
        let character = encoding.width(&text[start..offset]);
        // A line and a column are smaller than the text, which is smaller than 4 GiB.
        Position::new(
            line.try_into().unwrap_or(u32::MAX),
            character.try_into().unwrap_or(u32::MAX),
        )
    }

    pub fn range(&self, text: &str, range: std::ops::Range<usize>, encoding: Encoding) -> Range {
        Range::new(
            self.position(text, range.start, encoding),
            self.position(text, range.end, encoding),
        )
    }

    /// The offset of a position. One past the end of its line is the end of the
    /// line, and one past the last line is the end of the text.
    pub fn offset(&self, text: &str, position: Position, encoding: Encoding) -> usize {
        let line = self.line_range(text, position.line as usize);
        let mut left = position.character as usize;
        for (index, char) in text[line.clone()].char_indices() {
            let width = encoding.width(char.encode_utf8(&mut [0; 4]));
            if left < width {
                return line.start + index;
            }
            left -= width;
        }
        line.end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_counted_in_what_the_editor_counts() {
        let text = "a\n😀é b\r\nc";
        let index = LineIndex::new(text);
        let b = text.find('b').unwrap();
        for (encoding, column) in [
            (Encoding::Utf8, 7),
            (Encoding::Utf16, 4),
            (Encoding::Utf32, 3),
        ] {
            let position = Position::new(1, column);
            assert_eq!(index.position(text, b, encoding), position);
            assert_eq!(index.offset(text, position, encoding), b);
        }
    }

    #[test]
    fn positions_outside_the_text_are_brought_into_it() {
        let text = "ab\r\ncd";
        let index = LineIndex::new(text);
        assert_eq!(index.offset(text, Position::new(0, 99), Encoding::Utf16), 2);
        assert_eq!(
            index.offset(text, Position::new(9, 0), Encoding::Utf16),
            text.len()
        );
    }
}
