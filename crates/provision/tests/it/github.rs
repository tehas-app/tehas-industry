//! What industry asks of GitHub from the host through github-client's ports
//! (I4 slice 22b), against tehas's fake site over a `World`: whether a
//! stranger sees a repository, the App's tokens by their scope and what
//! they cover, and the token `gh` is signed in with on a laptop. The App's
//! own setup (its installation, its login) is github-client's, tested
//! there.

use std::io;
use std::sync::{Arc, Mutex};

use github_client::ports::HOST;
use provision::backend::Output;
use provision::create::Runner;
use provision::github::{
    App, Reach, Scope, ambient_token, download_release, ensure_mark, is_public, mint, mint_read,
    release_files_if_any, stranger_facts,
};
use tehas_ports::fake::{Asked, FakeSite, Fault, Faulty, IdentityOp, MemoryTokens, Op, World};
use tehas_ports::{
    Actor, Body, Caller, Colour, Covers, MarkName, MarkSpec, NewRelease, ProjectName,
    Scope as PortScope, Site, SiteId, TagName, Write,
};
use testing::TestDir;

/// A key made for these tests alone.
const KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

fn app() -> App {
    App {
        id: 5452597,
        pem: KEY.to_owned(),
    }
}

/// Runs nothing; its code host is `world`, whose site keeps the tokens it
/// mints in `tokens`.
struct Host {
    world: World,
    tokens: Arc<MemoryTokens>,
    reaches: Mutex<Vec<&'static str>>,
}

impl Runner for Host {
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
        Ok(Arc::new(FakeSite::new(&self.world).with_tokens(tokens)))
    }
}

fn host(world: World) -> Host {
    let tokens = Arc::new(MemoryTokens::new(world.clock()));
    Host {
        world,
        tokens,
        reaches: Mutex::default(),
    }
}

/// What the App's tokens were kept under, in order.
fn kept(h: &Host) -> Vec<(Covers, PortScope)> {
    h.tokens
        .asked()
        .into_iter()
        .filter_map(|a| match a {
            Asked::Keep(covers, scope) => Some((covers, scope)),
            Asked::Forget(..) => None,
        })
        .collect()
}

#[test]
fn a_repository_is_public_when_a_stranger_sees_it() {
    let h = host(World::new().named("acme/w"));
    assert!(is_public(&h, "acme/w"));
    assert_eq!(*h.reaches.lock().unwrap(), ["anonymous"]);
    let h = host(World::new().named("acme/w").private());
    assert!(!is_public(&h, "acme/w"));
}

#[test]
fn a_release_is_read_with_a_token_that_reads_code_of_that_repository_alone() {
    let h = host(World::new().named("acme/w").private());
    let token = mint_read(&h, &app(), "acme/w").unwrap();
    assert!(!token.is_empty());
    assert_eq!(
        kept(&h),
        [(Covers::Site(SiteId::new("acme/w")), PortScope::Files)]
    );
    assert_eq!(*h.reaches.lock().unwrap(), ["app"]);
}

#[test]
fn an_unscoped_token_covers_its_repository_alone() {
    let h = host(World::new().named("acme/w"));
    mint(&h, &app(), "acme/w", None, HOST).unwrap();
    assert_eq!(
        kept(&h),
        [(Covers::Site(SiteId::new("acme/w")), PortScope::Full)]
    );
}

#[test]
fn an_agents_token_covers_the_repositories_its_scope_names() {
    let h = host(
        World::new()
            .named("acme/w")
            .grant(&["acme/w", "acme/w-backlog"]),
    );
    let scope = Scope::agents(&["w".to_owned(), "w-backlog".to_owned()]);
    mint(&h, &app(), "acme/w", Some(&scope), HOST).unwrap();
    let kept = kept(&h);
    let [(Covers::Projects { projects, .. }, PortScope::Agent)] = kept.as_slice() else {
        panic!("{kept:?}")
    };
    assert_eq!(
        projects.as_slice(),
        [
            ProjectName::new("acme/w"),
            ProjectName::new("acme/w-backlog")
        ]
    );
}

