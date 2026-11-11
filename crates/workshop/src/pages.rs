//! The pages and the files they load, built into the binary so the chat
//! needs nothing beside it at run time, and the landing page, drawn here
//! from what `industry status --json` printed last.
//!
//! Each page is an askama template under `assets/`, checked when the crate
//! compiles. The template escapes every value it writes with
//! `web_kit::Html` (`askama.toml`), and a panel built here in code escapes
//! with `escape`, the same function: a factory's problem is text from a log,
//! and must not become markup. Only a field marked `safe` in a template is
//! written as it is, and each such field is markup drawn here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use askama::Template;
use bytes::Bytes;
use wire::status::{Factory, Pool, Snapshot};

/// What the settings say of the factories, for the pages: which names are
/// factories, the repository of each factory with a chat, for its GitHub
/// links. A factory's tag is not here: it comes from
/// `industry status --json`, which the loop refreshes every 30 seconds and
/// which holds what factory.toml says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub factories: BTreeSet<String>,
    pub repos: BTreeMap<String, String>,
    /// The gateway's pools as a person on the tailnet calls them.
    pub endpoints: Vec<settings::Endpoint>,
}

/// The release this binary belongs to: the industry crate's version, which
/// is what the release is tagged with. `build.rs` reads it.
pub const VERSION: &str = env!("INDUSTRY_VERSION");

/// A page as its template writes it. The fields are text and numbers, and
/// writing those to a String cannot fail.
fn render(page: &impl Template) -> String {
    page.render().unwrap_or_default()
}

/// The chat page.
#[derive(Template)]
#[template(path = "chat.html")]
struct Chat<'a> {
    login: &'a str,
}

/// The chat page. Its script draws everything above the foot, and shows
/// `login`, who is signed in, beside Sign out.
pub fn chat(login: Option<&str>) -> String {
    render(&Chat {
        login: login.unwrap_or(""),
    })
}

/// Where a ticket page is served: on the chat site, `/<factory>/ticket/<n>`,
/// on the factory's own site under `/host/`, or at the root of the factory's
/// host site (spec `docs/specs/2026-11-08-host-bridge.md`). The page names its files, its
/// API, the base of its in-text `#N` links and its sign-out by where it is,
/// so one script serves both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketHome {
    Chat,
    Factory,
    Host,
}

impl TicketHome {
    /// The prefix of the page's files.
    fn assets(self) -> &'static str {
        match self {
            TicketHome::Chat | TicketHome::Host => "",
            TicketHome::Factory => "/host",
        }
    }

    /// The base of `factory`'s ticket pages here: a ticket's number follows.
    fn tickets(self, factory: &str) -> String {
        match self {
            TicketHome::Chat => format!("/{factory}/ticket/"),
            TicketHome::Factory => "/host/ticket/".to_owned(),
            TicketHome::Host => "/ticket/".to_owned(),
        }
    }

    /// The API of `factory`'s ticket `issue` here.
    fn api(self, factory: &str, issue: u64) -> String {
        match self {
            TicketHome::Chat => format!("/api/{factory}/ticket/{issue}"),
            TicketHome::Factory => format!("/host/api/ticket/{issue}"),
            TicketHome::Host => format!("/api/ticket/{issue}"),
        }
    }

    fn signout(self) -> &'static str {
        match self {
            TicketHome::Chat | TicketHome::Host => "/auth/signout",
            TicketHome::Factory => "/host/auth/signout",
        }
    }
}

/// The ticket page of `factory`'s issue `issue` on the chat site: the
/// skeleton of its parts, which its stream fills with the parts the server
/// renders (`ticket_parts`), and its script draws the chat from the page's
/// JSON; `login` is who is signed in.
pub fn ticket(factory: &str, issue: u64, login: Option<&str>) -> String {
    ticket_at(TicketHome::Chat, factory, issue, login)
}

/// A ticket page: on the chat site or a factory's, or in the wizard's frame.
#[derive(Template)]
#[template(path = "ticket.html")]
struct Ticket<'a> {
    factory: &'a str,
    issue: u64,
    assets: &'a str,
    api: String,
    tickets: String,
    login: Option<&'a str>,
    signout: &'a str,
    /// In the wizard's frame, the origin of the wizard's page that signs the
    /// frame in. The frame has no top bar and no foot: the dock has its own.
    frame: Option<&'a str>,
}

