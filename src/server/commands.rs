//! Requests that are Pkl's own, by the names that pkl-lsp gave them.

use lsp_server::RequestId;
use lsp_types::ExecuteCommandParams;
use serde_json::Value;

use super::{
    Server,
    client::SYNC_PROJECTS,
    requests::{Answer, invalid},
};
use crate::{features::DOWNLOAD_PACKAGE, workspace::PackageUri};

impl Server {
    /// Runs a command, whose request is answered once that is done.
    pub(super) fn execute(&mut self, params: ExecuteCommandParams, id: &RequestId) -> Answer {
        match params.command.as_str() {
            SYNC_PROJECTS => self.sync_projects(Some(id.clone())),
            DOWNLOAD_PACKAGE => return self.download_package(&params.arguments.into(), id),
            other => return Err(invalid(format!("There is no command `{other}`."))),
        }
        Ok(None)
    }

    /// Downloads the package that `params` names, whether or not in a list.
    pub(super) fn download_package(&mut self, params: &Value, id: &RequestId) -> Answer {
        let uri = params.as_str().or_else(|| params.get(0)?.as_str());
        let package = uri
            .and_then(PackageUri::parse)
            .ok_or_else(|| invalid("That is not the URI of a package.".into()))?;
        self.download(package, id.clone());
        Ok(None)
    }
}
