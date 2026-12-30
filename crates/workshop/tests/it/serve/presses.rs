//! The program itself, asked for a press of each kind: a note and a mark on a
//! ticket, a press on the milestones, and through Obeya's door a move of
//! the queue, "To the top" and the two steps of a release.

use std::process::ExitStatus;

use super::*;
use crate::ports_forward::{Hooks, PassSite};
use std::sync::atomic::{AtomicUsize, Ordering};
use tehas_ports::fake::Faulty;

const TICKET: &str = "/api/acme-web/ticket/9";
const MILESTONES: &str = "/factory/acme-web/milestones";
const DOOR: &str = "/annex/obeya/f/acme-web";

/// Who presses: may the person read the repository, and may they write to it
/// and does the factory take work from them.
#[derive(Clone, Copy)]
struct Who {
    reads: bool,
    works: bool,
}

/// What came of each step, in order: every answer whole, what the code host
/// was asked for it, and the program's own words. All of it is printed when
/// the test fails, in the set-up or in the law.
#[derive(Default)]
struct Told(Vec<String>);

impl Drop for Told {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("what came of each step:\n{}", self.0.join("\n"));
        }
    }
}

/// What the program answered to each press, by its name.
struct Answers {
    /// Printed when an assertion fails.
    _told: Told,
    pressed: Vec<(&'static str, u16, String)>,
    /// What was written on the tracker as the person, and the order.
    wrote: usize,
    order: queue::Order,
}

impl Answers {
    fn of(&self, name: &str) -> (u16, &str) {
        let got = self.pressed.iter().find(|p| p.0 == name).unwrap();
        (got.1, &got.2)
    }
}

/// One call as Caddy sends it on: to the annexes' port for an annex's door, and else
/// to the people's address.
pub(super) async fn send(
    s: &Setup,
    (method, host, path): (&str, &str, &str),
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (u16, String) {
    let at = match path.starts_with("/annex/") {
        true => s.door.at(),
        false => s.port.at(),
    };
    let stream = TcpStream::connect(at).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(conn);
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let req = req.body(Full::new(Bytes::from(body))).unwrap();
    let resp = tx.send_request(req).await.unwrap();
    let status = resp.status().as_u16();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

/// Waits until `seen` says yes to what `look` gives, and fails with the last
/// look and `what` it waited for.
async fn until<T: std::fmt::Debug>(
    what: &str,
    mut look: impl AsyncFnMut() -> T,
    seen: impl Fn(&T) -> bool,
) {
    let mut last = look().await;
    for _ in 0..400 {
        if seen(&last) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        last = look().await;
    }
    panic!("{what} was not seen: {last:?}");
}

/// The order as the program's store holds it now.
fn kept_order(s: &Setup) -> queue::Order {
    workshop_sync::Store::open(&s.d.path().join("state/chat.db"))
        .unwrap()
        .order("acme-web")
        .unwrap()
}

/// A frame session of the person at Obeya's door, as Obeya gets one.
async fn frame(s: &Setup, cookie: &str, door: &[(&str, &str)]) -> String {
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let asked = workshop_auth::challenge(verifier);
    let path = format!("/auth/frame?origin=http%3A%2F%2Fobeya.tehas&challenge={asked}");
    let ask = ("GET", "industry.tehas", path.as_str());
    let (status, page) = send(s, ask, &[("cookie", cookie)], None).await;
    assert_eq!(status, 200, "{page}");
    let code = page
        .split("{code:\"")
        .nth(1)
        .unwrap_or_else(|| panic!("{page}"));
    let code = code.split('"').next().unwrap();
    let ask = ("POST", "industry.tehas", "/annex/obeya/take");
    let body = json!({"code": code, "verifier": verifier});
    let (status, said) = send(s, ask, door, Some(body)).await;
    assert_eq!(status, 200, "{said}");
    let v: Value = serde_json::from_str(&said).unwrap();
    v["session"].as_str().unwrap().to_owned()
}

/// Starts the program for `who`, presses each once and stops it.
async fn pressed_by(who: Who) -> Answers {
    let mut told = Told::default();
    let annex_port = Port::hold();
    let mcp = fake_mcp::start(fake_mcp::Script::default().tool(
        FactoryTool::Status.name(),
        json!({"status": "pass", "cycles": []}),
    ));
    let s = setup_with_door(&mcp.url);
    append(
        &s.repo.join("industry.toml"),
        &format!(
            "annexes = [\"obeya\"]\n\n[annex.obeya]\nurl = \"http://obeya.tehas\"\n\
             listen = \"127.0.0.1:{}\"\n\
             grants = [\"person\", \"queue.read\", \"queue.write\", \"tickets.write\", \"releases.read\", \"releases.write\"]\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
            annex_port.number()
        ),
    );
    append(
        &s.repo.join("factories/acme-web/factory.toml"),
        "\n[workshop]\ntickets = \"managed\"\n\n[release]\nfiles = [\"Cargo.toml\"]\npattern = 'version = \"{version}\"'\n",
    );
    if !who.works {
        let env = s.repo.join("factories/acme-web/instance.env");
        let text = std::fs::read_to_string(&env).unwrap();
        std::fs::write(&env, text.replace(&format!(" {LOGIN}"), "")).unwrap();
    }
    let standing = if who.works {
        Standing::Write
    } else {
        Standing::Read
    };
    let world = s
        .world
        .clone()
        .private()
        .with_account(LOGIN, AccountKind::Person, standing);
    released_once(&world);
    let mut hooks = Hooks::default();
    let reads = who.reads;
    let hidden = Arc::new(AtomicUsize::new(0));
    let hid = Arc::clone(&hidden);
    hooks.code_host = Some(Arc::new(move |site, by, c| match by {
        // The code host hides a repository from one who may not read it.
        Actor::Person(_) if !reads => {
            hid.fetch_add(1, Ordering::SeqCst);
            Err(tehas_ports::Outcome::NotFound)
        }
        _ => site.code_host(by, c),
    }));
    hooks.until = Some(Arc::new(|pass, until| {
        Arc::new(pass.rebase(pass.inner().until(until)))
    }));
    let host = Arc::new(Faulty::new(FakeSite::new(&world)));
    let site = Arc::new(PassSite::with(host.clone(), hooks));
    s.serve_site(ports_fake::person_keep(&world, LOGIN, site));
    s.fakes();
    let secrets = s.secrets();
    let key = secrets.join("INDUSTRY_ANNEX_OBEYA_KEY");
    write_mode(&key, "annex-key", 0o600);
    let mut served = s.serve(&secrets).await;
    s.up().await;
    let cookie = s.cookie.lock().unwrap().clone().unwrap();
    let annex = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", "annex-key"),
    ];
    let queue = format!("{DOOR}/queue");
    // The first sync sends the factory the order it read and stores it after
    // that, so only the store shows that the sync has written.
    until(
        "the order of the first sync",
        async || kept_order(&s),
        first,
    )
    .await;
    let session = frame(&s, &cookie, &annex).await;
    let page = [
        ("cookie", cookie.as_str()),
        ("origin", "http://industry.tehas"),
        ("content-type", "application/json"),
        // Whom the page was drawn for.
        (settings::view::annex::LOGIN_HEADER, LOGIN),
    ];
    let door = [annex[0], annex[1], ("x-industry-session", session.as_str())];
    let act = format!("{TICKET}/act");
    let top = format!("{DOOR}/ticket/8/act");
    let steps = ["prepare", "release"].map(|step| format!("{DOOR}/releases/{step}"));
    let minor = json!({"kind": "minor"});
    let releases = format!("{DOOR}/releases");
    let mut pressed = Vec::new();
    let mut heard = host.asked().len();
    told.0.push(format!("before the presses: {heard} calls"));
    for (name, path, with, body) in [
        (
            "note",
            act.as_str(),
            &page[..],
            json!({"kind": "log", "text": "Noted."}),
        ),
        (
            "ticket",
            &act,
            &page,
            json!({"kind": "hold", "reason": "not yet"}),
        ),
        (
            "milestones",
            MILESTONES,
            &page,
            json!({"action": "pull", "epic": 40, "into": {"milestone": 3}}),
        ),
        (
            "move",
            &queue,
            &door,
            json!({"kind": "loose", "issue": 9, "at": 0}),
        ),
        ("top", &top, &door, json!({"kind": "top"})),
        ("prepare", &steps[0], &door, minor.clone()),
        ("release", &steps[1], &door, minor),
    ] {
        let ask = ("POST", "industry.tehas", path);
        // A pass reads what each step of a release needs and offers it then.
        // Whoever may make the step presses when they see the offer, and one
        // who may read alone when the releases have been read.
        if ["prepare", "release"].contains(&name) && who.reads {
            let see = ("GET", "industry.tehas", releases.as_str());
            until(
                &format!("the offer to {name}"),
                async || send(&s, see, with, None).await.1,
                |page| {
                    let page: Value = serde_json::from_str(page).unwrap_or_default();
                    let step = &page["release"]["minor"][name]["can"];
                    step.is_boolean() && (step == true || !who.works)
                },
            )
            .await;
        }
        let got = send(&s, ask, with, Some(body)).await;
        let asked = host.asked();
        let hidden = hidden.load(Ordering::SeqCst);
        told.0.push(format!(
            "{name}: {} {}\n  hidden from the person so far: {hidden}; asked meanwhile: {:?}",
            got.0,
            got.1,
            &asked[heard..]
        ));
        heard = asked.len();
        pressed.push((name, got.0, got.1));
    }
    let ended: Option<ExitStatus> = served.child.try_wait().unwrap();
    assert!(ended.is_none(), "the program ended: {ended:?}");
    told.0
        .push(format!("the program said:\n{}", served.stop().await));
    let order = kept_order(&s);
    told.0.push(format!("the order at the end: {order:?}"));
    let by_person = |w: &&tehas_ports::fake::Wrote| w.by.kind == AccountKind::Person;
    Answers {
        _told: told,
        pressed,
        wrote: world.wrote().iter().filter(by_person).count(),
        order,
    }
}

/// The program reads a ticket's console by the record too: over HTTPS, with the key that
/// may open a log. The watch's key opens none.
#[tokio::test]
async fn a_ticket_s_console_is_read_over_https_with_its_own_key() {
    if no_sandbox_or_address() {
        return;
    }
    let mcp = fake_mcp::start(fake_mcp::Script::default());
    let start = "2026-10-20T08:46:07Z";
    let id = "work-8-1792485967";
    let sample = include_str!("../../../../../vendor/tehas/api/read-status.sample.json");
    let mut status: Value = serde_json::from_str(sample).unwrap();
    // The sample is of a status that is old.
    status["stale"] = json!(false);
    status["cycles"] = json!([{"issue": 8, "running": true, "startedAt": start,
                               "status": "running", "step": "develop", "time": start}]);
    let runs = json!({"api": 1, "runs": [], "stale": false, "leftOut": 0});
    let log = json!({"api": 1, "id": id, "file": "console", "size": 6, "offset": 0,
                     "text": "built\n"});
    let at = format!("/v1/runs/{id}/logs/console");
    let read = testing::FakeRead::start(
        testing::ReadScript::default()
            .answer("/v1/status", 200, status)
            .answer("/v1/runs", 200, runs)
            .answer(&at, 200, log),
    );
    let s = setup_with_door(&mcp.url);
    s.reads.go_over_https(CHAT_FACTORY, &read);
    let annex_port = Port::hold();
    append(
        &s.repo.join("industry.toml"),
        &format!(
            "annexes = [\"obeya\"]\n\n[annex.obeya]\nurl = \"http://obeya.tehas\"\n\
             listen = \"127.0.0.1:{}\"\ngrants = [\"person\", \"factory.read\", \"tickets.read\"]\n\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
            annex_port.number()
        ),
    );
    ports_fake::put(
        &s.world,
        &json!({"number": 8, "title": "Part 8", "state": "OPEN"}),
    );
    s.fakes();
    let secrets = s.secrets();
    let key = secrets.join("INDUSTRY_ANNEX_OBEYA_KEY");
    write_mode(&key, "annex-key", 0o600);
    let served = s.serve(&secrets).await;
    s.up().await;
    let cookie = s.cookie.lock().unwrap().clone().unwrap();
    let annex = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", "annex-key"),
    ];
    let session = frame(&s, &cookie, &annex).await;
    let door = [annex[0], annex[1], ("x-industry-session", session.as_str())];
    let path = format!("{DOOR}/ticket/8/session");
    let (status, body) = send(&s, ("GET", "industry.tehas", &path), &door, None).await;
    let said = served.stop().await;
    assert_eq!(status, 200, "{body}\n{said}");
    let got: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        (&got["run"], &got["live"], &got["text"]),
        (&json!(id), &json!(true), &json!("built\n"))
    );
    let own = crate::support::read_key(factory_read::Reader::Console).1;
    let opened: Vec<_> = read
        .seen()
        .into_iter()
        .filter(|r| r.path.starts_with(&at))
        .collect();
    assert!(!opened.is_empty() && opened.iter().all(|r| r.key == own));
    assert!(mcp.seen().is_empty(), "MCP was asked: {:?}", mcp.seen());
}

