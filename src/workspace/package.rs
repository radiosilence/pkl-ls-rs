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

    /// What every version of the package has in common: `package://host/path`.
    pub fn name(&self) -> String {
        format!("package://{}{}", self.authority, self.path)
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
        write!(f, "{}@{}", self.name(), self.version)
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

/// Where a program keeps what it can get again.
pub fn cache_directory(program: &str) -> PathBuf {
    // Neither variable counts unless it is an absolute path.
    let from_env = |name: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if let Some(cache) = from_env("XDG_CACHE_HOME") {
        return cache.join(program);
    }
    if let Some(data) = from_env("LOCALAPPDATA").filter(|_| cfg!(windows)) {
        return data.join(program).join("Cache");
    }
    let home = env::home_dir().unwrap_or_default();
    home.join(".cache").join(program)
}

/// The directories Pkl keeps downloads in: the one it uses, then the one it used to.
pub(super) fn package_caches() -> Vec<PathBuf> {
    let home = env::home_dir().unwrap_or_default();
    vec![cache_directory("pkl"), home.join(".pkl/cache")]
}

impl Workspace {
    /// Every package that was downloaded, by name and with the newest version first.
    pub fn downloaded_packages(&self) -> Vec<PackageUri> {
        let mut packages = Vec::new();
        for cache in &self.caches {
            for (directory, is_encoded) in [("package-2", true), ("package-1", false)] {
                find_packages(
                    &cache.join(directory),
                    "package:/",
                    is_encoded,
                    &mut packages,
                );
            }
        }
        packages.sort_by(|a, b| {
            let names = a.name().cmp(&b.name());
            let versions = b.version.partial_cmp(&a.version);
            names.then(versions.unwrap_or(std::cmp::Ordering::Equal))
        });
        packages.dedup();
        packages
    }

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

/// Finds the packages below a directory of a cache, whose path begins with their host.
fn find_packages(directory: &Path, uri: &str, is_encoded: bool, found: &mut Vec<PackageUri>) {
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    for entry in entries {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let name = if is_encoded { decode_path(&name) } else { name };
        let uri = format!("{uri}/{name}");
        if name.contains('@') {
            found.extend(PackageUri::parse(&uri));
        } else if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            find_packages(&entry.path(), &uri, is_encoded, found);
        }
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

/// The path that was encoded as another.
fn decode_path(encoded: &str) -> String {
    let mut path = String::with_capacity(encoded.len());
    let mut rest = encoded;
    while let Some((before, code)) = rest.split_once('(') {
        path.push_str(before);
        if let Some(after) = code.strip_prefix('(') {
            path.push('(');
            rest = after;
            continue;
        }
        let char = code.split_once(')').and_then(|(code, after)| {
            let char = char::from_u32(u32::from_str_radix(code, 16).ok()?)?;
            Some((char, after))
        });
        let Some((char, after)) = char else {
            // Pkl did not write this.
            path.push('(');
            rest = code;
            continue;
        };
        path.push(char);
        rest = after;
    }
    path + rest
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
        assert_eq!(decode_path("localhost(3a)80/a((b"), "localhost:80/a(b");
        assert_eq!(decode_path("a(zz)b(3a"), "a(zz)b(3a");
    }
}
