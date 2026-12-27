//! `industry-workshop queue`: how millwright reads and moves a factory's
//! queue. It asks the workshop on this machine, by the socket for that
//! factory's sessions where there is one ([`workshop::mill_path`]).
//!
//! Where there is none it asks the people's address, as before the socket.
//! Only a socket that is not there leads there: one that refuses, or does
//! not answer, is an error that is said. Where the Interface's program has the
//! people's address the socket is there, so this second way is not taken.

use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::header::{CONTENT_TYPE, HOST};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, UnixStream};

/// Where the people's address is said, which serve puts in pi's environment.
pub const LISTEN_ENV: &str = "INDUSTRY_WORKSHOP_LISTEN";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 4 << 20;

/// Why there is no answer to print: the exit code, and what to say.
type Failed = (u8, String);

/// Asks, prints the answer or says why there is none, and gives back the exit
/// code.
pub async fn command(factory: &str, m: Option<queue::Move>) -> u8 {
    let listen = std::env::var(LISTEN_ENV).ok();
    match ask(
        &workshop::mill_path(factory),
        listen.as_deref(),
        factory,
        m,
        TIMEOUT,
    )
    .await
    {
        Ok(answer) => {
            println!("{answer}");
            0
        }
        Err((code, why)) => {
            eprintln!("industry-workshop: {why}");
            code
        }
    }
}

/// The queue of `factory`, after the move `m` when there is one: asked on
/// the socket `mill`, or at `listen` where there is no such socket, and
/// answered whole `within` that time.
async fn ask(
    mill: &Path,
    listen: Option<&str>,
    factory: &str,
    m: Option<queue::Move>,
    within: Duration,
) -> Result<String, Failed> {
    let body = m
        .map(|m| serde_json::to_string(&m))
        .transpose()
        .map_err(|e| (1, e.to_string()))?;
    let limit = tokio::time::Instant::now() + within;
    let late = |at: &str| {
        let why = format!("industry-workshop at {at} did not answer in time");
        move |_| (1, why)
    };
    let at = mill.display().to_string();
    let connected = tokio::time::timeout_at(limit, UnixStream::connect(mill))
        .await
        .map_err(late(&at))?;
    let (status, body) = match connected {
        Ok(stream) => {
            let req = request("mill.sock", &workshop::mill_queue(factory), body)?;
            tokio::time::timeout_at(limit, exchange(stream, req))
                .await
                .map_err(late(&at))?
                .map_err(|e| {
                    let hint = match e {
                        Unanswered::Closed(_) => {
                            format!(" (it answers {} alone)", workshop::mill_socket(factory))
                        }
                        Unanswered::TooLong | Unanswered::Broken(_) => String::new(),
                    };
                    (1, format!("{at} {e}{hint}"))
                })?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let Some(addr) = listen.and_then(|a| a.parse::<SocketAddr>().ok()) else {
                let why = format!("{at} is not there, and {LISTEN_ENV} is not an address and port");
                return Err((78, why));
            };
            // The chat site answers to this name of the machine itself too.
            let req = request("chat.localhost", &format!("/api/{factory}/queue"), body)?;
            let at = addr.to_string();
            let stream = tokio::time::timeout_at(limit, TcpStream::connect(addr))
                .await
                .map_err(late(&at))?
                .map_err(|e| {
                    let why = format!("industry-workshop at {at} could not be reached: {e}");
                    (1, why)
                })?;
            tokio::time::timeout_at(limit, exchange(stream, req))
                .await
                .map_err(late(&at))?
                .map_err(|e| (1, format!("industry-workshop at {at} {e}")))?
        }
        Err(e) => {
            let user = workshop::mill_socket(factory);
            let why = format!("{at}, which is for {user} alone, could not be reached: {e}");
            return Err((1, why));
        }
    };
    if status.is_success() {
        return Ok(String::from_utf8_lossy(&body).into_owned());
    }
    // A refusal says its sentence as its problem's title (#2093).
    let why = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["title"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("the server answered {status}"));
    Err((1, why))
}

/// A read of the queue at `path`, or the move in `body`.
fn request(host: &str, path: &str, body: Option<String>) -> Result<Request<Full<Bytes>>, Failed> {
    let method = match body {
        Some(_) => Method::POST,
        None => Method::GET,
    };
    Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, host)
        .header(CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|e| (1, e.to_string()))
}

/// Why a connection brought no whole answer, said of the end that was asked.
enum Unanswered {
    /// It closed before an answer began.
    Closed(hyper::Error),
    /// The answer is longer than [`ANSWER_MAX`].
    TooLong,
    /// An answer came that ended early or is no HTTP.
    Broken(String),
}

impl fmt::Display for Unanswered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed(e) => write!(f, "closed the connection with no answer: {e}"),
            Self::TooLong => write!(f, "gave an answer of over {} MiB", ANSWER_MAX >> 20),
            Self::Broken(e) => write!(f, "gave an answer that could not be read whole: {e}"),
        }
    }
}

