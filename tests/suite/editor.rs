//! An editor with a folder open and a caret in a document, as pkl-lsp's tests have one.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use lsp_types::{Position, TextEdit};
use pkl_ls::{
    features::{Client, Request},
    syntax::{Encoding, Node},
    workspace::{File, Place, Settings, Workspace},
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
        let mut workspace = Workspace::new(Vec::new());
        workspace.set_folders(vec![folder.path().to_owned()]);
        Self {
            workspace,
            client: Client::default(),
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

    pub fn set_modulepath(&mut self, names: &[&str]) {
        let modulepath = names.iter().map(|name| self.folder().join(name)).collect();
        self.workspace.set_settings(Settings {
            modulepath,
            ..Settings::default()
        });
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

fn trim_indent(text: &str) -> String {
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
