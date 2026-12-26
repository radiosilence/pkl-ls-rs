//! What calls a method, and what one calls.

use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyItem, CallHierarchyOutgoingCall, Position, Range, Url,
};

use super::{Request, Role, name_range, origin::Origin, symbols::symbol_kind, url};
use crate::{
    analysis::Element,
    render,
    syntax::{Kind, Node},
    workspace::File,
};

impl<'a> Request<'a> {
    pub fn call_hierarchy(&self, position: Position) -> Option<CallHierarchyItem> {
        let method = self
            .definition_at(position)
            .filter(|it| it.kind().is_method())?;
        self.call_item(method)
    }

    /// The members in `files` that call a method, with where they do.
    pub fn incoming_calls(
        &self,
        item: &CallHierarchyItem,
        files: &[&'a File],
    ) -> Vec<CallHierarchyIncomingCall> {
        let search = self
            .call_definition(item)
            .and_then(|method| self.search_for(method));
        let Some(search) = search else {
            return Vec::new();
        };
        let mut callers: Vec<(Node<'a>, Vec<Range>)> = Vec::new();
        for mention in search.in_files(files) {
            // Documentation mentions a method but does not call it.
            if mention.role != Role::Use || !mention.token.is(Kind::Identifier) {
                continue;
            }
            let caller = enclosing_member(mention.token);
            let range = self.range(mention.file, mention.range);
            match callers.iter_mut().find(|(own, _)| *own == caller) {
                Some((_, ranges)) => ranges.push(range),
                None => callers.push((caller, vec![range])),
            }
        }
        callers
            .into_iter()
            .filter_map(|(caller, from_ranges)| {
                Some(CallHierarchyIncomingCall {
                    from: self.call_item(caller)?,
                    from_ranges,
                })
            })
            .collect()
    }

    /// The methods that a method calls, with where it does.
    pub fn outgoing_calls(&self, item: &CallHierarchyItem) -> Vec<CallHierarchyOutgoingCall> {
        let Some(caller) = self.call_definition(item) else {
            return Vec::new();
        };
        let file = self.analysis.file(caller);
        let mut callees: Vec<(Node<'a>, Vec<Range>)> = Vec::new();
        for access in caller.subtree().filter(|node| node.kind().is_access()) {
            let Some((Element::Node(callee), _)) = self.analysis.access(access) else {
                continue;
            };
            let Some(name) = access.identifier().filter(|_| callee.kind().is_method()) else {
                continue;
            };
            let range = self.range(file, name.range());
            match callees.iter_mut().find(|(own, _)| *own == callee) {
                Some((_, ranges)) => ranges.push(range),
                None => callees.push((callee, vec![range])),
            }
        }
        callees
            .into_iter()
            .filter_map(|(callee, from_ranges)| {
                Some(CallHierarchyOutgoingCall {
                    to: self.call_item(callee)?,
                    from_ranges,
                })
            })
            .collect()
    }

    fn call_definition(&self, item: &CallHierarchyItem) -> Option<Node<'a>> {
        Origin::from_value(item.data.as_ref()?)?.find(self.analysis.workspace)
    }

    fn call_item(&self, definition: Node<'a>) -> Option<CallHierarchyItem> {
        let file = self.analysis.file(definition);
        let uri: Url = url(file)?;
        let own_name = definition.name().filter(|_| !definition.is(Kind::Module));
        let parameters = definition
            .kind()
            .is_method()
            .then(|| render::parameters(definition));
        Some(CallHierarchyItem {
            name: own_name.unwrap_or(file.module_name()).to_owned()
                + &parameters.unwrap_or_default(),
            kind: symbol_kind(definition),
            tags: None,
            detail: own_name.map(|_| file.module_name().to_owned()),
            uri,
            range: self.range(file, definition.range()),
            selection_range: self.range(file, name_range(definition)),
            data: Origin::of(file, definition).to_value(),
        })
    }
}

/// The member of a class or module that something is in, or else the class or module.
fn enclosing_member(node: Node<'_>) -> Node<'_> {
    let is_member = |kind: Kind| kind.is_module_member() || kind == Kind::Module;
    node.enclosing(is_member).unwrap_or(node.module())
}
