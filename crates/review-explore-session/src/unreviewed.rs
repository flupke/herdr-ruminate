use eyre::WrapErr;
use review_explore_runner::Unreviewed;
use review_repository::repository::Snapshot;
use review_state::{ReviewStatus, ReviewTracker};

use crate::ExploreSession;
use crate::unreviewed_diffs::UnreviewedDiffs;

impl ExploreSession {
    pub(crate) fn unreviewed(&mut self) -> eyre::Result<Unreviewed> {
        self.diffs = None;
        let snapshot = self
            .repository
            .snapshot()
            .wrap_err("Explore could not write the unreviewed diffs")?;
        let (unreviewed, diffs) = self
            .write_unreviewed(&self.tracker, &snapshot)
            .wrap_err("Explore could not write the unreviewed diffs")?;
        self.diffs = Some(diffs);
        self.prompt_diverged = self.diverged_at(&snapshot);
        Ok(unreviewed)
    }

    pub(crate) fn write_unreviewed(
        &self,
        tracker: &ReviewTracker,
        snapshot: &Snapshot,
    ) -> eyre::Result<(Unreviewed, UnreviewedDiffs)> {
        let comparison = self.state.comparison.as_ref().filter(|comparison| {
            !comparison.checkpoint.matches(
                snapshot.identity.review_unit(),
                snapshot.identity.snapshot_id(),
            )
        });
        let captured = comparison.and_then(|comparison| comparison.snapshot());
        let snapshot = captured.as_ref().unwrap_or(snapshot);
        let states = tracker.statuses(snapshot)?;
        let open: Vec<_> = snapshot
            .files
            .iter()
            .zip(states)
            .filter(|(_, state)| state.status != ReviewStatus::Reviewed)
            .map(|(file, _)| file)
            .collect();
        let diffs = UnreviewedDiffs::write(tracker, snapshot, open.iter().copied())?;
        let unreviewed = Unreviewed {
            directory: diffs.directory().to_owned(),
            files: open.len(),
            index: diffs.index(),
            notice: captured.map(|_| {
                "The working copy changed since this round started. Use the numbered diffs at \
                 the review checkpoint for citations and marks. Marks apply only to files whose \
                 diff has stayed the same."
                    .into()
            }),
        };
        Ok((unreviewed, diffs))
    }
}
