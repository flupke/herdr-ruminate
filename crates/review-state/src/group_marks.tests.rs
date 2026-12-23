use review_hunks::{HunkMark, LineSelection};
use review_repository::repository::{ChangeId, ChangedFile, CommitRange, Repository, Snapshot};
use review_store::ReviewStore;
use review_test_support::{JjFixture, JjLayout, complete_repository_snapshot};
use review_types::MarkAuthor;

use crate::{ReviewDiff, ReviewStatus, ReviewTracker, RowChange};

const FILE: &str = "file.txt";
const LINES: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n";

struct CommitsFixture {
    jj: JjFixture,
    _state: tempfile::TempDir,
    repository: Repository,
    tracker: ReviewTracker,
    changes: Vec<String>,
}

fn with(edits: &[(&str, &str)]) -> String {
    edits.iter().fold(format!("\n{LINES}"), |text, (from, to)| {
        text.replacen(&format!("\n{from}\n"), &format!("\n{to}\n"), 1)
    })[1..]
        .to_owned()
}

impl CommitsFixture {
    fn new(base: &str, commits: &[&str]) -> Self {
        let fixture = Self::on(|jj| jj.write(FILE, base.as_bytes()));
        commits.iter().fold(fixture, |fixture, text| {
            fixture.commit(|jj| jj.write(FILE, text.as_bytes()))
        })
    }

    fn on(base: impl Fn(&JjFixture)) -> Self {
        let jj = JjFixture::new(JjLayout::NonColocated);
        base(&jj);
        let state = tempfile::tempdir().unwrap();
        let repository = Repository::discover(jj.root())
            .unwrap()
            .with_state_root(state.path());
        let tracker = ReviewTracker::new(
            repository.clone(),
            ReviewStore::open(state.path(), jj.root()).unwrap(),
        );
        Self {
            jj,
            _state: state,
            repository,
            tracker,
            changes: Vec::new(),
        }
    }

    fn commit(mut self, write: impl Fn(&JjFixture)) -> Self {
        self.jj
            .new_change(&format!("commit {}", self.changes.len() + 1));
        write(&self.jj);
        self.changes.push(self.jj.change_id());
        self
    }

    fn group(&self) -> Snapshot {
        let range = CommitRange {
            first: ChangeId::from(self.changes[0].clone()),
            last: ChangeId::from(self.changes.last().unwrap().clone()),
        };
        self.repository.edit_range(&range).unwrap();
        self.repository.set_range(Some(range));
        self.snapshot()
    }

    fn alone(&self, commit: usize) -> Snapshot {
        self.repository.set_range(None);
        self.jj.edit(&self.changes[commit]);
        self.snapshot()
    }

    fn snapshot(&self) -> Snapshot {
        complete_repository_snapshot(&self.repository)
    }

    /// Rewrites a commit's file. jj rebases the commits above, whose conflicts `resolved` settles.
    fn amend(&self, commit: usize, text: &str, resolved: &[(usize, &str)]) {
        for (commit, text) in std::iter::once(&(commit, text)).chain(resolved) {
            self.jj.edit(&self.changes[*commit]);
            self.jj.write(FILE, text.as_bytes());
            self.jj.change_id();
        }
        self.jj.edit(self.changes.last().unwrap());
    }

    fn mark(&self, snapshot: &Snapshot) {
        for file in &snapshot.files {
            self.tracker
                .mark(snapshot, file, &MarkAuthor::Reviewer)
                .unwrap();
        }
    }

    fn mark_open_hunk(&self, snapshot: &Snapshot, index: usize) {
        let file = only_file(snapshot);
        let hunk = self.diff(snapshot).hunks.open[index].span.clone();
        self.tracker
            .mark_hunk(
                snapshot,
                file,
                &HunkMark::Review(hunk),
                &MarkAuthor::Reviewer,
            )
            .unwrap();
    }

    fn diff(&self, snapshot: &Snapshot) -> ReviewDiff {
        self.tracker.diff(snapshot, only_file(snapshot)).unwrap()
    }

