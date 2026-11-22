//! What industry asks GitHub, through `github-client`, against a fake
//! GitHub: the app's installation looked up, its token (narrowed or not), its
//! login, an anonymous read, and the token `gh` is signed in with on a laptop.

use std::io;

use provision::backend::Output;
use provision::create::Runner;
use provision::github::{
    App, Scope, ambient_token, get_anonymous, is_public, login, mint, mint_read, release_token,
};
use serde_json::json;
use testing::fake_http::{self, Fake};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const MINT: &str = "/app/installations/174742089/access_tokens";
const LOOKUP: &str = "/repos/acme/w/installation";

fn app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
    }
}

/// Runs nothing, and points GitHub's API at the fake.
struct Host(Fake);

impl Runner for Host {
    fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        Err(io::Error::other("nothing runs here"))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn github_api(&self) -> String {
        self.0.url.clone()
    }
}

fn host() -> Host {
    let h = Host(fake_http::start());
    h.0.set(LOOKUP, 200, &json!({"id": 174742089}));
    h
}

#[test]
fn the_installation_is_looked_up_then_the_token_minted_with_the_jwt_as_a_bearer() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_installation_token", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert_eq!(
        mint(&h, &app(), "acme/w", None).unwrap(),
        "ghs_installation_token"
    );
    let seen = h.0.seen();
    let [lookup, ask] = seen.as_slice() else {
        panic!("two requests: {}", h.0.lines())
    };
    assert_eq!(lookup.line(), format!("GET {LOOKUP}"));
    assert_eq!(ask.line(), format!("POST {MINT}"));
    for s in [lookup, ask] {
        // GitHub decodes an app's JSON Web Token only under `Bearer`.
        let jwt = s
            .header("authorization")
            .and_then(|a| a.strip_prefix("Bearer "))
            .expect("a bearer");
        assert_eq!(jwt.split('.').count(), 3, "{jwt}");
    }
    // Unscoped: no body. A host command keeps nothing: the next mint looks
    // the installation up again.
    assert!(ask.body.is_empty(), "{:?}", ask.body);
    mint(&h, &app(), "acme/w", None).unwrap();
    assert_eq!(h.0.asked(LOOKUP), 2);
}

#[test]
fn a_scoped_token_names_its_repositories_and_permissions() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_scoped", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    let scope = Scope::agents(&["w".to_owned()]);
    assert_eq!(
        mint(&h, &app(), "acme/w", Some(&scope)).unwrap(),
        "ghs_scoped"
    );
    let seen = h.0.seen();
    let sent: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(sent, scope.json());
}

#[test]
fn a_release_is_read_with_a_token_that_reads_code_of_that_repository_alone() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_read", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert_eq!(mint_read(&h, &app(), "acme/w").unwrap(), "ghs_read");
    let seen = h.0.seen();
    let sent: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
    assert_eq!(
        sent,
        json!({"repositories": ["w"], "permissions": {"contents": "read"}})
    );
}

#[test]
fn a_public_release_repository_is_read_with_no_token_and_no_installation() {
    let h = host();
    h.0.set("/repos/acme/w", 200, &json!({"private": false}));
    assert!(is_public(&h, "acme/w"));
    assert_eq!(release_token(&h, &app(), "acme/w").unwrap(), None);
    let lines: Vec<String> = h.0.seen().iter().map(|s| s.line()).collect();
    assert!(
        lines
            .iter()
            .all(|l| !l.contains("installation") && !l.contains("access_tokens")),
        "{lines:?}"
    );
}

#[test]
fn a_private_release_repository_gets_a_read_token_and_an_unanswered_check_counts_as_private() {
    let h = host();
    h.0.set("/repos/acme/w", 404, &json!({"message": "Not Found"}));
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_read", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert!(!is_public(&h, "acme/w"));
    assert_eq!(
        release_token(&h, &app(), "acme/w").unwrap(),
        Some("ghs_read".to_owned())
    );
    // A malformed name is never asked about, and never public.
    assert!(!is_public(&h, "not-a-repo"));
    assert!(mint_read(&h, &app(), "not-a-repo").is_err());
}

