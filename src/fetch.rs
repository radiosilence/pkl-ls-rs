//! Getting what a workspace wants and does not have: modules from the web, and whatever external
//! readers know.

use std::{sync::LazyLock, time::Duration};

use crate::{
    readers::{Late, ReaderError, Readers, Reading},
    workspace::{Delivery, Place, ReaderCommand, Uri, Want, read_text},
};

/// How long a module from the web can take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How many things are got at the same time.
pub const WORKERS: usize = 8;

/// Gets something that no reader has to be asked for.
pub fn from_web(want: Want) -> Delivery {
    match want {
        Want::Module(place) => {
            let text = match &place {
                Place::Https(uri) => download(uri)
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

/// What came of asking an external reader.
pub enum Fetched {
    Here(Delivery),
    /// It needs long for a module.
    Late(Place, Late),
}

/// Gets something from an external reader, which is started if it is not running.
pub fn from_reader(readers: &Readers, command: &ReaderCommand, want: Want) -> Fetched {
    Fetched::Here(match want {
        Want::Module(Place::External { uri, project }) => {
            let reading = readers.read(command, &uri.scheme, &uri.to_string());
            let place = Place::External { uri, project };
            match reading {
                Reading::Done(text) => read(place, text),
                Reading::Late(late) => return Fetched::Late(place, late),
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
        want => from_web(want),
    })
}

/// Waits for a module that a reader needs long for.
pub fn finish(place: Place, late: Late) -> Delivery {
    read(place, late.finish())
}

/// What a reader said of a module.
fn read(place: Place, text: Result<String, ReaderError>) -> Delivery {
    let text = text.inspect_err(|error| tracing::warn!(?place, "a reader failed: {error}"));
    Delivery::Module(place, text.ok())
}

/// Gets a module, following redirects only to where it is as safe from changes on the way.
fn download(uri: &Uri) -> anyhow::Result<String> {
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
