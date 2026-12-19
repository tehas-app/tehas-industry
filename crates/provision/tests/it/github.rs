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
    ROAD_GRANTS, ROAD_SCOPE, ambient_token, app_facts, archive_source, download_release,
    download_release_as, files_actor, label_rows, label_rows_at, mint_of, release_files,
    release_files_as, release_files_if_any, resolve_ref, shown_to_stranger, stranger_site,
};
use provision::layout::Layout;
use std::path::Path;
use tehas_ports::Credentials;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Actor, Scope, Site};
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

/// The pin of a pinned folder of the laws' own: one route table member,
/// its hash whatever the bytes hold, since the lender reads the table; the
/// opener's hash round stands beside it and checked it before.
fn table_pin() -> provision::github::Pin {
    let mut files = std::collections::BTreeMap::new();
    files.insert(
        "adapter/dist/routes.json".to_owned(),
        "0".repeat(64), // a shape the pin admits; the lender reads, it does not hash
    );
    provision::github::Pin {
        tag: "v0".to_owned(),
        files,
    }
}

/// The line an unreadable table ends the open on: the lender a folder
/// of the laws' own should not give when its table does not read.
fn lender_words(dir: &std::path::Path, pin: &provision::github::Pin) -> String {
    match provision::github::stranger_lender(dir, pin) {
        Ok(_) => panic!("a table that does not read lent a lender"),
        Err(e) => e,
    }
}

/// The lender of the stranger's open lends nothing: the child keeps no
/// key to lend, so every answer stays a stranger's; and it names the
/// addresses of every origin host of the pinned table, which the host
/// never looks up of itself. The hosts come from the table, never a
/// list written by hand: the two rows the law stands are named by it.
#[test]
fn the_opener_hands_a_lender_that_lends_none_and_names_every_origin_host() {
    let dir = TestDir::new("provision-lender");
    let table = br#"{"mapping":1,"origins":[
        {"id":"api","host":"localhost","credential":"factory"},
        {"id":"web","host":"127.0.0.1","credential":"none"}]}"#;
    std::fs::create_dir_all(dir.join("adapter/dist")).unwrap();
    std::fs::write(dir.join("adapter/dist/routes.json"), table).unwrap();
    let lender = match provision::github::stranger_lender(&dir, &table_pin()) {
        Ok(l) => l,
        Err(e) => panic!("a table that reads must give the opener its lender: {e}"),
    };
    assert!(
        lender.lend().is_none(),
        "the stranger's lender lends no token"
    );
    assert!(lender.scope().is_none(), "and no scope beside it");
    let mut named = Vec::new();
    for (host, addrs) in lender.resolved(None) {
        assert!(!addrs.is_empty(), "{host} was named with no address");
        named.push(host);
    }
    assert_eq!(
        named,
        vec!["localhost".to_owned(), "127.0.0.1".to_owned()],
        "the lender names every origin host of the table, in its order"
    );
}

