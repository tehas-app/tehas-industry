//! The seam's reader of the release's vetted entry. Industry vendors no
//! core, so it cannot link the factory's `default_adapter`; this is the
//! same rule held over the types of the vendored ports, in the one place
//! the gateway, the pages and the wizard read the entry from. The list,
//! the adapter pin and the vendored world beside this crate say together
//! which plugin carries the adapter and what it may ask of its origin:
//! one entry, whose policy is of the vendored world's major and no newer
//! than that world, and whose component is the pin's bytes, holding the
//! label a person sees, the docs a page links, the origins a request may
//! cross, and the reach that fences it.
//! Nothing else is believed: an entry that is not that one is a foreign
//! plugin, and a list with two candidates or none is held with a reason
//! that names the plugin, never repaired.

use std::collections::BTreeMap;

use serde::Deserialize;
use tehas_ports::{Item, Reach, RepoName};

/// The component's path inside the plugin's package, as the vetted entry
/// lists it. The pin holds the same bytes under the release's path.
const COMPONENT_IN_PACKAGE: &str = "dist/wasm/adapter.wasm";
/// The component's path inside the pinned release's tarball, as `pack`
/// writes it beside the adapter host.
const COMPONENT_IN_RELEASE: &str = "libexec/adapter/adapter.wasm";
/// The path of the list of stored queries inside the same tarball.
const OPERATIONS_IN_RELEASE: &str = "libexec/adapter/dist/operations.json";
/// Longest label, as the entry schema holds it.
const LABEL_MAX: usize = 24;
/// What no label holds: the characters of markup.
const LABEL_BARRED: [char; 5] = ['<', '>', '&', '"', '`'];
/// Longest docs address, as the entry schema holds it.
const DOCS_MAX: usize = 256;
/// The longest settle time an entry may say, in seconds, and the one a
/// reader takes for an entry that says none, as the entry schema holds it.
const SETTLE_MOST: u64 = 600;
/// Longest operation name, as the entry schema holds it.
const OPERATION_NAME_MAX: usize = 64;

/// The adapter of the release, as the entry states it: what the seam,
/// the pages and the wizard need of the plugin, and nothing the plugin
/// alone can say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// The plugin's name, as the list holds it.
    pub name: String,
    /// The word a person sees for this adapter.
    pub label: String,
    /// Where a person reads about it, when the entry says.
    pub docs: Option<String>,
    /// The hosts a request may cross, with their ids.
    pub origins: Vec<Origin>,
    /// The one address git may reach, `https://<host>/`, when the entry
    /// names one.
    pub git_root: Option<String>,
    /// What the adapter may ask of its origin, fenced by the ports.
    pub reach: Reach,
    /// The released queries of the plugin, by name: the sha256 of each
    /// one's text, 64 lower case hex digits. The persisted document of
    /// the reach is served from these names alone.
    pub operations: BTreeMap<String, String>,
    /// The adapter's settle time in seconds: how long after the end of a
    /// call whose answer was lost its write may still land, or stay out of
    /// the site's reads. [`SETTLE_MOST`] where the entry says none in its
    /// bounds.
    pub settle_seconds: u64,
}

impl Adapter {
    /// The host git may reach, and the origin its credential helper answers
    /// for, which is [`Adapter::git_root`] without its last `/`.
    pub fn git_origin(&self) -> Option<(&str, &str)> {
        let origin = self.git_root.as_deref()?.strip_suffix('/')?;
        Some((origin.strip_prefix("https://")?, origin))
    }
}

/// The two files git's credential helper reads in its folder, the name git
/// says and the token.
pub const GIT_FILES: [&str; 2] = ["user", "token"];
/// The name git says beside a token of an App, as the factory says it.
const GIT_USER: &str = "x-access-token";

/// [`GIT_FILES`] for `token`, each name with its text. A token that is empty,
/// or holds a space or a control character, is refused.
pub fn git_files(token: &str) -> Result<[(&'static str, String); 2], String> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("the token is empty or not one word".to_owned());
    }
    let [user, secret] = GIT_FILES;
    Ok([
        (user, format!("{GIT_USER}\n")),
        (secret, format!("{token}\n")),
    ])
}

/// One origin of the entry: an id the rows name it by, a host, and
/// whether the release lets a credential ride it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The id a route or a row names this origin by.
    pub id: String,
    /// The host, without scheme and without a port.
    pub host: String,
    /// The release flags this host as one a credential may ride.
    pub credential: bool,
}

/// The shipped texts, compiled in from the vendored folder and its pin:
/// the vetted list, the adapter pin, and the world the vendored caller
/// speaks. A program passes these; a law passes a fixture in their place.
pub const SHIPPED_LIST: &str = include_str!("../../../vendor/tehas/api/plugins-default");
pub const SHIPPED_PIN: &str = include_str!("../../../vendor/tehas-adapter.pin");
pub const SHIPPED_WORLD: &str = include_str!("../../../vendor/tehas/api/adapter/adapter.wit");

