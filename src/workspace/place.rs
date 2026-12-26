//! Where a module, or a directory of them, is.

use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};

use super::uri::{Uri, decode, normalize_path};

/// The scheme of the URIs that name, to an editor, what is not a file on disk.
pub const LSP_SCHEME: &str = "pkl-lsp";

/// What a path has to have escaped in a `file:` URI.
const PATH: &AsciiSet = &CONTROLS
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

/// What a URI has to have escaped inside another.
const NESTED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'.')
    .remove(b'-')
    .remove(b'*')
    .remove(b'_');

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// A module of the standard library, by its name.
    Stdlib(Box<str>),
    /// An absolute path without dot segments.
    Disk(PathBuf),
    Https(Uri),
    /// A path in a zip archive, which begins without a slash and is empty for the root.
    Archive {
        archive: Arc<Path>,
        entry: String,
    },
    /// A document that an editor has under a URI that says nothing about where it is.
    Unknown(Box<str>),
}

impl Place {
    pub fn disk(path: &Path) -> Self {
        let mut normal = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                // The parent of the root is the root.
                Component::ParentDir => {
                    normal.pop();
                }
                component => normal.push(component),
            }
        }
        Self::Disk(normal)
    }

    /// The place that a URI from an editor names.
    pub fn from_uri(text: &str) -> Self {
        Self::from_known_uri(text).unwrap_or_else(|| Self::Unknown(text.into()))
    }

    fn from_known_uri(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix("pkl-lsp://") {
            let (origin, path) = rest.split_once('/')?;
            let path = decode(path);
            return match origin {
                "stdlib" => Some(Self::Stdlib(path.strip_suffix(".pkl")?.into())),
                "https" | "jar" => Self::from_known_uri(&path),
                _ => None,
            };
        }
        if let Some(rest) = text.strip_prefix("jar:") {
            let (archive, entry) = rest.rsplit_once("!/")?;
            let Self::Disk(archive) = Self::from_known_uri(archive)? else {
                return None;
            };
            return Some(Self::Archive {
                archive: archive.into(),
                entry: decode(entry),
            });
        }
        let uri = Uri::parse(text)?;
        match &*uri.scheme {
            "file" => {
                let path = uri.decoded_path();
                // `file:///C:/foo` is `C:/foo`.
                let path = if cfg!(windows) {
                    path.trim_start_matches('/')
                } else {
                    &path
                };
                Some(Self::disk(Path::new(path)))
            }
            "pkl" => Some(Self::Stdlib(uri.path)),
            "https" => Some(Self::Https(uri)),
            _ => None,
        }
    }

    /// The URI that Pkl knows this by.
    pub fn uri(&self) -> String {
        match self {
            Self::Stdlib(name) => format!("pkl:{name}"),
            Self::Disk(path) => file_uri(path),
            Self::Https(uri) => uri.to_string(),
            Self::Archive { archive, entry } => {
                format!(
                    "jar:{}!/{}",
                    file_uri(archive),
                    utf8_percent_encode(entry, PATH)
                )
            }
            Self::Unknown(uri) => uri.to_string(),
        }
    }

    /// The URI that an editor can open this by, asking the server for what is not on disk.
    pub fn lsp_uri(&self) -> String {
        let origin = match self {
            Self::Stdlib(name) => return format!("{LSP_SCHEME}://stdlib/{name}.pkl"),
            Self::Disk(_) | Self::Unknown(_) => return self.uri(),
            Self::Https(_) => "https",
            Self::Archive { .. } => "jar",
        };
        let uri = self.uri();
        format!(
            "{LSP_SCHEME}://{origin}/{}",
            utf8_percent_encode(&uri, NESTED)
        )
    }

    /// The last part of the path.
    pub fn name(&self) -> &str {
        match self {
            Self::Stdlib(name) => name,
            Self::Disk(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
            Self::Https(uri) => last_segment(&uri.path),
            Self::Archive { entry, .. } => last_segment(entry),
            Self::Unknown(uri) => last_segment(uri),
        }
    }

    /// The directory this is in.
    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Disk(path) => path.parent().map(|parent| Self::Disk(parent.to_owned())),
            Self::Https(uri) => Some(Self::Https(uri.join(if uri.path.ends_with('/') {
                ".."
            } else {
                "."
            }))),
            Self::Archive { entry, .. } if entry.is_empty() => None,
            Self::Archive { archive, entry } => {
                let parent = entry.rfind('/').map_or("", |end| &entry[..end]);
                Some(Self::Archive {
                    archive: archive.clone(),
                    entry: parent.to_owned(),
                })
            }
            Self::Stdlib(_) | Self::Unknown(_) => None,
        }
    }

    /// Follows a path from this directory, whether or not anything is there.
    pub fn join(&self, path: &str) -> Option<Self> {
        match self {
            Self::Disk(directory) => Some(Self::disk(&directory.join(path))),
            Self::Https(uri) => Some(Self::Https(uri.join(path))),
            Self::Archive { archive, entry } => {
                let path = if path.starts_with('/') {
                    path.to_owned()
                } else {
                    format!("/{entry}/{path}")
                };
                let path = normalize_path(&path.replace("//", "/"));
                let entry = path.trim_matches('/').to_owned();
                Some(Self::Archive {
                    archive: archive.clone(),
                    entry,
                })
            }
            Self::Stdlib(_) | Self::Unknown(_) => None,
        }
    }

    /// The way from this directory to something below or beside it.
    pub fn path_to(&self, other: &Self) -> Option<String> {
        match (self, other) {
            (Self::Disk(from), Self::Disk(to)) => {
                let parts = |path: &Path| -> Option<Vec<String>> {
                    path.components()
                        .map(|part| part.as_os_str().to_str().map(str::to_owned))
                        .collect()
                };
                relative(&parts(from)?, &parts(to)?)
            }
            (
                Self::Archive {
                    archive: from_archive,
                    entry: from,
                },
                Self::Archive {
                    archive: to_archive,
                    entry: to,
                },
            ) if from_archive == to_archive => {
                let parts = |path: &str| -> Vec<String> {
                    path.split('/')
                        .filter(|part| !part.is_empty())
                        .map(str::to_owned)
                        .collect()
                };
                relative(&parts(from), &parts(to))
            }
            _ => None,
        }
    }
}

