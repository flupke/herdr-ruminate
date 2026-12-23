use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use review_hunks::{
    Attribution, CommitVersions, FileHunks, GroupReview, LineEdit, MarkAge, Reviewed,
    ReviewedVersion, reverse_apply, unified_diff,
};
use review_repository::diff::parse_file_diff;
use review_repository::repository::{
    BaselineComparison, BaselineComparisonPlan, ChangeKind, ChangedFile, CommitGroup,
    DiffStatistics, FileKind, RepoPath, Snapshot, SnapshotId,
};
use review_store::{LoadResult, ReviewRecord};

use super::{
    MarkRecords, ReviewComparison, ReviewDiff, ReviewState, ReviewTracker, ReviewWarning, Versions,
};

const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub(super) struct GroupCache {
    group: Option<Arc<GroupCommits>>,
    files: HashMap<(SnapshotId, RepoPath), Arc<CommitFile>>,
    bytes: usize,
}

#[derive(Debug)]
struct GroupCommits {
    group: CommitGroup,
    snapshots: Vec<Arc<Snapshot>>,
    trails: Mutex<HashMap<RepoPath, Arc<Trail>>>,
}

#[derive(Debug, Default)]
struct Trail {
    files: Vec<(usize, ChangedFile)>,
    follows_lines: bool,
    renamed_to: Option<RepoPath>,
}

#[derive(Debug)]
struct CommitFile {
    commit: Arc<Snapshot>,
    file: ChangedFile,
    record: LoadResult,
    versions: Option<Versions>,
    reviewed: bool,
    outdated: bool,
}

struct GroupFile {
    commits: Vec<Arc<CommitFile>>,
    review: Option<GroupReview>,
}

impl GroupCache {
    fn insert(&mut self, file: CommitFile) -> Arc<CommitFile> {
        let bytes = file.versions.as_ref().map_or(0, Versions::byte_len);
        if self.bytes + bytes > MAX_BYTES {
            self.files.clear();
            self.bytes = 0;
        }
        let key = cache_key(&file.commit, &file.file);
        let file = Arc::new(file);
        self.bytes += bytes;
        if let Some(previous) = self.files.insert(key, Arc::clone(&file)) {
            self.bytes -= previous.versions.as_ref().map_or(0, Versions::byte_len);
        }
        file
    }

    fn select(&mut self, group: Arc<GroupCommits>) {
        self.files
            .retain(|(commit, _), _| group.snapshots.iter().any(|kept| is_at(kept, commit)));
        self.bytes = self
            .files
            .values()
            .filter_map(|file| file.versions.as_ref())
            .map(Versions::byte_len)
            .sum();
        self.group = Some(group);
    }
}

/// jj names the source of a copy as its old path, and that source goes on as a file of its own.
fn is_copy(file: &ChangedFile) -> bool {
    file.change == ChangeKind::Added && file.old_path.is_some()
}

fn path_before(file: &ChangedFile) -> Option<&RepoPath> {
    file.old_path.as_ref().filter(|_| !is_copy(file))
}

fn is_at(snapshot: &Snapshot, commit: &SnapshotId) -> bool {
    snapshot.identity.snapshot_id() == commit.as_str()
}

fn has_lines(file: &ChangedFile) -> bool {
    [file.old_kind, file.new_kind]
        .iter()
        .all(|kind| matches!(kind, FileKind::File | FileKind::Absent))
}

impl GroupCommits {
    fn trail(&self, file: &ChangedFile) -> Arc<Trail> {
        let mut trails = self.trails.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(
            trails
                .entry(file.review_path().clone())
                .or_insert_with(|| Arc::new(self.follow(file))),
        )
    }

    fn follow(&self, file: &ChangedFile) -> Trail {
        let mut trail = Trail::default();
        let mut starts_at_base = false;
        if let Some(path) = &file.new_path {
            starts_at_base = self.follow_back(path, &mut trail).as_ref() == path_before(file);
        }
        if !starts_at_base && let Some(path) = path_before(file) {
            let mut forward = Trail::default();
            let end = self.follow_forward(path, &mut forward);
            starts_at_base = file.new_path.is_none() && end.is_none();
            let renamed_to = end.filter(|end| file.new_path.as_ref() != Some(end));
            if renamed_to.is_none() || file.new_path.is_none() {
                for (commit, file) in &forward.files {
                    trail.add(*commit, file);
                }
                trail.renamed_to = renamed_to;
            }
        }
        trail.files.sort_by_key(|(commit, _)| *commit);
        trail.follows_lines = starts_at_base
            && std::iter::once(file)
                .chain(trail.files.iter().map(|(_, file)| file))
                .all(|file| has_lines(file) && !is_copy(file));
        trail
    }

