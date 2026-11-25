//! The millwright's memory: every verb of `mw-mem`, run as
//! `industry-millwright mem` the way `mw-mem` runs it, against a file in a
//! scratch directory. These are the script's cases from
//! `skills/millwright/scripts/test.sh`. The `ask` verbs read each ask's
//! issue and pull request through tehas's ports (I4 slice 15), so they run
//! here as the binary runs them, `mem::run` with the settings it would
//! read, over a `World` of the repository made for each read from what the
//! test says of each number.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use millwright::mem::{self, subject};
use rusqlite::Connection;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{Act, Actor, At, ChangeState, CloseReason, Mark, Site, State};
use testing::TestDir;
use testing::fake_http::{Answer, Fake};

use crate::github_reach;

struct Factory {
    industry: &'static str,
    name: &'static str,
    traits: &'static str,
}

const F1: Factory = Factory {
    industry: "i1",
    name: "f1",
    traits: "lang=bash shape=platform",
};
const F2: Factory = Factory {
    industry: "i1",
    name: "f2",
    traits: "lang=bash lang=rust",
};
const F3: Factory = Factory {
    industry: "i2",
    name: "f3",
    traits: "lang=rust",
};

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

/// What GitHub has of a number of `o/r`.
#[derive(Clone, Debug)]
enum Node {
    Issue {
        open: bool,
        updated: &'static str,
        marks: Vec<Mark>,
    },
    Pull {
        state: &'static str,
        updated: &'static str,
    },
    /// Neither an issue nor a pull request.
    Gone,
}

/// The default of a number the test says nothing of: an open issue.
const OPEN: Node = Node::Issue {
    open: true,
    updated: "2099-01-01T00:00:00Z",
    marks: Vec::new(),
};

fn at(text: &str) -> At {
    At::new(
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .timestamp(),
    )
}

/// A world of `o/r` holding each of `numbers` as `says` has it.
fn world_of(says: &HashMap<u64, Node>, numbers: &[u64]) -> World {
    let mut w = World::new().named("o/r");
    let all: BTreeSet<u64> = numbers.iter().chain(says.keys()).copied().collect();
    for n in all {
        match says.get(&n).cloned().unwrap_or(OPEN) {
            Node::Issue {
                open,
                updated,
                marks,
            } => {
                w.set_now(at(updated));
                w = w.ticket(n, |mut t| {
                    for m in marks {
                        t = t.mark(m);
                    }
                    if open { t } else { t.closed(CloseReason::Done) }
                });
            }
            Node::Pull { state, updated } => {
                let when = at(updated);
                w.set_now(when);
                let state = match state {
                    "MERGED" => ChangeState::Merged {
                        at: when,
                        by: None,
                        commit: None,
                    },
                    "CLOSED" => ChangeState::Closed { at: when },
                    _ => ChangeState::Open,
                };
                w = w.change(n, &format!("b{n}"), |c| c.state(state));
            }
            Node::Gone => {}
        }
    }
    w
}

/// Each read's repository and numbers.
type Asked = Arc<Mutex<Vec<(String, Vec<u64>)>>>;

/// The subjects as the binary reads them, on a world made for each read
/// from what the test says; each read's repository and numbers are kept.
struct Github {
    says: Arc<Mutex<HashMap<u64, Node>>>,
    down: Arc<AtomicBool>,
    asked: Asked,
}

impl subject::Subjects for Github {
    fn subjects(&self, repo: &str, numbers: &[u64]) -> subject::Read {
        self.asked
            .lock()
            .unwrap()
            .push((repo.to_owned(), numbers.to_vec()));
        let down = self.down.load(Ordering::SeqCst);
        let w = world_of(&self.says.lock().unwrap(), numbers);
        subject::SiteSubjects::new(Actor::Operator, move |r| {
            if down {
                return Err("GitHub could not be reached".to_owned());
            }
            assert_eq!(r, "o/r");
            Ok(Arc::new(FakeSite::new(&w)) as Arc<dyn Site>)
        })
        .subjects(repo, numbers)
    }
}

struct Mem {
    dir: TestDir,
    db: PathBuf,
    /// A GitHub that answers no request: no verb but `ask` reads it.
    fake: Fake,
    /// What it says of a number: missing is an open issue.
    github: Arc<Mutex<HashMap<u64, Node>>>,
    /// While set, it answers nothing it can read.
    down: Arc<AtomicBool>,
    /// Each read's repository and numbers.
    asked: Asked,
}

impl Mem {
    fn new() -> Mem {
        let dir = TestDir::new("mw-mem");
        let conf = dir.join(".config/millwright");
        std::fs::create_dir_all(&conf).unwrap();
        for f in [F1, F2, F3] {
            std::fs::write(
                conf.join(format!("{}.env", f.name)),
                format!(
                    "MW_INDUSTRY={}\nMW_FACTORY={}\nMW_REPO=o/r\nMW_ADAPTER=tehas\nMW_TRAITS=\"{}\"\n",
                    f.industry, f.name, f.traits
                ),
            )
            .unwrap();
        }
        let db = dir.join("m.db");
        github_reach::gh_on_path(&dir.join("bin"));
        let fake = testing::fake_http::start_with(|_| Answer::new(502, "{}"));
        Mem {
            dir,
            db,
            fake,
            github: Arc::default(),
            down: Arc::new(AtomicBool::new(false)),
            asked: Arc::default(),
        }
    }

    /// GitHub says `n` is `node` from now on.
    fn says(&self, n: u64, node: Node) {
        self.github.lock().unwrap().insert(n, node);
    }

