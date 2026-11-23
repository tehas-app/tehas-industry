//! What provision pushes into a factory's instance, made once for every
//! caller: `factory create` and `factory upgrade` push it, and `cargo xtask
//! config-check --render` writes it out for tehas's own config check (plan
//! `2026-11-21-coding-standard-v2.md`, I12). Which of the factory's files
//! go ([`files`]), its `instance.env` with industry's lines
//! ([`instance_env`]), industry's `models.json` for a factory on the
//! gateway ([`models`]), and the app the factory acts as
//! ([`acting_app_id`]).

use std::collections::BTreeMap;

use crate::{Factory, MODELS, NO_GITHUB, Settings, app_id, envfile};

/// Industry's `models.json` for a factory in `pool`: every provider at the
/// gateway's endpoint for the pool, its key the one tehas reads for that
/// provider. No backup endpoint: failover between a pool's servers is the
/// gateway's. Reached through [`models`].
fn gateway_models(models: &str, url: &str, pool: &str) -> Result<String, String> {
    models_at(models, url, pool, |name| {
        format!("${}", model_key_env(name))
    })
}

/// Industry's `models.json` for a program that reaches the gateway through
/// `url`, a relay that adds the key: pi needs a word in `apiKey` to call a
/// provider at all, and the relay replaces it. Public for the workshop's
/// relay, which no factory's settings name.
pub fn relay_models(models: &str, url: &str, pool: &str) -> Result<String, String> {
    models_at(models, url, pool, |_| "relay".to_owned())
}

fn models_at(
    models: &str,
    url: &str,
    pool: &str,
    key: impl Fn(&str) -> String,
) -> Result<String, String> {
    let mut v: serde_json::Value =
        serde_json::from_str(models).map_err(|e| format!("{}: {e}", MODELS))?;
    let providers = v
        .get_mut("providers")
        .and_then(|p| p.as_object_mut())
        .ok_or_else(|| format!("{}: no providers", MODELS))?;
    for (name, p) in providers.iter_mut() {
        let p = p
            .as_object_mut()
            .ok_or_else(|| format!("{}: a provider is not an object", MODELS))?;
        p.insert("baseUrl".into(), format!("{url}/{pool}/v1").into());
        p.insert("apiKey".into(), key(name).into());
        p.remove("backupBaseUrl");
        p.remove("backupApiKey");
    }
    let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// The files of factory `f`'s directory that are pushed into its
/// instance, by name: each of [`instance_files`] that is a regular file in
/// `f.dir`, never a link out of it, and with `gateway_models`
/// [`MODELS`] too when the factory has none of its own, for industry's copy
/// ([`models`]). `factory create` pushes them with it,
/// `factory upgrade` without it (it pushes the factory's own files before
/// `tehas update`, and no cycle reads the gateway copy between), and
/// `cargo xtask config-check --render` writes them with it.
pub fn files(f: &Factory, gateway_models: bool) -> Vec<String> {
    let mut files: Vec<String> = instance_files()
        .filter(|name| std::fs::symlink_metadata(f.dir.join(name)).is_ok_and(|m| m.is_file()))
        .map(str::to_owned)
        .collect();
    if gateway_models && !f.has_own_models() {
        files.push(MODELS.to_owned());
    }
    files
}

/// The ID of the app factory `f` acts as: its own `[github]`, else
/// industry's ([`app_id`], from `[github] app_id` or, with `secrets`,
/// industry's shared layer). With no `secrets` no secret is read, and an ID
/// found only there is [`NO_GITHUB`]. `factory create` and `factory upgrade`
/// pass the tokens; `cargo xtask config-check --render` passes none.
pub fn acting_app_id(s: &Settings, f: &Factory, secrets: Option<&str>) -> Result<u64, String> {
    match (&f.app, s.github, secrets) {
        (Some(g), _, _) => Ok(g.app_id),
        (None, Some(g), _) => Ok(g.app_id),
        (None, None, Some(secrets)) => app_id(s, secrets),
        (None, None, None) => Err(NO_GITHUB.to_owned()),
    }
}

/// Industry's `models.json` for factory `f`, pointed at the gateway, when
/// the factory has none of its own; `None` when it has. What `factory
/// create` pushes, and what `cargo xtask config-check --render` writes.
pub fn models(s: &Settings, f: &Factory) -> Result<Option<String>, String> {
    match (&s.gateway, f.has_own_models()) {
        (_, true) => Ok(None),
        (Some(g), false) => gateway_models(&g.models, &g.url, &f.pool).map(Some),
        (None, false) => Err(format!(
            "{} has no models.json and industry.toml has no [gateway]",
            f.name
        )),
    }
}

/// The providers a `models.json` names, in its order: each one's key is
/// pushed as [`model_key_env`] for a factory on the gateway.
pub fn providers(models: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(models).map_err(|e| format!("{MODELS}: {e}"))?;
    Ok(v.get("providers")
        .and_then(|p| p.as_object())
        .ok_or_else(|| format!("{MODELS}: no providers"))?
        .keys()
        .cloned()
        .collect())
}

/// The name in the factory's `~/.config/tehas/env` of the keys its MCP
/// server takes from the workshop's chat.
pub const MCP_KEYS: &str = "TEHAS_MCP_KEYS";

/// The same for the concierge, whose keys reach the dashboard's tools alone.
pub const MCP_DASHBOARD_KEYS: &str = "TEHAS_MCP_DASHBOARD_KEYS";

/// Whether the workshop's chat and the concierge read factory `name`
/// through its MCP server: each gets its key pushed.
pub fn mcp_readers(s: &Settings, name: &str) -> (bool, bool) {
    let chat = s
        .workshop
        .as_ref()
        .is_some_and(|c| c.factories.iter().any(|f| f == name));
    let concierge = s
        .concierge
        .as_ref()
        .and_then(|c| c.factories.get(name))
        .is_some_and(|f| f.managed);
    (chat, concierge)
}

/// The secrets industry pushes into factory `f`'s `~/.config/tehas/env`
/// that the settings name, in the order it writes them: the gateway's key
/// for each provider of industry's `models.json`, then the MCP keys of the
/// chat and the concierge. The tokens a person keeps in industry's secrets
/// are not here: only a read of the secrets names them.
pub fn secret_names(s: &Settings, f: &Factory) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    if let Some(m) = models(s, f)? {
        names.extend(providers(&m)?.iter().map(|p| model_key_env(p)));
    }
    let (chat, concierge) = mcp_readers(s, &f.name);
    if chat {
        names.push(MCP_KEYS.to_owned());
    }
    if concierge {
        names.push(MCP_DASHBOARD_KEYS.to_owned());
    }
    Ok(names)
}

