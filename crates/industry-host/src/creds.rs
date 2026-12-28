//! `industry secrets`: each layer of industry's secrets is one credential,
//! encrypted with `systemd-creds` in the layout's credstore. A value only
//! ever travels on standard input. The `elevate` lines run a command as
//! another user with the layers it reads loaded.
//!
//! A layer is changed by [`change`] alone, and by [`renew_key`], one change at a
//! time.

use settings::envfile::{problems, sets, value_of};

use crate::handed;
use files::{Held, Lock, Locked};
use provision::create::Runner;
use provision::layout::{Layout, USER};
use service_containers::workshop::{Alone, Stop};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The layer a factory's own secrets are in, or the shared one.
pub fn layer(factory: Option<&str>) -> String {
    format!("{}.env", factory.unwrap_or("industry"))
}

/// Refused unless `f` names a layer something reads: a factory's, under a
/// project name that is not one of industry's own, so no layer is written
/// that no factory reads or that holds another caller's key. Millwright's
/// layer is read over the shared one by its own commands (`create::tokens`),
/// so it stays.
fn project_layer(f: &str) -> Result<(), String> {
    if !settings::is_name(f) {
        return Err(format!("{f:?} is not a project name"));
    }
    if OWN_LAYERS.contains(&f) {
        return Ok(());
    }
    match settings::reserved_factory_name(f) {
        Some(why) => Err(format!("{f}: {why}")),
        None => Ok(()),
    }
}

/// The variable in industry's shared layer that holds the key the people's
/// kept refresh tokens are sealed with, for their sandboxes (#1846): 32
/// bytes as hex, as github-client's `Kept` takes it, which `industry init`
/// makes when industry.toml has `[sandbox]`. Only root reads the layer.
pub const SANDBOX_TOKENS_KEY: &str = "INDUSTRY_SANDBOX_TOKENS_KEY";

/// The layers of industry's own that are not the shared one.
pub const OWN_LAYERS: [&str; 1] = [settings::MILLWRIGHT];

/// The 1.x concierge's layer, named by the one owner of its name
/// ([`crate::upgrade::CONCIERGE`]). Nothing reads or writes it now, but a
/// 1.0.x host may hold one: `industry upgrade` reads it to unset what 2.0
/// does not read, and `secrets unset --factory concierge` takes a name out
/// of it.
pub(crate) const UPGRADE_ONLY_LAYER: &str = crate::upgrade::CONCIERGE;

/// Characters a value may have and stay unquoted.
fn plain(v: &str) -> bool {
    v.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_./:@+-".contains(&b))
}

/// `text` with `name` set to `value`: the line that sets it replaced, or one
/// added. Single-quoted when it needs quoting, the way tehas's shell reads
/// the factory's env. A value that cannot be quoted so is refused.
pub fn set_value(text: &str, name: &str, value: &str) -> Result<String, String> {
    if sets(&format!("{name}=")) != Some(name) {
        return Err(format!("{name:?} is not a variable name"));
    }
    if value.is_empty() {
        return Err(format!("{name}: an empty value"));
    }
    if value.contains(['\n', '\r', '\'']) {
        return Err(format!(
            "{name}: a value with a newline or a single quote cannot be stored"
        ));
    }
    let line = if plain(value) {
        format!("{name}={value}")
    } else {
        format!("{name}='{value}'")
    };
    let mut out = String::new();
    let mut done = false;
    for l in text.lines() {
        if sets(l) == Some(name) {
            if !done {
                out.push_str(&line);
                out.push('\n');
                done = true;
            }
        } else {
            out.push_str(l);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// `text` without the line that sets `name`, and every other line as it is.
fn without(text: &str, name: &str) -> Result<String, String> {
    if sets(&format!("{name}=")) != Some(name) {
        return Err(format!("{name:?} is not a variable name"));
    }
    Ok(text
        .lines()
        .filter(|l| sets(l) != Some(name))
        .map(|l| format!("{l}\n"))
        .collect())
}

/// The layers the settings `s` have a use for: the shared one, industry's
/// own, and each factory's.
pub fn layers(s: &settings::Settings) -> Vec<String> {
    std::iter::once(layer(None))
        .chain(OWN_LAYERS.iter().map(|o| layer(Some(*o))))
        .chain(s.factories.keys().map(|f| layer(Some(f))))
        .collect()
}

/// The names a layer sets, in order, never their values. They are to look a
/// name up in, not to show: a line may be a value with no name, and
/// [`list`] is what a person is shown.
pub fn names(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(sets)
        .map(str::to_owned)
        .collect()
}

/// Whether the line `l`, which the secrets file's grammar takes, may be a
/// value written with no name, such as base64 with the `=` it ends in:
/// nothing follows the name, or only more `=`, or `==` or `=#` follows it
/// whatever comes after, as when a comment is glued to the key with no blank
/// before its `#`; and no program names a variable so ([`programs_name`]). An
/// empty value in quotes is one a person meant.
fn nameless(l: &str) -> bool {
    let (Some(name), Some((_, after))) = (sets(l), l.split_once('=')) else {
        return false;
    };
    problems(l).is_empty()
        && !programs_name(name)
        && (after.starts_with(['=', '#'])
            || (!after.starts_with(['\'', '"'])
                && value_of(l, name).is_some_and(|v| v.bytes().all(|b| b == b'='))))
}

/// Whether `name` is written as programs name their variables: upper case
/// with a `_`, as every name industry reads or a setting gives is, or one
/// of the proxy's, such as `no_proxy`.
fn programs_name(name: &str) -> bool {
    let upper = !name.bytes().any(|b| b.is_ascii_lowercase());
    (upper && name.contains('_')) || name.ends_with("_proxy")
}

/// Whether a person is told the line `l` by its number alone: it is refused,
/// or may be a value with no name.
fn unnamed(l: &str) -> bool {
    !problems(l).is_empty() || nameless(l)
}

/// The names of a layer's lines that a person may be shown, in order, never
/// their values: a line told by its number alone ([`unnamed`]) is left out,
/// since what stands before its `=` may be a part of a value.
pub(crate) fn shown_names(text: &str) -> Vec<String> {
    text.split('\n')
        .filter(|l| !unnamed(l))
        .filter_map(sets)
        .map(str::to_owned)
        .collect()
}

/// What the text of `layer` sets, by what a person may be shown of it: the
/// name, or for all the lines told by their number alone one entry that says
/// where they are. A number is no key here, since it moves with the lines.
pub(crate) fn shown_values(text: &str, layer: &str) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for l in text.split('\n') {
        if unnamed(l) {
            let at = format!("a line with no name in {layer}");
            out.entry(at).or_default().push_str(&format!("{l}\n"));
        } else if let Some(name) = sets(l) {
            out.insert(name.to_owned(), value_of(l, name).unwrap_or_default());
        }
    }
    out
}

/// A note for every line of `layer`'s `text` that reads and may be a value
/// with no name, in order: its number and what can be done, with none of its
/// text. `at` is what the reader calls the layer: its name on a host, where
/// the note gives the command, or the path of a file in a directory of them.
pub fn doubts(at: &str, layer: &str, text: &str) -> Vec<String> {
    let shared = layer == self::layer(None);
    let every = if shared {
        " and goes on to every factory"
    } else {
        ""
    };
    let of = match layer.strip_suffix(".env") {
        Some(f) if !shared => format!(" --factory {f}"),
        _ => String::new(),
    };
    let note = |n: usize| {
        let out = if at == layer {
            format!("sudo industry secrets unset --line {n}{of} takes it out")
        } else {
            "take the line out of the file".to_owned()
        };
        format!(
            "note: {at}: line {n}: has nothing after its name's = but more = or what begins \
             with = or #, and may be a value with no name. It stays in use{every}. Leave it if \
             it is a name you set, whatever its value; if not, {out}"
        )
    };
    text.split('\n')
        .zip(1..)
        .filter(|(l, _)| nameless(l))
        .map(|(_, n)| note(n))
        .collect()
}

fn path(l: &Layout, layer: &str) -> String {
    l.credstore().join(layer).display().to_string()
}

/// Whether the file at `at` exists, from `test -e`. Only exit 1 means
/// absent: a probe that could not run, or `test` failing any other way, is
/// an error, so a layer that is there is never taken for an empty one and
/// rewritten from nothing. `test` also exits 1 when stat fails for another
/// reason than a missing file (an I/O error); for root on a local credstore
/// that is a failing disk, which the encrypt after it would meet too.
fn exists<R: Runner>(r: &R, at: &str) -> Result<bool, String> {
    let out = r
        .ask("test", &["-e".to_owned(), at.to_owned()])
        .map_err(|e| format!("cannot tell whether {at} exists: {e}"))?;
    match out.status {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "cannot tell whether {at} exists: test {}",
            out.failure()
        )),
    }
}

