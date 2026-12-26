//! What takes too long to wait for, done on threads that tell of it when they are done.

use std::{
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::Duration,
};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::{
    readers::{Late, ReaderError, Readers, Reading},
    sync::{Cli, CliError, Synced, sync},
    workspace::{
        Delivery, Found, PackageUri, Place, Project, ReaderCommand, Uri, Want, discover, read_text,
    },
};

/// How long a module from the web can take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How many modules are got at the same time.
const WORKERS: usize = 8;

/// What became of a job.
pub enum Event {
    /// Something that was wanted, or `None` if the reader that has it was stopped.
    Fetched(Option<Delivery>, Origin),
    /// A reader needs long for a module.
    Late(Place, Late, Origin),
    /// That module, or the news that it cannot be had.
    Arrived(Delivery, Origin),
    Downloaded(PackageUri, Result<(), CliError>),
    Synced(Synced),
}

/// Where something came from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Web,
    /// The external readers that ran after they had been stopped this often.
    Readers(u64),
}

type Fetch = Box<dyn FnOnce() -> Event + Send>;

pub struct Jobs {
    sender: Sender<Event>,
    pub events: Receiver<Event>,
    fetches: Sender<Fetch>,
    /// What the workers take their work from.
    queue: Receiver<Fetch>,
    workers: usize,
    readers: Arc<Readers>,
    /// How often the readers were stopped.
    stops: u64,
}

impl Jobs {
    pub fn new() -> Self {
        let (sender, events) = unbounded();
        let (fetches, queue) = unbounded();
        Self {
            sender,
            events,
            fetches,
            queue,
            workers: 0,
            readers: Arc::default(),
            stops: 0,
        }
    }

    /// Runs a job on a thread of its own.
    fn start(&self, name: &str, job: impl FnOnce() -> Event + Send + 'static) {
        let sender = self.sender.clone();
        // Nobody is left to hear of it once the server stops.
        spawn(name, move || drop(sender.send(job())));
    }

    /// Gets something for the workspace. What is wanted of a reader needs the command to start it.
    pub fn fetch(&mut self, want: Want, command: Option<ReaderCommand>) {
        let readers = Arc::downgrade(&self.readers);
        let origin = Origin::Readers(self.stops);
        let fetch = Box::new(move || {
            let Some(command) = command else {
                return Event::Fetched(Some(fetch_from_web(want)), Origin::Web);
            };
            match readers.upgrade() {
                Some(readers) => ask_reader(&readers, &command, want, origin),
                None => Event::Fetched(None, origin),
            }
        });
        if self.fetches.send(fetch).is_ok() && self.workers < WORKERS {
            self.workers += 1;
            let (queue, sender) = (self.queue.clone(), self.sender.clone());
            spawn("fetch", move || {
                for fetch in queue {
                    if sender.send(fetch()).is_err() {
                        return;
                    }
                }
            });
        }
    }

    /// Waits for a module that a reader needs long for.
    pub fn finish(&self, place: Place, late: Late, origin: Origin) {
        self.start("late module", move || {
            Event::Arrived(read(place, late.finish()), origin)
        });
    }

    /// Stops all external readers. Those needed from here on are started anew.
    pub fn stop_readers(&mut self) {
        self.stops += 1;
        let old = std::mem::take(&mut self.readers);
        // It takes a moment for them to stop.
        spawn("stop readers", move || drop(old));
    }

    /// Whether something counts. What a reader said that was stopped since says nothing about the
    /// next one.
    pub fn is_current(&self, origin: Origin) -> bool {
        origin == Origin::Web || origin == Origin::Readers(self.stops)
    }

    pub fn download(&self, cli: Cli, package: PackageUri, cache: PathBuf) {
        self.start("download", move || {
            let result = cli.download(std::slice::from_ref(&package), &cache);
            Event::Downloaded(package, result)
        });
    }

    /// Syncs the projects in some folders, of which those in `before` were synced already.
    pub fn sync(
        &self,
        cli: Cli,
        folders: Vec<PathBuf>,
        excluded: Arc<[String]>,
        before: Vec<Project>,
        cache: PathBuf,
    ) {
        self.start("sync", move || {
            let Found { projects, .. } = discover(&folders, &excluded);
            Event::Synced(sync(&cli, &folders, &projects, before, &cache))
        });
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().name(name.into());
    if let Err(error) = thread.spawn(run) {
        tracing::error!(%error, name, "cannot start a thread");
    }
}

fn fetch_from_web(want: Want) -> Delivery {
    match want {
        Want::Module(place) => {
            let text = match &place {
                Place::Https(uri) => fetch(uri)
                    .inspect_err(|error| tracing::warn!(%uri, "cannot fetch a module: {error:#}"))
                    .ok(),
                _ => None,
            };
            Delivery::Module(place, text)
        }
        // Only a reader has these, and there is none.
        Want::Listing(place) => Delivery::Listing(place, Vec::new()),
        Want::Reader(reader) => Delivery::Reader(reader, Err("It is not declared any more".into())),
    }
}

/// Gets something from a reader, or says which module it needs long for.
fn ask_reader(readers: &Readers, command: &ReaderCommand, want: Want, origin: Origin) -> Event {
    let delivery = match want {
        Want::Module(Place::External { uri, project }) => {
            let reading = readers.read(command, &uri.scheme, &uri.to_string());
            let place = Place::External { uri, project };
            match reading {
                Reading::Done(text) => read(place, text),
                Reading::Late(late) => return Event::Late(place, late, origin),
            }
        }
        Want::Listing(Place::External { uri, project }) => {
            let elements = readers
                .list(command, &uri.scheme, &uri.to_string())
                .inspect_err(|error| tracing::warn!(%uri, "a reader failed: {error}"));
            let directory = Place::External { uri, project };
            Delivery::Listing(directory, elements.unwrap_or_default())
        }
        Want::Reader(reader) => {
            let spec = readers.spec(command, reader.kind, &reader.scheme);
            Delivery::Reader(reader, spec.map_err(|error| error.to_string()))
        }
        want => fetch_from_web(want),
    };
    Event::Fetched(Some(delivery), origin)
}

/// What a reader said of a module.
fn read(place: Place, text: Result<String, ReaderError>) -> Delivery {
    let text = text.inspect_err(|error| tracing::warn!(?place, "a reader failed: {error}"));
    Delivery::Module(place, text.ok())
}

/// Gets a module, following redirects only to where it is as safe from changes on the way.
fn fetch(uri: &Uri) -> anyhow::Result<String> {
    static CLIENT: LazyLock<reqwest::Result<reqwest::blocking::Client>> = LazyLock::new(|| {
        reqwest::blocking::Client::builder()
            .https_only(true)
            .timeout(TIMEOUT)
            .user_agent("pkls")
            .build()
    });
    let client = CLIENT.as_ref()?;
    let response = client.get(uri.to_string()).send()?.error_for_status()?;
    Ok(read_text(response)?)
}
