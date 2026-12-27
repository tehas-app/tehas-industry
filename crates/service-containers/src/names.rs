//! The factories' names on the tailnet, with the answer `names`. The
//! tailnet sends every name under the suffix to the bridge's dnsmasq (a
//! split-DNS rule, the machine's own), which answers each with the bridge's
//! address, and Caddy there picks the factory by the name's second label
//! from the right: `<project>.<suffix>` is the dashboard on the factory's
//! port 8080, any name under it the edge router on 8081, which picks the
//! preview by its first label. A new factory needs nothing here. Plain
//! HTTP: no authority signs a name under a made-up suffix, and the tailnet
//! is the login. Caddy binds the bridge's address only.
//!
//! With `[workshop]` (spec `2026-10-29-millwright-chat.md`, "The name"),
//! `chat.<suffix>` and `industry.<suffix>` go to the workshop's container on
//! `[workshop] listen`'s port, and each factory named in `[workshop]` gets a site of
//! its own that sends `/mcp` to the factory's MCP server on 8082 (tehas
//! `host/docs/mcp-server.md`, "Switching it on", step 4), `/host/*` to the
//! workshop (spec `2026-11-08-host-bridge.md`: the host bridge, a
//! terminal's routes and the ticket link on to the host site, with no
//! session) and the rest to its dashboard.
//! Caddy takes an exact name over a wildcard, which is why the settings
//! refuse a factory called `chat` or `industry`.
//!
//! With `[workshop] url`, each factory of `[workshop]` also gets a host
//! site, `<factory>-host.<suffix>`, that goes to the workshop whole,
//! behind the same door: its ticket pages and their session, on a site apart
//! from the factory's and the previews under it (spec
//! `2026-11-08-host-bridge.md`, "The host site"). The factory site keeps
//! `/host/*`, where the workshop answers the bridge and a terminal, and
//! sends a ticket link on to the host site. The settings refuse a host site with a factory's
//! name, so no exact name here takes a factory's.
//!
//! With `[workshop]` the workshop's site, each factory site's `/host/*`, and
//! the factories' pages and previews refuse a client on the bridge: there a
//! program reads a factory's `/mcp` and `GET /health` alone. The rule, its one exception and its limits
//! are written once in `deploy/README.md`, "The door". Only these tailnet
//! names route `/host/*` to the workshop: a public proxy points at a
//! factory's port 8080, where tehas answers 404 under `/host/`.
//!
//! With a `[[developer]]` (spec `2026-11-02-developer-callers.md`, "On the
//! tailnet"), `gateway.<suffix>` goes to the gateway's own `[gateway] listen`
//! on the bridge, so people on the tailnet reach it by name. Every call there
//! needs a key, as it does from a factory.
//!
//! With `[annex.obeya]` (tehas-obeya's spec `2026-11-18-obeya.md`),
//! `obeya.<suffix>` goes to its own container on `[annex.obeya] listen`'s
//! port. Obeya reaches the workshop through Caddy, as the landing site: the
//! workshop's site lets Obeya's one fixed address in on `/annex/obeya/*`
//! alone, and every other site answers that address with 403.
//!
//! An annex the settings register and industry runs (#3224) gets the same
//! three: its site `<annex>.<suffix>`, its guard on every other site, and
//! its way to the workshop on `/annex/<annex>/*`. The way is written only when
//! the annex's container is found at its address, isolated, pinned and
//! filtered there ([`stands`]), and that is asked each time the names are
//! written.
//!
//! With an annex the settings register with a release (#2528), its view
//! site, `<annex>-view.<suffix>`, goes to the workshop whole, behind the
//! same door as a host site: the workshop serves the annex's embedded
//! plugin files there, read only, from the copy industry vouched for. The
//! settings refuse a factory of that name.
//!
//! Each site that goes to the workshop tells it the address the request came
//! from, in a header Caddy writes itself (`settings::bridge::CALLER_HEADER`):
//! the workshop's sign-ins keep a share for each address.
//!
//! Every site but the gateway's sends pages, scripts, styles and JSON
//! compressed to a client that asks for it; a stream goes out as it is.
//! The gateway's answers are for a factory's harness, not a browser.

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use crate::gone;
use crate::machine;
use crate::service;
use crate::workshop::{
    Alone, CONTAINER, SECRETS, SERVED_BY, ServedBy, Stop, has_container, host_put,
};
use files::{Held, Lock, Locked};
use provision::create::{Runner, Step, run_steps};
use provision::layout::{Layout, Loaded, mode_to_open, open_to};
use provision::{Machines, Service, Target};
use settings::Settings;
use settings::bridge::{ANNEXES_PORT, CALLER_HEADER, CALLER_WORD};
use settings::view::Sites;
use settings::view::annex::{Spec, registered};
use sha2::{Digest, Sha256};

/// The MCP server's port on a factory's machine.
const MCP_PORT: u16 = 8082;

/// The body of the refusal: for a human at a terminal with `curl`, nothing
/// matches on it.
pub const REFUSED: &str = "refused";

/// The workshop's site refuses a client on the bridge's network, other than `ip`
/// itself: a factory, a cycle's container or the workshop's container are on
/// the bridge, and a tailnet client is not (spec
/// `2026-11-01-chat-messages.md`, "The door"; the rule and its limits are in
/// `deploy/README.md`).
///
/// `ip` and `prefix` are the pair `settings::bridge::bridge` reports, so the
/// refused network is the one the bridge is actually built with. Passing any
/// other pair writes a door that refuses the wrong addresses: `settings_phase`
/// checks the bridge is at `{ip}/{prefix}` before `init` gets here.
/// `pad` is the site's indentation, the 4 `proxy` uses.
///
/// `programs` are the exceptions besides `ip`: each a program's fixed
/// address, and only for its own paths, the routes it calls with its key:
/// Obeya's on `/annex/obeya/...`. A regular expression, as Caddy's `path`
/// matcher ignores case and would let `/ANNEX/OBEYA/` through too. Caddy
/// matches the cleaned path, so `/annex/obeya/../x` is `/x` and refused.
/// `marked` puts [`PROXY_STATUS`] on its 403.
fn refuse_bridge(
    ip: Ipv4Addr,
    prefix: u8,
    programs: &[(Ipv4Addr, String)],
    pad: usize,
    marked: bool,
) -> String {
    let p = " ".repeat(pad);
    // The network is the address masked by the prefix, whatever the prefix,
    // so the door covers exactly the bridge's addresses.
    let mask = !u32::MAX.checked_shr(u32::from(prefix)).unwrap_or(0);
    let net = Ipv4Addr::from(u32::from(ip) & mask);
    let exceptions: String = programs
        .iter()
        .map(|(a, paths)| {
            format!(
                "{p}    not {{\n{p}        remote_ip {a}\n{p}        path_regexp {paths}\n{p}    }}\n"
            )
        })
        .collect();
    let line = mark("denied", pad, marked);
    format!(
        "{p}@denied {{\n{p}    remote_ip {net}/{prefix}\n{p}    not remote_ip {ip}\n{exceptions}{p}}}\n\
         {line}{p}respond @denied \"{REFUSED}\" 403\n"
    )
}

