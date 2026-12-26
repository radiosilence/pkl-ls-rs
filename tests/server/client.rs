//! An editor small enough for a test: it starts the server and talks to it over a pipe.

use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::mpsc::{Receiver, channel},
    time::Duration,
};

use lsp_types::Url;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Long enough for a busy machine. A server that is working answers in milliseconds.
const PATIENCE: Duration = Duration::from_secs(30);

pub struct Client {
    server: Child,
    input: Option<ChildStdin>,
    messages: Receiver<Value>,
    /// What was received while waiting for something else.
    notices: VecDeque<Value>,
    pub capabilities: Value,
    /// What `workspace/configuration` is answered with from now on.
    pub settings: Value,
    requests: i64,
    version: i64,
    pub folder: TempDir,
}

/// How to start a server.
pub struct Setup {
    pub capabilities: Value,
    pub options: Value,
    /// What `workspace/configuration` is answered with, by the name of each setting. It is not
    /// answered at all if this is null.
    pub settings: Value,
    pub folder: TempDir,
    /// What `PATH` is, so that no test finds a `pkl` that it was not given.
    pub path: PathBuf,
}

impl Default for Setup {
    fn default() -> Self {
        let folder = tempfile::tempdir().unwrap();
        Self {
            capabilities: json!({
                "general": { "positionEncodings": ["utf-16"] },
                "workspace": { "configuration": true, "workspaceFolders": true },
                "textDocument": { "definition": { "linkSupport": true } },
            }),
            options: Value::Null,
            settings: json!({}),
            path: folder.path().join("cache/bin"),
            folder,
        }
    }
}

