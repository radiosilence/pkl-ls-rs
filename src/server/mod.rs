//! The language server: one loop that owns every module, and answers the editor in turn.
//!
//! Whatever takes long is a job for another thread, which tells the loop when it is done. A
//! request that needs what is not here yet, such as a module from the web, is answered then.

mod client;
mod commands;
mod configuration;
mod documents;
mod files;
mod jobs;
mod outbox;
mod problems;
mod projects;
mod readers;
mod requests;

use std::{
    collections::{HashMap, VecDeque},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use crossbeam_channel::{Receiver, select};
use indexmap::{IndexMap, IndexSet};
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::{InitializeParams, Url, notification::Notification as _, request::Request as _};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::json;

use crate::{
    features::Client,
    workspace::{Found, PackageUri, Place, Want, Workspace},
};
use client::Abilities;
use jobs::{Event, Jobs};
use outbox::{Outbox, Question};
use problems::Published;

/// The stack of the loop. What a module's nesting allows for is far less, but frames are large
/// without optimisations.
const STACK: usize = 128 << 20;

/// How long an editor can take to say what the settings are. If it does so later, they are taken
/// then.
const SETTINGS_PATIENCE: Duration = Duration::from_secs(2);

struct Server {
    workspace: Workspace,
    client: Client,
    abilities: Abilities,
    outbox: Outbox,
    jobs: Jobs,
    messages: Receiver<Message>,
    /// What was received but not looked at yet.
    queue: VecDeque<Message>,
    /// The documents that are open, by the URI that the editor has for them.
    open: IndexMap<Place, Url>,
    /// The open documents whose problems may not be what they were.
    stale: IndexSet<Place>,
    published: FxHashMap<Place, Published>,
    /// Requests that need something that is on its way: a module, or the settings.
    waiting: Vec<Waiting>,
    /// How many modules, or things to know of external readers, are on their way.
    fetching: usize,
    /// What is in the workspace's folders, once something needed to know.
    found: Option<Found>,
    /// When files were last looked at for changes, if nothing tells of those.
    refreshed: Option<Instant>,
    /// The settings that `initialize` came with, which count where there are no others.
    defaults: serde_json::Value,
    has_settings: bool,
    started: Instant,
    sync: projects::Sync,
    /// Who asked for each package that is being downloaded.
    downloads: HashMap<PackageUri, Vec<RequestId>>,
    is_shut_down: bool,
}

struct Waiting {
    request: Request,
    /// The version of the document that it is about.
    version: Option<i32>,
}

/// What the loop does next.
enum Next {
    Message(Message),
    Event(Event),
    /// There is nothing to answer, so there is time to look for problems.
    Idle,
    /// The editor did not say what the settings are.
    NoSettings,
    Closed,
}

/// Serves an editor until it says to stop.
///
/// # Errors
///
/// If the editor does not follow the protocol, or goes away without a word.
pub fn run(connection: Connection) -> Result<()> {
    let thread = std::thread::Builder::new()
        .name("server".into())
        .stack_size(STACK)
        .spawn(move || {
            let (id, params) = connection.initialize_start()?;
            let params: InitializeParams = serde_json::from_value(params)?;
            let (client, abilities) = client::read(&params);
            connection.initialize_finish(
                id,
                json!({
                    "capabilities": client::capabilities(&client, &abilities),
                    "serverInfo": {
                        "name": env!("CARGO_PKG_NAME"),
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                }),
            )?;
            let mut server = Server::new(connection, client, abilities);
            server.start(params);
            server.serve()
        })?;
    match thread.join() {
        Ok(result) => result,
        Err(_) => bail!("the server stopped"),
    }
}

impl Server {
    fn new(connection: Connection, client: Client, abilities: Abilities) -> Self {
        Self {
            workspace: Workspace::default(),
            client,
            abilities,
            outbox: Outbox::new(connection.sender),
            jobs: Jobs::new(),
            messages: connection.receiver,
            queue: VecDeque::new(),
            open: IndexMap::new(),
            stale: IndexSet::new(),
            published: FxHashMap::default(),
            waiting: Vec::new(),
            fetching: 0,
            found: None,
            refreshed: None,
            defaults: serde_json::Value::Null,
            has_settings: false,
            started: Instant::now(),
            sync: projects::Sync::default(),
            downloads: HashMap::new(),
            is_shut_down: false,
        }
    }

    #[expect(deprecated, reason = "an editor may not send folders")]
    fn start(&mut self, params: InitializeParams) {
        let folders: Vec<_> = match params.workspace_folders {
            Some(folders) => folders.into_iter().map(|folder| folder.uri).collect(),
            None => params.root_uri.into_iter().collect(),
        };
        self.set_folders(folders.iter().filter_map(directory).collect());
        self.watch();
        self.ask_for_settings();
        self.defaults = params.initialization_options.unwrap_or_default();
        if !self.abilities.has_configuration {
            self.take_settings(&serde_json::Value::Null);
        }
    }

    fn serve(&mut self) -> Result<()> {
        loop {
            match self.next() {
                Next::Message(Message::Request(request)) => self.request(request),
                Next::Message(Message::Response(response)) => {
                    self.guard(|server| server.receive(response));
                }
                Next::Message(Message::Notification(notification)) => {
                    if notification.method == lsp_types::notification::Exit::METHOD {
                        if self.is_shut_down {
                            return Ok(());
                        }
                        bail!("the editor left without shutting the server down");
                    }
                    self.guard(|server| server.notice(notification));
                }
                Next::Event(event) => {
                    self.guard(|server| server.react(event));
                }
                Next::Idle => {
                    self.guard(Self::check_next);
                }
                Next::NoSettings => {
                    tracing::warn!("the editor keeps the settings to itself");
                    self.guard(|server| server.take_settings(&serde_json::Value::Null));
                }
                Next::Closed => bail!("the editor closed the connection"),
            }
            self.fetch_wanted();
        }
    }

    fn next(&mut self) -> Next {
        if let Some(message) = self.queue.pop_front() {
            return Next::Message(message);
        }
        let message = |message| match message {
            Ok(message) => Next::Message(message),
            Err(_) => Next::Closed,
        };
        // The sender is this server's own, so there is always one.
        let event = |event: Result<_, _>| event.map_or(Next::Idle, Next::Event);
        if !self.has_settings {
            // Without them there may be readers or directories that nothing is known of, so what
            // is wrong with a document cannot be told yet.
            let left = SETTINGS_PATIENCE.saturating_sub(self.started.elapsed());
            select! {
                recv(self.messages) -> it => message(it),
                recv(self.jobs.events) -> it => event(it),
                default(left) => Next::NoSettings,
            }
        } else if self.stale.is_empty() {
            select! {
                recv(self.messages) -> it => message(it),
                recv(self.jobs.events) -> it => event(it),
            }
        } else {
            select! {
                recv(self.messages) -> it => message(it),
                recv(self.jobs.events) -> it => event(it),
                default => Next::Idle,
            }
        }
    }

    /// Does something that may go wrong in a way that no one thought of, and goes on if it does.
    fn guard<T>(&mut self, handle: impl FnOnce(&mut Self) -> T) -> Option<T> {
        // Every module is in place between any two changes to them, and nothing else is shared.
        catch_unwind(AssertUnwindSafe(|| handle(self))).ok()
    }

    fn request(&mut self, request: Request) {
        // The editor may have thought better of it by now.
        self.queue.extend(self.messages.try_iter());
        if self.queue.iter().any(|later| cancels(later, &request.id)) {
            let message = "The request was cancelled.".to_owned();
            let error = Err((ErrorCode::RequestCanceled, message));
            return self.outbox.answer(request.id, error);
        }
        if request.method == lsp_types::request::Shutdown::METHOD {
            self.is_shut_down = true;
            return self.outbox.answer(request.id, Ok(json!(null)));
        }
        if self.is_shut_down {
            let message = "The server is shutting down.".to_owned();
            let error = Err((ErrorCode::InvalidRequest, message));
            return self.outbox.answer(request.id, error);
        }
        if !self.has_settings {
            return self.wait(request);
        }
        self.refresh_unwatched();
        self.workspace.take_missing();
        let answer = self
            .guard(|server| server.try_answer(&request))
            .unwrap_or_else(|| {
                let message = format!("The server failed at {}.", request.method);
                Err((ErrorCode::InternalError, message))
            });
        if self.workspace.take_missing() {
            // It is answered again once that is here.
            self.wait(request);
        } else if let Some(answer) = answer.transpose() {
            self.outbox.answer(request.id, answer);
        }
    }

    fn receive(&mut self, response: Response) {
        let Some(question) = self.outbox.answered(&response.id) else {
            return;
        };
        let answer = response.response_result.unwrap_or_else(|error| {
            tracing::warn!(?question, "the editor refused: {}", error.message);
            serde_json::Value::Null
        });
        match question {
            Question::Settings => self.take_settings(&answer),
            Question::Sync if !answer.is_null() => self.sync_projects(None),
            Question::Sync | Question::Other => {}
        }
    }

    fn react(&mut self, event: Event) {
        match event {
            Event::Fetched(delivery, origin) => {
                if let Some(delivery) = delivery.filter(|_| self.jobs.is_current(origin)) {
                    self.check_reader(&delivery);
                    self.workspace.deliver(delivery);
                }
                self.finish_fetch();
            }
            Event::Late(place, late, origin) => {
                if self.jobs.is_current(origin) {
                    self.workspace.postpone(place.clone());
                }
                self.jobs.finish(place, late, origin);
                self.finish_fetch();
            }
            Event::Arrived(delivery, origin) => {
                if self.jobs.is_current(origin) {
                    self.workspace.deliver(delivery);
                    self.change_everything();
                }
            }
            Event::Downloaded(package, result) => self.finish_download(&package, result),
            Event::Synced(synced) => self.finish_sync(synced),
        }
    }

    /// Goes on with what waited for modules once all of them are here.
    fn finish_fetch(&mut self) {
        self.fetching -= 1;
        if self.fetching == 0 {
            self.change_everything();
            self.answer_waiting();
        }
    }

    fn answer_waiting(&mut self) {
        for Waiting { request, version } in std::mem::take(&mut self.waiting) {
            if version == self.version(&request) {
                self.request(request);
            } else {
                // A position in it may be that of something else by now.
                let message = "The document was changed.".to_owned();
                let error = Err((ErrorCode::ContentModified, message));
                self.outbox.answer(request.id, error);
            }
        }
    }

    fn wait(&mut self, request: Request) {
        let version = self.version(&request);
        self.waiting.push(Waiting { request, version });
    }

    /// The version of the document that a request is about, if it is about one that is open.
    fn version(&self, request: &Request) -> Option<i32> {
        let uri = request.params.pointer("/textDocument/uri")?.as_str()?;
        let place = self.client.place(&Url::parse(uri).ok()?);
        self.workspace.known(&place)?.version
    }

    /// Starts to get the modules that something asked for and that are not here.
    fn fetch_wanted(&mut self) {
        let wanted = self.workspace.take_wanted();
        self.fetching += wanted.len();
        for want in wanted {
            let reader = match &want {
                Want::Reader(reader) => Some(reader.clone()),
                Want::Module(place) | Want::Listing(place) => place.reader(),
            };
            let command = reader.and_then(|reader| self.workspace.reader_command(&reader));
            self.jobs.fetch(want, command);
        }
    }

    /// The folders open in the editor.
    fn set_folders(&mut self, folders: Vec<PathBuf>) {
        let known: FxHashSet<_> = self.workspace.folders().iter().cloned().collect();
        let mut projects: Vec<_> = self.workspace.projects().cloned().collect();
        projects.retain(|project| folders.iter().any(|it| project.directory.starts_with(it)));
        for folder in folders.iter().filter(|folder| !known.contains(*folder)) {
            projects.extend(crate::sync::load(folder));
        }
        self.workspace.set_folders(folders);
        self.workspace.set_projects(projects);
        self.find_readers();
        self.forget_readers();
        self.found = None;
        self.change_everything();
    }
}

/// The directory that a URI is of.
fn directory(uri: &Url) -> Option<PathBuf> {
    match Place::from_uri(uri.as_str()) {
        Place::Disk(path) => Some(path),
        _ => None,
    }
}

fn cancels(message: &Message, id: &RequestId) -> bool {
    let Message::Notification(Notification { method, params }) = message else {
        return false;
    };
    method == lsp_types::notification::Cancel::METHOD
        && serde_json::from_value::<RequestId>(params["id"].clone()).is_ok_and(|it| it == *id)
}