/// The ticket page of `factory`'s issue `issue` at `home`.
pub fn ticket_at(home: TicketHome, factory: &str, issue: u64, login: Option<&str>) -> String {
    render(&Ticket {
        factory,
        issue,
        assets: home.assets(),
        api: home.api(factory, issue),
        tickets: home.tickets(factory),
        login,
        signout: home.signout(),
        frame: None,
    })
}

/// The ticket page as the wizard's frame shows it, in the dock: no top bar
/// and no foot, since the dock has its own, and no login, since the frame
/// is signed in by the session the wizard's page at `parent` posts to it.
pub fn ticket_frame(factory: &str, issue: u64, parent: &str) -> String {
    let home = TicketHome::Chat;
    render(&Ticket {
        factory,
        issue,
        assets: home.assets(),
        api: home.api(factory, issue),
        tickets: home.tickets(factory),
        login: None,
        signout: home.signout(),
        frame: Some(parent),
    })
}

/// The sign-in page.
#[derive(Template)]
#[template(path = "signin.html")]
struct Signin<'a> {
    href: &'a str,
}

/// The sign-in page: a large tehas logo and one button, whose link is
/// `href`, the start of GitHub's sign-in.
pub fn signin(href: &str) -> String {
    render(&Signin { href })
}

/// A file the pages load, by its path: its type and its bytes.
pub fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    const CSS: &str = "text/css; charset=utf-8";
    const FONT: &str = "font/woff2";
    Some(match path {
        "/chat.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/chat.js"),
        ),
        "/ticket.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/ticket.js"),
        ),
        "/kit.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/kit.js"),
        ),
        "/swap.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/swap.js"),
        ),
        "/stream.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/stream.js"),
        ),
        "/ticket.css" => (CSS, include_bytes!("../assets/ticket.css")),
        "/milestones.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/milestones.js"),
        ),
        "/landing.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../assets/landing.js"),
        ),
        "/chat.css" => (CSS, include_bytes!("../assets/chat.css")),
        "/theme.css" => (CSS, include_bytes!("../assets/theme.css")),
        "/favicon.svg" => (
            "image/svg+xml",
            include_bytes!("../../../vendor/tehas/host/fun/favicon.svg"),
        ),
        "/fonts/IBMPlexSans-400.woff2" => (
            FONT,
            include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-400.woff2"),
        ),
        "/fonts/IBMPlexSans-500.woff2" => (
            FONT,
            include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-500.woff2"),
        ),
        "/fonts/IBMPlexSans-600.woff2" => (
            FONT,
            include_bytes!("../../../vendor/tehas/host/fun/IBMPlexSans-600.woff2"),
        ),
        "/fonts/IBMPlexMono-400.woff2" => (
            FONT,
            include_bytes!("../../../vendor/tehas/host/fun/IBMPlexMono-400.woff2"),
        ),
        "/fonts/IBMPlex-OFL.txt" => (
            "text/plain; charset=utf-8",
            include_bytes!("../../../vendor/tehas/host/fun/IBMPlex-OFL.txt"),
        ),
        _ => return None,
    })
}

/// The files the ticket page loads, the only ones a host site serves: the
/// chat site's, at the same paths.
const TICKET_ASSETS: [&str; 7] = [
    "/chat.css",
    "/ticket.css",
    "/ticket.js",
    "/kit.js",
    "/swap.js",
    "/stream.js",
    "/favicon.svg",
];

/// The ticket page's files as a host site serves them: [`TICKET_ASSETS`],
/// the theme and its fonts, at the root, as on the chat site.
pub fn ticket_asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    let shown =
        TICKET_ASSETS.contains(&path) || path == "/theme.css" || path.starts_with("/fonts/");
    if !shown {
        return None;
    }
    asset(path)
}

