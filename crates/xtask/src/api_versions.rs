//! The served APIs' records (docs/specs/2026-12-01-ui-layer.md, section 11,
//! #2226). Each served API, `obeya`, `view-list`, `a2ui`, `gateway` and
//! `door`, has a version `major.minor`, named in `api/versions.toml` and
//! compiled into `wire::SERVED_APIS`, and one record per version,
//! `api/versions/<api>/<major>.<minor>.txt`: one item per line, sorted,
//! plain text, written by `cargo xtask api-versions` from the code, the
//! recorded samples and the schemas, never by hand. Each record's sha256 is
//! in `api/versions.lock`.
//!
//! A line is a name (`route GET /annex/obeya/who`, `header ...`,
//! `obeya-sentence ...`, `gateway-status 404`), a shape (`shape <answer>
//! <path> <types>`, with `optional` after a field the samples show absent
//! at times or a schema does not require), a word (`word <answer> <path>
//! <value>`), a word the annex reader reads (`obeya-read status
//! <answer|events> <status> <word>`, `obeya-read title type-prefix <urn>`,
//! `obeya-read title <answer|comment|events|releases> <status> <sentence>`;
//! #2497), a set of words that
//! grows (`words <answer> <path> open`) or a
//! closed object (`closed <answer> <path>`). An answer from
//! the samples is named by its file and its status (`queue 200`), a
//! gateway answer by its status and content type.
//!
//! [`api_check`] is pure: the files in, the problems out. Within a major a
//! record only adds; a removal or a changed shape moves the major.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use workshop_sync::obeya::{KEY_REFUSED, NO_RELEASES, NOT_A_READER};

/// The records' folder, from the repository's root.
const DIR: &str = "api/versions";

/// The sha256 of every record, one `<sha256>  <api>/<version>.txt` a line.
const LOCK: &str = "api/versions.lock";

/// Obeya's samples: `{status, body}` of each `/annex/obeya/*` answer and
/// the events stream.
const OBEYA_SAMPLES: &str = "crates/workshop/tests/samples/obeya";

/// The status words Obeya reads in an ordinary answer under `/annex/obeya/`
/// (its industry adapter, read at tehas-app/tehas-annex-obeya at its
/// release v2.0.0-beta.1): 200 and 201 are a yes, the named statuses each
/// by name, any other 500 and up as failed, and anything else as other.
/// Obeya reads no refusal kind word: the kind after the type's prefix is
/// never compared. The event stream reads fewer statuses; its own are
/// named by [`OBEYA_EVENTS_STATUS_WORDS`].
const OBEYA_ANSWER_STATUS_WORDS: [(&str, &str); 12] = [
    ("200", "yes"),
    ("201", "yes"),
    ("400", "name"),
    ("401", "name"),
    ("403", "name"),
    ("404", "name"),
    ("409", "name"),
    ("413", "name"),
    ("503", "name"),
    ("504", "name"),
    ("500+", "failed"),
    ("*", "other"),
];

/// What Obeya's adapter makes of each status of the event stream
/// `GET /annex/obeya/f/<f>/events`, which opens on nothing but a 200,
/// reads a 401 and a 403 by their title, and takes every other status,
/// the 201 among them, as out of reach and never by name.
const OBEYA_EVENTS_STATUS_WORDS: [(&str, &str); 4] = [
    ("200", "open"),
    ("401", "title"),
    ("403", "title"),
    ("*", "unreachable"),
];

/// The sentences Obeya decides by exact text, each with the scope word
/// that names where it decides (#2497): `answer` on an ordinary answer
/// under `/annex/obeya/` (401 on any call with a session, 403 on a
/// factory's route), `events` on the event stream, which reads the same
/// two on those statuses only, and `releases` on the releases read at 404,
/// where the sentence is the only mark of that 404. `workshop_sync::obeya`
/// holds the sentences; the keyed comment's 409 rides beside the table,
/// read from the workshop's source ([`WEB_OBEYA`]) where industry writes
/// it.
const OBEYA_TITLE_WORDS: [(&str, u64, &str); 5] = [
    ("answer", 401, KEY_REFUSED),
    ("answer", 403, NOT_A_READER),
    ("events", 401, KEY_REFUSED),
    ("events", 403, NOT_A_READER),
    ("releases", 404, NO_RELEASES),
];

/// The site crate's own code, whose `TYPE_PREFIX` const heads a refusal's
/// `type`. Obeya reads a body's title only under that prefix (#2497), so
/// the record names it; the const is private to site, so it is read from
/// its source the way the shell's table is.
const SITE: &str = "crates/site/src/lib.rs";

/// The gateway's own answers per route arm, `{status, headers, body}`.
const GATEWAY_SAMPLES: &str = "crates/gateway/tests/samples-routes";

/// The gateway samples that are not the gateway's own shapes: answers
/// passed on as a model server sent them (the surface's
/// `gateway-passthrough` line holds those), and the HEAD answers, whose
/// body the test writes as a digest.
const GATEWAY_NOT_OWN: [&str; 4] = ["relayed", "fallthrough", "passthrough", "gateway.head."];

/// The menu of the Interface's program, in the commit that `Cargo.lock` pins.
/// Its calls of `core` hold the core's menu numbers (spec 7.2.1, N2). They are
/// part of the `view-list` record, so they change only in its major. They are
/// private to that crate, so they are read from the source.
const MENU: &str = "crates/program/src/web/menu.rs";

/// The number of "New ticket", which no menu draws: the record holds it until the
/// next major of `view-list`.
const MENU_HELD: &str = "core-menu 700 new-ticket";

/// The workshop's code that names the header of a frame's session.
const WEB: &str = "crates/workshop/src/web.rs";

/// The workshop's own code, where `KEY_ON_WAY` holds the sentence a keyed
/// comment post answers with at 409 while its first press may still be on
/// its way. Obeya decides that answer by its exact text, so the record
/// names it; the module is private to the workshop crate, so the sentence
/// is read from its source the way the menu is.
const WEB_OBEYA: &str = "crates/workshop/src/web/obeya.rs";

/// The answers of the door of an annex beside Obeya, `{status, body}` each.
const DOOR_SAMPLES: &str = "crates/workshop/tests/samples/door";

/// The headers that are between a page and the Interface's program alone: the
/// person a press names, by login and by account, the word by which a page
/// knows that it is of somebody else, and the method of a framed view's write.
/// None of them goes on to an annex, so they are on industry's surface, by the
/// Interface's list, and the `obeya` record leaves them out.
const OF_A_PAGE: [&str; 4] = [
    settings::view::annex::LOGIN_HEADER,
    "x-industry-account",
    "x-industry-other-person",
    "x-industry-method",
];

/// A served API's version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ApiVersion {
    major: u32,
    minor: u32,
}

