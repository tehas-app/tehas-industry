//! The two headers of the program's socket, a person's handle and a window,
//! count there alone, and not with a call that the program passes on. Sent by
//! an annex they change no answer and nothing that is kept, and no annex is
//! sent them. Two tests ask the old web server the same of a browser still.

use super::named::sources;
use super::*;
use crate::doors;
use interface_inside::{Call, Inside, PersonHandle};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use workshop::web::ViewListAnnexes;
use workshop_auth::presence::Window;

const PERSON: &str = "x-industry-person";
const VIEWER: &str = "x-industry-viewer";
const CHAT: &str = "chat.example.org";
const SITE: &str = "acme-web.example.org";
/// The handles that are good on the socket: of jules, who may do everything
/// here, and of teammate, who is signed in and no more.
const JULES: &str = "handle-of-jules";
const TEAMMATE: &str = "handle-of-teammate";
/// The window the headers name, and the one a browser's own request names.
const NAMED: &str = "window-of-the-header";
const OWN: &str = "window-of-the-page";
/// Longer than a whole test takes when all is well.
const LIMIT: Duration = Duration::from_secs(60);

async fn within<T>(f: impl Future<Output = T>) -> T {
    let got = tokio::time::timeout(LIMIT, f).await;
    got.expect("the test ends in time")
}

/// The ways the two headers are sent, `handle` the person's: once, in other
/// letters, and twice.
fn forms(handle: &str) -> [String; 3] {
    let once = format!("{PERSON}: {handle}\r\n{VIEWER}: {NAMED}\r\n");
    let other = format!("X-Industry-Person: {handle}\r\nX-INDUSTRY-VIEWER: {NAMED}\r\n");
    [once.clone(), other.clone(), once + &other]
}

/// A request as a browser or an annex writes it, without the two headers.
#[derive(Clone, Debug, Default)]
struct Ask {
    method: &'static str,
    host: &'static str,
    path: String,
    /// The other headers, each with its line's end.
    with: String,
    body: String,
    /// For a stream, how many of its events are read.
    events: usize,
}

impl Ask {
    fn get(host: &'static str, path: &str) -> Ask {
        Ask {
            method: "GET",
            host,
            path: path.to_owned(),
            ..Ask::default()
        }
    }

    fn stream(host: &'static str, path: &str, events: usize) -> Ask {
        Ask {
            events,
            ..Ask::get(host, path)
        }
    }

    fn post(host: &'static str, path: &str, body: &Value) -> Ask {
        Ask {
            method: "POST",
            body: body.to_string(),
            ..Ask::get(host, path)
        }
    }

    fn with(mut self, name: &str, value: &str) -> Ask {
        self.with.push_str(&format!("{name}: {value}\r\n"));
        self
    }

    /// The whole answer, its date left out, when `more` is sent too. It is
    /// written by hand so that the letters of a name arrive as they are, and
    /// as HTTP/1.0 so that a stream comes in no chunks.
    async fn said<S>(&self, mut s: S, more: &str) -> String
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let head = format!(
            "{} {} HTTP/1.0\r\nHost: {}\r\nContent-Length: {}\r\n{}{more}\r\n{}",
            self.method,
            self.path,
            self.host,
            self.body.len(),
            self.with,
            self.body
        );
        s.write_all(head.as_bytes()).await.unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = s.read(&mut buf).await.unwrap();
            got.extend_from_slice(&buf[..n]);
            let ends = got.windows(2).filter(|w| w == b"\n\n").count();
            if n == 0 || (self.events > 0 && ends >= self.events) {
                break;
            }
        }
        let text = String::from_utf8(got).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").expect("a head");
        let head = head.lines().filter(|l| !l.starts_with("date: "));
        let head: Vec<String> = head.map(settled).collect();
        let body: String = match self.events {
            0 => body.to_owned(),
            n => body.split_inclusive("\n\n").take(n).collect(),
        };
        format!("{}\n\n{body}", head.join("\n"))
    }
}

