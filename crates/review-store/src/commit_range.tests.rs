use std::path::Path;

use review_repository::repository::{ChangeId, CommitRange};

use crate::ReviewStore;

fn range(first: &str, last: &str) -> CommitRange {
    CommitRange {
        first: ChangeId::from(first.to_owned()),
        last: ChangeId::from(last.to_owned()),
    }
}

#[test]
fn each_workspace_keeps_its_range_until_that_range_closes() {
    let state = tempfile::tempdir().unwrap();
    let repository = tempfile::tempdir().unwrap();
    let store = ReviewStore::open(state.path(), repository.path()).unwrap();
    let (one, other) = (Path::new("/one"), Path::new("/other"));
    let (old, new) = (range("a", "c"), range("b", "d"));
    store.save_commit_range(one, Some(&old)).unwrap();
    store.save_commit_range(other, Some(&old)).unwrap();
    store.save_commit_range(one, Some(&new)).unwrap();

    store.close_commit_range(one, &old).unwrap();
    store.close_commit_range(other, &old).unwrap();

    let reopened = ReviewStore::open(state.path(), repository.path()).unwrap();
    assert_eq!(reopened.commit_range(one).unwrap(), Some(new));
    assert_eq!(reopened.commit_range(other).unwrap(), None);
}
