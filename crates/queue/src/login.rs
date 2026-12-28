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

/// Whether `s` may be carried as an account's login: up to 39 letters,
/// digits, hyphens and underscores, a letter or a digit first. A managed
/// user's login is `<handle>_<shortcode>`, and an old account's may have a
/// hyphen last or two together. The code host says whose login it is; this
/// says that it is safe in a path, a command and a line of text.
pub fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether `s` is a login as a setting or an option names one: a person's
/// ([`is_login`]), or an app's, `<slug>[bot]`.
pub fn is_login_or_bot(s: &str) -> bool {
    s.strip_suffix("[bot]").map_or(is_login(s), is_app_slug)
}

/// An App's slug, or an organisation's name: letters, digits and single
/// hyphens, up to 39.
pub fn is_app_slug(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
}

/// A name that can be a DNS label: the project's name is its dashboard's
/// (`<project>.<domain>`).
pub fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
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

/// The project a plugin's `repo` is on the code host at `root`,
/// `https://<host>/`; None for a repository of any other address.
pub fn project_at<'a>(root: &str, repo: &'a str) -> Option<&'a str> {
    let path = repo.strip_prefix(root)?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    is_repo(path).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "https://example.org/";

    #[test]
    fn only_a_repository_of_the_code_host_has_a_project_there() {
        for repo in [
            "https://example.org/acme/notes",
            "https://example.org/acme/notes.git",
            "https://example.org/acme/notes/",
        ] {
            assert_eq!(project_at(ROOT, repo), Some("acme/notes"), "{repo}");
        }
        for repo in [
            "https://example.org.example.com/acme/notes",
            "https://example.com/acme/notes",
            "http://example.org/acme/notes",
            "https://example.org/acme",
            "https://example.org/acme/notes/more",
            "https://example.org/../acme/notes",
        ] {
            assert_eq!(project_at(ROOT, repo), None, "{repo}");
        }
    }
}
