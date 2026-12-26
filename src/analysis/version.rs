//! Which version of Pkl a module is written for.

use super::Analysis;
use crate::{syntax::Node, workspace::Version};

impl<'a> Analysis<'a> {
    /// The version that a module, or the nearest it is made from, says it needs, or else that of
    /// the standard library.
    pub fn pkl_version(&self, module: Node<'a>) -> Version {
        self.with_supermodules(module)
            .into_iter()
            .chain([self.base.module])
            .find_map(|module| self.min_pkl_version(module))
            // The standard library is being edited. It is for the version that is to come.
            .unwrap_or(Version::new(u32::MAX, 0))
    }

    /// The `minPklVersion` in a module's `@ModuleInfo`.
    fn min_pkl_version(&self, module: Node<'a>) -> Option<Version> {
        let is_info = |annotation: &Node<'a>| {
            let definition = annotation
                .type_child()
                .and_then(|ty| self.type_definition(ty));
            definition == Some(self.base.module_info)
        };
        let info = module.annotations().find(is_info)?;
        let version = info
            .object_body()?
            .properties()
            .find(|property| property.name() == Some("minPklVersion"))?;
        Version::parse(&version.value()?.string_value()?)
    }
}
