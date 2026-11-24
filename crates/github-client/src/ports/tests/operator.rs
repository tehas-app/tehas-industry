//! The operator's credential (slice 14): `gh`'s login, asked once of a
//! stand-in `gh` and sent as a person's token; a `gh` that gives none is
//! `SignedOut` with no request, and a site built for no operator refuses
//! the actor.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tehas_ports::{Actor, Outcome, Refusal};
use testing::fake_github;

use super::super::bridge::blocking;
use super::super::operator::Operator;
use super::super::site::api_root;
use super::{C, rig};

/// A stand-in `gh` in its own folder under the test's target, printing
/// `script`'s output; `count` collects one line per run.
fn stand_in(name: &str, script: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "github-client-operator-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let count = dir.join("runs");
    let gh = dir.join("gh");
    std::fs::write(
        &gh,
        format!("#!/bin/sh\necho run >> '{}'\n{script}\n", count.display()),
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    (gh, count)
}

fn runs(count: &Path) -> usize {
    std::fs::read_to_string(count).map_or(0, |t| t.lines().count())
}

#[tokio::test]
async fn the_operator_reads_as_gh_s_login_asked_once() {
    let (gh, count) = stand_in("ok", &format!("echo {}", fake_github::USER_TOKEN));
    let r = rig(|o| o.operator = Some(Arc::new(Operator::new(gh, Duration::from_secs(10)))));
    let me = blocking(&r.site, C, |h| {
        let first = h.identity(&Actor::Operator)?.me()?;
        let second = h.identity(&Actor::Operator)?.me()?;
        Ok((first, second))
    })
    .await
    .expect("the operator's account");
    assert_eq!(me.0.login.as_str(), fake_github::LOGIN);
    assert_eq!(me.0, me.1);
    assert_eq!(runs(&count), 1, "gh is asked once for the site's life");
    let sent: Vec<String> = r.fake.calls().into_iter().map(|c| c.2).collect();
    assert!(
        sent.iter()
            .all(|auth| *auth == format!("Bearer {}", fake_github::USER_TOKEN)),
        "{sent:?}"
    );
}

#[tokio::test]
async fn a_gh_with_no_login_is_signed_out_with_no_request() {
    let (gh, count) = stand_in("none", "echo 'not logged in to any hosts' >&2; exit 1");
    let r = rig(|o| o.operator = Some(Arc::new(Operator::new(gh, Duration::from_secs(10)))));
    let got = blocking(&r.site, C, |h| {
        let first = h.identity(&Actor::Operator).map(|_| ());
        let second = h.tickets(&Actor::Operator).map(|_| ());
        Ok((first, second))
    })
    .await
    .expect("the pass");
    assert_eq!(got, (Err(Outcome::SignedOut), Err(Outcome::SignedOut)));
    assert_eq!(runs(&count), 1);
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_gh_past_its_bound_is_killed_and_signed_out() {
    let (gh, _) = stand_in("slow", "sleep 30");
    let r = rig(|o| o.operator = Some(Arc::new(Operator::new(gh, Duration::from_millis(200)))));
    let started = std::time::Instant::now();
    let got = blocking(&r.site, C, |h| Ok(h.identity(&Actor::Operator).map(|_| ())))
        .await
        .expect("the pass");
    assert_eq!(got, Err(Outcome::SignedOut));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn a_site_for_no_operator_refuses_the_actor() {
    let r = rig(|_| {});
    let got = blocking(&r.site, C, |h| Ok(h.identity(&Actor::Operator).map(|_| ())))
        .await
        .expect("the pass");
    assert_eq!(got, Err(Outcome::Refused(Refusal::Unsupported)));
    assert_eq!(r.requests(), 0);
}

#[test]
fn an_api_root_is_https_or_this_machine() {
    assert_eq!(
        api_root("https://ghe.example/api/v3/").unwrap(),
        "https://ghe.example/api/v3"
    );
    assert_eq!(
        api_root("http://127.0.0.1:8080").unwrap(),
        "http://127.0.0.1:8080"
    );
    for refused in ["http://example.com", "https://", "ftp://x", ""] {
        assert!(api_root(refused).is_err(), "{refused}");
    }
}
