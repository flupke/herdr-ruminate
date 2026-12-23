use std::cell::Ref;
use std::ops::RangeInclusive;

use review_drafts::{DraftId, Drafts, OpenDraft};
use review_threads::{DraftTarget, ThreadId};

use super::{Comments, EditorSite};
use crate::LoadedDocument;
use crate::comment_layout::draft_rows;

impl Comments {
    pub(crate) fn drafts(&self) -> Ref<'_, Drafts> {
        self.drafts.borrow()
    }

    pub(crate) fn focused(&self) -> Option<Ref<'_, OpenDraft>> {
        let id = self.focus?;
        Ref::filter_map(self.drafts.borrow(), |drafts| drafts.get(id)).ok()
    }

    pub(crate) fn focused_id(&self) -> Option<DraftId> {
        self.focus
            .filter(|id| self.drafts.borrow().get(*id).is_some())
    }

    fn in_books<'a>(
        &'a self,
        drafts: &'a Drafts,
    ) -> impl Iterator<Item = (DraftId, &'a OpenDraft)> + 'a {
        self.books
            .loaded()
            .iter()
            .flat_map(move |book| drafts.in_review(&book.review_unit))
    }

    fn parked<'a>(
        &'a self,
        drafts: &'a Drafts,
    ) -> impl Iterator<Item = (DraftId, &'a OpenDraft)> + 'a {
        self.in_books(drafts)
            .filter(move |(id, _)| Some(*id) != self.focus)
    }

    pub(crate) fn parked_file_drafts<'a>(
        &'a self,
        drafts: &'a Drafts,
    ) -> impl Iterator<Item = (DraftId, &'a OpenDraft)> + 'a {
        self.parked(drafts)
            .filter(|(_, open)| open.draft().is_new_thread())
    }

    pub(crate) fn parked_reply<'a>(
        &'a self,
        drafts: &'a Drafts,
        thread: &ThreadId,
    ) -> Option<(DraftId, &'a OpenDraft)> {
        self.parked(drafts)
            .find(|(_, open)| !open.draft().is_new_thread() && open.draft().thread_id() == thread)
    }

    pub(super) fn draft_paths(&self) -> Vec<String> {
        let drafts = self.drafts.borrow();
        self.in_books(&drafts)
            .filter_map(|(_, open)| match &open.draft().target {
                DraftTarget::File(path) => Some(path.clone()),
                DraftTarget::Thread(_) => None,
            })
            .collect()
    }

    pub(super) fn file_draft_at(
        &self,
        file: &LoadedDocument,
        rows: &RangeInclusive<usize>,
    ) -> Option<DraftId> {
        let drafts = self.drafts.borrow();
        self.in_books(&drafts)
            .filter(|(_, open)| open.draft().is_new_thread())
            .filter(|(_, open)| self.matches_path(file, open.draft().path()))
            .find(|(_, open)| {
                draft_rows(open.draft(), file).is_some_and(|anchored| {
                    anchored.start() <= rows.end() && rows.start() <= anchored.end()
                })
            })
            .map(|(id, _)| id)
    }

    pub(crate) fn park_editor(&mut self) {
        if let Some(id) = self.focus.take() {
            self.drafts.borrow_mut().park(id);
        }
    }

    pub(crate) fn park_editor_outside(&mut self, path: &str) {
        if self
            .focused()
            .is_some_and(|open| !self.is_current_path(open.draft().path(), path))
        {
            self.park_editor();
        }
    }

    pub(super) fn activate(&mut self, id: DraftId) {
        if self.focus == Some(id) {
            return;
        }
        self.park_editor();
        let drafts = self.drafts.borrow();
        let shown = self.in_books(&drafts).any(|(shown, _)| shown == id);
        drop(drafts);
        self.focus = shown.then_some(id);
    }

    pub(crate) fn enter_conversations(&mut self) {
        self.site = EditorSite::Conversation {
            file_focus: self.focused_id(),
        };
        self.park_editor();
    }

    pub(crate) fn leave_conversations(&mut self) {
        self.park_editor();
        if let EditorSite::Conversation {
            file_focus: Some(id),
        } = std::mem::replace(&mut self.site, EditorSite::File)
        {
            self.activate(id);
        }
    }

    pub(crate) fn restore_thread_editor(&mut self, thread: &ThreadId) {
        let id = self
            .books
            .owner(thread)
            .and_then(|book| self.drafts.borrow().for_thread(&book.review_unit, thread));
        match id {
            Some(id) => self.activate(id),
            None => self.park_editor(),
        }
    }
}
