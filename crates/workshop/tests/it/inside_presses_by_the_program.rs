//! The same presses from a page of the Interface's program, whole: from the
//! browser's request to what is written. Each good one is made in a workshop of its
//! own, since a press changes what the next one finds.

use interface_pages::routes::{Handler, Site as PageSite, core_routes};

use super::*;
use crate::inside::Program;
use crate::inside_recorded::{Recorded, as_recorded};
use crate::inside_routes::{Got, NAMED, session_on};

const HOST: &str = "acme-web-host.example.org";
const SITES: [&str; 3] = [LANDING, CHAT, HOST];

/// Where a page of [`PERSON`] presses, with their cookie on each site.
pub(super) struct Page {
    r: Rig,
    program: Program,
    pub(super) cookies: BTreeMap<&'static str, String>,
}

/// An answer: its status, its headers but for those of the connection, and its
/// data.
type Whole = (u16, Vec<(String, String)>, Value);

/// `got` as a recording has it.
fn recorded(got: &Whole) -> Value {
    as_recorded(&Got {
        status: got.0,
        headers: got.1.clone(),
        body: got.2.to_string(),
    })
}

impl Page {
    pub(super) async fn new() -> Page {
        Page::on(|site| Arc::new(site)).await
    }

    /// The same, on the site that `site` makes of the world's.
    async fn on(site: impl FnOnce(FakeSite) -> Arc<dyn Site>) -> Page {
        let r = rig_at("https", PERSON, false, &[FACTORY], site).await;
        let nine = tehas_ports::TicketKey::Number(9.try_into().unwrap());
        r.world.label(&nine, "tehas:ready");
        // Millwright has a socket of its own, as wherever the program answers
        // people. Without it a call from this machine that names no window, as each
        // of this test, is taken for millwright's.
        let mill = r.w.socket.with_file_name("mill.sock");
        let mill = workshop::MillSocket {
            name: workshop::mill_socket(FACTORY),
            listener: std::os::unix::net::UnixListener::bind(mill).unwrap(),
            uid: 1,
        };
        tokio::spawn(workshop::serve_mill(Arc::clone(&r.w.app), mill));
        // The handle that the program is given at its sign-in.
        let person = r.w.app.people().person(r.handle(PERSON), Moment::now());
        let person = ("made-up".to_owned(), person.unwrap());
        r.w.people.lock().unwrap().extend([person]);
        let program = Program::start(&r.w).await;
        let landing = program.sign_in().await;
        let mut cookies = BTreeMap::from([(LANDING, landing.clone())]);
        for (site, page) in [(CHAT, "/"), (HOST, "/ticket/9")] {
            let its = session_on(program.addr, site, &landing, page).await;
            cookies.insert(site, its);
        }
        Page {
            r,
            program,
            cookies,
        }
    }

    /// The people's address.
    pub(super) fn addr(&self) -> std::net::SocketAddr {
        self.program.addr
    }

    /// `p` with these headers beside the cookie.
    async fn send(&self, p: &Press, headers: &[(&str, &str)]) -> Whole {
        self.ask("POST", p, headers).await
    }

    async fn ask(&self, method: &str, p: &Press, headers: &[(&str, &str)]) -> Whole {
        let addr = self.addr();
        let mut with = vec![("cookie", &*self.cookies[p.web.0])];
        with.extend(headers);
        let stream = TcpStream::connect(addr).await.unwrap();
        let body = Full::new(Bytes::from(p.text()));
        let call = send(stream, (method, p.web.0, &p.web.1), &with, body);
        let got = tokio::time::timeout(SOON, call).await.unwrap();
        let named = got.headers().iter().map(|(k, v)| {
            let value = v.to_str().unwrap().to_owned();
            (k.to_string(), value)
        });
        let of_the_connection = ["connection", "content-length", "date"];
        let headers = named.filter(|(k, _)| !of_the_connection.contains(&&**k));
        let mut headers: Vec<_> = headers.collect();
        headers.sort();
        let (status, mut body) = answer(got).await;
        still(&mut body);
        (status, headers, body)
    }

