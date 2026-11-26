//! `industry-mcp`: call a factory's read-only MCP server from a script.
//!
//! The URL comes from `MW_MCP_URL` and the key from the file
//! `MW_MCP_KEY_FILE`, never from the command line (rule 5). Beside `call`,
//! it has the skill's adapter verbs that have a tool, in the words the
//! adapter's SSH path prints.
//!
//! The two millwright verbs are the exception: what millwright decided is
//! industry's own memory, held in one tickets index for every factory of the
//! industry, so `millwright-decisions` and `millwright-inbox` read that
//! database through the settings and ask no factory's server. The factory
//! settings name the client for `call` and the factory verbs, and nothing
//! else.
//!
//! `failing-scores` reads industry's own records too: the engineer's store
//! of cycle scores, shaped by `mcp::scores`.
//!
//! `chat-send` asks no factory either: it posts to the chat (the workshop) as a
//! sender, with the address from `MW_CHAT_URL` and the sender's key from the
//! file `MW_CHAT_KEY_FILE`, and waits a bounded time for the answer.

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use factory_api::mcp as answers;
use mcp::chat::{self, Answer, Chat, ChatError};
use mcp::{Client, FactoryTool, McpError, SessionsAsk, records, records::Records, verbs};
use net::now;
use serde_json::Value;

const USAGE: &str = "usage: industry-mcp call <tool> [<json args>]
       industry-mcp status [--json]
       industry-mcp status-sweep
       industry-mcp refused <n> [<n> ...]
       industry-mcp history [--issue <n>]
       industry-mcp decisions [<n>]
       industry-mcp park-evidence <n>
       industry-mcp events [--after <cursor>] [--mark <file>]
       industry-mcp millwright-decisions [--repo <project>] [--issue <n>]
                                          [--kind <retry|change|person|ask>]
       industry-mcp millwright-inbox [--repo <project>]
       industry-mcp failing-scores [--repo <project>]
       industry-mcp chat-send <factory> [--wait <seconds>] < text
  call          the tool's structured content, one line of JSON
  status        factory_status as short lines: health, the health text,
                pause, limit, queue, one line a cycle and a planning
                session, demand, platform; at most 10 lines a list and 200
                characters a line. With --json, the answer whole, one line
                of JSON. When /mcp refuses (exit 77 below), the health page
                instead, after a first line
                `source health-page (mcp refused: <status>)`
  status-sweep  the lines of `factory status --sweep` that the factory's
                status gives: health, free, waiting, queued; when /mcp
                refuses, the same lines from the health page after that
                `source` line. No stopped lines: which issues are stopped
                is read from GitHub's labels, not from the factory
  refused       `refused <n>` for each issue named whose newest work run
                was a start the factory refused before any step; an issue
                whose run cannot be read says `not read <n>`, never
                nothing. At most 100 issues
  history       ended runs, one JSON object a line, oldest first
  decisions     the dispatcher's last n decisions (15 unless given, at most
                200), newest last, the answer whole as one line of JSON
  park-evidence why issue n's last run stopped: the step, the cap, the
                cause and the failing check lines, the answer whole as one
                line of JSON
  events        the factory's events after the cursor, one a line; the
                mark file keeps the cursor between calls
  millwright-decisions  millwright's own actions, newest first, one JSON
                record a line, with the precedent each rested on and how it
                ended; read from millwright's tickets index, not the factory
  millwright-inbox      what millwright left to a person, one JSON record a
                line, of every factory the settings allow
  failing-scores        programme input from the engineer's store: failing,
                checked scores grouped by rubric and label, one JSON group
                a line, the costliest in run time and then tokens first,
                a group only once it holds 3 cycles. Its reasons quote
                cycle records: they stay in the passes and the private
                backlog
  chat-send     the text on standard input, as a message to the factory's
                chat session from this sender; prints the session's answer
                once the turn that took it ends. Waits 300 seconds unless
                --wait says otherwise, at most 3600
  MW_MCP_URL       the factory's MCP URL: https, or plain http to a local address
  MW_MCP_KEY_FILE  a file that holds the key
  MW_SETTINGS_DIR  a directory holding industry.toml, for the two millwright
                   verbs: the index, millwright's login and the factories
  MW_MILLWRIGHT_LOGIN  the app's login (<slug>[bot]), for the two millwright
                   verbs; the workshop sets it in pi's environment
  MW_TICKETS_DB    millwright's tickets index, for the two millwright verbs,
                   when MW_SETTINGS_DIR does not say where it is
  MW_ENGINEER_DB   the engineer's store, for failing-scores, when it is not
                   /var/lib/industry-engineer/engineer.db
  MW_CHAT_URL      the chat's address, https or local http, for chat-send
  MW_CHAT_KEY_FILE a file that holds this sender's key, for chat-send
exit: 0 done, 1 failed, 64 bad argument, 69 the factory has no such tool,
      75 chat-send delivered the message but no answer came in time: do
      not send it again, 77 the MCP server refused the request (401, 403,
      405, or 502 from the proxy in front of it) and, for status and
      status-sweep, the health page did not answer either; for chat-send,
      the chat refused the key (401, 403), 78 a setting missing or wrong";

/// The most issues `refused` asks about in one call: one request each.
const REFUSED_MAX: usize = 100;

/// How many decisions `decisions` reads when no number is given, as the
/// adapter's SSH path does, and the most the tool gives.
const DECISIONS_LIMIT: u32 = 15;
const DECISIONS_MAX: u32 = 200;

/// The most pages of sessions read, so a server that keeps giving a `next`
/// cannot keep the command going.
const PAGES_MAX: usize = 100;

/// How long `chat-send` waits for the answer when `--wait` is not given. A
/// turn of the session reads the factory first, which takes minutes.
const CHAT_WAIT: Duration = Duration::from_secs(300);
/// The longest `--wait` taken, so a typo cannot keep a caller for a day.
const CHAT_WAIT_MAX: Duration = Duration::from_secs(3600);
/// How often the answer is read while the message waits.
const CHAT_POLL: Duration = Duration::from_secs(1);

