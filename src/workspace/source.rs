//! Reading modules from disk. What an import names may be anything, so nothing is read that has
//! no end or that is too large to be a module.

use std::{
    fs::{File as DiskFile, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

use super::{PARSER_STACK, Place, Workspace};
use crate::syntax::Tree;

/// The size from which something is taken not to be a module.
const MAX_SIZE: u64 = 16 << 20;

/// Fewer files than this are not worth a thread.
const MIN_SHARE: usize = 16;

/// What a file is made from.
pub(super) struct Source {
    pub tree: Tree,
    pub written: Option<SystemTime>,
}

impl Source {
    pub fn parse(text: impl Into<Box<str>>) -> Self {
        Self {
            tree: Tree::parse(text),
            written: None,
        }
    }

    pub fn read(path: &Path) -> Option<Self> {
        // To open a pipe is to wait for someone to write to it.
        path.metadata().ok().filter(Metadata::is_file)?;
        // The time is from before the text is, so that a change in between is not missed.
        let written = modified(path);
        Some(Self {
            written,
            ..Self::parse(read_text(DiskFile::open(path).ok()?).ok()?)
        })
    }
}

/// Reads the text of a module.
///
/// # Errors
///
/// If it cannot be read, is no text, or is larger than any module.
pub fn read_text(from: impl Read) -> io::Result<String> {
    let mut text = String::new();
    let size = from.take(MAX_SIZE).read_to_string(&mut text)?;
    if size as u64 == MAX_SIZE {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(text)
}

pub(super) fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|it| it.modified()).ok()
}

impl Workspace {
    /// Reads any number of files, those that are known already aside.
    pub fn load(&mut self, paths: &[PathBuf]) {
        let known = self.by_place.get_mut();
        let new: Vec<_> = paths
            .iter()
            .filter(|path| !known.contains_key(&Place::disk(path)))
            .collect();
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let sources: Vec<_> = std::thread::scope(|scope| {
            let share = new.len().div_ceil(threads).max(MIN_SHARE);
            let shares = new.chunks(share).map(|paths| {
                let read = move || {
                    let sources = paths.iter().map(|path| (Place::disk(path), path));
                    sources
                        .filter_map(|(place, path)| Some((place, Source::read(path)?)))
                        .collect::<Vec<_>>()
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
        for (place, source) in sources {
            self.add(place, source, None);
        }
    }

    /// Forgets what was written to since it was read, and says if there was any. Files that
    /// `is_watched` holds for are left to whoever watches them.
    pub fn refresh_written(&mut self, is_watched: impl Fn(&Path) -> bool) -> bool {
        self.forget_paths();
        let archives = self.archives.as_mut().iter();
        let changed: Vec<_> = archives
            .filter(|(path, opened)| modified(path) != opened.written)
            .map(|(path, _)| path.clone())
            .collect();
        for path in &changed {
            self.archives.as_mut().remove(path);
        }
        let files = self.files();
        let written = files.iter().filter(|file| match &file.place {
            Place::Disk(path) if file.version.is_none() => {
                !is_watched(path) && modified(path) != file.written
            }
            Place::Archive { archive, .. } => changed.iter().any(|it| **it == **archive),
            _ => false,
        });
        let places: Vec<_> = written.map(|file| file.place.clone()).collect();
        for place in &places {
            self.refresh(place);
        }
        !(places.is_empty() && changed.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_ends_is_read() {
        assert_eq!(read_text("x = 1".as_bytes()).unwrap(), "x = 1");
        assert!(read_text(io::repeat(b' ')).is_err());
        #[cfg(unix)]
        assert!(Source::read(Path::new("/dev/zero")).is_none());
    }
}
