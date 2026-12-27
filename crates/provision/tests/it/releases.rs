//! What industry asks of GitHub from the gateway road and from the served
//! release reader: the two credential calls, `app` and `mint`, on the
//! vendored port over the fake world's recorded answers, and the
//! stranger's reads of a release over the child host's site (I-P17b).
//! The laws hand the fake site at the reader's seam; no law of them
//! starts a child, and none asks `gh` for a token.

use std::io;
use std::sync::Arc;

use provision::Output;
use provision::create::Runner;
use provision::layout::Layout;
use provision::releases::{
    Proof, ROAD_GRANTS, ROAD_SCOPE, app_facts, archive_source, child_credentials,
    child_credentials_of, code_hosts, commit_of, download_release, download_release_as,
    files_actor, label_rows, label_rows_at, mint_of, release_files_as, release_files_if_any_as,
    release_rows, resolve_ref, shown_to_stranger, stranger_site,
};
use sha2::Digest;
use std::path::Path;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Actor, Scope, Site};
use tehas_ports::{CredentialHolder, Credentials};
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
    assert_eq!(
        release_files_if_any_as(&site, Actor::Anonymous, "acme/w", "v1.0.0"),
        Ok(None)
    );
    let dir = TestDir::new("provision-draft");
    let e = download_release(&site, "acme/w", "v1.0.0", &[], &dir)
        .unwrap_err()
        .to_string();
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
    let e = download_release(&site, "acme/w", "v1.0.0", &names, &dir)
        .unwrap_err()
        .to_string();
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
    assert!(e.contains("sudo industry init --units-only"), "{e}");
    // The App's own calls open by the same steps.
    let l = Layout::under(&empty);
    let e = match child_credentials(&l, "acme/w", &Proof::default()) {
        Ok(_) => panic!("a child opened where the pinned folder does not stand"),
        Err(e) => e,
    };
    assert!(e.contains("does not stand here"), "{e}");
}

/// The proof of the App's own calls: nothing until it is signed, then an
/// assertion in the App's name, good for nine minutes, whose signature the
/// key's own public half takes. What is no key signs nothing, and neither
/// the words of that nor the assertion's print show a secret.
#[test]
fn a_proof_is_the_apps_assertion_and_holds_no_key() {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    let proof = Proof::default();
    assert!(proof.assertion().is_none() && proof.client().is_none());
    let e = proof.sign(9, &STANDARD.encode("hunter2")).unwrap_err();
    assert!(!e.contains("hunter2") && proof.assertion().is_none(), "{e}");
    let pem = include_str!("../../../testing/fixtures/test-app-key.pem");
    proof.sign(9, &STANDARD.encode(pem)).unwrap();
    let token = proof.assertion().unwrap();
    let word = token.secret.expose();
    assert!(!format!("{token:?}").contains(word));
    let (signed, mark) = word.rsplit_once('.').unwrap();
    let parts: Vec<serde_json::Value> = signed
        .split('.')
        .map(|p| serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p).unwrap()).unwrap())
        .collect();
    assert_eq!(parts[0], serde_json::json!({"alg": "RS256", "typ": "JWT"}));
    let (from, to) = (&parts[1]["iat"], token.until.secs());
    assert_eq!(parts[1]["iss"], "9");
    assert_eq!(parts[1]["exp"], to);
    assert_eq!(from.as_i64().unwrap() + 600, to);
    let der: String = pem.lines().filter(|l| !l.starts_with('-')).collect();
    let der = STANDARD.decode(der).unwrap();
    let pair = ring::signature::RsaKeyPair::from_pkcs8(&der)
        .or_else(|_| ring::signature::RsaKeyPair::from_der(&der))
        .unwrap();
    let public: ring::rsa::PublicKeyComponents<Vec<u8>> = pair.public().into();
    let rule = &ring::signature::RSA_PKCS1_2048_8192_SHA256;
    let mark = URL_SAFE_NO_PAD.decode(mark).unwrap();
    public
        .verify(rule, signed.as_bytes(), &mark)
        .expect("the signature is the key's");
}