/// A layer as plain text, or None when there is none yet.
fn load<R: Runner>(r: &R, l: &Layout, layer: &str) -> Result<Option<String>, String> {
    let at = path(l, layer);
    if !exists(r, &at).map_err(|e| format!("cannot read {layer}: {e}"))? {
        return Ok(None);
    }
    let out = r
        .ask("systemd-creds", &["decrypt".to_owned(), at, "-".to_owned()])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("cannot decrypt {layer}: {}", out.failure()));
    }
    String::from_utf8(out.stdout)
        .map(Some)
        .map_err(|_| format!("{layer} is not text"))
}

/// A layer as plain text, or empty when there is none yet.
pub fn read<R: Runner>(r: &R, l: &Layout, layer: &str) -> Result<String, String> {
    load(r, l, layer).map(Option::unwrap_or_default)
}

/// How long a change of a layer waits for another one that is at work on it.
const TURN: Duration = Duration::from_secs(60);

/// Root's alone, as whoever can open it can hold it.
const LOCK: Lock = Lock::new().mode(0o600).refuse_links();

/// What a layer's lock names its holder by, beside the process.
const WHO: &str = "industry";

/// The file of the lock of `layer`'s changes. It stays, and only the lock on it
/// counts.
fn lock_file(l: &Layout, layer: &str) -> PathBuf {
    l.names_lock()
        .with_file_name(format!("industry-secrets-{layer}.lock"))
}

/// The lock of the changes of `layer`. This waits [`TURN`] for the change that
/// has it, and past that is refused, or waits on where `lost` is given.
///
/// A command that takes more than one lock takes this one after the one of the
/// workshop's container and before the one of the proxy's names. A factory's
/// is refused at once and never waited for, so it has no place among them.
fn alone_on(
    l: &Layout,
    layer: &str,
    lost: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<Held, String> {
    let at = lock_file(l, layer);
    let turn = LOCK.wait(TURN, Duration::from_millis(200));
    let mut taken = LOCK.take_as(&at, WHO);
    let mut waited = false;
    loop {
        let path = match taken {
            Ok(held) => return Ok(held),
            Err(Locked::Failed(why)) => return Err(format!("{why}; {layer} was not changed")),
            Err(Locked::Held(path)) => path,
        };
        let holder = match files::holder(&path).as_str() {
            "" => String::new(),
            named => format!(": {named}"),
        };
        let seconds = TURN.as_secs();
        match lost {
            Some(lost) => say(&format!(
                "waiting for the change at work on {layer}{holder}. {lost}"
            )),
            None if waited => {
                return Err(format!(
                    "waited {seconds} seconds for the change at work on {layer}{holder}. This one \
                     gave up and {layer} was not changed: run it again when that one has \
                     ended, and leave the lock {path} where it is"
                ));
            }
            None => say(&format!(
                "waiting for the change at work on {layer}{holder}, {seconds} seconds at most"
            )),
        }
        waited = true;
        taken = turn.take_as(&at, WHO);
    }
}

/// Change a layer, the one way there is but for [`renew_key`]: `to` is handed
/// its text as it is now, empty where there is none yet, and gives the new one,
/// or None to leave it.
/// The lock is let go before this returns, so a unit is restarted, a person is
/// asked and a machine is spoken to outside of it. The answer is where the
/// previous layer is kept, when there was one and it was replaced.
///
/// `lost` is for what is given once: the wait for another change then has no
/// end, and says each minute what goes when it is broken off.
pub fn change<R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    lost: Option<&str>,
    say: &mut impl FnMut(&str),
    to: impl FnOnce(&str) -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    let _held = alone_on(l, layer, lost, say)?;
    let before = load(r, l, layer)?;
    match to(before.as_deref().unwrap_or_default())? {
        Some(text) => write(r, l, layer, before.as_deref(), &text, say),
        None => Ok(None),
    }
}

/// Copy the encrypted layer to `<layer>.previous` beside it, before it is
/// replaced, so a person can put it back. Nothing restores it on its own:
/// a write that failed may have left the layer as it was, and restarting
/// the units again against a guess would be worse than stopping and saying
/// where the copy is.
fn keep_previous<R: Runner>(r: &R, l: &Layout, layer: &str) -> Result<String, String> {
    let at = path(l, layer);
    let kept = format!("{at}.previous");
    let out = r
        .ask("cp", &["-p".to_owned(), "--".to_owned(), at, kept.clone()])
        .map_err(|e| format!("cannot keep the previous {layer}, so it is not changed: {e}"))?;
    if out.ok() {
        Ok(kept)
    } else {
        Err(format!(
            "cannot keep the previous {layer}, so it is not changed: cp {}",
            out.failure()
        ))
    }
}

/// What the one copy beside a layer is, whichever change came last.
fn holds(kept: &str, layer: &str) -> String {
    format!("{kept} holds {layer} as it was before its last change")
}

/// Whose earlier value the copy of `before` holds and `text`, the layer now,
/// does not: names a person may be shown, each once, and one word for all the
/// lines told by their number alone. A name that is new, that had an empty
/// value or that has the same one still is not among them.
fn superseded(before: &str, text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in before.split('\n') {
        // A change of any name writes the others with no carriage return.
        let same = l.strip_suffix('\r').unwrap_or(l);
        if text.lines().any(|t| t == same) {
            continue;
        }
        let whose = if unnamed(l) {
            "a line with no name to show".to_owned()
        } else {
            let Some(name) = sets(l) else { continue };
            let value = value_of(l, name).unwrap_or_default();
            let stays =
                |t: &str| sets(t) == Some(name) && value_of(t, name).as_ref() == Some(&value);
            if value.is_empty() || text.lines().any(stays) {
                continue;
            }
            name.to_owned()
        };
        if !out.contains(&whose) {
            out.push(whose);
        }
    }
    out
}

