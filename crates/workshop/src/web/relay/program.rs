//! The relay as the Interface's program asks for it on its own socket
//! (`crate::inside`): the same checks, the same ask of the annex and the same
//! reading of its answer as at the people's address, for the person of a
//! handle ([`crate::people`]). Here the call may name the factory its view was
//! opened for, which is checked and told to the annex, and an open stream is
//! looked after until its end ([`pass`]).
//!
//! What industry says itself is in [`RELAY_HEADER`] as ever, and what the annex
//! says has the annex's status in [`ANNEX_STATUS`] under a 200, so that the
//! program never takes the one for the other.

use redact::Secret;
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout, timeout_at};

use super::super::reader::Reads;
use super::*;

/// The status an annex answered with. An answer without it is industry's.
const ANNEX_STATUS: &str = "x-industry-annex-status";
/// How long the question about the factory and the body may take together. The
/// program waits 45 seconds, and the annex has [`CALL_TIMEOUT`] of them.
const READY: Duration = Duration::from_secs(10);
/// How often an open stream looks whether its session lives.
const LOOK: Duration = Duration::from_secs(1);
/// After how many looks it asks whether the annex is still served and the
/// person may still read the factory.
const LOOKS_A_QUESTION: u32 = 5;
/// How long a stream stays open while nobody can say whether the person may
/// still read the factory: 15 minutes from when the code host last said yes. A
/// yes is given out for as long as it is kept, and a doubt comes only after
/// that, so what is counted from the last yes given out is the rest.
const DOUBT: Duration = Duration::from_secs(15 * 60 - ticket_acts::KEEP.unsigned_abs());

/// The sign-in a call names has ended, and the annex was not asked.
#[derive(Debug)]
pub(crate) struct Ended;

/// No answer to the call, before its annex was asked.
enum Not {
    Ended,
    Said(Box<Response<Out>>),
}

impl From<Box<Response<Out>>> for Not {
    fn from(r: Box<Response<Out>>) -> Not {
        Not::Said(r)
    }
}

fn no(word: Said, status: StatusCode, why: &str) -> Not {
    Not::Said(Box::new(said(word, status, why)))
}

/// The answer to a call that names nobody.
pub(crate) fn nobody() -> Response<Out> {
    said(Said::Refused, StatusCode::UNAUTHORIZED, "sign in first")
}

/// The one value of `name`, or None for none. Two are no call.
fn one<'h>(headers: &'h HeaderMap, name: &str) -> Result<Option<&'h HeaderValue>, Not> {
    let mut all = headers.get_all(name).iter();
    match (all.next(), all.next()) {
        (value, None) => Ok(value),
        _ => Err(no(
            Said::Refused,
            StatusCode::BAD_REQUEST,
            "a relay header named twice",
        )),
    }
}

/// Reads what is left of a call's `body`, before the answer goes: a program
/// that still writes when the connection closes may never hear the answer. No
/// more than [`CALL_MAX`] of it and no longer than [`READY`], and nothing of
/// one that says it is longer.
pub(crate) async fn read_away<B>(mut body: B)
where
    B: Body<Data = Bytes> + Unpin,
{
    let mut left = CALL_MAX;
    if body.size_hint().lower() > left as u64 {
        return;
    }
    let reads = async {
        while let Some(Ok(piece)) = body.frame().await {
            let read = piece.data_ref().map_or(0, Bytes::len);
            let Some(rest) = left.checked_sub(read) else {
                return;
            };
            left = rest;
        }
    };
    // What did not come in time is not waited for.
    let _ = timeout(READY, reads).await;
}

impl App {
    /// The call `req` of a framed view, whose path is `/<annex>/<path>`, for
    /// the person of `handle`. The body stays in `req` where nothing asked for
    /// it, for [`read_away`].
    pub(crate) async fn relay_of_program(
        self: &Arc<Self>,
        handle: &str,
        req: &mut AxumRequest,
    ) -> Result<Response<Out>, Ended> {
        match self.relayed_for(handle, req).await {
            Ok(answer) => Ok(answer),
            Err(Not::Said(refusal)) => Ok(*refusal),
            Err(Not::Ended) => Err(Ended),
        }
    }

