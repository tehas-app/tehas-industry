//! `industry-mcp`: read a factory from a script, over its read-only MCP server
//! or, where the factory's record says so, its read interface over HTTPS.
//!
//! The URL comes from `MW_MCP_URL` and the key from the file
//! `MW_MCP_KEY_FILE`, never from the command line (rule 5). In a session of the
//! workshop's `MW_READ_RECORDS` names the folder with the factory's record and
//! `MW_READ_KEYS` that with the session's own keys (`factory-read`). Beside `call`,
//! it has the skill's adapter verbs that have a tool, in the words the
//! adapter's SSH path prints.
//!
//! The two millwright verbs are the exception: what millwright decided is
//! industry's own memory, held in one tickets index for every factory of the
//! industry, so `millwright-decisions` and `millwright-inbox` read that
//! database through the settings and ask no factory's server. The factory
//! settings name the client for `call` and the factory verbs, and nothing
//! else. That is why the command is millwright's: the index is this crate's,
//! and its typed reads ([`millwright::Store`]) are read here; the
//! client it calls a factory with is the `mcp` crate's.
//!
//! `chat-send` asks no factory either: it posts to the chat (the workshop) as a
//! sender, with the address from `MW_CHAT_URL` and the sender's key from the
//! file `MW_CHAT_KEY_FILE`, and waits a bounded time for the answer.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use factory_api::mcp as answers;
use factory_read::{Factory, ReadError, Reader, Reads};
use mcp::chat::{self, Answer, Chat, ChatError};
use mcp::{FactoryTool, McpError, SessionsAsk, ToolArgs, verbs};
use millwright::{NotRead, Records, Store};
use net::now;
use redact::Secret;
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
       industry-mcp chat-send <factory> [--wait <seconds>]
                                          [--retry <seconds>] < text
       industry-mcp [<command>] --help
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
                is read from the issues' labels, not from the factory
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
  chat-send     the text on standard input, as a message to the factory's
                chat session from this sender; prints the session's answer
                once the turn that took it ends. Waits 300 seconds unless
                --wait says otherwise, at most 3600. While the chat cannot be
                reached it tries again, for 120 seconds unless --retry says
                otherwise, at most 600; 0 tries once. Every try has the
                message's own key, so the message is in the chat once. To a
                chat of an older release, which reads no keys, it sends the
                message once
  --help, -h    this text, and nothing else is done; the word help alone
                does the same
  MW_MCP_URL       the factory's MCP URL: https, or plain http to a local address
  MW_MCP_KEY_FILE  a file that holds the key, readable by its owner only
  MW_READ_RECORDS  a folder with the record that says how the factory
                   MW_FACTORY is read, which the workshop sets in pi's
                   environment. Over HTTPS there are no tools to call by name
                   and no health page. With neither this nor MW_READ_KEYS
                   the factory is read over MCP; one alone ends with 78
  MW_READ_KEYS     the folder of the keys for that, set beside it
  MW_SETTINGS_DIR  a directory holding industry.toml, for the two millwright
                   verbs: the index, millwright's login and the factories
  MW_MILLWRIGHT_LOGIN  the app's login (<slug>[bot]), for the two millwright
                   verbs; the workshop sets it in pi's environment
  MW_TICKETS_DB    millwright's tickets index, for the two millwright verbs,
                   when MW_SETTINGS_DIR does not say where it is
  MW_CHAT_URL      the chat's address, https or local http, for chat-send
  MW_CHAT_KEY_FILE a file that holds this sender's key, for chat-send
exit: 0 done, 1 failed (for chat-send, the words say whether the message was
      not delivered or that is not known, and then look in the chat before
      you send it again), 64 bad argument, 69 the factory has no such tool
      by the road it is read by,
      75 chat-send delivered the message but no answer came in time, 4 the
      same but it gets no answer any more (after both, look in the chat
      before you send it again), 77 the factory refused the request (401, 403,
      405, or 502 from the proxy in front of it) and, for status and
      status-sweep, the health page did not answer either; for chat-send,
      the chat refused the key (401, 403), 78 a setting missing or wrong, or what
      industry's host keeps for reading the factory";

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
/// How long after the first try `chat-send` begins another when `--retry` is
/// not given: longer than the chat takes to restart.
const CHAT_RETRY: Duration = Duration::from_secs(120);
/// The longest `--retry` taken, far shorter than the chat keeps a key.
const CHAT_RETRY_MAX: Duration = Duration::from_secs(600);
/// The pauses between two tries: the first, doubled each time up to the last.
const CHAT_PAUSE: Duration = Duration::from_secs(1);
const CHAT_PAUSE_MAX: Duration = Duration::from_secs(15);

