//! Which modules a module is made from.

use std::{borrow::Cow, rc::Rc};

use super::{Analysis, Type, definitions::Substitution};
use crate::{
    syntax::Node,
    workspace::{File, Matches, Uri, split_scheme},
};

/// An `import` at the top of a module.
#[derive(Clone, Debug)]
pub struct Import<'a> {
    /// What it is called in the module, whether or not the import says.
    pub name: Cow<'a, str>,
    pub node: Node<'a>,
}

impl<'a> Import<'a> {
    fn of(node: Node<'a>) -> Option<Self> {
        let name = match node.name() {
            Some(alias) => alias.into(),
            None => infer_name(&node.module_uri()?.string_value()?)?.into(),
        };
        Some(Self { name, node })
    }

    /// The one module this names, which a pattern does not.
    pub(super) fn single(&self, analysis: &Analysis<'a>) -> Option<Node<'a>> {
        analysis.import_target(self.node)
    }
}

/// What an import that does not say is called after its URI.
pub fn infer_name(uri: &str) -> Option<String> {
    let name_of_file = |path: &str| {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        name.rsplit_once('.')
            .map_or(name, |(name, _)| name)
            .to_owned()
    };
    if split_scheme(uri).is_none() {
        return Some(name_of_file(uri));
    }
    let uri = Uri::parse(uri)?;
    if &*uri.scheme == "package" {
        return uri.decoded_fragment().map(|path| name_of_file(&path));
    }
    let path = uri.decoded_path();
    if uri.is_opaque() {
        // By convention `foo:org.example.bar:1.0` is `bar`.
        let name = path.rsplit_once(':').map_or(&*path, |(name, _)| name);
        return Some(name.rsplit('.').next().unwrap_or(name).to_owned());
    }
    Some(name_of_file(&path))
}

impl<'a> Analysis<'a> {
    /// The imports at the top of a module that have a name.
    pub fn imports(&self, module: Node<'a>) -> Rc<[Import<'a>]> {
        self.caches
            .imports
            .get_or(module, || module.imports().filter_map(Import::of).collect())
    }

    pub fn import_named(&self, module: Node<'a>, name: &str) -> Option<Import<'a>> {
        self.imports(module)
            .iter()
            .find(|import| import.name == name)
            .cloned()
    }

    /// The module that an import, or an `extends` or `amends` clause, names.
    pub fn import_target(&self, node: Node<'a>) -> Option<Node<'a>> {
        self.caches.targets.get_or(node, || {
            if node.is_glob() {
                return None;
            }
            self.locate(&node.module_uri()?.string_value()?, node)
                .map(File::module)
        })
    }

    /// The file that a URI in the module of `from` leads to.
    pub fn locate(&self, uri: &str, from: Node<'a>) -> Option<&'a File> {
        let place = self.workspace.locate(uri, self.file(from), self.project)?;
        self.workspace.module(&place)
    }

    /// What the pattern of an import matches, or `None` if it cannot be one.
    pub fn glob_matches(&self, node: Node<'a>) -> Option<Matches> {
        let pattern = node.module_uri()?.string_value()?;
        self.workspace
            .locate_all(&pattern, self.file(node), self.project)
    }

    /// The type of what an import gives a name to, or of an import expression.
    pub(super) fn import_type(&self, node: Node<'a>, substitution: &Substitution<'a>) -> Type<'a> {
        if !node.is_glob() {
            return self.import_target(node).map_or(Type::UNKNOWN, |module| {
                self.definition_type(module, substitution)
            });
        }
        let Some(matches) = self.glob_matches(node) else {
            return Type::UNKNOWN;
        };
        let modules = matches
            .places
            .iter()
            .filter_map(|place| self.workspace.module(place));
        let shared = (!matches.exceeded)
            .then(|| {
                modules
                    .map(File::module)
                    .reduce(|a, b| self.shared_supermodule(a, b))
            })
            .flatten()
            .filter(|module| *module != self.base.module_class);
        let ty = match shared {
            Some(module) => self.module_type(module, self.file(module).short_name()),
            None => Type::class(self.base.module_class),
        };
        Type::generic(self.base.mapping, vec![Type::class(self.base.string), ty])
    }

    /// The nearest module both have the class of, or else the class of every module.
    fn shared_supermodule(&self, a: Node<'a>, b: Node<'a>) -> Node<'a> {
        if a == self.base.module_class {
            return a;
        }
        let of_a = self.with_supermodules(self.module_class_owner(a));
        let of_b = self.with_supermodules(self.module_class_owner(b));
        of_a.into_iter()
            .find(|module| of_b.contains(module))
            .unwrap_or(self.base.module_class)
    }

    /// The module that a module amends or extends.
    pub fn supermodule(&self, module: Node<'a>) -> Option<Node<'a>> {
        self.import_target(module.extends_or_amends()?)
    }

    /// A module and those it is made from. One that leads back to itself is there once.
    pub fn with_supermodules(&self, module: Node<'a>) -> Vec<Node<'a>> {
        let mut modules = vec![module];
        while let Some(next) = self.supermodule(modules[modules.len() - 1])
            && !modules.contains(&next)
        {
            modules.push(next);
        }
        modules
    }

    /// The module whose class a module is an object of: the first that amends no other.
    pub(super) fn module_class_owner(&self, module: Node<'a>) -> Node<'a> {
        let modules = self.with_supermodules(module);
        let owner = modules.iter().find(|module| !module.is_amends());
        // Without one, an `amends` leads nowhere or back.
        owner.or(modules.last()).copied().unwrap_or(module)
    }
}

#[cfg(test)]
mod tests {
    use super::infer_name;

    #[test]
    fn imports_are_named_after_their_uri() {
        for (uri, name) in [
            ("foo.pkl", "foo"),
            ("../foo/bar.baz.pkl", "bar.baz"),
            ("@k8s/api/core/v1/Pod.pkl", "Pod"),
            ("pkl:base", "base"),
            ("foo:org.example.bar:1.0", "bar"),
            ("https://example.com/a/b.pkl?c", "b"),
            ("package://example.com/foo@1.0.0#/bar/baz.pkl", "baz"),
            ("modulepath:/foo%20bar.pkl", "foo bar"),
        ] {
            assert_eq!(infer_name(uri).as_deref(), Some(name), "{uri}");
        }
        assert_eq!(infer_name("package://example.com/foo@1.0.0"), None);
    }
}
