//! `pkls fmt`: formatting modules as the server does, and as `pkl format` does.

use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use clap::Args;

use super::{absolute, modules, position, print, shown};
use crate::{
    format::{GrammarVersion, SyntaxError, format},
    syntax::LineIndex,
};

#[derive(Args)]
pub struct Fmt {
    /// Write nothing, list the modules that are not formatted, and exit with 1 if there are any.
    #[arg(long)]
    check: bool,
    /// The version of Pkl's grammar to write: 2 has trailing commas, which Pkl reads from 0.30 on.
    #[arg(long, value_name = "VERSION", default_value = "2", value_parser = ["1", "2"])]
    grammar_version: String,
    /// Modules, and directories to look for modules in. `-` formats standard input to standard
    /// output.
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
}

impl Fmt {
    /// Whether everything is formatted by now, which it cannot be if it is not valid.
    ///
    /// # Errors
    ///
    /// If a file cannot be read or written.
    pub fn run(self) -> Result<bool> {
        let version = match self.grammar_version.as_str() {
            "1" => GrammarVersion::V1,
            _ => GrammarVersion::V2,
        };
        if self.paths == [Path::new("-")] {
            return self.format_input(version);
        }
        let mut is_formatted = true;
        for path in modules(&absolute(&self.paths)?)? {
            let text = fs::read_to_string(&path).with_context(|| shown(&path))?;
            match format(&text, version) {
                Ok(formatted) if formatted == text => {}
                Ok(_) if self.check => {
                    print(&format!("{}\n", shown(&path)))?;
                    is_formatted = false;
                }
                Ok(formatted) => {
                    fs::write(&path, formatted).with_context(|| shown(&path))?;
                    print(&format!("{}\n", shown(&path)))?;
                }
                Err(error) => {
                    refuse(&path, &text, &error);
                    is_formatted = false;
                }
            }
        }
        Ok(is_formatted)
    }

    fn format_input(&self, version: GrammarVersion) -> Result<bool> {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        match format(&text, version) {
            Ok(formatted) if self.check => Ok(formatted == text),
            Ok(formatted) => print(&formatted).map(|()| true),
            Err(error) => {
                refuse(Path::new("<stdin>"), &text, &error);
                Ok(false)
            }
        }
    }
}

fn refuse(path: &Path, text: &str, error: &SyntaxError) {
    let position = position(path, &LineIndex::new(text), error.start);
    eprintln!("{position}: error: {error}");
}
