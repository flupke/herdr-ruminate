use crate::{LoadedDocument, SourceViewer};
use review_explore::{Comparison, SourceSide};
use review_repository::{diff::parse_file_diff, repository::Snapshot};
use std::sync::Arc;

impl SourceViewer {
    pub(super) fn restored_comparison_document(
        &self,
        comparison: &Comparison,
        index: usize,
    ) -> eyre::Result<LoadedDocument> {
        let file = &comparison.files[index];
        let snapshot = Snapshot {
            identity: comparison
                .base
                .clone()
                .ok_or_else(|| eyre::eyre!("Comparison base is unavailable"))?,
            files: vec![file.clone()],
        };
        let repository = comparison.checkpoint_repository(&self.repository_root)?;
        let diff = match comparison
            .diffs
            .get(index)
            .filter(|patch| !patch.is_empty())
        {
            Some(patch) => patch.clone(),
            None => repository.diff(&snapshot, file)?,
        };
        let read = |path: &Option<review_repository::repository::RepoPath>, side| {
            comparison.saved_file(&repository, side, path.as_ref()?)
        };
        let loaded = Arc::new(ui_events::DiffContentLoaded {
            review_checkpoint: comparison.checkpoint.clone(),
            path: file.review_path().display(),
            rows: parse_file_diff(&diff, file),
            old_content: read(&file.old_path, SourceSide::Old),
            new_content: read(&file.new_path, SourceSide::New),
            hunks: review_hunks::FileHunks::default(),
            group: ui_events::DiffGroup::of_comparison(comparison),
        });
        Ok(self.comparison_content_document(file, loaded))
    }
}
