//! What a rollout moved, as the push and the pull request after it take it.

/// One factory as the rollout left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovedFactory {
    /// The factory's name.
    pub factory: String,
    /// The tag its `factory.toml` named before the rollout.
    pub from_tag: String,
    /// The tag the rollout moved it to.
    pub to_tag: String,
    /// False when the factory did not move.
    pub moved: bool,
}
