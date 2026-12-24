//! The pages and the files they load, built into the binary so the chat
//! needs nothing beside it at run time, and the landing page, drawn here
//! from what `industry status --json` printed last.
//!
//! Each page is an askama template under `assets/`, checked when the crate
//! compiles. The template escapes every value it writes with
//! `site::Html` (`askama.toml`), and a panel built here in code escapes
//! with `escape`, the same function: a factory's problem is text from a log,
//! and must not become markup. Only a field marked `safe` in a template is
//! written as it is, and each such field is markup drawn here.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use askama::Template;

use wire::disk::human;
use wire::{Factory, Pool, View};
use workshop_sync::Known;

/// The release this binary belongs to: the industry crate's version, which
/// is what the release is tagged with. `build.rs` reads it.
pub const VERSION: &str = env!("INDUSTRY_VERSION");

/// A page as its template writes it. The fields are text and numbers, and
/// writing those to a String cannot fail.
fn render(page: &impl Template) -> String {
    page.render().unwrap_or_default()
}

/// One entry of the shell's menu (#2098): the label, where it leads, and
/// whether the page on screen is the one it leads to.
#[derive(Clone, Debug)]
pub struct MenuEntry {
    pub label: String,
    pub href: String,
    pub current: bool,
    /// The plugin's view the entry frames in place of a link, read only,
    /// or None for a link (#2528).
    pub view: Option<PluginFrame>,
}

/// A plugin's view as the bar frames it with `<tehas-plugin-view>`
/// (#2528): the plugin's name, the view site's origin, which with the
/// version and the name gives the plugin's versioned path the page's
/// `frame-src` names, the version, and the
/// address the frame loads there, inside that path. The page
/// gives the element no driver, so every press of the view is refused.
/// The annex is the one whose embedded plugin it is, which the page's
/// relay sends the view's calls to (#2586), and the view its id in the
/// manifest, which the element tells the view on `ready` (#2587).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginFrame {
    pub name: String,
    pub origin: String,
    /// The version the view site serves the plugin's files under now.
    pub version: String,
    pub src: String,
    pub annex: String,
    pub view: String,
}

/// The theme a framed view is told on `ready`: the pages' own, the name
/// of [`site::theme::THEME_NAME`] between `theme-` and `.css` (#2587).
pub const VIEW_THEME: &str = "beesknees26";

/// The locale a framed view is told on `ready`: the pages' `lang`.
pub const VIEW_LOCALE: &str = "en";

/// The shell's bar as the frame draws it (#2098): the menu the core views
/// and the parts' kept lists make, and the person, or nothing where the
/// page does not know one. A frame passes `None` and draws no bar: the
/// dock that frames it has its own.
#[derive(Clone, Debug)]
pub struct Shell {
    pub entries: Vec<MenuEntry>,
    pub login: Option<String>,
    /// The name's first letter, uppercased: the round sign before it.
    pub initial: String,
    /// Whether an entry frames a plugin's view: the page then loads the
    /// element that frames it (#2528).
    pub framed: bool,
}

impl Shell {
    /// The bar for `login` over the menu `entries`.
    pub fn bar(login: Option<&str>, entries: Vec<MenuEntry>) -> Shell {
        Shell {
            framed: entries.iter().any(|e| e.view.is_some()),
            entries,
            login: login.map(str::to_owned),
            initial: login
                .and_then(|l| l.chars().next())
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default(),
        }
    }
}

/// The chat page.
#[derive(Template)]
#[template(path = "chat.html")]
struct Chat<'a> {
    login: &'a str,
    shell: Option<&'a Shell>,
}

/// The chat page. Its script draws everything above the foot, and shows
/// `login`, who is signed in, beside Sign out.
pub fn chat(login: Option<&str>, shell: Option<&Shell>) -> String {
    render(&Chat {
        login: login.unwrap_or(""),
        shell,
    })
}

/// Where a ticket page is served: on the chat site, `/<factory>/ticket/<n>`,
/// or at the root of the factory's host site (spec
/// `docs/specs/2026-11-08-host-bridge.md`). The page names its API by where
/// it is, so one script serves both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TicketHome {
    Chat,
    Host,
}

impl TicketHome {
    /// The API of `factory`'s ticket `issue` here.
    fn api(self, factory: &str, issue: u64) -> String {
        match self {
            TicketHome::Chat => format!("/api/{factory}/ticket/{issue}"),
            TicketHome::Host => format!("/api/ticket/{issue}"),
        }
    }
}

