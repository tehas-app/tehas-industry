//! The ask of Obeya the polls share. The bridge-fragment poll
//! ([`super::fragments`]) and the view-list poll ([`super::view_lists`])
//! ask the same door the same way, and the relay of an annex's framed
//! views ([`super::relay`]) calls it the same way too, so the door guard,
//! the `Host` header, the key's header, the body cap, the timeout and the
//! by-kind fault log have one owner here. Each poll keeps its own answer
//! and its own reading of the body: this only asks, says how the ask
//! itself went, and logs a fault by its kind once.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, StatusCode};
use hyper_util::client::legacy::Client;
use workshop_sync::obeya::ObeyaAccess;

use super::lock;

/// The client both polls ask with: plain HTTP to the door, which speaks
/// it, while the `Host` names the site Caddy serves the key for.
pub(crate) type Asker = Client<net::Https, Full<Bytes>>;

/// The one name of the key header, so the polls and the door read of
/// [`crate::web`] share it ([`ObeyaAccess::key`]): the door read took it
/// with #2260, and the name itself is the annex module's, named for no
/// annex (#2263).
pub(crate) const OBEYA_KEY_HEADER: &str = settings::view::annex::ANNEX_KEY_HEADER;

/// How an ask itself went, before any poll reads the body. Every way the
/// ask fails carries its kind here; what a body means is the poll's.
#[derive(Debug)]
pub(crate) enum Raw {
    /// The door answered 200 with a body the cap held.
    Ok(Bytes),
    /// The door answered 404: it serves nothing at this path.
    NotFound,
    /// Any other status, as the poll words its kind.
    Status(u16),
    /// Told no door: nothing was asked, so no key went where it was not
    /// meant to.
    NoDoor,
    /// The request itself could not be made.
    CannotAsk,
    /// The ask did not answer within the timeout.
    Timeout,
    /// The transport refused the ask.
    Refused,
    /// The body went over the cap: no reader could hold it. In an ask
    /// ([`ask_door`]) only a 200 answer's: an answer of another status
    /// says its kind before its body is read, so there this is never an
    /// error page that happens to be large (#2866). A relayed call
    /// ([`relay_door`]) passes every status on, so its cap holds for any.
    TooLarge,
    /// The body broke mid-read.
    BrokenBody,
}

/// Asks Obeya's door for `path` on behalf of a poll: the guard, the
/// `Host`, the body cap and the timeout are here, the body and its
/// meaning go back to the poll. With `key` it sends Obeya's key header,
/// which the bridge asks with and the view list does not.
pub(crate) async fn ask_obeya(
    client: &Asker,
    o: &ObeyaAccess,
    path: &str,
    key: bool,
    body_max: usize,
    timeout: Duration,
) -> Raw {
    let key = key.then(|| o.key());
    ask_door(
        client,
        o.door(),
        o.authority(),
        key,
        path,
        body_max,
        timeout,
    )
    .await
}

/// Asks the bridge's `door` for `path` under the `Host` `authority`, the
/// site Caddy serves there: the one ask every part shares, Obeya's polls
/// through [`ask_obeya`] and the view-list poll for each registered
/// annex (#2262). The door is always the bridge's own, whichever annex is
/// named: an annex's registered url gives only the `Host`. A `key` goes
/// in the key header; the view list sends none.
pub(crate) async fn ask_door(
    client: &Asker,
    door: Option<SocketAddr>,
    authority: &str,
    key: Option<&str>,
    path: &str,
    body_max: usize,
    timeout: Duration,
) -> Raw {
    // Told no door, nothing is asked: no key goes where it was not meant to.
    let Some(door) = door else {
        return Raw::NoDoor;
    };
    let Ok(req) = to_door(door, authority, Method::GET, path, key).body(Full::new(Bytes::new()))
    else {
        return Raw::CannotAsk;
    };
    let answer = async {
        let Ok(resp) = client.request(req).await else {
            return Err(Raw::Refused);
        };
        let status = resp.status();
        // The status is judged before the body: an answer of another
        // status says its kind whatever its body holds, so a proxy error
        // page over the cap keeps the ask a status and the poll its list
        // (#2866). The cap then bounds only what a reader would hold.
        if status != StatusCode::OK {
            return Err(if status == StatusCode::NOT_FOUND {
                Raw::NotFound
            } else {
                Raw::Status(status.as_u16())
            });
        }
        collect(resp.into_body(), body_max).await
    };
    match tokio::time::timeout(timeout, answer).await {
        Err(_) => Raw::Timeout,
        Ok(Err(raw)) => raw,
        Ok(Ok(body)) => Raw::Ok(body),
    }
}