/// The way from one path to another, taken apart.
pub(super) fn relative(from: &[String], to: &[String]) -> Option<String> {
    let shared = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", from.len() - shared);
    let path = up
        .chain(to[shared..].iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("/");
    (!path.is_empty()).then_some(path)
}

fn file_uri(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    format!("file://{slash}{}", utf8_percent_encode(&path, PATH))
}

fn last_segment(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_editor_can_name_every_place_it_is_given() {
        let archive = |entry: &str| Place::Archive {
            archive: Path::new("/cache/a b.zip").into(),
            entry: entry.to_owned(),
        };
        for (place, uri) in [
            (Place::Stdlib("base".into()), "pkl-lsp://stdlib/base.pkl"),
            (
                Place::disk(Path::new("/foo/bar baz.pkl")),
                "file:///foo/bar%20baz.pkl",
            ),
            (
                Place::Https(Uri::parse("https://example.com/a.pkl").unwrap()),
                "pkl-lsp://https/https%3A%2F%2Fexample.com%2Fa.pkl",
            ),
            (
                archive("foo/bar.pkl"),
                "pkl-lsp://jar/jar%3Afile%3A%2F%2F%2Fcache%2Fa%2520b.zip%21%2Ffoo%2Fbar.pkl",
            ),
            (
                Place::Unknown("untitled:Untitled-1".into()),
                "untitled:Untitled-1",
            ),
        ] {
            assert_eq!(place.lsp_uri(), uri);
            assert_eq!(Place::from_uri(uri), place);
        }
    }

    #[test]
    fn paths_are_followed_in_archives() {
        let root = Place::Archive {
            archive: Path::new("/a.zip").into(),
            entry: String::new(),
        };
        let file = root.join("/foo/bar.pkl").unwrap();
        assert_eq!(file.name(), "bar.pkl");
        let directory = file.parent().unwrap();
        assert_eq!(directory.join("../baz.pkl"), root.join("baz.pkl"));
        assert_eq!(directory.parent(), Some(root.clone()));
        assert_eq!(root.parent(), None);
        assert_eq!(
            directory.path_to(&root.join("baz.pkl").unwrap()).unwrap(),
            "../baz.pkl"
        );
    }
}