/// What of the workshop's the annex `name` calls, its own door (#2263), as
/// Caddy's `path_regexp`, which is case-sensitive.
fn door_paths(name: &str) -> String {
    format!("^/annex/{name}/")
}

/// The paths a sender of the workshop asks, its messages and their answers, as
/// Caddy's `path_regexp`.
const SENDERS_PATHS: &str = "^/api/[^/]+/messages(/[^/]+)?$";

/// What stands under the annexes' address and is no annex's: in any case of
/// letters, as nobody else is to be asked with an annex's key.
const NO_DOOR: &str = "(?i)^/annex(/|$)";

/// What the Caddyfile goes by where the Interface's program has the people's
/// address.
pub struct Split<'a> {
    /// The annexes the settings register, those that run elsewhere too: each
    /// has its way to the workshop's own port for them.
    pub registered: &'a [&'a str],
    /// What stands behind `industry.` in `[workshop] url`.
    pub suffix: Option<&'a str>,
}

/// The line by which a site under `domain` is asked for under `suffix`, where
/// they are two: at the annexes' port the workshop knows its sites by the
/// whole name of `[workshop] url`. The first label stays, so it is the same site.
fn renamed(domain: &str, suffix: Option<&str>) -> Option<String> {
    let suffix = suffix.filter(|suffix| !suffix.eq_ignore_ascii_case(domain))?;
    Some(format!(
        "header_up Host (?i)[.]{}(:[0-9]+)?$ .{suffix}",
        domain.replace('.', "[.]")
    ))
}

/// The site of the workshop where the Interface's program has the people's
/// address: each annex of `annexes`, by the same paths as its way in, and the
/// senders go by `keyed`, the way to [`ANNEXES_PORT`], and everything else by
/// `people`, the way to the program's port. Caddy runs a `handle` before a `respond` that stands
/// beside it, so each has the refusal `shut` inside. Nothing of `/annex/` that is no annex's goes anywhere.
fn split_site(annexes: &[&str], shut: &str, keyed: &str, people: &str) -> String {
    let doors = annexes.iter().map(|name| (*name, door_paths(name)));
    let ways = doors
        .map(|(name, paths)| (format!("door_{name}"), paths))
        .chain([("senders".to_owned(), SENDERS_PATHS.to_owned())]);
    let mut out: String = ways
        .map(|(name, paths)| {
            format!("    @{name} path_regexp {paths}\n    handle @{name} {{\n{shut}{keyed}    }}\n")
        })
        .collect();
    out.push_str(&format!(
        "    @no_door path_regexp {NO_DOOR}\n    handle @no_door {{\n{shut}        respond 404\n    }}\n\
         \x20   handle {{\n{shut}{people}    }}\n"
    ));
    out
}

/// The header (RFC 9209) by which an annex tells a 403 of the proxy's own
/// from one of the site it asked (#3346). Every `reverse_proxy` takes it out
/// of the header of a final answer from behind. Caddy lets a trailer of that
/// name through, and where answers are compressed puts it in the header of
/// one without a body (seen on 2.6.2). So a site behind can still claim it.
/// That fools no annex, as all it gets through to is its own site and the
/// workshop, which sends none: the contract promises that much and no more.
///
/// The file has neither before the settings give an annex a release, so a
/// host without one keeps its file. Obeya's guard says nothing of itself: its
/// line stays as the released ones write it.
const PROXY_STATUS: &str = "Proxy-Status";

/// What [`PROXY_STATUS`] says: the proxy itself refused the request.
const PROXY_REFUSED: &str = "\"industry; error=http_request_denied\"";

/// The line that marks the 403 of `matcher`, when it is `marked`.
fn mark(matcher: &str, pad: usize, marked: bool) -> String {
    match marked {
        true => format!(
            "{}header @{matcher} {PROXY_STATUS} {PROXY_REFUSED}\n",
            " ".repeat(pad)
        ),
        false => String::new(),
    }
}

/// The line of a `reverse_proxy` that takes the mark out of what comes from
/// behind, when refusals are `marked`.
fn unmark(pad: usize, marked: bool) -> String {
    match marked {
        true => format!("{}header_down -{PROXY_STATUS}\n", " ".repeat(pad)),
        false => String::new(),
    }
}

/// The snippet that compresses a site's answers.
const COMPRESS: &str = "compress";

/// Pages, scripts, styles and JSON go out compressed to a client that asks.
/// The types are named rather than Caddy's default list, whose `text/*`
/// takes in `text/event-stream`: a stream's events go out as they come, never
/// through an encoder.
const COMPRESS_TYPES: [&str; 6] = [
    "text/html*",
    "text/css*",
    "text/javascript*",
    "application/javascript*",
    "application/json*",
    "image/svg+xml*",
];

fn compress_snippet() -> String {
    let types: String = COMPRESS_TYPES
        .iter()
        .map(|t| format!("            header Content-Type {t}\n"))
        .collect();
    format!(
        "({COMPRESS}) {{\n    encode zstd gzip {{\n        match {{\n{types}        }}\n    }}\n}}\n\n"
    )
}

/// An annex at the proxy: its site, its guard and its way to the workshop.
struct Door<'a> {
    name: &'a str,
    address: Ipv4Addr,
    /// Where it listens in its container.
    port: u16,
    /// Whether the workshop's site lets its address in on its own paths.
    open: bool,
    /// Whether its guard's 403 has [`PROXY_STATUS`].
    marked: bool,
}

impl Door<'_> {
    /// The snippet that shuts a site to the annex.
    fn guard(&self) -> String {
        format!("not_the_{}", self.name)
    }
}

/// What the names need of an annex the settings register and industry runs:
/// one with a release and a slot (#3224).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annex {
    pub spec: Spec,
    /// The address its slot stands for on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[annex.<name>] listen`, in its container.
    pub port: u16,
}

impl Annex {
    /// Those of the settings `s` on the bridge at `bridge`, in the
    /// registry's order. Obeya is not among them: [`Sites`] has it. Nor is an
    /// entry without a release, which runs elsewhere: the load refuses it a
    /// slot, and refuses a release without a `listen`.
    pub fn of(s: &Settings, bridge: Ipv4Addr) -> Vec<Self> {
        s.registry
            .iter()
            .filter_map(|spec| {
                let a = registered(s, spec.name)?;
                Some(Self {
                    spec: *spec,
                    address: slot_address(bridge, a.slot?),
                    port: a.listen?.port(),
                })
            })
            .collect()
    }
}

/// The address `[annex.<name>] slot` stands for on the bridge at `bridge`:
/// slot 1's is the one below Obeya's, and each slot after it the next one
/// down, the bridge's own left out. The number alone decides it, so an
/// annex's address stays when another annex comes or goes (#3224).
fn slot_address(bridge: Ipv4Addr, slot: u8) -> Ipv4Addr {
    let obeya = u32::from(settings::bridge::obeya_address(bridge));
    let at = obeya - u32::from(slot);
    let passed = (at..obeya).contains(&u32::from(bridge));
    Ipv4Addr::from(at - u32::from(passed))
}

