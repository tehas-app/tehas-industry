//! The keyring and the token store.

use std::sync::{Arc, Mutex};

use tehas_ports::{
    At, Covers, GrantId, Kept, Keyring as _, PersonKey, Scope, Secret, SiteId, Token, TokenStore,
};

use super::super::keyring::Keyring;
use super::super::tokens::Tokens;
use super::project;

/// Each key the keyring told of, and its login.
type Heard = Arc<Mutex<Vec<(String, Option<String>)>>>;

#[test]
fn a_sign_out_is_told_once_with_the_sessions_login() {
    let heard: Heard = Arc::default();
    let into = Arc::clone(&heard);
    let ring = Keyring::new(move |key: &PersonKey, login: Option<&str>| {
        into.lock()
            .unwrap()
            .push((key.as_str().to_owned(), login.map(str::to_owned)));
    });
    let key = PersonKey::new("session-1");
    ring.person(key.clone(), "Someone", Secret::new("gho_one"));
    assert_eq!(
        ring.secret(&key).map(|s| s.expose().to_owned()),
        Some("gho_one".into())
    );
    ring.signed_out(&key);
    ring.signed_out(&key);
    assert!(ring.secret(&key).is_none(), "the credential is dropped");
    assert_eq!(
        *heard.lock().unwrap(),
        vec![("session-1".to_owned(), Some("Someone".to_owned()))]
    );
    // Signed in again, the next sign-out is told again.
    ring.person(key.clone(), "Someone", Secret::new("gho_two"));
    ring.signed_out(&key);
    assert_eq!(heard.lock().unwrap().len(), 2);
}

#[test]
fn a_given_token_keeps_its_scope_and_a_deploy_credential_its_kind() {
    let ring = Keyring::new(|_: &PersonKey, _: Option<&str>| {});
    let key = PersonKey::new("wizard");
    ring.give(
        key.clone(),
        Token::new(Secret::new("ghs_w"), At::new(5)),
        Scope::Read,
    );
    assert_eq!(ring.given_scope(&key), Some(Scope::Read));
    assert_eq!(ring.given(&key).map(|t| t.until), Some(At::new(5)));
    let deploy = PersonKey::new("deploy");
    ring.deploy_credential(
        deploy.clone(),
        tehas_ports::DeployCredential::Token(Secret::new("x")),
    );
    assert!(matches!(
        ring.deploy(&deploy),
        Some(tehas_ports::DeployCredential::Token(_))
    ));
    ring.signed_out(&key);
    assert!(ring.given(&key).is_none());
}

#[test]
fn a_token_is_kept_by_what_it_covers_and_its_scope() {
    let store = Tokens::new();
    let site = Covers::Site(SiteId::new("acme/web"));
    let set = Covers::projects(
        GrantId::new("77"),
        vec![project("acme/web"), project("acme/tools")],
    )
    .unwrap();
    let later = At::new(net::now() + 3600);
    assert!(store.keep(&site, Scope::Read, &Token::new(Secret::new("a"), later)));
    assert!(store.keep(&set, Scope::Read, &Token::new(Secret::new("b"), later)));
    let kept = |c: &Covers, s| store.kept(c, s, 600).map(|t| t.secret.expose().to_owned());
    assert_eq!(kept(&site, Scope::Read), Some("a".into()));
    assert_eq!(kept(&set, Scope::Read), Some("b".into()));
    assert_eq!(kept(&site, Scope::Full), None);
    // A token with less than the time asked for left is not handed out.
    assert!(store.keep(
        &site,
        Scope::Files,
        &Token::new(Secret::new("c"), At::new(net::now() + 60))
    ));
    assert_eq!(kept(&site, Scope::Files), None);
    // Forgetting a site drops its tokens and its facts, and no set's.
    assert!(store.keep_fact(&SiteId::new("acme/web"), Kept::Grant, "77"));
    assert!(store.forget(&site, None));
    assert_eq!(kept(&site, Scope::Read), None);
    assert_eq!(store.fact(&SiteId::new("acme/web"), Kept::Grant), None);
    assert_eq!(kept(&set, Scope::Read), Some("b".into()));
}

#[test]
fn one_mint_of_a_token_at_a_time() {
    let store = Tokens::new();
    let site = Covers::Site(SiteId::new("acme/web"));
    let held = store.lock(&site, Scope::Full, 0).expect("the first lock");
    assert!(store.lock(&site, Scope::Full, 0).is_none(), "held");
    assert!(store.lock(&site, Scope::Read, 0).is_some(), "another scope");
    drop(held);
    assert!(store.lock(&site, Scope::Full, 0).is_some(), "freed");
}

/// The people of a person site (slice 17): a token GitHub refused, handed
/// in again by a session that still holds it, stays refused; a new token,
/// from a sign-in, is held.
#[test]
fn a_refused_token_held_again_stays_refused_and_a_new_one_is_held() {
    let people = super::super::site::People::new();
    let key = PersonKey::new("workshop:jules");
    people.hold(&key, "jules", "gho_one");
    let ring = people.keyring();
    assert_eq!(
        ring.secret(&key).map(|s| s.expose().to_owned()),
        Some("gho_one".into())
    );
    ring.signed_out(&key);
    people.hold(&key, "jules", "gho_one");
    assert!(ring.secret(&key).is_none(), "the refused token stays out");
    people.hold(&key, "jules", "gho_two");
    assert_eq!(
        ring.secret(&key).map(|s| s.expose().to_owned()),
        Some("gho_two".into())
    );
}
