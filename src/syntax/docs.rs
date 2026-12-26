//! Doc comments, and the links in them.

use std::ops::Range;

use pulldown_cmark::{BrokenLink, CowStr, Event, LinkType, Options, Parser, Tag};

use super::Node;

/// What a doc comment says.
pub struct DocComment {
    /// The Markdown, without the slashes that each line begins with.
    pub text: String,
    /// Where each line starts in `text`, and in the module.
    lines: Vec<(usize, usize)>,
}

/// `[Foo.bar]` or `[some text][Foo.bar]`, which names something in Pkl.
pub struct DocLink<'d> {
    comment: &'d DocComment,
    /// All of it in the comment's text, brackets included.
    pub range: Range<usize>,
    /// What it shows, in the comment's text.
    pub label: Range<usize>,
    target: Range<usize>,
}

impl DocComment {
    pub fn of(comment: Node<'_>) -> Self {
        let mut text = String::new();
        let mut lines = Vec::new();
        let mut start = comment.start();
        for line in comment.text().split_inclusive('\n') {
            let own_start = start;
            start += line.len();
            let Some(rest) = line.trim_start().strip_prefix("///") else {
                continue;
            };
            let rest = rest.trim_end_matches(['\r', '\n']);
            let content = rest.strip_prefix(char::is_whitespace).unwrap_or(rest);
            if !lines.is_empty() {
                text.push('\n');
            }
            let indent = line.len() - line.trim_start().len();
            let slashes = indent + 3 + (rest.len() - content.len());
            lines.push((text.len(), own_start + slashes));
            text.push_str(content);
        }
        Self { text, lines }
    }

    /// Every link that is not to a place on the web, which is one that Markdown knows no
    /// definition of.
    pub fn links(&self) -> impl Iterator<Item = DocLink<'_>> {
        let define = |link: BrokenLink<'_>| {
            // In `conditions[x]`, the brackets are part of what is written about.
            let is_apart = !self.text[..link.span.start].ends_with(|before: char| {
                before.is_alphanumeric() || matches!(before, '_' | ']' | ')' | '`')
            });
            (is_apart && is_path(&link.reference))
                .then_some((CowStr::Borrowed(""), CowStr::Borrowed("")))
        };
        Parser::new_with_broken_link_callback(&self.text, Options::empty(), Some(define))
            .into_offset_iter()
            .filter_map(|(event, mut range)| {
                let Event::Start(Tag::Link { link_type, .. }) = event else {
                    return None;
                };
                let text = &self.text[range.clone()];
                let (label, target) = match link_type {
                    LinkType::ShortcutUnknown => {
                        let label = range.start + 1..range.end - 1;
                        (label.clone(), label)
                    }
                    LinkType::CollapsedUnknown => {
                        // The parser leaves the empty brackets out of the range.
                        let brackets = range.start + text.rfind(']')?;
                        if self.text[range.end..].starts_with("[]") {
                            range.end += 2;
                        }
                        let label = range.start + 1..brackets;
                        (label.clone(), label)
                    }
                    LinkType::ReferenceUnknown => {
                        let middle = range.start + text.rfind("][")?;
                        (range.start + 1..middle, middle + 2..range.end - 1)
                    }
                    _ => return None,
                };
                Some(DocLink {
                    comment: self,
                    range,
                    label,
                    target,
                })
            })
    }

    /// Where something in the comment's text is in the module.
    fn source(&self, offset: usize) -> usize {
        let after = self.lines.partition_point(|(start, _)| *start <= offset);
        let (start, source) = self.lines[after - 1];
        source + (offset - start)
    }
}

/// Whether some text could name something in Pkl, if with quotes that it lacks.
fn is_path(text: &str) -> bool {
    text.strip_suffix("()")
        .unwrap_or(text)
        .split('.')
        .all(|name| {
            let is_quoted = name.len() > 2 && name.starts_with('`') && name.ends_with('`');
            let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '-');
            is_quoted
                || name.starts_with(|c: char| is_part(c) && !c.is_numeric())
                    && name.chars().all(is_part)
        })
}

impl<'d> DocLink<'d> {
    /// Whether it is a word of the language that is only to be shown as code.
    pub fn is_keyword(&self) -> bool {
        matches!(
            self.target(),
            "null" | "true" | "false" | "this" | "unknown" | "nothing"
        )
    }

    /// What it names.
    pub fn target(&self) -> &'d str {
        &self.comment.text[self.target.clone()]
    }

    /// `Foo` and `Foo.bar` for `Foo.bar`, each with where its last name is in the module.
    pub fn parts(&self) -> impl Iterator<Item = (&'d str, Range<usize>)> + use<'d> {
        let target = self.target();
        let start = self.comment.source(self.target.start);
        let mut from = 0;
        target.split('.').map(move |name| {
            let range = start + from..start + from + name.len();
            let path = &target[..from + name.len()];
            from += name.len() + 1;
            (path, range)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::{Kind, Tree};

    fn with_comment<T>(source: &str, test: impl FnOnce(&DocComment) -> T) -> T {
        let tree = Tree::parse(source);
        let mut nodes = tree.root().subtree();
        test(&DocComment::of(
            nodes.find(|node| node.is(Kind::DocComment)).unwrap(),
        ))
    }

    #[test]
    fn the_slashes_are_no_part_of_the_text() {
        let source = "class A {\n  ///  One.\n  ///\n  ///Two.\r\n  /// Three.\n  a: Int\n}";
        with_comment(source, |comment| {
            assert_eq!(comment.text, " One.\n\nTwo.\nThree.");
        });
    }

    #[test]
    fn links_are_found_where_markdown_has_them() {
        let source = "\
/// [é][Foo.bar()] and [baz], not `[code]`, [web](https://example.com) or \\[escaped].
///
/// [Baz.qux][]
foo = 1";
        with_comment(source, |comment| {
            let targets: Vec<_> = comment.links().map(|link| link.target()).collect();
            assert_eq!(targets, ["Foo.bar()", "baz", "Baz.qux"]);
            let labels: Vec<_> = comment
                .links()
                .map(|link| &comment.text[link.label])
                .collect();
            assert_eq!(labels, ["é", "baz", "Baz.qux"]);
            assert_eq!(
                &comment.text[comment.links().last().unwrap().range],
                "[Baz.qux][]"
            );
            for link in comment.links() {
                for (path, range) in link.parts() {
                    assert!(path.ends_with(&source[range]), "{path}");
                }
            }
        });
    }
    #[test]
    fn brackets_in_prose_are_no_links() {
        let source = "\
/// Between [200-299], as major[.minor][.patch], in conditions[x] or `a`[b], like [{in}.] and
/// [\"a\", \"b\"], but [cancel-in-progress] and ([$ref]) and [Foo.`x y`].
foo = 1";
        with_comment(source, |comment| {
            let targets: Vec<_> = comment.links().map(|link| link.target()).collect();
            assert_eq!(targets, ["cancel-in-progress", "$ref", "Foo.`x y`"]);
        });
    }
}