    fn open(&self, snapshot: &Snapshot) -> Vec<String> {
        let mut open = Vec::new();
        for file in &snapshot.files {
            for row in self
                .tracker
                .open_rows(snapshot, file)
                .unwrap()
                .into_iter()
                .flatten()
            {
                match row.change {
                    RowChange::Unchanged => {}
                    RowChange::Removed => open.push(format!("-{}", row.text)),
                    RowChange::Added => open.push(format!("+{}", row.text)),
                }
            }
        }
        open
    }

    fn statuses(&self, snapshot: &Snapshot) -> Vec<ReviewStatus> {
        let states = self.tracker.statuses(snapshot).unwrap();
        for (file, state) in snapshot.files.iter().zip(&states) {
            assert_eq!(&self.tracker.status(snapshot, file).unwrap(), state);
        }
        states.into_iter().map(|state| state.status).collect()
    }
}

fn only_file(snapshot: &Snapshot) -> &ChangedFile {
    let [file] = snapshot.files.as_slice() else {
        panic!("expected one file, got {:?}", snapshot.files);
    };
    file
}

#[test]
fn a_line_two_commits_rewrite_shows_once_and_is_read_in_both_once_marked() {
    let fixture = CommitsFixture::new(
        LINES,
        &[&with(&[("2", "B")]), &with(&[("2", "C"), ("14", "x")])],
    );
    let group = fixture.group();
    assert_eq!(fixture.open(&group), ["-2", "+C", "-14", "+x"]);

    fixture.mark_open_hunk(&group, 0);

    assert_eq!(fixture.open(&group), ["-14", "+x"]);
    assert_eq!(fixture.statuses(&group), [ReviewStatus::PartiallyReviewed]);
    assert_eq!(
        fixture.statuses(&fixture.alone(0)),
        [ReviewStatus::Reviewed]
    );
    assert_eq!(fixture.open(&fixture.alone(1)), ["-14", "+x"]);
}

#[test]
fn the_lines_of_a_group_diff_name_their_commits_even_in_a_file_some_do_not_touch() {
    let other = "other\n";
    let first = with(&[("2", "B")]);
    let fixture = CommitsFixture::new(LINES, &[&first])
        .commit(|jj| jj.write("other.txt", other.as_bytes()))
        .commit(|jj| jj.write(FILE, with(&[("2", "B"), ("14", "x")]).as_bytes()));
    let group = fixture.group();
    let file = group
        .files
        .iter()
        .find(|file| file.review_path().display() == FILE)
        .unwrap();

    let commits = fixture
        .tracker
        .diff(&group, file)
        .unwrap()
        .line_commits
        .unwrap();

    assert_eq!(commits.added.values().copied().collect::<Vec<_>>(), [0, 2]);
}

#[test]
fn a_line_reopened_in_the_group_is_open_in_each_commit() {
    let fixture = CommitsFixture::new(
        LINES,
        &[&with(&[("2", "B")]), &with(&[("2", "C"), ("14", "x")])],
    );
    let group = fixture.group();
    fixture.mark(&group);
    assert_eq!(fixture.statuses(&group), [ReviewStatus::Reviewed]);

    let hunk = fixture.diff(&group).hunks.reviewed[0].span.clone();
    fixture
        .tracker
        .mark_hunk(
            &group,
            only_file(&group),
            &HunkMark::Unreview(hunk),
            &MarkAuthor::Reviewer,
        )
        .unwrap();

    assert_eq!(fixture.open(&group), ["-2", "+C"]);
    assert_eq!(fixture.open(&fixture.alone(0)), ["-2", "+B"]);
    assert_eq!(fixture.open(&fixture.alone(1)), ["-B", "+C"]);
}

#[test]
fn a_group_shows_what_its_commits_left_to_read() {
    let fixture = CommitsFixture::new(LINES, &[&with(&[("2", "B")]), &with(&[("2", "C")])]);
    fixture.mark(&fixture.alone(0));

    let group = fixture.group();
    assert_eq!(fixture.open(&group), ["-B", "+C"]);

    fixture.mark(&fixture.alone(1));
    let group = fixture.group();
    assert_eq!(fixture.open(&group), [""; 0]);
    assert_eq!(fixture.statuses(&group), [ReviewStatus::Reviewed]);
}

