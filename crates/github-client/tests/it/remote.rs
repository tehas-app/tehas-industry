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