/// A credential desk of a child that serves the App's calls, as far as the
/// opener asks it: a call that names a project is refused as invalid.
struct Desked;

impl tehas_adapter_api::credential::CredentialHost for Desked {
    fn credential(
        &self,
        _: tehas_adapter_api::sockets::Socket,
        _: tehas_adapter_api::credential::Method,
        _: &tehas_adapter_api::credential::Args,
        for_project: Option<&str>,
        _: Option<tehas_ports::At>,
        _: &tehas_adapter_api::lend::Desk,
    ) -> Result<tehas_adapter_api::frame::Item, tehas_ports::Outcome> {
        assert_eq!(for_project, Some("acme/w"));
        Err(tehas_ports::Outcome::Refused(tehas_ports::Refusal::Invalid))
    }
}

/// The opening of the App's calls over a child of release v9.9.9 whose
/// socket the vendored server answers, with `desk` for its credential port.
fn opened_over(desk: Option<&'static Desked>) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    use tehas_adapter_api::sockets::Socket;
    let d = TestDir::new("own-child");
    let l = Layout::under(&d);
    // The child's own folder has a short name of its own: a socket's does.
    let child = std::path::PathBuf::from(format!(
        "/tmp/pc-{}-{}",
        std::process::id(),
        u8::from(desk.is_some())
    ));
    let folder = child.join("acme/w");
    let mut made = std::fs::DirBuilder::new();
    made.mode(0o700).recursive(true).create(&folder).unwrap();
    let listener =
        std::os::unix::net::UnixListener::bind(folder.join(Socket::Console.name())).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            tehas_adapter_api::serve::answer_credentials(
                stream,
                Socket::Console,
                &FakeSite::new(&World::new()),
                &tehas_adapter_api::lend::Desk::new(std::time::Duration::from_secs(60)),
                None,
                desk.map(|d| d as &dyn tehas_adapter_api::credential::CredentialHost),
            );
        }
    });
    let program = format!(
        "#!/bin/sh\necho 'ready {}'\nread -r _\nexit 0\n",
        child.display()
    );
    let home = d.join("usr/local/lib/industry/adapter/v9.9.9");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("tehas-adapter"), &program).unwrap();
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(home.join("tehas-adapter"), mode).unwrap();
    let hash = sha2::Sha256::digest(&program);
    let hash = hash.iter().map(|b| format!("{b:02x}")).collect();
    let files = [("tehas-adapter".to_owned(), hash)];
    let pin = provision::releases::Pin {
        tag: "v9.9.9".to_owned(),
        files: files.into(),
    };
    child_credentials_of(&l, &pin, "acme/w", Arc::new(Proof::default()), |_, _| {
        Ok(tehas_adapter_api::direct::direct(Vec::new(), None))
    })
    .map(|_| ())
}

/// A child of a release that does not serve the App's calls is refused when
/// it is opened, by its release and with what to do, and never as a word of
/// the site: what asks next may be a page or a code that is spent once.
#[test]
fn a_child_too_old_for_the_apps_calls_is_refused_at_its_opening() {
    let e = opened_over(None).expect_err("a child that serves no call of the App opened");
    for part in ["v9.9.9", "too old", "sudo industry upgrade"] {
        assert!(e.contains(part), "{part}: {e}");
    }
    opened_over(Some(&Desked)).expect("a child that serves them opens");
}

/// The pin of a pinned folder of the laws' own: one route table member,
/// its hash whatever the bytes hold, since the lender reads the table; the
/// opener's hash round stands beside it and checked it before.
fn table_pin() -> provision::releases::Pin {
    let mut files = std::collections::BTreeMap::new();
    files.insert(
        "adapter/dist/routes.json".to_owned(),
        "0".repeat(64), // a shape the pin admits; the lender reads, it does not hash
    );
    provision::releases::Pin {
        tag: "v0".to_owned(),
        files,
    }
}

