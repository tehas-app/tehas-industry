//! A program at the factory's address without its private key, and a
//! connection that ends, stalls or changes at any byte.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::time::Instant;

use super::server::{Seen, serve, shell, shows};
use super::*;

const SECOND: Duration = Duration::from_secs(1);
const OK: &str = "HTTP/1.1 200 OK\nContent-Length: 2\n\nab";

fn said(text: &str) -> Vec<Say> {
    vec![Say::Bytes(text.replace('\n', "\r\n").into_bytes())]
}

/// What the way between does with the server's bytes.
#[derive(Clone, Copy, Debug)]
enum Way {
    All,
    /// So many of them, and then silence.
    Stall(usize),
    /// So many of them, and then the end.
    Cut(usize),
    /// All, with one bit turned in the byte at this place.
    Flip(usize),
}

/// A server at the other end of pipes.
struct Far {
    config: Arc<ServerConfig>,
    say: Vec<Say>,
    way: Way,
    seen: Arc<Seen>,
    /// The connections that the client has closed.
    closed: Arc<AtomicUsize>,
}

impl Far {
    fn new(config: ServerConfig, say: Vec<Say>) -> Far {
        Far {
            config: Arc::new(config),
            say,
            way: Way::All,
            seen: Arc::default(),
            closed: Arc::default(),
        }
    }

    async fn dial(&self) -> std::io::Result<DuplexStream> {
        let (ours, near) = duplex(64 << 10);
        let (far, theirs) = duplex(64 << 10);
        let (config, seen) = (Arc::clone(&self.config), Arc::clone(&self.seen));
        tokio::spawn(serve(theirs, config, self.say.clone(), seen));
        tokio::spawn(carry(near, far, self.way, Arc::clone(&self.closed)));
        Ok(ours)
    }

    async fn read(&self, client: &Client, ask: Ask) -> Result<bytes::Bytes, Failure> {
        client.read_over(|| self.dial(), &key(), PATH, ask).await
    }

    /// Whether a byte of a request came since this was last asked.
    async fn asked(&self) -> bool {
        tokio::time::sleep(SECOND / 100).await;
        !std::mem::take(&mut *self.seen.plain.lock().unwrap()).is_empty()
    }
}

async fn carry(near: DuplexStream, far: DuplexStream, way: Way, closed: Arc<AtomicUsize>) {
    let (mut from_client, mut to_client) = tokio::io::split(near);
    let (mut from_server, mut to_server) = tokio::io::split(far);
    let up = async {
        let _ = tokio::io::copy(&mut from_client, &mut to_server).await;
        closed.fetch_add(1, Ordering::SeqCst);
        let _ = to_server.shutdown().await;
    };
    let down = async {
        let (mut some, mut at) = (vec![0; 16 << 10], 0);
        while let Ok(n @ 1..) = from_server.read(&mut some).await {
            let some = &mut some[..n];
            let end = match way {
                Way::Stall(most) | Way::Cut(most) => n.min(most - at),
                Way::Flip(place) if (at..at + n).contains(&place) => {
                    some[place - at] ^= 1;
                    n
                }
                Way::All | Way::Flip(_) => n,
            };
            if to_client.write_all(&some[..end]).await.is_err() {
                break;
            }
            at += end;
            match way {
                Way::Stall(most) if at == most => std::future::pending().await,
                Way::Cut(most) if at == most => break,
                _ => {}
            }
        }
        let _ = to_client.shutdown().await;
    };
    tokio::join!(up, down);
}

fn client_of(pair: &Pair, clock: Arc<dyn TimeProvider>) -> Client {
    let nowhere = "127.0.0.1:1".parse().unwrap();
    Client::with_clock(nowhere, NAME, vec![pin(pair)], clock).unwrap()
}

fn client(pair: &Pair) -> Client {
    client_of(pair, Arc::new(Stands(Some(NOW))))
}