enum Command {
    Call {
        tool: String,
        args: ToolArgs,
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
    ChatSend {
        factory: String,
        wait: Duration,
        retry: Duration,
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
                if !millwright::is_kind(k) {
                    return Err(format!(
                        "not a kind: {k}; it is one of {}",
                        millwright::KINDS.join(", ")
                    ));
                }
                got.kind = Some(k.clone());
            }
            _ => return Err(USAGE.into()),
        }
    }
    Ok(got)
}

/// Whether `args` ask for the usage: by the first word, which may be `help`
/// too, or by `--help` or `-h` after a command. After a word that is no
/// command they do not.
fn wants_help(args: &[String]) -> bool {
    let help = |w: &String| w == "--help" || w == "-h";
    match args {
        [first, ..] if help(first) || first == "help" => true,
        [verb, rest @ ..] => is_command(verb) && rest.iter().any(help),
        [] => false,
    }
}

/// Whether `word` is a command, as the usage's first lines name them.
fn is_command(word: &str) -> bool {
    let named = |line: &str| {
        let (_, rest) = line.split_once("industry-mcp ")?;
        rest.split(' ').next().map(str::to_owned)
    };
    USAGE.lines().filter_map(named).any(|verb| verb == word)
}

fn parse(args: &[String]) -> Result<Command, String> {
    match args {
        [verb, tool, rest @ ..] if verb == "call" && !tool.is_empty() && rest.len() <= 1 => {
            let args = match rest.first() {
                None => ToolArgs::none(),
                Some(text) => ToolArgs::parse(text)?,
            };
            Ok(Command::Call {
                tool: tool.clone(),
                args,
            })
        }
        [verb] if verb == "status" => Ok(Command::Status { json: false }),
        words
            if words
                .iter()
                .map(String::as_str)
                .eq(millwright::MCP_STATUS_JSON.split(' ')) =>
        {
            Ok(Command::Status { json: true })
        }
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
        [verb, factory, rest @ ..] if verb == "chat-send" => {
            if !settings::is_name(factory) {
                return Err(format!("not a factory name: {factory}"));
            }
            let (mut wait, mut retry) = (None, None);
            let mut rest = rest;
            while let [flag, n, more @ ..] = rest {
                let (to, least, most) = match flag.as_str() {
                    "--wait" => (&mut wait, 1, CHAT_WAIT_MAX),
                    "--retry" => (&mut retry, 0, CHAT_RETRY_MAX),
                    _ => return Err(USAGE.into()),
                };
                if to.is_some() {
                    return Err(USAGE.into());
                }
                *to = Some(seconds(flag, n, least, most)?);
                rest = more;
            }
            if !rest.is_empty() {
                return Err(USAGE.into());
            }
            Ok(Command::ChatSend {
                factory: factory.clone(),
                wait: wait.unwrap_or(CHAT_WAIT),
                retry: retry.unwrap_or(CHAT_RETRY),
            })
        }
        _ => Err(USAGE.into()),
    }
}

/// `n` as the seconds of `flag`, from `least` up to `most`.
fn seconds(flag: &str, n: &str, least: u64, most: Duration) -> Result<Duration, String> {
    match n.parse::<u64>() {
        Ok(s) if s >= least && n.bytes().all(|b| b.is_ascii_digit()) => {
            let given = Duration::from_secs(s);
            if given > most {
                return Err(format!("{flag} is at most {} seconds", most.as_secs()));
            }
            Ok(given)
        }
        _ => Err(format!("not a number of seconds: {n}")),
    }
}