enum Command {
    Call {
        tool: String,
        args: Value,
    },
    Status {
        json: bool,
    },
    StatusSweep,
    Refused {
        issues: Vec<u64>,
    },
    History {
        issue: Option<u64>,
    },
    FactoryDecisions {
        limit: u32,
    },
    ParkEvidence {
        issue: u64,
    },
    Events {
        after: Option<String>,
        mark: Option<PathBuf>,
    },
    Decisions {
        project: Option<String>,
        issue: Option<u64>,
        kinds: Vec<String>,
    },
    Inbox {
        project: Option<String>,
    },
    Scores {
        project: Option<String>,
    },
    ChatSend {
        factory: String,
        wait: Duration,
    },
}

/// The flags of the two millwright verbs, read in order and once each.
#[derive(Default)]
struct Filter {
    project: Option<String>,
    issue: Option<u64>,
    kind: Option<String>,
}

/// A project name as the settings name a factory: a name is lowercase
/// letters, digits and single hyphens, so nothing reaches the SQL as syntax.
fn checked_project(s: &str) -> Result<String, String> {
    let ok = settings::is_name(s);
    if ok {
        Ok(s.to_owned())
    } else {
        Err(format!("not a project name: {s}"))
    }
}

/// An issue number, digits only, as the adapter's check: no sign, no zero.
fn checked_issue(n: &str) -> Result<u64, String> {
    match n.parse::<u64>() {
        Ok(v) if !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) => Ok(v),
        _ => Err(format!("not an issue number: {n}")),
    }
}

/// The flags of one millwright verb: a project, an issue, a kind.
fn flags(verb: &str, rest: &[String], issue: bool) -> Result<Filter, String> {
    let mut got = Filter::default();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let mut take = |what: &str| {
            it.next()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("{what} {flag} needs a value"))
        };
        match flag.as_str() {
            "--repo" if got.project.is_none() => {
                got.project = Some(checked_project(take(verb)?)?);
            }
            "--issue" if got.issue.is_none() => {
                // The inbox has no issue to filter: a ticket is left to a
                // person or it is not.
                if !issue {
                    return Err(format!("{verb} takes no --issue"));
                }
                got.issue = Some(checked_issue(take(verb)?)?);
            }
            "--kind" if got.kind.is_none() => {
                if !issue {
                    return Err(format!("{verb} takes no --kind"));
                }
                let k = take(verb)?;
                if !records::is_kind(k) {
                    return Err(format!(
                        "not a kind: {k}; it is one of {}",
                        records::KINDS.join(", ")
                    ));
                }
                got.kind = Some(k.clone());
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(got)
}

fn parse(args: &[String]) -> Result<Command, String> {
    match args {
        [verb, tool, rest @ ..] if verb == "call" && !tool.is_empty() && rest.len() <= 1 => {
            let args = match rest.first() {
                None => Value::Object(Default::default()),
                Some(text) => match serde_json::from_str::<Value>(text) {
                    Ok(v @ Value::Object(_)) => v,
                    _ => return Err("the arguments are not a JSON object".into()),
                },
            };
            Ok(Command::Call {
                tool: tool.clone(),
                args,
            })
        }
        [verb] if verb == "status" => Ok(Command::Status { json: false }),
        [verb, flag] if verb == "status" && flag == "--json" => Ok(Command::Status { json: true }),
        [verb] if verb == "status-sweep" => Ok(Command::StatusSweep),
        [verb, rest @ ..] if verb == "refused" && !rest.is_empty() => {
            if rest.len() > REFUSED_MAX {
                return Err(format!("refused takes at most {REFUSED_MAX} issues"));
            }
            let issues = rest
                .iter()
                .map(|n| checked_issue(n))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Command::Refused { issues })
        }
        [verb] if verb == "history" => Ok(Command::History { issue: None }),
        [verb, flag, n] if verb == "history" && flag == "--issue" => {
            // Digits only, as the SSH path's check: no sign, no leading zero.
            match n.parse::<u64>() {
                Ok(v) if !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) => {
                    Ok(Command::History { issue: Some(v) })
                }
                _ => Err(format!("not an issue number: {n}")),
            }
        }
        [verb] if verb == "decisions" => Ok(Command::FactoryDecisions {
            limit: DECISIONS_LIMIT,
        }),
        [verb, n] if verb == "decisions" => {
            let limit = checked_issue(n)
                .ok()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n <= DECISIONS_MAX)
                .ok_or_else(|| format!("not a number from 1 to {DECISIONS_MAX}: {n}"))?;
            Ok(Command::FactoryDecisions { limit })
        }
        [verb, n] if verb == "park-evidence" => Ok(Command::ParkEvidence {
            issue: checked_issue(n)?,
        }),
        [verb, rest @ ..] if verb == "events" => {
            let (mut after, mut mark) = (None, None);
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let value = it
                    .next()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--after" if after.is_none() => after = Some(value.clone()),
                    "--mark" if mark.is_none() => mark = Some(PathBuf::from(value)),
                    _ => return Err(USAGE.into()),
                }
            }
            Ok(Command::Events { after, mark })
        }
        [verb, rest @ ..] if verb == "millwright-decisions" => {
            let f = flags(verb, rest, true)?;
            Ok(Command::Decisions {
                project: f.project,
                issue: f.issue,
                kinds: f.kind.into_iter().collect(),
            })
        }
        [verb, rest @ ..] if verb == "millwright-inbox" => {
            let f = flags(verb, rest, false)?;
            Ok(Command::Inbox { project: f.project })
        }
        [verb, rest @ ..] if verb == "failing-scores" => {
            let f = flags(verb, rest, false)?;
            Ok(Command::Scores { project: f.project })
        }
        [verb, factory, rest @ ..] if verb == "chat-send" => {
            if !settings::is_name(factory) {
                return Err(format!("not a factory name: {factory}"));
            }
            let wait = match rest {
                [] => CHAT_WAIT,
                [flag, n] if flag == "--wait" => match n.parse::<u64>() {
                    Ok(s) if s > 0 && n.bytes().all(|b| b.is_ascii_digit()) => {
                        let wait = Duration::from_secs(s);
                        if wait > CHAT_WAIT_MAX {
                            return Err(format!(
                                "--wait is at most {} seconds",
                                CHAT_WAIT_MAX.as_secs()
                            ));
                        }
                        wait
                    }
                    _ => return Err(format!("not a number of seconds: {n}")),
                },
                _ => return Err(USAGE.into()),
            };
            Ok(Command::ChatSend {
                factory: factory.clone(),
                wait,
            })
        }
        _ => Err(USAGE.into()),
    }
}

