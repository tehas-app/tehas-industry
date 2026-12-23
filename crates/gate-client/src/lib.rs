//! How industry's own services ask industry for something: through the gate,
//! as `<program> <args...> <words...>`. The workshop asks through here, so
//! the gate's exit codes are read in one place.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::{DeserializeOwned, IgnoredAny};

/// How to reach the gate.
#[derive(Debug, Clone)]
pub struct Gate {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Gate {
    /// The gate over SSH with its own key, as a service of the host reaches
    /// it: the key alone, never a prompt.
    pub fn ssh(key: &Path, host: &str) -> Gate {
        Gate {
            program: "ssh".into(),
            args: vec![
                "-i".into(),
                key.display().to_string(),
                "-o".into(),
                "BatchMode=yes".into(),
                "-o".into(),
                "IdentitiesOnly=yes".into(),
                host.to_owned(),
            ],
        }
    }

    /// The gate as one command line, its words split on white space. None
    /// when it holds no word.
    pub fn command(line: &str) -> Option<Gate> {
        let mut words = line.split_whitespace().map(str::to_owned);
        let program = words.next()?;
        Some(Gate {
            program: program.into(),
            args: words.collect(),
        })
    }
}

/// What the gate printed for a read: JSON text, checked to be JSON, which
/// each named read below reads into its type.
struct Answer(String);

impl Answer {
    /// The answer as `T`.
    fn read<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_str(&self.0)
    }

    /// The answer as JSON text, for a reader that parses text.
    fn text(&self) -> &str {
        &self.0
    }
}

/// How long the gate may take to answer one read.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// The exit code the gate answers with when it did what was asked.
pub const OK: i32 = 0;

/// The exit code of `tehas status --json` on a failing or stale factory, with
/// the whole status printed all the same: 3 in tehas 1.x, where 1 is a
/// command that failed.
pub const STATUS_FAILING: i32 = 3;

/// Industry's own status, as the gate takes the request: one line, its
/// words split on single spaces, which `industry::gate::parse` allows and
/// [`industry_status`] sends.
pub const STATUS: &str = "status --json";

/// Industry's live token stream, as the gate takes the request: one line,
/// its words split on single spaces, which `industry::gate::parse` allows
/// and the workshop's stream sends.
pub const LIVE: &str = "live --json";

/// What the gate prints for `words`, once. The words are the whole request,
/// sent as they are: the gate matches the request whole, so each caller
/// names one of its forms exactly (`gate::parse` in industry). Its exit
/// code is the only thing the gate says of a read that went wrong, so the
/// reason names the verb and the code, never what it printed: a line of the
/// gate's could hold what a person typed on the machine.
async fn ask(gate: &Gate, words: &[&str]) -> Result<Answer, Unanswered> {
    ask_ok(gate, words, &[OK]).await
}

/// The same, treating the codes in `ok` as an answer rather than a failure.
async fn ask_ok(gate: &Gate, words: &[&str], ok: &[i32]) -> Result<Answer, Unanswered> {
    asked(gate, words, ok, TIMEOUT, None).await
}

/// What an [`Unanswered`] says of a gate that did not answer in time.
const LATE: &str = "the gate did not answer in time";

/// Why a request got no answer: none in time, which may have done what it
/// asked, a failure, or something printed that is not JSON.
enum Unanswered {
    Late,
    Failed(String),
    Unreadable(String),
}

/// The reason alone, for a read whose caller tells no kinds apart.
impl From<Unanswered> for String {
    fn from(e: Unanswered) -> String {
        match e {
            Unanswered::Late => LATE.to_owned(),
            Unanswered::Failed(why) | Unanswered::Unreadable(why) => why,
        }
    }
}

async fn asked(
    gate: &Gate,
    words: &[&str],
    ok: &[i32],
    limit: Duration,
    input: Option<&[u8]>,
) -> Result<Answer, Unanswered> {
    use tokio::io::AsyncWriteExt as _;
    let failed = Unanswered::Failed;
    let mut command = tokio::process::Command::from(bounded::program(&gate.program));
    command
        .args(&gate.args)
        .args(words)
        .stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let run = async {
        let mut child = command.spawn()?;
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(input).await?;
            // Closed, so the gate reads to its end.
            drop(stdin);
        }
        child.wait_with_output().await
    };
    let out = tokio::time::timeout(limit, run)
        .await
        .map_err(|_| Unanswered::Late)?
        .map_err(|e| failed(format!("{}: {e}", gate.program.display())))?;
    let asked = words.join(" ");
    match out.status.code() {
        Some(c) if ok.contains(&c) => {}
        Some(c) => return Err(failed(format!("the gate's {asked} exited {c}"))),
        None => return Err(failed(format!("the gate's {asked} was killed"))),
    }
    if out.stdout.trim_ascii().is_empty() {
        return Err(failed(format!("the gate's {asked} printed nothing")));
    }
    let not_json = || Unanswered::Unreadable(format!("the gate's {asked} is not JSON"));
    let text = String::from_utf8(out.stdout).map_err(|_| not_json())?;
    serde_json::from_str::<IgnoredAny>(&text).map_err(|_| not_json())?;
    Ok(Answer(text))
}