impl ApiVersion {
    /// `major.minor`, each plain digits; None for anything else.
    fn parse(text: &str) -> Option<ApiVersion> {
        let (major, minor) = text.split_once('.')?;
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(major) || !digits(minor) {
            return None;
        }
        Some(ApiVersion {
            major: major.parse().ok()?,
            minor: minor.parse().ok()?,
        })
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// What the check reads: the version each API is at, the lines the code
/// makes for it, every record on disk and the lock's text.
#[derive(Clone, Debug, Default)]
pub(crate) struct ApiTree {
    /// Each served API and the version it is at.
    current: BTreeMap<String, ApiVersion>,
    /// Each served API's lines as the code, the samples and the schemas
    /// make them.
    made: BTreeMap<String, BTreeSet<String>>,
    /// Each record on disk by API and version, as its text.
    records: BTreeMap<(String, ApiVersion), String>,
    /// `api/versions.lock`'s text.
    lock: String,
}

/// A record's text for `lines`: one a line, sorted.
fn text(lines: &BTreeSet<String>) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// The lock's line for a record.
fn lock_line(api: &str, version: ApiVersion, text: &str) -> String {
    format!(
        "{}  {api}/{version}.txt",
        xtask::sha256_hex(text.as_bytes())
    )
}

fn lines_of(text: &str) -> BTreeSet<&str> {
    text.lines().filter(|l| !l.is_empty()).collect()
}

/// Every problem of `tree`; empty when the records hold.
pub(crate) fn api_check(tree: &ApiTree) -> Vec<String> {
    let mut problems = Vec::new();
    for (api, &now) in &tree.current {
        let made = text(tree.made.get(api).unwrap_or(&BTreeSet::new()));
        match tree.records.get(&(api.clone(), now)) {
            None => problems.push(format!(
                "{api} {now} has no record {DIR}/{api}/{now}.txt: run cargo xtask api-versions"
            )),
            Some(record) if *record != made => {
                let (have, want) = (lines_of(record), lines_of(&made));
                let gone: Vec<&&str> = have.difference(&want).collect();
                let added: Vec<&&str> = want.difference(&have).collect();
                if gone.is_empty() {
                    problems.push(format!(
                        "{api} {now}: the code adds {} line(s) with no new version, first `{}`: \
                         move {api}'s minor in api/versions.toml and run cargo xtask api-versions",
                        added.len(),
                        added.first().map_or("", |l| **l)
                    ));
                } else {
                    problems.push(format!(
                        "{api} {now}: the code no longer makes {} line(s) of its record, first \
                         `{}`: a removed or changed line moves {api}'s major (run cargo xtask \
                         api-versions once api/versions.toml names it)",
                        gone.len(),
                        gone[0]
                    ));
                }
            }
            Some(_) => {}
        }
        for ((other, v), record) in &tree.records {
            if other != api {
                continue;
            }
            if *v > now {
                problems.push(format!(
                    "{api} {v}: a record above the version api/versions.toml names, {now}"
                ));
                continue;
            }
            if v.major != now.major || *v == now {
                continue;
            }
            let Some(current) = tree.records.get(&(api.clone(), now)) else {
                continue;
            };
            let current = lines_of(current);
            for line in lines_of(record) {
                if !current.contains(line) {
                    problems.push(format!(
                        "{api}: `{line}` of {v} is not in {now}: within a major a record only \
                         adds"
                    ));
                }
            }
        }
    }
    for (api, v) in tree.records.keys() {
        if !tree.current.contains_key(api) {
            problems.push(format!(
                "{DIR}/{api}/{v}.txt: {api} is not a served API in api/versions.toml"
            ));
        }
    }
    problems.extend(lock_problems(tree));
    problems
}

/// The lock against the records: each record locked by its sha256, no lock
/// line without its record, and no line twice.
fn lock_problems(tree: &ApiTree) -> Vec<String> {
    let mut problems = Vec::new();
    let mut locked: BTreeMap<String, String> = BTreeMap::new();
    for line in tree.lock.lines().filter(|l| !l.is_empty()) {
        let Some((sha, file)) = line.split_once("  ") else {
            problems.push(format!(
                "{LOCK}: `{line}` is not `<sha256>  <api>/<version>.txt`"
            ));
            continue;
        };
        if locked.insert(file.to_owned(), sha.to_owned()).is_some() {
            problems.push(format!("{LOCK}: {file} is locked twice"));
        }
    }
    for ((api, v), record) in &tree.records {
        let file = format!("{api}/{v}.txt");
        let sha = xtask::sha256_hex(record.as_bytes());
        match locked.remove(&file) {
            None => problems.push(format!(
                "{DIR}/{file} is not in {LOCK}: run cargo xtask api-versions"
            )),
            Some(have) if have != sha => problems.push(format!(
                "{DIR}/{file} is not the record {LOCK} locks: a record is never edited; an \
                 addition is a new minor, a removal or a change a new major"
            )),
            Some(_) => {}
        }
    }
    for file in locked.keys() {
        problems.push(format!(
            "{LOCK} locks {file}, which is gone: a record is never removed"
        ));
    }
    problems
}

/// Reads the records and the lock under `root`, with `current` the
/// versions industry serves and `made` the generator's lines.
fn read(
    root: &Path,
    current: BTreeMap<String, ApiVersion>,
    made: BTreeMap<String, BTreeSet<String>>,
) -> Result<ApiTree, String> {
    let dir = root.join(DIR);
    let mut records = BTreeMap::new();
    if dir.is_dir() {
        for api in sorted_entries(&dir)? {
            let name = file_name(&api);
            if !api.is_dir() {
                return Err(format!("{DIR}/{name}: only a folder per API is kept here"));
            }
            for file in sorted_entries(&api)? {
                let base = file_name(&file);
                let version = base
                    .strip_suffix(".txt")
                    .and_then(ApiVersion::parse)
                    .ok_or_else(|| format!("{DIR}/{name}/{base}: not <major>.<minor>.txt"))?;
                let text = std::fs::read_to_string(&file)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                records.insert((name.clone(), version), text);
            }
        }
    }
    let lock = match std::fs::read_to_string(root.join(LOCK)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{LOCK}: {e}")),
    };
    Ok(ApiTree {
        current,
        made,
        records,
        lock,
    })
}

/// The versions of `served`, as `wire::SERVED_APIS` holds them.
fn versions(served: &[(&str, &str)]) -> Result<BTreeMap<String, ApiVersion>, String> {
    served
        .iter()
        .map(|(api, v)| {
            ApiVersion::parse(v)
                .map(|v| ((*api).to_owned(), v))
                .ok_or_else(|| format!("api/versions.toml: {api} = {v:?} is not major.minor"))
        })
        .collect()
}

/// The tree under `root`: `served`'s versions (`wire::SERVED_APIS`), the
/// lines the code, the samples and the schemas make for each API, and the
/// records and the lock on disk.
pub(crate) fn api_tree(root: &Path, served: &[(&str, &str)]) -> Result<ApiTree, String> {
    read(root, versions(served)?, generate(root)?)
}

/// `cargo xtask api-versions`: writes each API's current record and its
/// lock line where there is none, or with `rewrite` writes them again (the
/// way of the alphas and betas, before the first release candidate, the
/// spec's P6). A record that is there and is not what
/// the code makes is refused without `rewrite`: the version moves first.
/// So is a missing record that `api/versions.lock` still locks or that a
/// release candidate or a release carries: it was written once already.
/// A record a release candidate or a release carries is refused with
/// `rewrite` too. The lines say what was done.
pub(crate) fn api_write(
    root: &Path,
    served: &[(&str, &str)],
    rewrite: bool,
) -> Result<Vec<String>, String> {
    write_tree(root, &api_tree(root, served)?, rewrite)
}

/// A record to write: its API, its version, its path and its text.
type Write<'a> = (&'a str, ApiVersion, String, String);

/// [`api_write`]'s writing, of `tree` under `root`. Before anything is
/// written it refuses a record a release candidate or a release carries
/// ([`released`]) and, without `rewrite`, a missing record the lock still
/// names. Only a record it writes asks the tags, so a run that writes
/// nothing reads no git.
fn write_tree(root: &Path, tree: &ApiTree, rewrite: bool) -> Result<Vec<String>, String> {
    let mut lock: Vec<String> = tree
        .lock
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    // Each API's line, or the record to write, in the APIs' order.
    let mut steps: Vec<Result<String, Write<'_>>> = Vec::new();
    let mut refused = Vec::new();
    for (api, now) in &tree.current {
        let want = text(tree.made.get(api).unwrap_or(&BTreeSet::new()));
        let rel = format!("{DIR}/{api}/{now}.txt");
        match tree.records.get(&(api.clone(), *now)) {
            Some(have) if *have == want => steps.push(Ok(format!("{rel} is current"))),
            Some(_) if !rewrite => refused.push(format!(
                "{rel} is not what the code makes, and a record is never written again: \
                 move {api}'s version in api/versions.toml (a minor for an addition, a \
                 major for a removal or a change)"
            )),
            _ => steps.push(Err((api.as_str(), *now, rel, want))),
        }
    }
    // Without `rewrite` every record to write is missing from the
    // checkout: one the lock still names was written before, and is
    // refused with no tag read.
    let mut held = Vec::new();
    let mut rels = Vec::new();
    for (api, now, rel, _) in steps.iter().filter_map(|s| s.as_ref().err()) {
        let file = format!("  {api}/{now}.txt");
        if !rewrite && lock.iter().any(|l| l.ends_with(&file)) {
            held.push(format!(
                "{rel} is not here but {LOCK} locks it, and a record is never written again: \
                 bring its file back from git, or move {api}'s version in api/versions.toml \
                 (before the first release candidate, --rewrite writes it again; \
                 docs/specs/2026-12-01-ui-layer.md, section 11.2, P6)"
            ));
        } else {
            rels.push(rel.as_str());
        }
    }
    held.extend(released(root, &rels)?.into_iter().map(|(rel, tag)| {
        format!(
            "{rel} is carried by the tag {tag}, and from the first release candidate \
             a record is never edited or removed (docs/specs/2026-12-01-ui-layer.md, \
             section 11.2, P6): move its API's version in api/versions.toml instead"
        )
    }));
    if !held.is_empty() {
        return Err(held.join("\n"));
    }
    let mut said = Vec::new();
    for step in steps {
        let (api, now, rel, want) = match step {
            Ok(line) => {
                said.push(line);
                continue;
            }
            Err(write) => write,
        };
        let path = root.join(&rel);
        std::fs::create_dir_all(path.parent().unwrap_or(root))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::write(&path, &want).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = format!("  {api}/{now}.txt");
        lock.retain(|l| !l.ends_with(&file));
        lock.push(lock_line(api, now, &want));
        said.push(format!("wrote {rel}"));
    }
    lock.sort_by(|a, b| {
        a.split_once("  ")
            .map(|x| x.1)
            .cmp(&b.split_once("  ").map(|x| x.1))
    });
    let lock_text: String = lock.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(root.join(LOCK), lock_text).map_err(|e| format!("{LOCK}: {e}"))?;
    if refused.is_empty() {
        Ok(said)
    } else {
        Err(refused.join("\n"))
    }
}

/// Each of `rels` that a `v*` tag locking the records carries, with the
/// first such tag: a record released in a release candidate or a release
/// (spec 11.2, P6, [`locks_records`]). The crate's version cannot say it,
/// since the 2.1 line reads its next release candidate while the alphas
/// and betas are cut.
///
/// It fails closed: where git cannot be read, the clone is shallow or no
/// `v*` tag is here (a checkout that did not fetch the tags), whether a
/// record is released is unknown, and the write is refused, with
/// `--rewrite` or without. It is the module's one reader of git, and only
/// [`write_tree`] calls it: the check never reads a tag.
fn released(root: &Path, rels: &[&str]) -> Result<Vec<(String, String)>, String> {
    if rels.is_empty() {
        return Ok(Vec::new());
    }
    let unknown = |why: String| {
        format!(
            "{why}, so cargo xtask api-versions cannot tell whether a record it writes \
             is released, and writes nothing: run git fetch --tags (with --unshallow in \
             a shallow clone) and run it again"
        )
    };
    let git = |args: &[&str]| -> Result<String, String> {
        let words = argv_owners::git_argv(args);
        let out = std::process::Command::new(words[0])
            .args(&words[1..])
            .current_dir(root)
            .output()
            .map_err(|e| unknown(format!("git: {e}")))?;
        if !out.status.success() {
            return Err(unknown(format!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    if git(&["rev-parse", "--is-shallow-repository"])?.trim() != "false" {
        return Err(unknown("the clone is shallow".to_owned()));
    }
    let tags = git(&["tag", "--list", "v*"])?;
    if tags.trim().is_empty() {
        return Err(unknown("no v* tag is here".to_owned()));
    }
    let mut held = Vec::new();
    for tag in tags.lines().filter(|t| !t.is_empty() && locks_records(t)) {
        let tree = format!("refs/tags/{tag}");
        let args: Vec<&str> = ["ls-tree", "--name-only", tree.as_str(), "--"]
            .into_iter()
            .chain(rels.iter().copied())
            .collect();
        for rel in git(&args)?.lines() {
            if !held.iter().any(|(r, _): &(String, String)| r == rel) {
                held.push((rel.to_owned(), tag.to_owned()));
            }
        }
    }
    Ok(held)
}

/// Whether `tag` locks the records it carries: a release, `v<version>`
/// with no prerelease part, or a release candidate, `v<version>-rc...`.
/// The lock starts at the first release candidate (spec 11.2, P6), so an
/// alpha, a beta or any other prerelease leaves its records writable.
fn locks_records(tag: &str) -> bool {
    tag.split_once('-')
        .is_none_or(|(_, pre)| pre.starts_with("rc"))
}

fn sorted_entries(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    all.sort();
    Ok(all)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Each served API's lines, from the code under `root` (the surface's
/// names), the recorded samples and the schemas.
fn generate(root: &Path) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let surface = xtask::surface::generate(root)?.names;
    let of_a_page = OF_A_PAGE.map(|name| format!("header {name}"));
    let mut obeya: BTreeSet<String> = surface
        .iter()
        .filter(|n| {
            (n.starts_with("route ") && n.contains(" /annex/obeya/"))
                || (n.starts_with("header ") && !of_a_page.contains(n))
                || n.starts_with("obeya-sentence ")
        })
        .cloned()
        .collect();
    let type_prefix = xtask::surface::Code::load(root, &[SITE])?.str_const(SITE, "TYPE_PREFIX")?;
    let key_on_way =
        xtask::surface::Code::load(root, &[WEB_OBEYA])?.str_const(WEB_OBEYA, "KEY_ON_WAY")?;
    obeya.extend(obeya_samples(
        &root.join(OBEYA_SAMPLES),
        &type_prefix,
        &key_on_way,
    )?);
    let door = door_lines(root, &obeya)?;
    let mut gateway: BTreeSet<String> = surface
        .iter()
        .filter(|n| n.starts_with("gateway-"))
        .cloned()
        .collect();
    gateway.extend(gateway_samples(&root.join(GATEWAY_SAMPLES))?);
    let mut view_list = schema_lines(&read_json(root, "api/view-list.schema.json")?, "list");
    view_list.extend(core_menu_lines(
        xtask::surface::Code::load(&xtask::surface::checkout(root)?, &[MENU])?.file(MENU)?,
    )?);
    view_list.insert(MENU_HELD.to_owned());
    let a2ui = catalog_lines(&read_json(root, "api/chat-catalog.schema.json")?);
    Ok(BTreeMap::from([
        (settings::view::annex::NAME.to_owned(), obeya),
        ("view-list".to_owned(), view_list),
        ("a2ui".to_owned(), a2ui),
        ("gateway".to_owned(), gateway),
        ("door".to_owned(), door),
    ]))
}

/// The `door` API's lines (#3225): what every annex has under its own name.
/// One function serves Obeya's door and every other annex's, so its routes
/// are those of the `obeya` lines, `obeya`, that are of no factory, and one
/// added there is one here. Its answers are samples of its own, another
/// annex's. A refusal is known by its kind: its sentence is for people, and
/// no line holds one.
fn door_lines(root: &Path, obeya: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    use settings::view::annex;
    let session = xtask::surface::Code::load(root, &[WEB])?.str_const(WEB, "SESSION_HEADER")?;
    let mut lines: BTreeSet<String> = [
        annex::ANNEX_HEADER,
        annex::ANNEX_KEY_HEADER,
        annex::APIS_HEADER,
        &session,
    ]
    .iter()
    .map(|h| format!("header {h}"))
    .collect();
    lines.extend(
        obeya
            .iter()
            .filter(|l| l.starts_with("route ") && !l.contains(" /annex/obeya/f/"))
            .map(|l| l.replace(" /annex/obeya/", " /annex/<name>/")),
    );
    let mut answers: BTreeMap<String, Shapes> = BTreeMap::new();
    let mut kinds: BTreeSet<(String, String)> = BTreeSet::new();
    for file in sorted_entries(&root.join(DOOR_SAMPLES))? {
        let base = file_name(&file);
        if !base.ends_with(".json") {
            continue;
        }
        let v = read_json(root, &format!("{DOOR_SAMPLES}/{base}"))?;
        let (status, body) =
            status_and_body(&v).ok_or_else(|| format!("{DOOR_SAMPLES}/{base}: no answer"))?;
        let name = base.split('.').next().unwrap_or_default();
        let answer = format!("{name} {status}");
        kinds.extend(refusal_kind(status, body).map(|k| (answer.clone(), k)));
        answers.entry(answer).or_default().add(body);
    }
    lines.extend(answer_lines(&answers, kinds));
    Ok(lines)
}

/// The kind of a refusal of `status`, the word after its type's last colon.
fn refusal_kind(status: u64, body: &Json) -> Option<String> {
    let kind = body
        .get("type")
        .and_then(Json::as_str)?
        .rsplit(':')
        .next()?;
    (status >= 400).then(|| kind.to_owned())
}

/// The lines of `answers`' shapes and of the refusals' `kinds`, each a word
/// of its answer, and open: a kind added later is a minor (#2093).
fn answer_lines(
    answers: &BTreeMap<String, Shapes>,
    kinds: BTreeSet<(String, String)>,
) -> BTreeSet<String> {
    let mut lines: BTreeSet<String> = answers
        .iter()
        .flat_map(|(answer, shapes)| shapes.lines(answer))
        .collect();
    for (answer, kind) in kinds {
        lines.insert(format!("word {answer} .type {kind}"));
        lines.insert(format!("words {answer} .type open"));
    }
    lines
}

/// The core's menu numbers in the source `file` of the Interface's menu: one line
/// `core-menu <order> <id>` for each call `core(<order>, <id>, ..)` there, whose
/// order names a const of the file with an integer literal and whose id is a
/// string literal. Any other call of it stops the generator, as does none, so a
/// menu written another way cannot drop the numbers from the record without a
/// word.
fn core_menu_lines(file: &syn::File) -> Result<BTreeSet<String>, String> {
    let int = |e: &syn::Expr| match e {
        syn::Expr::Lit(l) => match &l.lit {
            syn::Lit::Int(n) => n.base10_parse::<u64>().ok(),
            _ => None,
        },
        _ => None,
    };
    let consts = file.items.iter().filter_map(|item| match item {
        syn::Item::Const(c) => Some((c.ident.to_string(), int(&c.expr)?)),
        _ => None,
    });
    let mut calls = Calls {
        orders: consts.collect(),
        found: Vec::new(),
    };
    syn::visit::Visit::visit_file(&mut calls, file);
    if calls.found.is_empty() {
        return Err(format!("{MENU}: nothing calls core"));
    }
    let lines = calls.found.into_iter().map(|line| {
        line.ok_or_else(|| format!("{MENU}: a call of core has no order by its const and no id"))
    });
    lines.collect()
}

/// The calls of `core` in the menu's source: the line of each, or None for one
/// that does not read.
struct Calls {
    /// The file's consts that are integers.
    orders: BTreeMap<String, u64>,
    found: Vec<Option<String>>,
}

impl Calls {
    fn line(&self, call: &syn::ExprCall) -> Option<String> {
        let syn::Expr::Path(order) = call.args.first()? else {
            return None;
        };
        let order = self.orders.get(&order.path.get_ident()?.to_string())?;
        let syn::Expr::Lit(id) = call.args.get(1)? else {
            return None;
        };
        let syn::Lit::Str(id) = &id.lit else {
            return None;
        };
        Some(format!("core-menu {order} {}", id.value()))
    }
}

impl<'a> syn::visit::Visit<'a> for Calls {
    fn visit_expr_call(&mut self, call: &'a syn::ExprCall) {
        if matches!(&*call.func, syn::Expr::Path(f) if f.path.is_ident("core")) {
            let line = self.line(call);
            self.found.push(line);
        }
        syn::visit::visit_expr_call(self, call);
    }

    /// What stands in a `vec!` and the like: any list of expressions.
    fn visit_macro(&mut self, of: &'a syn::Macro) {
        type List = syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>;
        match of.parse_body_with(List::parse_terminated) {
            Ok(list) => {
                let mut inner = Calls {
                    orders: self.orders.clone(),
                    found: Vec::new(),
                };
                for e in &list {
                    syn::visit::Visit::visit_expr(&mut inner, e);
                }
                self.found.append(&mut inner.found);
            }
            Err(_) if of.tokens.to_string().contains("core (") => self.found.push(None),
            Err(_) => {}
        }
    }
}

fn read_json(root: &Path, rel: &str) -> Result<Json, String> {
    let text = std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{rel}: {e}"))
}

/// The shapes of Obeya's samples: each `{status, body}` file as `<name>
/// <status>`, its name the file's up to the first dot, and the events of
/// each stream file by name. A refusal's kind, the word after its type's
/// last colon, is a word of its answer, and the kinds are open (#2093): a
/// kind added later is a minor. `type_prefix` is site's own: an answer's
/// title is read under it, and the record names it (#2497). `key_on_way`
/// is the workshop's sentence of a keyed comment that may still be on its
/// way, read from its own const.
fn obeya_samples(
    dir: &Path,
    type_prefix: &str,
    key_on_way: &str,
) -> Result<BTreeSet<String>, String> {
    let mut answers: BTreeMap<String, Shapes> = BTreeMap::new();
    let mut kinds: BTreeSet<(String, String)> = BTreeSet::new();
    let mut titles: BTreeSet<(u64, String)> = BTreeSet::new();
    for file in sorted_entries(dir)? {
        let base = file_name(&file);
        let read =
            || std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()));
        if base.ends_with(".sse") {
            for (event, data) in sse_events(&read()?) {
                let shapes = answers.entry(format!("events {event}")).or_default();
                match serde_json::from_str::<Json>(&data) {
                    Ok(v) => shapes.add(&v),
                    Err(_) => shapes.add(&Json::String(data)),
                }
            }
            continue;
        }
        if !base.ends_with(".json") {
            continue;
        }
        let v: Json = serde_json::from_str(&read()?).map_err(|e| format!("{base}: {e}"))?;
        let Some((status, body)) = status_and_body(&v) else {
            continue;
        };
        let name = base.split('.').next().unwrap_or_default();
        let answer = format!("{name} {status}");
        kinds.extend(refusal_kind(status, body).map(|k| (answer.clone(), k)));
        if let Some(title) = obeya_title(body, type_prefix) {
            titles.insert((status, title.to_owned()));
        }
        answers.entry(answer).or_default().add(body);
    }
    let mut lines = answer_lines(&answers, kinds);
    // What Obeya's adapter reads, as the record holds it (#2497): the
    // status words of an ordinary answer, the fewer the event stream
    // reads, the prefix a title must carry, and the four sentences it
    // decides by exact text, each at its route. Three of the four answer
    // under `/annex/obeya/` and come from the samples that show them: a
    // sample that stops showing one stops the generator rather than
    // dropping the word. The keyed comment's 409 is no sample's title, so
    // it comes from the const industry writes it in, as `key_on_way`.
    let read: BTreeSet<(u64, String)> = OBEYA_TITLE_WORDS
        .iter()
        .map(|(_, status, title)| (*status, (*title).to_owned()))
        .collect();
    if titles != read {
        return Err(format!(
            "{}: Obeya reads `{KEY_REFUSED}` at 401, `{NOT_A_READER}` at 403 and \
             `{NO_RELEASES}` at 404 (#2497), and an answer's sample must show each \
             of the three there",
            dir.display()
        ));
    }
    for (status, word) in OBEYA_ANSWER_STATUS_WORDS {
        lines.insert(format!("obeya-read status answer {status} {word}"));
    }
    for (status, word) in OBEYA_EVENTS_STATUS_WORDS {
        lines.insert(format!("obeya-read status events {status} {word}"));
    }
    lines.insert(format!("obeya-read title type-prefix {type_prefix}"));
    for (scope, status, title) in OBEYA_TITLE_WORDS {
        lines.insert(format!("obeya-read title {scope} {status} {title}"));
    }
    lines.insert(format!("obeya-read title comment 409 {key_on_way}"));
    Ok(lines)
}

/// The title of a sample's body `body`, when Obeya would read it: its
/// type is a string starting with `type_prefix` (site's own) and its
/// title is one of the sentences [`OBEYA_TITLE_WORDS`] names. A title
/// beside the prefix is shown but decides nothing, and a kind is never
/// read. The title it returns is one of the sentences the table holds,
/// so it is `'static`.
fn obeya_title(body: &Json, type_prefix: &str) -> Option<&'static str> {
    let typed = body
        .get("type")
        .and_then(Json::as_str)
        .is_some_and(|t| t.starts_with(type_prefix));
    if !typed {
        return None;
    }
    let title = body.get("title").and_then(Json::as_str)?;
    OBEYA_TITLE_WORDS
        .iter()
        .map(|(_, _, said)| *said)
        .find(|said| *said == title)
}

/// The gateway's own answers' shapes, each as `<status> <content type>`.
fn gateway_samples(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut answers: BTreeMap<String, Shapes> = BTreeMap::new();
    for file in sorted_entries(dir)? {
        let base = file_name(&file);
        if !base.ends_with(".json") || GATEWAY_NOT_OWN.iter().any(|n| base.contains(n)) {
            continue;
        }
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let v: Json = serde_json::from_str(&text).map_err(|e| format!("{base}: {e}"))?;
        let Some((status, body)) = status_and_body(&v) else {
            continue;
        };
        let kind = v
            .pointer("/headers/content-type")
            .and_then(Json::as_str)
            .unwrap_or("none");
        answers
            .entry(format!("{status} {kind}"))
            .or_default()
            .add(body);
    }
    Ok(answers
        .iter()
        .flat_map(|(answer, shapes)| shapes.lines(answer))
        .collect())
}

fn status_and_body(v: &Json) -> Option<(u64, &Json)> {
    Some((v.get("status")?.as_u64()?, v.get("body")?))
}

/// The `(event, data)` of each event of a stream's text.
fn sse_events(text: &str) -> Vec<(String, String)> {
    text.split("\n\n")
        .filter_map(|block| {
            let mut event = None;
            let mut data = Vec::new();
            for line in block.lines() {
                if let Some(e) = line.strip_prefix("event: ") {
                    event = Some(e.to_owned());
                } else if let Some(d) = line.strip_prefix("data: ") {
                    data.push(d);
                }
            }
            Some((event?, data.join("\n")))
        })
        .collect()
}

/// A key as a path names it: a number, as the maps keyed by issue
/// number have them, is `<n>`.
fn key_name(key: &str) -> String {
    if !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) {
        "<n>".to_owned()
    } else {
        key.to_owned()
    }
}

/// The shapes of one answer across its samples: the types at each path,
/// how often each object was seen and how often each field in it.
#[derive(Default)]
struct Shapes {
    types: BTreeMap<String, BTreeSet<&'static str>>,
    objects: BTreeMap<String, usize>,
    fields: BTreeMap<String, (String, usize)>,
}

impl Shapes {
    fn add(&mut self, v: &Json) {
        self.walk(v, ".");
    }