#[test]
fn finishing_a_file_reads_the_text_its_commits_added_then_deleted() {
    let fixture = CommitsFixture::new(
        LINES,
        &[
            &with(&[("2", "2\nshort-lived")]),
            &with(&[("8", "x"), ("16", "y")]),
        ],
    );
    let group = fixture.group();

    fixture.mark_open_hunk(&group, 0);
    assert_eq!(fixture.open(&fixture.alone(0)), ["+short-lived"]);

    let group = fixture.group();
    fixture.mark_open_hunk(&group, 0);
    assert_eq!(
        fixture.statuses(&fixture.alone(0)),
        [ReviewStatus::Reviewed]
    );
    assert_eq!(
        fixture.statuses(&fixture.alone(1)),
        [ReviewStatus::Reviewed]
    );
}

#[test]
fn amending_a_commit_reopens_only_what_changed() {
    let (first, second) = (with(&[("2", "B")]), with(&[("2", "B"), ("14", "x")]));
    let fixture = CommitsFixture::new(LINES, &[&first, &second]);
    fixture.mark(&fixture.group());

    fixture.amend(0, &with(&[("2", "B"), ("8", "new")]), &[]);

    let group = fixture.group();
    assert_eq!(fixture.open(&group), ["-8", "+new"]);
    assert_eq!(fixture.statuses(&group), [ReviewStatus::ChangedSinceReview]);
    assert_eq!(
        fixture.statuses(&fixture.alone(1)),
        [ReviewStatus::Reviewed]
    );
}

#[test]
fn amending_a_line_that_a_later_commit_rewrites_reopens_it() {
    let texts = [with(&[("2", "B")]), with(&[("2", "C")])];
    let fixture = CommitsFixture::new(LINES, &[&texts[0], &texts[1]]);
    fixture.mark(&fixture.group());

    fixture.amend(0, &with(&[("2", "other")]), &[(1, &texts[1])]);

    let group = fixture.group();
    let (added, removed): (Vec<_>, Vec<_>) = fixture
        .open(&group)
        .into_iter()
        .partition(|line| line.starts_with('+'));
    assert_eq!(added, ["+C"]);
    assert!(removed[0].starts_with("-<<<<<<<"), "{removed:?}");
    fixture.mark(&group);
    assert_eq!(fixture.statuses(&fixture.group()), [ReviewStatus::Reviewed]);
}

#[test]
fn a_rebase_keeps_the_marks_and_an_inserted_commit_opens_its_lines_only() {
    let fixture = CommitsFixture::new(LINES, &[&with(&[("2", "B")]), &with(&[("2", "C")])]);
    fixture.mark(&fixture.group());

    fixture.jj.jj([
        "new",
        "--no-edit",
        "--insert-before",
        &fixture.changes[0],
        "-m",
        "below",
    ]);
    fixture.jj.edit("subject(below)");
    fixture
        .jj
        .write(FILE, with(&[("14", "upstream")]).as_bytes());
    let group = fixture.group();
    assert_eq!(fixture.statuses(&group), [ReviewStatus::Reviewed]);

    fixture.jj.jj([
        "new",
        "--insert-after",
        &fixture.changes[0],
        "-m",
        "between",
    ]);
    fixture.jj.write(
        FILE,
        with(&[("2", "B"), ("8", "inserted"), ("14", "upstream")]).as_bytes(),
    );
    let group = fixture.group();
    assert_eq!(group.identity.commits().len(), 3);
    assert_eq!(fixture.open(&group), ["-8", "+inserted"]);
}

#[test]
fn marks_follow_a_file_that_the_group_renames() {
    let fixture = CommitsFixture::new(LINES, &[&with(&[("2", "B")])])
        .commit(|jj| jj.rename(FILE, "renamed.txt"))
        .commit(|jj| jj.write("renamed.txt", with(&[("2", "C")]).as_bytes()));
    let group = fixture.group();
    assert_eq!(only_file(&group).display_path, "file.txt => renamed.txt");
    assert_eq!(fixture.open(&group), ["-2", "+C"]);

    fixture.mark_open_hunk(&group, 0);

    for commit in 0..3 {
        let alone = fixture.alone(commit);
        assert_eq!(
            fixture.statuses(&alone),
            [ReviewStatus::Reviewed],
            "commit {commit}"
        );
    }
}

