//! How industry's own services ask industry for something: through the gate,
//! as `<program> <args...> <words...>`. The workshop and the engineer both
//! ask through here, so the gate's exit codes are read in one place.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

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

/// What the gate printed for a read: JSON, which the caller reads into the
/// type it expects. The type is the caller's, since the gate answers for
/// industry (its status, its token use) as well as for a factory.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer(Value);

impl Answer {
    /// The answer as `T`.
    pub fn read<T: DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        T::deserialize(&self.0)
    }

    /// The answer as JSON text, for a reader that parses text.
    pub fn text(&self) -> String {
        self.0.to_string()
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

/// What the gate prints for `words`, once. The words are the whole request,
/// sent as they are: the gate matches the request whole, so each caller
/// names one of its forms exactly (`gate::parse` in industry). Its exit
/// code is the only thing the gate says of a read that went wrong, so the
/// reason names the verb and the code, never what it printed: a line of the
/// gate's could hold what a person typed on the machine.
pub async fn ask(gate: &Gate, words: &[&str]) -> Result<Answer, String> {
    ask_ok(gate, words, &[OK], &[]).await
}

/// The same, treating the codes in `ok` as an answer rather than a failure.
///
/// `busy` names the codes of a read that was refused rather than broken, each
/// with the reason the caller keeps: only a read that holds a lock passes
/// one, so a verb that holds none never reports a lock it never took.
pub async fn ask_ok(
    gate: &Gate,
    words: &[&str],
    ok: &[i32],
    busy: &[(i32, &str)],
) -> Result<Answer, String> {
    let mut command = tokio::process::Command::new(&gate.program);
    command
        .args(&gate.args)
        .args(words)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(TIMEOUT, command.output())
        .await
        .map_err(|_| "the gate did not answer in time".to_owned())?
        .map_err(|e| format!("{}: {e}", gate.program.display()))?;
    let asked = words.join(" ");
    match out.status.code() {
        Some(c) if ok.contains(&c) => {}
        // A refused read is asked again on the next pass, which is what a
        // failure does anyway.
        Some(c) => match busy.iter().find(|(code, _)| *code == c) {
            Some((_, why)) => return Err((*why).to_owned()),
            None => return Err(format!("the gate's {asked} exited {c}")),
        },
        None => return Err(format!("the gate's {asked} was killed")),
    }
    serde_json::from_slice(&out.stdout)
        .map(Answer)
        .map_err(|_| format!("the gate's {asked} is not JSON"))
}

/// A factory's `tehas status --json`, as the gate's `factory status <p>`
/// prints it. `tehas status --json` exits [`STATUS_FAILING`] on a failing or
/// stale factory and still prints the whole status (tehas host/docs/api.md).
/// The gate passes the code on, so that is an answer; the status's own `state` and
/// `stale` say the rest.
pub async fn factory_status(gate: &Gate, project: &str) -> Result<factory_api::Status, String> {
    let v = ask_ok(
        gate,
        &["factory", "status", project],
        &[OK, STATUS_FAILING],
        &[],
    )
    .await?;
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
    factory_api::PluginSkills::from_exit(OK, &v.text(), chat)
        .map_err(|_| "the gate's factory plugin-skills is not a list of skills".to_owned())
}
