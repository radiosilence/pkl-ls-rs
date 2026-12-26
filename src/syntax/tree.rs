//! A module's tree: one flat vector of nodes in the order they are written.
//!
//! A node's descendants directly follow it, so reading a whole module is one
//! pass over the vector and moving to a sibling is one index. The grammar's own
//! tree is thrown away once this is made from it.

use std::{cell::RefCell, hash, ops::Range};

use tree_sitter::{Parser, TreeCursor};

use super::{grammar, kind::Kind};

/// A node's place in its [`Tree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(u32);

impl NodeId {
    pub const ROOT: Self = Self(0);

    fn index(self) -> usize {
        self.0 as usize
    }
}

struct NodeData {
    kind: Kind,
    /// The parser put this here to make sense of what surrounds it.
    missing: bool,
    parent: NodeId,
    /// The first node after this one's descendants.
    next: NodeId,
    start: u32,
    end: u32,
}

/// Which of a workspace's files a tree is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FileId(pub u32);

/// A module's text and the nodes in it.
pub struct Tree {
    file: FileId,
    text: Box<str>,
    nodes: Vec<NodeData>,
    is_broken: bool,
}

thread_local! {
    static PARSER: RefCell<Parser> = RefCell::new({
        let mut parser = Parser::new();
        parser.set_language(&grammar::language()).expect("the grammar's version is one tree-sitter reads");
        parser
    });
}

/// Source nested deeper than this is left out of the tree, so that whatever
/// follows the tree down is sure of its stack. Pkl nested a tenth as deep is
/// already unreadable.
const MAX_DEPTH: u32 = 1000;

impl Tree {
    pub fn parse(text: impl Into<Box<str>>) -> Self {
        let text = text.into();
        let parsed = PARSER
            .with_borrow_mut(|parser| parser.parse(text.as_bytes(), None))
            .expect("a parser with a language, and no time limit, always answers");
        let mut lowering = Lowering {
            cursor: parsed.walk(),
            nodes: Vec::with_capacity(parsed.root_node().descendant_count()),
            depth: 0,
        };
        lowering.nodes.push(NodeData {
            kind: Kind::Module,
            missing: false,
            parent: NodeId::ROOT,
            next: NodeId::ROOT,
            start: 0,
            end: to_u32(text.len()),
        });
        lowering.children(NodeId::ROOT);
        lowering.close(NodeId::ROOT);
        let mut nodes = lowering.nodes;
        nodes.shrink_to_fit();
        Self {
            file: FileId::default(),
            text,
            nodes,
            is_broken: parsed.root_node().is_error(),
        }
    }

    /// Makes this a tree of `file`.
    pub fn of(self, file: FileId) -> Self {
        Self { file, ..self }
    }

    pub fn file(&self) -> FileId {
        self.file
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the parser made no module of the text. The root then has the pieces that it found.
    pub fn is_broken(&self) -> bool {
        self.is_broken
    }

    pub fn root(&self) -> Node<'_> {
        self.node(NodeId::ROOT)
    }

    pub fn node(&self, id: NodeId) -> Node<'_> {
        Node { tree: self, id }
    }
}

/// Offsets are 32 bits. The parser's own are too, so no longer text gets this far.
fn to_u32(value: usize) -> u32 {
    u32::try_from(value).expect("a module is smaller than 4 GiB")
}

/// Makes the vector from the grammar's tree.
struct Lowering<'t> {
    cursor: TreeCursor<'t>,
    nodes: Vec<NodeData>,
    depth: u32,
}