    async fn relayed_for(
        self: &Arc<Self>,
        handle: &str,
        req: &mut AxumRequest,
    ) -> Result<Response<Out>, Not> {
        let by = Instant::now() + READY;
        let person = self.people.person(handle, Moment::now());
        let person = person.ok_or(Not::Ended)?;
        let (uri, headers) = (req.uri().clone(), req.headers().clone());
        if !plain_path(uri.path()) {
            return Err(Not::Said(Box::new(refused_path())));
        }
        let path = uri.path().strip_prefix('/').unwrap_or_default();
        let (annex, rest) = path.split_once('/').unwrap_or((path, ""));
        let factory = one(&headers, FACTORY_HEADER)?;
        let events = one(&headers, header::ACCEPT.as_str())?;
        let method = match req.method() {
            &Method::GET => Some(Method::GET),
            other => write_of(other.as_str().as_bytes()),
        };
        let checked = self.relay_checked(Asked {
            annex,
            rest,
            query: uri.query(),
            method,
            framed: one(&headers, settings::view::annex::FRAMED_HEADER)?,
            events: events.is_some_and(|v| v.as_bytes() == b"text/event-stream"),
        })?;
        let factory = match factory {
            Some(f) => Some(self.factory_of_call(annex, f, &person).await?),
            None => None,
        };
        let whole = checked.body_of(std::mem::take(req));
        let body = timeout_at(by, whole).await.map_err(|_| {
            let why = "the call took too long to arrive";
            no(Said::Refused, StatusCode::BAD_REQUEST, why)
        })??;
        // The sign-in may have ended since: this looks again and gives the
        // session in one step.
        let session = match self.people.frame_for(handle, annex, Moment::now()) {
            Ok(session) => session,
            Err(NoCode::SignedOut) => return Err(Not::Ended),
            Err(NoCode::NoWord) => {
                let why = "no session can be made";
                return Err(no(Said::Down, StatusCode::SERVICE_UNAVAILABLE, why));
            }
        };
        let read = checked.method == Method::GET;
        let sent = self.relay_send(checked, session.expose(), factory, body);
        let relayed = sent.await;
        // A write is told as it went: it may be done.
        if read && self.people.person(handle, Moment::now()).is_none() {
            return Ok(nobody());
        }
        Ok(match relayed {
            Relayed::Stream(body) => {
                let watch = Watch {
                    app: Arc::clone(self),
                    annex: annex.to_owned(),
                    session,
                    factory: factory.map(|f| (person, f.to_owned())),
                };
                let (tx, rx) = mpsc::channel(1);
                tokio::spawn(async move { pass(body, tx, || watch.lives(), || watch.may()).await });
                let mut r = Response::new(Out::new(Sse(rx, None)));
                r.headers_mut().insert(
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("text/event-stream"),
                );
                of_annex(private(r))
            }
            relayed => answer_to_program(relayed),
        })
    }

    /// The factory `named`, when annex `annex` is on for it and `person` may
    /// read it. Every no is one sentence, and no answer is no no: the view may
    /// ask again.
    async fn factory_of_call<'h>(
        self: &Arc<Self>,
        annex: &str,
        named: &'h HeaderValue,
        person: &auth::Person,
    ) -> Result<&'h str, Not> {
        let refused = || no(Said::Refused, StatusCode::NOT_FOUND, NOTHING_HERE);
        let f = named.to_str().map_err(|_| refused())?;
        if !self.annex_on_for(annex, f) {
            return Err(refused());
        }
        match self.reads(Some(person), f, None).await {
            Reads::Yes => Ok(f),
            Reads::No | Reads::NoFactory => Err(refused()),
            Reads::SignedOut => Err(Not::Ended),
            Reads::Unsure | Reads::Shut => Err(no(
                Said::Down,
                StatusCode::SERVICE_UNAVAILABLE,
                "whether the person may read the factory is not known now",
            )),
        }
    }
}

