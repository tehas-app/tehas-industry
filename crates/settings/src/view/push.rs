//! What provision pushes into a factory's instance, made once for every
//! caller: `factory create` and `factory upgrade` push it, and `cargo xtask
//! config-check --render` writes it out for tehas's own config check (plan
//! `2026-11-21-coding-standard-v2.md`, I12). Which of the factory's files
//! go ([`files`]), its `instance.env` with industry's lines
//! ([`instance_env`]), industry's `models.json` for a factory on the
//! gateway ([`models`]), and the app the factory acts as
//! ([`acting_app_id`]).

use crate::{Factory, MODELS, Settings, app_id};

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
        serde_json::from_str(models).map_err(|e| crate::parse_error(MODELS, e))?;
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
/// instance, by name: each of [`instance_files`](crate::instance_files) that is a regular file in
/// `f.dir`, never a link out of it, and with `gateway_models`
/// [`MODELS`] too when the factory has none of its own, for industry's copy
/// ([`models`]). `factory create` pushes them with it,
/// `factory upgrade` without it (it pushes the factory's own files before
/// `tehas update`, and no cycle reads the gateway copy between), and
/// `cargo xtask config-check --render` writes them with it.
pub fn files(f: &Factory, gateway_models: bool) -> Vec<String> {
    let mut files: Vec<String> = crate::instance_files()
        .filter(|name| std::fs::symlink_metadata(f.dir.join(name)).is_ok_and(|m| m.is_file()))
        .map(str::to_owned)
        .collect();
    if gateway_models && !f.has_own_models() {
        files.push(MODELS.to_owned());
    }
    files
}

