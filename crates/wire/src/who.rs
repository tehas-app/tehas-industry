//! What the workshop's `who` answer says of a repository (IND-G4a,
//! tehas-obeya#329).
//!
//! The workshop writes the answer in its person acts, for Obeya's
//! `/annex/obeya/who`, and keeps a typed form beside the JSON it answers
//! with. The words belong here, said once: a producer writes one with
//! [`Visibility::as_str`], and a reader matches it. The bytes of an answer
//! stay what they were; these name what they mean.

/// A repository's visibility, as the `who` answer says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Anyone may read the repository.
    Public,
    /// Only its people may.
    Private,
}

impl Visibility {
    /// The word the `who` answer carries: the one word the pair shares.
    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Public => "public",
            Visibility::Private => "private",
        }
    }

    /// [`None`] for a word neither side writes.
    pub fn of(word: &str) -> Option<Visibility> {
        [Visibility::Public, Visibility::Private]
            .into_iter()
            .find(|v| v.as_str() == word)
    }
}
