//! The answers `init` is given, kept in `/etc/industry/init.toml` so a second
//! run asks nothing, and read from a preseed file the same way. No secret is
//! ever one of them: the fields are fixed and unknown ones are refused.

use serde::{Deserialize, Serialize};

use super::layout::Layout;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    /// The settings repository, as git clones it.
    pub settings_url: String,
    /// The directory in it that holds `industry.toml`; the root when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_dir: Option<String>,
    /// The suffix of the factories' names on the tailnet: `<project>.<names>`
    /// is a dashboard. None: no names, and no Caddy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
}

pub fn parse(text: &str) -> Result<Answers, String> {
    let a: Answers = toml::from_str(text).map_err(|e| e.to_string())?;
    if a.settings_url.trim().is_empty() {
        return Err("settings_url is empty".to_owned());
    }
    if let Some(d) = &a.settings_dir
        && (d.starts_with('/') || d.split('/').any(|p| p == ".."))
    {
        return Err(format!(
            "settings_dir {d:?} must be a directory inside the checkout"
        ));
    }
    if let Some(n) = &a.names
        && !settings::is_name(n)
    {
        return Err(format!(
            "names {n:?} must be one DNS label: lowercase letters, digits and -"
        ));
    }
    Ok(a)
}

impl Answers {
    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("answers are TOML")
    }
}

/// The answers a previous `init` kept, or none.
pub fn load(l: &Layout) -> Result<Option<Answers>, String> {
    let path = l.answers();
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Keep the answers. They hold no secret, so anyone may read them.
pub fn save(l: &Layout, a: &Answers) -> Result<(), String> {
    let path = l.answers();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&path, a.to_toml()).map_err(|e| format!("{}: {e}", path.display()))
}
