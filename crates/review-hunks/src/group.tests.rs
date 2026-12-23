use super::*;
use crate::Attribution;

const NOTHING: LineSelection = LineSelection {
    removed: BTreeSet::new(),
    added: BTreeSet::new(),
};

fn group(texts: &[&str], reviewed: &[&str]) -> GroupReview {
    GroupReview::new(
        texts[0].into(),
        texts[1..]
            .iter()
            .zip(reviewed)
            .map(|(current, reviewed)| CommitVersions {
                reviewed: Reviewed {
                    text: (*reviewed).into(),
                    attribution: Attribution::default(),
                },
                current: (*current).into(),
            })
            .collect(),
    )
}

fn reviewed_text(group: &GroupReview) -> &str {
    std::str::from_utf8(&group.reviewed().text).unwrap()
}

fn commits_read(group: &GroupReview) -> Vec<&str> {
    group
        .commits
        .iter()
        .map(|commit| std::str::from_utf8(&commit.reviewed.text).unwrap())
        .collect()
}

fn select(removed: &[u32], added: &[u32]) -> LineSelection {
    LineSelection {
        removed: removed.iter().copied().collect(),
        added: added.iter().copied().collect(),
    }
}

fn marked(group: &GroupReview, lines: &LineSelection, author: &MarkAuthor) -> GroupReview {
    let version = group.review().accept_lines(lines, author).unwrap();
    group.with_versions(group.accept(&version, author))
}

fn open(group: &GroupReview) -> LineSelection {
    open_after(group, group.review().reviewed)
}

#[test]
fn a_line_two_commits_rewrite_shows_what_is_left_to_read_of_it() {
    let texts = ["1\nA\n3\n", "1\nB\n3\n", "1\nC\n3\n"];

    for (read, expected) in [
        ([texts[0], texts[1]], "1\nA\n3\n"),
        ([texts[1], texts[1]], "1\nB\n3\n"),
        ([texts[0], texts[2]], "1\nA\nC\n3\n"),
        ([texts[1], texts[2]], "1\nC\n3\n"),
    ] {
        assert_eq!(reviewed_text(&group(&texts, &read)), expected, "{read:?}");
    }
}

#[test]
fn a_line_changed_and_changed_back_leaves_nothing_to_read_once_both_commits_are_read() {
    let texts = ["1\nA\n3\n", "1\nB\n3\n", "1\nA\n3\n"];

    assert_eq!(
        reviewed_text(&group(&texts, &[texts[1], texts[2]])),
        "1\nA\n3\n"
    );
}

#[test]
fn a_line_marked_by_halves_reads_its_steps_with_the_second_half() {
    let texts = ["1\nA\n3\nx\n", "1\nB\n3\nx\n", "1\nC\n3\ny\n"];
    let unread = group(&texts, &[texts[0], texts[1]]);

    let half = marked(&unread, &select(&[1], &[]), &MarkAuthor::Reviewer);
    assert_eq!(commits_read(&half), ["1\n3\nx\n", texts[1]]);

    let whole = marked(&half, &select(&[], &[1]), &MarkAuthor::Reviewer);
    assert_eq!(commits_read(&whole), [texts[1], "1\nC\n3\nx\n"]);
}

#[test]
fn a_group_shows_who_marked_each_commit_and_marks_with_its_own_author() {
    let texts = [
        "1\n2\n3\n4\n5\n",
        "one\n2\n3\n4\n5\n",
        "one\n2\n3\n4\nfive\n",
    ];
    let mut read = group(&texts, &[texts[1], texts[1]]);
    read.commits[0].reviewed.attribution = Attribution::uniform(MarkAuthor::Jev);
    let read = GroupReview::new(read.base, read.commits);

    let marked = marked(&read, &select(&[4], &[4]), &MarkAuthor::Reviewer);

    let lines = marked.review().reviewed_lines();
    assert_eq!(lines.added[&0], MarkAuthor::Jev);
    assert_eq!(lines.removed[&0], MarkAuthor::Jev);
    assert_eq!(lines.added[&4], MarkAuthor::Reviewer);
    assert_eq!(lines.removed[&4], MarkAuthor::Reviewer);
}