/// The client the environment names, with the words a refusal names it by:
/// the URL dialed and the key file's basename, never its path's directories
/// or its key. Anything missing stops here, before a request is made (rule 2).
fn client() -> Result<(Client, String), String> {
    let url = std::env::var("MW_MCP_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or("MW_MCP_URL is not set")?;
    let path = std::env::var("MW_MCP_KEY_FILE")
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or("MW_MCP_KEY_FILE is not set")?;
    let key = std::fs::read_to_string(&path)
        .map_err(|e| format!("MW_MCP_KEY_FILE {path}: {e}"))?
        .trim()
        .to_owned();
    if key.is_empty() {
        return Err(format!("MW_MCP_KEY_FILE {path} is empty"));
    }
    let client = Client::new(&url, key).map_err(|e| format!("MW_MCP_URL: {e}"))?;
    Ok((client, dialed(&url, &path)))
}

/// How a refused request names the pair it used, so a key sent to the wrong
/// factory shows as such: the URL and the key file's basename.
fn dialed(url: &str, key_file: &str) -> String {
    let base = std::path::Path::new(key_file)
        .file_name()
        .map_or_else(|| key_file.to_owned(), |b| b.to_string_lossy().into_owned());
    format!("MW_MCP_URL {url}, MW_MCP_KEY_FILE {base}")
}

/// The mark of a setting that is missing or malformed, so `main` can give
/// the exit code 78 for it.
const MISSING: &str = "setting: ";

/// The settings the two millwright verbs read: where the index is, whose
/// actions it holds, and which factories the caller may ask about.
struct Millwright {
    db: PathBuf,
    login: String,
    /// The factories millwright decides for, with the bot whose park ends a
    /// decision: a park comment is the factory's, never millwright's.
    factories: Vec<(String, String)>,
    /// Whether industry runs the engineer, whose store `failing-scores` reads.
    engineer: bool,
}

/// Read the millwright settings from `MW_SETTINGS_DIR`, the directory that
/// holds `industry.toml` and `factories/`. A missing or malformed setting
/// stops the verb before it reads a record (rule 2).
fn millwright() -> Result<Millwright, String> {
    let dir = std::env::var("MW_SETTINGS_DIR")
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| format!("{MISSING}MW_SETTINGS_DIR is not set"))?;
    let at = PathBuf::from(dir);
    // The tickets index is the one the settings name, or `MW_TICKETS_DB` for
    // a run that names it itself.
    let db = match std::env::var("MW_TICKETS_DB") {
        Ok(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => None,
    };
    let settings = settings::load(&at).map_err(|p| format!("{MISSING}{}", p.0.join("\n")))?;
    let m = settings
        .millwright
        .clone()
        .ok_or_else(|| format!("{MISSING}industry.toml has no [millwright]"))
        .map_err(|p| format!("{MISSING}{p}"))?;
    // Millwright is the app, and the workshop that resolved the app's login
    // (GitHub's `GET /app`) gives it to pi as MW_MILLWRIGHT_LOGIN. This verb
    // asks GitHub for nothing, so it reads that.
    let login = std::env::var("MW_MILLWRIGHT_LOGIN")
        .ok()
        .filter(|l| queue::login::is_login(queue::login::login_slug(l)))
        .ok_or_else(|| {
            format!(
                "{MISSING}MW_MILLWRIGHT_LOGIN is not set to the app's login (the workshop sets it)"
            )
        })?;
    // Each factory's bot is the same app unless the factory has one of its
    // own (`[github]` in its `factory.toml`): tehas acts as it too, as the
    // engineer reads it. A park is told from millwright's own comments by
    // its marker, which the index reads into park_sig. The factories'
    // `instance.env` no longer names a bot.
    let factories: Vec<(String, String)> = m
        .factories
        .keys()
        .map(|name| (name.clone(), settings.bot_of(name, &login)))
        .collect();
    Ok(Millwright {
        db: db.unwrap_or(m.tickets),
        login,
        factories,
        engineer: settings.engineer_on(),
    })
}

impl Millwright {
    /// The projects whose records the caller may read.
    fn names(&self) -> Vec<String> {
        self.factories.iter().map(|(n, _)| n.clone()).collect()
    }

    /// The bot of one factory, `""` when its settings do not name one: with
    /// no bot no park counts, so a decision says how its ticket ended and
    /// nothing more.
    fn bot(&self, project: &str) -> &str {
        self.factories
            .iter()
            .find(|(n, _)| n == project)
            .map(|(_, b)| b.as_str())
            .unwrap_or("")
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse(&args) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-mcp: {why}");
            return ExitCode::from(64);
        }
    };
    // The millwright verbs answer from industry's own records, so they need
    // neither the factory's URL nor its key, and a factory that is down does
    // not hide what was decided.
    if let Command::Decisions { .. } | Command::Inbox { .. } | Command::Scores { .. } = command {
        let done = match &command {
            Command::Scores { project } => scores_verb(project.as_deref()),
            _ => records_verb(&command),
        };
        return match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("industry-mcp: {why}");
                // A setting that is missing or malformed is 78, as it is for
                // the factory verbs; anything else that went wrong is 1.
                ExitCode::from(if why.starts_with(MISSING) { 78 } else { 1 })
            }
        };
    }
    if let Command::ChatSend { factory, wait } = &command {
        return chat_send(factory, *wait).await;
    }
    let (client, pair) = match client() {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-mcp: {why}");
            return ExitCode::from(78);
        }
    };
    match run(&client, command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Mcp(tool, e @ McpError::Refused(_))) => {
            eprintln!("industry-mcp: {tool}: {e} ({pair})");
            ExitCode::from(77)
        }
        Err(Failure::Mcp(tool, e)) => {
            eprintln!("industry-mcp: {tool}: {e}");
            ExitCode::from(match e {
                McpError::Unavailable(_) => 69,
                McpError::Refused(_) => 77,
                McpError::Failed(_) | McpError::Unreadable(_) => 1,
            })
        }
        Err(Failure::Other(why)) => {
            eprintln!("industry-mcp: {why}");
            ExitCode::from(1)
        }
    }
}

