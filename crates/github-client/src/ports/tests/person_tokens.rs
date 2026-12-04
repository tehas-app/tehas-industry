//! A person's user access tokens of the App, by GitHub's device flow
//! (#1846): the flow started and polled, the refresh token kept sealed per
//! login, and a fresh access token made from it, or a new device flow asked
//! for when GitHub no longer takes it.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use tehas_ports::{At, Login, Outcome, Refusal, Secret, Token, Unread};
use testing::TestDir;

use crate::fake;

use super::super::person_tokens::{
    DeviceClient, DeviceCode, Fresh, Kept, PersonTokens, Polled, RENEW_LEFT, TokenFault, due,
    person_tokens,
};
use super::super::replay::Recorder;
use super::super::site::{GitHub, Options};
use super::super::tokens::Tokens;
use super::{REPO, app, keyring, sent};

/// The key the tests seal with: 32 bytes as hex.
const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
/// Another key.
const OTHER_KEY: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";

/// The fake's device flow and refresh, for the client `id` with `secret`.
fn client(fake: &fake::Fake, id: &str, secret: &str) -> DeviceClient {
    DeviceClient {
        exchange: fake.url.clone(),
        id: id.into(),
        secret: Secret::new(secret),
    }
}

/// The person's tokens on a fake, kept under `dir`.
fn tokens_of(fake: &fake::Fake, client: DeviceClient, dir: &Path) -> PersonTokens {
    person_tokens(
        "industry-test",
        REPO,
        Some(&fake.url),
        client,
        dir,
        &Secret::new(KEY),
    )
    .expect("the person's tokens on the fake")
}

/// A started flow of the device code `device`, as GitHub would give it.
fn code(device: &str) -> DeviceCode {
    DeviceCode {
        user_code: "WDJB-MJHT".into(),
        link: tehas_ports::WebLink::new("https://github.com/login/device").unwrap(),
        until: At::new(net::now() + 899),
        every: 5,
        device: Secret::new(device),
    }
}

fn login(s: &str) -> Login {
    Login::new(s)
}

/// The secret of a fresh token, or what it was.
fn fresh_secret(got: Result<Fresh, TokenFault>) -> Result<String, String> {
    match got {
        Ok(Fresh::Token(t)) => Ok(t.secret.expose().to_owned()),
        Ok(Fresh::AskAgain) => Err("ask again".into()),
        Err(e) => Err(format!("{e:?}")),
    }
}

/// What a poll said, in a word, its token aside.
fn said(polled: &Polled) -> String {
    match polled {
        Polled::Waiting { every } => format!("waiting {every}"),
        Polled::Granted(_) => "granted".into(),
        Polled::Denied => "denied".into(),
        Polled::Expired => "expired".into(),
        Polled::NotThem => "not them".into(),
    }
}

/// Every byte of every file under `dir`.
fn bytes_under(dir: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        all.extend(std::fs::read(entry.unwrap().path()).unwrap());
    }
    all
}

fn holds(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[tokio::test]
async fn a_device_flow_starts_with_a_code_for_the_person_and_one_request() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let started = t.start().await.expect("a started flow");
    assert_eq!(started.user_code, "WDJB-MJHT");
    assert_eq!(started.link.as_str(), "https://github.com/login/device");
    assert_eq!(started.every, 5);
    let left = started.until.secs() - net::now();
    assert!((890..=899).contains(&left), "{left}");
    assert_eq!(sent(&fake), 1);
    // The device code is the flow's secret: never shown.
    let shown = format!("{started:?}");
    assert!(!shown.contains(fake::DEVICE_CODE), "{shown}");
    // The device flow sends the client's id alone, never its secret.
    let (_, path, _, body) = fake.calls().pop().unwrap();
    assert_eq!(path, "/login/device/code");
    assert!(body.get("client_secret").is_none(), "{body}");
}

#[tokio::test]
async fn an_app_without_the_device_flow_starts_none() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "no-device", "client-secret"), &dir);
    let got = t.start().await.map(|_| ());
    assert_eq!(got, Err(Outcome::Refused(Refusal::Unsupported)));
}

/// The user code is printed on the person's terminal: one a terminal would
/// act on is no code.
#[tokio::test]
async fn a_user_code_a_terminal_would_act_on_is_refused() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "odd-code", "client-secret"), &dir);
    let got = t.start().await.map(|_| ());
    assert_eq!(got, Err(Outcome::Unread(Unread::Malformed)));
}

