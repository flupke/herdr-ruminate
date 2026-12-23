use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use review_types::MarkAuthor;

use crate::attribution::{Rebuild, Reviewed};
use crate::hunks::HunkSpan;
use crate::lines::{LineSelection, Picked};
use crate::review::{HunkReview, ReviewedVersion};
use crate::text::{Change, Lines, after_line, before_line, changes};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitVersions {
    pub reviewed: Reviewed,
    pub current: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct GroupReview {
    base: Vec<u8>,
    commits: Vec<CommitVersions>,
    lines: Vec<GroupLine>,
    reviewed: Reviewed,
    reviewed_lines: Vec<usize>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LineCommits {
    pub removed: BTreeMap<u32, usize>,
    pub added: BTreeMap<u32, usize>,
}

impl LineCommits {
    pub fn newest(&self, removed: Option<Range<u32>>, added: Option<Range<u32>>) -> Option<usize> {
        let of = |lines: Option<Range<u32>>, side: &BTreeMap<u32, usize>| {
            lines.and_then(|lines| side.range(lines).map(|(_, commit)| *commit).max())
        };
        of(added, &self.added).max(of(removed, &self.removed))
    }

    #[must_use]
    pub fn renumbered(mut self, place: impl Fn(usize) -> usize) -> Self {
        for commit in self.removed.values_mut().chain(self.added.values_mut()) {
            *commit = place(*commit);
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Step {
    commit: usize,
    line: u32,
}

#[derive(Clone, Debug)]
struct ReadStep {
    step: Step,
    read_by: Option<MarkAuthor>,
}

#[derive(Clone, Debug)]
enum Origin {
    Base(u32),
    Added(ReadStep),
    Outdated(Step, MarkAuthor),
}

#[derive(Clone, Debug)]
struct Restored {
    commit: usize,
    before: u32,
    current: u32,
    read_by: MarkAuthor,
}

#[derive(Clone, Debug)]
struct GroupLine {
    text: Vec<u8>,
    origin: Origin,
    removed: Option<ReadStep>,
    restored: Vec<Restored>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum OpenLine {
    RemovedFromBase(u32),
    RemovedFromCommit(Step),
    Added(u32),
}

#[derive(Debug, Default, Eq, PartialEq)]
struct StepSet {
    added: BTreeSet<Step>,
    removed: BTreeSet<Step>,
}

#[derive(Clone, Copy)]
pub enum LineEdit<'a> {
    Accept(&'a MarkAuthor),
    Reopen,
}

struct Picks(Vec<Picked>);

impl GroupLine {
    fn is_in_last_commit(&self) -> bool {
        self.removed.is_none() && !matches!(self.origin, Origin::Outdated(..))
    }

    fn is_before(&self, commit: usize) -> bool {
        commit
            .checked_sub(1)
            .map_or(matches!(self.origin, Origin::Base(_)), |previous| {
                self.is_after(previous)
            })
    }

    fn is_after(&self, commit: usize) -> bool {
        let added = match &self.origin {
            Origin::Base(_) => true,
            Origin::Added(added) => added.step.commit <= commit,
            Origin::Outdated(..) => false,
        };
        added
            && self
                .removed
                .as_ref()
                .is_none_or(|removed| removed.step.commit > commit)
    }

    fn is_changed(&self) -> bool {
        self.removed.is_some()
            || !self.restored.is_empty()
            || !matches!(self.origin, Origin::Base(_))
    }

    fn removal_is_read(&self) -> bool {
        self.removed
            .as_ref()
            .is_some_and(|removed| removed.read_by.is_some())
    }

    fn is_reviewed(&self) -> bool {
        let present = match &self.origin {
            Origin::Base(_) | Origin::Outdated(..) => true,
            Origin::Added(added) => added.read_by.is_some(),
        };
        present && !self.removal_is_read() && self.restored.is_empty()
    }

    fn shown_change_is_read(&self) -> Option<bool> {
        match &self.origin {
            Origin::Outdated(..) => Some(false),
            Origin::Base(_) if self.removed.is_some() => Some(self.removal_is_read()),
            Origin::Base(_) => (!self.restored.is_empty()).then_some(false),
            Origin::Added(_) if self.removed.is_some() => None,
            Origin::Added(added) => Some(added.read_by.is_some() && self.restored.is_empty()),
        }
    }

    fn author(&self) -> Option<&MarkAuthor> {
        match &self.origin {
            Origin::Base(_) => None,
            Origin::Added(added) => added.read_by.as_ref(),
            Origin::Outdated(_, author) => Some(author),
        }
    }

    fn removed_by(&self) -> Option<&MarkAuthor> {
        self.removed
            .as_ref()
            .and_then(|removed| removed.read_by.as_ref())
            .or(self.restored.first().map(|restored| &restored.read_by))
    }
}

impl StepSet {
    fn of<'a>(lines: impl IntoIterator<Item = &'a GroupLine>, read_only: bool) -> Self {
        let mut steps = Self::default();
        let counts = |step: &ReadStep| !read_only || step.read_by.is_some();
        for line in lines {
            if let Origin::Added(added) = &line.origin
                && counts(added)
            {
                steps.added.insert(added.step);
            }
            if let Some(removed) = &line.removed
                && counts(removed)
            {
                steps.removed.insert(removed.step);
            }
        }
        steps
    }

    fn difference(&self, other: &Self) -> Self {
        Self {
            added: self.added.difference(&other.added).copied().collect(),
            removed: self.removed.difference(&other.removed).copied().collect(),
        }
    }

    fn is_disjoint(&self, other: &Self) -> bool {
        self.added.is_disjoint(&other.added) && self.removed.is_disjoint(&other.removed)
    }
}

impl Picks {
    fn new(commits: usize) -> Self {
        Self(vec![Picked::default(); commits])
    }

    fn addition(&mut self, line: &GroupLine) {
        match &line.origin {
            Origin::Base(_) => {}
            Origin::Added(ReadStep { step, .. }) => {
                self.0[step.commit].lines.added.insert(step.line);
            }
            Origin::Outdated(step, _) => {
                self.0[step.commit].outdated.insert(step.line);
            }
        }
    }

    fn removal(&mut self, line: &GroupLine) {
        if let Some(ReadStep { step, .. }) = line.removed {
            self.0[step.commit].lines.removed.insert(step.line);
        }
    }

    fn restoration(&mut self, line: &GroupLine, edit: LineEdit<'_>) {
        for restored in &line.restored {
            let picked = &mut self.0[restored.commit].lines;
            match edit {
                LineEdit::Accept(_) => picked.added.insert(restored.current),
                LineEdit::Reopen => picked.removed.insert(restored.before),
            };
        }
    }

    fn joins_reviewed(&mut self, line: &GroupLine, edit: LineEdit<'_>) {
        match edit {
            LineEdit::Accept(_) => self.addition(line),
            LineEdit::Reopen => self.removal(line),
        }
        self.restoration(line, edit);
    }

    fn leaves_reviewed(&mut self, line: &GroupLine, edit: LineEdit<'_>) {
        match (edit, &line.origin) {
            (LineEdit::Accept(_), Origin::Outdated(..)) | (LineEdit::Reopen, _) => {
                self.addition(line);
            }
            (LineEdit::Accept(_), _) => self.removal(line),
        }
    }

    fn every_step(&mut self, line: &GroupLine, edit: LineEdit<'_>) {
        self.addition(line);
        self.removal(line);
        self.restoration(line, edit);
    }
}

impl GroupReview {
    pub fn new(base: Vec<u8>, commits: Vec<CommitVersions>) -> Self {
        let lines = group_lines(&base, &commits);
        let reviewed_lines = (0..lines.len())
            .filter(|index| lines[*index].is_reviewed())
            .collect::<Vec<_>>();
        let reviewed = reviewed_version(&base, &lines);
        Self {
            base,
            commits,
            lines,
            reviewed,
            reviewed_lines,
        }
    }

    pub fn base(&self) -> &[u8] {
        &self.base
    }

    pub fn current(&self) -> &[u8] {
        self.commits
            .last()
            .map_or(&self.base, |commit| &commit.current)
    }

    pub fn is_finished(&self) -> bool {
        self.reviewed.text == self.current()
    }

    pub fn is_unread(&self) -> bool {
        self.reviewed.text == self.base
    }

    pub fn reviewed(&self) -> &Reviewed {
        &self.reviewed
    }

    pub fn line_commits(&self) -> LineCommits {
        let mut commits = LineCommits::default();
        for (number, index) in (0..).zip(&self.reviewed_lines) {
            let line = &self.lines[*index];
            let commit = match (&line.removed, &line.origin) {
                (Some(removed), _) => Some(removed.step.commit),
                (None, Origin::Outdated(step, _)) => Some(step.commit),
                (None, _) => None,
            };
            commits
                .removed
                .extend(commit.map(|commit| (number, commit)));
        }
        for (number, index) in (0..).zip(self.last_commit_lines()) {
            let line = &self.lines[index];
            let restored = line.restored.last().map(|restored| restored.commit);
            let commit = match &line.origin {
                Origin::Added(added) => restored.max(Some(added.step.commit)),
                _ => restored,
            };
            commits.added.extend(commit.map(|commit| (number, commit)));
        }
        commits
    }

    pub fn review(&self) -> HunkReview<'_> {
        HunkReview::new(&self.base, &self.reviewed.text, self.current())
            .attributed(&self.reviewed.attribution)
    }

    pub fn accept(
        &self,
        version: &ReviewedVersion,
        author: &MarkAuthor,
    ) -> Vec<Option<ReviewedVersion>> {
        if matches!(version, ReviewedVersion::Current(_)) {
            return self.versions_of(&self.finished(author));
        }
        let edit = LineEdit::Accept(author);
        let target = self.text_of(version);
        let wanted = self
            .open_lines(&self.reviewed.text)
            .difference(&self.open_lines(target))
            .copied()
            .collect::<BTreeSet<_>>();
        let mut next = self.edit_until_done(target, edit, |group| group.left_open(&wanted));
        if next.is_finished() {
            next = next.finished(author);
        }
        self.versions_of(&next)
    }

    pub fn reopen(&self, version: &ReviewedVersion) -> Vec<Option<ReviewedVersion>> {
        let edit = LineEdit::Reopen;
        let target = self.text_of(version);
        let kept = HunkReview::new(&self.base, target, self.current()).reviewed_lines();
        let wanted = self
            .review()
            .reviewed_lines()
            .selection()
            .difference(&kept.selection());
        self.versions_of(&self.edit_until_done(target, edit, |group| group.left_read(&wanted)))
    }

    fn edit_until_done(
        &self,
        target: &[u8],
        edit: LineEdit<'_>,
        left: impl Fn(&Self) -> Vec<Range<usize>>,
    ) -> Self {
        let mut next = self
            .edited(&self.moved_lines(target, edit), edit)
            .settled(self, edit);
        for reach in 0..=self.spots().len() {
            let ranges = left(&next);
            if ranges.is_empty() {
                break;
            }
            next = next
                .edited(&next.every_step_near(&ranges, reach, edit), edit)
                .settled(self, edit);
        }
        next
    }

    fn before(&self, commit: usize) -> &[u8] {
        before(&self.base, &self.commits, commit)
    }

    fn commit_review(&self, commit: usize) -> HunkReview<'_> {
        let versions = &self.commits[commit];
        HunkReview::new(
            self.before(commit),
            &versions.reviewed.text,
            &versions.current,
        )
        .attributed(&versions.reviewed.attribution)
    }

    fn text_of<'a>(&'a self, version: &'a ReviewedVersion) -> &'a [u8] {
        match version {
            ReviewedVersion::Current(_) => self.current(),
            ReviewedVersion::Base => &self.base,
            ReviewedVersion::Partial(reviewed) => &reviewed.text,
        }
    }

    fn versions_of(&self, next: &Self) -> Vec<Option<ReviewedVersion>> {
        self.commits
            .iter()
            .zip(&next.commits)
            .enumerate()
            .map(|(index, (previous, commit))| {
                (previous.reviewed != commit.reviewed)
                    .then(|| next.commit_review(index).version(commit.reviewed.clone()))
            })
            .collect()
    }

    fn with_versions(&self, versions: Vec<Option<ReviewedVersion>>) -> Self {
        let commits = self
            .commits
            .iter()
            .zip(versions)
            .enumerate()
            .map(|(index, (commit, version))| CommitVersions {
                reviewed: match version {
                    None => commit.reviewed.clone(),
                    Some(ReviewedVersion::Partial(reviewed)) => reviewed,
                    Some(ReviewedVersion::Base) => Reviewed {
                        text: self.before(index).to_vec(),
                        ..Reviewed::default()
                    },
                    Some(ReviewedVersion::Current(attribution)) => Reviewed {
                        text: commit.current.clone(),
                        attribution,
                    },
                },
                current: commit.current.clone(),
            })
            .collect();
        Self::new(self.base.clone(), commits)
    }

    fn edited(&self, picks: &Picks, edit: LineEdit<'_>) -> Self {
        self.with_versions(
            picks
                .0
                .iter()
                .enumerate()
                .map(|(commit, picked)| {
                    if picked.is_empty() {
                        return None;
                    }
                    let review = self.commit_review(commit);
                    match edit {
                        LineEdit::Accept(author) => review.accept_picked(picked, author),
                        LineEdit::Reopen => review.reopen_picked(picked),
                    }
                })
                .collect(),
        )
    }

    fn finished(&self, author: &MarkAuthor) -> Self {
        self.with_versions(
            self.commits
                .iter()
                .enumerate()
                .map(|(index, commit)| {
                    if commit.reviewed.text == commit.current {
                        return None;
                    }
                    self.commit_review(index).review(
                        &HunkSpan {
                            old: 0..Lines::new(&commit.reviewed.text).len(),
                            new: 0..Lines::new(&commit.current).len(),
                        },
                        author,
                    )
                })
                .collect(),
        )
    }

    fn moved_lines(&self, target: &[u8], edit: LineEdit<'_>) -> Picks {
        let mut picks = Picks::new(self.commits.len());
        let (sources, from_target) = match edit {
            LineEdit::Accept(_) => (self.last_commit_lines(), changes(target, self.current())),
            LineEdit::Reopen => (self.base_lines(), changes(target, &self.base)),
        };
        for change in changes(&self.reviewed.text, target) {
            for line in change.before {
                picks.leaves_reviewed(&self.lines[self.reviewed_lines[index(line)]], edit);
            }
            for line in change.after {
                if let Some(source) = after_line(&from_target, line) {
                    picks.joins_reviewed(&self.lines[sources[index(source)]], edit);
                }
            }
        }
        picks
    }

    fn settled(self, previous: &Self, edit: LineEdit<'_>) -> Self {
        let (before, after) = (
            StepSet::of(&previous.lines, true),
            StepSet::of(&self.lines, true),
        );
        let moved = match edit {
            LineEdit::Accept(_) => after.difference(&before),
            LineEdit::Reopen => before.difference(&after),
        };
        let mut picks = Picks::new(self.commits.len());
        for spot in self.spots() {
            let lines = &self.lines[spot];
            if StepSet::of(lines, false).is_disjoint(&moved) {
                continue;
            }
            let mut shown = lines
                .iter()
                .filter_map(GroupLine::shown_change_is_read)
                .peekable();
            if matches!(edit, LineEdit::Accept(_))
                && (shown.peek().is_none() || !shown.all(|read| read))
            {
                continue;
            }
            for line in lines
                .iter()
                .filter(|line| line.shown_change_is_read().is_none())
            {
                picks.every_step(line, edit);
            }
        }
        self.edited(&picks, edit)
    }

    fn every_step_near(&self, ranges: &[Range<usize>], reach: usize, edit: LineEdit<'_>) -> Picks {
        let near = self.widened(ranges, reach);
        let is_near = |position: &usize| near.iter().any(|range| range.contains(position));
        let mut picks = Picks::new(self.commits.len());
        for position in (0..self.lines.len()).filter(is_near) {
            picks.every_step(&self.lines[position], edit);
        }
        let numbers = |on_side: &dyn Fn(&GroupLine) -> bool| {
            (0..)
                .zip(positions(&self.lines, on_side))
                .filter(|(_, position)| is_near(position))
                .map(|(number, _)| number)
                .collect::<Vec<u32>>()
        };
        for (commit, pick) in picks.0.iter_mut().enumerate() {
            pick.lines
                .removed
                .extend(numbers(&|line| line.is_before(commit)));
            pick.lines
                .added
                .extend(numbers(&|line| line.is_after(commit)));
        }
        picks
    }

    fn widened(&self, ranges: &[Range<usize>], reach: usize) -> Vec<Range<usize>> {
        let spots = self.spots();
        ranges
            .iter()
            .map(|range| {
                let first = spots.partition_point(|spot| spot.end < range.start);
                let last = spots.partition_point(|spot| spot.start <= range.end);
                let start = match first.saturating_sub(reach) {
                    0 => 0,
                    first => spots
                        .get(first)
                        .map_or(range.start, |spot| spot.start.min(range.start)),
                };
                let end = match last + reach {
                    0 if !spots.is_empty() => range.end,
                    last if last >= spots.len() => self.lines.len(),
                    last => spots[last - 1].end.max(range.end),
                };
                start..end
            })
            .collect()
    }

    fn left_open(&self, wanted: &BTreeSet<OpenLine>) -> Vec<Range<usize>> {
        let current = self.last_commit_lines();
        self.open_changes(&self.reviewed.text)
            .into_iter()
            .filter(|(_, lines)| lines.iter().any(|line| wanted.contains(line)))
            .filter_map(|(change, _)| {
                let before = change.before.map(|line| self.reviewed_lines[index(line)]);
                span_of(before.chain(change.after.map(|line| current[index(line)])))
            })
            .collect()
    }

    fn open_changes(&self, reviewed: &[u8]) -> Vec<(Change, Vec<OpenLine>)> {
        let from_base = changes(&self.base, reviewed);
        let from_group = changes(&self.reviewed.text, reviewed);
        let removed = |line| {
            if let Some(base) = before_line(&from_base, line) {
                return Some(OpenLine::RemovedFromBase(base));
            }
            let line = before_line(&from_group, line)?;
            match &self.lines[self.reviewed_lines[index(line)]].origin {
                Origin::Added(added) => Some(OpenLine::RemovedFromCommit(added.step)),
                _ => None,
            }
        };
        changes(reviewed, self.current())
            .into_iter()
            .map(|change| {
                let lines = change
                    .before
                    .clone()
                    .filter_map(removed)
                    .chain(change.after.clone().map(OpenLine::Added))
                    .collect();
                (change, lines)
            })
            .collect()
    }

    fn open_lines(&self, reviewed: &[u8]) -> BTreeSet<OpenLine> {
        self.open_changes(reviewed)
            .into_iter()
            .flat_map(|(_, lines)| lines)
            .collect()
    }

    fn left_read(&self, wanted: &LineSelection) -> Vec<Range<usize>> {
        let base = self.base_lines();
        let open = changes(&self.reviewed.text, self.current());
        changes(&self.base, &self.reviewed.text)
            .into_iter()
            .filter(|change| {
                change
                    .before
                    .clone()
                    .any(|line| wanted.removed.contains(&line))
                    || change
                        .after
                        .clone()
                        .filter_map(|line| after_line(&open, line))
                        .any(|line| wanted.added.contains(&line))
            })
            .filter_map(|change| {
                let before = change.before.map(|line| base[index(line)]);
                span_of(before.chain(change.after.map(|line| self.reviewed_lines[index(line)])))
            })
            .collect()
    }

    fn last_commit_lines(&self) -> Vec<usize> {
        positions(&self.lines, GroupLine::is_in_last_commit)
    }

    fn base_lines(&self) -> Vec<usize> {
        positions(&self.lines, |line| matches!(line.origin, Origin::Base(_)))
    }

    fn spots(&self) -> Vec<Range<usize>> {
        let mut spots: Vec<Range<usize>> = Vec::new();
        for index in positions(&self.lines, GroupLine::is_changed) {
            match spots.last_mut() {
                Some(spot) if spot.end == index => spot.end += 1,
                _ => spots.push(index..index + 1),
            }
        }
        spots
    }
}

fn span_of(lines: impl Iterator<Item = usize>) -> Option<Range<usize>> {
    lines.fold(None, |span, line| {
        let span = span.unwrap_or(line..line + 1);
        Some(span.start.min(line)..span.end.max(line + 1))
    })
}

fn reviewed_version(base: &[u8], lines: &[GroupLine]) -> Reviewed {
    let default = lines
        .iter()
        .find_map(|line| line.author().or(line.removed_by()))
        .cloned()
        .unwrap_or_default();
    let mut rebuild = Rebuild::with_default(default.clone());
    for line in lines {
        if line.is_reviewed() {
            rebuild.push(&line.text, line.author().unwrap_or(&default));
        } else if let (Origin::Base(base), Some(author)) = (&line.origin, line.removed_by()) {
            rebuild.remove(*base, author);
        }
    }
    rebuild.finish(base)
}

fn group_lines(base: &[u8], commits: &[CommitVersions]) -> Vec<GroupLine> {
    let mut lines = (0..)
        .zip(
            Lines::new(base)
                .get(0..Lines::new(base).len())
                .unwrap_or_default(),
        )
        .map(|(number, text)| GroupLine {
            text: text.to_vec(),
            origin: Origin::Base(number),
            removed: None,
            restored: Vec::new(),
        })
        .collect();
    for (index, versions) in commits.iter().enumerate() {
        lines = CommitLines {
            commit: index,
            before: before(base, commits, index),
            versions,
        }
        .applied_to(lines);
    }
    lines
}

struct CommitLines<'a> {
    commit: usize,
    before: &'a [u8],
    versions: &'a CommitVersions,
}

impl CommitLines<'_> {
    fn applied_to(&self, mut lines: Vec<GroupLine>) -> Vec<GroupLine> {
        let CommitVersions { reviewed, current } = self.versions;
        let edits = changes(self.before, current);
        let read = HunkReview::new(self.before, &reviewed.text, current)
            .attributed(&reviewed.attribution)
            .reviewed_lines();
        let before_lines = positions(&lines, GroupLine::is_in_last_commit);
        let added = self.additions(&edits, &read.added);
        let mut additions = BTreeMap::new();
        for (change, texts) in edits.iter().zip(added) {
            let after = match change.before.end {
                0 => 0,
                end => before_lines[index(end - 1)] + 1,
            };
            additions.insert(after, texts);
        }
        let removed = edits
            .iter()
            .flat_map(|change| change.before.clone())
            .map(|line| (before_lines[index(line)], line));
        for (position, number) in removed {
            lines[position].removed = Some(ReadStep {
                step: Step {
                    commit: self.commit,
                    line: number,
                },
                read_by: read.removed.get(&number).cloned(),
            });
        }
        let mut applied = with_insertions(lines, additions);
        let open = changes(&reviewed.text, current);
        let current_lines = positions(&applied, GroupLine::is_in_last_commit);
        for number in open.iter().flat_map(|change| change.after.clone()) {
            if let Some(before) = before_line(&edits, number)
                && let Some(author) = read.removed.get(&before)
            {
                applied[current_lines[index(number)]]
                    .restored
                    .push(Restored {
                        commit: self.commit,
                        before,
                        current: number,
                        read_by: author.clone(),
                    });
            }
        }
        self.with_outdated(applied, &open, &current_lines)
    }

    fn additions(&self, edits: &[Change], read: &BTreeMap<u32, MarkAuthor>) -> Vec<Vec<GroupLine>> {
        let current = Lines::new(&self.versions.current);
        edits
            .iter()
            .map(|change| {
                change
                    .after
                    .clone()
                    .zip(current.get(change.after.clone()).unwrap_or_default())
                    .map(|(line, text)| GroupLine {
                        text: text.to_vec(),
                        origin: Origin::Added(ReadStep {
                            step: Step {
                                commit: self.commit,
                                line,
                            },
                            read_by: read.get(&line).cloned(),
                        }),
                        removed: None,
                        restored: Vec::new(),
                    })
                    .collect()
            })
            .collect()
    }

    fn with_outdated(
        &self,
        lines: Vec<GroupLine>,
        open: &[Change],
        current_lines: &[usize],
    ) -> Vec<GroupLine> {
        let reviewed = &self.versions.reviewed;
        let texts = Lines::new(&reviewed.text);
        let from_before = changes(self.before, &reviewed.text);
        let before_lines = positions(&lines, |line| line.is_before(self.commit));
        let mut outdated: BTreeMap<usize, Vec<GroupLine>> = BTreeMap::new();
        let mut after = 0;
        for (line, text) in (0..).zip(texts.get(0..texts.len()).unwrap_or_default()) {
            if let Some(before) = before_line(&from_before, line) {
                after = before_lines[index(before)] + 1;
            } else if let Some(current) = after_line(open, line) {
                after = current_lines[index(current)] + 1;
            } else {
                outdated.entry(after).or_default().push(GroupLine {
                    text: text.to_vec(),
                    origin: Origin::Outdated(
                        Step {
                            commit: self.commit,
                            line,
                        },
                        reviewed.attribution.added_by(line).clone(),
                    ),
                    removed: None,
                    restored: Vec::new(),
                });
            }
        }
        with_insertions(lines, outdated)
    }
}

fn with_insertions(
    lines: Vec<GroupLine>,
    mut insertions: BTreeMap<usize, Vec<GroupLine>>,
) -> Vec<GroupLine> {
    let mut placed = insertions.remove(&0).unwrap_or_default();
    for (position, line) in (1..).zip(lines) {
        placed.push(line);
        placed.extend(insertions.remove(&position).unwrap_or_default());
    }
    placed
}

fn before<'a>(base: &'a [u8], commits: &'a [CommitVersions], commit: usize) -> &'a [u8] {
    match commit {
        0 => base,
        _ => &commits[commit - 1].current,
    }
}

fn positions(lines: &[GroupLine], select: impl Fn(&GroupLine) -> bool) -> Vec<usize> {
    (0..lines.len())
        .filter(|index| select(&lines[*index]))
        .collect()
}

fn index(line: u32) -> usize {
    usize::try_from(line).unwrap_or(usize::MAX)
}

#[cfg(test)]
#[path = "group.tests.rs"]
mod tests;