/// The ticket page's files as a factory site serves them, under `/host/`:
/// the same as the chat site's, and only those the page loads. The theme
/// names its fonts by absolute path, so here it names them under `/host/`,
/// where the workshop answers, rather than the factory's own `/fonts/`.
pub fn host_asset(path: &str) -> Option<(&'static str, Bytes)> {
    static THEME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        include_str!("../assets/theme.css").replace("url(\"/fonts/", "url(\"/host/fonts/")
    });
    let own = path.strip_prefix("/host")?;
    if own == "/theme.css" {
        return Some(("text/css; charset=utf-8", Bytes::from(THEME.as_str())));
    }
    let shown = TICKET_ASSETS.contains(&own) || own.starts_with("/fonts/");
    if !shown {
        return None;
    }
    asset(own).map(|(kind, bytes)| (kind, Bytes::from_static(bytes)))
}

/// `s` as HTML text, safe in an element and in a quoted attribute.
pub use web_kit::escape;

/// A moment as a `<time>`, with how long ago it was: the one rendering the
/// activity rows and the achievements cards share, so a page cannot hold two
/// ideas of what "three hours ago" looks like. `at` and `now` are seconds since
/// the epoch. A moment that will not format is drawn as a plain age in a
/// `<span>`: an empty `datetime` beside an age that still prints would read as
/// a card whose moment was known.
pub(crate) fn when(at: i64, now: i64) -> String {
    let Some(t) = chrono::DateTime::from_timestamp(at, 0) else {
        return format!("<span>{}</span>", crate::usage::ago(now.saturating_sub(at)));
    };
    let iso = t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let shown = t.format("%Y-%m-%d %H:%M UTC").to_string();
    format!(
        "<time datetime=\"{}\" title=\"{}\">{}</time>",
        escape(&iso),
        escape(&shown),
        crate::usage::ago(now.saturating_sub(at))
    )
}

/// Where the pages link a factory's ticket. With the landing site's origin,
/// the ticket page (spec `docs/specs/2026-11-05-ticket-state.md`, "The
/// ticket page") on the factory's own site, `<factory origin>/host/ticket/<n>`
/// (spec `docs/specs/2026-11-08-host-bridge.md`), which links on to GitHub.
/// Without one, as when no sign-in is set up, the issue on GitHub. Only a
/// factory with a repository in `repos` is in `[workshop]` and so has ticket
/// pages; any other has no link.
#[derive(Clone, Copy, Debug)]
pub struct TicketLinks<'a> {
    /// The landing site's origin, as `auth::Oauth::site(false)` gives it.
    pub landing: Option<&'a str>,
    /// Each factory's `owner/name`.
    pub repos: &'a BTreeMap<String, String>,
}

impl TicketLinks<'_> {
    /// The address of `factory`'s ticket `issue`, if it has one.
    pub fn href(&self, factory: &str, issue: u64) -> Option<String> {
        let repo = self.repos.get(factory)?;
        match self.landing {
            Some(landing) => {
                let origin = settings::is_name(factory).then(|| {
                    settings::dashboard_origin(landing.trim_end_matches('/'), factory)
                })??;
                Some(format!("{origin}/host/ticket/{issue}"))
            }
            None => linkable(repo).then(|| format!("https://github.com/{repo}/issues/{issue}")),
        }
    }
}

/// Whether `repo` may stand in a GitHub URL: `owner/name` as the settings check
/// it, and neither segment carrying a dot. `settings::is_repo` lets a dot into
/// a segment, so it accepts a host-shaped owner such as `evil.com/x` and a `..`
/// segment; both would walk a link off a GitHub repository.
pub(crate) fn linkable(repo: &str) -> bool {
    settings::is_repo(repo) && repo.split('/').all(|part| !part.contains('.'))
}

/// An issue number, linked to `href` when there is one. `class` is the class
/// the panel's own style sheet gives it, since the activity rows and the cards
/// draw the same element under different names. Without `href` the number
/// stands alone in a `<span>` of the same class.
pub(crate) fn issue_link(class: &str, href: Option<&str>, issue: u64) -> String {
    match href {
        Some(h) => format!(
            "<a class=\"{class}\" href=\"{}\" target=\"_blank\" rel=\"noopener\">#{issue}</a>",
            escape(h)
        ),
        None => format!("<span class=\"{class}\">#{issue}</span>"),
    }
}

