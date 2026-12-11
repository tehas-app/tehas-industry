//! The two routes of GitHub's API that lie off a repository, written
//! plainly in the one place the adapter's checks and the minting laws read
//! them: the adapter's `adapter_reaches` forwards on these alone, and
//! `tests/mint_laws.rs` sends them as given. Every other path of GitHub is
//! github-client's, and the `github-rest-paths` check of
//! `.tehas/architecture.toml` allows this file alone outside github-client.
//! Its companion `github-rest-paths-place` counts the paths here, so a
//! third line holding a GitHub path in this file is a rise the ratchet refuses.

/// GitHub's GraphQL endpoint. The adapter forwards a `POST` on it alone,
/// its path written exactly as this holds it: never escaped, with no word
/// after it, under no other prefix and with no query string. GitHub's own
/// read of the path is what github-client's `Budget::of` matches, which
/// reads the same bytes.
pub(super) const GRAPHQL_PATH: &str = "/graphql";

/// GitHub's issue search. The adapter forwards a `GET` on it alone, its
/// path written exactly as this holds it, and its query held to the
/// factory's own repository.
pub(super) const ISSUE_SEARCH_PATH: &str = "/search/issues";