fn file_at<'a>(snapshot: &'a Snapshot, path: &str) -> &'a ChangedFile {
    snapshot
        .files
        .iter()
        .find(|file| file.review_path().display() == path)
        .unwrap()
}

#[test]
fn marking_a_copied_file_leaves_the_commits_of_its_source_to_read() {
    let source = with(&[("2", "B")]);
    let copied_first = CommitsFixture::new(LINES, &[])
        .commit(|jj| jj.write("copy.txt", with(&[("14", "copied")]).as_bytes()))
        .commit(|jj| jj.write(FILE, source.as_bytes()));
    let copied_last = CommitsFixture::new(LINES, &[&source]).commit(|jj| {
        jj.write(FILE, with(&[("2", "B"), ("14", "x")]).as_bytes());
        jj.write("copy.txt", LINES.as_bytes());
    });

    for (fixture, copy, edits) in [(copied_first, 0, 1), (copied_last, 1, 0)] {
        let group = fixture.group();
        let copied = file_at(&group, "copy.txt");
        assert_eq!(copied.old_path.as_ref().unwrap().display(), FILE);

        fixture
            .tracker
            .mark(&group, copied, &MarkAuthor::Reviewer)
            .unwrap();

        let status = |snapshot: &Snapshot, path| {
            let file = file_at(snapshot, path);
            fixture.tracker.status(snapshot, file).unwrap().status
        };
        assert_eq!(status(&group, "copy.txt"), ReviewStatus::Reviewed);
        assert_eq!(status(&group, FILE), ReviewStatus::Unreviewed);
        assert_eq!(
            status(&fixture.alone(copy), "copy.txt"),
            ReviewStatus::Reviewed
        );
        assert_eq!(
            status(&fixture.alone(edits), FILE),
            ReviewStatus::Unreviewed
        );
    }
}

#[test]
fn marking_a_file_added_under_a_renamed_one_s_old_name_leaves_the_renamed_one_to_read() {
    let fixture = CommitsFixture::new(LINES, &[])
        .commit(|jj| {
            jj.rename(FILE, "renamed.txt");
            jj.write("renamed.txt", with(&[("2", "B")]).as_bytes());
        })
        .commit(|jj| jj.write(FILE, b"another file\n"));
    let group = fixture.group();

    fixture
        .tracker
        .mark(&group, file_at(&group, FILE), &MarkAuthor::Reviewer)
        .unwrap();

    let status = |path| {
        let file = file_at(&group, path);
        fixture.tracker.status(&group, file).unwrap().status
    };
    assert_eq!(status(FILE), ReviewStatus::Reviewed);
    assert_eq!(status("renamed.txt"), ReviewStatus::Unreviewed);
}

#[test]
fn a_deletion_that_is_a_rename_of_the_group_is_read_with_the_renamed_file() {
    let fixture = CommitsFixture::new(LINES, &[])
        .commit(|jj| jj.rename(FILE, "renamed.txt"))
        .commit(|jj| jj.write("renamed.txt", b"written again\n"));
    let group = fixture.group();
    let mark = |path| {
        let file = file_at(&group, path);
        fixture.tracker.mark(&group, file, &MarkAuthor::Reviewer)
    };
    assert_eq!(file_at(&group, FILE).new_path, None);

    let refusal = mark(FILE).unwrap_err().to_string();
    assert!(refusal.contains("renamed.txt"), "{refusal}");
    assert_eq!(
        fixture.statuses(&group),
        [ReviewStatus::Unreviewed, ReviewStatus::Unreviewed]
    );

    mark("renamed.txt").unwrap();
    assert_eq!(
        fixture.statuses(&group),
        [ReviewStatus::Reviewed, ReviewStatus::Reviewed]
    );
}

#[test]
fn a_rename_left_to_read_keeps_the_file_open() {
    let fixture = CommitsFixture::new(LINES, &[&with(&[("2", "B")])])
        .commit(|jj| jj.rename(FILE, "renamed.txt"));
    fixture.mark(&fixture.alone(0));

    let group = fixture.group();
    assert_eq!(fixture.statuses(&group), [ReviewStatus::PartiallyReviewed]);

    fixture.mark(&group);
    assert_eq!(
        fixture.statuses(&fixture.alone(1)),
        [ReviewStatus::Reviewed]
    );
}

