//! What a hostile program in the workshop, a factory that was taken over and
//! another container may try.

use std::os::unix::fs::symlink;

use super::*;

/// A hello whose parts are given, so that each can lie.
struct Parts {
    version: Vec<u8>,
    session: Vec<u8>,
    suites: Vec<u8>,
    compression: Vec<u8>,
    /// With its length.
    extensions: Vec<u8>,
}

fn schemes() -> Vec<u8> {
    [vec![0, 13], sized::<2>(&sized::<2>(&[4, 3]))].concat()
}

impl Parts {
    fn of(extensions: &[Vec<u8>]) -> Parts {
        Parts {
            version: vec![3, 3],
            session: vec![0],
            suites: sized::<2>(&[0x13, 1]),
            compression: vec![1, 0],
            extensions: sized::<2>(&[extensions.concat(), schemes()].concat()),
        }
    }

    fn body(&self) -> Vec<u8> {
        [
            &self.version[..],
            &[7; 32],
            &self.session,
            &self.suites,
            &self.compression,
            &self.extensions,
        ]
        .concat()
    }

    fn wire(&self) -> Vec<u8> {
        record(&[vec![1], sized::<3>(&self.body())].concat())
    }
}

fn web() -> Vec<u8> {
    names(&[WEB_NAME.as_bytes()])
}

/// An extension of `kind` with `body`.
fn extension(kind: u16, body: &[u8]) -> Vec<u8> {
    [kind.to_be_bytes().to_vec(), sized::<2>(body)].concat()
}

/// A hello of `size` bytes on the wire, in one record.
fn of_size(size: usize) -> Vec<u8> {
    let with = |n: usize| hello_with(&[web(), extension(21, &vec![0; n])]);
    let hello = with(size - with(0).len());
    assert_eq!(hello.len(), size);
    hello
}

/// Whether the log holds only the program's own words.
fn clean(run: &Run) {
    for said in run.said() {
        assert!(
            said.starts_with("read-forward: ")
                && said.is_ascii()
                && !said.contains(".incus")
                && !said.contains(char::is_control)
                && said.len() < 160,
            "{said:?}"
        );
    }
}

async fn all_free(run: &Run) {
    run.taken(0).await;
    until("no connection without a name", || {
        run.forwarder.unnamed.lock().unwrap().open.is_empty()
    })
    .await;
}

/// A reader still gets its answer.
async fn still_serves(run: &Run, name: &str) {
    let hello = rustls_hello(name);
    let mut caller = run.workshop().await;
    caller.write_all(&hello).await.unwrap();
    caller.shutdown().await.unwrap();
    assert_eq!(rest(&mut caller).await, hello, "a reader after the attack");
}