/// A request to the bridge's `door` for `target`, a path with its query,
/// under the `Host` `authority`, with `key` in the key header when one is
/// given: the start every ask of a door shares, so the door, the `Host`
/// and the key's header have one owner.
fn to_door(
    door: SocketAddr,
    authority: &str,
    method: Method,
    target: &str,
    key: Option<&str>,
) -> hyper::http::request::Builder {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("http://{door}{target}"))
        .header(header::HOST, authority);
    if let Some(key) = key {
        builder = builder.header(OBEYA_KEY_HEADER, key);
    }
    builder
}

/// The whole of `body`, at most `max` bytes: past it [`Raw::TooLarge`],
/// and a body that breaks [`Raw::BrokenBody`].
async fn collect(body: Incoming, max: usize) -> Result<Bytes, Raw> {
    match Limited::new(body, max).collect().await {
        Ok(body) => Ok(body.to_bytes()),
        Err(e) if e.is::<http_body_util::LengthLimitError>() => Err(Raw::TooLarge),
        Err(_) => Err(Raw::BrokenBody),
    }
}

/// A call of an annex's framed view, relayed to the annex's own door
/// (docs/specs/2026-12-01-ui-layer.md, section 7.4): the method, the path
/// with its query under the annex's own root, checked already, the annex
/// key, the person's frame session, the framed version when the view has
/// one, the factory it was opened for when that is checked, whether the view
/// asks for the annex's event stream, and the body, JSON, when there is one.
/// Nothing of the browser's request goes with it.
pub(crate) struct Relay<'a> {
    pub(crate) method: Method,
    pub(crate) target: &'a str,
    pub(crate) key: &'a str,
    pub(crate) session: &'a str,
    pub(crate) framed: Option<&'a str>,
    pub(crate) factory: Option<&'a str>,
    pub(crate) stream: bool,
    pub(crate) body: Option<Bytes>,
}

/// How a relayed call went: the annex's answer, its stream, its word that
/// it does not serve the framed version, or the ask failing by its kind.
#[derive(Debug)]
pub(crate) enum Relayed {
    /// The annex's answer, whole within the cap: its status, its content
    /// type when it names one, and its body.
    Answer {
        status: StatusCode,
        kind: Option<HeaderValue>,
        body: Bytes,
    },
    /// The annex's event stream, asked for and answered 200 as
    /// `text/event-stream`: its body as it comes, with no time limit past
    /// its head.
    Stream(Incoming),
    /// The annex answered with its relay header saying `reload`: it does
    /// not serve the framed version.
    Reload,
    /// The door took no connection, so nothing was sent.
    NoConnection,
    /// The ask failed: [`Raw::NoDoor`], [`Raw::CannotAsk`],
    /// [`Raw::Refused`], [`Raw::Timeout`], [`Raw::TooLarge`] or
    /// [`Raw::BrokenBody`].
    Failed(Raw),
}

