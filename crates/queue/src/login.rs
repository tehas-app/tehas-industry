//! Whether two GitHub logins are one account, and the shapes of GitHub's
//! account and repository names. The queue compares logins itself, so the
//! rule lives here in the core, and every crate that compares or checks
//! logins asks it here. The shapes move to the GitHub adapter at I4.

/// Whether two GitHub logins are one account: GitHub's logins do not care for
/// case, and an App is `<slug>[bot]` in REST and `<slug>` in GraphQL. This is
/// the one copy of the rule; every crate that compares logins asks it.
pub fn same_login(a: &str, b: &str) -> bool {
    login_slug(a).eq_ignore_ascii_case(login_slug(b))
}

/// A login without the App's `[bot]`, which REST adds and GraphQL leaves off.
/// A person's login has no such suffix and comes back as it was.
pub fn login_slug(login: &str) -> &str {
    login.strip_suffix("[bot]").unwrap_or(login)
}

/// An App's login as REST gives it, `<slug>[bot]`.
pub fn bot_login(slug: &str) -> String {
    format!("{slug}[bot]")
}

/// The fold of a login: lower case, without the App's `[bot]`. Two logins are
/// [`same_login`] exactly when their folds are equal, so a fold can stand for
/// the account where only `=` is at hand, such as in SQL.
pub fn login_fold(login: &str) -> String {
    login_slug(login).to_ascii_lowercase()
}

/// A GitHub login: letters, digits and single hyphens, up to 39.
pub fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
}

/// `owner/name` on GitHub, as industry's own settings name a repository.
pub fn is_repo(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    s.split_once('/').is_some_and(|(o, n)| ok(o) && ok(n))
}
