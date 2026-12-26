//! Running external readers: programs that Pkl gets the modules of further schemes from.
//!
//! What a reader serves is up to it, and can take a while. None of this is for a thread that
//! something waits for.

mod message;
mod process;

use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, Sender, bounded};
use indexmap::IndexMap;
use rustc_hash::FxHashMap;
use thiserror::Error;

use crate::{
    sync::on_path,
    workspace::{Element, ReaderCommand, ReaderKind, Spec, repositories_of},
};
use message::{Answer, Question};
use process::Process;

/// How long a reader can take to answer.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long everything else that is wanted of a reader waits until it has read a module.
const SOON: Duration = Duration::from_secs(2);

/// How long it is if there are many already that take longer.
const SOONER: Duration = Duration::from_millis(500);

/// How many modules that take longer one reader reads at the same time.
const LATE_AT_ONCE: usize = 4;

/// How long a module can take that nothing else waits for. A reader may have to download a whole
/// repository for it.
const LATEST: Duration = Duration::from_secs(600);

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
    #[error("The executable isn't an external reader: it didn't answer within {0} seconds")]
    Late(u64),
    #[error("This reader does not support the scheme \"{0}\"")]
    Unsupported(String),
    /// What the reader itself says went wrong.
    #[error("{0}")]
    Refused(String),
}

/// The readers of modules that are part of installed programs with a scheme of their own, unless
/// the program is in one of some folders or a repository around it, which must not be able to
/// bring it.
pub fn installed(folders: &[PathBuf]) -> IndexMap<String, ReaderCommand> {
    // It may stand in for a version manager, which has the configuration of the directory that it
    // is started in say what to run.
    let home = env::home_dir().unwrap_or_else(env::temp_dir);
    let real_home = home.canonicalize().unwrap_or_else(|_| home.clone());
    let folders = folders
        .iter()
        .filter_map(|folder| folder.canonicalize().ok());
    let folders: Vec<_> = folders
        .flat_map(|folder| {
            let repositories = repositories_of(&folder).map(Path::to_owned);
            repositories.chain([folder.clone()]).collect::<Vec<_>>()
        })
        // What is around the user's own programs did not come with a repository.
        .filter(|folder| !real_home.starts_with(folder))
        .collect();
    // hk, which runs git hooks, passes this to Pkl itself when it evaluates its configuration.
    let hk = on_path("hk", &folders).map(|path| ReaderCommand {
        executable: path.to_string_lossy().into_owned(),
        arguments: Some(vec!["read".into()]),
        working_dir: Some(home.to_string_lossy().into_owned()),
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

struct Running {
    /// The process, or until when it is left alone and why.
    process: Option<Result<Process, (Instant, ReaderError)>>,
    specs: FxHashMap<(ReaderKind, String), Option<Spec>>,
    /// Holds something for every module that takes long and is being read.
    late: (Sender<()>, Receiver<()>),
}

impl Default for Running {
    fn default() -> Self {
        Self {
            process: None,
            specs: FxHashMap::default(),
            late: bounded(LATE_AT_ONCE),
        }
    }
}

impl Running {
    fn ask(
        &mut self,
        command: &ReaderCommand,
        question: &Question<'_>,
        patience: Duration,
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
            Ok(process) => process.ask(question, patience),
            Err((_, error)) => return Err(error.clone()),
        };
        match answer {
            Ok(answer) => accepted(answer),
            // It is reading, and is not at fault.
            Err(error @ ReaderError::Late(_)) if matches!(question, Question::Read(_)) => {
                Err(error)
            }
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
                let spec = self
                    .ask(command, &Question::Spec(kind, scheme), PATIENCE)?
                    .spec;
                self.specs.insert(key, spec);
                spec
            }
        };
        spec.ok_or_else(|| ReaderError::Unsupported(scheme.into()))
    }
}

/// An answer, unless the reader says in it that something went wrong.
fn accepted(answer: Answer) -> Result<Answer, ReaderError> {
    match answer.error {
        Some(error) => Err(ReaderError::Refused(error)),
        None => Ok(answer),
    }
}

/// What came of reading a module.
pub enum Reading {
    Done(Result<String, ReaderError>),
    Late(Late),
}

/// A module that a process still reads, or that has to wait until fewer do. No other module waits
/// for it.
pub struct Late {
    command: ReaderCommand,
    uri: String,
    process: Process,
    turn: Option<Turn>,
    turns: (Sender<()>, Receiver<()>),
}

/// One of the modules that are read at the same time, until it is dropped.
struct Turn(Receiver<()>);

impl Drop for Turn {
    fn drop(&mut self) {
        let _ = self.0.try_recv();
    }
}

impl Late {
    /// Waits for the text of the module.
    ///
    /// # Errors
    ///
    /// If the reader does not have it.
    pub fn finish(self) -> Result<String, ReaderError> {
        let Self {
            command,
            uri,
            mut process,
            turn,
            turns: (sender, receiver),
        } = self;
        let (_turn, answer) = if turn.is_some() {
            (turn, process.wait(LATEST))
        } else {
            drop(process);
            if sender.send_timeout((), LATEST).is_err() {
                return Err(ReaderError::Late(LATEST.as_secs()));
            }
            let turn = Turn(receiver);
            let mut process = Process::start(&command)?;
            (Some(turn), process.ask(&Question::Read(&uri), LATEST))
        };
        let answer = answer.and_then(accepted)?;
        Ok(answer.contents.unwrap_or_default())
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

    /// The text of a module, or the process that reads it if that takes long.
    pub fn read(&self, command: &ReaderCommand, scheme: &str, uri: &str) -> Reading {
        self.with(command, |running| {
            let patience = if running.late.0.is_full() {
                SOONER
            } else {
                SOON
            };
            let answer = running
                .spec(command, ReaderKind::Module, scheme)
                .and_then(|_| running.ask(command, &Question::Read(uri), patience));
            // What is asked next gets a process of its own.
            if let Err(ReaderError::Late(_)) = answer
                && let Some(Ok(process)) = running.process.take_if(|it| it.is_ok())
            {
                let turns = running.late.clone();
                let turn = turns.0.try_send(()).ok();
                return Reading::Late(Late {
                    command: command.clone(),
                    uri: uri.to_owned(),
                    process,
                    turn: turn.map(|()| Turn(turns.1.clone())),
                    turns,
                });
            }
            Reading::Done(answer.map(|answer| answer.contents.unwrap_or_default()))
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
            let answer = running.ask(command, &Question::List(uri), PATIENCE)?;
            Ok(answer.path_elements.unwrap_or_default())
        })
    }
}
