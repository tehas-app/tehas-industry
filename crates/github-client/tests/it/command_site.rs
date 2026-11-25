//! A command's site on GitHub's wire, as a host command or the fleet's
//! laptop tool makes it (`ports::command_site`): who each request goes as
//! is in its authorization header alone, and no credential is in a path,
//! a query or a body (rule 5). GitHub is a fake on 127.0.0.1.

use std::time::Duration;

use github_client::App;
use github_client::app::{access_tokens_path, installation_path};
use github_client::ports::{HOST, Handles, Reach, command_site, on_own_runtime};
use serde_json::json;
use tehas_ports::{Actor, Got, Outcome, Scope, Secret};
use testing::fake_http::{self, Fake, Seen};

const KEY: &str = include_str!("../fixtures/test-app-key.pem");
const REPO: &str = "acme/w";
const INSTALLATION: u64 = 174742089;
const MINTED: &str = "ghs_minted_on_the_wire";
const GH_TOKEN: &str = "gho_laptop_token_0123456789";

fn app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
    }
}

/// `pass` on a command's site of `REPO` on `g`, acting as `reach`.
fn on<T: Send + 'static>(
    g: &Fake,
    reach: Reach,
    pass: impl FnOnce(&Handles) -> Got<T> + Send + 'static,
) -> Got<T> {
    let api = g.url.clone();
    on_own_runtime(
        move || {
            command_site(
                "industry-test",
                REPO,
                reach,
                Some(&api),
                Duration::from_secs(20),
            )
        },
        HOST,
        pass,
    )
    .expect("a site")
}

/// A fake with the App installed on acme, minting `MINTED`.
fn installed() -> Fake {
    let g = fake_http::start();
    g.set(
        &installation_path(REPO).unwrap(),
        200,
        &json!({"id": INSTALLATION}),
    );
    g.set(
        &access_tokens_path(INSTALLATION),
        201,
        &json!({"token": MINTED, "expires_at": "2099-01-01T00:00:00Z"}),
    );
    g
}

fn mint_of(g: &Fake) -> Seen {
    let path = access_tokens_path(INSTALLATION);
    g.seen()
        .into_iter()
        .find(|s| s.path == path)
        .unwrap_or_else(|| panic!("a mint: {}", g.lines()))
}

/// No secret is in a request's path, query or body.
fn assert_no_secret_outside_the_header(g: &Fake, secrets: &[&str]) {
    for s in g.seen() {
        for secret in secrets {
            assert!(!s.line().contains(secret), "{secret} in {}", s.line());
            assert!(
                !s.body.contains(secret),
                "{secret} in the body of {}",
                s.line()
            );
        }
    }
}

/// The App's JSON Web Token of a request: GitHub decodes it only under
/// `Bearer`.
fn jwt_of(s: &Seen) -> String {
    let jwt = s
        .header("authorization")
        .and_then(|a| a.strip_prefix("Bearer "))
        .unwrap_or_else(|| panic!("no bearer: {}", s.line()));
    assert_eq!(jwt.split('.').count(), 3, "{jwt}");
    jwt.to_owned()
}

#[test]
fn a_strangers_read_carries_no_authorization_header() {
    let g = fake_http::start();
    let _ = on(&g, Reach::Anonymous, |h| {
        h.code_host(&Actor::Anonymous)?.facts()
    });
    let seen = g.seen();
    assert!(!seen.is_empty(), "GitHub was asked");
    for s in &seen {
        assert_eq!(s.header("authorization"), None, "{}", s.line());
        assert!(s.header("user-agent").is_some(), "{}", s.line());
    }
}

#[test]
fn an_operators_read_carries_their_token_as_a_bearer_and_nowhere_else() {
    let g = fake_http::start();
    let reach = Reach::Operator(Secret::new(GH_TOKEN));
    let _ = on(&g, reach, |h| h.code_host(&Actor::Operator)?.facts());
    let seen = g.seen();
    assert!(!seen.is_empty(), "GitHub was asked");
    for s in &seen {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {GH_TOKEN}").as_str()),
            "{}",
            s.line()
        );
    }
    assert_no_secret_outside_the_header(&g, &[GH_TOKEN]);
}

