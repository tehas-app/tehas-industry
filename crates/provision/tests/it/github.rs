//! What industry asks of GitHub from the host through github-client's ports
//! (I4 slice 22b), against tehas's fake site over a `World`: whether a
//! stranger sees a repository, the App's tokens by their scope and what
//! they cover, and the token `gh` is signed in with on a laptop. The App's
//! own setup (its installation, its login) is github-client's, tested
//! there.

use std::io;
use std::sync::{Arc, Mutex};

use github_client::ports::HOST;
use provision::Output;
use provision::create::Runner;
use provision::github::{
    App, Reach, Scope, ambient_token, download_release, is_public, latest_release, mint, mint_read,
    release_files, release_files_if_any, stranger_facts,
};
use tehas_ports::fake::{
    Asked, CodeHostOp, FakeSite, Fault, Faulty, IdentityOp, MemoryTokens, Op, World,
};
use tehas_ports::{
    Actor, At, Body, Caller, Covers, NewRelease, Pool, ProjectName, Scope as PortScope, Site,
    SiteId, TagName,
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

/// One rule of a faulty site: a method, the fault it answers, and the
/// actor it answers it for (None: any actor).
type Rule = (Op, Fault, Option<Actor>);

/// Runs nothing; its code host is `world`, whose site keeps the tokens it
/// mints in `tokens`.
struct Host {
    world: World,
    tokens: Arc<MemoryTokens>,
    reaches: Mutex<Vec<&'static str>>,
    /// What every call of one method answers, if any.
    fault: Option<(Op, Fault)>,
    /// Rules the faulty site answers by, after `fault`.
    rules: Vec<Rule>,
}

impl Host {
    /// Answer every call of `op` by `actor` (any actor when None) with
    /// `fault`.
    fn faulty(mut self, op: Op, fault: Fault, actor: Option<Actor>) -> Host {
        self.rules.push((op, fault, actor));
        self
    }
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
        if self.fault.is_none() && self.rules.is_empty() {
            return Ok(Arc::new(site));
        }
        let mut faulty = Faulty::new(site);
        if let Some((op, fault)) = self.fault {
            faulty = faulty.on(op, fault);
        }
        for (op, fault, actor) in &self.rules {
            faulty = faulty.on(*op, *fault);
            if let Some(actor) = actor {
                faulty = faulty.by(actor.clone());
            }
        }
        Ok(Arc::new(faulty))
    }
}

