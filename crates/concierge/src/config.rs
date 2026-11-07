//! What `industry-concierge serve` reads before it starts anything: its
//! `config.json` and the secrets as files. The file was written on another
//! machine by `concierge create`, so what `settings` checked is checked again
//! here. Anything missing or malformed is refused (AGENTS rule 2).

use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use serde::{Deserialize, Serialize};
use settings::{Concierge, ConciergeApp, ConciergeFactory, Limits};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub concierge: Concierge,
    pub gateway_url: String,
    /// The ticket wizard's page of each factory that has one, by factory:
    /// where the card `offer_wizard` shows links to. Written by `concierge
    /// create` from the settings, never by the model.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wizard: BTreeMap<String, String>,
}

/// The config at `path`, or every problem it has.
pub fn load(path: &Path) -> Result<Config, String> {
    let at = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let config: Config = serde_json::from_str(&text).map_err(|e| format!("{at}: {e}"))?;
    let problems = problems(&config);
    if problems.is_empty() {
        Ok(config)
    } else {
        Err(format!("{at}: {}", problems.join("; ")))
    }
}

fn problems(c: &Config) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |ok: bool, what: &str| {
        if !ok {
            out.push(what.to_owned());
        }
    };
    let s = &c.concierge;
    check(
        settings::is_server_url(&c.gateway_url),
        "gateway_url is not an http(s) URL without a user or a query",
    );
    check(s.listen.port() != 0, "listen has no port");
    check(settings::is_origin(&s.url), "url is not an origin");
    check(
        settings::is_header_name(&s.address_header),
        "address_header is not a header's name",
    );
    check(settings::is_label(&s.label), "label is not a label");
    check(settings::is_model(&s.model), "model is not a model id");
    check(settings::is_name(&s.pool), "pool is not a name");
    let Limits {
        tokens_per_day,
        conversations_per_day,
        filed_per_day,
        messages_per_conversation,
    } = s.limits;
    check(
        tokens_per_day != 0
            && conversations_per_day != 0
            && filed_per_day != 0
            && messages_per_conversation != 0,
        "a limit of 0 lets no one in",
    );
    if let Some(app) = &s.app {
        app_problems(app, &mut check);
    }
    factory_problems(s, &s.factories, &mut check);
    for (name, link) in &c.wizard {
        let problem = |what: &str| format!("wizard {name:?}: {what}");
        check(
            s.factories.contains_key(name),
            &problem("not a factory of [concierge]"),
        );
        check(
            wizard_link_ok(link, name),
            &problem("not http(s)://<host>/f/<factory>"),
        );
    }
    out
}

fn app_problems(app: &ConciergeApp, check: &mut impl FnMut(bool, &str)) {
    check(app.id != 0, "app id 0 is not an ID");
    check(app.installation != 0, "app installation 0 is not an ID");
    check(
        app.login
            .strip_suffix("[bot]")
            .is_some_and(settings::is_login),
        "app login is not <slug>[bot]",
    );
}

fn factory_problems(
    s: &Concierge,
    factories: &BTreeMap<String, ConciergeFactory>,
    check: &mut impl FnMut(bool, &str),
) {
    check(!factories.is_empty(), "no factory is named");
    for (name, f) in factories {
        let problem = |what: &str| format!("factory {name:?}: {what}");
        check(
            settings::is_name(name) && name != settings::CONCIERGE,
            &problem("not a factory's name"),
        );
        check(
            settings::is_repo(&f.repo),
            &problem("repo is not owner/name"),
        );
        check(
            settings::is_origin(&f.dashboard),
            &problem("dashboard is not an origin"),
        );
        check(
            host(&f.dashboard) != host(&s.url),
            &problem("dashboard is on the concierge's own host"),
        );
        check(
            settings::is_server_url(&f.mcp_url),
            &problem("mcp_url is not an http(s) URL without a user or a query"),
        );
    }
}

/// Whether `link` is `http(s)://<host>[:<port>]/f/<factory>` and nothing
/// more: the shape the page draws a link for (`WIZARD` in `concierge.js`).
pub fn wizard_link_ok(link: &str, factory: &str) -> bool {
    let Some(rest) = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))
    else {
        return false;
    };
    let Some((authority, path)) = rest.split_once('/') else {
        return false;
    };
    let (host, port) = authority
        .split_once(':')
        .map_or((authority, None), |(h, p)| (h, Some(p)));
    let host_ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    let port_ok =
        port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
    let factory_ok = !factory.is_empty()
        && factory
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    host_ok && port_ok && factory_ok && path == format!("f/{factory}")
}

/// The host of an origin, without its scheme and port.
fn host(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    rest.split(':').next().unwrap_or(rest)
}

/// Whether a secret's file of mode `mode` and owner `uid` is one to use: nobody
/// but its owner reads it, or it is root's and only its group reads it, which
/// is how a service reads a key it cannot write.
pub fn secret_mode_ok(mode: u32, uid: u32) -> bool {
    mode & 0o077 == 0 || (uid == 0 && mode & 0o037 == 0)
}

/// A secret from its file, which `secret_mode_ok` lets it use, and not empty:
/// `concierge create` writes them root's and of mode 640, and the service
/// reads them through its group. The error names the file, never what is in
/// it.
pub fn secret(path: &Path) -> Result<String, String> {
    let at = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("{at}: {e}"))?;
    if !secret_mode_ok(meta.permissions().mode(), meta.uid()) {
        return Err(format!(
            "{at}: a secret's file must be mode 600, or 640 and root's"
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!("{at}: empty"));
    }
    Ok(value.to_owned())
}
