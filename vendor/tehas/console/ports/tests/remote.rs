//! The two address readers: a git remote to its repository, and an issue
//! or pull request page to its repository and number. Each takes the host
//! it reads from its caller; the tables pass GitHub's, and pin every input
//! each takes with what it gives, and every input it refuses.

use std::num::NonZeroU64;

use tehas_ports::*;

/// The host the tables read from, as a caller that trusts GitHub passes it.
const HOST: &str = "github.com";

/// GitHub's second ssh host, over port 443 or none.
const SSH_HOST: Option<&str> = Some("ssh.github.com");

#[test]
fn a_github_remote_names_its_repository() {
    let table: &[(&str, Option<&str>)] = &[
        // https, with or without .git, and one trailing slash.
        ("https://github.com/acme/app", Some("acme/app")),
        ("https://github.com/acme/app.git", Some("acme/app")),
        ("https://github.com/acme/app/", Some("acme/app")),
        ("https://github.com/acme/app.git/", Some("acme/app")),
        // The short ssh form.
        ("git@github.com:acme/app", Some("acme/app")),
        ("git@github.com:acme/app.git", Some("acme/app")),
        ("git@github.com:acme/app/", Some("acme/app")),
        ("git@github.com:acme/app.git/", Some("acme/app")),
        // ssh:// on github.com.
        ("ssh://git@github.com/acme/app", Some("acme/app")),
        ("ssh://git@github.com/acme/app.git", Some("acme/app")),
        ("ssh://git@github.com/acme/app/", Some("acme/app")),
        ("ssh://git@github.com/acme/app.git/", Some("acme/app")),
        // ssh:// on ssh.github.com, over 443 or its own port.
        ("ssh://git@ssh.github.com:443/acme/app", Some("acme/app")),
        (
            "ssh://git@ssh.github.com:443/acme/app.git",
            Some("acme/app"),
        ),
        ("ssh://git@ssh.github.com:443/acme/app/", Some("acme/app")),
        (
            "ssh://git@ssh.github.com:443/acme/app.git/",
            Some("acme/app"),
        ),
        ("ssh://git@ssh.github.com/acme/app", Some("acme/app")),
        ("ssh://git@ssh.github.com/acme/app.git", Some("acme/app")),
        ("ssh://git@ssh.github.com/acme/app/", Some("acme/app")),
        ("ssh://git@ssh.github.com/acme/app.git/", Some("acme/app")),
        // Whitespace around the remote is trimmed.
        ("  https://github.com/acme/app  ", Some("acme/app")),
        ("git@github.com:acme/app.git\n", Some("acme/app")),
        (
            "\tssh://git@ssh.github.com:443/acme/app\r\n",
            Some("acme/app"),
        ),
        // The case of owner and name is kept.
        ("https://github.com/Acme/App", Some("Acme/App")),
        ("git@github.com:ACME/APP.git", Some("ACME/APP")),
        // Letters, digits, `-`, `_` and `.` in either part.
        (
            "https://github.com/my-org_1/app.rs",
            Some("my-org_1/app.rs"),
        ),
        ("https://github.com/acme/.github", Some("acme/.github")),
        ("https://github.com/a/b", Some("a/b")),
        ("https://github.com/acme/..app", Some("acme/..app")),
        // One .git is taken off, no more.
        ("https://github.com/acme/app.git.git", Some("acme/app.git")),
        ("git@github.com:acme/app.git.git/", Some("acme/app.git")),
        // Refused: nothing, or no repository.
        ("", None),
        ("   ", None),
        ("\n", None),
        ("https://github.com", None),
        ("https://github.com/", None),
        ("https://github.com/acme", None),
        ("https://github.com/acme/", None),
        ("git@github.com:acme", None),
        ("https://github.com/acme/.git", None),
        ("https://github.com/acme/.git/", None),
        // Refused: another scheme, credentials, or a local path.
        ("http://github.com/acme/app", None),
        ("https://user:tok@github.com/acme/app", None),
        ("https://user@github.com/acme/app", None),
        ("https://x-access-token:tok@github.com/acme/app.git", None),
        ("/srv/git/settings.git", None),
        ("file:///srv/git/settings.git", None),
        ("github.com/acme/app", None),
        ("github.com:acme/app", None),
        // Refused: another host, or one that only starts like GitHub's.
        ("https://gitlab.com/acme/app", None),
        ("https://ghe.example/acme/app", None),
        ("git@gitlab.com:acme/app.git", None),
        ("ssh://git@example.com/acme/app", None),
        ("https://github.com.evil.example/acme/app", None),
        ("git@github.com.evil.example:acme/app", None),
        ("ssh://git@github.com.evil.example/acme/app", None),
        ("ssh://git@ssh.github.com.evil.example/acme/app", None),
        ("https://www.github.com/acme/app", None),
        // Refused: an explicit port other than ssh.github.com's 443.
        ("ssh://git@github.com:22/acme/app", None),
        ("ssh://git@github.com:443/acme/app", None),
        ("ssh://git@ssh.github.com:22/acme/app", None),
        ("ssh://git@ssh.github.com:4434/acme/app", None),
        ("https://github.com:443/acme/app", None),
        // Refused: ssh without the git user, or the short form on ssh.github.com.
        ("ssh://github.com/acme/app", None),
        ("ssh://ssh.github.com/acme/app", None),
        ("ssh://ssh.github.com:443/acme/app", None),
        ("ssh://user@github.com/acme/app", None),
        ("git@ssh.github.com:acme/app", None),
        ("user@github.com:acme/app", None),
        // Refused: the host in another case.
        ("https://GitHub.com/acme/app", None),
        ("git@GITHUB.COM:acme/app", None),
        ("HTTPS://github.com/acme/app", None),
        // Refused: more than owner and name.
        ("https://github.com/acme/app/tree/main", None),
        ("https://github.com/acme/app/extra", None),
        ("https://github.com/acme/app/pull/1", None),
        ("git@github.com:acme/app/extra.git", None),
        // Refused: more than one trailing slash.
        ("https://github.com/acme/app//", None),
        ("https://github.com/acme/app.git//", None),
        ("git@github.com:acme/app//", None),
        // Refused: an empty part, `.` or `..` as owner or name.
        ("https://github.com//acme/app", None),
        ("https://github.com//app", None),
        ("git@github.com:/acme/app", None),
        ("https://github.com/../app", None),
        ("https://github.com/./app", None),
        ("https://github.com/acme/..", None),
        ("https://github.com/acme/.", None),
        ("https://github.com/acme/...git", None),
        // Refused: a character outside the set, a query or an anchor.
        ("https://github.com/acme/app%20x", None),
        ("https://github.com/acme/a pp", None),
        ("https://github.com/ac:me/app", None),
        ("https://github.com/ac@me/app", None),
        ("https://github.com/acme/app?tab=readme", None),
        ("https://github.com/acme/app#readme", None),
        ("https://github.com/acme/\u{e4}pp", None),
    ];
    for (input, want) in table {
        let got = remote_repo(input, HOST, SSH_HOST);
        assert_eq!(
            got.as_ref().map(RepoName::as_str),
            *want,
            "{input:?} gave {got:?}"
        );
    }
}