/// A `reverse_proxy` to `machine` (a Caddy placeholder or a name) on
/// `port`, found by the bridge's dnsmasq, indented by `pad` spaces.
fn proxy(machine: &str, port: u16, ip: Ipv4Addr, pad: usize, marked: bool) -> String {
    proxy_with(machine, port, ip, pad, marked, &[])
}

/// [`proxy`] with `extra` lines inside it.
fn proxy_with(
    machine: &str,
    port: u16,
    ip: Ipv4Addr,
    pad: usize,
    marked: bool,
    extra: &[String],
) -> String {
    let p = " ".repeat(pad);
    let extra: String = extra.iter().map(|l| format!("{p}    {l}\n")).collect();
    let line = unmark(pad + 4, marked);
    format!(
        "{p}reverse_proxy {{\n{p}    dynamic a {{\n{p}        name {machine}.incus\n{p}        \
         port {port}\n{p}        resolvers {ip}:53\n{p}    }}\n{extra}{line}{p}}}\n"
    )
}

/// The Caddyfile of `sites`, with no annex but Obeya. Only tests call this: a
/// host's file comes from [`write`].
pub fn caddyfile_of(domain: &str, ip: Ipv4Addr, prefix: u8, sites: &Sites) -> String {
    caddyfile_with(domain, ip, prefix, sites, &[])
}

/// [`proxy_with`] to the people's address, where the workshop or the Interface's
/// program answers. It is told the address the request came from, and the word
/// it knows Caddy by: the same lines whoever answers there, so a run that gives
/// the address to the other changes nothing of this. `header_up` sets each
/// header over any the caller sent. The word stands in a file of its own, as
/// everyone on the host may read the Caddyfile.
fn to_people(port: u16, ip: Ipv4Addr, pad: usize, marked: bool) -> String {
    let told = format!("header_up {CALLER_HEADER} {{remote_host}}");
    proxy_with(
        CONTAINER,
        port,
        ip,
        pad,
        marked,
        &[told, format!("import {WORD_FILE}")],
    )
}

/// The line that takes `header` off a request, whoever wrote it there.
fn taken_off(header: &str) -> String {
    format!("header_up -{header}")
}

/// [`proxy_with`] to the port of the annexes and the senders, with the line that
/// names the site as the workshop knows it, where one is needed. Nobody signs
/// in there, so it goes without the headers of [`to_people`].
fn to_annexes(ip: Ipv4Addr, pad: usize, marked: bool, renamed: Option<String>) -> String {
    let off = [CALLER_HEADER, CALLER_WORD].map(taken_off);
    let lines: Vec<String> = off.into_iter().chain(renamed).collect();
    proxy_with(CONTAINER, ANNEXES_PORT, ip, pad, marked, &lines)
}

/// The file beside the Caddyfile that sends [`CALLER_WORD`]: root's, and
/// read through Caddy's group.
const WORD_FILE: &str = "industry-workshop.word";

/// The first line of [`WORD_FILE`] where no Caddy ever sent its word without
/// [`log`]. It stands in the one file with the word, so a release that knows
/// nothing of it takes it away as it writes the word its own way, and the next
/// one that does makes a new word.
const NEVER_LOGGED: &str = "# Caddy's log leaves this word out.\n";

/// Caddy's log without a header of a request or an answer, and with no address
/// behind the host: [`LEFT_OUT`]. `wrap json` is what Caddy writes to the
/// journal without this.
fn log() -> String {
    let fields: String = LEFT_OUT
        .iter()
        .map(|line| format!("                {line}\n"))
        .collect();
    format!(
        "    log {{
        format filter {{
            wrap json
            fields {{
{fields}            }}
        }}
    }}
"
    )
}

/// The lines of a log's filter, each for a whole field, so that none has to
/// know a header's name. The two of `request` are in the line of a failed call.
/// At the level `debug` a rewrite says its `uri` beside it, and the proxy the
/// `headers` of an answer. A `log` of a site has them as `resp_headers`.
const LEFT_OUT: [&str; 5] = [
    "request>headers delete",
    "request>uri delete",
    "uri delete",
    "headers delete",
    "resp_headers delete",
];

/// The line that leaves out [`CALLER_WORD`] and no other header. Caddy names a
/// header there with a capital after each `-`.
fn leaves_out_the_word() -> String {
    let parts = CALLER_WORD.split('-').map(|part| {
        let (first, rest) = part.split_at(1);
        first.to_ascii_uppercase() + rest
    });
    let name = parts.collect::<Vec<_>>().join("-");
    format!("request>headers>{name} delete")
}

/// The word that [`caller_word`] chose, for Caddy and the workshop.
pub(crate) struct CallerWord {
    pub(crate) word: String,
    /// The workshop's container does not hold it, so it is to be given it.
    pub(crate) lacks: bool,
    /// Whether [`KEY_MARK`] is in [`WORD_FILE`].
    pub(crate) key_marked: bool,
    /// What [`WORD_FILE`] is to hold, where it holds something else.
    file: Option<String>,
}

/// What [`WORD_FILE`] holds.
#[derive(Clone)]
struct Written {
    word: String,
    /// It has [`NEVER_LOGGED`].
    clean: bool,
    /// It has [`KEY_MARK`].
    key_marked: bool,
}

impl Written {
    fn text(&self) -> String {
        let line = |there, line| if there { line } else { "" };
        format!(
            "{}{}header_up {CALLER_WORD} {}\n",
            line(self.clean, NEVER_LOGGED),
            line(self.key_marked, KEY_MARK),
            self.word
        )
    }
}

/// What the `text` of [`WORD_FILE`] says. None where industry did not write it
/// so.
fn word_in(text: &str) -> Option<Written> {
    let without = |text, line| match str::strip_prefix(text, line) {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let (rest, clean) = without(text, NEVER_LOGGED);
    let (rest, key_marked) = without(rest, KEY_MARK);
    let word = rest.strip_prefix(&format!("header_up {CALLER_WORD} "))?;
    good_word(word.trim_end()).map(|word| Written {
        word,
        clean,
        key_marked,
    })
}

/// The second line of [`WORD_FILE`] once Obeya's key was made anew: after Caddy
/// has started with its files of now, and the workshop with the key
/// ([`mark_the_key`]). It is not of the word, which stays where this mark is
/// not there, and each run that writes the word again keeps it. A release that
/// knows nothing of it takes it away.
const KEY_MARK: &str = "# Obeya's key: made anew by 2.3.\n";

/// Whether [`KEY_MARK`] is there. None on a host without `names`, where no key
/// is made anew.
pub(crate) fn has_key_mark(l: &Layout) -> Option<bool> {
    provision::layout::load(l).ok().flatten()?.names?;
    let text = std::fs::read_to_string(word_file(l)).unwrap_or_default();
    Some(word_in(&text).is_some_and(|w| w.key_marked))
}

/// Writes [`KEY_MARK`], for a caller that saw the workshop start with the key
/// of now, or on a host where that is the first. Refused unless Caddy is on
/// record as started with the files that stand there, and those are of now. The
/// record is of the word and not of this mark, so it stays right.
pub(crate) fn mark_the_key<R: Runner>(
    r: &R,
    l: &Layout,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let _alone = alone(l, WAIT, say)?;
    let path = word_file(l);
    let at = path.display().to_string();
    let had = std::fs::read_to_string(&path).map_err(|e| format!("{at}: {e}"))?;
    let had = word_in(&had).filter(|w| w.clean);
    let had = had.ok_or_else(|| format!("{at} is not as this release writes it"))?;
    if had.key_marked {
        return Ok(());
    }
    let names = caddyfile(l);
    let dropin = std::fs::read_to_string(dropin(l)).unwrap_or_default();
    let with = started_with(&names, &dropin, &had.word);
    let started = std::fs::read_to_string(l.caddy_started()).is_ok_and(|had| had == with);
    if !started || a_log_has_more(&names) {
        return Err("Caddy is not on record as started with the files it has now".to_owned());
    }
    let text = Written {
        key_marked: true,
        ..had
    }
    .text();
    let what = "Caddy: the mark on Obeya's key";
    let put = host_put(what, &at, "root:caddy", "0640", text);
    run_steps(r, &[put], say)
}

/// The word in Caddy's file or the workshop's, where it is one as industry
/// makes them: [`settings::secrets::random_id`]'s.
fn good_word(word: &str) -> Option<String> {
    let whole = word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit());
    whole.then(|| word.to_owned())
}