/// The check asks a container for each origin of the entry. No factory works
/// without the ones a credential rides to and the one git clones from.
#[test]
fn the_hosts_to_reach_are_the_entrys_origins() {
    let entry = provision::releases::vetted_entry().unwrap();
    let hosts = code_hosts(&entry).unwrap();
    let names: Vec<&str> = hosts.iter().map(|h| h.name.as_str()).collect();
    let origins: Vec<&str> = entry.origins.iter().map(|o| o.host.as_str()).collect();
    assert_eq!(names, origins);
    let needed: Vec<&str> = hosts
        .iter()
        .filter(|h| h.needed)
        .map(|h| h.name.as_str())
        .collect();
    assert_eq!(needed, ["api.github.com", "github.com"]);
}

/// A host of an entry goes into a command of a machine: one with a shell's
/// sign is refused with the plugin's name, and none of the others is given.
#[test]
fn an_entrys_host_with_a_shell_sign_is_refused() {
    let shipped = provision::releases::vetted_entry().unwrap();
    for bad in ["$(id).example", "a;b", "`id`", "-z"] {
        let mut entry = shipped.clone();
        entry.origins[1].host = bad.to_owned();
        let e = code_hosts(&entry).unwrap_err();
        assert!(e.starts_with(&entry.name) && e.contains(bad), "{e}");
    }
}

