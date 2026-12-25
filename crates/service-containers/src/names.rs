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

use crate::workshop::{CONTAINER, SECRETS, has_container, host_put};
use provision::create::{Runner, Step, run_steps};
use provision::layout::Layout;
use settings::bridge::{CALLER_HEADER, CALLER_WORD};
use settings::view::Sites;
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
fn refuse_bridge(ip: Ipv4Addr, prefix: u8, programs: &[(Ipv4Addr, &str)], pad: usize) -> String {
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
    format!(
        "{p}@denied {{\n{p}    remote_ip {net}/{prefix}\n{p}    not remote_ip {ip}\n{exceptions}{p}}}\n\
         {p}respond @denied \"{REFUSED}\" 403\n"
    )
}

/// What of the workshop's Obeya calls, its annex door (#2263), as Caddy's
/// `path_regexp`, which is case-sensitive.
pub const OBEYA_PATHS: &str = "^/annex/obeya/";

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

/// The snippet that shuts a site to Obeya.
const OBEYA_GUARD: &str = "not_the_obeya";

/// A `reverse_proxy` to `machine` (a Caddy placeholder or a name) on
/// `port`, found by the bridge's dnsmasq, indented by `pad` spaces, with
/// `extra` lines inside it.
fn proxy_with(machine: &str, port: u16, ip: Ipv4Addr, pad: usize, extra: &[String]) -> String {
    let p = " ".repeat(pad);
    let extra: String = extra.iter().map(|l| format!("{p}    {l}\n")).collect();
    format!(
        "{p}reverse_proxy {{\n{p}    dynamic a {{\n{p}        name {machine}.incus\n{p}        \
         port {port}\n{p}        resolvers {ip}:53\n{p}    }}\n{extra}{p}}}\n"
    )
}

fn proxy(machine: &str, port: u16, ip: Ipv4Addr, pad: usize) -> String {
    proxy_with(machine, port, ip, pad, &[])
}

/// [`proxy_with`] to the workshop, which is told the address the request
/// came from, and the word it knows Caddy by. `header_up` sets each header
/// over any the caller sent. The word stands in a file of its own, as
/// everyone on the host may read the Caddyfile.
fn to_workshop(port: u16, ip: Ipv4Addr, pad: usize) -> String {
    let told = format!("header_up {CALLER_HEADER} {{remote_host}}");
    proxy_with(
        CONTAINER,
        port,
        ip,
        pad,
        &[told, format!("import {WORD_FILE}")],
    )
}

/// The file beside the Caddyfile that sends [`CALLER_WORD`]: root's, and
/// read through Caddy's group.
const WORD_FILE: &str = "industry-workshop.word";

/// The word that [`caller_word`] left in place in [`WORD_FILE`].
pub(crate) struct CallerWord {
    pub(crate) word: String,
    /// The workshop's container holds no word, so it is to be given this one.
    pub(crate) lacks: bool,
}