#[test]
fn a_line_an_amended_commit_rewrote_opens_again_and_can_be_marked() {
    let texts = ["1\nA\n3\n4\n", "1\nB\n3\n4\n", "1\nB\n3\nfour\n"];
    let amended = group(&texts, &["1\nold\n3\n4\n", texts[2]]);

    assert_eq!(reviewed_text(&amended), "1\nold\n3\nfour\n");

    let marked = marked(&amended, &select(&[], &[1]), &MarkAuthor::Reviewer);
    assert_eq!(commits_read(&marked), [texts[1], texts[2]]);
}

#[test]
fn text_an_amended_commit_dropped_shows_as_removed_until_it_is_marked() {
    let texts = ["1\n2\n", "1\n2\nadded\n", "one\n2\nadded\n"];
    let amended = group(&texts, &["1\ndropped\n2\nadded\n", texts[1]]);
    assert_eq!(reviewed_text(&amended), "1\ndropped\n2\nadded\n");

    let version = ReviewedVersion::Partial(Reviewed {
        text: b"1\n2\nadded\n".to_vec(),
        attribution: Attribution::default(),
    });
    let marked = amended.with_versions(amended.accept(&version, &MarkAuthor::Reviewer));

    assert_eq!(commits_read(&marked), [texts[1], texts[1]]);
}

#[test]
fn a_removal_an_amended_commit_took_back_shows_as_added_until_it_is_marked() {
    let texts = ["1\n2\n3\n", "1\n2\nthree\n", "one\n2\nthree\n"];
    let amended = group(&texts, &["1\nthree\n", texts[1]]);
    assert_eq!(reviewed_text(&amended), "1\nthree\n");

    let marked = marked(&amended, &select(&[], &[1]), &MarkAuthor::Reviewer);

    assert_eq!(commits_read(&marked), [texts[1], texts[1]]);
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(limit).unwrap()).unwrap()
    }

    fn edited(&mut self, text: &str) -> String {
        let mut lines = text.lines().map(str::to_owned).collect::<Vec<_>>();
        for _ in 0..=self.below(4) {
            let start = self.below(lines.len() + 1);
            let end = (start + self.below(3)).min(lines.len());
            let added = (0..self.below(4))
                .map(|_| ["}", "", "a", "b", "c", "d", "e"][self.below(7)].to_owned())
                .collect::<Vec<_>>();
            lines.splice(start..end, added);
        }
        lines.iter().flat_map(|line| [line, "\n"]).collect()
    }

    fn some_of(&mut self, lines: &LineSelection) -> LineSelection {
        let mut picked = |lines: &BTreeSet<u32>| {
            lines
                .iter()
                .copied()
                .filter(|_| self.below(2) == 0)
                .collect()
        };
        LineSelection {
            removed: picked(&lines.removed),
            added: picked(&lines.added),
        }
    }
}

struct Case {
    unread: GroupReview,
    texts: Vec<String>,
}

fn random_case(random: &mut Random) -> Case {
    let mut texts = vec!["a\n}\n\nb\n}\n\nc\n}\n\nd\n}\n".to_owned()];
    for _ in 0..2 + random.below(3) {
        let next = random.edited(texts.last().unwrap());
        texts.push(next);
    }
    let names = texts.iter().map(String::as_str).collect::<Vec<_>>();
    Case {
        unread: group(&names, &names[..names.len() - 1]),
        texts,
    }
}

fn randomly_read(random: &mut Random, case: &Case, amended: bool) -> GroupReview {
    let commits = case
        .unread
        .commits
        .iter()
        .zip(&case.texts)
        .map(|(commit, before)| {
            let marked = if amended && random.below(3) == 0 {
                random.edited(std::str::from_utf8(&commit.current).unwrap())
            } else {
                String::from_utf8(commit.current.clone()).unwrap()
            };
            let review = HunkReview::new(before.as_bytes(), before.as_bytes(), marked.as_bytes());
            let every = changes(before.as_bytes(), marked.as_bytes())
                .into_iter()
                .fold(NOTHING, |mut lines, change| {
                    lines.removed.extend(change.before);
                    lines.added.extend(change.after);
                    lines
                });
            let text = match review.accept_lines(&random.some_of(&every), &MarkAuthor::Reviewer) {
                None | Some(ReviewedVersion::Base) => before.clone().into_bytes(),
                Some(ReviewedVersion::Current(_)) => marked.into_bytes(),
                Some(ReviewedVersion::Partial(reviewed)) => reviewed.text,
            };
            CommitVersions {
                reviewed: Reviewed {
                    text,
                    attribution: Attribution::default(),
                },
                current: commit.current.clone(),
            }
        })
        .collect();
    GroupReview::new(case.unread.base.clone(), commits)
}

