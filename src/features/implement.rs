//! Code for the members that a class or module has to define, but only inherits.

use super::Request;
use crate::{
    analysis::{Element, Scope, infer_name},
    edit::Edit,
    render,
    syntax::{Kind, Node},
    workspace::split_scheme,
};

/// Writes members for a module, and the imports that their types need there.
pub(super) struct Writer<'w, 'a> {
    request: &'w Request<'a>,
    module: Node<'a>,
    imports: Vec<Import<'a>>,
}

/// An import that a module does not have yet.
struct Import<'a> {
    module: Node<'a>,
    uri: String,
    name: String,
    is_alias: bool,
}

impl Import<'_> {
    fn order(&self) -> Order {
        order(&self.uri, self.is_alias.then_some(&self.name))
    }

    fn code(&self) -> String {
        let Self { uri, name, .. } = self;
        if self.is_alias {
            format!("import \"{uri}\" as {}", render::identifier(name))
        } else {
            format!("import \"{uri}\"")
        }
    }
}

/// Imports are sorted by their URIs, those with a scheme first.
type Order = (bool, String, Option<String>);

fn order(uri: &str, alias: Option<&str>) -> Order {
    let is_relative = split_scheme(uri).is_none();
    (is_relative, uri.to_owned(), alias.map(str::to_owned))
}

impl<'w, 'a> Writer<'w, 'a> {
    pub fn new(request: &'w Request<'a>, module: Node<'a>) -> Self {
        Self {
            request,
            module,
            imports: Vec::new(),
        }
    }

    /// The definition of an inherited member, without being abstract.
    pub fn member(&mut self, member: Node<'a>, value: &str) -> String {
        let mut code: String = member
            .modifiers()
            .filter(|modifier| !modifier.is(Kind::Abstract))
            .map(|modifier| format!("{} ", modifier.text()))
            .collect();
        let is_method = member.kind().is_method();
        if is_method {
            code.push_str("function ");
        }
        code.push_str(member.identifier().map_or("_", Node::text));
        if is_method {
            code.push_str(&render::type_parameters(member));
            code.push('(');
            for (index, parameter) in member.parameters().enumerate() {
                if index > 0 {
                    code.push_str(", ");
                }
                code.push_str(parameter.identifier().map_or("_", Node::text));
                self.push_type(&mut code, parameter);
            }
            code.push(')');
        }
        self.push_type(&mut code, member);
        code.push_str(" = ");
        code.push_str(value);
        code
    }

    /// Adds the type of a member or parameter, if one is written.
    fn push_type(&mut self, code: &mut String, owner: Node<'a>) {
        let Some(written) = owner.declared_type() else {
            return;
        };
        code.push_str(": ");
        let source = written.tree().text();
        let mut end = written.start();
        written.walk(|node| {
            let Some(name) = self.renamed(node) else {
                return true;
            };
            code.push_str(&source[end..node.start()]);
            code.push_str(&name);
            end = node.end();
            false
        });
        code.push_str(&source[end..written.end()]);
    }

    /// What a name in a type is called in the module that is written for.
    fn renamed(&mut self, node: Node<'a>) -> Option<String> {
        let analysis = &self.request.analysis;
        match (node.kind(), node.parent()?) {
            (Kind::ModuleType, _) if node.module() == self.module => None,
            (Kind::ModuleType, _) => Some(self.import(node.module())),
            (Kind::QualifiedIdentifier, ty) if ty.is(Kind::DeclaredType) => {
                let definition = analysis.type_definition(ty)?;
                let name = definition.name();
                let is_known = name
                    .is_some_and(|name| analysis.named_type(self.module, name) == Some(definition));
                if definition.is(Kind::TypeParameter) || is_known {
                    return name.map(|name| render::identifier(name).into_owned());
                }
                Some(self.qualified(definition))
            }
            (Kind::Identifier, access) if access.is(Kind::UnqualifiedAccess) => {
                let (Element::Node(found), Scope::Lexical) = analysis.access(access)? else {
                    return None;
                };
                if found.module() == self.module {
                    return None;
                }
                if found.is(Kind::Import) {
                    return Some(self.import(analysis.import_target(found)?));
                }
                let is_shared = found.parent()?.is(Kind::Module) && !found.is_local();
                is_shared.then(|| self.qualified(found))
            }
            _ => None,
        }
    }

    /// `foo.Bar`, or `foo` for the module itself.
    fn qualified(&mut self, definition: Node<'a>) -> String {
        let import = self.import(definition.module());
        match definition.name().filter(|_| !definition.is(Kind::Module)) {
            Some(name) => format!("{import}.{}", render::identifier(name)),
            None => import,
        }
    }

