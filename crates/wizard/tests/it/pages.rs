//! The wizard's page as it is served: its HTML, script and styles read as
//! text. What the page does in a browser, its layout above all, is checked
//! by `assets/wizard.test.html`.

use crate::common;
use testing::fake_http as fake;

use std::sync::Arc;

use bytes::Bytes;
use common::Shared;
use http_body_util::{BodyExt, Full};
use hyper::{HeaderMap, Request};
use settings::WizardLimits;
use wizard::Secret;
use wizard::Workshop;
use wizard::web;
use wizard::web::App;

const LANDING: &str = "http://industry.example.org";

struct Served {
    status: u16,
    headers: HeaderMap,
    text: String,
    bytes: Bytes,
}

struct Site {
    app: Arc<App<Shared>>,
    _dir: testing::TestDir,
}

fn site() -> Site {
    let dir = testing::TestDir::new("wizard-pages");
    let github = fake::start();
    let f = Workshop::new("http://127.0.0.1:9", LANDING, Secret::new("k")).unwrap();
    let mut app = App::new(
        Shared::default(),
        common::store(&dir),
        f,
        WizardLimits::default(),
    );
    let (tools, _) = common::tools(&dir, &github.url);
    app.add("acme", tools, Some("http://acme.example.org".to_owned()));
    Site {
        app: Arc::new(app),
        _dir: dir,
    }
}

impl Site {
    async fn get(&self, path: &str) -> Served {
        self.get_with(path, &[]).await
    }

    async fn get_with(&self, path: &str, headers: &[(&str, &str)]) -> Served {
        let mut req = Request::get(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = req.body(Full::new(Bytes::new())).unwrap();
        let res = Arc::clone(&self.app).handle(req).await;
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        Served {
            status,
            headers,
            text: String::from_utf8_lossy(&bytes).into_owned(),
            bytes,
        }
    }

    /// The page, its scripts and its styles, as served: the scripts are
    /// the page's own, the dock's island, and the island's model, render
    /// module, store and wire module, one after the other.
    async fn all(&self) -> (String, String, String) {
        let html = self.get("/f/acme").await;
        let css = self.get(web::WIZARD_CSS).await;
        let mut js = String::new();
        for path in SCRIPTS {
            let s = self.get(path).await;
            assert_eq!(s.status, 200, "{path}");
            js.push_str(&s.text);
        }
        for s in [&html, &css] {
            assert_eq!(s.status, 200);
        }
        (html.text, js, css.text)
    }
}

/// The wizard's own scripts, by the names that hold their hashes.
const SCRIPTS: [&str; 6] = [
    web::WIZARD_JS,
    web::INDUSTRY_WIZARD_JS,
    web::INDUSTRY_WIZARD_MODEL_JS,
    web::INDUSTRY_WIZARD_RENDER_JS,
    web::INDUSTRY_WIZARD_STATE_JS,
    web::INDUSTRY_WIZARD_WIRE_JS,
];

/// The text of the function `name` in `js`, up to the next one, or to its
/// closing brace for a function at the top of a module. Enough for scripts
/// written one function after another.
fn function<'a>(js: &'a str, name: &str) -> &'a str {
    let start = js
        .find(&format!("function {name}("))
        .unwrap_or_else(|| panic!("no function {name}"));
    let line = js[..start].rfind('\n').map_or(0, |n| n + 1);
    let top = matches!(
        &js[line..start],
        "" | "export " | "async " | "export async "
    );
    let rest = &js[start + 1..];
    if top {
        let end = rest.find("\n}\n").map_or(js.len(), |e| start + 1 + e + 2);
        return &js[start..end];
    }
    let end = [
        "\n  function ",
        "\n  async function ",
        "\n  const ",
        "\n  // ",
    ]
    .iter()
    .filter_map(|m| rest.find(m))
    .min()
    .map_or(js.len(), |e| start + 1 + e);
    &js[start..end]
}

