use std::collections::HashMap;

use super::{MarkRecords, ReviewDiff};
use review_repository::repository::{RepoPath, SnapshotIdentity};

const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Default)]
pub(super) struct DiffCache {
    snapshot: Option<SnapshotIdentity>,
    files: HashMap<RepoPath, CachedDiff>,
    bytes: usize,
}

#[derive(Debug)]
struct CachedDiff {
    records: MarkRecords,
    diff: ReviewDiff,
}

impl DiffCache {
    pub(super) fn get(
        &mut self,
        snapshot: &SnapshotIdentity,
        path: &RepoPath,
        records: &MarkRecords,
    ) -> Option<ReviewDiff> {
        if self.snapshot.as_ref() != Some(snapshot) {
            self.files.clear();
            self.bytes = 0;
            self.snapshot = Some(snapshot.clone());
        }
        self.files
            .get(path)
            .filter(|cached| &cached.records == records)
            .map(|cached| cached.diff.clone())
    }

    pub(super) fn insert(
        &mut self,
        snapshot: &SnapshotIdentity,
        path: RepoPath,
        records: MarkRecords,
        diff: &ReviewDiff,
    ) {
        if self.snapshot.as_ref() != Some(snapshot) {
            return;
        }
        if let Some(previous) = self.files.remove(&path) {
            self.bytes -= previous.diff.byte_len();
        }
        let bytes = diff.byte_len();
        if bytes > MAX_BYTES {
            return;
        }
        if self.bytes + bytes > MAX_BYTES {
            self.files.clear();
            self.bytes = 0;
        }
        self.bytes += bytes;
        self.files.insert(
            path,
            CachedDiff {
                records,
                diff: diff.clone(),
            },
        );
    }
}

impl ReviewDiff {
    fn byte_len(&self) -> usize {
        self.unified.len()
            + self.old_content.as_ref().map_or(0, Vec::len)
            + self.new_content.as_ref().map_or(0, Vec::len)
    }
}
