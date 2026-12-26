//! Where a module, or a directory of them, is.

use std::{
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};

use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};

use super::{
    PROJECT_FILE,
    uri::{Uri, decode, normalize_path},
};

/// The scheme of the URIs that name, to an editor, what is not a file on disk.
pub const LSP_SCHEME: &str = "pkl-lsp";

/// What a path has to have escaped in a `file:` URI.
pub(super) const PATH: &AsciiSet = &CONTROLS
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
    /// What an external reader has. The path of a directory ends with a slash.
    External {
        uri: Uri,
        /// The directory of the project that declares the reader, or `None` if the settings do.
        project: Option<Arc<Path>>,
    },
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
        Self::Disk(normal_path(path))
    }

    /// The place that a URI from an editor names.
    pub fn from_uri(text: &str) -> Self {
        Self::from_known_uri(text).unwrap_or_else(|| Self::Unknown(text.into()))
    }

    fn from_known_uri(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix("pkl-lsp://") {
            let (origin, path) = rest.split_once('/')?;
            let (path, query) = path.split_once('?').unwrap_or((path, ""));
            let path = decode(path);
            return match origin {
                "external_reader" => Some(Self::External {
                    uri: Uri::parse(path.strip_suffix(".pkl")?)?,
                    project: match query.strip_prefix("project=") {
                        Some(project) => match Self::from_known_uri(&decode(project))? {
                            Self::Disk(file) => Some(file.parent()?.into()),
                            _ => return None,
                        },
                        None => None,
                    },
                }),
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
            "file" => Some(Self::disk(Path::new(&file_path(&uri, cfg!(windows))))),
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
            Self::Https(uri) | Self::External { uri, .. } => uri.to_string(),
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
            Self::External { uri, project } => {
                // An editor tells by its name that this is a module, whatever the reader calls it.
                let uri = uri.to_string();
                let uri = utf8_percent_encode(&uri, NESTED);
                let query = project.as_ref().map(|project| {
                    let file = file_uri(&project.join(PROJECT_FILE));
                    format!("?project={}", utf8_percent_encode(&file, NESTED))
                });
                let query = query.unwrap_or_default();
                return format!("{LSP_SCHEME}://external_reader/{uri}.pkl{query}");
            }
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
            Self::Https(uri) | Self::External { uri, .. } => last_segment(&uri.path),
            Self::Archive { entry, .. } => last_segment(entry),
            Self::Unknown(uri) => last_segment(uri),
        }
    }

    /// The directory this is in.
    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Disk(path) => path.parent().map(|parent| Self::Disk(parent.to_owned())),
            Self::Https(uri) => uri.parent().map(Self::Https),
            Self::External { uri, project } => uri.parent().map(|uri| Self::External {
                uri,
                project: project.clone(),
            }),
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

    /// Follows a path from this directory, whether or not anything is there. No path leads to
    /// another machine.
    pub fn join(&self, path: &str) -> Option<Self> {
        match self {
            Self::Disk(directory) => {
                let path = directory.join(path);
                (!is_elsewhere(directory, &path)).then(|| Self::disk(&path))
            }
            Self::Https(uri) => Some(Self::Https(uri.join(path))),
            Self::External { uri, project } => (!uri.is_opaque()).then(|| Self::External {
                uri: uri.join(path),
                project: project.clone(),
            }),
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
            ) if from_archive == to_archive => relative(&segments(from), &segments(to)),
            (
                Self::External {
                    uri: from,
                    project: from_project,
                },
                Self::External { uri: to, project },
            ) if from_project == project
                && (&from.scheme, &from.authority) == (&to.scheme, &to.authority)
                && !from.is_opaque() =>
            {
                relative(&segments(&from.path), &segments(&to.path))
            }
            _ => None,
        }
    }
}

fn segments(path: &str) -> Vec<String> {
    let segments = path.split('/').filter(|segment| !segment.is_empty());
    segments.map(str::to_owned).collect()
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

/// A path without dot segments.
pub(super) fn normal_path(path: &Path) -> PathBuf {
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
    normal
}

/// Whether a path is on a machine that `from` is not on. Windows signs in to it with the user's
/// name and password as soon as it looks there, so no import may lead it to.
pub(super) fn is_elsewhere(from: &Path, path: &Path) -> bool {
    let machine = |path: &Path| match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => None,
            _ => Some(prefix.as_os_str().to_owned()),
        },
        _ => None,
    };
    machine(path).is_some_and(|other| Some(other) != machine(from))
}

fn file_path(uri: &Uri, is_windows: bool) -> String {
    let path = uri.decoded_path();
    match uri.authority.as_deref() {
        _ if !is_windows => path,
        // What another machine shares.
        Some(host) if host != "localhost" => format!("//{host}{path}"),
        _ if path.starts_with("//") => path,
        // `file:///C:/foo` is `C:/foo`.
        _ => path.trim_start_matches('/').to_owned(),
    }
}

fn file_uri(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let slashes = match path.as_bytes() {
        [b'/', b'/', ..] => "",
        [b'/', ..] => "//",
        _ => "///",
    };
    format!("file:{slashes}{}", utf8_percent_encode(&path, PATH))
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

    fn external(uri: &str, project: Option<&str>) -> Place {
        Place::External {
            uri: Uri::parse(uri).unwrap(),
            project: project.map(|project| Path::new(project).into()),
        }
    }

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
                external("fixture:/a%20b/c.pkl", None),
                "pkl-lsp://external_reader/fixture%3A%2Fa%2520b%2Fc.pkl.pkl",
            ),
            (
                external("lib:foo", Some("/p q")),
                "pkl-lsp://external_reader/lib%3Afoo.pkl?project=file%3A%2F%2F%2Fp%2520q%2FPklProject",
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
    fn a_path_on_windows_has_a_drive_or_a_machine() {
        for (uri, path) in [
            ("file:///C:/foo%20bar.pkl", "C:/foo bar.pkl"),
            ("file://server/share/foo.pkl", "//server/share/foo.pkl"),
        ] {
            assert_eq!(file_path(&Uri::parse(uri).unwrap(), true), path);
            assert_eq!(file_uri(Path::new(path)), uri);
        }
    }

    #[cfg(windows)]
    #[test]
    fn no_import_leads_to_another_machine() {
        let directory = Place::disk(Path::new("C:/work"));
        for path in ["//server/share/a.pkl", r"\\server\share\a.pkl"] {
            assert_eq!(directory.join(path), None);
        }
        let shared = Place::disk(Path::new("//server/share/work"));
        assert!(shared.join("a.pkl").is_some());
    }

    #[test]
    fn paths_are_followed_in_what_a_reader_has() {
        let file = external("fixture:/animals/wild/fox.pkl", None);
        let wild = file.parent().unwrap();
        assert_eq!(wild, external("fixture:/animals/wild/", None));
        assert_eq!(wild.join("fox.pkl").as_ref(), Some(&file));
        let above: Vec<_> = std::iter::successors(wild.parent(), Place::parent).collect();
        let expected = ["fixture:/animals/", "fixture:/"].map(|uri| external(uri, None));
        assert_eq!(above, expected);
        let dog = external("fixture:/animals/dog.pkl", None);
        assert_eq!(wild.path_to(&dog).as_deref(), Some("../dog.pkl"));
        assert_eq!(
            wild.path_to(&external("other:/animals/dog.pkl", None)),
            None
        );
        assert_eq!(external("lib:foo", None).parent(), None);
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