#[tokio::test]
async fn the_page_names_no_label() {
    let (html, js, css) = site().all().await;
    for (name, text) in [("html", &html), ("js", &js), ("css", &css)] {
        assert!(
            !text.to_lowercase().contains("tehas:"),
            "{name} names a label"
        );
        assert!(!text.contains('\u{2014}'), "{name} has an em dash");
    }
}

#[tokio::test]
async fn the_page_is_served_with_its_files_and_no_inline_code() {
    let s = site();
    let page = s.get("/f/acme").await;
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    // No script inside the page, not even an import map.
    assert!(csp.contains("script-src 'self';"), "{csp}");
    assert!(csp.contains("style-src 'self';"), "{csp}");
    assert!(csp.contains("connect-src 'self';"), "{csp}");
    assert!(
        csp.ends_with("frame-ancestors http://acme.example.org"),
        "{csp}"
    );
    assert!(!csp.contains("unsafe-inline"), "{csp}");
    assert!(!csp.contains("sha256-"), "{csp}");
    let html = &page.text;
    // What the page's module imports, preloaded, then the module, and the
    // stylesheets, all from here, and no code inline.
    assert_eq!(html.matches("<script").count(), 1);
    assert!(!html.contains("importmap"));
    let mut scripts = String::new();
    for path in web::WIZARD_JS_IMPORTS {
        scripts.push_str(&format!("<link rel=\"modulepreload\" href=\"{path}\">\n"));
    }
    scripts.push_str(&format!(
        "<script type=\"module\" src=\"{}\"></script>",
        web::WIZARD_JS
    ));
    assert!(html.contains(&scripts), "{html}");
    for want in [
        "/assets/industry-wizard.js",
        "/assets/industry-wizard.render.js",
        "/crates/workshop/assets/kit.js",
        "/vendor/tehas/host/fun/kit/island.js",
        "/vendor/tehas/host/fun/kit/vendor/solid.js",
    ] {
        assert!(web::WIZARD_JS_IMPORTS.contains(&want), "{want}");
    }
    assert!(html.contains(&format!(
        "<link rel=\"stylesheet\" href=\"{}\">",
        web::WIZARD_CSS
    )));
    assert!(!html.contains("<style"));
    assert!(!html.contains(" style="));
    let handler = html.match_indices(" on").any(|(at, _)| {
        let name: String = html[at + 3..]
            .chars()
            .take_while(char::is_ascii_lowercase)
            .collect();
        !name.is_empty() && html[at + 3 + name.len()..].starts_with('=')
    });
    assert!(!handler, "an inline handler");
    let js = s.get(web::WIZARD_JS).await;
    assert_eq!(js.headers["content-type"], "text/javascript; charset=utf-8");
    let css = s.get(web::WIZARD_CSS).await;
    assert_eq!(css.headers["content-type"], "text/css; charset=utf-8");
    for a in [&js, &css] {
        assert_eq!(a.headers["x-content-type-options"], "nosniff");
        // Each name holds a hash of the bytes, so a browser keeps it.
        assert_eq!(
            a.headers["cache-control"],
            "public, max-age=31536000, immutable"
        );
    }
    // Every script an import asks for is answered at that path under its
    // plain name, checked before each use, and costs a 304 while the same.
    for (path, _) in web::PLAIN {
        let a = s.get(path).await;
        assert_eq!(a.status, 200, "{path}");
        assert_eq!(a.headers["content-type"], "text/javascript; charset=utf-8");
        assert_eq!(a.headers["x-content-type-options"], "nosniff");
        assert_eq!(a.headers["cache-control"], "no-cache", "{path}");
        let tag = a.headers["etag"].to_str().unwrap().to_owned();
        let again = s.get_with(path, &[("if-none-match", &tag)]).await;
        assert_eq!(again.status, 304, "{path}");
        assert!(again.bytes.is_empty(), "{path}");
    }
    // The shared helpers, the workshop's, and no copy of them here.
    let kit = s.get("/crates/workshop/assets/kit.js").await;
    assert_eq!(kit.text, include_str!("../../../workshop/assets/kit.js"));
    let (_, all, _) = s.all().await;
    assert!(all.contains("Kit.ago(") && !all.contains("function ago("));
    // The page names no file by a fixed name, and the old reader is gone.
    for fixed in [
        "/assets/wizard.js",
        "/assets/kit.js",
        "/assets/wizard.css",
        "/assets/stream.js",
    ] {
        assert!(!html.contains(&format!("\"{fixed}")), "{fixed}");
        assert_eq!(s.get(fixed).await.status, 404, "{fixed}");
    }
    // The scripts set no style attribute, which the policy would refuse.
    assert!(!all.contains("setAttribute(\"style\""));
    assert!(!all.contains("innerHTML"));
    assert_eq!(s.get("/assets/other.js").await.status, 404);
    assert_eq!(
        s.get("/vendor/tehas/host/fun/kit/other.js").await.status,
        404
    );
}

