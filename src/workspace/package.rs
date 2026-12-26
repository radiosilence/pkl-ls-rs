//! Packages: what they are called, and where Pkl keeps the ones it downloaded.

use std::{
    env, fmt, fs,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::{Place, Uri, Version, Workspace};

/// The name of one version of a package.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct PackageUri {
    authority: String,
    /// The path without the version.
    path: String,
    pub version: Version,
    pub sha256: Option<String>,
}

impl PackageUri {
    /// Reads `package://host/path@1.2.3`, with or without `::sha256:…` and a fragment.
    pub fn parse(text: &str) -> Option<Self> {
        let uri = Uri::parse(text)?;
        let whole_path = uri.decoded_path();
        let (path, version) = whole_path.rsplit_once('@')?;
        let (version, sha256) = match version.rsplit_once("::") {
            Some((version, checksum)) => {
                (version, Some(checksum.strip_prefix("sha256:")?.to_owned()))
            }
            None => (version, None),
        };
        Some(Self {
            authority: uri.authority?.into(),
            path: path.to_owned(),
            version: Version::parse(version)?,
            sha256,
        })
    }

    pub fn with_sha256(&self, sha256: Option<String>) -> Self {
        Self {
            sha256,
            ..self.clone()
        }
    }

    /// The name that `pkl download-package` checks the download against.
    pub fn with_checksum(&self) -> String {
        match &self.sha256 {
            Some(sha256) => format!("{self}::sha256:{sha256}"),
            None => self.to_string(),
        }
    }

    /// The path of a file of this package, below a directory of Pkl's cache.
    fn cached(&self, extension: &str) -> String {
        let Self {
            authority,
            path,
            version,
            ..
        } = self;
        let name = path.rsplit('/').next().unwrap_or(path);
        format!("{authority}{path}@{version}/{name}@{version}.{extension}")
    }
}

impl fmt::Display for PackageUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "package://{}{}@{}",
            self.authority, self.path, self.version
        )
    }
}

impl TryFrom<String> for PackageUri {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or_else(|| format!("not the URI of a package: {text}"))
    }
}

impl From<PackageUri> for String {
    fn from(uri: PackageUri) -> Self {
        uri.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Checksums {
    pub sha256: String,
}

/// What a package says about itself, in the file next to its archive.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageMetadata {
    pub package_uri: PackageUri,
    pub dependencies: IndexMap<String, RemoteDependency>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RemoteDependency {
    pub uri: PackageUri,
}

impl PackageMetadata {
    pub fn load(path: &Path) -> Option<Self> {
        serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
    }
}

/// The directories Pkl keeps downloads in: the one it uses, then the one it used to.
pub fn cache_directories() -> Vec<PathBuf> {
    // Neither variable counts unless it is an absolute path.
    let from_env = |name: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let home = env::home_dir().unwrap_or_default();
    let current = from_env("XDG_CACHE_HOME")
        .map(|cache| cache.join("pkl"))
        .or_else(|| {
            cfg!(windows)
                .then(|| from_env("LOCALAPPDATA").map(|data| data.join("pkl/Cache")))
                .flatten()
        })
        .unwrap_or_else(|| home.join(".cache/pkl"));
    vec![current, home.join(".pkl/cache")]
}

impl Workspace {
    /// The directory a package was unpacked from, if it was downloaded.
    pub fn package_root(&self, package: &PackageUri) -> Option<Place> {
        let cached = |extension: &str| {
            let name = package.cached(extension);
            let relative = [
                format!("package-2/{}", encode_path(&name)),
                format!("package-1/{name}"),
            ];
            relative
                .iter()
                .flat_map(|path| self.caches.iter().map(move |cache| cache.join(path)))
                .find(|path| path.is_file())
        };
        cached("json")?;
        Some(Place::Archive {
            archive: cached("zip")?.into(),
            entry: String::new(),
        })
    }
}

/// Spells a path without the characters that Windows reserves, as Pkl does.
fn encode_path(path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for char in path.chars() {
        match char {
            '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*' => {
                encoded.push_str(&format!("({:x})", u32::from(char)));
            }
            '(' => encoded.push_str("(("),
            char => encoded.push(char),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_known_by_its_uri() {
        let text = "package://pkg.pkl-lang.org/pkl-k8s/k8s@1.0.1::sha256:abc#/api/core/v1/Pod.pkl";
        let package = PackageUri::parse(text).unwrap();
        assert_eq!(
            package.to_string(),
            "package://pkg.pkl-lang.org/pkl-k8s/k8s@1.0.1"
        );
        assert_eq!(
            package.with_checksum(),
            "package://pkg.pkl-lang.org/pkl-k8s/k8s@1.0.1::sha256:abc"
        );
        assert_eq!(
            package.cached("zip"),
            "pkg.pkl-lang.org/pkl-k8s/k8s@1.0.1/k8s@1.0.1.zip"
        );
    }

    #[test]
    fn a_package_has_a_version() {
        for text in [
            "package://example.com/foo",
            "package://example.com/foo@latest",
            "foo@1.0.0",
        ] {
            assert_eq!(PackageUri::parse(text), None, "{text}");
        }
    }

    #[test]
    fn reserved_characters_are_encoded() {
        assert_eq!(encode_path("localhost:80/a(b"), "localhost(3a)80/a((b");
    }
}
