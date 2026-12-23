use review_test_support::{JjFixture, JjLayout};

use crate::Error;
use crate::repository::{
    ChangeId, CommitRange, DiffStatistics, RangeRefusal, RepoPath, Repository, RevisionEdit,
    SnapshotIdentity,
};

const FILE: &str = "file.txt";

struct CommitsFixture {
    fixture: JjFixture,
    repository: Repository,
    changes: [String; 3],
}

impl CommitsFixture {
    fn new() -> Self {
        let fixture = JjFixture::new(JjLayout::NonColocated);
        fixture.write(FILE, b"one\ntwo\nthree\nfour\nfive\n");
        fixture.new_change("first");
        fixture.write(FILE, b"one\nTWO\nthree\nfour\nfive\n");
        let first = fixture.change_id();
        fixture.new_change("second");
        fixture.write(FILE, b"one\n2\nthree\nfour\nfive\n");
        let second = fixture.change_id();
        fixture.new_change("third");
        fixture.rename(FILE, "renamed.txt");
        let third = fixture.change_id();
        let repository = Repository::discover(fixture.root()).unwrap();
        Self {
            fixture,
            repository,
            changes: [first, second, third],
        }
    }

    fn range(&self, first: usize, last: usize) -> CommitRange {
        CommitRange {
            first: ChangeId::from(self.changes[first].clone()),
            last: ChangeId::from(self.changes[last].clone()),
        }
    }

    fn open(&self, first: usize, last: usize) {
        let range = self.range(first, last);
        assert_eq!(
            self.repository.edit_range(&range).unwrap(),
            RevisionEdit::Edited
        );
        self.repository.set_range(Some(range));
    }

    fn reviewed(&self) -> Vec<String> {
        titles(&self.repository.current_identity().unwrap())
    }
}

fn titles(identity: &SnapshotIdentity) -> Vec<String> {
    identity
        .commits()
        .iter()
        .map(|commit| commit.title().to_owned())
        .collect()
}

fn refusal(repository: &Repository, revset: &str) -> RangeRefusal {
    match repository.resolve_range(revset) {
        Err(Error::Range(refusal)) => refusal,
        other => panic!("expected a refused range, got {other:?}"),
    }
}

#[test]
fn a_group_reads_as_one_diff_from_before_its_first_commit() {
    let fixture = CommitsFixture::new();
    fixture.open(0, 2);

    let snapshot = fixture.repository.snapshot().unwrap();

    assert_eq!(titles(&snapshot.identity), ["first", "second", "third"]);
    assert_eq!(
        snapshot.identity.review_unit().as_str(),
        fixture.changes[2].as_str()
    );
    let [file] = snapshot.files.as_slice() else {
        panic!("expected one file, got {:?}", snapshot.files);
    };
    assert_eq!(file.display_path, "file.txt => renamed.txt");
    assert_eq!(
        file.statistics,
        DiffStatistics {
            lines_added: 1,
            lines_removed: 1,
        }
    );
    let diff = String::from_utf8(fixture.repository.diff(&snapshot, file).unwrap()).unwrap();
    assert!(diff.contains("\n-two\n+2\n"), "{diff}");
    assert!(!diff.contains("TWO"), "{diff}");
    let base = fixture
        .repository
        .base_file_at(&snapshot, &RepoPath::from_bytes(FILE))
        .unwrap();
    assert_eq!(base, b"one\ntwo\nthree\nfour\nfive\n");
}

#[test]
fn the_commits_of_a_group_read_as_each_does_alone() {
    let fixture = CommitsFixture::new();
    fixture.open(0, 2);
    let identity = fixture.repository.current_identity().unwrap();

    let commits = fixture
        .repository
        .commit_snapshots(identity.group().unwrap())
        .unwrap();

    let alone = fixture.changes.iter().map(|change| {
        fixture
            .repository
            .snapshot_of(&ChangeId::from(change.clone()))
            .unwrap()
            .unwrap()
    });
    assert_eq!(commits, alone.collect::<Vec<_>>());
}

#[test]
fn a_group_is_titled_by_its_ends_and_describes_every_commit() {
    let fixture = CommitsFixture::new();
    fixture.open(0, 2);
    let identity = fixture.repository.current_identity().unwrap();

    assert_eq!(identity.title(), "3 commits: first … third");
    let body = identity.description().lines().skip(1).collect::<String>();
    let places = ["first", "second", "third"].map(|title| body.find(title).unwrap());
    assert!(places.is_sorted(), "{body}");
    let shown = strip_ansi_escapes::strip_str(identity.display_id());
    let (first, last) = shown.split_once("..").unwrap();
    assert!(fixture.changes[0].starts_with(first) && fixture.changes[2].starts_with(last));
}

