//! Every module there is to know about: the ones open in an editor, and those they lead to.
//!
//! Modules are read when something asks for them, and kept. A module that takes
//! a while to get, such as one from the web, is not waited for: it goes on a
//! list of what is wanted, and is there the next time once it was delivered.

mod archive;
mod discover;
mod file;
mod glob;
mod locate;
mod modulepath;
mod package;
mod place;
mod project;
mod reader;
mod settings;
mod stdlib;
mod uri;
mod version;
mod wanted;

use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};

use elsa::{FrozenMap, FrozenVec};
use rustc_hash::FxHashMap;

use archive::Archive;

use crate::syntax::{FileId, Tree};

pub use discover::{Found, discover};
pub use file::File;
pub use glob::{MAX_MATCHES, Matches};
pub use package::{PackageMetadata, PackageUri, cache_directory};
pub use place::Place;
pub use project::{
    Dependency, PROJECT_FILE, Project, ProjectMetadata, ReaderCommand, ResolvedDependency,
};
pub use reader::{Element, Reader, ReaderKind, Spec};
pub use settings::Settings;
use uri::normalize_path;
pub use uri::{Uri, split_scheme};
pub use version::Version;
use wanted::Progress;
pub use wanted::{Delivery, Want};

/// Fewer files than this are not worth a thread.
const MIN_SHARE: usize = 16;

/// The stack of a thread that parses, which needs more the deeper a module is nested.
pub const PARSER_STACK: usize = 16 << 20;

pub struct Workspace {
    files: FrozenVec<Box<File>>,
    by_place: RefCell<FxHashMap<Place, FileId>>,
    /// `None` for what is no archive.
    archives: FrozenMap<PathBuf, Box<Option<Archive>>>,
    /// The folders open in the editor.
    folders: Vec<PathBuf>,
    settings: Settings,
    /// Synced projects by their directory.
    projects: FxHashMap<PathBuf, Project>,
    /// The directories that downloaded packages are in.
    caches: Vec<PathBuf>,
    wanted: RefCell<FxHashMap<Want, Progress>>,
    /// Whether something was needed that is on its way.
    is_missing_one: Cell<bool>,
    /// What is in the directories of external readers.
    listings: FxHashMap<Place, Vec<Place>>,
    /// What external readers can do, or what is wrong with them.
    specs: FxHashMap<Reader, Result<Spec, String>>,
    /// The roots that `modulepath:` URIs are looked up in, by project.
    modulepaths: RefCell<FxHashMap<Option<PathBuf>, Rc<[Place]>>>,
}

/// What a file is made from.
struct Source {
    tree: Tree,
    written: Option<SystemTime>,
}

impl Source {
    fn parse(text: impl Into<Box<str>>) -> Self {
        Self {
            tree: Tree::parse(text),
            written: None,
        }
    }

    fn read(path: &Path) -> Option<Self> {
        // The time is from before the text is, so that a change in between is not missed.
        let written = modified(path);
        Some(Self {
            written,
            ..Self::parse(fs::read_to_string(path).ok()?)
        })
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|it| it.modified()).ok()
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new(package::package_caches())
    }
}

impl Workspace {
    /// `caches` are directories that Pkl keeps downloads in.
    pub fn new(caches: Vec<PathBuf>) -> Self {
        Self {
            files: FrozenVec::new(),
            by_place: RefCell::default(),
            archives: FrozenMap::new(),
            folders: Vec::new(),
            settings: Settings::default(),
            projects: FxHashMap::default(),
            caches,
            wanted: RefCell::default(),
            is_missing_one: Cell::new(false),
            listings: FxHashMap::default(),
            specs: FxHashMap::default(),
            modulepaths: RefCell::default(),
        }
    }

    pub fn file(&self, id: FileId) -> &File {
        self.files
            .get(id.0 as usize)
            .expect("an id is made with its file")
    }

    /// Every module that was read so far, by place.
    pub fn files(&self) -> Vec<&File> {
        let ids: Vec<_> = self.by_place.borrow().values().copied().collect();
        let mut files: Vec<_> = ids.into_iter().map(|id| self.file(id)).collect();
        files.sort_unstable_by(|a, b| a.place.cmp(&b.place));
        files
    }

    /// The module at a place, or `None` if there is none or it is yet to arrive.
    pub fn module(&self, place: &Place) -> Option<&File> {
        if let Some(id) = self.by_place.borrow().get(place) {
            return Some(self.file(*id));
        }
        let source = self.read(place)?;
        Some(self.add(place.clone(), source, None))
    }

