//! bootstrap's download of industry's release from the code host, tehas's
//! fake site over a `World` (I4 slice 22b): as the operator, with the token
//! `gh` is signed in with on a laptop, or as a stranger.

use std::io;
use std::sync::{Arc, Mutex};

use industry_host::bootstrap::download;
use provision::backend::Output;
use provision::create::Runner;
use provision::github::Reach;
use provision::layout::release::{REPO, files};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{Actor, Site};

/// A laptop whose `gh auth token` answers `gh` (its exit status and what it
/// prints), or does not run at all when `gh` is None, against the code
/// host `world`.
struct Laptop {
    world: World,
    gh: Option<(i32, &'static str)>,
    asked: std::cell::RefCell<Vec<String>>,
    /// The credential each site was made with, if any.
    tokens: Mutex<Vec<Option<String>>>,
}

impl Laptop {
    fn new(world: World, gh: Option<(i32, &'static str)>) -> Laptop {
        Laptop {
            world,
            gh,
            asked: std::cell::RefCell::new(Vec::new()),
            tokens: Mutex::default(),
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

    fn code_host_site(&self, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
        assert_eq!(repo, REPO);
        let token = match reach {
            Reach::Operator(t) => Some(t.expose().to_owned()),
            Reach::Anonymous => None,
            Reach::App(_) => panic!("a laptop has no App"),
        };
        self.tokens.lock().unwrap().push(token);
        Ok(Arc::new(FakeSite::new(&self.world)))
    }
}

const GH_TOKEN: &str = "gho_laptop_token_0123456789";

/// Industry's release repository with the release `tag` carrying `files`.
fn release(tag: &str, files: &[String]) -> World {
    let bodies: Vec<(&str, &[u8])> = files.iter().map(|n| (n.as_str(), n.as_bytes())).collect();
    World::new().named(REPO).release(tag, &bodies)
}

#[test]
fn bootstrap_downloads_the_release_as_the_operator() {
    let names = files("v0.2.0", "x86_64").to_vec();
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new(
        release("v0.2.0", &names),
        Some((0, "gho_laptop_token_0123456789\n")),
    );
    download(&l, "v0.2.0", "x86_64", &dir).unwrap();
    for n in &names {
        assert_eq!(std::fs::read_to_string(dir.join(n)).unwrap(), *n);
    }
    assert_eq!(*l.tokens.lock().unwrap(), [Some(GH_TOKEN.to_owned())]);
    assert!(l.world.sent_by(&Actor::Operator) > 0);
    assert_eq!(l.world.sent_by(&Actor::Anonymous), 0);
    assert!(l.asked.borrow().iter().all(|c| !c.contains(GH_TOKEN)));
}

#[test]
fn bootstrap_without_a_gh_sign_in_downloads_as_a_stranger() {
    let names = files("v0.2.0", "aarch64").to_vec();
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new(release("v0.2.0", &names), Some((1, "")));
    download(&l, "v0.2.0", "aarch64", &dir).unwrap();
    assert_eq!(*l.tokens.lock().unwrap(), [None]);
    assert_eq!(l.world.sent_by(&Actor::Operator), 0);
    for n in &names {
        assert!(dir.join(n).is_file(), "{n} downloaded");
    }
}

#[test]
fn bootstrap_stops_before_any_download_when_the_release_lacks_a_file() {
    let [tarball, sha, _] = files("v0.2.0", "x86_64");
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new(release("v0.2.0", &[tarball, sha]), None);
    let e = download(&l, "v0.2.0", "x86_64", &dir).unwrap_err();
    assert!(
        e.contains("download v0.2.0 for x86_64") && e.contains(".minisig"),
        "{e}"
    );
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        0,
        "nothing downloaded"
    );
}