impl Setup {
    /// Writes a file into the folder that is open in the editor.
    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        write(&self.workspace(), name, text)
    }

    pub fn workspace(&self) -> PathBuf {
        self.folder.path().join("workspace")
    }

    pub fn start(self) -> Client {
        let workspace = self.workspace();
        fs::create_dir_all(&workspace).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_pkl-ls-rs"))
            .env("XDG_CACHE_HOME", self.folder.path().join("cache"))
            .env("HOME", self.folder.path())
            .env("PATH", &self.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = server.stdin.take();
        let output = server.stdout.take().unwrap();
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Some(message) = read(&mut output) {
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        let mut client = Client {
            server,
            input,
            messages,
            notices: VecDeque::new(),
            capabilities: Value::Null,
            settings: self.settings,
            requests: 0,
            version: 0,
            folder: self.folder,
        };
        let folder = json!({ "uri": uri(&workspace), "name": "workspace" });
        let initialized = client.request(
            "initialize",
            json!({
                "processId": null,
                "rootUri": null,
                "capabilities": self.capabilities,
                "initializationOptions": self.options,
                "workspaceFolders": [folder],
            }),
        );
        client.capabilities = initialized["capabilities"].clone();
        client.notify("initialized", json!({}));
        client
    }
}

impl Client {
    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join("workspace").join(name)
    }

    pub fn uri(&self, name: &str) -> String {
        uri(&self.path(name))
    }

    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        write(&self.folder.path().join("workspace"), name, text)
    }

    /// Writes a file and opens it.
    pub fn open(&mut self, name: &str, text: &str) -> String {
        self.write(name, text);
        let uri = self.uri(name);
        self.open_uri(&uri, text);
        uri
    }

    pub fn open_uri(&mut self, uri: &str, text: &str) {
        self.version += 1;
        let version = self.version;
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": "pkl", "version": version, "text": text } }),
        );
    }

    /// Changes an open document, with changes as the protocol has them.
    pub fn change(&mut self, uri: &str, changes: Value) {
        self.version += 1;
        let version = self.version;
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": changes }),
        );
    }

    /// Asks for something at a position of a document, both counted from 0.
    pub fn at(&mut self, method: &str, uri: &str, line: u32, character: u32) -> Value {
        self.request(method, at(uri, line, character))
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        self.try_request(method, params)
            .unwrap_or_else(|error| panic!("{method} failed: {error}"))
    }

    pub fn try_request(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.send_request(method, params);
        self.answer(id)
    }

    /// Sends a request without waiting for the answer.
    pub fn send_request(&mut self, method: &str, params: Value) -> i64 {
        self.requests += 1;
        let id = self.requests;
        self.send(json!({ "id": id, "method": method, "params": params }));
        id
    }

    /// The answer to a request, or the error that the server gave instead.
    pub fn answer(&mut self, id: i64) -> Result<Value, Value> {
        let message = self.wait(&format!("the answer to {id}"), |message| {
            message.get("method").is_none() && message["id"] == id
        });
        match message.get("error") {
            Some(error) => Err(error.clone()),
            None => Ok(message["result"].clone()),
        }
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "method": method, "params": params }));
    }

    /// Answers a question of the server's.
    pub fn reply(&mut self, question: &Value, result: Value) {
        self.send(json!({ "id": question["id"], "result": result }));
    }

    /// The messages of the next problems that are known in a document as it is now.
    pub fn problems(&mut self, uri: &str) -> Vec<String> {
        let version = self.version;
        let message = self.wait("problems", |message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
                && message["params"]["version"]
                    .as_i64()
                    .is_none_or(|it| it <= version)
        });
        let problems = message["params"]["diagnostics"].as_array().unwrap();
        let messages = problems.iter().map(|it| it["message"].as_str().unwrap());
        messages.map(str::to_owned).collect()
    }

    /// Waits until the problems in a document are these.
    pub fn expect_problems(&mut self, uri: &str, expected: &[&str]) {
        while self.problems(uri) != expected {}
    }

    /// The next message by some method.
    pub fn expect(&mut self, method: &str) -> Value {
        self.wait(method, |message| message["method"] == method)
    }

    /// Whether a message by some method came before the answer to what is asked now.
    pub fn has_received(&mut self, method: &str) -> bool {
        let _ = self.try_request("test/nothing", Value::Null);
        self.notices
            .iter()
            .any(|message| message["method"] == method)
    }

    fn wait(&mut self, what: &str, is_wanted: impl Fn(&Value) -> bool) -> Value {
        if let Some(at) = self.notices.iter().position(&is_wanted) {
            return self.notices.remove(at).unwrap();
        }
        loop {
            let message = self
                .messages
                .recv_timeout(PATIENCE)
                .unwrap_or_else(|error| panic!("waiting for {what}: {error}"));
            if message["method"] == "workspace/configuration" {
                if self.settings.is_null() {
                    continue;
                }
                let items = message["params"]["items"].as_array().unwrap().iter();
                let values = items.map(|item| {
                    let section = item["section"].as_str().unwrap();
                    self.settings[section].clone()
                });
                let values = values.collect::<Vec<_>>().into();
                self.reply(&message, values);
                continue;
            }
            if is_wanted(&message) {
                return message;
            }
            self.notices.push_back(message);
        }
    }

    fn send(&mut self, mut message: Value) {
        message["jsonrpc"] = "2.0".into();
        let message = message.to_string();
        let input = self.input.as_mut().unwrap();
        write!(input, "Content-Length: {}\r\n\r\n{message}", message.len()).unwrap();
        input.flush().unwrap();
    }

    /// Goes away without a word, and gives how the server took it.
    pub fn vanish(&mut self) -> ExitStatus {
        self.input = None;
        self.server.wait().unwrap()
    }

    /// Closes the editor and opens it again in the same folder.
    pub fn restart(mut self) -> Self {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        self.wait_for_exit();
        let folder = std::mem::replace(&mut self.folder, tempfile::tempdir().unwrap());
        let setup = Setup {
            settings: self.settings.take(),
            path: folder.path().join("cache/bin"),
            folder,
            ..Setup::default()
        };
        setup.start()
    }

    pub fn wait_for_exit(&mut self) -> ExitStatus {
        self.server.wait().unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

pub fn at(uri: &str, line: u32, character: u32) -> Value {
    json!({
        "textDocument": { "uri": uri },
        "position": { "line": line, "character": character },
    })
}

pub fn uri(path: &Path) -> String {
    Url::from_file_path(path).unwrap().into()
}

pub fn write(folder: &Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn read(output: &mut impl BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if output.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    output.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}