/// The chat client the environment names, and the words a refusal names it
/// by. Anything missing stops here, before a request is made (rule 2).
fn chat_client() -> Result<(Chat, String), String> {
    let url = std::env::var("MW_CHAT_URL")
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or("MW_CHAT_URL is not set")?;
    let path = std::env::var("MW_CHAT_KEY_FILE")
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or("MW_CHAT_KEY_FILE is not set")?;
    let key = std::fs::read_to_string(&path)
        .map_err(|e| format!("MW_CHAT_KEY_FILE {path}: {e}"))?
        .trim()
        .to_owned();
    if key.is_empty() {
        return Err(format!("MW_CHAT_KEY_FILE {path} is empty"));
    }
    let chat = Chat::new(&url, key).map_err(|e| format!("MW_CHAT_URL: {e}"))?;
    let base = std::path::Path::new(&path)
        .file_name()
        .map_or_else(|| path.clone(), |b| b.to_string_lossy().into_owned());
    Ok((chat, format!("MW_CHAT_URL {url}, MW_CHAT_KEY_FILE {base}")))
}

/// The message on standard input: text, not only blank, and no longer than
/// the chat takes. Read only up to one byte past that bound.
fn chat_text() -> Result<String, String> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(chat::TEXT_MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("standard input: {e}"))?;
    if bytes.len() > chat::TEXT_MAX {
        return Err(format!("a message is at most {} bytes", chat::TEXT_MAX));
    }
    let text = String::from_utf8(bytes).map_err(|_| "the message is not UTF-8".to_owned())?;
    if text.trim().is_empty() {
        return Err("the message on standard input is empty".into());
    }
    Ok(text)
}

/// `chat-send`: post the message, then read its answer until the turn that
/// took it ends or `wait` runs out. Once posted, the message is delivered
/// whatever comes after, and every failure says so, so a caller does not
/// send it twice.
async fn chat_send(factory: &str, wait: Duration) -> ExitCode {
    let fail = |code: u8, why: &str| {
        eprintln!("industry-mcp: chat-send: {why}");
        ExitCode::from(code)
    };
    let (chat, pair) = match chat_client() {
        Ok(c) => c,
        Err(why) => return fail(78, &why),
    };
    let text = match chat_text() {
        Ok(t) => t,
        Err(why) => return fail(64, &why),
    };
    let id = match chat.send(factory, &text).await {
        Ok(id) => id,
        Err(e @ ChatError::Refused(_)) => return fail(77, &format!("{e} ({pair})")),
        Err(e) => return fail(1, &format!("{factory}: {e}; the message was not delivered")),
    };
    let delivered = format!("message {id} was delivered to {factory}");
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let last = match chat.answer(factory, id).await {
            Ok(Answer::Answered(answer)) => {
                if !answer.is_empty() {
                    if answer.ends_with('\n') {
                        print!("{answer}");
                    } else {
                        println!("{answer}");
                    }
                }
                return ExitCode::SUCCESS;
            }
            Ok(Answer::Waiting) => None,
            Err(e @ ChatError::Refused(_)) => {
                return fail(77, &format!("{delivered}, but {e} ({pair})"));
            }
            Err(ChatError::NotFound) => {
                return fail(1, &format!("{delivered}, but the chat no longer knows it"));
            }
            // The chat may be restarting; the bound below still holds.
            Err(ChatError::Failed(why)) => Some(why),
        };
        let now = tokio::time::Instant::now();
        if now >= deadline {
            let why = last.map(|w| format!(" (the last read failed: {w})"));
            return fail(
                75,
                &format!(
                    "{delivered}; no answer in {} seconds{}. Do not send it again: \
                     the session answers it in the chat",
                    wait.as_secs(),
                    why.unwrap_or_default()
                ),
            );
        }
        tokio::time::sleep(CHAT_POLL.min(deadline - now)).await;
    }
}

enum Failure {
    Mcp(String, McpError),
    Other(String),
}

async fn call(client: &Client, tool: &str, args: Value) -> Result<Value, Failure> {
    client
        .call(tool, args)
        .await
        .map_err(|e| Failure::Mcp(tool.to_owned(), e))
}

/// The failure of a named read of `tool`. An answer that does not read says
/// so in its own words, which name the tool.
fn failed(tool: FactoryTool) -> impl Fn(McpError) -> Failure {
    move |e| match e {
        McpError::Unreadable(why) => Failure::Other(why),
        e => Failure::Mcp(tool.name().to_owned(), e),
    }
}

/// The runs of a `history` read, gathered page by page. A run is kept once,
/// by its `id` (the whole run when it has none), so a page the factory gives
/// twice is not counted twice (#1104). For one issue, a run that names
/// another is left out: a factory that did not filter does not lend its runs
/// the issue asked about.
struct History {
    issue: Option<u64>,
    seen: std::collections::HashSet<String>,
    runs: Vec<Value>,
}

impl History {
    fn new(issue: Option<u64>) -> History {
        History {
            issue,
            seen: std::collections::HashSet::new(),
            runs: Vec::new(),
        }
    }

    /// Keep the runs of `page` not seen before, and say how many runs of the
    /// page were new, kept or not: a page of another issue's runs still moves
    /// the read on.
    fn add(&mut self, page: Vec<Value>) -> usize {
        let mut new = 0;
        for run in page {
            let key = match run.get("id").and_then(Value::as_str) {
                Some(id) => format!("id {id}"),
                None => format!("run {run}"),
            };
            if !self.seen.insert(key) {
                continue;
            }
            new += 1;
            if let (Some(want), Some(got)) = (self.issue, run.get("issue").and_then(Value::as_u64))
                && want != got
            {
                continue;
            }
            self.runs.push(run);
        }
        new
    }
}

/// The sweep's lines over `/mcp`.
async fn status_sweep(client: &Client) -> Result<Vec<String>, Failure> {
    let status = client.status().await.map_err(failed(FactoryTool::Status))?;
    let status = status.status().map_err(Failure::Other)?;
    verbs::sweep(&status).map_err(Failure::Other)
}

/// The `refused` lines of `issues`. The word adds to a stop and nothing
/// else. A read that fails, or an answer that does not list its sessions,
/// says the issue as not read: a missing line could be read as a refusal
/// the factory did not make, which no silence in its place can rule out.
async fn refused_starts(client: &Client, issues: &[u64]) -> Vec<String> {
    let mut newest = std::collections::BTreeMap::new();
    let mut unread = Vec::new();
    for &n in issues {
        let ask = SessionsAsk {
            issue: Some(n),
            work_only: true,
            limit: Some(1),
            ..SessionsAsk::default()
        };
        match client.sessions(&ask).await {
            Ok(page) => match page.sessions {
                // No run at all is the factory's own answer: it started
                // nothing, so there is no refusal to word.
                Some(runs) => {
                    if let Some(run) = runs.into_iter().next() {
                        newest.insert(n, run);
                    }
                }
                None => unread.push(n),
            },
            Err(_) => unread.push(n),
        }
    }
    let mut lines = verbs::refused(&newest);
    lines.extend(unread.into_iter().map(verbs::not_read));
    lines
}

