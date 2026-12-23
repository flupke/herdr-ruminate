use super::*;
use crate::Post;

fn book(unit: &str, comments: &[&str]) -> ReviewThreads {
    let mut book = ReviewThreads::new(unit.into());
    for comment in comments {
        book.post(Post::to_round(comment, (*comment).to_owned(), None, None))
            .unwrap();
    }
    book
}

fn texts(books: &ThreadBooks) -> Vec<&str> {
    books
        .threads()
        .map(|thread| thread.messages[0].text.as_str())
        .collect()
}

#[test]
fn threads_follow_the_order_of_the_commits_whatever_loads_first() {
    let mut books = ThreadBooks::default();
    books.show(vec!["a".into(), "b".into(), "c".into()]);
    books.load(&book("c", &["on c"]));
    books.load(&book("a", &["on a"]));
    books.load(&book("elsewhere", &["unseen"]));
    books.load(&book("b", &["on b"]));
    assert_eq!(texts(&books), ["on a", "on b", "on c"]);

    books.load(&book("b", &["on b", "again"]));
    assert_eq!(texts(&books), ["on a", "on b", "again", "on c"]);

    books.show(vec!["b".into()]);
    assert_eq!(texts(&books), ["on b", "again"]);
}

#[test]
fn a_new_comment_waits_for_the_threads_of_the_last_commit() {
    let mut books = ThreadBooks::default();
    books.show(vec!["a".into(), "b".into()]);
    books.load(&book("a", &["on a"]));
    assert_eq!(books.newest(), None);

    let last = book("b", &[]);
    books.load(&last);
    assert_eq!(books.newest(), Some(&last));
}