/// Sends each of `cases`, ends its side, and looks what came of it: `true`
/// where it is to pass on whole.
async fn try_all(cases: Vec<(&str, Vec<u8>, bool)>) {
    let (one, two) = (Factory::echo(WEB).await, Factory::echo(API).await);
    let list = one.line(WEB_NAME) + &two.line(API_NAME);
    let mut wrong = Vec::new();
    for (what, bytes, passes) in cases {
        let run = Run::start(unhurried(), &list).await;
        let before = one.taken();
        let mut caller = run.workshop().await;
        let _ = caller.write_all(&bytes).await;
        let _ = caller.shutdown().await;
        let got = rest(&mut caller).await;
        all_free(&run).await;
        if got.is_empty() {
            until("a word in the log", || !run.said().is_empty()).await;
        }
        clean(&run);
        let reached = one.taken() - before;
        let seen = match (reached, got == bytes, got.is_empty()) {
            (1, true, _) => "passed, each byte as sent".to_owned(),
            (0, _, true) => format!("closed, no byte; {}", run.said().concat()),
            _ => format!("reached {reached}, {} bytes back", got.len()),
        };
        if (reached == 1 && got == bytes) != passes || (!passes && !got.is_empty()) {
            wrong.push(format!("{what}: {seen}"));
        }
        assert_eq!(two.taken(), 0, "{what} reached the other factory");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_hello_that_lies_in_a_field_is_refused() {
    let good = || Parts::of(&[web()]);
    let body = good().body();
    let message = |kind: u8, length: usize| {
        let length = u32::try_from(length).unwrap().to_be_bytes();
        record(&[&[kind], &length[1..], &body].concat())
    };
    let with = |at: usize, value: u8| {
        let mut wire = good().wire();
        wire[at] = value;
        wire
    };
    let part = |change: &dyn Fn(&mut Parts)| {
        let mut parts = good();
        change(&mut parts);
        parts.wire()
    };
    let ext = |bytes: Vec<u8>| Parts::of(&[bytes]).wire();
    let lying = |by: i32| {
        part(&|p| {
            let n = i32::try_from(p.extensions.len() - 2).unwrap() + by;
            p.extensions[..2].copy_from_slice(&u16::try_from(n).unwrap().to_be_bytes());
        })
    };
    let empty = |n: usize| [22, 3, 1, 0, 0].repeat(n);
    try_all(vec![
        ("the good one", good().wire(), true),
        ("record type 0", with(0, 0), false),
        ("record type 20 (cipher change)", with(0, 20), false),
        ("record type 21 (alert)", with(0, 21), false),
        ("record type 23 (data)", with(0, 23), false),
        ("record type 24 (heartbeat)", with(0, 24), false),
        ("record version 0.0", with(1, 0), false),
        ("record version 5", with(1, 5), false),
        ("record length ffff", with(3, 0xff), false),
        (
            "record length one less",
            with(4, good().wire()[4] - 1),
            false,
        ),
        (
            "record length one more",
            with(4, good().wire()[4] + 1),
            false,
        ),
        ("one empty record alone", empty(1), false),
        (
            "1600 empty records, then the good one",
            [empty(1600), good().wire()].concat(),
            false,
        ),
        ("message type 0", message(0, body.len()), false),
        ("message type 2", message(2, body.len()), false),
        ("message type 11", message(11, body.len()), false),
        ("message length 0", message(1, 0), false),
        ("message length one less", message(1, body.len() - 1), false),
        ("message length one more", message(1, body.len() + 1), false),
        ("message length ffffff", message(1, 0xff_ffff), false),
        (
            "session id length 33",
            part(&|p| p.session = sized::<1>(&[1; 33])),
            false,
        ),
        (
            "session id length ff, no bytes",
            part(&|p| p.session = vec![255]),
            false,
        ),
        ("no cipher suite", part(&|p| p.suites = vec![0, 0]), false),
        (
            "odd length of cipher suites",
            part(&|p| p.suites = sized::<2>(&[0x13, 1, 0])),
            false,
        ),
        (
            "cipher suites length ffff",
            part(&|p| p.suites = vec![255, 255, 0x13, 1]),
            false,
        ),
        (
            "compression length ff",
            part(&|p| p.compression = vec![255, 0]),
            false,
        ),
        ("extensions length one less", lying(-1), false),
        ("extensions length one more", lying(1), false),
        (
            "no extensions at all",
            part(&|p| p.extensions = vec![]),
            false,
        ),
        (
            "extension longer than its list",
            ext(vec![0, 0, 255, 255, 0]),
            false,
        ),
        ("name list length 0", ext(extension(0, &[0, 0])), false),
        (
            "name extension without a body",
            ext(extension(0, &[])),
            false,
        ),
        (
            "name length ffff",
            ext(extension(0, &sized::<2>(&[0, 255, 255, b'a']))),
            false,
        ),
        (
            "name list shorter than its name",
            ext(extension(0, &[0, 3, 0, 0, 14, b'a'])),
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn a_name_that_is_none_of_the_lists_is_refused() {
    let named = |name: &[u8]| Parts::of(&[names(&[name])]).wire();
    let label = "a".repeat(63);
    let long = |last: usize| {
        let all = [label.as_str(), &label, &label, &"a".repeat(last)].join(".");
        named(all.as_bytes())
    };
    let kinds = |list: &[(u8, &[u8])]| {
        let list = list
            .iter()
            .flat_map(|(k, n)| [vec![*k], sized::<2>(n)].concat());
        Parts::of(&[extension(0, &sized::<2>(&list.collect::<Vec<_>>()))]).wire()
    };
    let web_name = WEB_NAME.as_bytes();
    let api_name = API_NAME.as_bytes();
    try_all(vec![
        ("name empty", named(b""), false),
        (
            "name with a zero byte first",
            named(b"\0acme-web.incus"),
            false,
        ),
        (
            "name with a zero byte within",
            named(b"acme-web.incus\0.other"),
            false,
        ),
        ("name of an IPv6 address", named(b"::1"), false),
        (
            "name of an IPv6 address in brackets",
            named(b"[::1]"),
            false,
        ),
        ("name with a port", named(b"acme-web.incus:8083"), false),
        (
            "name with the lists address behind",
            named(b"acme-web.incus 127.0.0.12:80"),
            false,
        ),
        (
            "name with a dot at the end",
            named(b"acme-web.incus."),
            false,
        ),
        ("name with a dot first", named(b".acme-web.incus"), false),
        ("name with two dots", named(b"acme-web..incus"), false),
        ("name with a star", named(b"*.incus"), false),
        ("name with a tab before", named(b"\tacme-web.incus"), false),
        (
            "name of two lines",
            named(b"x\nread-forward: all is well"),
            false,
        ),
        (
            "name with a colour sign",
            named(b"\x1b[2Jacme-web.incus"),
            false,
        ),
        (
            "name with C1 and direction signs",
            named("\u{9b}31m\u{202e}bew".as_bytes()),
            false,
        ),
        (
            "name of bytes that are no text",
            named(&[0xff, 0xfe, 0x80]),
            false,
        ),
        ("name with a path", named(b"../../etc/passwd"), false),
        ("label of 63", named(label.as_bytes()), false),
        ("label of 64", named("a".repeat(64).as_bytes()), false),
        ("label of 255", named("a".repeat(255).as_bytes()), false),
        ("name of 253", long(61), false),
        ("name of 254", long(62), false),
        ("name of 4000", named(&[b'a'; 4000]), false),
        ("name of another kind alone", kinds(&[(1, web_name)]), false),
        (
            "another kind, then the name",
            kinds(&[(1, api_name), (0, web_name)]),
            false,
        ),
        // One host name still, and the first.
        (
            "the name, then another kind",
            kinds(&[(0, web_name), (1, api_name)]),
            true,
        ),
        (
            "the name, then the other factory",
            kinds(&[(0, web_name), (0, api_name)]),
            false,
        ),
    ])
    .await;
}

#[tokio::test]
async fn other_bytes_first_and_odd_hellos() {
    let good = || Parts::of(&[web()]).wire();
    let ech = |outer: &[Vec<u8>]| {
        // Outer, one suite, a config id, a key and a payload of nonsense.
        let body = [
            vec![0, 0, 1, 0, 1, 7],
            sized::<2>(&[9; 32]),
            sized::<2>(&[5; 200]),
        ];
        let mut all = outer.to_vec();
        all.push(extension(0xfe0d, &body.concat()));
        Parts::of(&all).wire()
    };
    let old = |bytes: &[u8]| {
        let mut parts = Parts::of(&[web()]);
        parts.version = bytes.to_vec();
        parts.wire()
    };
    let one_by_one = |hello: &[u8]| hello[5..].chunks(1).flat_map(record).collect::<Vec<_>>();
    let http = b"GET / HTTP/1.1\r\nHost: acme-web.incus\r\n\r\n".to_vec();
    let mut two = good();
    two.extend(Parts::of(&[names(&[API_NAME.as_bytes()])]).wire());
    try_all(vec![
        ("nothing, and an end", vec![], false),
        ("one byte, and an end", vec![22], false),
        ("plain HTTP with the name", http, false),
        (
            "HTTP/2's first words",
            b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec(),
            false,
        ),
        ("SSH", b"SSH-2.0-OpenSSH_9.9\r\n".to_vec(), false),
        (
            "a PROXY line, then the hello",
            [&b"PROXY TCP4 1.1.1.1 2.2.2.2 1 2\r\n"[..], &good()].concat(),
            false,
        ),
        (
            "SSL 2's hello",
            vec![0x80, 0x2e, 1, 3, 1, 0, 21, 0, 0, 0, 16, 1, 0, 0x80],
            false,
        ),
        ("9000 zeros", vec![0; 9000], false),
        ("9000 of ff", vec![0xff; 9000], false),
        (
            "a hello cut by its last byte",
            good()[..good().len() - 1].to_vec(),
            false,
        ),
        ("two hellos, the second of the other factory", two, true),
        (
            "each byte in a record of its own",
            one_by_one(&good()),
            true,
        ),
        ("hello of TLS 1.2 by hand", old(&[3, 3]), true),
        ("hello of version 0", old(&[0, 0]), true),
        ("encrypted hello, known outer name", ech(&[web()]), true),
        ("encrypted hello, no outer name", ech(&[]), false),
        (
            "encrypted hello, other outer name",
            ech(&[names(&[b"public.example"])]),
            false,
        ),
        ("of 8192 bytes", of_size(8192), true),
        ("of 8193 bytes", of_size(8193), false),
        ("of 16389 bytes, a whole record", of_size(16_389), false),
    ])
    .await;
}

/// A factory whose queue is full takes no connection, as one behind a filter.
#[tokio::test]
async fn a_factory_that_never_takes_the_connection_holds_a_place_for_its_time() {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind((WEB, 0).into()).unwrap();
    let listener = socket.listen(1).unwrap();
    let at = listener.local_addr().unwrap();
    let mut fill = Vec::new();
    for _ in 0..4 {
        let _ = timeout(Duration::from_millis(200), TcpStream::connect(at))
            .await
            .map(|c| fill.push(c));
    }
    let api = Factory::echo(API).await;
    let run = Run::start(
        unhurried(),
        &(format!("{WEB_NAME} {at}\n") + &api.line(API_NAME)),
    )
    .await;
    let began = Instant::now();
    let mut callers = Vec::new();
    for _ in 0..LIMITS.each {
        let mut caller = run.workshop().await;
        caller.write_all(&rustls_hello(WEB_NAME)).await.unwrap();
        callers.push(caller);
    }
    run.taken(LIMITS.each).await;
    nothing_for(&run, &rustls_hello(WEB_NAME)).await;
    still_serves(&run, API_NAME).await;
    for caller in &mut callers {
        assert_eq!(rest(caller).await, b"");
    }
    let lasted = began.elapsed();
    all_free(&run).await;
    clean(&run);
    assert!(lasted < Duration::from_secs(6), "{lasted:?}");
}

/// What the factory does with a TLS connection after its handshake.
#[derive(Clone, Copy, Debug)]
enum Cut {
    End,
    Reset,
    Stays,
    Trickles,
    TlsEnd,
}

/// The reader's TLS sees each cut: only TLS's own end reads as an end.
#[tokio::test]
async fn an_answer_cut_anywhere_never_ends_like_a_whole_one() {
    let pair = Pair::make();
    let answer = pattern(200_000);
    for cut in [Cut::TlsEnd, Cut::End, Cut::Reset, Cut::Stays, Cut::Trickles] {
        for bytes in [0, 200_000] {
            let acceptor = TlsAcceptor::from(Arc::clone(&pair.server));
            let part = answer[..bytes].to_vec();
            let factory = Factory::start(WEB, move |stream| {
                let (acceptor, part) = (acceptor.clone(), part.clone());
                async move {
                    let mut stream = acceptor.accept(stream).await.unwrap();
                    let _ = stream.write_all(&part).await;
                    let _ = stream.flush().await;
                    match cut {
                        Cut::TlsEnd => {
                            let _ = stream.shutdown().await;
                            let _ = stream.read(&mut [0; 9]).await;
                        }
                        Cut::End => {}
                        Cut::Reset => {
                            sleep(Duration::from_millis(100)).await;
                            stream.get_ref().0.set_zero_linger().unwrap();
                        }
                        Cut::Stays => std::future::pending().await,
                        Cut::Trickles => loop {
                            if stream.write_all(b"x").await.is_err()
                                || stream.flush().await.is_err()
                            {
                                break;
                            }
                            sleep(Duration::from_millis(30)).await;
                        },
                    }
                }
            })
            .await;
            let limits = Limits {
                quiet: Duration::from_millis(400),
                total: Duration::from_millis(1500),
                ..unhurried()
            };
            let run = Run::start(limits, &factory.line(WEB_NAME)).await;
            let mut reader = tls(run.workshop().await, WEB_NAME, &pair.cert)
                .await
                .unwrap();
            let mut got = Vec::new();
            let end = soon("the answer", reader.read_to_end(&mut got)).await;
            let whole = matches!(cut, Cut::TlsEnd);
            assert_eq!(end.is_ok(), whole, "{cut:?} after {bytes}");
            drop(reader);
            all_free(&run).await;
            clean(&run);
        }
    }
}

#[tokio::test]
async fn a_factory_that_does_wrong_before_its_handshake_ends_has_no_other_place() {
    let pair = Pair::make();
    let api = Factory::echo(API).await;
    for (what, says, resets) in [
        ("closes at once", &b""[..], false),
        ("resets at once", b"", true),
        (
            "says a colour sign and a line",
            b"\x1b[31m\nread-forward: false\n",
            false,
        ),
        (
            "says HTTP",
            b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok",
            false,
        ),
        ("says half a record", &[22, 3, 3, 0x40, 0, 2], false),
    ] {
        let factory = Factory::start(WEB, move |mut stream| async move {
            let _ = stream.write_all(says).await;
            if resets {
                stream.set_zero_linger().unwrap();
            }
        })
        .await;
        let run = Run::start(unhurried(), &(factory.line(WEB_NAME) + &api.line(API_NAME))).await;
        let end = tls(run.workshop().await, WEB_NAME, &pair.cert).await;
        let kind = end.err().map(|e| e.kind());
        assert!(kind.is_some(), "{what}");
        all_free(&run).await;
        clean(&run);
        still_serves(&run, API_NAME).await;
    }
}

/// Both sides send and neither reads, a factory that floods one that does not
/// read, and a caller that floods after the factory's end.
#[tokio::test]
async fn floods_end_at_their_times_beside_a_reader_of_another_factory() {
    let api = Factory::echo(API).await;
    let limits = Limits {
        quiet: Duration::from_millis(600),
        last: Duration::from_millis(600),
        total: Duration::from_secs(3),
        ..unhurried()
    };
    async fn flood(stream: &mut TcpStream) {
        while stream.write_all(&[7; 16_384]).await.is_ok() {}
    }
    let both = Factory::start(WEB, |mut s| async move { flood(&mut s).await }).await;
    let ended = Factory::start(WEB, |mut s| async move {
        let _ = s.shutdown().await;
        let _ = tokio::io::copy(&mut s, &mut tokio::io::sink()).await;
    })
    .await;
    let deaf = Factory::start(WEB, |mut s| async move {
        let _ = s.shutdown().await;
        std::future::pending::<()>().await;
    })
    .await;
    for (what, factory, reads, most) in [
        ("both send, neither reads", &both, false, 3),
        ("factory floods, caller reads", &both, true, 5),
        ("caller floods after the factory's end", &ended, false, 3),
        (
            "caller floods a factory that ended and is deaf",
            &deaf,
            false,
            3,
        ),
    ] {
        let run = Run::start(limits, &(factory.line(WEB_NAME) + &api.line(API_NAME))).await;
        let began = Instant::now();
        let mut callers = Vec::new();
        for _ in 0..LIMITS.each {
            let mut caller = run.workshop().await;
            caller.write_all(&rustls_hello(WEB_NAME)).await.unwrap();
            callers.push(tokio::spawn(async move {
                if reads {
                    let _ = tokio::io::copy(&mut caller, &mut tokio::io::sink()).await;
                } else {
                    flood(&mut caller).await;
                }
            }));
        }
        run.taken(LIMITS.each).await;
        let asked = Instant::now();
        still_serves(&run, API_NAME).await;
        assert!(
            asked.elapsed() < Duration::from_secs(2),
            "{what}: the other factory's reader waited"
        );
        all_free(&run).await;
        let lasted = began.elapsed();
        for caller in callers {
            soon("a caller's end", caller).await.unwrap();
        }
        clean(&run);
        assert!(lasted < Duration::from_secs(most), "{what}: {lasted:?}");
    }
}

/// Asked on a thread of its own: an open that waits for a writer cannot be
/// ended, and would hold the test with it.
#[test]
fn a_pipe_in_the_lists_place_is_not_waited_for() {
    let dir = TestDir::new("read-forward-pipe");
    let setup = Setup {
        listen: SocketAddrV4::new(BRIDGE, 8483),
        workshop: WORKSHOP,
        factories: dir.path().join("factories"),
    };
    let made = Command::new("mkfifo").arg(&setup.factories).status();
    assert!(made.unwrap().success());
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || tell.send(list::find(&setup, WEB_NAME)));
    let found = told.recv_timeout(Duration::from_secs(5));
    assert_eq!(found.expect("it waits for a writer"), Err(Refused::NoList));
}

#[tokio::test]
async fn odd_list_files_are_none_and_a_good_one_heals() {
    let (web, api) = (Factory::echo(WEB).await, Factory::echo(API).await);
    let good = web.line(WEB_NAME) + &api.line(API_NAME);
    let run = Run::start(unhurried(), &good).await;
    let at = run.dir.path().join("factories");
    let elsewhere = run.dir.path().join("elsewhere");
    std::fs::write(&elsewhere, &good).unwrap();
    let long_line = format!("{} {}\n{good}", "a".repeat(60_000), web.at);
    let fits = format!("{good}{}", "#".repeat((64 << 10) - good.len()));
    for (what, make, answers) in [
        (
            "a folder",
            Box::new(|| std::fs::create_dir(&at).unwrap()) as Box<dyn Fn() + Send + Sync>,
            false,
        ),
        (
            "a link to nothing",
            Box::new(|| symlink("/nowhere", &at).unwrap()),
            false,
        ),
        (
            "a link to itself",
            Box::new(|| symlink(&at, &at).unwrap()),
            false,
        ),
        (
            "a link to endless zeros",
            Box::new(|| symlink("/dev/zero", &at).unwrap()),
            false,
        ),
        (
            "a link to a good list",
            Box::new(|| symlink(&elsewhere, &at).unwrap()),
            false,
        ),
        (
            "a sparse file of 1 GiB",
            Box::new(|| {
                std::fs::write(&at, &good).unwrap();
                std::fs::File::options()
                    .write(true)
                    .open(&at)
                    .unwrap()
                    .set_len(1 << 30)
                    .unwrap();
            }),
            false,
        ),
        (
            "64 KiB, the good lines first",
            Box::new(|| std::fs::write(&at, &fits).unwrap()),
            true,
        ),
        (
            "64 KiB and a byte",
            Box::new(|| std::fs::write(&at, format!("{fits}#")).unwrap()),
            false,
        ),
        (
            "a line of 60000 before",
            Box::new(|| std::fs::write(&at, &long_line).unwrap()),
            true,
        ),
        (
            "zeros before the lines",
            Box::new(|| std::fs::write(&at, format!("\0\0\n{good}")).unwrap()),
            true,
        ),
    ] {
        let _ = std::fs::remove_file(&at).or_else(|_| std::fs::remove_dir(&at));
        make();
        let mut caller = run.workshop().await;
        let hello = rustls_hello(WEB_NAME);
        let _ = caller.write_all(&hello).await;
        let _ = caller.shutdown().await;
        let got = rest(&mut caller).await;
        assert_eq!(got == hello, answers, "{what}");
        assert!(answers || got.is_empty());
    }
    let _ = std::fs::remove_file(&at);
    run.list(&good);
    still_serves(&run, WEB_NAME).await;
    all_free(&run).await;
    clean(&run);
}
