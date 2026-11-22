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
    fn waits(&self, factory: &str) -> Self::Waits;
    fn set_waits(&self, factory: &str, w: &Self::Waits);
}

/// Holds `keep`, a fresh keeper, to the store's rules: line numbers rise
/// across factories, `recent` is the last N oldest first, the first answer
/// to a line stands, and waits are per factory. `some` is a deck that is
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

    // Waits are per factory, and a factory with none has an empty deck.
    assert_ne!(some, K::Waits::default(), "the deck given is empty");
    assert_eq!(keep.waits("alpha"), K::Waits::default());
    keep.set_waits("alpha", &some);
    assert_eq!(keep.waits("alpha"), some);
    assert_eq!(keep.waits("beta"), K::Waits::default());
}
