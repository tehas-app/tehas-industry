//! What industry still asks of GitHub from the laptop: the token `gh`
//! is signed in with here, and the two credential calls of the gateway
//! road, `app` and `mint`, on the vendored port over the fake world's
//! recorded answers. The stranger's view of a repository went with the
//! built-in GitHub client: its laws travel back with the credential
//! port's site (I-P17b).

use std::io;

use provision::Output;
use provision::create::Runner;
use provision::github::{
    ROAD_GRANTS, ROAD_SCOPE, ambient_token, app_facts, label_rows, label_rows_at, mint_of,
};
use tehas_ports::Credentials;
use tehas_ports::fake::{FakeSite, World};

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