#[tokio::test]
async fn a_poll_before_the_person_answers_waits_and_keeps_nothing() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let me = login(fake::LOGIN);
    let cases = [
        ("pending", "waiting 5"),
        ("slow", "waiting 10"),
        ("expired", "expired"),
        ("token-expired", "expired"),
        ("denied", "denied"),
    ];
    for (device, want) in cases {
        let got = t.poll(&me, &mut code(device)).await.expect(device);
        assert_eq!(said(&got), want, "{device}");
    }
    assert!(bytes_under(&dir).is_empty(), "nothing kept");
    // A poll sends the device code and the client's id, no secret.
    for (_, path, _, body) in fake.calls() {
        assert_eq!(path, "/login/oauth/access_token");
        assert!(body.get("client_secret").is_none(), "{body}");
    }
}

/// GitHub's `slow_down` adds five seconds to the least interval for the
/// rest of the flow: a poll after it that is still pending waits as long,
/// and the next `slow_down` adds five more. GitHub's answer here names no
/// interval, so the wait is the flow's own.
#[tokio::test]
async fn a_slow_down_keeps_the_longer_interval_for_the_rest_of_the_flow() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let me = login(fake::LOGIN);
    let mut flow = code("steady");
    let mut waits = Vec::new();
    for _ in 0..4 {
        let got = t.poll(&me, &mut flow).await.expect("a poll");
        let Polled::Waiting { every } = got else {
            panic!("not waiting: {got:?}");
        };
        waits.push(every);
    }
    assert_eq!(waits, [5, 10, 10, 15]);
    assert_eq!(flow.every, 15, "the flow keeps its interval");
    assert!(bytes_under(&dir).is_empty(), "nothing kept");
}

#[tokio::test]
async fn a_granted_poll_gives_the_access_token_and_keeps_the_refresh_token_sealed() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let got = t
        .poll(&login(fake::LOGIN), &mut code(fake::DEVICE_CODE))
        .await
        .expect("a granted poll");
    let Polled::Granted(token) = got else {
        panic!("not granted: {got:?}");
    };
    assert_eq!(token.secret.expose(), fake::USER_TOKEN);
    let left = token.until.secs() - net::now();
    assert!((28_790..=28_800).contains(&left), "{left}");
    assert_eq!(sent(&fake), 2, "the poll, then who it is");

    // Kept: one file, the owner's alone, the refresh token sealed in it.
    let files: Vec<_> = std::fs::read_dir(&*dir).unwrap().collect();
    assert_eq!(files.len(), 1);
    let file = files[0].as_ref().unwrap().path();
    assert_eq!(file.file_name().unwrap(), fake::LOGIN);
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let dir_mode = std::fs::metadata(&*dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    let sealed = bytes_under(&dir);
    assert!(
        !holds(&sealed, "fake-refresh-1"),
        "the refresh token in clear"
    );
    assert!(!holds(&sealed, fake::USER_TOKEN), "the access token kept");

    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let refresh = kept.take(&login(fake::LOGIN)).unwrap().expect("kept");
    assert_eq!(refresh.secret.expose(), "fake-refresh-1");
    let left = refresh.until.secs() - net::now();
    assert!((15_897_590..=15_897_600).contains(&left), "{left}");
}

/// The SSH login is the account the token is of, its case aside: a grant
/// of another account is no grant, and nothing of it is kept.
#[tokio::test]
async fn a_grant_of_another_account_than_the_login_is_not_them() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let got = t
        .poll(&login("another-person"), &mut code(fake::DEVICE_CODE))
        .await
        .unwrap();
    assert_eq!(said(&got), "not them");
    let got = t
        .poll(&login(fake::LOGIN), &mut code("other"))
        .await
        .unwrap();
    assert_eq!(said(&got), "not them");
    // An App's account of the same name is no person.
    let got = t.poll(&login(fake::LOGIN), &mut code("bot")).await.unwrap();
    assert_eq!(said(&got), "not them");
    assert!(bytes_under(&dir).is_empty(), "nothing kept");

    let got = t
        .poll(&login("Signed-In-Person"), &mut code(fake::DEVICE_CODE))
        .await
        .unwrap();
    assert!(matches!(got, Polled::Granted(_)), "{got:?}");
}

/// An App whose user tokens never expire hands a token that would outlive
/// every sandbox: refused, and nothing kept.
#[tokio::test]
async fn a_token_that_never_expires_is_refused() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let got = t
        .poll(&login(fake::LOGIN), &mut code("forever"))
        .await
        .map(|p| said(&p));
    assert_eq!(
        got,
        Err(TokenFault::GitHub(Outcome::Refused(Refusal::Unsupported)))
    );
    assert!(bytes_under(&dir).is_empty(), "nothing kept");
}