impl Lowering<'_> {
    /// Runs `visit` with the cursor on each child of its node, then puts it back.
    fn each_child(&mut self, mut visit: impl FnMut(&mut Self)) {
        if self.depth == MAX_DEPTH || !self.cursor.goto_first_child() {
            return;
        }
        self.depth += 1;
        loop {
            visit(self);
            if !self.cursor.goto_next_sibling() {
                break;
            }
        }
        self.depth -= 1;
        self.cursor.goto_parent();
    }

    fn children(&mut self, parent: NodeId) {
        self.each_child(|this| this.node(parent));
    }

    /// Adds the cursor's node, with what is in it.
    fn node(&mut self, parent: NodeId) {
        let node = self.cursor.node();
        // An interpolation stands for its expression, and a modifier for its keyword.
        if matches!(node.kind(), "stringInterpolation" | "modifier") {
            self.each_child(|this| {
                let kind = Kind::of(this.cursor.node());
                if kind.is_some_and(|kind| kind.is_expr() || kind.is_modifier()) {
                    this.node(parent);
                }
            });
            return;
        }
        let Some(kind) = Kind::of(node) else { return };
        let id = self.open(kind, parent);
        match kind {
            // The grammar has a bare name where any other place has a type.
            Kind::Annotation | Kind::ClassExtends => self.named_type(id),
            Kind::Error => {}
            kind if kind.is_token() || kind.is_comment() => {}
            _ => self.children(id),
        }
        self.close(id);
    }

    /// Adds the children of an annotation or an `extends` clause, with the name
    /// and its type arguments made into a type.
    fn named_type(&mut self, parent: NodeId) {
        let mut declared = None;
        self.each_child(|this| match (Kind::of(this.cursor.node()), declared) {
            (Some(Kind::QualifiedIdentifier), None) => {
                let id = this.open(Kind::DeclaredType, parent);
                this.node(id);
                this.close(id);
                declared = Some(id);
            }
            (Some(Kind::TypeArgumentList), Some(id)) => {
                this.node(id);
                this.nodes[id.index()].end = to_u32(this.cursor.node().end_byte());
                this.close(id);
            }
            _ => this.node(parent),
        });
    }

    fn open(&mut self, kind: Kind, parent: NodeId) -> NodeId {
        let node = self.cursor.node();
        let id = NodeId(to_u32(self.nodes.len()));
        self.nodes.push(NodeData {
            kind,
            missing: node.is_missing(),
            parent,
            next: id,
            start: to_u32(node.start_byte()),
            end: to_u32(node.end_byte()),
        });
        id
    }

    /// Ends a node's descendants at the last node there is.
    fn close(&mut self, id: NodeId) {
        self.nodes[id.index()].next = NodeId(to_u32(self.nodes.len()));
    }
}

/// One node of a [`Tree`], and the way to those around it.
#[derive(Clone, Copy)]
pub struct Node<'t> {
    tree: &'t Tree,
    id: NodeId,
}

impl PartialEq for Node<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && std::ptr::eq(self.tree, other.tree)
    }
}

impl Eq for Node<'_> {}

impl hash::Hash for Node<'_> {
    fn hash<H: hash::Hasher>(&self, state: &mut H) {
        (std::ptr::from_ref(self.tree), self.id).hash(state);
    }
}

impl std::fmt::Debug for Node<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {:?} {:?}", self.kind(), self.range(), self.text())
    }
}