/// The project as a release reads it: 0.9.1 is out, the current release is
/// done and an epic waits in no release. The epic is pulled into the release
/// after the next, so 0.10 stays ready to be prepared.
fn released_once(world: &World) {
    world.put_file("main", "Cargo.toml", b"version = \"0.9.1\"\n");
    let head = world.head("main").unwrap();
    world.clone().tag("v0.9.1", &head);
    for (n, t) in [
        (1, "0.9 Ripeä Ilves"),
        (2, "0.10 Rohkea Karhu"),
        (3, "0.11 Tyyni Kuikka"),
    ] {
        world.clone().target(&n.to_string(), t, None);
    }
    world.clone().ticket(7, |t| {
        t.title("feat: dark mode")
            .kind(tehas_ports::Kind::Feature)
            .target("2")
            .closed(tehas_ports::CloseReason::Done)
    });
    for n in [8, 9] {
        ports_fake::put(
            world,
            &json!({"number": n, "title": format!("Part {n}"), "state": "OPEN",
                    "labels": {"nodes": [{"name": "tehas:ready"}]}}),
        );
    }
    let part = tehas_ports::TicketKey::Number(std::num::NonZeroU64::new(41).unwrap());
    world.clone().ticket(41, |t| t.title("a part"));
    world.clone().ticket(40, |t| {
        t.title("An epic")
            .mark(queue::ticket::mark_of(queue::ticket::EPIC))
            .part(part)
    });
}