/// A factory's `tehas status --json`, as the gate's `factory status <p>`
/// prints it. `tehas status --json` exits [`STATUS_FAILING`] on a failing or
/// stale factory and still prints the whole status (tehas host/docs/api.md).
/// The gate passes the code on, so that is an answer; the status's own `state` and
/// `stale` say the rest.
pub async fn factory_status(gate: &Gate, project: &str) -> Result<factory_api::Status, String> {
    let v = ask_ok(gate, &["factory", "status", project], &[OK, STATUS_FAILING]).await?;
    v.read()
        .map_err(|_| "the gate's factory status is not a status".to_owned())
}

/// A factory's plugin skills for `chat`, as the gate's `factory plugin-skills
/// <p> --chat <c>` prints them: no skills when the factory lacks the feature
/// or the command, the gate's error for any other failure.
pub async fn plugin_skills(
    gate: &Gate,
    project: &str,
    chat: factory_api::ChatHost,
) -> Result<factory_api::PluginSkills, String> {
    let v = ask(
        gate,
        &["factory", "plugin-skills", project, "--chat", chat.word()],
    )
    .await?;
    factory_api::PluginSkills::from_exit(OK, v.text(), chat)
        .map_err(|_| "the gate's factory plugin-skills is not a list of skills".to_owned())
}

/// The issue numbers the gate may be asked for: tehas refuses the rest, so
/// industry never sends them. One guard for every caller here.
fn issue_ok(n: u64) -> bool {
    (1..=factory_api::ISSUE_MAX).contains(&n)
}

/// A factory's `tehas history --json --issue <n>`, as the gate's `factory
/// history <p> --issue <n>` prints it. A number tehas would refuse is not
/// sent.
pub async fn factory_history_issue(
    gate: &Gate,
    project: &str,
    n: u64,
) -> Result<factory_api::History, String> {
    if !issue_ok(n) {
        return Err(format!("#{n} is not an issue number"));
    }
    let n = n.to_string();
    let v = ask(gate, &["factory", "history", project, "--issue", &n]).await?;
    v.read()
        .map_err(|_| "the gate's factory history is not a history the workshop reads".to_owned())
}

/// A factory's `tehas api --json`, as the gate's `factory api <p>` prints it.
pub async fn factory_api(gate: &Gate, project: &str) -> Result<factory_api::Api, String> {
    let v = ask(gate, &["factory", "api", project]).await?;
    factory_api::Api::parse(v.text())
        .map_err(|_| "the gate's factory api is not an answer the workshop reads".to_owned())
}

/// Industry's status, as the gate's `status --json` prints it.
pub async fn industry_status(gate: &Gate) -> Result<wire::View, String> {
    let words: Vec<&str> = STATUS.split(' ').collect();
    let v = ask(gate, &words).await?;
    v.read()
        .map_err(|_| "the gate's status is not a status the workshop reads".to_owned())
}

/// Why the token use was not read: the page says which of the two it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageFault {
    /// The gate gave nothing, or not in time.
    NoAnswer(String),
    /// The gate printed something that is no answer.
    Unreadable(String),
}

impl From<Unanswered> for UsageFault {
    fn from(e: Unanswered) -> UsageFault {
        match e {
            Unanswered::Unreadable(why) => UsageFault::Unreadable(why),
            Unanswered::Late | Unanswered::Failed(_) => UsageFault::NoAnswer(e.into()),
        }
    }
}

/// The token use of one factory, as the gate's `usage --json <project>`
/// prints it, which is the form the gate allows. The factory is named
/// because the verb answers for one factory's settings only, so the gate
/// cannot print a factory the caller was not asking about. An older gate
/// refuses the form, which is a failed read like any other.
pub async fn industry_usage(gate: &Gate, project: &str) -> Result<wire::Answer, UsageFault> {
    let v = ask(gate, &["usage", "--json", project]).await?;
    v.read().map_err(|_| {
        UsageFault::Unreadable("the gate's usage is not an answer the workshop reads".to_owned())
    })
}

/// Why an answer sent through the gate has no outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnswerFault {
    /// The gate did not answer in time. The answer may have been sent and
    /// recorded: the ticket shows it on its next look.
    Unknown,
    /// Nothing was recorded, or nothing that reads: the reason, for the log.
    Failed(String),
}

/// A person's answer to the question ticket `ask.issue()` waits on, through
/// the gate's `factory answer <p> <n> <choice> --by <login>`, which runs the
/// factory's `tehas answer` and prints what it said as an
/// [`factory_api::factory::AnswerOutcome`], checked there. An answer in
/// words goes as `factory answer <p> <n> --text - --by <login>`, with the
/// words on the gate's standard input.
pub async fn factory_answer(
    gate: &Gate,
    project: &str,
    ask: &factory_api::factory::AnswerAsk,
) -> Result<factory_api::factory::AnswerOutcome, AnswerFault> {
    answer_within(gate, project, ask, TIMEOUT).await
}