#[tokio::test]
async fn scripts_and_styles_go_out_gzip_to_a_browser_that_takes_it() {
    let s = site();
    let gzip = [("accept-encoding", "gzip")];
    let plain = include_bytes!("../../assets/wizard.js");
    let js = s.get_with(web::WIZARD_JS, &gzip).await;
    assert_eq!(js.status, 200);
    assert_eq!(js.headers["content-encoding"], "gzip");
    assert_eq!(js.headers["vary"], "accept-encoding");
    assert_eq!(
        js.headers["cache-control"],
        "public, max-age=31536000, immutable"
    );
    assert_eq!(js.bytes, site::gzip::gzip(plain).unwrap());

    let theme = s.get_with(web::THEME_BEESKNEES26_CSS, &gzip).await;
    let rewritten = site::theme::theme_at("/assets/");
    assert_eq!(theme.headers["content-encoding"], "gzip");
    assert_eq!(theme.bytes, site::gzip::gzip(rewritten.as_bytes()).unwrap());

    let js = s.get(web::WIZARD_JS).await;
    assert!(js.headers.get("content-encoding").is_none());
    assert_eq!(js.headers["vary"], "accept-encoding");
    assert_eq!(&js.bytes[..], plain);

    // A font is compressed already, and a page is not packed here.
    for path in ["/assets/IBMPlexSans-400.woff2", "/f/acme"] {
        let a = s.get_with(path, &gzip).await;
        assert_eq!(a.status, 200, "{path}");
        assert!(a.headers.get("content-encoding").is_none(), "{path}");
    }
}

#[tokio::test]
async fn the_page_wears_the_factory_s_theme() {
    let s = site();
    let page = s.get("/f/acme").await;
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("font-src 'self';"), "{csp}");
    // The theme first, the kit's rules, industry's additions to the
    // theme, then the page's own.
    let links = format!(
        "<link rel=\"stylesheet\" href=\"{}\">\n<link rel=\"stylesheet\" href=\"{}\">\n<link rel=\"stylesheet\" href=\"{}\">\n<link rel=\"stylesheet\" href=\"{}\">",
        web::THEME_BEESKNEES26_CSS,
        web::KIT_CSS,
        web::THEME_INDUSTRY_CSS,
        web::WIZARD_CSS
    );
    assert!(page.text.contains(&links), "{}", page.text);
    let theme = s.get(web::THEME_BEESKNEES26_CSS).await;
    assert_eq!(theme.status, 200);
    assert_eq!(theme.headers["content-type"], "text/css; charset=utf-8");
    assert_eq!(theme.text, site::theme::theme_at("/assets/"));
    let added = s.get(web::THEME_INDUSTRY_CSS).await;
    assert_eq!(
        added.text,
        include_str!("../../../workshop/assets/theme-industry.css")
    );
    for (name, bytes) in site::theme::FONTS {
        let font = s.get(&format!("/assets/{name}")).await;
        assert_eq!(font.status, 200, "{name}");
        assert_eq!(font.headers["content-type"], "font/woff2", "{name}");
        assert_eq!(font.headers["cache-control"], "max-age=3600", "{name}");
        assert_eq!(font.bytes, bytes, "{name}");
    }
    assert_eq!(s.get("/assets/IBMPlex-OFL.txt").await.status, 200);
    // Its colours are the theme's tokens: no palette of its own.
    let css = s.get(web::WIZARD_CSS).await.text;
    assert!(!css.contains(":root"), "{css}");
    assert!(!css.contains('#'), "a colour of its own: {css}");
    assert!(!css.contains("@keyframes"), "{css}");
}

