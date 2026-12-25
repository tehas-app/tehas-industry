//! The calls about people over the program's socket (`src/inside/people.rs`),
//! asked with the pinned Interface's own client.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::time::Duration;

use interface_inside::{Call, Reads};
use tehas_ports::fake::World;
use tehas_ports::{AccountKind, At, Outcome, Passing, Pool, Sent, Standing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use workshop::Moment;
use workshop_auth::Person;
use workshop_sync::ticket_chat::Setup;

use crate::inside::{FACTORY_SITE, PERSON, Workshop};
use crate::inside_reads::{GONE, READER, Rig, STRANGER, of, rig};
use crate::ports_fake::{Counted, PersonSite};
use crate::support::{FACTORY, LANDING, OFF, REPO};

/// Whom a call names, with what `reads` says to them of `f`.
async fn reads<const N: usize>(r: &Rig, f: &str, who: [&str; N]) -> [Reads; N] {
    let mut said = [Reads::Unsure; N];
    for (said, handle) in said.iter_mut().zip(who) {
        let call = if handle.is_empty() {
            Call::none()
        } else {
            of(handle)
        };
        *said = r.inside.reads(f, &call).await;
    }
    said
}

/// Nobody signed in reads a public repository and nothing else; a person what
/// the code host lets them; and a handle comes before the factory.
#[tokio::test]
async fn who_may_read_a_repository_is_one_word() {
    use Reads::{No, SignedOut, Unsure, Yes};
    let r = rig(true).await;
    let who = ["", READER, "no-such"];
    assert_eq!(reads(&r, FACTORY, who).await, [Yes, Yes, SignedOut]);
    for f in [OFF, "no-such"] {
        assert_eq!(reads(&r, f, who).await, [No, Unsure, SignedOut], "{f}");
    }

    let r = rig(false).await;
    assert_eq!(reads(&r, FACTORY, who).await, [No, Yes, SignedOut]);
    r.persons.hide(true);
    assert_eq!(reads(&r, FACTORY, [STRANGER]).await, [No]);
    r.persons.hide(false);
    assert_eq!(reads(&r, FACTORY, [GONE]).await, [SignedOut]);
}

/// The answer to nobody signed in reads the same for a private repository, for
/// a factory with none and for a name that is no factory.
#[tokio::test]
async fn nobody_hears_the_same_of_all_that_is_not_public() {
    let r = rig(false).await;
    for f in [FACTORY, OFF, "no-such"] {
        let got = r.w.call("GET", &format!("/v1/people/reads/{f}")).await;
        assert_eq!(got, (200, br#"{"reads":"no"}"#.to_vec().into()), "{f}");
    }
}

/// What the code host does not say of a person is never a no and never a yes,
/// and not kept. Nobody signed in goes by the word read ahead.
#[tokio::test]
async fn what_the_code_host_does_not_say_is_no_no() {
    let quiet = |why| Outcome::Unavailable {
        why,
        sent: Sent::Maybe,
    };
    let spent = Outcome::Spent {
        pool: Pool::Calls,
        until: At::new(net::now() + 600),
    };
    let r = rig(true).await;
    for o in [
        quiet(Passing::Timeout),
        quiet(Passing::Unreachable),
        spent,
        Outcome::Forbidden,
    ] {
        r.persons.facts_fail(Some(o.clone()));
        let said = reads(&r, FACTORY, [READER, ""]).await;
        assert_eq!(said, [Reads::Unsure, Reads::Yes], "{o:?}");
    }
    r.persons.facts_fail(None);
    let who = [READER, ""];
    assert_eq!(reads(&r, FACTORY, who).await, [Reads::Yes; 2]);
}

/// Who asks waits eight seconds for the code host. Those who ask the same share
/// one question, and its answer is there for the next one.
#[tokio::test]
async fn a_slow_code_host_is_asked_once() {
    let r = std::sync::Arc::new(rig(true).await);
    let hold = r.persons.hold();
    // The clock moves by this test alone while a read waits.
    tokio::time::pause();
    let ask = || {
        let r = std::sync::Arc::clone(&r);
        tokio::spawn(async move { reads(&r, FACTORY, [READER]).await[0] })
    };
    let both = [ask(), ask()];
    let began = std::time::Instant::now();
    while r.persons.facts_asked() == 0 {
        assert!(began.elapsed() < Duration::from_secs(10), "nothing asked");
        tokio::task::yield_now().await;
    }
    settle().await;
    tokio::time::advance(Duration::from_millis(7900)).await;
    settle().await;
    assert!(both.iter().all(|asked| !asked.is_finished()));
    tokio::time::advance(Duration::from_millis(200)).await;
    settle().await;
    assert!(both.iter().all(|asked| asked.is_finished()));
    for asked in both {
        assert_eq!(asked.await.unwrap(), Reads::Unsure);
    }
    // One that comes meanwhile waits for the same question.
    let late = ask();
    settle().await;
    assert_eq!(r.persons.facts_asked(), 1);
    drop(hold);
    assert_eq!(late.await.unwrap(), Reads::Yes);
    tokio::time::resume();
    assert_eq!(reads(&r, FACTORY, [READER]).await, [Reads::Yes]);
    assert_eq!(r.persons.facts_asked(), 1);
}

/// Those who ask at once hear each their own answer.
#[tokio::test]
async fn each_hears_their_own_answer() {
    let r = rig(false).await;
    let hold = r.persons.hold();
    let one = async |handle| reads(&r, FACTORY, [handle]).await[0];
    let let_go = async {
        let began = std::time::Instant::now();
        while r.persons.facts_asked() < 2 {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "each person is asked of"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(hold);
    };
    let (reader, nobody, gone, ()) = tokio::join!(one(READER), one(""), one(GONE), let_go);
    let want = [Reads::Yes, Reads::No, Reads::SignedOut];
    assert_eq!([reader, nobody, gone], want);
}

/// Lets what is ready run, the socket's own work too.
async fn settle() {
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_millis(100) {
        tokio::task::yield_now().await;
    }
}

/// A person whose token the code host takes no more hears `signed-out`, and
/// their sign-in is over.
#[tokio::test]
async fn a_refused_question_ends_the_sign_in() {
    let r = rig(false).await;
    let (people, now) = (r.w.app.people(), Moment::now());
    let ends = now.wall + 3600;
    let person = Person::signed_in("person-3".into(), "9".into(), "made-up".into(), ends);
    let handle = people.open(person, now).unwrap();
    let asked = people.person(handle.expose(), now).unwrap();
    r.w.people.lock().unwrap().insert("asked".into(), asked);
    assert_eq!(reads(&r, FACTORY, ["asked"]).await, [Reads::SignedOut]);
    assert!(people.person(handle.expose(), now).is_none());
}

/// A refusal is of the token the question was asked with. It ends the sign-ins
/// of that person up to the question, and one made while it was under way stays.
#[tokio::test]
async fn a_sign_in_newer_than_a_refused_question_stays() {
    let r = rig(false).await;
    let (people, now) = (r.w.app.people(), Moment::now());
    let sign_in = || {
        let ends = now.wall + 3600;
        let person = Person::signed_in("person-3".into(), "9".into(), "made-up".into(), ends);
        people.open(person, now).unwrap()
    };
    let lives = |handle: &redact::Secret| people.person(handle.expose(), now).is_some();
    let (asks, beside) = (sign_in(), sign_in());
    let asked = people.person(asks.expose(), now).unwrap();
    // It opened after the call looked the person up, and before the question.
    let between = sign_in();
    r.w.people.lock().unwrap().insert("asked".into(), asked);
    let wait = r.persons.hold();
    let meanwhile = async {
        while r.persons.facts_asked() == 0 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let newer = sign_in();
        drop(wait);
        newer
    };
    let (said, newer) = tokio::join!(reads(&r, FACTORY, ["asked"]), meanwhile);
    assert_eq!(said, [Reads::SignedOut]);
    assert!(!lives(&asks) && !lives(&beside) && !lives(&between));
    assert!(lives(&newer));
}

/// Two factories asked about at once are two questions, each with its own
/// answer, for a person and for nobody signed in.
#[tokio::test]
async fn each_factory_has_its_own_answer() {
    let (w, _) = Workshop::read().await;
    let repos = [(FACTORY, REPO), (OFF, "acme/acme-api")];
    let named = |(f, repo): (&str, &str)| (f.to_owned(), repo.to_owned());
    w.app.set_known(workshop_sync::Known {
        factories: BTreeSet::from([FACTORY.to_owned(), OFF.to_owned()]),
        repos: repos.map(named).into(),
        endpoints: Vec::new(),
    });
    let person = w.person.clone().unwrap();
    let site = |world: World| {
        let world = world.with_account(PERSON, AccountKind::Person, Standing::Read);
        let world = world.person(person.key(), PERSON);
        PersonSite::new(Counted::new(&world).site())
    };
    let (open, shut) = (site(World::new()), site(World::new().private()));
    shut.hide(true);
    let setup = |(f, repo): (&str, &str)| Setup {
        factory: f.into(),
        repo: repo.into(),
        tickets: settings::Tickets::Managed,
        markers: Default::default(),
        machine: Default::default(),
    };
    let sites = [(FACTORY, &open), (OFF, &shut)].map(|(f, s)| (f.to_owned(), s.site()));
    let sites = BTreeMap::from(sites);
    w.app.read_public_words(&sites).await;
    w.app.keep_tickets(repos.map(setup).into(), sites);
    w.people.lock().unwrap().insert(READER.to_owned(), person);
    let inside = interface_inside::Inside::new(&w.socket);
    let holds = (open.hold(), shut.hold());
    let let_go = async {
        // Until the person's questions are under way, beside the reads ahead,
        // or for as long as they take when they are not.
        let began = std::time::Instant::now();
        while open.facts_asked() < 2 || shut.facts_asked() < 2 {
            if began.elapsed() > Duration::from_secs(5) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(holds);
    };
    let (reader, nobody) = (of(READER), Call::none());
    let (a, b, c, d, ()) = tokio::join!(
        inside.reads(FACTORY, &reader),
        inside.reads(OFF, &reader),
        inside.reads(FACTORY, &nobody),
        inside.reads(OFF, &nobody),
        let_go
    );
    let want = [Reads::Yes, Reads::No, Reads::Yes, Reads::No];
    assert_eq!([a, b, c, d], want);
}

/// The answer to one request, written as it is, without the headers that are
/// of the moment.
async fn plain(addr: SocketAddr, ask: &str) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(ask.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut got)).await;
    end.expect("an answer that ends").unwrap();
    let got = String::from_utf8_lossy(&got);
    let moment = |l: &&str| {
        let l = l.to_ascii_lowercase();
        !["date:", "etag:", "set-cookie:", "location:"]
            .iter()
            .any(|h| l.starts_with(h))
    };
    got.lines().filter(moment).collect::<Vec<_>>().join("\n")
}

/// A workshop that was handed no socket answers the call to nobody. At the
/// people's address it reads as a call that there is not, in each spelling, on
/// each site, and whoever asks.
#[tokio::test]
async fn without_its_socket_the_call_is_nowhere() {
    let (w, cookie) = Workshop::unhanded().await;
    let far = 4_000_000_000;
    let person = Person::signed_in("person-3".into(), "9".into(), "made-up".into(), far);
    let handle = w.app.people().open(person, Moment::now()).unwrap();
    let handle = format!("x-industry-person: {}\r\n", handle.expose());
    let cookie = format!("cookie: {cookie}\r\n");
    let both = format!("{cookie}{handle}");
    let spelled: [fn(&str) -> String; 14] = [
        |word| format!("/v1/people/{word}/{FACTORY}"),
        |word| format!("/v1/people/{word}/{FACTORY}/"),
        |word| format!("/v1/people/{word}/{FACTORY}?f={FACTORY}"),
        |word| format!("//v1/people/{word}/{FACTORY}"),
        |word| format!("/v1//people/{word}/{FACTORY}"),
        |word| format!("/V1/People/{word}/{FACTORY}"),
        |word| format!("/%761/people/{word}/{FACTORY}"),
        |word| format!("/v1%2Fpeople%2F{word}%2F{FACTORY}"),
        |word| format!("/x/../v1/people/{word}/{FACTORY}"),
        |word| format!("/v1/public/../people/{word}/{FACTORY}"),
        |word| format!("/v1/public/v1/people/{word}/{FACTORY}"),
        |word| format!("/people/{word}/{FACTORY}"),
        |word| format!("/f/{FACTORY}/v1/people/{word}/{FACTORY}"),
        |word| format!("http://ui.sock/v1/people/{word}/{FACTORY}"),
    ];
    for host in [
        LANDING,
        "chat.example.org",
        FACTORY_SITE,
        "acme-web-host.example.org",
        "ui.sock",
    ] {
        for with in ["", &cookie, &handle, &both] {
            for path in spelled {
                for method in ["GET", "HEAD", "POST"] {
                    let ask = |word: &str| {
                        let path = path(word);
                        format!(
                            "{method} {path} HTTP/1.1\r\nhost: {host}\r\n{with}\
                             content-length: 0\r\nconnection: close\r\n\r\n"
                        )
                    };
                    let said = plain(w.addr, &ask("reads")).await;
                    let none = plain(w.addr, &ask("words")).await;
                    let asked = format!("{method} {} on {host}", path("reads"));
                    assert!(said.starts_with("HTTP/1.1 "), "{asked}");
                    assert!(!said.contains(r#"{"reads""#), "{asked}: {said}");
                    assert_eq!(said.replace("reads", "words"), none, "{asked}");
                }
            }
        }
    }
    // Nothing listens where its socket would be.
    assert!(!w.socket.exists());
}
