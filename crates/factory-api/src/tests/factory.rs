//! The factory handle: what each of its methods runs through the backend.
//! The arguments are the ones industry's callers built themselves before
//! the handle, word for word.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use crate::factory::{
    AnswerAsk, AnswerOutcome, Backend, Choice, Factory, OrderAsk, Output, QuestionOutcome,
    api_args, api_read_ok, drain_args, drain_wait_args, labels_args, limit_args, limit_clear_args,
    order_args, quote, state_pack_args, state_unpack_args, status_args, status_text_args,
    update_args, update_check_args, update_check_failed, update_pending_args, wake_args,
};
use crate::{
    ChatHost, HistoryLines, HostMessageLevel, HostMessageSet, LimitSet, OrderSet, Status,
    history_all, refresh_pr_args, start_args,
};

const COMMANDS: &str = include_str!("../../../../vendor/tehas/api/commands.txt");

/// Records each command and answers exit 0 with nothing printed.
#[derive(Default)]
struct Fake {
    ran: Mutex<Vec<(String, Vec<String>)>>,
}

impl Backend for Fake {
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        self.ran
            .lock()
            .unwrap()
            .push((factory.to_owned(), args.to_vec()));
        async {
            Ok(Output {
                status: Some(0),
                ..Output::default()
            })
        }
    }

    fn run_input(
        &self,
        factory: &str,
        args: &[String],
        _: &[u8],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        let out = self.input_too(factory, args);
        async { out }
    }
}

impl Fake {
    fn input_too(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        self.ran
            .lock()
            .unwrap()
            .push((factory.to_owned(), args.to_vec()));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }

    fn last(&self) -> Vec<String> {
        let ran = self.ran.lock().unwrap();
        let (factory, args) = ran.last().expect("a command ran");
        assert_eq!(factory, "acme-web");
        args.clone()
    }

    fn count(&self) -> usize {
        self.ran.lock().unwrap().len()
    }
}

/// Every future here is ready at once, so one poll settles it.
pub(super) fn now<F: Future>(f: F) -> F::Output {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake answers at once"),
    }
}

#[test]
fn each_read_runs_the_arguments_its_callers_built() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    let ran = |out: io::Result<Output>| {
        assert!(out.unwrap().ok());
        fake.last()
    };
    assert_eq!(ran(now(f.api())), ["api", "--json"]);
    assert_eq!(ran(now(f.status())), ["status", "--json"]);
    assert_eq!(ran(now(f.status_text())), ["status"]);
    assert_eq!(ran(now(f.history())), ["history", "--json"]);
    assert_eq!(ran(now(f.limit())), ["limit", "--json"]);
    assert_eq!(ran(now(f.limit_clear())), ["limit", "clear"]);
    assert_eq!(ran(now(f.drain())), ["drain", "--json"]);
    assert_eq!(
        ran(now(f.drain_wait(30))),
        ["drain", "--wait", "30", "--json"]
    );
    assert_eq!(ran(now(f.disk(true))), ["disk", "--full", "--json"]);
    assert_eq!(
        ran(now(f.plugin_skills(ChatHost::Wizard))),
        ["plugin", "skills", "--chat", "wizard", "--json"]
    );
    assert_eq!(
        ran(now(f.host_message_list())),
        ["host-message", "list", "--json"]
    );
    assert_eq!(api_args(), ["api", "--json"]);
}

#[test]
fn an_input_tehas_would_refuse_runs_nothing() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    let no_expiry = LimitSet {
        cycles: 1,
        plan: true,
        for_seconds: 0,
        reason: None,
    };
    assert!(f.limit_set(&no_expiry).is_none());
    assert!(f.history_after("not-a-cursor").is_none());
    assert!(f.history_issue(0).is_none());
    assert!(f.host_message_clear("").is_none());
    assert_eq!(fake.count(), 0);

    let limit = LimitSet {
        for_seconds: 60,
        ..no_expiry
    };
    now(f.limit_set(&limit).unwrap().run()).unwrap();
    assert_eq!(fake.last(), limit.args().unwrap());
    now(f.history_after("1-2-3").unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["history", "--json", "--after", "1-2-3"]);
    now(f.history_issue(12).unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["history", "--json", "--issue", "12"]);
    let message = HostMessageSet {
        id: "industry-1".to_owned(),
        level: HostMessageLevel::Warn,
        text: "a word".to_owned(),
        link: None,
    };
    now(f.host_message_set(&message).unwrap().run()).unwrap();
    assert_eq!(fake.last(), message.args().unwrap());
    now(f.host_message_clear("industry-1").unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["host-message", "clear", "industry-1"]);
}