/// `r`, an answer of the annex's, with its status beside it.
fn of_annex(mut r: Response<Out>) -> Response<Out> {
    let status = std::mem::replace(r.status_mut(), StatusCode::OK);
    r.headers_mut()
        .insert(ANNEX_STATUS, HeaderValue::from(status.as_u16()));
    r
}

/// [`answer_of`] for the program, which tells a call that was not sent from
/// one that may have been.
fn answer_to_program(relayed: Relayed) -> Response<Out> {
    match relayed {
        Relayed::NoConnection | Relayed::Failed(Raw::NoDoor | Raw::CannotAsk) => said(
            Said::Down,
            StatusCode::SERVICE_UNAVAILABLE,
            "the annex cannot be reached",
        ),
        Relayed::Answer { status, .. } if status.as_u16() > 599 => said(
            Said::Failed,
            StatusCode::BAD_GATEWAY,
            "the annex's answer has no status the relay passes on",
        ),
        relayed => {
            let r = answer_of(relayed);
            if r.headers().contains_key(RELAY_HEADER) {
                r
            } else {
                of_annex(r)
            }
        }
    }
}

/// An open stream of an annex, and what it stays open by.
struct Watch {
    app: Arc<App>,
    annex: String,
    session: Secret,
    /// The factory it was opened for, and who reads it.
    factory: Option<(auth::Person, String)>,
}

impl Watch {
    /// Whether the session lives, and so the sign-in it is of. It is no call
    /// of the session.
    fn lives(&self) -> bool {
        let id = self.session.expose();
        self.app.people.frame_alive(&self.annex, id, Moment::now())
    }

    /// Whether the stream may go on: the annex is still served, and the person
    /// may still read the factory.
    async fn may(&self) -> Reads {
        if self.app.relay_access(&self.annex).is_none() {
            return Reads::No;
        }
        let Some((person, f)) = &self.factory else {
            return Reads::Yes;
        };
        if !self.app.annex_on_for(&self.annex, f) {
            return Reads::No;
        }
        self.app.reads(Some(person), f, None).await
    }
}