/// The ID of the app factory `f` acts as: its own `[adapter]`, else
/// industry's ([`app_id`]). `factory create`, `factory upgrade` and `cargo
/// xtask config-check --render` all ask here, and none reads a secret for it.
pub fn acting_app_id(s: &Settings, f: &Factory) -> Result<u64, String> {
    match &f.app {
        Some(g) => Ok(g.app_id),
        None => app_id(s),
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
        serde_json::from_str(models).map_err(|e| crate::parse_error(MODELS, e))?;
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

/// Whether the workshop's chat reads factory `name` through its MCP server,
/// and so gets its key pushed.
pub fn mcp_readers(s: &Settings, name: &str) -> bool {
    s.workshop
        .as_ref()
        .is_some_and(|c| c.factories.iter().any(|f| f == name))
}

/// The secrets industry pushes into factory `f`'s `~/.config/tehas/env`
/// that the settings name, in the order it writes them: the gateway's key
/// for each provider of industry's `models.json`, then the MCP keys of the
/// chat. The tokens a person keeps in industry's secrets
/// are not here: only a read of the secrets names them.
pub fn secret_names(s: &Settings, f: &Factory) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    if let Some(m) = models(s, f)? {
        names.extend(providers(&m)?.iter().map(|p| model_key_env(p)));
    }
    if mcp_readers(s, &f.name) {
        names.push(MCP_KEYS.to_owned());
    }
    Ok(names)
}

/// The value a redacted copy of an env file gives each secret, written as
/// it is, never quoted: a quoted `'<redacted>'` would read as a real value,
/// and bash refuses the bare form, so no working env file holds it.
const REDACTED: &str = "<redacted>";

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
/// ([`acting_app_id`]), as tehas 2.2 names it. Industry writes it for a
/// release that reads it ([`Pushed::adapter_app_id`]) and drops the
/// factory's own line ([`apps_in_env`]).
const ACTING_APP: &str = "TEHAS_ADAPTER_APP_ID";

/// [`ACTING_APP`] under its name before tehas 2.2, the only one a 2.1
/// release reads. tehas 2.2 reads it too until 2.3, with a warning on
/// every call. Industry writes it for a release that does not read the
/// new name, and drops the factory's own line as it does the new one.
const ACTING_APP_2_1: &str = "TEHAS_GITHUB_APP_ID";

/// The setting of tehas that names a second app the factory trusts as its
/// millwright. Industry writes it and drops the factory's own line
/// ([`apps_in_env`]).
const MILLWRIGHT_APP: &str = "TEHAS_MILLWRIGHT_APP";

/// The setting of tehas that names the address its dashboard and edge
/// router listen on. Industry writes it when the factory's own
/// `instance.env` does not set it ([`instance_env`]), with [`HOST_ADDR_ANY`].
pub(crate) const HOST_ADDR: &str = "TEHAS_HOST_ADDR";

/// The value of [`HOST_ADDR`] a factory gets when its own `instance.env`
/// sets none: every address of its machine. The machine's address is
/// Incus's to give and may change, and tehas's own default listens only
/// inside the machine, where the host's front proxy cannot reach it.
pub(crate) const HOST_ADDR_ANY: &str = "0.0.0.0";

/// What industry adds to a factory's own `instance.env` when it pushes it.
/// Each is a name or a number, never a secret: a secret reaches the factory
/// in its tokens file, by its own variable.
pub struct Pushed<'a> {
    /// The factory's [`Settings::model_lines`](crate::Settings::model_lines).
    pub models: &'a [(String, String)],
    /// The app the factory acts as: its own `[adapter]`, else industry's.
    pub app_id: u64,
    /// Whether every tehas that reads the pushed file reads the app under
    /// [`ACTING_APP`], so the push names it so: provision's
    /// `takes_adapter_app_id` decides it from the tags. Otherwise the push
    /// names it [`ACTING_APP_2_1`], which a 2.1 release reads alone.
    pub adapter_app_id: bool,
    /// The login of industry's app, when the factory acts as an app of its
    /// own ([`Factory::app`](crate::Factory::app)) and trusts industry's as its millwright: due
    /// exactly when `app` is set. Provision's `FactoryApp::of` and the
    /// render of `cargo xtask config-check` both decide it so.
    pub millwright: Option<&'a str>,
    /// The size's concurrency.
    pub concurrency: u32,
    /// The factory's own `cycles`, when it names them: its
    /// `TEHAS_SLICE_CONTAINERS`, so each sandbox gets its `cycle_memory`.
    pub slice_containers: Option<u32>,
    /// The plugin lines from industry's list and the factory's record
    /// ([`Settings::plugin_lines`](crate::Settings::plugin_lines)):
    /// `TEHAS_PLUGINS`, `TEHAS_PLUGINS_OFF`, and a grants and origins
    /// line per plugin the record holds. Each value is one word or more,
    /// so the block writes them quoted: tehas reads the file as shell.
    pub plugins: &'a [(String, String)],
    /// The factory's upstream for the gateway's adapter listener, the four
    /// lines of [`adapter_upstream`](crate::view::adapter_upstream) in
    /// order: the address, the pins, and the paths of the factory's client
    /// certificate and key on its machine. Given when the push writes
    /// them: only once the vendored kit's words open the upstream, and
    /// only to a release that takes it. Written quoted, as the plugin
    /// block is, so a value of two pins sets both when tehas sources the
    /// file as shell. Four or none: never some of them.
    pub upstream: Option<&'a [String; 4]>,
    /// The login the gateway's minted tokens act as, the fifth line of
    /// the adapter upstream's block: `TEHAS_BOT_LOGIN`. Given beside
    /// [`Pushed::upstream`] only when the factory's kit names the word
    /// that says it loads the line; `None` writes no line and the block
    /// stays the four lines it was, byte for byte. A login that is not
    /// `<slug>[bot]`, the shape a mint answers, stops the push naming
    /// it. With no upstream the login writes nothing, whatever it holds.
    pub bot_login: Option<&'a str>,
}