fn print_lines(lines: &[String]) {
    for line in lines {
        println!("{line}");
    }
}

/// The health page, read after `/mcp` refused with `code`. A page that does
/// not answer either leaves the refusal as the command's failure, with the
/// page's own reason said first.
async fn health_page(client: &Client, code: u16) -> Result<Value, Failure> {
    client.health_page().await.map_err(|e| {
        eprintln!("industry-mcp: {e}");
        Failure::Mcp(FactoryTool::Status.name().into(), McpError::Refused(code))
    })
}

async fn run(client: &Client, command: Command) -> Result<(), Failure> {
    match command {
        Command::Call { tool, args } => {
            println!("{}", call(client, &tool, args).await?);
        }
        Command::Status { json } => {
            match client.status().await.map_err(failed(FactoryTool::Status)) {
                Err(Failure::Mcp(_, McpError::Refused(code))) => {
                    let page = health_page(client, code).await?;
                    println!("source health-page (mcp refused: {code})");
                    if json {
                        println!("{page}");
                    } else {
                        let status = answers::status_of_health(&page, now())
                            .and_then(|s| answers::StatusLines::read(&s))
                            .map_err(Failure::Other)?;
                        print_lines(&verbs::status_lines(&status).map_err(Failure::Other)?);
                    }
                }
                Ok(status) if !json => {
                    let status = status.lines().map_err(Failure::Other)?;
                    print_lines(&verbs::status_lines(&status).map_err(Failure::Other)?);
                }
                got => println!("{}", got?),
            }
        }
        Command::StatusSweep => match status_sweep(client).await {
            Err(Failure::Mcp(_, McpError::Refused(code))) => {
                let page = health_page(client, code).await?;
                print_lines(&verbs::health_sweep(&page, now(), code).map_err(Failure::Other)?);
            }
            got => print_lines(&got?),
        },
        Command::Refused { issues } => print_lines(&refused_starts(client, &issues).await),
        Command::History { issue } => {
            // `factory_issue` would tell the story in one call, but it is a
            // tool error for an issue that never ran, and that would read as
            // a factory that did not answer. The sessions filter is empty.
            let mut runs = History::new(issue);
            let mut before: Option<String> = None;
            let mut pages = 0;
            loop {
                if pages == PAGES_MAX {
                    eprintln!(
                        "industry-mcp: history: stopped at {PAGES_MAX} pages with more to come; older runs are not shown"
                    );
                    break;
                }
                pages += 1;
                let ask = SessionsAsk {
                    issue,
                    limit: Some(200),
                    before: before.clone(),
                    ..SessionsAsk::default()
                };
                let page = client
                    .session_lines(&ask)
                    .await
                    .map_err(failed(FactoryTool::Sessions))?;
                let added = runs.add(page.sessions);
                let Some(next) = page.next else { break };
                // A page that brings no run not seen before is a factory that
                // did not take the cursor: the next one would be the same.
                if added == 0 || before.as_deref() == Some(next.as_str()) {
                    eprintln!(
                        "industry-mcp: history: page {pages} brought no new run for the cursor {next:?}; stopped there"
                    );
                    break;
                }
                before = Some(next);
            }
            let runs = runs.runs;
            // The server gives the newest first; `tehas history` the oldest.
            for run in runs.iter().rev().filter(|r| answers::session_ended(r)) {
                println!("{}", answers::history_line(run, issue));
            }
        }
        Command::FactoryDecisions { limit } => {
            let tool = FactoryTool::Decisions;
            println!(
                "{}",
                client.decisions_text(limit).await.map_err(failed(tool))?
            );
        }
        Command::ParkEvidence { issue } => {
            let tool = FactoryTool::Park;
            println!("{}", client.park_text(issue).await.map_err(failed(tool))?);
        }
        Command::Events { after, mark } => {
            let after = after.or_else(|| {
                mark.as_ref()
                    .and_then(|m| std::fs::read_to_string(m).ok())
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            });
            let page = client
                .events(after.as_deref())
                .await
                .map_err(failed(FactoryTool::Events))?;
            for event in &page.events {
                println!("{event}");
            }
            if let (Some(m), Some(next)) = (&mark, page.cursor()) {
                if let Some(dir) = m.parent().filter(|d| !d.as_os_str().is_empty()) {
                    let _ = std::fs::create_dir_all(dir);
                }
                std::fs::write(m, format!("{next}\n"))
                    .map_err(|e| Failure::Other(format!("--mark {}: {e}", m.display())))?;
            }
        }
        // Handled in `main`, which does not make a client for them.
        Command::Decisions { .. }
        | Command::Inbox { .. }
        | Command::Scores { .. }
        | Command::ChatSend { .. } => {}
    }
    Ok(())
}

