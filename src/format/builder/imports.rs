//! Imports, which are sorted: by whether they are globs, by what kind of place they are from, and
//! by name.

use std::cmp::Ordering;

use super::{Break, Builder, Doc, Node, NodeKind as K, T};

/// Where an import is from, in the order these are listed.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    /// A URI with a scheme: `pkl:json`.
    Absolute,
    /// A dependency of the project: `@library/module.pkl`.
    Project,
    Relative,
}

struct ImportWithComments<'s, 't> {
    /// Imports are apart from those of another group.
    group: (bool, Origin),
    target: &'s str,
    /// The comments above, which move with the import.
    above: &'t [Node],
    import: &'t Node,
    /// The comments after it on its line.
    beside: &'t [Node],
}

impl<'s, 't> Builder<'s, 't> {
    pub(super) fn import(&self, children: &[Node]) -> Doc<'s> {
        Doc::group(self.join_with(
            children,
            |_, _| self.space_or_line(),
            |node, _| self.indented_if(!node.is(T::Import), node),
        ))
    }

    pub(super) fn import_list(&self, children: &'t [Node]) -> Doc<'s> {
        let mut imports = self.imports(children);
        imports.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then_with(|| natural_order(a.target, b.target))
        });
        let mut docs = Vec::new();
        let mut previous_group = None;
        for entry in &imports {
            if let Some(previous) = previous_group.replace(entry.group) {
                docs.push(Doc::Break(if previous == entry.group {
                    Break::ForcedLine
                } else {
                    Break::BlankLine
                }));
            }
            let above = self.join(entry.above, self.space_or_line());
            if !above.is_empty() {
                docs.extend(above);
                docs.push(Doc::Break(Break::ForcedLine));
            }
            docs.push(self.format(entry.import));
            for comment in entry.beside.iter().filter(|node| !node.is(T::Semicolon)) {
                docs.extend([Doc::Break(Break::Space), self.format(comment)]);
            }
        }
        Doc::Concat(docs)
    }

    /// Splits a list into its imports, each with the comments that belong to it.
    fn imports(&self, children: &'t [Node]) -> Vec<ImportWithComments<'s, 't>> {
        let mut imports = Vec::new();
        let mut rest = children;
        while let Some(at) = rest.iter().position(|node| node.kind == K::Import) {
            let (above, from_import) = rest.split_at(at);
            let import = &from_import[0];
            let after = &from_import[1..];
            let beside = after
                .iter()
                .take_while(|node| {
                    node.kind.is_affix() && node.span.first_line == import.span.last_line
                })
                .count();
            let (beside, after) = after.split_at(beside);
            let parts = self.children(import);
            let target = parts
                .iter()
                .find(|part| part.kind == K::StringConstant)
                .map_or("", |part| self.text(part));
            imports.push(ImportWithComments {
                group: (parts[0].is(T::ImportStar), origin(target)),
                target,
                above,
                import,
                beside,
            });
            rest = after;
        }
        imports
    }
}

/// The origin of a quoted `target`.
fn origin(target: &str) -> Origin {
    let target = target.strip_prefix('"').unwrap_or(target);
    let scheme = target.split_once(':').map_or("", |(scheme, _)| scheme);
    if !scheme.is_empty()
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        Origin::Absolute
    } else if target.starts_with('@') {
        Origin::Project
    } else {
        Origin::Relative
    }
}

/// Compares without regard to case, and runs of digits as numbers: `a9` is before `a10`.
///
/// Names equal but for zeros before a number are in order of length.
fn natural_order(a: &str, b: &str) -> Ordering {
    let (mut rest_a, mut rest_b) = (a, b);
    loop {
        let (Some(first_a), Some(first_b)) = (rest_a.chars().next(), rest_b.chars().next()) else {
            // One of them has ended; the other may not have.
            return rest_a
                .is_empty()
                .cmp(&rest_b.is_empty())
                .reverse()
                .then_with(|| a.len().cmp(&b.len()));
        };
        let order = if first_a.is_ascii_digit() && first_b.is_ascii_digit() {
            let number_a = take_number(&mut rest_a);
            let number_b = take_number(&mut rest_b);
            number_a.cmp(&number_b)
        } else {
            rest_a = &rest_a[first_a.len_utf8()..];
            rest_b = &rest_b[first_b.len_utf8()..];
            first_a.to_lowercase().cmp(first_b.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// Takes the digits `text` starts with. One too large for 63 bits counts as zero, as to Pkl.
fn take_number(text: &mut &str) -> i64 {
    let length = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(length);
    *text = rest;
    digits.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_is_a_total_order() {
        let names = [
            "",
            "a",
            "A1",
            "a01",
            "a001",
            "a1b",
            "a1c",
            "a1bbbb",
            "a10",
            "a9",
            "a!",
            "b",
            "a99999999999999999999",
            "a0",
        ];
        for a in names {
            for b in names {
                assert_eq!(natural_order(a, b), natural_order(b, a).reverse());
                for c in names {
                    if natural_order(a, b).is_le() && natural_order(b, c).is_le() {
                        assert!(natural_order(a, c).is_le(), "{a} ≤ {b} ≤ {c}");
                    }
                }
            }
        }
    }
}