/// What `doctor` says where Caddy and the workshop do not go by one word
/// ([`CALLER_WORD`]), or by one that a log may have, without the word. None
/// where all is well and on a host without `names`. Without a workshop, or where
/// its container does not run, only Caddy's log is looked at.
///
/// The files are compared, and what Caddy and the workshop are recorded to
/// have started with. Neither can be asked what it goes by.
pub fn word_off<R: Runner>(r: &R, l: &Layout, s: &Settings) -> Option<String> {
    provision::layout::load(l).ok().flatten()?.names?;
    let caddys = l.root.join("etc/caddy/Caddyfile");
    let at_all = "the headers of requests and answers and the address behind the host";
    let logs = |by: &str| {
        a_log_has_more(&caddyfile(l)).then(|| {
            let at = caddys.display();
            format!(
                "{at} has a log that does not leave out all of {at_all}. This puts it right: {by}"
            )
        })
    };
    if s.workshop.is_none() {
        return logs("sudo industry init");
    }
    if !crate::workshop_runs(r) {
        return logs(CREATES);
    }
    let path = word_file(l);
    let at = path.display();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Some(format!("{at} cannot be read: {e}")),
    };
    let on = provision::Service::Workshop;
    let theirs = match crate::machine::read(r, on, &format!("{SECRETS}/{CALLER_WORD}")) {
        Ok(theirs) => theirs,
        Err(e) => {
            return Some(format!(
                "the workshop does not say which word it knows Caddy by: {e}"
            ));
        }
    };
    let says = |what: String| Some(format!("{what}. This puts it right: {CREATES}"));
    let as_one = "all who come through Caddy count as one and share one part of the places, and \
                  a site answers by the names of [workshop] url alone";
    if !sends_the_word(l) {
        return says(format!(
            "{} does not have Caddy send the workshop's word. With a Caddy that started with it \
             so, {as_one}",
            caddys.display()
        ));
    }
    let Some(text) = text else {
        return says(format!(
            "{at} is not there. A Caddy that runs goes on with the word it has, but it does not \
             start again without that file, and then nobody gets an answer through it"
        ));
    };
    let ours = word_in(&text);
    let (word, clean) = match (ours, theirs.map(|w| good_word(&w))) {
        (Some(ours), Some(Some(theirs))) if ours.word == theirs => (ours.word, ours.clean),
        (Some(_), Some(Some(_))) => {
            return says(format!(
                "Caddy and the workshop have two words. So {as_one}"
            ));
        }
        (Some(_), Some(None)) => {
            return says(format!(
                "the workshop's word for Caddy is not one as industry makes them. So {as_one}"
            ));
        }
        (Some(_), None) => {
            return says(
                "the workshop has no word to know Caddy by. So nobody has a part of the places of \
                 their own, only the bound for all holds, and a site answers by the names of \
                 [workshop] url alone"
                    .to_owned(),
            );
        }
        (None, _) => return says(format!("{at} is not as industry wrote it")),
    };
    let text = caddyfile(l);
    if !clean {
        return Some(format!(
            "Caddy and the workshop go by a word that is to be made new. This does it: {CREATES}"
        ));
    }
    if a_log_has_the_word(&text) {
        return Some(format!(
            "{} has a log that does not leave out {at_all}, and with them the word by which the \
             workshop knows Caddy. This writes the file as industry wants it, with a new word, \
             and signs everybody out: sudo rm {at} && {CREATES}",
            caddys.display()
        ));
    }
    if let Some(why) = logs(CREATES) {
        return Some(why);
    }
    let dropin = std::fs::read_to_string(dropin(l)).unwrap_or_default();
    let with = started_with(&text, &dropin, &word);
    if !std::fs::read_to_string(l.caddy_started()).is_ok_and(|had| had == with) {
        return Some(format!(
            "there is no record that Caddy started with the files it has now, so it may send \
             another word than the workshop asks for, or none. If no industry workshop create runs \
             now, this starts it again: {CREATES}"
        ));
    }
    let applied = crate::machine::read(r, on, crate::workshop::APPLIED);
    matches!(applied, Ok(None)).then(|| {
        format!(
            "there is no record of a whole run of industry workshop create, so the workshop may \
             ask for another word than Caddy sends, or for none. If none runs now, this makes \
             one: {CREATES}"
        )
    })
}

/// The command that gives Caddy and the workshop one word.
const CREATES: &str = "sudo industry workshop create";

/// Whether the names are to be written again on a host without a workshop, where
/// no `workshop create` does it: Caddy's file is industry's, and its log has more
/// than [`log`]'s or no record says that Caddy started with it.
pub fn to_write_again(l: &Layout) -> bool {
    let text = caddyfile(l);
    text.starts_with("# Written by industry init")
        && (a_log_has_more(&text) || !l.caddy_started().exists())
}

/// Whether a log of the Caddyfile `text` for all sites lacks a line of
/// [`LEFT_OUT`].
fn a_log_has_more(text: &str) -> bool {
    a_log_lacks(text, |log| LEFT_OUT.iter().all(|line| log.contains(line)))
}

/// Whether a log of the Caddyfile `text` for all sites does not leave the word
/// out.
fn a_log_has_the_word(text: &str) -> bool {
    let word = leaves_out_the_word();
    a_log_lacks(text, |log| {
        log.contains(&LEFT_OUT[0]) || log.contains(&word.as_str())
    })
}