/// A line of an answer's head, the words a sign-in makes for one use left out
/// of where it goes and of its cookie.
fn settled(line: &str) -> String {
    if !line.starts_with("location: ") && !line.starts_with("set-cookie: ") {
        return line.to_owned();
    }
    let words = line.split_inclusive(|c: char| !c.is_ascii_hexdigit());
    let words = words.map(|w| if w.len() > 32 { "(once)" } else { w });
    words.collect()
}

fn status(said: &str) -> u16 {
    said.split(' ').nth(1).unwrap().parse().unwrap()
}

/// Who is asked.
#[derive(Clone, Copy, Debug)]
enum At {
    /// The old web server.
    Old,
    /// The program's socket.
    Socket,
    /// The port for the annexes and the senders.
    Port,
}

impl Rig {
    /// The whole answer to `ask`, sent with `more`.
    async fn told(&self, at: At, ask: &Ask, more: &str) -> String {
        match at {
            At::Old => {
                let stream = TcpStream::connect(self.addr).await.unwrap();
                ask.said(stream, more).await
            }
            At::Socket => ask.said(self.doors.socket_line().await, more).await,
            At::Port => ask.said(self.doors.port_line().await, more).await,
        }
    }

    /// The program's socket of this same workshop, where the two handles are
    /// good.
    fn socket(&self) -> std::path::PathBuf {
        let path = self.dir.path().join("headers.sock");
        let (jules, teammate) = (self.jules.clone(), teammate());
        self.tracker.sign_in(&teammate);
        let handles = Arc::new(move |handle: &str| match handle {
            JULES => Some(jules.clone()),
            TEAMMATE => Some(teammate.clone()),
            _ => None,
        });
        let uid = nix::unistd::getuid().as_raw();
        doors::program(&self.app, &path, uid, doors::LISTEN, handles);
        path
    }

    /// The cookie header of teammate.
    fn teammate_cookie(&self) -> String {
        let p = teammate();
        self.tracker.sign_in(&p);
        let id = self.auth.session_for(p, now()).unwrap();
        format!("industry_session={id}")
    }