    fn walk(&mut self, v: &Json, path: &str) {
        self.types
            .entry(path.to_owned())
            .or_default()
            .insert(v.type_name());
        match v {
            Json::Object(map) => {
                *self.objects.entry(path.to_owned()).or_default() += 1;
                let mut seen = BTreeSet::new();
                for (k, child) in map {
                    let at = if path == "." {
                        format!(".{}", key_name(k))
                    } else {
                        format!("{path}.{}", key_name(k))
                    };
                    if seen.insert(at.clone()) {
                        self.fields
                            .entry(at.clone())
                            .or_insert_with(|| (path.to_owned(), 0))
                            .1 += 1;
                    }
                    self.walk(child, &at);
                }
            }
            Json::Array(items) => {
                let at = if path == "." {
                    ".[]".to_owned()
                } else {
                    format!("{path}[]")
                };
                for item in items {
                    self.walk(item, &at);
                }
            }
            _ => {}
        }
    }

    fn lines(&self, answer: &str) -> Vec<String> {
        self.types
            .iter()
            .map(|(path, types)| {
                let types: Vec<&str> = types.iter().copied().collect();
                let optional = self.fields.get(path).is_some_and(|(parent, n)| {
                    self.objects.get(parent).is_some_and(|seen| n < seen)
                });
                format!(
                    "shape {answer} {path} {}{}",
                    types.join("|"),
                    if optional { " optional" } else { "" }
                )
            })
            .collect()
    }
}

/// A JSON Schema's lines under `answer`: each path's types (a reference
/// outside the document by its address), whether a field is optional, the
/// words of each `enum` and `const`, and each closed object.
fn schema_lines(doc: &Json, answer: &str) -> BTreeSet<String> {
    let mut acc = Acc::default();
    acc.walk(doc, doc, ".", true, &mut Vec::new());
    acc.lines(answer)
}

/// The chat catalog's lines: its address and protocol, each component
/// with its parents, children and shape, and each function with its
/// rules and shape.
fn catalog_lines(doc: &Json) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for key in ["catalogId", "protocolVersion"] {
        if let Some(v) = doc.get(key).and_then(Json::as_str) {
            out.insert(format!("catalog {key} {v}"));
        }
    }
    for (kind, key) in [("component", "components"), ("function", "functions")] {
        let Some(Json::Object(all)) = doc.get(key) else {
            continue;
        };
        for (name, schema) in all {
            out.insert(format!("{kind} {name}"));
            for rel in ["allowedParents", "allowedChildren"] {
                for other in schema
                    .get(rel)
                    .and_then(Json::as_array)
                    .into_iter()
                    .flatten()
                {
                    out.insert(format!("{kind} {name} {rel} {}", other.word()));
                }
            }
            for rule in ["returnType", "allowedCallers", "requiresUserActivation"] {
                if let Some(v) = schema.get(rule) {
                    out.insert(format!("{kind} {name} {rule} {}", v.word()));
                }
            }
            out.extend(schema_lines_of(doc, schema, name));
        }
    }
    out
}