/// `text`, a factory's `instance.env`, as industry pushes it: the lines of
/// `[models]` ([`with_lines`]), then [`HOST_ADDR`] when the factory's own
/// text sets none, then the app it acts as, under the name the release
/// reads ([`Pushed::adapter_app_id`]), then the plugin
/// block and the adapter upstream's ([`Pushed::upstream`]) when given,
/// the upstream's block with its fifth line when a login was given
/// beside it ([`Pushed::bot_login`]), then the size's
/// [`MAX_CYCLES`]. tehas sources the file as shell, so a
/// later line wins.
/// Any line of the factory's own that sets the app, under either of its
/// names, or the millwright's app and nothing else is dropped, as the shell reads the file (settings'
/// `env_lines`): a line of a here document stays. The settings refuse any
/// other assignment of the two ([`apps_in_env`]), and [`MAX_CYCLES`], in its
/// copy. `Err` says what [`own_refused`] finds in the factory's own text,
/// which the load refuses too: an adapter upstream name in a plain
/// spelling, in the text or in its lines as this writes them, since the
/// pair is industry's alone, and a line this would join to another. The
/// one place the pushed text is made: `factory create`, `factory upgrade`
/// and `cargo xtask config-check --render` all write this.
pub fn instance_env(text: &str, add: &Pushed<'_>) -> Result<String, String> {
    let refused = own_refused(text);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    let mut out = own_lines(&with_lines(text, add.models));
    // A value the factory sets is its own and stays as it is, whatever it
    // holds: industry writes the line only where the factory has none, so
    // the push of a factory that has one adds nothing for it.
    if !own_host_addr(text) {
        out.push_str(&format!(
            "# Set by industry: the dashboard listens on every address of the machine.\n{HOST_ADDR}={HOST_ADDR_ANY}\n"
        ));
    }
    let acting = if add.adapter_app_id {
        ACTING_APP
    } else {
        ACTING_APP_2_1
    };
    out.push_str(&format!(
        "# Set by industry: the app it acts as.\n{acting}={}\n",
        add.app_id
    ));
    if let Some(login) = add.millwright {
        out.push_str(&format!(
            "# Set by industry: its millwright, industry's app.\n{MILLWRIGHT_APP}={login}\n"
        ));
    }
    if let Some(n) = add.slice_containers {
        out.push_str(&format!(
            "# Set by industry from the factory's cycles.\n{}={n}\n",
            crate::SLICE_CONTAINERS
        ));
    }
    // The plugin lines come next and the size's line stays the last, so
    // the order of the file is the order of the blocks above. The values
    // hold words parted by single spaces, so each is quoted: tehas
    // sources the file as shell.
    if !add.plugins.is_empty() {
        out.push_str("# Set by industry from its plugin list and the record.\n");
        for (name, value) in add.plugins {
            out.push_str(&format!("{name}=\"{value}\"\n"));
        }
    }
    // The upstream's pins are two words before a rotation, so the lines
    // are quoted as the plugin block is. Each value passed the factory's
    // rule in `adapter_upstream`, which takes no quote, `$`, backtick or
    // backslash. The login its tokens act as joins the four as a fifth
    // line only when one was given, and the comment names it then; the
    // four alone, and their comment, stay byte for byte what they were.
    if let Some(lines) = add.upstream {
        let login = add
            .bot_login
            .map(super::upstream::bot_login_line)
            .transpose()?;
        out.push_str(if login.is_some() {
            "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as.\n"
        } else {
            "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n"
        });
        for line in lines.iter().chain(login.iter()) {
            let (name, value) = line.split_once('=').unwrap_or((line, ""));
            out.push_str(&format!("{name}=\"{value}\"\n"));
        }
    }
    out.push_str(&format!(
        "# Set by industry from the factory's size.\n{MAX_CYCLES}={}\n",
        add.concurrency
    ));
    Ok(out)
}

/// Whether a factory's own `instance.env`, `text`, has a hand in
/// [`HOST_ADDR`]: an assignment as the shell reads it, or any line outside
/// a comment that names it, such as a here document or an `eval`. Then
/// [`instance_env`] writes no line of its own, since a later line would win
/// over the factory's value. A comment that names it sets nothing.
fn own_host_addr(text: &str) -> bool {
    crate::env_value(text, HOST_ADDR).is_some()
        || text
            .lines()
            .any(|l| !l.trim_start().starts_with('#') && l.contains(HOST_ADDR))
}

/// The lines of `text` as [`instance_env`] writes them, before its own
/// blocks: each without its line ending's carriage return, and with no line
/// that sets the app or the millwright's app and nothing else ([`dropped`]).
fn own_lines(text: &str) -> String {
    crate::env_lines(text)
        .into_iter()
        .filter(|(_, names)| !dropped(names))
        .map(|(l, _)| format!("{}\n", l.lines().next().unwrap_or_default()))
        .collect()
}