fn host(world: World) -> Host {
    let tokens = Arc::new(MemoryTokens::new(world.clock()));
    Host {
        world,
        tokens,
        reaches: Mutex::default(),
        fault: None,
        rules: Vec::new(),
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

/// The release reads of a repository the App can read ride the
/// installation's token: the anonymous budget, sixty requests an hour for
/// an address, is spent only on the stranger's look that asks whether the
/// repository is open.
#[test]
fn release_reads_ride_the_installation_token_where_one_is() {
    let world = || {
        World::new()
            .named("acme/w")
            .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")])
    };
    let h = host(world());
    let names = ["tehas.tar.gz".to_owned()];
    let dir = TestDir::new("provision-token");
    download_release(&h, "acme/w", "v1.0.0", &names, &dir, &Reach::App(app())).unwrap();
    assert_eq!(
        std::fs::read(dir.join("tehas.tar.gz")).unwrap(),
        b"the tarball"
    );
    assert_eq!(
        kept(&h),
        [(Covers::Site(SiteId::new("acme/w")), PortScope::Files)]
    );
    // The mint, the release read and the download go as the App; only
    // the stranger's look that asks whether the repository is open goes
    // without a credential.
    assert_eq!(h.world.sent_by(&Actor::Ours(PortScope::Files)), 3);
    assert_eq!(h.world.sent_by(&Actor::Anonymous), 1);
}

/// Where the App has no installation on the repository, the release reads
/// fall back to the stranger's path: a public repository answers as it
/// always did, and no token is kept.
#[test]
fn release_reads_fall_back_to_the_stranger_without_an_installation() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")]);
    let h = host(world).faulty(
        Op::Identity(IdentityOp::Token),
        Fault::Forbidden,
        Some(Actor::Ours(PortScope::Files)),
    );
    release_files(&h, "acme/w", "v1.0.0", &Reach::App(app())).unwrap();
    assert!(kept(&h).is_empty(), "no token was kept");
    // Nothing of the refused mint reached the world as the App; the
    // stranger's look and the read are all that went out.
    assert_eq!(h.world.sent_by(&Actor::Ours(PortScope::Files)), 0);
    assert_eq!(h.world.sent_by(&Actor::Anonymous), 2);
}

/// A refusal for a spent budget says the budget that spent and when it
/// refills, the refill time read from the refusal's headers by the
/// adapter: a host that spent the anonymous budget is told so, not that
/// the factory has no release.
#[test]
fn a_spent_budget_names_its_budget_and_its_refill() {
    // 14:23 UTC.
    let refill = At::new(14 * 3_600 + 23 * 60);
    let spent = || Fault::Spent {
        pool: Pool::Calls,
        until: refill,
    };
    let world = || {
        World::new()
            .named("acme/w")
            .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")])
    };
    // The list of files a release carries.
    let h = host(world()).faulty(
        Op::CodeHost(CodeHostOp::Release),
        spent(),
        Some(Actor::Anonymous),
    );
    let e = release_files(&h, "acme/w", "v1.0.0", &Reach::Anonymous).unwrap_err();
    assert!(
        e.contains("anonymous budget for this address")
            && e.contains("refills at 14:23 UTC")
            && !e.contains("no release"),
        "{e}"
    );
    // The download's own read.
    let h = host(world()).faulty(
        Op::CodeHost(CodeHostOp::Download),
        spent(),
        Some(Actor::Anonymous),
    );
    let dir = TestDir::new("provision-spent");
    let names = ["tehas.tar.gz".to_owned()];
    let e = download_release(&h, "acme/w", "v1.0.0", &names, &dir, &Reach::Anonymous).unwrap_err();
    assert!(
        e.contains("anonymous budget for this address")
            && e.contains("refills at 14:23 UTC")
            && !e.contains("no release"),
        "{e}"
    );
    // The latest release.
    let h = host(world()).faulty(
        Op::CodeHost(CodeHostOp::LatestRelease),
        spent(),
        Some(Actor::Anonymous),
    );
    let e = latest_release(&h, "acme/w", &Reach::Anonymous).unwrap_err();
    assert!(
        e.contains("anonymous budget")
            && e.contains("refills at 14:23 UTC")
            && !e.contains("has no release"),
        "{e}"
    );
}

/// A read that rode the App's token says whose budget spent when the
/// App's is: never a missing release either.
#[test]
fn a_spent_app_budget_names_the_app() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")]);
    let h = host(world).faulty(
        Op::CodeHost(CodeHostOp::Release),
        Fault::Spent {
            pool: Pool::Calls,
            until: At::new(3_600),
        },
        Some(Actor::Ours(PortScope::Files)),
    );
    let e = release_files(&h, "acme/w", "v1.0.0", &Reach::App(app())).unwrap_err();
    assert!(
        e.contains("app's installation")
            && e.contains("refills at 01:00 UTC")
            && !e.contains("no release"),
        "{e}"
    );
}

/// A true 404 is still true: a repository that carries no release at the
/// tag, or none at all, is reported as none.
#[test]
fn a_missing_release_is_still_no_release() {
    let h = host(World::new().named("acme/w"));
    let e = release_files(&h, "acme/w", "v9.9.9", &Reach::Anonymous).unwrap_err();
    assert!(e.contains("acme/w has no release v9.9.9"), "{e}");
    let e = latest_release(&h, "acme/w", &Reach::Anonymous).unwrap_err();
    assert!(e.contains("acme/w has no release"), "{e}");
}

/// A mint the code host fails says why after naming the repository, and
/// keeps nothing. That no secret is in what GitHub's wire gives back is
/// the adapter's, tested there (github-client's `command_site`).
#[test]
fn a_mint_that_fails_says_why_and_keeps_nothing() {
    for (fault, says) in [
        (Fault::SignedOut, "no longer good"),
        (Fault::Forbidden, "may not do this"),
        (Fault::Malformed, "the answer does not read"),
        (Fault::Unreachable, "reached"),
    ] {
        let mut h = host(World::new().named("acme/w"));
        h.fault = Some((Op::Identity(IdentityOp::Token), fault));
        let e = mint(&h, &app(), "acme/w", None, HOST).unwrap_err();
        assert!(e.contains("acme/w") && e.contains(says), "{fault:?}: {e}");
        assert!(kept(&h).is_empty(), "{fault:?}: a token was kept");
    }
}