/// The word Caddy is to send, in place in [`WORD_FILE`]. At no moment may
/// the workshop ask for another than Caddy sends. So its own word comes
/// first, whatever stands in Caddy's file. Where it holds none, only a run
/// that `gives` it one, `workshop create`, may take another word than
/// Caddy's: the program may still ask for one it read before its file went,
/// so it starts again first and asks for none.
fn caller_word<R: Runner>(
    r: &R,
    l: &Layout,
    gives: bool,
    say: &mut impl FnMut(&str),
) -> Result<CallerWord, String> {
    let etc = l.root.join("etc/caddy");
    let path = etc.join(WORD_FILE);
    let at = path.display().to_string();
    let head = format!("header_up {CALLER_WORD} ");
    let good = |w: &str| {
        let hex = !w.is_empty() && w.bytes().all(|b| b.is_ascii_hexdigit());
        hex.then(|| w.to_owned())
    };
    let had = std::fs::read_to_string(&path).unwrap_or_default();
    let ours = had.strip_prefix(&head).and_then(|w| good(w.trim_end()));
    let on = provision::Service::Workshop;
    let in_workshop = format!("{SECRETS}/{CALLER_WORD}");
    let stands = has_container(r).map_err(|e| e.to_string())?;
    let theirs = if stands {
        crate::machine::read(r, on, &in_workshop)
    } else {
        Ok(None)
    };
    let theirs = match theirs {
        Ok(theirs) => theirs.and_then(|w| good(&w)),
        Err(_) if !gives && ours.is_some() => ours.clone(),
        Err(e) => {
            return Err(format!(
                "the workshop's container does not say which word it knows Caddy by, so Caddy \
                 stays as it is: {e}. Start it with sudo incus start {CONTAINER} and run this \
                 again. A container that does not come up: sudo industry workshop create says \
                 where it is stuck"
            ));
        }
    };
    let lacks = theirs.is_none();
    let sent = std::fs::read_to_string(etc.join("Caddyfile"))
        .is_ok_and(|text| text.contains(&format!("import {WORD_FILE}")));
    if lacks && stands && sent {
        if gives {
            let unit = "industry-workshop.service";
            let script = format!(
                "rm -f -- {in_workshop} && if {}; then {}; fi",
                argv_owners::systemd_argv("is-active", &["--quiet"], unit).join(" "),
                argv_owners::systemd_argv("restart", &[], unit).join(" ")
            );
            let what = "the workshop: ask for no word until it has the new one";
            let step = crate::machine::in_root(what, on, &["sh", "-c", &script])?;
            run_steps(r, &[step], say)?;
        } else if ours.is_none() {
            return Err(format!(
                "{at}: not there, or not as industry wrote it, and the workshop does not hold \
                 the word either, so Caddy stays as it is: sudo industry workshop create gives \
                 both a new one"
            ));
        }
    }
    let word = match theirs.or(ours) {
        Some(word) => word,
        None => settings::secrets::random_id()?,
    };
    let text = format!("{head}{word}\n");
    if had != text {
        forget_start(l)?;
        let what = "Caddy: the word the workshop knows it by";
        let put = host_put(what, &at, "root:caddy", "0640").input(text);
        run_steps(r, &[put], say)?;
    }
    Ok(CallerWord { word, lacks })
}

/// The Caddyfile of `sites`.
pub fn caddyfile_of(domain: &str, ip: Ipv4Addr, prefix: u8, sites: &Sites) -> String {
    let (chat, gateway) = (sites.chat.as_ref(), sites.gateway);
    let obeya = sites.obeya.as_ref();
    let guard = |pad: usize| {
        let p = " ".repeat(pad);
        let mut out = String::new();
        if obeya.is_some() {
            out.push_str(&format!("{p}import {OBEYA_GUARD}\n"));
        }
        out
    };
    // The factories' pages are for people, once a workshop is on the bridge.
    let door = |pad: usize| chat.map_or_else(String::new, |_| refuse_bridge(ip, prefix, &[], pad));
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n    import {COMPRESS}\n{}{}{}}}\n",
            guard(4),
            door(4),
            proxy("{labels.1}", port, ip, 4)
        )
    };
    let mut snippet = compress_snippet();
    if let Some(o) = obeya {
        snippet.push_str(&format!(
            "({OBEYA_GUARD}) {{\n    @obeya remote_ip {}\n    respond @obeya 403\n}}\n\n",
            o.address
        ));
    }
    let mut out = format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n}}\n\n{snippet}{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    );
    if let Some(c) = chat {
        // Obeya is let in by the door alone, on its own paths: its guard
        // here would shut those too.
        let programs: Vec<(Ipv4Addr, &str)> = obeya
            .map(|o| (o.address, OBEYA_PATHS))
            .into_iter()
            .collect();
        out.push_str(&format!(
            "\nhttp://{}.{domain}, http://{}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            settings::CHAT_NAME,
            settings::INDUSTRY_NAME,
            refuse_bridge(ip, prefix, &programs, 4),
            to_workshop(c.port, ip, 4)
        ));
    }
    if let Some(o) = obeya {
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n    import {COMPRESS}\n{}}}\n",
            settings::view::annex::NAME,
            proxy(settings::view::annex::NAME, o.port, ip, 4)
        ));
    }
    let chat_factories = chat.map_or(&[][..], |c| &c.factories);
    for f in chat_factories {
        let mcp_guard = guard(8);
        // The host bridge's paths go to the workshop, behind its own door.
        // Only a factory of [workshop] has ticket pages; Obeya's exception
        // is left out, as no path here is one of its own.
        let host = chat
            .filter(|c| c.factories.contains(f))
            .map_or_else(String::new, |c| {
                format!(
                    "    handle /host/* {{\n{}{}    }}\n",
                    refuse_bridge(ip, prefix, &[], 8),
                    to_workshop(c.port, ip, 8)
                )
            });
        // The one page a program on the bridge reads. The path is matched as
        // Caddy cleans it, so it is sent on as it is written here.
        let health = format!(
            "    @health {{\n        method GET\n        path_regexp ^/health$\n    }}\n    \
             handle @health {{\n{}        rewrite * /health?\n{}    }}\n",
            guard(8),
            proxy(f, 8080, ip, 8)
        );
        out.push_str(&format!(
            "\nhttp://{f}.{domain} {{\n    import {COMPRESS}\n    handle /mcp {{\n        request_body {{\n            \
             max_size 64KB\n        }}\n{mcp_guard}{}    }}\n{health}{host}    handle {{\n{}{}{}    }}\n}}\n",
            proxy(f, MCP_PORT, ip, 8),
            guard(8),
            door(8),
            proxy(f, 8080, ip, 8)
        ));
    }
    // Each host site is the workshop's whole, behind the same door as the
    // factory site's /host/*.
    if let Some(c) = chat.filter(|c| c.host_sites) {
        let label = settings::HOST_LABEL;
        for f in &c.factories {
            out.push_str(&format!(
                "\nhttp://{f}{label}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
                refuse_bridge(ip, prefix, &[], 4),
                to_workshop(c.port, ip, 4)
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
                refuse_bridge(ip, prefix, &[], 4),
                to_workshop(c.port, ip, 4)
            ));
        }
    }
    if let Some(g) = gateway {
        // A streamed answer goes on as it comes, as it does to a factory.
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n{}    reverse_proxy {g} {{\n        flush_interval -1\n    }}\n}}\n",
            settings::GATEWAY_NAME,
            guard(4)
        ));
    }
    out
}