fn schema_lines_of(doc: &Json, schema: &Json, answer: &str) -> BTreeSet<String> {
    let mut acc = Acc::default();
    acc.walk(doc, schema, ".", true, &mut Vec::new());
    acc.lines(answer)
}

/// What a schema says at each path.
#[derive(Default)]
struct Acc {
    types: BTreeMap<String, BTreeSet<String>>,
    required: BTreeMap<String, bool>,
    words: BTreeSet<(String, String)>,
    closed: BTreeSet<String>,
}

impl Acc {
    fn walk(
        &mut self,
        doc: &Json,
        node: &Json,
        path: &str,
        required: bool,
        refs: &mut Vec<String>,
    ) {
        *self.required.entry(path.to_owned()).or_default() |= required;
        if let Some(r) = node.get("$ref").and_then(Json::as_str) {
            let local = r.strip_prefix('#').and_then(|p| doc.pointer(p));
            match local {
                Some(target) if !refs.iter().any(|seen| seen == r) => {
                    refs.push(r.to_owned());
                    self.walk(doc, target, path, required, refs);
                    refs.pop();
                }
                // Outside the document, or a cycle: the address itself.
                _ => {
                    self.types
                        .entry(path.to_owned())
                        .or_default()
                        .insert(r.to_owned());
                }
            }
        }
        let types = self.types.entry(path.to_owned()).or_default();
        match node.get("type") {
            Some(Json::String(t)) => {
                types.insert(t.clone());
            }
            Some(Json::Array(ts)) => types.extend(ts.iter().map(Json::word)),
            _ => {}
        }
        if let Some(c) = node.get("const") {
            types.insert(c.type_name().to_owned());
            self.words.insert((path.to_owned(), c.word()));
        }
        if let Some(Json::Array(values)) = node.get("enum") {
            for v in values {
                types.insert(v.type_name().to_owned());
                self.words.insert((path.to_owned(), v.word()));
            }
        }
        for key in ["oneOf", "anyOf", "allOf"] {
            for alt in node.get(key).and_then(Json::as_array).into_iter().flatten() {
                self.walk(doc, alt, path, required, refs);
            }
        }
        // A conditional branch adds the words it fixes (the catalog's
        // labels per act), never a requirement.
        for key in ["then", "else"] {
            if let Some(branch) = node.get(key) {
                self.walk(doc, branch, path, false, refs);
            }
        }
        let closed = |k: &str| matches!(node.get(k), Some(Json::Bool(false)));
        if closed("additionalProperties") || closed("unevaluatedProperties") {
            self.closed.insert(path.to_owned());
        }
        let needed: BTreeSet<&str> = node
            .get("required")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        if let Some(Json::Object(props)) = node.get("properties") {
            for (k, child) in props {
                let at = if path == "." {
                    format!(".{k}")
                } else {
                    format!("{path}.{k}")
                };
                self.walk(doc, child, &at, needed.contains(k.as_str()), refs);
            }
        }
        if let Some(items @ Json::Object(_)) = node.get("items") {
            let at = if path == "." {
                ".[]".to_owned()
            } else {
                format!("{path}[]")
            };
            self.walk(doc, items, &at, true, refs);
        }
    }

