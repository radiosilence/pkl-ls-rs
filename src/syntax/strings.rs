//! What strings and quoted identifiers say.

use super::{Kind, Node};

/// An identifier without the backticks that let it be any word.
pub fn unescape_identifier(identifier: &str) -> &str {
    identifier
        .strip_prefix('`')
        .map_or(identifier, |rest| rest.strip_suffix('`').unwrap_or(rest))
}

impl Node<'_> {
    /// The text a string stands for, or `None` if it has interpolations or errors.
    pub fn string_value(self) -> Option<String> {
        let parts = self.children().filter(|child| !child.is(Kind::Quote));
        if self.is(Kind::MultilineStringExpr) {
            return self.multiline_value(parts);
        }
        let mut value = String::new();
        for part in parts {
            match part.kind() {
                Kind::StringPart => value.push_str(part.text()),
                Kind::Escape => push_escape(&mut value, part.text()),
                _ => return None,
            }
        }
        Some(value)
    }

    /// The bytes between a string's quotes.
    pub fn string_contents(self) -> std::ops::Range<usize> {
        let mut quotes = self.children_of(|kind| kind == Kind::Quote);
        let start = quotes.next().map_or(self.start(), Self::end);
        let end = quotes.last().map_or(self.end(), Self::start);
        start..end.max(start)
    }

    /// The indentation of the closing quotes is no part of any line, nor are the
    /// line breaks after the opening quotes and before the closing ones.
    fn multiline_value<'t>(self, parts: impl Iterator<Item = Node<'t>>) -> Option<String> {
        let contents = &self.tree().text()[self.string_contents()];
        let indent = &contents[contents.rfind('\n').map_or(0, |line| line + 1)..];
        let mut value = String::new();
        // The first line begins after the opening quotes' break, which is in the text too.
        let mut at_line_start = false;
        for part in parts {
            match part.kind() {
                Kind::StringPart => {
                    for line in part.text().split_inclusive('\n') {
                        let line = if at_line_start {
                            line.strip_prefix(indent).unwrap_or(line)
                        } else {
                            line
                        };
                        at_line_start = line.ends_with('\n');
                        match line.strip_suffix("\r\n") {
                            Some(line) => {
                                value.push_str(line);
                                value.push('\n');
                            }
                            None => value.push_str(line),
                        }
                    }
                }
                Kind::Escape => {
                    push_escape(&mut value, part.text());
                    at_line_start = false;
                }
                Kind::LineContinuation => at_line_start = true,
                _ => return None,
            }
        }
        let value = value.strip_prefix('\n').unwrap_or(&value);
        Some(value.strip_suffix('\n').unwrap_or(value).to_owned())
    }
}

/// Adds what an escape such as `\n`, `\#u{1F600}` or `\"` stands for.
fn push_escape(value: &mut String, escape: &str) {
    let code = escape.trim_start_matches(['\\', '#']);
    if let Some(hex) = code
        .strip_prefix("u{")
        .and_then(|code| code.strip_suffix('}'))
    {
        value.extend(u32::from_str_radix(hex, 16).ok().and_then(char::from_u32));
        return;
    }
    value.push(match code {
        "n" => '\n',
        "r" => '\r',
        "t" => '\t',
        "\"" => '"',
        // Only a backslash is left, which trimming removed.
        _ => '\\',
    });
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Tree};

    fn value(source: &str) -> Option<String> {
        let tree = Tree::parse(format!("x = {source}"));
        let string = tree.root().subtree().find(|node| node.is_expr()).unwrap();
        assert!(matches!(
            string.kind(),
            Kind::StringExpr | Kind::MultilineStringExpr
        ));
        string.string_value()
    }

    #[test]
    fn escapes_are_replaced() {
        assert_eq!(
            value(r#""a\tb\n\"c\"\\ \u{1F600}""#).unwrap(),
            "a\tb\n\"c\"\\ \u{1F600}"
        );
        assert_eq!(value(r##"#"a\n\#n"#"##).unwrap(), "a\\n\n");
    }

    #[test]
    fn a_string_with_an_interpolation_has_no_constant_value() {
        assert_eq!(value(r#""a \(b) c""#), None);
    }

    #[test]
    fn the_closing_quotes_indentation_is_taken_off_every_line() {
        assert_eq!(
            value("\"\"\"\n  a\n    b\n\n  c\n  \"\"\"").unwrap(),
            "a\n  b\n\nc"
        );
    }

    #[test]
    fn a_continued_line_is_one_line() {
        assert_eq!(
            value("\"\"\"\n  a \\\n  b\\tc\n  \"\"\"").unwrap(),
            "a b\tc"
        );
    }

    #[test]
    fn windows_line_breaks_are_read_as_line_breaks() {
        assert_eq!(value("\"\"\"\r\n  a\r\n  b\r\n  \"\"\"").unwrap(), "a\nb");
    }

    #[test]
    fn an_empty_multiline_string_is_empty() {
        assert_eq!(value("\"\"\"\n\"\"\"").unwrap(), "");
        assert_eq!(value("\"\"\"\n\n\"\"\"").unwrap(), "");
    }
}
