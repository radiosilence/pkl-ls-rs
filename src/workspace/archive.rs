//! Zip archives, which packages and parts of the module path are.

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::BTreeSet,
    fs::File,
    io::{BufReader, Read},
    path::Path,
};

use zip::ZipArchive;

use super::package::PackageMetadata;

pub struct Archive {
    zip: RefCell<ZipArchive<BufReader<File>>>,
    /// The path of every file.
    files: BTreeSet<String>,
    /// The package this is the archive of.
    pub package: Option<PackageMetadata>,
}

impl Archive {
    pub fn open(path: &Path) -> Option<Self> {
        let zip = ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
        // A name that is no text is of no use in an import.
        let files = zip
            .file_names()
            .filter_map(Result::ok)
            .filter(|name| !name.ends_with('/'))
            .map(Cow::into_owned)
            .collect();
        let package = PackageMetadata::load(&path.with_extension("json"));
        Some(Self {
            zip: RefCell::new(zip),
            files,
            package,
        })
    }

    pub fn read(&self, path: &str) -> Option<String> {
        let mut text = String::new();
        self.zip
            .borrow_mut()
            .by_name(path)
            .ok()?
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    }

    pub fn has_file(&self, path: &str) -> bool {
        self.files.contains(path)
    }

    /// Whether anything is below a path. The root is the empty path.
    pub fn has_directory(&self, path: &str) -> bool {
        path.is_empty() || self.below(&format!("{path}/")).next().is_some()
    }

    /// The paths directly in a directory.
    pub fn children(&self, directory: &str) -> BTreeSet<String> {
        let prefix = if directory.is_empty() {
            String::new()
        } else {
            format!("{directory}/")
        };
        self.below(&prefix)
            .map(|file| {
                let name = file[prefix.len()..].split('/').next().unwrap_or_default();
                format!("{prefix}{name}")
            })
            .collect()
    }

    fn below<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a String> {
        self.files
            .range(prefix.to_owned()..)
            .take_while(move |file| file.starts_with(prefix))
    }
}