/// Relays `call` to the bridge's `door` under the `Host` `authority`, the
/// annex's site, as [`ask_door`] asks it: the annex answers within
/// `timeout`, its head for a stream and its whole answer otherwise, and an
/// answer is at most `body_max` bytes.
pub(crate) async fn relay_door(
    client: &Asker,
    door: Option<SocketAddr>,
    authority: &str,
    call: Relay<'_>,
    body_max: usize,
    timeout: Duration,
) -> Relayed {
    use super::SESSION_HEADER;
    use super::relay::FACTORY_HEADER;
    use settings::view::annex::{FRAMED_HEADER, RELAY_HEADER};
    let Some(door) = door else {
        return Relayed::Failed(Raw::NoDoor);
    };
    let accept = if call.stream {
        "text/event-stream"
    } else {
        "application/json"
    };
    let mut builder = to_door(door, authority, call.method, call.target, Some(call.key))
        .header(SESSION_HEADER, call.session)
        .header(header::ACCEPT, accept);
    if let Some(framed) = call.framed {
        builder = builder.header(FRAMED_HEADER, framed);
    }
    if let Some(factory) = call.factory {
        builder = builder.header(FACTORY_HEADER, factory);
    }
    if call.body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    let Ok(req) = builder.body(Full::new(call.body.unwrap_or_default())) else {
        return Relayed::Failed(Raw::CannotAsk);
    };
    let by = tokio::time::Instant::now() + timeout;
    let resp = match tokio::time::timeout_at(by, client.request(req)).await {
        Err(_) => return Relayed::Failed(Raw::Timeout),
        Ok(Err(e)) if e.is_connect() => return Relayed::NoConnection,
        Ok(Err(_)) => return Relayed::Failed(Raw::Refused),
        Ok(Ok(resp)) => resp,
    };
    if resp
        .headers()
        .get(RELAY_HEADER)
        .is_some_and(|w| w.as_bytes() == b"reload")
    {
        return Relayed::Reload;
    }
    let status = resp.status();
    let kind = resp.headers().get(header::CONTENT_TYPE).cloned();
    let streamed = kind
        .as_ref()
        .and_then(|k| k.to_str().ok())
        .is_some_and(|k| k.starts_with("text/event-stream"));
    if call.stream && status == StatusCode::OK && streamed {
        return Relayed::Stream(resp.into_body());
    }
    match tokio::time::timeout_at(by, collect(resp.into_body(), body_max)).await {
        Err(_) => Relayed::Failed(Raw::Timeout),
        Ok(Err(raw)) => Relayed::Failed(raw),
        Ok(Ok(body)) => Relayed::Answer { status, kind, body },
    }
}