#[test]
fn an_order_ask_carries_json() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    now(f.order(&OrderAsk::Show).unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["order", "--json"]);
    now(f.order(&OrderAsk::Clear).unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["order", "clear", "--json"]);
    let set = OrderSet {
        issues: vec![3, 1],
        only: true,
        for_seconds: None,
        reason: None,
    };
    let mut want = set.args().unwrap();
    want.push("--json".to_owned());
    assert_eq!(order_args(&OrderAsk::Set(set.clone())).unwrap(), want);
    now(f.order(&OrderAsk::Set(set)).unwrap().run()).unwrap();
    assert_eq!(fake.last(), want);
}

/// The order the gate sends: `--only`, industry's reason and no expiry.
/// These are the arguments its tests asserted before the gate named an
/// [`OrderAsk`].
#[test]
fn the_gate_s_order_is_these_arguments() {
    let gate = |issues: Vec<u64>| {
        OrderAsk::Set(OrderSet {
            issues,
            only: true,
            for_seconds: None,
            reason: Some("industry queue".to_owned()),
        })
    };
    fn words(issues: &str) -> [&str; 8] {
        [
            "order",
            "set",
            "--issues",
            issues,
            "--only",
            "--reason",
            "industry queue",
            "--json",
        ]
    }
    assert_eq!(order_args(&gate(vec![12, 8])).unwrap(), words("12,8"));
    assert_eq!(order_args(&gate(vec![])).unwrap(), words(""));
}

#[test]
fn a_state_move_goes_through_standard_input_and_output() {
    assert_eq!(state_unpack_args(false), ["state", "unpack", "-"]);
    assert_eq!(
        state_unpack_args(true),
        ["state", "unpack", "--rehearse", "-"]
    );
    assert_eq!(state_pack_args(false), ["state", "pack", "-"]);
    assert_eq!(state_pack_args(true), ["state", "pack", "--rehearse", "-"]);
}

/// Each row of `commands.txt`: the command words, and the flags it takes.
fn rows() -> Vec<(Vec<&'static str>, Vec<&'static str>)> {
    COMMANDS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let words: Vec<&str> = l.split_whitespace().filter(|w| !w.contains('=')).collect();
            let (flags, names): (Vec<&str>, Vec<&str>) =
                words.into_iter().partition(|w| w.starts_with("--"));
            (names, flags)
        })
        .collect()
}

/// Whether `args` is a command tehas lists, with only flags it lists for it.
/// The longest listed command the words begin with is the one asked.
fn listed(rows: &[(Vec<&str>, Vec<&str>)], args: &[String]) -> Result<(), String> {
    let row = rows
        .iter()
        .filter(|(names, _)| {
            names.len() <= args.len() && names.iter().zip(args).all(|(n, a)| n == a)
        })
        .max_by_key(|(names, _)| names.len())
        .ok_or_else(|| format!("{args:?}: no such command"))?;
    match args
        .iter()
        .find(|a| a.starts_with("--") && !row.1.contains(&a.as_str()))
    {
        Some(flag) => Err(format!("{args:?}: {} takes no {flag}", row.0.join(" "))),
        None => Ok(()),
    }
}