#[test]
fn a_refused_scope_names_the_repositories() {
    let h = host();
    h.0.set(
        MINT,
        422,
        &json!({"message": "repositories not accessible"}),
    );
    let scope = Scope::agents(&["w".to_owned(), "w-backlog".to_owned()]);
    let e = mint(&h, &app(), "acme/w", Some(&scope)).unwrap_err();
    assert!(
        e.contains("w, w-backlog") && e.contains("not installed"),
        "{e}"
    );
    // Unscoped, a 422 is only a status.
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("422") && !e.contains("not installed"), "{e}");
}

#[test]
fn a_missing_installation_says_which_owner() {
    let h = host();
    let e = mint(&h, &app(), "nobody-acme/w", None).unwrap_err();
    assert!(e.contains("nobody-acme") && e.contains("404"), "{e}");
}

#[test]
fn login_is_the_slug_and_bot() {
    let h = host();
    h.0.set("/app", 200, &json!({"slug": "acme-industry"}));
    assert_eq!(login(&h, &app()).unwrap(), "acme-industry[bot]");
    let seen = h.0.seen();
    assert_eq!(seen[0].line(), "GET /app");
    assert!(
        seen[0]
            .header("authorization")
            .unwrap()
            .starts_with("Bearer ey")
    );
    h.0.set("/app", 200, &json!({}));
    assert!(login(&h, &app()).is_err());
}

#[test]
fn a_mint_github_refuses_says_why() {
    let h = host();
    h.0.set(MINT, 401, &json!({"message": "Bad credentials"}));
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("acme/w") && e.contains("401"), "{e}");
    h.0.set(MINT, 201, &json!({}));
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("no token"), "{e}");
    h.0.set_raw(MINT, 201, "not json", &[]);
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("could not be read"), "{e}");
}

#[test]
fn an_unreachable_github_is_a_reason() {
    // Port 1 is privileged and nothing listens there. A port bound and
    // dropped here could be taken by another test's fake GitHub before the
    // mint, which then answers it.
    let mut h = host();
    h.0.url = "http://127.0.0.1:1".to_owned();
    let e = mint(&h, &app(), "acme/w", None).unwrap_err();
    assert!(e.contains("could not be reached"), "{e}");
}

#[test]
fn an_anonymous_read_carries_no_credential() {
    let h = host();
    h.0.set("/repos/example-org/tehas", 200, &json!({"private": false}));
    let (status, body) = get_anonymous(&h, "/repos/example-org/tehas").unwrap();
    assert_eq!(status, 200);
    assert_eq!(&body[..], br#"{"private":false}"#);
    let seen = h.0.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].header("authorization"), None);
    assert!(seen[0].header("user-agent").is_some());
}

/// A laptop whose `gh auth token` answers `gh` (its exit status and what it
/// prints), or does not run at all when `gh` is None, against the GitHub at
/// `api`.
struct Laptop {
    api: String,
    gh: Option<(i32, &'static str)>,
    asked: std::cell::RefCell<Vec<String>>,
}

impl Laptop {
    fn new(api: &str, gh: Option<(i32, &'static str)>) -> Laptop {
        Laptop {
            api: api.to_owned(),
            gh,
            asked: std::cell::RefCell::new(Vec::new()),
        }
    }
}

impl Runner for Laptop {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.asked
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        match (program, self.gh) {
            ("gh", Some((status, stdout))) if args == ["auth", "token"] => Ok(Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
            }),
            _ => Err(io::Error::new(io::ErrorKind::NotFound, "not here")),
        }
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn github_api(&self) -> String {
        self.api.clone()
    }
}

const GH_TOKEN: &str = "gho_laptop_token_0123456789";

#[test]
fn the_ambient_token_is_gh_s_sign_in_or_none() {
    let l = Laptop::new(
        "http://127.0.0.1:9",
        Some((0, "gho_laptop_token_0123456789\n")),
    );
    assert_eq!(ambient_token(&l).as_deref(), Some(GH_TOKEN));
    assert_eq!(*l.asked.borrow(), ["gh auth token"]);
    for gh in [
        Some((1, "")),
        Some((4, "")),
        Some((0, "")),
        Some((0, " \n")),
        None,
    ] {
        let l = Laptop::new("http://127.0.0.1:9", gh);
        assert_eq!(ambient_token(&l), None, "{gh:?}");
    }
}