#[tokio::test]
async fn file_it_is_not_among_the_chips() {
    let (html, js, _) = site().all().await;
    // The button is in the page, in its own bar, after the chat's log.
    let bar = html.find("id=\"filebar\"").expect("the file bar");
    let log = html.find("id=\"log\"").expect("the log");
    assert!(log < bar);
    let button = html
        .find(">File it on GitHub</button>")
        .expect("the button");
    assert!(bar < button);
    // Under the typing box, as the mockup has it.
    let typing = html.find("id=\"box\"").expect("the typing box");
    assert!(typing < bar);
    let between = &html[log..bar];
    assert!(!between.contains("File it"));
    // The dock draws it once, in its bar after the box, and never as a
    // chip or a bubble: the model, which makes those, never says it.
    assert_eq!(js.matches("File it on GitHub").count(), 1);
    let drawn = js
        .find(">File it on GitHub</button>")
        .expect("the drawn button");
    assert!(js[..drawn].rfind("id=\"filebar\"") > js[..drawn].rfind("id=\"box\""));
    let model = include_str!("../../assets/industry-wizard.model.js");
    assert!(!model.contains("File it") && !model.contains("fileIt"));
    assert!(!function(&js, "choiceBlock").contains("file"));
}

#[tokio::test]
async fn typing_yes_does_not_file() {
    let (_, js, _) = site().all().await;
    // One call files, in the one function the button runs.
    assert_eq!(js.matches("/file\"").count(), 1, "one call files");
    assert!(function(&js, "fileIt").contains("/file\""));
    assert!(js.contains("onClick=${fileIt}>File it on GitHub</button>"));
    assert_eq!(js.matches("fileIt").count(), 2, "only the button runs it");
    // Sending what was typed only says it.
    let send = function(&js, "send");
    assert!(send.contains("await say(text, true)"));
    let say = function(&js, "say");
    assert!(say.contains("/say\""));
    for f in [send, say] {
        assert!(!f.contains("fileIt"));
        assert!(!f.contains("/file"));
        assert!(!f.to_lowercase().contains("yes"));
    }
}

#[tokio::test]
async fn a_chip_press_says_its_text() {
    let (_, js, _) = site().all().await;
    let chips = function(&js, "choiceBlock");
    // Each choice, and "No, something new", says its own words.
    assert!(chips.contains("({ label: c, act: \"say\", arg: c })"));
    assert!(chips.contains("{ label: NOT_THIS, act: \"say\", arg: NOT_THIS }"));
    assert!(js.contains("const NOT_THIS = \"No, something new\";"));
    assert!(js.contains("say: (text) => say(text, false),"));
    assert!(!chips.contains("file"));
    // Drawn under the wizard's latest answer, from the line's choices.
    assert!(function(&js, "talkBlocks").contains("choiceBlock(l.choices, l.issue, link)"));
}

#[tokio::test]
async fn an_issue_to_go_to_is_a_link_not_words() {
    let (html, js, _) = site().all().await;
    // The ticket's page in the shell, on the landing site (#2098).
    assert!(
        html.contains("issue=\"http://industry.example.org/f/acme/t/{n}\""),
        "{html}"
    );
    assert!(!html.contains("/host/ticket"), "{html}");
    let chips = function(&js, "choiceBlock");
    assert!(chips.contains("block.issue = { href, text: `Go to issue #${issue} instead` }"));
    assert!(js.contains(
        "<a class=\"chip go\" href=${b.issue.href} target=\"_blank\" rel=\"noopener noreferrer\">${b.issue.text}</a>"
    ));
    // The link is drawn from the number alone: nothing it says is sent.
    let href = function(&js, "issueHref");
    assert!(href.contains("Number.isInteger(n)"));
    assert!(href.contains("link.replace(\"{n}\", String(n))"));
}