/// Text cut to `limit` characters on a word: its `words`, run together with one
/// space between them, shortened to the last whole word that fits. The second
/// is true when the words are longer than `limit` — whether or not the cut
/// changed anything, which is what both panels ask when they decide to carry
/// the whole elsewhere. When even one word is too long the cut takes the first
/// `limit` characters of it rather than drawing nothing, and with `ellipsis` it
/// ends on the mark the activity rows print.
pub(crate) fn cut_to_words(words: &[&str], limit: usize, ellipsis: bool) -> (String, bool) {
    let joined = words.join(" ");
    let cut = joined.chars().count() > limit;
    if !cut {
        return (joined, false);
    }
    let room = limit - usize::from(ellipsis);
    let mut out = String::new();
    for w in words {
        let n = out.chars().count() + usize::from(!out.is_empty()) + w.chars().count();
        if n > room {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        out = joined.chars().take(room).collect();
    }
    if ellipsis {
        out.push('…');
    }
    (out, true)
}

/// One factory's allowance and why, as `industry status` words it.
fn allowance(f: &Factory) -> String {
    let decided = match (f.cycles, f.plan, f.why.as_deref()) {
        (Some(c), Some(plan), Some(why)) => format!(
            "{c} {}, plan {}: {}",
            if c == 1 { "cycle" } else { "cycles" },
            if plan { "on" } else { "off" },
            escape(why)
        ),
        _ => "<span class=\"quiet\">not decided yet</span>".to_owned(),
    };
    if f.stuck {
        return format!("{decided} {}", stuck(f));
    }
    match f.held {
        held if held > 0 => format!("{decided} (held {held} s)"),
        _ => decided,
    }
}

/// A stuck factory: room, issues in line, and nothing started. Not held,
/// whatever its held clock kept. Its blockers when its tehas says them, and
/// where to find them when it does not.
fn stuck(f: &Factory) -> String {
    let secs = f.stuck_for;
    let blockers = &f.blockers;
    let list = if blockers.is_empty() {
        "<span class=\"quiet\">its tehas does not say what each issue waits on: \
         <code>tehas dispatch --dry-run</code> does</span>"
            .to_owned()
    } else {
        let items: String = blockers
            .iter()
            .map(|b| format!("<li>{}</li>", escape(b)))
            .collect();
        format!("<ul class=\"blockers\">{items}</ul>")
    };
    format!(
        "<span class=\"problem\">stuck {secs} s: room and issues in line, nothing started</span>{list}"
    )
}

/// The first tehas release whose dashboard draws the host bridge's `tokens`
/// in Performance / Last 10 days (tehas-app/tehas#1797).
pub const TOKENS_IN_DASHBOARD: (u64, u64, u64) = (0, 25, 7);

/// Whether a factory that reports it runs `installed` draws its token use
/// on its dashboard. A factory that reports no tag, or one that does not
/// read as `vX.Y.Z`, does not: its row keeps the link to the page here, so
/// no factory loses its token view. A pre-release counts as the release
/// before it.
pub fn draws_tokens(installed: Option<&str>) -> bool {
    let Some(tag) = installed.and_then(|t| t.strip_prefix('v')) else {
        return false;
    };
    let (core, pre) = match tag.split_once('-') {
        Some((core, _)) => (core, true),
        None => (tag, false),
    };
    let parts: Vec<Option<u64>> = core.split('.').map(|n| n.parse().ok()).collect();
    let [Some(a), Some(b), Some(c)] = parts[..] else {
        return false;
    };
    let v = (a, b, c);
    v > TOKENS_IN_DASHBOARD || (v == TOKENS_IN_DASHBOARD && !pre)
}

fn factory_row(f: &Factory, known: &Known, chat: &[String], domain: Option<&str>) -> String {
    let name = f.name.as_str();
    let e = escape(name);
    // The tag is what the loop enforces. A machine that reports another one
    // is drift, and says so beside it.
    let tag = match f.tag.as_str() {
        "" => "<span class=\"quiet\">unknown</span>".to_owned(),
        t => {
            let at = format!("<span class=\"tag\">{}</span>", escape(t));
            match f.installed.as_deref() {
                Some(runs) if runs != t => {
                    format!("{at}<span class=\"problem\">at {}</span>", escape(runs))
                }
                _ => at,
            }
        }
    };
    let problem = f.problem.as_deref().map_or_else(String::new, |p| {
        format!("<span class=\"problem\">{}</span>", escape(p))
    });
    let mut links = String::new();
    if let Some(d) = domain {
        let d = escape(d);
        let _ = write!(
            links,
            "<a href=\"//{e}.{d}/\" target=\"_blank\" rel=\"noopener\">dashboard ↗</a>"
        );
        if chat.iter().any(|c| c == name) {
            let _ = write!(links, "<a href=\"//chat.{d}/#{e}\">chat</a>");
        }
    }
    if known.factories.contains(name) {
        // A dashboard that draws token use (tehas-industry#782) is where a
        // person looks for it. The page here stays: it holds the
        // achievements, the milestones and a longer token history.
        match domain.filter(|_| draws_tokens(f.installed.as_deref())) {
            Some(d) => {
                let _ = write!(
                    links,
                    "<a href=\"//{e}.{}/#period\" target=\"_blank\" rel=\"noopener\">tokens ↗</a>\
                     <a href=\"/factory/{e}\">details</a>",
                    escape(d)
                );
            }
            None => {
                let _ = write!(links, "<a href=\"/factory/{e}\">tokens</a>");
            }
        }
    }
    format!(
        "<tr><td data-label=\"Factory\"><b>{e}</b>{problem}</td><td data-label=\"Tag\">{tag}</td>\
         <td data-label=\"Priority\">{}</td><td data-label=\"Running\">{}</td>\
         <td data-label=\"Allowance\">{}</td><td data-label=\"Links\">{links}</td></tr>\n",
        escape(&f.priority),
        f.running,
        allowance(f),
    )
}

fn pool_panel(p: &Pool, known: &Known, chat: &[String], domain: Option<&str>) -> String {
    let factories = &p.factories;
    let running: u64 = factories.iter().map(|f| u64::from(f.running)).sum();
    let ceiling = p.ceiling;
    let rows: String = factories
        .iter()
        .map(|f| factory_row(f, known, chat, domain))
        .collect();
    let rows = if rows.is_empty() {
        "<tr><td colspan=\"6\" class=\"quiet\">No factory in this pool.</td></tr>\n".to_owned()
    } else {
        rows
    };
    format!(
        "<section class=\"panel\" id=\"pool-{name}\">\n<div class=\"panel-head\"><h2>Pool {name}</h2>\
         <span>{running} of {ceiling} cycles running · max wait {} s</span></div>\n\
         <div class=\"table-wrap\"><table>\n\
         <thead><tr><th>Factory</th><th>Tag</th><th>Priority</th><th>Running</th>\
         <th>Allowance</th><th>Links</th></tr></thead>\n<tbody>\n{rows}</tbody></table></div>\n</section>\n",
        p.max_wait,
        name = escape(&p.name),
    )
}

/// One factory's page: its name and `usage`, the token panel, drawn already
/// from what that factory may see. No link: it opens in a frame on the
/// factory's own dashboard, where no other page of this site can show.
pub fn factory(name: &str, usage: &str, achievements: &str, milestones: bool) -> String {
    render(&FactoryPage {
        name,
        milestones,
        usage,
        achievements,
    })
}

/// One factory's page. `usage` and `achievements` are panels drawn here.
#[derive(Template)]
#[template(path = "factory.html")]
struct FactoryPage<'a> {
    name: &'a str,
    milestones: bool,
    usage: &'a str,
    achievements: &'a str,
}

