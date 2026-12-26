//! What `import*` finds.

use regex_lite::Regex;

use super::{Place, Workspace};

/// As many modules as are looked at for one pattern.
pub const MAX_MATCHES: usize = 300;

/// How many directories, and how much in them, is looked at for one pattern, so that
/// `**/*/../**` ends and `/**` does not go through the whole disk.
const MAX_DIRECTORIES: usize = 16_384;
const MAX_ENTRIES: usize = 262_144;

/// What a pattern matches.
#[derive(Clone, Debug, Default)]
pub struct Matches {
    pub places: Vec<Place>,
    /// Whether there are more than [`MAX_MATCHES`], or may be more as not all was looked at.
    pub exceeded: bool,
}

impl Workspace {
    /// Finds what a pattern matches from a directory, or from the root if it begins with a slash.
    pub(super) fn glob(&self, directory: &Place, pattern: &str) -> Matches {
        let key = (directory.clone(), pattern.to_owned());
        if let Some(matches) = self.globs.borrow().get(&key) {
            return matches.clone();
        }
        let mut search = Search {
            workspace: self,
            directories: 0,
            entries: 0,
            matches: Matches::default(),
        };
        if pattern.is_empty() {
            search.matches.places.push(directory.clone());
        } else {
            let parts: Vec<_> = pattern.split('/').collect();
            search.expand(directory, &parts);
            search.matches.exceeded |= search.is_over();
        }
        // What an external reader has may still be on its way.
        if !matches!(directory, Place::External { .. }) {
            self.globs.borrow_mut().insert(key, search.matches.clone());
        }
        search.matches
    }

    /// Finds what a pattern matches among names without any hierarchy.
    pub(super) fn glob_names(&self, everything: &Place, pattern: &str) -> Matches {
        let regex = to_regex(pattern);
        let is_match = |place: &Place| match (&regex, place) {
            (Some(regex), Place::External { uri, .. }) => regex.is_match(&uri.decoded_path()),
            _ => false,
        };
        let mut places = self.children(everything);
        places.retain(is_match);
        let exceeded = places.len() > MAX_MATCHES;
        places.truncate(MAX_MATCHES);
        Matches { places, exceeded }
    }
}

struct Search<'w> {
    workspace: &'w Workspace,
    directories: usize,
    entries: usize,
    matches: Matches,
}

impl Search<'_> {
    fn is_over(&self) -> bool {
        self.directories > MAX_DIRECTORIES || self.entries > MAX_ENTRIES
    }

    fn expand(&mut self, directory: &Place, parts: &[&str]) {
        let Some((part, rest)) = parts.split_first() else {
            return;
        };
        let found = match *part {
            "." => vec![directory.clone()],
            part if !part.contains(['[', '{', '\\', '*', '?']) => {
                let slash = if rest.is_empty() { "" } else { "/" };
                let found = self.workspace.resolve(directory, &format!("{part}{slash}"));
                found.into_iter().collect()
            }
            part => self.matching(directory, part),
        };
        for place in found {
            if rest.is_empty() {
                self.matches.exceeded = self.matches.places.len() == MAX_MATCHES;
                if !self.matches.exceeded {
                    self.matches.places.push(place);
                }
            } else if self.workspace.is_directory(&place) {
                self.expand(&place, rest);
            }
            if self.matches.exceeded {
                return;
            }
        }
    }

    fn matching(&mut self, directory: &Place, part: &str) -> Vec<Place> {
        let Some(regex) = to_regex(part) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        self.list(directory, "", &regex, part.contains("**"), &mut found);
        found
    }

    /// Adds what is in a directory, or anywhere below it if the pattern is to cross directories.
    fn list(
        &mut self,
        directory: &Place,
        path: &str,
        regex: &Regex,
        deep: bool,
        found: &mut Vec<Place>,
    ) {
        self.directories += 1;
        if self.is_over() {
            return;
        }
        for child in self.workspace.children(directory) {
            self.entries += 1;
            if self.is_over() {
                return;
            }
            let path = format!("{path}{}", child.name());
            if regex.is_match(&path) {
                found.push(child.clone());
            }
            if deep && self.workspace.is_directory(&child) {
                self.list(&child, &format!("{path}/"), regex, deep, found);
            }
        }
    }
}

/// The regular expression that matches as a glob pattern does, or `None` if it is malformed.
fn to_regex(pattern: &str) -> Option<Regex> {
    let mut regex = String::from("^");
    let mut in_group = false;
    let mut chars = pattern.chars().peekable();
    while let Some(char) = chars.next() {
        // `*(…)` and the like are reserved.
        if "?*+@!".contains(char) && chars.peek() == Some(&'(') {
            return None;
        }
        match char {
            '{' if in_group => return None,
            '{' => {
                in_group = true;
                regex.push_str("(?:(?:");
            }
            '}' if in_group => {
                in_group = false;
                regex.push_str("))");
            }
            ',' if in_group => regex.push_str(")|(?:"),
            '\\' => {
                let escaped = chars.next().filter(|char| "?*[{\\".contains(*char))?;
                regex.push('\\');
                regex.push(escaped);
            }
            '[' => character_class(&mut chars, &mut regex)?,
            '?' => regex.push('.'),
            '*' if chars.next_if_eq(&'*').is_some() => regex.push_str(".*"),
            '*' => regex.push_str("[^/]*"),
            char => push_literal(&mut regex, char),
        }
    }
    if in_group {
        return None;
    }
    regex.push('$');
    Regex::new(&regex).ok()
}

fn character_class(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    regex: &mut String,
) -> Option<()> {
    regex.push('[');
    if chars.next_if_eq(&'!').is_some() {
        regex.push_str("^/");
    }
    let mut first = true;
    loop {
        match chars.next()? {
            // A bracket that comes first is one of the characters.
            ']' if !first => break,
            '/' => return None,
            '[' if matches!(chars.peek(), Some(':' | '=' | '.')) => return None,
            '-' => regex.push('-'),
            char => push_literal(regex, char),
        }
        first = false;
    }
    regex.push(']');
    Some(())
}

fn push_literal(regex: &mut String, char: char) {
    // `\<` and `\>` are the ends of words.
    if char.is_ascii_punctuation() && !"<>".contains(char) {
        regex.push('\\');
    }
    regex.push(char);
}

#[cfg(test)]
mod tests {
    use super::to_regex;

    #[test]
    fn patterns_match_names() {
        for (pattern, name, matches) in [
            ("*.pkl", "foo.pkl", true),
            ("*.pkl", "foo/bar.pkl", false),
            ("**.pkl", "foo/bar.pkl", true),
            ("f?o", "foo", true),
            ("{foo,ba[rz]}.pkl", "baz.pkl", true),
            ("{foo,ba[rz]}.pkl", "bat.pkl", false),
            ("[!a-c]", "d", true),
            ("[!a-c]", "b", false),
            ("[^a]", "^", true),
            ("[]a]", "]", true),
            ("a@b+c", "a@b+c", true),
            ("\\*", "*", true),
            ("\\*", "a", false),
        ] {
            let regex = to_regex(pattern).unwrap();
            assert_eq!(regex.is_match(name), matches, "{pattern} on {name}");
        }
    }

    #[test]
    fn malformed_patterns_match_nothing() {
        for pattern in ["{a", "{a,{b}}", "[a", "[[:alpha:]]", "\\a", "*(a)", "a\\"] {
            assert!(to_regex(pattern).is_none(), "{pattern}");
        }
    }
}
