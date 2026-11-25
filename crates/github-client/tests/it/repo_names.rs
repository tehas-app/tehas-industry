//! A repository's name as its owner and name, and the scope of a host LLM
//! agent's token over an owner's repositories.

use github_client::app::Scope;
use github_client::{agent_scope, split_repo};

#[test]
fn a_repo_is_owner_and_name() {
    assert_eq!(split_repo("acme/acme-web"), Ok(("acme", "acme-web")));
    for bad in [
        "acme",
        "acme/",
        "/web",
        "a/b/c",
        "acme/..",
        "acme/we b",
        "a?/b",
    ] {
        assert!(split_repo(bad).is_err(), "{bad}");
    }
}

#[test]
fn agent_scope_names_the_repositories_of_the_owner() {
    let repos = [
        "acme/acme-web".to_owned(),
        "other-owner/x".to_owned(),
        "acme/acme-api".to_owned(),
        "acme/acme-web".to_owned(),
    ];
    assert_eq!(
        agent_scope(&repos, "acme").json(),
        Scope::agents(&["acme-api".to_owned(), "acme-web".to_owned()]).json()
    );
}