/// The ticket page of `factory`'s issue `issue` on the chat site: the
/// skeleton of its parts, which its stream fills with the parts the server
/// renders (`ticket_parts`), chat included; `login` is who is signed in.
pub fn ticket(factory: &str, issue: u64, login: Option<&str>, shell: Option<&Shell>) -> String {
    ticket_at(TicketHome::Chat, factory, issue, login, shell)
}

/// A ticket page: on the chat site or a host site.
#[derive(Template)]
#[template(path = "ticket.html")]
struct Ticket<'a> {
    factory: &'a str,
    issue: u64,
    api: String,
    login: Option<&'a str>,
    shell: Option<&'a Shell>,
}

/// The ticket page of `factory`'s issue `issue` at `home`.
pub fn ticket_at(
    home: TicketHome,
    factory: &str,
    issue: u64,
    login: Option<&str>,
    shell: Option<&Shell>,
) -> String {
    render(&Ticket {
        factory,
        issue,
        api: home.api(factory, issue),
        login,
        shell,
    })
}

/// The sign-in page.
#[derive(Template)]
#[template(path = "signin.html")]
struct Signin<'a> {
    href: &'a str,
    shell: Option<&'a Shell>,
}

/// The sign-in page: a large tehas logo and one button, whose link is
/// `href`, the start of GitHub's sign-in.
pub fn signin(href: &str, shell: Option<&Shell>) -> String {
    render(&Signin { href, shell })
}

/// The room's stub (#2098): the shell's own answer where spec 7.2's list
/// names the room. Plain and not available, never a pretence of content:
/// the room's view is #2103's to draw.
#[derive(Template)]
#[template(path = "room.html")]
struct Room<'a> {
    shell: Option<&'a Shell>,
}

/// The room's stub page.
pub fn room(shell: Option<&Shell>) -> String {
    render(&Room { shell })
}

/// The page of a view an annex's embedded plugin opens as a page (#2587).
#[derive(Template)]
#[template(path = "view.html")]
struct ViewPage<'a> {
    shell: Option<&'a Shell>,
    frame: &'a PluginFrame,
    frame_label: &'a str,
    part: Option<&'a str>,
    scripts: bool,
}

/// The page of `frame`, a view opened as a page, under `label`: one frame
/// the size of the page, told `part`, the factory it was opened for, when
/// there is one. The element's script and the relay load here unless the
/// bar loads them.
pub fn view_page(
    frame: &PluginFrame,
    label: &str,
    part: Option<&str>,
    shell: Option<&Shell>,
) -> String {
    render(&ViewPage {
        scripts: !shell.is_some_and(|s| s.framed),
        shell,
        frame,
        frame_label: label,
        part,
    })
}

/// A file the pages load, by its path: its type and its bytes. Scripts and
/// styles are named by a hash of their bytes ([`crate::assets`]). The pages
/// have no import map, so a script another imports is also served at the
/// path the import asks for, under its plain name
/// ([`crate::assets::PLAIN`]); the fonts,
/// the favicon and the wordmark keep their names. The theme, its fonts, the
/// favicon and the wordmark are the pinned tehas release's ([`site::theme`]), and the theme names its
/// fonts under `/fonts/`, where this server keeps them. The dashboard's
/// stylesheet is served as only the rules the pages share with it, the bytes
/// its name holds the hash of.
pub fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    static THEME: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| site::theme::theme_at("/fonts/"));
    static PAGES: std::sync::LazyLock<Option<String>> =
        std::sync::LazyLock::new(|| site::theme::pages().ok());
    if path == crate::assets::THEME_BEESKNEES26_CSS {
        return Some(("text/css; charset=utf-8", THEME.as_bytes()));
    }
    if path == crate::assets::PAGES_CSS {
        let css = PAGES.as_deref()?;
        return Some(("text/css; charset=utf-8", css.as_bytes()));
    }
    if let Some(a) = crate::assets::FILES.iter().find(|a| a.path == path) {
        return Some((a.kind, a.bytes));
    }
    if let Some((_, to)) = crate::assets::PLAIN.iter().find(|(p, _)| *p == path) {
        return asset(to);
    }
    if path == "/favicon.svg" {
        return Some(("image/svg+xml", site::theme::FAVICON));
    }
    if path == "/tehas-logotype.svg" {
        return Some(("image/svg+xml", site::theme::LOGOTYPE));
    }
    site::theme::font_file(path.strip_prefix("/fonts/")?)
}

/// `path` names a file by the hash of its bytes, on any site: its bytes
/// never change, so a browser may keep it for good.
pub fn hashed(path: &str) -> bool {
    crate::assets::FILES.iter().any(|a| a.path == path)
}

