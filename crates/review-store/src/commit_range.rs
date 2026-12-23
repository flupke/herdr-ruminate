use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use review_repository::repository::CommitRange;

use crate::{Error, Result, ReviewStore, StateKey};

/// The ends of the group under review in one jj workspace, kept until the group closes.
impl ReviewStore {
    pub fn commit_range_path(&self, workspace_root: &Path) -> PathBuf {
        self.repository_dir.join(format!(
            "commit-range-{}.json",
            StateKey::hash(workspace_root.as_os_str().as_bytes()).0
        ))
    }

    pub fn commit_range(&self, workspace_root: &Path) -> Result<Option<CommitRange>> {
        Self::read_json(&self.commit_range_path(workspace_root), "read commit range")
    }

    pub fn save_commit_range(
        &self,
        workspace_root: &Path,
        range: Option<&CommitRange>,
    ) -> Result<()> {
        let path = self.commit_range_path(workspace_root);
        let _lock = self.exclusive_lock(&path.with_extension("lock"), "lock commit range")?;
        self.write_commit_range(&path, range)
    }

    pub fn close_commit_range(&self, workspace_root: &Path, range: &CommitRange) -> Result<()> {
        let path = self.commit_range_path(workspace_root);
        let _lock = self.exclusive_lock(&path.with_extension("lock"), "lock commit range")?;
        if self.commit_range(workspace_root)?.as_ref() == Some(range) {
            self.write_commit_range(&path, None)?;
        }
        Ok(())
    }

    fn write_commit_range(&self, path: &Path, range: Option<&CommitRange>) -> Result<()> {
        if let Some(range) = range {
            return self.atomic_json(path, range, "write commit range");
        }
        match fs::remove_file(path) {
            Err(source) if source.kind() != std::io::ErrorKind::NotFound => Err(Error::StateIo {
                operation: "remove commit range",
                path: path.to_owned(),
                source,
            }),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "commit_range.tests.rs"]
mod tests;
