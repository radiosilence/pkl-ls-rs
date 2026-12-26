//! Versions of Pkl and of packages.

use std::{cmp::Ordering, fmt};

/// A semantic version.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pre_release: Option<Box<str>>,
    build: Option<Box<str>>,
}

impl Version {
    pub const fn new(major: u32, minor: u32) -> Self {
        Self {
            major,
            minor,
            patch: 0,
            pre_release: None,
            build: None,
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let (rest, build) = match text.split_once('+') {
            Some((rest, build)) => (rest, Some(build)),
            None => (text, None),
        };
        let (numbers, pre_release) = match rest.split_once('-') {
            Some((numbers, pre_release)) => (numbers, Some(pre_release)),
            None => (rest, None),
        };
        if pre_release == Some("") || build == Some("") {
            return None;
        }
        let mut numbers = numbers.split('.').map(|number| {
            number
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| number.parse().ok())
                .flatten()
        });
        let version = Self {
            major: numbers.next()??,
            minor: numbers.next()??,
            patch: numbers.next()??,
            pre_release: pre_release.map(Into::into),
            build: build.map(Into::into),
        };
        numbers.next().is_none().then_some(version)
    }
}

/// By precedence, which takes no account of the build.
impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        let numbers = |version: &Self| (version.major, version.minor, version.patch);
        let pre_release = match (&self.pre_release, &other.pre_release) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a
                .split('.')
                .map(Identifier::of)
                .cmp(b.split('.').map(Identifier::of)),
        };
        Some(numbers(self).cmp(&numbers(other)).then(pre_release))
    }
}

/// A part of a pre-release. Numbers come before words.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Identifier<'v> {
    Number(u64),
    Word(&'v str),
}

impl<'v> Identifier<'v> {
    fn of(text: &'v str) -> Self {
        text.parse().map_or(Self::Word(text), Self::Number)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre_release) = &self.pre_release {
            write!(f, "-{pre_release}")?;
        }
        if let Some(build) = &self.build {
            write!(f, "+{build}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_by_precedence() {
        let ascending = [
            "0.25.3",
            "0.26.0-1",
            "0.26.0-2",
            "0.26.0-10",
            "0.26.0-dev",
            "0.26.0-dev.1",
            "0.26.0",
            "1.0.0",
        ];
        for pair in ascending.windows(2) {
            let [older, newer] = [pair[0], pair[1]].map(|text| Version::parse(text).unwrap());
            assert!(older < newer, "{older} < {newer}");
        }
    }

    #[test]
    fn only_whole_versions_are_versions() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "v1.2.3",
            "1.2.3-",
            "1.2.99999999999",
        ] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
        assert_eq!(
            Version::parse("1.2.3-a+b").unwrap().to_string(),
            "1.2.3-a+b"
        );
    }
}
