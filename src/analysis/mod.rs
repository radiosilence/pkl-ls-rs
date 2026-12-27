//! What the names in a module mean, and what types its expressions have.
//!
//! An [`Analysis`] is made for one module, answers any number of questions
//! while nothing changes, and is thrown away. That is what lets it keep every
//! answer it has given without ever asking whether one is still true.

mod annotations;
mod base;
mod constraints;
mod definitions;
mod docs;
mod expected;
mod exprs;
mod imports;
mod members;
mod named;
mod names;
mod operators;
mod presumed;
mod query;
mod reference;
mod relations;
mod scope;
mod types;

use std::{
    cell::{Cell, OnceCell, RefCell},
    hash::Hash,
    rc::Rc,
};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    syntax::Node,
    workspace::{File, Project, Workspace},
};

pub use annotations::Deprecation;
pub use base::Base;
pub use constraints::Value;
pub use definitions::Substitution;
pub use imports::{Import, infer_name};
pub use members::Members;
pub use reference::Referenced;
pub use scope::{Element, Lookup, Scope, Step, is_generator_body};
pub use types::{Bindings, Type, TypeKind};

/// How many things can wait for each other, so that no code overflows the stack of the server.
/// A property that is another one's value takes one or two.
const MAX_ACTIVE: usize = 10_000;

pub struct Analysis<'a> {
    pub workspace: &'a Workspace,
    /// The project whose dependencies count.
    pub project: Option<&'a Project>,
    pub base: Base<'a>,
    /// The file that is asked about, if values count where there is no written type.
    shown: Option<&'a File>,
    strict: OnceCell<Box<Self>>,
    caches: Caches<'a>,
    /// What is being computed, to notice when that needs itself.
    active: RefCell<FxHashSet<(Node<'a>, Task)>>,
    /// How many type aliases deep a question about types is.
    depth: Cell<u32>,
}

/// Something that can need itself in code that makes no sense.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Task {
    Condition,
    Definition,
    Expected,
    Expr,
    Members,
    Module,
}

#[derive(Default)]
struct Caches<'a> {
    imports: Cache<Node<'a>, Rc<[Import<'a>]>>,
    targets: Cache<Node<'a>, Option<Node<'a>>>,
    members: Cache<Node<'a>, Rc<Members<'a>>>,
    modules: Cache<Node<'a>, Option<Node<'a>>>,
    /// The properties that a module itself gives a value, by name.
    values: Cache<Node<'a>, Rc<FxHashMap<&'a str, Node<'a>>>>,
    superclasses: Cache<Node<'a>, Option<Node<'a>>>,
    type_names: Cache<Node<'a>, Option<Node<'a>>>,
    recursive_aliases: Cache<Node<'a>, bool>,
    /// Whether each has a condition, those in its type arguments aside.
    constrained_aliases: Cache<Node<'a>, bool>,
    /// Types as written, where nothing is to be put in for type parameters.
    types: Cache<Node<'a>, Type<'a>>,
    definitions: Cache<Node<'a>, Type<'a>>,
    exprs: Cache<Node<'a>, Type<'a>>,
    accesses: Cache<Node<'a>, Option<(Element<'a>, Scope)>>,
    reference_class: OnceCell<Option<Node<'a>>>,
    iterable: OnceCell<Type<'a>>,
    subscriptable: OnceCell<Type<'a>>,
    addable: OnceCell<Type<'a>>,
    multipliable: OnceCell<Type<'a>>,
}

/// Answers by what they are about.
struct Cache<K, V>(RefCell<FxHashMap<K, V>>);

impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Self(RefCell::default())
    }
}

impl<K: Copy + Eq + Hash, V: Clone> Cache<K, V> {
    fn get_or(&self, key: K, compute: impl FnOnce() -> V) -> V {
        if let Some(value) = self.0.borrow().get(&key) {
            return value.clone();
        }
        let value = compute();
        self.0.borrow_mut().insert(key, value.clone());
        value
    }
}

impl<'a> Analysis<'a> {
    pub fn new(workspace: &'a Workspace, file: &'a File) -> Self {
        Self {
            shown: None,
            strict: OnceCell::new(),
            workspace,
            project: workspace.project_of(&file.place),
            base: Base::find(workspace),
            caches: Caches::default(),
            active: RefCell::default(),
            depth: Cell::new(0),
        }
    }

    /// One that takes what has no written type to have that of its value. What amends or extends a
    /// module can give it any other, so this is for showing what there is and not for finding
    /// mistakes.
    pub fn presuming(workspace: &'a Workspace, file: &'a File) -> Self {
        Self {
            shown: Some(file),
            ..Self::new(workspace, file)
        }
    }

    /// The file a node is in.
    pub fn file(&self, node: Node<'a>) -> &'a File {
        self.workspace.file(node.tree().file())
    }

    /// Whether a definition is in `pkl:base`.
    pub fn is_in_base(&self, node: Node<'a>) -> bool {
        node.module() == self.base.module
    }

    /// Computes something about a node, unless that is what is being done already, or it is needed
    /// for too much else that is.
    fn once<T>(&self, node: Node<'a>, task: Task, compute: impl FnOnce() -> T) -> Option<T> {
        if self.active.borrow().len() == MAX_ACTIVE
            || !self.active.borrow_mut().insert((node, task))
        {
            return None;
        }
        let result = compute();
        self.active.borrow_mut().remove(&(node, task));
        Some(result)
    }
}