/// A managed factory's Milestones view.
#[derive(Template)]
#[template(path = "milestones.html")]
struct Milestones<'a> {
    name: &'a str,
    origin: &'a str,
}

/// A managed factory's Milestones view. Its script draws it from
/// `milestones.json`.
/// `origin` is the factory's own site, where an issue links to its ticket
/// page under `/host/`; without it an issue links to GitHub.
pub fn milestones(name: &str, origin: Option<&str>) -> String {
    render(&Milestones {
        name,
        origin: origin.unwrap_or(""),
    })
}

/// The endpoints a person points a tool at: each pool's base URL and its
/// models. No key and no person: the page has no login. Nothing at all when
/// there are none, so the page never shows a URL that does not answer.
pub fn endpoints(list: &[settings::Endpoint]) -> String {
    if list.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<section class=\"panel endpoints\" id=\"endpoints\"><div class=\"panel-head\">\
         <h2>Endpoints</h2><span>For tools on your own machine</span></div>\n<dl class=\"pad\">",
    );
    for e in list {
        let models = if e.models.is_empty() {
            "no models".to_owned()
        } else {
            e.models
                .iter()
                .map(|m| escape(m))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = write!(
            out,
            "<dt>{}</dt><dd><code>{}</code><br>{models}</dd>",
            escape(&e.pool),
            escape(&e.url)
        );
    }
    out.push_str(
        "</dl>\n<p class=\"lede pad\">Give a tool the base URL and your own key. What you \
         use counts toward your project. Ask the owner for a key: \
         <code>sudo industry developer key &lt;name&gt;</code> on the host.</p></section>\n",
    );
    out
}