    /// `p` as the page sends it.
    async fn press(&self, p: &Press) -> Whole {
        let origin = format!("https://{}", p.web.0);
        let mut headers = vec![("origin", &*origin), JSON, OWN];
        headers.extend(p.window.map(|w| ("x-viewer", w)));
        self.send(p, &headers).await
    }

    /// The answer to `p`, of whose body only the start is ever sent.
    async fn half(&self, p: &Press) -> (u16, String, String) {
        let mut stream = TcpStream::connect(self.addr()).await.unwrap();
        let (host, path) = &p.web;
        let window = p.window.map(|w| format!("x-viewer: {w}\r\n"));
        let head = format!(
            "POST {path} HTTP/1.1\r\nhost: {host}\r\norigin: https://{host}\r\n\
             cookie: {}\r\ncontent-type: application/json\r\n{NAMED}: {PERSON}\r\n{}\
             connection: close\r\ncontent-length: 40\r\n\r\n{{",
            self.cookies[host],
            window.unwrap_or_default(),
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut got = String::new();
        let read = stream.read_to_string(&mut got);
        let read = tokio::time::timeout(Duration::from_secs(20), read).await;
        read.expect("it is never let go").unwrap();
        let (head, body) = got.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        let body = serde_json::from_str(body).unwrap_or_else(|e| panic!("{got}: {e}"));
        refusal(&(status, Vec::new(), body))
    }

    /// Everything a press can leave behind, without the time.
    pub(super) fn left(&self) -> Value {
        let mut all = json!([self.r.all()]);
        still(&mut all);
        all
    }

    pub(super) async fn stop(self) {
        self.program.stop().await;
    }
}

/// Each press that is good, on every site that has it.
fn good() -> Vec<Press> {
    let mut all = Vec::from(presses());
    let acts = [
        press(20).body,
        json!({"kind": "hold", "reason": "Wait for the copy."}),
        json!({"kind": "top"}),
    ];
    for (site, path) in [
        (LANDING, format!("/api/{FACTORY}/ticket/9/act")),
        (CHAT, format!("/api/{FACTORY}/ticket/9/act")),
        (HOST, "/api/ticket/9/act".to_owned()),
    ] {
        for act in &acts {
            let mut p = press(20).with(act.clone());
            p.web = (site, path.clone());
            all.push(p);
        }
    }
    let loose = json!({"kind": "loose", "issue": 9, "at": 1});
    all.push(press(23).with(loose));
    let said = json!({"text": "One without a key."});
    all.push(press(21).with(said));
    all
}

/// A press that is done is answered as it was recorded, and leaves behind what was
/// recorded: what is written at the code host, in the store and in the chat, and what
/// the agent hears.
#[tokio::test]
async fn a_press_that_is_done_is_answered_as_recorded() {
    let mut all = Recorded::default();
    for p in good() {
        let page = Page::new().await;
        let before = held(&page.r);
        let got = page.press(&p).await;
        assert_eq!(got.0, 200, "{p:?}: {got:?}");
        assert_ne!(got.2, json!({}), "{p:?}");
        let mut left = held(&page.r);
        left.retain(|line| !before.contains(line));
        assert!(!left.is_empty(), "{p:?} did nothing");
        all.keep(asked(&p), recorded(&got));
        all.keep(format!("{} leaves", asked(&p)), json!(left));
        page.stop().await;
    }
    all.is("a_press_that_is_done");
}

/// What a workshop holds that a press may change, a line for each: what was written at
/// the code host, the lines of the chat, what the agent heard, what waits and the order
/// of the queue. Without the time.
fn held(r: &Rig) -> Vec<String> {
    let mut all = Vec::new();
    all.extend(r.world.wrote().iter().map(|w| format!("{w:?}")));
    all.extend(r.lines().iter().map(|line| format!("said {line:?}")));
    all.extend(
        r.w.agent
            .got()
            .iter()
            .map(|input| format!("heard {input:?}")),
    );
    let mut effects = r.effects();
    all.extend(effects.remove(&22).map(|waits| format!("waits {waits}")));
    all.extend(effects.remove(&23));
    let mut all = json!(all);
    still(&mut all);
    serde_json::from_value(all).unwrap()
}

/// `p` as a recording names it.
fn asked(p: &Press) -> String {
    format!("POST {}{} {}", p.web.0, p.web.1, p.text())
}

/// The program carries out no press that names nobody, as the contract says: each page
/// of its own names its person. Every press of every site is here.
#[tokio::test]
async fn a_press_that_names_nobody_is_not_done_by_the_program() {
    use Handler::{AuthOther, AuthSignout, PostMessage};
    let all = good();
    let routes = PageSite::ALL.into_iter().zip(SITES).flat_map(|(site, at)| {
        let presses = core_routes(site).into_iter();
        let presses =
            presses.filter(|r| !matches!(r.handler, AuthSignout | AuthOther | PostMessage));
        let presses = presses.filter(|r| r.registration.methods.admits("POST"));
        presses.map(move |r| {
            let path = r.registration.prefix.as_str();
            (at, path.replace("{factory}", FACTORY).replace("{n}", "9"))
        })
    });
    let routes: BTreeSet<_> = routes.collect();
    let here: BTreeSet<_> = all.iter().map(|p| p.web.clone()).collect();
    assert_eq!(here, routes);
    let page = Page::new().await;
    let before = page.left();
    for p in all {
        let origin = format!("https://{}", p.web.0);
        let mut headers = vec![("origin", &*origin), JSON];
        headers.extend(p.window.map(|w| ("x-viewer", w)));
        let got = page.send(&p, &headers).await;
        assert_eq!((got.0, &got.2["title"]), (400, &json!(NOBODYS)), "{p:?}");
        assert_eq!(page.left(), before, "{p:?}");
    }
    page.stop().await;
}

/// The `Origin` headers of what is no page of `p`'s site: none, one that is no
/// address, and those of another website, of another site of ours, and of the
/// site by another way.
fn elsewhere(p: &Press) -> [Vec<String>; 8] {
    let own = format!("https://{}", p.web.0);
    let another = SITES.into_iter().find(|site| *site != p.web.0).unwrap();
    [
        vec![],
        vec!["null".to_owned()],
        vec![String::new()],
        vec!["https://elsewhere.example".to_owned()],
        vec![format!("https://{another}")],
        vec![format!("http://{}", p.web.0)],
        vec![format!("{own}.elsewhere.example")],
        vec![format!("{own}:8080")],
    ]
}

fn from<'h>(origins: &'h [String], more: &[(&'h str, &'h str)]) -> Vec<(&'h str, &'h str)> {
    let origins = origins.iter().map(|o| ("origin", &**o));
    origins.chain(more.iter().copied()).collect()
}

