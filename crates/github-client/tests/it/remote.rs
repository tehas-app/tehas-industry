//! The repository path of a GitHub remote, before validation: the five
//! prefixes GitHub itself documents, and nothing that only looks the part.

use github_client::remote_repo_path;

#[test]
fn a_github_remote_shows_its_path_after_the_five_prefixes() {
    for (remote, path) in [
        ("git@github.com:acme/app.git", "acme/app.git"),
        ("ssh://git@github.com/acme/app.git", "acme/app.git"),
        ("ssh://git@ssh.github.com:443/acme/app.git", "acme/app.git"),
        ("ssh://git@ssh.github.com/acme/app.git", "acme/app.git"),
        ("https://github.com/acme/app", "acme/app"),
        ("https://github.com/acme/app/", "acme/app/"),
    ] {
        assert_eq!(remote_repo_path(remote), Some(path), "{remote}");
    }
    for remote in [
        "",
        "https://github.com",
        "https://gitlab.com/acme/app.git",
        "https://github.com.evil.example/acme/app.git",
        "https://ssh.github.com.evil.example/acme/app.git",
        "ssh://github.com/acme/app.git",
        "ssh://git@github.com:22/acme/app.git",
        "ssh://git@ssh.github.com:22/acme/app.git",
        "ssh://git@ssh.github.com:4434/acme/app.git",
        "ssh://ssh.github.com/acme/app.git",
        "git@ssh.github.com:acme/app.git",
        "/srv/git/settings.git",
    ] {
        assert_eq!(remote_repo_path(remote), None, "{remote}");
    }
}

/// What follows the prefix is handed on as it was written: no trim of
/// whitespace, slashes or `.git`, case kept, no check of the halves. The
/// host part is matched byte for byte, so a scheme other than https, a
/// credential, a port GitHub does not document or a host in capitals is no
/// GitHub remote here.
#[test]
fn a_github_remote_path_is_handed_on_unchecked_today() {
    for (remote, path) in [
        ("https://github.com/acme/app.git/", "acme/app.git/"),
        ("https://github.com/acme/app//", "acme/app//"),
        ("https://github.com/Acme/App", "Acme/App"),
        ("https://github.com/acme/app/tree/x", "acme/app/tree/x"),
        ("https://github.com/acme", "acme"),
        ("https://github.com/", ""),
        ("https://github.com/acme/app.git\n", "acme/app.git\n"),
        ("git@github.com:acme/app", "acme/app"),
        ("ssh://git@github.com/acme/app", "acme/app"),
        ("ssh://git@ssh.github.com:443/acme/app/", "acme/app/"),
    ] {
        assert_eq!(remote_repo_path(remote), Some(path), "{remote:?}");
    }
    for remote in [
        " https://github.com/acme/app.git",
        "\thttps://github.com/acme/app.git",
        "http://github.com/acme/app.git",
        "HTTPS://github.com/acme/app.git",
        "https://GitHub.com/acme/app.git",
        "https://www.github.com/acme/app.git",
        "https://user:token@github.com/acme/app.git",
        "https://user@github.com/acme/app.git",
        "https://github.com:443/acme/app.git",
        "ssh://git@github.com:443/acme/app.git",
        "ssh://git@SSH.github.com/acme/app.git",
        "ssh://user@github.com/acme/app.git",
        "git@github.com/acme/app.git",
        "git@GitHub.com:acme/app.git",
        "https://ghe.example.com/acme/app.git",
        "github.com/acme/app",
    ] {
        assert_eq!(remote_repo_path(remote), None, "{remote:?}");
    }
}
