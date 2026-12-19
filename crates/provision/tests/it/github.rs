//! What industry asks of GitHub from the laptop and from the served
//! release reader: the token `gh` is signed in with here, the two
//! credential calls of the gateway road, `app` and `mint`, on the vendored
//! port over the fake world's recorded answers, and the stranger's reads
//! of a release over the child host's site (I-P17b). The laws hand the
//! fake site at the reader's seam; no law of them starts a child.

use std::io;
use std::sync::Arc;

use provision::Output;
use provision::create::Runner;
use provision::github::{
    ROAD_GRANTS, ROAD_SCOPE, ambient_token, app_facts, download_release, mint_of,
    release_files_if_any, shown_to_stranger, stranger_site,
};
use provision::layout::Layout;
use tehas_ports::Credentials;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{Actor, Site};
use testing::TestDir;

/// A laptop whose `gh auth token` answers `gh` (its exit status and what it
/// prints), or does not run at all when `gh` is None. The credential port
/// it gives the road is the fake world's recorded answers, or one outcome
/// of a law that says the site is down or its budget spent.
struct Laptop {
    gh: Option<(i32, &'static str)>,
    asked: std::cell::RefCell<Vec<String>>,
    world: Option<World>,
}

impl Laptop {
    fn new(gh: Option<(i32, &'static str)>) -> Laptop {
        Laptop {
            gh,
            asked: std::cell::RefCell::new(Vec::new()),
            world: None,
        }
    }

    /// The laptop answers the road's calls from `world`'s rows.
    fn with_world(mut self, world: World) -> Laptop {
        self.world = Some(world);
        self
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

    fn credentials(&self, _repo: &str) -> Result<Box<dyn Credentials>, String> {
        let world = self
            .world
            .clone()
            .ok_or_else(|| "this law gives no credential world".to_owned())?;
        Ok(Box::new(FakeSite::new(&world)))
    }
}

/// The two calls of the road over the laptop's port: the fake world
/// answers the App's facts whole and mints the one proof token for the
/// project, and `gh` is asked for neither: the port answers on its own.
#[test]
fn the_two_calls_answer_from_the_world_and_never_from_gh() {
    let l = Laptop::new(None).with_world(
        World::new()
            .named("acme/web")
            .with_app("acme-industry[bot]", &ROAD_GRANTS)
            .install("acme/web", "9876543210"),
    );
    let facts = app_facts(&l, "acme/web").unwrap();
    assert!(facts.here, "the App is installed on the project");
    assert_eq!(facts.account.login.as_str(), "acme-industry[bot]");
    for (need, level) in ROAD_GRANTS {
        assert!(
            facts.grants.iter().any(|(g, l)| g == need && l == level),
            "the grant {need} ({level}) is answered"
        );
    }
    let minted = mint_of(&l, "acme/web", ROAD_SCOPE).unwrap();
    assert_eq!(minted.scope, ROAD_SCOPE, "the one scope the road names");
    assert_eq!(minted.project.as_str(), "acme/web", "the one project");
    assert_eq!(
        *l.asked.borrow(),
        Vec::<String>::new(),
        "gh was never asked"
    );
}

const GH_TOKEN: &str = "gho_laptop_token_0123456789";

#[test]
fn the_ambient_token_is_gh_s_sign_in_or_none() {
    let l = Laptop::new(Some((0, "gho_laptop_token_0123456789\n")));
    assert_eq!(ambient_token(&l).as_deref(), Some(GH_TOKEN));
    assert_eq!(*l.asked.borrow(), ["gh auth token"]);
    for gh in [
        Some((1, "")),
        Some((4, "")),
        Some((0, "")),
        Some((0, " \n")),
        None,
    ] {
        let l = Laptop::new(gh);
        assert_eq!(ambient_token(&l), None, "{gh:?}");
    }
}

// --- The release read as a stranger, over the injected site (I-P17b) --------
//
// The laws stand in for the child at the opener's seam: each hands the
// fake site over a `World` where a started child's site would stand.

/// The stranger's view of the repository: the facts of a stranger with no
/// credential, and the private repository, which a stranger is not even
/// shown, answers as private.
#[test]
fn the_stranger_view_answers_public_and_private_repositories() {
    let world = World::new().named("acme/w");
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    assert!(shown_to_stranger(&site, "acme/w").unwrap());
    assert_eq!(
        world.sent_by(&Actor::Anonymous),
        world.sent(),
        "no read of the view carries a credential"
    );
    let hidden = World::new().named("acme/w").private();
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&hidden));
    assert!(
        !shown_to_stranger(&site, "acme/w").unwrap(),
        "a repository a stranger is not even shown is private"
    );
}

/// A draft is no release: its files are not listed and nothing of it is
/// downloaded, as 1.x's read by the tag never gave a draft.
#[test]
fn a_draft_release_is_no_release() {
    let world = World::new().named("acme/w").release_as(
        "v1.0.0",
        true,
        false,
        &[("tehas.tar.gz", b"the tarball")],
    );
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    assert_eq!(release_files_if_any(&site, "acme/w", "v1.0.0"), Ok(None));
    let dir = TestDir::new("provision-draft");
    let e = download_release(&site, "acme/w", "v1.0.0", &[], &dir).unwrap_err();
    assert!(e.contains("not found"), "{e}");
}

/// A file this machine cannot write is said as its own error, never as
/// the site's answer, and no file is left under the release file's name.
#[test]
fn a_disk_that_will_not_take_a_file_is_said_as_itself() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("tehas.tar.gz", b"the tarball")]);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let dir = TestDir::new("provision-disk");
    // The part file's name is taken by a folder, so it cannot be made.
    std::fs::create_dir(dir.join("tehas.tar.gz.part")).unwrap();
    let names = ["tehas.tar.gz".to_owned()];
    let e = download_release(&site, "acme/w", "v1.0.0", &names, &dir).unwrap_err();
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
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let dir = TestDir::new("provision-whole");
    let names = ["tehas.tar.gz".to_owned()];
    download_release(&site, "acme/w", "v1.0.0", &names, &dir).unwrap();
    assert_eq!(
        std::fs::read(dir.join("tehas.tar.gz")).unwrap(),
        b"the tarball"
    );
    assert!(!dir.join("tehas.tar.gz.part").exists());
}

/// Fail-closed at the opener: where the pinned adapter folder does not
/// stand hashed and whole, no child is started and the read is refused by
/// the name of the folder it looked in.
#[test]
fn no_child_opens_where_the_pinned_folder_does_not_stand() {
    let empty = TestDir::new("provision-no-pin");
    let e = match stranger_site(&Layout::under(&empty), "acme/w") {
        Ok(_) => panic!("a child opened where the pinned folder does not stand"),
        Err(e) => e,
    };
    assert!(e.contains("does not stand here"), "{e}");
}