    fn lines(&self, answer: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (path, types) in &self.types {
            let types: Vec<&str> = types.iter().map(String::as_str).collect();
            let types = if types.is_empty() {
                "any".to_owned()
            } else {
                types.join("|")
            };
            let optional = !self.required.get(path).copied().unwrap_or(true);
            out.insert(format!(
                "shape {answer} {path} {types}{}",
                if optional { " optional" } else { "" }
            ));
        }
        for (path, w) in &self.words {
            out.insert(format!("word {answer} {path} {w}"));
        }
        for path in &self.closed {
            out.insert(format!("closed {answer} {path}"));
        }
        out
    }
}

/// A JSON document as the records read it: a sample's body, a schema or
/// the catalog. Objects keep their keys in the order written, a key given
/// twice holding its last value where it first stood, as serde_json reads
/// them here.
enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The type as a record names it.
    fn type_name(&self) -> &'static str {
        match self {
            Json::Null => "null",
            Json::Bool(_) => "boolean",
            Json::Number(n) if n.is_f64() => "number",
            Json::Number(_) => "integer",
            Json::String(_) => "string",
            Json::Array(_) => "array",
            Json::Object(_) => "object",
        }
    }

    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(n) => n.as_u64(),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&Vec<Json>> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The value at a JSON Pointer (RFC 6901), `""` the whole document.
    fn pointer(&self, pointer: &str) -> Option<&Json> {
        if pointer.is_empty() {
            return Some(self);
        }
        let mut at = self;
        for token in pointer.strip_prefix('/')?.split('/') {
            let token = token.replace("~1", "/").replace("~0", "~");
            at = match at {
                Json::Object(_) => at.get(&token)?,
                Json::Array(items) if token == "0" || !token.starts_with(['0', '+']) => {
                    items.get(token.parse::<usize>().ok()?)?
                }
                _ => return None,
            };
        }
        Some(at)
    }

    /// A word as a record writes it: a string as it is, anything else as
    /// its compact JSON text.
    fn word(&self) -> String {
        match self {
            Json::String(s) => s.clone(),
            other => other.text(),
        }
    }

    fn text(&self) -> String {
        let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
        match self {
            Json::Null => "null".to_owned(),
            Json::Bool(b) => b.to_string(),
            Json::Number(n) => n.to_string(),
            Json::String(s) => quoted(s),
            Json::Array(items) => {
                let items: Vec<String> = items.iter().map(Json::text).collect();
                format!("[{}]", items.join(","))
            }
            Json::Object(fields) => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| format!("{}:{}", quoted(k), v.text()))
                    .collect();
                format!("{{{}}}", fields.join(","))
            }
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Json, D::Error> {
        d.deserialize_any(JsonVisitor)
    }
}

struct JsonVisitor;

impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON document")
    }

    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, b: bool) -> Result<Json, E> {
        Ok(Json::Bool(b))
    }

    fn visit_u64<E>(self, n: u64) -> Result<Json, E> {
        Ok(Json::Number(n.into()))
    }

    fn visit_i64<E>(self, n: i64) -> Result<Json, E> {
        Ok(Json::Number(n.into()))
    }

    fn visit_f64<E>(self, n: f64) -> Result<Json, E> {
        Ok(serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number))
    }

    fn visit_str<E>(self, s: &str) -> Result<Json, E> {
        Ok(Json::String(s.to_owned()))
    }

    fn visit_string<E>(self, s: String) -> Result<Json, E> {
        Ok(Json::String(s))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Json::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut fields: Vec<(String, Json)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, Json>()? {
            match fields.iter_mut().find(|(k, _)| *k == key) {
                Some(field) => field.1 = value,
                None => fields.push((key, value)),
            }
        }
        Ok(Json::Object(fields))
    }
}

// The served APIs held to their records (docs/specs/2026-12-01-ui-layer.md,
// section 11.2, #2226). For each of `obeya`, `view-list`, `a2ui` and
// `gateway`: what the code, the samples and the schemas make is the
// current version's record; every earlier record of the same major is in
// it; nothing is added on an unchanged version; and each record is locked
// by its sha256 in `api/versions.lock`. A removal or a changed shape fails
// unless the major moves. `scripts/verify.sh` runs this with every test.
//
// The check is pure, so most tests here run it on small made up records.
#[cfg(test)]
mod tests {
    use super::*;
    use settings::view::annex;
    use xtask::{root, sha256_hex};

    fn v(s: &str) -> ApiVersion {
        ApiVersion::parse(s).unwrap_or_else(|| panic!("{s} is no version"))
    }

    fn lines(all: &[&str]) -> BTreeSet<String> {
        all.iter().map(|l| (*l).to_owned()).collect()
    }

    /// A tree of one API, Obeya's, at `now`, with `records` on disk, each
    /// locked as written, and the code making `made`.
    fn tree(now: &str, made: &[&str], records: &[(&str, &[&str])]) -> ApiTree {
        let mut t = ApiTree {
            current: BTreeMap::from([(annex::NAME.to_owned(), v(now))]),
            made: BTreeMap::from([(annex::NAME.to_owned(), lines(made))]),
            ..ApiTree::default()
        };
        for (version, record) in records {
            let body = text(&lines(record));
            let sha = sha256_hex(body.as_bytes());
            t.lock
                .push_str(&format!("{sha}  {}/{version}.txt\n", annex::NAME));
            t.records.insert((annex::NAME.to_owned(), v(version)), body);
        }
        t
    }

    const A: &str = "route GET /annex/obeya/who";
    const B: &str = "shape who 200 .login string";
    const C: &str = "route GET /annex/obeya/serves";

    fn says(problems: &[String], part: &str) -> bool {
        problems.iter().any(|p| p.contains(part))
    }

    #[test]
    fn records_that_match_the_code_pass() {
        let t = tree("2.0", &[A, B], &[("2.0", &[A, B])]);
        assert_eq!(api_check(&t), Vec::<String>::new());
    }

    #[test]
    fn an_addition_on_a_new_minor_passes() {
        let t = tree("2.1", &[A, B, C], &[("2.0", &[A, B]), ("2.1", &[A, B, C])]);
        assert_eq!(api_check(&t), Vec::<String>::new());
    }

    #[test]
    fn an_addition_on_an_unchanged_version_fails() {
        let t = tree("2.0", &[A, B, C], &[("2.0", &[A, B])]);
        let problems = api_check(&t);
        assert!(says(&problems, "with no new version"), "{problems:#?}");
        assert!(says(&problems, C), "{problems:#?}");
    }

    #[test]
    fn a_record_rewritten_with_an_addition_fails_by_its_lock() {
        // The record and the code agree, but the record is not the one locked:
        // more lines on an unchanged version.
        let mut t = tree("2.0", &[A, B, C], &[("2.0", &[A, B])]);
        t.records
            .insert((annex::NAME.to_owned(), v("2.0")), text(&lines(&[A, B, C])));
        let problems = api_check(&t);
        assert!(says(&problems, "never edited"), "{problems:#?}");
    }

    #[test]
    fn a_removal_within_a_major_fails() {
        // The code drops B: the current record no longer matches.
        let t = tree("2.0", &[A], &[("2.0", &[A, B])]);
        let problems = api_check(&t);
        let moves = format!("moves {}'s major", annex::NAME);
        assert!(says(&problems, &moves), "{problems:#?}");
        // And written as a new minor, the earlier record is not contained.
        let t = tree("2.1", &[A], &[("2.0", &[A, B]), ("2.1", &[A])]);
        let problems = api_check(&t);
        assert!(
            says(&problems, &format!("`{B}` of 2.0 is not in 2.1")),
            "{problems:#?}"
        );
    }

