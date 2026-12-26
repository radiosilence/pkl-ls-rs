//! What there is to do from a command line: `pkls check` and `pkls fmt`.

mod check;
mod fmt;

use std::{
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use anyhow::{Result, anyhow, bail};

pub use check::Check;
pub use fmt::Fmt;

use crate::{
    server::STACK,
    syntax::{Encoding, LineIndex},
    workspace::{Found, discover},
};

/// Runs a command with as much stack as the server has, as it looks at the same modules.
///
/// # Errors
///
/// If it cannot do what it is for, which is not the same as finding something wrong.
pub fn run<T: Send + 'static>(command: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let thread = std::thread::Builder::new().stack_size(STACK);
    let result = thread.spawn(command)?.join();
    result.unwrap_or_else(|_| Err(anyhow!("this is a bug in pkls")))
}

/// The modules that some paths stand for: files whatever they are called, and all modules in
/// directories that version control does not ignore.
fn modules(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let (directories, mut files): (Vec<_>, Vec<_>) =
        paths.iter().cloned().partition(|path| path.is_dir());
    if let Some(path) = files.iter().find(|path| !path.is_file()) {
        bail!("{} does not exist", shown(path));
    }
    let Found { modules, .. } = discover(&directories, &[]);
    files.extend(modules);
    files.sort();
    files.dedup();
    Ok(files)
}

/// Absolute paths without dot segments.
fn absolute(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let paths = paths.iter().map(|path| {
        let path = std::path::absolute(path)?;
        // After a link, `..` is the parent of where it leads.
        let has_parents = path.components().any(|it| it == Component::ParentDir);
        let real = has_parents.then(|| path.canonicalize().ok()).flatten();
        Ok(real.unwrap_or(path))
    });
    paths.collect()
}

/// A path as someone in the current directory would write it.
fn shown(path: &Path) -> String {
    let current = std::env::current_dir().unwrap_or_default();
    let path = path.strip_prefix(&current).unwrap_or(path);
    path.display().to_string()
}

/// A place in a file as compilers write it, which terminals and editors make a link of.
fn position(path: &Path, lines: &LineIndex, offset: usize) -> String {
    let position = lines.position(offset, Encoding::Utf32);
    let (line, column) = (position.line + 1, position.character + 1);
    format!("{}:{line}:{column}", shown(path))
}

/// Writes to standard output. Whatever reads it may have seen enough, as `head` does.
fn print(text: &str) -> Result<()> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}

/// "1 file", "2 files".
fn count(number: usize, name: &str) -> String {
    format!("{number} {name}{}", if number == 1 { "" } else { "s" })
}
