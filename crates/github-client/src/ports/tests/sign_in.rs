//! A person's sign-in through the identity port (I4 slice 20a): the code
//! traded for their token at the sign-in client's web root, their account
//! read with it, and nothing of either kept in a recording.

use std::sync::Arc;

use crate::fake;
use tehas_ports::{AccountKind, Actor, Outcome, Refusal, Secret, SignInCode};

use super::super::bridge::blocking;
use super::super::replay::{Player, Recorder, Recording};
use super::super::site::{GitHub, Options, SignInClient};
use super::super::tokens::Tokens;
use super::{C, REPO, app, keyring, rig, sent};

/// The fake's web flow, as a site's sign-in client names it.
fn client(fake: &fake::Fake, secret: &str) -> SignInClient {
    SignInClient {
        web: "https://github.com".into(),
        exchange: fake.url.clone(),
        id: "client-id".into(),
        secret: Secret::new(secret),
        callback: "http://industry.tehas/auth/callback".into(),
    }
}

/// `signed_in` on a site of the fake whose client holds `secret`, and how
/// many requests the fake was sent.
async fn signed_in(secret: &str, code: &str) -> (Result<(String, String), Outcome>, u32) {
    let fake = Arc::new(fake::start(fake::Script::default()));
    let site = rig_with(&fake, Some(client(&fake, secret)));
    let code = SignInCode::new(code);
    let got = blocking(&site, C, move |h| {
        h.identity(&Actor::Anonymous)?.signed_in(&code)
    })
    .await
    .map(|(a, s)| (a.login.as_str().to_owned(), s.expose().to_owned()));
    (got, sent(&fake))
}

/// A site of `fake` with `sign_in`.
fn rig_with(fake: &Arc<fake::Fake>, sign_in: Option<SignInClient>) -> Arc<GitHub> {
    let (keyring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, keyring);
    options.api = fake.url.clone();
    options.app = Some(app());
    options.tokens = Arc::new(Tokens::new());
    options.sign_in = sign_in;
    GitHub::new(options).expect("a site of the fake")
}

#[tokio::test]
async fn a_code_is_traded_for_the_person_and_their_token() {
    let (got, sent) = signed_in("client-secret", "good").await;
    assert_eq!(
        got,
        Ok((fake::LOGIN.to_owned(), fake::USER_TOKEN.to_owned()))
    );
    assert_eq!(sent, 2, "the exchange, then who it is");
}

#[tokio::test]
async fn a_code_github_refuses_is_no_sign_in() {
    let (got, _) = signed_in("client-secret", "bad").await;
    assert_eq!(got, Err(Outcome::Refused(Refusal::Invalid)));
    let (got, _) = signed_in("another-secret", "good").await;
    assert_eq!(got, Err(Outcome::Refused(Refusal::Invalid)));
}

#[tokio::test]
async fn a_code_of_another_shape_asks_nothing() {
    let (got, sent) = signed_in("client-secret", "go od").await;
    assert_eq!(got, Err(Outcome::Refused(Refusal::Invalid)));
    assert_eq!(sent, 0);
}

#[tokio::test]
async fn a_site_without_a_client_signs_no_one_in() {
    let r = rig(|_| {});
    let got = blocking(&r.site, C, |h| {
        h.identity(&Actor::Anonymous)?
            .signed_in(&SignInCode::new("good"))
    })
    .await
    .map(|_| ());
    assert_eq!(got, Err(Outcome::Refused(Refusal::Unsupported)));
    assert_eq!(r.requests(), 0);
}

/// The exchange recorded live against the fake, and played back on a site
/// with the same client: the recording holds neither the client's secret,
/// the code nor the person's token, and plays back with nothing sent.
#[tokio::test]
async fn the_code_exchange_plays_back_from_a_recording_that_holds_no_credential() {
    let fake = Arc::new(fake::start(fake::Script::default()));
    let recorder = Arc::new(Recorder::new());
    let (ring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, ring);
    options.api = fake.url.clone();
    options.app = Some(app());
    options.tokens = Arc::new(Tokens::new());
    options.sign_in = Some(client(&fake, "client-secret"));
    options.record = Some(Arc::clone(&recorder));
    let site = GitHub::new(options).expect("a recording site");
    let live = blocking(&site, C, |h| {
        h.identity(&Actor::Anonymous)?
            .signed_in(&SignInCode::new("good"))
    })
    .await
    .expect("the live sign-in");
    assert_eq!(live.0.kind, AccountKind::Person);
    let recording = recorder.recording("the fake's web flow");
    let text = serde_json::to_string_pretty(&recording).unwrap();
    for secret in ["client-secret", "\"good\"", fake::USER_TOKEN] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    let back: Recording = serde_json::from_str(&text).unwrap();

    let player = Arc::new(Player::new(back));
    let (ring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, ring);
    options.api = fake.url.clone();
    options.app = Some(app());
    options.tokens = Arc::new(Tokens::new());
    options.sign_in = Some(client(&fake, "client-secret"));
    options.play = Some(Arc::clone(&player));
    let site = GitHub::new(options).expect("a playing site");
    let before = fake.requests().len();
    let played = blocking(&site, C, |h| {
        h.identity(&Actor::Anonymous)?
            .signed_in(&SignInCode::new("good"))
    })
    .await
    .expect("the played sign-in");
    assert_eq!(played.0.login, live.0.login);
    assert_eq!(fake.requests().len(), before, "nothing sent");
    assert!(player.misses().is_empty(), "{:?}", player.misses());
}

/// The App's client secret is never in a log line of the client.
#[test]
fn the_sign_in_client_shows_no_secret() {
    let fake = fake::start(fake::Script::default());
    let shown = format!("{:?}", client(&fake, "client-s3cret"));
    assert!(shown.contains("client-id"), "{shown}");
    assert!(!shown.contains("client-s3cret"), "{shown}");
}