#[test]
fn a_set_past_the_grant_is_refused_and_nothing_kept() {
    let h = host(World::new().named("acme/w").grant(&["acme/w"]));
    let scope = Scope::agents(&["w".to_owned(), "w-backlog".to_owned()]);
    let e = mint(&h, &app(), "acme/w", Some(&scope), HOST).unwrap_err();
    assert!(e.contains("acme/w") && e.contains("may not do this"), "{e}");
    assert!(kept(&h).is_empty());
}

#[test]
fn permissions_industry_does_not_mint_are_refused_before_any_request() {
    let h = host(World::new().named("acme/w"));
    let mut scope = Scope::read(&["w".to_owned()]);
    scope
        .permissions
        .insert("administration".to_owned(), "write".to_owned());
    let e = mint(&h, &app(), "acme/w", Some(&scope), HOST).unwrap_err();
    assert!(e.contains("industry does not mint"), "{e}");
    assert!(h.reaches.lock().unwrap().is_empty());
    assert_eq!(h.world.sent(), 0);
}

/// A malformed name makes no site: never public, never minted for, and
/// nothing asked.
#[test]
fn a_malformed_name_is_never_public_and_never_minted_for() {
    let l = Laptop::new("http://127.0.0.1:9", None);
    assert!(!is_public(&l, "not-a-repo"));
    assert!(mint_read(&l, &app(), "not-a-repo").is_err());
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

/// A project's own label is made as the App, with an agent's token over
/// the one repository.
#[test]
fn a_projects_own_label_is_made_as_the_app() {
    let h = host(World::new().named("acme/w"));
    let spec = MarkSpec {
        name: MarkName::new("concierge").unwrap(),
        colour: Colour::new("ededed").ok(),
        about: Some("For a visitor".to_owned()),
    };
    ensure_mark(&h, &app(), "acme/w", spec.clone()).unwrap();
    assert_eq!(*h.reaches.lock().unwrap(), ["app"]);
    let wrote: Vec<Write> = h.world.wrote().into_iter().map(|w| w.what).collect();
    assert_eq!(wrote, [Write::EnsureMark(spec)]);
    assert!(h.world.sent_by(&Actor::Ours(PortScope::Agent)) > 0);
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

/// A mint the code host fails says why after naming the repository, and
/// never holds a token or the key (rule 5). GitHub's wire is the
/// adapter's, tested there (github-client's `command_site`).
#[test]
fn a_mint_that_fails_says_why_and_names_no_secret() {
    for (fault, says) in [
        (Fault::SignedOut, "no longer good"),
        (Fault::Forbidden, "may not do this"),
        (Fault::Malformed, ""),
        (Fault::Unreachable, "reached"),
    ] {
        let h = Faulted {
            host: host(World::new().named("acme/w")),
            fault: (Op::Identity(IdentityOp::Token), fault),
        };
        let e = mint(&h, &app(), "acme/w", None, HOST).unwrap_err();
        assert!(e.contains("acme/w") && e.contains(says), "{fault:?}: {e}");
        for secret in ["minted-", "PRIVATE KEY", "eyJ"] {
            assert!(!e.contains(secret), "{fault:?}: {secret} in {e}");
        }
        assert!(kept(&h.host).is_empty(), "{fault:?}: a token was kept");
    }
}

/// `Host` whose code host answers `fault` to every call of its method.
struct Faulted {
    host: Host,
    fault: (Op, Fault),
}

impl Runner for Faulted {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host.run(program, args)
    }

    fn code_host_site(&self, _repo: &str, _reach: Reach) -> Result<Arc<dyn Site>, String> {
        let tokens: Arc<dyn tehas_ports::TokenStore> = self.host.tokens.clone();
        let site = FakeSite::new(&self.host.world).with_tokens(tokens);
        let (op, fault) = self.fault;
        Ok(Arc::new(Faulty::new(site).on(op, fault)))
    }
}
