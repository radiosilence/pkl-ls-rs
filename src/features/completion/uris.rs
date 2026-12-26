//! What an import can name.

use std::ops::Range;

use lsp_types::{CompletionItem, CompletionItemKind};
use percent_encoding::percent_decode_str;

use super::items::{Items, Rank};
use crate::{
    features::{
        origin::Origin,
        uri_text::{contents_for, encode, escape_pattern},
    },
    syntax::Node,
    workspace::{PROJECT_FILE, PackageUri, Place, split_scheme},
};

/// Schemes to begin with, and whether modules of one can be imported by a pattern.
const SCHEMES: &[(&str, bool)] = &[
    ("pkl:", false),
    ("file:///", true),
    ("https://", false),
    ("package://", true),
    ("modulepath:/", true),
];

/// The URI in a string that a caret is in.
struct Uri<'a> {
    string: Node<'a>,
    /// What there is before the caret.
    typed: &'a str,
    /// Where it is in the module.
    range: Range<usize>,
    /// Where all of the URI ends.
    end: usize,
    is_glob: bool,
}

impl<'a> Uri<'a> {
    /// What there is after the caret.
    fn rest(&self) -> &'a str {
        &self.string.tree().text()[self.range.end..self.end]
    }

    /// Where the part of the path that the caret is in ends.
    fn segment_end(&self) -> usize {
        let rest = self.rest();
        self.range.end + rest.find('/').unwrap_or(rest.len())
    }

    /// Where the scheme ends that the caret is in, with the slashes after it.
    fn scheme_end(&self) -> usize {
        let whole = &self.string.tree().text()[self.range.start..self.end];
        split_scheme(whole).map_or(self.segment_end(), |(_, rest)| {
            self.end - rest.trim_start_matches('/').len()
        })
    }
}

