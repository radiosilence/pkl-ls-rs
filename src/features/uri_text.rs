//! What has to be escaped in the URIs that are written into a module.

use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::{render, syntax::Node};

/// What has to be escaped in a path that is part of a whole URI.
const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// A path as a part of a whole URI.
pub(super) fn encode(path: &str) -> String {
    utf8_percent_encode(path, SEGMENT).to_string()
}

/// Keeps what means something in a pattern from doing so.
pub(super) fn escape_pattern(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    for char in path.chars() {
        if "*\\{[?".contains(char) {
            escaped.push('\\');
        }
        escaped.push(char);
    }
    escaped
}

/// What a string has between its quotes to say something else.
pub(super) fn contents_for(string: Node<'_>, value: &str) -> String {
    render::string_contents(value, render::hashes(string))
}
