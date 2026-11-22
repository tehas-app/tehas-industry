//! The scoring pass with the factory API, GitHub and both models as fakes:
//! what it reads of a queued cycle, which rubrics it scores, and what it
//! leaves queued.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use engineer::decide::Pull;
use engineer::finder::Target;
use engineer::record::{Pr, PrFile};
use engineer::scoring::{self, CycleApi, Factory, Models, PullApi};
use engineer::store::Store;
use factory_api::mcp::SessionDetail;
use model_client::{Prompt, Reply};
use rubrics::RubricSet;
use serde_json::{Value, json};
use testing::TestDir;

const NOW: i64 = 1_800_000_000;

/// A model that answers every question with what its schema first allows,
/// each costing `cost` tokens, and counts the questions. `down` makes it
/// answer none.
struct AutoModel {
    name: &'static str,
    cost: u64,
    down: bool,
    asked: RefCell<Vec<String>>,
}

impl AutoModel {
    fn new(name: &'static str) -> AutoModel {
        AutoModel {
            name,
            cost: 100,
            down: false,
            asked: RefCell::new(Vec::new()),
        }
    }
}

impl Prompt for AutoModel {
    fn name(&self) -> &str {
        self.name
    }

    async fn ask(&self, ask: &str, schema: Option<&Value>) -> Result<Reply, String> {
        self.asked.borrow_mut().push(ask.to_owned());
        if self.down {
            return Err("the gateway: connection refused".to_owned());
        }
        let p = &schema.unwrap()["properties"];
        let answer = match p["label"]["enum"].as_array() {
            Some(labels) => json!({"label": labels[0], "evidence": [{
                "pointer": p["evidence"]["items"]["properties"]["pointer"]["enum"][0],
                "sentence": "It shows it."}]}),
            None => {
                json!({"verdicts": vec!["supported"; p["verdicts"]["minItems"].as_u64().unwrap() as usize]})
            }
        };
        Ok(Reply {
            text: answer.to_string(),
            tokens: self.cost,
        })
    }
}

/// A factory whose sessions are given by id; `down` answers nothing and
/// `no_log` refuses every log.
#[derive(Default)]
struct FakeFactory {
    sessions: HashMap<String, SessionDetail>,
    down: bool,
    no_log: bool,
    logs: RefCell<Vec<(String, String, usize)>>,
}

impl CycleApi for FakeFactory {
    async fn session(&self, id: &str) -> Result<SessionDetail, String> {
        if self.down {
            return Err("connection refused".to_owned());
        }
        self.sessions
            .get(id)
            .cloned()
            .ok_or(format!("no session {id}"))
    }

    async fn log_tail(&self, id: &str, word: &str, bytes: usize) -> Result<String, String> {
        self.logs
            .borrow_mut()
            .push((id.to_owned(), word.to_owned(), bytes));
        if self.no_log {
            return Err("factory_log: the log is over 16 MiB".to_owned());
        }
        Ok("cargo test\n12 passed\n".to_owned())
    }
}

struct FakeGithub;

impl PullApi for FakeGithub {
    async fn pull(&self, repo: &str, number: u64) -> Result<Pr, String> {
        Ok(Pr {
            title: format!("{repo} #{number}"),
            body: "Adds the export button.".to_owned(),
            files: vec![PrFile {
                path: "src/export.rs".to_owned(),
                additions: 10,
                deletions: 1,
            }],
            changed_files: 1,
            comments: Vec::new(),
        })
    }
}

/// GitHub where one pull request never reads, and counts the asks for it.
struct OneBroken {
    pr: u64,
    asked: RefCell<usize>,
}

impl PullApi for OneBroken {
    async fn pull(&self, repo: &str, number: u64) -> Result<Pr, String> {
        if number == self.pr {
            *self.asked.borrow_mut() += 1;
            return Err("GitHub answered 422 to the files of pull request".to_owned());
        }
        FakeGithub.pull(repo, number).await
    }
}

fn target(name: &str) -> Target {
    Target {
        name: name.to_owned(),
        repo: format!("acme/{name}"),
        login: None,
    }
}

fn session(id: &str, logs: bool) -> SessionDetail {
    serde_json::from_value(
        json!({"id": id, "issue": 5, "outcome": "pr", "seconds": 600,
           "tehasVersion": "v0.25.6",
           "roles": [{"role": "developer", "input": 900, "output": 100}],
           "logs": if logs { json!([{"file": "console", "bytes": 30}]) } else { json!([]) }}),
    )
    .unwrap()
}