async fn answer_within(
    gate: &Gate,
    project: &str,
    ask: &factory_api::factory::AnswerAsk,
    limit: Duration,
) -> Result<factory_api::factory::AnswerOutcome, AnswerFault> {
    use factory_api::factory::Choice;
    let n = ask.issue().to_string();
    let choice = ask.choice().word();
    let (words, input): (Vec<&str>, Option<&[u8]>) = match (ask.choice(), &choice) {
        // The words go on the gate's standard input, never in the request.
        (Choice::Text(text), _) => (
            vec![
                "factory",
                "answer",
                project,
                &n,
                "--text",
                "-",
                "--by",
                ask.by(),
            ],
            Some(text.as_bytes()),
        ),
        (_, Some(word)) => (
            vec!["factory", "answer", project, &n, word, "--by", ask.by()],
            None,
        ),
        (_, None) => return Err(AnswerFault::Failed("a choice with no word".to_owned())),
    };
    let answer = asked(gate, &words, &[OK], limit, input)
        .await
        .map_err(|e| match e {
            Unanswered::Late => AnswerFault::Unknown,
            Unanswered::Failed(why) | Unanswered::Unreadable(why) => AnswerFault::Failed(why),
        })?;
    answer.read().map_err(|_| {
        AnswerFault::Failed(
            "the gate's factory answer is not an outcome the workshop reads".to_owned(),
        )
    })
}

/// The question ticket `n` waits on, through the gate's `factory question
/// <p> <n>`, which runs the factory's `tehas question` and prints what it
/// said as a [`factory_api::factory::QuestionOutcome`], checked there. A
/// number tehas would refuse is not sent; an outcome the workshop does not
/// read, and any failure of the gate, is an error.
pub async fn factory_question(
    gate: &Gate,
    project: &str,
    n: u64,
) -> Result<factory_api::factory::QuestionOutcome, String> {
    if !issue_ok(n) {
        return Err(format!("#{n} is not an issue number"));
    }
    let n = n.to_string();
    let v = ask(gate, &["factory", "question", project, &n]).await?;
    v.read()
        .map_err(|_| "the gate's factory question is not an outcome the workshop reads".to_owned())
}

/// The reason the gate gives every start order it sets, so a person reading
/// `tehas order` on the factory knows whose it is. The gate (industry's
/// `gate.rs`) adds it, and a caller that checks what the factory holds
/// against what it asked for expects it.
pub const ORDER_REASON: &str = "industry queue";

/// Set a factory's start order to `issues`, only those, through the gate's
/// `factory order <p> --issues <list> --only`. An empty list goes as the
/// empty word. A list tehas would refuse is not sent.
pub async fn factory_order_set(
    gate: &Gate,
    project: &str,
    issues: &[u64],
) -> Result<factory_api::OrderShow, String> {
    // The same check the gate makes, so a list it would refuse is not sent
    // over SSH.
    let probe = factory_api::OrderSet {
        issues: issues.to_vec(),
        only: true,
        for_seconds: None,
        reason: None,
    };
    if probe.args().is_none() {
        return Err("tehas would refuse this order".to_owned());
    }
    let list: Vec<String> = issues.iter().map(u64::to_string).collect();
    let list = list.join(",");
    let words = ["factory", "order", project, "--issues", &list, "--only"];
    order_answer(&ask(gate, &words).await?)
}

/// Clear a factory's start order, through the gate's `factory order <p>
/// clear`.
pub async fn factory_order_clear(
    gate: &Gate,
    project: &str,
) -> Result<factory_api::OrderShow, String> {
    order_answer(&ask(gate, &["factory", "order", project, "clear"]).await?)
}

/// What the gate printed for an order request, read as tehas's answer.
fn order_answer(v: &Answer) -> Result<factory_api::OrderShow, String> {
    factory_api::OrderShow::parse(v.text())
        .map_err(|_| "the gate's factory order is not an order the workshop reads".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gate that does not answer in time may have recorded the answer:
    /// that is unknown, not a failure. The bound is the test's own.
    #[tokio::test(flavor = "current_thread")]
    async fn an_answer_with_no_reply_in_time_is_unknown() {
        use factory_api::factory::{AnswerAsk, Choice};
        let ask = AnswerAsk::new(12, Choice::Retry, "alice").unwrap();
        let slow = Gate {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 5".into()],
        };
        let got = answer_within(&slow, "tehas", &ask, Duration::from_millis(100)).await;
        assert_eq!(got, Err(AnswerFault::Unknown));
    }

    /// A gate too late for a read of the token use gave nothing.
    #[tokio::test(flavor = "current_thread")]
    async fn a_late_gate_is_no_answer_of_the_token_use() {
        let slow = Gate {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 5".into()],
        };
        let limit = Duration::from_millis(100);
        let Err(late) = asked(&slow, &["usage"], &[OK], limit, None).await else {
            panic!("it answered");
        };
        assert_eq!(
            UsageFault::from(late),
            UsageFault::NoAnswer(LATE.to_owned())
        );
    }
}