/// Logs a failed ask by its kind only, and only when the kind changes, so
/// a poll that stays broken says so once and not every round; the ending
/// of a fault is said once too. `said` words the line for a subject and a
/// kind, `recovered` the line that the subject reads again. The maps of
/// both polls share this shape, so each subject owns one kept kind.
pub(crate) fn fault_said(
    faults: &Mutex<BTreeMap<String, String>>,
    subject: &str,
    fault: Option<String>,
    said: impl Fn(&str, &str) -> String,
    recovered: impl Fn(&str) -> String,
) {
    let mut faults = lock(faults);
    match fault {
        Some(kind) if faults.get(subject) != Some(&kind) => {
            eprintln!("{}", said(subject, &kind));
            faults.insert(subject.to_owned(), kind);
        }
        Some(_) => {}
        None => {
            if faults.remove(subject).is_some() {
                eprintln!("{}", recovered(subject));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workshop with `jules` signed in and an annex behind it whose door
    /// keeps what it hears.
    struct Named {
        app: std::sync::Arc<crate::web::App>,
        id: String,
        heard: std::sync::Arc<Mutex<Vec<String>>>,
        _dir: testing::TestDir,
    }

    impl Named {
        async fn new() -> Named {
            use crate::web::{App, ViewListAnnexes};
            use std::sync::Arc;
            use tokio::io::{AsyncReadExt, AsyncWriteExt};

            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let door = listener.local_addr().unwrap();
            let heard: Arc<Mutex<Vec<String>>> = Arc::default();
            let keep = Arc::clone(&heard);
            tokio::spawn(async move {
                while let Ok((mut s, _)) = listener.accept().await {
                    let (mut head, mut some) = (Vec::new(), [0u8; 512]);
                    let read =
                        |head: &[u8]| head.starts_with(b"GET") && head.ends_with(b"\r\n\r\n");
                    while !head.ends_with(b"{}") && !read(&head) {
                        match s.read(&mut some).await {
                            Ok(n) if n > 0 => head.extend_from_slice(&some[..n]),
                            _ => break,
                        }
                    }
                    lock(&keep).push(String::from_utf8_lossy(&head).to_ascii_lowercase());
                    let _ = s
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                              Content-Length: 2\r\nConnection: close\r\n\r\n{}",
                        )
                        .await;
                }
            });

            let dir = testing::TestDir::new("workshop-named");
            let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
            let (notify, _) = tokio::sync::broadcast::channel(16);
            let app = App::new(Arc::new(store), notify, Vec::new());
            let auth = Arc::new(workshop_auth::Auth::new(workshop_auth::Sites {
                origin: "http://industry.tehas".to_owned(),
            }));
            app.sign_in_with(Arc::clone(&auth));
            app.obeya_with(
                ObeyaAccess::new("https://plant.example.org".to_owned(), "key".to_owned())
                    .with_door(door),
            );
            app.view_list_annexes(ViewListAnnexes::serving(&[(
                settings::view::annex::NAME,
                "v2.0.0",
            )]));
            let jules = workshop_auth::Person::new("jules".into(), "tok-jules".into());
            let id = auth.session_for(jules, net::now()).unwrap();
            Named {
                app,
                id,
                heard,
                _dir: dir,
            }
        }

        /// A press at `path` that names `person`, or nobody: its status and
        /// what it says for the relay.
        async fn press(&self, path: &str, person: Option<&str>) -> (u16, Option<String>) {
            use settings::view::annex::{LOGIN_HEADER, RELAY_HEADER};
            let mut req = Request::post(path)
                .header(header::HOST, "industry.tehas")
                .header(header::ORIGIN, "http://industry.tehas")
                .header(
                    header::COOKIE,
                    format!("{}={}", workshop_auth::COOKIE, self.id),
                )
                .header("sec-fetch-site", "same-origin")
                .header(header::CONTENT_TYPE, "application/json")
                .header(RELAY_HEADER, "call")
                .header(super::super::relay::METHOD_HEADER, "POST");
            if let Some(person) = person {
                req = req.header(LOGIN_HEADER, person);
            }
            let req = req.body(axum::body::Body::from("{}")).unwrap();
            let got = std::sync::Arc::clone(&self.app).ask_door(req).await;
            let word = got.headers().get(RELAY_HEADER);
            let word = word.map(|w| w.to_str().unwrap().to_owned());
            (got.status().as_u16(), word)
        }
    }

    /// A factory that a browser names goes no further: the header is
    /// industry's to set.
    #[tokio::test]
    async fn a_factory_a_browser_names_does_not_reach_the_annex() {
        use super::super::relay::{FACTORY_HEADER, METHOD_HEADER};
        use settings::view::annex::RELAY_HEADER;
        let r = Named::new().await;
        for (method, accept) in [
            (Method::GET, "application/json"),
            (Method::GET, "text/event-stream"),
            (Method::POST, "application/json"),
        ] {
            let body = if method == Method::GET { "" } else { "{}" };
            let req = Request::builder()
                .method(&method)
                .uri(DRAFTS)
                .header(header::HOST, "industry.tehas")
                .header(
                    header::COOKIE,
                    format!("{}={}", workshop_auth::COOKIE, r.id),
                )
                .header(header::ACCEPT, accept)
                .header(RELAY_HEADER, "call")
                .header(METHOD_HEADER, "PUT")
                .header(FACTORY_HEADER, "crane-works")
                .body(axum::body::Body::from(body))
                .unwrap();
            let got = std::sync::Arc::clone(&r.app).ask_door(req).await;
            assert_eq!(got.status(), StatusCode::OK, "{method} {accept}");
        }
        let heard = lock(&r.heard).clone();
        assert_eq!(heard.len(), 3);
        for call in &heard {
            assert!(call.contains(" /api/f/acme-web/drafts "), "{call}");
            for gone in [FACTORY_HEADER, "crane-works"] {
                assert!(!call.contains(gone), "{call}");
            }
        }
    }

    const DRAFTS: &str = "/relay/obeya/f/acme-web/drafts";

    /// A call through the relay that names nobody goes on as it did before
    /// there was such a header: the annex knows the person from the session.
    #[tokio::test]
    async fn a_relayed_press_that_names_nobody_reaches_the_annex() {
        let r = Named::new().await;
        assert_eq!(r.press(DRAFTS, None).await, (200, None));
        let heard = lock(&r.heard).clone();
        assert_eq!(heard.len(), 1);
        assert!(heard[0].starts_with("post /api/f/acme-web/drafts "));
        let session = format!("\r\n{}: ", crate::web::SESSION_HEADER);
        assert!(heard[0].contains(&session));
    }

    /// A relayed press for another person is refused in the relay's own
    /// word, so the view does not take the 409 for the annex's, and the
    /// annex is asked nothing. Outside the relay the 409 has no such word.
    #[tokio::test]
    async fn a_relayed_press_for_another_person_is_the_relays_refusal() {
        let r = Named::new().await;
        let refused = Some("refused".to_owned());
        assert_eq!(r.press(DRAFTS, Some("teammate")).await, (409, refused));
        let act = "/api/acme-web/ticket/1/act";
        assert_eq!(r.press(act, Some("teammate")).await, (409, None));
        assert!(lock(&r.heard).is_empty());
    }

    /// The header in which a page's press names its person stays at the
    /// workshop's door: a relayed write goes on to the annex without it.
    #[tokio::test]
    async fn the_named_person_of_a_press_does_not_reach_the_annex() {
        let r = Named::new().await;
        assert_eq!(r.press(DRAFTS, Some("JuLes")).await, (200, None));
        let heard = lock(&r.heard).clone();
        assert_eq!(heard.len(), 1);
        for gone in [settings::view::annex::LOGIN_HEADER, "jules"] {
            assert!(!heard[0].contains(gone), "{gone}: {}", heard[0]);
        }
    }
    use crate::web::asker;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// What the fake door answers, and what the last ask brought it.
    #[derive(Clone)]
    struct Says {
        status: u16,
        body: Vec<u8>,
        delay: Duration,
        /// Answer with a body that breaks mid-read: the head promises
        /// more than is written, then the connection closes.
        broken: bool,
        asked: Arc<Mutex<String>>,
    }

    impl Says {
        fn to(status: u16, body: &str) -> Self {
            Says {
                status,
                body: body.as_bytes().to_vec(),
                delay: Duration::ZERO,
                broken: false,
                asked: Arc::new(Mutex::new(String::new())),
            }
        }
    }

    /// A door at the returned address, answering every ask with what
    /// `says` holds and keeping the request head of the last one.
    async fn fake_door(says: Says) -> std::net::SocketAddr {
        let says = Arc::new(Mutex::new(says));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let says = Arc::clone(&says);
                tokio::spawn(async move {
                    let says = says.lock().unwrap().clone();
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                            break;
                        }
                        head.push(byte[0]);
                    }
                    *says.asked.lock().unwrap() = String::from_utf8_lossy(&head).to_string();
                    tokio::time::sleep(says.delay).await;
                    let promised = says.body.len() + if says.broken { 50 } else { 0 };
                    let answer = format!(
                        "HTTP/1.1 {} X\r\nContent-Length: {promised}\r\nConnection: close\r\n\r\n",
                        says.status,
                    );
                    let _ = stream.write_all(answer.as_bytes()).await;
                    let _ = stream.write_all(&says.body).await;
                });
            }
        });
        door
    }

    fn access(door: std::net::SocketAddr) -> ObeyaAccess {
        ObeyaAccess::new(
            "https://obeya.example.org".to_owned(),
            "test-key".to_owned(),
        )
        .with_door(door)
    }

    async fn ask(says: Says, path: &str, key: bool) -> (Raw, String) {
        let asked = Arc::clone(&says.asked);
        let door = fake_door(says).await;
        let raw = ask_obeya(
            &asker(),
            &access(door),
            path,
            key,
            4096,
            Duration::from_secs(2),
        )
        .await;
        let head = asked.lock().unwrap().clone();
        (raw, head)
    }

    #[tokio::test]
    async fn told_no_door_nothing_is_asked() {
        let o = ObeyaAccess::new(
            "https://obeya.example.org".to_owned(),
            "test-key".to_owned(),
        );
        assert!(matches!(
            ask_obeya(
                &asker(),
                &o,
                "/bridge/x.json",
                true,
                4096,
                Duration::from_secs(1)
            )
            .await,
            Raw::NoDoor
        ));
    }

    #[tokio::test]
    async fn a_read_answer_comes_whole_with_the_key_when_asked_for() {
        let (raw, head) = ask(Says::to(200, "hello"), "/bridge/one.json", true).await;
        match raw {
            Raw::Ok(body) => assert_eq!(body, Bytes::from_static(b"hello")),
            other => panic!("a good answer reads, not {other:?}"),
        }
        let head = head.to_lowercase();
        assert!(head.starts_with("get /bridge/one.json"), "{head}");
        assert!(head.contains("host: obeya.example.org"), "{head}");
        assert!(
            head.contains(&format!("{OBEYA_KEY_HEADER}: test-key")),
            "{head}"
        );
    }

    #[tokio::test]
    async fn a_public_ask_keeps_the_key_home() {
        let (raw, head) = ask(Says::to(200, "list"), "/view-list", false).await;
        assert!(matches!(raw, Raw::Ok(_)));
        let head = head.to_lowercase();
        assert!(head.contains("host: obeya.example.org"), "{head}");
        assert!(!head.contains(OBEYA_KEY_HEADER), "{head}");
    }

    #[tokio::test]
    async fn a_missing_answer_is_not_served() {
        let (raw, _) = ask(Says::to(404, ""), "/view-list", false).await;
        assert!(matches!(raw, Raw::NotFound));
    }

    #[tokio::test]
    async fn another_status_carries_its_number() {
        let (raw, _) = ask(Says::to(503, "later"), "/view-list", false).await;
        assert!(matches!(raw, Raw::Status(503)));
    }

    #[tokio::test]
    async fn a_body_over_the_cap_is_too_large() {
        let door = fake_door(Says::to(200, &"x".repeat(100))).await;
        let raw = ask_obeya(
            &asker(),
            &access(door),
            "/view-list",
            false,
            10,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(raw, Raw::TooLarge));
    }

    /// The cap never swallows an error status: a proxy error page over
    /// the cap says its kind, as the same status with a small body does
    /// (#2866).
    #[tokio::test]
    async fn an_error_status_under_a_body_over_the_cap_says_its_kind() {
        let door = fake_door(Says::to(502, &"x".repeat(100))).await;
        let raw = ask_obeya(
            &asker(),
            &access(door),
            "/view-list",
            false,
            10,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(raw, Raw::Status(502)), "{raw:?}");
    }

    #[tokio::test]
    async fn a_not_found_under_a_body_over_the_cap_is_not_served() {
        let door = fake_door(Says::to(404, &"x".repeat(100))).await;
        let raw = ask_obeya(
            &asker(),
            &access(door),
            "/view-list",
            false,
            10,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(raw, Raw::NotFound), "{raw:?}");
    }

    #[tokio::test]
    async fn a_body_broken_mid_read_is_broken() {
        let says = Says {
            broken: true,
            ..Says::to(200, "only some of it")
        };
        let (raw, _) = ask(says, "/view-list", false).await;
        assert!(matches!(raw, Raw::BrokenBody));
    }

    #[tokio::test]
    async fn a_door_that_is_not_there_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        drop(listener);
        let raw = ask_obeya(
            &asker(),
            &access(door),
            "/view-list",
            false,
            4096,
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(raw, Raw::Refused));
    }

    #[tokio::test]
    async fn a_slow_door_times_out() {
        let says = Says {
            delay: Duration::from_millis(500),
            ..Says::to(200, "late")
        };
        let door = fake_door(says).await;
        let raw = ask_obeya(
            &asker(),
            &access(door),
            "/view-list",
            false,
            4096,
            Duration::from_millis(50),
        )
        .await;
        assert!(matches!(raw, Raw::Timeout));
    }

    #[test]
    fn a_kind_is_said_once_and_its_ending_once() {
        let faults: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
        let said = |s: &str, k: &str| format!("{s}: {k}");
        let back = |s: &str| format!("{s} is read again");
        fault_said(
            &faults,
            settings::view::annex::NAME,
            Some("timeout".to_owned()),
            said,
            back,
        );
        assert_eq!(
            lock(&faults)
                .get(settings::view::annex::NAME)
                .map(String::as_str),
            Some("timeout")
        );
        // The same kind again changes nothing; a new kind replaces it.
        fault_said(
            &faults,
            settings::view::annex::NAME,
            Some("timeout".to_owned()),
            said,
            back,
        );
        assert_eq!(lock(&faults).len(), 1);
        fault_said(
            &faults,
            settings::view::annex::NAME,
            Some("refused".to_owned()),
            said,
            back,
        );
        assert_eq!(
            lock(&faults)
                .get(settings::view::annex::NAME)
                .map(String::as_str),
            Some("refused")
        );
        // The ending empties it, and an ending with nothing to end does
        // not keep an entry.
        fault_said(&faults, settings::view::annex::NAME, None, said, back);
        assert!(lock(&faults).is_empty());
        fault_said(&faults, settings::view::annex::NAME, None, said, back);
        assert!(lock(&faults).is_empty());
    }
}

