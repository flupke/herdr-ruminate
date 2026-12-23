use std::collections::HashMap;
use std::hash::Hash;

use review_types::ReviewUnit;

use crate::{MessageId, ReviewThread, ReviewThreads, ThreadCounts, ThreadId};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ThreadBooks {
    units: Vec<ReviewUnit>,
    loaded: Vec<ReviewThreads>,
}

impl ThreadBooks {
    pub fn show(&mut self, units: Vec<ReviewUnit>) {
        self.loaded.retain(|book| units.contains(&book.review_unit));
        self.units = units;
    }

    pub fn shows(&self, unit: &ReviewUnit) -> bool {
        self.units.contains(unit)
    }

    pub fn units(&self) -> &[ReviewUnit] {
        &self.units
    }

    pub fn load(&mut self, book: &ReviewThreads) {
        let place = |unit: &ReviewUnit| self.units.iter().position(|shown| shown == unit);
        let Some(position) = place(&book.review_unit) else {
            return;
        };
        let index = self
            .loaded
            .partition_point(|other| place(&other.review_unit) < Some(position));
        match self.loaded.get_mut(index) {
            Some(known) if known.review_unit == book.review_unit => known.clone_from(book),
            _ => self.loaded.insert(index, book.clone()),
        }
    }

    pub fn loaded(&self) -> &[ReviewThreads] {
        &self.loaded
    }

    pub fn newest(&self) -> Option<&ReviewThreads> {
        self.loaded
            .last()
            .filter(|book| Some(&book.review_unit) == self.units.last())
    }

    pub fn threads(&self) -> impl Iterator<Item = &ReviewThread> {
        self.loaded.iter().flat_map(ReviewThreads::threads)
    }

    pub fn thread(&self, id: &ThreadId) -> Option<&ReviewThread> {
        self.loaded.iter().find_map(|book| book.thread(id))
    }

    pub fn owner(&self, id: &ThreadId) -> Option<&ReviewThreads> {
        self.loaded.iter().find(|book| book.thread(id).is_some())
    }

    pub fn owner_of_message(&self, id: &MessageId) -> Option<&ReviewThreads> {
        self.loaded.iter().find(|book| book.message(id).is_some())
    }

    pub fn counts(&self) -> ThreadCounts {
        let mut counts = ThreadCounts::default();
        for book in &self.loaded {
            counts.include(book.counts());
        }
        counts
    }

    pub fn counts_by<K: Eq + Hash>(
        &self,
        key: impl Fn(&ReviewThread) -> K,
    ) -> HashMap<K, ThreadCounts> {
        let mut counts = HashMap::<K, ThreadCounts>::new();
        for thread in self.threads() {
            counts
                .entry(key(thread))
                .or_default()
                .include(thread.counts());
        }
        counts
    }
}

#[cfg(test)]
#[path = "books.tests.rs"]
mod tests;
