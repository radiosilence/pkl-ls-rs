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
}