    #[test]
    fn a_changed_shape_within_a_major_fails() {
        let retyped = "shape who 200 .login integer";
        let t = tree(
            "2.1",
            &[A, retyped],
            &[("2.0", &[A, B]), ("2.1", &[A, retyped])],
        );
        let problems = api_check(&t);
        assert!(
            says(&problems, &format!("`{B}` of 2.0 is not in 2.1")),
            "{problems:#?}"
        );
    }

    #[test]
    fn a_major_move_may_drop_anything() {
        let t = tree(
            "3.0",
            &[C],
            &[("2.0", &[A, B]), ("2.1", &[A, B, C]), ("3.0", &[C])],
        );
        assert_eq!(api_check(&t), Vec::<String>::new());
    }

    #[test]
    fn a_record_removed_or_unlocked_fails() {
        let mut t = tree("2.1", &[A, B], &[("2.0", &[A]), ("2.1", &[A, B])]);
        t.records.remove(&(annex::NAME.to_owned(), v("2.0")));
        let problems = api_check(&t);
        assert!(says(&problems, "never removed"), "{problems:#?}");

        let mut t = tree("2.0", &[A], &[("2.0", &[A])]);
        t.lock.clear();
        let problems = api_check(&t);
        assert!(
            says(&problems, "is not in api/versions.lock"),
            "{problems:#?}"
        );
    }

    #[test]
    fn a_version_with_no_record_or_a_record_above_it_fails() {
        let t = tree("2.1", &[A], &[("2.0", &[A])]);
        assert!(says(&api_check(&t), "2.1 has no record"));
        let t = tree("2.0", &[A], &[("2.0", &[A]), ("2.1", &[A])]);
        assert!(says(&api_check(&t), "a record above the version"));
    }

    #[test]
    fn a_version_is_major_dot_minor() {
        assert_eq!(
            v("2.10"),
            ApiVersion {
                major: 2,
                minor: 10
            }
        );
        for bad in ["2", "2.", ".1", "2.0.1", "v2.0", "2.x", ""] {
            assert_eq!(ApiVersion::parse(bad), None, "{bad}");
        }
        assert!(v("2.10") > v("2.9"));
    }

    /// The tree as it is, read once for the tests below.
    fn real() -> ApiTree {
        api_tree(&root(), wire::SERVED_APIS)
            .unwrap_or_else(|e| panic!("cargo xtask api-versions: {e}"))
    }