    /// The name of another module, which is imported if it is not yet.
    fn import(&mut self, module: Node<'a>) -> String {
        let analysis = &self.request.analysis;
        let own = analysis.imports(self.module);
        let imported = own
            .iter()
            .find(|import| analysis.import_target(import.node) == Some(module))
            .map(|import| &*import.name);
        let added = self.imports.iter().find(|import| import.module == module);
        if let Some(name) = imported.or(added.map(|import| &*import.name)) {
            return render::identifier(name).into_owned();
        }
        let place = &analysis.file(module).place;
        let uri = analysis.workspace.uri_between(self.request.file, place);
        let default = infer_name(&uri).unwrap_or_else(|| "module".into());
        // An import shares its names with properties and types, and hides those that are inherited.
        let members = analysis.members(self.module);
        let is_taken = |name: &str| {
            analysis.type_or_import(self.module, name).is_some()
                || members.types_and_properties.contains_key(name)
                || self
                    .module
                    .properties()
                    .any(|property| property.name() == Some(name))
                || own.iter().any(|import| import.name == name)
                || self.imports.iter().any(|import| import.name == name)
        };
        let name = [default.clone()]
            .into_iter()
            .chain((2..).map(|number| format!("{default}{number}")))
            .find(|name| !is_taken(name))
            .expect("there are more numbers than imports");
        self.imports.push(Import {
            module,
            uri,
            is_alias: name != default,
            name: name.clone(),
        });
        render::identifier(&name).into_owned()
    }

    /// What adds the imports that turned out to be needed.
    pub fn into_import_edits(mut self) -> Vec<Edit> {
        self.imports.sort_by_cached_key(Import::order);
        let existing: Vec<_> = self
            .module
            .imports()
            .filter_map(|import| {
                let uri = import.module_uri()?.string_value()?;
                Some((order(&uri, import.name()), import))
            })
            .collect();
        let Some((_, last)) = existing.last() else {
            return self.first_imports().into_iter().collect();
        };
        self.imports
            .iter()
            .map(|import| {
                let follows = |(own, _): &&(Order, Node<'a>)| import.order() < *own;
                match existing.iter().find(follows) {
                    Some((_, next)) => Edit::insert(next.start(), format!("{}\n", import.code())),
                    None => Edit::insert(end_of(*last), format!("\n{}", import.code())),
                }
            })
            .collect()
    }

    /// Imports for a module that has none.
    fn first_imports(&self) -> Option<Edit> {
        let imports: Vec<_> = self.imports.iter().map(Import::code).collect();
        if imports.is_empty() {
            return None;
        }
        let imports = imports.join("\n");
        Some(match self.module.header() {
            Some(header) => Edit::insert(end_of(header), format!("\n\n{imports}")),
            None => {
                let first = self.module.child(|kind| !kind.is_comment());
                Edit::insert(first.map_or(0, Node::start), format!("{imports}\n\n"))
            }
        })
    }
}

/// Where something ends, with the comments that begin on its last line.
fn end_of(node: Node<'_>) -> usize {
    let text = node.tree().text();
    std::iter::successors(node.next_sibling(), |next| next.next_sibling())
        .take_while(|next| next.kind().is_comment())
        .fold(node.end(), |end, comment| {
            if text[end..comment.start()].contains('\n') {
                end
            } else {
                comment.end()
            }
        })
}

impl<'a> Request<'a> {
    /// Defines everything that a class or module of this file has to but does not.
    pub(super) fn implement_members(&self, definition: Node<'a>) -> Vec<Edit> {
        let mut writer = Writer::new(self, self.file.module());
        let is_class = definition.is(Kind::Class);
        let indent = if is_class { "  " } else { "" };
        let members: Vec<_> = self
            .analysis
            .unimplemented(definition)
            .into_iter()
            .map(|member| format!("{indent}{}", writer.member(member, "TODO()")))
            .collect();
        let members = members.join("\n\n");
        let last = definition.members().last();
        let edit = if let Some(last) = last {
            Edit::insert(end_of(last), format!("\n\n{members}"))
        } else if !is_class {
            // What comes last in a module without members is an import or the header.
            let last = definition.imports().last().or(definition.header());
            Edit::insert(
                last.map_or(definition.end(), end_of),
                format!("\n\n{members}\n"),
            )
        } else if let Some(body) = definition.child_of(Kind::ClassBody) {
            // Without members, it can still have comments.
            let last = body
                .children()
                .filter(|child| !matches!(child.kind(), Kind::LBrace | Kind::RBrace))
                .last();
            match last {
                Some(last) => Edit::insert(end_of(last), format!("\n\n{members}")),
                None => Edit::replace(body.range(), format!("{{\n{members}\n}}")),
            }
        } else {
            Edit::insert(definition.end(), format!(" {{\n{members}\n}}"))
        };
        let mut edits = writer.into_import_edits();
        edits.push(edit);
        edits
    }
}
