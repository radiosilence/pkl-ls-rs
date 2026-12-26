//! From the URI in an import to the module it names.

use percent_encoding::utf8_percent_encode;

use super::{
    Dependency, File, Matches, PackageUri, Place, Project, Reader, Uri, Workspace,
    place::{PATH, is_elsewhere, relative},
    split_scheme,
    uri::decode,
};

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
            "file" if !parsed.is_opaque() => match (&from.place, Place::from_uri(uri)) {
                (Place::Disk(from), Place::Disk(path)) if !is_elsewhere(from, &path) => {
                    Some(Place::Disk(path)).filter(|place| self.exists(place))
                }
                _ => None,
            },
            "package" => {
                let path = parsed
                    .decoded_fragment()
                    .filter(|path| path.starts_with('/'))?;
                self.resolve(&self.package_root(&PackageUri::parse(uri)?)?, &path)
            }
            "modulepath" => {
                let project = self.project_of(&from.place).or(project);
                self.resolve_on_modulepath(&parsed.decoded_path(), project)
            }
            scheme => {
                let reader = self.reader_from(scheme, from, project)?;
                Some(Place::External {
                    uri: parsed,
                    project: reader.project,
                })
            }
        }
    }

    fn locate_relative(&self, path: &str, from: &File, project: Option<&Project>) -> Option<Place> {
        match &from.place {
            Place::Https(uri) => Some(Place::Https(uri.join(path))),
            Place::External { uri, .. } if uri.is_opaque() || path.starts_with('@') => None,
            Place::Disk(_) | Place::Archive { .. } | Place::External { .. } => {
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
            .find(|place| place != from && self.module(place).is_some())
    }

    /// The root of the dependency that `@foo/bar.pkl` is in, and the rest of the path.
    pub fn dependency_of<'u>(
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

    /// The URI to import a module by from another, as short as it can be.
    pub fn uri_between(&self, from: &File, to: &Place) -> String {
        self.dependency_uri(from, to)
            .or_else(|| self.relative_uri(&from.place, to))
            .or_else(|| {
                let path = self.path_on_modulepath(to)?;
                Some(format!("modulepath:/{}", utf8_percent_encode(&path, PATH)))
            })
            .or_else(|| {
                let Place::Archive { entry, .. } = to else {
                    return None;
                };
                let package = &self.package_of(to)?.package_uri;
                Some(format!("{package}#/{}", utf8_percent_encode(entry, PATH)))
            })
            .unwrap_or_else(|| to.uri())
    }

    /// `@foo/bar.pkl`, for a module of something that the project of `from` depends on.
    fn dependency_uri(&self, from: &File, to: &Place) -> Option<String> {
        let dependencies = self.dependencies(&from.place, self.project_of(&from.place))?;
        dependencies.iter().find_map(|(name, dependency)| {
            let path = self.dependency_root(dependency)?.path_to(to)?;
            (!path.starts_with("..")).then(|| format!("@{name}/{path}"))
        })
    }

    /// The path to a module from another that is beside it, on or off the module path.
    pub fn relative_uri(&self, from: &Place, to: &Place) -> Option<String> {
        let path = match (self.path_on_modulepath(from), self.path_on_modulepath(to)) {
            (None, None) => from.parent()?.path_to(to)?,
            (Some(from), Some(to)) => {
                let parts = |path: &str| path.split('/').map(str::to_owned).collect::<Vec<_>>();
                let mut directory = parts(&from);
                directory.pop();
                relative(&directory, &parts(&to))?
            }
            _ => return None,
        };
        // A name after an `@` would be that of a dependency.
        Some(if path.starts_with('@') {
            format!("./{path}")
        } else {
            path
        })
    }

    /// The modules that a pattern in `from` matches, or `None` for a URI that cannot be one.
    pub fn locate_all(&self, uri: &str, from: &File, project: Option<&Project>) -> Option<Matches> {
        if uri.starts_with("...") {
            return None;
        }
        if let Some((scheme, rest)) = split_scheme(uri)
            && let Some(reader) = self.reader_from(scheme, from, project)
        {
            return self.locate_all_external(&reader, rest);
        }
        let directory = from.place.parent()?;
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
                Place::External { .. } => match uri.strip_prefix('/') {
                    Some(path) => Some(self.glob(&directory.join("/")?, path)),
                    None => Some(self.glob(&directory, uri)),
                },
                _ => None,
            };
        };
        // A pattern in a whole URI is encoded as the rest of it is.
        match scheme {
            "file" if matches!(from.place, Place::Disk(_)) => {
                let path = decode(rest.trim_start_matches("//"));
                Some(self.glob(&Place::disk("/".as_ref()), path.strip_prefix('/')?))
            }
            "package" => {
                let (package, path) = uri.split_once('#')?;
                let root = self.package_root(&PackageUri::parse(package)?)?;
                Some(self.glob(&root, decode(path).strip_prefix('/')?))
            }
            "modulepath" => {
                let path = decode(rest.strip_prefix('/')?);
                let mut matches = Matches::default();
                for root in self
                    .modulepath(self.project_of(&from.place).or(project))
                    .iter()
                {
                    let found = self.glob(root, &path);
                    matches.exceeded |= found.exceeded;
                    matches.places.extend(found.places);
                }
                Some(matches)
            }
            _ => None,
        }
    }
    /// The modules of an external reader that a pattern after its scheme matches.
    fn locate_all_external(&self, reader: &Reader, pattern: &str) -> Option<Matches> {
        let spec = self.spec(reader)?.as_ref().ok()?;
        if !spec.is_globbable {
            return None;
        }
        let matches = if spec.has_hierarchical_uris {
            let (authority, path) = match pattern.strip_prefix("//") {
                Some(rest) => rest.split_once('/')?,
                None => ("", pattern.strip_prefix('/')?),
            };
            self.glob(&reader.root(authority), path)
        } else {
            self.glob_names(&reader.everything(), pattern)
        };
        // Until every directory is known there may be more.
        (!self.awaits_listing()).then_some(matches)
    }
}