/// A store with a cycle of `factory` queued as pull request `pr`, merged
/// `ago` seconds before [`NOW`].
fn queue(s: &mut Store, factory: &str, pr: u64, ago: i64, session: &str) {
    let pull = Pull {
        number: pr,
        url: format!("https://github.com/acme/{factory}/pull/{pr}"),
        head: "tehas/issue-5".to_owned(),
        author: "tehas-bot[bot]".to_owned(),
        merged_at: NOW - ago,
    };
    let cursor = s.cursor(factory).unwrap().unwrap_or(0).max(NOW - ago);
    s.record_read(factory, &[(pull, 5)], cursor, NOW - ago)
        .unwrap();
    s.queue(factory, pr, session).unwrap();
}

fn shipped() -> RubricSet {
    scoring::shipped().unwrap()
}

#[test]
fn the_shipped_rubrics_are_the_folder() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/industrial-engineer/rubrics");
    let folder =
        RubricSet::from_files(testing::read_files(&dir, rubrics::is_rubric_file).unwrap()).unwrap();
    assert_eq!(&shipped(), &folder);
    assert_eq!(scoring::rubric_commit(), format!("v{}", scoring::RELEASE));
}

#[tokio::test(flavor = "current_thread")]
async fn a_queued_cycle_is_read_and_scored_against_every_rubric() {
    let dir = TestDir::new("engineer-scoring-one");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    queue(&mut s, "web", 9, 600, "work-5-1");
    let api = FakeFactory {
        sessions: HashMap::from([("work-5-1".to_owned(), session("work-5-1", true))]),
        ..FakeFactory::default()
    };
    let t = target("web");
    let traits = vec!["lang=rust".to_owned()];
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let set = shipped();
    let rep = scoring::pass(
        &mut s,
        &FakeGithub,
        &factories,
        &models,
        &set,
        1_000_000,
        NOW,
    )
    .await
    .unwrap();
    assert_eq!(rep.scored, 1);
    assert!(rep.failed.is_empty() && rep.stopped.is_none() && rep.held.is_none());
    assert_eq!(
        api.logs.borrow().as_slice(),
        [("work-5-1".to_owned(), "console".to_owned(), 32 * 1024)]
    );
    let scores = s.scores("web", 9).unwrap();
    let names: Vec<&str> = scores.iter().map(|x| x.rubric.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    for x in &scores {
        assert_eq!(x.rubric_commit, scoring::rubric_commit());
        assert_eq!(x.state, "checked");
    }
    assert_eq!(s.cycle("web", 9).unwrap().unwrap().state, "scored");
    // The record holds the pull request, the steps' and roles' lines and
    // the log.
    let ask = &scorer.asked.borrow()[0];
    assert!(ask.contains("[pr.title]\nacme/web #9"), "{ask}");
    assert!(ask.contains("[pr.files]\nsrc/export.rs +10 -1"), "{ask}");
    assert!(ask.contains("[log.1]\ncargo test\n12 passed"), "{ask}");
    assert!(
        ask.contains("[role.1]\ndeveloper, 900 input tokens, 100 output tokens"),
        "{ask}"
    );
    assert_eq!(s.spent(engineer::decide::utc_day(NOW)).unwrap(), 600);
}

#[tokio::test(flavor = "current_thread")]
async fn a_factory_down_waits_and_the_others_go_on() {
    let dir = TestDir::new("engineer-scoring-down");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    // The older cycle is the down factory's, so it would be picked first.
    // Its session started an hour before the merge, well in the window.
    let recent = format!("work-5-{}", NOW - 4500);
    queue(&mut s, "down", 3, 900, &recent);
    queue(&mut s, "web", 9, 600, "work-5-2");
    let gone = FakeFactory {
        down: true,
        ..FakeFactory::default()
    };
    let up = FakeFactory {
        sessions: HashMap::from([("work-5-2".to_owned(), session("work-5-2", false))]),
        ..FakeFactory::default()
    };
    let (td, tw) = (target("down"), target("web"));
    let traits = Vec::new();
    let factories = [
        Factory {
            target: &td,
            traits: &traits,
            api: &gone,
        },
        Factory {
            target: &tw,
            traits: &traits,
            api: &up,
        },
    ];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let set = shipped();
    let rep = scoring::pass(
        &mut s,
        &FakeGithub,
        &factories,
        &models,
        &set,
        1_000_000,
        NOW,
    )
    .await
    .unwrap();
    assert_eq!(rep.scored, 1);
    assert_eq!(rep.failed.len(), 1);
    assert!(rep.failed[0].starts_with("down #3: "), "{:?}", rep.failed);
    assert_eq!(s.cycle("down", 3).unwrap().unwrap().state, "queued");
    assert_eq!(s.cycle("web", 9).unwrap().unwrap().state, "scored");
    // A session with no console left is scored without one.
    assert!(up.logs.borrow().is_empty());
    assert!(!scorer.asked.borrow()[0].contains("[log."));
}

#[tokio::test(flavor = "current_thread")]
async fn a_model_down_stops_the_pass_and_writes_nothing() {
    let dir = TestDir::new("engineer-scoring-model-down");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    queue(&mut s, "web", 9, 900, "work-5-1");
    queue(&mut s, "web", 10, 600, "work-5-1");
    let api = FakeFactory {
        sessions: HashMap::from([("work-5-1".to_owned(), session("work-5-1", false))]),
        ..FakeFactory::default()
    };
    let t = target("web");
    let traits = Vec::new();
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let mut scorer = AutoModel::new("arex-2");
    scorer.down = true;
    let checker = AutoModel::new("checker-1");
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let set = shipped();
    let rep = scoring::pass(
        &mut s,
        &FakeGithub,
        &factories,
        &models,
        &set,
        1_000_000,
        NOW,
    )
    .await
    .unwrap();
    assert_eq!(rep.scored, 0);
    assert!(
        rep.stopped
            .as_deref()
            .unwrap()
            .contains("connection refused"),
        "{rep:?}"
    );
    // Asked once: the second cycle is not tried against a gateway that is down.
    assert_eq!(scorer.asked.borrow().len(), 1);
    assert!(checker.asked.borrow().is_empty());
    for pr in [9, 10] {
        assert_eq!(s.cycle("web", pr).unwrap().unwrap().state, "queued");
        assert!(s.scores("web", pr).unwrap().is_empty());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn at_the_day_limit_the_rest_stay_queued() {
    let dir = TestDir::new("engineer-scoring-limit");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    queue(&mut s, "web", 9, 900, "work-5-1");
    queue(&mut s, "web", 10, 600, "work-5-1");
    let api = FakeFactory {
        sessions: HashMap::from([("work-5-1".to_owned(), session("work-5-1", false))]),
        ..FakeFactory::default()
    };
    let t = target("web");
    let traits = Vec::new();
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let set = shipped();
    // One cycle costs 600 tokens; the limit is spent after it.
    let rep = scoring::pass(&mut s, &FakeGithub, &factories, &models, &set, 500, NOW)
        .await
        .unwrap();
    assert_eq!(rep.scored, 1);
    assert_eq!(rep.held.as_deref(), Some("the day's token limit is spent"));
    assert_eq!(s.cycle("web", 9).unwrap().unwrap().state, "scored");
    assert_eq!(s.cycle("web", 10).unwrap().unwrap().state, "queued");
}

#[tokio::test(flavor = "current_thread")]
async fn a_cycle_no_rubric_applies_to_is_unscored() {
    let dir = TestDir::new("engineer-scoring-no-rubric");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    queue(&mut s, "web", 9, 600, "work-5-1");
    let only_ui = rubrics::parse(
        "---\nname: Screens\ndescription: \"Whether the screens were checked.\"\n\
         traits: [\"ui=yes\"]\npass: 1\nlabels:\n  - value: \"yes\"\n    description: \"Checked.\"\n    score: 1\n\
         \x20 - value: \"no\"\n    description: \"Not checked.\"\n    score: 0\n\
         ---\n**Rubric**\n\nWhether.\n\n**Reason**\n\nWhich.\n",
    )
    .unwrap();
    let set = RubricSet::new(vec![("screens.md".to_owned(), only_ui)]).unwrap();
    let api = FakeFactory::default();
    let t = target("web");
    let traits = vec!["lang=rust".to_owned()];
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let rep = scoring::pass(
        &mut s,
        &FakeGithub,
        &factories,
        &models,
        &set,
        1_000_000,
        NOW,
    )
    .await
    .unwrap();
    assert_eq!((rep.scored, rep.unscored), (0, 1));
    let c = s.cycle("web", 9).unwrap().unwrap();
    assert_eq!(c.state, "unscored");
    assert_eq!(c.reason.as_deref(), Some(scoring::NO_RUBRIC));
    assert!(scorer.asked.borrow().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_cycle_that_never_reads_does_not_hold_back_newer_ones() {
    let dir = TestDir::new("engineer-scoring-one-broken");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    // The broken cycle is the oldest, so it is picked first on every pass.
    queue(&mut s, "web", 3, 900, "work-5-1");
    queue(&mut s, "web", 9, 600, "work-5-1");
    let api = FakeFactory {
        sessions: HashMap::from([("work-5-1".to_owned(), session("work-5-1", false))]),
        ..FakeFactory::default()
    };
    let t = target("web");
    let traits = Vec::new();
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let github = OneBroken {
        pr: 3,
        asked: RefCell::new(0),
    };
    let set = shipped();
    let rep = scoring::pass(&mut s, &github, &factories, &models, &set, 1_000_000, NOW)
        .await
        .unwrap();
    assert_eq!(rep.scored, 1);
    assert_eq!(rep.failed.len(), 1);
    assert!(
        rep.failed[0].starts_with("web #3: GitHub: "),
        "{:?}",
        rep.failed
    );
    assert_eq!(s.cycle("web", 3).unwrap().unwrap().state, "queued");
    assert_eq!(s.cycle("web", 9).unwrap().unwrap().state, "scored");
    // Asked once in the pass, and once again in the next.
    assert_eq!(*github.asked.borrow(), 1);
    queue(&mut s, "web", 10, 300, "work-5-1");
    let rep = scoring::pass(&mut s, &github, &factories, &models, &set, 1_000_000, NOW)
        .await
        .unwrap();
    assert_eq!((rep.scored, rep.failed.len()), (1, 1));
    assert_eq!(*github.asked.borrow(), 2);
    assert_eq!(s.cycle("web", 10).unwrap().unwrap().state, "scored");
}

#[tokio::test(flavor = "current_thread")]
async fn a_console_that_cannot_be_read_is_left_out() {
    let dir = TestDir::new("engineer-scoring-no-log");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    queue(&mut s, "web", 9, 600, "work-5-1");
    let api = FakeFactory {
        sessions: HashMap::from([("work-5-1".to_owned(), session("work-5-1", true))]),
        no_log: true,
        ..FakeFactory::default()
    };
    let t = target("web");
    let traits = Vec::new();
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let set = shipped();
    let rep = scoring::pass(
        &mut s,
        &FakeGithub,
        &factories,
        &models,
        &set,
        1_000_000,
        NOW,
    )
    .await
    .unwrap();
    assert_eq!(rep.scored, 1);
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(rep.no_log.len(), 1);
    assert!(
        rep.no_log[0].starts_with("web #9: factory_log"),
        "{:?}",
        rep.no_log
    );
    assert_eq!(s.cycle("web", 9).unwrap().unwrap().state, "scored");
    assert!(!scorer.asked.borrow()[0].contains("[log."));
}

#[tokio::test(flavor = "current_thread")]
async fn a_session_past_the_window_is_unscored_and_the_factory_goes_on() {
    let dir = TestDir::new("engineer-scoring-aged-out");
    let mut s = Store::open(&dir.join("engineer.db")).unwrap();
    // The oldest cycle's session started 31 days ago, so tehas no longer
    // gives it, and it is picked first.
    let old = format!("work-5-{}", NOW - 31 * 86400);
    let new = format!("work-6-{}", NOW - 1200);
    queue(&mut s, "web", 3, 900, &old);
    queue(&mut s, "web", 9, 600, &new);
    let api = FakeFactory {
        sessions: HashMap::from([(new.clone(), session(&new, false))]),
        ..FakeFactory::default()
    };
    let t = target("web");
    let traits = Vec::new();
    let factories = [Factory {
        target: &t,
        traits: &traits,
        api: &api,
    }];
    let (scorer, checker) = (AutoModel::new("arex-2"), AutoModel::new("checker-1"));
    let models = Models {
        scorer: &scorer,
        checker: &checker,
    };
    let set = shipped();
    let rep = scoring::pass(
        &mut s,
        &FakeGithub,
        &factories,
        &models,
        &set,
        1_000_000,
        NOW,
    )
    .await
    .unwrap();
    assert_eq!((rep.scored, rep.unscored), (1, 1));
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    let gone = s.cycle("web", 3).unwrap().unwrap();
    assert_eq!(gone.state, "unscored");
    assert!(
        gone.reason
            .as_deref()
            .is_some_and(|r| r.contains("30-day window")),
        "{:?}",
        gone.reason
    );
    assert_eq!(s.cycle("web", 9).unwrap().unwrap().state, "scored");
}
