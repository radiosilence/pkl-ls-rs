//! From the URI in an import to the module it names.

use super::{Dependency, File, Matches, PackageUri, Place, Project, Uri, Workspace, split_scheme};

impl Workspace {
    /// The place that `uri`, written in `from`, names. There may be no module there.
    ///
    /// `project` is the one whose dependencies count.
    pub fn locate(&self, uri: &str, from: &File, project: Option<&Project>) -> Option<Place> {
        // The next module of the same name further up.
        if uri == "..." {
            return self.locate_above(&from.place, from.place.name());
        }
        if split_scheme(uri).is_none() {
            return self.locate_relative(uri, from, project);
        }
        let parsed = Uri::parse(uri)?;
        match &*parsed.scheme {
            "pkl" => Some(self.stdlib(&parsed.path)),
            "https" => Some(Place::Https(parsed)),
            // Only a local module can name others on this machine.
            "file" => match &from.place {
                Place::Disk(_) => self.resolve(&from.place.parent()?, &parsed.decoded_path()),
                _ => None,
            },
            "package" => {
                let path = parsed
                    .decoded_fragment()
                    .filter(|path| path.starts_with('/'))?;
                self.resolve(&self.package_root(&PackageUri::parse(uri)?)?, &path)
            }
            "modulepath" => {
                self.resolve_on_modulepath(&parsed.decoded_path(), self.project_of(&from.place))
            }
            _ => None,
        }
    }

    fn locate_relative(&self, path: &str, from: &File, project: Option<&Project>) -> Option<Place> {
        match &from.place {
            Place::Https(uri) => Some(Place::Https(uri.join(path))),
            Place::Disk(_) | Place::Archive { .. } => {
                if let Some(path) = path.strip_prefix(".../") {
                    return self.locate_above(&from.place, path);
                }
                if path.starts_with('@') {
                    let (root, path) = self.dependency_of(path, from, project)?;
                    return self.resolve(&root, path);
                }
                self.resolve(&from.place.parent()?, path)
            }
            Place::Stdlib(_) | Place::Unknown(_) => None,
        }
    }

    /// The nearest `path` from a directory above the one `from` is in.
    fn locate_above(&self, from: &Place, path: &str) -> Option<Place> {
        let above = std::iter::successors(from.parent()?.parent(), Place::parent);
        above
            .filter_map(|directory| self.resolve(&directory, path))
            .find(|place| place != from)
    }

    /// The root of the dependency that `@foo/bar.pkl` is in, and the rest of the path.
    fn dependency_of<'u>(
        &self,
        uri: &'u str,
        from: &File,
        project: Option<&Project>,
    ) -> Option<(Place, &'u str)> {
        let (name, path) = uri
            .strip_prefix('@')?
            .split_once('/')
            .unwrap_or((&uri[1..], ""));
        let dependencies = self.dependencies(&from.place, project)?;
        let dependency: &Dependency = dependencies.get(name)?;
        Some((self.dependency_root(dependency)?, path))
    }

    /// The modules that a pattern in `from` matches, or `None` for a URI that cannot be one.
    pub fn locate_all(&self, uri: &str, from: &File, project: Option<&Project>) -> Option<Matches> {
        let directory = from.place.parent()?;
        if uri.starts_with("...") {
            return None;
        }
        let Some((scheme, rest)) = split_scheme(uri) else {
            return match &from.place {
                Place::Disk(_) if uri.starts_with('/') && !self.is_on_modulepath(&from.place) => {
                    Some(self.glob(&Place::disk("/".as_ref()), &uri[1..]))
                }
                Place::Disk(_) | Place::Archive { .. } if uri.starts_with('@') => {
                    let (root, path) = self.dependency_of(uri, from, project)?;
                    Some(self.glob(&root, path))
                }
                Place::Disk(_) | Place::Archive { .. } => Some(self.glob(&directory, uri)),
                _ => None,
            };
        };
        match scheme {
            "file" if matches!(from.place, Place::Disk(_)) => {
                let path = rest.trim_start_matches("//");
                Some(self.glob(&Place::disk("/".as_ref()), path.strip_prefix('/')?))
            }
            "package" => {
                let (package, path) = uri.split_once('#')?;
                let root = self.package_root(&PackageUri::parse(package)?)?;
                Some(self.glob(&root, path.strip_prefix('/')?))
            }
            "modulepath" => {
                let path = rest.strip_prefix('/')?;
                let mut matches = Matches::default();
                for root in self.modulepath(self.project_of(&from.place)).iter() {
                    let found = self.glob(root, path);
                    matches.exceeded |= found.exceeded;
                    matches.places.extend(found.places);
                }
                Some(matches)
            }
            _ => None,
        }
    }
}