/// The order the first sync reads.
fn first(order: &queue::Order) -> bool {
    order.priority.is_empty() && order.epics == [40] && order.loose == [8, 9]
}

/// One who may read and write, and whom the factory takes work from, has each
/// press taken.
#[tokio::test]
async fn each_press_of_a_person_with_every_right_is_taken() {
    if no_sandbox_or_address() {
        return;
    }
    let who = Who {
        reads: true,
        works: true,
    };
    let a = pressed_by(who).await;
    for (name, status, said) in &a.pressed {
        assert_eq!(*status, 200, "{name}: {said}");
    }
    assert_eq!(a.order.priority, [queue::Pin::Issue(8)]);
    assert_eq!(a.order.loose, [9, 8]);
    assert!(a.wrote > 0);
}

/// One who may not read the repository is told so at each press, on the
/// factory's list or not, and nothing is kept or written.
#[tokio::test]
async fn each_press_of_a_person_who_may_not_read_is_refused() {
    if no_sandbox_or_address() {
        return;
    }
    let who = Who {
        reads: false,
        works: true,
    };
    let a = pressed_by(who).await;
    let why = "Your account cannot read this factory's repository.";
    for (name, status, said) in &a.pressed {
        assert_eq!(*status, 403, "{name}: {said}");
        assert!(said.contains(why), "{name}: {said}");
    }
    assert!(first(&a.order));
    assert_eq!(a.wrote, 0);
}

/// One who may read and no more leaves a note on the ticket. They move nothing and
/// release nothing, and hear what is missing.
#[tokio::test]
async fn a_reader_notes_on_the_ticket_and_moves_and_releases_nothing() {
    if no_sandbox_or_address() {
        return;
    }
    let who = Who {
        reads: true,
        works: false,
    };
    let a = pressed_by(who).await;
    assert_eq!(a.of("note").0, 200, "{:?}", a.pressed);
    for (name, status, why) in [
        (
            "move",
            403,
            "Only the people this factory takes work from may change",
        ),
        ("top", 409, workshop_sync::ticket_chat::NOT_ALLOWED),
        ("prepare", 409, workshop_sync::milestones::MAY_NOT_WRITE),
        ("release", 409, "Prepare the release first."),
        (
            "milestones",
            403,
            "Only the people this factory takes work from may change",
        ),
    ] {
        let (got, said) = a.of(name);
        assert_eq!(got, status, "{name}: {said}");
        assert!(said.contains(why), "{name}: {said}");
    }
    assert!(first(&a.order));
}