/// A table that does not read ends the open, named. The opener makes
/// this lender before the child stands, so each of these refusals is
/// the line the open ends on with no child started: the bytes that do
/// not read, the table with no origins, the table with no hosts, and
/// the pin that names no table at all.
#[test]
fn a_table_that_does_not_read_starts_no_child() {
    let dir = TestDir::new("provision-no-table");
    std::fs::create_dir_all(dir.join("adapter/dist")).unwrap();
    let at = dir.join("adapter/dist/routes.json");
    std::fs::write(&at, b"not a table at all").unwrap();
    let e = lender_words(&dir, &table_pin());
    assert!(e.contains("does not read"), "{e}");
    std::fs::write(&at, br#"{"mapping":1}"#).unwrap();
    let e = lender_words(&dir, &table_pin());
    assert!(e.contains("no origins"), "{e}");
    std::fs::write(&at, br#"{"origins":[{"id":"api"}]}"#).unwrap();
    let e = lender_words(&dir, &table_pin());
    assert!(e.contains("names no host"), "{e}");
    // The pin of a folder with no table member: the open names that,
    // and this is the line before Child::start: no child stands.
    let empty = TestDir::new("provision-pin-no-table");
    let pin = provision::github::Pin {
        tag: "v0".to_owned(),
        files: std::collections::BTreeMap::new(),
    };
    let e = lender_words(&empty, &pin);
    assert!(e.contains("no route table"), "{e}");
}

/// The whole vendored table reads: every line of it gives its label a
/// mark the ports know, no row is left out, and no mark wears two names
/// and no name two marks.
#[test]
fn the_whole_vendored_table_reads_and_names_every_mark_once() {
    let table = include_str!("../../../../vendor/tehas/host/labels.tsv");
    let rows = label_rows().expect("the vendored table reads whole");
    let data = table
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .count();
    assert_eq!(
        rows.len(),
        data,
        "every row of the table is read, none left out"
    );
    assert!(!rows.is_empty(), "the table is no empty list");
    for (at, row) in rows.iter().enumerate() {
        assert!(!row.name.is_empty(), "line {at} names no label");
        for other in &rows[at + 1..] {
            assert_ne!(row.name, other.name, "no label wears two rows");
            assert_ne!(
                row.mark, other.mark,
                "one name for each mark: {} and {} wear the same mark",
                row.name, other.name
            );
        }
    }
}

/// A row that cannot be read ends the pass with its name: a table whose
/// row does not read is refused naming the row, not read on past it,
/// and the pass reads the same table the law drives.
#[test]
fn a_row_that_cannot_be_read_ends_the_pass_with_its_name() {
    let table = include_str!("../../../../vendor/tehas/host/labels.tsv");
    let whole = label_rows().expect("the vendored table reads whole").len();
    for (broken, names) in [
        ("web\tonecolour\tAbout it", Some("web")),
        ("\t0e8a16\tAbout it\tAct::Approve", None),
        ("web\tfbca04\tAbout it\tMark::Nowhere", Some("web")),
    ] {
        let driven = format!("{table}{broken}\n");
        let e = label_rows_at(&driven).expect_err("the row that cannot read must end the read");
        assert!(e.contains("line "), "the refusal says its line: {e}");
        if let Some(name) = names {
            assert!(e.contains(name), "the refusal names its row {name}: {e}");
        }
        // Not skipped: the read stops with the row, and the whole table
        // before the broken line still stands in the law of its own.
        assert_eq!(
            label_rows()
                .expect("the vendored table still reads whole")
                .len(),
            whole
        );
    }
}

// --- The reads of the asking: resolve, archive, download, eye, token ----------
//
// The laws the skills and the annex hand to this seam: the eye that answered
// the asking decides the actor of every later call of that one read, a full
// commit is its own commit and asks nothing, a tag is resolved once and what
// follows goes by the resolved commit and never the tag again, a body over
// the byte cap is stopped by name, a leg that dies leaves no part file, the
// files token rides in no line, and a repository shown to a stranger is read
// with no minted token.

/// A commit, as the pure tests name one.
const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// The four reads of a release, each armed to answer `Forbidden` for calls
/// of `wrong`'s eye: the eye that the one read did not get, so a later call
/// riding it stops the read there and then.
fn eyes(site: FakeSite, wrong: Actor) -> Faulty<FakeSite> {
    Faulty::new(site)
        .on(Op::CodeHost(CodeHostOp::Release), Fault::Forbidden)
        .by(wrong.clone())
        .on(Op::CodeHost(CodeHostOp::ResolveTag), Fault::Forbidden)
        .by(wrong.clone())
        .on(Op::CodeHost(CodeHostOp::Download), Fault::Forbidden)
        .by(wrong.clone())
        .on(Op::CodeHost(CodeHostOp::Archive), Fault::Forbidden)
        .by(wrong)
}

/// The one read of `acme/w`'s release at `v1.0.0`: its file list, its ref,
/// its one file and the source at the resolved commit, all made as `by`.
/// It gives back the commit the ref resolved to.
fn read_at(site: &Arc<dyn Site>, by: Actor, dir: &Path) -> String {
    release_files_as(site, by.clone(), "acme/w", "v1.0.0").unwrap();
    let found = resolve_ref(site, by.clone(), "acme/w", "v1.0.0").unwrap();
    let names = ["t.tgz".to_owned()];
    download_release_as(site, by.clone(), "acme/w", "v1.0.0", &names, dir).unwrap();
    archive_source(site, by, "acme/w", &found, &dir.join("src.tgz")).unwrap();
    found
}

/// The eye that answered the asking decides the actor of every later call of
/// that one read: a shown repository goes on read as a stranger, a hidden one
/// as the files eye alone. A call riding the other eye would refuse the read
/// where these laws let it stand.
#[test]
fn the_eye_that_answered_decides_the_actor_of_every_later_call_of_that_one_read() {
    assert_eq!(files_actor(true), Actor::Anonymous);
    assert_eq!(files_actor(false), Actor::Ours(Scope::Files));

    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    let commit = world.push("main", "skills", "someone");
    let _ = world.clone().tag("v1.0.0", &commit);
    let site: Arc<dyn Site> = Arc::new(eyes(FakeSite::new(&world), Actor::Ours(Scope::Files)));
    let shown = shown_to_stranger(&site, "acme/w").unwrap();
    assert!(shown, "the stranger is shown this repository");
    let dir = TestDir::new("provision-eye-of-the-stranger");
    let found = read_at(&site, files_actor(shown), &dir);
    assert_eq!(found, commit.as_str());
    assert_eq!(world.sent_by(&Actor::Ours(Scope::Files)), 0, "no call rode the files eye");

    let world = World::new()
        .named("acme/w")
        .private()
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    let commit = world.push("main", "skills", "someone");
    let _ = world.clone().tag("v1.0.0", &commit);
    let site: Arc<dyn Site> = Arc::new(eyes(FakeSite::new(&world), Actor::Anonymous));
    let dir = TestDir::new("provision-eye-of-the-files");
    let found = read_at(&site, files_actor(false), &dir);
    assert_eq!(found, commit.as_str());
    assert_eq!(world.sent_by(&Actor::Anonymous), 0, "no call rode the stranger's eye");
}

/// A full commit is its own commit: the answer is the name it was given and
/// the site is asked nothing, so nobody can move what the read fetches under
/// it between the asking and the fetching.
#[test]
fn a_full_commit_is_its_own_commit_and_asks_the_site_nothing() {
    let world = World::new().named("acme/w");
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    assert_eq!(
        resolve_ref(&site, Actor::Anonymous, "acme/w", COMMIT).unwrap(),
        COMMIT
    );
    assert_eq!(world.sent(), 0, "the site was asked nothing");
}

/// A tag is resolved once and what the read fetches follows the resolved
/// commit, never the tag again: the source lands with that commit's bytes
/// after the branch has moved on, a tag is no handle a fetch takes, and the
/// site was asked once for the tag and once for the source.
#[test]
fn a_tag_is_resolved_once_and_the_archive_follows_the_resolved_commit_never_the_tag() {
    let world = World::new().named("acme/w");
    let first = world.put_file("main", "SKILL.md", b"first");
    let _ = world.clone().tag("v1.0.0", &first);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let found = resolve_ref(&site, Actor::Anonymous, "acme/w", "v1.0.0").unwrap();
    assert_eq!(found, first.as_str());
    // The branch moves on: the handle this read holds does not.
    let _second = world.put_file("main", "SKILL.md", b"second");
    let dir = TestDir::new("provision-archive-follows");
    archive_source(&site, Actor::Anonymous, "acme/w", &found, &dir.join("src.tgz")).unwrap();
    assert_eq!(std::fs::read(dir.join("src.tgz")).unwrap(), b"SKILL.md\nfirst");
    let e = archive_source(&site, Actor::Anonymous, "acme/w", "v1.0.0", &dir.join("nope.tgz"))
        .unwrap_err();
    assert!(e.contains("is not a commit"), "{e}");
    assert!(!dir.join("nope.tgz").exists() && !dir.join("nope.tgz.part").exists());
    assert_eq!(world.sent(), 2, "the tag once, the source once, the tag never fetched");
}

/// A body over the byte cap is stopped by name: the file's leg and the
/// source's leg each end refused naming what they were fetching, and nothing
/// is kept under the name the body was fetched for.
#[test]
fn a_body_over_the_byte_cap_is_stopped_by_name() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    let commit = world.push("main", "skills", "someone");
    let dir = TestDir::new("provision-over-cap");
    let names = ["t.tgz".to_owned()];
    let site: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Download), Fault::TooLarge),
    );
    let e =
        download_release_as(&site, Actor::Anonymous, "acme/w", "v1.0.0", &names, &dir).unwrap_err();
    assert!(e.contains("the release v1.0.0 of acme/w"), "{e}");
    assert!(
        !dir.join("t.tgz").exists() && !dir.join("t.tgz.part").exists(),
        "the refused body was kept"
    );

    let site: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Archive), Fault::TooLarge),
    );
    let e = archive_source(&site, Actor::Anonymous, "acme/w", commit.as_str(), &dir.join("s.tgz"))
        .unwrap_err();
    assert!(e.contains(&format!("the source of acme/w at {}", commit.as_str())), "{e}");
    assert!(
        !dir.join("s.tgz").exists() && !dir.join("s.tgz.part").exists(),
        "the refused source was kept"
    );
}