/// The pinned key counts where it is the shown certificate's own and the
/// other side can sign with it, and nowhere else.
#[tokio::test(start_paused = true)]
async fn a_certificate_is_taken_by_its_own_key_alone() {
    let (mine, other) = (Pair::make(), Pair::make());
    let der = mine.cert.to_vec();
    // A public key of P-256 is 91 bytes of DER, from this head on.
    let head = [0x30, 0x59, 0x30, 0x13];
    let at = der.windows(4).position(|w| w == head).unwrap();
    let spki: String = der[at..at + 91]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let dir = TestDir::new("factory-read-hostile");
    for (name, pair) in [("mine.der", &mine), ("other.der", &other)] {
        std::fs::write(dir.join(name), pair.key.secret_der()).unwrap();
    }
    shell(
        &dir,
        &format!(
            "openssl pkey -inform DER -in mine.der -out mine.pem
             openssl pkey -inform DER -in other.der -out other.pem
             openssl req -x509 -key other.pem -days 9 -subj /CN=other -out ca.crt
             openssl req -new -key mine.pem -subj /CN=tehas-read -out mine.csr
             openssl x509 -req -in mine.csr -CA ca.crt -CAkey other.pem -days 9 -out signed.crt
             openssl req -x509 -key other.pem -days 9 -subj /CN=tehas-read \
               -addext 1.2.3.4=DER:{spki} -out hidden.crt"
        ),
    );
    let pem = |name: &str| CertificateDer::from_pem_file(dir.join(name)).unwrap();
    let raw = |bytes: &[u8]| CertificateDer::from(bytes.to_vec());
    let longer = [&der[..], &[0]].concat();
    let client = client(&mine);
    let read = async |chain, key: &PrivateKeyDer<'static>| {
        let far = Far::new(shows(chain, key), said(OK));
        let got = far.read(&client, Ask::Facts).await;
        (got, far.asked().await)
    };

    for (what, chain) in [
        ("signed by another", vec![pem("signed.crt")]),
        ("a long chain", vec![mine.cert.clone(); 50]),
        (
            "another behind it",
            vec![mine.cert.clone(), other.cert.clone()],
        ),
    ] {
        let (got, asked) = read(chain, &mine.key).await;
        assert_eq!((got.unwrap().as_ref(), asked), (&b"ab"[..], true), "{what}");
    }
    let (mine_shown, other_shown) = (Some(mine.spki), Some(other.spki));
    for (what, chain, seen) in [
        ("signed by it", vec![pem("signed.crt")], mine_shown),
        ("in an extension", vec![pem("hidden.crt")], other_shown),
        (
            "second",
            vec![other.cert.clone(), mine.cert.clone()],
            other_shown,
        ),
        (
            "first",
            vec![mine.cert.clone(), other.cert.clone()],
            mine_shown,
        ),
        ("nothing", vec![raw(&[])], None),
        ("zeros", vec![raw(&[0; 500])], None),
        ("nested", vec![raw(&[0x30, 0x80].repeat(8000))], None),
        ("half", vec![raw(&der[..der.len() / 2])], None),
        ("a byte more", vec![raw(&longer)], None),
    ] {
        let (got, asked) = read(chain, &other.key).await;
        let held = vec![pin(&mine)];
        let failure = Failure::NotThisFactory { seen, held };
        assert_eq!((got, asked), (Err(failure), false), "{what}");
    }
    for at in 0..der.len() {
        let mut der = der.clone();
        der[at] ^= 1;
        let (got, asked) = read(vec![raw(&der)], &other.key).await;
        assert!(got.is_err() && !asked, "byte {at} changed: {got:?}");
    }
}