    /// The prefix `site::problem_body` puts at the head of a refusal's
    /// `type`, read from its own const, so the record names site's word
    /// and the tests name no second copy of it.
    fn site_type_prefix() -> String {
        xtask::surface::Code::load(&root(), &[SITE])
            .and_then(|code| code.str_const(SITE, "TYPE_PREFIX"))
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The sentence of a keyed comment whose first press may still be on
    /// its way, read from the workshop's own const, so the record names
    /// the word industry writes and the tests name no second copy of it.
    fn key_on_way() -> String {
        xtask::surface::Code::load(&root(), &[WEB_OBEYA])
            .and_then(|code| code.str_const(WEB_OBEYA, "KEY_ON_WAY"))
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The served APIs, each at a version, compiled from
    /// `api/versions.toml`, each with its generator.
    #[test]
    fn industry_serves_the_five_apis() {
        let tree = real();
        let names: Vec<&str> = tree.current.keys().map(String::as_str).collect();
        assert_eq!(names, ["a2ui", "door", "gateway", annex::NAME, "view-list"]);
        assert_eq!(
            tree.made.keys().collect::<Vec<_>>(),
            tree.current.keys().collect::<Vec<_>>(),
            "a generator for each served API, and no other"
        );
    }

    /// The tree as it is: the records hold.
    #[test]
    fn the_served_apis_hold_to_their_records() {
        let problems = api_check(&real());
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The core's menu items as the Interface numbers them (spec 7.2.1, N2).
    const CORE: [&str; 7] = [
        "core-menu 100 industry",
        "core-menu 200 signin",
        "core-menu 300 chat",
        "core-menu 400 factories",
        "core-menu 500 room",
        "core-menu 600 releases",
        "core-menu 700 new-ticket",
    ];

    /// The `view-list` record holds the core's seven menu numbers: six are
    /// read from the Interface's own menu, and one is held (spec 11.1).
    #[test]
    fn the_view_list_record_holds_the_core_menu_numbers() {
        let tree = real();
        let made: Vec<&str> = tree.made["view-list"]
            .iter()
            .map(String::as_str)
            .filter(|l| l.starts_with("core-menu "))
            .collect();
        assert_eq!(made, CORE);
        let record = &tree.records[&("view-list".to_owned(), tree.current["view-list"])];
        for line in CORE {
            assert!(
                record.lines().any(|l| l == line),
                "the view-list record has no `{line}`"
            );
        }
    }

    /// Renumbering one of the core's items in the Interface, with the spec's
    /// table edited along with it, still fails the records check: the
    /// number is in the `view-list` record, so it moves only with its major.
    #[test]
    fn a_renumbered_core_menu_item_fails_the_records_check() {
        let menu = xtask::surface::checkout(&root()).unwrap().join(MENU);
        let source = std::fs::read_to_string(menu).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(source.matches(": u64 = 300;").count(), 1, "Chat's number");
        let moved = source.replacen(": u64 = 300;", ": u64 = 350;", 1);
        let file = syn::parse_file(&moved).unwrap_or_else(|e| panic!("{e}"));
        let menu = core_menu_lines(&file).unwrap_or_else(|e| panic!("{e}"));
        assert!(menu.contains("core-menu 350 chat"), "{menu:#?}");

        let mut tree = real();
        let list = tree.made.get_mut("view-list").expect("view-list made");
        list.retain(|l| !l.starts_with("core-menu "));
        list.extend(menu);
        list.insert(MENU_HELD.to_owned());
        let problems = api_check(&tree);
        assert!(
            says(&problems, "view-list 2.0: the code no longer makes"),
            "{problems:#?}"
        );
        assert!(says(&problems, "`core-menu 300 chat`"), "{problems:#?}");
    }

    /// A menu the reader cannot read stops the generator rather than
    /// leaving the numbers out of the record.
    #[test]
    fn a_core_menu_written_another_way_stops_the_generator() {
        let menu = |calls: &str| {
            let text = format!(
                "const A: u64 = 10; const B: u64 = 20; const C: u64 = 30; fn menu() {{ {calls} }}"
            );
            core_menu_lines(&syn::parse_file(&text).unwrap_or_else(|e| panic!("{e}")))
        };
        let good = r#"core(A, "a", "A"); "#;
        for bad in [
            "",
            r#"core(10, "a", "A");"#,
            r#"core(NONE, "a", "A");"#,
            "core(A, ID, L);",
            "core(A);",
            "core();",
            r#"a!(core(A, "a", "A") => b);"#,
        ] {
            assert!(menu(bad).is_err(), "{bad}");
            assert!(bad.is_empty() || menu(&format!("{good}{bad}")).is_err());
        }
        let nested = r#"let all = vec![one(), core(C, "c", "C")];
            run(|f| Item { of, ..core(B, "b", f) });"#;
        assert_eq!(
            menu(&format!("{good}{nested}")),
            Ok(lines(&[
                "core-menu 10 a",
                "core-menu 20 b",
                "core-menu 30 c"
            ]))
        );
    }

    /// Each record holds what its API is said to hold: the routes, headers
    /// and sentences of the annex door and the answers' shapes; the view
    /// list's words; the catalog's components; the gateway's surface and its
    /// own answers.
    #[test]
    fn each_record_holds_its_apis_parts() {
        let made = real().made;
        let has = |api: &str, line: &str| {
            assert!(made[api].contains(line), "{api} has no `{line}`");
        };
        let door = annex::NAME;
        has(door, "route GET /annex/obeya/who");
        has(door, &format!("header {}", annex::APIS_HEADER));
        has(door, "shape who 200 .login string");
        has(door, "obeya-sentence Obeya is not on for that factory");
        // A refusal's kinds, open words (#2093): a new kind is a minor.
        has(door, "shape error 401 .title string");
        has(door, "word error 401 .type key-refused");
        has(door, "word error 401 .type sign-in");
        has(door, "words error 401 .type open");
        has(door, "word comment 409 .type conflict");
        has("view-list", "word list .views[].place.kind menu");
        has("view-list", "closed list .views[]");
        has("a2ui", "component Card");
        has("gateway", "gateway-route GET /<pool>/v1/models");
        has(
            "gateway",
            "shape 503 application/json .error.message string",
        );
    }

    /// The `door` record is what every annex has under its own name
    /// (#3225): the four routes, the headers a call and its answer carry
    /// and the answers' shapes and kinds, and nothing of the routes and
    /// headers that are Obeya's alone. No sentence is in it.
    #[test]
    fn the_door_record_holds_what_every_annex_has() {
        let made = real().made;
        let starting = |head: &str| -> Vec<&str> {
            made["door"]
                .iter()
                .filter_map(|l| l.strip_prefix(head))
                .collect()
        };
        assert_eq!(
            starting("route "),
            [
                "GET /annex/<name>/serves",
                "GET /annex/<name>/who",
                "POST /annex/<name>/signout",
                "POST /annex/<name>/take",
            ]
        );
        let session = xtask::surface::Code::load(&root(), &[WEB])
            .and_then(|code| code.str_const(WEB, "SESSION_HEADER"))
            .unwrap_or_else(|e| panic!("{e}"));
        let mut headers = [
            annex::ANNEX_HEADER,
            annex::ANNEX_KEY_HEADER,
            annex::APIS_HEADER,
            &session,
        ];
        headers.sort_unstable();
        assert_eq!(starting("header "), headers);
        for line in [
            "shape serves 200 .factories[] string",
            "shape signout 200 .signed_out boolean",
            "shape take 200 .session string",
            "shape who 200 .login string",
            "shape who 200 .may_change boolean optional",
            "word error 401 .type key-refused",
            "word error 401 .type sign-in",
            "word error 403 .type grant-refused",
            "word take 400 .type bad-request",
            "word who 404 .type not-on",
            "word who 503 .type unavailable",
        ] {
            assert!(made["door"].contains(line), "door has no `{line}`");
        }
        assert!(
            made["door"]
                .iter()
                .all(|l| ["route", "header", "shape", "word", "words"]
                    .contains(&l.split(' ').next().unwrap_or_default())),
            "a line of another sort"
        );
        let answers: BTreeSet<&str> = ["shape ", "word ", "words "]
            .into_iter()
            .flat_map(starting)
            .filter_map(|l| l.split(' ').next())
            .collect();
        assert_eq!(
            answers,
            BTreeSet::from(["error", "serves", "signout", "take", "who"])
        );
    }

    /// The headers between a page and the Interface's program are no annex's: they are on the surface, and no annex's
    /// record has them.
    #[test]
    fn no_annexs_record_holds_a_header_of_a_page() {
        let surface = xtask::surface::generate(&root())
            .unwrap_or_else(|e| panic!("{e}"))
            .names;
        for header in OF_A_PAGE {
            let line = format!("header {header}");
            assert!(surface.contains(&line), "the surface has no `{line}`");
            for (api, made) in &real().made {
                assert!(!made.contains(&line), "the {api} API names `{line}`");
            }
        }
    }

    /// The relay's headers in the `obeya` record are the two that reach
    /// the annex's door, the framed version and the relay's word.
    #[test]
    fn the_obeya_record_holds_only_the_relay_headers_that_reach_the_annex() {
        let tree = real();
        let made = &tree.made[annex::NAME];
        for name in [annex::FRAMED_HEADER, annex::RELAY_HEADER] {
            assert!(made.contains(&format!("header {name}")), "no `{name}`");
        }
        let of_a_page = OF_A_PAGE.map(|header| format!("header {header}"));
        for ((api, v), record) in &tree.records {
            let named = record.lines().find(|l| of_a_page.iter().any(|h| h == l));
            assert_eq!(named, None, "{api} {v}'s record");
        }
    }

    /// What Obeya's industry adapter reads (tehas-app/tehas-annex-obeya at
    /// its release v2.0.0-beta.1, #2497), held by the `obeya` record: the
    /// status words of an ordinary answer under `/annex/obeya/`, the fewer
    /// the event stream reads, the prefix an answer's type must start with
    /// for its title to be read, and the four sentences it decides by
    /// exact text, each at its route.
    #[test]
    fn the_obeya_record_holds_the_words_obeya_reads() {
        let made = real().made;
        let has = |line: &str| {
            assert!(made[annex::NAME].contains(line), "no `{line}`");
        };
        for (status, word) in [
            ("200", "yes"),
            ("201", "yes"),
            ("400", "name"),
            ("401", "name"),
            ("403", "name"),
            ("404", "name"),
            ("409", "name"),
            ("413", "name"),
            ("503", "name"),
            ("504", "name"),
            ("500+", "failed"),
            ("*", "other"),
        ] {
            has(&format!("obeya-read status answer {status} {word}"));
        }
        for (status, word) in [
            ("200", "open"),
            ("401", "title"),
            ("403", "title"),
            ("*", "unreachable"),
        ] {
            has(&format!("obeya-read status events {status} {word}"));
        }
        has(&format!(
            "obeya-read title type-prefix {}",
            site_type_prefix()
        ));
        for scope in ["answer", "events"] {
            has(&format!("obeya-read title {scope} 401 {KEY_REFUSED}"));
            has(&format!("obeya-read title {scope} 403 {NOT_A_READER}"));
        }
        has(&format!("obeya-read title releases 404 {NO_RELEASES}"));
        has(&format!("obeya-read title comment 409 {}", key_on_way()));
    }

    /// The same list from the other side: the record holds no word Obeya
    /// does not read. No status outside its list is named, for an ordinary
    /// answer or for the event stream, no title at a status and route
    /// where Obeya decides nothing by exact text, and no refusal kind is a
    /// word Obeya reads (the kind after the prefix is never compared; the
    /// `word ... .type` lines stay for their other reader, #2093).
    #[test]
    fn the_obeya_record_holds_no_word_obeya_does_not_read() {
        let made = &real().made[annex::NAME];
        let read: Vec<&str> = made
            .iter()
            .map(String::as_str)
            .filter(|l| l.starts_with("obeya-read "))
            .collect();
        let statuses = |scope: &str| -> BTreeSet<&str> {
            read.iter()
                .filter_map(|l| l.strip_prefix(&format!("obeya-read status {scope} ")))
                .map(|l| l.split(' ').next().unwrap_or_default())
                .collect()
        };
        assert_eq!(
            statuses("answer"),
            BTreeSet::from([
                "200", "201", "400", "401", "403", "404", "409", "413", "503", "504", "500+", "*"
            ]),
            "the record names statuses Obeya does not read in an answer"
        );
        assert_eq!(
            statuses("events"),
            BTreeSet::from(["200", "401", "403", "*"]),
            "the record names statuses Obeya does not read in the event stream"
        );
        for bad in ["204", "301", "402", "405", "418", "500", "501", "505"] {
            for scope in ["answer", "events"] {
                assert!(
                    !made
                        .iter()
                        .any(|l| l.starts_with(&format!("obeya-read status {scope} {bad} "))),
                    "status {bad} is read by nobody"
                );
            }
        }
        // The title lines: the prefix gate, and a title only where Obeya
        // decides a case by exact text: the same two sentences on ordinary
        // answers and on the stream, the releases read at 404, and the
        // keyed comment post at 409.
        let titles: Vec<&str> = read
            .iter()
            .copied()
            .filter(|l| l.starts_with("obeya-read title "))
            .collect();
        assert_eq!(titles.len(), 7, "{titles:#?}");
        let decided = [
            ("answer", "401"),
            ("answer", "403"),
            ("events", "401"),
            ("events", "403"),
            ("releases", "404"),
            ("comment", "409"),
        ];
        for line in titles {
            let rest = line.strip_prefix("obeya-read title ").unwrap();
            match rest.split_once(' ') {
                Some(("type-prefix", _)) => assert_eq!(
                    line,
                    format!("obeya-read title type-prefix {}", site_type_prefix())
                ),
                Some((scope, at)) => {
                    let status = at.split(' ').next().unwrap_or_default();
                    assert!(
                        decided.contains(&(scope, status)),
                        "`{line}`: a title read at {status} on a {scope}"
                    );
                }
                None => panic!("`{line}`: no scope, status and sentence"),
            }
        }
        // A kind, the word after the prefix's last colon, is never a word
        // Obeya reads.
        for kind in [
            "sign-in",
            "key-refused",
            "not-a-reader",
            "conflict",
            "not-on",
        ] {
            assert!(
                !read.iter().any(|l| l.ends_with(kind)),
                "`{kind}` is a kind, which Obeya never compares"
            );
        }
    }

    /// A git repository of the test's own under the temp folder, made new,
    /// with `tree`'s records and lock written and committed.
    fn repo(name: &str, tree: &ApiTree) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tehas-xtask-api-versions-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ((api, version), body) in &tree.records {
            let path = dir.join(format!("{DIR}/{api}/{version}.txt"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        std::fs::write(dir.join(LOCK), &tree.lock).unwrap();
        git_in(&dir, &["init", "--quiet"]);
        git_in(&dir, &["add", "."]);
        git_in(
            &dir,
            &[
                "-c",
                "user.name=xtask",
                "-c",
                "user.email=xtask@example.test",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--no-verify",
                "-m",
                "records",
            ],
        );
        dir
    }

    /// Runs git in `dir` with no global or system settings, so the host's
    /// own (a signed tag, a hook path) cannot change what a test makes.
    fn git_in(dir: &Path, args: &[&str]) {
        let words = argv_owners::git_argv(args);
        let out = std::process::Command::new(words[0])
            .args(&words[1..])
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    fn read_back(dir: &Path, rel: &str) -> String {
        std::fs::read_to_string(dir.join(rel)).unwrap()
    }

    #[test]
    fn a_rewrite_before_a_release_candidate_writes_and_a_released_record_is_refused() {
        // The code drops B from Obeya's 2.0 record, which an alpha carries.
        let t = tree("2.0", &[A], &[("2.0", &[A, B])]);
        let dir = repo("released", &t);
        git_in(&dir, &["tag", "v2.1.0-alpha.1"]);
        let rel = format!("{DIR}/{}/2.0.txt", annex::NAME);
        let wrote = write_tree(&dir, &t, true).unwrap();
        assert_eq!(wrote, [format!("wrote {rel}")]);
        assert_eq!(read_back(&dir, &rel), text(&lines(&[A])));

        // A beta carrying the record does not lock it either.
        git_in(&dir, &["checkout", "--quiet", "--", "."]);
        git_in(&dir, &["tag", "v2.1.0-beta.1"]);
        let wrote = write_tree(&dir, &t, true).unwrap();
        assert_eq!(wrote, [format!("wrote {rel}")]);
        assert_eq!(read_back(&dir, &rel), text(&lines(&[A])));

        // From a release candidate on, the same rewrite is refused and
        // nothing is written: not the record, not the lock.
        git_in(&dir, &["checkout", "--quiet", "--", "."]);
        git_in(&dir, &["tag", "v2.1.0-rc.1"]);
        let (record, lock) = (read_back(&dir, &rel), read_back(&dir, LOCK));
        let refused = write_tree(&dir, &t, true).unwrap_err();
        assert!(refused.contains(&rel), "{refused}");
        assert!(refused.contains("v2.1.0-rc.1"), "{refused}");
        assert!(refused.contains("section 11.2"), "{refused}");
        assert!(
            !refused.contains("alpha") && !refused.contains("beta"),
            "{refused}"
        );
        assert_eq!(read_back(&dir, &rel), record);
        assert_eq!(read_back(&dir, LOCK), lock);

        // A new record, which no tag carries, is written as before.
        let next = tree("2.1", &[A, B, C], &[("2.0", &[A, B])]);
        let wrote = write_tree(&dir, &next, true).unwrap();
        assert_eq!(wrote, [format!("wrote {DIR}/{}/2.1.txt", annex::NAME)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rewrite_where_no_tag_can_be_read_is_refused() {
        // A checkout with no tags (a shallow or a tagless clone) cannot say
        // whether a record is released, so the rewrite writes nothing.
        let t = tree("2.0", &[A], &[("2.0", &[A, B])]);
        let dir = repo("tagless", &t);
        let rel = format!("{DIR}/{}/2.0.txt", annex::NAME);
        let refused = write_tree(&dir, &t, true).unwrap_err();
        assert!(refused.contains("git fetch --tags"), "{refused}");
        assert_eq!(read_back(&dir, &rel), text(&lines(&[A, B])));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The tree's own git, read with no global or system settings; `None`
    /// where git cannot answer.
    fn git_here(args: &[&str]) -> Option<String> {
        let words = argv_owners::git_argv(args);
        let out = std::process::Command::new(words[0])
            .args(&words[1..])
            .current_dir(root())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Every record a release candidate or a release carries is here as
    /// that tag carries it, byte for byte (spec 11.2, rule 5 and P6). The
    /// check cannot see a record edited together with its lock line, so a
    /// released record rewritten in place, and its lock line with it, is
    /// caught here against the tags. A checkout with no tags or a shallow
    /// one has nothing to hold the records to, and says so.
    #[test]
    fn a_released_record_is_the_one_its_tag_carries() {
        if git_here(&["rev-parse", "--is-shallow-repository"]).as_deref() != Some("false\n") {
            eprintln!("not a full clone: the records are not held to the tags");
            return;
        }
        let tags = git_here(&["tag", "--list", "v*"]).unwrap_or_default();
        let tags: Vec<&str> = tags
            .lines()
            .filter(|t| !t.is_empty() && locks_records(t))
            .collect();
        if tags.is_empty() {
            eprintln!("no release tag here: the records are not held to the tags");
            return;
        }
        // Each released record's blob, with the first tag that carries it.
        let mut blobs: BTreeMap<(String, String), &str> = BTreeMap::new();
        for tag in &tags {
            let tree = format!("refs/tags/{tag}");
            let listed = git_here(&["ls-tree", "-r", tree.as_str(), "--", DIR])
                .unwrap_or_else(|| panic!("git ls-tree {tree}"));
            for line in listed.lines() {
                let (meta, rel) = line.split_once('\t').expect("<mode> <type> <blob>\t<path>");
                let blob = meta.rsplit(' ').next().unwrap_or_default();
                if rel.ends_with(".txt") {
                    blobs
                        .entry((rel.to_owned(), blob.to_owned()))
                        .or_insert(*tag);
                }
            }
        }
        let mut problems = Vec::new();
        for ((rel, blob), tag) in &blobs {
            let released = git_here(&["cat-file", "blob", blob.as_str()])
                .unwrap_or_else(|| panic!("git cat-file blob {blob}"));
            match std::fs::read_to_string(root().join(rel)) {
                Ok(here) if here == released => {}
                Ok(_) => problems.push(format!(
                    "{rel} is not the record {tag} released: a record is never edited; an \
                     addition is a new minor, a removal or a change a new major"
                )),
                Err(e) => problems.push(format!(
                    "{rel}, which {tag} released, is gone ({e}): a record is never removed"
                )),
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn only_a_release_candidate_or_a_release_locks_the_records() {
        for tag in ["v2.1.0-rc.1", "v2.1.0-rc.2", "v2.0.0", "v2.0.2"] {
            assert!(locks_records(tag), "{tag}");
        }
        for tag in [
            "v2.1.0-alpha.3",
            "v2.0.0-beta.6",
            "v2.1.0-beta.1",
            "v2.1.0-dev.1",
        ] {
            assert!(!locks_records(tag), "{tag}");
        }
    }

    #[test]
    fn a_missing_record_its_lock_line_holds_is_refused_without_rewrite() {
        // Obeya's 2.0 record is locked, and its file is deleted. No tag is
        // here, so the refusal comes from the lock line, not from the tags.
        let mut t = tree("2.0", &[A, B], &[("2.0", &[A, B])]);
        let dir = repo("locked", &t);
        let rel = format!("{DIR}/{}/2.0.txt", annex::NAME);
        std::fs::remove_file(dir.join(&rel)).unwrap();
        t.records.clear();
        let lock = read_back(&dir, LOCK);
        let refused = write_tree(&dir, &t, false).unwrap_err();
        assert!(refused.contains(&rel), "{refused}");
        assert!(refused.contains(LOCK), "{refused}");
        assert!(refused.contains("never written again"), "{refused}");
        assert!(!refused.contains("git fetch"), "{refused}");
        assert!(!dir.join(&rel).exists());
        assert_eq!(read_back(&dir, LOCK), lock);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_record_a_release_candidate_carries_is_refused_without_rewrite() {
        // Obeya's 2.0 record is committed and tagged, then its file and its
        // lock line are both deleted, so only the tag still knows it.
        let t = tree("2.0", &[A, B], &[("2.0", &[A, B])]);
        let dir = repo("carried", &t);
        let rel = format!("{DIR}/{}/2.0.txt", annex::NAME);
        let gone = tree("2.0", &[A, B], &[]);
        let delete = || {
            std::fs::remove_file(dir.join(&rel)).unwrap();
            std::fs::write(dir.join(LOCK), "").unwrap();
        };

        // A beta carrying it does not lock it: the record is written.
        git_in(&dir, &["tag", "v2.1.0-beta.1"]);
        delete();
        let wrote = write_tree(&dir, &gone, false).unwrap();
        assert_eq!(wrote, [format!("wrote {rel}")]);

        // A release candidate carrying it does: nothing is written.
        git_in(&dir, &["tag", "v2.1.0-rc.1"]);
        delete();
        let refused = write_tree(&dir, &gone, false).unwrap_err();
        assert!(refused.contains(&rel), "{refused}");
        assert!(refused.contains("v2.1.0-rc.1"), "{refused}");
        assert!(refused.contains("section 11.2"), "{refused}");
        assert!(!dir.join(&rel).exists());
        assert_eq!(read_back(&dir, LOCK), "");

        // And so does a release.
        git_in(&dir, &["tag", "--delete", "v2.1.0-rc.1"]);
        git_in(&dir, &["tag", "v2.1.0"]);
        let refused = write_tree(&dir, &gone, false).unwrap_err();
        assert!(refused.contains("the tag v2.1.0,"), "{refused}");
        assert!(!dir.join(&rel).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_record_is_written_without_rewrite() {
        // A release candidate carries Obeya's 2.0 record; the code adds C
        // and the version moves to 2.1, whose record no tag carries.
        let t = tree("2.0", &[A, B], &[("2.0", &[A, B])]);
        let dir = repo("new", &t);
        git_in(&dir, &["tag", "v2.1.0-rc.1"]);
        let next = tree("2.1", &[A, B, C], &[("2.0", &[A, B])]);
        let rel = format!("{DIR}/{}/2.1.txt", annex::NAME);
        let wrote = write_tree(&dir, &next, false).unwrap();
        assert_eq!(wrote, [format!("wrote {rel}")]);
        assert_eq!(read_back(&dir, &rel), text(&lines(&[A, B, C])));
        assert!(
            read_back(&dir, LOCK).contains(&format!("  {}/2.1.txt", annex::NAME)),
            "the lock names the new record"
        );

        // Where no tag can be read, whether it is new is unknown, and the
        // write is refused as the rewrite's is.
        let bare = repo("new-tagless", &t);
        let refused = write_tree(&bare, &next, false).unwrap_err();
        assert!(refused.contains("git fetch --tags"), "{refused}");
        assert!(!bare.join(&rel).exists());
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&bare).unwrap();
    }

    #[test]
    fn the_check_reads_no_git() {
        // `cargo xtask api-versions check` is `api_check(&api_tree(..))`.
        // Every git call of this module's code is in `released`, which
        // only `write_tree` calls, which only `api_write` calls: the check
        // never reaches a tag.
        let source = include_str!("api_versions.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        let body = |name: &str| {
            let at = code.find(&format!("fn {name}(")).unwrap();
            let end = at + code[at..].find("\n}\n").unwrap();
            at..end
        };
        let released = body("released");
        for word in ["Command::new", "git_argv", "std::process"] {
            for (at, _) in code.match_indices(word) {
                assert!(
                    released.contains(&at),
                    "`{word}` outside fn released, at byte {at}"
                );
            }
        }
        let callers = |name: &str| -> Vec<usize> {
            code.match_indices(&format!("{name}("))
                .map(|(at, _)| at)
                .filter(|at| !code[..*at].ends_with("fn "))
                .collect()
        };
        let write_tree = body("write_tree");
        assert!(
            callers("released").iter().all(|at| write_tree.contains(at)),
            "released is called only from write_tree"
        );
        let api_write = body("api_write");
        assert!(
            callers("write_tree")
                .iter()
                .all(|at| api_write.contains(at)),
            "write_tree is called only from api_write"
        );
        for checked in ["api_check", "lock_problems", "read", "api_tree", "generate"] {
            let text = &code[body(checked)];
            assert!(
                !text.contains("write_tree(") && !text.contains("released("),
                "{checked} reaches the tags"
            );
        }
    }
}