/// A leg that dies leaves no part file behind: neither the file's leg nor
/// the source's leaves a part beside the name it was fetched for, and the
/// read ends named by the leg it died on.
#[test]
fn a_leg_that_dies_leaves_no_part_file_behind() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    let commit = world.push("main", "skills", "someone");
    let dir = TestDir::new("provision-dead-leg");
    let names = ["t.tgz".to_owned()];
    let site: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Download), Fault::Timeout),
    );
    let e =
        download_release_as(&site, Actor::Anonymous, "acme/w", "v1.0.0", &names, &dir).unwrap_err();
    assert!(e.contains("the release v1.0.0 of acme/w"), "{e}");
    assert!(!dir.join("t.tgz").exists());
    assert!(!dir.join("t.tgz.part").exists(), "the dead leg left its part file");

    let site: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Archive), Fault::Unreachable),
    );
    archive_source(&site, Actor::Anonymous, "acme/w", commit.as_str(), &dir.join("s.tgz"))
        .unwrap_err();
    assert!(!dir.join("s.tgz").exists());
    assert!(!dir.join("s.tgz.part").exists(), "the dead source leg left its part file");
}

/// The token of a files read lives in memory only, never in an argument, a
/// log, an error or a file: the read makes no command line at all, its
/// refusals say nothing of it, what lands holds only the release's bytes,
/// and every call rides the files eye, the token's one handle.
#[test]
fn the_token_of_a_files_read_lives_in_memory_only_and_never_in_an_argument_a_log_an_error_or_a_file() {
    let world = World::new()
        .named("acme/w")
        .with_app("acme-industry[bot]", &ROAD_GRANTS)
        .install("acme/w", "9876543210")
        .private()
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    let l = Laptop::new(None).with_world(world.clone());
    let minted = mint_of(&l, "acme/w", Scope::Files).unwrap();
    assert_eq!(minted.scope, Scope::Files, "the one scope of the files read");
    let secret = minted.token.secret.expose();
    assert!(!secret.is_empty(), "the world lent this read a token");

    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let dir = TestDir::new("provision-token-in-memory");
    let names = ["t.tgz".to_owned()];
    download_release_as(&site, files_actor(false), "acme/w", "v1.0.0", &names, &dir).unwrap();
    // Never an argument: the read runs no program of the machine.
    assert_eq!(*l.asked.borrow(), Vec::<String>::new(), "no command line, so no token on one");
    // Never in a file: what landed is the release's bytes alone.
    assert_eq!(std::fs::read(dir.join("t.tgz")).unwrap(), b"the tarball");
    // Never in a refusal's words.
    let e = download_release_as(
        &site,
        files_actor(false),
        "acme/w",
        "v1.0.0",
        &["gone.tgz".to_owned()],
        &dir,
    )
    .unwrap_err();
    assert!(e.contains("has no gone.tgz"), "{e}");
    assert!(!e.contains(secret), "the refusal said the token: {e}");
}

/// A repository a stranger can read is never minted a token: the asking
/// shows it, the whole read answers on the stranger's eye, and the world
/// mints nothing for it and is asked for no credential.
#[test]
fn a_repository_readable_by_a_stranger_is_never_minted_a_token() {
    let world = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    let l = Laptop::new(None).with_world(world.clone());
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    assert!(shown_to_stranger(&site, "acme/w").unwrap(), "a stranger is shown this repository");
    let dir = TestDir::new("provision-shown-not-minted");
    let names = ["t.tgz".to_owned()];
    release_files(&site, "acme/w", "v1.0.0").unwrap();
    download_release(&site, "acme/w", "v1.0.0", &names, &dir).unwrap();
    assert_eq!(std::fs::read(dir.join("t.tgz")).unwrap(), b"the tarball");
    assert!(world.minted().is_empty(), "the shown repository was read with a minted token");
    assert_eq!(world.sent_by(&Actor::Ours(Scope::Files)), 0, "no call carried the files eye");
    assert_eq!(*l.asked.borrow(), Vec::<String>::new(), "gh was never asked for a token");
}