    /// The file for a place that is already known.
    pub fn known(&self, place: &Place) -> Option<&File> {
        self.by_place.borrow().get(place).map(|id| self.file(*id))
    }

    fn add(&self, place: Place, source: Source, version: Option<i32>) -> &File {
        let id = FileId(u32::try_from(self.files.len()).expect("there are fewer than 2³² files"));
        self.by_place.borrow_mut().insert(place.clone(), id);
        let mut file = File::new(id, place, source.tree, version);
        file.written = source.written;
        self.files.push_get(Box::new(file))
    }

    fn read(&self, place: &Place) -> Option<Source> {
        let text = match place {
            Place::Stdlib(name) => stdlib::text(name).map(str::to_owned),
            Place::Disk(path) => return Source::read(path),
            Place::Archive { archive, entry } => self.archive(archive)?.read(entry),
            Place::Https(_) | Place::External { .. } => {
                self.want(Want::Module(place.clone()));
                None
            }
            Place::Unknown(_) => None,
        };
        text.map(Source::parse)
    }

    /// The standard library in the editor, when what is being worked on is Pkl itself.
    fn stdlib_folder(&self) -> Option<PathBuf> {
        let mut folders = self.folders.iter().map(|folder| folder.join("stdlib"));
        folders.find(|folder| folder.join("base.pkl").is_file())
    }

    /// Where a module of the standard library is.
    pub fn stdlib(&self, name: &str) -> Place {
        match self.stdlib_folder() {
            Some(folder) => Place::Disk(folder.join(format!("{name}.pkl"))),
            None => Place::Stdlib(name.into()),
        }
    }

    /// The names of the modules in the standard library.
    pub fn stdlib_names(&self) -> Vec<String> {
        let Some(folder) = self.stdlib_folder() else {
            return stdlib::names().map(str::to_owned).collect();
        };
        let modules = self.children(&Place::Disk(folder));
        modules
            .iter()
            .filter_map(|module| Some(module.name().strip_suffix(".pkl")?.to_owned()))
            .collect()
    }

    // Changes.

    /// Takes the text of a document from an editor.
    pub fn set_text(&mut self, place: Place, text: impl Into<Box<str>>, version: i32) {
        let source = Source::parse(text);
        match self.by_place.get_mut().get(&place) {
            Some(id) => {
                let id = *id;
                let file = File::new(id, place, source.tree, Some(version));
                *self.files.as_mut()[id.0 as usize] = file;
            }
            None => {
                self.add(place, source, Some(version));
            }
        }
    }

    /// Reads any number of files, those that are known already aside.
    pub fn load(&mut self, paths: &[PathBuf]) {
        let known = self.by_place.get_mut();
        let new: Vec<_> = paths
            .iter()
            .map(|path| Place::disk(path))
            .filter(|place| !known.contains_key(place))
            .collect();
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let sources: Vec<_> = std::thread::scope(|scope| {
            let share = new.len().div_ceil(threads).max(MIN_SHARE);
            let shares = new.chunks(share).map(|places| {
                let read = move || {
                    let sources = places.iter().map(|place| match place {
                        Place::Disk(path) => Source::read(path),
                        _ => None,
                    });
                    sources.collect::<Vec<_>>()
                };
                std::thread::Builder::new()
                    .stack_size(PARSER_STACK)
                    .spawn_scoped(scope, read)
            });
            // Threads are started before the first is waited for.
            let shares: Vec<_> = shares.collect();
            shares
                .into_iter()
                .flat_map(|share| share.ok().and_then(|it| it.join().ok()).unwrap_or_default())
                .collect()
        });
        for (place, source) in new.into_iter().zip(sources) {
            if let Some(source) = source {
                self.add(place, source, None);
            }
        }
    }

    /// Forgets the files that were written to since they were read, and says if there were any.
    pub fn refresh_written(&mut self) -> bool {
        let files = self.files();
        let written = files.iter().filter(|file| match &file.place {
            Place::Disk(path) if file.version.is_none() => modified(path) != file.written,
            _ => false,
        });
        let places: Vec<_> = written.map(|file| file.place.clone()).collect();
        for place in &places {
            self.refresh(place);
        }
        !places.is_empty()
    }

    /// Forgets what was read from a place, because it may have changed. What an
    /// editor has open is not read from anywhere.
    pub fn refresh(&mut self, place: &Place) {
        let Some(id) = self.by_place.get_mut().get(place).copied() else {
            return;
        };
        if self.file(id).version.is_some() {
            return;
        }
        self.by_place.get_mut().remove(place);
        *self.files.as_mut()[id.0 as usize] = File::new(id, place.clone(), Tree::parse(""), None);
    }

