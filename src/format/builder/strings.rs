//! String literals, whose text is kept, and the code interpolated in them, which is formatted.

use super::{Break, Builder, Doc, Node, NodeKind as K, T, join::push_break};

impl<'s> Builder<'s, '_> {
    /// The parts of a string, delimiters included, for the caller to group.
    pub(super) fn string_parts(&self, children: &[Node]) -> Vec<Doc<'s>> {
        let indentation = match children {
            [.., before, last, _]
                if last.kind == K::StringChars
                    && matches!(before.kind, K::StringNewline | K::StringContinuation) =>
            {
                self.text(last)
            }
            _ => "",
        };
        let mut docs = Vec::with_capacity(children.len());
        let mut is_line_start = false;
        let mut parts = children;
        while let [part, rest @ ..] = parts {
            parts = rest;
            if part.kind == K::StringNewline {
                docs.push(Doc::Break(Break::ForcedLine));
                is_line_start = true;
                continue;
            }
            let is_continuation = part.kind == K::StringContinuation;
            let mut text = self.text(part);
            if is_continuation {
                text = &text[..text.len() - "\n".len()];
            }
            if is_line_start {
                // The parser has checked that every line is indented this far.
                let line = text.strip_prefix(indentation).unwrap_or(text);
                let ends_here = rest
                    .first()
                    .is_some_and(|next| next.kind == K::StringNewline);
                if !(line.is_empty() && ends_here) {
                    docs.push(Doc::StringLine(line));
                }
            } else {
                docs.push(Doc::Text(text));
            }
            if is_continuation {
                docs.push(Doc::Break(Break::ForcedLine));
            }
            is_line_start = is_continuation;
            if part.is(T::InterpolationStart) {
                let end = rest.iter().position(|part| part.is(T::RParen));
                let (code, after) = rest.split_at(end.unwrap_or(rest.len()));
                self.interpolation(part, code, after, &mut docs);
                parts = after;
            }
        }
        docs
    }

    /// Adds the `code` of an interpolation, between what is before and after it in the string.
    fn interpolation(&self, start: &Node, code: &[Node], after: &[Node], docs: &mut Vec<Doc<'s>>) {
        let is_printed = |node: &&Node| !node.is(T::Semicolon);
        let (Some(first), Some(last), Some(end)) = (
            code.iter().find(is_printed),
            code.iter().rfind(is_printed),
            after.first(),
        ) else {
            return;
        };
        let builder = Self {
            is_single_line: first.span.first_line == last.span.last_line,
            ..*self
        };
        push_break(docs, builder.separator(start, first, Break::Never));
        docs.extend(builder.join(code, Break::Never));
        push_break(docs, builder.separator(last, end, Break::Never));
    }
}
