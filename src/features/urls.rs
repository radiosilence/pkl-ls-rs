//! What an editor opens modules by.

use std::{
    cell::RefCell,
    fs,
    hash::{Hash, Hasher},
    io,
    path::{Component, Path, PathBuf},
};

use lsp_types::Url;
use rustc_hash::{FxHashMap, FxHasher};

use super::Client;
use crate::{
    syntax::FileId,
    workspace::{File, Place},
};

/// Copies of the modules that are in no file of their own, such as those of a package, for an
/// editor that cannot ask for their text.
#[derive(Debug)]
pub struct Copies {
    directory: PathBuf,
    /// What each path that was given out is a copy of, and as which file that was read. It is
    /// another each time that it is read.
    originals: RefCell<FxHashMap<PathBuf, (Place, FileId)>>,
}

impl Copies {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            originals: RefCell::default(),
        }
    }

    pub fn original(&self, path: &Path) -> Option<Place> {
        let originals = self.originals.borrow();
        originals.get(path).map(|(place, _)| place.clone())
    }

    /// Whether a path is that of a copy, perhaps from another time.
    pub fn has(&self, path: &Path) -> bool {
        path.starts_with(&self.directory)
    }

    fn copy(&self, file: &File) -> io::Result<PathBuf> {
        let path = self.path(&file.place);
        let own = (file.place.clone(), file.id());
        if self.originals.borrow().get(&path) == Some(&own) {
            return Ok(path);
        }
        if !fs::read(&path).is_ok_and(|text| text == file.text().as_bytes()) {
            if let Some(directory) = path.parent() {
                fs::create_dir_all(directory)?;
            }
            // One that cannot be written to can still be replaced. Other servers may be at it too,
            // and one that was stopped may have left its own.
            let new = path.with_extension(format!("{}.new", std::process::id()));
            if new.exists() {
                fs::remove_file(&new)?;
            }
            fs::write(&new, file.text())?;
            let mut permissions = fs::metadata(&new)?.permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&new, permissions)?;
            fs::rename(&new, &path)?;
        }
        let mut originals = self.originals.borrow_mut();
        originals.insert(path.clone(), own);
        Ok(path)
    }

    /// Where the copy of a module is. Its directory says roughly where the original is from.
    fn path(&self, place: &Place) -> PathBuf {
        let (origin, path) = match place {
            Place::Archive { archive, entry } => {
                let name = archive.file_stem().unwrap_or_default().to_string_lossy();
                (format!("{name}-{}", hash(archive)), entry.clone())
            }
            Place::Stdlib(name) => ("stdlib".into(), format!("{name}.pkl")),
            place => (hash(place), place.name().to_owned()),
        };
        // Nothing in an archive can name a path outside of the directory.
        let path = Path::new(&path)
            .components()
            .filter(|component| matches!(component, Component::Normal(_)));
        self.directory.join(origin).join(path.collect::<PathBuf>())
    }
}

fn hash(value: &(impl Hash + ?Sized)) -> String {
    let mut hasher = FxHasher::default();
    value.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

impl Client {
    /// The URI that the editor opens a file by.
    pub fn url(&self, file: &File) -> Option<Url> {
        if let Some(copies) = self.copies.as_ref().filter(|_| !file.is_editable()) {
            match copies.copy(file) {
                Ok(path) => return Url::from_file_path(path).ok(),
                Err(error) => tracing::warn!(%error, "cannot copy a module"),
            }
        }
        Url::parse(&file.place.lsp_uri()).ok()
    }

    /// The module that a URI from the editor is of.
    pub fn place(&self, url: &Url) -> Place {
        let place = Place::from_uri(url.as_str());
        match (&self.copies, &place) {
            (Some(copies), Place::Disk(path)) => copies.original(path).unwrap_or(place),
            _ => place,
        }
    }
}
