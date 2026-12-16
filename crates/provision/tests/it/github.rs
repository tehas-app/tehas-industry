//! What industry asks of GitHub from the host through github-client's ports
//! (I4 slice 22b), against tehas's fake site over a `World`: whether a
//! stranger sees a repository, and the token `gh` is signed in with on a
//! laptop. The App's own setup and its tokens are the credential port's,
//! tested there once the seam answers.

use std::io;
use std::sync::{Arc, Mutex};

use provision::Output;
use provision::create::Runner;
use provision::github::{
    Reach, ambient_token, download_release, is_public, release_files_if_any,
    stranger_facts,
};
use tehas_ports::fake::{FakeSite, Fault, Faulty, MemoryTokens, Op, World};
use tehas_ports::{
    Actor, Body, Caller, NewRelease, Scope as PortScope, Site, TagName,
};
use testing::TestDir;


/// Runs nothing; its code host is `world`, whose site keeps the tokens it
/// mints in `tokens`.
struct Host {
    world: World,
    tokens: Arc<MemoryTokens>,
    reaches: Mutex<Vec<&'static str>>,
    /// What every call of one method answers, if any.
    fault: Option<(Op, Fault)>,
}

impl Runner for Host {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        Err(io::Error::other("nothing runs here"))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn code_host_site(&self, _repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
        self.reaches.lock().unwrap().push(match reach {
            Reach::App(_) => "app",
            Reach::Operator(_) => "operator",
            Reach::Anonymous => "anonymous",
        });
        let tokens: Arc<dyn tehas_ports::TokenStore> = self.tokens.clone();
        let site = FakeSite::new(&self.world).with_tokens(tokens);
        Ok(match self.fault {
            Some((op, fault)) => Arc::new(Faulty::new(site).on(op, fault)),
            None => Arc::new(site),
        })
    }
}

fn host(world: World) -> Host {
    let tokens = Arc::new(MemoryTokens::new(world.clock()));
    Host {
        world,
        tokens,
        reaches: Mutex::default(),
        fault: None,
    }
}

#[test]
fn a_repository_is_public_when_a_stranger_sees_it() {
    let h = host(World::new().named("acme/w"));
    assert!(is_public(&h, "acme/w"));
    assert_eq!(*h.reaches.lock().unwrap(), ["anonymous"]);
    let h = host(World::new().named("acme/w").private());
    assert!(!is_public(&h, "acme/w"));
}

/// A malformed name makes no site: never public, and nothing asked.
#[test]
fn a_malformed_name_is_never_public() {
    let l = Laptop::new("http://127.0.0.1:9", None);
    assert!(!is_public(&l, "not-a-repo"));
}

/// A draft is no release: its files are not listed and nothing of it is
/// downloaded, as 1.x's read by the tag never gave a draft.
#[test]
fn a_draft_release_is_no_release() {
    let world = World::new().named("acme/w");
    let at = world.head("main").expect("main");
    let world = world.tag("v1.0.0", &at);
    let new = NewRelease {
        tag: TagName::new("v1.0.0").unwrap(),
        title: "v1.0.0".to_owned(),
        notes: Body::Text(String::new()),
        draft: true,
        prerelease: false,
    };
    FakeSite::new(&world)
        .code_host_writes(&Actor::Ours(PortScope::Full), Caller::new("test"))
        .unwrap()
        .new_release(&new)
        .unwrap();
    let h = host(world);
    let reach = Reach::Anonymous;
    assert_eq!(
        release_files_if_any(&h, "acme/w", "v1.0.0", &reach),
        Ok(None)
    );
    let dir = TestDir::new("provision-draft");
    let e = download_release(&h, "acme/w", "v1.0.0", &[], &dir, &reach).unwrap_err();
    assert!(e.contains("not found"), "{e}");
}

/// A file this machine cannot write is said as its own error, never as
/// GitHub's answer, and no file is left under the release file's name.
#[test]
fn a_disk_that_will_not_take_a_file_is_said_as_itself() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")]);
    let h = host(world);
    let dir = TestDir::new("provision-disk");
    // The part file's name is taken by a folder, so it cannot be made.
    std::fs::create_dir(dir.join("tehas.tar.gz.part")).unwrap();
    let names = ["tehas.tar.gz".to_owned()];
    let e = download_release(&h, "acme/w", "v1.0.0", &names, &dir, &Reach::Anonymous).unwrap_err();
    assert!(e.contains("tehas.tar.gz.part: "), "{e}");
    assert!(!e.contains("does not read"), "{e}");
    assert!(!dir.join("tehas.tar.gz").exists());
}

/// A release file is written whole under its own name, with no part file
/// left beside it.
#[test]
fn a_release_file_lands_whole_under_its_name() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")]);
    let h = host(world);
    let dir = TestDir::new("provision-whole");
    let names = ["tehas.tar.gz".to_owned()];
    download_release(&h, "acme/w", "v1.0.0", &names, &dir, &Reach::Anonymous).unwrap();
    assert_eq!(
        std::fs::read(dir.join("tehas.tar.gz")).unwrap(),
        b"the tarball"
    );
    assert!(!dir.join("tehas.tar.gz.part").exists());
}

/// A stranger's view of a repository is `CodeHost::facts` as
/// `Actor::Anonymous`, on a site that holds no credential.
#[test]
fn a_strangers_facts_are_read_with_no_credential() {
    let h = host(World::new().named("acme/w"));
    let facts = stranger_facts(&h, "acme/w").unwrap().unwrap();
    assert!(facts.public);
    assert_eq!(facts.name.as_str(), "acme/w");
    assert_eq!(*h.reaches.lock().unwrap(), ["anonymous"]);
    assert_eq!(h.world.sent_by(&Actor::Anonymous), h.world.sent());
    let h = host(World::new().named("acme/w").private());
    assert_eq!(
        stranger_facts(&h, "acme/w").unwrap(),
        Err(tehas_ports::Outcome::NotFound)
    );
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
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.asked
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        match (program, self.gh) {
            ("gh", Some((status, stdout))) if args == ["auth", "token"] => Ok(Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: String::new(),
                stderr_bytes: 0,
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