/// The adapter of the release, from the three texts beside this crate:
/// `list` a vetted plugin list, `pin` an adapter pin, and `world` the
/// vendored world's WIT, whose package line is the newest world a candidate's
/// policy may name: the same major, and no newer than that line. A list that
/// is not the one it writes, a world that names no adapter package, a pin
/// without its component line, a
/// candidate whose bytes are not the pin's, two candidates or none, two
/// origins under one id or on one host, and an entry without its label,
/// origins, reach or operations, or with a label that holds markup or a
/// hidden character, are each refused with a reason that names the plugin.
/// `docs` is the one field an entry may leave out.
pub fn adapter(list: &str, pin: &str, world: &str) -> Result<Adapter, String> {
    let read: DefaultList = serde_json::from_str(list)
        .map_err(|why| format!("the vetted list does not read: {why}"))?;
    if read.api != 1 {
        return Err(format!(
            "the vetted list writes api {}, which this reader does not know",
            read.api
        ));
    }
    let named = world_name(world)?;
    let component = pin_component(pin)?;
    let mut found: Vec<(&str, &VettedEntry)> = Vec::new();
    for listed in &read.entries {
        if serves(&listed.entry.policy, &named) {
            found.push((listed.plugin.as_str(), &listed.entry));
        }
    }
    let (name, entry) = match found.as_slice() {
        [] => {
            return Err(format!(
                "the vetted list carries no entry that serves {named}"
            ));
        }
        [only] => *only,
        many => {
            let names: Vec<&str> = many.iter().map(|(plugin, _)| *plugin).collect();
            return Err(format!(
                "the vetted list carries {} entries that serve {named}: {}",
                names.len(),
                names.join(", ")
            ));
        }
    };
    if entry.tests != "passed" {
        return Err(format!(
            "{name}: its tests are not passed: the entry says {:?}",
            entry.tests
        ));
    }
    if entry.state != "vetted" {
        return Err(format!(
            "{name}: its state is not vetted: the entry says {:?}",
            entry.state
        ));
    }
    let given = entry
        .wasm
        .get(COMPONENT_IN_PACKAGE)
        .ok_or_else(|| format!("{name}: no component is listed beside the world it names"))?;
    if given.sha256 != component {
        return Err(format!(
            "{name}: its component is not the pinned bytes of {COMPONENT_IN_RELEASE}"
        ));
    }
    if entry.label.is_empty() {
        return Err(format!("{name}: the entry holds no label for people"));
    }
    if entry.label.chars().count() > LABEL_MAX {
        return Err(format!("{name}: its label is longer than {LABEL_MAX}"));
    }
    if wire::view_list::hides(&entry.label) || entry.label.contains(LABEL_BARRED) {
        return Err(format!(
            "{name}: its label holds markup, a control character or one that hides"
        ));
    }
    let docs = if entry.docs.is_empty() {
        None
    } else if entry.docs.chars().count() > DOCS_MAX
        || !entry.docs.starts_with("https://")
        || entry.docs.chars().any(|b| "?#@".contains(b))
    {
        return Err(format!("{name}: its docs are no https address"));
    } else {
        Some(entry.docs.clone())
    };
    if entry.origins.is_empty() {
        return Err(format!("{name}: the entry holds no origins"));
    }
    let mut origins = Vec::with_capacity(entry.origins.len());
    let mut ids: Vec<&str> = Vec::with_capacity(entry.origins.len());
    let mut hosts: Vec<String> = Vec::with_capacity(entry.origins.len());
    for origin in &entry.origins {
        let host_ok = !origin.host.is_empty() && !origin.host.chars().any(|b| "/:@?# ".contains(b));
        let id_ok = !origin.id.is_empty()
            && origin
                .id
                .chars()
                .next()
                .is_some_and(|b| b.is_ascii_lowercase())
            && origin
                .id
                .chars()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == '-');
        if !host_ok || !id_ok {
            return Err(format!("{name}: its origin {} is no origin", origin.id));
        }
        // The rows name an origin by its id and the requests carry the
        // host: one id for two hosts or two ids for one host and the
        // two matchings stop being facts. A host is one host whatever
        // its case, as the wire spells it.
        if ids.contains(&origin.id.as_str()) {
            return Err(format!("{name}: two origins carry the id {}", origin.id));
        }
        ids.push(origin.id.as_str());
        let host = origin.host.to_lowercase();
        if hosts.contains(&host) {
            return Err(format!(
                "{name}: two origins carry the host {}",
                origin.host
            ));
        }
        hosts.push(host);
        origins.push(Origin {
            id: origin.id.clone(),
            host: origin.host.clone(),
            credential: origin.credential,
        });
    }
    // git is sent a token there, so it is https and one host the entry's
    // origins name: no port, no user and no path.
    if let Some(root) = &entry.git_root
        && !root
            .strip_prefix("https://")
            .and_then(|rest| rest.strip_suffix('/'))
            .is_some_and(|host| hosts.iter().any(|h| h == host))
    {
        return Err(format!(
            "{name}: its git root is not https and one of its origins"
        ));
    }
    let reach = entry
        .reach
        .clone()
        .ok_or_else(|| format!("{name}: the entry holds no reach to fence it"))?;
    reach
        .check()
        .map_err(|why| format!("{name}: the entry's reach is refused: {why}"))?;
    // The released queries the persisted document is served from: an
    // entry that names none fences that address with nothing, and an
    // operation whose hash is no hash stands for no text.
    if entry.operations.is_empty() {
        return Err(format!("{name}: the entry holds no operations"));
    }
    for (operation, hash) in &entry.operations {
        if operation.is_empty() || operation.chars().count() > OPERATION_NAME_MAX {
            return Err(format!(
                "{name}: its operation name is empty or longer than {OPERATION_NAME_MAX}"
            ));
        }
        is_hash(hash, "its operation hash").map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(Adapter {
        name: name.to_owned(),
        label: entry.label.clone(),
        docs,
        origins,
        git_root: entry.git_root.clone(),
        reach,
        operations: entry.operations.clone(),
        settle_seconds: entry
            .settle_seconds
            .filter(|s| (1..=SETTLE_MOST).contains(s))
            .unwrap_or(SETTLE_MOST),
    })
}

