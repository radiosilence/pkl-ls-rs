//! What a call is to be given.

use lsp_types::{
    Documentation, MarkupContent, MarkupKind, ParameterInformation, ParameterLabel, Position,
    SignatureHelp, SignatureInformation,
};

use super::Request;
use crate::{
    analysis::{Element, Substitution, Type},
    render,
    syntax::{Kind, Node, Tree},
};

/// A call that a caret is in the parentheses of.
struct Call<'a> {
    access: Node<'a>,
    /// How many commas come before the caret.
    argument: usize,
}

impl<'a> Request<'a> {
    pub fn signature_help(&self, position: Position) -> Option<SignatureHelp> {
        let offset = self.offset(position);
        if let Some(call) = call_at(self.file.module(), offset) {
            return self.describe_call(&call);
        }
        // The call may only be one once its parentheses are closed.
        let (before, after) = self.file.text().split_at(offset);
        let tree = Tree::parse(format!("{before}a){after}")).of(self.file.id());
        let request = Request::new(self.analysis.workspace, self.file, self.client);
        let call = call_at(tree.root(), offset)?;
        request.describe_call(&call)
    }

    fn describe_call(&self, call: &Call<'a>) -> Option<SignatureHelp> {
        let (element, _) = self.analysis.find_access(call.access, false)?;
        let Element::Node(method) = element else {
            return None;
        };
        let name = render::identifier(method.name()?);
        let mut label = format!("{name}{}(", render::type_parameters(method));
        let mut parameters = Vec::new();
        for (index, parameter) in method.parameters().enumerate() {
            if index > 0 {
                label.push_str(", ");
            }
            let start = label.encode_utf16().count();
            label.push_str(&render::parameter(parameter));
            let end = label.encode_utf16().count();
            let offsets = [start, end].map(|offset| u32::try_from(offset).unwrap_or(u32::MAX));
            parameters.push(ParameterInformation {
                label: ParameterLabel::LabelOffsets(offsets),
                documentation: None,
            });
        }
        let result: Type<'_> =
            self.analysis
                .type_in_use(Some(call.access), method, &Substitution::default());
        label.push_str(&format!("): {result}"));
        // Everything after the parameters before it goes into the last of `VarArgs`.
        let last = method.parameters().last();
        let is_variadic = last
            .map(|last| self.analysis.written_type(last.declared_type()))
            .is_some_and(|ty| ty.is(self.analysis.base.var_args));
        let argument = if is_variadic {
            call.argument.min(parameters.len() - 1)
        } else {
            call.argument
        };
        let argument = u32::try_from(argument).ok();
        let documentation = self.documentation(method).map(|value| {
            Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value,
            })
        });
        Some(SignatureHelp {
            signatures: vec![SignatureInformation {
                label,
                documentation,
                parameters: Some(parameters),
                active_parameter: argument,
            }],
            active_signature: Some(0),
            active_parameter: argument,
        })
    }
}

/// The innermost call that has a caret between its parentheses.
fn call_at(module: Node<'_>, offset: usize) -> Option<Call<'_>> {
    let mut inner = module;
    let mut call = None;
    while let Some(child) = inner.children().find(|child| {
        // The parentheses themselves are not between them.
        !child.kind().is_token() && child.start() <= offset && offset <= child.end()
    }) {
        inner = child;
        if inner.is(Kind::ArgumentList) {
            let is_inside = inner.start() < offset
                && (offset < inner.end()
                    || inner.child_of(Kind::RParen).is_none_or(Node::is_missing));
            let access = inner.parent().filter(|it| it.kind().is_access());
            if let Some(access) = access.filter(|_| is_inside) {
                let commas = inner.children_of(|kind| kind == Kind::Comma);
                call = Some(Call {
                    access,
                    argument: commas.take_while(|comma| comma.start() < offset).count(),
                });
            }
        } else if inner.is(Kind::ObjectBody) {
            // What is in an object that is an argument is not about the call any more.
            call = None;
        }
    }
    call
}