/// Write `text` as the layer, for [`change`] alone, which holds its lock. The
/// new one is made beside the layer, under a name that no unit loads, and takes
/// its place in one step: whoever reads takes no lock and finds a whole one.
fn write<R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    before: Option<&str>,
    text: &str,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let kept = match before {
        Some(_) => Some(keep_previous(r, l, layer)?),
        None => None,
    };
    let new = new_beside(l, layer)?;
    let done = encrypt(r, layer, &new, text).and_then(|()| {
        let words = ["-f", "-T", "--", &new, &path(l, layer)].map(str::to_owned);
        let out = r.ask("mv", &words).map_err(|e| e.to_string())?;
        if out.ok() {
            Ok(())
        } else {
            Err(format!("cannot replace {layer}: mv {}", out.failure()))
        }
    });
    if let Err(e) = done {
        let _ = remove(r, &new);
        return Err(match kept {
            Some(kept) => format!("{e}; {layer} was not changed, and {kept} is a copy of it"),
            None => e,
        });
    }
    if let Some(kept) = &kept {
        say(&holds(kept, layer));
        // systemd-creds checks the name inside against the file's name, so the
        // copy is read with --name, and put back by moving it.
        say(&format!(
            "to read it: systemd-creds decrypt --name={layer} {kept} -; to put it back, while no \
             other command of industry runs: mv {kept} {}, then restart {}",
            path(l, layer),
            restart_list(layer)
        ));
        // A value is often changed or removed because it leaked.
        let whose = before.map(|b| superseded(b, text)).unwrap_or_default();
        if !whose.is_empty() {
            say(&format!(
                "{kept} still holds the earlier value of {}, until a later change of {layer} puts \
                 a newer copy in its place. Once the units run and nobody wants to go back, take \
                 the copy away: sudo rm -- {}",
                whose.join(", "),
                provision::quote(kept)
            ));
        }
    }
    Ok(kept)
}

/// Where the new `layer` is made, for whoever holds its lock.
fn new_beside(l: &Layout, layer: &str) -> Result<String, String> {
    let word = format!("{layer}.new-");
    // Tidiness alone: what a killed run left has a name that no other run uses.
    for old in std::fs::read_dir(l.credstore())
        .into_iter()
        .flatten()
        .flatten()
    {
        if old.file_name().to_string_lossy().starts_with(&word) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    beside(l, &word)
}

/// A file beside the layers, under a name that is made anew each time: a
/// process that a killed run started may still write to the one it was given.
fn beside(l: &Layout, word: &str) -> Result<String, String> {
    let at = path(l, &format!("{word}{}", settings::secrets::random_id()?));
    if std::fs::symlink_metadata(&at).is_ok() {
        return Err(format!("{at} is there already"));
    }
    Ok(at)
}

/// Take the file at `at` away, where there is one.
fn remove<R: Runner>(r: &R, at: &str) -> Result<(), String> {
    let gone = r.ask("rm", &["-f", "--", at].map(str::to_owned));
    if gone.is_ok_and(|o| o.ok()) {
        Ok(())
    } else {
        Err(format!("cannot take {at} away"))
    }
}

/// The units to restart after a layer is put back by hand, as words.
fn restart_list(layer: &str) -> String {
    match readers(layer) {
        [] => "the units that read it".to_owned(),
        units => units.join(" and "),
    }
}

/// `e`, naming the kept copy of `layer` when there is one.
fn kept_at(e: String, layer: &str, kept: Option<&str>) -> String {
    match kept {
        Some(k) => format!("{e}; {}", holds(k, layer)),
        None => e,
    }
}

/// Whether [`change`] can write the layer, found out before something that
/// is given once is asked for: a harmless text is encrypted into a file
/// beside the layer and taken away, a layer that is there must take a write
/// itself, and its lock must be one that can be had.
pub fn probe_write<R: Runner>(r: &R, l: &Layout, layer: &str) -> Result<(), String> {
    let at = path(l, layer);
    if exists(r, &at)? {
        let out = r
            .ask("test", &["-w".to_owned(), at.clone()])
            .map_err(|e| format!("cannot tell whether {at} can be written: {e}"))?;
        if !out.ok() {
            return Err(format!("{at} cannot be written"));
        }
    }
    if let Err(Locked::Failed(why)) = LOCK.take_as(&lock_file(l, layer), WHO) {
        return Err(why);
    }
    let probe = format!("{layer}.probe");
    let at = beside(l, &format!("{probe}-"))?;
    let tried = encrypt(r, &probe, &at, "probe\n");
    let gone = remove(r, &at);
    tried.and(gone)
}

/// Encrypt `text` into the file at `at`, as the layer that a unit's
/// `LoadCredentialEncrypted=<layer>` finds.
fn encrypt<R: Runner>(r: &R, layer: &str, at: &str, text: &str) -> Result<(), String> {
    let args = [
        "encrypt".to_owned(),
        format!("--name={layer}"),
        "-".to_owned(),
        at.to_owned(),
    ];
    let out = r
        .input("systemd-creds", &args, text.as_bytes())
        .map_err(|e| e.to_string())?;
    if out.ok() {
        Ok(())
    } else {
        Err(format!("cannot encrypt {layer}: {}", out.failure()))
    }
}

/// The running units that read `layer`, which must start again to see it:
/// systemd decrypts a unit's credentials once, when it starts. The loop
/// reads the shared layer for the App that counts pull requests awaiting
/// review.
pub fn readers(layer: &str) -> &'static [&'static str] {
    match layer {
        "industry.env" => &["industry-gateway.service", "industry-loop.service"],
        _ => &[],
    }
}

/// Show the names one layer sets, in order, never their values. A line that
/// is refused, or may be a value with no name, goes to `say` by its number
/// alone: what stands before its `=` may be a part of a value.
pub fn list<R: Runner>(
    r: &R,
    l: &Layout,
    factory: Option<&str>,
    show: &mut impl FnMut(&str),
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let layer = layer(factory);
    let text = read(r, l, &layer)?;
    shown_names(&text).iter().for_each(|n| show(n));
    for why in problems(&text) {
        say(&format!("{layer}: {why}"));
    }
    doubts(&layer, &layer, &text).iter().for_each(|d| say(d));
    Ok(())
}

/// Set one name in one layer, then restart the units that read it.
pub fn set<R: Runner>(
    r: &R,
    l: &Layout,
    factory: Option<&str>,
    name: &str,
    value: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if let Some(f) = factory {
        project_layer(f)?;
    }
    let layer = layer(factory);
    let kept = store(r, l, &layer, name, value, say)?;
    handed::at_work(r, &layer, say);
    restart_readers(r, &layer, say).map_err(|e| kept_at(e, &layer, kept.as_deref()))?;
    if workshop_reads(&layer) && !service_containers::workshop::given(&[name]).is_empty() {
        say(&format!(
            "the workshop's container keeps the value it has of {name}: run sudo industry \
             workshop create, after any that runs now"
        ));
    }
    Ok(())
}