/// The one SQL statement of the decisions: the comments of `projects` that
/// carry a decision, newest first. `Index::past` is not used: it keeps only a
/// decision that started a cycle, and the records answer for `person` and `ask`
/// too. The author is narrowed by its fold (`queue::login::login_fold`) and then
/// decided in Rust with [`queue::login::same_login`], not matched by SQL's `=`
/// alone: the index holds the login GitHub returned and the settings hold what
/// a person typed, and a record that silently vanished over a letter's case or
/// a `[bot]` is the failure these verbs exist to prevent. `?1` is the issue
/// when one is named; then the projects; then the fold of each login asked
/// for; then the limit.
fn decision_sql(projects: usize, folded: usize) -> String {
    let marks = |from: usize, count: usize| {
        (0..count)
            .map(|i| format!("?{}", from + i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    // The projects, then the fold of each login asked for, then the limit:
    // each block is numbered from the one before it.
    let projects_at = 2;
    let fold_at = projects_at + projects;
    let limit_at = fold_at + folded;
    format!(
        "SELECT c.project, c.number, c.id, c.created_at, c.body,
           lower(replace(c.author, '[bot]', '')),
           t.pull, t.state, t.state_reason, t.merged, t.labels, c.decision, c.author_kind
         FROM comments c JOIN tickets t ON t.project = c.project AND t.number = c.number
         WHERE c.project IN ({projects})
           AND (c.author_kind = 'ours'
             OR (c.author_kind = 'legacy' AND lower(replace(c.author, '[bot]', '')) IN ({folds})))
           AND c.decision IS NOT NULL
           AND (?1 IS NULL OR c.number = ?1)
         ORDER BY c.created_at DESC, c.id DESC LIMIT ?{limit}",
        projects = marks(projects_at, projects),
        folds = marks(fold_at, folded),
        limit = limit_at,
    )
}

/// The one SQL statement of the inbox: the tickets of `projects` that carry
/// `label`, newest first, with the last comment written on each. Issues only:
/// millwright parks issues, so a pull request is not the caller's inbox, as
/// the reader of the index's own `github` filters them out.
fn inbox_sql(projects: usize) -> String {
    let marks = (0..projects)
        .map(|i| format!("?{}", i + 3))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "SELECT t.project, t.number, t.title, t.state, t.pull, t.state_reason,
           t.merged, t.labels, t.updated_at,
           (SELECT c.id FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT c.author FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT c.created_at FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT c.body FROM comments c WHERE c.project = t.project AND c.number = t.number
             ORDER BY c.created_at DESC, c.id DESC LIMIT 1),
           (SELECT count(*) FROM comments l WHERE l.project = t.project AND l.number = t.number
             AND l.body LIKE ?1)
         FROM tickets t
         WHERE t.project IN ({marks}) AND t.pull = 0
         ORDER BY t.updated_at DESC, t.number DESC LIMIT ?2"
    )
}

/// The most decisions and inbox tickets read of one factory.
const RECORDS_MAX: u64 = records::RECORDS_MAX;

/// The most projects one statement is given, well under SQLite's own bound.
const PROJECTS_MAX: usize = 64;

/// The tickets index of the settings, read for the two millwright verbs.
struct Store {
    db: rusqlite::Connection,
}

/// The arguments of one statement, in the order its `?n` are numbered.
struct Arguments<'a> {
    /// Each argument as a reference to the value the caller holds. A `&str`
    /// is held as the `&str` itself, which is what rusqlite binds: a `&&str`
    /// is not `ToSql`, and a `&&&str`, what `with` of a `&str` gives, neither.
    args: Vec<Arg<'a>>,
}

/// One argument of a statement.
enum Arg<'a> {
    Value(&'a dyn rusqlite::ToSql),
    Text(&'a str),
}

impl<'a> Arguments<'a> {
    fn new() -> Arguments<'a> {
        Arguments { args: Vec::new() }
    }

    fn with<T: rusqlite::ToSql>(mut self, value: &'a T) -> Arguments<'a> {
        self.args.push(Arg::Value(value));
        self
    }

    /// A text argument. rusqlite binds `&str` directly; `with` on a `&str`
    /// would push a `&&&str`, which binds to nothing and fails at run time.
    fn text(mut self, value: &'a str) -> Arguments<'a> {
        self.args.push(Arg::Text(value));
        self
    }

    /// The projects at the end of the list, the `IN (...)` of the statement.
    fn many(mut self, projects: &'a [String]) -> Arguments<'a> {
        self.args.extend(projects.iter().map(|p| Arg::Value(p)));
        self
    }

    /// The arguments in the order the statement numbers them, which is what
    /// rusqlite's `query` and `query_row` take.
    fn as_params(&self) -> Vec<&dyn rusqlite::ToSql> {
        self.args
            .iter()
            .map(|a| match a {
                Arg::Value(v) => *v,
                Arg::Text(t) => t as &dyn rusqlite::ToSql,
            })
            .collect()
    }
}

/// One statement, its arguments, and its rows, read whole.
trait PrepareAndMap {
    fn prepare_and_map<T>(
        &self,
        sql: &str,
        args: Arguments<'_>,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, String>;
}

impl PrepareAndMap for rusqlite::Connection {
    fn prepare_and_map<T>(
        &self,
        sql: &str,
        args: Arguments<'_>,
        map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    ) -> Result<Vec<T>, String> {
        let mut stmt = self.prepare(sql).map_err(|e| format!("{sql}: {e}"))?;
        // rusqlite takes each argument as a reference to what implements
        // `ToSql`, which for a text argument is the `&str` it holds.
        let bound = args.as_params();
        let rows = stmt
            .query_map(bound.as_slice(), map)
            .map_err(|e| format!("{sql}: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    }
}

impl Store {
    /// Open the index read of itself. The schema is millwright's: a database
    /// that is not one is refused, not answered empty (rule 2).
    fn open(path: &std::path::Path) -> Result<Store, String> {
        let db =
            rusqlite::Connection::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let tables: i64 = db
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table'
                   AND name IN ('tickets', 'comments')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if tables != 2 {
            return Err(format!(
                "{}: not millwright's tickets index (no tickets and comments)",
                path.display()
            ));
        }
        // Schema 1 kept comments by GitHub's number and their markers in
        // the text; millwright empties such an index when its next run
        // opens it and reads it again (I4 slice 14).
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if version < 2 {
            return Err(format!(
                "{}: millwright's tickets index of an older schema; its next run reads it again",
                path.display()
            ));
        }
        Ok(Store { db })
    }

    /// Whether millwright's last sync of `project` left more of its history
    /// to read (the index's `more` cursor).
    fn catching_up(&self, project: &str) -> Result<bool, String> {
        let rows = self.db.prepare_and_map(
            "SELECT since FROM cursors WHERE project = ?1 AND what = 'more'",
            Arguments::new().text(project),
            |r| r.get::<_, String>(0),
        )?;
        Ok(rows.iter().any(|s| s == "1"))
    }

    /// Whether the index holds the ticket `issue` of `project`.
    fn holds(&self, project: &str, issue: u64) -> Result<bool, String> {
        let issue = stored(issue, "number", format_args!("ticket {project}#{issue}"))?;
        let n: i64 = self
            .db
            .query_row(
                "SELECT count(*) FROM tickets WHERE project = ?1 AND number = ?2",
                rusqlite::params![project, issue],
                |r| r.get(0),
            )
            .map_err(|e| format!("tickets: {e}"))?;
        Ok(n > 0)
    }

    /// The bot's parks on `issue` written after `after`, oldest first. The
    /// author is matched on its fold, which is what the statement's `=` can
    /// reach, and then with `same_login`, which is what an account means: the
    /// same rows answer both whether the decision was parked and what its sig
    /// is, so one comment cannot say parked and another give the sig.
    fn parks_of_bot(
        &self,
        project: &str,
        issue: u64,
        after: &str,
        bot: &str,
        me: &str,
    ) -> Result<Vec<String>, String> {
        let fold = queue::login::login_fold(bot);
        // The factory's bot is millwright's App, `ours`, or an App of its
        // own: a Bot account of the id millwright's last run read for it by
        // its login (the index's `bot-id`), never its login. With no id
        // known, no comment is that bot's. A comment a 1.x index brought
        // over is told by its login, for one release.
        let bot_is_me = i64::from(queue::login::same_login(bot, me));
        let bot_id = self.bot_id(project)?;
        let issue = stored(issue, "number", format_args!("ticket {project}#{issue}"))?;
        let rows = self.db.prepare_and_map(
            "SELECT p.park_sig FROM comments p
               JOIN tickets pt ON pt.project = p.project AND pt.number = p.number
             WHERE p.project = ?1 AND p.number = ?2 AND p.created_at > ?3
               AND ((?5 = 1 AND p.author_kind = 'ours')
                 OR (?5 = 0 AND p.author_kind = 'bot' AND p.author_id = ?6)
                 OR (p.author_kind = 'legacy' AND lower(replace(p.author, '[bot]', '')) = ?4))
               AND pt.pull = 0 AND p.park_sig IS NOT NULL
             ORDER BY p.created_at ASC, p.id ASC",
            Arguments::new()
                .text(project)
                .with(&issue)
                .text(after)
                .text(&fold)
                .with(&bot_is_me)
                .with(&bot_id),
            |r| r.get::<_, Option<String>>(0),
        )?;
        Ok(rows
            .into_iter()
            // A row whose column holds no sig is not a park the record can
            // answer for, whatever it was written as.
            .filter_map(|sig| sig.filter(|s| records::is_sig(s)))
            .collect())
    }

    /// The id of the factory's own App's bot account, as millwright's last
    /// run read it; None where none was read.
    fn bot_id(&self, project: &str) -> Result<Option<String>, String> {
        let rows = self.db.prepare_and_map(
            "SELECT since FROM cursors WHERE project = ?1 AND what = 'bot-id'",
            Arguments::new().text(project),
            |r| r.get::<_, String>(0),
        )?;
        Ok(rows.into_iter().next())
    }

    /// The comments of `project`s `issue`, oldest first, at most
    /// [`records::COMMENTS_MAX`], each with its marker line taken off.
    fn comments(&self, project: &str, issue: u64) -> Result<Vec<records::Said>, String> {
        let limit = records::COMMENTS_MAX as i64;
        let name = format!("ticket {project}#{issue}");
        let issue = stored(issue, "number", &name)?;
        let rows = self.db.prepare_and_map(
            "SELECT id, author, created_at, body FROM comments
                 WHERE project = ?1 AND number = ?2
                 ORDER BY created_at DESC, id DESC LIMIT ?3",
            Arguments::new().with(&project).with(&issue).with(&limit),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )?;
        let mut out: Vec<records::Said> = rows
            .into_iter()
            .map(|(id, by, at, body)| records::Said {
                id,
                by,
                at,
                text: records::said_text(&body),
            })
            .collect();
        out.reverse();
        Ok(out)
    }
}

impl records::Records for Store {
    /// Millwright's decisions, newest first, each with the precedent its
    /// comment named and how it ended. The park that ends a decision is one of
    /// `bot`'s comments, of the same kind of ticket, as the index's own
    /// `Index::past` reads it, and it is the same comment that gives the
    /// record its sig.
    fn decisions(
        &self,
        projects: &[String],
        me: &str,
        bot: &str,
        limit: u64,
    ) -> Result<Vec<records::Decision>, String> {
        let projects = bounded(projects)?;
        // Read the rows whole before anything else is prepared: rusqlite lets
        // one statement read at a time on a connection, and a decision's
        // comments are read after.
        let issue: Option<i64> = None;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        // The fold narrows the rows in SQL and Rust decides from them: the
        // index holds what GitHub returned and the settings hold what a person
        // typed, and GitHub's logins care for neither the case of a letter nor
        // the App's `[bot]`. Two folds: millwright's own comments, and the bot's
        // parks, read again per decision.
        let rows = self.db.prepare_and_map(
            &decision_sql(projects.len(), 2),
            Arguments::new()
                .with(&issue)
                .many(&projects)
                .text(&queue::login::login_fold(me))
                .text(&queue::login::login_fold(bot))
                .with(&limit),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, bool>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                    r.get::<_, String>(12)?,
                ))
            },
        )?;
        let mut out = Vec::with_capacity(rows.len());
        for (
            project,
            issue,
            comment,
            at,
            body,
            folded,
            pull,
            state,
            reason,
            merged,
            labels,
            action,
            kind,
        ) in rows
        {
            // Millwright's own are the App's account, `ours`; a comment a
            // 1.x index brought over is told by its login, for one release.
            if kind != "ours" && !queue::login::same_login(&folded, me) {
                continue;
            }
            let row = format!("decision {comment} of {project}#{issue}");
            let issue = unsigned(issue, "number", &row)?;
            // The action is the word of millwright's marker on the comment,
            // which the index read from the markers the adapter gave
            // (I4 slice 14), as millwright wrote it: what it did. A word
            // that is none of millwright's actions is no record.
            if !records::is_kind(&action) {
                continue;
            }
            let precedents = records::cited(&body, &project, issue, |p, n| {
                self.holds(p, n).unwrap_or(false)
            });
            let comments = self.comments(&project, issue)?;
            // The park that ended the decision, and the sig it carries, come
            // from one read of the same rows: the bot's own parks of this
            // ticket written after the decision.
            let parks = self.parks_of_bot(&project, issue, &at, bot, me)?;
            let then = records::then(!parks.is_empty(), || {
                queue::ticket::resolution(pull, &state, reason.as_deref(), merged, &labels)
            });
            // The decision's own comment carries no sig: the park does.
            let sig = parks.into_iter().next();
            out.push(records::Decision {
                sig,
                project,
                issue,
                comment,
                action,
                at,
                then,
                precedents,
                comments,
            });
        }
        Ok(out)
    }

    /// The tickets of `projects` that carry the stop label, newest first.
    fn left(
        &self,
        projects: &[String],
        label: &str,
        limit: u64,
    ) -> Result<Vec<records::Left>, String> {
        let projects = bounded(projects)?;
        let like = format!("%{label}%");
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = self.db.prepare_and_map(
            &inbox_sql(projects.len()),
            Arguments::new().text(&like).with(&limit).many(&projects),
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                ))
            },
        )?;
        rows.into_iter()
            // The labels are kept as JSON, so a read that does not parse is
            // no ticket at all rather than one with no labels (rule 2).
            .filter(|(_, _, _, _, _, _, _, labels, _, _, _, _, _)| {
                serde_json::from_str::<Vec<String>>(labels).is_ok()
            })
            .filter(|(_, _, _, _, _, _, _, labels, _, _, _, _, _)| {
                records::has_label(labels, label)
            })
            .map(
                |(
                    project,
                    issue,
                    title,
                    state,
                    pull,
                    reason,
                    merged,
                    labels,
                    at,
                    id,
                    by,
                    said_at,
                    body,
                )| {
                    let row = format!("ticket {project}#{issue}");
                    let issue = unsigned(issue, "number", &row)?;
                    let said = match (id, by, said_at, body) {
                        (Some(id), Some(by), Some(at), Some(body)) => Some(records::Said {
                            id,
                            by,
                            at,
                            text: records::said_text(&body),
                        }),
                        _ => None,
                    };
                    Ok(records::Left {
                        resolution: queue::ticket::resolution(
                            pull,
                            &state,
                            reason.as_deref(),
                            merged,
                            &labels,
                        ),
                        project,
                        issue,
                        title,
                        state,
                        at,
                        said,
                    })
                },
            )
            .collect()
    }
}

// SQLite keeps integers as i64 and the records' numbers are u64. Every number
// crosses between the two through these, so one out of range refuses its row
// by field and row instead of a bare number from rusqlite (rule 2).

/// `n`, the `field` of `row`, as SQLite keeps it.
fn stored(n: u64, field: &str, row: impl std::fmt::Display) -> Result<i64, String> {
    i64::try_from(n).map_err(|_| format!("tickets: {field} {n} of {row} is too large to keep"))
}

/// `n`, the `field` of `row` as SQLite kept it, as the records' number.
fn unsigned(n: i64, field: &str, row: impl std::fmt::Display) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| format!("tickets: {field} {n} of {row} is below zero"))
}

