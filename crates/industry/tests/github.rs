//! What industry asks GitHub, through `github-client`, against a fake
//! GitHub: the installation token, an anonymous read, the token `gh` is
//! signed in with on a laptop, and bootstrap's download with it.

use std::io;

use industry::backend::Output;
use industry::create::Runner;
use industry::github::{ambient_token, get_anonymous, mint};
use industry::host::bootstrap::download;
use industry::host::release::files;
use serde_json::json;
use testing::fake_http::{self, Answer, Fake};

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const MINT: &str = "/app/installations/174742089/access_tokens";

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
    Host(fake_http::start())
}

#[test]
fn the_token_is_minted_with_the_jwt_as_a_bearer() {
    let h = host();
    h.0.set(
        MINT,
        201,
        &json!({"token": "ghs_installation_token", "expires_at": "2099-01-01T00:00:00Z"}),
    );
    assert_eq!(
        mint(&h, 5452597, 174742089, KEY).unwrap(),
        "ghs_installation_token"
    );
    let seen = h.0.seen();
    let [ask] = seen.as_slice() else {
        panic!("one request: {}", h.0.lines())
    };
    assert_eq!(ask.line(), format!("POST {MINT}"));
    // GitHub decodes an app's JSON Web Token only under `Bearer`.
    let jwt = ask
        .header("authorization")
        .and_then(|a| a.strip_prefix("Bearer "))
        .expect("a bearer");
    assert_eq!(jwt.split('.').count(), 3, "{jwt}");
}

#[test]
fn a_mint_github_refuses_says_why() {
    let h = host();
    h.0.set(MINT, 401, &json!({"message": "Bad credentials"}));
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
    assert!(e.contains("174742089") && e.contains("401"), "{e}");
    h.0.set(MINT, 201, &json!({}));
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
    assert!(e.contains("no token"), "{e}");
    h.0.set_raw(MINT, 201, "not json", &[]);
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
    assert!(e.contains("could not be read"), "{e}");
}

#[test]
fn an_unreachable_github_is_a_reason() {
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    let mut h = host();
    h.0.url = url;
    let e = mint(&h, 5452597, 174742089, KEY).unwrap_err();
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

/// A fake GitHub with industry's release `tag` carrying `files`, each
/// redirected to `storage`, and the storage itself.
fn release(tag: &str, files: &[String]) -> (Fake, Fake) {
    let storage = fake_http::start_with(|s| Answer::new(200, format!("the file {}", s.path)));
    let to = storage.url.clone();
    let path = format!("/repos/tehas-app/tehas-industry/releases/tags/{tag}");
    let assets: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, n)| json!({"id": i + 1, "name": n}))
        .collect();
    let body = json!({"tag_name": tag, "assets": assets}).to_string();
    let api = fake_http::start_with(move |s| {
        if s.path == path {
            Answer::new(200, body.clone())
        } else if let Some(id) = s
            .path
            .strip_prefix("/repos/tehas-app/tehas-industry/releases/assets/")
        {
            Answer::new(302, "").with_header("location", &format!("{to}/f/{id}"))
        } else {
            Answer::new(404, "")
        }
    });
    (api, storage)
}

#[test]
fn bootstrap_downloads_the_release_with_gh_s_token_kept_from_the_storage() {
    let names = files("v0.2.0", "x86_64").to_vec();
    let (api, storage) = release("v0.2.0", &names);
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new(&api.url, Some((0, "gho_laptop_token_0123456789\n")));
    download(&l, "v0.2.0", "x86_64", &dir).unwrap();
    for n in &names {
        assert!(dir.join(n).is_file(), "{n} downloaded");
    }
    assert!(!api.seen().is_empty());
    for s in api.seen() {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {GH_TOKEN}").as_str()),
            "{}",
            s.line()
        );
    }
    assert_eq!(storage.seen().len(), 3);
    assert!(
        storage
            .seen()
            .iter()
            .all(|s| s.header("authorization").is_none())
    );
    assert!(l.asked.borrow().iter().all(|c| !c.contains(GH_TOKEN)));
}

#[test]
fn bootstrap_without_a_gh_sign_in_downloads_as_a_stranger() {
    let names = files("v0.2.0", "aarch64").to_vec();
    let (api, storage) = release("v0.2.0", &names);
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new(&api.url, Some((1, "")));
    download(&l, "v0.2.0", "aarch64", &dir).unwrap();
    assert!(
        api.seen()
            .iter()
            .all(|s| s.header("authorization").is_none())
    );
    assert_eq!(storage.seen().len(), 3);
}

#[test]
fn bootstrap_stops_before_any_download_when_the_release_lacks_a_file() {
    let [tarball, sha, _] = files("v0.2.0", "x86_64");
    let (api, storage) = release("v0.2.0", &[tarball, sha]);
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new(&api.url, None);
    let e = download(&l, "v0.2.0", "x86_64", &dir).unwrap_err();
    assert!(
        e.contains("download v0.2.0 for x86_64") && e.contains(".minisig"),
        "{e}"
    );
    assert!(storage.seen().is_empty());
}
