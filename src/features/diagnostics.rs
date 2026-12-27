//! Problems as an editor shows them, and what it can do about them.

use lsp_types::{
    CodeAction, CodeActionKind, Command, Diagnostic, DiagnosticSeverity, DiagnosticTag,
    NumberOrString, Range,
};

use super::Request;
use crate::{
    diagnostics::{self, Change, Severity, noinspection, suppressible},
    edit::Edit,
    syntax::{Kind, Node},
};

/// The command that downloads the package it is given.
pub const DOWNLOAD_PACKAGE: &str = "pkl.downloadPackage";

impl<'a> Request<'a> {
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        diagnostics::check(self.analysis.workspace, self.file)
            .iter()
            .map(|problem| self.diagnostic(problem))
            .collect()
    }

    fn diagnostic(&self, problem: &diagnostics::Diagnostic<'a>) -> Diagnostic {
        Diagnostic {
            range: self.range(self.file, problem.range.clone()),
            severity: Some(match problem.severity {
                Severity::Error => DiagnosticSeverity::ERROR,
                Severity::Warning => DiagnosticSeverity::WARNING,
                Severity::Hint => DiagnosticSeverity::HINT,
            }),
            code: problem
                .group
                .map(|group| NumberOrString::String(group.name().into())),
            source: Some("pkl".into()),
            message: problem.message.clone(),
            tags: problem
                .is_unnecessary
                .then(|| vec![DiagnosticTag::UNNECESSARY]),
            ..Diagnostic::default()
        }
    }

    /// What can be done about the problems in some part of the module.
    pub fn code_actions(&self, range: Range) -> Vec<CodeAction> {
        let (start, end) = (self.offset(range.start), self.offset(range.end));
        let problems = diagnostics::check(self.analysis.workspace, self.file);
        let is_there = |problem: &&diagnostics::Diagnostic<'a>| {
            problem.range.start <= end && start <= problem.range.end
        };
        problems
            .iter()
            .filter(is_there)
            .flat_map(|problem| self.actions_for(problem))
            .collect()
    }

    fn actions_for(&self, problem: &diagnostics::Diagnostic<'a>) -> Vec<CodeAction> {
        let diagnostic = self.diagnostic(problem);
        let action = |title: String| CodeAction {
            title,
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: Some(vec![diagnostic.clone()]),
            ..CodeAction::default()
        };
        let mut actions = Vec::new();
        for fix in &problem.fixes {
            let mut action = action(fix.title.clone());
            // Of several fixes, none is the obvious one.
            action.is_preferred = (problem.fixes.len() == 1).then_some(true);
            match &fix.change {
                Change::Edits(file, edits) => {
                    let file = self.analysis.workspace.file(*file);
                    let edits = edits.iter().map(|edit| (file, edit.clone()));
                    action.edit = Some(self.workspace_edit(edits));
                }
                Change::ImplementMembers(definition) => {
                    let edits = self.implement_members(*definition);
                    let edits = edits.into_iter().map(|edit| (self.file, edit));
                    action.edit = Some(self.workspace_edit(edits));
                }
                Change::Download(package) => {
                    action.command = Some(Command {
                        title: fix.title.clone(),
                        command: DOWNLOAD_PACKAGE.into(),
                        arguments: Some(vec![package.with_checksum().into()]),
                    });
                }
            }
            actions.push(action);
        }
        // An error is reported whatever a comment says.
        let Some(group) = problem
            .group
            .filter(|_| problem.severity != Severity::Error)
        else {
            return actions;
        };
        for node in problem.node.upward() {
            let Some(kind) = suppressible(node) else {
                continue;
            };
            let Some(edit) = suppression(node, group.name()) else {
                continue;
            };
            let name = node.identifier().map(|name| format!(" '{}'", name.text()));
            let mut action = action(format!(
                "Suppress '{}' for {kind}{}",
                group.name(),
                name.unwrap_or_default()
            ));
            action.edit = Some(self.workspace_edit([(self.file, edit)]));
            actions.push(action);
        }
        actions
    }
}

/// Adds the name of a problem to the comment before a node, or such a comment if the line can have
/// one before it.
fn suppression(node: Node<'_>, group: &str) -> Option<Edit> {
    if let Some((comment, _)) = noinspection(node) {
        return Some(Edit::insert(comment.end(), format!(",{group}")));
    }
    let text = node.tree().text();
    let line = text[..node.start()].rfind('\n').map_or(0, |line| line + 1);
    // Before an interpolation, the line is text of the string.
    let is_text = node.upward().any(|part| {
        part.parent().is_some_and(|string| {
            string.is(Kind::MultilineStringExpr) && string.start() < line && line <= part.start()
        })
    });
    if is_text {
        return None;
    }
    let indent: String = text[line..]
        .chars()
        .take_while(|char| matches!(char, ' ' | '\t'))
        .collect();
    let comment = format!("{indent}// noinspection {group}\n");
    Some(Edit::insert(line, comment))
}
