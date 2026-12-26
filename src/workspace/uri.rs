//! URIs, as Pkl reads them.

use std::fmt;

use percent_encoding::percent_decode_str;

/// An absolute URI in its parts, each percent-encoded as it was written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uri {
    pub scheme: Box<str>,
    pub authority: Option<Box<str>>,
    pub path: Box<str>,
    pub query: Option<Box<str>>,
    pub fragment: Option<Box<str>>,
}

impl Uri {
    /// `None` for what is relative or malformed.
    pub fn parse(text: &str) -> Option<Self> {
        let (scheme, rest) = split_scheme(text)?;
        if !is_well_formed(rest) {
            return None;
        }
        let (rest, fragment) = split_at(rest, '#');
        let (rest, query) = split_at(rest, '?');
        let (authority, path) = match rest.strip_prefix("//") {
            Some(rest) => {
                let end = rest.find('/').unwrap_or(rest.len());
                (Some(&rest[..end]), &rest[end..])
            }
            None => (None, rest),
        };
        Some(Self {
            scheme: scheme.into(),
            authority: authority
                .filter(|authority| !authority.is_empty())
                .map(Into::into),
            path: path.into(),
            query: query.map(Into::into),
            fragment: fragment.map(Into::into),
        })
    }

    /// Whether this is a name such as `pkl:base`, with no hierarchy to it.
    pub fn is_opaque(&self) -> bool {
        self.authority.is_none() && !self.path.starts_with('/')
    }

    pub fn decoded_path(&self) -> String {
        decode(&self.path)
    }

    pub fn decoded_fragment(&self) -> Option<String> {
        self.fragment.as_deref().map(decode)
    }

    /// The directory that this is in, or `None` for the root and for what has no hierarchy.
    pub fn parent(&self) -> Option<Self> {
        if self.is_opaque() {
            return None;
        }
        let parent = self.join(if self.path.ends_with('/') { ".." } else { "." });
        (parent != *self).then_some(parent)
    }

    /// Follows a relative path from here, as a browser follows a link.
    pub fn join(&self, relative: &str) -> Self {
        let path = if relative.starts_with('/') {
            relative.to_owned()
        } else {
            let directory = self.path.rfind('/').map_or("", |end| &self.path[..=end]);
            format!("{directory}{relative}")
        };
        Self {
            path: normalize_path(&path).into(),
            query: None,
            fragment: None,
            ..self.clone()
        }
    }
}

impl fmt::Display for Uri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.scheme)?;
        match &self.authority {
            Some(authority) => write!(f, "//{authority}")?,
            None if &*self.scheme == "file" => f.write_str("//")?,
            None => {}
        }
        f.write_str(&self.path)?;
        if let Some(query) = &self.query {
            write!(f, "?{query}")?;
        }
        if let Some(fragment) = &self.fragment {
            write!(f, "#{fragment}")?;
        }
        Ok(())
    }
}

/// The scheme of an absolute URI, and what comes after its colon.
pub fn split_scheme(text: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = text.split_once(':')?;
    let is_scheme = scheme.starts_with(|first: char| first.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || "+-.".contains(char));
    is_scheme.then_some((scheme, rest))
}

pub fn decode(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

fn split_at(text: &str, separator: char) -> (&str, Option<&str>) {
    match text.split_once(separator) {
        Some((before, after)) => (before, Some(after)),
        None => (text, None),
    }
}

/// Whether every character may be in a URI, and every `%` begins an escape.
fn is_well_formed(text: &str) -> bool {
    let is_escape = |rest: &[u8]| rest.len() > 2 && rest[1..3].iter().all(u8::is_ascii_hexdigit);
    text.bytes().enumerate().all(|(index, byte)| match byte {
        b'%' => is_escape(&text.as_bytes()[index..]),
        byte => byte > b' ' && byte != 0x7F && !b"\"<>\\^`{|}".contains(&byte),
    })
}

/// Takes `.` and `..` out of a path. One `..` too many goes nowhere.
pub fn normalize_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "." => {}
            ".." if segments.len() > 1 => {
                segments.pop();
            }
            ".." => {}
            segment => segments.push(segment),
        }
    }
    // A path that ends in a dot segment is that of a directory.
    if path.ends_with("/.") || path.ends_with("/..") {
        segments.push("");
    }
    segments.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_is_taken_apart_and_put_back_together() {
        for text in [
            "https://example.com/a/b.pkl?c=d#e",
            "package://pkg.pkl-lang.org/pkl-k8s/k8s@1.0.1#/api/core/v1/Pod.pkl",
            "pkl:base",
            "modulepath:/foo.pkl",
            "file:///foo%20bar.pkl",
        ] {
            assert_eq!(Uri::parse(text).unwrap().to_string(), text);
        }
    }

    #[test]
    fn what_java_would_reject_is_rejected() {
        for text in [
            "foo.pkl",
            "https://example.com/a b",
            "https://example.com/%zz",
            "1:2",
        ] {
            assert_eq!(Uri::parse(text), None, "{text}");
        }
    }

    #[test]
    fn links_are_followed() {
        let uri = Uri::parse("https://example.com/a/b/c.pkl?q").unwrap();
        for (link, path) in [
            ("d.pkl", "/a/b/d.pkl"),
            ("../d.pkl", "/a/d.pkl"),
            ("/d.pkl", "/d.pkl"),
            ("..", "/a/"),
        ] {
            assert_eq!(
                uri.join(link).to_string(),
                format!("https://example.com{path}")
            );
        }
        assert_eq!(
            uri.join("../../../../d.pkl").to_string(),
            "https://example.com/d.pkl"
        );
    }
}