    /// Waits until no window is in the presence.
    async fn alone(&self) {
        let tab = &self.app.board().tabs[FACTORY];
        while tab.presence.lock().unwrap().here(now()) > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// `ask` is answered alike with the two headers and without. What an
    /// answer says of the time may move, so it is asked without them before
    /// and after, until those two agree.
    async fn alike(&self, at: At, ask: &Ask, who: &str, handle: &str) -> String {
        let mut plain = String::new();
        for form in forms(handle) {
            let mut same = false;
            for _ in 0..20 {
                let mut said = Vec::new();
                for more in ["", &form, ""] {
                    said.push(self.told(at, ask, more).await);
                    self.alone().await;
                }
                if said[0] == said[2] {
                    assert_eq!(said[1], said[0], "{who}: {ask:?}\n{form}");
                    plain = said.remove(0);
                    same = true;
                    break;
                }
            }
            assert!(same, "{who}: {ask:?} is never answered twice alike");
        }
        plain
    }
}

fn teammate() -> Person {
    person("teammate", "tok-teammate")
}

/// The window a header names was never one of the chat's.
fn no_window(r: &Rig) {
    let tab = &r.app.board().tabs[FACTORY];
    let p = tab.presence.lock().unwrap();
    for person in [None, Some(&r.jules), Some(&teammate())] {
        assert_eq!(p.name(Window::of(NAMED, person).as_str()), None);
    }
    assert_eq!(p.here(now()), 0);
}

/// The handles and the window are good where they count, so the tests below
/// send what would change an answer.
#[tokio::test]
async fn the_two_headers_count_on_the_socket() {
    within(async {
        let r = rig().await;
        let inside = Inside::new(r.socket());
        for handle in [JULES, TEAMMATE] {
            let call = Call::none().person(PersonHandle::new(handle));
            inside.factories(&call).await.unwrap();
        }
        assert!(inside.factories(&Call::none()).await.is_err());
        let call = Call::none().person(PersonHandle::new(JULES)).window(NAMED);
        let _held = inside.events(FACTORY, None, None, &call).await.unwrap();
        let tab = &r.app.board().tabs[FACTORY];
        let p = tab.presence.lock().unwrap();
        assert_eq!(p.here(now()), 1);
        assert!(p.name(Window::of(NAMED, Some(&r.jules)).as_str()).is_some());
    })
    .await;
}

/// The reads and the streams of the people's address: nobody signed in and
/// somebody signed in are told what they are told without the headers.
#[tokio::test]
async fn a_browser_reads_the_same_with_the_two_headers() {
    within(async {
        let r = rig().await;
        r.socket();
        r.app.note(FACTORY, "one");
        let mut asks: Vec<Ask> = [
            "/",
            "/factory/acme-web",
            "/factory/acme-web/usage.json",
            "/factory/acme-web/milestones.json",
            "/factory/acme-web/releases.json",
            "/f/acme-web/t/432",
            "/api/acme-web/ticket/432",
        ]
        .map(|p| Ask::get(LANDING, p))
        .into();
        asks.extend(
            [
                "/api/factories",
                "/api/acme-web/lines",
                "/api/acme-web/queue",
                "/api/acme-web/waits",
                "/api/acme-web/ticket/432",
                "/acme-web/ticket/432",
                // With no window of its own it is refused as before.
                "/api/acme-web/events",
            ]
            .map(|p| Ask::get(CHAT, p)),
        );
        let events = format!("/api/acme-web/events?viewer={OWN}&tail=5");
        let parts = workshop::PARTS.len();
        let streams = [
            Ask::stream(CHAT, &events, 5),
            Ask::stream(CHAT, "/api/acme-web/ticket/432/events", parts),
            Ask::stream(LANDING, "/api/acme-web/ticket/432/events", parts),
            Ask::stream(LANDING, "/live", 1),
            Ask::stream(LANDING, "/factory/acme-web/live", 1),
        ];
        let line = json!({"at": "2026-11-01T12:00:35Z", "live_at": "2026-11-01T12:00:35Z",
            "in_flight": [], "seconds": null});
        let line = serde_json::from_value(line).unwrap();
        r.app.board().set_live(line, now());
        asks.extend(streams);
        let teammate = r.teammate_cookie();
        let mut read = 0;
        for (who, cookie, handle) in [
            ("nobody", "", JULES),
            ("teammate", teammate.as_str(), JULES),
            ("jules", r.cookie.as_str(), TEAMMATE),
        ] {
            for ask in &asks {
                let mut ask = ask.clone();
                if !cookie.is_empty() {
                    ask = ask.with("Cookie", cookie);
                }
                // Refused, a stream has no events to wait for.
                if status(&r.told(At::Old, &ask, "").await) != 200 {
                    ask.events = 0;
                }
                let said = r.alike(At::Old, &ask, who, handle).await;
                if who == "jules" && (ask.events > 0 || !ask.path.ends_with("/events")) {
                    assert_eq!(status(&said), 200, "{ask:?}: {said}");
                    read += 1;
                }
                if who == "nobody" && ask.path.contains("/ticket/") {
                    assert_ne!(status(&said), 200, "{ask:?}: {said}");
                }
            }
        }
        assert_eq!(read, asks.len() - 1);
        no_window(&r);
    })
    .await;
}

/// What a press left behind: who wrote what on which ticket, whose presses
/// and lines are kept, the order, and what the millwright heard.
fn left(r: &Rig) -> String {
    let wrote = r.tracker.world.wrote();
    let wrote = wrote
        .iter()
        .map(|w| (w.by.login.as_str().to_owned(), format!("{:?}", w.what)));
    let wrote: Vec<_> = wrote.collect();
    let presses = r.store.presses(FACTORY, 432).unwrap();
    let presses: Vec<_> = presses.into_iter().map(|p| (p.login, p.text)).collect();
    let lines = r.store.since(FACTORY, 0, 100).unwrap();
    let lines: Vec<_> = lines.into_iter().map(|l| (l.1.from, l.1.text)).collect();
    format!(
        "{:#?}",
        (
            r.tracker.writes(),
            wrote,
            presses,
            lines,
            r.store.order(FACTORY).unwrap().priority,
            r.heard(),
        )
    )
}

/// Every press of a browser, on a workshop of its own for each form: it is
/// taken from who is signed in or refused, and never as the person of the
/// handle or from the window of the header.
#[tokio::test]
async fn a_browser_s_press_is_the_same_with_the_two_headers() {
    within(async {
        for (who, handle) in [("nobody", JULES), ("teammate", JULES), ("jules", TEAMMATE)] {
            let mut all = Vec::new();
            let [once, other, twice] = forms(handle);
            for form in [String::new(), once, other, twice] {
                let r = rig().await;
                r.socket();
                let cookie = match who {
                    "teammate" => r.teammate_cookie(),
                    "jules" => r.cookie.clone(),
                    _ => String::new(),
                };
                let mut said = Vec::new();
                let mut presses = super::named::presses();
                presses.push((
                    LANDING,
                    format!("/factory/{FACTORY}/milestones"),
                    json!({"action": "pull", "epic": 405, "into": "current"}),
                ));
                for (host, path, body) in presses {
                    for window in [None, Some(OWN)] {
                        // A press with no window is asked too.
                        let mut ask = Ask::post(host, &path, &body)
                            .with("Origin", &format!("http://{host}"))
                            .with("Content-Type", "application/json");
                        if !cookie.is_empty() {
                            ask = ask.with("Cookie", &cookie);
                        }
                        if let Some(w) = window {
                            ask = ask.with("X-Viewer", w);
                        }
                        let got = r.told(At::Old, &ask, &form).await;
                        let title = got.split_once("\n\n").unwrap().1;
                        // The sign-in page is no JSON.
                        let title = match serde_json::from_str::<Value>(title) {
                            Ok(v) => v["title"].as_str().unwrap_or_default().to_owned(),
                            Err(_) => "a page".to_owned(),
                        };
                        said.push((path.clone(), window, status(&got), title));
                    }
                }
                let taken = said
                    .iter()
                    .filter(|s| s.2 == 200 && s.3 != "a page")
                    .count();
                // There are presses taken to compare, of both who sign in.
                let least = match who {
                    "jules" => 10,
                    "teammate" => 4,
                    _ => 0,
                };
                assert!(taken >= least, "{who}, {taken} taken: {said:#?}");
                no_window(&r);
                all.push((said, left(&r)));
            }
            let names = ["once", "in other letters", "twice"];
            for (form, got) in names.iter().zip(&all[1..]) {
                assert_eq!(got.0, all[0].0, "{who}, {form}");
                assert_eq!(got.1, all[0].1, "{who}, {form}");
            }
            for login in ["jules", "teammate"] {
                let written = all[0].1.contains(&format!("\"{login}\""));
                assert_eq!(written, who == login, "{who}, {login}: {}", all[0].1);
            }
        }
    })
    .await;
}

/// An annex's calls at its door, where its key and session say who asks, and
/// nothing else. And a factory's own site under `/host/`, whose calls the program
/// passes on: they are for nobody, also where a good handle is with them.
#[tokio::test]
async fn an_annex_and_a_factory_s_site_are_told_the_same() {
    within(async {
        let r = rig().await;
        let teammate = teammate();
        r.tracker.sign_in(&teammate);
        let teammate = r.doors.handle(teammate);
        let (jules, teammate) = (r.mine.as_str(), teammate.as_str());
        let (session, mate) = (r.session().await, r.framed(teammate).await);
        for (path, want) in [
            ("/host/bridge.json", 200),
            ("/host/ticket/432", 303),
            ("/host/obeya/ticket/432", 303),
        ] {
            let ask = Ask::get(SITE, &format!("/v1/public{path}"));
            let said = r.alike(At::Socket, &ask, "nobody", jules).await;
            assert_eq!(status(&said), want, "{path}: {said}");
        }
        let keyed = |ask: Ask, session: &str| {
            let ask = ask
                .with("X-Industry-Annex", "obeya")
                .with("X-Industry-Annex-Key", OBEYA_KEY);
            match session {
                "" => ask,
                s => ask.with("X-Industry-Session", s),
            }
        };
        for (who, session, handle) in [
            ("nobody", "", jules),
            ("teammate", mate.as_str(), jules),
            ("jules", session.as_str(), teammate),
        ] {
            for rest in [
                "serves",
                "who",
                "f/acme-web/tickets",
                "f/acme-web/ticket/432",
            ] {
                let ask = Ask::get(LANDING, &format!("/annex/obeya/{rest}"));
                let said = r
                    .alike(At::Port, &keyed(ask.clone(), session), who, handle)
                    .await;
                let want = if who == "nobody" && rest != "serves" {
                    401
                } else {
                    200
                };
                assert_eq!(status(&said), want, "{who}, {rest}: {said}");
                // Without the key nothing is answered.
                let said = r.alike(At::Port, &ask, who, handle).await;
                assert_eq!(status(&said), 401, "{who}, {rest}: {said}");
            }
        }
        // A press through the door is the session's person's.
        let body = json!({"kind": "hold", "reason": "Wait for the key."});
        let act = Ask::post(LANDING, "/annex/obeya/f/acme-web/ticket/432/act", &body);
        for form in forms(teammate) {
            let said = r.told(At::Port, &keyed(act.clone(), ""), &form).await;
            assert_eq!(status(&said), 401, "{said}");
        }
        assert!(r.store.presses(FACTORY, 432).unwrap().is_empty());
        let form = &forms(teammate)[2];
        let said = r.told(At::Port, &keyed(act, &session), form).await;
        assert_eq!(status(&said), 200, "{said}");
        let presses = r.store.presses(FACTORY, 432).unwrap();
        let logins: Vec<&str> = presses.iter().map(|p| p.login.as_str()).collect();
        assert_eq!(logins, ["jules"]);
        no_window(&r);
    })
    .await;
}

/// Every ask the workshop makes of an annex: a read, a stream and a press that
/// the program relays for the person of a handle, and its own of the fragments
/// and the view lists. The annex is sent neither header, nor what they held. A
/// call with two handles is nobody's, and the annex is not asked.
#[tokio::test]
async fn an_annex_is_sent_neither_header() {
    within(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let keep = Arc::clone(&heard);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let (mut head, mut some) = (Vec::new(), [0u8; 1024]);
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut some).await {
                        Ok(n) if n > 0 => head.extend_from_slice(&some[..n]),
                        _ => break,
                    }
                }
                let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
                keep.lock().unwrap().push(head);
                let answer = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                    Content-Length: 2\r\nConnection: close\r\n\r\n{}";
                let _ = s.write_all(answer.as_bytes()).await;
            }
        });

        let d = TestDir::new("socket-headers");
        crate::annex_door::settings_with(&d, &[], None);
        let repo = d.path().join("repo");
        let file = repo.join("industry.toml");
        let text = std::fs::read_to_string(&file).unwrap();
        let pinned = "\n[annex.obeya.release]\ntag = \"v2.0.0\"\nkey = \"obeya.pub\"\n";
        std::fs::write(&file, text + pinned).unwrap();
        std::fs::write(repo.join("obeya.pub"), "a made-up key\n").unwrap();
        let settings = settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0));

        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(8);
        let app = App::new(store, notify, Vec::new());
        let auth = Arc::new(Auth::new(Sites {
            origin: format!("http://{LANDING}"),
        }));
        app.sign_in_with(Arc::clone(&auth));
        app.obeya_with(
            ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into())
                .with_factories([FACTORY.to_owned()])
                .with_door(door),
        );
        app.view_list_annexes(ViewListAnnexes::of(&settings, &repo));
        let doors = Doors::of(&app, d.path());
        let handle = doors.handle(person("jules", TOKEN));

        let path = "/v1/relay/obeya/f/acme-web/board";
        let calls = [
            Ask::get(LANDING, path),
            Ask::get(LANDING, path).with("Accept", "text/event-stream"),
            Ask {
                method: "PUT",
                ..Ask::post(LANDING, path, &json!({})).with("Content-Type", "application/json")
            },
        ];
        let one = format!("{PERSON}: {handle}\r\n");
        for call in calls {
            let told = async |more: &str| call.said(doors.socket_line().await, more).await;
            let without = told(&one).await;
            assert_eq!(status(&without), 200, "{without}");
            let [once, other, twice] = forms(&handle);
            let windows = format!("{one}{VIEWER}: {NAMED}\r\n{VIEWER}: {OWN}\r\n");
            for form in [once, other, windows] {
                assert_eq!(told(&form).await, without, "{form}");
            }
            let before = heard.lock().unwrap().len();
            let of_window = format!("{VIEWER}: {NAMED}\r\n");
            for (form, kind) in [(twice, "signed-out"), (of_window, "sign-in")] {
                let said = told(&form).await;
                assert_eq!(status(&said), 401, "{said}");
                assert!(said.contains(&format!("industry:{kind}\"")), "{said}");
            }
            assert_eq!(heard.lock().unwrap().len(), before);
        }
        app.read_fragments().await;
        let lists = tokio::spawn(Arc::clone(&app).keep_view_lists());
        let asked = |what: &str| {
            let heard = heard.lock().unwrap();
            heard.iter().filter(|h| h.contains(what)).count()
        };
        while asked("get /view-list ") == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        lists.abort();
        assert_eq!(asked("get /api/f/acme-web/board "), 8);
        assert_eq!(asked("put /api/f/acme-web/board "), 4);
        assert_eq!(asked("get /bridge/acme-web.json "), 1);
        // What was heard is kept in small letters.
        let handle = handle.to_ascii_lowercase();
        for h in heard.lock().unwrap().iter() {
            for never in [PERSON, VIEWER, &handle, NAMED, OWN] {
                assert!(!h.contains(never), "{never}: {h}");
            }
        }
    })
    .await;
}

