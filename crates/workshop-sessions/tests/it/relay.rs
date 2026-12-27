//! The model relay: it adds the gateway key, which only it holds, passes on
//! the calls of its list as they come, and refuses all else.

use std::os::unix::fs::PermissionsExt;

use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use workshop_sessions::Relay;

const KEY: &str = "gw-key-0123456789abcdef0123456789abcdef";

fn scratch() -> TestDir {
    TestDir::new("relay-test")
}

/// Reads one request: its head, and a body of `content-length` bytes.
async fn request(s: &mut TcpStream) -> String {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let text = String::from_utf8_lossy(&got).to_string();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let want = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if body.len() >= want {
                return text;
            }
        }
        let n = s.read(&mut buf).await.unwrap();
        if n == 0 {
            return text;
        }
        got.extend_from_slice(&buf[..n]);
    }
}

/// A relay in front of `gateway`, and where it listens.
async fn relay_to(gateway: &str) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let r = Relay::new(gateway, KEY).unwrap();
    tokio::spawn(r.serve(listener));
    at
}

const ASK: &str = "POST /main/v1/chat/completions?stream=1 HTTP/1.1\r\n\
    Host: 127.0.0.1\r\nAuthorization: Bearer relay\r\nContent-Type: application/json\r\n\
    Content-Length: 7\r\nConnection: close\r\n\r\n{\"a\":1}";

#[tokio::test(flavor = "multi_thread")]
async fn the_key_is_added_here_and_the_answer_streams() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    let (more_tx, more) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let (mut s, _) = gateway.accept().await.unwrap();
        seen_tx.send(request(&mut s).await).unwrap();
        s.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
              transfer-encoding: chunked\r\n\r\n6\r\nfirst\n\r\n",
        )
        .await
        .unwrap();
        more.await.unwrap();
        s.write_all(b"7\r\nsecond\n\r\n0\r\n\r\n").await.unwrap();
    });

    let relay = relay_to(&format!("http://{at}")).await;
    let mut pi = TcpStream::connect(relay).await.unwrap();
    pi.write_all(ASK.as_bytes()).await.unwrap();

    let got = seen.recv().await.unwrap();
    let head = got.to_lowercase();
    assert!(
        got.starts_with("POST /main/v1/chat/completions?stream=1 HTTP/1.1\r\n"),
        "{got}"
    );
    assert!(got.contains(&format!("Bearer {KEY}")), "{got}");
    assert_eq!(head.matches("authorization:").count(), 1, "{got}");
    assert!(!got.contains("Bearer relay"), "{got}");
    assert!(head.contains(&format!("host: {at}")), "{got}");
    assert!(got.ends_with("{\"a\":1}"), "{got}");

    // The first part arrives while the gateway still holds the rest.
    let mut answer = String::new();
    let mut buf = [0u8; 4096];
    while !answer.contains("first") {
        let n = pi.read(&mut buf).await.unwrap();
        assert!(n > 0, "closed early: {answer}");
        answer.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    more_tx.send(()).unwrap();
    pi.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains("second"), "{answer}");
    assert!(!answer.contains(KEY), "{answer}");
}

