//! `industry-mcp`: call a factory's read-only MCP server from a script.
//!
//! The URL comes from `MW_MCP_URL` and the key from the file
//! `MW_MCP_KEY_FILE`, never from the command line (rule 5). Beside `call`,
//! it has the skill's adapter verbs that have a tool, in the words the
//! adapter's SSH path prints.

use std::path::PathBuf;
use std::process::ExitCode;

use mcp::{Client, McpError, verbs};
use serde_json::{Value, json};

const USAGE: &str = "usage: industry-mcp call <tool> [<json args>]
       industry-mcp status-sweep
       industry-mcp history [--issue <n>]
       industry-mcp events [--after <cursor>] [--mark <file>]
  call          the tool's structured content, one line of JSON
  status-sweep  the lines of `factory status --sweep`: health, free,
                waiting, queued, stopped
  history       ended runs, one JSON object a line, oldest first
  events        the factory's events after the cursor, one a line; the
                mark file keeps the cursor between calls
  MW_MCP_URL       the factory's MCP URL, http or https
  MW_MCP_KEY_FILE  a file that holds the key
exit: 0 done, 1 failed, 64 bad argument, 69 the factory has no such tool,
      78 a setting missing or wrong";

/// The most pages of sessions read, so a server that keeps giving a `next`
/// cannot keep the command going.
const PAGES_MAX: usize = 100;

enum Command {
    Call {
        tool: String,
        args: Value,
    },
    StatusSweep,
    History {
        issue: Option<u64>,
    },
    Events {
        after: Option<String>,
        mark: Option<PathBuf>,
    },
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
        [verb] if verb == "status-sweep" => Ok(Command::StatusSweep),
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
        _ => Err(USAGE.into()),
    }
}

/// The client the environment names. Anything missing stops here, before a
/// request is made (rule 2).
fn client() -> Result<Client, String> {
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
    Client::new(&url, key).map_err(|e| format!("MW_MCP_URL: {e}"))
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
    let client = match client() {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-mcp: {why}");
            return ExitCode::from(78);
        }
    };
    match run(&client, command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Mcp(tool, e)) => {
            eprintln!("industry-mcp: {tool}: {e}");
            ExitCode::from(match e {
                McpError::Unavailable(_) => 69,
                _ => 1,
            })
        }
        Err(Failure::Other(why)) => {
            eprintln!("industry-mcp: {why}");
            ExitCode::from(1)
        }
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

async fn run(client: &Client, command: Command) -> Result<(), Failure> {
    match command {
        Command::Call { tool, args } => {
            println!("{}", call(client, &tool, args).await?);
        }
        Command::StatusSweep => {
            let status = call(client, "factory_status", json!({})).await?;
            let stopped = call(client, "factory_issues", json!({"stage": "stopped"})).await?;
            for line in verbs::sweep(&status, &stopped).map_err(Failure::Other)? {
                println!("{line}");
            }
        }
        Command::History { issue: Some(n) } => {
            let story = call(client, "factory_issue", json!({"issue": n})).await?;
            // The story's attempts are oldest first already.
            for run in story["attempts"].as_array().into_iter().flatten() {
                if verbs::ended(run) {
                    println!("{}", verbs::history_line(run, Some(n)));
                }
            }
        }
        Command::History { issue: None } => {
            let mut runs = Vec::new();
            let mut before: Option<String> = None;
            for _ in 0..PAGES_MAX {
                let mut args = json!({"limit": 200});
                if let Some(b) = &before {
                    args["before"] = json!(b);
                }
                let page = call(client, "factory_sessions", args).await?;
                runs.extend(page["sessions"].as_array().cloned().unwrap_or_default());
                match page["next"].as_str() {
                    Some(n) if before.as_deref() != Some(n) => before = Some(n.to_owned()),
                    _ => break,
                }
            }
            // The server gives the newest first; `tehas history` the oldest.
            for run in runs.iter().rev().filter(|r| verbs::ended(r)) {
                println!("{}", verbs::history_line(run, None));
            }
        }
        Command::Events { after, mark } => {
            let after = after.or_else(|| {
                mark.as_ref()
                    .and_then(|m| std::fs::read_to_string(m).ok())
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            });
            let args = match &after {
                Some(c) => json!({"after": c}),
                None => json!({}),
            };
            let answer = call(client, "factory_events", args).await?;
            let events = answer["events"].as_array().cloned().unwrap_or_default();
            for event in &events {
                println!("{event}");
            }
            let next = answer["next"]
                .as_str()
                .or_else(|| events.last().and_then(|e| e["cursor"].as_str()));
            if let (Some(m), Some(next)) = (&mark, next) {
                if let Some(dir) = m.parent().filter(|d| !d.as_os_str().is_empty()) {
                    let _ = std::fs::create_dir_all(dir);
                }
                std::fs::write(m, format!("{next}\n"))
                    .map_err(|e| Failure::Other(format!("--mark {}: {e}", m.display())))?;
            }
        }
    }
    Ok(())
}
