use super::{IDENTITY_TEMPLATE, statistics_fields};
use crate::repository::{
    ChangeId, ChangedFile, CommitGroup, CommitRange, RangeRefusal, Repository, Snapshot,
    SnapshotId, SnapshotIdentity,
};
use crate::{Error, Result};

const IDENTITY_FIELDS: usize = 6;
const FILE_FIELDS: usize = 5;
const STATISTICS_FIELDS: usize = 3;
const SNAPSHOT_TEMPLATE: &str = concat!(
    r#"commit_id ++ "\0" ++ diff.files().len() ++ "\0" ++ diff.stat().files().len() ++ "\0" ++ "#,
    r#"diff.files().map(|entry| entry.source().path() ++ "\0" ++ entry.target().path() ++ "\0" ++ "#,
    r#"entry.source().file_type() ++ "\0" ++ entry.target().file_type() ++ "\0" ++ "#,
    r#"entry.status() ++ "\0").join("") ++ "#,
    statistics_fields!(),
);

struct RangeCommit {
    identity: SnapshotIdentity,
    parents: Vec<String>,
}

fn commits(repository: &Repository, revset: &str) -> Result<Vec<RangeCommit>> {
    let template = format!(
        r#"{IDENTITY_TEMPLATE} ++ parents.map(|parent| parent.commit_id()).join(" ") ++ "\0""#
    );
    let output = repository.output_jj([
        "--color=always",
        "log",
        "--no-graph",
        "--reversed",
        "-r",
        revset,
        "-T",
        &template,
    ])?;
    if !output.status.success() {
        return Err(Error::Revset {
            reason: strip_ansi_escapes::strip_str(String::from_utf8_lossy(&output.stderr))
                .trim()
                .to_owned(),
        });
    }
    let invalid = || Error::Protocol {
        operation: "read jj commit range".to_owned(),
        detail: "jj returned an invalid commit record",
    };
    let fields = output
        .stdout
        .split_inclusive(|byte| *byte == 0)
        .collect::<Vec<_>>();
    let records = fields.chunks_exact(IDENTITY_FIELDS + 1);
    if !records.remainder().is_empty() {
        return Err(invalid());
    }
    records
        .map(|record| {
            let (identity, parents) = record.split_at(IDENTITY_FIELDS);
            let parents =
                strip_ansi_escapes::strip(parents[0].strip_suffix(b"\0").ok_or_else(invalid)?);
            Ok(RangeCommit {
                identity: SnapshotIdentity::parse_jj(&identity.concat())?,
                parents: String::from_utf8(parents)
                    .map_err(|_| invalid())?
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

fn base_of(commits: &[RangeCommit]) -> std::result::Result<SnapshotId, RangeRefusal> {
    let first = commits.first().ok_or(RangeRefusal::Empty)?;
    if commits.iter().any(|commit| commit.parents.len() > 1) {
        return Err(RangeRefusal::Merge);
    }
    let follows = |pair: &[RangeCommit]| {
        pair[1].parents.first().map(String::as_str) == Some(pair[0].identity.snapshot_id())
    };
    if !commits.windows(2).all(follows) {
        return Err(RangeRefusal::SeveralLines);
    }
    first
        .parents
        .first()
        .cloned()
        .map(SnapshotId::from)
        .ok_or(RangeRefusal::Empty)
}

pub(super) fn resolve(repository: &Repository, revset: &str) -> Result<CommitRange> {
    let commits = commits(repository, &format!("roots({revset})::heads({revset})"))?;
    base_of(&commits)?;
    let change = |commit: Option<&RangeCommit>| {
        commit
            .map(|commit| ChangeId::from(commit.identity.review_unit()))
            .ok_or(Error::Range(RangeRefusal::Empty))
    };
    Ok(CommitRange {
        first: change(commits.first())?,
        last: change(commits.last())?,
    })
}

pub(super) fn current_group(
    repository: &Repository,
    range: &CommitRange,
) -> Result<Option<SnapshotIdentity>> {
    let commits = commits(
        repository,
        &format!("change_id({})::@", range.first.as_str()),
    )?;
    let ends = |commit: Option<&RangeCommit>, change: &ChangeId| {
        commit.is_some_and(|commit| commit.identity.review_unit() == change.review_unit())
    };
    if commits.len() < 2
        || !ends(commits.first(), &range.first)
        || !ends(commits.last(), &range.last)
    {
        return Ok(None);
    }
    let Ok(base) = base_of(&commits) else {
        return Ok(None);
    };
    let commits = commits
        .into_iter()
        .map(|commit| commit.identity)
        .collect::<Vec<_>>();
    Ok(commits
        .last()
        .cloned()
        .map(|last| last.in_group(CommitGroup { base, commits })))
}

pub(super) fn snapshots(repository: &Repository, group: &CommitGroup) -> Result<Vec<Snapshot>> {
    let invalid = || Error::Protocol {
        operation: "read the commits of a group".to_owned(),
        detail: "jj returned an invalid commit record",
    };
    let Some(last) = group.commits.last() else {
        return Ok(Vec::new());
    };
    let output = repository.run_jj([
        "--ignore-working-copy",
        "log",
        "--no-graph",
        "--reversed",
        "-r",
        &format!("{}..{}", group.base.as_str(), last.snapshot_id()),
        "-T",
        SNAPSHOT_TEMPLATE,
    ])?;
    let mut fields = output.stdout.split_inclusive(|byte| *byte == 0);
    group
        .commits
        .iter()
        .map(|identity| {
            let commit = fields.next().ok_or_else(invalid)?;
            if commit.strip_suffix(b"\0") != Some(identity.snapshot_id().as_bytes()) {
                return Err(invalid());
            }
            let mut count = || {
                std::str::from_utf8(fields.next()?.strip_suffix(b"\0")?)
                    .ok()?
                    .parse::<usize>()
                    .ok()
            };
            let (files, statistics) = count().zip(count()).ok_or_else(invalid)?;
            let mut records =
                |count: usize| fields.by_ref().take(count).collect::<Vec<_>>().concat();
            let mut files = ChangedFile::parse_jj(&records(files * FILE_FIELDS))?;
            ChangedFile::add_jj_stats(&mut files, &records(statistics * STATISTICS_FIELDS))?;
            Ok(Snapshot {
                identity: identity.clone(),
                files,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "range.tests.rs"]
mod tests;