/// The line an unreadable table ends the open on: the lender a folder
/// of the laws' own should not give when its table does not read.
fn lender_words(dir: &std::path::Path, pin: &provision::releases::Pin) -> String {
    match provision::releases::stranger_lender(dir, pin) {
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
    let lender = match provision::releases::stranger_lender(&dir, &table_pin()) {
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
    let pin = provision::releases::Pin {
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

/// A release's table is read for what `ensure_mark` takes: every row of
/// the pinned table, and a row whose port word this copy of the ports does
/// not know, which a release newer than the pin may add, with its colour
/// and text. A row that cannot be read ends the read with its line
/// (tehas-app/tehas-industry#3186).
#[test]
fn a_releases_table_reads_a_row_of_a_word_the_ports_do_not_know() {
    let table = include_str!("../../../../vendor/tehas/host/labels.tsv");
    let whole = label_rows().expect("the vendored table reads whole");
    let newer = format!("{table}tehas:waiting\tfbca04\tTehas: waits\tState::Waiting\n");
    let rows = release_rows(&newer).expect("a word the ports do not know reads");
    assert_eq!(rows.len(), whole.len() + 1);
    for (row, spec) in whole.iter().zip(&rows) {
        assert_eq!(row.name, spec.name.as_str());
    }
    let last = rows.last().unwrap();
    assert_eq!(last.name.as_str(), "tehas:waiting");
    assert_eq!(last.colour.as_ref().map(|c| c.as_str()), Some("fbca04"));
    assert_eq!(last.about.as_deref(), Some("Tehas: waits"));
    let bare = release_rows("tehas:bare\t\t\tState::Bare\n").unwrap();
    assert_eq!(
        (bare[0].colour.is_none(), bare[0].about.is_none()),
        (true, true)
    );
    for (broken, says) in [
        ("web\tfbca04\tAbout it", "3 columns"),
        ("\tfbca04\tAbout it\tState::Waiting", "names no label"),
        ("web\tyellow\tAbout it\tState::Waiting", "no colour"),
    ] {
        let e = release_rows(&format!("{table}{broken}\n")).unwrap_err();
        assert!(e.contains("line "), "the refusal says its line: {e}");
        assert!(e.contains(says), "{e}");
    }
}

// --- The reads of the asking: resolve, archive, download, eye, token ----------
const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// The world the reads are made against: a named repository, one release file.
fn release_world(private: bool) -> World {
    let mut w = World::new()
        .named("acme/w")
        .release("v1.0.0", &[("t.tgz", b"the tarball")]);
    if private {
        w = w.private();
    }
    w
}

/// The four reads of a release refuse calls of `wrong`'s eye, the eye the
/// one read did not get, so a call riding it stops that read.
fn eyes(site: FakeSite, wrong: Actor) -> Faulty<FakeSite> {
    let mut f = Faulty::new(site);
    for op in [
        CodeHostOp::Release,
        CodeHostOp::ResolveTag,
        CodeHostOp::Download,
        CodeHostOp::Archive,
    ] {
        f = f.on(Op::CodeHost(op), Fault::Forbidden).by(wrong.clone());
    }
    f
}

/// A site whose one read of `op` faults `fault`, everything else answering.
fn faulty(op: CodeHostOp, fault: Fault, world: &World) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(world)).on(Op::CodeHost(op), fault))
}

/// The source of `acme/w` at `what`, asked anonymously, landed at `to`.
fn pull(site: &Arc<dyn Site>, what: &str, to: &Path) -> Result<(), String> {
    archive_source(site, Actor::Anonymous, "acme/w", what, to)
}

/// The release file `t.tgz` of `acme/w`, asked anonymously, landed in `dir`.
fn pull_file(site: &Arc<dyn Site>, dir: &Path) -> Result<(), String> {
    let names = ["t.tgz".to_owned()];
    download_release_as(site, Actor::Anonymous, "acme/w", "v1.0.0", &names, dir)?;
    Ok(())
}

/// One read, one eye: the eye that answered the asking rides every later call.
#[test]
fn the_eye_that_answered_decides_the_actor_of_every_later_call_of_that_one_read() {
    assert_eq!(files_actor(true), Actor::Anonymous);
    assert_eq!(files_actor(false), Actor::Ours(Scope::Files));
    let one_read = |private: bool| {
        let world = release_world(private);
        let commit = world.push("main", "skills", "someone");
        let _ = world.clone().tag("v1.0.0", &commit);
        let wrong = if private {
            Actor::Anonymous
        } else {
            Actor::Ours(Scope::Files)
        };
        let site: Arc<dyn Site> = Arc::new(eyes(FakeSite::new(&world), wrong.clone()));
        let shown = shown_to_stranger(&site, "acme/w").unwrap();
        assert_eq!(shown, !private, "the asking answered the eye");
        let eye = files_actor(shown);
        let asked = world.sent_by(&wrong);
        let dir = TestDir::new("provision-eye-of-the-read");
        release_files_as(&site, eye.clone(), "acme/w", "v1.0.0").unwrap();
        let found = resolve_ref(&site, eye.clone(), "acme/w", "v1.0.0").unwrap();
        let names = ["t.tgz".to_owned()];
        download_release_as(&site, eye.clone(), "acme/w", "v1.0.0", &names, &dir).unwrap();
        archive_source(&site, eye.clone(), "acme/w", &found, &dir.join("src.tgz")).unwrap();
        assert_eq!(found, commit.as_str());
        assert!(world.sent_by(&eye) > 0, "the read rode the answering eye");
        assert_eq!(world.sent_by(&wrong), asked, "no wrong-eye call");
    };
    one_read(false);
    one_read(true);
}

/// A full commit is its own commit: the site is asked nothing at all.
#[test]
fn a_full_commit_is_its_own_commit_and_asks_the_site_nothing() {
    let world = World::new().named("acme/w");
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let got = resolve_ref(&site, Actor::Anonymous, "acme/w", COMMIT).unwrap();
    assert_eq!(got, COMMIT);
    assert_eq!(world.sent(), 0, "the site was asked nothing");
}

/// A tag is resolved once and every fetch follows the resolved commit.
#[test]
fn a_tag_is_resolved_once_and_the_archive_follows_the_resolved_commit_never_the_tag() {
    let world = World::new().named("acme/w");
    let first = world.put_file("main", "SKILL.md", b"first");
    let _ = world.clone().tag("v1.0.0", &first);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let found = resolve_ref(&site, Actor::Anonymous, "acme/w", "v1.0.0").unwrap();
    assert_eq!(found, first.as_str());
    let _second = world.put_file("main", "SKILL.md", b"second");
    let dir = TestDir::new("provision-archive-follows");
    pull(&site, &found, &dir.join("src.tgz")).unwrap();
    let landed = std::fs::read(dir.join("src.tgz")).unwrap();
    assert_eq!(landed, b"SKILL.md\nfirst", "the first commit's bytes");
    let e = pull(&site, "v1.0.0", &dir.join("nope.tgz")).unwrap_err();
    assert!(e.contains("is not a commit"), "{e}");
    assert!(!dir.join("nope.tgz").exists() && !dir.join("nope.tgz.part").exists());
    assert_eq!(world.sent(), 2, "the tag once, the source once");
}

/// A body over the byte cap is stopped by name, on both legs, keeping nothing.
#[test]
fn a_body_over_the_byte_cap_is_stopped_by_name() {
    let world = release_world(false);
    let commit = world.push("main", "skills", "someone");
    let dir = TestDir::new("provision-over-cap");
    let site = faulty(CodeHostOp::Download, Fault::TooLarge, &world);
    let e = pull_file(&site, &dir).unwrap_err();
    assert!(e.contains("the release v1.0.0 of acme/w"), "{e}");
    assert!(!dir.join("t.tgz").exists() && !dir.join("t.tgz.part").exists());
    let site = faulty(CodeHostOp::Archive, Fault::TooLarge, &world);
    let want = format!("the source of acme/w at {}", commit.as_str());
    let e = pull(&site, commit.as_str(), &dir.join("s.tgz")).unwrap_err();
    assert!(e.contains(&want), "{e}");
    assert!(!dir.join("s.tgz").exists() && !dir.join("s.tgz.part").exists());
}

/// A leg that dies leaves no part file behind, on either leg.
#[test]
fn a_leg_that_dies_leaves_no_part_file_behind() {
    let world = release_world(false);
    let commit = world.push("main", "skills", "someone");
    let dir = TestDir::new("provision-dead-leg");
    let site = faulty(CodeHostOp::Download, Fault::Timeout, &world);
    let e = pull_file(&site, &dir).unwrap_err();
    assert!(e.contains("the release v1.0.0 of acme/w"), "{e}");
    assert!(!dir.join("t.tgz").exists() && !dir.join("t.tgz.part").exists());
    let site = faulty(CodeHostOp::Archive, Fault::Unreachable, &world);
    pull(&site, commit.as_str(), &dir.join("s.tgz")).unwrap_err();
    assert!(!dir.join("s.tgz").exists() && !dir.join("s.tgz.part").exists());
}

/// A read stopped by a spent budget says whose budget it is and until
/// when, and that the command can be run again then: as a stranger, the
/// code host's budget for reads without a token from this host's address,
/// which everything there shares; with the files token, the adapter's
/// app's. The port's own line says only "until later"
/// (tehas-app/tehas-industry#3198).
#[test]
fn a_spent_budget_names_whose_it_is_and_until_when() {
    let world = release_world(false);
    let spent = || Fault::Spent {
        pool: tehas_ports::Pool::Calls,
        until: tehas_ports::At::new(1_797_948_540),
    };
    let site: Arc<dyn Site> =
        Arc::new(Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Facts), spent()));
    let e = shown_to_stranger(&site, "acme/w").unwrap_err().to_string();
    assert_eq!(
        e,
        "the release repository acme/w: the code host's budget for reads without a token \
         from this host's address, which every program on the address shares, is spent until \
         2026-12-22T14:09:00Z: the read changed nothing, and the command can be run again then"
    );
    let site = faulty(CodeHostOp::Release, spent(), &world);
    let e = release_files_as(&site, Actor::Anonymous, "acme/w", "v1.0.0")
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("the release v1.0.0 of acme/w: "), "{e}");
    assert!(e.contains("without a token"), "{e}");
    assert!(e.contains("until 2026-12-22T14:09:00Z"), "{e}");
    let e = release_files_as(&site, Actor::Ours(Scope::Files), "acme/w", "v1.0.0")
        .unwrap_err()
        .to_string();
    assert!(
        e.contains(
            "the budget of the adapter's app for these reads is spent until 2026-12-22T14:09:00Z"
        ),
        "{e}"
    );
    assert!(!e.contains("without a token"), "{e}");
    let dir = TestDir::new("provision-spent");
    let site = faulty(CodeHostOp::Download, spent(), &world);
    let e = pull_file(&site, &dir).unwrap_err();
    assert!(e.contains("the command can be run again then"), "{e}");
    assert!(!e.contains("until later"), "{e}");
}