const JSON: (&str, &str) = ("content-type", "application/json");
/// Whose page it is, as each page says with its press.
const OWN: (&str, &str) = (NAMED, PERSON);
/// What the program says to a press that names nobody.
const NOBODYS: &str = "This press does not say whose page it is from, so nothing was posted. \
                       Load the page again.";

/// A press that does not come from a page of its own site does nothing, and is told
/// so. Those of the chat, which name a window, are the next test's. Each has the name
/// of its page's person, or the program would not ask where it comes from.
///
/// Another website cannot give the name. Without it nothing is done either, and the
/// program says that alone, whatever the origin is.
#[tokio::test]
async fn a_press_from_elsewhere_does_nothing() {
    let page = Page::new().await;
    let before = page.left();
    let mut all = Recorded::default();
    for p in good().into_iter().filter(|p| p.window.is_none()) {
        for origins in elsewhere(&p) {
            let got = page.send(&p, &from(&origins, &[JSON, OWN])).await;
            assert_eq!(got.0, 403, "{origins:?} {p:?}: {got:?}");
            all.keep(format!("{} from {origins:?}", asked(&p)), recorded(&got));
            let got = page.send(&p, &from(&origins, &[JSON])).await;
            assert_eq!(got.0, 400, "{origins:?} {p:?}");
            assert_eq!(got.2["title"], NOBODYS, "{origins:?} {p:?}");
        }
    }
    assert_eq!(page.left(), before);
    page.stop().await;
    all.is("a_press_from_elsewhere");
}