/// Set a new MCP key for `factory`, one of the chat's, in industry's layer.
/// The factory and the workshop go by the one they have until each is
/// installed again, so whether this ends or not, one key opens the factory.
/// The record of its install is begun first: an upgrade to the tag it runs
/// then installs, where it would else find nothing to do.
pub fn renew<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    factory: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let chat = s.workshop.iter().flat_map(|w| &w.factories);
    let (true, Some(f)) = (
        chat.into_iter().any(|f| f == factory),
        s.factories.get(factory),
    ) else {
        return Err(format!(
            "{factory:?} is no factory of [workshop] factories in industry.toml: no other has an MCP key of the chat's"
        ));
    };
    let name = settings::mcp_key_env(factory);
    if let Some(over) = mcp_key_over(r, l, factory)? {
        return Err(format!(
            "{over} sets {name} over the one of industry.env: take it out there first (sudo industry secrets unset {name} --factory {})",
            over.trim_end_matches(".env")
        ));
    }
    // Held to the end: an install at work has read the key it gives.
    let begun = provision::lifecycle::begin_again(r, l, factory, &f.tag);
    let (_lock, there) = begun.map_err(|e| match e {
        settings::Locked::Held(held) => {
            let what = if provision::lifecycle::by_a_drain(&held) {
                "drain or undrain"
            } else {
                "create or upgrade"
            };
            format!("a {what} of {factory} runs: this changed nothing")
        }
        settings::Locked::Failed(e) => e,
    })?;
    store(
        r,
        l,
        &layer(None),
        &name,
        &crate::settings_phase::new_key()?,
        say,
    )?;
    if !there {
        say(&format!(
            "{factory} has no machine yet: its create gives it the key"
        ));
        return Ok(());
    }
    say(&format!(
        "the old key of {factory} goes on working until sudo industry factory upgrade {factory}, \
         which gives it the new one"
    ));
    say(&format!(
        "from that upgrade to the next sudo industry workshop create the chat of {factory} stands \
         still, and also from a workshop create to an upgrade that comes after it: run the two one \
         after the other"
    ));
    Ok(())
}

/// The layer that sets the MCP key of `factory` over the one of industry's own:
/// while there is one, another key in industry's own changes nothing.
pub(crate) fn mcp_key_over<R: Runner>(
    r: &R,
    l: &Layout,
    factory: &str,
) -> Result<Option<String>, String> {
    let name = settings::mcp_key_env(factory);
    for over in [layer(Some(factory)), layer(Some(settings::MILLWRIGHT))] {
        if value_of(&read(r, l, &over)?, &name).is_some() {
            return Ok(Some(over));
        }
    }
    Ok(None)
}

/// Write `name` as `value` in `layer`, and restart nothing. Where the copy of
/// the previous layer is, when there was one.
fn store<R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    name: &str,
    value: &str,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let kept = change(r, l, layer, None, say, |now| {
        set_value(now, name, value).map(Some)
    })?;
    say(&format!("{name} set in {layer}"));
    Ok(kept)
}

/// Remove `names` from one layer, then restart the units that read it, as
/// [`set`] does. Each name is checked as `set` checks it. A name the layer
/// does not set is an error, so a typo is not taken for a removal; that
/// holds for the names industry no longer uses too, which is what this is
/// mostly for. Every name is checked before anything is written: one bad
/// name refuses them all. The layer is written once and each unit restarted
/// once, however many names go, so a run of removals does not hit systemd's
/// start limit. When the layer sets none of the names, the copies that an
/// earlier unset left in the workshop's container go ([`take_what_is_left`]).
///
/// Where the workshop reads the layer, whichever that is, all of it is done
/// under the lock of its container: `held` by the caller, or taken here. A
/// `workshop create` reads the layers under it as well, so none writes a value
/// that this takes away.
pub fn unset<R: Runner>(
    r: &R,
    l: &Layout,
    held: Option<&Alone>,
    factory: Option<&str>,
    names_out: &[&str],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let layer = unset_layer(factory)?;
    if names_out.is_empty() {
        return Err("no name to remove".to_owned());
    }
    let own = taken(l, &layer, held)?;
    let alone = held.or(own.as_ref()).filter(|_| workshop_reads(&layer));
    let mut absent: Vec<&str> = Vec::new();
    let mut none = false;
    let kept = change(r, l, &layer, None, say, |now| {
        let there = names(now);
        let mut text = now.to_owned();
        let mut problems = Vec::new();
        for (i, name) in names_out.iter().enumerate() {
            if names_out[..i].contains(name) {
                continue;
            }
            match without(&text, name) {
                Err(e) => problems.push(e),
                Ok(_) if !there.iter().any(|n| n == name) => {
                    problems.push(not_set(name, &layer));
                    absent.push(name);
                }
                Ok(t) => text = t,
            }
        }
        if problems.is_empty() {
            return Ok(Some(text));
        }
        none = names_out.iter().all(|n| absent.contains(n));
        if none {
            return Ok(None);
        }
        let left = service_containers::workshop::given(&absent);
        if workshop_reads(&layer) && !left.is_empty() {
            problems.push(format!(
                "nothing was changed. If an earlier unset left a copy in the workshop, {}, with \
                 no name that is set, takes it out",
                unset_command(&left.join(" "), &layer)
            ));
        }
        Err(problems.join("\n"))
    })?;
    if none {
        return take_what_is_left(r, l, alone, &layer, &absent, say);
    }
    let mut gone: Vec<&str> = Vec::new();
    for name in names_out {
        if !gone.contains(name) {
            gone.push(name);
        }
    }
    taken_out(r, l, alone, &layer, kept, &gone, say)
}

/// The lock of the workshop's container for a removal from `layer`, where the
/// workshop reads that and nobody holds it for this run yet.
fn taken(l: &Layout, layer: &str, held: Option<&Alone>) -> Result<Option<Alone>, String> {
    if held.is_some() || !workshop_reads(layer) {
        return Ok(None);
    }
    let own = service_containers::workshop::alone(l, "secrets unset");
    own.map(Some).map_err(|stop| {
        let (Stop::Settings(why) | Stop::Failed(why)) = stop;
        format!(
            "{why}. {layer} is as it was: a key that is to go is good at the gateway, and \
             wherever else it is taken, until this command has gone through"
        )
    })
}

/// Industry's keys for the workshop and the annexes: the shared layer with
/// millwright's over it. A service manager gives a unit its credentials when
/// it starts, and a unit that waited for the container's lock since would go
/// by keys that have been taken back. So where `secrets` is the folder of the
/// unit's own, `credentials`, on a host that `init` set up, both layers are
/// decrypted again here, and nothing is read in that folder.
pub fn keys_now<R: Runner>(
    r: &R,
    l: &Layout,
    repo: &Path,
    secrets: &Path,
    credentials: Option<&Path>,
) -> Result<String, String> {
    if !reads_the_layers(l, secrets, credentials)? {
        return provision::create::tokens(secrets, repo, settings::MILLWRIGHT);
    }
    let [shared, own] = workshop_layers();
    let (shared, own) = (load(r, l, &shared)?, load(r, l, &own)?);
    provision::create::tokens_of(
        &l.credstore(),
        shared.as_deref(),
        own.as_deref(),
        settings::MILLWRIGHT,
    )
}

/// What is said of a value that came while this ran.
pub(crate) fn stays(name: &str, layer: &str) -> String {
    format!("{name} has a value in {layer} by now, so it stays")
}

/// Whether [`keys_now`] decrypts the layers, so that [`renew_key`] changes what
/// it reads.
fn reads_the_layers(
    l: &Layout,
    secrets: &Path,
    credentials: Option<&Path>,
) -> Result<bool, String> {
    Ok(credentials == Some(secrets) && provision::layout::load(l)?.is_some())
}

/// What makes a key anew for a run that has its keys from [`keys_now`] with the
/// same `secrets` and `credentials`, or None where it reads them elsewhere.
pub fn renews<'a, R: Runner>(
    r: &'a R,
    l: &'a Layout,
    secrets: &Path,
    credentials: Option<&Path>,
) -> Result<Option<Box<service_containers::workshop::Renew<'a>>>, String> {
    Ok(reads_the_layers(l, secrets, credentials)?.then(|| {
        let renew = |name: &str, say: &mut dyn FnMut(&str)| renew_key(r, l, name, say);
        Box::new(renew) as Box<service_containers::workshop::Renew<'a>>
    }))
}