/// The projects a statement is given, refused when there are none or more
/// than one statement can name.
fn bounded(projects: &[String]) -> Result<Vec<String>, String> {
    if projects.is_empty() {
        return Err("no factory is allowed to millwright".into());
    }
    if projects.len() > PROJECTS_MAX {
        return Err(format!(
            "{} factories is more than {PROJECTS_MAX}",
            projects.len()
        ));
    }
    Ok(projects.to_vec())
}

/// The two millwright verbs: read the records and print one JSON line each.
/// The factories a millwright verb answers for: the one named, or every
/// factory the settings allow. A request naming a factory the settings do
/// not allow is refused and not answered empty (rule 2): an empty answer
/// would read as a factory with no records when it may have none visible.
fn asked(settings: &Millwright, project: Option<&String>) -> Result<Vec<String>, String> {
    match project {
        Some(p) if records::readable(&settings.names(), p) => Ok(vec![p.clone()]),
        Some(p) => Err(format!(
            "{p} is not a factory millwright decides for; the settings allow {}",
            if settings.names().is_empty() {
                "none".to_owned()
            } else {
                settings.names().join(", ")
            }
        )),
        None => Ok(settings.names()),
    }
}

/// `failing-scores`: the groups of failing, checked scores of the asked
/// factories, from the engineer's store. Without `[engineer]` nothing is
/// scored, and the verb says so as a missing setting (78), not as an empty
/// answer that would read as a factory whose cycles all pass.
fn scores_verb(project: Option<&str>) -> Result<(), String> {
    let settings = millwright()?;
    let project = project.map(str::to_owned);
    let asked = asked(&settings, project.as_ref())?;
    if !settings.engineer {
        return Err(format!(
            "{MISSING}{}",
            settings::view::engineer::NO_ENGINEER
        ));
    }
    let path = match std::env::var("MW_ENGINEER_DB") {
        Ok(v) if !v.is_empty() => PathBuf::from(v),
        _ => PathBuf::from(mcp::scores::ENGINEER_STORE),
    };
    let rows = mcp::scores::read(&path, &asked)?;
    for g in mcp::scores::groups(&rows, mcp::scores::GROUP_MIN) {
        println!("{}", mcp::scores::line(&g));
    }
    Ok(())
}