/// Of a press of the chat, which names its window, the program asks the origin too. A
/// browser sends that name to another site only after the site said that it may, and
/// the program does not say so; without it nothing is done.
#[tokio::test]
async fn a_press_of_the_chat_is_kept_to_its_site() {
    let page = Page::new().await;
    let before = page.left();
    let mut chat = good();
    chat.retain(|p| p.window.is_some());
    assert_eq!(
        chat.iter().map(|p| p.n).collect::<BTreeSet<_>>(),
        [21, 22, 23, 24].into()
    );
    for p in &chat {
        let window = [JSON, OWN, ("x-viewer", p.window.unwrap())];
        for origins in elsewhere(p) {
            let what = format!("{origins:?} {p:?}");
            for kind in ["text/plain", "application/x-www-form-urlencoded"] {
                // What a page may send anywhere without being let has no name.
                let simple = [("content-type", kind)];
                let got = page.send(p, &from(&origins, &simple)).await;
                assert_eq!((got.0, &got.2["title"]), (400, &json!(NOBODYS)), "{what}");
                let named = [simple[0], OWN];
                let got = page.send(p, &from(&origins, &named)).await;
                assert_eq!(got.0, 403, "{what}: {got:?}");
            }
            let asks = [
                ("access-control-request-method", "POST"),
                ("access-control-request-headers", "content-type,x-viewer"),
            ];
            let got = page.ask("OPTIONS", p, &from(&origins, &asks)).await;
            let lets = got.1.iter();
            let lets = lets.filter(|(k, _)| k.starts_with("access-control-"));
            assert!(lets.count() == 0 && got.0 >= 400, "{what}: {got:?}");
            let got = page.send(p, &from(&origins, &window)).await;
            assert_eq!(got.0, 403, "{what}: {got:?}");
        }
    }
    assert_eq!(page.left(), before);
    page.stop().await;
}

/// Once millwright has a socket of its own, nobody is taken for it at the people's
/// address: from this machine too the queue is neither read nor moved without a
/// sign-in, and a person moves it from a window alone.
#[tokio::test]
async fn nobody_is_millwright_at_the_people_s_address() {
    let queue = press(23);
    let path = queue.web.1.as_str();
    let origin = format!("https://{CHAT}");
    let page = Page::new().await;
    let before = page.left();
    let own = [JSON, OWN, ("origin", &*origin)];
    for method in ["GET", "POST"] {
        for headers in [&[][..], &own, &[("cookie", "industry_session=made-up")]] {
            let stream = TcpStream::connect(page.addr()).await.unwrap();
            let body = Full::new(Bytes::from(queue.text()));
            let got = send(stream, (method, CHAT, path), headers, body).await;
            let (status, body) = answer(got).await;
            assert_eq!(status, 401, "{method} {headers:?}: {body}");
            assert!(!body.to_string().contains("Issue 9"), "{body}");
        }
    }
    // Whoever is signed in reads it as a person.
    let read = page.ask("GET", &queue, &[]).await;
    assert_eq!(read.0, 200, "{read:?}");
    assert!(read.2.to_string().contains("Issue 9"), "{read:?}");
    let got = page.send(&queue, &own).await;
    assert_eq!(got.0, 400, "{got:?}");
    assert_eq!(got.2["title"], "X-Viewer is missing", "{got:?}");
    assert_eq!(page.left(), before);
    page.stop().await;
}

/// What a refused press is answered: its status, its kind and its sentence.
fn refusal(got: &Whole) -> (u16, String, String) {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    (got.0, kind(&got.2).to_owned(), text(&got.2["title"]))
}