/// Whether an adapter whose policy is `policy` serves the world `named`, both
/// `<package>@<major>.<minor>.<patch>`: the same package and major, and a
/// version no newer than the world's. A minor only adds, so an adapter of an
/// older one may still serve; one of a newer one may need what this world lacks.
/// Which versions load is the adapter host's to say, and this reader does not
/// know its list. A version of another shape serves nothing.
fn serves(policy: &str, named: &str) -> bool {
    let (Some((package, has)), Some((world, wants))) = (version(policy), version(named)) else {
        return false;
    };
    package == world && has[0] == wants[0] && has <= wants
}

/// The package and the three numbers of `<package>@<major>.<minor>.<patch>`,
/// each number written the one way it can be.
fn version(word: &str) -> Option<(&str, [u64; 3])> {
    let (package, rest) = word.split_once('@')?;
    let mut parts = rest.split('.');
    let mut whole = || {
        let part = parts.next()?;
        let n = part.parse::<u64>().ok()?;
        (n.to_string() == part).then_some(n)
    };
    let three = [whole()?, whole()?, whole()?];
    parts.next().is_none().then_some((package, three))
}

/// The world the vendored WIT speaks: its package line. A WIT of no package
/// line, or of two, is refused: every policy is measured against that line, so
/// it can be no guess.
fn world_name(world: &str) -> Result<String, String> {
    let lines: Vec<&str> = world
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("package "))
        .collect();
    let [only] = lines.as_slice() else {
        return Err(format!(
            "the vendored world names {} packages, not one",
            lines.len()
        ));
    };
    let body = only
        .strip_prefix("package ")
        .and_then(|rest| rest.strip_suffix(';'))
        .ok_or_else(|| "the vendored world's package line is malformed".to_owned())?;
    if !body.starts_with("tehas:adapter@") || body.len() == "tehas:adapter@".len() {
        return Err(format!(
            "the vendored world is {body}, not an adapter world"
        ));
    }
    Ok(body.to_owned())
}

/// The release of the adapter and its list of stored queries, as a reader of
/// another release compares them: the pin's tag, and the sha256 of the bytes
/// of `dist/operations.json` in that release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Released {
    /// The release's tag, `v` first.
    pub release: String,
    /// The sha256 of the release's list, 64 lower case hex digits.
    pub operations: String,
}

/// The [`Released`] of `pin`, the tag as the pull of the adapter wrote it,
/// which takes a release's tag alone. A pin without its tag line, with two, or
/// without its list's line is refused.
pub fn released(pin: &str) -> Result<Released, String> {
    let read = read_pin(pin)?;
    let release = read
        .tag
        .ok_or_else(|| "the pin names no tag".to_owned())?
        .to_owned();
    Ok(Released {
        release,
        operations: read.file(OPERATIONS_IN_RELEASE)?,
    })
}

/// A pin as its lines write it: the tag, and the hash of each file by its
/// path in the release.
struct Pin<'a> {
    tag: Option<&'a str>,
    files: BTreeMap<&'a str, &'a str>,
}

impl Pin<'_> {
    /// The hash the pin's `file` line holds for `path`.
    fn file(&self, path: &str) -> Result<String, String> {
        self.files
            .get(path)
            .map(|hash| (*hash).to_owned())
            .ok_or_else(|| format!("the pin holds no {path} line"))
    }
}

/// The pinned component's hash: the pin's `file` line for
/// [`COMPONENT_IN_RELEASE`].
fn pin_component(pin: &str) -> Result<String, String> {
    read_pin(pin)?.file(COMPONENT_IN_RELEASE)
}

/// `pin` read whole, every hash on the way a SHA-256 of lower case hex. A
/// pin that does not read is refused, not repaired.
fn read_pin(pin: &str) -> Result<Pin<'_>, String> {
    let mut tag = None;
    let mut files = BTreeMap::new();
    for line in pin.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(key), Some(value)) = (parts.next(), parts.next()) else {
            return Err(format!("the pin writes no value: {line}"));
        };
        match key {
            "tag" => {
                if tag.replace(value).is_some() {
                    return Err("the pin writes its tag twice".to_owned());
                }
            }
            "shapes" => {}
            "release" => {
                if parts.next().is_none() {
                    return Err("the pin's release line names no tarball".to_owned());
                }
                is_hash(value, "the pin's release")?;
            }
            "file" => {
                is_hash(value, "the pin's file")?;
                let Some(path) = parts.next() else {
                    return Err(format!("the pin's file line names no path: {line}"));
                };
                if files.insert(path, value).is_some() {
                    return Err(format!("the pin writes {path} twice"));
                }
            }
            other => return Err(format!("the pin writes what it does not know: {other}")),
        }
    }
    Ok(Pin { tag, files })
}

/// `hash` as the entry or its pin writes one: 64 lower case hex digits,
/// the sha256 of the bytes the line stands for. `what` names the line.
fn is_hash(hash: &str, what: &str) -> Result<(), String> {
    if hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err(format!("{what} is not 64 lower case hex digits"))
    }
}

#[derive(Debug, Deserialize)]
struct DefaultList {
    api: u32,
    entries: Vec<ListedEntry>,
}