/// What the environment has under `name`, unless it is empty.
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The factory as the environment names it, with the words a refusal over MCP names it by:
/// the URL dialed and the key file's basename, never its path's directories or its key.
/// Anything missing stops here, before a request is made (rule 2).
///
/// In a session of the workshop's the environment names the folder with the factory's
/// record too, and then the record says by which road the factory is read. What MCP needs
/// is asked for only where it says MCP. Elsewhere there is no record, and it is read over
/// MCP. Half of what a session is given is a fault, and no reason to take the other road.
fn reads() -> Result<(Arc<Reads>, String), String> {
    let mcp = mcp_pair();
    let reads = match (given("MW_READ_RECORDS")?, given("MW_READ_KEYS")?) {
        (None, None) => {
            let (url, _, key) = mcp.as_ref().map_err(String::clone)?;
            Arc::new(Reads::over_mcp(url, key).map_err(|e| format!("MW_MCP_URL: {e}"))?)
        }
        (Some(records), Some(keys)) => {
            let name = need("MW_FACTORY")?;
            let pair = mcp.as_ref().ok();
            let pair = pair.map(|(url, _, key)| (url.clone(), key.clone()));
            let (records, keys) = (records.into(), keys.into());
            let factory = Factory::new(records, &name, Reader::Session, keys, pair);
            factory.reads().map_err(|e| match (&e, &mcp) {
                (ReadError::NoMcp, Err(why)) => why.clone(),
                _ => e.to_string(),
            })?
        }
        (Some(_), None) => return Err("MW_READ_RECORDS is set and MW_READ_KEYS is not".into()),
        (None, Some(_)) => return Err("MW_READ_KEYS is set and MW_READ_RECORDS is not".into()),
    };
    let dialed = mcp.map_or_else(|_| String::new(), |(url, path, _)| dialed(&url, &path));
    Ok((reads, dialed))
}

/// What the environment has under `name`. Without it nothing is read.
fn need(name: &str) -> Result<String, String> {
    given(name)?.ok_or(format!("{name} is not set"))
}

/// [`var`], where a value that is no text is a fault and not one that is missing.
fn given(name: &str) -> Result<Option<String>, String> {
    match std::env::var(name) {
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{name} is not text")),
        _ => Ok(var(name)),
    }
}