fn records_verb(command: &Command) -> Result<(), String> {
    let settings = millwright()?;
    let store = Store::open(&settings.db)?;
    let asked = match command {
        Command::Decisions { project, .. } | Command::Inbox { project } => {
            asked(&settings, project.as_ref())?
        }
        _ => return Err("not a millwright verb".into()),
    };
    // A factory whose history millwright is still reading answers in part:
    // said, never silent.
    for name in &asked {
        if store.catching_up(name)? {
            eprintln!(
                "industry-mcp: {name}: millwright's tickets index is still reading this factory's history; these records may be partial"
            );
        }
    }
    match command {
        Command::Decisions { issue, kinds, .. } => {
            // One read per factory, so each decision's `then` is weighed
            // against that factory's own bot.
            let mut found = Vec::new();
            for name in &asked {
                let only = [name.clone()];
                let bot = settings.bot(name);
                found.extend(store.decisions(&only, &settings.login, bot, RECORDS_MAX)?);
            }
            let found: Vec<records::Decision> = found
                .into_iter()
                .filter(|d| issue.is_none_or(|n| d.issue == n))
                .collect();
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            for line in records::decisions(&found, &settings.names(), &kinds) {
                println!("{line}");
            }
        }
        Command::Inbox { .. } => {
            let found = store.left(&asked, records::STOP_LABEL, RECORDS_MAX)?;
            for line in records::inbox(&found, &settings.names()) {
                println!("{line}");
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}