/// One new key as `name` in each layer the workshop reads that sets it, and in
/// no other. The one that counts comes last, so a run that ends between the two
/// has changed nothing that anybody reads. No unit is restarted: none that
/// reads a layer goes by an annex's key.
fn renew_key<R: Runner>(
    r: &R,
    l: &Layout,
    name: &str,
    mut say: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let mut set = Vec::new();
    for layer in workshop_layers() {
        let text = read(r, l, &layer)?;
        if value_of(&text, name).is_some() {
            set.push(layer);
        }
    }
    if set.is_empty() {
        return Err(format!("{name} is not in industry's secrets"));
    }
    let key = crate::settings_phase::new_key()?;
    for layer in set {
        let as_it_was = |e| format!("{name} was not made anew in {layer}, which is as it was: {e}");
        let _held = alone_on(l, &layer, None, &mut say).map_err(as_it_was)?;
        // Read again under the lock, as another command may have changed
        // another name of it meanwhile.
        let text = set_value(&read(r, l, &layer)?, name, &key)?;
        swap(r, l, &layer, &text).map_err(as_it_was)?;
        say(&format!("{name} made anew in {layer}"));
    }
    Ok(())
}

/// Writes `text` as a layer that is there, beside it and over it by a rename,
/// with its owner and its rights, for [`renew_key`] alone, which holds its lock.
/// No copy of before is kept.
fn swap<R: Runner>(r: &R, l: &Layout, layer: &str, text: &str) -> Result<(), String> {
    let at = path(l, layer);
    let new = new_beside(l, layer)?;
    let run = |program: &str, args: &[&str]| -> Result<(), String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let out = r
            .ask(program, &args)
            .map_err(|e| format!("{program}: {e}"))?;
        match out.ok() {
            true => Ok(()),
            false => Err(format!("{program}: {}", out.failure())),
        }
    };
    let as_it_was = format!("--reference={at}");
    let done = encrypt(r, layer, &new, text)
        .and_then(|()| run("chown", &[&as_it_was, "--", &new]))
        .and_then(|()| run("chmod", &[&as_it_was, "--", &new]))
        .and_then(|()| run("sync", &["--", &new]))
        .and_then(|()| run("mv", &["-f", "--", &new, &at]));
    if done.is_err() {
        // It holds no key that is in use.
        let _ = run("rm", &["-f", "--", &new]);
    }
    done
}

fn not_set(name: &str, layer: &str) -> String {
    format!("{name} is not set in {layer}")
}

/// The layers `workshop create` reads: the shared one with millwright's over
/// it ([`elevate_workshop`]).
fn workshop_layers() -> [String; 2] {
    [layer(None), layer(Some(settings::MILLWRIGHT))]
}

/// Whether `workshop create` reads `layer`.
pub(crate) fn workshop_reads(layer: &str) -> bool {
    workshop_layers().iter().any(|l| l == layer)
}

/// The command that takes `names` out of `layer`, one the workshop reads.
fn unset_command(names: &str, layer: &str) -> String {
    let of = if layer == self::layer(None) {
        String::new()
    } else {
        format!(" --factory {}", settings::MILLWRIGHT)
    };
    format!("sudo industry secrets unset {names}{of}")
}

/// Those of `names` that `workshop create` would give the workshop
/// ([`still_set`]).
fn still_given<'a, R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    names: &[&'a str],
) -> Result<Vec<(&'a str, String)>, String> {
    let names: Vec<&'a str> = names
        .iter()
        .copied()
        .filter(|n| service_containers::workshop::given_by_create(n))
        .collect();
    still_set(r, l, layer, &names)
}

/// Those of `names` that a layer `workshop create` reads sets now, each with
/// that layer, `layer` before the other one.
fn still_set<'a, R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    names: &[&'a str],
) -> Result<Vec<(&'a str, String)>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let [shared, own] = workshop_layers();
    let other = if layer == shared { own } else { shared };
    let there = [
        (self::names(&read(r, l, layer)?), layer.to_owned()),
        (self::names(&read(r, l, &other)?), other),
    ];
    Ok(names
        .iter()
        .filter_map(|n| {
            let (_, of) = there.iter().find(|(set, _)| set.iter().any(|s| s == n))?;
            Some((*n, of.clone()))
        })
        .collect())
}

/// Every name of each of `names`, each once.
fn all_spellings<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let mut out: Vec<&'a str> = Vec::new();
    for n in names
        .iter()
        .flat_map(|n| service_containers::workshop::spellings(n))
    {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// What [`service_containers::workshop::forget_copies`] could not do, with
/// the unset that goes on for those of `asked` a copy of which may still
/// stand. A secret with two names is named once. A name that a layer still
/// sets is never in that command, which would take it out of the layer: the
/// words say which files may stand and what the next create does. Where the
/// layers cannot be read, only what was asked for is in it.
fn held<R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    e: &service_containers::workshop::Held,
    asked: &[&str],
) -> String {
    use service_containers::workshop::{files_of, given_by_create, spellings};
    let mut out = e.why.clone();
    let set = still_set(r, l, layer, &e.left);
    if let Ok(set) = &set {
        for (n, of) in set {
            let then = if given_by_create(n) {
                "writes it again from the secrets"
            } else {
                "takes it out"
            };
            out.push_str(&format!(
                "\n{n} is still set in {of}: its copy may still stand at {}, and the next sudo \
                 industry workshop create {then}",
                files_of(n).join(" or ")
            ));
        }
    }
    let safe = |s: &str, n: &str| match &set {
        Ok(set) => !set.iter().any(|(t, _)| *t == s),
        Err(_) => s == n,
    };
    let again: Vec<&str> = asked
        .iter()
        .filter_map(|n| {
            let names = spellings(n);
            names
                .into_iter()
                .find(|s| e.again.contains(s) && safe(s, n))
        })
        .collect();
    if !again.is_empty() {
        out.push_str(&format!(
            "\nonce that is mended, run {} again: it takes away what is left in the workshop, \
             though {layer} no longer sets it, and exits 1 when nothing is",
            unset_command(&again.join(" "), layer)
        ));
    }
    out
}

/// ", and if its file was removed by hand" with the command, for a secret
/// `n` no copy was found of while its program runs on; else nothing.
fn if_removed_by_hand(n: &str, done: &service_containers::workshop::Forgotten) -> String {
    if !done.idle.contains(&n) {
        return String::new();
    }
    service_containers::workshop::restart_command(n).map_or_else(String::new, |c| {
        format!(". If its file was removed by hand, restart the program that read it: {c}")
    })
}

