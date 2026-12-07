//! The sentences tehas-obeya matches in a refusal's `"title"` (and in its
//! `"error"` while that member stays, #2093), each written here once, and
//! the kind each refusal is named by. Obeya's industry adapter compares
//! the sentences as they are, so they are public (`docs/contract.md`,
//! "Obeya's answers") and listed in `api/surface-2.1.txt` as
//! `obeya-sentence`; the kinds are in the `obeya` API's record.

/// 401 on any `/annex/obeya/*` route: Obeya's own key is missing or wrong, so
/// Obeya does not ask the person to sign in again.
pub const KEY_REFUSED: &str = "Obeya's key is missing or wrong";
/// 403 on a factory's route: the person's account cannot read the
/// factory's repository.
pub const NOT_A_READER: &str = "Your account cannot read this factory's repository.";
/// 404 of `GET /annex/obeya/f/<f>/releases`: the factory keeps no milestones
/// industry plans with.
pub const NO_RELEASES: &str = "This factory plans no releases.";
/// 404 on a factory's route, and of `/annex/obeya/who?factory=<f>`, for a
/// factory Obeya is not on for.
pub const NOT_ON: &str = "Obeya is not on for that factory";
/// 403 on any annex's route its `[annex.<name>] grants` do not hold
/// (#2271): the same sentence for every annex, said after the key and
/// before anything else of the request is read.
pub const GRANT_REFUSED: &str = "The annex holds no grant for this route.";

/// The kind of each sentence's refusal, the word its problem's type ends
/// in (#2093).
const KINDS: [(&str, &str); 5] = [
    (KEY_REFUSED, "key-refused"),
    (NOT_A_READER, "not-a-reader"),
    (NO_RELEASES, "no-releases"),
    (NOT_ON, "not-on"),
    (GRANT_REFUSED, "grant-refused"),
];

/// The kind a refusal that says `sentence` is named by, when it is one of
/// the sentences above; a refusal that says another is named by its
/// status (`site::kind_of`).
pub fn refusal_kind(sentence: &str) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(said, _)| *said == sentence)
        .map(|(_, kind)| *kind)
}