/// Why [`instance_env`] refuses a factory's own `instance.env`, `text`, and
/// the load refuses it too. First each adapter upstream name the text
/// holds in a plain spelling (`upstream_in_env`), then each the lines as
/// the push writes them hold ([`own_lines`]) and the text does not: the
/// check sees what is pushed. Then each line the push would join to one it
/// does not go on to in the text ([`joined`]), so no rewrite of the push
/// makes two of the factory's lines one.
pub(crate) fn own_refused(text: &str) -> Vec<String> {
    let mut why = super::upstream_in_env(text);
    for pushed in super::upstream_in_env(&own_lines(text)) {
        if !why.contains(&pushed) {
            why.push(pushed);
        }
    }
    why.extend(joined(text));
    why
}

/// Each line of `text` whose last backslash the push would make go on to
/// another line than in `text`, named by its number: a line that ends in a
/// backslash and a carriage return, which the push takes out, and the
/// last line, after which the push writes industry's lines. A line that
/// ends in a backslash newline and is not the last goes on to the same
/// line in both: the line after it does not start a command, so the push
/// never drops it. The shell's quotes are not read here, so a line inside
/// a quote is refused alike, on the safe side.
fn joined(text: &str) -> Vec<String> {
    let lines = crate::env_lines(text);
    let last = lines.len();
    lines
        .iter()
        .enumerate()
        .filter(|(_, (_, names))| !dropped(names))
        .filter(|(i, (l, _))| {
            let pushed = l.lines().next().unwrap_or_default();
            let ends = pushed.len() - pushed.trim_end_matches('\\').len();
            ends % 2 == 1 && !(l.ends_with("\\\n") && i + 1 < last)
        })
        .map(|(i, _)| {
            format!(
                "line {} ends in a backslash, and the push, which takes out carriage returns and the lines industry sets, would join it to a line it does not go on to here; take the backslash out",
                i + 1
            )
        })
        .collect()
}

/// Whether [`instance_env`] drops a line of the factory's own that sets
/// `names`: it sets the app, under either of its names, or the
/// millwright's app, and nothing else.
fn dropped(names: &[String]) -> bool {
    !names.is_empty() && names.iter().all(|n| SET_BY_INDUSTRY.contains(&n.as_str()))
}

/// The settings industry writes and a factory's own `instance.env` may set
/// only on a line of their own, which the push drops: the app under both
/// of its names, and the millwright's app.
const SET_BY_INDUSTRY: [&str; 3] = [ACTING_APP, ACTING_APP_2_1, MILLWRIGHT_APP];

/// Why a factory's own `instance.env` would set the app or the millwright's
/// app past industry's, if it would: [`instance_env`] drops only a line that
/// sets them and nothing else, so any other assignment of them is refused.
/// Industry adds no millwright line when the factory has no app of its own,
/// so a kept one would reach the machine.
pub(crate) fn apps_in_env(text: &str) -> Vec<String> {
    let set = crate::env_assignments(text);
    let lines = crate::env_lines(text);
    SET_BY_INDUSTRY
        .into_iter()
        .filter(|name| {
            let all = set.iter().filter(|(n, _)| n == name).count();
            let gone = lines
                .iter()
                .filter(|(_, names)| dropped(names))
                .flat_map(|(_, names)| names)
                .filter(|n| n == name)
                .count();
            all > gone
        })
        .map(|name| {
            format!(
                "{name} is set by industry, which drops only a line that sets it and nothing else; give it a line of its own or take it out"
            )
        })
        .collect()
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

/// The variable a factory reads the key of model provider `provider` from:
/// `TEHAS_MODEL_KEY_<PROVIDER>`, as tehas names it (`tehas setup`, `lib/models.sh`).
pub fn model_key_env(provider: &str) -> String {
    format!(
        "TEHAS_MODEL_KEY_{}",
        provider.to_ascii_uppercase().replace('-', "_")
    )
}
