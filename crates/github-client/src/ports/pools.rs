//! Which of GitHub's budgets a request draws on, set here explicitly rather
//! than left to a default map (plan I4, risk 4). GitHub keeps four apart:
//! REST's core budget (`Calls`), GraphQL's points (`Priced`), search
//! (`Search`) and the secondary limit on content made (`Writes`). A REST
//! write draws on `Calls` and `Writes`, a mutation on `Priced` and
//! `Writes`. A mint is a REST call, under the App's own holder.

use tehas_ports::Pool;

use crate::Method;

/// What kind of request it is, for its budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Asked {
    /// A REST read.
    Read,
    /// A REST write.
    Write,
    /// A GraphQL query.
    Query,
    /// A GraphQL mutation.
    Mutation,
    /// A search.
    Search,
    /// A request as the App itself: a mint, or its installation looked up.
    App,
}

/// GitHub's GraphQL endpoint, under the API root.
pub(crate) const GRAPHQL: &str = "/graphql";

impl Asked {
    /// The kind of `method` at `path`, under the API root. `mutation` says
    /// whether a GraphQL request's text is a mutation.
    pub(crate) fn of(method: &Method, path: &str, mutation: bool) -> Asked {
        let path = path.split(['?', '#']).next().unwrap_or("");
        if path == GRAPHQL {
            if mutation {
                Asked::Mutation
            } else {
                Asked::Query
            }
        } else if path.starts_with("/search/") {
            Asked::Search
        } else if path.starts_with("/app/") || path == "/app" || installation(path) {
            Asked::App
        } else if method == Method::GET || method == Method::HEAD {
            Asked::Read
        } else {
            Asked::Write
        }
    }

    /// The pools it draws on, its primary pool first.
    pub(crate) fn pools(self) -> &'static [Pool] {
        match self {
            Asked::Read | Asked::App => &[Pool::Calls],
            Asked::Write => &[Pool::Calls, Pool::Writes],
            Asked::Query => &[Pool::Priced],
            Asked::Mutation => &[Pool::Priced, Pool::Writes],
            Asked::Search => &[Pool::Search],
        }
    }

    /// The pool a spent answer names: the secondary limit's `Writes` for a
    /// write it stopped, else the primary pool.
    pub(crate) fn spent(self, secondary: bool) -> Pool {
        let pools = self.pools();
        if secondary && pools.contains(&Pool::Writes) {
            Pool::Writes
        } else {
            pools[0]
        }
    }

    /// Whether it may change something on GitHub.
    pub(crate) fn writes(self) -> bool {
        self.pools().contains(&Pool::Writes)
    }

    /// The budget today's holds keep it under ([`crate::limit`]).
    pub(crate) fn budget(self) -> crate::limit::Budget {
        match self {
            Asked::Query | Asked::Mutation => crate::limit::Budget::Graphql,
            Asked::Search => crate::limit::Budget::Search,
            Asked::Read | Asked::Write | Asked::App => crate::limit::Budget::Rest,
        }
    }
}

/// Whether `path` looks up the App's installation on a repository, an
/// organization or a user. Only these exact shapes: a file named
/// `installation` is a write of the code host's.
fn installation(path: &str) -> bool {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    matches!(
        parts.as_slice(),
        ["repos", _, _, "installation"] | ["orgs" | "users", _, "installation"]
    )
}