/// The value a redacted copy of an env file gives each secret, written as
/// it is, never quoted: a quoted `'<redacted>'` would read as a real value,
/// and bash refuses the bare form, so no working env file holds it.
pub const REDACTED: &str = "<redacted>";

/// `names` as an env file with every value [`REDACTED`], one `NAME=` line
/// each: what tehas's `config-check --env` takes for the secrets it may
/// not see.
pub fn redacted(names: &[String]) -> String {
    names.iter().map(|n| format!("{n}={REDACTED}\n")).collect()
}

/// The name tehas reads for how many cycles run side by side, set from the
/// factory's size.
pub const MAX_CYCLES: &str = "TEHAS_MAX_CYCLES";

/// The setting of tehas that names the app the factory acts as
/// ([`acting_app_id`]). Industry writes it and drops any line of the
/// factory's own copy.
const ACTING_APP: &str = "TEHAS_GITHUB_APP_ID";

/// The setting of tehas that names a second app the factory trusts as its
/// millwright. Industry writes it and drops any line of the factory's own
/// copy.
const MILLWRIGHT_APP: &str = "TEHAS_MILLWRIGHT_APP";

/// What industry adds to a factory's own `instance.env` when it pushes it.
/// Each is a name or a number, never a secret: a secret reaches the factory
/// in its tokens file, by its own variable.
pub struct Pushed<'a> {
    /// The factory's [`Settings::model_lines`](crate::Settings::model_lines).
    pub models: &'a [(String, String)],
    /// The app the factory acts as: its own `[github]`, else industry's.
    pub app_id: u64,
    /// The login of industry's app, when the factory acts as an app of its
    /// own ([`Factory::app`](crate::Factory::app)) and trusts industry's as its millwright: due
    /// exactly when `app` is set. Provision's `FactoryApp::of` and the
    /// render of `cargo xtask config-check` both decide it so.
    pub millwright: Option<&'a str>,
    /// The size's concurrency.
    pub concurrency: u32,
}

/// `text`, a factory's `instance.env`, as industry pushes it: the lines of
/// `[models]` ([`with_lines`]), then the app it acts as, then the size's
/// [`MAX_CYCLES`]. tehas sources the file as shell, so a later line wins.
/// Any line of the factory's own for the app or the millwright's app is
/// dropped, and the settings refuse [`MAX_CYCLES`] in its copy, so none of
/// industry's lines has another to win over. The one place the pushed text
/// is made: `factory create`, `factory upgrade` and `cargo xtask
/// config-check --render` all write this.
pub fn instance_env(text: &str, add: &Pushed<'_>) -> String {
    let mut out: String = with_lines(text, add.models)
        .lines()
        .filter(|l| envfile::sets(l).is_none_or(|n| n != ACTING_APP && n != MILLWRIGHT_APP))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(&format!(
        "# Set by industry: the app it acts as.\n{ACTING_APP}={}\n",
        add.app_id
    ));
    if let Some(login) = add.millwright {
        out.push_str(&format!(
            "# Set by industry: its millwright, industry's app.\n{MILLWRIGHT_APP}={login}\n"
        ));
    }
    out.push_str(&format!(
        "# Set by industry from the factory's size.\n{MAX_CYCLES}={}\n",
        add.concurrency
    ));
    out
}