/// The handles the workshop answers to on the socket are those of its own
/// people: `inside_reads` holds what [`workshop::handles_of`] knows.
#[test]
fn the_workshop_s_handles_are_its_own_people_s() {
    let main = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs");
    let main = std::fs::read_to_string(main).unwrap();
    let named: Vec<&str> = main.lines().filter(|l| l.contains("handles")).collect();
    let named: Vec<&str> = named.iter().map(|l| l.trim()).collect();
    let want = [
        "let handles = workshop::handles_of(app.people());",
        "let ended = workshop::serve_program(app, program, listen, handles).await;",
    ];
    assert_eq!(named, want);
}

/// The code that holds the word where it could be shown, each from its first
/// line to its last: where it is read, compared and handed on, and the request
/// while its header is there.
const HOLDS_THE_WORD: [(&str, &str, &str); 8] = [
    (
        "main.rs",
        "let word = settings::bridge::CALLER_WORD;",
        "// A sender with no key",
    ),
    (
        "main.rs",
        "if let Some((ip, word)) = r.proxy {",
        "\n    }\n",
    ),
    ("web.rs", "pub fn behind(", "\n    }\n"),
    ("web.rs", "pub(crate) fn behind_whom(", "\n    }\n"),
    (
        "web.rs",
        "let (mut parts, body) = req.into_parts();\n                    parts.extensions.insert(Peer);",
        "let areq",
    ),
    ("web/caller.rs", "", "#[cfg(test)]"),
    ("inside/mod.rs", "async fn h_hello(", "\n}\n"),
    ("inside/mod.rs", "fn named(", "\n}\n"),
];