/// The one request of a connection, and its whole answer.
async fn exchange<S>(
    stream: S,
    req: Request<Full<Bytes>>,
) -> Result<(StatusCode, Bytes), Unanswered>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut asks, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .map_err(Unanswered::Closed)?;
    tokio::spawn(connection);
    let answer = asks.send_request(req).await.map_err(|e| {
        if e.is_parse() {
            Unanswered::Broken(e.to_string())
        } else {
            Unanswered::Closed(e)
        }
    })?;
    let status = answer.status();
    let body = Limited::new(answer.into_body(), ANSWER_MAX)
        .collect()
        .await
        .map_err(|e| {
            if e.is::<LengthLimitError>() {
                Unanswered::TooLong
            } else {
                Unanswered::Broken(e.to_string())
            }
        })?;
    Ok((status, body.to_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::Arc;

    use testing::TestDir;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;
    use workshop::MillSocket;
    use workshop::web::App;

    const FACTORY: &str = "acme-web";

    fn own_uid() -> u32 {
        nix::unistd::getuid().as_raw()
    }

    /// A workshop at the people's address, whose queue has #9 and #10, with a
    /// socket for the uid `agent` where there is one.
    async fn workshop(dir: &TestDir, agent: Option<u32>) -> (Arc<App>, String) {
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(8);
        let tabs = vec![(FACTORY.to_owned(), Arc::new(Quiet) as _)];
        let app = App::new(Arc::new(store), notify, tabs);
        let mut view = queue::View::default();
        for issue in [9, 10] {
            let item = queue::Item {
                issue,
                title: format!("Issue {issue}"),
                state: queue::State::CanStart,
            };
            view.loose.insert(issue, item);
        }
        app.synced(FACTORY, view, vec![9]).await.unwrap();
        if let Some(uid) = agent {
            let listener = UnixListener::bind(dir.path().join("mill.sock")).unwrap();
            let name = workshop::mill_socket(FACTORY);
            let socket = MillSocket {
                name,
                listener,
                uid,
            };
            tokio::spawn(workshop::serve_mill(Arc::clone(&app), socket));
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let listen = listener.local_addr().unwrap().to_string();
        tokio::spawn(Arc::clone(&app).serve(listener));
        (app, listen)
    }

    struct Quiet;
    impl workshop_sessions::Sink for Quiet {
        fn input(&self, _: workshop_sessions::Input) {}
    }

    /// [`super::ask`] with the command's own limit.
    async fn ask(
        mill: &Path,
        listen: Option<&str>,
        factory: &str,
        m: Option<queue::Move>,
    ) -> Result<String, Failed> {
        super::ask(mill, listen, factory, m, TIMEOUT).await
    }

    /// Each factory's queue is asked for on that factory's own socket.
    #[test]
    fn each_factory_has_a_socket_of_its_own_to_ask_on() {
        for (factory, id) in [("acme-web", "96de3724"), ("acme-api", "e3ac557f")] {
            let at = PathBuf::from(format!("/run/industry/mill-{id}.sock"));
            assert_eq!(workshop::mill_path(factory), at);
        }
    }

    /// A socket in `dir` that reads what each peer asks, says `answer` and
    /// closes, or keeps the connection open where it `stays`.
    fn answers(dir: &TestDir, answer: Vec<u8>, stays: bool) -> PathBuf {
        let path = dir.path().join("mill.sock");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let mut kept = Vec::new();
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let asked = stream.read(&mut [0; 8192]).await.unwrap();
                assert_ne!(asked, 0);
                // The other end goes once it has read enough.
                let _ = stream.write_all(&answer).await;
                if stays {
                    kept.push(stream);
                }
            }
        });
        path
    }

    fn pin(issue: u64) -> Option<queue::Move> {
        let text = format!(r#"{{"kind":"pin","pin":{{"issue":{issue}}},"at":0}}"#);
        Some(serde_json::from_str(&text).unwrap())
    }

    /// The socket when it is there, with no people's address to fall back
    /// on, and the people's address when it is not: each a read, a move and
    /// a refused move.
    #[tokio::test]
    async fn it_asks_on_the_socket_or_where_there_is_none_at_the_people_s_address() {
        for agent in [Some(own_uid()), None] {
            let dir = TestDir::new("queue-command");
            let (_app, listen) = workshop(&dir, agent).await;
            let mill = dir.path().join("mill.sock");
            let listen = agent.is_none().then_some(listen.as_str());
            let read = ask(&mill, listen, FACTORY, None).await.unwrap();
            let read: serde_json::Value = serde_json::from_str(&read).unwrap();
            assert_eq!(read["next"], serde_json::json!([9]));
            let moved = ask(&mill, listen, FACTORY, pin(10)).await.unwrap();
            let moved: serde_json::Value = serde_json::from_str(&moved).unwrap();
            assert_eq!(
                moved["order"]["priority"],
                serde_json::json!([{"issue": 10}])
            );
            let (code, why) = ask(&mill, listen, FACTORY, pin(77)).await.unwrap_err();
            assert_eq!(code, 1);
            assert!(why.contains("77"), "{why}");
            let (code, why) = ask(&mill, listen, "other", None).await.unwrap_err();
            assert_eq!(
                (code, why.as_str()),
                (1, "There is nothing here by that name.")
            );
        }
    }

    /// A socket that is there and refuses, or that nobody listens on, is said
    /// and ends it: the people's address is not asked, though it is given and
    /// here would answer.
    #[tokio::test]
    async fn a_socket_that_does_not_answer_is_not_gone_round() {
        // It answers as before the socket, so asking it would succeed.
        let open = TestDir::new("queue-open");
        let (_open, listen) = workshop(&open, None).await;
        assert!(
            ask(&open.path().join("mill.sock"), Some(&listen), FACTORY, None)
                .await
                .is_ok()
        );

        let dir = TestDir::new("queue-refused");
        let agent = Some(own_uid() + 1);
        let (_app, _) = workshop(&dir, agent).await;
        let mill = dir.path().join("mill.sock");
        let (code, why) = ask(&mill, Some(&listen), FACTORY, None).await.unwrap_err();
        assert_eq!(code, 1);
        assert!(why.contains("with no answer"), "{why}");
        assert!(why.contains(&workshop::mill_socket(FACTORY)), "{why}");

        let left = dir.path().join("left.sock");
        drop(UnixListener::bind(&left).unwrap());
        let (code, why) = ask(&left, Some(&listen), FACTORY, None).await.unwrap_err();
        assert_eq!(code, 1);
        assert!(why.contains("could not be reached"), "{why}");
    }

    /// A socket whose mode lets nobody connect. No mode keeps root out, so a
    /// run as root shows nothing and says so.
    #[tokio::test]
    async fn a_socket_with_no_permission_is_an_error() {
        if nix::unistd::geteuid().is_root() {
            eprintln!("skipped: root is refused no socket by its mode");
            return;
        }
        let dir = TestDir::new("queue-closed");
        let (_app, listen) = workshop(&dir, None).await;
        let mill = dir.path().join("mill.sock");
        assert!(ask(&mill, Some(&listen), FACTORY, None).await.is_ok());
        let _listener = UnixListener::bind(&mill).unwrap();
        std::fs::set_permissions(&mill, std::fs::Permissions::from_mode(0o0)).unwrap();
        let (code, why) = ask(&mill, Some(&listen), FACTORY, None).await.unwrap_err();
        assert_eq!(code, 1);
        assert!(why.contains("could not be reached"), "{why}");
        assert!(why.contains("ermission denied"), "{why}");
    }

    /// One limit for all of it: a socket nobody takes the connection of, and
    /// one whose answer begins and never ends.
    #[tokio::test]
    async fn a_socket_that_never_answers_is_an_error_in_time() {
        let dir = TestDir::new("queue-open");
        let (_app, listen) = workshop(&dir, None).await;
        let silent = TestDir::new("queue-silent");
        let nobody = silent.path().join("mill.sock");
        let _listener = UnixListener::bind(&nobody).unwrap();
        let slow = TestDir::new("queue-slow");
        let begun = b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n{".to_vec();
        for mill in [nobody, answers(&slow, begun, true)] {
            let within = Duration::from_millis(300);
            let asked = super::ask(&mill, Some(&listen), FACTORY, None, within);
            let asked = tokio::time::timeout(Duration::from_secs(10), asked).await;
            let (code, why) = asked.expect("the limit holds").unwrap_err();
            assert_eq!(code, 1);
            assert!(why.contains("did not answer in time"), "{why}");
        }
    }

    /// What is said is what happened, and that the socket is for one user
    /// only where that may be why.
    #[tokio::test]
    async fn an_answer_that_is_not_whole_is_said_as_it_is() {
        let head = |length: usize| format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
        let long = head(ANSWER_MAX + 1) + &" ".repeat(ANSWER_MAX + 1);
        for (answer, says, hint) in [
            (String::new(), "closed the connection with no answer", true),
            (long, "an answer of over 4 MiB", false),
            (head(9) + "{", "could not be read whole", false),
            (
                "no HTTP\r\n\r\n".to_owned(),
                "could not be read whole",
                false,
            ),
        ] {
            let dir = TestDir::new("queue-broken");
            let mill = answers(&dir, answer.into_bytes(), false);
            let (code, why) = ask(&mill, None, FACTORY, None).await.unwrap_err();
            assert_eq!(code, 1);
            assert!(why.contains(says), "{why}");
            assert_eq!(why.contains(&workshop::mill_socket(FACTORY)), hint, "{why}");
        }
    }

    #[tokio::test]
    async fn with_neither_it_names_both() {
        let none = Path::new("/no-such-folder/mill.sock");
        for listen in [None, Some("not an address")] {
            let (code, why) = ask(none, listen, FACTORY, None).await.unwrap_err();
            assert_eq!(code, 78);
            assert!(
                why.contains("mill.sock") && why.contains(LISTEN_ENV),
                "{why}"
            );
        }
    }
}