#[cfg(test)]
mod relayed {
    use std::net::SocketAddr;
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use settings::view::annex::FRAMED_HEADER;

    use super::super::SESSION_HEADER;
    use super::super::relay::FACTORY_HEADER;
    use super::*;

    const KEY: &str = "annex-key-not-real";
    const SESSION: &str = "a-session-of-the-person";
    const ANSWER: &[u8] =
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}";

    type Heard = Arc<Mutex<Vec<String>>>;

    /// One request of `s`, its head and its body, or None at the end.
    async fn request(s: &mut TcpStream) -> Option<String> {
        let mut all = Vec::new();
        while !all.ends_with(b"\r\n\r\n") {
            all.push(s.read_u8().await.ok()?);
        }
        let head = String::from_utf8(all.clone()).unwrap().to_lowercase();
        let length = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length: "));
        let mut body = vec![0; length.map_or(0, |n| n.parse().unwrap())];
        s.read_exact(&mut body).await.ok()?;
        all.extend(body);
        Some(String::from_utf8(all).unwrap())
    }

    /// A door that keeps what it hears and answers the first `answered`
    /// requests on kept connections. It closes at the next one, unanswered.
    async fn door(answered: usize) -> (SocketAddr, Heard) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let heard = Heard::default();
        let keep = Arc::clone(&heard);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                while let Some(call) = request(&mut s).await {
                    lock(&keep).push(call);
                    if lock(&keep).len() > answered {
                        break;
                    }
                    s.write_all(ANSWER).await.unwrap();
                }
            }
        });
        (at, heard)
    }

    fn sent_as(method: Method) -> Relay<'static> {
        let writes = method != Method::GET;
        Relay {
            method,
            target: "/api/f/acme-web/drafts?since=3",
            key: KEY,
            session: SESSION,
            framed: Some("v2.0.0"),
            factory: Some("acme-web"),
            stream: false,
            body: writes.then(|| Bytes::from_static(b"{\"a\":1}")),
        }
    }

    async fn relay(client: &Asker, at: SocketAddr, call: Relay<'_>) -> Relayed {
        let limit = Duration::from_secs(5);
        relay_door(client, Some(at), "plant.example.org", call, 1024, limit).await
    }

    /// The whole call as an annex gets it: these headers and no other, the key
    /// once in all its bytes, and the factory only where there is one.
    #[tokio::test]
    async fn an_annex_hears_its_key_once_and_the_factory_once_or_never() {
        let (at, heard) = door(usize::MAX).await;
        let client = crate::web::asker();
        let mut sent = Vec::new();
        for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] {
            for stream in [false, true] {
                for factory in [Some("acme-web"), None] {
                    let method = Method::from_bytes(method.as_bytes()).unwrap();
                    if stream && method != Method::GET {
                        continue;
                    }
                    let writes = method != Method::GET;
                    let one = Relay {
                        stream,
                        factory,
                        ..sent_as(method)
                    };
                    let got = relay(&client, at, one).await;
                    assert!(matches!(got, Relayed::Answer { .. }), "{got:?}");
                    sent.push((writes, factory));
                }
            }
        }
        let heard = lock(&heard).clone();
        assert_eq!((heard.len(), sent.len()), (12, 12));
        for (call, (writes, factory)) in heard.iter().zip(sent) {
            for once in [KEY, SESSION] {
                assert_eq!(call.matches(once).count(), 1, "{call}");
            }
            let (head, body) = call.split_once("\r\n\r\n").unwrap();
            assert_eq!(body, if writes { "{\"a\":1}" } else { "" });
            let mut lines: Vec<String> = head.lines().skip(1).map(str::to_lowercase).collect();
            lines.retain(|l| !l.starts_with("accept: "));
            lines.sort();
            let mut want = vec![
                "host: plant.example.org".to_owned(),
                format!("{OBEYA_KEY_HEADER}: {KEY}"),
                format!("{FRAMED_HEADER}: v2.0.0"),
                format!("{SESSION_HEADER}: {SESSION}"),
            ];
            if writes {
                want.push("content-type: application/json".to_owned());
                want.push("content-length: 7".to_owned());
            }
            want.extend(factory.map(|f| format!("{FACTORY_HEADER}: {f}")));
            want.sort();
            assert_eq!(lines, want);
        }
    }

    /// Nothing was sent where the door takes no connection. A connection that
    /// is lost after the call went out is another matter: a write may be done.
    #[tokio::test]
    async fn no_connection_is_told_apart_from_a_lost_one() {
        let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let shut = free.local_addr().unwrap();
        drop(free);
        let (at, heard) = door(0).await;
        for method in [Method::GET, Method::PUT] {
            let client = crate::web::asker();
            let got = relay(&client, shut, sent_as(method.clone())).await;
            assert!(matches!(got, Relayed::NoConnection), "{got:?}");
            let got = relay(&client, at, sent_as(method)).await;
            assert!(matches!(got, Relayed::Failed(Raw::Refused)), "{got:?}");
        }
        assert_eq!(lock(&heard).len(), 2);
    }

    /// A write goes out once, also over a connection that was kept from an
    /// earlier call and breaks under it.
    #[tokio::test]
    async fn a_write_that_is_lost_is_not_sent_again() {
        let (at, heard) = door(1).await;
        let client = crate::web::asker();
        let got = relay(&client, at, sent_as(Method::POST)).await;
        assert!(matches!(got, Relayed::Answer { .. }), "{got:?}");
        let got = relay(&client, at, sent_as(Method::POST)).await;
        assert!(matches!(got, Relayed::Failed(Raw::Refused)), "{got:?}");
        assert_eq!(lock(&heard).len(), 2);
    }
}