/// Nothing there makes a text of anything: no macro is called but those that
/// only look.
#[test]
fn nothing_that_holds_the_proxy_s_word_writes() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (file, from, to) in HOLDS_THE_WORD {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        assert!(
            from.is_empty() || text.matches(from).count() == 1,
            "{file}: {from}"
        );
        let code = &text[text.find(from).unwrap()..];
        let code = &code[..code.find(to).unwrap_or_else(|| panic!("{file}: {to}"))];
        for line in code.lines().map(str::trim) {
            let code = !line.starts_with("//") && !line.starts_with('#');
            for (at, _) in line.match_indices('!').filter(|_| code) {
                let before = line[..at].rsplit(|c: char| !c.is_alphanumeric() && c != '_');
                let name = before.into_iter().next().unwrap_or_default();
                // An empty one is a `not`.
                let looks = ["", "env", "matches"].contains(&name);
                assert!(looks, "{file}: {line}");
            }
        }
    }
}

/// Few read the word's header or its file: whoever begins to is seen here.
#[test]
fn the_name_of_the_proxy_s_word_is_read_in_few_places() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(&src).unwrap().display().to_string();
        let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
        let word = settings::bridge::CALLER_WORD;
        for line in code.lines().map(str::trim) {
            let of_it = line.contains("CALLER_WORD") || line.contains(word);
            if of_it && !line.starts_with("//") && !line.starts_with("use ") {
                found.push(format!("{name}: {line}"));
            }
        }
    }
    found.sort();
    let want = [
        "inside/public.rs: for name in [COOKIE.as_str(), CALLER_HEADER, CALLER_WORD] {",
        "main.rs: let word = settings::bridge::CALLER_WORD;",
        "web/caller.rs: let word = one(headers, CALLER_WORD);",
    ];
    assert_eq!(found, want);
}

