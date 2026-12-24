//! Laws of a press whose body comes late: the right to read asked again
//! after it (`App::reads`), with what was kept of it over.

use std::pin::Pin;
use std::task::{Context, Poll};

use super::*;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Actor, Scope};

const F: &str = "acme-web";

/// A body that comes whole once `0` ran.
struct Late<G>(Option<(G, Bytes)>);

impl<G: FnOnce() + Unpin> Body for Late<G> {
    type Data = Bytes;
    type Error = Infallible;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Bytes>, Infallible>>> {
        Poll::Ready(self.0.take().map(|(came, body)| {
            came();
            Ok(hyper::body::Frame::data(body))
        }))
    }
}

struct Nil;

impl Sink for Nil {
    fn input(&self, _: Input) {}
}

/// `body` pressed as `what` by a person who may read when the head comes:
/// the status, and what the press left: how often the workshop's app was used,
/// the rows of the chat, and whether the milestones' pass was woken. The
/// right is `lost` while the body comes, and what was kept of it is over.
async fn pressed(what: &str, body: &'static str, lost: bool) -> (StatusCode, u64, usize, bool) {
    let d = testing::TestDir::new("late-press");
    let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
    let app = App::new(
        Arc::clone(&store),
        broadcast::channel(16).0,
        vec![(F.to_owned(), Arc::new(Nil) as Arc<dyn Sink>)],
    );
    let auth = Arc::new(Auth::new(auth::Sites {
        origin: "http://industry.tehas".to_owned(),
    }));
    app.sign_in_with(Arc::clone(&auth));
    app.set_known(Known {
        factories: BTreeSet::from([F.to_owned()]),
        repos: BTreeMap::from([(F.to_owned(), "acme/acme-web".to_owned())]),
        endpoints: Vec::new(),
    });
    let jules = auth::Person::new("jules".into(), "gho_secret".into());
    let world = World::new()
        .private()
        .person(jules.key(), "jules")
        .ticket(398, |t| t.title("Part 398"));
    let mut site = Faulty::new(FakeSite::new(&world));
    if lost {
        site = site
            .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden)
            .after(1);
    }
    let site: Arc<dyn tehas_ports::Site> = Arc::new(site);
    app.keep_tickets(
        vec![TicketSetup {
            factory: F.into(),
            repo: "acme/acme-web".into(),
            tickets: settings::Tickets::Labels,
            markers: Default::default(),
            machine: Default::default(),
        }],
        BTreeMap::from([(F.to_owned(), Arc::clone(&site))]),
    );
    app.keep_milestones(
        vec![Setup {
            factory: F.to_owned(),
            repo: "acme/acme-web".to_owned(),
            release: Some(settings::Release {
                files: vec!["Cargo.toml".into()],
                pattern: "version = \"{version}\"".into(),
                roll: settings::Roll::Off,
            }),
            mode: settings::Milestones::Industry,
            control: None,
        }],
        BTreeMap::from([(
            F.to_owned(),
            milestones::Sites {
                queue: workshop_sync::open_work::QueueSite::new(Arc::clone(&site)),
                person: Some(site),
            },
        )]),
    );
    let id = auth.session_for(jules, now()).unwrap();
    let late = Arc::clone(&app);
    let came = move || late.obeya_kept.age(ticket_acts::KEEP + 1);
    let req = Request::builder()
        .method(Method::POST)
        .header(header::HOST, "industry.tehas")
        .header(header::ORIGIN, "http://industry.tehas")
        .header(header::COOKIE, format!("{}={id}", auth::COOKIE))
        .body(Late(Some((came, Bytes::from(body)))))
        .unwrap();
    let said = match what {
        "say" => Arc::clone(&app).ticket_say(F, "398", req).await,
        "act" => Arc::clone(&app).ticket_act(F, "398", req).await,
        _ => app.press_milestone(F, req).await,
    };
    let as_app: u64 = [Scope::Read, Scope::Full]
        .map(|scope| world.sent_by(&Actor::Ours(scope)))
        .iter()
        .sum();
    let wanted = app.milestones_wanted(F).unwrap();
    let woken = tokio::time::timeout(Duration::from_millis(20), wanted.notified()).await;
    (
        said.status(),
        as_app,
        store.chat(F, 398, "jules").unwrap().len(),
        woken.is_ok(),
    )
}

/// `with` is the answer to one who may still read. The app is used once for
/// the first question, which a right that is lost leaves as the one use.
async fn late(what: &str, body: &'static str, with: StatusCode) {
    let kept = pressed(what, body, false).await;
    assert_eq!(kept.0, with, "{body}: the right stands");
    assert!(kept.1 > 1, "{body}: a press with the right uses the app");
    let lost = pressed(what, body, true).await;
    assert_eq!(lost, (StatusCode::FORBIDDEN, 1, 0, false), "{body}");
}

#[tokio::test]
async fn a_message_whose_body_comes_late_asks_again() {
    late("say", r#"{"text":"Noted."}"#, StatusCode::OK).await;
}

#[tokio::test]
async fn a_ticket_press_whose_body_comes_late_asks_again() {
    late(
        "act",
        r#"{"kind":"hold","reason":"not yet"}"#,
        StatusCode::CONFLICT,
    )
    .await;
}

#[tokio::test]
async fn a_milestones_press_whose_body_comes_late_asks_again() {
    for body in [
        r#"{"action":"pull","epic":405,"into":"next"}"#,
        r#"{"action":"drop","milestone":1}"#,
        r#"{"action":"patch"}"#,
    ] {
        late("milestones", body, StatusCode::CONFLICT).await;
    }
}