/// Caddy may start before Incus brings the bridge up, when it cannot bind
/// the address yet: it starts again until it can, and never gives up.
const DROPIN: &str = "# Written by industry init.\n[Unit]\nStartLimitIntervalSec=0\n\n\
[Service]\nRestart=on-failure\nRestartSec=5s\n";

fn put(path: &Path, text: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Takes away the record of what Caddy last started with.
fn forget_start(l: &Layout) -> Result<(), String> {
    let at = l.caddy_started();
    match std::fs::remove_file(&at) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", at.display())),
        _ => Ok(()),
    }
}

/// Caddy installed, configured and running. True when anything changed.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    (ip, prefix): (Ipv4Addr, u8),
    sites: &Sites,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    apply_for(r, l, domain, (ip, prefix), sites, false, say).map(|(changed, _)| changed)
}

/// [`apply`], and with a workshop the word it is to know Caddy by. A run that
/// `gives` it the word does so after this, as Caddy sends it from here on.
/// Caddy starts again where it is not known to run with these files and this
/// word: an earlier run may have ended before the start, or in it.
pub(crate) fn apply_for<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    (ip, prefix): (Ipv4Addr, u8),
    sites: &Sites,
    gives: bool,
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
    let word = match sites.chat {
        Some(_) => Some(caller_word(r, l, gives, say)?),
        None => None,
    };
    let text = caddyfile_of(domain, ip, prefix, sites);
    let caddyfile = l.root.join("etc/caddy/Caddyfile");
    let dropin = l.units().join("caddy.service.d/industry.conf");
    // The record goes before either file or the word's changes and comes back
    // as soon as Caddy has started with them. It is a digest, as the word is a
    // secret. A host that comes from an older version has none.
    let started = l.caddy_started();
    let sent = word.as_ref().map_or("", |w| &w.word);
    let with = format!("{:x}\n", Sha256::digest(format!("{text}{DROPIN}{sent}")));
    let is = |path: &Path, text: &str| std::fs::read_to_string(path).is_ok_and(|t| t == text);
    let new = !is(&caddyfile, &text) || !is(&dropin, DROPIN);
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
    put(&caddyfile, &text)?;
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