#[test]
fn an_issue_opens_in_the_shell_else_on_github() {
    use wizard::web::issue_link;
    // The ticket's page in the shell, on the landing site, whatever the
    // landing site is named, and not the factory site's old address, which
    // only redirects there (#2098).
    assert_eq!(
        issue_link("acme", "acme/app", LANDING),
        "http://industry.example.org/f/acme/t/{n}"
    );
    assert_eq!(
        issue_link("acme", "acme/app", "https://industry.example.org:8443/"),
        "https://industry.example.org:8443/f/acme/t/{n}"
    );
    assert_eq!(
        issue_link("acme", "acme/app", "http://landing.example.org"),
        "http://landing.example.org/f/acme/t/{n}"
    );
    // No landing origin, or a factory name that is no path segment of
    // the shell's: GitHub.
    for (factory, landing) in [("acme", ""), ("acme", "not an origin"), ("Acme/x", LANDING)] {
        assert_eq!(
            issue_link(factory, "acme/app", landing),
            "https://github.com/acme/app/issues/{n}",
            "{factory} {landing}"
        );
    }
    // Nowhere safe: no link at all.
    for repo in ["evil.com/x", "acme/..", "acme"] {
        assert_eq!(issue_link("acme", repo, ""), "", "{repo}");
    }
}

#[tokio::test]
async fn only_the_version_shown_is_sent() {
    let (_, js, _) = site().all().await;
    for f in ["say", "change", "fileIt"] {
        assert!(
            function(&js, f).contains("version: S.shown"),
            "{f} sends the version shown"
        );
    }
    assert!(!js.contains("S.version"));
    // A newer one only reads the draft again, and holds back filing.
    let newer = function(&js, "newer");
    assert!(newer.contains("A.behind()"));
    assert!(newer.contains("reload()"));
    assert!(function(&js, "canFile").contains("!s.behind"));
    assert!(function(&js, "fileIt").contains("if (filingNow || !canFile(S, false)) return;"));
    // Only a drawn snapshot moves the version shown on.
    assert!(function(&js, "load").contains("A.loaded(loaded(S.draft, S.last, r.body));"));
    assert!(js.contains("d.shown = got.draft.version;"));
}

#[tokio::test]
async fn the_review_shows_what_is_filed() {
    let (_, js, _) = site().all().await;
    let review = function(&js, "reviewBlocks");
    assert!(review.contains(
        "\"This is exactly what would be filed.\", audience || \"\", \"Change anything by telling me.\""
    ));
    assert!(review.contains("shaped: SHAPED"));
    assert!(js.contains("<p class=\"muted\">${b.shaped}</p>"));
    // The words workshop's `wizard_api::SHAPED` starts every body with.
    assert!(js.contains("const SHAPED = \"Shaped with the ticket wizard.\";"));
}

#[tokio::test]
async fn no_review_chip_or_card_without_a_title() {
    let (_, js, _) = site().all().await;
    let talk = function(&js, "talkBlocks");
    // A card walked back clears the title, and with it the review.
    assert!(talk.contains(
        "else if (draft.title) out.push({ t: \"chips\", presses: [{ label: \"Review ticket\", act: \"review\" }] });"
    ));
    assert!(talk.contains("l.who === \"card\" && l === lastCard && draft.title"));
    assert!(function(&js, "canFile").contains("!!s.draft.title"));
}

#[tokio::test]
async fn discard_all_asks_with_the_count() {
    let (_, js, _) = site().all().await;
    let ask = function(&js, "discardAllAsk");
    assert!(function(&js, "askDiscardAll").contains("A.ask(discardAllAsk(S.me.drafts.length));"));
    assert!(ask.contains("Discard all ${n} ${drafts(n)}?"));
    assert!(
        ask.contains("They were never filed, so nothing changes on GitHub. This can't be undone.")
    );
    assert!(ask.contains("\"Keep them\""));
    assert!(ask.contains("`Discard all ${n}`"));
    // The count it asked about goes with the call, so a list that changed
    // in between is refused.
    assert!(ask.contains("act: \"discardAll\", arg: n"));
    assert!(function(&js, "discardAll").contains("\"drafts/discard-all\", { count: n }"));
}

