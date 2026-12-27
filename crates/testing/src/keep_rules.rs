//! The rules a keeper of a session's lines holds, which the session tests'
//! in-memory keeper copies from the workshop's store. One check, run on
//! both, so the fake the session's tests run on cannot drift from the
//! store unseen. It names no workshop type: each side answers [`Keeper`]
//! in plain words, and the waits as a value of its own.

use std::fmt::Debug;

/// A keeper of a session's lines, in the words the rules need.
pub trait Keeper {
    /// What waits on the administrator, as the keeper holds it.
    type Waits: PartialEq + Debug + Default;
    /// Keeps a line saying `text`, and gives its number.
    fn append(&self, factory: &str, text: &str) -> i64;
    /// The texts of the last `limit` lines of `factory`.
    fn recent(&self, factory: &str, limit: u32) -> Vec<String>;
    fn set_answer(&self, factory: &str, id: i64, answer: &str);
    fn answer(&self, factory: &str, id: i64) -> Option<String>;
    /// Keeps the sender `one`'s message, posted at `at`, and gives its number.
    fn ask(&self, factory: &str, text: &str, at: i64) -> i64;
    /// Marks the messages with no answer at `at` and keeps a note `say`, if
    /// one is given. What was marked: number, sender, when it was posted.
    /// Empty when no note was asked for.
    fn leave(&self, factory: &str, at: i64, say: Option<&str>) -> Vec<(i64, String, i64)>;
    /// The marked messages among the last `limit` lines, and when each was
    /// marked.
    fn left(&self, factory: &str, limit: u32) -> Vec<(String, i64)>;
    fn waits(&self, factory: &str) -> Self::Waits;
    fn set_waits(&self, factory: &str, w: &Self::Waits);
}

/// Holds `keep`, a fresh keeper, to the store's rules: line numbers rise
/// across factories, `recent` is the last N oldest first, the first answer
/// to a line stands, a message with no answer is marked once, and waits are
/// per factory. `some` is a deck that is
/// not empty.
pub fn keeps_as_the_store_does<K: Keeper>(keep: &K, some: K::Waits) {
    // Line numbers are shared across factories, and each is above the last.
    let a1 = keep.append("alpha", "a1");
    let b1 = keep.append("beta", "b1");
    let a2 = keep.append("alpha", "a2");
    let a3 = keep.append("alpha", "a3");
    assert!(a1 < b1 && b1 < a2 && a2 < a3, "{a1} {b1} {a2} {a3}");

    // The last N, oldest first, of one factory only.
    assert_eq!(keep.recent("alpha", 2), ["a2", "a3"]);
    assert_eq!(keep.recent("alpha", 10), ["a1", "a2", "a3"]);
    assert_eq!(keep.recent("beta", 10), ["b1"]);
    assert!(keep.recent("gamma", 3).is_empty());

    // The first answer to a line stands.
    keep.set_answer("alpha", a1, "first");
    keep.set_answer("alpha", a1, "second");
    assert_eq!(keep.answer("alpha", a1).as_deref(), Some("first"));
    assert_eq!(keep.answer("beta", a1), None);

    // A sender's message with no answer is marked once, of one factory only,
    // and one that has its answer never. The mark is no answer.
    assert_eq!(keep.leave("gamma", 50, Some("none")), []);
    let done = keep.ask("gamma", "done", 10);
    let old = keep.ask("gamma", "old", 20);
    let new = keep.ask("gamma", "new", 30);
    let other = keep.ask("delta", "other", 30);
    keep.set_answer("gamma", done, "yes");
    let one = |id, at| (id, "one".to_owned(), at);
    let both = [one(old, 20), one(new, 30)];
    assert_eq!(keep.leave("gamma", 50, Some("note")), both);
    assert_eq!(keep.recent("gamma", 9), ["done", "old", "new", "note"]);
    assert_eq!(keep.leave("gamma", 60, Some("again")), []);
    assert_eq!(keep.recent("gamma", 9).len(), 4);
    let marked = |text: &str| (text.to_owned(), 50);
    let mut left = keep.left("gamma", 9);
    left.sort();
    assert_eq!(left, [marked("new"), marked("old")]);
    assert_eq!(keep.left("gamma", 2), [marked("new")]);
    assert_eq!(keep.answer("gamma", old), None);
    assert!(keep.left("delta", 9).is_empty());
    // With no note the messages are marked all the same, a year later too.
    assert_eq!(keep.leave("delta", 40_000_000, None), [one(other, 30)]);
    assert_eq!(keep.left("delta", 9), [("other".to_owned(), 40_000_000)]);
    assert_eq!(keep.recent("delta", 9), ["other"]);
    // An answer that comes all the same wins.
    keep.set_answer("gamma", new, "late");
    assert_eq!(keep.left("gamma", 9), [marked("old")]);

    // Waits are per factory, and a factory with none has an empty deck.
    assert_ne!(some, K::Waits::default(), "the deck given is empty");
    assert_eq!(keep.waits("alpha"), K::Waits::default());
    keep.set_waits("alpha", &some);
    assert_eq!(keep.waits("alpha"), some);
    assert_eq!(keep.waits("beta"), K::Waits::default());
}
