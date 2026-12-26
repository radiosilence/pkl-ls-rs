//! What operators, `for` and `...` take.

use super::{Analysis, Type};
use crate::syntax::Node;

impl<'a> Analysis<'a> {
    /// What a `for` can go through.
    pub fn iterable(&self) -> Type<'a> {
        let base = &self.base;
        self.caches
            .iterable
            .get_or_init(|| {
                self.classes(&[
                    base.collection,
                    base.map,
                    base.dynamic,
                    base.listing,
                    base.mapping,
                    base.int_seq,
                    base.bytes,
                ])
            })
            .clone()
    }

    /// What can be added to something.
    pub fn addable(&self) -> Type<'a> {
        let base = &self.base;
        self.caches
            .addable
            .get_or_init(|| {
                self.classes(&[
                    base.string,
                    base.number,
                    base.duration,
                    base.data_size,
                    base.collection,
                    base.map,
                    base.bytes,
                ])
            })
            .clone()
    }

    /// What can be multiplied.
    pub fn multipliable(&self) -> Type<'a> {
        let base = &self.base;
        self.caches
            .multipliable
            .get_or_init(|| self.classes(&[base.number, base.duration, base.data_size]))
            .clone()
    }

    /// What `x[y]` takes for `x`.
    pub fn subscriptable(&self) -> Type<'a> {
        let base = &self.base;
        self.caches
            .subscriptable
            .get_or_init(|| {
                let mut classes = vec![
                    base.string,
                    base.collection,
                    base.map,
                    base.listing,
                    base.mapping,
                    base.dynamic,
                    base.bytes,
                ];
                classes.extend(self.reference_class());
                self.classes(&classes)
            })
            .clone()
    }

    /// What `...` takes in an object of some class.
    pub fn spreadable(&self, object: &Type<'a>) -> Type<'a> {
        let base = &self.base;
        if object.is(base.listing) {
            let element = object.argument(0);
            let mut types = vec![
                Type::generic(base.collection, vec![element.clone()]),
                Type::generic(base.listing, vec![element.clone()]),
                Type::class(base.dynamic),
            ];
            if self.is_subtype(&Type::class(base.int), &element) {
                types.extend([base.int_seq, base.bytes].map(Type::class));
            }
            self.union_of(types)
        } else if object.is(base.mapping) {
            let arguments = object.arguments().to_vec();
            self.union_of([
                Type::generic(base.map, arguments.clone()),
                Type::generic(base.mapping, arguments),
                Type::class(base.dynamic),
            ])
        } else if object.is(base.dynamic) {
            self.iterable()
        } else {
            // The names of a typed object's properties are only known from a dynamic one.
            Type::class(base.dynamic)
        }
    }

    fn classes(&self, classes: &[Node<'a>]) -> Type<'a> {
        self.union_of(classes.iter().map(|class| Type::class(*class)))
    }
}