    /// Goes back to what is on disk, once an editor closed a document.
    pub fn close(&mut self, place: &Place) {
        if let Some(id) = self.by_place.get_mut().get(place).copied() {
            self.files.as_mut()[id.0 as usize].version = None;
            self.refresh(place);
        }
    }

    /// The directory that packages are downloaded to.
    pub fn cache(&self) -> Option<&Path> {
        self.caches.first().map(PathBuf::as_path)
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn set_folders(&mut self, folders: Vec<PathBuf>) {
        self.folders = folders;
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
        self.modulepaths.get_mut().clear();
    }

    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        self.projects.values()
    }

    pub fn set_projects(&mut self, projects: impl IntoIterator<Item = Project>) {
        let by_directory = |project: Project| (project.directory.clone(), project);
        self.projects = projects.into_iter().map(by_directory).collect();
        self.modulepaths.get_mut().clear();
    }

    // Directories.

    pub fn exists(&self, place: &Place) -> bool {
        match place {
            Place::Disk(path) => self.by_place.borrow().contains_key(place) || path.exists(),
            Place::Archive { archive, entry } => self
                .archive(archive)
                .is_some_and(|archive| archive.has_file(entry) || archive.has_directory(entry)),
            // There is no telling without asking.
            Place::Https(_) | Place::External { .. } => true,
            Place::Stdlib(_) | Place::Unknown(_) => self.module(place).is_some(),
        }
    }

    pub fn is_directory(&self, place: &Place) -> bool {
        match place {
            Place::Disk(path) => path.is_dir(),
            Place::Archive { archive, entry } => self
                .archive(archive)
                .is_some_and(|archive| archive.has_directory(entry)),
            Place::External { uri, .. } => uri.path.ends_with('/'),
            Place::Stdlib(_) | Place::Https(_) | Place::Unknown(_) => false,
        }
    }

    /// What is directly in a directory, by name.
    pub fn children(&self, directory: &Place) -> Vec<Place> {
        let Some(path) = self.path_on_modulepath(directory) else {
            return self.own_children(directory);
        };
        // The roots are laid over each other. The first to have a name has it for all.
        let mut children = std::collections::BTreeMap::new();
        for root in self.modulepath_of(directory).iter() {
            for child in root
                .join(&path)
                .iter()
                .flat_map(|place| self.own_children(place))
            {
                children.entry(child.name().to_owned()).or_insert(child);
            }
        }
        children.into_values().collect()
    }

    fn own_children(&self, directory: &Place) -> Vec<Place> {
        match directory {
            Place::Disk(path) => {
                let entries = fs::read_dir(path).into_iter().flatten().flatten();
                let mut children: Vec<_> = entries.map(|entry| entry.path()).collect();
                children.sort();
                children.into_iter().map(Place::Disk).collect()
            }
            Place::Archive { archive, entry } => {
                let entries = self
                    .archive(archive)
                    .map(|it| it.children(entry))
                    .unwrap_or_default();
                let place = |entry| Place::Archive {
                    archive: archive.clone(),
                    entry,
                };
                entries.into_iter().map(place).collect()
            }
            Place::External { .. } => {
                let children = self.listings.get(directory);
                if children.is_none() {
                    self.want(Want::Listing(directory.clone()));
                }
                children.cloned().unwrap_or_default()
            }
            Place::Stdlib(_) | Place::Https(_) | Place::Unknown(_) => Vec::new(),
        }
    }

    /// Follows a path from a directory to something that exists.
    pub fn resolve(&self, directory: &Place, path: &str) -> Option<Place> {
        if let Some(own) = self.path_on_modulepath(directory) {
            let path = if path.starts_with('/') {
                path.to_owned()
            } else {
                format!("{own}/{path}")
            };
            return self.resolve_on_modulepath(&path, self.project_of(directory));
        }
        directory.join(path).filter(|place| self.exists(place))
    }

    /// The package that a module is from.
    pub fn package_of(&self, place: &Place) -> Option<&PackageMetadata> {
        let Place::Archive { archive, .. } = place else {
            return None;
        };
        self.archive(archive)?.package.as_ref()
    }

    fn archive(&self, path: &Path) -> Option<&Archive> {
        let archive = match self.archives.get(path) {
            Some(archive) => archive,
            None => self
                .archives
                .insert(path.to_owned(), Box::new(Archive::open(path))),
        };
        archive.as_ref()
    }
}
