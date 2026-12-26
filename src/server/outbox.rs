//! Everything that is sent to the editor.

use anyhow::Result;
use crossbeam_channel::Sender;
use lsp_server::{ErrorCode, Message, RequestId, Response};
use lsp_types::{
    MessageActionItem, MessageType, ShowMessageParams, ShowMessageRequestParams,
    notification::{Notification, ShowMessage},
    request::{Request, ShowMessageRequest},
};
use rustc_hash::FxHashMap;
use serde::Serialize;

/// What the server is waiting to hear from the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    Settings,
    /// Whether to sync projects.
    Sync,
    /// One whose answer says nothing.
    Other,
}

pub struct Outbox {
    sender: Sender<Message>,
    questions: FxHashMap<RequestId, Question>,
    /// How many requests were made.
    count: i32,
}

impl Outbox {
    pub fn new(sender: Sender<Message>) -> Self {
        Self {
            sender,
            questions: FxHashMap::default(),
            count: 0,
        }
    }

    /// Sends a message. An editor that is gone is noticed where messages are received.
    fn send(&self, message: impl Into<Message>) {
        if self.sender.send(message.into()).is_err() {
            tracing::debug!("the editor is gone");
        }
    }

    pub fn answer(&self, id: RequestId, answer: Result<serde_json::Value, (ErrorCode, String)>) {
        self.send(match answer {
            Ok(result) => Response::new_ok(id, result),
            Err((code, message)) => Response::new_err(id, code as i32, message),
        });
    }

    pub fn notify<N: Notification>(&self, params: impl Serialize) {
        self.send(lsp_server::Notification::new(N::METHOD.into(), params));
    }

    pub fn ask<R: Request>(&mut self, params: R::Params, question: Question) {
        self.count += 1;
        let id = RequestId::from(self.count);
        self.questions.insert(id.clone(), question);
        self.send(lsp_server::Request::new(id, R::METHOD.into(), params));
    }

    /// The question that an answer is to.
    pub fn answered(&mut self, id: &RequestId) -> Option<Question> {
        self.questions.remove(id)
    }

    pub fn show(&self, typ: MessageType, message: impl Into<String>) {
        let message = message.into();
        self.notify::<ShowMessage>(ShowMessageParams { typ, message });
    }

    /// Shows a message with a button.
    pub fn offer(&mut self, message: &str, button: &str, question: Question) {
        let params = ShowMessageRequestParams {
            typ: MessageType::INFO,
            message: message.into(),
            actions: Some(vec![MessageActionItem {
                title: button.into(),
                properties: std::collections::HashMap::new(),
            }]),
        };
        self.ask::<ShowMessageRequest>(params, question);
    }
}
