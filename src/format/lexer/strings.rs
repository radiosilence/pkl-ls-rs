//! String literals: their delimiters, text and escapes.

use super::{Lexed, Lexer, TokenKind};

/// A string the lexer is inside.
#[derive(Clone, Copy)]
pub(super) struct OpenString {
    is_multiline: bool,
    /// How many `#` surround the quotes, and so follow the backslash of an escape.
    pounds: usize,
    /// How many parentheses are open in the code interpolated here, counting its own.
    pub(super) open_parens: usize,
}

impl OpenString {
    pub(super) fn is_interpolating(self) -> bool {
        self.open_parens > 0
    }

    fn has_pounds(self, text: &str) -> bool {
        text.bytes().take_while(|&byte| byte == b'#').count() >= self.pounds
    }

    /// Whether `text`, which starts with a quote, is where the string ends. If not, how many
    /// quotes to pass over.
    fn ends_at(self, text: &str) -> Result<(), usize> {
        if !self.is_multiline {
            return if self.has_pounds(&text[1..]) {
                Ok(())
            } else {
                Err(1)
            };
        }
        let quotes = text.bytes().take_while(|&byte| byte == b'"').count();
        let is_end = if self.pounds == 0 {
            quotes >= 3
        } else {
            // A fourth quote makes all of them text, as it does to Pkl.
            quotes == 3 && self.has_pounds(&text[quotes..])
        };
        if is_end { Ok(()) } else { Err(quotes) }
    }
}

impl Lexer<'_> {
    /// The rest of `#"` or `##"""`, after the first `#`.
    pub(super) fn pound_string_start(&mut self) -> Lexed {
        self.eat_while(|c| c == '#');
        let pounds = self.position - self.start;
        if self.eat('"') {
            Ok(self.string_start(pounds))
        } else if self.peek().is_none() {
            Err("Unexpected end of file.".to_owned())
        } else {
            Err(self.unexpected("\""))
        }
    }

    pub(super) fn string_start(&mut self, pounds: usize) -> TokenKind {
        let is_multiline = self.rest().starts_with("\"\"");
        self.strings.push(OpenString {
            is_multiline,
            pounds,
            open_parens: 0,
        });
        if is_multiline {
            self.position += 2;
            TokenKind::MultilineStringStart
        } else {
            TokenKind::StringStart
        }
    }

    /// The next token of the text of `string`: a run of characters, or what ended the last one.
    pub(super) fn string_part(&mut self, string: OpenString) -> Lexed {
        let text = self.rest();
        let mut length = 0;
        // What ends a run is ASCII, so bytes will do.
        while let Some(&byte) = text.as_bytes().get(length) {
            let passed_over = match byte {
                b'"' => string.ends_at(&text[length..]),
                b'\\' if string.has_pounds(&text[length + 1..]) => Ok(()),
                b'\n' | b'\r' => Ok(()),
                _ => Err(1),
            };
            match passed_over {
                Ok(()) => break,
                Err(bytes) => length += bytes,
            }
        }
        if length > 0 {
            self.position += length;
            return Ok(TokenKind::StringChars);
        }

        let delimiter = "#".repeat(string.pounds);
        match self.bump() {
            None => Ok(TokenKind::EndOfFile),
            Some('"') => {
                self.position += if string.is_multiline { 2 } else { 0 } + string.pounds;
                self.strings.pop();
                Ok(TokenKind::StringEnd)
            }
            Some('\\') => {
                self.position += string.pounds;
                self.escape()
            }
            Some(_) if !string.is_multiline => Err(format!("Missing `\"{delimiter}` delimiter.")),
            Some(first) => {
                if first == '\r' {
                    self.eat('\n');
                }
                Ok(TokenKind::StringNewline)
            }
        }
    }

    /// An escape whose backslash and pounds are consumed.
    fn escape(&mut self) -> Lexed {
        let Some(first) = self.bump() else {
            return Err("Unexpected end of file.".to_owned());
        };
        match first {
            'n' | 't' | 'r' | '"' | '\\' => Ok(TokenKind::StringEscape),
            'u' => self.unicode_escape(),
            '(' => {
                if let Some(string) = self.strings.last_mut() {
                    string.open_parens = 1;
                }
                Ok(TokenKind::InterpolationStart)
            }
            '\n' => Ok(TokenKind::StringContinuation),
            '\r' => {
                self.eat('\n');
                Ok(TokenKind::StringContinuation)
            }
            ' ' | '\t'
                if self
                    .rest()
                    .trim_start_matches([' ', '\t'])
                    .starts_with(['\n', '\r']) =>
            {
                Err(
                    "Invalid line continuation escape sequence.\n\nWhitespace between the \
                     continuation escape and following newline is not allowed."
                        .to_owned(),
                )
            }
            _ => Err(format!(
                "Invalid character escape sequence `\\{first}`.\n\nValid character escape \
                 sequences are:  \\n  \\r  \\t  \\\"  \\\\ \\<newline>"
            )),
        }
    }

    fn unicode_escape(&mut self) -> Lexed {
        if !self.eat('{') {
            return Err(self.unexpected("{"));
        }
        self.eat_while(char::is_alphanumeric);
        if self.eat('}') {
            return Ok(TokenKind::StringEscape);
        }
        Err(format!(
            "Unterminated Unicode escape sequence `{}`.\n\nUnicode escape sequences must end with \
             `}}`.",
            &self.source[self.start..self.position]
        ))
    }
}
