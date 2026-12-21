//! The answers `init` is given, kept in `/etc/industry/init.toml` so a second
//! run asks nothing, and read from a preseed file the same way. No secret is
//! ever one of them: the fields are fixed and unknown ones are refused.

use serde::{Deserialize, Serialize};

use super::Layout;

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
    // The parser's error quotes the line it stopped at.
    let a: Answers = toml::from_str(text).map_err(|e| redact::mask(&e.to_string()))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers that do not parse are refused with the parser's error,
    /// which quotes the line: a token on it is hidden, plain, behind a
    /// written line end or behind a colour code, and the line's number is
    /// still said.
    #[test]
    fn a_broken_line_is_refused_without_its_secret() {
        let sample = redact::secret_samples()
            .into_iter()
            .find(|s| s.shape == redact::Shape::GithubToken)
            .expect("the corpus has a host's token");
        let mut shown = Vec::new();
        for before in ["", r"x\n", "\u{1b}[31m"] {
            let broken = format!(
                "settings_url = \"git@github.com:acme/settings.git\"\nnames = \"x\"\nnote = {before}{}\n",
                sample.value
            );
            let e = parse(&broken).unwrap_err();
            assert!(e.contains("line 3"), "{before:?}: {e}");
            shown.extend(sample.shows_in(&e).then_some(e));
        }
        assert!(shown.is_empty(), "the token shows in {shown:#?}");
    }
}
