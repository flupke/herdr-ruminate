use super::worker::Worker;
use component_core::ApplicationEventSender;
use review_repository::repository::ChangedFile;
use review_source::ReviewCheckpoint;
use ui_events::ReviewStateSaved;

impl Worker {
    pub(super) fn unreview_all(
        &mut self,
        checkpoint: &ReviewCheckpoint,
        messages: &ApplicationEventSender,
    ) {
        let result = self.clear_review_marks(checkpoint);
        if self.is_stopping() {
            return;
        }
        self.poll(messages);
        self.announce_review_states(messages, |_| true);
        let toast = match result {
            Ok(()) => ui_events::ToastRequested {
                text: "All files set to unreviewed.".into(),
                kind: toasts::ToastKind::Info,
            },
            Err(error) => ui_events::ToastRequested {
                text: format!("Could not reset file review marks: {error}"),
                kind: toasts::ToastKind::Error,
            },
        };
        let _ = messages.send(toast);
    }

    pub(super) fn announce_review_states(
        &self,
        messages: &ApplicationEventSender,
        chosen: impl Fn(&ChangedFile) -> bool,
    ) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        for file in snapshot.files.iter().filter(|file| chosen(file)) {
            let _ = messages.send(ReviewStateSaved {
                review_checkpoint: snapshot.identity.review_checkpoint(),
                path: file.review_path().display(),
                result: self.tracker.status(snapshot, file).map_err(|_| ()),
            });
        }
    }

    pub(super) fn clear_review_marks(&self, checkpoint: &ReviewCheckpoint) -> eyre::Result<()> {
        let current = self.mark_writer.current_identity()?;
        eyre::ensure!(
            current.is_at(checkpoint),
            "The comparison changed; retry rU after refresh"
        );
        self.cancel_auto_review();
        self.mark_writer.unreview_all(&current)
    }
}

#[cfg(test)]
mod tests;