#[test]
fn a_repository_name_splits_into_owner_and_name() {
    let repo = remote_repo("git@github.com:Acme/app.rs.git", HOST, SSH_HOST).unwrap();
    assert_eq!(repo.owner(), "Acme");
    assert_eq!(repo.name(), "app.rs");
    assert_eq!(RepoName::new("acme/app"), Ok(repo_of("acme/app")));
    for bad in [
        "", "acme", "acme/", "/app", "a/b/c", "../app", "acme/.", "a b/c",
    ] {
        assert!(RepoName::new(bad).is_err(), "{bad:?}");
    }
}

fn repo_of(s: &str) -> RepoName {
    RepoName::new(s).unwrap()
}

/// What an item link gives: the repository, the kind and the number.
type Link = Option<(&'static str, &'static str, u64)>;

#[test]
fn a_github_issue_or_pull_page_names_its_item() {
    let table: &[(&str, Link)] = &[
        (
            "https://github.com/acme/app/pull/9",
            Some(("acme/app", "pull", 9)),
        ),
        (
            "https://github.com/acme/app/issues/9",
            Some(("acme/app", "issues", 9)),
        ),
        (
            "https://github.com/acme/app/pull/1",
            Some(("acme/app", "pull", 1)),
        ),
        (
            "https://github.com/acme/app/issues/4321",
            Some(("acme/app", "issues", 4321)),
        ),
        // An anchor of ASCII letters, digits, `_` and `-` is set aside.
        (
            "https://github.com/acme/app/pull/1#issuecomment-12",
            Some(("acme/app", "pull", 1)),
        ),
        (
            "https://github.com/acme/app/issues/7#event-3",
            Some(("acme/app", "issues", 7)),
        ),
        (
            "https://github.com/acme/app/pull/2#discussion_r9",
            Some(("acme/app", "pull", 2)),
        ),
        (
            "https://github.com/acme/app/issues/3#A-z_09",
            Some(("acme/app", "issues", 3)),
        ),
        // Any number that fits in 64 bits.
        (
            "https://github.com/acme/app/pull/1234567890",
            Some(("acme/app", "pull", 1_234_567_890)),
        ),
        (
            "https://github.com/acme/app/pull/18446744073709551615",
            Some(("acme/app", "pull", u64::MAX)),
        ),
        // The case of owner and name is kept; the character set of a remote.
        (
            "https://github.com/Acme/App/pull/3",
            Some(("Acme/App", "pull", 3)),
        ),
        (
            "https://github.com/my-org_1/app.rs/issues/5",
            Some(("my-org_1/app.rs", "issues", 5)),
        ),
        (
            "https://github.com/acme/.github/pull/2",
            Some(("acme/.github", "pull", 2)),
        ),
        // Refused: no item.
        ("", None),
        ("https://github.com/acme/app", None),
        ("https://github.com/acme/app/", None),
        ("https://github.com/acme/app/pull", None),
        ("https://github.com/acme/app/pull/", None),
        ("https://github.com/acme/app/issues/", None),
        // Refused: more after the number, a trailing slash or a query.
        ("https://github.com/acme/app/pull/9/", None),
        ("https://github.com/acme/app/pull/9/files", None),
        ("https://github.com/acme/app/pull/9/commits", None),
        ("https://github.com/acme/app/pull/9/commits/1", None),
        ("https://github.com/acme/app/pull/1?x=y", None),
        ("https://github.com/acme/app/issues/1?x=1#a", None),
        // Refused: an empty anchor, or one with a character outside the set.
        ("https://github.com/acme/app/issues/1#", None),
        ("https://github.com/acme/app/pull/1#", None),
        ("https://github.com/acme/app/issues/1#a b", None),
        ("https://github.com/acme/app/pull/1#a b", None),
        ("https://github.com/acme/app/pull/1#\"><script>", None),
        ("https://github.com/acme/app/pull/1#\n", None),
        ("https://github.com/acme/app/pull/1#a\n", None),
        ("https://github.com/acme/app/pull/1##", None),
        ("https://github.com/acme/app/pull/1#a#b", None),
        ("https://github.com/acme/app/pull/1#a.b", None),
        ("https://github.com/acme/app/pull/1#a/b", None),
        ("https://github.com/acme/app/pull/1#\u{e4}", None),
        // Refused: a number that is not one: a leading zero, zero, a sign,
        // letters, or more than 64 bits.
        ("https://github.com/acme/app/pull/09", None),
        ("https://github.com/acme/app/issues/007", None),
        ("https://github.com/acme/app/pull/0", None),
        ("https://github.com/acme/app/pull/-1", None),
        ("https://github.com/acme/app/pull/+1", None),
        ("https://github.com/acme/app/pull/1a", None),
        ("https://github.com/acme/app/pull/1.", None),
        ("https://github.com/acme/app/pull/1 ", None),
        ("https://github.com/acme/app/pull/\u{661}", None),
        (
            "https://github.com/acme/app/pull/18446744073709551616",
            None,
        ),
        // Refused: another kind of page, or the kind in another case.
        ("https://github.com/acme/app/discussions/1", None),
        ("https://github.com/acme/app/pulls/1", None),
        ("https://github.com/acme/app/issue/1", None),
        ("https://github.com/acme/app/Pull/1", None),
        ("https://github.com/acme/app/Issues/1", None),
        ("https://github.com/acme/app/commit/1", None),
        // Refused: another scheme, credentials, host or port, a remote form.
        ("http://github.com/acme/app/pull/1", None),
        ("https://user:tok@github.com/acme/app/pull/1", None),
        ("https://gitlab.com/acme/app/pull/1", None),
        ("https://github.com.evil.example/acme/app/pull/1", None),
        ("https://GitHub.com/acme/app/pull/1", None),
        ("https://github.com:443/acme/app/pull/1", None),
        ("https://www.github.com/acme/app/pull/1", None),
        ("git@github.com:acme/app/pull/1", None),
        ("github.com/acme/app/pull/1", None),
        ("acme/app/pull/1", None),
        // Refused: an empty part, `.` or `..` as owner or name, or a
        // character outside the set.
        ("https://github.com//app/pull/1", None),
        ("https://github.com/acme//pull/1", None),
        ("https://github.com/../app/pull/1", None),
        ("https://github.com/./app/pull/1", None),
        ("https://github.com/acme/../pull/1", None),
        ("https://github.com/acme/./issues/1", None),
        ("https://github.com/o:x/app/pull/1", None),
        ("https://github.com/o%20x/app/pull/1", None),
        ("https://github.com/o@x/app/pull/1", None),
        ("https://github.com/acme/wid get/pull/1", None),
        ("https://github.com/acme/app\"/pull/1", None),
        ("https://github.com/acme/app/pull/1\">", None),
        // Refused: anything around the link; a caller trims its own text.
        (" https://github.com/acme/app/pull/1", None),
        ("https://github.com/acme/app/pull/1\n", None),
        ("(https://github.com/acme/app/pull/1)", None),
        ("<https://github.com/acme/app/pull/1>", None),
        ("https://github.com/acme/app/pull/1.", None),
        ("https://github.com/acme/app/pull/1,", None),
    ];
    for (input, want) in table {
        let got = item_link(input, HOST);
        let want = want.map(|(repo, kind, n)| {
            let n = NonZeroU64::new(n).unwrap();
            let item = match kind {
                "issues" => Item::Ticket(TicketKey::Number(n)),
                "pull" => Item::Change(ChangeNo::from(n)),
                _ => unreachable!("{kind}"),
            };
            (repo_of(repo), item)
        });
        assert_eq!(got, want, "{input:?}");
    }
}