/// Text that is no GitHub login names no file and asks GitHub nothing.
#[tokio::test]
async fn text_that_is_no_login_asks_nothing_and_touches_no_file() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    for text in ["../escape", "", "a/b", "-lead", "ǅ"] {
        let got = t.poll(&login(text), &mut code(fake::DEVICE_CODE)).await;
        assert!(matches!(got, Err(TokenFault::Kept(_))), "{text}: {got:?}");
        let got = t.fresh(&login(text)).await;
        assert!(matches!(got, Err(TokenFault::Kept(_))), "{text}: {got:?}");
    }
    assert_eq!(sent(&fake), 0);
    assert!(bytes_under(&dir).is_empty());
}

#[tokio::test]
async fn a_fresh_token_comes_from_the_kept_refresh_token_which_is_rotated() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let me = login(fake::LOGIN);
    t.poll(&me, &mut code(fake::DEVICE_CODE)).await.unwrap();
    let before = sent(&fake);
    let got = fresh_secret(t.fresh(&me).await);
    assert_eq!(got, Ok(fake::USER_TOKEN.to_owned()));
    assert_eq!(sent(&fake) - before, 2, "the refresh, then who it is");
    // The refresh token went in the body alone, beside the client's secret.
    let asked = fake.calls();
    let (_, path, auth, body) = &asked[asked.len() - 2];
    assert_eq!(path, "/login/oauth/access_token");
    assert!(auth.is_empty() || !auth.contains("fake-refresh"), "{auth}");
    assert_eq!(body["refresh_token"], "fake-refresh-1");
    assert_eq!(body["grant_type"], "refresh_token");
    // GitHub rotated it: the new one is kept in place of the old.
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let refresh = kept.take(&me).unwrap().expect("kept");
    assert_eq!(refresh.secret.expose(), "fake-refresh-2");
    assert!(!holds(&bytes_under(&dir), "fake-refresh-2"));
}

#[tokio::test]
async fn with_nothing_kept_the_person_is_asked_again_and_github_is_not() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let got = fresh_secret(t.fresh(&login(fake::LOGIN)).await);
    assert_eq!(got, Err("ask again".into()));
    assert_eq!(sent(&fake), 0);
}

/// A refresh token GitHub no longer takes, revoked or past its six
/// months: the person is asked again, and it is no longer kept.
#[tokio::test]
async fn a_refresh_token_github_no_longer_takes_is_forgotten_and_asks_again() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let me = login(fake::LOGIN);
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let year = At::new(net::now() + 365 * 86_400);
    kept.keep(&me, &Token::new(Secret::new("revoked"), year))
        .unwrap();
    let got = fresh_secret(t.fresh(&me).await);
    assert_eq!(got, Err("ask again".into()));
    assert!(kept.take(&me).unwrap().is_none(), "forgotten");
}

/// A kept refresh token past its time is not sent: the person is asked
/// again.
#[tokio::test]
async fn a_kept_refresh_token_past_its_time_is_not_sent() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let me = login(fake::LOGIN);
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    kept.keep(
        &me,
        &Token::new(Secret::new("fake-refresh-1"), At::new(net::now() - 1)),
    )
    .unwrap();
    let got = fresh_secret(t.fresh(&me).await);
    assert_eq!(got, Err("ask again".into()));
    assert_eq!(sent(&fake), 0);
    assert!(kept.take(&me).unwrap().is_none(), "forgotten");
}

/// A refresh that gives another account's token is not this person's:
/// nothing is handed out, and the kept token goes.
#[tokio::test]
async fn a_refresh_for_another_account_hands_nothing_out() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-secret"), &dir);
    let me = login(fake::LOGIN);
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let year = At::new(net::now() + 365 * 86_400);
    kept.keep(&me, &Token::new(Secret::new("fake-refresh-other"), year))
        .unwrap();
    let got = fresh_secret(t.fresh(&me).await);
    assert_eq!(got, Err("ask again".into()));
    assert!(kept.take(&me).unwrap().is_none(), "forgotten");
}

/// GitHub refusing the App's own client is no reason to drop the
/// person's token: it is kept for when the client is put right.
#[tokio::test]
async fn a_refused_client_keeps_the_refresh_token() {
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "another-secret"), &dir);
    let me = login(fake::LOGIN);
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let year = At::new(net::now() + 365 * 86_400);
    kept.keep(&me, &Token::new(Secret::new("fake-refresh-1"), year))
        .unwrap();
    let got = t.fresh(&me).await.map(|_| ());
    assert_eq!(
        got,
        Err(TokenFault::GitHub(Outcome::Refused(Refusal::Invalid)))
    );
    assert!(kept.take(&me).unwrap().is_some(), "still kept");
}