/// Passes the pieces of `body` on to `tx` as they come, until the annex or the
/// program ends the stream or this does: when it no longer `lives`, when it no
/// longer `may` go on, or [`DOUBT`] after the last yes to that. One piece waits
/// at the most, and no wait keeps the looks from their time: neither a program
/// that takes nothing nor a slow answer of the code host. Whoever ends it, the
/// connection to the annex closes with it.
async fn pass<B, M>(
    mut body: B,
    tx: mpsc::Sender<Bytes>,
    lives: impl Fn() -> bool,
    may: impl Fn() -> M,
) where
    B: Body<Data = Bytes> + Unpin,
    M: Future<Output = Reads>,
{
    let mut look = interval_at(Instant::now() + LOOK, LOOK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut looks = 0;
    let mut waiting = None;
    let mut question = None;
    let mut yes = Instant::now();
    loop {
        tokio::select! {
            () = tx.closed() => return,
            _ = look.tick() => {
                if !lives() {
                    return;
                }
                looks += 1;
                if looks >= LOOKS_A_QUESTION && question.is_none() {
                    looks = 0;
                    question = Some(Box::pin(may()));
                }
            }
            may = answered(&mut question) => {
                match may {
                    Reads::Yes => yes = Instant::now(),
                    Reads::Unsure | Reads::Shut if yes.elapsed() < DOUBT => {}
                    Reads::Unsure | Reads::Shut | Reads::No | Reads::NoFactory | Reads::SignedOut => return,
                }
                question = None;
            }
            piece = body.frame(), if waiting.is_none() => match piece {
                Some(Ok(piece)) => waiting = piece.into_data().ok(),
                Some(Err(_)) | None => return,
            },
            room = tx.reserve(), if waiting.is_some() => {
                let Ok(room) = room else {
                    return;
                };
                if !lives() {
                    return;
                }
                if let Some(piece) = waiting.take() {
                    room.send(piece);
                }
            }
        }
    }
}

/// The answer of `question`, and none where there is no question.
async fn answered(question: &mut Option<impl Future<Output = Reads> + Unpin>) -> Reads {
    match question {
        Some(question) => question.await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use workshop_sync::obeya::ObeyaAccess;

    use super::*;

    /// A body whose pieces a test sends.
    struct Pieces(mpsc::UnboundedReceiver<Bytes>);

    impl Body for Pieces {
        type Data = Bytes;
        type Error = std::convert::Infallible;
        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
            let piece = self.0.poll_recv(cx);
            piece.map(|p| p.map(|p| Ok(Frame::data(p))))
        }
    }

    /// What is read away of a call is as much as a call may be, and one that
    /// does not end is given up after ten seconds.
    #[tokio::test(start_paused = true)]
    async fn a_body_is_read_away_within_its_bounds() {
        let sent = |mib: usize| {
            let (feed, body) = mpsc::unbounded_channel();
            for _ in 0..mib {
                feed.send(Bytes::from(vec![b' '; 1 << 20])).unwrap();
            }
            (feed, Pieces(body))
        };
        let (feed, body) = sent(16);
        drop(feed);
        let began = Instant::now();
        read_away(body).await;
        assert_eq!(began.elapsed(), Duration::ZERO);
        let (feed, mut body) = sent(40);
        read_away(&mut body).await;
        assert_eq!((began.elapsed(), body.0.len()), (Duration::ZERO, 40 - 17));
        drop(feed);
        let (_feed, body) = sent(1);
        read_away(body).await;
        assert_eq!(began.elapsed().as_secs(), 10);
    }

    /// Ends the test of a stream that should have ended.
    async fn too_late() {
        tokio::time::sleep(Duration::from_secs(60)).await;
        panic!("the stream is still open");
    }

    /// After how many seconds [`pass`] ends when the sign-in ends after three,
    /// with `pieces` a tenth of a second apart that a program takes, or not.
    async fn ends_after(pieces: usize, taken: bool) -> f32 {
        let (feed, body) = mpsc::unbounded_channel();
        let (tx, mut rx) = mpsc::channel(1);
        let began = Instant::now();
        let ends = began + Duration::from_millis(3050);
        let feeds = async {
            for _ in 0..pieces {
                let _ = feed.send(Bytes::from_static(b"data: one\n\n"));
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            too_late().await;
        };
        let takes = async {
            while taken && rx.recv().await.is_some() {
                assert!(Instant::now() < ends, "a piece after the end");
            }
            std::future::pending::<()>().await;
        };
        tokio::select! {
            () = pass(Pieces(body), tx, || Instant::now() < ends, || async { Reads::Yes }) => {}
            () = feeds => {}
            () = takes => {}
        }
        began.elapsed().as_secs_f32()
    }

    /// A stream ends within a second of its sign-in, whether anything comes on
    /// it and whether the program takes it or not.
    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_with_its_sign_in() {
        for (pieces, taken) in [(0, true), (1000, true), (1000, false), (1, false)] {
            let after = ends_after(pieces, taken).await;
            assert!((3.0..=4.1).contains(&after), "{pieces} {taken}: {after}");
        }
        let busy = ends_after(1000, true).await;
        assert!(busy < 3.2, "the next piece finds it out: {busy}");
    }

    /// The question of the right is asked every five seconds, one at a time,
    /// and one that hangs keeps neither the pieces nor the sign-in's end.
    #[tokio::test(start_paused = true)]
    async fn a_slow_answer_holds_nothing_up() {
        let (feed, body) = mpsc::unbounded_channel();
        let (tx, mut rx) = mpsc::channel(1);
        let began = Instant::now();
        let ends = began + Duration::from_secs(20);
        let asked = Cell::new(0);
        let may = || {
            asked.set(asked.get() + 1);
            let hangs = asked.get() == 3;
            async move {
                if hangs {
                    std::future::pending::<()>().await;
                }
                Reads::Yes
            }
        };
        let passes = pass(Pieces(body), tx, || Instant::now() < ends, may);
        let uses = async {
            tokio::time::sleep(Duration::from_secs(17)).await;
            assert_eq!(asked.get(), 3);
            feed.send(Bytes::from_static(b"late")).unwrap();
            assert_eq!(rx.recv().await.unwrap(), "late");
            assert_eq!(began.elapsed().as_secs(), 17);
            too_late().await;
        };
        tokio::select! {
            () = passes => {}
            () = uses => {}
        }
        assert_eq!(began.elapsed().as_secs(), 20);
        assert_eq!(asked.get(), 3);
    }

    /// The sign-in is looked at first: nothing is asked for one that is over.
    /// A question under way when the stream ends is dropped with it.
    #[tokio::test(start_paused = true)]
    async fn nothing_is_asked_for_a_sign_in_that_is_over() {
        for (ends, asked_by_then, ended) in [(4500, 0, 5), (5500, 1, 6)] {
            let (_feed, body) = mpsc::unbounded_channel();
            let (tx, _rx) = mpsc::channel(1);
            let began = Instant::now();
            let lives = || began.elapsed() < Duration::from_millis(ends);
            let (asked, told) = (Cell::new(0), Cell::new(false));
            let may = || {
                asked.set(asked.get() + 1);
                async {
                    tokio::time::sleep(Duration::from_secs(8)).await;
                    told.set(true);
                    Reads::SignedOut
                }
            };
            pass(Pieces(body), tx, lives, may).await;
            assert_eq!(began.elapsed().as_secs(), ended);
            tokio::time::sleep(Duration::from_secs(60)).await;
            assert_eq!((asked.get(), told.get()), (asked_by_then, false));
        }
    }

    /// After how many seconds a stream ends whose question is answered by
    /// `may`, which is told how many seconds went by.
    async fn ends_by(may: impl Fn(u64) -> Reads) -> u64 {
        let (_feed, body) = mpsc::unbounded_channel();
        let (tx, _rx) = mpsc::channel(1);
        let began = Instant::now();
        let may = || std::future::ready(may(began.elapsed().as_secs()));
        let passes = pass(Pieces(body), tx, || true, may);
        let ends = tokio::time::timeout(Duration::from_secs(6000), passes).await;
        ends.expect("the stream is still open");
        began.elapsed().as_secs()
    }

    /// A refusal ends the stream at the next question, at a doubt too.
    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_at_a_refusal() {
        for no in [Reads::No, Reads::NoFactory, Reads::SignedOut] {
            let ends = ends_by(|now| if now < 8 { Reads::Yes } else { no }).await;
            assert_eq!(ends, 10);
            let ends = ends_by(|now| if now < 308 { Reads::Unsure } else { no }).await;
            assert_eq!(ends, 310);
        }
    }

    /// A doubt lets the stream go on until 15 minutes after the code host's
    /// last yes, five of which that yes was kept for. A yes in between counts
    /// anew.
    #[tokio::test(start_paused = true)]
    async fn a_doubt_ends_a_stream_only_after_its_time() {
        let kept = ticket_acts::KEEP.unsigned_abs();
        let yes_until = |last| {
            move |now| {
                if now <= last {
                    Reads::Yes
                } else {
                    Reads::Unsure
                }
            }
        };
        assert_eq!(ends_by(yes_until(kept)).await, 15 * 60);
        assert_eq!(ends_by(yes_until(3000)).await, 3000 + 10 * 60);
        let once = |now| {
            if now == 595 {
                Reads::Yes
            } else {
                Reads::Unsure
            }
        };
        assert_eq!(ends_by(once).await, 595 + 10 * 60);
    }

    /// The end of either side ends it at once.
    #[tokio::test(start_paused = true)]
    async fn a_stream_ends_with_either_side() {
        let began = Instant::now();
        let long = Duration::from_secs(60);
        let (feed, body) = mpsc::unbounded_channel::<Bytes>();
        let (tx, _rx) = mpsc::channel(1);
        drop(feed);
        let passes = pass(Pieces(body), tx, || true, || async { Reads::Yes });
        tokio::time::timeout(long, passes).await.unwrap();
        let (_feed, body) = mpsc::unbounded_channel::<Bytes>();
        let (tx, rx) = mpsc::channel(1);
        drop(rx);
        let passes = pass(Pieces(body), tx, || true, || async { Reads::Yes });
        tokio::time::timeout(long, passes).await.unwrap();
        assert_eq!(began.elapsed(), Duration::ZERO);
    }

    struct Still;

    impl workshop_sessions::Sink for Still {
        fn input(&self, _: workshop_sessions::Input) {}
    }

    /// What an open stream is asked for: the annex, that it is on for the
    /// factory, and the right of its person. Nobody here can say the last.
    #[tokio::test]
    async fn a_stream_asks_for_the_annex_and_for_the_right() {
        let name = settings::view::annex::NAME;
        let d = testing::TestDir::new("workshop-relay-watch");
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let tabs = ["acme-web", "acme-api"].map(|f| (f.to_owned(), Arc::new(Still) as Arc<_>));
        let app = App::new(store, notify, tabs.into());
        let access = ObeyaAccess::new("https://obeya.example.org".into(), "made-up".into());
        app.obeya_with(access.with_factories(["acme-web".to_owned()]));
        app.view_list_annexes(ViewListAnnexes::serving(&[(name, "v2.0.0")]));
        let person = auth::Person::new("person-1".into(), "made-up".into());
        for (annex, factory, may) in [
            (name, None, Reads::Yes),
            (name, Some("acme-web"), Reads::Unsure),
            (name, Some("acme-api"), Reads::No),
            (name, Some("no-such"), Reads::No),
            ("no-such", None, Reads::No),
            ("no-such", Some("acme-web"), Reads::No),
        ] {
            let watch = Watch {
                app: Arc::clone(&app),
                annex: annex.to_owned(),
                session: Secret::new("made-up"),
                factory: factory.map(|f| (person.clone(), f.to_owned())),
            };
            assert_eq!(watch.may().await, may, "{annex} {factory:?}");
        }
    }

    /// A call names the version of the view site, and the annex is told the
    /// release it is pinned at.
    #[tokio::test]
    async fn the_annex_is_told_the_release_of_the_view() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        const FRAMED: &str = "0123456789abcdef";
        let name = settings::view::annex::NAME;
        let d = testing::TestDir::new("workshop-relay-program");
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        let annex = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let access = ObeyaAccess::new("https://obeya.example.org".into(), "made-up".into());
        app.obeya_with(access.with_door(annex.local_addr().unwrap()));
        app.view_list_annexes(ViewListAnnexes::serving(&[(name, "v2.0.0")]));
        let set = json!({"annex": name, "tag": "v2.0.0", "plugins":
            [{"name": "room", "package_sha256": format!("{FRAMED}{}", "0".repeat(48))}]});
        let views = d.path().join("views");
        std::fs::create_dir_all(&views).unwrap();
        std::fs::write(views.join(format!("{name}.set.json")), set.to_string()).unwrap();
        app.annex_views_in(views);
        let person = auth::Person::new("person-1".into(), "made-up".into());
        let handle = app.people().open(person, Moment::now()).unwrap();
        let mut req = Request::builder()
            .uri(format!("/{name}/a"))
            .header(settings::view::annex::FRAMED_HEADER, FRAMED)
            .body(Out::empty())
            .unwrap();
        let hears = async {
            let (mut s, _) = annex.accept().await.unwrap();
            let mut heard = Vec::new();
            while !heard.ends_with(b"\r\n\r\n") {
                assert_ne!(s.read_buf(&mut heard).await.unwrap(), 0);
            }
            let answer = "HTTP/1.1 204 No\r\nconnection: close\r\n\r\n";
            s.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8(heard).unwrap()
        };
        let (answer, heard) = tokio::join!(app.relay_of_program(handle.expose(), &mut req), hears);
        assert_eq!(answer.unwrap().headers()[ANNEX_STATUS], "204");
        let told = format!("{}: v2.0.0\r\n", settings::view::annex::FRAMED_HEADER);
        assert!(heard.contains(&told), "{heard}");
        assert!(!heard.contains(FRAMED), "{heard}");
    }
}