#[test]
fn the_readers_take_the_host_their_caller_names_and_no_other() {
    let host = "code.example.org";
    let ssh = Some("ssh.code.example.org");
    let taken = [
        "https://code.example.org/acme/app.git",
        "git@code.example.org:acme/app",
        "ssh://git@code.example.org/acme/app/",
        "ssh://git@ssh.code.example.org:443/acme/app",
        "ssh://git@ssh.code.example.org/acme/app.git",
    ];
    for input in taken {
        assert_eq!(
            remote_repo(input, host, ssh),
            Some(repo_of("acme/app")),
            "{input:?}"
        );
    }
    let refused = [
        "https://github.com/acme/app",
        "git@github.com:acme/app",
        "ssh://git@ssh.github.com/acme/app",
        "https://code.example.org.evil.example/acme/app",
        "https://Code.Example.org/acme/app",
        "git@ssh.code.example.org:acme/app",
    ];
    for input in refused {
        assert_eq!(remote_repo(input, host, ssh), None, "{input:?}");
    }
    assert_eq!(
        item_link("https://code.example.org/acme/app/pull/3", host),
        Some((
            repo_of("acme/app"),
            Item::Change(ChangeNo::from(NonZeroU64::new(3).unwrap()))
        ))
    );
    assert_eq!(item_link("https://github.com/acme/app/pull/3", host), None);
}