#[tokio::test]
async fn close_says_nothing_was_filed() {
    let (html, js, _) = site().all().await;
    assert!(html.contains("<button id=\"close\""));
    let leave = function(&js, "leaveAsk");
    assert!(function(&js, "askLeave").contains("A.ask(leaveAsk(S.draft.id));"));
    assert!(leave.contains("Nothing has been filed. Nothing goes to GitHub."));
    for b in ["\"Throw it away\"", "\"Keep it for later\"", "\"Stay\""] {
        assert!(leave.contains(b), "{b}");
    }
}

#[tokio::test]
async fn cannot_file_is_said_before_starting() {
    let (_, js, _) = site().all().await;
    let start = function(&js, "startBlocks");
    // The notice comes first, and without can_file there is no way to start.
    let notice = start.find("me.notice").expect("the notice");
    let kinds = start.find("kindBlocks(").expect("the kinds");
    assert!(notice < kinds);
    assert!(start.contains("if (me.can_file) presses.push("));
    assert!(start.contains("} else if (me.can_file) {"));
    assert!(function(&js, "kindBlocks").contains("Something new or better"));
    assert!(function(&js, "kindBlocks").contains("Something is broken"));
}

#[tokio::test]
async fn the_page_takes_a_code_only_from_the_landing_origin() {
    let (html, js, _) = site().all().await;
    // The landing origin comes from the config, into the page.
    assert!(html.contains(&format!(" landing=\"{LANDING}\"")));
    assert!(html.contains(" factory=\"acme\""));
    assert!(
        !js.contains("http://"),
        "no origin is written into the script"
    );
    assert!(
        !js.contains("https://"),
        "no origin is written into the script"
    );
    let take = function(&js, "onMessage");
    assert!(take.contains("event.origin !== landing"));
    assert!(take.contains("event.source !== signin.popup"));
    assert!(take.contains("\"session\", { code, verifier }"));
    // The pop-up is the landing site's, with this page's origin and a
    // challenge of a verifier made here.
    let open = function(&js, "signIn");
    assert!(open.contains("signinUrl(landing, location.origin, challengeOf(verifier))"));
    assert!(open.contains("crypto.getRandomValues"));
    assert!(function(&js, "signinUrl").contains("landing + \"/auth/frame?origin=\""));
    assert!(function(&js, "challengeOf").contains("sha256("));
    // The session is held in memory and sent as the header the API reads.
    assert!(!js.contains("localStorage"));
    assert!(!js.contains("document.cookie"));
    assert!(js.contains("\"X-Industry-Session\""));
}

#[tokio::test]
async fn a_landing_origin_is_written_into_the_page_escaped() {
    // The config checks it is an origin. The page escapes it all the same.
    let dir = testing::TestDir::new("wizard-pages-escape");
    let github = fake::start();
    let odd = "http://a.example.org:8\"x<y>";
    let f = Workshop::new("http://127.0.0.1:9", odd, Secret::new("k")).unwrap();
    assert_eq!(f.landing(), odd);
    let mut app = App::new(
        Shared::default(),
        common::store(&dir),
        f,
        WizardLimits::default(),
    );
    let (tools, _) = common::tools(&dir, &github.url);
    app.add("acme", tools, None);
    let s = Site {
        app: Arc::new(app),
        _dir: dir,
    };
    let html = s.get("/f/acme").await.text;
    assert!(html.contains(" landing=\"http://a.example.org:8&quot;x&lt;y&gt;\""));
}

/// the workshop's ticket page script, which the wizard's frame holds after filing.
/// The ticket page's script, its Solid side and how it asks the server.
const TICKET_JS: &str = concat!(
    include_str!("../../../workshop/assets/ticket.js"),
    include_str!("../../../workshop/assets/industry-ticket.render.js"),
    include_str!("../../../workshop/assets/industry-ticket.wire.js"),
    include_str!("../../../workshop/assets/industry-ticket.state.js"),
);
const TICKET_PARTS: &str = include_str!("../../../workshop/src/ticket_parts.rs");
/// the workshop's chat site beside `LANDING`, where the ticket pages are.
const TICKETS: &str = "http://chat.example.org";

