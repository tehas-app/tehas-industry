//! bootstrap's download of industry's release against a fake GitHub, with
//! the token `gh` is signed in with on a laptop, or as a stranger.

use std::io;

use industry::host::bootstrap::download;
use provision::backend::Output;
use provision::create::Runner;
use provision::layout::release::files;
use serde_json::json;
use testing::fake_http::{self, Answer, Fake};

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