    fn follow_back(&self, path: &RepoPath, trail: &mut Trail) -> Option<RepoPath> {
        let mut path = path.clone();
        let mut exists = true;
        for (index, commit) in self.snapshots.iter().enumerate().rev() {
            let touched = commit.files.iter().find(|file| match &file.new_path {
                Some(new) => exists && *new == path,
                None => !exists && path_before(file) == Some(&path),
            });
            let Some(file) = touched else {
                continue;
            };
            exists = path_before(file).is_some();
            if let Some(old) = path_before(file) {
                path.clone_from(old);
            }
            trail.add(index, file);
        }
        exists.then_some(path)
    }

    fn follow_forward(&self, path: &RepoPath, trail: &mut Trail) -> Option<RepoPath> {
        let mut path = path.clone();
        let mut exists = true;
        for (index, commit) in self.snapshots.iter().enumerate() {
            let touched = commit.files.iter().find(|file| match path_before(file) {
                Some(old) => exists && *old == path,
                None => !exists && file.new_path.as_ref() == Some(&path),
            });
            let Some(file) = touched else {
                continue;
            };
            exists = file.new_path.is_some();
            if let Some(new) = &file.new_path {
                path.clone_from(new);
            }
            trail.add(index, file);
        }
        exists.then_some(path)
    }
}

impl Trail {
    fn ensure_own_marks(&self) -> eyre::Result<()> {
        if let Some(path) = &self.renamed_to {
            eyre::bail!(
                "a commit of the group renames this file, mark {} instead",
                path.display()
            );
        }
        Ok(())
    }

    fn add(&mut self, commit: usize, file: &ChangedFile) {
        let known = self
            .files
            .iter()
            .any(|(index, known)| *index == commit && known.review_path() == file.review_path());
        if !known {
            self.files.push((commit, file.clone()));
        }
    }
}

fn cache_key(commit: &Snapshot, file: &ChangedFile) -> (SnapshotId, RepoPath) {
    (
        SnapshotId::from(commit.identity.snapshot_id().to_owned()),
        file.review_path().clone(),
    )
}

impl CommitFile {
    fn has_more_than_lines_to_read(&self) -> bool {
        !self.reviewed
            && self
                .versions
                .as_ref()
                .is_none_or(|versions| versions.reviewed.text == versions.current)
    }

    fn is_marked(&self) -> bool {
        matches!(self.record, LoadResult::Reviewed(_))
    }
}

impl GroupFile {
    fn new(file: &ChangedFile, trail: &Trail, commits: Vec<Arc<CommitFile>>) -> Self {
        let review = (trail.follows_lines && file.changes_text_lines())
            .then(|| Self::line_review(&commits))
            .flatten();
        Self { commits, review }
    }

    fn line_review(commits: &[Arc<CommitFile>]) -> Option<GroupReview> {
        let versions = commits
            .iter()
            .map(|commit| commit.versions.as_ref())
            .collect::<Option<Vec<_>>>()?;
        let joined = versions
            .windows(2)
            .all(|pair| pair[0].current == pair[1].base);
        let base = versions.first().filter(|_| joined)?.base.clone();
        Some(GroupReview::new(
            base,
            versions
                .into_iter()
                .map(|versions| CommitVersions {
                    reviewed: versions.reviewed.clone(),
                    current: versions.current.clone(),
                })
                .collect(),
        ))
    }

    fn age(&self) -> MarkAge {
        if self.commits.iter().any(|commit| commit.outdated) {
            MarkAge::Outdated
        } else {
            MarkAge::Current
        }
    }

    fn is_reviewed(&self) -> bool {
        match &self.review {
            Some(review) => {
                review.is_finished()
                    && !self
                        .commits
                        .iter()
                        .any(|commit| commit.has_more_than_lines_to_read())
            }
            None => self.commits.iter().all(|commit| commit.reviewed),
        }
    }

    fn is_unreviewed(&self) -> bool {
        match &self.review {
            Some(review) => review.is_unread(),
            None => !self.commits.iter().any(|commit| commit.is_marked()),
        }
    }

    fn warning(&self) -> Option<ReviewWarning> {
        self.commits
            .iter()
            .any(|commit| commit.record == LoadResult::UnknownSchema)
            .then_some(ReviewWarning::UnknownSchema)
    }

