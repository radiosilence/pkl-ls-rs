//! The definitions in `pkl:base` that the language itself is about.

use rustc_hash::FxHashMap;

use crate::{
    syntax::{Kind, Node},
    workspace::{Place, Workspace},
};

macro_rules! base {
    ($($field:ident = $name:literal)*) => {
        pub struct Base<'a> {
            pub module: Node<'a>,
            $(pub $field: Node<'a>,)*
            /// The method `Map()`, which makes one.
            pub map_constructor: Node<'a>,
            /// `Any.getClass()`.
            pub get_class: Node<'a>,
        }

        impl<'a> Base<'a> {
            /// `None` if a definition is missing, as it can be while someone edits the module.
            fn of(module: Node<'a>) -> Option<Self> {
                let types: FxHashMap<_, _> = module
                    .children_of(Kind::is_type_def)
                    .filter_map(|definition| Some((definition.name()?, definition)))
                    .collect();
                let method = |owner: Node<'a>, name| {
                    owner.methods().find(|method| method.name() == Some(name))
                };
                Some(Self {
                    module,
                    $($field: *types.get($name)?,)*
                    map_constructor: method(module, "Map")?,
                    get_class: method(*types.get("Any")?, "getClass")?,
                })
            }
        }
    };
}

base! {
    any = "Any"
    null = "Null"
    non_null = "NonNull"
    boolean = "Boolean"
    number = "Number"
    int = "Int"
    uint8 = "UInt8"
    float = "Float"
    duration = "Duration"
    data_size = "DataSize"
    string = "String"
    regex = "Regex"
    bytes = "Bytes"
    list = "List"
    set = "Set"
    collection = "Collection"
    map = "Map"
    int_seq = "IntSeq"
    listing = "Listing"
    mapping = "Mapping"
    dynamic = "Dynamic"
    typed = "Typed"
    object = "Object"
    class = "Class"
    type_alias = "TypeAlias"
    module_class = "Module"
    annotation = "Annotation"
    deprecated = "Deprecated"
    module_info = "ModuleInfo"
    source_code = "SourceCode"
    function = "Function"
    function0 = "Function0"
    function1 = "Function1"
    function2 = "Function2"
    function3 = "Function3"
    function4 = "Function4"
    function5 = "Function5"
    mixin = "Mixin"
    var_args = "VarArgs"
    resource = "Resource"
    base_value_renderer = "BaseValueRenderer"
    comparable = "Comparable"
}

impl<'a> Base<'a> {
    /// The workspace's own `pkl:base` if it has a complete one, or else the one built in.
    pub(super) fn find(workspace: &'a Workspace) -> Self {
        [workspace.stdlib("base"), Place::Stdlib("base".into())]
            .iter()
            .find_map(|place| Self::of(workspace.module(place)?.module()))
            .expect("the standard library that is built in has every definition")
    }

    /// The class of functions with some number of parameters.
    pub fn function_class(&self, parameters: usize) -> Option<Node<'a>> {
        let classes = [
            self.function0,
            self.function1,
            self.function2,
            self.function3,
            self.function4,
            self.function5,
        ];
        classes.get(parameters).copied()
    }
}