/// At each byte of what the server says before the request: silence, the
/// end, and a changed bit.
#[tokio::test(start_paused = true)]
async fn a_handshake_that_is_not_whole_gets_no_request() {
    let pair = Pair::make();
    let client = client(&pair);
    let mut far = Far::new(pair.config(), said(OK));
    let mut whole = 1;
    loop {
        far.way = Way::Stall(whole);
        let began = Instant::now();
        let got = far.read(&client, Ask::Facts).await;
        assert_eq!(got, Err(Failure::TooSlow), "silence at {whole}");
        if far.asked().await {
            break;
        }
        assert_eq!(began.elapsed().as_secs(), 5, "silence at {whole}");
        whole += 1;
    }
    assert!(whole > 500, "a handshake of {whole} bytes");
    // A signature is some bytes longer or shorter than the one before.
    for at in 1..whole - 8 {
        far.way = Way::Cut(at);
        let got = far.read(&client, Ask::Facts).await;
        assert_eq!(got, Err(Failure::NotReached), "the end at {at}");
        assert!(!far.asked().await, "the end at {at}: a request arrived");
        // Some bits of a record's head mean nothing in TLS 1.3.
        far.way = Way::Flip(at);
        let got = far.read(&client, Ask::Facts).await;
        assert_eq!(got.is_ok(), far.asked().await, "changed at {at}: {got:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_answer_cut_anywhere_is_never_whole() {
    let pair = Pair::make();
    let client = client(&pair);
    for text in [
        "HTTP/1.1 200 OK\nContent-Length: 12\n\n{\"api\":1234}",
        "HTTP/1.1 200 OK\nTransfer-Encoding: chunked\n\n5\n{\"api\n7;a=b\n\":1234}\n0\n\n",
        "HTTP/1.1 103 Early\n\nHTTP/1.1 200 OK\nContent-Length: 2\n\n{}",
        "HTTP/1.1 401 No\nContent-Length: 12\n\n{\"api\":1234}",
    ] {
        let whole = text.replace('\n', "\r\n").into_bytes();
        for cut in 0..whole.len() {
            let mut say = vec![Say::Bytes(whole[..cut].to_vec())];
            let got = Far::new(pair.config(), say.clone())
                .read(&client, Ask::Facts)
                .await;
            let ended = matches!(got, Err(Failure::NotReached | Failure::NotUnderstood));
            assert!(ended, "{text:?} ends at {cut}: {got:?}");
            say.push(Say::Hold);
            let got = Far::new(pair.config(), say).read(&client, Ask::Facts).await;
            assert_eq!(got, Err(Failure::TooSlow), "{text:?} stops at {cut}");
        }
    }
}

/// The factory is busy, and at the next try another stands at its address,
/// or the pin's end has come.
#[tokio::test(start_paused = true)]
async fn each_try_looks_at_the_certificate_again() {
    #[derive(Debug)]
    struct Moves(AtomicI64);
    impl TimeProvider for Moves {
        fn current_time(&self) -> Option<UnixTime> {
            Stands(Some(self.0.load(Ordering::SeqCst))).current_time()
        }
    }
    let (mine, other) = (Pair::make(), Pair::make());
    let clock = Arc::new(Moves(AtomicI64::new(NOW)));
    let client = client_of(&mine, Arc::clone(&clock) as _);
    let busy = said("HTTP/1.1 503 Busy\nRetry-After: 1\nContent-Length: 0\n\n");
    let good = Far::new(mine.config(), busy);
    let bad = Far::new(mine.config_signed_by(&other), said(OK));
    let tries = AtomicUsize::new(0);
    let dial = || match tries.fetch_add(1, Ordering::SeqCst) {
        0 => good.dial(),
        _ => bad.dial(),
    };
    let got = client.read_over(dial, &key(), PATH, Ask::Facts).await;
    let (seen, held) = (Some(mine.spki), vec![pin(&mine)]);
    assert_eq!(got, Err(Failure::NotThisFactory { seen, held }));
    assert!(good.asked().await && !bad.asked().await);

    let dial = || {
        if good.seen.connections() == 2 {
            clock.0.store(pin(&mine).ends + 1, Ordering::SeqCst);
        }
        good.dial()
    };
    let got = client.read_over(dial, &key(), PATH, Ask::Facts).await;
    assert_eq!(got, Err(Failure::Ended(Some(pin(&mine)))));
    assert_eq!(good.seen.connections(), 3);
}

/// A read that is dropped closes its connection and leaves its place.
#[tokio::test(start_paused = true)]
async fn a_read_that_is_let_go_holds_nothing() {
    let pair = Pair::make();
    let body = said("HTTP/1.1 200 OK\nContent-Length: 99\n\nab");
    let held = |mut say: Vec<Say>| {
        say.push(Say::Hold);
        say
    };
    for (what, way, say) in [
        ("in the handshake", Way::Stall(200), vec![]),
        ("before the answer", Way::All, held(vec![])),
        ("in the body", Way::All, held(body)),
        ("in the wait for the end", Way::All, held(said(OK))),
    ] {
        let client = client(&pair);
        let mut far = Far::new(pair.config(), say);
        far.way = way;
        for _ in 0..3 {
            let read = far.read(&client, Ask::Log);
            let ended = tokio::time::timeout(SECOND / 2, read).await;
            assert!(ended.is_err(), "{what}: it had ended");
        }
        tokio::time::sleep(SECOND).await;
        let closed = far.closed.load(Ordering::SeqCst);
        let places = client.logs.available_permits();
        assert_eq!((closed, places), (3, 2), "{what}");
    }
}