    fn state(&self, file: &ChangedFile) -> ReviewState {
        if self.is_reviewed() {
            return ReviewState::reviewed();
        }
        if self.is_unreviewed() {
            return ReviewState::unreviewed(file.statistics, self.warning());
        }
        let Some(review) = &self.review else {
            return ReviewState::partially_reviewed(file.statistics, None);
        };
        let (diff, hunks) = self.open_diff(file, review);
        let statistics = DiffStatistics::from_unified_diff(&diff);
        let marked_whole = |commit: &Arc<CommitFile>| matches!(&commit.record, LoadResult::Reviewed(record) if record.partial.is_none());
        if self.commits.iter().all(marked_whole) {
            ReviewState::changed_since_review(statistics)
        } else {
            ReviewState::partially_reviewed(statistics, hunks.count())
        }
    }

    fn open_diff(&self, file: &ChangedFile, review: &GroupReview) -> (Vec<u8>, FileHunks) {
        let diff = unified_diff(
            &file.review_path().display(),
            &review.reviewed().text,
            review.current(),
        );
        let hunks = review
            .review()
            .hunks(&parse_file_diff(&diff, file), self.age());
        (diff, hunks)
    }
}

impl ReviewTracker {
    fn group_cache(&self) -> MutexGuard<'_, GroupCache> {
        self.group.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn group_commits(&self, group: &CommitGroup) -> eyre::Result<Arc<GroupCommits>> {
        let mut cache = self.group_cache();
        if let Some(known) = cache.group.as_ref().filter(|known| &known.group == group) {
            return Ok(Arc::clone(known));
        }
        let commits = Arc::new(GroupCommits {
            group: group.clone(),
            snapshots: self
                .repository
                .commit_snapshots(group)?
                .into_iter()
                .map(Arc::new)
                .collect(),
            trails: Mutex::default(),
        });
        cache.select(Arc::clone(&commits));
        Ok(commits)
    }

    pub(super) fn group_records(
        &self,
        group: &CommitGroup,
        file: &ChangedFile,
    ) -> eyre::Result<MarkRecords> {
        let commits = self.group_commits(group)?;
        commits
            .trail(file)
            .files
            .iter()
            .map(|(commit, file)| self.commit_record(&commits.snapshots[*commit], file))
            .collect::<eyre::Result<_>>()
            .map(MarkRecords)
    }

    fn commit_record(&self, commit: &Snapshot, file: &ChangedFile) -> eyre::Result<LoadResult> {
        Ok(self
            .store
            .load(commit.identity.review_unit(), file.review_path().as_bytes())?)
    }

    fn group_file(&self, group: &CommitGroup, file: &ChangedFile) -> eyre::Result<GroupFile> {
        let commits = self.group_commits(group)?;
        let trail = commits.trail(file);
        let files = trail
            .files
            .iter()
            .map(|(commit, file)| {
                let commit = &commits.snapshots[*commit];
                let record = self.commit_record(commit, file)?;
                self.commit_file(commit, file, record, false)
            })
            .collect::<eyre::Result<Vec<_>>>()?;
        Ok(GroupFile::new(file, &trail, files))
    }

    pub(super) fn group_statuses(
        &self,
        snapshot: &Snapshot,
        group: &CommitGroup,
    ) -> eyre::Result<Vec<ReviewState>> {
        let commits = self.group_commits(group)?;
        for commit in &commits.snapshots {
            self.take_origin_marks(commit);
        }
        let trails = snapshot
            .files
            .iter()
            .map(|file| commits.trail(file))
            .collect::<Vec<_>>();
        for (index, commit) in commits.snapshots.iter().enumerate() {
            let files = trails
                .iter()
                .flat_map(|trail| &trail.files)
                .filter(|(commit, _)| *commit == index)
                .map(|(_, file)| file);
            self.read_unchanged_marks(commit, files)?;
        }
        snapshot
            .files
            .iter()
            .map(|file| Ok(self.group_file(group, file)?.state(file)))
            .collect()
    }