/// The proxy's word goes to the program in `hello` and nowhere else: each line
/// that has the proxy of the workshop in its hands is one of these.
#[test]
fn the_proxy_s_word_goes_into_hello_alone() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(&src).unwrap().display().to_string();
        let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
        for line in code.lines().map(str::trim) {
            let of_it = [
                ".behind.",
                ".behind(",
                "behind_whom",
                "proxy.word",
                "word.expose()",
            ];
            if of_it.iter().any(|w| line.contains(w)) && !line.starts_with("//") {
                found.push(format!("{name}: {line}"));
            }
        }
    }
    found.sort();
    let want = [
        "inside/mod.rs: match Word::new(word.expose()) {",
        "inside/mod.rs: proxy: s.app.behind_whom().map_or(Proxied::Unnamed, named),",
        // Another word: the state or the code of a sign-in.
        "inside/people.rs: let word = word.expose();",
        "main.rs: app.behind(ip, word);",
        "web.rs: let _ = self.behind.set(caller::Proxy { ip, word });",
        "web.rs: let from = caller::of(peer.ip(), &mut parts.headers, app.behind.get());",
        "web.rs: pub(crate) fn behind_whom(&self) -> Option<(Ipv4Addr, &redact::Secret)> {",
        "web.rs: self.behind.get().map(|proxy| (proxy.ip, &proxy.word))",
        "web/caller.rs: if peer != ip || !word.is_some_and(|w| same(w.as_bytes(), proxy.word.expose().as_bytes())) {",
    ];
    assert_eq!(found, want);
}

/// The two names are written in one file, which only the socket's own
/// modules can read them from: no other place reads them or sends them on.
#[test]
fn the_two_headers_are_named_by_the_socket_alone() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for krate in std::fs::read_dir(&crates).unwrap() {
        let src = krate.unwrap().path().join("src");
        if !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        sources(&src, &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let name = file.strip_prefix(&crates).unwrap().display().to_string();
            for line in text.lines().map(str::trim) {
                let lower = line.to_ascii_lowercase();
                if !line.starts_with("//") && (lower.contains(PERSON) || lower.contains(VIEWER)) {
                    found.push(format!("{name}: {line}"));
                }
            }
        }
    }
    found.sort();
    let who = "workshop/src/inside/who.rs";
    let want = [
        format!("{who}: const PERSON: &str = \"{PERSON}\";"),
        format!("{who}: pub(super) const VIEWER: &str = \"{VIEWER}\";"),
    ];
    assert_eq!(found, want);
}