/// The relay passes on what pi asks a model for and nothing else: what a
/// model server keeps of an earlier answer is no session's to ask for. The
/// gateway hears nothing of the rest.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_question_to_a_model_and_the_list_of_models_pass() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    let (seen_tx, mut seen) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = gateway.accept().await.unwrap();
            let got = request(&mut s).await;
            let line = got.lines().next().unwrap_or_default().to_owned();
            seen_tx.send(line).unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .await
                .unwrap();
        }
    });
    let relay = relay_to(&format!("http://{at}")).await;
    let ask = async |line: &str| {
        let mut pi = TcpStream::connect(relay).await.unwrap();
        let head = "Host: 127.0.0.1\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        let text = format!("{line} HTTP/1.1\r\n{head}");
        pi.write_all(text.as_bytes()).await.unwrap();
        let mut answer = String::new();
        pi.read_to_string(&mut answer).await.unwrap();
        answer
    };
    for line in [
        "POST /main/v1/chat/completions",
        "POST /v1/completions",
        "GET /main/v1/models",
    ] {
        let answer = ask(line).await;
        assert!(answer.starts_with("HTTP/1.1 200"), "{line}: {answer}");
        let passed = seen.recv().await.unwrap();
        assert!(passed.starts_with(line), "{passed}");
    }
    for line in [
        "POST /main/v1/responses",
        "GET /main/v1/responses/resp_1",
        "DELETE /main/v1/responses/resp_1",
        "GET /main/v1/chat/completions",
        "GET /main/v1/chat/completions/chatcmpl-1",
        "POST /main/v1/chat/completions/chatcmpl-1",
        "GET /main/v1/files",
        "POST /main/v1/files",
        "GET /main/v1/batches",
        "GET /main/v1/models/../responses/resp_1",
        "GET /main/v1/models/%2e%2e/files",
        "GET /main/v1//files",
        "POST /main/v1/models",
        "GET /",
    ] {
        let answer = ask(line).await;
        assert!(answer.starts_with("HTTP/1.1 404"), "{line}: {answer}");
        assert!(seen.try_recv().is_err(), "{line} reached the gateway");
    }
    // Who set such a model reads why, and what to set.
    let answer = ask("POST /main/v1/responses").await;
    for word in [
        "may keep what is asked",
        "models.json",
        "openai-completions",
    ] {
        assert!(answer.contains(word), "{word}: {answer}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn hop_headers_on_the_answer_are_not_passed_on() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut s, _) = gateway.accept().await.unwrap();
        request(&mut s).await;
        s.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\n\
              proxy-connection: keep-alive\r\nkeep-alive: timeout=5\r\n\
              connection: x-named\r\nx-named: yes\r\nx-kept: yes\r\ncontent-length: 2\r\n\r\nok",
        )
        .await
        .unwrap();
    });

    let relay = relay_to(&format!("http://{at}")).await;
    let mut pi = TcpStream::connect(relay).await.unwrap();
    pi.write_all(ASK.as_bytes()).await.unwrap();
    let mut answer = String::new();
    pi.read_to_string(&mut answer).await.unwrap();
    let head = answer.to_lowercase();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(head.contains("x-kept: yes"), "{answer}");
    assert!(!head.contains("proxy-connection"), "{answer}");
    assert!(!head.contains("keep-alive"), "{answer}");
    assert!(!head.contains("x-named"), "{answer}");
    assert!(answer.ends_with("ok"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_that_cannot_be_reached_is_a_502_without_the_key() {
    // Bound, then closed, so nothing answers there.
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gone.local_addr().unwrap();
    drop(gone);
    let relay = relay_to(&format!("http://{at}")).await;
    let mut pi = TcpStream::connect(relay).await.unwrap();
    pi.write_all(ASK.as_bytes()).await.unwrap();
    let mut answer = String::new();
    pi.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    assert!(
        answer.contains("content-type: text/plain; charset=utf-8"),
        "{answer}"
    );
    assert!(!answer.contains(KEY), "{answer}");
}

/// A target that has no path (`*`, a host alone) has no place behind the
/// gateway's address, and a TRACE or a CONNECT is no call to a model.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_no_call_to_a_model_is_refused_and_nothing_is_asked() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    let mut wrong = Vec::new();
    let (path, method) = (
        "not a path the gateway can take",
        "the gateway takes no TRACE and no CONNECT",
    );
    for (line, why) in [
        ("OPTIONS *", path),
        ("GET gw.example:443", path),
        ("CONNECT gw.example:443", method),
        ("CONNECT /main/v1/models", method),
        ("TRACE /main/v1/models", method),
    ] {
        let relay = relay_to(&format!("http://{at}")).await;
        let mut pi = TcpStream::connect(relay).await.unwrap();
        let head = format!("{line} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        pi.write_all(head.as_bytes()).await.unwrap();
        let mut answer = String::new();
        tokio::select! {
            read = pi.read_to_string(&mut answer) => { read.unwrap(); }
            asked = gateway.accept() => {
                let got = request(&mut asked.unwrap().0).await;
                wrong.push(format!("{line}: the gateway got {got:?}"));
                continue;
            }
        }
        if !answer.starts_with("HTTP/1.1 400 ") || !answer.contains(why) {
            wrong.push(format!("{line}: answered {answer:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The form of a call is judged first, then the list of what the relay passes
/// on. A caller's key changes neither answer, and the gateway hears nothing.
/// The list compares the path whole and as it was written. Nobody judges the
/// query of a model call, neither here nor at the gateway.
#[tokio::test(flavor = "multi_thread")]
async fn the_form_is_judged_before_the_list_and_whoever_calls() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = relay_to(&format!("http://{}", gateway.local_addr().unwrap())).await;
    let (path, method, unlisted) = (
        "not a path the gateway can take",
        "the gateway takes no TRACE and no CONNECT",
        "the workshop's relay passes on chat/completions, completions and the list of models alone",
    );
    let long = format!("GET /{}/v1/models", "a".repeat(64));
    let mut calls = vec![
        // Wrong in both ways: the form answers.
        ("TRACE /main/admin".to_owned(), "400", method),
        ("CONNECT /main/admin".to_owned(), "400", method),
        ("CONNECT gw.example:443".to_owned(), "400", method),
        ("OPTIONS *".to_owned(), "400", path),
        // Right in its form, and not on the list.
        ("GET /main/admin".to_owned(), "404", unlisted),
        // On the list with another method. A HEAD's answer has no body.
        ("GET /v1/completions".to_owned(), "404", unlisted),
        ("GET /main/v1/chat/completions".to_owned(), "404", unlisted),
        ("POST /main/v1/models".to_owned(), "404", unlisted),
        ("HEAD /main/v1/models".to_owned(), "404", ""),
        ("GET /v1/v1/models".to_owned(), "404", unlisted),
        ("GET /a/b/v1/models".to_owned(), "404", unlisted),
        ("GET /MAIN/v1/models".to_owned(), "404", unlisted),
        ("GET /-a/v1/models".to_owned(), "404", unlisted),
        (long, "404", unlisted),
    ];
    for crooked in [
        "/main/../v1/models",
        "/main/%2e%2e/v1/models",
        "//v1/models",
        "/v1/models/",
        "/main//v1/models",
        "/main/v1%2fmodels",
    ] {
        calls.push((format!("GET {crooked}"), "404", unlisted));
        calls.push((format!("TRACE {crooked}"), "400", method));
    }
    let keys = [
        String::new(),
        "Authorization: Bearer other\r\n".to_owned(),
        format!("Authorization: Bearer {KEY}\r\n"),
    ];
    let mut wrong = Vec::new();
    for (line, status, why) in &calls {
        for key in &keys {
            let mut pi = TcpStream::connect(relay).await.unwrap();
            let head = format!("Host: 127.0.0.1\r\n{key}Connection: close\r\n\r\n");
            pi.write_all(format!("{line} HTTP/1.1\r\n{head}").as_bytes())
                .await
                .unwrap();
            let mut answer = String::new();
            tokio::select! {
                read = pi.read_to_string(&mut answer) => { read.unwrap(); }
                _ = gateway.accept() => {
                    wrong.push(format!("{line}, {key:?}: the gateway was asked"));
                    continue;
                }
            }
            let answers = answer.starts_with(&format!("HTTP/1.1 {status} "));
            if !answers || !answer.ends_with(why) || answer.contains(KEY) {
                wrong.push(format!("{line}, {key:?}: answered {answer:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    // What is on the list goes on as it was written. A whole URL names no
    // other place to go.
    let longest = format!("/{}/v1/models", "a".repeat(63));
    for (target, there) in [
        ("/main/v1/models?x=/../y", "/main/v1/models?x=/../y"),
        (&longest, &longest),
        ("http://elsewhere.example/main/v1/models", "/main/v1/models"),
    ] {
        let mut pi = TcpStream::connect(relay).await.unwrap();
        let head = "Host: 127.0.0.1\r\nConnection: close\r\n\r\n";
        pi.write_all(format!("GET {target} HTTP/1.1\r\n{head}").as_bytes())
            .await
            .unwrap();
        let mut answer = String::new();
        let mut s = tokio::select! {
            asked = gateway.accept() => asked.unwrap().0,
            _ = pi.read_to_string(&mut answer) => panic!("{target}: answered {answer:?}"),
        };
        let got = request(&mut s).await;
        let host = format!("host: {}", gateway.local_addr().unwrap());
        assert_eq!(got.lines().next(), Some(&*format!("GET {there} HTTP/1.1")));
        assert!(got.lines().any(|l| l == host), "{got}");
    }
}

/// What the caller's `Connection` names is for the relay alone, a name behind
/// one that is empty or no name and one between tabs too. The key the relay
/// adds goes on whatever is named.
#[tokio::test(flavor = "multi_thread")]
async fn what_connection_names_stays_here_and_the_key_goes_on() {
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    let relay = relay_to(&format!("http://{at}")).await;
    let mut pi = TcpStream::connect(relay).await.unwrap();
    pi.write_all(
        b"GET /main/v1/models HTTP/1.1\r\nHost: 127.0.0.1\r\nX-One: 1\r\nX-Two: 2\r\n\
          X-Three: 3\r\nX-Four: 4\r\nX-Five: 5\r\nX-Six: 6\r\nConnection: close, X-One\r\n\
          Connection: authorization, host,x-two\r\nConnection: no name, x-four\r\n\
          Connection: , ,x-five\r\nConnection: close,\tx-six\t\r\n\r\n",
    )
    .await
    .unwrap();
    let (mut s, _) = gateway.accept().await.unwrap();
    let got = request(&mut s).await;
    let mut lines: Vec<&str> = got.lines().skip(1).filter(|l| !l.is_empty()).collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            format!("authorization: Bearer {KEY}"),
            format!("host: {at}"),
            "x-three: 3".to_owned(),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_that_never_answers_is_a_502_at_the_bound() {
    // It takes the request and holds the connection open with no answer.
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    let (held_tx, held) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let (mut s, _) = gateway.accept().await.unwrap();
        request(&mut s).await;
        let _ = held.await;
        drop(s);
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = listener.local_addr().unwrap();
    let bound = std::time::Duration::from_millis(300);
    let r = Relay::new(&format!("http://{at}"), KEY)
        .unwrap()
        .within(bound);
    tokio::spawn(r.serve(listener));

    let started = std::time::Instant::now();
    let mut pi = TcpStream::connect(relay).await.unwrap();
    pi.write_all(ASK.as_bytes()).await.unwrap();
    let mut answer = String::new();
    // Bounded here too, so a relay with no bound fails the test, not hangs it.
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        pi.read_to_string(&mut answer),
    )
    .await
    .expect("the relay answered within 5 s")
    .unwrap();
    assert!(answer.starts_with("HTTP/1.1 502"), "{answer}");
    assert!(
        answer.contains("content-type: text/plain; charset=utf-8"),
        "{answer}"
    );
    assert!(answer.contains("did not answer in time"), "{answer}");
    assert!(!answer.contains(KEY), "{answer}");
    let took = started.elapsed();
    assert!(took >= bound, "answered before the bound: {took:?}");
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    let _ = held_tx.send(());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_streams_past_the_bound_is_not_cut() {
    // The head comes at once; the rest of the body only after twice the
    // relay's bound. Only the head is bounded, so all of it reaches pi.
    let gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = gateway.local_addr().unwrap();
    let bound = std::time::Duration::from_millis(300);
    tokio::spawn(async move {
        let (mut s, _) = gateway.accept().await.unwrap();
        request(&mut s).await;
        s.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
              transfer-encoding: chunked\r\n\r\n6\r\nfirst\n\r\n",
        )
        .await
        .unwrap();
        tokio::time::sleep(bound * 2).await;
        s.write_all(b"7\r\nsecond\n\r\n0\r\n\r\n").await.unwrap();
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = listener.local_addr().unwrap();
    let r = Relay::new(&format!("http://{at}"), KEY)
        .unwrap()
        .within(bound);
    tokio::spawn(r.serve(listener));

    let mut pi = TcpStream::connect(relay).await.unwrap();
    pi.write_all(ASK.as_bytes()).await.unwrap();
    let mut answer = String::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        pi.read_to_string(&mut answer),
    )
    .await
    .expect("the relay answered within 5 s")
    .unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains("first"), "{answer}");
    assert!(answer.contains("second"), "{answer}");
}

#[test]
fn the_key_comes_from_a_private_file_and_a_bad_one_is_refused() {
    let d = scratch();
    let file = d.join("key");
    assert!(workshop_sessions::key(&file).is_err());
    // Not `write_exe`: the relay reads this file, never exec's it, so there is
    // no race here, and each mode below is the thing being asserted.
    for bad in ["", "short", "has a space in it 0123456789abcdef0123"] {
        std::fs::write(&file, bad).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let e = workshop_sessions::key(&file).unwrap_err();
        assert!(bad.is_empty() || !e.contains(bad), "the key is in: {e}");
    }
    std::fs::write(&file, format!("{KEY}\n")).unwrap();
    assert_eq!(workshop_sessions::key(&file).unwrap(), KEY);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    assert!(
        workshop_sessions::key(&file).is_err(),
        "a file others can read"
    );
}

#[test]
fn the_relay_listens_on_this_machine_only() {
    assert!(workshop_sessions::listen_addr("127.0.0.1:4000").is_ok());
    assert!(workshop_sessions::listen_addr("[::1]:4000").is_ok());
    for bad in ["0.0.0.0:4000", "192.0.2.1:4000", "[::]:4000", "nowhere"] {
        assert!(workshop_sessions::listen_addr(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_gateway_is_an_http_or_https_url_as_the_settings_take_it() {
    assert!(Relay::new("http://gateway.example:8080", KEY).is_ok());
    assert!(Relay::new("https://gateway.example/", KEY).is_ok());
    assert!(Relay::new("https://gateway.example/base", KEY).is_ok());
    for bad in [
        "gateway.example",
        "ftp://gateway.example",
        "http://user:pw@gateway.example",
        "http://gateway.example/?a=1",
    ] {
        assert!(Relay::new(bad, KEY).is_err(), "{bad}");
    }
}

/// The relay puts the gateway key on every request, so it sends it only to
/// the hosts the settings rule allows (#1080): https anywhere, plain http to
/// a local address. A name is judged where the relay connects.
#[test]
fn the_gateway_key_goes_over_plain_http_only_to_a_local_address() {
    for good in [
        "http://192.0.2.1:8480",
        "http://127.0.0.1:8480",
        "https://8.8.4.4:8480",
    ] {
        assert!(Relay::new(good, KEY).is_ok(), "{good}");
    }
    for bad in ["http://8.8.4.4:8480", "http://1.1.1.1/"] {
        let e = Relay::new(bad, KEY).err().unwrap();
        assert!(e.contains("use https"), "{bad}: {e}");
        assert!(!e.contains(KEY), "the key is never shown");
    }
}

/// The relay's listener serves within the limits of `net::serve`: a head
/// has its time, and a caller past the most is refused.
///
/// The clock stands while bytes are under way. The end of a connection may be
/// late too: a program that another test of this process starts holds a copy of
/// every socket until its own first step.
#[tokio::test(start_paused = true)]
async fn the_relay_serves_within_its_limits() {
    let relay = relay_to("http://127.0.0.1:9").await;
    let soon = std::time::Duration::from_secs(3);
    let mut held = Vec::new();
    // The callers are taken in their order, so the time of each one held runs
    // once the one past them has its answer.
    let refused = testing::standing(async {
        for _ in 0..net::RELAY_MOST {
            let mut s = TcpStream::connect(relay).await.unwrap();
            s.write_all(b"POST / HTTP/1.1\r\n").await.unwrap();
            held.push(s);
        }
        let mut past = TcpStream::connect(relay).await.unwrap();
        past.write_all(ASK.as_bytes()).await.unwrap();
        let mut got = String::new();
        let end = tokio::time::timeout(soon, past.read_to_string(&mut got)).await;
        end.map(|_| got)
    });
    assert_eq!(
        *refused.await.expect("past the most and not refused"),
        *net::refusal("text/plain; charset=utf-8", net::TOO_MANY)
    );
    tokio::time::sleep(net::HEAD_TIME + soon).await;
    for s in &mut held {
        let mut rest = [0; 9];
        let end = testing::standing(tokio::time::timeout(soon, s.read(&mut rest))).await;
        assert_eq!(end.expect("open past the head's time").unwrap(), 0);
    }
}
