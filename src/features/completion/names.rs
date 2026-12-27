//! Values that can be named in an expression, and the members of one.

use std::ops::ControlFlow;

use super::items::{Items, Rank};
use crate::{
    analysis::{Bindings, Lookup, Scope, Step, Type},
    syntax::Node,
};

impl<'a> Items<'_, 'a> {
    /// Adds what an expression can be where `position` is.
    pub fn add_names(&mut self, position: Node<'a>) {
        self.access = Some(position);
        let analysis = &self.request.analysis;
        let expected = analysis.expected_type(position, &Bindings::default());
        self.add_literals(&expected);
        self.add_lambdas(position, &expected);
        let base = &analysis.base;
        let unaliased = analysis.unaliased(&expected);
        // A class is a value too, but is seldom meant to be one.
        let includes_types = unaliased
            .alternatives()
            .into_iter()
            .filter_map(|ty| analysis.to_class(ty))
            .any(|ty| ty.is(base.class) || ty.is(base.type_alias));
        for is_property in [true, false] {
            let lookup = Lookup {
                is_property,
                includes_types,
                ..Lookup::default()
            };
            let _ = analysis.each_in_scope(position, None, &lookup, &mut |step| self.add(step));
        }
        self.add_expr_keywords();
    }

    /// Adds the members of what an access is to be of.
    pub fn add_members(&mut self, access: Node<'a>) {
        self.access = Some(access);
        let analysis = &self.request.analysis;
        let receiver = analysis.receiver_type(access, &Bindings::default());
        self.add_members_of(&analysis.non_null(&receiver));
    }

    fn add_members_of(&mut self, ty: &Type<'a>) {
        for is_property in [true, false] {
            let lookup = Lookup {
                is_property,
                ..Lookup::default()
            };
            let analysis = &self.request.analysis;
            let _ = analysis.each_member(ty, &lookup, &mut |step| self.add(step));
        }
    }

    fn add(&mut self, step: Step<'_, 'a>) -> ControlFlow<()> {
        if let Step::Element {
            name,
            element,
            bindings,
            scope,
        } = step
        {
            let rank = match scope {
                Scope::Base => Rank::Base,
                Scope::Lexical | Scope::Member => Rank::Near,
            };
            self.add_element(rank, name, &element, bindings);
        }
        ControlFlow::Continue(())
    }
}