    /// How many reads of GitHub the `ask` verbs made.
    fn reads(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    /// The last read's repository and numbers.
    fn last_read(&self) -> (String, Vec<u64>) {
        self.asked.lock().unwrap().last().cloned().unwrap()
    }

    /// The settings the binary is given, as factory `f` with `env` added.
    fn env(&self, f: &Factory, env: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut all: Vec<(String, String)> = [
            (
                "PATH",
                format!(
                    "{}:{}",
                    self.dir.join("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            ),
            ("MW_GITHUB_API", self.fake.url.clone()),
            ("MW_REPO", "o/r".to_owned()),
            ("HOME", self.dir.display().to_string()),
            ("MW_FACTORY", f.name.to_owned()),
            ("MW_MEMORY", self.db.display().to_string()),
            ("GIT_CEILING_DIRECTORIES", self.dir.display().to_string()),
            ("MW_INDUSTRY", f.industry.to_owned()),
            ("MW_TRAITS", f.traits.to_owned()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        for (k, v) in env {
            all.retain(|(key, _)| key != k);
            all.push(((*k).to_owned(), (*v).to_owned()));
        }
        all
    }

    /// An `ask` verb as the binary runs it: the settings read from `env`,
    /// then `mem::run` with the subjects of the world the test says.
    fn ask_as(&self, f: &Factory, env: &[(&str, &str)], args: &[&str]) -> Out {
        let vars = self.env(f, env);
        let get = |k: &str| {
            vars.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.clone())
        };
        let github = Github {
            says: Arc::clone(&self.github),
            down: Arc::clone(&self.down),
            asked: Arc::clone(&self.asked),
        };
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let mut err = Vec::new();
        let done = mem::Settings::read(get).and_then(|s| mem::run(&args, &s, &github, &mut err));
        let mut stderr = String::from_utf8(err).unwrap();
        match done {
            Ok(out) => Out {
                code: 0,
                stdout: out,
                stderr,
            },
            Err(stop) => {
                if !stop.why.is_empty() {
                    stderr.push_str(&stop.why);
                    stderr.push('\n');
                }
                Out {
                    code: i32::from(stop.code),
                    stdout: stop.out,
                    stderr,
                }
            }
        }
    }

    /// One verb as factory `f`, with `env` added.
    /// The `ask` verbs run in this process (`ask_as`), every other through
    /// the binary.
    fn run_as(&self, f: &Factory, env: &[(&str, &str)], args: &[&str]) -> Out {
        if args.first() == Some(&"ask") {
            return self.ask_as(f, env, args);
        }
        let mut c = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
        c.arg("mem");
        c.args(args).env_clear().envs(self.env(f, env));
        let o = c.output().expect("the memory runs");
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    fn run(&self, args: &[&str]) -> Out {
        self.run_as(&F1, &[], args)
    }

    /// The verb's output, which must succeed.
    fn ok(&self, args: &[&str]) -> String {
        self.ok_with(&[], args)
    }

    fn ok_with(&self, env: &[(&str, &str)], args: &[&str]) -> String {
        let o = self.run_as(&F1, env, args);
        assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
        o.stdout.trim_end_matches('\n').to_owned()
    }

    fn code(&self, args: &[&str]) -> i32 {
        self.run(args).code
    }

    fn sql(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    fn one(&self, q: &str) -> String {
        self.sql()
            .query_row(q, [], |r| {
                let v: rusqlite::types::Value = r.get(0)?;
                Ok(match v {
                    rusqlite::types::Value::Null => String::new(),
                    rusqlite::types::Value::Integer(n) => n.to_string(),
                    rusqlite::types::Value::Text(t) => t,
                    other => format!("{other:?}"),
                })
            })
            .unwrap()
    }

    fn age(&self, id: &str, days: u32) {
        self.sql()
            .execute(
                &format!(
                    "UPDATE lessons SET last_seen = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{days} days') WHERE id = {id}"
                ),
                [],
            )
            .unwrap();
    }
}

#[test]
fn a_case_is_added_closed_and_listed() {
    let m = Mem::new();
    let c1 = m.ok(&[
        "case",
        "add",
        "12",
        "cap-a",
        "it's the host",
        "blocked by=9",
        "file:1",
    ]);
    assert_eq!(c1, "1", "case add prints an id, quotes and all");
    assert_eq!(
        m.one("SELECT cause FROM cases WHERE id = 1"),
        "it's the host"
    );
    assert_eq!(m.code(&["case", "add", "x", "cap-a", "c", "a"]), 64);
    assert_eq!(m.code(&["case", "add", "12", "cap-a", "c"]), 64);
    let open = m.ok(&["case", "open"]);
    assert_eq!(open.lines().filter(|l| l.contains(" 12 ")).count(), 1);
    m.ok(&["case", "outcome", &c1, "shipped", "34", "merged"]);
    assert_eq!(m.ok(&["case", "open"]), "", "an outcome closes the case");
    assert_eq!(
        m.one("SELECT outcome || '|' || pr || '|' || note || '|' || (outcome_at IS NOT NULL) FROM cases WHERE id = 1"),
        "shipped|34|merged|1"
    );
    assert_eq!(m.code(&["case", "outcome", "99", "shipped"]), 1);
    let c9 = m.ok(&["case", "add", "14", "cap-a", "c", "a"]);
    let o = m.run(&["case", "outcome", &c9, "shipped", "owner/repo#5", "note"]);
    assert_eq!(o.code, 64);
    assert!(
        o.stderr.contains(
            "<pr (the pull request's number, as 5)> wants an integer, not 'owner/repo#5'"
        ),
        "{}",
        o.stderr
    );
    assert_eq!(m.code(&["case", "outcome", &c9, "landed"]), 64);
    m.ok(&["case", "outcome", &c9, "shipped", "5", "note"]);
    assert_eq!(m.code(&["case", "nosuch"]), 64);
}

#[test]
fn case_open_prints_columns_under_a_header() {
    let m = Mem::new();
    m.ok(&["case", "add", "12", "cap-a", "c", "blocked by=9"]);
    m.ok(&["case", "add", "7", "x", "c", "y"]);
    m.run_as(&F2, &[], &["case", "add", "8", "other", "c", "z"]);
    let open = m.ok(&["case", "open"]);
    let lines: Vec<&str> = open.lines().collect();
    assert_eq!(lines.len(), 4, "{open}");
    assert_eq!(
        lines[0],
        "id  at                    issue  signal  action      "
    );
    assert_eq!(
        lines[1],
        "--  --------------------  -----  ------  ------------"
    );
    assert!(lines[2].starts_with("1   20") && lines[2].ends_with("  12     cap-a   blocked by=9"));
    assert!(
        lines[3].ends_with("  7      x       y           "),
        "{:?}",
        lines[3]
    );
}

#[test]
fn a_case_carries_the_traits_and_the_skills_commit() {
    let m = Mem::new();
    m.ok_with(
        &[("MW_SKILLS_COMMIT", "c1")],
        &["case", "add", "20", "cap-t", "cause", "act"],
    );
    m.run_as(&F2, &[], &["case", "add", "21", "cap-t", "cause", "act"]);
    assert_eq!(
        m.one("SELECT traits || '|' || skills FROM cases WHERE id = 1"),
        "lang=bash shape=platform|c1"
    );
    assert_eq!(
        m.one("SELECT traits FROM cases WHERE id = 2"),
        "lang=bash lang=rust",
        "the traits are stored one space apart"
    );
}

#[test]
fn a_hand_run_session_writes_its_checkouts_commit() {
    let m = Mem::new();
    let checkout = m.dir.join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(args)
            .env("GIT_CEILING_DIRECTORIES", &m.dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "one",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let dir = checkout.to_str().unwrap();
    m.ok_with(
        &[("MW_SCRIPTS_DIR", dir)],
        &["case", "add", "1", "cap-a", "cause", "action"],
    );
    assert_eq!(m.one("SELECT skills FROM cases WHERE id = 1"), head);
    std::fs::remove_dir_all(checkout.join(".git")).unwrap();
    m.ok_with(
        &[("MW_SCRIPTS_DIR", dir)],
        &["case", "add", "1", "cap-a", "cause", "action"],
    );
    assert_eq!(
        m.one("SELECT skills FROM cases WHERE id = 2"),
        "",
        "outside git the commit is empty"
    );
}

#[test]
fn a_lesson_is_added_and_seen_by_id_or_topic() {
    let m = Mem::new();
    let c1 = m.ok(&["case", "add", "12", "cap-a", "c", "a"]);
    let l1 = m.ok(&[
        "lesson", "add", "factory", "topic-f", "rule f", "why f", &c1,
    ]);
    let l2 = m.ok(&["lesson", "add", "industry", "topic-i", "rule i", "why i"]);
    m.ok(&["lesson", "add", "global", "topic-g", "rule g", "why g"]);
    assert_eq!(
        m.one(&format!(
            "SELECT case_id FROM lesson_cases WHERE lesson = {l1}"
        )),
        c1
    );
    assert_eq!(
        m.one(&format!("SELECT scope || '|' || industry || '|' || coalesce(factory, '-') FROM lessons WHERE id = {l2}")),
        "industry|i1|-"
    );
    assert_eq!(
        m.one("SELECT coalesce(industry, '-') || coalesce(factory, '-') FROM lessons WHERE topic = 'topic-g'"),
        "--"
    );
    assert_eq!(
        m.ok(&["lesson", "seen", &l2]),
        format!("seen #{l2} topic-i (now 2)")
    );
    assert_eq!(
        m.ok(&["lesson", "seen", "topic-i", &c1]),
        format!("seen #{l2} topic-i (now 3)")
    );
    assert_eq!(
        m.one(&format!(
            "SELECT count(*) FROM lesson_cases WHERE lesson = {l2}"
        )),
        "1"
    );
    m.ok(&["lesson", "seen", "topic-i", &c1]);
    assert_eq!(
        m.one(&format!(
            "SELECT count(*) FROM lesson_cases WHERE lesson = {l2}"
        )),
        "1",
        "a case links a lesson once"
    );
    assert_eq!(m.code(&["lesson", "seen", "no-such-topic"]), 1);
    assert_eq!(m.code(&["lesson", "seen", "99"]), 1);
    assert_eq!(m.code(&["lesson", "seen", "topic-i", "x"]), 64);
    assert_eq!(
        m.code(&["lesson", "add", "factory", "t", "r", "w", "x"]),
        64
    );
    assert_eq!(m.code(&["lesson", "add", "world", "t", "r", "w"]), 64);
    assert_eq!(m.code(&["lesson", "add", "factory", "t", "r"]), 64);
    assert_eq!(m.code(&["lesson", "nosuch"]), 64);
    // A retired lesson is not seen by its topic.
    m.ok(&["lesson", "set", &l1, "retired", "tester", "the fix merged"]);
    assert_eq!(m.code(&["lesson", "seen", "topic-f"]), 1);
    m.ok(&["lesson", "set", &l1, "adopted"]);
    assert_eq!(
        m.one(&format!("SELECT status FROM lessons WHERE id = {l1}")),
        "adopted"
    );
    m.ok(&["lesson", "set", &l1, "candidate"]);
    assert_eq!(m.code(&["lesson", "set", "99", "adopted"]), 1);
    assert_eq!(m.code(&["lesson", "set", &l1, "gone"]), 64);
    assert_eq!(m.code(&["lesson", "set", "x", "adopted"]), 64);
}

#[test]
fn a_trait_lesson_stores_its_trait() {
    let m = Mem::new();
    let lt = m.ok(&[
        "lesson",
        "add",
        "trait:lang=rust",
        "topic-r",
        "rule r",
        "why r",
    ]);
    assert_eq!(
        m.one(&format!(
            "SELECT scope || ' ' || trait || coalesce(industry, '-') FROM lessons WHERE id = {lt}"
        )),
        "trait lang=rust-"
    );
    assert_eq!(
        m.code(&["lesson", "add", "trait:color=red", "t", "r", "w"]),
        64
    );
}

#[test]
fn the_vocabulary_matches_mw_trait_ok() {
    for w in [
        "lang=rust",
        "lang=c++",
        "lang=c#",
        "shape=platform",
        "tests=vitest",
        "tests=2e2",
        "gate=long",
        "ui=no",
    ] {
        assert!(mem::trait_ok(w), "{w}");
    }
    for w in [
        "lang",
        "lang=",
        "lang=Rust",
        "lang=1c",
        "shape=app",
        "tests=-x",
        "gate=medium",
        "ui=maybe",
        "os=linux",
        "=rust",
    ] {
        assert!(!mem::trait_ok(w), "{w}");
    }
}

#[test]
fn the_shapes_match_the_millwright_scripts() {
    let env = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/mw-env.sh"),
    )
    .unwrap();
    let line = env
        .lines()
        .find_map(|l| l.strip_prefix("mw_trait_shapes=\""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("mw_trait_shapes in mw-env.sh");
    assert_eq!(line.split(' ').collect::<Vec<_>>(), mem::SHAPES);
}

#[test]
fn stale_lists_this_factorys_old_lessons_oldest_first() {
    let m = Mem::new();
    let add = |f: &Factory, scope: &str, topic: &str| {
        let o = m.run_as(
            f,
            &[],
            &[
                "lesson",
                "add",
                scope,
                topic,
                &format!("rule {topic}"),
                &format!("why {topic}"),
            ],
        );
        assert_eq!(o.code, 0, "{}", o.stderr);
        o.stdout.trim().to_owned()
    };
    let old = add(&F1, "factory", "s-old");
    let young = add(&F1, "factory", "s-young");
    let global = add(&F1, "global", "s-global");
    let ind = add(&F1, "industry", "s-ind");
    let tr = add(&F1, "trait:lang=bash", "s-trait");
    let other = add(&F2, "factory", "s-other");
    let gone = add(&F1, "factory", "s-gone");
    let adopted = add(&F1, "factory", "s-adopted");
    m.ok(&[
        "lesson",
        "set",
        &gone,
        "retired",
        "tester",
        "the fix merged",
    ]);
    m.ok(&["lesson", "set", &adopted, "adopted"]);
    for id in [&old, &global, &ind, &tr, &other, &gone, &adopted] {
        m.age(id, 30);
    }
    m.age(&young, 3);
    let out = m.ok(&["lesson", "stale", "14"]);
    let topics: Vec<&str> = out
        .lines()
        .map(|l| l.split(" | ").nth(2).unwrap())
        .collect();
    assert_eq!(topics, ["s-old", "s-adopted"], "{out}");
    let first = out.lines().next().unwrap();
    assert!(first.starts_with(&format!("#{old} | ")), "{first}");
    assert!(
        first.ends_with(" | s-old | rule s-old | why s-old"),
        "{first}"
    );

    m.ok(&["lesson", "keep", &old]);
    assert!(
        !m.ok(&["lesson", "stale", "14"]).contains("s-old"),
        "a kept lesson waits until it ages"
    );
    m.sql()
        .execute(
            &format!("UPDATE lessons SET reviewed_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-20 days') WHERE id = {old}"),
            [],
        )
        .unwrap();
    assert!(
        m.ok(&["lesson", "stale", "14"]).contains("s-old"),
        "a lesson kept long ago is listed again"
    );
    assert_eq!(
        m.code(&["lesson", "keep", &other]),
        1,
        "another factory's lesson"
    );
    assert_eq!(
        m.code(&["lesson", "keep", &global]),
        1,
        "a lesson of another scope"
    );
    assert_eq!(
        m.one(&format!("SELECT count(*) FROM lessons WHERE id IN ({other}, {global}) AND reviewed_at IS NOT NULL")),
        "0"
    );
    assert_eq!(m.code(&["lesson", "stale", "soon"]), 64);
    assert_eq!(m.code(&["lesson", "keep", "soon"]), 64);
    assert_eq!(m.code(&["lesson", "stale"]), 64);

    let mut last = String::new();
    for n in 1..=22 {
        last = add(&F1, "factory", &format!("s-many-{n}"));
        m.age(&last, 100 + n);
    }
    let out = m.ok(&["lesson", "stale", "14"]);
    assert_eq!(out.lines().count(), 20, "at most 20");
    assert!(out.starts_with(&format!("#{last} | ")), "oldest first");
}

#[test]
fn a_lesson_under_a_setting_records_the_value_and_rests_on_a_source() {
    let m = Mem::new();
    let reach = |v: &'static str| [("MW_REACH", v)];
    let off = m.ok_with(
        &reach("ssh"),
        &[
            "lesson",
            "add",
            "--under",
            "MW_REACH",
            "--source",
            "local.env:MW_REACH",
            "factory",
            "reach-first",
            "read the decisions over SSH",
            "the reach is ssh",
        ],
    );
    assert_eq!(
        m.one(&format!(
            "SELECT setting || '|' || source FROM lessons WHERE id = {off}"
        )),
        "MW_REACH=ssh|local.env:MW_REACH"
    );
    let stale = m.ok_with(&reach("mcp"), &["lesson", "stale", "14"]);
    assert_eq!(
        stale
            .lines()
            .filter(|l| l.starts_with(&format!("#{off} | "))
                && l.ends_with(
                    " | the reach is ssh | written under MW_REACH=ssh, now MW_REACH=mcp"
                ))
            .count(),
        1,
        "stale lists it once the reach is mcp, young as it is: {stale}"
    );
    assert!(
        !m.ok_with(&reach("ssh"), &["lesson", "stale", "14"])
            .contains("reach-first")
    );
    // Unset reads as the default.
    assert!(!m.ok(&["lesson", "stale", "14"]).contains("reach-first"));

    let refused = |args: &[&str]| m.run_as(&F1, &reach("mcp"), args).code;
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "factory",
            "reach-rule",
            "treat MW_REACH as ssh regardless",
            "the bot labels"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "factory",
            "reach-rule",
            "read it",
            "TEHAS_MILLWRIGHT_EPICS was set"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "--source",
            "observed",
            "factory",
            "reach-rule",
            "treat MW_REACH as ssh",
            "w"
        ]),
        64,
        "behaviour is not a source for a setting"
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "--under",
            "MW_REACH",
            "factory",
            "reach-rule",
            "r",
            "on"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson",
            "add",
            "--under",
            "MW_NOSUCH",
            "--source",
            "a.env:X",
            "factory",
            "t",
            "r",
            "w"
        ]),
        64
    );
    assert_eq!(
        refused(&[
            "lesson", "add", "--source", "no colon", "factory", "t", "r", "w"
        ]),
        64
    );
    assert_eq!(
        m.one("SELECT count(*) FROM lessons"),
        "1",
        "nothing refused was stored"
    );

    let read = m.ok_with(
        &reach("mcp"),
        &[
            "lesson",
            "add",
            "--source",
            "local.env:MW_REACH",
            "factory",
            "reach-read",
            "read the reach from MW_REACH",
            "the chat sets it",
        ],
    );
    let obs = m.ok(&[
        "lesson", "add", "--source", "observed", "factory", "t-obs", "r", "w",
    ]);
    assert_eq!(
        m.one(&format!("SELECT source FROM lessons WHERE id = {obs}")),
        "observed"
    );
    // A lesson written under a setting that is gone no longer holds: stale
    // lists it for retirement.
    m.sql()
        .execute(
            "INSERT INTO lessons (at, scope, industry, factory, topic, rule, why, setting, source, last_seen)
             VALUES ('t', 'factory', 'i1', 'f1', 'gone-setting', 'r', 'w', 'MW_FEED=0', 'a.env:K', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            [],
        )
        .unwrap();
    let out = m.ok(&["lesson", "stale", "14"]);
    assert!(
        out.lines().any(|l| l.contains("| gone-setting |")
            && l.ends_with("| w | written under MW_FEED=0, now gone")),
        "{out}"
    );
    m.sql()
        .execute("DELETE FROM lessons WHERE topic = 'gone-setting'", [])
        .unwrap();

    // An older lesson that names the setting with no source, in a scope one
    // factory does not own.
    m.sql()
        .execute(
            "INSERT INTO lessons (at, scope, industry, topic, rule, why, last_seen)
             VALUES ('t', 'industry', 'i1', 'feed-old', 'treat MW_REACH as ssh regardless', 'the bot labels', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            [],
        )
        .unwrap();
    let out = m.ok_with(&reach("mcp"), &["lesson", "stale", "14"]);
    assert_eq!(
        out.lines()
            .filter(
                |l| l.contains("| feed-old |") && l.ends_with("| names a setting with no source")
            )
            .count(),
        1,
        "{out}"
    );
    assert!(!out.contains(&format!("#{read} ")), "not one with a source");

    let old = m.one("SELECT id FROM lessons WHERE topic = 'feed-old'");
    assert_eq!(m.code(&["lesson", "set", &old, "retired"]), 64);
    assert_eq!(m.code(&["lesson", "set", &old, "retired", "tester"]), 64);
    assert_eq!(
        m.ok(&[
            "lesson",
            "set",
            &old,
            "retired",
            "tester",
            "read as off from the bot's labels"
        ]),
        format!("retired #{old} by tester")
    );
    assert_eq!(
        m.one(&format!("SELECT status || '|' || retired_by || '|' || (retired_at IS NOT NULL) FROM lessons WHERE id = {old}")),
        "retired|tester|1"
    );
    assert_eq!(
        m.one("SELECT verb || '|' || detail || '|' || industry || factory FROM actions WHERE issue = 0"),
        format!("lesson-retired|#{old} by tester: read as off from the bot's labels|i1f1")
    );
    assert_eq!(
        m.code(&["lesson", "set", "999", "retired", "tester", "why"]),
        1
    );
    assert_eq!(
        m.one("SELECT count(*) FROM actions"),
        "1",
        "a failed retirement logs nothing"
    );
}

/// The tables as the oldest memory had them, with a row in each.
const OLD: &str = "
CREATE TABLE cases (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, signal TEXT NOT NULL, cause TEXT NOT NULL,
  action TEXT NOT NULL, evidence TEXT NOT NULL DEFAULT '', outcome TEXT NOT NULL DEFAULT 'pending',
  outcome_at TEXT, pr INTEGER, note TEXT NOT NULL DEFAULT '');
CREATE INDEX cases_signal ON cases (signal);
CREATE INDEX cases_issue ON cases (industry, factory, issue);
CREATE TABLE lessons (id INTEGER PRIMARY KEY, at TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('global', 'industry', 'factory')),
  industry TEXT, factory TEXT, topic TEXT NOT NULL, rule TEXT NOT NULL, why TEXT NOT NULL,
  seen INTEGER NOT NULL DEFAULT 1, last_seen TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'candidate' CHECK (status IN ('candidate', 'adopted', 'retired')));
CREATE TABLE lesson_cases (lesson INTEGER NOT NULL REFERENCES lessons (id),
  case_id INTEGER NOT NULL REFERENCES cases (id), PRIMARY KEY (lesson, case_id));
CREATE TABLE actions (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  issue INTEGER NOT NULL, verb TEXT NOT NULL, detail TEXT NOT NULL);
CREATE TABLE observations (at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
  key TEXT NOT NULL, value TEXT NOT NULL);
CREATE TABLE audits (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, target TEXT NOT NULL,
  lens TEXT NOT NULL CHECK (lens IN ('security', 'simplicity')), rev TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'abandoned')),
  ended_at TEXT, findings TEXT NOT NULL DEFAULT '');
CREATE TABLE asks (id INTEGER PRIMARY KEY, at TEXT NOT NULL, industry TEXT NOT NULL,
  factory TEXT NOT NULL, issue INTEGER NOT NULL, question TEXT NOT NULL, answer TEXT,
  answered_at TEXT);
INSERT INTO cases (at, industry, factory, issue, signal, cause, action) VALUES ('t', 'i1', 'f1', 7, 'cap-o', 'c', 'a');
INSERT INTO lessons (at, scope, industry, factory, topic, rule, why, seen, last_seen)
  VALUES ('t', 'factory', 'i1', 'f1', 'topic-o', 'rule o', 'why o', 3, 't');
INSERT INTO lesson_cases VALUES (1, 1);
INSERT INTO actions VALUES ('t', 'i1', 'f1', 7, 'label', 'x');
INSERT INTO observations VALUES ('t', 'i1', 'f1', 'eras', 'v');
INSERT INTO audits (at, industry, factory, target, lens, rev) VALUES ('t', 'i1', 'f1', 'web', 'security', 'abc');
INSERT INTO asks (at, industry, factory, issue, question) VALUES ('t', 'i1', 'f1', 7, 'q?');
";

#[test]
fn init_brings_an_older_memory_up_to_date_and_keeps_every_row() {
    let m = Mem::new();
    m.sql().execute_batch(OLD).unwrap();
    m.ok(&["init"]);
    assert_eq!(
        m.one(
            "SELECT (SELECT count(*) FROM cases) || (SELECT count(*) FROM lessons)
            || (SELECT count(*) FROM lesson_cases) || (SELECT count(*) FROM actions)
            || (SELECT count(*) FROM observations) || (SELECT count(*) FROM audits)
            || (SELECT count(*) FROM asks)"
        ),
        "1111111"
    );
    assert_eq!(
        m.one("SELECT l.id || '|' || l.seen || '|' || lc.case_id FROM lessons l JOIN lesson_cases lc ON lc.lesson = l.id"),
        "1|3|1",
        "the lesson keeps its id, count and case"
    );
    for (table, column) in [
        ("cases", "traits"),
        ("cases", "skills"),
        ("actions", "skills"),
        ("asks", "options"),
        ("asks", "pr"),
        ("asks", "restated_at"),
        ("lessons", "trait"),
        ("lessons", "reviewed_at"),
        ("lessons", "setting"),
        ("lessons", "source"),
        ("lessons", "retired_at"),
        ("lessons", "retired_by"),
    ] {
        assert_eq!(
            m.one(&format!(
                "SELECT count(*) FROM pragma_table_info('{table}') WHERE name = '{column}'"
            )),
            "1",
            "{table}.{column}"
        );
    }
    for table in ["holds", "triage"] {
        assert_eq!(
            m.one(&format!(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = '{table}'"
            )),
            "1",
            "{table}"
        );
    }
    m.ok(&["lesson", "add", "trait:lang=bash", "topic-n", "r", "w"]);
    m.sql()
        .execute("INSERT INTO audits (at, industry, factory, target, lens, rev) VALUES ('t', 'i1', 'f1', 'o/r', 'patrol', 'd')", [])
        .expect("the audits table takes a patrol");
    m.ok_with(
        &[("MW_SKILLS_COMMIT", "c1")],
        &["case", "add", "8", "cap-s", "cause", "action"],
    );
    assert_eq!(m.one("SELECT skills FROM cases WHERE issue = 8"), "c1");
    assert_eq!(
        m.one("SELECT skills FROM cases WHERE issue = 7"),
        "",
        "an old row has no commit"
    );
    m.ok(&["init"]);
    assert_eq!(
        m.one("SELECT count(*) FROM lessons"),
        "2",
        "migrating twice changes nothing"
    );
}

#[test]
fn a_memory_from_before_the_setting_columns_gains_them() {
    let m = Mem::new();
    m.ok(&["lesson", "add", "factory", "t", "r", "w"]);
    m.sql()
        .execute_batch(
            "ALTER TABLE lessons DROP COLUMN setting; ALTER TABLE lessons DROP COLUMN source;
             ALTER TABLE lessons DROP COLUMN retired_at; ALTER TABLE lessons DROP COLUMN retired_by;
             ALTER TABLE lessons DROP COLUMN reviewed_at;",
        )
        .unwrap();
    m.ok(&["lesson", "stale", "1"]);
    assert_eq!(
        m.one("SELECT (SELECT count(*) FROM pragma_table_info('lessons') WHERE name IN ('setting', 'source', 'retired_at', 'retired_by', 'reviewed_at')) || ' ' || (SELECT count(*) FROM lessons)"),
        "5 1"
    );
}

#[test]
fn init_makes_the_folder_and_is_safe_to_repeat() {
    let m = Mem::new();
    let deep = m.dir.join("a/b/memory.db");
    let deep = deep.to_str().unwrap();
    m.ok_with(&[("MW_MEMORY", deep)], &["init"]);
    m.ok_with(&[("MW_MEMORY", deep)], &["init"]);
    assert!(Path::new(deep).is_file());
}

/// A missing or malformed setting stops the verb before the memory is
/// touched. The script's own loader is tested in test.sh.
#[test]
fn a_bad_setting_stops_before_the_memory_is_made() {
    let m = Mem::new();
    let bin = env!("CARGO_BIN_EXE_industry-millwright");
    let run = |env: &[(&str, &str)]| {
        let mut c = Command::new(bin);
        c.args(["mem", "case", "add", "1", "s", "c", "a"])
            .env_clear()
            .env("HOME", &m.dir)
            .env("MW_MEMORY", &m.db)
            .env("MW_INDUSTRY", "i1")
            .env("MW_FACTORY", "f1");
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    };
    for (env, says) in [
        (&[("MW_FACTORY", "")][..], "MW_FACTORY is not set"),
        (&[("MW_INDUSTRY", "")][..], "MW_INDUSTRY is not set"),
        (
            &[("MW_TRAITS", "lang=bash color=red")][..],
            "outside traits/README.md: color=red",
        ),
        (&[("MW_REACH", "http")][..], "MW_REACH is ssh or mcp"),
        (
            &[("MW_STALE_HOURS", "0")][..],
            "MW_STALE_HOURS is whole hours, 1 to 720, not 0",
        ),
        (&[("MW_STALE_HOURS", "721")][..], "1 to 720"),
    ] {
        let (code, err) = run(env);
        assert_eq!(code, Some(78), "{env:?}: {err}");
        assert!(err.contains(says), "{env:?}: {err}");
        assert!(!m.db.exists(), "{env:?} made the memory");
    }
    assert_eq!(run(&[]).0, Some(0));
}

// The verbs of part 2: recall, export, act, observe, ask, hold, triage,
// audit, stats and widen.

impl Mem {
    fn ok_as(&self, f: &Factory, env: &[(&str, &str)], args: &[&str]) -> String {
        let o = self.run_as(f, env, args);
        assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
        o.stdout.trim_end_matches('\n').to_owned()
    }

    fn exec(&self, sql: &str) {
        self.sql().execute_batch(sql).unwrap();
    }
}

/// The lessons and cases a recall prints, `#` rows only: not the headings,
/// nor the settings it read.
fn recalled(out: &str) -> Vec<&str> {
    out.lines()
        .filter(|l| !l.starts_with("==") && !l.starts_with("MW_"))
        .collect()
}

#[test]
fn recall_finds_lessons_through_words_and_cases_and_says_how_actions_ended() {
    let m = Mem::new();
    let c1 = m.ok(&[
        "case",
        "add",
        "12",
        "cap-a",
        "it's the host",
        "blocked by=9",
    ]);
    m.ok(&["case", "outcome", &c1, "shipped", "34", "merged"]);
    m.ok(&[
        "lesson", "add", "factory", "topic-f", "rule f", "why f", &c1,
    ]);
    let l2 = m.ok(&["lesson", "add", "industry", "topic-i", "rule i", "why i"]);
    m.ok(&["lesson", "add", "global", "topic-g", "rule g", "why g"]);
    m.ok(&["lesson", "seen", &l2]);
    let out = m.ok(&["recall", "cap-a"]);
    assert_eq!(
        out,
        "== settings read (a lesson written under another value is left out)
MW_REACH=ssh (unset, so ssh)
== lessons (factory, then trait, then industry, then global)
#1 | factory | candidate | seen 1 | topic-f | rule f
== past cases with signal cap-a (this industry first)
#1 | f1 | issue 12 | shipped | it's the host | blocked by=9
== how each action ended for cap-a
blocked by=9 | shipped | 1"
    );
    let c2 = m.ok(&["case", "add", "13", "cap-b:develop", "c", "act-b"]);
    m.ok(&["case", "outcome", &c2, "moot"]);
    assert!(
        m.ok(&["recall", "cap-b"]).contains("| issue 13 |"),
        "a bare cap finds its steps"
    );
    assert!(
        !m.ok(&["recall", "cap"]).contains("| issue 1"),
        "nor a longer cap"
    );
    // Words match the topic, the rule or the why.
    let out = m.ok_as(&F2, &[], &["recall", "", "why rule"]);
    assert_eq!(
        recalled(&out),
        [
            "#2 | industry | candidate | seen 2 | topic-i | rule i",
            "#3 | global | candidate | seen 1 | topic-g | rule g"
        ]
    );
    let out = m.ok_as(&F3, &[], &["recall", "", "rule"]);
    assert_eq!(
        recalled(&out),
        ["#3 | global | candidate | seen 1 | topic-g | rule g"]
    );
    // No signal and no words: every lesson in scope, and no cases.
    let out = m.ok(&["recall"]);
    assert_eq!(recalled(&out).len(), 3, "{out}");
    assert!(!out.contains("past cases"));
    m.ok(&["lesson", "set", "1", "retired", "tester", "the fix merged"]);
    assert!(
        !m.ok(&["recall", "cap-a"]).contains("topic-f"),
        "a retired lesson is not recalled"
    );
}

#[test]
fn recall_orders_factory_trait_industry_global_and_adopted_first() {
    let m = Mem::new();
    m.ok(&["lesson", "add", "global", "topic-g", "rule g", "w"]);
    m.ok(&["lesson", "add", "industry", "topic-i", "rule i", "w"]);
    m.ok(&["lesson", "add", "trait:lang=rust", "topic-r", "rule r", "w"]);
    m.ok_as(
        &F2,
        &[],
        &["lesson", "add", "factory", "topic-f2", "rule f2", "w"],
    );
    m.ok(&["lesson", "add", "industry", "topic-a", "rule a", "w"]);
    m.ok(&["lesson", "set", "5", "adopted"]);
    let out = m.ok_as(&F2, &[], &["recall", "", "rule"]);
    let topics: Vec<&str> = recalled(&out)
        .iter()
        .map(|l| l.split(" | ").nth(4).unwrap())
        .collect();
    assert_eq!(
        topics,
        ["topic-f2", "topic-r", "topic-a", "topic-i", "topic-g"]
    );
    assert!(out.contains("| trait:lang=rust |"));
    assert!(
        !m.ok(&["recall", "", "rule"]).contains("topic-r"),
        "f1 has no lang=rust"
    );
    assert!(
        m.ok_as(&F3, &[], &["recall", "", "rule"])
            .contains("topic-r")
    );
}

#[test]
fn recall_of_an_issue_lists_its_cases_on_this_factory_newest_first() {
    let m = Mem::new();
    let c1 = m.ok(&["case", "add", "12", "cap-a", "c", "a"]);
    m.ok(&["case", "outcome", &c1, "shipped"]);
    m.ok(&["case", "add", "13", "cap-a", "c", "a"]);
    m.ok(&["case", "add", "12", "cap-c", "again", "act-c"]);
    m.ok_as(&F2, &[], &["case", "add", "12", "cap-a", "c", "a"]);
    let out = m.ok(&["recall", "12"]);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        "== cases of issue 12 on this factory, newest first"
    );
    assert_eq!(lines.len(), 3, "{out}");
    assert!(
        lines[1].starts_with("#3 | 20") && lines[1].ends_with(" | cap-c | pending | again | act-c")
    );
    assert!(lines[2].starts_with("#1 | ") && lines[2].contains(" | shipped | "));
    // A number with more after it is a signal.
    assert!(m.ok(&["recall", "12", "x"]).starts_with("== settings read"));
}

#[test]
fn recall_says_each_setting_and_where_it_was_read() {
    let m = Mem::new();
    let env = [("MW_REACH", "mcp"), ("MW_FROM_ENV", " MW_REACH=mcp")];
    let out = m.ok_with(&env, &["recall"]);
    assert!(out.contains("\nMW_REACH=mcp (the environment)\n"), "{out}");
    let out = m.ok_with(&[("MW_REACH", "mcp")], &["recall"]);
    assert!(
        out.contains("\nMW_REACH=mcp (the factory's settings files)\n"),
        "{out}"
    );
}

#[test]
fn export_prints_the_lessons_seen_enough_as_markdown() {
    let m = Mem::new();
    m.ok(&["lesson", "add", "industry", "topic-i", "rule i.", "why i."]);
    m.ok(&["lesson", "seen", "1"]);
    m.ok(&["lesson", "add", "global", "topic-g", "rule g.", "why g."]);
    m.ok(&[
        "lesson",
        "add",
        "trait:lang=bash",
        "topic-t",
        "rule t.",
        "why t.",
    ]);
    assert_eq!(
        m.ok(&["export"]),
        "- **topic-i** (industry i1, seen 2, candidate): rule i. Why: why i."
    );
    assert_eq!(
        m.ok(&["export", "1"]),
        "- **topic-g** (global, seen 1, candidate): rule g. Why: why g.
- **topic-i** (industry i1, seen 2, candidate): rule i. Why: why i.
- **topic-t** (trait:lang=bash, seen 1, candidate): rule t. Why: why t."
    );
    assert_eq!(m.ok_as(&F3, &[], &["export", "1"]).lines().count(), 1);
    assert_eq!(m.code(&["export", "two"]), 64);
}

#[test]
fn act_and_observe_log_rows_and_observed_reads_them_back() {
    let m = Mem::new();
    let out = m.ok_with(
        &[("MW_SKILLS_COMMIT", "c1")],
        &["act", "12", "label", "tehas:ready"],
    );
    let words: Vec<&str> = out.split(' ').collect();
    assert_eq!(words.len(), 5, "{out}");
    assert_eq!(
        (words[0], words[2], words[3], words[4]),
        ("acted", "#12", "label", "tehas:ready")
    );
    assert!(words[1].ends_with('Z') && words[1].len() == 20, "{out}");
    assert_eq!(m.one("SELECT skills FROM actions"), "c1");
    assert_eq!(m.code(&["act", "x", "label", "y"]), 64);
    assert_eq!(m.code(&["act", "12", "label"]), 64);
    m.ok(&["observe", "eras", "1"]);
    m.ok(&["observe", "eras", "2"]);
    m.ok(&["observe", "eras", "3"]);
    m.ok_as(&F2, &[], &["observe", "eras", "9"]);
    let values = |out: String| -> Vec<String> {
        out.lines()
            .map(|l| l.split(' ').nth(1).unwrap().to_owned())
            .collect()
    };
    assert_eq!(values(m.ok(&["observed", "eras"])), ["3"]);
    assert_eq!(values(m.ok(&["observed", "eras", "2"])), ["3", "2"]);
    assert_eq!(m.ok(&["observed", "none"]), "");
    assert_eq!(m.code(&["observed", "eras", "x"]), 64);
    assert_eq!(m.code(&["observed"]), 64);
    assert_eq!(m.code(&["observe", "k"]), 64);
}

#[test]
fn an_ask_is_open_until_answered_and_stale_after_the_hours() {
    let m = Mem::new();
    let a1 = m.ok(&["ask", "add", "12", "Rust or a reviewed bash raise?"]);
    assert_eq!(a1, "1");
    let a2 = m.ok(&[
        "ask",
        "add",
        "12",
        "Merge now, or restart?",
        "Merge now | Restart | Leave it",
    ]);
    m.ok(&["ask", "add", "13", "a | b?", "x | y"]);
    let open = m.ok(&["ask", "open"]);
    let rows: Vec<Vec<&str>> = open.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(rows.len(), 3, "{open}");
    assert!(
        rows.iter().all(|r| r.len() == 5 && r[1].len() == 16),
        "{open}"
    );
    assert_eq!(rows[0][2..], ["12", "Rust or a reviewed bash raise?", ""]);
    assert_eq!(
        rows[1][2..],
        [
            "12",
            "Merge now, or restart?",
            "Merge now | Restart | Leave it"
        ]
    );
    assert_eq!(rows[2][2..], ["13", "a | b?", "x | y"]);
    assert_eq!(
        m.ok_as(&F2, &[], &["ask", "open"]),
        "",
        "another factory does not see it"
    );
    assert_eq!(m.code(&["ask", "add", "14", "a\tb?", "x"]), 64);
    assert_eq!(m.code(&["ask", "add", "14", "q", "x\ty"]), 64);
    assert_eq!(m.code(&["ask", "add", "x", "q"]), 64);
    assert_eq!(
        m.one("SELECT count(*) FROM asks"),
        "3",
        "nothing refused was stored"
    );

    assert_eq!(m.ok(&["ask", "stale"]), "", "nothing is old yet");
    m.exec("UPDATE asks SET at = '2026-01-01T00:00:00Z' WHERE id = 2");
    let stale = m.ok(&["ask", "stale"]);
    assert_eq!(
        stale,
        "2\t2026-01-01T00:00\t12\tMerge now, or restart?\tMerge now | Restart | Leave it"
    );
    m.ok(&["ask", "answer", &a2, "Merge now"]);
    assert_eq!(m.ok(&["ask", "stale"]), "");
    assert_eq!(m.ok(&["ask", "open"]).lines().count(), 2);
    assert_eq!(m.one("SELECT answer FROM asks WHERE id = 2"), "Merge now");
    let o = m.run(&["ask", "answer", "99", "x"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (1, "millwright: no ask 99 for f1")
    );
    assert_eq!(m.run_as(&F2, &[], &["ask", "answer", &a1, "x"]).code, 1);
    assert_eq!(m.code(&["ask", "answer", "1"]), 64);
}

/// An issue or a pull request in `state`, last changed at `updated`,
/// carrying `marks`.
fn node(kind: &str, state: &'static str, updated: &'static str, marks: &[Mark]) -> Node {
    match kind {
        "Issue" => Node::Issue {
            open: state == "OPEN",
            updated,
            marks: marks.to_vec(),
        },
        _ => Node::Pull { state, updated },
    }
}

/// What each number of an ask reads as through the ports: `what_are`,
/// then the issues by `several` and the pull requests by `changes`, each
/// number with its own answer, so one that failed fails alone.
#[test]
fn the_subjects_keep_each_numbers_own_answer() {
    use subject::{Is, SiteSubjects, Subject, Subjects};
    use tehas_ports::fake::{CodeHostOp, Fault, Faulty, Op, TicketsOp};
    let w = World::new().named("o/r");
    w.set_now(at("2026-11-05T10:00:00Z"));
    let w = w
        .ticket(1, |t| t.mark(Mark::State(State::NeedsPerson)))
        .change(2, "b2", |c| {
            c.state(ChangeState::Merged {
                at: at("2026-11-05T10:00:00Z"),
                by: None,
                commit: None,
            })
        });
    let read = |site: Arc<dyn Site>| {
        SiteSubjects::new(Actor::Operator, move |_| Ok(Arc::clone(&site)))
            .subjects("o/r", &[1, 2, 3])
    };
    let whole = read(Arc::new(FakeSite::new(&w)));
    assert_eq!(
        whole[0],
        (
            1,
            Ok(Subject {
                pull: false,
                is: Is::Open,
                updated: at("2026-11-05T10:00:00Z"),
                marks: vec![(
                    Mark::State(State::NeedsPerson),
                    "state:needsperson".to_owned()
                )],
            })
        )
    );
    assert!(matches!(&whole[1], (2, Ok(s)) if s.pull && s.is == Is::Merged));
    assert_eq!(
        whole[2],
        (3, Err("not found, or not visible to this actor".to_owned()))
    );

    let faulty = |op: Op| -> Arc<dyn Site> {
        Arc::new(Faulty::new(FakeSite::new(&w)).on(op, Fault::Timeout))
    };
    let partial = read(faulty(Op::Tickets(TicketsOp::Several)));
    assert_eq!(partial[0], (1, Err("timed out before sending".to_owned())));
    assert!(
        matches!(&partial[1], (2, Ok(s)) if s.is == Is::Merged),
        "the pull request reads on its own: {partial:?}"
    );
    let partial = read(faulty(Op::CodeHost(CodeHostOp::Changes)));
    assert!(
        matches!(&partial[0], (1, Ok(s)) if s.is == Is::Open),
        "{partial:?}"
    );
    assert_eq!(partial[1], (2, Err("timed out before sending".to_owned())));
    let none = read(faulty(Op::Tickets(TicketsOp::WhatAre)));
    assert!(
        none.iter().all(|(_, got)| got.is_err()),
        "what_are failed whole: {none:?}"
    );
    let unreached =
        SiteSubjects::new(Actor::Operator, |_| Err("no site".to_owned())).subjects("o/r", &[1, 2]);
    assert_eq!(
        unreached,
        vec![
            (1, Err("no site".to_owned())),
            (2, Err("no site".to_owned()))
        ]
    );
}

#[test]
fn ask_open_shows_only_asks_whose_work_is_not_done() {
    // #1287: an ask outlived its work, the deck kept offering it.
    let m = Mem::new();
    for p in [40, 41] {
        m.says(p, node("PullRequest", "OPEN", "2026-11-06T16:00:00Z", &[]));
    }
    m.ok(&["ask", "add", "12", "Read it?", "Read | Leave"]);
    m.ok(&[
        "ask",
        "add",
        "13",
        "Merge the train?",
        "Merge | Wait",
        "--pr",
        "40",
    ]);
    m.ok(&["ask", "add", "14", "Split it?"]);
    m.ok(&["ask", "add", "15", "Rebase it?", "", "--pr", "41"]);
    assert_eq!(
        m.one("SELECT group_concat(ifnull(pr, '-'), ' ') FROM asks"),
        "- 40 - 41"
    );
    m.says(12, node("Issue", "CLOSED", "2026-11-06T16:07:13Z", &[]));
    m.says(
        40,
        node("PullRequest", "MERGED", "2026-11-06T16:07:13Z", &[]),
    );
    m.says(
        41,
        node("PullRequest", "CLOSED", "2026-11-06T16:07:13Z", &[]),
    );
    let before = m.reads();
    let open = m.ok(&["ask", "open"]);
    assert_eq!(m.reads() - before, 1, "one read for the whole deck");
    let lines: Vec<&str> = open.lines().collect();
    assert_eq!(
        lines[0].split('\t').collect::<Vec<_>>()[2..],
        ["14", "Split it?", ""]
    );
    assert_eq!(
        lines[1].split('\t').collect::<Vec<_>>()[2..],
        ["15", "Rebase it?", ""],
        "a pull request closed unmerged leaves the ask live"
    );
    assert_eq!(
        lines[2..],
        [
            "(not shown: ask 1 on #12 is retired, issue #12 is closed; settle it with `mw-mem ask answer 1 \"retired: issue #12 is closed\"`)",
            "(not shown: ask 2 on #13 is retired, pull request #40 is merged; settle it with `mw-mem ask answer 2 \"retired: pull request #40 is merged\"`)",
        ]
    );
    assert_eq!(m.ok(&["ask", "open", "--all"]), open);
    let (repo, numbers) = m.last_read();
    assert_eq!(repo, "o/r");
    assert_eq!(numbers, [12, 13, 14, 15, 40, 41]);

    m.exec("UPDATE asks SET at = '2026-01-01T00:00:00Z'");
    let stale = m.ok(&["ask", "stale"]);
    assert_eq!(
        stale.lines().filter(|l| l.contains('\t')).count(),
        2,
        "{stale}"
    );
    assert!(
        stale.contains("(not shown: ask 1 on #12 is retired"),
        "{stale}"
    );

    // Settled as the line says, the row is gone and the issue no longer read.
    m.ok(&["ask", "answer", "1", "retired: issue #12 is closed"]);
    m.ok(&["ask", "answer", "2", "retired: pull request #40 is merged"]);
    assert_eq!(m.ok(&["ask", "open"]).lines().count(), 2);
    assert!(!m.last_read().1.contains(&12));
}

#[test]
fn ask_open_names_an_ask_it_could_not_read_and_never_shows_it_live() {
    let m = Mem::new();
    m.ok(&["ask", "add", "12", "Read it?"]);
    m.ok(&["ask", "add", "13", "Merge it?"]);
    m.says(13, Node::Gone);
    let o = m.run(&["ask", "open"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert_eq!(
        o.stdout.lines().collect::<Vec<_>>()[1],
        "(not shown: ask 2 on #13 was not read, so it is not known to be live, and it still holds #13: #13 was not read: not found, or not visible to this actor)"
    );
    assert!(o.stdout.starts_with("1\t"), "the issue that read is shown");
    assert_eq!(
        o.stderr.trim(),
        "millwright: 1 of the asks could not be read on GitHub, so they are named, not shown as live"
    );

    m.down.store(true, Ordering::SeqCst);
    let o = m.run(&["ask", "open", "--all"]);
    assert_eq!(o.code, 1);
    assert!(
        !o.stdout.contains('\t'),
        "GitHub down: no row is live: {}",
        o.stdout
    );
    assert_eq!(o.stdout.lines().count(), 2, "{}", o.stdout);
    assert!(
        o.stdout.contains("ask 1 on #12 was not read"),
        "{}",
        o.stdout
    );
    assert_eq!(
        m.run(&["ask", "stale"]).code,
        0,
        "nothing is old, so nothing is read"
    );
    m.exec("UPDATE asks SET at = '2026-01-01T00:00:00Z'");
    assert_eq!(m.run(&["ask", "stale"]).code, 1);
}

#[test]
fn ask_add_refuses_a_closed_issue_and_says_when_the_pull_merged() {
    let m = Mem::new();
    m.says(12, node("Issue", "CLOSED", "2026-11-06T16:07:13Z", &[]));
    m.says(
        30,
        node("PullRequest", "MERGED", "2026-11-06T16:07:13Z", &[]),
    );
    m.says(
        40,
        node("PullRequest", "MERGED", "2026-11-06T16:07:13Z", &[]),
    );
    m.says(41, node("Issue", "OPEN", "2026-11-06T16:07:13Z", &[]));
    let o = m.run(&["ask", "add", "12", "Read it?"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (
            1,
            "millwright: ask add: issue #12 is closed; an ask on it waits on work that is done; nothing recorded"
        )
    );
    assert_eq!(
        m.run(&["ask", "add", "30", "Read it?"]).code,
        1,
        "a merged pull request in the issue's place"
    );
    let o = m.run(&["ask", "add", "13", "What follows the merge?", "--pr", "40"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        o.stderr.trim(),
        "millwright: ask add: pull request #40 is merged; the ask is recorded, so say in it what is left to decide"
    );
    assert_eq!(
        m.run(&["ask", "add", "13", "Merge it?", "--pr", "41"]).code,
        1,
        "an issue named as the pull request"
    );
    m.down.store(true, Ordering::SeqCst);
    let o = m.run(&["ask", "add", "14", "Split it?"]);
    assert_eq!(o.code, 1, "a guess is not recorded");
    assert!(o.stderr.contains("#14 was not read"), "{}", o.stderr);
    let before = m.reads();
    m.ok(&["ask", "add", "0", "Free the disk?"]);
    assert_eq!(m.reads(), before, "the factory itself is not read");
    m.down.store(false, Ordering::SeqCst);
    assert_eq!(
        m.one("SELECT group_concat(issue || ':' || ifnull(pr, '-'), ' ') FROM asks"),
        "13:40 0:-",
        "only what was admitted is stored"
    );

    let o = m.run_as(&F1, &[("MW_REPO", "")], &["ask", "open"]);
    assert_eq!(o.code, 78, "no repository, nothing to read the asks on");
    let o = m.run_as(&F1, &[("MW_REPO", "not a repo")], &["case", "open"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (78, "millwright: MW_REPO is owner/name, not not a repo")
    );
}

#[test]
fn a_restated_ask_stays_open_and_an_answer_that_asks_back_is_refused() {
    // #1098: a restatement stored as the answer hid the ask from the deck.
    let m = Mem::new();
    let id = m.ok(&["ask", "add", "273", "Merge it?", "Merge | Wait"]);
    m.exec("UPDATE asks SET at = '2026-11-02T19:00:00Z'");
    let o = m.run(&[
        "ask",
        "answer",
        &id,
        "Restated with this pass's reading, case 488: merge, restart or leave?",
    ]);
    assert_eq!(o.code, 64);
    assert!(o.stderr.contains("mw-mem ask restate 1"), "{}", o.stderr);
    assert_eq!(
        m.code(&["ask", "answer", &id, "Merge | Restart | Leave"]),
        64
    );
    assert_eq!(m.one("SELECT count(*) FROM asks WHERE answer IS NULL"), "1");

    m.ok(&[
        "ask",
        "restate",
        &id,
        "Merge, restart with more memory, or leave it?",
        "Merge (my pick) | Restart | Leave it",
    ]);
    assert_eq!(
        m.ok(&["ask", "open"]),
        "1\t2026-11-02T19:00\t273\tMerge, restart with more memory, or leave it?\tMerge (my pick) | Restart | Leave it",
        "the same ask, its id and its wait kept"
    );
    assert_eq!(m.one("SELECT restated_at IS NOT NULL FROM asks"), "1");
    assert_eq!(m.code(&["ask", "restate", "99", "q?"]), 1);
    assert_eq!(m.run_as(&F2, &[], &["ask", "restate", &id, "q?"]).code, 1);
    m.ok(&["ask", "answer", &id, "Merge"]);
    let o = m.run(&["ask", "restate", &id, "Again?"]);
    assert_eq!(o.code, 1, "an answered ask is asked anew, not restated");
    assert_eq!(
        m.one("SELECT question FROM asks"),
        "Merge, restart with more memory, or leave it?"
    );
}

#[test]
fn ask_stale_names_a_settled_issue_that_still_waits_on_a_person() {
    // #1262: the one ask on a ticket settled, the ticket still waited, and no
    // row asked anyone.
    let m = Mem::new();
    for (issue, answer) in [
        ("670", "superseded by a wording correction"),
        ("671", "Leave it"),
        ("672", "Merge"),
        ("673", "Close it"),
        ("674", "Wait for the design"),
        ("675", "Read it"),
    ] {
        let id = m.ok(&["ask", "add", issue, "Which?"]);
        m.ok(&["ask", "answer", &id, answer]);
    }
    m.exec("UPDATE asks SET answered_at = '2026-11-01T09:45:06Z' WHERE issue != 675");
    m.ok(&["ask", "add", "674", "And now?"]);
    m.says(
        670,
        node(
            "Issue",
            "OPEN",
            "2026-11-05T00:00:00Z",
            &[
                Mark::State(State::NeedsPerson),
                Mark::State(State::Question),
            ],
        ),
    );
    m.says(671, node("Issue", "OPEN", "2026-10-24T21:42:06Z", &[]));
    m.says(
        672,
        node(
            "Issue",
            "OPEN",
            "2026-11-03T00:00:00Z",
            &[Mark::Act(Act::Approve)],
        ),
    );
    m.says(
        673,
        node(
            "Issue",
            "CLOSED",
            "2026-10-01T00:00:00Z",
            &[Mark::State(State::NeedsPerson)],
        ),
    );
    m.says(
        675,
        node(
            "Issue",
            "OPEN",
            "2026-10-01T00:00:00Z",
            &[Mark::State(State::NeedsPerson)],
        ),
    );
    let before = m.reads();
    assert_eq!(
        m.ok(&["ask", "stale"]),
        "(#670 carries state:needsperson and no open ask: ask 1 was answered 2026-11-01T09:45 (\"superseded by a wording correction\"). Ask again, or report it held by that answer)\n\
         (#671 is untouched since ask 2 was answered 2026-11-01T09:45 (\"Leave it\"). Report it held by that answer, or ask again)"
    );
    assert_eq!(
        m.reads() - before,
        1,
        "the settled issues in one read; no stale ask to read"
    );
    let (_, numbers) = m.last_read();
    assert!(
        !numbers.contains(&674) && !numbers.contains(&675),
        "{numbers:?}"
    );
}

#[test]
fn a_hold_is_the_industrys_and_frees_its_issues_once_lifted() {
    let m = Mem::new();
    let free = |f: &Factory, n: &str| m.run_as(f, &[], &["hold", "free", n]).code;
    assert_eq!(free(&F1, "21"), 0, "with no hold an issue is free");
    let h1 = m.ok(&[
        "hold",
        "add",
        "all",
        "alice",
        "tehas#1288 merged",
        "the sweep runs",
    ]);
    assert_eq!(h1, "1");
    let list = m.ok(&["hold", "list"]);
    let row: Vec<&str> = list.split('\t').collect();
    assert_eq!(row.len(), 8, "{list}");
    assert_eq!(row[1].len(), 16);
    assert_eq!(
        [&row[..1], &row[2..]].concat(),
        [
            "1",
            "all",
            "-",
            "-",
            "alice",
            "tehas#1288 merged",
            "the sweep runs"
        ]
    );
    assert_eq!(
        m.ok_as(&F2, &[], &["hold", "list"]),
        list,
        "the industry's other factory reads it"
    );
    assert_eq!(
        m.ok_as(&F3, &[], &["hold", "list"]),
        "",
        "not another industry"
    );
    assert_eq!(free(&F1, "21"), 2);
    assert_eq!(free(&F2, "21"), 2);
    let o = m.run(&["hold", "free", "21"]);
    assert_eq!(
        o.stdout.trim_end(),
        list,
        "free prints the hold as list does"
    );
    assert_eq!(o.stderr, "");
    assert_eq!(m.run_as(&F3, &[], &["hold", "lift", &h1, "bob"]).code, 1);
    m.ok_as(&F2, &[], &["hold", "lift", &h1, "tehas#1288 merged"]);
    assert_eq!(free(&F1, "21"), 0);
    assert_eq!(m.ok(&["hold", "list", "all"]), "");
    assert_eq!(
        m.one("SELECT lifted_by FROM holds WHERE id = 1"),
        "tehas#1288 merged"
    );
    let o = m.run(&["hold", "lift", &h1, "bob"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (1, "millwright: no live hold 1 in i1")
    );

    let h2 = m.ok_as(
        &F2,
        &[],
        &[
            "hold",
            "add",
            "factory:f1",
            "alice",
            "alice says",
            "hand build",
        ],
    );
    assert_eq!(free(&F1, "21"), 2);
    assert_eq!(free(&F2, "21"), 0, "not the factory that set it");
    assert!(
        m.ok_as(&F2, &[], &["hold", "list", "all"])
            .contains("\tfactory\tf1\t")
    );
    m.ok(&["hold", "lift", &h2, "alice"]);
    let h3 = m.ok(&[
        "hold",
        "add",
        "issues:12,34",
        "alice",
        "alice says",
        "leave these",
    ]);
    assert_eq!(free(&F1, "34"), 2);
    assert_eq!(free(&F1, "3"), 0, "not a number it only contains");
    assert_eq!(free(&F1, "21"), 0);
    assert_eq!(free(&F2, "12"), 0, "nor that issue in another factory");
    let list = m.ok(&["hold", "list"]);
    assert_eq!(
        list.split('\t').skip(2).take(3).collect::<Vec<_>>(),
        ["issues", "f1", "12,34"]
    );
    m.ok(&["hold", "lift", &h3, "alice"]);
    let h4 = m.ok(&[
        "hold",
        "add",
        "factory",
        "alice",
        "alice says",
        "this factory",
    ]);
    let list = m.ok(&["hold", "list"]);
    assert_eq!(
        list.split('\t').skip(2).take(2).collect::<Vec<_>>(),
        ["factory", "f1"]
    );
    m.ok(&["hold", "lift", &h4, "alice"]);
    m.ok(&[
        "hold",
        "add",
        "factory:f2",
        "alice",
        "x",
        "a factory with settings here",
    ]);

    for bad in [
        &["hold", "add", "factory:f9", "alice", "x", "y"][..],
        &["hold", "add", "some", "alice", "x", "y"],
        &["hold", "add", "issues:1,,2", "alice", "x", "y"],
        &["hold", "add", "all", "alice", "", "y"],
        &["hold", "add", "all", "", "x", "y"],
        &["hold", "add", "all", "alice", "x\tz", "y"],
        &["hold", "add", "all", "alice", "x", "y\nz"],
        &["hold", "add", "all", "alice", "x"],
        &["hold", "lift", "1", ""],
        &["hold", "free", "x"],
        &["hold", "list", "some"],
    ] {
        assert_eq!(m.code(bad), 64, "{bad:?}");
    }
    assert_eq!(
        m.one("SELECT count(*) FROM holds"),
        "5",
        "no row was added by a refusal"
    );
}

#[test]
fn a_hold_record_that_cannot_be_read_holds() {
    let m = Mem::new();
    m.ok(&["init"]);
    m.exec("DROP TABLE holds; CREATE VIEW holds AS SELECT 1/0 AS x");
    assert_eq!(m.code(&["hold", "free", "21"]), 1);
}

#[test]
fn an_audit_takes_one_lens_at_a_time_and_the_oldest_lens_next() {
    let m = Mem::new();
    assert_eq!(m.ok(&["audit", "next", "comp-a"]), "security");
    let a1 = m.ok(&["audit", "start", "comp-a", "security", "abc123"]);
    assert_eq!(a1, "1");
    let o = m.run(&["audit", "start", "comp-a", "security", "abc123"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (
            1,
            "millwright: a security audit of comp-a is running already"
        )
    );
    let a2 = m.ok(&["audit", "start", "comp-a", "error-handling", "abc123"]);
    assert_eq!(a2, "2");
    assert_eq!(m.ok(&["audit", "next", "comp-a"]), "type-safety");
    assert_eq!(m.code(&["audit", "start", "comp-a", "speed", "abc123"]), 64);
    assert_eq!(
        m.code(&["audit", "start", "Comp A", "security", "abc123"]),
        64
    );
    assert_eq!(m.code(&["audit", "start", "comp-a", "security", ""]), 64);
    m.ok(&["audit", "end", &a1, "done", "backlog#3"]);
    m.ok(&["audit", "end", &a2, "done", ""]);
    for l in ["type-safety", "performance", "architecture", "simplicity"] {
        let id = m.ok(&["audit", "start", "comp-a", l, "abc124"]);
        m.ok(&["audit", "end", &id, "done", ""]);
    }
    // The ends share a second; the order of the list breaks the tie.
    m.exec("UPDATE audits SET ended_at = '2026-01-01T00:00:00Z' WHERE id = 1");
    assert_eq!(m.ok(&["audit", "next", "comp-a"]), "security");
    m.exec("UPDATE audits SET ended_at = '2026-01-01T00:00:00Z'");
    m.exec("UPDATE audits SET ended_at = '2026-01-02T00:00:00Z' WHERE id = 1");
    assert_eq!(m.ok(&["audit", "next", "comp-a"]), "error-handling");
    let o = m.run(&["audit", "end", &a1, "done", "x"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (1, "millwright: no running audit 1")
    );
    assert_eq!(m.code(&["audit", "end", "9", "finished"]), 64);
    let list = m.ok(&["audit", "list", "comp-a"]);
    assert_eq!(list.lines().count(), 6, "{list}");
    assert!(list.lines().all(|l| l.ends_with(" | 0 running")), "{list}");
    assert!(
        list.contains("comp-a | security | 2026-01-02T00:00:00Z | abc123 backlog#3 | 0 running"),
        "{list}"
    );
    assert!(list.contains("comp-a | error-handling | 2026-01-01T00:00:00Z | abc123  | 0 running"));
    assert_eq!(
        m.ok_as(&F2, &[], &["audit", "next", "comp-a"]),
        "error-handling"
    );
    assert_eq!(m.ok_as(&F3, &[], &["audit", "list"]), "");
    for l in [
        "security",
        "error-handling",
        "type-safety",
        "performance",
        "architecture",
        "simplicity",
    ] {
        m.ok(&["audit", "start", "comp-b", l, "r1"]);
    }
    let o = m.run(&["audit", "next", "comp-b"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (1, "millwright: every lens of comp-b is running")
    );
    assert_eq!(m.code(&["audit", "next"]), 64);
}

/// 1.x's patrol lock is gone: `patrol` is no lens, and a repository is no
/// target.
#[test]
fn a_patrol_is_no_lens_and_a_repository_no_target() {
    let m = Mem::new();
    let o = m.run(&["audit", "start", "o/tools", "patrol", "d"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (64, "millwright: not a target: o/tools")
    );
    let o = m.run(&["audit", "start", "comp-a", "patrol", "d"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (
            64,
            "millwright: not a lens: patrol (security error-handling type-safety performance \
             architecture simplicity)"
        )
    );
    assert_eq!(m.code(&["audit", "list", "o/tools"]), 64);
}

/// A 1.x patrol row is kept, but `audit list` leaves it out, and `audit end
/// <id> abandoned` ends one 1.x left running.
#[test]
fn a_1x_patrol_row_stays_out_of_the_list_and_can_be_abandoned() {
    let m = Mem::new();
    m.ok(&["audit", "start", "comp-a", "security", "r1"]);
    m.sql()
        .execute("INSERT INTO audits (at, industry, factory, target, lens, rev) VALUES ('t', 'i1', 'f1', 'o/r', 'patrol', 'd')", [])
        .expect("the audits table takes a patrol");
    let list = m.ok(&["audit", "list"]);
    assert!(list.starts_with("comp-a | security | never"), "{list}");
    assert!(!list.contains("patrol"), "{list}");
    let id = m.one("SELECT id FROM audits WHERE lens = 'patrol'");
    m.ok(&["audit", "end", &id, "abandoned"]);
    assert_eq!(
        m.one("SELECT status FROM audits WHERE lens = 'patrol'"),
        "abandoned"
    );
    assert!(!m.ok(&["audit", "list"]).contains("patrol"));
}

#[test]
fn triage_rows_are_applied_ended_and_counted() {
    let m = Mem::new();
    let t1 = m.ok(&[
        "triage",
        "add",
        "5",
        "split",
        "loop",
        "2026-10-27T09:00:00Z",
        "tehas ticket A",
    ]);
    assert_eq!(t1, "1");
    m.ok(&[
        "triage",
        "add",
        "6",
        "other-team",
        "millwright",
        "2026-10-27T10:00:00Z",
        "a ticket",
    ]);
    let t3 = m.ok(&[
        "triage",
        "add",
        "7",
        "fixed",
        "millwright",
        "2026-10-27T11:00:00Z",
        "private",
        "security",
    ]);
    for bad in [
        &[
            "triage",
            "add",
            "8",
            "maybe",
            "loop",
            "2026-10-27T09:00:00Z",
            "x",
        ][..],
        &[
            "triage",
            "add",
            "8",
            "fixed",
            "robot",
            "2026-10-27T09:00:00Z",
            "x",
        ],
        &["triage", "add", "8", "fixed", "loop", "yesterday", "x"],
        &[
            "triage",
            "add",
            "8",
            "fixed",
            "loop",
            "2026-10-27T09:00:00Z",
        ],
        &["triage", "outcome", "2", "lost"],
        &["triage", "apply", "x"],
    ] {
        assert_eq!(m.code(bad), 64, "{bad:?}");
    }
    assert_eq!(
        m.one(&format!("SELECT security FROM triage WHERE id = {t3}")),
        "1"
    );
    assert_eq!(
        m.ok(&["triage", "open"]),
        "#1 backlog#5 split - planned tehas ticket A
#2 backlog#6 other-team - planned a ticket
#3 backlog#7 fixed - planned private"
    );
    m.ok(&["triage", "apply", &t1, "tehas#930"]);
    assert!(
        m.ok(&["triage", "open"])
            .starts_with("#1 backlog#5 split tehas#930 applied tehas ticket A\n")
    );
    m.ok(&["triage", "outcome", &t1, "shipped", "PR 933"]);
    assert!(!m.ok(&["triage", "open"]).contains("backlog#5 "));
    assert_eq!(m.ok_as(&F2, &[], &["triage", "open"]), "");
    let o = m.run_as(&F2, &[], &["triage", "apply", "2"]);
    assert_eq!(
        (o.code, o.stderr.trim()),
        (1, "millwright: no triage row 2 for f2")
    );
    assert_eq!(
        m.run_as(&F2, &[], &["triage", "outcome", "2", "dropped"])
            .code,
        1
    );
    // Hours as whole numbers, so the totals read the same every run.
    m.exec(
        "UPDATE triage SET at = '2026-10-27T12:00:00Z', filed_at = '2026-10-27T09:00:00Z';
         UPDATE triage SET applied_at = '2026-10-27T13:30:00Z' WHERE id = 1;",
    );
    assert_eq!(
        m.ok(&["triage", "stats"]),
        "== verdicts
fixed       1       
other-team  1       
split       1       
== sources: items, became a ticket, shipped
millwright  2         0                        0                                    
loop        1         1                        1                                    
== totals
items                      3
security items             1
became a ticket            1
shipped                    1
open                       2
hours filed to triaged     3.0
hours triaged to applied   1.5"
    );
    assert_eq!(
        m.ok_as(&F2, &[], &["triage", "stats"]),
        "== verdicts
== sources: items, became a ticket, shipped
== totals
items                      0
security items             0
became a ticket            0
shipped                    0
open                       0
hours filed to triaged     -
hours triaged to applied   -"
    );
}

#[test]
fn stats_count_outcomes_per_signal_trait_and_skills_commit() {
    let m = Mem::new();
    let sk = |c: &str, args: &[&str]| m.ok_with(&[("MW_SKILLS_COMMIT", c)], args);
    let a = "aaaaaaaaaaaaaaaa";
    let id = sk(a, &["case", "add", "1", "cap-a", "cause", "action"]);
    sk(a, &["case", "outcome", &id, "shipped"]);
    sk(a, &["case", "add", "1", "cap-a", "cause", "action"]);
    sk(
        "bbbbbbbbbbbbbbbb",
        &["case", "add", "3", "cap-b", "cause", "action"],
    );
    let id = m.ok_as(&F2, &[], &["case", "add", "4", "cap-b", "cause", "action"]);
    m.ok_as(&F2, &[], &["case", "outcome", &id, "parked-again"]);
    assert_eq!(
        m.ok(&["stats"]),
        "== outcomes per signal, this factory
signal  cases  shipped  again  pending
------  -----  -------  -----  -------
cap-a   2      1        0      1      
cap-b   1      0        0      1      
== requeues per shipped issue, this factory
issue  cases  shipped
-----  -----  -------
1      2      1      "
    );
    assert_eq!(m.code(&["stats", "--by-day"]), 64);
    assert_eq!(
        m.ok(&["stats", "--by-trait"]),
        "== outcomes per trait, this industry
trait           cases  shipped  again  pending
--------------  -----  -------  -----  -------
lang=bash       4      1        1      2      
shape=platform  3      1        0      2      
lang=rust       1      0        1      0      
== per trait and signal, this industry
trait           signal  cases  shipped  again
--------------  ------  -----  -------  -----
lang=bash       cap-a   2      1        0    
lang=bash       cap-b   2      0        1    
shape=platform  cap-a   2      1        0    
lang=rust       cap-b   1      0        1    
shape=platform  cap-b   1      0        0    "
    );
    let out = m.ok(&["stats", "--by-skills"]);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "== outcomes per skills commit, this factory");
    assert_eq!(
        lines[1].split_whitespace().collect::<Vec<_>>(),
        [
            "commit_", "cases", "shipped", "again", "pending", "first", "last"
        ]
    );
    assert_eq!(
        lines[3].split_whitespace().take(5).collect::<Vec<_>>(),
        ["aaaaaaaaaa", "2", "1", "0", "1"]
    );
    assert_eq!(
        lines[4].split_whitespace().take(5).collect::<Vec<_>>(),
        ["bbbbbbbbbb", "1", "0", "0", "1"]
    );
    assert_eq!(lines.len(), 5, "no shifts with no chat store: {out}");
    let none = m.dir.join("none.db");
    let out = m.ok_with(
        &[("MW_CHAT_DB", none.to_str().unwrap())],
        &["stats", "--by-skills"],
    );
    assert!(!out.contains("shifts per"), "nor with a missing one");
    assert!(!none.exists(), "a missing store is not made");
    let chat = m.dir.join("chat.db");
    Connection::open(&chat)
        .unwrap()
        .execute_batch(&format!(
            "CREATE TABLE shifts (factory TEXT, started INTEGER, ended INTEGER, minutes INTEGER, skills TEXT);
             INSERT INTO shifts VALUES ('f1', 1, 2, 90, '{a}'), ('f1', 3, NULL, NULL, '{a}'),
               ('f1', 4, 5, 60, 'bbbbbbbbbbbbbbbb'), ('f2', 1, 2, 30, '{a}');"
        ))
        .unwrap();
    let out = m.ok_with(
        &[("MW_CHAT_DB", chat.to_str().unwrap())],
        &["stats", "--by-skills"],
    );
    let shifts = out
        .split("== shifts per skills commit, this factory\n")
        .nth(1)
        .unwrap();
    assert_eq!(
        shifts,
        "commit_     shifts  unended  hours
----------  ------  -------  -----
aaaaaaaaaa  2       1        1.5  
bbbbbbbbbb  1       0        1.0  "
    );
}

#[test]
fn widen_names_factory_lessons_that_held_elsewhere_and_the_shared_traits() {
    let m = Mem::new();
    m.ok(&["case", "add", "1", "cap-a", "c", "a"]);
    let c2 = m.ok_as(&F2, &[], &["case", "add", "2", "cap-a", "c", "a"]);
    let c3 = m.ok_as(&F3, &[], &["case", "add", "3", "cap-a", "c", "a"]);
    let l = m.ok(&["lesson", "add", "factory", "topic-w", "rule", "why"]);
    m.ok(&["lesson", "seen", &l, &c2]);
    m.ok(&["lesson", "seen", &l, &c3]);
    m.ok(&[
        "lesson",
        "add",
        "factory",
        "topic-alone",
        "rule",
        "why",
        "1",
    ]);
    assert_eq!(
        m.ok(&["widen"]),
        "== factory lessons seen in another factory (lesson | from | also | cases | shared traits)
#1 topic-w | i1/f1 | i1/f2 | cases 2 | shared: lang=bash
#1 topic-w | i1/f1 | i2/f3 | cases 3 | shared: none"
    );
}

#[test]
fn a_bad_command_prints_the_usage_of_every_command() {
    let m = Mem::new();
    for args in [&["nosuch"][..], &[], &["ask", "nosuch"], &["stats", "x"]] {
        let o = m.run(args);
        assert_eq!(o.code, 64, "{args:?}");
        assert!(o.stderr.contains("\n  lesson keep <id>"), "{}", o.stderr);
        assert!(o.stderr.contains("\n  export [min-seen]"), "{}", o.stderr);
    }
}

/// What `case open`, `ask open` and `audit list` say under the default bound
/// when they leave rows out.
fn trailer(left: usize, command: &str, about: &str) -> String {
    format!(
        "({left} more not shown{about}; `mw-mem {command} --all` prints every row whole, `--limit <n>` the newest n)"
    )
}

#[test]
fn case_open_prints_the_newest_twenty_cut_and_says_how_many_more() {
    let m = Mem::new();
    let long = format!("{}\nsecond line", "a".repeat(200));
    m.ok(&["init"]);
    m.exec(&format!(
        "INSERT INTO cases (at, industry, factory, issue, signal, cause, action)
         VALUES ('2026-01-01T00:00:00Z', 'i1', 'f1', 1, 'cap', 'c', '{long}')"
    ));
    for i in 2..=25 {
        m.ok(&["case", "add", &i.to_string(), "cap", "c", "a"]);
    }
    m.exec("UPDATE cases SET action = (SELECT action FROM cases WHERE id = 1) WHERE id = 25");
    let open = m.ok(&["case", "open"]);
    let lines: Vec<&str> = open.lines().collect();
    assert_eq!(lines.len(), 2 + 20 + 1, "{open}");
    assert!(lines[2].starts_with("6 "), "the newest twenty: {open}");
    assert!(lines[21].starts_with("25 "), "{open}");
    let cut = format!("{}…", "a".repeat(120));
    assert!(lines[21].ends_with(&cut), "{:?}", lines[21]);
    assert!(!open.contains("second line"));
    assert_eq!(lines[22], trailer(5, "case open", ""));

    let all = m.ok(&["case", "open", "--all"]);
    assert_eq!(
        all.lines().count(),
        2 + 25 + 2,
        "both long cells keep their second line"
    );
    assert!(all.contains(&"a".repeat(200)) && all.contains("second line"));
    assert!(!all.contains("more not shown"));
    let three = m.ok(&["case", "open", "--limit", "3"]);
    assert_eq!(three.lines().count(), 2 + 3 + 1, "{three}");
    assert!(three.ends_with(&trailer(22, "case open", "")), "{three}");
    assert_eq!(m.code(&["case", "open", "--limit"]), 64);
    assert_eq!(
        m.ok_as(&F2, &[], &["case", "open"]),
        "",
        "another factory's cases are its own"
    );
}

#[test]
fn ask_open_prints_the_newest_twenty_and_names_the_issues_of_the_rest() {
    let m = Mem::new();
    for i in 1..=23 {
        m.ok(&["ask", "add", &(100 + i).to_string(), "Which?", "A | B"]);
    }
    let long = "q".repeat(300);
    m.exec(&format!(
        "UPDATE asks SET question = '{long}' WHERE id = 23"
    ));
    let open = m.ok(&["ask", "open"]);
    let lines: Vec<&str> = open.lines().collect();
    assert_eq!(lines.len(), 21, "{open}");
    let rows: Vec<Vec<&str>> = lines[..20]
        .iter()
        .map(|l| l.split('\t').collect())
        .collect();
    assert!(
        rows.iter().all(|r| r.len() == 5),
        "still a row the workshop reads"
    );
    assert_eq!(rows[0][0], "4", "the newest twenty, oldest first");
    assert_eq!(rows[19][3], format!("{}…", "q".repeat(120)));
    assert_eq!(
        lines[20],
        trailer(3, "ask open", ", holding #101 #102 #103")
    );

    let all = m.ok(&["ask", "open", "--all"]);
    assert_eq!(all.lines().count(), 23);
    assert!(all.contains(&long));
    assert_eq!(m.ok(&["ask", "open", "--limit", "23"]).lines().count(), 23);
    assert_eq!(
        m.ok(&["ask", "stale"]),
        "",
        "stale is not bounded, nor is it changed"
    );
}

#[test]
fn audit_list_keeps_the_rows_run_most_lately() {
    let m = Mem::new();
    let lenses = [
        "security",
        "error-handling",
        "type-safety",
        "performance",
        "architecture",
        "simplicity",
    ];
    for t in ["comp-a", "comp-b", "comp-c", "comp-d"] {
        for l in lenses {
            let id = m.ok(&["audit", "start", t, l, "r1"]);
            m.ok(&["audit", "end", &id, "done", "backlog#1"]);
        }
    }
    // comp-a ran first, long ago; comp-d's security last.
    m.exec("UPDATE audits SET ended_at = '2026-01-01T00:00:00Z', at = '2026-01-01T00:00:00Z'");
    m.exec(
        "UPDATE audits SET ended_at = '2026-02-01T00:00:00Z' WHERE target != 'comp-a';
         UPDATE audits SET ended_at = '2026-03-01T00:00:00Z' WHERE target = 'comp-d' AND lens = 'security'",
    );
    let long = format!("r2 {}", "backlog#9 ".repeat(30));
    m.exec(&format!(
        "UPDATE audits SET rev = 'r2', findings = '{}' WHERE target = 'comp-d' AND lens = 'security'",
        long.trim_start_matches("r2 ")
    ));
    let list = m.ok(&["audit", "list"]);
    let lines: Vec<&str> = list.lines().collect();
    assert_eq!(lines.len(), 21, "{list}");
    assert_eq!(
        lines[..20]
            .iter()
            .filter(|l| l.starts_with("comp-a "))
            .count(),
        2,
        "four of the oldest are left out: {list}"
    );
    assert!(
        lines[2].starts_with("comp-b | architecture"),
        "target and lens order: {list}"
    );
    let d = lines
        .iter()
        .find(|l| l.starts_with("comp-d | security"))
        .unwrap();
    assert!(d.ends_with("… | 0 running"), "{d}");
    assert!(d.chars().count() < 120 + 60, "{d}");
    assert_eq!(lines[20], trailer(4, "audit list", ""));

    let all = m.ok(&["audit", "list", "--all"]);
    assert_eq!(all.lines().count(), 24);
    assert!(all.contains(long.trim_end()));
    assert_eq!(
        m.ok(&["audit", "list", "comp-a"]).lines().count(),
        6,
        "a target's list is whole"
    );
    assert_eq!(
        m.ok(&["audit", "list", "comp-a", "--limit", "2"])
            .lines()
            .count(),
        3
    );
}

/// Rows of this factory stamped with another industry's name are not an
/// empty read (#1346): the reads a pass acts on print what they read, then
/// say how many they could not, and exit 1.
#[test]
fn rows_under_another_industry_name_are_unread_not_empty() {
    let m = Mem::new();
    let mine = m.ok(&["case", "add", "12", "cap", "c", "a"]);
    let stray = m.ok(&["case", "add", "13", "cap", "c", "a"]);
    let ask = m.ok(&["ask", "add", "14", "Which way?"]);
    let hold = m.ok(&["hold", "add", "issues:15", "owner", "merged", "wait"]);
    // Another factory's rows under another name are none of this one's.
    let theirs = m.run_as(&F2, &[], &["case", "add", "16", "cap", "c", "a"]);
    assert_eq!(theirs.code, 0, "{}", theirs.stderr);
    let db = m.sql();
    db.execute(
        &format!("UPDATE cases SET industry = 'old' WHERE id = {stray}"),
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE cases SET industry = 'other' WHERE factory = 'f2'",
        [],
    )
    .unwrap();
    db.execute(
        &format!("UPDATE asks SET industry = 'old' WHERE id = {ask}"),
        [],
    )
    .unwrap();
    db.execute(
        &format!("UPDATE holds SET industry = 'old' WHERE id = {hold}"),
        [],
    )
    .unwrap();
    drop(db);

    let open = m.run(&["case", "open"]);
    assert_eq!(open.code, 1, "{}", open.stderr);
    assert!(open.stdout.contains(&format!("{mine} ")), "{}", open.stdout);
    assert!(
        open.stdout
            .ends_with("unread 1 rows under another industry name\n"),
        "{}",
        open.stdout
    );
    assert!(
        open.stderr.contains("1 pending cases of factory f1")
            && open.stderr.contains("(old 1)")
            && open.stderr.contains("MW_INDUSTRY=i1")
            && open.stderr.contains("mw-mem adopt <name>"),
        "{}",
        open.stderr
    );
    for args in [
        &["ask", "open"][..],
        &["ask", "stale"],
        &["hold", "list"],
        &["hold", "free", "15"],
    ] {
        let o = m.run(args);
        assert_eq!(o.code, 1, "{args:?}: {}", o.stderr);
        assert!(o.stdout.contains("unread 1 rows"), "{args:?}: {}", o.stdout);
    }
    // F2's own read sees its row under `other` the same way, and F1's
    // `adopt` leaves it alone.
    assert_eq!(m.run_as(&F2, &[], &["case", "open"]).code, 1);

    assert_eq!(m.code(&["adopt", "i1"]), 64, "the settings' own name");
    assert_eq!(m.code(&["adopt", "Old"]), 64, "not a name");
    assert_eq!(m.code(&["adopt"]), 64);
    assert_eq!(
        m.ok(&["adopt", "old"]),
        "adopted 1 cases\nadopted 1 asks\nadopted 1 holds"
    );
    assert_eq!(m.code(&["adopt", "old"]), 1, "nothing left under it");
    let open = m.ok(&["case", "open"]);
    assert!(open.contains(&format!("{stray} ")), "{open}");
    assert!(!open.contains("unread"), "{open}");
    assert!(m.ok(&["ask", "open"]).contains("Which way?"));
    assert_eq!(
        m.run(&["hold", "free", "15"]).code,
        2,
        "the hold holds again"
    );
    assert_eq!(
        m.one("SELECT count(*) FROM cases WHERE industry = 'other'"),
        "1",
        "another factory's row is not moved"
    );
}

// --- What industry 1.0.0 left on disk ----------------------------------------

/// The tables, indexes and row counts of a memory, to show that `init` on
/// one 1.0.0 left changes nothing in it.
fn shape(m: &Mem) -> String {
    let tables = m.one(
        "SELECT group_concat(name || '=' || coalesce(sql, ''), ';')
         FROM (SELECT name, sql FROM sqlite_master ORDER BY name)",
    );
    let rows = m.one(
        "SELECT (SELECT count(*) FROM cases) || '|' || (SELECT count(*) FROM lessons)
        || '|' || (SELECT count(*) FROM lesson_cases) || '|' || (SELECT count(*) FROM actions)
        || '|' || (SELECT count(*) FROM observations) || '|' || (SELECT count(*) FROM audits)
        || '|' || (SELECT count(*) FROM asks) || '|' || (SELECT count(*) FROM holds)
        || '|' || (SELECT count(*) FROM triage)",
    );
    format!("{tables} {rows}")
}

/// A memory made from `sql`, a dump of what industry v1.0.0 left on disk,
/// made by running that code in a checkout of the tag.
fn left_by_1_0_0(sql: &str) -> Mem {
    let m = Mem::new();
    m.sql().execute_batch(sql).unwrap();
    m
}

/// What a memory takes that only one of 1.0 can: a lesson by trait, a
/// patrol's lock, and the skills commit on a case and an action.
fn takes_what_1_0_added(m: &Mem) {
    m.ok(&["lesson", "add", "trait:lang=bash", "topic-n", "r", "w"]);
    m.sql()
        .execute("INSERT INTO audits (at, industry, factory, target, lens, rev) VALUES ('t', 'i1', 'f1', 'o/r', 'patrol', 'd')", [])
        .expect("the audits table takes a patrol");
    m.ok_with(
        &[("MW_SKILLS_COMMIT", "c1")],
        &["case", "add", "9", "cap-s", "cause", "action"],
    );
    assert_eq!(m.one("SELECT skills FROM cases WHERE issue = 9"), "c1");
    m.ok_with(&[("MW_SKILLS_COMMIT", "c1")], &["act", "9", "label", "x"]);
    assert_eq!(m.one("SELECT skills FROM actions WHERE issue = 9"), "c1");
    m.ok(&["lesson", "stale", "1"]);
    m.ok(&["ask", "stale"]);
}

/// Industry 2.0 updates from 1.0.x: a memory v1.0.0 made opens under 2.0
/// as it is, keeps its rows and takes what 1.0 added.
#[test]
fn a_memory_as_1_0_0_made_it_opens_and_keeps_its_rows() {
    let m = left_by_1_0_0(include_str!("../fixtures/mem-1.0.0-new.sql"));
    let before = shape(&m);
    m.ok(&["init"]);
    assert_eq!(shape(&m), before, "nothing to add and nothing changed");
    assert_eq!(
        m.one("SELECT topic || '|' || rule || '|' || why FROM lessons"),
        "t|r|w"
    );
    assert_eq!(m.one("SELECT issue || '|' || signal FROM cases"), "8|cap-s");
    takes_what_1_0_added(&m);
}

/// And the oldest memory, which v1.0.0 brought up to date when it opened
/// it: every row is there, the lesson with its id, count and case.
#[test]
fn a_memory_1_0_0_brought_up_to_date_opens_and_keeps_every_row() {
    let m = left_by_1_0_0(include_str!("../fixtures/mem-1.0.0-grown.sql"));
    let before = shape(&m);
    m.ok(&["init"]);
    assert_eq!(shape(&m), before, "nothing to add and nothing changed");
    assert!(before.ends_with(" 1|1|1|1|1|1|1|0|0"), "{before}");
    assert_eq!(
        m.one("SELECT l.id || '|' || l.seen || '|' || lc.case_id FROM lessons l JOIN lesson_cases lc ON lc.lesson = l.id"),
        "1|3|1",
        "the lesson keeps its id, count and case"
    );
    assert!(m.ok(&["recall", "cap-o"]).contains("topic-o"));
    takes_what_1_0_added(&m);
    assert_eq!(
        m.one("SELECT skills FROM cases WHERE issue = 7"),
        "",
        "a row from before has no commit"
    );
}
