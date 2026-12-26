//! What is wrong with a module.

mod access;
mod constness;
mod docs;
mod exprs;
mod extends;
mod fix;
mod members;
mod modifiers;
mod readers;
mod suppression;
mod syntax;
mod typecheck;
mod types;
mod unused;
mod uris;

use std::ops::Range;

pub use fix::{Change, Fix};
pub use suppression::{noinspection, suppressible};

use crate::{
    analysis::Analysis,
    syntax::Node,
    workspace::{File, Workspace},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Hint,
}

/// What a comment names to suppress every problem of a kind. The names are those that
/// Pkl's plugin for IntelliJ uses too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    TypeMismatch,
    UnresolvedElement,
    UnsupportedFeature,
    ExternalReaderError,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Self::TypeMismatch => "TypeMismatch",
            Self::UnresolvedElement => "UnresolvedElement",
            Self::UnsupportedFeature => "UnsupportedFeature",
            Self::ExternalReaderError => "ExternalReaderError",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic<'a> {
    /// What this is about, which has whatever suppresses it around it.
    pub node: Node<'a>,
    pub range: Range<usize>,
    pub severity: Severity,
    pub message: String,
    pub group: Option<Group>,
    /// Whether the code could as well not be there.
    pub is_unnecessary: bool,
    pub fixes: Vec<Fix<'a>>,
}

impl<'a> Diagnostic<'a> {
    fn new(node: Node<'a>, severity: Severity, message: impl Into<String>) -> Self {
        Self {
            node,
            range: node.range(),
            severity,
            message: message.into(),
            group: None,
            is_unnecessary: false,
            fixes: Vec::new(),
        }
    }

    /// Marks other text than the whole node.
    fn at(&mut self, range: Range<usize>) -> &mut Self {
        self.range = range;
        self
    }

    fn group(&mut self, group: Group) -> &mut Self {
        self.group = Some(group);
        self
    }

    fn fix(&mut self, fix: Fix<'a>) -> &mut Self {
        self.fixes.push(fix);
        self
    }
}

/// Finds everything wrong with a module, except in the standard library.
pub fn check<'a>(workspace: &'a Workspace, file: &'a File) -> Vec<Diagnostic<'a>> {
    if file.is_stdlib() {
        return Vec::new();
    }
    let analysis = Analysis::new(workspace, file);
    let mut checker = Checker {
        analysis: &analysis,
        module: file.module(),
        found: Vec::new(),
    };
    checker.check_annotations();
    checker.check_modifiers();
    checker.check_members();
    checker.check_uris();
    checker.check_readers();
    checker.check_syntax();
    checker.check_expr_types();
    checker.check_accesses();
    checker.check_exprs();
    checker.check_type_names();
    checker.check_types();
    checker.check_unused();
    checker.check_supertypes();
    checker.check_docs();
    checker.found.retain(|problem| !problem.is_suppressed());
    checker.found
}

/// Each `check_…` method goes through the module for one kind of problem.
struct Checker<'c, 'a> {
    analysis: &'c Analysis<'a>,
    module: Node<'a>,
    found: Vec<Diagnostic<'a>>,
}

impl<'a> Checker<'_, 'a> {
    fn report(
        &mut self,
        node: Node<'a>,
        severity: Severity,
        message: impl Into<String>,
    ) -> &mut Diagnostic<'a> {
        self.found
            .push_mut(Diagnostic::new(node, severity, message))
    }

    fn error(&mut self, node: Node<'a>, message: impl Into<String>) -> &mut Diagnostic<'a> {
        self.report(node, Severity::Error, message)
    }

    fn warning(&mut self, node: Node<'a>, message: impl Into<String>) -> &mut Diagnostic<'a> {
        self.report(node, Severity::Warning, message)
    }

    /// Reports code that could as well not be there.
    fn unnecessary(&mut self, node: Node<'a>, message: impl Into<String>) -> &mut Diagnostic<'a> {
        let problem = self.report(node, Severity::Hint, message);
        problem.is_unnecessary = true;
        problem
    }
}
