//! String literals, with the code interpolated in them.

use super::{Node, NodeKind, Parsed, Parser, TokenKind as T, error};

const MISPLACED_CONTINUATION: &str = "Invalid line continuation escape sequence.\n\nLine \
    continuations are only allowed in multi-line strings.";

impl Parser<'_> {
    /// A string that may not interpolate, as one node of `kind`.
    pub(super) fn string_constant(&mut self, kind: NodeKind) -> Parsed {
        let start = self.open();
        let opening = self.token().span;
        self.expect(T::StringStart, &["\""])?;
        while self.peek() != T::StringEnd {
            match self.peek() {
                T::InterpolationStart => {
                    return Err(self.error_here("String constant cannot have interpolated values."));
                }
                _ => self.string_part(opening.text(self.source))?,
            }
        }
        let span = opening.to(self.token().span);
        self.advance();
        // Nothing asks for the parts of a constant.
        self.finished.truncate(start);
        self.finished.push(Node::leaf(kind, span));
        Ok(())
    }

    pub(super) fn string(&mut self) -> Parsed {
        let start = self.open();
        self.string_parts()?;
        self.close(start, NodeKind::StringExpr);
        Ok(())
    }

    pub(super) fn multiline_string(&mut self) -> Parsed {
        let start = self.open();
        if self.tokens[self.cursor + 1].kind != T::StringNewline {
            self.advance();
            return Err(
                self.error_here("The content of a multi-line string must begin on a new line.")
            );
        }
        self.string_parts()?;
        self.check_multiline_string(start)?;
        self.close(start, NodeKind::MultilineStringExpr);
        Ok(())
    }

    /// Everything from the opening delimiter to the closing one, without a node of their own.
    fn string_parts(&mut self) -> Parsed {
        let source = self.source;
        let opening = self.token();
        self.bump();
        while self.peek() != T::StringEnd {
            match self.peek() {
                T::StringNewline => self.leaf(NodeKind::StringNewline),
                T::StringContinuation if opening.kind == T::MultilineStringStart => {
                    self.leaf(NodeKind::StringContinuation);
                }
                T::InterpolationStart => {
                    self.bump_with_affixes();
                    self.expression(Some(")"))?;
                    self.affixes();
                    self.expect(T::RParen, &[")"])?;
                }
                _ => self.string_part(opening.span.text(source))?,
            }
        }
        self.bump();
        Ok(())
    }

    /// Text or an escape, in a string that `opening` opens.
    fn string_part(&mut self, opening: &str) -> Parsed {
        match self.peek() {
            T::StringChars => self.leaf(NodeKind::StringChars),
            T::StringEscape => self.leaf(NodeKind::StringEscape),
            T::StringContinuation => return Err(self.error_here(MISPLACED_CONTINUATION)),
            _ => {
                let delimiter: String = opening.chars().rev().collect();
                return Err(self.error_here(format!("Missing `{delimiter}` delimiter.")));
            }
        }
        Ok(())
    }

    /// Checks that the closing delimiter of the string at `start` has a line to itself, and that
    /// every line is indented at least as far.
    fn check_multiline_string(&self, start: usize) -> Parsed {
        let is_newline = |node: &Node| {
            matches!(
                node.kind,
                NodeKind::StringNewline | NodeKind::StringContinuation
            )
        };
        let parts = &self.finished[start..self.finished.len() - 1];
        let (last, before) = parts
            .split_last()
            .expect("the opening delimiter precedes the closing one");
        if last.kind == NodeKind::StringNewline {
            return Ok(());
        }
        let indent = last.span.text(self.source);
        if !before.last().is_some_and(is_newline)
            || last.kind != NodeKind::StringChars
            || !indent.trim().is_empty()
        {
            return Err(error(
                "The closing delimiter of a multi-line string must begin on a new line.",
                last.span,
            ));
        }
        let misplaced = before.windows(2).find(|pair| {
            is_newline(&pair[0])
                && pair[1].kind != NodeKind::StringNewline
                && !pair[1].span.text(self.source).starts_with(indent)
        });
        match misplaced {
            Some(pair) => Err(error(
                "Line must match or exceed indentation of the String's last line.",
                pair[1].span,
            )),
            None => Ok(()),
        }
    }
}