/// The URL of the factory's MCP server, the file with its key, and the key.
fn mcp_pair() -> Result<(String, String, Secret), String> {
    let url = need("MW_MCP_URL")?;
    let path = need("MW_MCP_KEY_FILE")?;
    let key = settings::secrets::secret(std::path::Path::new(&path))
        .map_err(|e| format!("MW_MCP_KEY_FILE {e}"))?;
    Ok((url, path, Secret::new(key)))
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
        .filter(|l| queue::login::is_app_slug(queue::login::login_slug(l)))
        .ok_or_else(|| {
            format!(
                "{MISSING}MW_MILLWRIGHT_LOGIN is not set to the app's login (the workshop sets it)"
            )
        })?;
    // Each factory's bot is the same app unless the factory has one of its
    // own (`[adapter]` in its `factory.toml`): tehas acts as it too. A park
    // is told from millwright's own comments by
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
    if wants_help(&args) {
        // Whoever reads it may have read enough: that is no failure.
        let _ = writeln!(std::io::stdout(), "{USAGE}");
        return ExitCode::SUCCESS;
    }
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
    if let Command::Decisions { .. } | Command::Inbox { .. } = command {
        return match records_verb(&command) {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("industry-mcp: {why}");
                // A setting that is missing or malformed is 78, as it is for
                // the factory verbs; anything else that went wrong is 1.
                ExitCode::from(if why.starts_with(MISSING) { 78 } else { 1 })
            }
        };
    }
    if let Command::ChatSend {
        factory,
        wait,
        retry,
    } = &command
    {
        return chat_send(factory, *wait, *retry).await;
    }
    let (reads, pair) = match reads() {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-mcp: {why}");
            return ExitCode::from(78);
        }
    };
    match run(&reads, command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Read(tool, e)) => {
            // Over HTTPS the key's file is not one that a person set, so none is named.
            let pair = match *e {
                ReadError::Mcp(McpError::Refused(_)) => format!(" ({pair})"),
                _ => String::new(),
            };
            eprintln!("industry-mcp: {tool}: {e}{pair}");
            ExitCode::from(exit_of(&e))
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

/// Posts `text` to `factory` under a key of its own, again and again while the
/// chat cannot be reached, the last time at most `retry` after the first.
/// Gives the message's id, or the last failure and whether it is certain that
/// no try was taken. A chat that reads no keys gets the message once, without
/// one, and only when no earlier try may have been taken.
async fn chat_post(
    chat: &Chat,
    factory: &str,
    text: &str,
    retry: Duration,
) -> Result<u64, (ChatError, bool)> {
    let key = chat::new_key().map_err(|why| (ChatError::NotTaken(why), true))?;
    let last = tokio::time::Instant::now() + retry;
    let mut pause = CHAT_PAUSE;
    let mut none_taken = true;
    loop {
        let e = match chat.send_once(factory, &key, text).await {
            Ok(id) => return Ok(id),
            Err(ChatError::NoKeys) if none_taken => {
                return chat.send(factory, text).await.map_err(|e| {
                    let certain = !matches!(e, ChatError::Failed(_));
                    (e, certain)
                });
            }
            Err(e) => e,
        };
        let again = match &e {
            ChatError::Failed(_) => {
                none_taken = false;
                true
            }
            ChatError::NoConnection(_) => true,
            _ => false,
        };
        let now = tokio::time::Instant::now();
        if !again || now >= last {
            return Err((e, none_taken));
        }
        tokio::time::sleep(pause.min(last - now)).await;
        pause = (pause * 2).min(CHAT_PAUSE_MAX);
    }
}

/// `chat-send`: post the message, then read its answer until the turn that
/// took it ends or `wait` runs out. Once the chat gave its id, the message is
/// delivered whatever comes after, and every failure says so, so a caller does
/// not send it twice. A post that fails says "not delivered" only where that
/// is certain.
async fn chat_send(factory: &str, wait: Duration, retry: Duration) -> ExitCode {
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
    let id = match chat_post(&chat, factory, &text, retry).await {
        Ok(id) => id,
        Err((e, certain)) => {
            let (code, e) = match e {
                ChatError::Refused(_) => (77, format!("{e} ({pair})")),
                _ => (1, format!("{factory}: {e}")),
            };
            let end = if certain {
                "the message was not delivered"
            } else {
                "it is not known whether the message arrived: \
                 look in the chat before you send it again"
            };
            return fail(code, &format!("{e}; {end}"));
        }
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
            Ok(Answer::NotAnswered(why)) => {
                return fail(
                    4,
                    &format!(
                        "{delivered}, but it was not answered: {why}. \
                         Look in the chat before you send it again: \
                         a part of it may be done"
                    ),
                );
            }
            Err(e @ ChatError::Refused(_)) => {
                return fail(77, &format!("{delivered}, but {e} ({pair})"));
            }
            Err(ChatError::NotFound) => {
                return fail(1, &format!("{delivered}, but the chat no longer knows it"));
            }
            // The chat may be restarting; the bound below still holds.
            Err(e) => Some(e.to_string()),
        };
        let now = tokio::time::Instant::now();
        if now >= deadline {
            let why = last.map(|w| format!(" (the last read failed: {w})"));
            return fail(
                75,
                &format!(
                    "{delivered}; no answer in {} seconds{}. \
                     Look in the chat before you send it again",
                    wait.as_secs(),
                    why.unwrap_or_default()
                ),
            );
        }
        tokio::time::sleep(CHAT_POLL.min(deadline - now)).await;
    }
}

enum Failure {
    /// The read, by the name of its tool, whatever the road.
    Read(String, Box<ReadError>),
    Other(String),
}

/// The exit status for a read that failed: 69 where the factory's road does not have it,
/// 77 where the factory turned the key away, 78 where what industry's host has to put in
/// order stops every read, 1 for the rest, which may pass by itself.
fn exit_of(e: &ReadError) -> u8 {
    match e {
        ReadError::Mcp(McpError::Unavailable(_)) | ReadError::OnlyOverMcp(_) => 69,
        ReadError::Mcp(McpError::Refused(_)) => 77,
        ReadError::Refused(no) if matches!(no.status, 401 | 403) => 77,
        ReadError::Record(_)
        | ReadError::NotCompared(_)
        | ReadError::NoPin
        | ReadError::Key(_)
        | ReadError::NoMcp => 78,
        _ => 1,
    }
}