/// What the workshop waits for, for each of `asked` that no copy is left
/// of: the next create when a layer gives the secret under one of its names
/// (`set`), else a new value. Where no copy was `found` nothing is said,
/// unless the secret `was_set` until now and no layer gives it any more. The
/// settings are not read here, so each line says that it holds while they
/// ask for the secret.
fn say_what_it_waits_for(
    asked: &[&str],
    found: &[&str],
    left: &[&str],
    set: &[(&str, String)],
    was_set: bool,
    say: &mut impl FnMut(&str),
) {
    use service_containers::workshop::{given_by_create, spellings};
    let relays = settings::gateway_key_env(settings::MILLWRIGHT);
    for n in asked.iter().filter(|n| given_by_create(n)) {
        let names = spellings(n);
        let taken = names.iter().any(|s| found.contains(s));
        if !(taken || was_set) || names.iter().any(|s| left.contains(s)) {
            continue;
        }
        let program = if **n == *relays {
            "the workshop's relay"
        } else {
            "the workshop"
        };
        if let Some((t, _)) = set.iter().find(|(s, _)| names.contains(s)) {
            if taken {
                say(&format!(
                    "while the settings ask for {n}, {program} does not start until sudo \
                     industry workshop create has run, which gives it {t}"
                ));
            }
        } else {
            say(&format!(
                "while the settings ask for {n}, {program} does not start without it, and sudo \
                 industry workshop create stops with 78: set a new value with sudo industry \
                 secrets set {n}, or take what asks for it out of the settings, then run sudo \
                 industry workshop create"
            ));
        }
    }
}

/// The words for a host whose workshop has no container.
const NO_WORKSHOP: &str = "no workshop container here, so nothing was taken out of one";

