//! What takes a while to get. It goes on a list, and is there once it was delivered.

use std::collections::hash_map::Entry;

use super::{Element, Place, Reader, Source, Spec, Workspace};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Want {
    /// The text of a module.
    Module(Place),
    /// What is in a directory that an external reader has.
    Listing(Place),
    /// What an external reader can do.
    Reader(Reader),
}

/// What was wanted, or the news that it cannot be had.
#[derive(Clone, Debug)]
pub enum Delivery {
    Module(Place, Option<String>),
    Listing(Place, Vec<Element>),
    Reader(Reader, Result<Spec, String>),
}

/// How far getting something is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Progress {
    New,
    Requested,
    /// It takes long enough that nothing waits for it.
    Late,
    Failed,
}

impl Workspace {
    /// Notes that something is needed that is not here.
    pub(super) fn want(&self, want: Want) {
        let mut wanted = self.wanted.borrow_mut();
        let progress = match wanted.entry(want) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => *entry.insert(Progress::New),
        };
        if matches!(progress, Progress::New | Progress::Requested) {
            self.is_missing_one.set(true);
        }
    }

    /// Takes what is wanted and was not asked for yet.
    pub fn take_wanted(&self) -> Vec<Want> {
        let mut taken = Vec::new();
        for (want, progress) in self.wanted.borrow_mut().iter_mut() {
            if *progress == Progress::New {
                *progress = Progress::Requested;
                taken.push(want.clone());
            }
        }
        taken
    }

    /// Whether anything since the last time went without something that is on its way.
    pub fn take_missing(&self) -> bool {
        self.is_missing_one.take()
    }

    /// Has nothing wait for a module, which is still on its way.
    pub fn postpone(&mut self, place: Place) {
        let wanted = self.wanted.get_mut();
        wanted.insert(Want::Module(place), Progress::Late);
    }

    pub fn deliver(&mut self, delivery: Delivery) {
        let wanted = self.wanted.get_mut();
        match delivery {
            Delivery::Module(place, Some(text)) => {
                wanted.remove(&Want::Module(place.clone()));
                self.add(place, Source::parse(text), None);
            }
            Delivery::Module(place, None) => {
                wanted.insert(Want::Module(place), Progress::Failed);
            }
            Delivery::Listing(directory, elements) => {
                wanted.remove(&Want::Listing(directory.clone()));
                let children = elements.iter().filter_map(|it| it.place_in(&directory));
                let mut children: Vec<_> = children.collect();
                children.sort_unstable();
                self.listings.insert(directory, children);
            }
            Delivery::Reader(reader, spec) => {
                wanted.remove(&Want::Reader(reader.clone()));
                self.specs.insert(reader, spec);
            }
        }
    }

    /// Whether a module is on its way.
    pub fn is_pending(&self, place: &Place) -> bool {
        let wanted = self.wanted.borrow();
        let progress = wanted.get(&Want::Module(place.clone()));
        progress.is_some_and(|progress| *progress != Progress::Failed)
    }

    /// Whether what is in some directory of an external reader is on its way.
    pub(super) fn awaits_listing(&self) -> bool {
        let wanted = self.wanted.borrow();
        wanted.keys().any(|want| matches!(want, Want::Listing(_)))
    }

    /// Lets modules that could not be had be asked for again.
    pub fn retry_failed(&mut self) {
        self.wanted.get_mut().retain(|want, progress| {
            *progress != Progress::Failed || !matches!(want, Want::Module(_))
        });
    }

    /// Forgets all that external readers said, because there may be others now.
    pub fn forget_readers(&mut self) {
        self.listings.clear();
        self.specs.clear();
        let is_external = |place: &Place| matches!(place, Place::External { .. });
        self.wanted
            .get_mut()
            .retain(|want, _| matches!(want, Want::Module(place) if !is_external(place)));
        let read = self.by_place.get_mut().keys();
        for place in read
            .filter(|it| is_external(it))
            .cloned()
            .collect::<Vec<_>>()
        {
            self.refresh(&place);
        }
    }
}