/// `text` with `lines` after it, as `instance.env` is pushed: tehas
/// sources the file as shell, so a later line wins.
pub fn with_lines(text: &str, lines: &[(String, String)]) -> String {
    let mut out = text.to_owned();
    if lines.is_empty() {
        return out;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("# Set by industry from [models].\n");
    for (k, v) in lines {
        out.push_str(&format!("{k}={v}\n"));
    }
    out
}

/// A `[models]` table, in `industry.toml` or a factory's `factory.toml`:
/// the model of each role, by its key ([`DEFAULT_ROLE`](crate::DEFAULT_ROLE) or one of
/// [`ROLES`](crate::ROLES)). Industry writes the matching `PI_ENSEMBLE_*` lines into the
/// `instance.env` it pushes, each with the provider of `models.json` that
/// offers the model ([`RoleModels::env`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleModels(pub BTreeMap<String, String>);

impl RoleModels {
    /// These, with `base`'s for each key these do not set.
    pub(crate) fn over(&self, base: &RoleModels) -> RoleModels {
        let mut out = base.0.clone();
        out.extend(self.0.iter().map(|(k, v)| (k.clone(), v.clone())));
        RoleModels(out)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The `instance.env` lines for these: `PI_ENSEMBLE_SUBAGENT_MODEL` and
    /// `_PROVIDER` for the default, `PI_ENSEMBLE_MODEL_<ROLE>` and
    /// `PI_ENSEMBLE_PROVIDER_<ROLE>` for a role. The provider is the one of
    /// `catalog` that offers the model; a model no provider or several
    /// offer is refused, since pi could not tell which one to call.
    pub fn env(&self, catalog: &crate::Models) -> Result<Vec<(String, String)>, Vec<String>> {
        let mut lines = Vec::new();
        let mut problems = Vec::new();
        for (role, model) in &self.0 {
            let [m, p] = crate::role_vars(role);
            match catalog.providers_of(model).as_slice() {
                [provider] => {
                    lines.push((m, model.clone()));
                    lines.push((p, (*provider).to_owned()));
                }
                [] => problems.push(format!(
                    "models {role} {model:?} is not a model of models.json"
                )),
                several => problems.push(format!(
                    "models {role} {model:?} is offered by providers {} of models.json; give each model one provider",
                    several.join(", ")
                )),
            }
        }
        if problems.is_empty() {
            Ok(lines)
        } else {
            Err(problems)
        }
    }

    /// The variables of `instance.env` these set, so the factory's own copy
    /// must not.
    pub(crate) fn vars(&self) -> Vec<String> {
        self.0.keys().flat_map(|r| crate::role_vars(r)).collect()
    }
}

/// The files of a factory's directory that are tehas's instance:
/// [`FACTORY_FILES`](crate::FACTORY_FILES) less `factory.toml`, which is industry's.
pub fn instance_files() -> impl Iterator<Item = &'static str> {
    crate::FACTORY_FILES
        .into_iter()
        .filter(|file| *file != "factory.toml")
}

/// The variable a factory reads the key of model provider `provider` from:
/// `TEHAS_MODEL_KEY_<PROVIDER>`, as tehas names it (`tehas setup`, `lib/models.sh`).
pub fn model_key_env(provider: &str) -> String {
    format!(
        "TEHAS_MODEL_KEY_{}",
        provider.to_ascii_uppercase().replace('-', "_")
    )
}

/// A variable in industry's secrets: `INDUSTRY_` and upper case. Nothing
/// named so is ever pushed to a factory.
pub fn is_industry_env(s: &str) -> bool {
    s.strip_prefix("INDUSTRY_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// The settings of a factory's MCP server, which industry sets for a
/// factory in `[workshop]` or `[concierge]` (tehas `host/docs/mcp-server.md`,
/// "Switching it on").
pub const MCP_SETTINGS: [&str; 3] = ["TEHAS_MCP", "TEHAS_MCP_KEYS", "TEHAS_MCP_DASHBOARD_KEYS"];

/// The token a factory's cycles used before tehas v0.27.0, which refuses it:
/// `factory create` leaves it out of the factory's tokens.
pub const CYCLE_TOKEN: &str = "GH_CYCLE_TOKEN";