/// Whether a log of the Caddyfile `text` for all sites, in its block of global
/// options, has not the lines that `has` asks for, or there is none: then
/// Caddy has one of its own, which leaves nothing out.
fn a_log_lacks(text: &str, has: impl Fn(&[&str]) -> bool) -> bool {
    let block = text.split_once("\n{\n").map_or("", |(_, rest)| rest);
    let block = block.split_once("\n}").map_or(block, |(block, _)| block);
    let mut depth = 0usize;
    // The lines inside each.
    let mut logs: Vec<Vec<&str>> = Vec::new();
    let lines = block.lines().map(str::trim);
    for line in lines.filter(|line| !line.starts_with('#')) {
        if depth == 0 && line.split_whitespace().next() == Some("log") {
            logs.push(Vec::new());
        }
        if let (Some(log), true) = (logs.last_mut(), depth > 0) {
            log.push(line);
        }
        if line.ends_with('{') {
            depth += 1;
        } else if line == "}" {
            depth = depth.saturating_sub(1);
        }
    }
    logs.is_empty() || !logs.iter().all(|log| has(log))
}

/// The word Caddy is to send. At no moment may the workshop ask for another
/// than Caddy sends.
///
/// Only a run that `gives` the workshop its word, `workshop create`, may choose
/// another than the workshop's. It does so unless Caddy's file says that no log
/// ever had it ([`NEVER_LOGGED`]): the workshop starts again first and asks for
/// none, as the program may go by one it read before its file went. Any other
/// run leaves the workshop's own word, whatever stands in Caddy's file.
///
/// [`KEY_MARK`] stays with either word. With `first`, a host with an annex
/// that never had a Caddy, it is there from the start.
fn caller_word<R: Runner>(
    r: &R,
    l: &Layout,
    gives: bool,
    first: bool,
    say: &mut impl FnMut(&str),
) -> Result<CallerWord, String> {
    let path = word_file(l);
    let at = path.display();
    let had = std::fs::read_to_string(&path).unwrap_or_default();
    let ours = word_in(&had);
    let on = provision::Service::Workshop;
    let in_workshop = format!("{SECRETS}/{CALLER_WORD}");
    let stands = has_container(r).map_err(|e| e.to_string())?;
    let theirs = if stands {
        crate::machine::read(r, on, &in_workshop)
    } else {
        Ok(None)
    };
    let theirs = match theirs {
        Ok(theirs) => theirs.and_then(|w| good_word(&w)),
        Err(_) if !gives && ours.is_some() => ours.clone().map(|ours| ours.word),
        Err(e) => {
            return Err(format!(
                "the workshop's container does not say which word it knows Caddy by, so Caddy \
                 stays as it is: {e}. Start it with sudo incus start {CONTAINER} and run this \
                 again. A container that does not come up: sudo industry workshop create says \
                 where it is stuck"
            ));
        }
    };
    if !gives && theirs.is_none() && ours.is_none() && stands && sends_the_word(l) {
        return Err(format!(
            "{at}: not there, or not as industry wrote it, and the workshop does not hold \
             the word either, so Caddy stays as it is: sudo industry workshop create gives \
             both a new one"
        ));
    }
    let clean = |word: &String| ours.as_ref().is_some_and(|w| w.word == *word && w.clean);
    let key_marked = match &ours {
        Some(ours) => ours.key_marked,
        None => first && theirs.is_none() && had.is_empty(),
    };
    // Nobody goes by a word where there is no container.
    let word = match (&theirs, &ours) {
        (Some(theirs), _) if !gives => Some(theirs.clone()),
        (None, Some(ours)) if !gives && stands => Some(ours.word.clone()),
        (_, Some(ours)) if ours.clean => Some(ours.word.clone()),
        _ => None,
    };
    let (word, clean) = match word {
        Some(word) => (word.clone(), clean(&word)),
        None => (settings::secrets::random_id()?, true),
    };
    let lacks = theirs.as_ref() != Some(&word);
    if gives && lacks && stands && (theirs.is_some() || sends_the_word(l)) {
        let unit = "industry-workshop.service";
        let script = format!(
            "rm -f -- {in_workshop} && if {}; then {}; fi",
            argv_owners::systemd_argv("is-active", &["--quiet"], unit).join(" "),
            argv_owners::systemd_argv("restart", &[], unit).join(" ")
        );
        let what = "the workshop: ask for no word until it has the new one";
        let step = crate::machine::in_root(what, on, &["sh", "-c", &script])?;
        run_steps(r, &[step], say)?;
    }
    let written = Written {
        word,
        clean,
        key_marked,
    };
    let text = written.text();
    Ok(CallerWord {
        word: written.word,
        lacks,
        key_marked,
        file: (had != text).then_some(text),
    })
}

fn word_file(l: &Layout) -> std::path::PathBuf {
    l.root.join("etc/caddy").join(WORD_FILE)
}

/// Writes the word where Caddy reads it. The record of its start goes first.
fn put_word<R: Runner>(
    r: &R,
    l: &Layout,
    word: &CallerWord,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let Some(text) = word.file.clone() else {
        return Ok(());
    };
    forget_start(l)?;
    let what = "Caddy: the word the workshop knows it by";
    let at = word_file(l).display().to_string();
    let put = host_put(what, &at, "root:caddy", "0640", text);
    run_steps(r, &[put], say)
}

/// The Caddyfile of `sites` and the annexes the settings register, each with
/// whether its container [`stands`].
pub fn caddyfile_with(
    domain: &str,
    ip: Ipv4Addr,
    prefix: u8,
    sites: &Sites,
    annexes: &[(Annex, bool)],
) -> String {
    caddyfile_split(domain, ip, prefix, sites, annexes, None)
}