impl<'t> Node<'t> {
    fn data(self) -> &'t NodeData {
        &self.tree.nodes[self.id.index()]
    }

    pub fn id(self) -> NodeId {
        self.id
    }

    pub fn tree(self) -> &'t Tree {
        self.tree
    }

    pub fn kind(self) -> Kind {
        self.data().kind
    }

    pub fn is(self, kind: Kind) -> bool {
        self.kind() == kind
    }

    pub fn is_missing(self) -> bool {
        self.data().missing
    }

    pub fn start(self) -> usize {
        self.data().start as usize
    }

    pub fn end(self) -> usize {
        self.data().end as usize
    }

    pub fn range(self) -> Range<usize> {
        self.start()..self.end()
    }

    pub fn text(self) -> &'t str {
        &self.tree.text[self.range()]
    }

    /// Whether a caret at `offset` touches this node, before, inside or after it.
    pub fn touches(self, offset: usize) -> bool {
        self.start() <= offset && offset <= self.end()
    }

    pub fn parent(self) -> Option<Self> {
        (self.id != NodeId::ROOT).then(|| self.tree.node(self.data().parent))
    }

    /// This node's parent, its parent, and so on up to the module.
    pub fn ancestors(self) -> impl Iterator<Item = Self> + use<'t> {
        std::iter::successors(self.parent(), |node| node.parent())
    }

    /// This node, its parent, and so on up to the module.
    pub fn upward(self) -> impl Iterator<Item = Self> + use<'t> {
        std::iter::successors(Some(self), |node| node.parent())
    }

    /// The nearest node around this one, itself left out, that is of a kind.
    pub fn enclosing(self, is: impl Fn(Kind) -> bool) -> Option<Self> {
        self.ancestors().find(|node| is(node.kind()))
    }

    pub fn is_ancestor_of(self, other: Self) -> bool {
        std::ptr::eq(self.tree, other.tree) && self.id < other.id && other.id < self.data().next
    }

    pub fn children(self) -> Children<'t> {
        Children {
            tree: self.tree,
            next: NodeId(self.id.0 + 1),
            end: self.data().next,
        }
    }

    /// This node and everything in it, in the order it is written.
    pub fn subtree(self) -> impl Iterator<Item = Self> + use<'t> {
        let tree = self.tree;
        (self.id.0..self.data().next.0).map(move |id| tree.node(NodeId(id)))
    }

    /// Goes through this node and what is in it, leaving out the insides of a
    /// node for which `enter` gives `false`.
    pub fn walk(self, mut enter: impl FnMut(Self) -> bool) {
        let end = self.data().next;
        let mut next = self.id;
        while next < end {
            let node = self.tree.node(next);
            next = if enter(node) {
                NodeId(next.0 + 1)
            } else {
                node.data().next
            };
        }
    }

    /// The first child of a kind.
    pub fn child(self, is: impl Fn(Kind) -> bool) -> Option<Self> {
        self.children().find(|node| is(node.kind()))
    }

    pub fn child_of(self, kind: Kind) -> Option<Self> {
        self.child(|child| child == kind)
    }

    pub fn children_of(self, is: impl Fn(Kind) -> bool) -> impl Iterator<Item = Self> {
        self.children().filter(move |node| is(node.kind()))
    }

    pub fn has(self, kind: Kind) -> bool {
        self.child_of(kind).is_some()
    }

    pub fn next_sibling(self) -> Option<Self> {
        let next = self.data().next;
        self.parent()
            .filter(|parent| next < parent.data().next)
            .map(|_| self.tree.node(next))
    }

    pub fn previous_sibling(self) -> Option<Self> {
        // The node before this one is the parent, or the last that is in the previous sibling.
        let before = NodeId(self.id.0.checked_sub(1)?);
        let parent = self.parent();
        self.tree
            .node(before)
            .upward()
            .find(|node| node.parent() == parent)
    }

    /// The innermost node, tokens left out, that a caret at `offset` touches.
    /// Where two meet it is the first.
    pub fn innermost_at(self, offset: usize) -> Option<Self> {
        let mut hit = self.touches(offset).then_some(self)?;
        while let Some(inner) = hit
            .children()
            .find(|child| !child.kind().is_token() && child.touches(offset))
        {
            hit = inner;
        }
        Some(hit)
    }

    /// The token or comment that a caret at `offset` touches. Where two meet it is the one that is
    /// a name, or else a word.
    pub fn token_at(self, offset: usize) -> Option<Self> {
        let rank = |token: &Self| (!token.is(Kind::Identifier), token.kind().is_punctuation());
        let inner = self.children().filter(|child| child.touches(offset));
        if self.children().next().is_none() {
            return self.touches(offset).then_some(self);
        }
        inner
            .filter_map(|child| child.token_at(offset))
            .min_by_key(rank)
    }
}

/// A node's children.
#[derive(Clone)]
pub struct Children<'t> {
    tree: &'t Tree,
    next: NodeId,
    end: NodeId,
}

impl<'t> Iterator for Children<'t> {
    type Item = Node<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        (self.next < self.end).then(|| {
            let node = self.tree.node(self.next);
            self.next = node.data().next;
            node
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn siblings_are_found_both_ways() {
        let tree = Tree::parse("/// A.\na { b { 1 } c = 2 }\nclass D {}\n\nd = a.b\n");
        for node in tree.root().subtree() {
            let children: Vec<_> = node.children().collect();
            for pair in children.windows(2) {
                assert_eq!(pair[0].next_sibling(), Some(pair[1]));
                assert_eq!(pair[1].previous_sibling(), Some(pair[0]));
            }
            if let Some(first) = children.first() {
                assert_eq!(first.previous_sibling(), None);
            }
        }
        assert_eq!(tree.root().previous_sibling(), None);
    }
}