impl Failure {
    /// The status with which the MCP server turned the read away, if that is what failed.
    fn refused_over_mcp(&self) -> Option<u16> {
        match self {
            Failure::Read(_, e) => match **e {
                ReadError::Mcp(McpError::Refused(code)) => Some(code),
                _ => None,
            },
            Failure::Other(_) => None,
        }
    }
}

/// The failure of a named read of `tool`. An answer over MCP that does not read
/// says so in its own words, which name the tool.
fn failed(tool: FactoryTool) -> impl Fn(ReadError) -> Failure {
    move |e| match e {
        ReadError::Mcp(McpError::Unreadable(why)) => Failure::Other(why),
        e => Failure::Read(tool.name().to_owned(), Box::new(e)),
    }
}

/// The status as those who print it take it. Over HTTPS the factory may leave a fact out
/// as not known, and there are no lines without it: a line left out reads as nothing there.
async fn status(reads: &Reads) -> Result<answers::StatusAnswer, Failure> {
    let status = reads.status().await.map_err(failed(FactoryTool::Status))?;
    status.answer().cloned().ok_or_else(|| {
        Failure::Other("the factory's status leaves out a fact that it could not read".to_owned())
    })
}

/// Says on the error output what the pages of a list of runs were not sure of, so that it
/// does not pass for a whole one.
fn say_doubts(is_old: bool, left_out: u64) {
    if is_old {
        eprintln!("industry-mcp: history: the factory's list is old; newer runs may be missing");
    }
    if left_out > 0 {
        eprintln!("industry-mcp: history: the factory left {left_out} damaged run(s) out");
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

/// The sweep's lines from the factory's status.
async fn status_sweep(reads: &Reads) -> Result<Vec<String>, Failure> {
    let status = status(reads).await?.status().map_err(Failure::Other)?;
    verbs::sweep(&status).map_err(Failure::Other)
}

/// The `refused` lines of `issues`. The word adds to a stop and nothing
/// else. A read that fails, or an answer that does not list its sessions,
/// says the issue as not read: a missing line could be read as a refusal
/// the factory did not make, which no silence in its place can rule out. So
/// does a list that is old or left runs out: the newest may be missing.
async fn refused_starts(reads: &Reads, issues: &[u64]) -> Vec<String> {
    let mut newest = std::collections::BTreeMap::new();
    let mut unread = Vec::new();
    for &n in issues {
        let ask = SessionsAsk {
            issue: Some(n),
            work_only: true,
            limit: Some(1),
            ..SessionsAsk::default()
        };
        match reads.runs(&ask).await {
            Ok(page) if page.stale || page.left_out > 0 => unread.push(n),
            Ok(page) => match page.runs.sessions {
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
async fn health_page(reads: &Reads, code: u16) -> Result<Value, Failure> {
    let page = reads.health_line().await.map_err(|e| {
        eprintln!("industry-mcp: {e}");
        let refused = ReadError::Mcp(McpError::Refused(code));
        Failure::Read(FactoryTool::Status.name().into(), Box::new(refused))
    })?;
    serde_json::from_str(&page).map_err(|e| Failure::Other(format!("the health page: {e}")))
}

async fn run(reads: &Reads, command: Command) -> Result<(), Failure> {
    match command {
        Command::Call { tool, args } => {
            let answer = reads.call(&tool, &args).await;
            println!("{}", answer.map_err(|e| Failure::Read(tool, Box::new(e)))?);
        }
        Command::Status { json } => {
            let status = status(reads).await;
            if let Some(code) = status.as_ref().err().and_then(Failure::refused_over_mcp) {
                let page = health_page(reads, code).await?;
                println!("source health-page (mcp refused: {code})");
                if json {
                    println!("{page}");
                } else {
                    let status = answers::status_of_health(&page, now())
                        .and_then(|s| answers::StatusLines::read(&s))
                        .map_err(Failure::Other)?;
                    print_lines(&verbs::status_lines(&status).map_err(Failure::Other)?);
                }
            } else if json {
                println!("{}", status?);
            } else {
                let status = status?.lines().map_err(Failure::Other)?;
                print_lines(&verbs::status_lines(&status).map_err(Failure::Other)?);
            }
        }
        Command::StatusSweep => {
            let lines = status_sweep(reads).await;
            if let Some(code) = lines.as_ref().err().and_then(Failure::refused_over_mcp) {
                let page = health_page(reads, code).await?;
                print_lines(&verbs::health_sweep(&page, now(), code).map_err(Failure::Other)?);
            } else {
                print_lines(&lines?);
            }
        }
        Command::Refused { issues } => print_lines(&refused_starts(reads, &issues).await),
        Command::History { issue } => {
            // `factory_issue` would tell the story in one call, but it is a
            // tool error for an issue that never ran, and that would read as
            // a factory that did not answer. The sessions filter is empty.
            let mut runs = History::new(issue);
            let mut before: Option<String> = None;
            let mut pages = 0;
            let (mut is_old, mut left_out) = (false, 0);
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
                let page = reads
                    .run_lines(&ask)
                    .await
                    .map_err(failed(FactoryTool::Sessions))?;
                is_old |= page.stale;
                left_out += page.left_out;
                let page = page.runs;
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
            say_doubts(is_old, left_out);
            let runs = runs.runs;
            // The server gives the newest first; `tehas history` the oldest.
            // A run that does not read as a session fails the command:
            // passing it by would drop a run the factory made.
            for run in runs.iter().rev() {
                if answers::session_ended(run).map_err(Failure::Other)? {
                    println!("{}", answers::history_line(run, issue));
                }
            }
        }
        Command::FactoryDecisions { limit } => {
            let tool = FactoryTool::Decisions;
            println!(
                "{}",
                reads.decisions_line(limit).await.map_err(failed(tool))?
            );
        }
        Command::ParkEvidence { issue } => {
            let tool = FactoryTool::Park;
            println!("{}", reads.stop_line(issue).await.map_err(failed(tool))?);
        }
        Command::Events { after, mark } => {
            let after = after.or_else(|| {
                mark.as_ref()
                    .and_then(|m| std::fs::read_to_string(m).ok())
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            });
            let page = reads
                .events(after.as_deref())
                .await
                .map_err(failed(FactoryTool::Events))?;
            if !page.gaps.is_empty() {
                let logs = page.gaps.join(", ");
                eprintln!("industry-mcp: events: begun anew, so some may be missing: {logs}");
            }
            if page.more {
                eprintln!("industry-mcp: events: there are more; read again for them");
            }
            let page = page.events;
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
        Command::Decisions { .. } | Command::Inbox { .. } | Command::ChatSend { .. } => {}
    }
    Ok(())
}

/// The most decisions and inbox tickets read of one factory.
const RECORDS_MAX: u64 = millwright::RECORDS_MAX;

/// The two millwright verbs: read the records and print one JSON line each.
/// The factories a millwright verb answers for: the one named, or every
/// factory the settings allow. A request naming a factory the settings do
/// not allow is refused and not answered empty (rule 2): an empty answer
/// would read as a factory with no records when it may have none visible.
fn asked(settings: &Millwright, project: Option<&String>) -> Result<Vec<String>, String> {
    match project {
        Some(p) if millwright::readable(&settings.names(), p) => Ok(vec![p.clone()]),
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

fn records_verb(command: &Command) -> Result<(), String> {
    let settings = millwright()?;
    let store = Store::open(&settings.db)?;
    let said = |e: NotRead| e.to_string();
    let asked = match command {
        Command::Decisions { project, .. } | Command::Inbox { project } => {
            asked(&settings, project.as_ref())?
        }
        _ => return Err("not a millwright verb".into()),
    };
    // A factory whose history millwright is still reading answers in part:
    // said, never silent.
    for name in &asked {
        if store.catching_up(name).map_err(said)? {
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
                found.extend(
                    store
                        .decisions(&only, &settings.login, bot, RECORDS_MAX)
                        .map_err(said)?,
                );
            }
            let found: Vec<millwright::Decision> = found
                .into_iter()
                .filter(|d| issue.is_none_or(|n| d.issue == n))
                .collect();
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            for line in millwright::decisions(&found, &settings.names(), &kinds) {
                println!("{line}");
            }
        }
        Command::Inbox { .. } => {
            let found = store
                .left(&asked, millwright::STOP_LABEL, RECORDS_MAX)
                .map_err(said)?;
            for line in millwright::inbox(&found, &settings.names()) {
                println!("{line}");
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}