#[test]
fn a_sealed_token_opens_only_with_its_key_and_under_its_login() {
    let dir = TestDir::new("person-tokens");
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let year = At::new(net::now() + 365 * 86_400);
    let me = login("someone");
    kept.keep(&me, &Token::new(Secret::new("refresh-a"), year))
        .unwrap();
    let back = kept.take(&me).unwrap().unwrap();
    assert_eq!(back.secret.expose(), "refresh-a");
    assert_eq!(back.until.secs(), year.secs());

    // Another key does not open it.
    let other = Kept::open(&dir, &Secret::new(OTHER_KEY)).unwrap();
    assert!(other.take(&me).is_err());

    // Moved to another login's name, it does not open as theirs.
    std::fs::copy(dir.join("someone"), dir.join("someone-else")).unwrap();
    assert!(kept.take(&login("someone-else")).is_err());

    // A changed byte does not open.
    let mut bytes = std::fs::read(dir.join("someone")).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(dir.join("someone"), bytes).unwrap();
    assert!(kept.take(&me).is_err());

    // A login is one file whatever its case.
    kept.keep(
        &login("MixedCase"),
        &Token::new(Secret::new("refresh-b"), year),
    )
    .unwrap();
    let back = kept.take(&login("mixedcase")).unwrap().unwrap();
    assert_eq!(back.secret.expose(), "refresh-b");
    assert!(dir.join("mixedcase").exists());

    kept.forget(&login("mixedcase")).unwrap();
    assert!(kept.take(&login("MixedCase")).unwrap().is_none());
}

/// A key that is not 32 bytes of hex seals nothing.
#[test]
fn a_key_that_is_not_32_bytes_of_hex_is_refused() {
    let dir = TestDir::new("person-tokens");
    for key in [
        "",
        "00",
        &KEY[..62],
        &format!("{KEY}00"),
        &KEY.replace('0', "g"),
    ] {
        assert!(Kept::open(&dir, &Secret::new(key)).is_err(), "{key}");
    }
}

/// Neither the key nor the client's secret is ever in a log line.
#[test]
fn the_tokens_show_no_secret() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _in = rt.enter();
    let fake = fake::start(fake::Script::default());
    let dir = TestDir::new("person-tokens");
    let t = tokens_of(&fake, client(&fake, "client-id", "client-s3cret"), &dir);
    let shown = format!("{t:?}");
    assert!(shown.contains("client-id"), "{shown}");
    assert!(!shown.contains("client-s3cret"), "{shown}");
    assert!(!shown.contains(KEY), "{shown}");
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    assert!(!format!("{kept:?}").contains(KEY));
}

#[test]
fn an_access_token_is_due_for_renewal_once_less_than_the_margin_is_left() {
    let now = At::new(1_000_000);
    let at = |left: i64| Token::new(Secret::new("t"), At::new(1_000_000 + left));
    // Ten minutes, as the factory's own tokens are kept fresh.
    assert_eq!(RENEW_LEFT, 600);
    let margin = i64::from(RENEW_LEFT);
    assert!(!due(&at(margin + 1), now));
    assert!(due(&at(margin), now));
    assert!(due(&at(0), now));
    assert!(due(&at(-5), now));
    assert!(!due(&at(8 * 3600), now));
}

/// The flow and a refresh recorded live against the fake, and played back
/// with nothing sent: the recording holds no device code, client secret,
/// access token or refresh token.
#[tokio::test]
async fn a_recording_of_the_flow_holds_no_credential() {
    let fake = Arc::new(fake::start(fake::Script::default()));
    let recorder = Arc::new(Recorder::new());
    let (ring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, ring);
    options.api = fake.url.clone();
    options.app = Some(app());
    options.tokens = Arc::new(Tokens::new());
    options.record = Some(Arc::clone(&recorder));
    let site = GitHub::new(options).expect("a recording site");
    let dir = TestDir::new("person-tokens");
    let kept = Kept::open(&dir, &Secret::new(KEY)).unwrap();
    let t = PersonTokens::over(site, client(&fake, "client-id", "client-secret"), kept);
    let me = login(fake::LOGIN);
    t.start().await.expect("started");
    t.poll(&me, &mut code(fake::DEVICE_CODE))
        .await
        .expect("granted");
    fresh_secret(t.fresh(&me).await).expect("fresh");
    let recording = recorder.recording("the fake's device flow");
    let text = serde_json::to_string_pretty(&recording).unwrap();
    for secret in [
        fake::DEVICE_CODE,
        "client-secret",
        fake::USER_TOKEN,
        "fake-refresh-1",
        "fake-refresh-2",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}