/// The optional parts industry runs, as the last `industry status --json`
/// names them under `features`. Nothing at all when it names none: a status
/// from a loop older than the list carries none, and that does not mean
/// everything is off. A factory's own features are its tehas's, not these.
pub fn features(status: Option<&Snapshot>) -> String {
    let names = status.map_or(&[][..], |s| s.features.as_slice());
    if names.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<section class=\"panel features\" id=\"features\"><div class=\"panel-head\">\
         <h2>Features</h2><span>Switched on in industry.toml</span></div>\n<ul class=\"pad\">",
    );
    for n in names {
        let _ = write!(out, "<li><code>{}</code></li>", escape(n));
    }
    out.push_str("</ul></section>\n");
    out
}

/// A menu item for each section of `body` that has an id, named by its
/// first heading, in the order they are drawn.
pub fn tabs(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some(at) = rest.find("<section") {
        rest = &rest[at..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..end];
        rest = &rest[end..];
        let Some(id) = tag
            .split_once(" id=\"")
            .and_then(|(_, v)| v.split_once('"'))
            .map(|(v, _)| v)
        else {
            continue;
        };
        let next = rest.find("<section").unwrap_or(rest.len());
        let Some(name) = rest[..next]
            .split_once("<h2>")
            .and_then(|(_, h)| h.split_once("</h2>"))
            .map(|(h, _)| h)
        else {
            continue;
        };
        // Both are taken from markup this crate drew, so already escaped.
        let _ = write!(out, "<a class=\"tab\" href=\"#{id}\">{name}</a>");
    }
    out
}

/// Bytes as a person reads them, in binary units, as the guard says them.
fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut n = b as f64;
    let mut unit = 0;
    while n >= 1024.0 && unit < UNITS.len() - 1 {
        n /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{b} B")
    } else {
        format!("{n:.1} {}", UNITS[unit])
    }
}

/// The disk guard's panel: whether a hold is in force on the host, and why,
/// and the cycles the guard froze and what its last turn froze and thawed.
/// Nothing when the status says nothing of the disk, as from a loop older
/// than the hold. Every value from the status is escaped, the host's name
/// among them.
fn disk_panel(status: &Snapshot) -> String {
    let Some(d) = &status.disk else {
        return String::new();
    };
    let h = &d.hold;
    let host = d.host.as_deref().map_or_else(
        || "<span class=\"quiet\">a host whose name was not read</span>".to_owned(),
        |n| format!("<b>{}</b>", escape(n)),
    );
    let state = if h.holding {
        "<span class=\"problem\">Hold in force: every factory has a limit of 0. \
         Running cycles go on; no new one starts.</span>"
    } else {
        "No hold: the factories start cycles as the pools allow."
    };
    let fs = h.fs.as_ref().map_or_else(String::new, |f| {
        format!(
            " <code>{}</code>: {} free of {}.",
            escape(&f.mount),
            human_bytes(f.free),
            human_bytes(f.total)
        )
    });
    let stale = if h.stale {
        " <span class=\"problem\">The guard's finding is stale.</span>"
    } else {
        ""
    };
    let mut frozen = String::new();
    for f in &h.frozen {
        let _ = writeln!(
            frozen,
            "<li><span class=\"problem\">Frozen by the guard:</span> <b>{}</b> #{} \
             (<code>{}</code>). It holds its slot and goes on once thawed.</li>",
            escape(&f.factory),
            f.issue,
            escape(&f.container)
        );
    }
    for line in &h.freezes {
        let _ = writeln!(frozen, "<li>{}</li>", escape(line));
    }
    if !frozen.is_empty() {
        frozen = format!("<ul class=\"lede pad\">\n{frozen}</ul>\n");
    }
    let body = format!(
        "<p class=\"lede pad\">{host}:{fs} {state}</p>\n\
         <p class=\"lede pad\">{}.{stale}</p>\n{frozen}",
        escape(&h.why)
    );
    let head = if !h.frozen.is_empty() {
        "frozen"
    } else if h.holding {
        "holding"
    } else {
        "no hold"
    };
    format!(
        "<section class=\"panel\" id=\"disk\">\n<div class=\"panel-head\"><h2>Disk</h2>\
         <span>{head}</span></div>\n{body}</section>\n"
    )
}