#[test]
fn the_installation_is_looked_up_then_the_token_minted_with_the_jwt_as_a_bearer() {
    let g = installed();
    let token = on(&g, Reach::App(app()), |h| {
        h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Full)
    })
    .unwrap();
    assert_eq!(token.secret.expose(), MINTED);
    let seen = g.seen();
    let [lookup, ask] = seen.as_slice() else {
        panic!("two requests: {}", g.lines())
    };
    assert_eq!(
        lookup.line(),
        format!("GET {}", installation_path(REPO).unwrap())
    );
    assert_eq!(
        ask.line(),
        format!("POST {}", access_tokens_path(INSTALLATION))
    );
    let looked_up = jwt_of(lookup);
    let minted_with = jwt_of(ask);
    assert_no_secret_outside_the_header(&g, &[MINTED, &looked_up, &minted_with, "PRIVATE KEY"]);
}

#[test]
fn a_files_token_is_minted_to_read_code_of_its_repository_alone() {
    let g = installed();
    on(&g, Reach::App(app()), |h| {
        h.identity(&Actor::Ours(Scope::Files))?.token(Scope::Files)
    })
    .unwrap();
    let sent: serde_json::Value = serde_json::from_str(&mint_of(&g).body).unwrap();
    assert_eq!(
        sent,
        json!({"repositories": ["w"], "permissions": {"contents": "read"}})
    );
}

/// The factory's token goes as a bearer to the reads it makes, and the
/// App's JSON Web Token to none of them.
#[test]
fn the_apps_reads_carry_the_minted_token() {
    let g = installed();
    let _ = on(&g, Reach::App(app()), |h| {
        h.code_host(&Actor::Ours(Scope::Files))?.facts()
    });
    let mint = access_tokens_path(INSTALLATION);
    let install = installation_path(REPO).unwrap();
    let reads: Vec<Seen> = g
        .seen()
        .into_iter()
        .filter(|s| s.path != mint && s.path != install)
        .collect();
    assert!(!reads.is_empty(), "{}", g.lines());
    for s in &reads {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {MINTED}").as_str()),
            "{}",
            s.line()
        );
    }
    assert_no_secret_outside_the_header(&g, &[MINTED, "eyJ"]);
}

/// A mint GitHub refuses, or answers with no good token, is an outcome
/// whose words hold no token, no JSON Web Token and no part of the key.
#[test]
fn a_mint_that_fails_says_so_with_no_secret() {
    for (status, body) in [
        (401, r#"{"message":"Bad credentials"}"#),
        (403, r#"{"message":"Forbidden"}"#),
        (201, "{}"),
        (201, r#"{"token":"ghs_no_expiry"}"#),
        (
            201,
            r#"{"token":"ghs_two words","expires_at":"2099-01-01T00:00:00Z"}"#,
        ),
        (201, "not json"),
    ] {
        let g = installed();
        g.set_raw(&access_tokens_path(INSTALLATION), status, body, &[]);
        let got = on(&g, Reach::App(app()), |h| {
            h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Full)
        });
        let Err(o) = got else {
            panic!("{status} {body}: a token");
        };
        let said = format!("{} {o:?}", o.line());
        let jwt = jwt_of(&mint_of(&g));
        for secret in [&jwt[..], "eyJ", "ghs_", "PRIVATE KEY", "Bad credentials"] {
            assert!(
                !said.contains(secret),
                "{status} {body}: {secret} in {said}"
            );
        }
    }
}

#[test]
fn a_mint_github_cannot_be_reached_for_is_unavailable() {
    // Port 9 is privileged and nothing listens there.
    let got = on_own_runtime(
        || {
            command_site(
                "industry-test",
                REPO,
                Reach::App(app()),
                Some("http://127.0.0.1:9"),
                Duration::from_secs(20),
            )
        },
        HOST,
        |h| h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Full),
    )
    .expect("a site");
    let Err(o) = got else {
        panic!("a token from nowhere");
    };
    assert!(matches!(o, Outcome::Unavailable { .. }), "{o:?}");
    let said = format!("{} {o:?}", o.line());
    for secret in ["eyJ", "ghs_", "PRIVATE KEY"] {
        assert!(!said.contains(secret), "{secret} in {said}");
    }
}