/// The workshop's copies of `absent` taken away, names that `layer` did not
/// set when it was asked: an unset before this one took them out of the
/// layer and could not take the copies, or was an earlier release's, which
/// left them. It ends well only when a copy of every secret was found and is
/// gone. A name with none is the error it is anywhere, so a typo is not
/// taken for a removal. A name that a layer still sets keeps its copy, since
/// the workshop has it from there.
fn take_what_is_left<R: Runner>(
    r: &R,
    l: &Layout,
    alone: Option<&Alone>,
    layer: &str,
    absent: &[&str],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    use service_containers::workshop::{forget_copies, given, spellings};
    let copied = if workshop_reads(layer) {
        given(absent)
    } else {
        Vec::new()
    };
    let mut problems: Vec<String> = absent
        .iter()
        .filter(|n| !copied.contains(n))
        .map(|n| not_set(n, layer))
        .collect();
    let mut rest = Vec::new();
    let mut set = Vec::new();
    match still_given(r, l, layer, &all_spellings(&copied)) {
        Ok(still) => {
            set = still;
            let of = |n: &str| set.iter().find(|(s, _)| *s == n);
            problems.extend(copied.iter().filter_map(|n| of(n)).map(|(n, other)| {
                if other == layer {
                    return stays(n, layer);
                }
                format!(
                    "{}, but in {other}, and the next sudo industry workshop create gives the \
                     workshop that one: if it has to go too, run {}",
                    not_set(n, layer),
                    unset_command(n, other)
                )
            }));
            rest = copied.into_iter().filter(|n| of(n).is_none()).collect();
        }
        Err(e) => {
            problems.extend(copied.iter().map(|n| not_set(n, layer)));
            problems.push(format!(
                "the workshop's copies are left as they are, since it may have them from a layer: \
                 {e}"
            ));
        }
    }
    let take: Vec<&str> = all_spellings(&rest)
        .into_iter()
        .filter(|n| !set.iter().any(|(s, _)| s == n))
        .collect();
    if let Some(alone) = alone.filter(|_| !take.is_empty()) {
        match forget_copies(r, alone, &take, say) {
            Ok(done) => {
                for n in rest {
                    let twin = set.iter().find(|(s, _)| spellings(n).contains(s));
                    let kept = twin.map(|(t, of)| {
                        format!(
                            "{t} is set in {of}, and the next sudo industry workshop create \
                             gives the workshop that one: if it has to go too, run {}",
                            unset_command(t, of)
                        )
                    });
                    if spellings(n).iter().any(|s| done.found.contains(s)) {
                        say(&format!(
                            "{}: what an earlier unset left in the workshop is taken away now",
                            not_set(n, layer)
                        ));
                        match kept {
                            Some(kept) => say(&kept),
                            None => say_what_it_waits_for(&[n], &done.found, &[], &[], false, say),
                        }
                        continue;
                    }
                    let none = if done.here {
                        "the workshop's container holds no copy of it"
                    } else {
                        NO_WORKSHOP
                    };
                    let mut line = format!("{}, and {none}", not_set(n, layer));
                    if let Some(kept) = kept {
                        line.push_str(&format!("; {kept}"));
                    }
                    line.push_str(&if_removed_by_hand(n, &done));
                    problems.push(line);
                }
            }
            Err(e) => {
                problems.extend(rest.iter().map(|n| not_set(n, layer)));
                problems.push(held(r, l, layer, &e, &rest));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Remove line `n` of one layer, as [`unset`] removes a name: for a line that
/// [`list`] tells by its number. Only the number is said, and it alone is on
/// the command line, since the line's name may be a part of a value. Only a
/// line told by its number alone ([`unnamed`]) is taken: one that is refused
/// or may be a value with no name. Any other line is refused, so a number
/// read before the layer changed takes out no secret that has a name.
pub fn unset_line<R: Runner>(
    r: &R,
    l: &Layout,
    held: Option<&Alone>,
    factory: Option<&str>,
    n: usize,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let layer = unset_layer(factory)?;
    let own = taken(l, &layer, held)?;
    let alone = held.or(own.as_ref()).filter(|_| workshop_reads(&layer));
    let kept = change(r, l, &layer, None, say, |now| {
        let told = |(line, i): (&str, usize)| i == n && unnamed(line);
        if !now.split('\n').zip(1..).any(told) {
            return Err(format!(
                "line {n} of {layer} is not one that industry secrets list tells by its number"
            ));
        }
        let left = now
            .split_inclusive('\n')
            .zip(1..)
            .filter(|(_, i)| *i != n)
            .map(|(line, _)| line)
            .collect();
        Ok(Some(left))
    })?;
    let gone = format!("line {n}");
    taken_out(r, l, alone, &layer, kept, &[&gone], say)
}

/// The layer a removal is from, refused unless something reads it or 1.x did.
fn unset_layer(factory: Option<&str>) -> Result<String, String> {
    if let Some(f) = factory
        && f != UPGRADE_ONLY_LAYER
    {
        project_layer(f)?;
    }
    Ok(layer(factory))
}

/// What comes after a removal: `layer` no longer holds `gone`, and is `kept` as
/// it was before. Its readers are restarted once. When the workshop reads the
/// layer, its container then loses its copies of each secret that went, so none
/// is left there (tehas-app/tehas-industry#3162, tehas-app/tehas-industry#3202),
/// also when a reader did not restart: the error says all that went wrong.
fn taken_out<R: Runner>(
    r: &R,
    l: &Layout,
    alone: Option<&Alone>,
    layer: &str,
    kept: Option<String>,
    gone: &[&str],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    for g in gone {
        say(&format!("{g} removed from {layer}"));
    }
    handed::at_work(r, layer, say);
    let mut problems: Vec<String> = restart_readers(r, layer, say).err().into_iter().collect();
    if let Some(alone) = alone {
        problems.extend(take_copies(r, l, alone, layer, gone, say).err());
    }
    if !problems.is_empty() {
        return Err(kept_at(problems.join("\n"), layer, kept.as_deref()));
    }
    Ok(())
}

/// The workshop's copies of the secrets among `gone` taken away, which were
/// taken out of `layer`: a secret with two names
/// loses the copies under both. A word on each name that a layer still
/// gives the workshop.
fn take_copies<R: Runner>(
    r: &R,
    l: &Layout,
    alone: &Alone,
    layer: &str,
    gone: &[&str],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    use service_containers::workshop::{forget_copies, given, spellings};
    let given = given(gone);
    if given.is_empty() {
        return Ok(());
    }
    let every = all_spellings(&given);
    let done = forget_copies(r, alone, &every, say);
    match &done {
        Ok(done) if !done.here => say(NO_WORKSHOP),
        Ok(done) => {
            for n in &given {
                if !spellings(n).iter().any(|s| done.found.contains(s)) {
                    say(&format!(
                        "the workshop's container held no copy of {n}{}",
                        if_removed_by_hand(n, done)
                    ));
                }
            }
        }
        Err(_) => {}
    }
    match still_given(r, l, layer, &every) {
        Ok(still) => {
            let (found, left, here): (&[&str], &[&str], bool) = match &done {
                Ok(done) => (&done.found, &[], done.here),
                Err(e) => (&e.found, &e.left, true),
            };
            say_what_it_waits_for(&given, found, left, &still, here, say);
            for (n, of) in still {
                say(&format!(
                    "{n} is still set in {of}, and the next sudo industry workshop create gives \
                     it to the workshop again: if it has to go too, run {}",
                    unset_command(n, &of)
                ));
            }
        }
        Err(e) => say(&format!(
            "cannot tell whether a layer of the workshop still sets {}: {e}",
            every.join(" or ")
        )),
    }
    done.map(|_| ()).map_err(|e| held(r, l, layer, &e, &given))
}

/// Restart the running units that read `layer`, so they see it changed.
/// A unit that systemd refuses to start because it started too often in a
/// short time (its start limit) is cleared with `systemctl reset-failed`
/// and tried once more: otherwise it stays down until someone clears it.
/// The units it restarted.
pub(crate) fn restart_readers<R: Runner>(
    r: &R,
    layer: &str,
    say: &mut impl FnMut(&str),
) -> Result<Vec<&'static str>, String> {
    fn strs(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }
    let mut restarted = Vec::new();
    for unit in readers(layer) {
        let restart = || {
            let again = argv_owners::systemd_argv("try-restart", &[], unit);
            r.ask(again[0], &strs(&again[1..]))
                .map_err(|e| e.to_string())
        };
        let mut out = restart()?;
        if !out.ok() && start_limit_hit(&out) {
            say(&format!(
                "{unit} hit its start limit: systemctl reset-failed {unit}, then one more try"
            ));
            let clear = argv_owners::systemd_argv("reset-failed", &[], unit);
            let reset = r
                .ask(clear[0], &strs(&clear[1..]))
                .map_err(|e| e.to_string())?;
            if !reset.ok() {
                return Err(format!(
                    "{unit} did not restart: {}; systemctl reset-failed {unit}: {}",
                    out.failure(),
                    reset.failure()
                ));
            }
            out = restart()?;
        }
        if !out.ok() {
            // Before the first `init` the units are not there yet; init
            // starts them with the layer as it stands
            // (tehas-app/tehas-industry#3111).
            if not_installed(r, unit) {
                say(&format!(
                    "{unit} is not installed yet: sudo industry init starts it with the secrets as they are"
                ));
                continue;
            }
            return Err(format!("{unit} did not restart: {}", out.failure()));
        }
        say(&format!("{unit} restarted"));
        restarted.push(*unit);
    }
    Ok(restarted)
}

/// Whether systemd has no unit file of `unit`, by its load state. A
/// question that cannot be answered is no such word, so a failed restart
/// stays an error.
fn not_installed<R: Runner>(r: &R, unit: &str) -> bool {
    let show = argv_owners::systemd_argv("show", &["--property=LoadState", "--value"], unit);
    let args: Vec<String> = show[1..].iter().map(|s| (*s).to_owned()).collect();
    r.ask(show[0], &args)
        .is_ok_and(|o| o.ok() && String::from_utf8_lossy(&o.stdout).trim() == "not-found")
}

/// Whether a failed `systemctl` said the unit hit its start limit. systemctl
/// says so in words only: "start of the service was attempted too often",
/// or "start-limit-hit" from the unit's result.
fn start_limit_hit(out: &provision::Output) -> bool {
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), out.stderr);
    text.contains("attempted too often") || text.contains("start-limit-hit")
}

/// A new key for person `name` of `developers` (spec
/// `2026-11-02-developer-callers.md`, "Keys"), stored in the shared layer,
/// which restarts the gateway. The key alone goes to `out`, for the person
/// to put in their tool; it is never on a command line. What it opens goes
/// to `say` after it, with `suffix` the answer `names` the host was set up
/// with. A name the settings do not have gets nothing, so no key is made
/// that no caller uses. Once the key is stored, what goes wrong says that
/// nobody saw it.
pub fn developer_key<R: Runner>(
    r: &R,
    l: &Layout,
    developers: &std::collections::BTreeMap<String, settings::Developer>,
    name: &str,
    suffix: Result<Option<&str>, &str>,
    out: &mut impl std::io::Write,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let Some(person) = developers.get(name) else {
        return Err(format!(
            "{name:?} is not a developer of industry.toml; add it in a pull request first"
        ));
    };
    let key = super::settings_phase::new_key()?;
    let layer = layer(None);
    let kept = store(r, l, &layer, &settings::developer_key_env(name), &key, say)?;
    let unseen = |why: String| {
        format!(
            "{why}. A new key for {name} was made, is stored and was not shown; running this \
             again makes another"
        )
    };
    restart_readers(r, &layer, say).map_err(|e| unseen(kept_at(e, &layer, kept.as_deref())))?;
    writeln!(out, "{key}")
        .and_then(|()| out.flush())
        .map_err(|e| unseen(format!("the key could not be printed: {e}")))?;
    key_opens(person, suffix, say);
    Ok(())
}

/// How the line to copy in [`developer_key`]'s words begins: it is shown
/// whole, with nothing before it.
pub const TO_COPY: &str = "(read -rs KEY && ";

/// What the key of `person` opens: their pool's base address, as a tool
/// wants it, and how to list its models: one line to copy whole, for bash or
/// zsh. The key is read there without an echo, into a variable of a subshell
/// that ends with the line, and goes to `curl` on standard input, so it is in
/// no line here, on no command line and not in the shell afterwards.
fn key_opens(
    person: &settings::Developer,
    suffix: Result<Option<&str>, &str>,
    say: &mut impl FnMut(&str),
) {
    let pool = &person.pool;
    match suffix {
        Ok(Some(suffix)) => {
            let base = format!("http://{}.{suffix}/{pool}/v1", settings::GATEWAY_NAME);
            say(&format!("base address for the pool {pool}: {base}"));
            say(
                "to list its models, run the next line by itself in bash or zsh. It waits and \
                 shows nothing: paste the key then, and press Enter",
            );
            say(&format!(
                "{TO_COPY}printf 'Authorization: Bearer %s' \"$KEY\" | curl -sS -H @- {base}/models)"
            ));
        }
        Ok(None) => say(&format!(
            "the key is for the pool {pool}. The gateway has no name on the network, so there \
             is no address for it. To give it one, set `names` in /etc/industry/init.toml, or \
             in the file of --preseed, and run sudo industry init"
        )),
        Err(e) => say(&format!(
            "the key is for the pool {pool}. Its address is not known, as init's answers do \
             not read: {e}"
        )),
    }
}

/// `systemd-run`'s arguments for a factory command as the industry user,
/// with the shared layer and the factory's own. `rest` is the command after
/// `factory`, its project second.
pub fn elevate(l: &Layout, settings: &Path, rest: &[String]) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        &format!("--uid={USER}"),
        "-p",
        "SupplementaryGroups=incus-admin",
        "-p",
        &format!("LoadCredentialEncrypted={}", layer(None)),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if let Some(project) = rest.get(1) {
        a.push("-p".to_owned());
        a.push(format!("LoadCredentialEncrypted={}", layer(Some(project))));
    }
    a.push("--".to_owned());
    let mut command = vec![
        l.bin().join("industry").display().to_string(),
        "factory".to_owned(),
    ];
    command.extend_from_slice(rest);
    command.push("--repo".to_owned());
    command.push(settings.display().to_string());
    a.extend(supervised(&command));
    a
}