#[test]
fn a_binary_file_is_read_once_every_commit_that_touches_it_is() {
    let fixture = CommitsFixture::on(|jj| jj.write("image", b"\0base"))
        .commit(|jj| jj.write("image", b"\0first"))
        .commit(|jj| jj.write("image", b"\0second"));
    fixture.mark(&fixture.alone(0));
    let group = fixture.group();
    assert_eq!(fixture.statuses(&group), [ReviewStatus::PartiallyReviewed]);

    fixture.mark(&group);
    assert_eq!(fixture.statuses(&group), [ReviewStatus::Reviewed]);
    assert_eq!(
        fixture.statuses(&fixture.alone(1)),
        [ReviewStatus::Reviewed]
    );

    let group = fixture.group();
    fixture.tracker.unreview(&group, only_file(&group)).unwrap();
    assert_eq!(
        fixture.statuses(&fixture.alone(0)),
        [ReviewStatus::Unreviewed]
    );
    assert_eq!(
        fixture.statuses(&fixture.alone(1)),
        [ReviewStatus::Unreviewed]
    );
}

#[test]
fn a_file_added_or_deleted_by_the_group_is_marked_in_the_commits_that_did() {
    let fixture = CommitsFixture::on(|jj| jj.write("deleted", b"1\n2\n"))
        .commit(|jj| {
            jj.write("added", b"a\n");
            jj.write("deleted", b"1\n");
        })
        .commit(|jj| {
            jj.write("added", b"a\nb\n");
            jj.remove("deleted");
        });
    let group = fixture.group();
    assert_eq!(fixture.open(&group), ["+a", "+b", "-1", "-2"]);

    for file in &group.files {
        let every = fixture
            .tracker
            .lines(&group, file)
            .unwrap()
            .open_selection();
        fixture
            .tracker
            .accept_lines(&group, file, &every, &MarkAuthor::Jev)
            .unwrap();
    }

    for commit in 0..2 {
        let alone = fixture.alone(commit);
        assert_eq!(fixture.statuses(&alone), [ReviewStatus::Reviewed; 2]);
        for file in &alone.files {
            assert_eq!(
                fixture.tracker.whole_file_author(&alone, file).unwrap(),
                Some(MarkAuthor::Jev)
            );
        }
    }
}

#[test]
fn a_copy_of_a_group_s_marks_holds_those_of_every_commit() {
    let fixture = CommitsFixture::new(LINES, &[&with(&[("2", "B")]), &with(&[("2", "C")])]);
    let group = fixture.group();
    fixture.mark(&group);
    let directory = tempfile::tempdir().unwrap();

    let copy = fixture
        .tracker
        .copy_into(&group.identity, directory.path())
        .unwrap();
    copy.reopen_lines(
        &group,
        only_file(&group),
        &LineSelection {
            removed: [1].into(),
            added: [1].into(),
        },
    )
    .unwrap();

    assert_eq!(
        copy.statuses(&group).unwrap()[0].status,
        ReviewStatus::Unreviewed
    );
    assert_eq!(fixture.statuses(&group), [ReviewStatus::Reviewed]);
}

#[test]
fn a_mark_is_refused_once_the_group_s_commits_moved() {
    let fixture = CommitsFixture::new(LINES, &[&with(&[("2", "B")]), &with(&[("14", "x")])]);
    let group = fixture.group();
    let file = only_file(&group);
    let records = fixture.tracker.mark_records(&group, file).unwrap();
    fixture
        .jj
        .jj(["describe", "-r", &fixture.changes[0], "-m", "amended"]);

    let marked = fixture.tracker.mark(&group, file, &MarkAuthor::Reviewer);
    let marked_by_jev =
        fixture
            .tracker
            .mark_unless_changed(&group, file, &MarkAuthor::Jev, &records);

    assert!(marked.is_err());
    assert!(marked_by_jev.is_err());
    assert_eq!(
        fixture.statuses(&fixture.group()),
        [ReviewStatus::Unreviewed]
    );
}
