//! What a user can set.

use std::path::PathBuf;

use indexmap::IndexMap;

use super::project::ReaderCommand;
use crate::format::GrammarVersion;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// The `pkl` command, if there is one.
    pub cli: Option<PathBuf>,
    pub grammar_version: GrammarVersion,
    /// Directories and archives that `modulepath:` URIs are looked up in.
    pub modulepath: Vec<PathBuf>,
    /// Patterns for the directories not to look for projects in.
    pub excluded_directories: Vec<String>,
    /// External readers by the scheme they serve.
    pub readers: IndexMap<String, ReaderCommand>,
    /// Those for schemes that belong to a program which is installed. What is declared for the
    /// same scheme comes first.
    pub known_readers: IndexMap<String, ReaderCommand>,
}

impl Settings {
    /// The reader for a scheme where no project declares one.
    pub fn reader(&self, scheme: &str) -> Option<&ReaderCommand> {
        let declared = self.readers.get(scheme);
        declared.or_else(|| self.known_readers.get(scheme))
    }
}