    /// Compares the whole-file marks made at another version of the commit in as few jj commands
    /// as there are such versions, and keeps the files that did not change since.
    fn read_unchanged_marks<'a>(
        &self,
        commit: &Arc<Snapshot>,
        files: impl Iterator<Item = &'a ChangedFile>,
    ) -> eyre::Result<()> {
        let mut plan = BaselineComparisonPlan::default();
        let mut marked = Vec::new();
        for file in files {
            let record = self.commit_record(commit, file)?;
            let LoadResult::Reviewed(ReviewRecord {
                partial: None,
                baseline_commit_id,
                ..
            }) = &record
            else {
                continue;
            };
            if baseline_commit_id == commit.identity.snapshot_id()
                || self.known_commit_file(commit, file, &record).is_some()
            {
                continue;
            }
            let baseline = SnapshotId::from(baseline_commit_id.clone());
            plan.add(baseline.clone(), file.review_path().clone());
            marked.push((file, record, baseline));
        }
        if marked.is_empty() {
            return Ok(());
        }
        let results = self.repository.compare_baselines(commit, &plan)?;
        for (file, record, baseline) in marked {
            if let Some(BaselineComparison::Compared { path_statistics }) = results.get(&baseline)
                && !path_statistics.contains_key(file.review_path())
            {
                self.commit_file(commit, file, record, true)?;
            }
        }
        Ok(())
    }

    fn known_commit_file(
        &self,
        commit: &Snapshot,
        file: &ChangedFile,
        record: &LoadResult,
    ) -> Option<Arc<CommitFile>> {
        self.group_cache()
            .files
            .get(&cache_key(commit, file))
            .filter(|known| &known.record == record)
            .map(Arc::clone)
    }

    fn commit_file(
        &self,
        commit: &Arc<Snapshot>,
        file: &ChangedFile,
        record: LoadResult,
        unchanged: bool,
    ) -> eyre::Result<Arc<CommitFile>> {
        if let Some(known) = self.known_commit_file(commit, file, &record) {
            return Ok(known);
        }
        let read = self.read_commit_file(commit, file, record, unchanged)?;
        Ok(self.group_cache().insert(read))
    }

    fn read_commit_file(
        &self,
        commit: &Arc<Snapshot>,
        file: &ChangedFile,
        record: LoadResult,
        unchanged: bool,
    ) -> eyre::Result<CommitFile> {
        let texts = if has_lines(file) {
            let current = self.file_content(
                commit.identity.snapshot_id(),
                file.new_path.as_ref(),
                file.new_kind,
            )?;
            Some((self.base_text(commit, file)?, current.unwrap_or_default()))
        } else {
            None
        };
        let (reviewed, outdated, read) = match &record {
            LoadResult::Reviewed(whole) if whole.partial.is_none() && unchanged => {
                let read = texts.as_ref().map(|(_, current)| Reviewed {
                    text: current.clone(),
                    attribution: Attribution::uniform(whole.author.clone()),
                });
                (true, false, read)
            }
            _ => {
                let comparison = self.compare_record(commit, file, record.clone())?;
                let reviewed = !comparison.state(file).status.needs_review();
                let outdated = match (&comparison, &record) {
                    (ReviewComparison::Compared { .. }, _) => !reviewed,
                    (ReviewComparison::Partial { current, .. }, LoadResult::Reviewed(partial)) => {
                        let baseline = &partial.baseline_commit_id;
                        self.mark_age(file, baseline, commit, current.as_deref())
                            == MarkAge::Outdated
                    }
                    _ => false,
                };
                let read = texts
                    .as_ref()
                    .and_then(|(base, current)| comparison.reviewed(&record, base, current));
                (reviewed, outdated, read)
            }
        };
        Ok(CommitFile {
            commit: Arc::clone(commit),
            file: file.clone(),
            record,
            versions: texts.zip(read).map(|((base, current), reviewed)| Versions {
                base,
                reviewed,
                current,
            }),
            reviewed,
            outdated,
        })
    }

    pub(super) fn group_diff(
        &self,
        snapshot: &Snapshot,
        group: &CommitGroup,
        file: &ChangedFile,
    ) -> eyre::Result<ReviewDiff> {
        let read = self.group_file(group, file)?;
        let new_content = self.file_content(
            snapshot.identity.snapshot_id(),
            file.new_path.as_ref(),
            file.new_kind,
        )?;
        let commits = self.group_commits(group)?;
        let trail = commits.trail(file);
        let line_commits = read.review.as_ref().map(|review| {
            review
                .line_commits()
                .renumbered(|commit| trail.files[commit].0)
        });
        if read.is_unreviewed() || (read.review.is_none() && !read.is_reviewed()) {
            let unified = self.repository.diff(snapshot, file)?;
            let hunks = if read.review.is_some() {
                FileHunks::unreviewed(&parse_file_diff(&unified, file))
            } else {
                FileHunks::default()
            };
            return Ok(ReviewDiff {
                unified,
                old_content: self.base_file_content(
                    snapshot,
                    file.old_path.as_ref(),
                    file.old_kind,
                )?,
                new_content,
                hunks,
                line_commits,
            });
        }
        let Some(review) = &read.review else {
            return Ok(ReviewDiff {
                unified: Vec::new(),
                old_content: new_content.clone(),
                new_content,
                hunks: FileHunks::default(),
                line_commits: None,
            });
        };
        let (unified, hunks) = read.open_diff(file, review);
        Ok(ReviewDiff {
            unified,
            old_content: Some(review.reviewed().text.clone()),
            new_content,
            hunks,
            line_commits,
        })
    }

    pub(super) fn group_versions(
        &self,
        snapshot: &Snapshot,
        group: &CommitGroup,
        file: &ChangedFile,
    ) -> eyre::Result<Versions> {
        let read = self.group_file(group, file)?;
        eyre::ensure!(
            read.warning().is_none(),
            "a newer reviewer wrote this file's review mark"
        );
        let Some(review) = read.review else {
            let base = self.base_text(snapshot, file)?;
            let current = self.file_content(
                snapshot.identity.snapshot_id(),
                file.new_path.as_ref(),
                file.new_kind,
            )?;
            return Ok(Versions {
                reviewed: Reviewed {
                    text: base.clone(),
                    attribution: Attribution::default(),
                },
                base,
                current: current.unwrap_or_default(),
            });
        };
        Ok(Versions {
            base: review.base().to_vec(),
            reviewed: review.reviewed().clone(),
            current: review.current().to_vec(),
        })
    }

    pub(super) fn store_group_version(
        &self,
        group: &CommitGroup,
        file: &ChangedFile,
        version: &ReviewedVersion,
        edit: LineEdit<'_>,
    ) -> eyre::Result<()> {
        let read = self.group_file(group, file)?;
        let review = read
            .review
            .as_ref()
            .ok_or_else(|| eyre::eyre!("the commits do not share the lines of this file"))?;
        let edited = match edit {
            LineEdit::Accept(author) => review.accept(version, author),
            LineEdit::Reopen => review.reopen(version),
        };
        let ends_read =
            |(commit, version): (&Arc<CommitFile>, &Option<ReviewedVersion>)| match version {
                Some(version) => matches!(version, ReviewedVersion::Current(_)),
                None => commit
                    .versions
                    .as_ref()
                    .is_some_and(|versions| versions.reviewed.text == versions.current),
            };
        let finished = read.commits.iter().zip(&edited).all(ends_read);
        for (commit, version) in read.commits.iter().zip(edited) {
            match (version, edit, &commit.versions) {
                (Some(version), _, Some(versions)) => {
                    self.store_version(&commit.commit, &commit.file, versions, version)?;
                }
                (None, LineEdit::Accept(author), _) if finished && !commit.reviewed => {
                    self.mark_commit(commit, author)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn mark_group(
        &self,
        group: &CommitGroup,
        file: &ChangedFile,
        author: &review_types::MarkAuthor,
    ) -> eyre::Result<()> {
        self.group_commits(group)?.trail(file).ensure_own_marks()?;
        for commit in self.group_file(group, file)?.commits {
            self.mark_commit(&commit, author)?;
        }
        Ok(())
    }

    fn mark_commit(
        &self,
        commit: &CommitFile,
        author: &review_types::MarkAuthor,
    ) -> eyre::Result<()> {
        self.store.mark(
            commit.commit.identity.review_unit(),
            commit.file.review_path().as_bytes(),
            commit.commit.identity.snapshot_id(),
            author,
        )?;
        Ok(())
    }

    pub(super) fn unreview_group(
        &self,
        group: &CommitGroup,
        file: &ChangedFile,
    ) -> eyre::Result<()> {
        let commits = self.group_commits(group)?;
        let trail = commits.trail(file);
        trail.ensure_own_marks()?;
        for (commit, file) in &trail.files {
            self.store.unreview(
                commits.snapshots[*commit].identity.review_unit(),
                file.review_path().as_bytes(),
            )?;
        }
        Ok(())
    }

    pub(super) fn group_state(
        &self,
        group: &CommitGroup,
        file: &ChangedFile,
    ) -> eyre::Result<ReviewState> {
        Ok(self.group_file(group, file)?.state(file))
    }
}

impl ReviewComparison {
    fn reviewed(self, record: &LoadResult, base: &[u8], current: &[u8]) -> Option<Reviewed> {
        match (self, record) {
            (Self::Unreviewed(_), _) => Some(Reviewed {
                text: base.to_vec(),
                attribution: Attribution::default(),
            }),
            (Self::Partial { reviewed, .. }, _) => Some(reviewed),
            (Self::Compared { diff, .. }, LoadResult::Reviewed(whole)) => Some(Reviewed {
                text: reverse_apply(&diff, current)?,
                attribution: Attribution::uniform(whole.author.clone()),
            }),
            (Self::Compared { .. }, _) => None,
        }
    }
}

#[cfg(test)]
#[path = "group_marks.tests.rs"]
mod tests;