/// [`caddyfile_with`], where the Interface's program has the people's address
/// where there is a `split`.
pub fn caddyfile_split(
    domain: &str,
    ip: Ipv4Addr,
    prefix: u8,
    sites: &Sites,
    annexes: &[(Annex, bool)],
    split: Option<&Split<'_>>,
) -> String {
    let (chat, gateway) = (sites.chat.as_ref(), sites.gateway);
    let obeya = sites.obeya.iter().map(|o| Door {
        name: settings::view::annex::NAME,
        address: o.address,
        port: o.port,
        open: true,
        marked: false,
    });
    let doors: Vec<Door> = obeya
        .chain(annexes.iter().map(|(a, stands)| Door {
            name: a.spec.name,
            address: a.address,
            port: a.port,
            open: *stands,
            marked: true,
        }))
        .collect();
    let marked = !annexes.is_empty();
    let to = |machine: &str, port, pad| proxy(machine, port, ip, pad, marked);
    let to_people = |port, pad| to_people(port, ip, pad, marked);
    let shut =
        |programs: &[(Ipv4Addr, String)], pad| refuse_bridge(ip, prefix, programs, pad, marked);
    let guard = |pad: usize| {
        let p = " ".repeat(pad);
        doors
            .iter()
            .map(|d| format!("{p}import {}\n", d.guard()))
            .collect::<String>()
    };
    // The factories' pages are for people, once a workshop is on the bridge.
    let door = |pad: usize| chat.map_or_else(String::new, |_| shut(&[], pad));
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n    import {COMPRESS}\n{}{}{}}}\n",
            guard(4),
            door(4),
            to("{labels.1}", port, 4)
        )
    };
    let mut snippet = compress_snippet();
    for d in &doors {
        let line = mark(d.name, 4, d.marked);
        snippet.push_str(&format!(
            "({}) {{\n    @{n} remote_ip {}\n{line}    respond @{n} 403\n}}\n\n",
            d.guard(),
            d.address,
            n = d.name
        ));
    }
    let log = log();
    let mut out = format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n{log}}}\n\n{snippet}{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    );
    if let Some(c) = chat {
        // An annex is let in by the door alone, on its own paths: its guard
        // here would shut those too. One with no way in is refused as any
        // other client on the bridge.
        let programs: Vec<(Ipv4Addr, String)> = doors
            .iter()
            .filter(|d| d.open)
            .map(|d| (d.address, door_paths(d.name)))
            .collect();
        let inside = match split {
            None => format!("{}{}", shut(&programs, 4), to_people(c.port, 4)),
            Some(split) => split_site(
                split.registered,
                &shut(&programs, 8),
                &to_annexes(ip, 8, marked, renamed(domain, split.suffix)),
                &to_people(c.port, 8),
            ),
        };
        out.push_str(&format!(
            "\nhttp://{}.{domain}, http://{}.{domain} {{\n    import {COMPRESS}\n{inside}}}\n",
            settings::CHAT_NAME,
            settings::INDUSTRY_NAME,
        ));
    }
    for d in &doors {
        // Its own site alone is open to it. Another annex's is not.
        let others: String = doors
            .iter()
            .filter(|o| o.name != d.name)
            .map(|o| format!("    import {}\n", o.guard()))
            .collect();
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n    import {COMPRESS}\n{others}{}}}\n",
            d.name,
            to(d.name, d.port, 4)
        ));
    }
    let chat_factories = chat.map_or(&[][..], |c| &c.factories);
    for f in chat_factories {
        let mcp_guard = guard(8);
        // The host bridge's paths go to the workshop, behind its own door.
        // Only a factory of [workshop] has ticket pages; an annex's exception
        // is left out, as no path here is one of its own.
        let host = chat
            .filter(|c| c.factories.contains(f))
            .map_or_else(String::new, |c| {
                format!(
                    "    handle /host/* {{\n{}{}    }}\n",
                    shut(&[], 8),
                    to_people(c.port, 8)
                )
            });
        // The one page a program on the bridge reads. The path is matched as
        // Caddy cleans it, so it is sent on as it is written here.
        let health = format!(
            "    @health {{\n        method GET\n        path_regexp ^/health$\n    }}\n    \
             handle @health {{\n{}        rewrite * /health?\n{}    }}\n",
            guard(8),
            to(f, 8080, 8)
        );
        out.push_str(&format!(
            "\nhttp://{f}.{domain} {{\n    import {COMPRESS}\n    handle /mcp {{\n        request_body {{\n            \
             max_size 64KB\n        }}\n{mcp_guard}{}    }}\n{health}{host}    handle {{\n{}{}{}    }}\n}}\n",
            to(f, MCP_PORT, 8),
            guard(8),
            door(8),
            to(f, 8080, 8)
        ));
    }
    // Each host site is the workshop's whole, behind the same door as the
    // factory site's /host/*.
    if let Some(c) = chat.filter(|c| c.host_sites) {
        let label = settings::HOST_LABEL;
        for f in &c.factories {
            out.push_str(&format!(
                "\nhttp://{f}{label}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
                shut(&[], 4),
                to_people(c.port, 4)
            ));
        }
    }
    // Each annex's view site is the workshop's whole, behind the same door
    // as a host site: the workshop serves the annex's embedded plugin files
    // there, read only, from the copy industry vouched for (#2528).
    if let Some(c) = chat {
        let label = settings::view::annex::VIEW_LABEL;
        for a in &sites.annex_views {
            out.push_str(&format!(
                "\nhttp://{a}{label}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
                shut(&[], 4),
                to_people(c.port, 4)
            ));
        }
    }
    if let Some(g) = gateway {
        let line = unmark(8, marked);
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n{}    reverse_proxy {g} {{\n{line}    }}\n}}\n",
            settings::GATEWAY_NAME,
            guard(4)
        ));
    }
    out
}

/// Caddy may start before Incus brings the bridge up, when it cannot bind
/// the address yet: it starts again until it can, and never gives up.
///
/// Told to end, Caddy takes nobody new and waits for all that is open, a page's
/// stream too, for as long as it is let. So the time in which nobody comes in is
/// named here, whatever the package's unit says. What is open after it is cut.
const DROPIN: &str = "# Written by industry init.\n[Unit]\nStartLimitIntervalSec=0\n\n\
[Service]\nRestart=on-failure\nRestartSec=5s\nTimeoutStopSec=5s\n";

