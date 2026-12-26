//! The modules that are imported, amended and extended.

use super::{Checker, Fix, Severity};
use crate::{
    syntax::Node,
    workspace::{MAX_MATCHES, PackageUri, Uri, Version, split_scheme},
};

impl<'a> Checker<'_, 'a> {
    pub(super) fn check_uris(&mut self) {
        for node in self.module.subtree() {
            if !node.kind().has_module_uri() {
                continue;
            }
            let Some(string) = node.module_uri() else {
                continue;
            };
            let Some(uri) = string.string_value() else {
                continue;
            };
            if node.is_glob() {
                self.check_pattern(node, string, &uri);
            } else if self.analysis.import_target(node).is_none() {
                self.check_unresolved_uri(string, &uri);
            }
        }
    }

    fn check_pattern(&mut self, import: Node<'a>, string: Node<'a>, pattern: &str) {
        let file = self.analysis.file(string);
        let own_uri;
        let scheme = match split_scheme(pattern) {
            Some((scheme, _)) => Some(scheme),
            None => {
                own_uri = file.place.uri();
                split_scheme(&own_uri).map(|(scheme, _)| scheme)
            }
        };
        let reader = scheme.and_then(|it| {
            let analysis = self.analysis;
            analysis.workspace.reader_from(it, file, analysis.project)
        });
        let is_globbable = match (&reader, scheme) {
            // What the reader can do may not be known yet, or it may not work at all.
            (Some(reader), _) => !matches!(
                self.analysis.workspace.spec(reader),
                Some(Ok(spec)) if !spec.is_globbable
            ),
            (None, scheme) => !matches!(scheme, Some("pkl" | "http" | "https")),
        };
        if let Some(scheme) = scheme.filter(|_| !is_globbable) {
            self.warning(string, format!("Scheme {scheme} is not globbable"));
            return;
        }
        if pattern.starts_with("...") {
            self.warning(
                string,
                "Cannot combine glob imports with triple-dot module URIs",
            );
            return;
        }
        let Some(matches) = self.analysis.glob_matches(import) else {
            return;
        };
        if matches.places.len() == MAX_MATCHES && matches.exceeded {
            self.report(
                string,
                Severity::Hint,
                format!(
                    "This glob pattern matches too many modules; only showing the first \
                     {MAX_MATCHES}"
                ),
            );
        }
        if matches.places.is_empty() && !matches.exceeded {
            self.warning(string, "Glob pattern has no matches");
        }
    }

    /// Says why a URI leads nowhere.
    fn check_unresolved_uri(&mut self, string: Node<'a>, uri: &str) {
        let workspace = self.analysis.workspace;
        let file = self.analysis.file(string);
        let project = self.analysis.project;
        let place = workspace.locate(uri, file, project);
        if place.is_some_and(|place| workspace.is_pending(&place)) {
            return;
        }
        if let Some(name) = uri.strip_prefix('@')
            && let Some(dependencies) = workspace.dependencies(&file.place, project)
        {
            let name = name.split('/').next().unwrap_or(name);
            match dependencies.get(name) {
                None => {
                    self.warning(string, format!("Cannot find dependency `{name}`."));
                    return;
                }
                Some(dependency) if workspace.dependency_root(dependency).is_none() => {
                    self.warning(string, format!("Missing sources for package `{name}`."))
                        .fix(Fix::download(dependency.uri.clone()));
                    return;
                }
                Some(_) => {}
            }
        }
        if uri.starts_with("package:") && self.check_package_uri(string, uri) {
            return;
        }
        self.warning(string, "Cannot resolve import.");
    }

    /// Whether something is wrong with the name of a package, or it was not downloaded.
    fn check_package_uri(&mut self, string: Node<'a>, uri: &str) -> bool {
        const EXAMPLE: &str = "in `package://example.com/package@1.0.0#/MyModule.pkl`.";
        let Some(parsed) = Uri::parse(uri) else {
            self.warning(string, format!("Malformed URI: `{uri}`."));
            return true;
        };
        let path = parsed.decoded_path();
        let mut lacks = |what: &str, part: &str| {
            self.warning(
                string,
                format!("Package URIs must contain {what}, for example, `{part}` {EXAMPLE}"),
            );
            true
        };
        if parsed.authority.is_none() {
            return lacks("an authority segment", "//example.com");
        }
        if path.is_empty() {
            return lacks("a path segment", "/package@1.0.0");
        }
        let Some((_, version_and_checksum)) = path
            .rsplit_once('@')
            .filter(|(_, version)| !version.is_empty())
        else {
            return lacks("a version", "@1.0.0");
        };
        let Some(fragment) = parsed.decoded_fragment() else {
            return lacks("a fragment", "#/MyModule.pkl");
        };
        // Where a part of the URI is in the source, if it has no escapes.
        let range_of = |part: &str| {
            let start = string.start() + string.text().rfind(part)?;
            Some(start..start + part.len())
        };
        let (version, checksum) = match version_and_checksum.split_once("::") {
            Some((version, checksum)) => (version, Some(checksum)),
            None => (version_and_checksum, None),
        };
        if Version::parse(version).is_none() {
            let range = range_of(version).unwrap_or(string.range());
            self.warning(string, format!("Invalid semver: `{version}`."))
                .at(range);
        } else if checksum.is_some_and(|checksum| !is_checksum(checksum)) {
            self.warning(
                string,
                format!(
                    "Invalid checksum: `{version_and_checksum}`. Checksums should have form \
                     `::sha256:<checksum>`."
                ),
            );
        } else if !fragment.starts_with('/') {
            let range = range_of(&fragment).unwrap_or(string.range());
            self.warning(
                string,
                "Package imports must contain a fragment that starts with `/`.",
            )
            .at(range);
        } else if let Some(package) = PackageUri::parse(uri)
            && self.analysis.workspace.package_root(&package).is_none()
        {
            self.warning(string, format!("Missing sources for package `{package}`."))
                .fix(Fix::download(package));
        } else {
            return false;
        }
        true
    }
}

fn is_checksum(text: &str) -> bool {
    text.split_once(':')
        .is_some_and(|(algorithm, value)| algorithm == "sha256" && !value.contains(':'))
}
