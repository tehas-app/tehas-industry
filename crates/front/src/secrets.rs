//! The proxy's secrets: an env file in industry's secrets, outside this
//! repository, readable by its owner only. It is named by its path, so no
//! secret is ever on a command line, and no message here repeats a value.
//!
//! ```text
//! INDUSTRY_OAUTH_CLIENT_SECRET=...   the GitHub OAuth app's client secret
//! GH_TOKEN=...                       the bot's token, to check who may read a repository
//! ```
//!
//! Or, in place of `GH_TOKEN`, a GitHub App installed on the factories'
//! repositories (the `github-app` crate): `INDUSTRY_GITHUB_APP_ID`,
//! `INDUSTRY_GITHUB_APP_INSTALLATION` and `INDUSTRY_GITHUB_APP_KEY`. With
//! both, the app is used.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub const CLIENT_SECRET: &str = "INDUSTRY_OAUTH_CLIENT_SECRET";
pub const BOT_TOKEN: &str = "GH_TOKEN";

/// A value that never prints.
pub struct Secret(String);

impl Secret {
    pub fn new(s: &str) -> Secret {
        Secret(s.to_owned())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What the proxy asks GitHub with about repositories.
pub enum Bot {
    /// A user's token.
    Token(Secret),
    /// An app, whose installation tokens the proxy makes as it needs them.
    App(github_app::Credentials),
}

impl std::fmt::Debug for Bot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Bot::Token(_) => f.write_str("Token(..)"),
            Bot::App(c) => write!(f, "App({c:?})"),
        }
    }
}

#[derive(Debug)]
pub struct Secrets {
    pub client_secret: Secret,
    pub bot: Bot,
}

/// The secrets in an env file's text. Every problem is listed, by
/// variable name and line number only.
pub fn parse(text: &str) -> Result<Secrets, Vec<String>> {
    const NAMES: [&str; 5] = [
        CLIENT_SECRET,
        BOT_TOKEN,
        github_app::ID,
        github_app::INSTALLATION,
        github_app::KEY,
    ];
    let mut problems = Vec::new();
    let mut values: Vec<(&str, String)> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((name, value)) = line.split_once('=') else {
            problems.push(format!("line {}: not NAME=value", i + 1));
            continue;
        };
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(value);
        let Some(name) = NAMES.into_iter().find(|n| *n == name.trim()) else {
            continue;
        };
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic()) {
            problems.push(format!("{name}: empty, or not one word"));
            continue;
        }
        values.retain(|(n, _)| *n != name);
        values.push((name, value.to_owned()));
    }
    let get = |name: &str| {
        values
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
    };
    let named = |name: &str, problems: &[String]| problems.iter().any(|p| p.starts_with(name));
    let client = get(CLIENT_SECRET).map(|v| Secret::new(&v));
    if client.is_none() && !named(CLIENT_SECRET, &problems) {
        problems.push(format!("{CLIENT_SECRET}: not set"));
    }
    // A message names the variable, never its value.
    let bot = match github_app::credentials(get) {
        Ok(Some(app)) => Some(Bot::App(app)),
        Ok(None) => get(BOT_TOKEN).map(|v| Bot::Token(Secret::new(&v))),
        Err(e) => {
            problems.push(e);
            None
        }
    };
    if bot.is_none()
        && !problems
            .iter()
            .any(|p| p.contains("GITHUB_APP") || named(BOT_TOKEN, &problems))
    {
        problems.push(format!("{BOT_TOKEN}: not set, nor {}", github_app::ID));
    }
    match (client, bot) {
        (Some(client_secret), Some(bot)) if problems.is_empty() => {
            Ok(Secrets { client_secret, bot })
        }
        _ => Err(problems),
    }
}

/// Read the env file at `path`: a file only its owner can read, outside
/// the repository at `repo` (AGENTS.md rule 5).
pub fn read(path: &Path, repo: &Path) -> Result<Secrets, Vec<String>> {
    let at = path.display();
    let meta = std::fs::metadata(path).map_err(|e| vec![format!("{at}: {e}")])?;
    if !meta.is_file() {
        return Err(vec![format!("{at}: not a file")]);
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(vec![format!("{at}: readable by others; chmod 600 it")]);
    }
    let (Ok(file), Ok(repo)) = (path.canonicalize(), repo.canonicalize()) else {
        return Err(vec![format!("{at}: cannot resolve the path")]);
    };
    if file.starts_with(&repo) {
        return Err(vec![format!(
            "{at}: inside the repository; secrets are kept outside it"
        )]);
    }
    let text = std::fs::read_to_string(path).map_err(|e| vec![format!("{at}: {e}")])?;
    parse(&text).map_err(|p| p.into_iter().map(|p| format!("{at}: {p}")).collect())
}