/// Every command the handle and the builders give is one tehas lists in its
/// vendored `commands.txt`, with flags it lists for that command, so a
/// rename in tehas fails here before it reaches a factory.
#[test]
fn every_command_built_is_one_tehas_lists() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    now(f.api()).unwrap();
    now(f.status()).unwrap();
    now(f.status_text()).unwrap();
    now(f.history()).unwrap();
    now(f.limit()).unwrap();
    now(f.limit_clear()).unwrap();
    now(f.wake()).unwrap();
    now(f.drain()).unwrap();
    now(f.drain_wait(5)).unwrap();
    now(f.disk(false)).unwrap();
    now(f.disk(true)).unwrap();
    now(f.plugin_skills(ChatHost::Obeya)).unwrap();
    // The plugin read answers nothing to a Fake that prints nothing, and
    // its arguments are checked with the rest.
    let _ = now(f.plugin_read());
    now(f.host_message_list()).unwrap();
    let limit = LimitSet {
        cycles: 2,
        plan: false,
        for_seconds: 60,
        reason: Some("a reason".to_owned()),
    };
    let message = HostMessageSet {
        id: "industry-1".to_owned(),
        level: HostMessageLevel::Info,
        text: "a word".to_owned(),
        link: Some("https://example.com/".to_owned()),
    };
    let set = OrderSet {
        issues: vec![1],
        only: true,
        for_seconds: Some(60),
        reason: Some("a reason".to_owned()),
    };
    for asked in [
        f.limit_set(&limit),
        f.history_after("1-2-3"),
        f.history_issue(12),
        f.host_message_clear("industry-1"),
        f.host_message_set(&message),
        f.order(&OrderAsk::Show),
        f.order(&OrderAsk::Clear),
        f.order(&OrderAsk::Set(set)),
    ] {
        now(asked.expect("accepted").run()).unwrap();
    }
    for choice in [
        Choice::Retry,
        Choice::RetryText,
        Choice::Park,
        Choice::Option(1),
        Choice::Update,
        Choice::End,
        Choice::Text("Yes, both.".to_owned()),
    ] {
        let ask = AnswerAsk::new(12, choice, "alice").expect("accepted");
        now(f.answer(&ask).run()).unwrap();
    }
    now(f.question(12).expect("accepted").run()).unwrap();
    let mut built: Vec<Vec<String>> = fake
        .ran
        .lock()
        .unwrap()
        .iter()
        .map(|(_, a)| a.clone())
        .collect();
    built.extend([
        api_args(),
        status_args(),
        status_text_args(),
        update_args("v1.0.0"),
        update_check_args(),
        update_pending_args(),
        labels_args(),
        limit_args(),
        limit_clear_args(),
        drain_args(),
        drain_wait_args(5),
        state_pack_args(true),
        state_unpack_args(true),
        history_all(),
        start_args(12).unwrap(),
        refresh_pr_args(3).unwrap(),
    ]);
    let rows = rows();
    let wrong: Vec<String> = built
        .iter()
        .filter_map(|a| listed(&rows, a).err())
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The check itself refuses a command or a flag tehas does not list.
    assert!(listed(&rows, &["drain".to_owned(), "--force".to_owned()]).is_err());
    assert!(listed(&rows, &["undrain".to_owned()]).is_err());
}

/// The words are those of the vendored tehas, which says the installed release
/// on each way on from the list and nowhere before it.
#[test]
fn a_check_of_the_update_tells_whether_the_releases_were_read() {
    let ahead =
        b"release: installed v2.2.1-rc.1, a prerelease ahead of the newest release v2.2.0\n";
    let behind = b"note\nrelease: installed v2.2.0, newest v2.2.1\n";
    let moved = b"release: tehas-app/tehas is now tehas-app/tehas-factory\n";
    for (status, said, failed) in [
        (Some(0), &behind[..], false),
        (Some(3), behind, false),
        // The list was read, and a tool of the host differs.
        (Some(1), behind, false),
        (None, ahead, false),
        // An update from a checkout, and a setting that is refused.
        (Some(3), b"", false),
        (Some(78), moved, false),
        (Some(1), b"", true),
        (Some(1), moved, true),
        (Some(127), b"", true),
        (None, b"", true),
    ] {
        assert_eq!(
            update_check_failed(status, said),
            failed,
            "{status:?} {said:?}"
        );
    }
    let release = include_str!("../../../../vendor/tehas/console/ops/src/update/release.rs");
    let go = &release[release.find("pub(crate) fn go(").unwrap()..];
    let list = go.find("let list = match list(site) {").unwrap();
    let said = go.find("\"release: installed ").unwrap();
    let check = go.find("if check {").unwrap();
    assert!(list < said && said < check, "{list} {said} {check}");
    let list = &release[release.find("pub(crate) fn list(").unwrap()..];
    let list = &list[..list.find("\n}\n").unwrap()];
    assert!(list.contains("            Err(1)\n"), "{list}");
}

