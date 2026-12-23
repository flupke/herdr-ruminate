use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use component_core::{ApplicationEventSender, EventEnvelope};
use review_lsp::SourceLocation;
use review_repository::diff::parse_file_diff;
use review_repository::repository::{Repository, Snapshot};
use review_source::ReviewCheckpoint;
use review_state::ReviewTracker;
use review_ui::{DocumentLoad, SourceLoadMode};
use ui_events::{
    DiffContentLoadFailed, DiffContentLoaded, DiffGroup, SourceContentLoadFailed,
    SourceContentLoaded,
};

pub(super) type Snapshots = tokio::sync::watch::Sender<Option<Arc<Snapshot>>>;

#[derive(Debug)]
pub(super) enum Command {
    Load(DocumentLoad),
    Quit,
}

pub(super) struct DocumentWorker {
    pub(super) repository: Repository,
    pub(super) tracker: Arc<ReviewTracker>,
    pub(super) snapshot: tokio::sync::watch::Receiver<Option<Arc<Snapshot>>>,
}

impl DocumentWorker {
    pub(super) fn run(&mut self, commands: &Receiver<Command>, messages: &ApplicationEventSender) {
        while let Ok(command) = commands.recv() {
            match command {
                Command::Load(load) => self.load(messages, load),
                Command::Quit => return,
            }
        }
    }

    fn load(&self, messages: &ApplicationEventSender, load: DocumentLoad) {
        match load {
            DocumentLoad::Diff {
                review_checkpoint,
                path,
            } => self.load_diff(messages, review_checkpoint, path),
            DocumentLoad::Diffs {
                review_checkpoint,
                paths,
            } => {
                for path in paths {
                    self.load_diff(messages, review_checkpoint.clone(), path);
                }
            }
            DocumentLoad::Source {
                snapshot_id,
                location,
                mode,
            } => self.load_source(messages, snapshot_id, location, mode),
        }
    }

    fn load_source(
        &self,
        messages: &ApplicationEventSender,
        snapshot_id: String,
        location: SourceLocation,
        mode: SourceLoadMode,
    ) {
        let snapshot = self.snapshot.borrow().clone();
        let frozen_content = if mode == SourceLoadMode::ThreadPeek {
            Ok(None)
        } else {
            FrozenSourceLoader {
                repository_root: self.repository.root(),
                tracker: &self.tracker,
                snapshot: snapshot.as_deref(),
            }
            .load(&snapshot_id, &location)
        };
        let content = match frozen_content {
            Ok(Some(content)) => Ok(content),
            Ok(None) => std::fs::read(&location.path)
                .map_err(|error| format!("could not read {}: {error}", location.path.display())),
            Err(error) => Err(format!(
                "could not read frozen source {}: {error}",
                location.path.display()
            )),
        };
        let event = match content {
            Err(message) => EventEnvelope::new(SourceContentLoadFailed {
                snapshot_id: snapshot_id.clone(),
                message,
            }),
            Ok(content) => EventEnvelope::new(SourceContentLoaded {
                snapshot_id,
                location,
                content,
                mode,
            }),
        };
        let _ = messages.send_envelope(event);
    }

    fn load_diff(
        &self,
        messages: &ApplicationEventSender,
        review_checkpoint: ReviewCheckpoint,
        path: String,
    ) {
        let Some(snapshot) = self.snapshot.borrow().clone() else {
            return;
        };
        if !snapshot.identity.is_at(&review_checkpoint) {
            return;
        }
        let result = snapshot
            .files
            .iter()
            .find(|file| file.review_path().display() == path)
            .ok_or_else(|| eyre::eyre!("the selected file is no longer in the current change"))
            .and_then(|file| {
                let diff = self.tracker.diff(&snapshot, file)?;
                let rows = parse_file_diff(&diff.unified, file);
                Ok((rows, diff))
            });
        let event = match result {
            Ok((rows, diff)) => EventEnvelope::new(DiffContentLoaded {
                review_checkpoint,
                path,
                rows,
                old_content: diff.old_content,
                new_content: diff.new_content,
                hunks: diff.hunks,
                group: snapshot
                    .identity
                    .group()
                    .map(|group| DiffGroup::new(group, diff.line_commits.unwrap_or_default())),
            }),
            Err(_) => EventEnvelope::new(DiffContentLoadFailed {
                review_checkpoint,
                path,
            }),
        };
        let _ = messages.send_envelope(event);
    }
}

struct FrozenSourceLoader<'a> {
    repository_root: &'a Path,
    tracker: &'a ReviewTracker,
    snapshot: Option<&'a Snapshot>,
}

enum FrozenSourceSide {
    Old,
    New,
}

impl FrozenSourceLoader<'_> {
    fn load(&self, snapshot_id: &str, location: &SourceLocation) -> eyre::Result<Option<Vec<u8>>> {
        let snapshot = self
            .snapshot
            .filter(|snapshot| snapshot.identity.snapshot_id() == snapshot_id);
        let Some((snapshot, review_path)) =
            snapshot.zip(location.review_path(self.repository_root))
        else {
            return Ok(None);
        };
        let matching_file = snapshot.files.iter().find_map(|file| {
            let old_path_matches = file
                .old_path
                .as_ref()
                .is_some_and(|path| path.display() == review_path);
            let new_path_matches = file
                .new_path
                .as_ref()
                .is_some_and(|path| path.display() == review_path);
            if new_path_matches {
                Some((file, FrozenSourceSide::New))
            } else if old_path_matches {
                Some((file, FrozenSourceSide::Old))
            } else {
                None
            }
        });
        let Some((file, source_side)) = matching_file else {
            return Ok(None);
        };
        let diff = self.tracker.diff(snapshot, file)?;
        let content = match source_side {
            FrozenSourceSide::Old => diff.old_content.or(diff.new_content),
            FrozenSourceSide::New => diff.new_content.or(diff.old_content),
        }
        .ok_or_else(|| eyre::eyre!("the frozen review file has no text content"))?;
        Ok(Some(content))
    }
}