#[test]
fn any_chain_of_commits_goes_from_its_base_to_its_last_text() {
    let mut random = Random(11);
    for _ in 0..500 {
        let case = random_case(&mut random);
        let whole = ReviewedVersion::Current(Attribution::default());
        let read = case
            .unread
            .with_versions(case.unread.accept(&whole, &MarkAuthor::Reviewer));

        assert_eq!(reviewed_text(&case.unread), case.texts[0]);
        assert_eq!(&reviewed_text(&read), case.texts.last().unwrap());
    }
}

#[test]
fn a_marked_line_never_stays_open_and_a_reopened_one_is_open() {
    for amended in [false, true] {
        let mut random = Random(7);
        for round in 0..300 {
            let case = random_case(&mut random);
            let read = randomly_read(&mut random, &case, amended);

            let picked = random.some_of(&open(&read));
            if let Some(version) = read.review().accept_lines(&picked, &MarkAuthor::Reviewer) {
                let accepted = with_text(&read, &version);
                let wanted = open(&read).difference(&open_after(&read, &accepted));
                let marked = read.with_versions(read.accept(&version, &MarkAuthor::Reviewer));
                let left = common(&wanted, &open(&marked));
                assert_eq!(left, NOTHING, "marking, amended {amended}, round {round}");
            }

            let lines = read.review().reviewed_lines().selection();
            let picked = random.some_of(&lines);
            if let Some(version) = read.review().reopen_lines(&picked) {
                let text = with_text(&read, &version);
                let kept = HunkReview::new(&read.base, &text, read.current()).reviewed_lines();
                let wanted = lines.difference(&kept.selection());
                let reopened = read.with_versions(read.reopen(&version));
                let left = common(&wanted, &reopened.review().reviewed_lines().selection());
                assert_eq!(left, NOTHING, "reopening, amended {amended}, round {round}");
            }
        }
    }
}

fn with_text(group: &GroupReview, version: &ReviewedVersion) -> Vec<u8> {
    group.text_of(version).to_vec()
}

fn open_after(group: &GroupReview, reviewed: &[u8]) -> LineSelection {
    let review = HunkReview::new(&group.base, reviewed, group.current());
    let mut open = NOTHING;
    for change in changes(reviewed, group.current()) {
        open.removed.extend(
            change
                .before
                .filter_map(|line| review.base_numbering().base_line(line)),
        );
        open.added.extend(change.after);
    }
    open
}

fn common(first: &LineSelection, second: &LineSelection) -> LineSelection {
    LineSelection {
        removed: first
            .removed
            .intersection(&second.removed)
            .copied()
            .collect(),
        added: first.added.intersection(&second.added).copied().collect(),
    }
}

#[test]
fn each_line_of_the_diff_names_the_commit_that_wrote_or_removed_it() {
    let base = "a\nb\nc\nd\n";
    let group = group(
        &[base, "a\nB\nc\nd\n", "a\nC\nc\nnew\n"],
        &[base, "a\nB\nc\nd\n"],
    );
    assert_eq!(reviewed_text(&group), base);

    let commits = group.line_commits();

    assert_eq!(commits.added, BTreeMap::from([(1, 1), (3, 1)]));
    assert_eq!(commits.newest(Some(1..2), None), Some(0));
    assert_eq!(commits.newest(Some(3..4), None), Some(1));
    assert_eq!(commits.newest(Some(1..2), Some(1..2)), Some(1));
    assert_eq!(commits.newest(None, Some(2..3)), None);
}