#[derive(Debug, Deserialize)]
struct ListedEntry {
    plugin: String,
    entry: VettedEntry,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct VettedEntry {
    policy: String,
    /// What the release's own tests said of this entry when it was
    /// listed. Only a passed entry is read, as the factory's parser holds.
    tests: String,
    /// The state the release gave this entry. Only a vetted one is read,
    /// as the factory's parser holds.
    state: String,
    wasm: BTreeMap<String, WasmFile>,
    origins: Vec<EntryOrigin>,
    git_root: Option<String>,
    label: String,
    docs: String,
    reach: Option<Reach>,
    operations: BTreeMap<String, String>,
    settle_seconds: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
struct WasmFile {
    sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
struct EntryOrigin {
    id: String,
    host: String,
    credential: bool,
}

/// The host of the pages a person reads, as the shipped entry names it: its
/// origin with the id `web`. Compiled in: no host is asked. Empty when the
/// entry does not read, and then the readers below read nothing.
pub fn web_host() -> &'static str {
    static HOST: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .ok()
            .and_then(|a| a.origins.into_iter().find(|o| o.id == "web"))
            .map_or_else(String::new, |o| o.host)
    });
    &HOST
}

/// The project and the item whose page on [`web_host`] `url` is, or a place
/// on that page; None for any other address.
pub fn item_of_page(url: &str) -> Option<(RepoName, Item)> {
    tehas_ports::item_link(url, web_host())
}

/// The adapter's name as a person knows it: the shipped entry's label.
/// Compiled in: no host is asked.
pub fn label() -> &'static str {
    static LABEL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .map_or_else(|_| "the adapter".to_string(), |a| a.label)
    });
    &LABEL
}

/// The settle time of the shipped entry's adapter, in seconds. Compiled in:
/// no host is asked.
pub fn settle_seconds() -> u64 {
    static SETTLE: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
        adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).map_or(SETTLE_MOST, |a| a.settle_seconds)
    });
    *SETTLE
}

#[cfg(test)]
mod tests {
    use tehas_ports::{Item, TicketKey};

    use super::{
        DefaultList, GIT_FILES, SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD, adapter, git_files,
        item_of_page, label, released, settle_seconds, web_host,
    };

    /// The world a fixture list speaks, as its vendored WIT would.
    const WORLD: &str = "package tehas:adapter@3.0.0;\n";
    /// The policy the fixture entries carry, written whole once beside
    /// the world it names.
    const ADAPTER_3: &str = "tehas:adapter@3.0.0";
    /// An ordinary plugin's policy, written whole once.
    const PLUGIN_1: &str = "tehas:plugin@1.0.0";
    /// The component hash a fixture pin and its adapter entry share.
    const HASH: &str = "1504fe3fd08ddf1d9428207047eb53c0ea17ebad7e0e9807c8afc0a883b4ce74";
    /// A reach that keeps its own laws: one root of made up depot words.
    const REACH: &str = concat!(
        r#"{"roots":[{"origin":"api","#,
        r#""path":"/v9/yards/{owner}/sheds/{repo}","#,
        r#""barred":["repos","networks"]}]}"#,
    );

    /// A pin a law writes, holding `hash` for the component alone.
    fn pin(hash: &str) -> String {
        let zero: String = "0".repeat(64);
        let member = |c: char| {
            let one: String = c.to_string().repeat(64);
            one
        };
        format!(
            "# a pin a law writes.\ntag v2.2.0-alpha.9\nrelease {zero} \
             tehas-v2.2.0-alpha.9-linux-x86_64.tar.gz\n\
             file {} libexec/tehas-adapter\n\
             file {hash} libexec/adapter/adapter.wasm\n\
             file {} libexec/adapter/dist/routes.json\n\
             file {} libexec/adapter/dist/operations.json\n\
             shapes {}\n",
            member('a'),
            member('b'),
            member('c'),
            member('d'),
        )
    }

    /// A pin with the component's line taken out.
    fn pin_without_component() -> String {
        pin(HASH)
            .lines()
            .filter(|line| !line.ends_with(COMPONENT))
            .collect::<Vec<_>>()
            .join("\n")
    }

    const COMPONENT: &str = "libexec/adapter/adapter.wasm";

