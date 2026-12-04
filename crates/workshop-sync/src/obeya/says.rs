//! The sentences tehas-obeya matches in an answer's `"error"`, each written
//! here once. Obeya's industry adapter compares them as they are, so they
//! are public (`docs/contract.md`, "Obeya's answers") and listed in
//! `api/surface-2.1.txt` as `obeya-sentence`.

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
