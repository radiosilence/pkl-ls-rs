//! Running external readers: programs that Pkl gets the modules of further schemes from.
//!
//! What a reader serves is up to it, and can take a while. None of this is for a thread that
//! something waits for.

mod message;
mod process;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use indexmap::IndexMap;
use rustc_hash::FxHashMap;
use thiserror::Error;

use crate::{
    sync::on_path,
    workspace::{Element, ReaderCommand, ReaderKind, Spec, repository_of},
};
use message::{Answer, Question};
use process::Process;

/// How long a reader that failed is left alone at least, so that not everything that waits for it
/// does so in vain. One that took long to fail is left alone for ten times as long, up to a limit.
const REST: Duration = Duration::from_secs(2);
const LONGEST_REST: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ReaderError {
    #[error("The executable is empty")]
    NoExecutable,
    #[error("The executable can't be started: {0}")]
    CannotStart(String),
    #[error("The executable isn't an external reader: {0}")]
    NoReader(String),
    #[error("This reader does not support the scheme \"{0}\"")]
    Unsupported(String),
    /// What the reader itself says went wrong.
    #[error("{0}")]
    Refused(String),
}

/// The readers of modules that are part of installed programs with a scheme of their own, unless
/// the program is in one of some folders or the repository around it, which must not be able to
/// bring it.
pub fn installed(folders: &[PathBuf]) -> IndexMap<String, ReaderCommand> {
    let folders = folders.iter().map(|folder| {
        let folder = folder.as_path();
        repository_of(folder).unwrap_or(folder).to_owned()
    });
    let folders: Vec<_> = folders.collect();
    // hk, which runs git hooks, passes this to Pkl itself when it evaluates its configuration.
    let hk = on_path("hk", &folders).map(|path| ReaderCommand {
        executable: path.to_string_lossy().into_owned(),
        arguments: Some(vec!["read".into()]),
        working_dir: None,
    });
    hk.map(|command| ("hk".into(), command))
        .into_iter()
        .collect()
}

/// The readers that were needed so far, with one process for all that are started the same way.
/// They are stopped once this is dropped.
#[derive(Default)]
pub struct Readers {
    running: Mutex<HashMap<ReaderCommand, Arc<Mutex<Running>>>>,
}

#[derive(Default)]
struct Running {
    /// The process, or until when it is left alone and why.
    process: Option<Result<Process, (Instant, ReaderError)>>,
    specs: FxHashMap<(ReaderKind, String), Option<Spec>>,
}

impl Running {
    fn ask(
        &mut self,
        command: &ReaderCommand,
        question: &Question<'_>,
    ) -> Result<Answer, ReaderError> {
        let has_rested = matches!(&self.process, Some(Err((until, _))) if Instant::now() >= *until);
        if has_rested {
            self.process = None;
        }
        let begun = Instant::now();
        let failed = |error| {
            (
                Instant::now() + (begun.elapsed() * 10).clamp(REST, LONGEST_REST),
                error,
            )
        };
        let process = self
            .process
            .get_or_insert_with(|| Process::start(command).map_err(failed));
        let answer = match process {
            Ok(process) => process.ask(question),
            Err((_, error)) => return Err(error.clone()),
        };
        match answer {
            Ok(Answer {
                error: Some(error), ..
            }) => Err(ReaderError::Refused(error)),
            Ok(answer) => Ok(answer),
            Err(error) => {
                // Stopping the process can take a while too.
                self.process = None;
                self.process = Some(Err(failed(error.clone())));
                Err(error)
            }
        }
    }

    /// Asks what a reader can do, which it has to be before it is asked for anything else.
    fn spec(
        &mut self,
        command: &ReaderCommand,
        kind: ReaderKind,
        scheme: &str,
    ) -> Result<Spec, ReaderError> {
        let key = (kind, scheme.to_owned());
        let spec = match self.specs.get(&key) {
            Some(spec) => *spec,
            None => {
                let spec = self.ask(command, &Question::Spec(kind, scheme))?.spec;
                self.specs.insert(key, spec);
                spec
            }
        };
        spec.ok_or_else(|| ReaderError::Unsupported(scheme.into()))
    }
}

impl Readers {
    fn with<T>(&self, command: &ReaderCommand, ask: impl FnOnce(&mut Running) -> T) -> T {
        let running = {
            let mut all = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            all.entry(command.clone()).or_default().clone()
        };
        let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
        ask(&mut running)
    }

    /// What a reader can do for a scheme.
    ///
    /// # Errors
    ///
    /// If it can do nothing for it, or is no reader.
    pub fn spec(
        &self,
        command: &ReaderCommand,
        kind: ReaderKind,
        scheme: &str,
    ) -> Result<Spec, ReaderError> {
        self.with(command, |running| running.spec(command, kind, scheme))
    }

    /// The text of a module.
    ///
    /// # Errors
    ///
    /// If the reader does not have it.
    pub fn read(
        &self,
        command: &ReaderCommand,
        scheme: &str,
        uri: &str,
    ) -> Result<String, ReaderError> {
        self.with(command, |running| {
            running.spec(command, ReaderKind::Module, scheme)?;
            let answer = running.ask(command, &Question::Read(uri))?;
            Ok(answer.contents.unwrap_or_default())
        })
    }

    /// What there is at a URI, which is that of a directory or stands for the whole scheme.
    ///
    /// # Errors
    ///
    /// If the reader does not have it.
    pub fn list(
        &self,
        command: &ReaderCommand,
        scheme: &str,
        uri: &str,
    ) -> Result<Vec<Element>, ReaderError> {
        self.with(command, |running| {
            running.spec(command, ReaderKind::Module, scheme)?;
            let answer = running.ask(command, &Question::List(uri))?;
            Ok(answer.path_elements.unwrap_or_default())
        })
    }
}