/// `systemd-run`'s arguments for `workshop create` as root, with the shared
/// layer and, when the host has one, millwright's: the workshop shares
/// millwright's gateway key. Root, not industry: it writes the gate's
/// sudoers rule and the gate user's key, which only root may change.
/// industry is in incus-admin, root on the host, so this gives nothing
/// away.
pub fn elevate_workshop(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, &["workshop", "create"])
}

/// `systemd-run`'s arguments for `annex apply`, with the annex `name` the
/// person gave or none, as `workshop create`'s: Obeya shares millwright's
/// gateway key, and it writes Caddy's names, which are root's.
pub fn elevate_annex(
    l: &Layout,
    settings: &Path,
    millwright_layer: bool,
    name: Option<&str>,
) -> Vec<String> {
    let mut words = vec!["annex", "apply"];
    words.extend(name);
    elevate_root(l, settings, millwright_layer, &words)
}

fn elevate_root(
    l: &Layout,
    settings: &Path,
    millwright_layer: bool,
    command: &[&str],
) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        "--uid=root",
        "-p",
        &format!("LoadCredentialEncrypted={}", layer(None)),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if millwright_layer {
        a.push("-p".to_owned());
        a.push(format!(
            "LoadCredentialEncrypted={}",
            layer(Some(settings::MILLWRIGHT))
        ));
    }
    a.push("--".to_owned());
    let mut inner = vec![l.bin().join("industry").display().to_string()];
    inner.extend(command.iter().map(|w| (*w).to_owned()));
    inner.push("--repo".to_owned());
    inner.push(settings.display().to_string());
    a.extend(supervised(&inner));
    a
}

/// The exit code an elevated run reports when a termination signal ends
/// it. No industry command exits with it: they use 0, 1, 3 and the codes
/// of sysexits.
const STOPPED: i32 = 143;

/// The words the elevated unit runs its command under, for `sh -c`: the
/// script, then its name, then the command. systemd counts a process ended
/// by SIGHUP, SIGINT, SIGTERM or SIGPIPE as a clean end, and `systemd-run
/// --wait` reports that as exit 0: an upgrade stopped by a stop signal
/// read as success with the factory drained (#2942). The supervisor keeps
/// the command as its own child, so a stop signal ends it by its trap,
/// which reports [`STOPPED`] instead of systemd's clean end; a signal that
/// ends only the command leaves 128 plus the signal number, which the
/// script folds to [`STOPPED`] too. A command that ends on its own is
/// reported exactly as before, its code and its bytes untouched.
fn supervisor() -> String {
    format!(
        "trap 'exit {STOPPED}' HUP INT PIPE TERM\n\"$@\"\nrc=$?\n\
         [ $rc -ge 129 ] && [ $rc -le 191 ] && rc={STOPPED}\nexit $rc\n"
    )
}

/// The unit's command words: the supervisor, its name for the shell's own
/// messages, and the command it guards.
fn supervised(command: &[String]) -> Vec<String> {
    let mut a = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        supervisor(),
        "industry-elevated".to_owned(),
    ];
    a.extend_from_slice(command);
    a
}

/// How an elevated run ended, read from the exit code its `systemd-run
/// --wait` client exited with.
pub enum End {
    /// The run ended on its own with this code; 0 is the done one.
    Code(i32),
    /// A termination signal ended the run: the unit's command, or the
    /// waiting client itself. The machine is not at its end state.
    Stopped,
}

/// Read the end of an elevated run out of the exit code its client gave,
/// the code of [`std::process::ExitStatus::code`]: None when a signal ended
/// that client itself, which is one way a stopped run reports.
pub fn end(code: Option<i32>) -> End {
    match code {
        None => End::Stopped,
        Some(STOPPED) => End::Stopped,
        Some(code) => End::Code(code),
    }
}

/// The unit a factory command runs in, alone its own: `rest` as [`elevate`]
/// has it, and `pid` of the command that waits for it.
pub fn factory_unit(rest: &[String], pid: u32) -> String {
    let mut words = rest[..rest.len().min(2)].join("-");
    words.retain(|c| c.is_ascii_alphanumeric() || c == '-');
    format!("industry-factory-{words}-{pid}.service")
}

/// What to say when a factory command on the elevated line was stopped:
/// the same command run again finishes the work. A create or an upgrade said
/// itself what it left, a drained factory too (#2942); any other command
/// hears no signal and is [`cut_factory`]. `rest` is what [`elevate`] was
/// given.
pub fn stopped_factory(rest: &[String]) -> String {
    if let Some(cut) = cut_factory(rest) {
        return format!("the run was stopped by a signal before its end: {cut}");
    }
    format!(
        "the run was stopped by a signal before its end; its lines above say how far it came, what it put back and whether the factory stands drained. Go on with what the last of them names; where it names nothing, run sudo industry factory {} again",
        rest.join(" ")
    )
}

/// What an end by a signal leaves of the command `rest`: none for a create or
/// an upgrade, which end in order.
fn cut_factory(rest: &[String]) -> Option<String> {
    let word = |n: usize| rest.get(n).map_or("", String::as_str);
    let drained = match word(0) {
        "create" | "upgrade" => return None,
        "drain" => format!(
            " The factory may stand drained: sudo industry factory undrain {} lets it go on.",
            word(1)
        ),
        // A stop starts only on a factory that is drained.
        "stop" => format!(
            " The factory is still drained and its machine may be stopped: sudo industry factory start {0}, then sudo industry factory undrain {0}, lets it go on.",
            word(1)
        ),
        _ => String::new(),
    };
    Some(format!(
        "it was cut where it stood; nothing was put back.{drained} sudo industry factory {} run again goes on, or says what to put right first",
        rest.join(" ")
    ))
}

/// The command that ends `unit`, that one alone, and returns once it has ended.
pub fn stop_unit(unit: &str) -> std::process::Command {
    let words = argv_owners::systemd_argv("stop", &[], unit);
    let mut stop = std::process::Command::new(words[0]);
    stop.args(&words[1..]);
    stop
}

/// What to say when the work did not end in the time it had for it.
pub fn killed_factory(rest: &[String]) -> String {
    if let Some(cut) = cut_factory(rest) {
        return format!("the run was asked to end but did not end in order: {cut}");
    }
    format!(
        "the run was asked to end but did not end in order: what it had begun may not be put back, an upgrade's factory may stand drained and its timers may be off. Run sudo industry factory {} again: it goes on, or says what to put right first",
        rest.join(" ")
    )
}

/// The same for a host command run as root on the elevated line: `command`
/// names it as the person runs it, without `sudo`.
pub fn stopped_host(command: &str) -> String {
    format!("the run was stopped by a termination signal: run sudo industry {command} again")
}