    fn list(entries: &[String]) -> String {
        format!(r#"{{"api":1,"entries":[{}]}}"#, entries.join(","))
    }

    /// An entry of `policy` with `hash` as its component and `fields`
    /// added whole: laws add or drop the label, docs and reach here.
    fn entry(plugin: &str, policy: &str, hash: &str, fields: &str) -> String {
        entry_with(
            plugin,
            policy,
            hash,
            r#"[{"id":"api","host":"api.test","credential":true}]"#,
            fields,
        )
    }

    /// As [`entry`], with the origins written whole by the law: a law
    /// puts two of them under one id or on one host here.
    fn entry_with(plugin: &str, policy: &str, hash: &str, origins: &str, fields: &str) -> String {
        format!(r#"{{"plugin":"{plugin}","list_serial":1,"entry":{{"#,)
            + &format!(r#""policy":"{policy}","#,)
            + &format!(r#""wasm":{{"dist/wasm/adapter.wasm":{{"sha256":"{hash}"}}}},"#,)
            + &format!(r#""origins":{origins}"#)
            + &if fields.is_empty() {
                String::new()
            } else {
                format!(",{fields}")
            }
            + r#"}}"#
    }

    /// The fields a complete adapter entry holds.
    fn full() -> String {
        vetted("passed", "vetted")
    }

    /// The complete fields with the vetting pair written by hand: a law
    /// stands one of them down by name with these words.
    fn vetted(tests: &str, state: &str) -> String {
        r#""label":"the fixture","docs":"https://docs.test/adapter","#.to_string()
            + &format!(
                r#""reach":{REACH},"operations":{{"Repository":"{HASH}"}},"tests":"{tests}","state":"{state}""#
            )
    }

    /// One entry, of the world the vendored WIT speaks and of the pin's
    /// bytes: the adapter, read whole.
    #[test]
    fn the_one_entry_of_the_pins_world_and_bytes_is_the_adapter() {
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &full())]);
        let got = adapter(&one, &pin(HASH), WORLD).expect("the one entry is the adapter");
        assert_eq!(got.name, "fixture");
        assert_eq!(got.label, "the fixture");
        assert_eq!(got.docs.as_deref(), Some("https://docs.test/adapter"));
        assert_eq!(
            got.origins[0],
            super::Origin {
                id: "api".to_owned(),
                host: "api.test".to_owned(),
                credential: true,
            }
        );
        assert_eq!(got.reach.roots.len(), 1);
    }

    /// Two entries of the pinned world are two adapters: the list is
    /// held, and no first is trusted over a second.
    #[test]
    fn a_second_entry_of_the_pins_world_is_refused() {
        let two = list(&[
            entry("fixture", ADAPTER_3, HASH, &full()),
            entry("other", ADAPTER_3, HASH, &full()),
        ]);
        let why = adapter(&two, &pin(HASH), WORLD).expect_err("two are no one");
        assert!(why.contains("fixture") && why.contains("other"), "{why}");
    }

    /// A list with no entry of the pinned world holds the reader: there
    /// is no adapter to run, and saying so is all a caller may get.
    #[test]
    fn no_entry_of_the_pins_world_is_refused() {
        let one = list(&[entry("fixture", PLUGIN_1, HASH, &full())]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("none is held");
        assert!(why.contains("no entry"), "{why}");
    }

    /// A candidate of another world is no adapter, even with the pin's
    /// bytes: the world the vendored caller speaks decides.
    #[test]
    fn an_entry_of_another_world_is_no_adapter() {
        let one = list(&[entry("fixture", "tehas:adapter@2.0.0", HASH, &full())]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("another world is held");
        assert!(why.contains("no entry"), "{why}");
    }

    /// The adapter's policy at `version`, and the world whose line names it.
    fn policy(version: &str) -> String {
        ADAPTER_3.replace("3.0.0", version)
    }
    fn world(version: &str) -> String {
        WORLD.replace("3.0.0", version)
    }

    /// The factory's world grows by a minor while the pinned adapter stays
    /// the one built before it: that one is still the adapter.
    #[test]
    fn an_entry_of_an_older_minor_of_the_world_is_the_adapter() {
        let newer = &world("3.1.0");
        for policy in ["3.0.0", "3.0.7", "3.1.0"].map(policy) {
            let one = list(&[entry("fixture", &policy, HASH, &full())]);
            assert!(adapter(&one, &pin(HASH), newer).is_ok(), "{policy}");
        }
        // The numbers are compared as numbers.
        let ten = &world("3.10.0");
        let one = list(&[entry("fixture", &policy("3.9.0"), HASH, &full())]);
        assert!(adapter(&one, &pin(HASH), ten).is_ok());
        // Its component is the pin's all the same.
        let foreign = list(&[entry("fixture", ADAPTER_3, &"e".repeat(64), &full())]);
        let why = adapter(&foreign, &pin(HASH), newer).expect_err("foreign bytes are held");
        assert!(why.contains("not the pinned bytes"), "{why}");
        // Two that serve it are still one too many.
        let two = list(&[
            entry("fixture", ADAPTER_3, HASH, &full()),
            entry("other", &policy("3.1.0"), HASH, &full()),
        ]);
        let why = adapter(&two, &pin(HASH), newer).expect_err("two are held");
        assert!(why.contains("2 entries"), "{why}");
    }

    /// A newer world than the vendored one, another major, another package
    /// and a version that is not three plain numbers are each no adapter.
    #[test]
    fn an_entry_the_world_does_not_cover_is_no_adapter() {
        let newer = &world("3.1.0");
        for policy in [
            policy("3.1.1"),
            policy("3.2.0"),
            policy("2.9.9"),
            policy("4.0.0"),
            PLUGIN_1.replace("1.0.0", "3.0.0"),
            policy("3.0"),
            policy("3.0.0.0"),
            policy("3.0.0-rc.1"),
            policy("3.0.0+build"),
            policy("3.00.0"),
            policy("+3.0.0"),
            policy("3.0.0 "),
            policy("3.0.18446744073709551616"),
            policy("3.0.0@3.0.0"),
            ADAPTER_3.replace("@3.0.0", ""),
        ] {
            let one = list(&[entry("fixture", &policy, HASH, &full())]);
            let why = adapter(&one, &pin(HASH), newer).expect_err(&policy);
            assert!(why.contains("no entry"), "{policy}: {why}");
        }
    }

    /// A candidate whose component is not the pinned bytes is a
    /// different program: the pin, not the entry, is the truth of bytes.
    #[test]
    fn a_component_that_is_not_the_pinned_bytes_is_no_adapter() {
        let other: String = "e".repeat(64);
        let one = list(&[entry("fixture", ADAPTER_3, &other, &full())]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("foreign bytes are held");
        assert!(why.contains("not the pinned bytes"), "{why}");
    }

    /// A pin without the component's line names nothing to match: it is
    /// refused, never completed from the entry.
    #[test]
    fn a_pin_without_the_component_line_is_refused() {
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &full())]);
        let why = adapter(&one, &pin_without_component(), WORLD).expect_err("no line is held");
        assert!(why.contains(COMPONENT), "{why}");
    }

    /// An entry that cannot say what a person sees is held: the label is
    /// no default.
    #[test]
    fn an_entry_without_its_label_is_held() {
        let fields = format!(
            r#""docs":"https://docs.test/adapter","reach":{REACH},"tests":"passed","state":"vetted""#
        );
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("no label is held");
        assert!(why.contains("no label"), "{why}");
    }

    /// The label goes on pages and into sentences: one that holds markup, a
    /// control character or one that hides is held, and the plugin is named.
    #[test]
    fn a_label_with_markup_or_a_hidden_character_is_refused() {
        let read = |label: &str| {
            let fields = full().replace("the fixture", label);
            let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
            adapter(&one, &pin(HASH), WORLD)
        };
        assert_eq!(read("Forge").expect("a plain word").label, "Forge");
        // As JSON writes them: a quote, a line break and a turn to the left.
        let taken: Vec<&str> = [
            "Forge & Co",
            "For<ge",
            "For>ge",
            r#"For\"ge"#,
            "For`ge",
            r"a\nb",
            r"For\u202ege",
        ]
        .into_iter()
        .filter(|bad| {
            !read(bad).is_err_and(|why| why.starts_with("fixture: ") && why.contains("label"))
        })
        .collect();
        assert!(taken.is_empty(), "not refused by name: {taken:?}");
    }

    /// The word the pages wear is the label of the shipped entry.
    #[test]
    fn the_label_is_the_shipped_entrys() {
        let read = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .expect("the shipped list, pin and world read as the adapter");
        assert_eq!(super::label(), read.label);
    }

    /// An entry with no reach is unfenced: a host reads only a fenced
    /// adapter, so the seam holds it too.
    #[test]
    fn an_entry_without_its_reach_is_held() {
        let fields =
            r#""label":"the fixture","docs":"https://docs.test/adapter","tests":"passed","state":"vetted""#
                .to_owned();
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("no reach is held");
        assert!(why.contains("no reach"), "{why}");
    }

    /// A reach that breaks the ports' own laws is refused with their
    /// words: the seam never weakens a vendored check.
    #[test]
    fn a_reach_that_breaks_its_own_laws_is_held() {
        let broken = r#"{"roots":[]}"#;
        let fields = r#""label":"the fixture","docs":"https://docs.test/adapter","#.to_string()
            + &format!(r#""reach":{broken},"tests":"passed","state":"vetted""#);
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("a bare reach is held");
        assert!(why.contains("roots"), "{why}");
    }

    /// An ordinary plugin's entry holds no reach and no adapter world:
    /// it stands in the list beside the adapter and is passed by, whole.
    #[test]
    fn an_ordinary_plugin_entry_is_passed_by() {
        let one = list(&[
            entry("blessed", PLUGIN_1, &"f".repeat(64), ""),
            entry("fixture", ADAPTER_3, HASH, &full()),
        ]);
        let got = adapter(&one, &pin(HASH), WORLD).expect("the ordinary one is no candidate");
        assert_eq!(got.name, "fixture");
    }

    /// The docs an entry holds are an https address or nothing: a page
    /// links what it is given, so a stranger's shape is held.
    #[test]
    fn a_docs_line_that_is_no_https_address_is_held() {
        let fields = r#""label":"the fixture","docs":"http://docs.test/adapter","#.to_string()
            + &format!(r#""reach":{REACH},"tests":"passed","state":"vetted""#);
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("plain http is held");
        assert!(why.contains("no https address"), "{why}");
    }

    /// The shipped list, as the vendored folder writes it today, reads:
    /// the reader breaks on the list, never on its shape.
    #[test]
    fn the_shipped_list_reads() {
        let read: DefaultList = serde_json::from_str(SHIPPED_LIST).expect("the shipped list reads");
        assert_eq!(read.api, 1);
        assert!(!read.entries.is_empty());
    }

    /// The three texts the product ships, read whole as its listener
    /// reads them: without this reading no factory of version 2 is
    /// served at all, so the law stands or falls on the shipped bytes.
    #[test]
    fn the_shipped_list_pin_and_world_read_as_the_adapter() {
        let read = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .expect("the shipped list, pin and world read as the adapter");
        assert_eq!(read.name, "github", "the plugin the list vets");
        assert_eq!(read.label, "GitHub", "the label the pages wear");
        let api = read
            .origins
            .iter()
            .find(|o| o.id == "api")
            .expect("the api origin the rows name");
        assert_eq!(api.host, "api.github.com", "the host its rows answer to");
        assert!(api.credential, "the api origin carries the credential");
        let names: Vec<&str> = read.origins.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(
            names,
            [
                "api",
                "assets",
                "codeload",
                "images",
                "objects",
                "user-asset",
                "web"
            ],
            "the seven hosts the shipped entry names"
        );
        assert!(read.reach.check().is_ok(), "the shipped reach stands");
    }

    /// A label row is a chosen row that carries no figure and ends in a
    /// variable, and a name with an escaped slash fits there alone. The
    /// entry says no kind for that variable, so the two rows of a label
    /// are held here by name (tehas-app/tehas-factory#5752).
    #[test]
    fn the_shipped_entrys_label_rows_are_the_two_of_a_label() {
        let read = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .expect("the shipped list, pin and world read as the adapter");
        let [root] = read.reach.roots.as_slice() else {
            panic!("one root");
        };
        let rows: Vec<(&str, &str)> = read
            .reach
            .chosen
            .iter()
            .filter(|row| row.carried.is_none() && row.path.ends_with('}'))
            .map(|row| {
                let past = row.path.strip_prefix(&root.path);
                (row.method.as_str(), past.expect("a row under the root"))
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("PATCH", "/labels/{name}"),
                ("DELETE", "/issues/{no}/labels/{name}"),
            ],
            "the label rows of the shipped entry"
        );
    }

    /// The release's own tests speaking for the entry is not opinion:
    /// an entry that was not passed is refused by name.
    #[test]
    fn an_entry_whose_tests_are_not_passed_is_refused() {
        let one = list(&[entry(
            "fixture",
            ADAPTER_3,
            HASH,
            &vetted("failing", "vetted"),
        )]);
        let why =
            adapter(&one, &pin(HASH), WORLD).expect_err("an entry of failing tests is refused");
        assert!(why.contains("not passed"), "{why}");
    }

    /// A revoked entry is no entry: the state the release gave it binds
    /// the reader, as the factory's parser holds.
    #[test]
    fn an_entry_whose_state_is_not_vetted_is_refused() {
        let one = list(&[entry(
            "fixture",
            ADAPTER_3,
            HASH,
            &vetted("passed", "revoked"),
        )]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("a revoked entry is refused");
        assert!(why.contains("not vetted"), "{why}");
    }

    /// Two origins under one id are two hosts for the word a row names
    /// an origin by: which one that row reaches stops being a fact, and
    /// the entry is held.
    #[test]
    fn two_origins_under_one_id_are_held() {
        let one = list(&[entry_with(
            "fixture",
            ADAPTER_3,
            HASH,
            r#"[{"id":"api","host":"api.test","credential":true},
                {"id":"api","host":"api2.test","credential":true}]"#,
            &full(),
        )]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("one id twice is held");
        assert!(why.contains("two origins carry the id"), "{why}");
    }

    /// Two origins on one host give the one host two ids: the map from
    /// the hosts the requests carry to the ids the rows name stops being
    /// a function, and the entry is held, whatever the case on the wire.
    #[test]
    fn two_origins_on_one_host_are_held() {
        let one = list(&[entry_with(
            "fixture",
            ADAPTER_3,
            HASH,
            r#"[{"id":"api","host":"api.test","credential":true},
                {"id":"mirror","host":"API.test","credential":false}]"#,
            &full(),
        )]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("one host twice is held");
        assert!(why.contains("two origins carry the host"), "{why}");
    }

    /// The vendored helper reads these two names, and it is given no token
    /// of two lines.
    #[test]
    fn gits_two_files_are_the_ones_its_helper_reads() {
        let helper = include_str!("../../../vendor/tehas/host/sandbox/tehas-git-credential");
        let files = git_files("a-token").expect("one word");
        assert_eq!(files.each_ref().map(|(name, _)| *name), GIT_FILES);
        for ((name, text), (its, said)) in files.iter().zip([
            ("user_file", "x-access-token\n"),
            ("token_file", "a-token\n"),
        ]) {
            assert!(helper.contains(&format!("{its}=$dir/{name}\n")), "{name}");
            assert_eq!(text, said);
        }
        for bad in ["", "two words", "two\nlines", "two\n"] {
            let why = git_files(bad).expect_err(bad);
            assert!(why.contains("not one word"), "{why}");
        }
    }

    /// git is sent a token at its root: one that is not https, or names a
    /// user, a port, a path or a host the origins lack, is held. An entry
    /// may name none.
    #[test]
    fn a_git_root_is_one_https_origin_of_the_entry() {
        let read = |root: &str| {
            let fields = format!(r#"{},"git_root":{root}"#, full());
            let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
            adapter(&one, &pin(HASH), WORLD)
        };
        let good = read(r#""https://api.test/""#).expect("one https origin");
        assert_eq!(
            good.git_origin(),
            Some(("api.test", "https://api.test")),
            "the host and the origin"
        );
        assert_eq!(read("null").expect("none named").git_origin(), None);
        for bad in [
            "http://api.test/",
            "https://api.test",
            "https://api.test/acme/",
            "https://api.test:443/",
            "https://someone@api.test/",
            "https://other.test/",
            "https:///",
            "",
        ] {
            let why = read(&format!("{bad:?}")).expect_err(bad);
            assert!(why.contains("git root"), "{bad}: {why}");
        }
        let shipped = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).expect("the shipped entry");
        assert_eq!(
            shipped.git_origin().map(|(host, _)| host),
            Some("github.com")
        );
    }

    /// An entry that names no released query is held: the persisted
    /// document is served from those names alone, so an entry without
    /// them fences the address with nothing.
    #[test]
    fn an_entry_without_its_operations_is_held() {
        let fields = r#""label":"the fixture","docs":"https://docs.test/adapter","#.to_string()
            + &format!(r#""reach":{REACH},"tests":"passed","state":"vetted""#);
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("no operations is held");
        assert!(why.contains("no operations"), "{why}");
    }

    /// An operation whose hash is no hash is held: the sha256 of the
    /// released text is the whole of what its name stands for.
    #[test]
    fn an_operation_that_names_no_hash_is_held() {
        let fields = r#""label":"the fixture","docs":"https://docs.test/adapter","#.to_string()
            + &format!(
                r#""reach":{REACH},"operations":{{"Repository":"nope"}},"tests":"passed","state":"vetted""#
            );
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("no hash is held");
        assert!(why.contains("not 64 lower case hex digits"), "{why}");
    }

    /// An operation named by nothing is held: the name is the only handle
    /// a request brings, and it must be a name.
    #[test]
    fn an_operation_of_an_empty_name_is_held() {
        let fields = r#""label":"the fixture","docs":"https://docs.test/adapter","#.to_string()
            + &format!(
                r#""reach":{REACH},"operations":{{"":"{HASH}"}},"tests":"passed","state":"vetted""#
            );
        let one = list(&[entry("fixture", ADAPTER_3, HASH, &fields)]);
        let why = adapter(&one, &pin(HASH), WORLD).expect_err("no name is held");
        assert!(why.contains("empty or longer"), "{why}");
    }

    /// The shipped entry names the host of the pages, and that host reads
    /// an item's page and a place on it.
    #[test]
    fn the_shipped_web_host_reads_a_page() {
        let host = web_host();
        let shipped = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).expect("the shipped entry");
        let git = shipped.git_origin().map(|(git, _)| git);
        assert_eq!(Some(host), git, "the pages stand where git clones from");
        assert!(!host.is_empty(), "the shipped entry names a web host");
        for at in ["", "#issuecomment-1"] {
            let url = format!("https://{host}/acme/web/issues/7{at}");
            let (repo, item) = item_of_page(&url).expect("an item's page");
            assert_eq!(repo.as_str(), "acme/web", "{url}");
            let seven = std::num::NonZeroU64::new(7).expect("seven");
            assert_eq!(item, Item::Ticket(TicketKey::Number(seven)), "{url}");
        }
        for other in [
            "https://code.test/acme/web",
            "https://code.test/acme/web/issues/7",
        ] {
            assert_eq!(item_of_page(other), None, "{other}");
        }
    }

    /// The word for the adapter is the shipped entry's label.
    #[test]
    fn the_shipped_label_is_the_entrys() {
        let read = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).expect("the shipped entry");
        assert_eq!(label(), read.label);
    }

    /// The settle time is the entry's own number, and the longest one where
    /// it says none in the bounds of its schema.
    #[test]
    fn the_settle_time_is_the_entrys_or_the_longest() {
        for (says, read) in [
            ("", 600),
            (r#","settle_seconds":null"#, 600),
            (r#","settle_seconds":0"#, 600),
            (r#","settle_seconds":601"#, 600),
            (r#","settle_seconds":45"#, 45),
        ] {
            let list = list(&[entry("fixture", ADAPTER_3, HASH, &(full() + says))]);
            let got = adapter(&list, &pin(HASH), WORLD).expect("the entry");
            assert_eq!(got.settle_seconds, read, "{says}");
        }
        assert_eq!(settle_seconds(), 60, "the shipped entry's");
    }

    /// The release and the list's checksum are the pin's own two lines.
    #[test]
    fn the_shipped_pin_names_its_release_and_its_list() {
        let read = released(SHIPPED_PIN).expect("the shipped pin");
        let line = |key: &str, end: &str| {
            let found = SHIPPED_PIN
                .lines()
                .find(|l| l.starts_with(key) && l.ends_with(end))
                .expect("the pin's line");
            found.split(' ').nth(1).expect("its value").to_owned()
        };
        assert_eq!(read.release, line("tag ", ""));
        assert_eq!(read.operations, line("file ", "/dist/operations.json"));
    }

    /// A pin that leaves one of the two out, or writes a second tag, names
    /// nothing.
    #[test]
    fn a_pin_that_does_not_name_its_release_is_refused() {
        let tag = SHIPPED_PIN
            .lines()
            .find(|l| l.starts_with("tag "))
            .expect("the tag line");
        let list = SHIPPED_PIN
            .lines()
            .find(|l| l.ends_with("/dist/operations.json"))
            .expect("the list's line");
        for (what, pin) in [
            ("no tag", SHIPPED_PIN.replace(tag, "")),
            (
                "two tags",
                SHIPPED_PIN.replace(tag, "tag v1.0.0\ntag v1.0.0"),
            ),
            ("no list", SHIPPED_PIN.replace(list, "")),
        ] {
            assert!(released(&pin).is_err(), "{what} was taken");
        }
    }

    /// The three queries the released host composes ride the entry by
    /// name and hash: the listener serves exactly those texts to the
    /// persisted address, so the entry must name them, byte for byte.
    #[test]
    fn the_shipped_entry_names_the_released_queries() {
        let read = adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .expect("the shipped list, pin and world read as the adapter");
        for (name, hash) in [
            (
                "Repository",
                "ff0ab818e2afe17c9cbeb7365464706c0c7d884e45e35c6d70bb87b4ff8703ca",
            ),
            (
                "SearchCount",
                "f2a464c7088d7516deb7ac201a0817b8d10b01d6bbb622869a738134857689a1",
            ),
            (
                "Viewer",
                "0fb3950109bb135acb02589907cdb96c40440fef5b1eb70f83ff9ae659341cc8",
            ),
        ] {
            assert_eq!(
                read.operations.get(name).map(String::as_str),
                Some(hash),
                "the released {name} stands in the entry"
            );
        }
    }
}
