use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use super::{ChangeId, SnapshotId, SnapshotIdentity};

const NO_DESCRIPTION: &str = "(no description set)";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CommitRange {
    pub first: ChangeId,
    pub last: ChangeId,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CommitGroup {
    pub base: SnapshotId,
    pub commits: Vec<SnapshotIdentity>,
}

impl CommitGroup {
    pub(super) fn range(&self) -> Option<CommitRange> {
        let change = |commit: &SnapshotIdentity| ChangeId::from(commit.review_unit());
        Some(CommitRange {
            first: change(self.commits.first()?),
            last: change(self.commits.last()?),
        })
    }

    pub(super) fn display_id(&self) -> String {
        self.ends()
            .map(SnapshotIdentity::display_id)
            .collect::<Vec<_>>()
            .join("..")
    }

    pub(super) fn description(&self) -> String {
        let ends = self
            .ends()
            .map(title_or_none)
            .collect::<Vec<_>>()
            .join(" … ");
        let mut text = format!("{} commits: {ends}\n", self.commits.len());
        for commit in &self.commits {
            let revision = commit.short_revision();
            let description = match commit.description().trim() {
                "" => NO_DESCRIPTION,
                description => description,
            };
            let _ = writeln!(
                text,
                "\n{}{}  {description}",
                revision.prefix, revision.rest
            );
        }
        text
    }

    fn ends(&self) -> impl Iterator<Item = &SnapshotIdentity> {
        self.commits.first().into_iter().chain(self.commits.last())
    }
}

fn title_or_none(commit: &SnapshotIdentity) -> &str {
    match commit.title() {
        "" => NO_DESCRIPTION,
        title => title,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RangeRefusal {
    #[error("no commit matches")]
    Empty,
    #[error("the commits are not on one line")]
    SeveralLines,
    #[error("the commits hold a merge")]
    Merge,
    #[error("a group of commits needs a jj repository")]
    NotJj,
}