/// Write `path` when its contents differ. True when it changed.
pub fn put(path: &Path, text: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Caddy's file with `text`. One that is not there is made whole in one step. One
/// that stands is written in place, so its links and its rights stay.
fn put_caddyfile(at: &Path, text: &str) -> Result<(), String> {
    if std::fs::symlink_metadata(at).is_ok() {
        return put(at, text).map(drop);
    }
    files::write_atomic(at, text.as_bytes(), 0o644).map_err(|e| format!("{}: {e}", at.display()))
}

/// Whether the annex's container is found at the address its slot stands
/// for, isolated, pinned and filtered there. A machine that is not there, is
/// stopped or does not answer is not. The pin and the filter hold the
/// container to the address; that it has it, it says itself. So this keeps
/// the way shut while something else got the address. It proves nobody's
/// name: what an annex may do at the workshop, its key decides.
fn stands<R: Runner>(r: &R, a: &Annex) -> bool {
    let Some(service) = Service::annex(&a.spec) else {
        return false;
    };
    let held = r.machines().nic(&Target::Service(service));
    held.is_ok_and(|n| n.is_some_and(|n| n.covers(&machine::pinned(a.address))))
        && service::found_at(r, service, a.address)
}

/// How long a run waits for others that write the names. The longest is one
/// that installs Caddy: when its `apt-get` takes longer than this, the run
/// that waits gives up and has to be run again.
pub(crate) const WAIT: Duration = Duration::from_secs(10 * 60);

/// The lock the names are written under, for as long as the returned value
/// lives. Two runs at once, an annex's apply and `init` say, could else ask
/// the host in one order and write in the other, and the older answer would
/// stand: a way to the workshop for an annex that has lost its address. The
/// kernel lets go of it when the run ends, however it ends. Its file is
/// root's alone, as whoever can open it can hold it.
///
/// Each run loaded its settings before it comes here: [`unchanged`].
pub(crate) fn alone(
    l: &Layout,
    wait: Duration,
    say: &mut impl FnMut(&str),
) -> Result<Held, String> {
    let path = l.names_lock();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let lock = Lock::new().mode(0o600).refuse_links();
    let held = match lock.take(&path) {
        Err(Locked::Held(_)) => {
            say("another run writes the proxy's names; waiting for it");
            lock.wait(wait, Duration::from_millis(200)).take(&path)
        }
        taken => taken,
    };
    held.map_err(|e| match e {
        Locked::Held(path) => format!(
            "waited {} minutes for another run that writes the proxy's names, so this run did \
             not write them. Run this again when that one has ended, and leave its lock {path} \
             where it is",
            wait.as_secs() / 60
        ),
        Locked::Failed(why) => why,
    })
}

/// Refused when the settings of the checkout no longer give the names that
/// `loaded` gives. Asked under the lock: a run that loaded them, did its work
/// or waited, and then wrote what it had loaded, would take away the guard of
/// an annex that another run has written since, or give one that was taken
/// out its way back. It is refused rather than given the new ones, as what it
/// did before it came here was by the old. The suffix `domain` is not of the
/// settings but of the host's answers, which an `init` may have written since;
/// a run that writes no names gives none, and is not asked for it.
fn unchanged(l: &Layout, domain: Option<&str>, loaded: &Loaded) -> Result<(), Stop> {
    let changed = |what: &str| {
        Stop::Failed(format!(
            "{what} changed since this run read them, and now give other names for the proxy. \
             This run did not write the names; run this again"
        ))
    };
    let answers = provision::layout::load(l).map_err(Stop::Settings)?;
    if domain.is_some() && answers.is_some_and(|a| a.names.as_deref() != domain) {
        return Err(changed("init's answers"));
    }
    let now = provision::layout::load_settings(l, loaded.checkout()).map_err(|p| {
        Stop::Settings(format!(
            "the settings changed since this run read them and no longer load; this run did not \
             write the proxy's names:\n{p}"
        ))
    })?;
    let domain = domain.unwrap_or("names");
    if whole(domain, &now.settings)? == whole(domain, &loaded.settings)? {
        return Ok(());
    }
    Err(changed("the settings"))
}

/// The lock of [`alone`], once the settings are found [`unchanged`] under it.
pub(crate) fn settled(
    l: &Layout,
    domain: Option<&str>,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<Held, Stop> {
    let held = alone(l, WAIT, say).map_err(Stop::Failed)?;
    unchanged(l, domain, loaded)?;
    Ok(held)
}

/// Caddy's file for the settings alone, as if every annex's container stood:
/// all of the settings that the names come from is in it.
fn whole(domain: &str, s: &Settings) -> Result<String, Stop> {
    let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    let annexes: Vec<_> = Annex::of(s, bridge.0)
        .into_iter()
        .map(|a| (a, true))
        .collect();
    let sites = Sites::of(s, bridge.0);
    Ok(file(SERVED_BY, domain, bridge, s, &sites, &annexes))
}

/// Caddy's file of the settings `s`, where `by` has the people's address.
fn file(
    by: ServedBy,
    domain: &str,
    (ip, prefix): (Ipv4Addr, u8),
    s: &Settings,
    sites: &Sites,
    annexes: &[(Annex, bool)],
) -> String {
    let names: Vec<&str> = s
        .registry
        .iter()
        .map(|spec| spec.name)
        .filter(|name| registered(s, name).is_some())
        .collect();
    let url = s.workshop.as_ref().and_then(|w| w.url.as_deref());
    let split = Split {
        registered: &names,
        suffix: url.and_then(|url| {
            let landing = service::host_of(url);
            landing
                .strip_prefix(settings::INDUSTRY_NAME)?
                .strip_prefix('.')
        }),
    };
    let split = (by == ServedBy::Program).then_some(&split);
    caddyfile_split(domain, ip, prefix, sites, annexes, split)
}

/// The names the settings `loaded` give, written for Caddy: the one way `init`,
/// `workshop create` and an annex's apply write them, so none opens a door
/// another would not. Whether an annex's container [`stands`] is asked here
/// each time: one that lost its filter or its address since loses its way to
/// the workshop, and that is said. The container of an annex the settings no
/// longer run, or no longer at its address, is stopped first, as its guard
/// goes with this write. One run at a time, from that question to Caddy's
/// start ([`alone`]).
///
/// `held` is the caller's lock of the workshop's container: who has the
/// people's address is asked of it here, and a `workshop create` that hands it
/// over writes the names of its own.
pub fn write<R: Runner>(
    r: &R,
    l: &Layout,
    held: &Alone,
    domain: &str,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<bool, Stop> {
    write_until(SERVED_BY, r, l, held, domain, loaded, say)
}

/// [`write`], where `by` gets the people's address from `workshop create`:
/// until that has given it, the names stay those of who has it now.
pub fn write_until<R: Runner>(
    by: ServedBy,
    r: &R,
    l: &Layout,
    _held: &Alone,
    domain: &str,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<bool, Stop> {
    let by = crate::workshop::served_now(by, r, l);
    write_for(by, r, l, domain, loaded, false, say).map(|(changed, _)| changed)
}

/// [`write`], where `by` has the people's address, and with a workshop the
/// word it is to know Caddy by. A run that `gives` it the word does so after
/// this, as Caddy sends it from here on.
pub(crate) fn write_for<R: Runner>(
    by: ServedBy,
    r: &R,
    l: &Layout,
    domain: &str,
    loaded: &Loaded,
    gives: bool,
    say: &mut impl FnMut(&str),
) -> Result<(bool, Option<CallerWord>), Stop> {
    let s = &loaded.settings;
    let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    let sites = Sites::of(s, bridge.0);
    let _alone = settled(l, Some(domain), loaded, say)?;
    let annexes = Annex::of(s, bridge.0);
    let stopped = gone::stop(r, l, &annexes, say).map_err(Stop::Failed)?;
    let annexes: Vec<(Annex, bool)> = annexes
        .into_iter()
        .map(|a| {
            let stands = stands(r, &a);
            (a, stands)
        })
        .collect();
    for (a, _) in annexes.iter().filter(|(_, stands)| !stands) {
        let name = a.spec.name;
        say(&format!(
            "annex {name}: its container is not found at {}, isolated, pinned and filtered \
             there, so the proxy gives it no way to the workshop. Every other site refuses \
             that address, whichever machine has it",
            a.address
        ));
    }
    let text = file(by, domain, bridge, s, &sites, &annexes);
    let chat = sites.chat.as_ref().map(|_| Chat {
        gives,
        annex: sites.obeya.is_some(),
    });
    let changed = put_names(r, l, &text, chat, say).map_err(Stop::Failed)?;
    stopped.forget().map_err(Stop::Failed)?;
    Ok(changed)
}

/// Whether Caddy sends the word: the workshop answers people, and knows
/// Caddy by it.
pub(crate) fn sends_the_word(l: &Layout) -> bool {
    caddyfile(l).contains(&format!("import {WORD_FILE}"))
}

/// Caddy's file as it stands, empty where there is none.
fn caddyfile(l: &Layout) -> String {
    std::fs::read_to_string(l.root.join("etc/caddy/Caddyfile")).unwrap_or_default()
}

/// Systemd's drop-in for Caddy, [`DROPIN`].
fn dropin(l: &Layout) -> std::path::PathBuf {
    l.units().join("caddy.service.d/industry.conf")
}

/// What stands at [`Layout::caddy_started`] once Caddy started with these: a
/// digest, as the word is a secret.
fn started_with(caddyfile: &str, dropin: &str, word: &str) -> String {
    let all = format!("{caddyfile}{dropin}{word}");
    format!("{:x}\n", Sha256::digest(all))
}

/// Takes away the record of what Caddy last started with.
fn forget_start(l: &Layout) -> Result<(), String> {
    let at = l.caddy_started();
    match std::fs::remove_file(&at) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", at.display())),
        _ => Ok(()),
    }
}

/// Caddy installed, configured for `sites` and running. True when anything
/// changed. Only tests call this: it knows no annex but Obeya, and a host's
/// names are [`write`]'s.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    (ip, prefix): (Ipv4Addr, u8),
    sites: &Sites,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let text = caddyfile_of(domain, ip, prefix, sites);
    let chat = sites.chat.as_ref().map(|_| Chat {
        gives: false,
        annex: sites.obeya.is_some(),
    });
    put_names(r, l, &text, chat, say).map(|(changed, _)| changed)
}

/// What [`put_names`] is to know of a workshop.
#[derive(Clone, Copy)]
struct Chat {
    /// This run gives it the word ([`write_for`]).
    gives: bool,
    /// It shares a key with an annex.
    annex: bool,
}

/// Caddy installed, running, and configured by the Caddyfile `text`, and with
/// a workshop, `chat`, the word it is to know Caddy by ([`write_for`]). True
/// when anything changed. Caddy starts again where it is not known to run with
/// these files and this word: an earlier run may have ended before the start,
/// or in it.
fn put_names<R: Runner>(
    r: &R,
    l: &Layout,
    text: &str,
    chat: Option<Chat>,
    say: &mut impl FnMut(&str),
) -> Result<(bool, Option<CallerWord>), String> {
    let install = Step::new(
        "install Caddy",
        "apt-get",
        vec!["install".into(), "-y".into(), "-q".into(), "caddy".into()],
    )
    .unless_cmd("sh", &["-c", "command -v caddy"]);
    let installed = !r
        .ask("sh", &["-c".to_owned(), "command -v caddy".to_owned()])
        .is_ok_and(|o| o.ok());
    run_steps(r, &[install], say)?;
    // No Caddy of industry's ever ran here.
    let first = installed && !l.caddy_started().exists();
    let word = match chat {
        Some(chat) => Some(caller_word(r, l, chat.gives, first && chat.annex, say)?),
        None => None,
    };
    let caddyfile = l.root.join("etc/caddy/Caddyfile");
    let dropin = dropin(l);
    // The record goes before either file or the word's changes and comes back
    // as soon as Caddy has started with them. It is a digest, as the word is a
    // secret. A host that comes from an older version has none.
    let started = l.caddy_started();
    let sent = word.as_ref().map_or("", |w| &w.word);
    let with = started_with(text, DROPIN, sent);
    let is = |path: &Path, text: &str| std::fs::read_to_string(path).is_ok_and(|t| t == text);
    let new_word = word.as_ref().is_some_and(|w| w.file.is_some());
    // Caddy runs as a user of its own, which goes through the folder and reads
    // the file.
    let etc = l.root.join("etc/caddy");
    let closed = |at: &Path| mode_to_open(l, at, "caddy").is_some();
    let new = new_word
        || !is(&caddyfile, text)
        || !is(&dropin, DROPIN)
        || closed(&etc)
        || closed(&caddyfile);
    let start = new || !is(&started, &with);
    if start {
        forget_start(l)?;
        if !new {
            say(
                "Caddy's files are in order, but there is no record that Caddy started with them: \
                 starting Caddy again",
            );
        }
    }
    // The word's file goes into this folder too.
    files::make_open_folders(&etc).map_err(|e| format!("{}: {e}", etc.display()))?;
    // Caddy may start at any moment, with what stands there then. So the file
    // that keeps the word out of the log comes before a new word. Where no word
    // stands the word comes first: without its file Caddy does not start.
    if word_file(l).exists() {
        put_caddyfile(&caddyfile, text)?;
    }
    if let Some(word) = &word {
        put_word(r, l, word, say)?;
    }
    put_caddyfile(&caddyfile, text)?;
    // Both are opened only once the text is industry's.
    for at in [&etc, &caddyfile] {
        open_to(l, at, "caddy")?;
    }
    put(&dropin, DROPIN)?;
    let why = |e, next| {
        format!("{e}. sudo journalctl -u caddy says why. Run this again after that: it {next}")
    };
    if start {
        let steps = [
            systemctl_step(
                "systemd: read Caddy's drop-in",
                &argv_owners::systemd_argv_no_unit("daemon-reload", &[]),
            ),
            systemctl_step(
                "Caddy: the factories' names",
                &argv_owners::systemd_argv("restart", &[], "caddy"),
            ),
        ];
        run_steps(r, &steps, say).map_err(|e| why(e, "starts Caddy"))?;
        put(&started, &with)?;
    }
    let enabled = argv_owners::systemd_argv("is-enabled", &["--quiet"], "caddy");
    let enable = systemctl_step(
        "start Caddy",
        &argv_owners::systemd_argv("enable", &["--now"], "caddy"),
    )
    .unless_cmd(enabled[0], &enabled[1..]);
    // Caddy may run by now: what is left is its start with the host.
    run_steps(r, &[enable], say).map_err(|e| why(e, "sets Caddy to start with the host"))?;
    Ok((installed || start, word))
}

/// A host step that runs the systemctl words its owner wrote: the first
/// word is the program, the rest its arguments.
fn systemctl_step(what: &str, words: &[&'static str]) -> Step {
    Step::new(
        what,
        words[0],
        words[1..].iter().map(|w| (*w).to_owned()).collect(),
    )
}

#[cfg(test)]
mod lock_laws {
    use super::*;

    /// A lock that is never let go ends the wait, says what holds it and
    /// what to do; a link at its path is not followed.
    #[test]
    fn a_wait_ends_and_a_link_is_refused() {
        let d = testing::TestDir::new("names-lock");
        let l = Layout::under(&d);
        let first = alone(&l, Duration::ZERO, &mut |_| ()).unwrap();
        let mut said = Vec::new();
        let why = alone(&l, Duration::ZERO, &mut |s| said.push(s.to_owned())).unwrap_err();
        assert!(why.contains("industry-names.lock"), "{why}");
        assert!(why.contains("Run this again"), "{why}");
        assert_eq!(
            said,
            ["another run writes the proxy's names; waiting for it"]
        );
        drop(first);
        std::fs::remove_file(l.names_lock()).unwrap();
        let other = d.join("other");
        std::fs::write(&other, "").unwrap();
        std::os::unix::fs::symlink(&other, l.names_lock()).unwrap();
        let why = alone(&l, Duration::ZERO, &mut |_| ()).unwrap_err();
        assert!(why.contains("not a file"), "{why}");
    }

    /// Whoever can open the lock's file can hold it, so only its owner can.
    #[test]
    fn the_locks_file_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = testing::TestDir::new("names-lock");
        let l = Layout::under(&d);
        let _held = alone(&l, Duration::ZERO, &mut |_| ()).unwrap();
        let mode = std::fs::metadata(l.names_lock())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