#[test]
fn a_backend_without_refresh_or_start_says_so() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    let refresh = now(f.refresh(7)).unwrap_err();
    assert_eq!(refresh.kind(), io::ErrorKind::Unsupported);
    let start = now(f.start(7)).unwrap_err();
    assert_eq!(start.kind(), io::ErrorKind::Unsupported);
    assert_eq!(fake.count(), 0);
}

/// Answers every command with `0` as given, and records the arguments.
pub(super) struct Answers(Output, pub(super) Mutex<Vec<Vec<String>>>);

impl Backend for Answers {
    fn run(&self, _: &str, args: &[String]) -> impl Future<Output = io::Result<Output>> + Send {
        self.1.lock().unwrap().push(args.to_vec());
        let out = self.0.clone();
        async { Ok(out) }
    }
}

pub(super) fn answers(status: i32, stdout: &str) -> Answers {
    Answers(
        Output {
            status: Some(status),
            stdout: stdout.as_bytes().to_vec(),
            stderr: "store busy".to_owned(),
            stderr_bytes: 0,
        },
        Mutex::default(),
    )
}

#[test]
fn the_history_read_names_each_way_it_has_no_history() {
    use crate::factory::HistoryFailure;
    let read =
        |a: &Answers, cursor: Option<&str>| now(Factory::new(a, "acme-web").history_read(cursor));

    let a = answers(0, r#"{"api": 1, "runs": [], "next": null}"#);
    assert_eq!(read(&a, None).unwrap().cycles.len(), 0);
    assert_eq!(read(&a, Some("1-2-3")).unwrap().cycles.len(), 0);
    assert_eq!(
        *a.1.lock().unwrap(),
        [history_all(), crate::history_after("1-2-3").unwrap()]
    );

    let a = answers(0, "{}");
    assert!(matches!(
        read(&a, Some("not-a-cursor")),
        Err(HistoryFailure::Cursor(_))
    ));
    assert!(
        a.1.lock().unwrap().is_empty(),
        "a refused cursor runs nothing"
    );
    assert!(matches!(read(&a, None), Err(HistoryFailure::Unreadable(_))));
    let a = answers(1, "");
    assert!(matches!(read(&a, None), Err(HistoryFailure::Failed(_))));
}

/// A backend that fails each command with these words.
struct Says(&'static str);

impl Backend for Says {
    async fn run(&self, _: &str, _: &[String]) -> io::Result<Output> {
        Ok(Output {
            status: Some(1),
            stderr: self.0.to_owned(),
            ..Output::default()
        })
    }
}

/// The handle's typed reads of an answer: each runs its command, reads the
/// answer into its type, and says its command and the way it failed.
/// provision's readers call these instead of decoding and parsing by hand.
#[test]
fn a_typed_read_reads_its_answer_or_names_its_command() {
    use crate::factory::ReadFailure;

    // The limit: exit 0 answers, and only exit 0.
    let a = answers(
        0,
        include_str!("../../../../vendor/tehas/api/limit.sample.json"),
    );
    let shown = now(Factory::new(&a, "acme-web").limit_read()).unwrap();
    assert_eq!(shown.limit.reason.as_deref(), Some("held"));
    assert_eq!(*a.1.lock().unwrap(), [limit_args()]);
    let a = answers(1, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").limit_read())
            .unwrap_err()
            .to_string(),
        "tehas limit: exit 1: it said \"store busy\""
    );
    let a = answers(0, "{}");
    assert!(matches!(
        now(Factory::new(&a, "acme-web").limit_read()),
        Err(ReadFailure::Unreadable { .. })
    ));

    // Too long is no limit, however it reads, and what the factory says of a
    // failure is one line.
    let long = format!("{{\"api\": 1, \"state\": \"none\"{}}}", " ".repeat(9000));
    assert_eq!(
        now(Factory::new(&answers(0, &long), "acme-web").limit_read())
            .unwrap_err()
            .to_string(),
        "tehas limit: an answer of more than 8192 bytes"
    );
    // Both lines that a backend may keep of an error fit whole.
    let both = format!("{} / {}", "w".repeat(200), "r".repeat(200));
    let two: &str = Box::leak(both.clone().into_boxed_str());
    let said = now(Factory::new(&Says(two), "acme-web").limit_read()).unwrap_err();
    assert_eq!(
        said.to_string(),
        format!("tehas limit: exit 1: it said \"{both}\"")
    );
    let endless: &str = Box::leak("x".repeat(9000).into_boxed_str());
    let said = now(Factory::new(&Says(endless), "acme-web").limit_read()).unwrap_err();
    assert_eq!(
        said.to_string(),
        format!(
            "tehas limit: exit 1: it said \"{}...\"",
            "x".repeat(500 - "exit 1: it said \"...\"".len())
        )
    );
    let escapes = Says("no\u{1b}[2Jlimit\rhere");
    assert_eq!(
        now(Factory::new(&escapes, "acme-web").limit_read())
            .unwrap_err()
            .to_string(),
        "tehas limit: exit 1: it said \"no\\u{1b}[2Jlimit\\rhere\""
    );

    // The drain: an exit 3 answers too, the drain placed and cycles running.
    let a = answers(
        3,
        include_str!("../../../../vendor/tehas/api/drain.running.json"),
    );
    let d = now(Factory::new(&a, "acme-web").drain_wait_read(30)).unwrap();
    assert!(!d.drained);
    assert_eq!(*a.1.lock().unwrap(), [drain_wait_args(30)]);
    // Drained counts at exit 0 alone, and with no cycle named.
    let sample = include_str!("../../../../vendor/tehas/api/drain.sample.json");
    let mut names: serde_json::Value = serde_json::from_str(sample).unwrap();
    names["running"] = serde_json::json!([7]);
    let names = names.to_string();
    for (exit, answer, drained) in [(0, sample, true), (3, sample, false), (0, &names, false)] {
        let a = answers(exit, answer);
        let d = now(Factory::new(&a, "acme-web").drain_wait_read(30)).unwrap();
        assert_eq!(d.drained, drained, "exit {exit}: {answer}");
    }
    let a = answers(1, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").drain_read())
            .unwrap_err()
            .to_string(),
        "tehas drain: exit 1: it said \"store busy\""
    );
    assert_eq!(*a.1.lock().unwrap(), [drain_args()]);

    // The api answer: the release it runs, or why it did not answer.
    let a = answers(
        0,
        include_str!("../../../../vendor/tehas/api/api.sample.json"),
    );
    assert_eq!(
        now(Factory::new(&a, "acme-web").api_read())
            .unwrap()
            .tehas
            .as_deref(),
        Some("v0.8.0")
    );
    let a = answers(78, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").api_read())
            .unwrap_err()
            .to_string(),
        "tehas api: exit 78: it said \"store busy\""
    );

    // The status: an exit 3 that prints the object is the factory's
    // "not yet", and reads.
    let a = answers(
        3,
        include_str!("../../../../vendor/tehas/api/status.quiet.json"),
    );
    now(Factory::new(&a, "acme-web").status_read()).unwrap();

    // The status read whatever the exit: tehas prints the object on an
    // exit of 1 as well, and the sweep reads its health there.
    let a = answers(
        1,
        include_str!("../../../../vendor/tehas/api/status.quiet.json"),
    );
    assert!(
        !now(Factory::new(&a, "acme-web").status_read_any())
            .unwrap()
            .stale
    );
    assert_eq!(*a.1.lock().unwrap(), [status_args()]);
    let a = answers(1, "");
    assert!(
        now(Factory::new(&a, "acme-web").status_read_any())
            .unwrap_err()
            .to_string()
            .starts_with("tehas status: ")
    );

    // The clear says its own name: only the clear was refused.
    let a = answers(0, "");
    now(Factory::new(&a, "acme-web").limit_clear_ok()).unwrap();
    assert_eq!(*a.1.lock().unwrap(), [limit_clear_args()]);
    let a = answers(1, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").limit_clear_ok())
            .unwrap_err()
            .to_string(),
        "tehas limit clear: exit 1: it said \"store busy\""
    );

    // The wake asks for a poll, and only its exit says it was asked.
    let a = answers(0, "");
    now(Factory::new(&a, "acme-web").wake()).unwrap();
    assert_eq!(*a.1.lock().unwrap(), [wake_args()]);
    let a = answers(1, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").wake())
            .unwrap_err()
            .to_string(),
        "tehas wake: exit 1: it said \"store busy\""
    );
}

/// What `tehas api --json` gives the reader that asks about features: the
/// object, a refusal said as tehas said it, or a command that broke. The
/// exit says nothing here: tehas prints the object even on a stale status.
#[test]
fn the_api_answer_speaks_for_the_feature_reader() {
    use crate::factory::ApiOutcome;
    let a = answers(
        0,
        include_str!("../../../../vendor/tehas/api/api.sample.json"),
    );
    assert!(matches!(
        now(Factory::new(&a, "acme-web").api_outcome()),
        ApiOutcome::Named(_)
    ));
    let a = answers(1, "tehas: no such command");
    match now(Factory::new(&a, "acme-web").api_outcome()) {
        ApiOutcome::Silent(why) => assert_eq!(why, "tehas api: it said \"tehas: no such command\""),
        other => panic!("{other:?}"),
    }
    let a = Answers(
        Output {
            status: Some(0),
            stdout: vec![0xff],
            stderr: String::new(),
            stderr_bytes: 0,
        },
        Mutex::default(),
    );
    match now(Factory::new(&a, "acme-web").api_outcome()) {
        ApiOutcome::Broken(why) => assert_eq!(why, "tehas api: its answer is not UTF-8"),
        other => panic!("{other:?}"),
    }
}

/// The byte readers: a caller that runs a command itself holds only the
/// bytes, and the reason names the command `shown` spells for it.
#[test]
fn bytes_say_which_command_printed_them() {
    use crate::factory::shown;
    use crate::{Api, DiskCycles, History};
    let history = shown(&["history".to_owned(), "--json".to_owned()]);
    assert_eq!(history, "tehas history --json");
    assert_eq!(
        History::read(&history, b"{\"api\":1,\"runs\":[],\"next\":null}\n")
            .unwrap()
            .cycles
            .len(),
        0
    );
    assert!(
        History::read(&history, b"nope")
            .unwrap_err()
            .starts_with("tehas history --json: ")
    );
    let bad = [0xffu8];
    assert_eq!(
        Api::read("tehas api", &bad).unwrap_err(),
        "tehas api: not UTF-8"
    );
    assert!(
        DiskCycles::read("tehas disk --cycles --json", b"{\"api\":1}")
            .unwrap_err()
            .starts_with("tehas disk --cycles --json: ")
    );
    assert!(
        Status::read("tehas status", b"not json")
            .unwrap_err()
            .starts_with("tehas status: ")
    );
    assert_eq!(
        Status::read("tehas status", &[0xffu8]).unwrap_err(),
        "tehas status: not UTF-8"
    );
    assert_eq!(
        HistoryLines::read(
            "tehas history --json",
            b"{\"api\":1,\"runs\":[{\"kind\":\"refresh\"}]}
"
        )
        .unwrap()
        .cycles
        .len(),
        1
    );
    assert!(
        HistoryLines::read("tehas history --json", b"{\"api\":1}")
            .unwrap_err()
            .starts_with("tehas history --json: ")
    );
    assert!(
        crate::disk::Disk::read(
            "tehas disk --json",
            include_str!("../../../../vendor/tehas/api/disk.sample.json").as_bytes(),
        )
        .unwrap()
        .lines()
        .iter()
        .any(|l| l.starts_with("fs "))
    );
    assert!(
        crate::disk::Disk::read("tehas disk --json", b"nope")
            .unwrap_err()
            .starts_with("tehas disk --json: ")
    );
}

/// The history asks read their answer as well as the handle's typed
/// methods do: the same run, into the reader's type, with the ask's own
/// arguments naming the command in the reason.
#[test]
fn a_history_ask_reads_its_answer() {
    use crate::factory::ReadFailure;
    let a = answers(0, r#"{"api": 1, "runs": [], "next": null}"#);
    let h = now(Factory::new(&a, "acme-web")
        .history_issue(7)
        .unwrap()
        .run_history())
    .unwrap();
    assert_eq!(h.cycles.len(), 0);
    assert_eq!(*a.1.lock().unwrap(), [crate::history_issue(7).unwrap()]);
    let a = answers(
        0,
        r#"{"api": 1, "runs": [{"kind": "refresh", "issue": 3}]}"#,
    );
    let l = now(Factory::new(&a, "acme-web")
        .history_issue(7)
        .unwrap()
        .run_history_lines())
    .unwrap();
    assert_eq!(l.cycles.len(), 1);
    // A command that did not answer is a failure of the read, said with
    // the whole ask: the reader never parses an output that may be cut.
    let a = answers(1, "");
    assert!(matches!(
        now(Factory::new(&a, "acme-web")
            .history_issue(7)
            .unwrap()
            .run_history()),
        Err(ReadFailure::Failed { .. })
    ));
    assert!(matches!(
        now(Factory::new(&a, "acme-web")
            .history_issue(7)
            .unwrap()
            .run_history_lines()),
        Err(ReadFailure::Failed { .. })
    ));
}

#[test]
fn a_cursor_s_place_is_its_last_part() {
    assert_eq!(crate::cursor_seq("1760700000-12-41"), Some(41));
    assert_eq!(crate::cursor_seq("1760700000-12"), None);
    assert_eq!(crate::cursor_seq("a-b-c"), None);
}

#[test]
fn the_known_limit_states_refuse_one_industry_does_not_know() {
    use crate::{KnownLimitState, LimitState};
    assert_eq!(
        KnownLimitState::try_from(LimitState::Expired),
        Ok(KnownLimitState::Expired)
    );
    assert_eq!(
        KnownLimitState::try_from(LimitState::Unknown),
        Err(LimitState::Unknown)
    );
}

/// The one shell escaper of the workspace: provision's host steps and
/// millwright's ssh backend quote with it, and a quote that missed a case
/// would only show on the machine.
#[test]
fn a_word_is_quoted_as_one_word() {
    assert_eq!(quote("a"), "'a'");
    assert_eq!(quote(""), "''");
    assert_eq!(quote(r"a'b"), r"'a'\''b'");
    // Nothing a shell would read as more than one word: no substitution, no
    // split, no redirection survives the quoting.
    for word in [
        "$(x)",
        "a b",
        "a\nb",
        "; rm -rf /",
        "`id`",
        "|cat",
        "*",
        "'']",
    ] {
        let q = quote(word);
        assert!(q.starts_with('\'') && q.ends_with('\''), "{word}: {q}");
        assert!(q.len() > word.len(), "{word}: {q}");
        // Every quote inside is closed, escaped and reopened, so the word is
        // never left outside a quoting.
        assert!(
            !q[1..q.len() - 1]
                .split(r"'\''")
                .any(|part| part.contains('\'')),
            "{word}: {q}"
        );
    }
}

/// What a far side's shell makes of a quoted line: each word comes through
/// as one argument, unchanged, whatever it holds.
#[test]
fn a_shell_reads_each_quoted_word_back_whole() {
    let words = ["limit", "a'b ; $(id) `id` \"c\"\nnext line", "", "*"];
    let line: Vec<String> = words.iter().map(|w| quote(w)).collect();
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("printf '%s\\0' {}", line.join(" ")))
        .current_dir(std::env::temp_dir())
        .output()
        .expect("sh runs");
    assert!(out.status.success());
    let back: Vec<&str> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .strip_suffix('\0')
        .unwrap()
        .split('\0')
        .collect();
    assert_eq!(back, words);
}

/// A command that never reaches the factory: the read says so, named.
struct Broken;

impl Backend for Broken {
    fn run(&self, _: &str, _: &[String]) -> impl Future<Output = io::Result<Output>> + Send {
        let why = io::Error::other("no such container");
        async move { Err(why) }
    }
}

/// The start gate's read of the api answer: the release and the features
/// of a factory industry may manage, or the words that say why it did not
/// answer or may not be managed, every one naming `tehas api`.
#[test]
fn an_api_answer_is_ok_only_when_the_factory_can_be_managed() {
    use crate::factory::ReadFailure;
    let out = |status: Option<i32>, stdout: &str| Output {
        status,
        stdout: stdout.as_bytes().to_vec(),
        stderr: "store busy".to_owned(),
        stderr_bytes: 0,
    };
    let sample = include_str!("../../../../vendor/tehas/api/api.sample.json");
    assert_eq!(
        api_read_ok(Ok(out(Some(0), sample)))
            .unwrap()
            .tehas
            .as_deref(),
        Some("v0.8.0")
    );
    // A feature industry needs is a verdict, not a suggestion.
    let mut missing: serde_json::Value = serde_json::from_str(sample).unwrap();
    let kept: Vec<serde_json::Value> = missing["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f.as_str() != Some("host-start"))
        .cloned()
        .collect();
    missing["features"] = serde_json::Value::Array(kept);
    assert_eq!(
        api_read_ok(Ok(out(Some(0), &missing.to_string())))
            .unwrap_err()
            .to_string(),
        "tehas api: the factory lacks \"host-start\""
    );
    // The ways it did not answer, each named.
    assert_eq!(
        api_read_ok(Ok(out(Some(78), ""))).unwrap_err().to_string(),
        "tehas api: exit 78: it said \"store busy\""
    );
    assert!(matches!(
        api_read_ok(Ok(out(Some(0), "{}"))),
        Err(ReadFailure::Unreadable { .. })
    ));
    assert_eq!(
        api_read_ok(Err(io::Error::other("no such container")))
            .unwrap_err()
            .to_string(),
        "tehas api: no such container"
    );
}

/// The host messages as the factory shows them, or the words that say why
/// it did not answer: for the alerts that bring the messages in line.
#[test]
fn a_host_message_list_reads_or_names_its_command() {
    use crate::factory::ReadFailure;
    let a = answers(
        0,
        include_str!("../../../../vendor/tehas/api/host-messages.sample.json"),
    );
    let list = now(Factory::new(&a, "acme-web").host_message_list_read()).unwrap();
    assert_eq!(list.messages.len(), 1);
    assert_eq!(*a.1.lock().unwrap(), [crate::host_message_list()]);
    let a = answers(1, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").host_message_list_read())
            .unwrap_err()
            .to_string(),
        "tehas host-message list: exit 1: it said \"store busy\""
    );
    let a = answers(0, "{}");
    assert!(matches!(
        now(Factory::new(&a, "acme-web").host_message_list_read()),
        Err(ReadFailure::Unreadable { .. })
    ));
}

/// The answer and question asks read their answers as well as the handle's
/// typed methods do: the same run, into the outcome the ask settles to,
/// naming the command when it did not run at all.
#[test]
fn an_answer_ask_and_a_question_ask_read_their_answers() {
    let ask = AnswerAsk::new(12, Choice::Retry, "alice").expect("accepted");
    let a = answers(
        0,
        include_str!("../../../../vendor/tehas/api/answer.sample.json"),
    );
    let outcome = now(Factory::new(&a, "acme-web").answer(&ask).run_answer(&ask)).unwrap();
    assert_eq!(outcome, AnswerOutcome::Recorded { replaced: false });
    assert_eq!(*a.1.lock().unwrap(), [crate::factory::answer_args(&ask)]);
    let a = answers(3, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").answer(&ask).run_answer(&ask)).unwrap(),
        AnswerOutcome::NothingWaits
    );
    let a = answers(9, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web").answer(&ask).run_answer(&ask)).unwrap_err(),
        "tehas answer: exit 9: it said \"store busy\""
    );
    assert_eq!(
        now(Factory::new(&Broken, "acme-web")
            .answer(&ask)
            .run_answer(&ask))
        .unwrap_err(),
        "tehas answer: no such container"
    );

    let a = answers(
        0,
        include_str!("../../../../vendor/tehas/api/question.sample.json"),
    );
    match now(Factory::new(&a, "acme-web")
        .question(12)
        .unwrap()
        .run_question(12))
    .unwrap()
    {
        QuestionOutcome::Waits { question } => {
            assert_eq!(question.issue(), 12);
            assert_eq!(question.choices().len(), 3);
        }
        QuestionOutcome::NothingWaits => panic!("the sample waits"),
    }
    let a = answers(3, "");
    assert_eq!(
        now(Factory::new(&a, "acme-web")
            .question(12)
            .unwrap()
            .run_question(12))
        .unwrap(),
        QuestionOutcome::NothingWaits
    );
    assert_eq!(
        now(Factory::new(&Broken, "acme-web")
            .question(12)
            .unwrap()
            .run_question(12))
        .unwrap_err(),
        "tehas question: no such container"
    );
}

#[test]
fn the_cleaner_is_asked_with_its_own_arguments() {
    assert_eq!(crate::factory::clean_args(false), ["clean"]);
    assert_eq!(crate::factory::clean_args(true), ["clean", "--dry-run"]);
}