/// The landing page: the pools and their ceilings, and each factory with
/// its tag, priority, allowance and why it is held, from `status`, the last
/// `industry status --json`, read at `now`. With `domain`, each factory
/// links to its dashboard and, when it is one of `chat`, to its tab there.
/// The page opens with how long ago industry last turned, then the banners
/// (`alerts::banners`): the disk guard's when a hold or pause is on or not
/// known, and one per factory with alerts. Then the pools with their
/// factories and the token panel, then the line's record and the workshop's
/// liveness side by side, then millwright's activity and the achievements.
/// The panels of `opts` come drawn already. The endpoints, the features
/// industry runs and the disk guard's panel come last.
pub struct Landing {
    /// When the page is drawn, in seconds since the epoch.
    pub now: i64,
    /// The host the page was asked for, which the links are built from.
    pub domain: Option<String>,
    pub usage: String,
    pub activity: String,
    pub achievements: String,
    /// The GitHub login of who is signed in, shown beside Sign out.
    pub login: Option<String>,
}

pub fn landing(
    status: Option<&Snapshot>,
    known: &Known,
    chat: &[String],
    opts: &Landing,
) -> String {
    let mut body = String::new();
    if let Some(at) = status.map(|s| s.at) {
        let _ = writeln!(
            body,
            "<p class=\"lede\">Industry's last turn was {} s ago.</p>",
            opts.now.saturating_sub(at).max(0)
        );
    }
    body.push_str(&crate::alerts::banners(status, opts.now));
    match status {
        None => body.push_str(
            "<section class=\"panel\"><div class=\"panel-head\"><h2>Factories</h2></div>\
             <p class=\"lede pad\">Industry's status has not been read yet. \
             It is read every 30 seconds.</p></section>\n",
        ),
        Some(s) => {
            let pools = &s.pools;
            if pools.is_empty() {
                body.push_str("<p class=\"lede\">No pools.</p>\n");
            }
            for p in pools {
                body.push_str(&pool_panel(p, known, chat, opts.domain.as_deref()));
            }
        }
    }
    body.push_str(&opts.usage);
    let line = crate::record::panel(status, opts.now);
    let liveness = crate::liveness::panel(status, opts.now);
    if line.is_empty() || liveness.is_empty() {
        body.push_str(&line);
        body.push_str(&liveness);
    } else {
        let _ = write!(body, "<div class=\"pair\">\n{line}{liveness}</div>\n");
    }
    body.push_str(&opts.activity);
    body.push_str(&opts.achievements);
    body.push_str(&endpoints(&known.endpoints));
    body.push_str(&features(status));
    // Last: the banner at the top says when a hold or a pause is on.
    if let Some(s) = status {
        body.push_str(&disk_panel(s));
    }
    let domain = opts.domain.as_deref();
    render(&LandingPage {
        // The name, without the port the links keep.
        title: domain.map_or("Industry", |d| d.split(':').next().unwrap_or(d)),
        tabs: &tabs(&body),
        chat: domain.filter(|_| !chat.is_empty()),
        login: opts.login.as_deref(),
        body: &body,
    })
}

/// The landing page. `tabs` and `body` are markup drawn here.
#[derive(Template)]
#[template(path = "landing.html")]
struct LandingPage<'a> {
    title: &'a str,
    tabs: &'a str,
    /// The host the chat site's link is built from, when there is a chat.
    chat: Option<&'a str>,
    login: Option<&'a str>,
    body: &'a str,
}
