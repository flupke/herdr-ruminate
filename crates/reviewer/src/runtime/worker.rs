use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use component_core::ApplicationEventSender;
use linear_issues::{LinearIssue, LinearSettings};
use review_explore_page::{PageCommand, Recovery};
use review_explore_session::{self as explore_session, ExploreSession};
use review_hunks::HunkMark;
use review_repository::repository::{
    ChangedFile, CommitRange, Repository, RevisionEdit, Snapshot, SnapshotIdentity,
};
use review_significance::JevClassifier;
use review_source::ReviewCheckpoint;
use review_state::ReviewTracker;
use review_store::ReviewStore;
use review_types::MarkAuthor;
use review_ui::RepositoryAction;
use ui_events::{
    FileSummary, RepositoryChanged, RepositoryRefreshFinished, ReviewStateSaved,
    RevisionCandidatesLoaded, RevisionEditFailed, RevisionHistoryLoadId, RevisionHistoryLoaded,
    RevisionProgressLoaded,
};

use super::auto_review;
use super::revision_progress::HistoryProgress;

#[derive(Debug)]
pub(super) struct MarkWriter {
    repository: Repository,
    tracker: ReviewTracker,
}

impl MarkWriter {
    pub(super) fn new(repository: &Repository, store: &ReviewStore) -> Self {
        let uncancelled = repository.without_cancellation();
        Self {
            tracker: ReviewTracker::new(uncancelled.clone(), store.clone()),
            repository: uncancelled,
        }
    }

    pub(super) fn current_identity(&self) -> review_repository::Result<SnapshotIdentity> {
        self.repository.current_identity()
    }

    fn mark(&self, snapshot: &Snapshot, file: &ChangedFile) -> eyre::Result<()> {
        self.tracker.mark(snapshot, file, &MarkAuthor::Reviewer)
    }

    fn unreview(&self, snapshot: &Snapshot, file: &ChangedFile) -> eyre::Result<()> {
        self.tracker.unreview(snapshot, file)
    }

    pub(super) fn unreview_all(&self, identity: &SnapshotIdentity) -> eyre::Result<()> {
        self.tracker.unreview_all(identity)
    }

