//! What takes too long to wait for, done on threads that tell of it when they are done.

use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::Duration,
};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::{
    sync::{Cli, CliError, Synced, sync},
    workspace::{Found, PackageUri, Place, Uri, discover},
};

/// How long a module from the web can take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The size from which something from the web is taken not to be a module.
const MAX_SIZE: u64 = 16 << 20;

/// What became of a job.
pub enum Event {
    Fetched(Place, Option<String>),
    Downloaded(PackageUri, Result<(), CliError>),
    Synced(Synced),
}

pub struct Jobs {
    sender: Sender<Event>,
    pub events: Receiver<Event>,
}

impl Jobs {
    pub fn new() -> Self {
        let (sender, events) = unbounded();
        Self { sender, events }
    }

    fn start(&self, name: &str, job: impl FnOnce() -> Event + Send + 'static) {
        let sender = self.sender.clone();
        let started = std::thread::Builder::new()
            .name(name.into())
            // Nobody is left to hear of it once the server stops.
            .spawn(move || drop(sender.send(job())));
        if let Err(error) = started {
            tracing::error!(%error, name, "cannot start a thread");
        }
    }

    pub fn fetch(&self, place: Place) {
        self.start("fetch", move || {
            let text = match &place {
                Place::Https(uri) => fetch(uri)
                    .inspect_err(|error| tracing::warn!(%uri, "cannot fetch a module: {error:#}"))
                    .ok(),
                _ => None,
            };
            Event::Fetched(place, text)
        });
    }

    pub fn download(&self, cli: Cli, package: PackageUri, cache: PathBuf) {
        self.start("download", move || {
            let result = cli.download(std::slice::from_ref(&package), &cache);
            Event::Downloaded(package, result)
        });
    }

    pub fn sync(&self, cli: Cli, folders: Vec<PathBuf>, excluded: Arc<[String]>, cache: PathBuf) {
        self.start("sync", move || {
            let Found { projects, .. } = discover(&folders, &excluded);
            Event::Synced(sync(&cli, &folders, &projects, &cache))
        });
    }
}

/// Gets a module, following redirects only to where it is as safe from changes on the way.
fn fetch(uri: &Uri) -> anyhow::Result<String> {
    static CLIENT: LazyLock<reqwest::Result<reqwest::blocking::Client>> = LazyLock::new(|| {
        reqwest::blocking::Client::builder()
            .https_only(true)
            .timeout(TIMEOUT)
            .user_agent("pkl-ls-rs")
            .build()
    });
    let client = CLIENT.as_ref()?;
    let response = client.get(uri.to_string()).send()?.error_for_status()?;
    let mut text = String::new();
    let size = response.take(MAX_SIZE).read_to_string(&mut text)?;
    anyhow::ensure!((size as u64) < MAX_SIZE, "it is too large");
    Ok(text)
}