#[tokio::test]
async fn after_filing_the_frame_shows_the_ticket() {
    let s = site();
    let page = s.get("/f/acme").await;
    // The page may frame the workshop's ticket pages, and nothing else, and is
    // still framed by its dashboard alone.
    let csp = page.headers["content-security-policy"].to_str().unwrap();
    assert!(csp.contains(&format!("frame-src {TICKETS};")), "{csp}");
    assert!(
        csp.ends_with("frame-ancestors http://acme.example.org"),
        "{csp}"
    );
    assert!(page.text.contains(&format!(" tickets=\"{TICKETS}\"")));
    let (_, js, _) = s.all().await;

    // Filing draws the filed view, which holds the ticket's page in the
    // frame form, by its number, with no session in its address.
    let file = function(&js, "fileIt");
    assert!(file.contains("A.filed({ number: r.body.number"), "{file}");
    assert!(file.contains("fresh: true"), "{file}");
    assert!(js.contains("d.view = \"filed\";"));
    assert!(
        js.contains(
            "const framing = () => S.view === \"filed\" && !!S.filed && isOrigin(tickets);"
        )
    );
    assert!(js.contains("src=${() => ticketUrl(tickets, factory, S.filed.number)}"));
    let show = function(&js, "ticketUrl");
    assert!(
        show.contains(
            "tickets + \"/\" + encodeURIComponent(factory) + \"/ticket/\" + n + \"?frame=1\""
        ),
        "{show}"
    );
    assert!(
        !show.contains("session"),
        "the session is in the address: {show}"
    );
    assert!(js.contains("sandbox=\"allow-scripts allow-same-origin allow-forms allow-popups"));
    // The session goes by message to the ticket page's exact origin, and
    // only when that frame asks for it.
    let pass = function(&js, "onTicket");
    assert!(pass.contains("event.origin !== tickets"), "{pass}");
    assert!(
        pass.contains("event.source !== frameEl.contentWindow"),
        "{pass}"
    );
    assert!(
        pass.contains("postMessage({ session: S.session, filed: !!S.filed.fresh }, tickets)"),
        "{pass}"
    );
    assert!(pass.contains("signedOut("), "{pass}");
    assert!(!js.contains("\"*\""), "a message to any origin");
    assert!(function(&js, "onMessage").contains("onTicket(event)"));

    // The ticket page takes the session from the wizard's origin alone, and
    // opens with what was filed and the next steps.
    assert!(TICKET_JS.contains("event.origin !== parent || event.source !== deps.parent"));
    assert!(TICKET_JS.contains("deps.parent.postMessage({ ready: true }, parent)"));
    // The opening is the server's, in the chat it renders, hidden until
    // the wizard says it filed the ticket.
    assert!(TICKET_JS.contains("if (data.filed === true) {"));
    assert!(TICKET_JS.contains("opening.hidden = !s.filed"));
    assert!(TICKET_PARTS.contains("Filed as #{n}. Nothing is being worked on yet."));
    for b in [
        "ASK_PLAN: &str = \"Ask for a blueprint\"",
        "CHANGE: &str = \"Change it\"",
        "WITHDRAW: &str = \"Withdraw\"",
    ] {
        assert!(TICKET_PARTS.contains(b), "{b}");
    }
    assert!(TICKET_JS.contains("\"X-Industry-Session\""));
    // The session stays in memory: the one thing the page keeps in the
    // browser is whether the person hid the status box.
    assert_eq!(TICKET_JS.matches("localStorage").count(), 1);
    assert!(!TICKET_JS.contains("sessionStorage"));
    assert_eq!(TICKET_JS.matches("setItem(").count(), 1);
    assert!(TICKET_JS.contains("local.setItem(HIDE_KEY, hidden ? \"1\" : \"0\")"));

    // Without a ticket site to frame, the filed view says so plainly and
    // frames nothing.
    assert!(js.contains("return framing() ? [] : filedBlocks(S.filed);"));
}