impl<'a> Items<'_, 'a> {
    /// Adds what the URI in a string can go on with.
    pub fn add_uris(&mut self, string: Node<'a>, offset: usize) {
        let Some(owner) = string.parent().filter(|it| it.kind().has_module_uri()) else {
            return;
        };
        let contents = string.string_contents();
        let uri = Uri {
            string,
            typed: &self.request.file.text()[contents.start..offset],
            range: contents.start..offset,
            end: contents.end,
            is_glob: owner.is_glob(),
        };
        let workspace = self.request.analysis.workspace;
        let place = &self.request.file.place;
        let Some((scheme, rest)) = split_scheme(uri.typed) else {
            return self.add_relative(&uri);
        };
        match scheme {
            "pkl" if !uri.is_glob => self.add_stdlib(&uri),
            "file" => {
                if let Some(path) = rest.strip_prefix("///") {
                    self.add_paths(&uri, &[Place::disk("/".as_ref())], path, true);
                }
            }
            "package" => match uri.typed.split_once('#') {
                Some((package, path)) => {
                    let root = PackageUri::parse(package)
                        .and_then(|package| workspace.package_root(&package));
                    if let Some((root, path)) = root.zip(path.strip_prefix('/')) {
                        self.add_paths(&uri, &[root], path, true);
                    }
                }
                None => self.add_packages(uri.typed, uri.range.start, uri.rest()),
            },
            "modulepath" => {
                let root = workspace.modulepath(workspace.project_of(place));
                if let Some((root, path)) = root.first().zip(rest.strip_prefix('/')) {
                    self.add_paths(&uri, std::slice::from_ref(root), path, true);
                }
            }
            _ => self.add_external(&uri, scheme, rest),
        }
    }

    /// Adds what an external reader has.
    fn add_external(&mut self, uri: &Uri<'_>, scheme: &str, rest: &str) {
        let analysis = &self.request.analysis;
        let workspace = analysis.workspace;
        let reader = workspace.reader_from(scheme, self.request.file, analysis.project);
        let Some((reader, Some(Ok(spec)))) = reader.map(|it| {
            let spec = workspace.spec(&it);
            (it, spec)
        }) else {
            return;
        };
        if spec.has_hierarchical_uris {
            let (authority, path) = match rest.strip_prefix("//") {
                Some(rest) => rest.split_once('/').unwrap_or_default(),
                None => ("", rest),
            };
            if let Some(path) = path
                .strip_prefix('/')
                .or(rest.strip_prefix("//").map(|_| path))
            {
                self.add_paths(uri, &[reader.root(authority)], path, true);
            }
            return;
        }
        for place in workspace.children(&reader.everything()) {
            let item = CompletionItem {
                label: place.uri(),
                kind: Some(CompletionItemKind::MODULE),
                data: Origin::of_module(&place).to_value(),
                ..CompletionItem::default()
            };
            let text = item.label.clone();
            let item = self.replacing(item, uri.range.start..uri.end, text);
            self.push(Rank::Near, item);
        }
    }

    fn add_stdlib(&mut self, uri: &Uri<'_>) {
        for name in self.request.analysis.workspace.stdlib_names() {
            let place = self.request.analysis.workspace.stdlib(&name);
            let item = CompletionItem {
                label: format!("pkl:{name}"),
                kind: Some(CompletionItemKind::MODULE),
                data: Origin::of_module(&place).to_value(),
                ..CompletionItem::default()
            };
            let text = item.label.clone();
            let item = self.replacing(item, uri.range.start..uri.end, text);
            self.push(Rank::Near, item);
        }
    }

    /// Adds what is beside a module, or in a dependency, and ways to name what is elsewhere.
    fn add_relative(&mut self, uri: &Uri<'_>) {
        let analysis = &self.request.analysis;
        let workspace = analysis.workspace;
        let file = self.request.file;
        if !uri.typed.contains('/') {
            let schemes = SCHEMES
                .iter()
                .map(|(scheme, is)| ((*scheme).to_owned(), *is));
            let readers = workspace.readers_from(file, analysis.project);
            let external = readers.iter().filter_map(|reader| {
                // Offering a scheme is no reason to start a program that nobody asked for.
                let spec = if workspace.is_declared(reader) {
                    workspace.spec(reader)
                } else {
                    workspace.heard_spec(reader)
                };
                let spec = spec?.as_ref().ok()?;
                let slash = if spec.has_hierarchical_uris { "/" } else { "" };
                Some((format!("{}:{slash}", reader.scheme), spec.is_globbable))
            });
            for (scheme, is_globbable) in schemes.chain(external) {
                if is_globbable || !uri.is_glob {
                    let item = CompletionItem {
                        label: scheme.clone(),
                        kind: Some(CompletionItemKind::KEYWORD),
                        ..CompletionItem::default()
                    };
                    let item = self.replacing(item, uri.range.start..uri.scheme_end(), scheme);
                    self.push(Rank::Keyword, item);
                }
            }
            let dependencies = workspace.dependencies(&file.place, analysis.project);
            for (name, dependency) in dependencies.into_iter().flatten() {
                let item = CompletionItem {
                    label: format!("@{name}"),
                    kind: Some(CompletionItemKind::MODULE),
                    detail: Some(dependency.uri.to_string()),
                    ..CompletionItem::default()
                };
                let text = item.label.clone();
                let item = self.replacing(item, uri.range.start..uri.segment_end(), text);
                self.push(Rank::Near, item);
            }
        }
        let Some(directory) = file.place.parent() else {
            return;
        };
        if uri.typed.starts_with('@') {
            if let Some((root, path)) = workspace.dependency_of(uri.typed, file, analysis.project)
                && uri.typed.contains('/')
            {
                self.add_paths(uri, &[root], path, false);
            }
        } else if let Some(path) = uri.typed.strip_prefix(".../") {
            if !uri.is_glob {
                let above: Vec<_> =
                    std::iter::successors(directory.parent(), Place::parent).collect();
                self.add_paths(uri, &above, path, false);
            }
        } else if let Some(path) = uri.typed.strip_prefix('/') {
            let roots = workspace.modulepath(workspace.project_of(&file.place));
            let root = match &file.place {
                place if workspace.is_on_modulepath(place) => roots.first().cloned(),
                Place::Disk(_) => Some(Place::disk("/".as_ref())),
                place => place.join("/"),
            };
            self.add_paths(uri, root.as_slice(), path, false);
        } else {
            self.add_paths(uri, &[directory], uri.typed, false);
        }
    }

    /// Adds what is in the directory that `path` leads to from some others.
    fn add_paths(&mut self, uri: &Uri<'_>, from: &[Place], path: &str, is_encoded: bool) {
        let workspace = self.request.analysis.workspace;
        let (directory, typed) = path.rsplit_once('/').unwrap_or((".", path));
        let directory = format!("{directory}/");
        let end = uri.segment_end();
        let is_followed = uri.rest().contains('/');
        for root in from {
            let Some(directory) = workspace.resolve(root, &directory) else {
                continue;
            };
            for child in workspace.children(&directory) {
                // The path of what a reader has is that of its URI, which is encoded.
                let is_external = matches!(child, Place::External { .. });
                let name = if is_external {
                    percent_decode_str(child.name()).decode_utf8_lossy()
                } else {
                    child.name().into()
                };
                let is_directory = workspace.is_directory(&child);
                let is_module = name.ends_with(".pkl") || name == PROJECT_FILE;
                if name.starts_with('.') || !(is_directory || is_module) {
                    continue;
                }
                let mut code = if uri.is_glob {
                    escape_pattern(&name)
                } else {
                    name.to_string()
                };
                if is_encoded || is_external {
                    code = encode(&code);
                }
                if is_directory && !is_followed {
                    code.push('/');
                }
                // A name after an `@` would be that of a dependency.
                if name.starts_with('@') && path == uri.typed && !path.contains('/') {
                    code.insert_str(0, "./");
                }
                let item = CompletionItem {
                    label: name.to_string(),
                    kind: Some(if is_directory {
                        CompletionItemKind::FOLDER
                    } else {
                        CompletionItemKind::FILE
                    }),
                    data: (!is_directory)
                        .then(|| Origin::of_module(&child).to_value())
                        .flatten(),
                    ..CompletionItem::default()
                };
                let start = uri.range.end - typed.len();
                let code = contents_for(uri.string, &code);
                let item = self.replacing(item, start..end, code);
                self.push(Rank::Near, item);
            }
        }
    }
}
