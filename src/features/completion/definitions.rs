//! Members that an object, class or module can define.

use lsp_types::{CompletionItem, CompletionItemKind, TextEdit};
use rustc_hash::FxHashSet;

use super::{
    Caret,
    items::{Items, Rank, escape},
    keywords::Preceding,
};
use crate::{
    analysis::{Bindings, Substitution, Type, TypeKind},
    edit::Edit,
    features::implement::Writer,
    render,
    syntax::{Kind, Node},
};

impl<'a> Items<'_, 'a> {
    /// Adds what the owner of `node` can define there. Returns whether it can have elements too,
    /// which can be any value.
    pub fn add_definitions(&mut self, caret: Caret<'a>, node: Node<'a>) -> bool {
        let Some(owner) = node
            .ancestors()
            .find(|it| matches!(it.kind(), Kind::Module | Kind::Class | Kind::ObjectBody))
        else {
            return false;
        };
        let this = self.request.analysis.this_type(node, &Bindings::default());
        let object = Object {
            caret,
            is_definition: owner.is(Kind::Class) || (owner.is(Kind::Module) && !owner.is_amends()),
            is_written: caret
                .after
                .trim_start_matches(' ')
                .starts_with(['=', '{', ':']),
            defined: owner
                .properties()
                .filter(|property| property.identifier() != Some(caret.token))
                .filter_map(Node::name)
                .collect(),
        };
        let this = self.request.analysis.unaliased(&this);
        let mut has_elements = this.is_unknown();
        for ty in this.alternatives() {
            has_elements |= self.add_members_to_define(&object, ty);
        }
        match owner.kind() {
            Kind::Module => {
                self.add_methods_to_implement(owner);
                self.add_module_keywords(Preceding {
                    has_header: owner.header().is_some(),
                    has_members: owner
                        .members()
                        .any(|member| member.start() < caret.start && !member.is(Kind::Import)),
                });
            }
            Kind::Class => {
                self.add_methods_to_implement(owner);
                self.add_class_keywords();
            }
            _ => self.add_object_keywords(object.has_modifier("local")),
        }
        has_elements
    }

    fn add_members_to_define(&mut self, object: &Object<'a>, this: &Type<'a>) -> bool {
        let analysis = &self.request.analysis;
        let base = &analysis.base;
        let Some(class) = analysis.to_class(this) else {
            if let TypeKind::Module(module, _) = this.kind {
                self.add_properties(object, module, this);
            }
            return false;
        };
        let TypeKind::Class(definition, _) = class.kind else {
            return false;
        };
        if definition == base.mapping {
            self.add_default(object, base.mapping, &class);
            self.add_entries(&class.argument(0), &class.argument(1));
            false
        } else if definition == base.listing {
            self.add_default(object, base.listing, &class);
            let element = class.argument(0);
            if self.is_worth_amending(&element) {
                let item = CompletionItem {
                    label: "new {…}".into(),
                    kind: Some(CompletionItemKind::SNIPPET),
                    detail: Some(analysis.amending(&element).to_string()),
                    ..CompletionItem::default()
                };
                self.push(Rank::Expected, self.with_code(item, "new {\n  $1\n}"));
            }
            true
        } else if definition == base.dynamic {
            true
        } else {
            self.add_properties(object, definition, &class);
            false
        }
    }

    fn add_properties(&mut self, object: &Object<'a>, owner: Node<'a>, this: &Type<'a>) {
        let members = self.request.analysis.members(owner);
        for (name, property) in &members.properties {
            // Outside of a class, what is fixed cannot be changed.
            if !property.is_fixed_or_const() || object.is_definition {
                self.add_property(object, name, *property, this);
            }
        }
    }

    fn add_default(&mut self, object: &Object<'a>, class: Node<'a>, this: &Type<'a>) {
        let members = self.request.analysis.members(class);
        if let Some(property) = members.properties.get("default") {
            self.add_property(object, "default", *property, this);
        }
    }

    /// Adds a property to amend, if its type lets one, and to assign.
    fn add_property(
        &mut self,
        object: &Object<'a>,
        name: &str,
        property: Node<'a>,
        this: &Type<'a>,
    ) {
        if object.defined.contains(name) {
            return;
        }
        let substitution = Substitution {
            this: Some(this.clone()),
            ..Substitution::of(this.bindings())
        };
        let ty = self
            .request
            .analysis
            .type_in_use(None, property, &substitution);
        let item = CompletionItem {
            detail: Some(ty.to_string()),
            ..self.name(name, CompletionItemKind::PROPERTY)
        };
        let item = self.with_origin(item, property);
        if object.is_written {
            return self.push(Rank::Near, item);
        }
        // What overrides something fixed has to be so too.
        let modifiers: String = property
            .modifiers()
            .filter(|_| property.is_fixed_or_const())
            .filter(|modifier| !object.has_modifier(modifier.text()))
            .map(|modifier| format!("{} ", modifier.text()))
            .collect();
        let code = format!("{modifiers}{}", escape(&render::identifier(name)));
        if self.is_worth_amending(&ty) {
            let item = CompletionItem {
                label: format!("{name} {{…}}"),
                filter_text: Some(name.to_owned()),
                ..item.clone()
            };
            let item = self.with_code(item, &format!("{code} {{\n  $1\n}}"));
            self.push(Rank::Near, item);
        }
        let item = CompletionItem {
            label: format!("{name} = "),
            filter_text: Some(name.to_owned()),
            ..item
        };
        self.push(Rank::Near, self.with_code(item, &format!("{code} = $1")));
    }

    fn add_entries(&mut self, key: &Type<'a>, value: &Type<'a>) {
        let base = &self.request.analysis.base;
        // Each key as it is shown, and as code.
        let mut keys: Vec<_> = self
            .literals_of(key)
            .into_iter()
            .map(|(key, _)| {
                let key = format!("\"{}\"", render::string_contents(&key, ""));
                let code = escape(&key);
                (key, code)
            })
            .collect();
        if keys.is_empty() {
            let class = self.request.analysis.to_class(key);
            let is = |other| class.as_ref().is_some_and(|class| class.is(other));
            let (key, code) = if is(base.string) {
                ("\"key\"", "\"$1\"")
            } else if is(base.int) {
                ("123", "$1")
            } else if is(base.boolean) {
                ("true", "$1")
            } else {
                ("key", "$1")
            };
            keys.push((key.into(), code.into()));
        }
        for (key, code) in keys {
            let item = |label, ty: &Type<'a>| CompletionItem {
                label,
                kind: Some(CompletionItemKind::FIELD),
                detail: Some(ty.to_string()),
                ..CompletionItem::default()
            };
            if self.is_worth_amending(value) {
                let amended = self.request.analysis.amending(value);
                let item = item(format!("[{key}] {{…}}"), &amended);
                let item = self.with_code(item, &format!("[{code}] {{\n  $2\n}}"));
                self.push(Rank::Expected, item);
            }
            let item = item(format!("[{key}] = "), value);
            let item = self.with_code(item, &format!("[{code}] = $2"));
            self.push(Rank::Expected, item);
        }
    }

    fn is_worth_amending(&self, ty: &Type<'a>) -> bool {
        let amended = self.request.analysis.amended(ty);
        !amended.is_nothing() && !amended.is_unknown()
    }

    /// Adds each method that a class or module has to have because what it extends does not say
    /// what it does.
    fn add_methods_to_implement(&mut self, owner: Node<'a>) {
        for method in self.request.analysis.unimplemented(owner) {
            if !method.kind().is_method() {
                continue;
            }
            let mut writer = Writer::new(self.request, owner.module());
            let shown = writer.member(method, "…");
            let code = writer.member(method, "");
            let imports: Vec<_> = writer
                .into_import_edits()
                .into_iter()
                .map(|edit| self.edit_in_file(&edit))
                .collect();
            let item = CompletionItem {
                label: shown,
                filter_text: method.name().map(str::to_owned),
                kind: Some(CompletionItemKind::METHOD),
                additional_text_edits: (!imports.is_empty()).then_some(imports),
                ..CompletionItem::default()
            };
            let item = self.with_code(item, &format!("{}${{1:TODO()}}", escape(&code)));
            self.push(Rank::Expected, self.with_origin(item, method));
        }
    }

    fn edit_in_file(&self, edit: &Edit) -> TextEdit {
        let range = self.in_file(edit.range.start)..self.in_file(edit.range.end);
        let edit = Edit::replace(range, edit.text.clone());
        self.request.text_edit(self.request.file, &edit)
    }
}

/// What members are to be defined in.
struct Object<'a> {
    caret: Caret<'a>,
    /// Whether it is a class, or a module that does not amend another.
    is_definition: bool,
    /// Whether the member at the caret has its value or type already.
    is_written: bool,
    /// The names of the other properties there.
    defined: FxHashSet<&'a str>,
}

impl Object<'_> {
    /// Whether a modifier is before the caret already.
    fn has_modifier(&self, modifier: &str) -> bool {
        let text = &self.caret.token.tree().text()[..self.caret.start];
        text.split_whitespace()
            .rev()
            .take_while(|word| super::keywords::is_modifier(word))
            .any(|word| word == modifier)
    }
}
