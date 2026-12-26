//! What formatting produces: text, and the places where a line may break.

/// How many characters fit on a line.
pub const LINE_WIDTH: usize = 100;

/// A place between two pieces of text. Most depend on whether the group around them fits on a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    /// Nothing either way.
    Never,
    Space,
    /// Nothing, or a new line.
    Line,
    /// A space, or a new line.
    SpaceOrLine,
    /// A new line either way.
    ForcedLine,
    /// An empty line either way.
    BlankLine,
    /// Nothing, or a trailing comma and a new line.
    CommaLine,
    /// `; `, or a new line.
    SemicolonOrLine,
    /// `; ` either way.
    Semicolon,
}

impl Break {
    /// How wide this is when the group around it fits on a line. A forced line fills one, so that
    /// a group with one inside never fits.
    fn width(self) -> usize {
        match self {
            Self::Never | Self::Line | Self::CommaLine => 0,
            Self::Space | Self::SpaceOrLine => 1,
            Self::Semicolon | Self::SemicolonOrLine => 2,
            Self::ForcedLine => LINE_WIDTH,
            Self::BlankLine => 2 * LINE_WIDTH,
        }
    }
}

#[derive(Debug)]
pub enum Doc<'s> {
    Text(&'s str),
    /// A comment that lasts until the end of the line, so that nothing may follow it there.
    LineComment(&'s str),
    Break(Break),
    Concat(Vec<Self>),
    /// Indented one level more, if the group around it does not fit on a line.
    Indent(Vec<Self>),
    /// Printed on one line if it fits, and otherwise with every break in it a new line, except
    /// those of groups inside it.
    Group {
        docs: Vec<Self>,
        width: usize,
    },
    /// A string whose lines are its own: what is directly in it is not indented, but for
    /// [`Self::StringLine`].
    MultilineString(Vec<Self>),
    /// The start of a line of a multi-line string, without the indentation it had in the source.
    StringLine(&'s str),
}

impl<'s> Doc<'s> {
    pub fn group(docs: Vec<Self>) -> Self {
        let width = docs.iter().map(Self::width).sum();
        Self::Group { docs, width }
    }

    /// How wide this is on one line. A group knows its own, so that asking at every level does not
    /// walk the whole document each time.
    fn width(&self) -> usize {
        match self {
            Self::Text(text) | Self::LineComment(text) | Self::StringLine(text) => text_width(text),
            Self::Break(kind) => kind.width(),
            Self::Concat(docs) | Self::Indent(docs) => docs.iter().map(Self::width).sum(),
            Self::Group { width, .. } => *width,
            Self::MultilineString(_) => LINE_WIDTH,
        }
    }
}

/// The width of text in UTF-16 units, which is what Pkl counts.
pub fn text_width(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.encode_utf16().count()
    }
}
