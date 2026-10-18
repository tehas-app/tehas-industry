//! The proxy's secrets: an env file in industry's secrets, outside this
//! repository, readable by its owner only. It is named by its path, so no
//! secret is ever on a command line, and no message here repeats a value.
//!
//! ```text
//! INDUSTRY_OAUTH_CLIENT_SECRET=...   the GitHub OAuth app's client secret
//! GH_TOKEN=...                       the bot's token, to check who may read a repository
//! ```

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

#[derive(Debug)]
pub struct Secrets {
    pub client_secret: Secret,
    pub bot_token: Secret,
}

/// The secrets in an env file's text. Every problem is listed, by
/// variable name and line number only.
pub fn parse(text: &str) -> Result<Secrets, Vec<String>> {
    let mut problems = Vec::new();
    let mut client = None;
    let mut bot = None;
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
        let slot = match name.trim() {
            CLIENT_SECRET => &mut client,
            BOT_TOKEN => &mut bot,
            _ => continue,
        };
        if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic()) {
            problems.push(format!("{}: empty, or not one word", name.trim()));
            continue;
        }
        *slot = Some(Secret::new(value));
    }
    for (name, v) in [(CLIENT_SECRET, &client), (BOT_TOKEN, &bot)] {
        if v.is_none() && !problems.iter().any(|p| p.starts_with(name)) {
            problems.push(format!("{name}: not set"));
        }
    }
    match (client, bot) {
        (Some(client_secret), Some(bot_token)) if problems.is_empty() => Ok(Secrets {
            client_secret,
            bot_token,
        }),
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