    fn mark_hunk(
        &self,
        snapshot: &Snapshot,
        file: &ChangedFile,
        mark: &HunkMark,
    ) -> eyre::Result<()> {
        self.tracker
            .mark_hunk(snapshot, file, mark, &MarkAuthor::Reviewer)?;
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct Worker {
    pub(super) repository: Repository,
    pub(super) tracker: Arc<ReviewTracker>,
    pub(super) mark_writer: MarkWriter,
    pub(super) store: ReviewStore,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) commands: Sender<WorkerCommand>,
    pub(super) explore: ExploreSession,
    pub(super) jev: JevClassifier,
    pub(super) linear: Option<LinearSettings>,
    pub(super) auto_review: Option<Arc<AtomicBool>>,
    pub(super) held_kickoff: Option<review_explore::TurnRequest>,
    pub(super) snapshots: super::document::Snapshots,
    pub(super) revision_progress: HistoryProgress,
    pub(super) stopping: Arc<AtomicBool>,
    pub(super) explore_turn_in_flight: Arc<AtomicBool>,
}

#[derive(Debug)]
pub(super) enum WorkerCommand {
    Explore(explore_session::Input),
    Repository(RepositoryAction),
    Poll(Arc<AtomicBool>),
    AutoReviewFinished(Box<auto_review::AutoReview>),
    RevisionProgress,
    #[cfg(test)]
    Hold(crossbeam_channel::Receiver<()>),
    Quit,
}

impl Worker {
    pub(super) fn run(
        &mut self,
        commands: &Receiver<WorkerCommand>,
        messages: &ApplicationEventSender,
    ) {
        let mut next = None;
        while let Some(mut command) = next.take().or_else(|| commands.recv().ok()) {
            if let WorkerCommand::Explore(explore_session::Input::Command(
                review_explore::Command::SaveView(view),
            )) = &mut command
            {
                for _ in 0..64 {
                    match commands.try_recv() {
                        Ok(WorkerCommand::Explore(explore_session::Input::Command(
                            review_explore::Command::SaveView(new),
                        ))) if new.instance == view.instance => {
                            *view = new;
                        }
                        Ok(command) => {
                            next = Some(command);
                            break;
                        }
                        Err(_) => break,
                    }
                }
            }
            if !self.handle_command(command, messages) {
                return;
            }
        }
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    fn handle_command(
        &mut self,
        command: WorkerCommand,
        messages: &ApplicationEventSender,
    ) -> bool {
        match command {
            WorkerCommand::Quit => return false,
            #[cfg(test)]
            WorkerCommand::Hold(release) => {
                let _ = release.recv();
                return true;
            }
            command if self.is_stopping() => {
                self.handle_while_stopping(command);
            }
            WorkerCommand::Poll(queued) => {
                queued.store(false, Ordering::Release);
                let _ = self.poll(messages);
                let _ = messages.send(RepositoryRefreshFinished);
            }
            WorkerCommand::Repository(action) => self.handle_repository_action(action, messages),
            WorkerCommand::AutoReviewFinished(review) => self.finish_auto_review(&review, messages),
            WorkerCommand::RevisionProgress => self.next_revision_progress(messages),
            WorkerCommand::Explore(input) => self.handle_explore(input, messages),
        }
        self.explore_turn_in_flight
            .store(self.explore.turn_in_flight(), Ordering::Release);
        true
    }

    fn handle_while_stopping(&mut self, command: WorkerCommand) {
        self.cancel_auto_review();
        match command {
            WorkerCommand::Repository(RepositoryAction::SetReviewed {
                review_checkpoint,
                path,
                reviewed,
            }) => {
                let _ = self.save_reviewed(&review_checkpoint, &path, reviewed);
            }
            WorkerCommand::Repository(RepositoryAction::SetHunkReviewed {
                review_checkpoint,
                path,
                mark,
            }) => {
                let _ = self.save_hunk_reviewed(&review_checkpoint, &path, &mark);
            }
            WorkerCommand::Repository(RepositoryAction::UnreviewAll(checkpoint)) => {
                let _ = self.clear_review_marks(&checkpoint);
            }
            WorkerCommand::Poll(_)
            | WorkerCommand::AutoReviewFinished(_)
            | WorkerCommand::RevisionProgress
            | WorkerCommand::Explore(_)
            | WorkerCommand::Quit
            | WorkerCommand::Repository(
                RepositoryAction::LoadRevisionCandidates(_)
                | RepositoryAction::LoadRevisionHistory { .. }
                | RepositoryAction::EditRevision { .. }
                | RepositoryAction::ReviewCommits(_)
                | RepositoryAction::AutoReview(_),
            ) => {}
            #[cfg(test)]
            WorkerCommand::Hold(_) => {}
        }
    }

    fn handle_explore(&mut self, input: explore_session::Input, messages: &ApplicationEventSender) {
        let ran = self.explore.runs_round();
        self.route_explore(input, messages);
        if ran && !self.explore.runs_round() {
            self.marks_changed();
        }
    }

    fn route_explore(&mut self, input: explore_session::Input, messages: &ApplicationEventSender) {
        match input {
            explore_session::Input::Command(review_explore::Command::Turn(request))
                if request.answer.is_none() =>
            {
                self.start_round(*request, messages);
            }
            explore_session::Input::Page {
                command: PageCommand::Start { choices, start },
                reply,
            } => {
                self.explore.start_from_page(choices, &start, reply);
            }
            explore_session::Input::FreshAgent(input) => {
                if let Some(kickoff) = self.explore.fresh_agent(input) {
                    self.start_round(kickoff, messages);
                }
            }
            explore_session::Input::Page {
                command: PageCommand::Recover(recovery),
                reply,
            } => {
                let drops_kickoff = matches!(recovery, Recovery::Stop(_) | Recovery::Reset { .. });
                if self.explore.recover_from_page(recovery, reply) && drops_kickoff {
                    self.held_kickoff = None;
                }
            }
            input => {
                if matches!(
                    input,
                    explore_session::Input::Command(
                        review_explore::Command::Reset | review_explore::Command::Cancel
                    )
                ) {
                    self.held_kickoff = None;
                }
                self.explore.handle(input);
            }
        }
    }

    fn marks_changed(&mut self) {
        if self.is_stopping() {
            return;
        }
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        if let Ok(states) = self.tracker.statuses(snapshot) {
            self.explore.marks_changed(snapshot, &states);
        }
    }

    fn handle_repository_action(
        &mut self,
        action: RepositoryAction,
        messages: &ApplicationEventSender,
    ) {
        match action {
            RepositoryAction::LoadRevisionCandidates(direction) => {
                let result = self
                    .repository
                    .revision_candidates(direction)
                    .map_err(|error| error.to_string());
                let _ = messages.send(RevisionCandidatesLoaded { direction, result });
            }
            RepositoryAction::LoadRevisionHistory { load_id } => {
                self.load_revision_history(load_id, messages);
            }
            RepositoryAction::EditRevision { change_id } => {
                let moved = self.repository.edit_revision(&change_id);
                self.show_commits(messages, moved, None);
            }
            RepositoryAction::ReviewCommits(range) => {
                let moved = self.repository.edit_range(&range);
                self.show_commits(messages, moved, Some(&range));
            }
            RepositoryAction::SetReviewed {
                review_checkpoint,
                path,
                reviewed,
            } => {
                self.cancel_auto_review();
                self.set_reviewed(messages, &review_checkpoint, path, reviewed);
                self.marks_changed();
            }
            RepositoryAction::SetHunkReviewed {
                review_checkpoint,
                path,
                mark,
            } => {
                self.cancel_auto_review();
                self.set_hunk_reviewed(messages, &review_checkpoint, path, &mark);
                self.marks_changed();
            }
            RepositoryAction::AutoReview(checkpoint) => {
                self.start_auto_review(&checkpoint, messages);
            }
            RepositoryAction::UnreviewAll(checkpoint) => self.unreview_all(&checkpoint, messages),
        }
    }

    fn load_revision_history(
        &mut self,
        load_id: RevisionHistoryLoadId,
        messages: &ApplicationEventSender,
    ) {
        let result = self
            .repository
            .revision_history()
            .map_err(|error| error.to_string());
        let started = result.as_ref().ok().map(|lines| {
            self.revision_progress
                .start(load_id, lines, &self.store, &|change, commit| {
                    self.tracker
                        .would_take_marks(change.review_unit(), commit.as_str())
                })
        });
        let _ = messages.send(RevisionHistoryLoaded { load_id, result });
        let Some(started) = started else {
            return;
        };
        for (change_id, progress) in started.known {
            let _ = messages.send(RevisionProgressLoaded {
                load_id,
                change_id,
                progress: Ok(progress),
            });
        }
        if started.queue {
            let _ = self.commands.send(WorkerCommand::RevisionProgress);
        }
    }

    fn next_revision_progress(&mut self, messages: &ApplicationEventSender) {
        let Some((load_id, change_id)) = self.revision_progress.next() else {
            return;
        };
        let progress = self.revision_progress.compute(
            &self.repository,
            &self.tracker,
            &self.store,
            &change_id,
        );
        let _ = messages.send(RevisionProgressLoaded {
            load_id,
            change_id,
            progress,
        });
        if self.revision_progress.queue() {
            let _ = self.commands.send(WorkerCommand::RevisionProgress);
        }
    }

    fn show_commits(
        &mut self,
        messages: &ApplicationEventSender,
        moved: review_repository::Result<RevisionEdit>,
        range: Option<&CommitRange>,
    ) {
        let failure = match moved.map(|edit| edit.refusal()) {
            Ok(None) => match self.store.save_commit_range(self.repository.root(), range) {
                Ok(()) if self.poll(messages) => return,
                Ok(()) => "could not load the selected revision".to_owned(),
                Err(error) => error.to_string(),
            },
            Ok(Some(refusal)) => refusal,
            Err(error) => error.to_string(),
        };
        let _ = messages.send(RevisionEditFailed {
            message: Some(failure),
        });
    }

    pub(super) fn poll(&mut self, messages: &ApplicationEventSender) -> bool {
        match self.refresh_repository(messages) {
            Ok(()) => true,
            Err(error) => {
                let _ = messages.send(ui_events::ToastRequested {
                    text: format!("Could not refresh the review: {error}"),
                    kind: toasts::ToastKind::Error,
                });
                false
            }
        }
    }

    fn refresh_repository(&mut self, messages: &ApplicationEventSender) -> eyre::Result<()> {
        let snapshot = self.read_reviewed_commits()?;
        let states = self.tracker.statuses(&snapshot)?;
        let files = snapshot
            .files
            .iter()
            .zip(&states)
            .map(|(file, state)| FileSummary::from_review_state(file, *state))
            .collect();
        if self
            .snapshot
            .as_ref()
            .is_some_and(|previous| !previous.identity.same_snapshot(&snapshot.identity))
        {
            self.cancel_auto_review();
        }
        self.snapshots
            .send_replace(Some(Arc::new(snapshot.clone())));
        let issues = self.linear_issues(&snapshot.identity);
        let _ = messages.send(RepositoryChanged {
            review_checkpoint: snapshot.identity.review_checkpoint(),
            metadata: ui_events::RepositoryMetadata {
                description: snapshot.identity.description().to_owned(),
                display_id: snapshot.identity.display_id().to_owned(),
                group: snapshot
                    .identity
                    .group()
                    .map(|_| snapshot.identity.review_units().cloned().collect())
                    .unwrap_or_default(),
                issues: issues.clone(),
            },
            files,
        });
        let review_unit = snapshot.identity.review_unit().clone();
        self.explore.marks_changed(&snapshot, &states);
        self.explore.name_review(&snapshot.identity, issues);
        self.explore
            .checkpoint_changed(&review_unit, snapshot.identity.range());
        self.snapshot = Some(snapshot);
        Ok(())
    }

    fn read_reviewed_commits(&self) -> eyre::Result<Snapshot> {
        let root = self.repository.root();
        let range = self.store.commit_range(root)?;
        self.repository.set_range(range.clone());
        let snapshot = self.repository.snapshot()?;
        if let Some(range) = range
            && self.repository.range().is_none()
        {
            self.store.close_commit_range(root, &range)?;
        }
        Ok(snapshot)
    }

    fn linear_issues(&self, identity: &SnapshotIdentity) -> Vec<LinearIssue> {
        self.linear.as_ref().map_or_else(Vec::new, |linear| {
            linear.issues(
                identity
                    .commits()
                    .iter()
                    .rev()
                    .filter_map(SnapshotIdentity::change_description)
                    .chain(identity.names().iter().map(String::as_str)),
            )
        })
    }

    fn set_hunk_reviewed(
        &self,
        messages: &ApplicationEventSender,
        review_checkpoint: &ReviewCheckpoint,
        path: String,
        mark: &HunkMark,
    ) {
        let saved = self.save_hunk_reviewed(review_checkpoint, &path, mark);
        self.finish_mark(messages, review_checkpoint, path, "hunk", saved);
    }

    fn save_hunk_reviewed(
        &self,
        review_checkpoint: &ReviewCheckpoint,
        path: &str,
        mark: &HunkMark,
    ) -> eyre::Result<(&Snapshot, &ChangedFile)> {
        let (snapshot, file) = self.mark_target(review_checkpoint, path)?;
        self.mark_writer.mark_hunk(snapshot, file, mark)?;
        Ok((snapshot, file))
    }

    fn mark_target(
        &self,
        review_checkpoint: &ReviewCheckpoint,
        path: &str,
    ) -> eyre::Result<(&Snapshot, &ChangedFile)> {
        let snapshot = self
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.identity.is_at(review_checkpoint))
            .ok_or_else(|| eyre::eyre!("the change moved; wait for the next refresh"))?;
        let file = changed_file(snapshot, path)?;
        Ok((snapshot, file))
    }

