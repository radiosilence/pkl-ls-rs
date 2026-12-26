//! Turns a document into text, deciding which groups fit on a line.

use super::doc::{Break, Doc, LINE_WIDTH, text_width};

const INDENT: &str = "  ";

pub fn print(doc: &Doc, capacity: usize) -> String {
    let mut printer = Printer {
        output: String::with_capacity(capacity),
        indent: 0,
        column: 0,
        is_line_start: false,
        is_after_line_comment: false,
    };
    printer.doc(doc, false);
    printer.output.push('\n');
    printer.output
}

struct Printer {
    output: String,
    /// How many levels new lines are indented.
    indent: usize,
    column: usize,
    /// Whether the line still needs its indentation, which an empty line never gets.
    is_line_start: bool,
    /// Whether the line ends in a comment, which must not swallow what is printed next.
    is_after_line_comment: bool,
}

impl Printer {
    /// Prints `doc`, in a group that is `wrapped` if it does not fit on a line.
    fn doc(&mut self, doc: &Doc, wrapped: bool) {
        match doc {
            Doc::Text(text) => self.text(text),
            Doc::LineComment(text) => {
                self.text(text);
                self.is_after_line_comment = true;
            }
            Doc::Break(kind) => self.line_break(*kind, wrapped),
            Doc::Concat(docs) => self.docs(docs, wrapped),
            Doc::Group { docs, width } => self.docs(docs, self.column + width > LINE_WIDTH),
            Doc::Indent(docs) if wrapped => {
                // Counted here as well as at the next new line, as `pkl format` does.
                self.column += INDENT.len();
                self.indent += 1;
                self.docs(docs, wrapped);
                self.indent -= 1;
            }
            Doc::Indent(docs) => self.docs(docs, wrapped),
            Doc::MultilineString(docs) => {
                for doc in docs {
                    if matches!(doc, Doc::Break(Break::ForcedLine)) {
                        self.new_line();
                        self.is_line_start = false;
                    } else {
                        self.doc(doc, false);
                    }
                }
            }
            Doc::StringLine(text) => {
                self.is_line_start = true;
                self.column += self.indent * INDENT.len();
                self.text(text);
            }
        }
    }

    fn docs(&mut self, docs: &[Doc], wrapped: bool) {
        for doc in docs {
            self.doc(doc, wrapped);
        }
    }

    fn line_break(&mut self, kind: Break, wrapped: bool) {
        match kind {
            Break::Never => {}
            Break::Space => self.text(" "),
            Break::Semicolon => self.text("; "),
            Break::ForcedLine => self.new_line(),
            Break::BlankLine => {
                self.new_line();
                self.new_line();
            }
            Break::CommaLine if wrapped => {
                self.text(",");
                self.new_line();
            }
            Break::Line | Break::SpaceOrLine | Break::SemicolonOrLine if wrapped => {
                self.new_line();
            }
            Break::Line | Break::CommaLine => {}
            Break::SpaceOrLine => self.text(" "),
            Break::SemicolonOrLine => self.text("; "),
        }
    }

    fn text(&mut self, text: &str) {
        if self.is_after_line_comment {
            self.new_line();
        }
        if self.is_line_start {
            for _ in 0..self.indent {
                self.output.push_str(INDENT);
            }
            self.is_line_start = false;
        }
        self.column += text_width(text);
        self.output.push_str(text);
    }

    fn new_line(&mut self) {
        self.output.push('\n');
        self.column = self.indent * INDENT.len();
        self.is_line_start = true;
        self.is_after_line_comment = false;
    }
}