/// A press that industry refuses is told so in industry's words, in every header as
/// it was recorded, and leaves nothing behind.
#[tokio::test]
async fn a_press_that_is_refused_is_told_why() {
    let page = Page::new().await;
    let before = page.left();
    let (mut all, mut wrong) = (Recorded::default(), String::new());
    for (n, body, status, says) in [
        (
            18,
            json!({"action": "merge"}),
            400,
            "not a press of this view",
        ),
        (
            18,
            json!({"action": "pull", "epic": 9, "into": "next"}),
            409,
            "#9 is not an open epic",
        ),
        (20, json!({"kind": "dance"}), 400, "the body is not a press"),
        (
            20,
            json!({"kind": "log", "text": ""}),
            400,
            "There is nothing to add to the logbook.",
        ),
        (21, json!({"text": " "}), 400, "the message has no text"),
        (
            21,
            json!({"text": WORD, "key": 7}),
            400,
            "The message key is not a word.",
        ),
        (22, json!({"issue": 0}), 400, "the wait has no issue"),
        (
            23,
            json!({"kind": "pin"}),
            400,
            "the body is not a queue move",
        ),
    ] {
        let p = press(n).with(body);
        let got = page.press(&p).await;
        let of = if status == 400 {
            "bad-request"
        } else {
            "conflict"
        };
        if refusal(&got) != (status, of.to_owned(), says.to_owned()) {
            wrong += &format!("{p:?}: {got:?}\n");
        }
        all.keep(asked(&p), recorded(&got));
    }
    assert_eq!(page.left(), before);
    page.stop().await;
    assert!(wrong.is_empty(), "{wrong}");
    all.is("a_press_that_is_refused");
}

/// A press that is too long is refused, and so is one of whose body only the start
/// comes.
#[tokio::test]
async fn a_press_that_does_not_arrive_whole_is_refused() {
    let page = Page::new().await;
    let before = page.left();
    for mut p in presses() {
        // An act of 24 has no body.
        if p.n == 24 {
            continue;
        }
        let more = if p.n == 20 { 1 << 20 } else { BODY_MAX };
        p.body["more"] = " ".repeat(more).into();
        let want = (
            413,
            "too-large".to_owned(),
            "the request is too big".to_owned(),
        );
        assert_eq!(refusal(&page.press(&p).await), want, "{}", p.n);
    }
    let why = "This did not arrive whole in time, and nothing was done with it. Send it again.";
    let want = (400, "bad-request".to_owned(), why.to_owned());
    let [one, two] = [18, 21].map(press);
    let late = tokio::join!(page.half(&one), page.half(&two));
    assert_eq!(late, (want.clone(), want));
    assert_eq!(page.left(), before);
    page.stop().await;
}

/// The answers to a press of the program's page and to an equal one that waits behind
/// it, once `sooner` made that wait short. The first is done, and the second is
/// not, also after a while.
async fn behind_an_equal_one(sooner: impl FnOnce(&Rig)) -> [Whole; 2] {
    let gate = Opened(Gate::new());
    let held = gate.0;
    let apply = Op::Tickets(TicketsOp::Apply);
    let page = Page::on(|site| Arc::new(Faulty::new(site).on(apply, Fault::Held(held)))).await;
    sooner(&page.r);
    let top = press(20).with(top());
    let second = async {
        let (tell, there) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            held.arrived();
            let _ = tell.send(());
        });
        tokio::time::timeout(SOON, there).await.unwrap().unwrap();
        let got = page.press(&top).await;
        gate.0.open();
        got
    };
    let (first, second) = tokio::join!(page.press(&top), second);
    let done = async {
        while page.r.world.wrote().is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(SOON, done).await.unwrap();
    // One that is made after its answer needs a moment.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(page.r.world.wrote().len(), 1);
    page.stop().await;
    [first, second]
}

/// A press whose turn does not come is told so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_whose_turn_does_not_come_is_told_so() {
    let two = behind_an_equal_one(|r| r.w.app.presses_wait_for(300)).await;
    assert_eq!(two[0].0, 200, "{:?}", two[0]);
    let want = (
        504,
        "internal".to_owned(),
        workshop::web::TURN_TAKEN.to_owned(),
    );
    assert_eq!(refusal(&two[1]), want);
    let mut all = Recorded::default();
    all.keep("the one that waits".to_owned(), recorded(&two[1]));
    all.is("a_press_whose_turn_does_not_come");
}

/// A call of the program's has an end. What industry says then comes to the browser in
/// its own words, of the press that is done after that and of the one that waits
/// behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_of_which_nobody_knows_is_told_so() {
    // Longer than the questions before it take, or it never comes to the code host.
    let two = behind_an_equal_one(|r| r.w.app.presses_wait(4000)).await;
    let why = "It is not known whether this was done. Look before you press again.";
    let want = (504, "internal".to_owned(), why.to_owned());
    assert_eq!(two.each_ref().map(refusal), [want.clone(), want]);
}