    fn set_reviewed(
        &self,
        messages: &ApplicationEventSender,
        review_checkpoint: &ReviewCheckpoint,
        path: String,
        reviewed: bool,
    ) {
        let saved = self.save_reviewed(review_checkpoint, &path, reviewed);
        self.finish_mark(messages, review_checkpoint, path, "file", saved);
    }

    fn finish_mark(
        &self,
        messages: &ApplicationEventSender,
        review_checkpoint: &ReviewCheckpoint,
        path: String,
        target: &str,
        saved: eyre::Result<(&Snapshot, &ChangedFile)>,
    ) {
        if self.is_stopping() {
            return;
        }
        let result = saved.and_then(|(snapshot, file)| self.tracker.status(snapshot, file));
        if let Err(error) = &result {
            let _ = messages.send(ui_events::ToastRequested {
                text: format!("Could not change the {target} review mark: {error}"),
                kind: toasts::ToastKind::Error,
            });
        }
        let _ = messages.send(ReviewStateSaved {
            review_checkpoint: review_checkpoint.clone(),
            path,
            result: result.map_err(|_| ()),
        });
    }

    fn save_reviewed(
        &self,
        review_checkpoint: &ReviewCheckpoint,
        path: &str,
        reviewed: bool,
    ) -> eyre::Result<(&Snapshot, &ChangedFile)> {
        let (snapshot, file) = self.mark_target(review_checkpoint, path)?;
        if reviewed {
            self.mark_writer.mark(snapshot, file)?;
        } else {
            self.mark_writer.unreview(snapshot, file)?;
        }
        Ok((snapshot, file))
    }
}

fn changed_file<'a>(snapshot: &'a Snapshot, path: &str) -> eyre::Result<&'a ChangedFile> {
    snapshot
        .files
        .iter()
        .find(|file| file.review_path().display() == path)
        .ok_or_else(|| eyre::eyre!("the selected file is no longer in the current change"))
}

#[cfg(test)]
#[path = "worker.tests.rs"]
mod tests;
