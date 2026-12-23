use super::{Action, FileSummary, ReviewApplication, ReviewCheckpoint};
use ui_events::RepositoryChanged;

pub(super) fn publish_repository(
    application: &mut ReviewApplication,
    review_checkpoint: ReviewCheckpoint,
    description: String,
    files: Vec<FileSummary>,
) -> Vec<Action> {
    application.publish(RepositoryChanged {
        metadata: ui_events::RepositoryMetadata {
            display_id: "abcd1234".to_owned(),
            group: Vec::new(),
            description,
            issues: Vec::new(),
        },
        review_checkpoint,
        files,
    })
}