/// The files the ticket page loads, the only ones a host site serves: the
/// chat site's, at the same paths. Its scripts are the ones `ticket.js`
/// imports ([`crate::assets::TICKET_JS_IMPORTS`]).
const TICKET_ASSETS: [&str; 7] = [
    crate::assets::PAGES_CSS,
    crate::assets::THEME_INDUSTRY_CSS,
    crate::assets::CHAT_CSS,
    crate::assets::TICKET_CSS,
    crate::assets::TICKET_JS,
    "/favicon.svg",
    "/tehas-logotype.svg",
];

/// The ticket page's files as a host site serves them: [`TICKET_ASSETS`],
/// the scripts it imports, the theme and its fonts, at the root, as on the
/// chat site.
pub fn ticket_asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    let shown = TICKET_ASSETS.contains(&path)
        || crate::assets::TICKET_JS_IMPORTS.contains(&path)
        || path == crate::assets::THEME_BEESKNEES26_CSS
        || path.starts_with("/fonts/");
    if !shown {
        return None;
    }
    asset(path)
}

/// `s` as HTML text, safe in an element and in a quoted attribute.
pub use site::escape;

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
/// the ticket's page in the shell, `<landing origin>/f/<factory>/t/<n>`
/// (#2098, spec `docs/specs/2026-12-01-ui-layer.md`), which links on to
/// GitHub; not the factory site's `/host/ticket/<n>`, which only redirects
/// there. Without one, as when no sign-in is set up, no link: a ticket's
/// address on its own site is the ports' link (#1950). Only a factory with
/// a repository in `repos` is in `[workshop]` and so has ticket pages; any
/// other has no link.
#[derive(Clone, Copy, Debug)]
pub struct TicketLinks<'a> {
    /// The landing site's origin, as `auth::Sites::site(false)` gives it.
    pub landing: Option<&'a str>,
    /// Each factory's `owner/name`.
    pub repos: &'a BTreeMap<String, String>,
}

impl TicketLinks<'_> {
    /// The address of `factory`'s ticket `issue`, if it has one.
    pub fn href(&self, factory: &str, issue: u64) -> Option<String> {
        self.repos.get(factory)?;
        let landing = self.landing?;
        settings::is_name(factory).then(|| {
            let path = crate::web::shell_ticket_path(factory, &issue.to_string());
            format!("{}{path}", landing.trim_end_matches('/'))
        })
    }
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

