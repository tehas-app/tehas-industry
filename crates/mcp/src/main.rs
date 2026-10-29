//! `industry-mcp`: call a factory's read-only MCP server from a script.
//!
//! The URL comes from `MW_MCP_URL` and the key from the file
//! `MW_MCP_KEY_FILE`, never from the command line (rule 5).

use std::process::ExitCode;

use mcp::{Client, McpError};
use serde_json::Value;

const USAGE: &str = "usage: industry-mcp call <tool> [<json args>]
  MW_MCP_URL       the factory's MCP URL, http or https
  MW_MCP_KEY_FILE  a file that holds the key
exit: 0 done, 1 failed, 64 bad argument, 69 the factory has no such tool,
      78 a setting missing or wrong";

enum Command {
    Call { tool: String, args: Value },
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
    match command {
        Command::Call { tool, args } => match client.call(&tool, args).await {
            Ok(v) => {
                println!("{v}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("industry-mcp: {tool}: {e}");
                ExitCode::from(match e {
                    McpError::Unavailable(_) => 69,
                    _ => 1,
                })
            }
        },
    }
}