/// Where the git of [`told_by`] writes the `GIT_` variables it was given.
const SAW: &str = "INDUSTRY_TEST_GIT_SAW";
const TAGGED: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// The child of [`told_by`]: the commands' own runner asks git for a tag.
#[test]
fn a_stranger_asks_git() {
    if std::env::var_os(SAW).is_none() {
        return;
    }
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new().named("acme/w")));
    let r = provision::create::OnProject::new(None);
    let got = commit_of(&r, &site, Actor::Anonymous, "acme/w", "v1.0.0");
    println!("\nanswer: {got:?}");
}

/// What the commands' own runner answers for the tag `v1.0.0` of `acme/w`
/// where git is the shell lines `git` and this process has the variables
/// `env`, and the `GIT_` variables that git had. A process has one
/// environment, so the question is asked in a child.
fn told_by(git: &str, env: &[(&str, &str)]) -> (String, Vec<String>) {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDir::new("a-strangers-git");
    let (at, saw) = (d.path().join("git"), d.path().join("saw"));
    std::fs::write(
        &at,
        format!("#!/bin/sh\nenv > \"${SAW}\" || exit 1\n{git}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut path = d.path().as_os_str().to_owned();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap());
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "releases::a_stranger_asks_git", "--nocapture"])
        .env("PATH", path)
        .env(SAW, &saw)
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    let answer = said
        .lines()
        .find_map(|l| l.strip_prefix("answer: "))
        .unwrap_or_else(|| panic!("{said}"));
    // Chosen and put in order here: what the script starts has git's bound on
    // memory, and a tool with a thread for each core may not start under it.
    let saw = std::fs::read_to_string(saw).unwrap();
    let its = saw.lines().filter(|l| l.starts_with("GIT_"));
    let mut its: Vec<String> = its.map(str::to_owned).collect();
    its.sort();
    (answer.to_owned(), its)
}

