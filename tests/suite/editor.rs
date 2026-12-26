//! An editor with a folder open and a caret in a document, as pkl-lsp's tests have one.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use lsp_types::{CompletionItem, Position, TextEdit, Url};
use pkl_ls::{
    features::{Client, Request},
    syntax::{Encoding, Node},
    workspace::{File, Place, Project, ProjectMetadata, Settings, Workspace},
};
use tempfile::TempDir;

pub struct Editor {
    pub workspace: Workspace,
    pub client: Client,
    folder: TempDir,
    /// The document written last, and where its `<caret>` was.
    pub path: PathBuf,
    pub caret: Position,
}

impl Editor {
    /// Opens `main.pkl`.
    pub fn with(text: &str) -> Self {
        let mut editor = Self::empty();
        editor.write("main.pkl", text);
        editor
    }

    pub fn empty() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::new(vec![folder.path().join(".cache")]);
        workspace.set_folders(vec![folder.path().to_owned()]);
        Self {
            workspace,
            client: Client {
                snippets: true,
                ..Client::default()
            },
            path: folder.path().join("main.pkl"),
            folder,
            caret: Position::default(),
        }
    }

    pub fn folder(&self) -> &Path {
        self.folder.path()
    }

    /// Writes a file and opens it. The indentation of the first line is taken from every line.
    pub fn write(&mut self, name: &str, text: &str) -> PathBuf {
        let text = trim_indent(text);
        let caret = text.find("<caret>").unwrap_or_default();
        let text = text.replacen("<caret>", "", 1);
        let path = self.folder().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &text).unwrap();
        let place = Place::disk(&path);
        self.workspace.set_text(place.clone(), text, 1);
        let file = self.workspace.known(&place).unwrap();
        self.caret = file.position(caret, Encoding::Utf16);
        self.path.clone_from(&path);
        path
    }

    /// Goes back to a file that was written, with the caret just after the start of some text.
    pub fn open(&mut self, name: &str, text: &str) {
        self.path = self.folder().join(name);
        let file = self.request().file;
        let offset = file.text().find(text).expect("the text is there") + 1;
        self.caret = file.position(offset, Encoding::Utf16);
    }

    /// Everything that was written.
    pub fn files(&self) -> Vec<&File> {
        let mut files = self.workspace.files();
        files.retain(|file| file.is_editable());
        files
    }

    /// A position as `name:line:column`, both counted from 1.
    pub fn name_of(&self, uri: &Url, position: Position) -> String {
        let folder = Url::from_directory_path(self.folder()).unwrap();
        let name = uri
            .as_str()
            .strip_prefix(folder.as_str())
            .unwrap_or(uri.as_str());
        format!("{name}:{}:{}", position.line + 1, position.character + 1)
    }

    /// Writes a zip archive.
    pub fn archive(&self, name: &str, entries: &[(&str, &str)]) -> PathBuf {
        let path = self.folder().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, text) in entries {
            archive
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
        path
    }

    /// Puts a package where Pkl would have downloaded it to. Its URI is without the scheme.
    pub fn package(&self, uri: &str, dependencies: &[(&str, &str)], entries: &[(&str, &str)]) {
        let name = uri.rsplit('/').next().unwrap();
        let base = format!(".cache/package-2/{uri}/{name}");
        self.archive(&format!("{base}.zip"), entries);
        let dependencies: serde_json::Map<_, _> = dependencies
            .iter()
            .map(|(name, uri)| {
                let dependency = serde_json::json!({ "uri": format!("package://{uri}") });
                ((*name).to_owned(), dependency)
            })
            .collect();
        let metadata = serde_json::json!({
            "packageUri": format!("package://{uri}"),
            "dependencies": dependencies,
        });
        let path = self.folder().join(format!("{base}.json"));
        fs::write(path, metadata.to_string()).unwrap();
    }

    pub fn set_modulepath(&mut self, names: &[&str]) {
        let modulepath = names.iter().map(|name| self.folder().join(name)).collect();
        self.workspace.set_settings(Settings {
            modulepath,
            ..Settings::default()
        });
    }

    /// Makes a directory a project that was synced.
    pub fn sync(&mut self, directory: &str, metadata: ProjectMetadata) {
        let directory = self.folder().join(directory);
        self.workspace.set_projects([Project {
            text: String::new(),
            directory,
            metadata,
            resolved: IndexMap::new(),
        }]);
    }

    pub fn completion(&self) -> Vec<CompletionItem> {
        self.request().completion(self.caret)
    }

    pub fn request(&self) -> Request<'_> {
        let file = self.workspace.known(&Place::disk(&self.path)).unwrap();
        Request::new(&self.workspace, file, &self.client)
    }

    /// The definitions of what the caret is on.
    pub fn definitions<T>(&self, check: impl for<'a> FnOnce(&Request<'a>, &[Node<'a>]) -> T) -> T {
        let request = self.request();
        let offset = request.file.offset(self.caret, Encoding::Utf16);
        let definitions = request
            .subject(offset)
            .map(|subject| request.definitions_of(&subject.target))
            .unwrap_or_default();
        check(&request, &definitions)
    }

    /// The text of the one definition of what the caret is on.
    pub fn definition(&self) -> String {
        self.definitions(|_, definitions| match definitions {
            [definition] => definition.text().to_owned(),
            other => panic!("{} definitions: {other:?}", other.len()),
        })
    }
}

pub fn trim_indent(text: &str) -> String {
    let text = text.strip_prefix('\n').unwrap_or(text);
    let indent = text.len() - text.trim_start_matches(' ').len();
    let lines: Vec<_> = text
        .trim_end()
        .split('\n')
        .map(|line| line.get(indent..).unwrap_or_default())
        .collect();
    lines.join("\n")
}

/// A file's text after some edits, which are applied as an editor does: all at once.
pub fn apply(file: &File, edits: &[TextEdit]) -> String {
    let mut edits: Vec<_> = edits
        .iter()
        .map(|edit| {
            let start = file.offset(edit.range.start, Encoding::Utf16);
            let end = file.offset(edit.range.end, Encoding::Utf16);
            (start..end, &edit.new_text)
        })
        .collect();
    edits.sort_by_key(|(range, _)| range.start);
    let mut text = file.text().to_owned();
    for (range, new) in edits.into_iter().rev() {
        text.replace_range(range, new);
    }
    text
}