#[test]
fn opening_a_range_moves_the_working_copy_to_its_last_commit() {
    let fixture = CommitsFixture::new();

    fixture.open(0, 1);

    assert_eq!(fixture.fixture.change_id(), fixture.changes[1]);
    assert_eq!(fixture.reviewed(), ["first", "second"]);
}

#[test]
fn ranges_that_end_on_the_same_commit_are_different_checkpoints() {
    let fixture = CommitsFixture::new();
    let alone = fixture.repository.current_identity().unwrap();
    fixture.open(0, 2);
    let three = fixture.repository.current_identity().unwrap();
    fixture.open(1, 2);
    let two = fixture.repository.current_identity().unwrap();

    for (one, other) in [(&alone, &three), (&alone, &two), (&two, &three)] {
        assert!(!one.same_snapshot(other));
    }
}

#[test]
fn rewriting_the_commits_of_a_group_keeps_it_open() {
    let fixture = CommitsFixture::new();
    fixture.open(0, 2);

    fixture
        .fixture
        .jj(["describe", "-r", &fixture.changes[0], "-m", "amended"]);
    assert_eq!(fixture.reviewed(), ["amended", "second", "third"]);

    fixture.fixture.jj([
        "new",
        "--no-edit",
        "--insert-after",
        &fixture.changes[0],
        "-m",
        "inserted",
    ]);
    assert_eq!(
        fixture.reviewed(),
        ["amended", "inserted", "second", "third"]
    );

    fixture
        .fixture
        .jj(["new", "--no-edit", "root()", "-m", "other base"]);
    fixture.fixture.jj([
        "rebase",
        "-s",
        &fixture.changes[0],
        "-d",
        r#"subject("other base")"#,
    ]);
    assert_eq!(
        fixture.reviewed(),
        ["amended", "inserted", "second", "third"]
    );
}

#[test]
fn a_group_closes_for_good_when_the_working_copy_leaves_its_last_commit() {
    let fixture = CommitsFixture::new();
    fixture.open(0, 2);

    fixture.fixture.new_change("next");
    assert_eq!(fixture.reviewed(), ["next"]);
    assert_eq!(fixture.repository.range(), None);

    fixture.fixture.edit(&fixture.changes[2]);
    assert_eq!(fixture.reviewed(), ["third"]);
}

#[test]
fn a_group_closes_when_its_first_commit_goes_or_a_merge_enters_it() {
    let squashed = CommitsFixture::new();
    squashed.open(1, 2);
    squashed.fixture.jj([
        "squash",
        "--from",
        &squashed.changes[1],
        "--into",
        &squashed.changes[0],
        "--use-destination-message",
    ]);
    assert_eq!(squashed.reviewed(), ["third"]);

    let merged = CommitsFixture::new();
    merged.open(0, 2);
    merged
        .fixture
        .jj(["new", "--no-edit", "root()", "-m", "side"]);
    merged.fixture.jj([
        "rebase",
        "-s",
        &merged.changes[1],
        "-d",
        &merged.changes[0],
        "-d",
        r#"subject("side")"#,
    ]);
    assert_eq!(merged.reviewed(), ["third"]);
}

#[test]
fn a_revset_gives_the_range_between_its_ends() {
    let fixture = CommitsFixture::new();
    let [first, _, third] = &fixture.changes;

    let range = fixture
        .repository
        .resolve_range(&format!("{third} | {first}"))
        .unwrap();

    assert_eq!(range, fixture.range(0, 2));
}

#[test]
fn a_revset_jj_cannot_read_is_refused_with_what_jj_says() {
    let fixture = CommitsFixture::new();

    let error = fixture
        .repository
        .resolve_range("no-such-commit")
        .unwrap_err();

    assert!(error.to_string().contains("no-such-commit"), "{error}");
}

#[test]
fn a_revset_that_is_no_line_of_commits_is_refused_with_the_reason() {
    let fixture = CommitsFixture::new();
    let [first, second, third] = &fixture.changes;
    fixture
        .fixture
        .jj(["new", "--no-edit", first, "-m", "sibling"]);
    fixture.fixture.jj([
        "new",
        "--no-edit",
        third,
        r#"subject("sibling")"#,
        "-m",
        "merge",
    ]);

    assert_eq!(refusal(&fixture.repository, "none()"), RangeRefusal::Empty);
    assert_eq!(
        refusal(
            &fixture.repository,
            &format!(r#"{second} | subject("sibling")"#)
        ),
        RangeRefusal::SeveralLines
    );
    assert_eq!(
        refusal(
            &fixture.repository,
            &format!(r#"{first} | subject("merge")"#)
        ),
        RangeRefusal::Merge
    );
}
