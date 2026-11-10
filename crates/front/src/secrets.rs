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
/// The proxy's own app settings, from before the industry had one app. The
/// proxy is retired with the next release, and keeps its own copy of them.
const APP_ID: &str = "INDUSTRY_GITHUB_APP_ID";
const APP_INSTALLATION: &str = "INDUSTRY_GITHUB_APP_INSTALLATION";

/// An app and one of its installations, with the app's private key.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub id: u64,
    pub installation: u64,
    pub pem: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("id", &self.id)
            .field("installation", &self.installation)
            .finish_non_exhaustive()
    }
}

/// The app from secrets read through `get`: [`APP_ID`], [`APP_INSTALLATION`]
/// and the key. None when neither ID is set; one without the other, or IDs
/// without a good key, is refused.
fn credentials(get: impl Fn(&str) -> Option<String>) -> Result<Option<Credentials>, String> {
    let (id, installation) = match (get(APP_ID), get(APP_INSTALLATION)) {
        (None, None) => return Ok(None),
        (Some(i), Some(n)) => (i, n),
        _ => return Err(format!("{APP_ID} and {APP_INSTALLATION}: both or neither")),
    };
    let number = |name: &str, v: &str| {
        v.parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{name} {v:?} is not an ID"))
    };
    let id = number(APP_ID, &id)?;
    let installation = number(APP_INSTALLATION, &installation)?;
    let b64 = get(github_app::KEY)
        .ok_or_else(|| format!("{APP_ID} is set and {} is not", github_app::KEY))?;
    let pem = github_app::pem_of_base64(&b64)?;
    Ok(Some(Credentials {
        id,
        installation,
        pem,
    }))
}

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
    App(Credentials),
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
        APP_ID,
        APP_INSTALLATION,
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
    let bot = match credentials(get) {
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
        problems.push(format!("{BOT_TOKEN}: not set, nor {APP_ID}"));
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

/// The GitHub OAuth app's client id, which the env file at `path` holds as
/// [`settings::GITHUB_CLIENT_ID`]. Not a secret, but kept where the client
/// secret is, as `[front] client_id` is no longer a setting.
pub fn client_id(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    settings::envfile::value_of(&text, settings::GITHUB_CLIENT_ID)
        .filter(|v| settings::is_client_id(v))
        .ok_or_else(|| {
            format!(
                "{}: {} is not set, or not an OAuth app's client id",
                path.display(),
                settings::GITHUB_CLIENT_ID
            )
        })
}