#[test]
fn with_no_second_ssh_host_only_the_host_itself_is_read() {
    assert_eq!(
        remote_repo("ssh://git@github.com/acme/app", HOST, None),
        Some(repo_of("acme/app"))
    );
    for input in [
        "ssh://git@ssh.github.com/acme/app",
        "ssh://git@ssh.github.com:443/acme/app",
    ] {
        assert_eq!(remote_repo(input, HOST, None), None, "{input:?}");
    }
}

#[test]
fn a_host_that_is_no_lower_case_host_name_reads_nothing() {
    let remote = "https://github.com/acme/app";
    let page = "https://github.com/acme/app/pull/1";
    for host in [
        "",
        "GitHub.com",
        "github.com/",
        "github.com:443",
        "git@github.com",
        " github.com",
        ".",
        "..",
        "-",
        "a..b",
        ".github.com",
        "github.com.",
        "-github.com",
        "github-.com",
        "github.-com",
        "git_hub.com",
    ] {
        assert_eq!(remote_repo(remote, host, None), None, "{host:?}");
        assert_eq!(item_link(page, host), None, "{host:?}");
    }
    for ssh in [
        "",
        "SSH.github.com",
        "ssh.github.com:443",
        "ssh.github.com/",
        ".",
        "..",
        "-",
        "ssh..github.com",
        ".ssh.github.com",
        "ssh.github.com.",
        "ssh-.github.com",
    ] {
        assert_eq!(
            remote_repo("ssh://git@ssh.github.com/acme/app", HOST, Some(ssh)),
            None,
            "{ssh:?}"
        );
        assert_eq!(remote_repo(remote, HOST, Some(ssh)), None, "{ssh:?}");
    }
}

#[test]
fn a_host_name_is_dot_separated_labels_of_up_to_63() {
    let label = "a".repeat(63);
    let long = "a".repeat(64);
    for host in ["a", "a1", "x-y.z", "1.2", "a-b-c.d-e", label.as_str()] {
        let remote = format!("https://{host}/acme/app");
        assert_eq!(
            remote_repo(&remote, host, Some(host)),
            Some(repo_of("acme/app")),
            "{host:?}"
        );
        let page = format!("https://{host}/acme/app/issues/1");
        assert!(item_link(&page, host).is_some(), "{host:?}");
    }
    let refused = format!("{long}.example");
    let remote = format!("https://{refused}/acme/app");
    assert_eq!(remote_repo(&remote, &refused, None), None);
    assert_eq!(
        item_link(&format!("https://{refused}/acme/app/pull/1"), &refused),
        None
    );
    assert_eq!(
        remote_repo("https://github.com/acme/app", HOST, Some(&refused)),
        None
    );
}