/// The git that tells a stranger a tag has the `GIT_` variables industry
/// gives it and none of the caller's, which could lend it a header.
#[test]
fn no_git_variable_of_the_caller_reaches_a_strangers_git() {
    let (answer, saw) = told_by(
        &format!("printf '{TAGGED}\\trefs/tags/v1.0.0\\n'"),
        &[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "http.extraHeader"),
            ("GIT_CONFIG_VALUE_0", "X-Lent: yes"),
            ("GIT_CONFIG_PARAMETERS", "'http.extraheader'='X-Lent: yes'"),
            ("GIT_CONFIG_GLOBAL", "/root/.gitconfig"),
        ],
    );
    assert_eq!(answer, format!("Ok({TAGGED:?})"));
    assert_eq!(
        saw,
        [
            "GIT_ASKPASS=",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "GIT_CONFIG_NOSYSTEM=1",
            "GIT_TERMINAL_PROMPT=0",
        ]
    );
}

/// An answer past the bound is refused, though the tag stands in it.
#[test]
fn a_long_answer_of_a_strangers_git_is_refused() {
    let (answer, _) = told_by(
        &format!(
            "printf '{TAGGED}\\trefs/tags/v1.0.0\\n'\n\
             yes '{TAGGED}\trefs/heads/refs/tags/v1.0.0' | head -n 2000"
        ),
        &[],
    );
    assert!(
        answer.contains(": its answer was longer than the 65536 bytes"),
        "{answer}"
    );
}