fn factory_row(
    f: &Factory,
    known: &Known,
    chat: &[String],
    domain: Option<&str>,
    obeya: Option<&ObeyaLinks>,
) -> String {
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
    if let Some(o) = obeya.filter(|o| o.factories.contains(name)) {
        let _ = write!(
            links,
            "<a href=\"{}/f/{e}/\" target=\"_blank\" rel=\"noopener\">Obeya ↗</a>",
            escape(&o.origin)
        );
    }
    if known.factories.contains(name) {
        // Token spend is shown here only, not on the dashboard (#829).
        let _ = write!(links, "<a href=\"/factory/{e}\">tokens</a>");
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

fn pool_panel(
    p: &Pool,
    running: u64,
    known: &Known,
    chat: &[String],
    domain: Option<&str>,
    obeya: Option<&ObeyaLinks>,
) -> String {
    let factories = &p.factories;
    let ceiling = p.ceiling;
    let rows: String = factories
        .iter()
        .map(|f| factory_row(f, known, chat, domain, obeya))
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
pub fn factory(
    name: &str,
    usage: &str,
    achievements: &str,
    milestones: bool,
    shell: Option<&Shell>,
) -> String {
    render(&FactoryPage {
        name,
        milestones,
        usage,
        achievements,
        shell,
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
    shell: Option<&'a Shell>,
}

/// A managed factory's Milestones view.
#[derive(Template)]
#[template(path = "milestones.html")]
struct Milestones<'a> {
    name: &'a str,
    /// Where the factory's tickets open in the shell, without the number;
    /// empty where they have no page there.
    tickets: &'a str,
    /// The read-only form the dashboard frames: no presses, and links open
    /// in a new tab.
    frame: bool,
    shell: Option<&'a Shell>,
}

/// A managed factory's Milestones view. Its script draws it from
/// `milestones.json`.
/// `tickets` is where the factory's tickets open in the shell, the landing
/// origin and `/f/<factory>/t/` (#2098), which an issue's number ends;
/// without it an issue links to GitHub.
pub fn milestones(name: &str, tickets: Option<&str>, shell: Option<&Shell>) -> String {
    render(&Milestones {
        name,
        tickets: tickets.unwrap_or(""),
        frame: false,
        shell,
    })
}

/// The read-only Releases view the factory's dashboard frames in its dock.
/// Its script draws it from `releases.json`, and links an issue as
/// [`milestones`] does.
pub fn releases(name: &str, tickets: Option<&str>, shell: Option<&Shell>) -> String {
    render(&Milestones {
        name,
        tickets: tickets.unwrap_or(""),
        frame: true,
        shell,
    })
}

/// The endpoints a person points a tool at: each pool's base URL and its
/// models. No key and no person: the page has no login. Nothing at all when
/// there are none, so the page never shows a URL that does not answer.
pub fn endpoints(list: &[settings::view::Endpoint]) -> String {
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
pub fn features(status: Option<&View>) -> String {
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

/// The disk guard's panel: whether a hold is in force on the host, and why.
/// Nothing when the status says nothing of the disk, as from a loop older
/// than the hold. Every value from the status is escaped, the host's name
/// among them.
fn disk_panel(status: &View) -> String {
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
            human(f.free),
            human(f.total)
        )
    });
    let stale = if h.stale {
        " <span class=\"problem\">The guard's finding is stale.</span>"
    } else {
        ""
    };
    let body = format!(
        "<p class=\"lede pad\">{host}:{fs} {state}</p>\n\
         <p class=\"lede pad\">{}.{stale}</p>\n",
        escape(&h.why)
    );
    let head = if h.holding { "holding" } else { "no hold" };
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
/// (`alerts::banners`): the disk guard's when a hold is on or not known,
/// and one per factory with alerts. Then the pools with their
/// factories and the token panel, then the line's record and the workshop's
/// liveness side by side, then millwright's activity and the achievements.
/// The panels of `opts` come drawn already. The endpoints, the features
/// industry runs and the disk guard's panel come last.
pub struct Landing {
    /// When the page is drawn, in seconds since the epoch.
    pub now: i64,
    /// The host the page was asked for, which the links are built from.
    pub domain: Option<String>,
    /// What the person who reads the page may read.
    pub reading: Reading,
    pub usage: String,
    pub activity: String,
    pub achievements: String,
    /// The GitHub login of who is signed in, shown beside Sign out.
    pub login: Option<String>,
    /// Obeya, when it runs: each factory it is on for links to it.
    pub obeya: Option<ObeyaLinks>,
    /// The shell's bar over the page (#2098).
    pub shell: Option<Shell>,
}

/// What the landing page says of the factories it is drawn for beside their
/// panels. By default they are all that there are.
#[derive(Default)]
pub struct Reading {
    /// The cycles each pool runs, also those of factories left out.
    pub running: BTreeMap<String, u64>,
    /// Whether there are factories and the person may read none of them.
    pub none: bool,
    /// Whether something of the person's rights is not known yet.
    pub asking: bool,
}

/// What the page says while a right is not known. It never says of which
/// factory, or of how many.
pub const ASKING: &str = "Industry is still finding out which factories you may read. \
                          What is missing comes by itself.";

/// Where Obeya is, `[annex.obeya] url`, and the factories it is on for.
pub struct ObeyaLinks {
    pub origin: String,
    pub factories: BTreeSet<String>,
}

pub fn landing(status: Option<&View>, known: &Known, chat: &[String], opts: &Landing) -> String {
    let mut body = String::new();
    if opts.reading.asking {
        // The page's script looks again while this stands (landing.js).
        let _ = writeln!(
            body,
            "<p class=\"lede\" id=\"asking\" role=\"status\">{ASKING}</p>"
        );
    }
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
            if opts.reading.none && !opts.reading.asking {
                body.push_str("<p class=\"lede\">No factory here that you may read.</p>\n");
            } else if pools.is_empty() && !opts.reading.asking {
                body.push_str("<p class=\"lede\">No pools.</p>\n");
            }
            for p in pools {
                let kept = opts.reading.running.get(&p.name).copied();
                body.push_str(&pool_panel(
                    p,
                    kept.unwrap_or_else(|| p.running()),
                    known,
                    chat,
                    opts.domain.as_deref(),
                    opts.obeya.as_ref(),
                ));
            }
        }
    }
    body.push_str(&opts.usage);
    let line = crate::record::panel(status, opts.now);
    let liveness = crate::liveness_panel::panel(status, opts.now);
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
    // Last: the banner at the top says when a hold is on.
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
        shell: opts.shell.as_ref(),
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
    shell: Option<&'a Shell>,
}
