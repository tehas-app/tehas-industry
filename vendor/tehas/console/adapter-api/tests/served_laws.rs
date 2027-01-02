//! The ports' laws through the socket (10.2, 10.6): a `Served` directory
//! answers from the ports' `FakeSite`, and the caller's `AdapterSite`
//! reaches it by the one path every program takes, `operator`. What the
//! fake answers directly, the socket answers whole: every typed argument
//! and answer crosses and comes back as the ports' own value.

use std::io::{ErrorKind, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

// The probe the laws of `tests/laws` run through: the served laws of the
// links take the adapter the host makes of it, and read none of the rest.
#[path = "probe/mod.rs"]
pub mod probe;

use tehas_adapter_api::caller::{read_end, Connection, End};
use tehas_adapter_api::frame::{
    self, Body as FrameBody, Calls, Connection as Direction, Frame, Item as Wire, Kind as FrameKind,
};
use tehas_adapter_api::lend::Book;
use tehas_adapter_api::operator::{self, Unreached, SOCK_DIR};
use tehas_adapter_api::serve::Served;
use tehas_adapter_api::site::{AdapterSite, LinkBook};
use tehas_adapter_api::sockets::{Port, Socket};
use tehas_adapter_api::typed::{decode, encode};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.served");

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A directory of its own for one served site.
fn dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "srv-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&dir)
        .expect("the laws may make a temporary directory");
    dir
}

/// The fake of `w`, served, and the caller's site of `socket` over it,
/// reached as a program reaches it: by the operator's name.
fn served(w: &World, socket: Socket) -> (Served, Arc<dyn Site>) {
    let served = Served::start(&dir(), Arc::new(FakeSite::new(w))).expect("the sockets bind");
    let given = served.dir().display().to_string();
    let site = operator::site_with(
        &|name| (name == SOCK_DIR).then(|| given.clone()),
        socket,
        Ok(None),
    );
    (served, site)
}

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

#[test]
fn removing_an_absent_mark_is_done_through_the_socket() {
    for w in both() {
        let w = w.ticket(1, |t| t.title("a ticket").mark(Mark::Epic));
        let (_served, site) = served(&w, Socket::Dispatch);
        let mut h = site.ticket_writes(&full(), C).unwrap();
        ok(laws::tickets::removing_an_absent_mark_is_done(
            h.as_mut(),
            &w.key(1),
            &Mark::State(State::Running),
        ));
    }
}

#[test]
fn closing_a_closed_ticket_is_done_through_the_socket() {
    for w in both() {
        let w = w.ticket(1, |t| t.title("done").closed(CloseReason::Done));
        let (_served, site) = served(&w, Socket::Cycle);
        let mut h = site.ticket_writes(&full(), C).unwrap();
        ok(laws::tickets::closing_a_closed_ticket_is_done(
            h.as_mut(),
            &w.key(1),
            &CloseReason::NotPlanned,
        ));
    }
}

#[test]
fn a_part_of_another_parent_is_refused_through_the_socket() {
    for w in both() {
        let w = w
            .ticket(3, |t| t.title("a part"))
            .ticket(2, |t| t.title("another whole"));
        let k3 = w.key(3);
        let w = w.ticket(1, |t| t.title("the whole").part(k3.clone()));
        let (_served, site) = served(&w, Socket::Console);
        let mut h = site.ticket_writes(&full(), C).unwrap();
        ok(laws::tickets::a_part_of_another_parent_is_refused(
            h.as_mut(),
            &w.key(1),
            &w.key(2),
            &k3,
        ));
    }
}

#[test]
fn an_account_that_cannot_be_assigned_is_refused_through_the_socket() {
    for w in both() {
        let w = w
            .with_account("mallory", AccountKind::Person, Standing::None)
            .ticket(1, |t| t.title("a ticket"));
        let (_served, site) = served(&w, Socket::Dispatch);
        let mut h = site.ticket_writes(&full(), C).unwrap();
        ok(
            laws::tickets::an_account_that_cannot_be_assigned_is_refused(
                h.as_mut(),
                &w.key(1),
                &AccountId::new("id-mallory"),
            ),
        );
    }
}

#[test]
fn carrying_any_takes_any_of_the_marks_through_the_socket() {
    for w in both() {
        let w = w
            .ticket(1, |t| t.title("running").mark(Mark::State(State::Running)))
            .ticket(2, |t| t.title("plain"))
            .ticket(3, |t| {
                t.title("both")
                    .mark(Mark::State(State::Running))
                    .mark(Mark::Epic)
            })
            .ticket(4, |t| t.title("an epic").mark(Mark::Epic));
        let (_served, site) = served(&w, Socket::Mcp);
        let mut h = site.tickets(&full(), C).unwrap();
        let marks = [Mark::State(State::Running), Mark::Epic];
        ok(laws::tickets::carrying_any_takes_any_of_the_marks(
            h.as_mut(),
            &marks,
            b(50),
        ));
        let any = Filter {
            carrying_any: marks.to_vec(),
            ..Filter::default()
        };
        let keys: Vec<_> = h
            .list(&any, b(50))
            .unwrap()
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        assert_eq!(keys, vec![w.key(1), w.key(3), w.key(4)]);
    }
}

#[test]
fn blocker_takes_the_tickets_it_blocks_through_the_socket() {
    for w in both() {
        let (k1, k7) = (w.key(1), w.key(7));
        let w = w
            .ticket(2, |t| {
                t.title("waiting one").blocker(Item::Ticket(k7.clone()))
            })
            .ticket(3, |t| {
                t.title("waiting two").blocker(Item::Ticket(k7.clone()))
            })
            .ticket(4, |t| {
                t.title("waiting elsewhere").blocker(Item::Ticket(k1))
            })
            .ticket(7, |t| t.title("the blocker"));
        let (_served, site) = served(&w, Socket::Mcp);
        let mut h = site.tickets(&full(), C).unwrap();
        ok(laws::tickets::blocker_takes_the_tickets_it_blocks(
            h.as_mut(),
            &k7,
            b(50),
        ));
        let one = Filter {
            blocker: Some(k7),
            ..Filter::default()
        };
        let keys: Vec<_> = h
            .list(&one, b(50))
            .unwrap()
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        assert_eq!(keys, vec![w.key(2), w.key(3)]);
    }
}

#[test]
fn part_takes_the_parts_of_it_through_the_socket() {
    for w in both() {
        let (k1, k2, k3) = (w.key(1), w.key(2), w.key(3));
        let w = w
            .ticket(2, |t| t.title("a part"))
            .ticket(3, |t| t.title("another part"))
            .ticket(4, |t| t.title("alone"))
            .ticket(1, |t| {
                t.title("the whole").part(k2.clone()).part(k3.clone())
            });
        let (_served, site) = served(&w, Socket::Mcp);
        let mut h = site.tickets(&full(), C).unwrap();
        ok(laws::tickets::part_takes_the_parts_of_it(
            h.as_mut(),
            &k1,
            b(50),
        ));
        let one = Filter {
            part: Some(k1),
            ..Filter::default()
        };
        let keys: Vec<_> = h
            .list(&one, b(50))
            .unwrap()
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        assert_eq!(keys, vec![k2, k3]);
    }
}

#[test]
fn mention_takes_the_tickets_that_mention_it_through_the_socket() {
    for w in both() {
        let (k2, k3, k7) = (w.key(2), w.key(3), w.key(7));
        let w = w
            .ticket(2, |t| t.title("names seven").mention(k7.clone()))
            .ticket(3, |t| t.title("names seven too").mention(k7.clone()))
            .ticket(4, |t| t.title("plain"))
            .ticket(7, |t| t.title("the named"));
        let (_served, site) = served(&w, Socket::Mcp);
        let mut h = site.tickets(&full(), C).unwrap();
        ok(laws::tickets::mention_takes_the_tickets_that_mention_it(
            h.as_mut(),
            &k7,
            &[k2.clone(), k3.clone()],
            b(50),
        ));
        let one = Filter {
            mention: Some(k7),
            ..Filter::default()
        };
        let keys: Vec<_> = h
            .list(&one, b(50))
            .unwrap()
            .into_items()
            .into_iter()
            .map(|d| d.key)
            .collect();
        assert_eq!(keys, vec![k2, k3]);
    }
}

/// Files a caller holds, by sum.
struct Files(Vec<(Sum, Vec<u8>)>);

impl Blobs for Files {
    fn open(&self, sum: &Sum) -> Option<Box<dyn Read + '_>> {
        self.0
            .iter()
            .find(|(s, _)| s == sum)
            .map(|(_, b)| Box::new(&b[..]) as Box<dyn Read>)
    }
}

#[test]
fn a_closed_proposal_opens_anew_with_its_files_sent_along() {
    for w in both() {
        let bytes = b"2.0.0\n".to_vec();
        let sum = Sum {
            sha256: Sha256::new("a".repeat(64)).unwrap(),
            len: bytes.len() as u64,
        };
        let blobs = Files(vec![(sum.clone(), bytes)]);
        let files = vec![(RepoPath::new("VERSION").unwrap(), sum)];
        let branch = Branch::new("bump-3").unwrap();
        let proposal = Proposal {
            base: w.head("main").unwrap(),
            branch: branch.clone(),
            files,
            message: "Propose bump-3".into(),
            change: NewChange {
                head: branch,
                base: Branch::new("main").unwrap(),
                title: "Propose bump-3".into(),
                body: Body::Text("A proposal.".into()),
                draft: false,
                closes: vec![],
            },
            takeover: Takeover::Never,
        };
        let (_served, site) = served(&w, Socket::Cycle);
        let mut h = site.code_host_writes(&full(), C).unwrap();
        ok(laws::code_host::a_closed_proposal_opens_anew(
            h.as_mut(),
            &proposal,
            &blobs,
        ));
    }
}

#[test]
fn a_write_through_the_socket_is_the_fakes_own() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let (_served, site) = served(&w, Socket::Dispatch);
    let mut wr = site.ticket_writes(&full(), C).unwrap();
    wr.mark(&w.key(1), &Mark::Epic).unwrap();
    drop(wr);
    // The fake of the same world, asked directly, holds the mark.
    let direct = FakeSite::new(&w);
    let mut h = direct.tickets(&full(), C).unwrap();
    let digest = h.several(&[w.key(1)]).remove(0).1.unwrap();
    assert_eq!(digest.marks, vec![Mark::Epic]);
    // And the socket reads back what the fake reads.
    let mut h = site.tickets(&full(), C).unwrap();
    let over = h.several(&[w.key(1)]).remove(0).1.unwrap();
    assert_eq!(over, digest);
}

#[test]
fn the_socket_decides_the_port_set() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    // The MCP server reads only.
    let (_served, mcp) = served(&w, Socket::Mcp);
    assert!(mcp.tickets(&full(), C).is_ok());
    assert_eq!(
        mcp.ticket_writes(&full(), C).err(),
        Some(Outcome::Forbidden)
    );
    assert_eq!(
        mcp.code_host_writes(&full(), C).err(),
        Some(Outcome::Forbidden)
    );
    // The plugin gate asks identity alone.
    let (_served, gate) = served(&w, Socket::PluginGate);
    assert!(gate.identity(&full(), C).is_ok());
    assert_eq!(gate.tickets(&full(), C).err(), Some(Outcome::Forbidden));
}

/// The road of an installed host (tehas-app/tehas-factory#5587): the
/// dispatcher is another process and asks over the socket, while the
/// host makes the two identity calls of the write answer inside the
/// call. Over the dispatcher's own socket file, as the shipped table
/// names it, under the caller row the shipped dispatcher carries, the
/// answer of a writer reaches Ok(true): the resolve and the standing
/// are not refused for this caller.
#[test]
fn the_dispatcher_on_its_socket_reaches_the_write_answer() {
    probe_built();
    let w = World::same_item().with_account("alice", AccountKind::Person, Standing::Write);
    let world = w.clone();
    let served = Served::start_with(&dir(), move |_| {
        Arc::new(probe::adapter(FakeSite::new(&world), probe::Lie::None))
    })
    .expect("the sockets bind");
    // The dispatcher reaches the host by its own socket file, the
    // operator's name for it as `sockets` ships it.
    let site = AdapterSite::connect(served.dir(), Socket::Dispatch, Ok(None))
        .expect("the dispatcher connects");
    // The caller row of the shipped dispatcher: the name its mains give
    // every served ask of a poll (`tehas-dispatch`, main.rs).
    let mut h = site
        .code_host(&full(), Caller::new("poll"))
        .expect("the code host opens for the dispatcher");
    assert_eq!(
        h.may_write(&Login::new("alice")),
        Ok(true),
        "the resolve and the standing the host asks inside the answer are not refused on the dispatcher's socket"
    );
}

/// An answer longer than one frame arrives whole, and one past the longest
/// `end` is cut, in the ports' word, over the shim as over the fake: the
/// caller holds by that word alone, where a broken line would be a failed read. The connection stays, so the
/// call after it is answered.
#[test]
fn an_answer_past_the_longest_end_is_cut_and_the_connection_stays() {
    probe_built();
    let w = World::same_item().ticket(7, |t| t.title("seven"));
    let seven = std::num::NonZeroU64::new(7).unwrap();
    let direct = FakeSite::new(&w);
    let mut own = direct.tickets(&full(), C).unwrap();
    let edited = |times: usize| {
        let note = w.add_comment(7, "alice", "first").expect("the ticket");
        for n in 0..times {
            w.edit_comment_elsewhere(&note, &format!("{n}{}", "x".repeat(60_000)), "alice");
        }
        note
    };
    let long = edited(20);
    let past = edited(300);
    let mut bytes = |note| -> usize {
        let edits = own.note_edits(note, ALL_MAX).unwrap().into_items();
        edits.iter().map(|e| e.after.len()).sum()
    };
    assert!(bytes(&long) > frame::MAX_FRAME, "longer than one frame");
    assert!(bytes(&past) > frame::MAX_END, "past the longest end");
    let world = w.clone();
    let shim = Served::start_with(&dir(), move |_| {
        // Room for the component to hold what the host then cuts.
        let (site, lie) = (FakeSite::new(&world), probe::Lie::None);
        let kind = probe::Kind::Forward;
        let made = probe::made(site, lie, Arc::default(), 128 << 20, kind);
        Arc::new(made.expect("the probe answers the world"))
    })
    .expect("the sockets bind");
    let (fake, over_fake) = served(&w, Socket::Dispatch);
    for site in [shim.site(Socket::Dispatch), over_fake] {
        let mut h = site.tickets(&full(), C).expect("a handle");
        assert_eq!(h.note_edits(&long, ALL_MAX), own.note_edits(&long, ALL_MAX));
        assert_eq!(
            h.note_edits(&past, ALL_MAX),
            Err(Outcome::Unread(Unread::Cut)),
            "the answer is cut, and no broken line"
        );
        assert_eq!(h.what_is(seven), own.what_is(seven));
    }
    drop(fake);
}

#[test]
fn the_site_names_its_marks_and_realms_as_the_fake_does() {
    let w = World::same_item();
    let direct = FakeSite::new(&w);
    let (_served, site) = served(&w, Socket::Console);
    assert_eq!(site.realms(), direct.realms());
    for mark in [Mark::Epic, Mark::State(State::Running)] {
        assert_eq!(site.mark_name(&mark), direct.mark_name(&mark));
    }
}

/// The five pure answers cross the socket whole: what the fake reads from
/// a text, a remote, a page and an account, the site over the socket
/// answers the same.
#[test]
fn the_site_answers_its_pure_questions_as_the_fake_does() {
    let w = World::same_item().ticket(7, |t| t.title("seven"));
    let direct = FakeSite::new(&w);
    let (_served, site) = served(&w, Socket::Console);
    for text in [
        "read https://fake.test/fake/project/t/7 here",
        "read ticket 7 here",
        "a change 9 of acme/b and code `ticket 7`",
    ] {
        assert_eq!(site.names_in(text), direct.names_in(text), "{text:?}");
    }
    let remote = direct
        .code_host(&full(), C)
        .unwrap()
        .remote(Access::Fetch)
        .unwrap()
        .url;
    assert_eq!(site.project_of(&remote), direct.project_of(&remote));
    let other = GitRemote::new("https://other.test/a/b.git").unwrap();
    assert_eq!(site.project_of(&other), None);
    assert_eq!(
        site.page(&SitePage::Project),
        direct.page(&SitePage::Project)
    );
    let filter = Filter {
        open: Some(true),
        carrying: vec![Mark::Act(Act::Approve)],
        ..Default::default()
    };
    assert_eq!(
        site.page(&SitePage::Tickets(filter.clone())),
        direct.page(&SitePage::Tickets(filter))
    );
    assert_eq!(site.page(&SitePage::Unknown), None);
    let text = direct.marker_text(&Marker::HoldCleared);
    assert!(!text.is_empty());
    assert_eq!(site.holds_marker(&text), direct.holds_marker(&text));
    // Prose with no marker form in it is not held: the fake reads the
    // text, and the safe true is the shim's, not this fake's.
    assert!(!site.holds_marker("plain prose about nothing"));
    let account = w.account("alice", Realm::Tickets);
    assert_eq!(site.commit_email(&account), direct.commit_email(&account));
}

/// A site that cannot be reached cannot tell, and cannot tell is the
/// safe side of each answer: no names, no project, no page, no email,
/// and every text holds a marker.
#[test]
fn an_unreached_site_tells_the_safe_side_of_every_answer() {
    let site = operator::site_with(&|_| None, Socket::Dispatch, Ok(None));
    assert!(site.names_in("read ticket 7 here").is_empty());
    let remote = GitRemote::new("https://fake.test/fake/project.git").unwrap();
    assert_eq!(site.project_of(&remote), None);
    assert_eq!(site.page(&SitePage::Project), None);
    assert!(site.holds_marker("any text at all"));
    let who = Account::new(Realm::Tickets, Login::new("alice"), AccountKind::Person);
    assert_eq!(site.commit_email(&who), None);
}

#[test]
fn an_outcome_of_the_fake_crosses_whole() {
    let w = World::same_item();
    let (_served, site) = served(&w, Socket::Dispatch);
    let mut h = site.tickets(&full(), C).unwrap();
    let missing = TicketKey::Number(std::num::NonZeroU64::new(999).unwrap());
    let direct = FakeSite::new(&w)
        .tickets(&full(), C)
        .unwrap()
        .ticket(&missing, Depth::Cut { notes: 0 }, None)
        .err();
    assert!(direct.is_some());
    assert_eq!(
        h.ticket(&missing, Depth::Cut { notes: 0 }, None).err(),
        direct
    );
}

/// The standing side of `closed_before_the_answer`: the served host kept
/// alive until the law is done (a host gone before the first call would
/// make the relay refuse at the connect and the law pass with no call cut
/// in its middle), the relay's own directory, gone with the law as the
/// served one is, and the count of the targeted calls the relay took in
/// whole and cut, the proof each fell on a call that stands sent.
struct CutHost {
    _served: Served,
    relay: PathBuf,
    reached: Arc<AtomicUsize>,
}

impl Drop for CutHost {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.relay);
    }
}

/// The caller's site over a host that dies mid-call: a relay socket hands
/// every frame to the real `Served` whole until a call asks one of `targets`,
/// then its frame is taken in and the connection ends with no End frame.
fn closed_before_the_answer(
    w: &World,
    targets: &'static [&'static str],
) -> (CutHost, Arc<dyn Site>) {
    let served = Served::start(&dir(), Arc::new(FakeSite::new(w))).expect("the sockets bind");
    let host_dir = served.dir().to_path_buf();
    let relay = dir();
    let reached = Arc::new(AtomicUsize::new(0));
    let listener = std::os::unix::net::UnixListener::bind(relay.join("dispatch.sock"))
        .expect("the laws may bind a relay socket");
    let counted = Arc::clone(&reached);
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(client) = client else { continue };
            let host_dir = host_dir.clone();
            let counted = Arc::clone(&counted);
            std::thread::spawn(move || -> Option<()> {
                let mut client = client;
                let mut host = UnixStream::connect(host_dir.join("dispatch.sock")).ok()?;
                let mut to_client = client.try_clone().expect("the relay copies");
                let mut from_host = host.try_clone().expect("the relay copies");
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut from_host, &mut to_client);
                });
                loop {
                    let mut head = [0u8; 4];
                    client.read_exact(&mut head).ok()?;
                    let mut whole = head.to_vec();
                    whole.resize(4 + u32::from_be_bytes(head) as usize, 0);
                    client.read_exact(&mut whole[4..]).ok()?;
                    if frame::decode(&whole).is_ok_and(|f| {
                        f.kind == FrameKind::Call
                            && f.body.text("method").is_some_and(|m| targets.contains(&m))
                    }) {
                        // The call stands sent and the host is gone: both
                        // directions close, so the caller reads the end;
                        // the count says the relay read the call whole.
                        counted.fetch_add(1, Ordering::Relaxed);
                        let _ = client.shutdown(std::net::Shutdown::Both);
                        let _ = host.shutdown(std::net::Shutdown::Both);
                        return None;
                    }
                    host.write_all(&whole).ok()?;
                }
            });
        }
    });
    let site = operator::site_with(
        &|name| (name == SOCK_DIR).then(|| relay.display().to_string()),
        Socket::Dispatch,
        Ok(None),
    );
    (
        CutHost {
            _served: served,
            relay,
            reached,
        },
        site,
    )
}

/// The issue the interface closed: a call whose frame went out over a
/// socket that then gave no answer is a failed read, from `attachments_in`
/// and from `take_reports` alike. Never an empty list: an empty answer is
/// the site saying it holds nothing; a call that never answered says nothing.
#[test]
fn a_connection_cut_before_the_answer_fails_both_reads_and_invents_no_empty_list() {
    let w = World::same_item();
    let (cut, site) = closed_before_the_answer(&w, &["attachments-in", "take-reports"]);
    let blues = site
        .blueprints(&full(), C)
        .expect("the cut falls on the read, not the opening");
    let mut reports = site
        .tickets(&full(), C)
        .expect("the take crosses as a read of its own");
    let broken = Outcome::Unavailable {
        why: Passing::Broken,
        sent: Sent::Maybe,
    };
    assert_eq!(
        blues.attachments_in("see the file").err(),
        Some(broken.clone()),
        "no empty list"
    );
    assert_eq!(
        reports.take_reports().err(),
        Some(broken),
        "no counted rows are invented"
    );
    // The break fell where the law says: both calls crossed the relay whole.
    assert_eq!(
        cut.reached.load(Ordering::Relaxed),
        2,
        "both targeted calls reached the relay and were cut at its line"
    );
}

#[test]
fn a_view_past_its_time_stops_unsent() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let (_served, site) = served(&w, Socket::Dispatch);
    let past = site.until(At::new(1));
    assert_eq!(
        past.tickets(&full(), C).err(),
        Some(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        })
    );
}

#[test]
fn no_directory_given_is_a_site_that_cannot_be_reached() {
    let site = operator::site_with(&|_| None, Socket::Dispatch, Ok(None));
    assert!(site.realms().is_empty());
    let unreached = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    assert_eq!(site.tickets(&full(), C).err(), Some(unreached.clone()));
    assert_eq!(
        site.ticket_writes(&full(), C).err(),
        Some(unreached.clone())
    );
    // The readings of the site nobody reached fail the same way: it names
    // nothing of its own, and the caller waits instead of ending on a
    // nothing it was never given.
    assert_eq!(
        site.read_names("read ticket 7 here").err(),
        Some(unreached.clone())
    );
    assert_eq!(site.read_page(&SitePage::Project).err(), Some(unreached));
    let down = operator::connect_with(&|_| None, Socket::Dispatch, Ok(None), None, None);
    assert!(down.err().is_some_and(|d| d.why.contains(SOCK_DIR)));
    // Set but empty or blank has its own reason, which names the variable.
    for blank in ["", " "] {
        let down = operator::connect_with(
            &|name| (name == SOCK_DIR).then(|| blank.to_string()),
            Socket::Dispatch,
            Ok(None),
            None,
            None,
        );
        let why = down.err().expect("a blank directory is down").why;
        assert!(
            why.contains(&format!("{SOCK_DIR} is set but empty")),
            "{why}"
        );
    }
    // A directory with no host in it is the same.
    let empty = dir();
    assert!(AdapterSite::connect(&empty, Socket::Dispatch, Ok(None)).is_err());
    let _ = std::fs::remove_dir(&empty);
    let _: &dyn Site = &Unreached { why: String::new() };
}

#[test]
fn a_value_that_is_no_text_is_refused_with_the_named_reason() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    // The bytes a unit's environment can hold that are no text. The
    // caller's var_os read gives them lossily, as here, and the
    // operator's check tells them from a name and refuses: never an
    // unset read, never a path that goes looking for a host.
    let bytes = OsStr::from_bytes(b"/run/\xff");
    let lossy = bytes.to_string_lossy().into_owned();
    let found = |name: &str| (name == SOCK_DIR).then(|| lossy.clone());
    let down = operator::sock_dir(&found).expect_err("bytes that are no text are no directory");
    assert!(
        down.why
            .contains(&format!("{SOCK_DIR} is not readable as text")),
        "{}",
        down.why
    );
    // The connect path carries the same reason, so the caller's stop
    // names the variable too.
    let down = operator::connect_with(&found, Socket::Dispatch, Ok(None), None, None)
        .err()
        .expect("bytes that are no text connect to no host");
    assert!(
        down.why
            .contains(&format!("{SOCK_DIR} is not readable as text")),
        "{}",
        down.why
    );
}

#[test]
fn each_socket_is_made_0660_before_it_is_reachable_and_no_stage_is_left() {
    use std::os::unix::fs::PermissionsExt;
    let at = dir();
    let bound = tehas_adapter_api::sockets::bind(&at).expect("the host's own directory binds");
    for name in tehas_adapter_api::sockets::NAMES {
        let meta = std::fs::symlink_metadata(at.join(name)).expect("each socket is in place");
        assert_eq!(meta.permissions().mode() & 0o777, 0o660, "{name}");
    }
    assert!(
        std::fs::symlink_metadata(at.join(".b")).is_err(),
        "the stage the sockets were made in is gone"
    );
    drop(bound);
    let _ = std::fs::remove_dir_all(&at);
}

/// The writes a site's meter counts: the pin laws read this over the
/// socket and must find none past a pin that is not the project's.
fn writes_sent(site: &dyn Site) -> u32 {
    site.meter()
        .iter()
        .filter(|r| r.pool == Pool::Writes)
        .map(|r| r.calls)
        .sum()
}

/// A world with an open ticket, an open blueprint and an open change,
/// the writes the pin's laws aim at, beside the code host that names the
/// project (the same fixture `console/ports/tests/laws.rs` builds).
fn pin_world(w: World) -> (World, TicketKey, BlueprintNo, ChangeNo) {
    let b = match w.key(1) {
        TicketKey::Number(_) => 1,
        TicketKey::Key(_) => 101,
    } + 1;
    let n = match w.key(1) {
        TicketKey::Number(_) => 50,
        TicketKey::Key(_) => 501,
    };
    let key = w.key(1);
    let w = w
        .ticket(1, |t| t.title("open"))
        .blueprint(b, |p| p.title("open"))
        .change(n, "work", |c| c.title("open"));
    (
        w,
        key,
        BlueprintNo::new(b).unwrap(),
        ChangeNo::new(n).unwrap(),
    )
}

#[test]
fn the_meter_over_the_socket_is_the_hosts_own() {
    // The caller keeps no meter of its own: reads on a write handle and
    // calls the host never ran move nothing, and what reads back is the
    // host's rows whole (10.5).
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let fake = Arc::new(FakeSite::new(&w));
    let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
    let site = served.site(Socket::Dispatch);
    let mut wr = site.ticket_writes(&full(), C).expect("a write handle");
    // Reads on a write handle: the caller used to count these as writes
    // of the handle's port. The host counts what it ran, under its own
    // pool.
    wr.ticket(&w.key(1), Depth::Cut { notes: 0 }, None)
        .expect("a read on the write handle");
    assert_eq!(writes_sent(site.as_ref()), 0, "a read crossed no write");
    wr.mark(&w.key(1), &Mark::Epic).expect("a mark");
    assert_eq!(
        writes_sent(site.as_ref()),
        1,
        "the write that crossed is one"
    );
    assert_eq!(
        site.meter(),
        fake.meter(),
        "the host's rows, caller, port, pool and counts, read back whole"
    );
}

#[test]
fn the_pin_laws_hold_over_the_socket() {
    // The pin's laws (main's #4328) over the caller's own path: a site
    // pinned to an id its code host does not give writes nothing, and
    // the meter the law reads is the host's, so the refused writes never
    // moved it (the merge read's low, answered).
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let mark = Mark::Act(Act::Pause);
        let aimed = laws::pin::Aimed {
            ticket: &ticket,
            mark: &mark,
            blueprint,
            change,
        };
        let fake = Arc::new(FakeSite::new(&w).pinned(ProjectId::new("another")));
        let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
        let site = operator::site_at(served.dir(), Socket::Dispatch, Ok(None));
        ok(laws::pin::another_projects_id_writes_nothing(
            site.as_ref(),
            C,
            &aimed,
        ));
        ok(laws::pin::another_projects_id_gives_no_push_remote(
            site.as_ref(),
            C,
        ));
        assert_eq!(
            site.meter(),
            fake.meter(),
            "the meter the law read is the host's own"
        );
    }
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let mark = Mark::Act(Act::Pause);
        let aimed = laws::pin::Aimed {
            ticket: &ticket,
            mark: &mark,
            blueprint,
            change,
        };
        let fake = Arc::new(FakeSite::new(&w).pinned(w.project_id()));
        let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
        let site = operator::site_at(served.dir(), Socket::Dispatch, Ok(None));
        ok(laws::pin::its_own_project_is_written(
            site.as_ref(),
            C,
            &aimed,
        ));
        assert_eq!(site.meter(), fake.meter());
        assert!(writes_sent(site.as_ref()) >= 1, "the write crossed");
    }
}

/// The calls the host counted for the code host in one pool: the pin's
/// question is one read of it.
fn code_host_calls(site: &dyn Site, pool: Pool) -> u32 {
    site.meter()
        .iter()
        .filter(|r| r.port == PortName::CodeHost && r.pool == pool)
        .map(|r| r.calls)
        .sum()
}

/// The bytes of the one file the writes that send files give.
const FILE: &[u8] = b"2.0.0\n";

fn file_sum() -> Sum {
    Sum {
        sha256: Sha256::new("a".repeat(64)).unwrap(),
        len: FILE.len() as u64,
    }
}

/// One of each write the ports name, as a `Writer` sends it to its
/// handle (the same set as `console/ports/tests/serde.rs` reads back):
/// with the `close`, `apply` and `prepare_one` a `Writer` does not send,
/// it is every method of the three write handles. The values need not
/// stand in the world: a write past the pin is refused before it is
/// read.
fn every_write(w: &World) -> Vec<Write> {
    let t = w.key(1);
    let item = Item::Ticket(w.key(2));
    let rev = Revision::new("r");
    let edit = MarkerEdit {
        set: vec![Marker::HoldCleared],
        drop: vec![(MarkerKind::Blocked, None)],
    };
    let text = |s: &str| Body::Text(s.into());
    let change = ChangeNo::new(4).unwrap();
    let blueprint = BlueprintNo::new(7).unwrap();
    let commit = CommitId::new("abc1234").unwrap();
    let new_change = NewChange {
        head: Branch::new("work").unwrap(),
        base: Branch::new("main").unwrap(),
        title: "c".into(),
        body: text("body"),
        draft: false,
        closes: vec![],
    };
    let tag = TagName::new("v2.0.0").unwrap();
    vec![
        Write::Mark {
            ticket: t.clone(),
            mark: Mark::Act(Act::Pause),
        },
        Write::Unmark {
            ticket: t.clone(),
            mark: Mark::Epic,
        },
        Write::Close {
            ticket: t.clone(),
            reason: CloseReason::Done,
        },
        Write::TicketNote {
            ticket: t.clone(),
            body: text("note"),
            markers: vec![],
        },
        Write::FileTicket(NewTicket {
            title: "new".into(),
            text: text("ticket text"),
            markers: vec![],
            marks: vec![],
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: None,
        }),
        Write::EditTicket {
            ticket: t.clone(),
            title: Some("t".into()),
            text: Some(text("edited")),
            markers: edit.clone(),
            since: rev.clone(),
        },
        Write::SetKind {
            ticket: t.clone(),
            kind: None,
        },
        Write::WaitOn {
            ticket: t.clone(),
            on: item.clone(),
        },
        Write::StopWaiting {
            ticket: t.clone(),
            on: item,
        },
        Write::Assign {
            ticket: t.clone(),
            who: AccountId::new("42"),
        },
        Write::AddPart {
            parent: t.clone(),
            child: w.key(3),
        },
        Write::NewTarget {
            title: "2.0".into(),
            due: Some(At::new(1)),
        },
        Write::EditTarget {
            id: TargetId::new("t"),
            edit: TargetEdit::Close,
        },
        Write::SetTarget {
            ticket: t,
            target: Some(TargetId::new("t")),
        },
        Write::Prepare,
        Write::EnsureMark(MarkSpec {
            name: MarkName::new("area: docs").unwrap(),
            colour: None,
            about: None,
        }),
        Write::OpenBlueprint(NewBlueprint {
            title: "b".into(),
            body: text("blueprint body"),
            markers: vec![],
        }),
        Write::EditBlueprint {
            no: blueprint,
            title: None,
            body: Some(text("edited body")),
            markers: MarkerEdit::default(),
            since: rev.clone(),
        },
        Write::Comment {
            on: blueprint,
            body: text("comment"),
            markers: vec![],
        },
        Write::EditComment {
            id: CommentId::new("c"),
            body: text("ticked"),
            markers: edit.clone(),
            since: rev,
        },
        Write::OpenChange(new_change.clone()),
        Write::EditChange {
            no: change,
            title: None,
            body: Some(text("stamped")),
            markers: edit,
        },
        Write::MarkChange {
            no: change,
            mark: Mark::State(State::Refreshing),
        },
        Write::UnmarkChange {
            no: change,
            mark: Mark::State(State::Refreshing),
        },
        Write::CommentChange {
            no: change,
            body: text("review"),
            markers: vec![],
        },
        Write::CloseChange { no: change },
        Write::Merge {
            no: change,
            head: commit.clone(),
            how: MergeHow::Squash,
        },
        Write::Propose(Proposal {
            base: commit.clone(),
            branch: Branch::new("bump").unwrap(),
            files: vec![(RepoPath::new("VERSION").unwrap(), file_sum())],
            message: "Bump".into(),
            change: new_change,
            takeover: Takeover::Never,
        }),
        Write::Tag {
            name: tag.clone(),
            at: commit.clone(),
        },
    ]
}

/// Each write of the three write handles of `site`, and a push remote of
/// its code host handle and of its code host write handle: what each
/// answered other than done, by name.
fn write_everything(site: &dyn Site, w: &World) -> Vec<(String, Option<Outcome>)> {
    let files = Files(vec![(file_sum(), FILE.to_vec())]);
    let mut writer = Writer {
        tickets: site
            .ticket_writes(&full(), C)
            .expect("a tickets write handle"),
        blueprints: site
            .blueprint_writes(&full(), C)
            .expect("a blueprints write handle"),
        code_host: site
            .code_host_writes(&full(), C)
            .expect("a code host write handle"),
    };
    let mut answers: Vec<(String, Option<Outcome>)> = every_write(w)
        .iter()
        .map(|write| {
            let name = format!("{:?}", write.kind());
            (name, writer.send(write, &files).err())
        })
        .collect();
    let key = w.key(1);
    answers.push((
        "close".into(),
        writer.tickets.close(&key, &CloseReason::Done).err(),
    ));
    let step = Step {
        mark: vec![Mark::Act(Act::Pause)],
        ..Step::default()
    };
    let (applied, _) = writer.tickets.apply(&key, &step);
    answers.push(("apply".into(), applied.stopped.map(|(_, o)| o)));
    answers.push((
        "prepare-one".into(),
        writer.tickets.prepare_one(&Mark::Epic).err(),
    ));
    answers.push((
        "push remote of the write handle".into(),
        writer.code_host.remote(Access::Push).err(),
    ));
    let mut c = site.code_host(&full(), C).expect("a code host handle");
    answers.push(("push remote".into(), c.remote(Access::Push).err()));
    answers
}

/// What a write past the pin answers, as the shim and the native site
/// answer it.
const REFUSED: Option<Outcome> = Some(Outcome::Unread(Unread::Inconsistent));

#[test]
fn a_caller_pinned_to_another_id_writes_nothing_over_an_unpinned_host() {
    // The adapter host pins nothing of its own: the caller holds the id
    // on record. Every write of every write handle, and every push
    // remote, is refused; what reached the host is the question of the
    // id alone, one per refused write, and no write.
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let fake = Arc::new(FakeSite::new(&w));
        let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
        let site = operator::site_at(
            served.dir(),
            Socket::Dispatch,
            Ok(Some(ProjectId::new("another"))),
        );
        let asked = code_host_calls(site.as_ref(), Pool::Calls);
        let answers = write_everything(site.as_ref(), &w);
        for (name, answer) in &answers {
            assert_eq!(answer, &REFUSED, "{name} went past the pin");
        }
        assert_eq!(writes_sent(site.as_ref()), 0, "a write reached the host");
        assert!(w.wrote().is_empty(), "a write reached the world");
        assert_eq!(
            code_host_calls(site.as_ref(), Pool::Calls) - asked,
            answers.len() as u32,
            "beyond one question of the id for each refused write"
        );
        let mark = Mark::Act(Act::Pause);
        let aimed = laws::pin::Aimed {
            ticket: &ticket,
            mark: &mark,
            blueprint,
            change,
        };
        ok(laws::pin::another_projects_id_writes_nothing(
            site.as_ref(),
            C,
            &aimed,
        ));
        ok(laws::pin::another_projects_id_gives_no_push_remote(
            site.as_ref(),
            C,
        ));
        assert_eq!(site.meter(), fake.meter(), "the host's own meter");
    }
}

#[test]
fn a_caller_pinned_to_its_own_id_writes_over_an_unpinned_host() {
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let fake = Arc::new(FakeSite::new(&w));
        let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
        let site = operator::site_at(served.dir(), Socket::Dispatch, Ok(Some(w.project_id())));
        let mark = Mark::Act(Act::Pause);
        let aimed = laws::pin::Aimed {
            ticket: &ticket,
            mark: &mark,
            blueprint,
            change,
        };
        ok(laws::pin::its_own_project_is_written(
            site.as_ref(),
            C,
            &aimed,
        ));
        assert!(writes_sent(site.as_ref()) >= 1, "the write crossed");
        // One question of the id for the tickets write handle's mark, and
        // one for each handle's push remote beside the remote itself.
        assert_eq!(
            code_host_calls(site.as_ref(), Pool::Calls),
            1 + 2 + 2,
            "the id was asked once a handle"
        );
    }
}

#[test]
fn a_caller_whose_record_cannot_be_read_writes_nothing_and_asks_nothing() {
    // Err: the record of the id could not be read. Every write and every
    // push remote is refused before anything is sent: the host's meter
    // and the world stand as they were, and no id is asked.
    for w in both() {
        let (w, _, _, _) = pin_world(w);
        let fake = Arc::new(FakeSite::new(&w));
        let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
        let site = operator::site_at(
            served.dir(),
            Socket::Dispatch,
            Err("the store did not answer".to_string()),
        );
        let before = fake.meter();
        for (name, answer) in write_everything(site.as_ref(), &w) {
            assert_eq!(answer, REFUSED, "{name} went on an unread record");
        }
        assert_eq!(fake.meter(), before, "something reached the host");
        assert!(w.wrote().is_empty(), "a write reached the world");
    }
}

#[test]
fn a_caller_with_no_id_on_record_asks_none() {
    // Ok(None): nothing pinned. A write and a push remote go, and no id
    // is asked: the code host's one call is the remote itself.
    let (w, ticket, _, _) = pin_world(World::same_item());
    let fake = Arc::new(FakeSite::new(&w));
    let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
    let site = operator::site_at(served.dir(), Socket::Dispatch, Ok(None));
    let mut t = site.ticket_writes(&full(), C).expect("a write handle");
    t.mark(&ticket, &Mark::Act(Act::Pause)).expect("a mark");
    assert_eq!(
        code_host_calls(site.as_ref(), Pool::Calls),
        0,
        "an id asked"
    );
    let mut c = site.code_host(&full(), C).expect("a code host handle");
    c.remote(Access::Push).expect("a push remote");
    assert_eq!(
        code_host_calls(site.as_ref(), Pool::Calls),
        1,
        "an id asked"
    );
}

#[test]
fn a_pinned_caller_asks_the_id_once_a_link_and_again_after_a_reconnect() {
    // The host makes a new instance for each connection, so what the
    // caller confirmed is tied to the connection it asked on: once per
    // handle there, and again on the next one. The gap is the one past
    // which the site gives an idle connection up.
    let (w, ticket, _, _) = pin_world(World::same_item());
    let fake = Arc::new(FakeSite::new(&w));
    let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
    let site = operator::site_at(served.dir(), Socket::Dispatch, Ok(Some(w.project_id())));
    let mark = Mark::Act(Act::Pause);
    let asked = || code_host_calls(site.as_ref(), Pool::Calls);
    let mut t = site.ticket_writes(&full(), C).expect("a write handle");
    let mut c = site.code_host(&full(), C).expect("a code host handle");
    t.mark(&ticket, &mark).expect("a mark");
    t.unmark(&ticket, &mark).expect("an unmark");
    assert_eq!(asked(), 1, "one question for the write handle");
    c.remote(Access::Push).expect("a push remote");
    c.remote(Access::Push).expect("a push remote again");
    // Each remote is a call of the code host itself, beside the question.
    assert_eq!(asked(), 1 + 1 + 2, "one question for the code host handle");
    std::thread::sleep(tehas_adapter_api::caller::QUIET * 3 + Duration::from_secs(1));
    t.mark(&ticket, &mark).expect("a mark after the gap");
    assert_eq!(asked(), 4 + 1, "the write handle asked again");
    c.remote(Access::Push).expect("a push remote after the gap");
    assert_eq!(asked(), 5 + 1 + 1, "the code host handle asked again");
}

#[test]
fn a_silent_caller_is_closed_by_the_read_timeout() {
    // A caller that connects and says nothing holds no host thread for
    // ever: the served side reads with a quiet limit of its own and
    // closes the silence (10.5). The host waits four of the caller's
    // quiet limits for a call frame, so the wait plus room ends closed.
    let w = World::same_item();
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let mut stream = UnixStream::connect(served.dir().join(Socket::Dispatch.name()))
        .expect("the laws may connect");
    std::thread::sleep(tehas_adapter_api::caller::QUIET * 4 + Duration::from_secs(3));
    let mut byte = [0u8; 1];
    match stream.read(&mut byte) {
        Ok(0) => {}
        other => panic!("a silent caller held its connection open: {other:?}"),
    }
}

#[test]
fn an_over_cap_connection_is_refused() {
    // One socket serves at most sixteen live connections: past them a
    // connection is closed on sight, so no caller makes threads on the
    // host without end (10.5). The site's own connection holds one
    // place, then twenty-four raw ones ask for the rest.
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let site = served.site(Socket::Dispatch);
    assert!(
        site.tickets(&full(), C).is_ok(),
        "an under-cap caller is answered"
    );
    let path = served.dir().join(Socket::Dispatch.name());
    let mut streams = Vec::new();
    for _ in 0..24 {
        streams.push(UnixStream::connect(&path).expect("the laws may connect"));
    }
    // A connection past the bound is closed on sight: the read that
    // answers so arrives at once, not one quiet limit later when the
    // host would close a silent connection of its own accord. The
    // whole read here stays far inside that limit, so only the close
    // on sight can answer it: half a second for each of the twenty
    // four is still less than the twenty the host waits on silence.
    let mut refused = 0;
    for stream in streams.iter_mut() {
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .expect("a wait for a close that must come at once");
        let mut byte = [0u8; 1];
        if matches!(stream.read(&mut byte), Ok(0)) {
            refused += 1;
        }
    }
    assert!(
        refused >= 8,
        "sixteen is the bound: eight of the twenty-four must be refused on sight, {refused} were"
    );
}

#[test]
fn an_over_bound_handle_map_refuses() {
    // One connection opens at most thirty-two handles: past the bound an
    // open is refused with nothing spent, and the handles made before it
    // still answer their port (10.5).
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let site = served.site(Socket::Dispatch);
    let mut handles = Vec::new();
    let mut refusal = None;
    for _ in 0..48 {
        match site.tickets(&full(), C) {
            Ok(h) => handles.push(h),
            Err(why) => {
                refusal = Some(why);
                break;
            }
        }
    }
    let why = refusal.expect("the host bounds the handles of one connection");
    assert_eq!(
        why,
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::No,
        },
        "past the bound an open is refused with nothing spent"
    );
    assert!(
        handles.len() >= 24,
        "the bound is generous: {} handles were made before it",
        handles.len()
    );
    assert!(
        handles
            .first_mut()
            .expect("handles before the bound")
            .count(&Filter::default())
            .is_ok(),
        "a handle made before the bound still answers its port"
    );
}

// A handle the caller lets go of (tehas-factory #4447): a `call` whose
// method is `drop` names it, the host removes it and answers nothing, so
// the bound counts the handles held now, never every open made.

/// A caller that speaks the profile's frames by hand, so a law can send a
/// drop and see that nothing comes back for it.
struct Raw {
    stream: UnixStream,
    out: Direction,
    in_bound: Direction,
    calls: Calls,
    next: u64,
}

impl Raw {
    fn connect(served: &Served, socket: Socket) -> Raw {
        Raw {
            stream: UnixStream::connect(served.dir().join(socket.name()))
                .expect("the laws may connect"),
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
            next: 0,
        }
    }

    /// One `call` frame out; its id back.
    fn send(&mut self, port: &str, method: &str, entries: Vec<(&str, Wire)>) -> u64 {
        let call = self.next;
        self.next += 1;
        let mut body = vec![
            ("port".to_string(), Wire::Text(port.to_string())),
            ("method".to_string(), Wire::Text(method.to_string())),
        ];
        body.extend(entries.into_iter().map(|(k, v)| (k.to_string(), v)));
        self.put(FrameKind::Call, call, FrameBody::map(body));
        call
    }

    fn put(&mut self, kind: FrameKind, call: u64, body: FrameBody) {
        let frame = Frame {
            v: frame::PROTOCOL_V,
            seq: self.out.next_seq(),
            call,
            kind,
            body,
        };
        self.out
            .take(&frame, &mut self.calls)
            .expect("the law keeps the profile");
        self.stream
            .write_all(&frame::encode(&frame))
            .expect("the frame goes out");
    }

    /// The next frame within `wait`, or nothing.
    fn recv(&mut self, wait: Duration) -> Option<Frame> {
        self.stream
            .set_read_timeout(Some(wait))
            .expect("a read timeout");
        let mut head = [0u8; 4];
        match self.stream.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return None
            }
            Err(e) => panic!("the host closed the connection: {e}"),
        }
        let len = u32::from_be_bytes(head) as usize;
        let mut buffer = vec![0u8; 4 + len];
        buffer[..4].copy_from_slice(&head);
        self.stream
            .read_exact(&mut buffer[4..])
            .expect("the frame arrives whole");
        let frame = frame::decode(&buffer).expect("the host sends one frame");
        self.in_bound
            .take(&frame, &mut self.calls)
            .expect("the host keeps the profile");
        Some(frame)
    }

    /// One call and its `end`, read back as the caller reads it.
    fn ask(&mut self, port: &str, method: &str, entries: Vec<(&str, Wire)>) -> End {
        let call = self.send(port, method, entries);
        let frame = self.recv(Duration::from_secs(5)).expect("the host answers");
        assert_eq!(frame.call, call, "the answer is the call's own");
        assert_eq!(frame.kind, FrameKind::End, "a call ends with its end");
        read_end(&frame.body)
    }

    /// A tickets handle's number.
    fn open(&mut self, port: &str) -> i64 {
        let by = encode(&full()).expect("the actor in the subset");
        match self.ask(
            port,
            "open",
            vec![("by", by), ("caller", Wire::Text(C.as_str().to_string()))],
        ) {
            End::Answer(Wire::Int(n)) => n,
            other => panic!("the open answers a number: {other:?}"),
        }
    }

    /// A drop of `handle` on `port`: nothing comes back for it.
    fn drop_handle(&mut self, port: &str, handle: i64) {
        let call = self.send(port, "drop", vec![("handle", Wire::Int(handle))]);
        // No end comes, so the call is closed on this end alone.
        self.calls.close(call);
        self.silent();
    }

    /// Nothing waits to be read.
    fn silent(&mut self) {
        let got = self.recv(Duration::from_millis(300));
        assert!(got.is_none(), "a drop is answered by nothing: {got:?}");
    }

    /// A tickets handle's count, as the caller reads its end.
    fn count(&mut self, handle: i64) -> End {
        let args = encode(&(Filter::default(),)).expect("a filter in the subset");
        self.ask(
            "tickets",
            "count",
            vec![("args", args), ("handle", Wire::Int(handle))],
        )
    }
}

const UNKNOWN: Outcome = Outcome::Refused(Refusal::Invalid);

fn unknown(end: End) -> bool {
    matches!(end, End::Outcome(o, _) if o == UNKNOWN)
}

/// Open tickets handles until the host refuses one.
fn fill(site: &dyn Site) -> (Vec<Box<dyn Tickets + Send>>, Outcome) {
    let mut handles = Vec::new();
    for _ in 0..48 {
        match site.tickets(&full(), C) {
            Ok(h) => handles.push(h),
            Err(why) => return (handles, why),
        }
    }
    panic!("the host bounds the handles of one connection");
}

#[test]
fn a_freed_handle_frees_its_place_under_the_bound() {
    // The bound counts the handles held now: fill it, free one, and the
    // next open is served; past it while all are held an open is still
    // refused with nothing spent.
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let fake = Arc::new(FakeSite::new(&w));
    let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
    let site = served.site(Socket::Dispatch);
    let (mut handles, why) = fill(site.as_ref());
    assert_eq!(handles.len(), 32, "the bound is thirty two handles held");
    let refused = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::No,
    };
    assert_eq!(why, refused, "past the bound an open is refused");
    let spent = fake.meter();
    assert_eq!(
        site.tickets(&full(), C).err(),
        Some(refused.clone()),
        "thirty two held: the next open is refused"
    );
    assert_eq!(fake.meter(), spent, "a refused open spends nothing");
    drop(handles.pop());
    let mut next = site
        .tickets(&full(), C)
        .expect("a freed place is opened again");
    assert!(
        next.count(&Filter::default()).is_ok(),
        "the new handle answers"
    );
    assert_eq!(
        site.tickets(&full(), C).err(),
        Some(refused),
        "the freed place is taken again: the bound holds"
    );
    for h in &mut handles {
        assert!(h.count(&Filter::default()).is_ok(), "a held handle answers");
    }
}

#[test]
fn a_dropped_handle_number_answers_unknown_and_is_never_given_again() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let mut raw = Raw::connect(&served, Socket::Dispatch);
    let first = raw.open("tickets");
    let second = raw.open("tickets");
    assert!(matches!(raw.count(first), End::Answer(_)));
    raw.drop_handle("tickets", first);
    assert!(
        unknown(raw.count(first)),
        "a freed number answers as unknown, never from another handle"
    );
    assert!(
        matches!(raw.count(second), End::Answer(_)),
        "the other answers"
    );
    let third = raw.open("tickets");
    assert!(
        third > second,
        "a number is never given twice on a connection"
    );
    assert!(
        unknown(raw.count(first)),
        "nor does the new one answer for it"
    );
}

#[test]
fn a_dropped_calls_id_may_be_used_again() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let mut raw = Raw::connect(&served, Socket::Dispatch);
    let first = raw.open("tickets");
    let second = raw.open("tickets");
    // The drop's call ends on the host with its frame, as it does on
    // this end: the profile gives it no `end`, so the id a drop spent
    // opens a call again and the connection stays in step.
    let spent = raw.next;
    raw.drop_handle("tickets", first);
    raw.next = spent;
    assert!(
        matches!(raw.count(second), End::Answer(_)),
        "the id the drop spent carries a call again"
    );
}

#[test]
fn a_drop_of_a_number_not_held_is_a_no_op_with_no_answer() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let mut one = Raw::connect(&served, Socket::Dispatch);
    let mut other = Raw::connect(&served, Socket::Dispatch);
    let held: Vec<i64> = (0..3).map(|_| one.open("tickets")).collect();
    let own = other.open("tickets");
    // A number no connection gave, another connection's number this one
    // does not hold, one already dropped, and a handle named on a port
    // it is not of: each is nothing, answered by nothing.
    other.drop_handle("tickets", 99);
    other.drop_handle("tickets", held[2]);
    other.drop_handle("identity", own);
    assert!(
        matches!(other.count(own), End::Answer(_)),
        "a drop on another port frees nothing"
    );
    other.drop_handle("tickets", own);
    other.drop_handle("tickets", own);
    for h in &held {
        assert!(
            matches!(one.count(*h), End::Answer(_)),
            "the other connection's handles are untouched"
        );
    }
    assert!(unknown(other.count(own)));
    // The connection stays in step: the next open is served, past the
    // numbers it gave.
    assert!(other.open("tickets") > own);
}

#[test]
fn a_drop_mid_call_cancels_nothing_that_call_holds() {
    // A stream waits for its credit; a drop of its handle sent in the
    // middle leaves the call to run to its end whole, and the handle is
    // free after it. The stream's bytes are read before it starts, so
    // from the wire a drop applied at once would look the same. That the
    // drop is held until the call ends is proved on the host's own state
    // by a law in serve.rs, of a number dropped twice during credit.
    let bytes: Vec<u8> = (0..(7 * 64 * 1024)).map(|i| (i % 251) as u8).collect();
    let w = World::same_item().release("v1.0.0", &[("big.bin", &bytes)]);
    let served = Served::start(&dir(), Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let mut raw = Raw::connect(&served, Socket::Dispatch);
    let h = raw.open("code-host");
    let args = encode(&(
        TagName::new("v1.0.0").expect("a tag"),
        FileName::new("big.bin").expect("a file"),
        bytes.len() as u64 * 2,
    ))
    .expect("the arguments in the subset");
    let call = raw.send(
        "code-host",
        "download",
        vec![("args", args), ("handle", Wire::Int(h))],
    );
    let mut got = Vec::new();
    let mut dropped = false;
    let end = loop {
        let frame = raw.recv(Duration::from_secs(5)).expect("the stream runs");
        assert_eq!(frame.call, call);
        match frame.kind {
            FrameKind::Chunk => {
                got.extend_from_slice(frame.body.item_of().bytes().expect("bytes"));
                if !dropped {
                    let d = raw.send("code-host", "drop", vec![("handle", Wire::Int(h))]);
                    raw.calls.close(d);
                    dropped = true;
                }
                raw.put(FrameKind::Ack, call, FrameBody::empty());
            }
            FrameKind::End => break read_end(&frame.body),
            other => panic!("a stream sends chunks and its end: {other:?}"),
        }
    };
    assert!(
        matches!(end, End::Answer(_)),
        "the call ends whole: {end:?}"
    );
    assert_eq!(got, bytes, "every byte of the stream came");
    raw.silent();
    let facts = encode(&()).expect("no arguments");
    assert!(
        unknown(raw.ask(
            "code-host",
            "facts",
            vec![("args", facts), ("handle", Wire::Int(h))]
        )),
        "the drop freed the handle after its call"
    );
}

/// The host's wait for a caller mid exchange.
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// A raw caller in a stream of 448 KiB on a code host handle, with the
/// chunks it may send before its first credit read: the call's id and the
/// handle's number.
fn waiting_for_credit(served: &Served) -> (Raw, u64, i64) {
    let bytes: Vec<u8> = (0..(7 * 64 * 1024)).map(|i| (i % 251) as u8).collect();
    let mut raw = Raw::connect(served, Socket::Dispatch);
    let h = raw.open("code-host");
    let args = encode(&(
        TagName::new("v1.0.0").expect("a tag"),
        FileName::new("big.bin").expect("a file"),
        bytes.len() as u64 * 2,
    ))
    .expect("the arguments in the subset");
    let call = raw.send(
        "code-host",
        "download",
        vec![("args", args), ("handle", Wire::Int(h))],
    );
    for _ in 0..frame::MAX_UNACKED {
        let chunk = raw.recv(Duration::from_secs(5)).expect("a chunk");
        assert_eq!(chunk.kind, FrameKind::Chunk);
    }
    (raw, call, h)
}

fn big_release() -> World {
    let bytes: Vec<u8> = (0..(7 * 64 * 1024)).map(|i| (i % 251) as u8).collect();
    World::same_item().release("v1.0.0", &[("big.bin", &bytes)])
}

#[test]
fn many_drops_in_a_credit_wait_free_nothing_not_held_and_the_call_ends_whole() {
    // More drops than the bound of handles, padded, of numbers not held,
    // while a stream waits for its credit: the stream ends whole and the
    // handle it runs on still answers. What the host stores of them is
    // proved in serve.rs's drops_of_numbers_not_held_during_credit_store_nothing.
    let served =
        Served::start(&dir(), Arc::new(FakeSite::new(&big_release()))).expect("the sockets bind");
    let (mut raw, call, h) = waiting_for_credit(&served);
    let pad = Wire::Text("x".repeat(64 << 10));
    for n in 0..(32 * 4) {
        let d = raw.send(
            "code-host",
            "drop",
            vec![("handle", Wire::Int(1000 + n)), ("pad", pad.clone())],
        );
        raw.calls.close(d);
    }
    for _ in 0..7 {
        raw.put(FrameKind::Ack, call, FrameBody::empty());
    }
    let mut chunks = frame::MAX_UNACKED;
    let end = loop {
        let frame = raw.recv(Duration::from_secs(5)).expect("the stream runs");
        match frame.kind {
            FrameKind::Chunk => chunks += 1,
            FrameKind::End => break read_end(&frame.body),
            other => panic!("a stream sends chunks and its end: {other:?}"),
        }
    };
    assert!(
        matches!(end, End::Answer(_)),
        "the call ends whole: {end:?}"
    );
    assert_eq!(chunks, 7, "every chunk came");
    let facts = encode(&()).expect("no arguments");
    assert!(
        matches!(
            raw.ask(
                "code-host",
                "facts",
                vec![("args", facts), ("handle", Wire::Int(h))]
            ),
            End::Answer(_)
        ),
        "the handle the call ran on still answers"
    );
}

#[test]
fn drops_in_a_credit_wait_keep_no_stream_open_past_one_answer_wait() {
    // A caller that never acks and sends a drop each second holds the
    // stream no longer than one wait from its start: the drops do not
    // extend it, and past it the host closes the connection.
    let served =
        Served::start(&dir(), Arc::new(FakeSite::new(&big_release()))).expect("the sockets bind");
    let (mut raw, _, _) = waiting_for_credit(&served);
    let start = std::time::Instant::now();
    raw.stream
        .set_read_timeout(Some(Duration::from_secs(1)))
        .expect("a read timeout");
    let closed = loop {
        if start.elapsed() > ANSWER_WAIT * 3 {
            break None;
        }
        let call = raw.next;
        raw.next += 1;
        let frame = Frame {
            v: frame::PROTOCOL_V,
            seq: raw.out.next_seq(),
            call,
            kind: FrameKind::Call,
            body: FrameBody::map(vec![
                ("port".to_string(), Wire::Text("code-host".to_string())),
                ("method".to_string(), Wire::Text("drop".to_string())),
                ("handle".to_string(), Wire::Int(99)),
            ]),
        };
        raw.out
            .take(&frame, &mut raw.calls)
            .expect("the law keeps the profile");
        raw.calls.close(call);
        if raw.stream.write_all(&frame::encode(&frame)).is_err() {
            break Some(start.elapsed());
        }
        let mut byte = [0u8; 1];
        match raw.stream.read(&mut byte) {
            Ok(0) => break Some(start.elapsed()),
            Ok(_) => panic!("nothing is sent before the credit"),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break Some(start.elapsed()),
        }
    };
    let closed = closed.expect("the host closes a stream whose credit never comes");
    assert!(
        closed < ANSWER_WAIT + Duration::from_secs(2),
        "closed {closed:?} after the wait began, past one wait"
    );
}

#[test]
fn a_drop_is_never_a_write_and_asks_no_pin() {
    let (w, ticket, _, _) = pin_world(World::same_item());
    let fake = Arc::new(FakeSite::new(&w));
    let served = Served::start(&dir(), fake.clone()).expect("the sockets bind");
    let site = operator::site_at(served.dir(), Socket::Dispatch, Ok(Some(w.project_id())));
    let asked = || code_host_calls(site.as_ref(), Pool::Calls);
    let start = site.meter();
    drop(site.ticket_writes(&full(), C).expect("a write handle"));
    drop(site.code_host_writes(&full(), C).expect("a write handle"));
    assert_eq!(asked(), 0, "a drop asks no pin");
    assert_eq!(writes_sent(site.as_ref()), 0, "a drop is no write");
    assert_eq!(site.meter(), start, "a drop spends nothing");
    // A confirmation dies with its handle: a new handle asks again.
    let mark = Mark::Act(Act::Pause);
    let mut t = site.ticket_writes(&full(), C).expect("a write handle");
    t.mark(&ticket, &mark).expect("a mark");
    assert_eq!(asked(), 1);
    let before = site.meter();
    drop(t);
    assert_eq!(
        site.meter(),
        before,
        "the drop of a confirmed handle spends nothing"
    );
    let mut t = site.ticket_writes(&full(), C).expect("a write handle");
    t.unmark(&ticket, &mark).expect("an unmark");
    assert_eq!(asked(), 2, "the new handle asked again");
    // The question's own handle went with the one that held it: the
    // bound still has room for all but what is held now.
    let (handles, _) = fill(site.as_ref());
    assert_eq!(handles.len(), 32 - 2, "the write handle and its question");
}

#[test]
fn a_drop_of_a_handle_of_an_earlier_link_never_reaches_the_new_one() {
    // The site gives an idle connection up; a handle opened on the next
    // one may carry the same number. Dropping the handle of the old
    // connection sends nothing, so the new handle still answers.
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let (_served, site) = served(&w, Socket::Dispatch);
    let old = site
        .tickets(&full(), C)
        .expect("a handle on the first link");
    std::thread::sleep(tehas_adapter_api::caller::QUIET * 3 + Duration::from_secs(1));
    let mut new = site.tickets(&full(), C).expect("a handle on the new link");
    drop(old);
    new.count(&Filter::default())
        .expect("the new link's handle still answers");
}

#[test]
fn a_handle_answers_at_once_after_an_idle_gap() {
    // The site gives a connection idle past its own limit up, but a
    // handle that survives the gap is opened again on the fresh one:
    // its first call after the gap answers, refused for no number the
    // old connection knew (tehas-factory #3325). The window is the
    // site's own: three of the quiet limits is where the site gives the
    // connection up, four is where the host closes silence, so the site
    // is first.
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let (_served, site) = served(&w, Socket::Dispatch);
    let mut h = site.tickets(&full(), C).expect("a handle");
    h.count(&Filter::default())
        .expect("a call on the live connection");
    std::thread::sleep(tehas_adapter_api::caller::QUIET * 3 + Duration::from_secs(1));
    h.count(&Filter::default())
        .expect("the first call after the gap is answered, not refused");
}

#[test]
fn a_directory_others_may_write_to_or_a_link_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o770, 0o757, 0o777] {
        let at = dir();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        let got = tehas_adapter_api::sockets::bind(&at);
        assert!(got.is_err(), "{mode:o} must be refused");
        assert!(
            std::fs::read_dir(&at).unwrap().next().is_none(),
            "{mode:o}: nothing is made in it"
        );
        let _ = std::fs::remove_dir_all(&at);
    }
    let real = dir();
    let link = real.with_extension("l");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(
        tehas_adapter_api::sockets::bind(&link).is_err(),
        "a link is not followed"
    );
    assert!(std::fs::read_dir(&real).unwrap().next().is_none());
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_dir_all(&real);
}

// The links a board call carries (10.2, tehas-app/tehas-factory#4494).

/// What the board's `open` answers where the probe leaves the board to
/// the host.
const LEFT: Outcome = Outcome::Refused(Refusal::Unsupported);

/// The most rows of links one call carries, as the socket bounds them.
const MAX_LINKS: usize = 2048;

fn bp(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

/// A book of the caller's that gives `book` at every call.
struct Gives(Book);

impl LinkBook for Gives {
    fn book(&self) -> Result<Book, String> {
        Ok(self.0.clone())
    }
}

/// The probe compiles once per process: ask for it on the law's own
/// thread, never inside a connection's make, where the realm question
/// waits only the quiet limit (tehas-app/tehas-factory#4796).
fn probe_built() {
    let _ = probe::probe(probe::Kind::Forward);
}

/// `w` served by the probe whose `board.open` leaves the board to the
/// host, one adapter for each connection, its links the desk's: the links
/// the call in flight carried. The caller's site sends `book`.
fn left_to_the_host(w: &World, book: Book) -> (Served, AdapterSite) {
    probe_built();
    let world = w.clone();
    let served = Served::start_with(&dir(), move |desk| {
        Arc::new(probe::linked(
            FakeSite::new(&world),
            probe::Lie::Board(LEFT),
            desk.links(),
        ))
    })
    .expect("the sockets bind");
    let site = AdapterSite::connect_linked(
        served.dir(),
        Socket::Dispatch,
        Ok(None),
        None,
        Arc::new(Gives(book)),
    )
    .expect("the site connects");
    (served, site)
}

/// A split setup whose numbers lie: ticket PROJ-7 is linked to blueprint
/// 12, ticket #12 is there with no link, and an open change closes
/// blueprint 12. Joined by number, #12 would be blueprint 12's ticket.
fn numbers_that_lie() -> World {
    let w = World::split()
        .ticket(7, |t| t.title("the linked ticket"))
        .ticket(12, |t| t.title("a ticket of the same number"));
    assert!(w.move_ticket(&w.key(12), TicketKey::Number(n(12))));
    w.blueprint(12, |b| b.title("the plan").body("Do it."))
        .change(501, "work", |c| c.title("the work").closes(12))
        .link(7, 12)
}

fn n(x: u64) -> std::num::NonZeroU64 {
    std::num::NonZeroU64::new(x).unwrap()
}

fn closing() -> ChangeAsk {
    ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: true,
        siblings: None,
        activity: None,
    }
}

fn blueprint_nos(item: &Got<WorkItem>) -> Vec<u64> {
    item.as_ref()
        .expect("the item reads")
        .blueprints
        .iter()
        .map(|b| b.no.get())
        .collect()
}

#[test]
fn a_board_left_to_the_host_joins_a_ticket_and_its_blueprint_through_the_callers_links_not_by_number(
) {
    let w = numbers_that_lie();
    let linked = w.key(7);
    let same_number = TicketKey::Number(n(12));
    let book = Book::Rows(vec![(linked.clone(), bp(12))]);
    let (_served, site) = left_to_the_host(&w, book);
    let mut h = site.board(&full(), C).expect("the board opens");
    let ask = BoardAsk::new(Depth::All);
    let item = h.work_item(&linked, &ask);
    assert_eq!(blueprint_nos(&item), vec![12], "the linked ticket's plan");
    let other = h.work_item(&same_number, &ask);
    assert_eq!(
        blueprint_nos(&other),
        Vec::<u64>::new(),
        "a ticket that shares the number has no plan"
    );
    let work = h.open_work(&ask, b(50)).expect("the open work reads");
    let mut seen = 0;
    for (key, got) in work.items.items() {
        let want: Vec<u64> = if *key == linked { vec![12] } else { vec![] };
        assert_eq!(blueprint_nos(got), want, "{key:?} in the open work");
        seen += 1;
    }
    assert_eq!(seen, 2, "both open tickets");
    let changes = h.open_changes(&closing(), b(50)).expect("the changes read");
    let [change] = changes.items() else {
        panic!("one open change: {changes:?}");
    };
    let [(plan, ticket)] = change.closing.as_slice() else {
        panic!("the change closes one plan: {:?}", change.closing);
    };
    assert_eq!(plan.no, bp(12));
    assert_eq!(
        ticket.as_ref().map(|d| d.key.clone()),
        Some(linked),
        "the plan's ticket is the linked one, never the ticket of its number"
    );
}

/// Every ticket the fake's own board answers with must carry its author's
/// standing: the world gives every ticket an author, so the fill is there
/// to cross. The whole comparisons beside these assertions then hold each
/// crossed shape to the fake's own answer entire, standing and all.
fn filled_item(i: &tehas_ports::Got<tehas_ports::WorkItem>, what: &str) {
    assert!(
        i.as_ref()
            .map_or(true, |i| i.ticket.digest.author_relation.is_some()),
        "{what}: the fake answered a ticket with no standing"
    );
}

/// Every ticket of the open work answers with its standing filled.
fn filled_open(o: &tehas_ports::Got<tehas_ports::OpenWork>) {
    if let Ok(o) = o {
        for (k, i) in o.items.items() {
            filled_item(i, &format!("open work {k:?}"));
        }
    }
}

#[test]
fn a_board_left_to_the_host_on_a_same_item_setup_answers_as_before() {
    let w = World::same_item();
    let at = w.now();
    let w = w
        .ticket(1, |t| t.title("open").events(2, at))
        .ticket(2, |t| t.title("closed").closed(CloseReason::Done))
        .blueprint(1, |b| b.title("open").body("Do it."))
        .change(50, "work", |c| c.title("the work").closes(1));
    let direct = FakeSite::new(&w);
    let mut want = direct.board(&full(), C).unwrap();
    let (_served, site) = left_to_the_host(&w, Book::SameItem);
    let mut h = site.board(&full(), C).expect("the board opens");
    let ask = BoardAsk::new(Depth::All);
    let item = h.work_item(&w.key(1), &ask);
    assert_eq!(blueprint_nos(&item), vec![1], "one item, its own plan");
    let want_item = want.work_item(&w.key(1), &ask);
    filled_item(&want_item, "the same item");
    assert!(item == want_item);
    let want_work = want.open_work(&ask, b(50));
    filled_open(&want_work);
    assert!(h.open_work(&ask, b(50)) == want_work);
    let got = h.open_changes(&closing(), b(50));
    assert!(got == want.open_changes(&closing(), b(50)), "{got:?}");
    assert_eq!(
        got.unwrap().items()[0].closing[0]
            .1
            .as_ref()
            .map(|d| d.key.clone()),
        Some(w.key(1))
    );
}

/// A raw connection to `served`'s dispatch socket, as a caller that
/// writes its own frames.
fn raw(served: &Served) -> Connection {
    Connection::connect(served.dir(), Socket::Dispatch).expect("the laws may connect")
}

/// One call on `conn` with `entries`, the host's end back.
fn call(conn: &mut Connection, method: &str, entries: Vec<(&str, Wire)>) -> End {
    let entries = entries
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    conn.call(Port::Board, method, entries, None, None, &mut |_| None)
        .expect("the call is answered")
}

/// The entries of a board `open` as the caller's site writes them, and
/// `links`.
fn open_with(links: Option<Wire>) -> Vec<(&'static str, Wire)> {
    let mut entries = vec![
        ("by", encode(&full()).unwrap()),
        ("caller", Wire::Text(C.as_str().to_string())),
    ];
    entries.extend(links.map(|l| ("links", l)));
    entries
}

fn row(ticket: Wire, blueprint: i64) -> Wire {
    Wire::Map(vec![
        ("ticket".to_string(), ticket),
        ("blueprint".to_string(), Wire::Int(blueprint)),
    ])
}

fn key_item(key: &TicketKey) -> Wire {
    encode(key).unwrap()
}

#[test]
fn links_that_do_not_read_refuse_the_board_call_before_anything_runs() {
    let w = numbers_that_lie();
    let (served, _site) = left_to_the_host(&w, Book::SameItem);
    let mut conn = raw(&served);
    let k7 = key_item(&w.key(7));
    let many = (1..=MAX_LINKS as i64 + 1)
        .map(|n| {
            row(
                key_item(&TicketKey::Number(
                    std::num::NonZeroU64::new(n as u64).unwrap(),
                )),
                n,
            )
        })
        .collect();
    let bad = [
        ("a number", Wire::Int(1)),
        ("another word", Wire::Text("split".to_string())),
        ("a row that is no map", Wire::List(vec![Wire::Int(12)])),
        (
            "a ticket that is no key",
            Wire::List(vec![row(Wire::Text("PROJ-7".to_string()), 12)]),
        ),
        (
            "an empty key",
            Wire::List(vec![row(
                Wire::Map(vec![("Key".to_string(), Wire::Text(String::new()))]),
                12,
            )]),
        ),
        ("blueprint 0", Wire::List(vec![row(k7.clone(), 0)])),
        (
            "a blueprint below 0",
            Wire::List(vec![row(k7.clone(), -12)]),
        ),
        (
            "no blueprint",
            Wire::List(vec![Wire::Map(vec![("ticket".to_string(), k7.clone())])]),
        ),
        (
            "a blueprint linked twice",
            Wire::List(vec![
                row(k7.clone(), 12),
                row(key_item(&TicketKey::Number(n(12))), 12),
            ]),
        ),
        ("past the bound", Wire::List(many)),
    ];
    for (what, links) in bad {
        let end = call(&mut conn, "open", open_with(Some(links)));
        assert!(
            matches!(end, End::Outcome(Outcome::Refused(Refusal::Invalid), _)),
            "{what}: {end:?}"
        );
    }
    // Nothing ran: no handle was made for any of them, so the first one
    // made on the connection is the first number.
    let end = call(
        &mut conn,
        "open",
        open_with(Some(Wire::Text("same-item".to_string()))),
    );
    assert!(matches!(end, End::Answer(Wire::Int(0))), "{end:?}");
    // Rows at the bound read.
    let rows = (1..=MAX_LINKS as i64)
        .map(|n| {
            row(
                key_item(&TicketKey::Number(
                    std::num::NonZeroU64::new(n as u64).unwrap(),
                )),
                n,
            )
        })
        .collect();
    let end = call(&mut conn, "open", open_with(Some(Wire::List(rows))));
    assert!(matches!(end, End::Answer(Wire::Int(1))), "{end:?}");
}

#[test]
fn links_are_the_calls_alone_over_the_socket() {
    let w = numbers_that_lie();
    let linked = w.key(7);
    let (served, _site) = left_to_the_host(&w, Book::SameItem);
    let mut conn = raw(&served);
    let rows = Wire::List(vec![row(key_item(&linked), 12)]);
    let end = call(&mut conn, "open", open_with(Some(rows.clone())));
    assert!(matches!(end, End::Answer(Wire::Int(0))), "{end:?}");
    let ask = BoardAsk::new(Depth::All);
    let work_item = |conn: &mut Connection, links: Option<Wire>| {
        let mut entries = vec![
            ("handle", Wire::Int(0)),
            ("args", encode(&(&linked, &ask)).unwrap()),
        ];
        entries.extend(links.map(|l| ("links", l)));
        match call(conn, "work-item", entries) {
            End::Answer(item) => decode::<Got<WorkItem>>(&item).expect("the answer reads"),
            End::Outcome(o, _) => Err(o),
        }
    };
    assert_eq!(
        blueprint_nos(&work_item(&mut conn, Some(rows.clone()))),
        vec![12]
    );
    // A later call that carries no links reads none of the earlier call's,
    // and none by number.
    assert_eq!(
        work_item(&mut conn, None).map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    // Without links the open work fails item by item, and the changes
    // that close a plan fail whole.
    let entries = vec![
        ("handle", Wire::Int(0)),
        ("args", encode(&(&ask, b(50))).unwrap()),
    ];
    let End::Answer(item) = call(&mut conn, "open-work", entries) else {
        panic!("the open work is answered");
    };
    let work: Got<OpenWork> = decode(&item).unwrap();
    let work = work.expect("the list itself reads");
    assert_eq!(work.items.items().len(), 2);
    for (key, got) in work.items.items() {
        assert_eq!(
            got.as_ref().map(|_| ()),
            Err(&Outcome::Unread(Unread::Inconsistent)),
            "{key:?}"
        );
    }
    let entries = vec![
        ("handle", Wire::Int(0)),
        ("args", encode(&(&closing(), b(50))).unwrap()),
    ];
    let End::Answer(item) = call(&mut conn, "open-changes", entries) else {
        panic!("the changes are answered");
    };
    let changes: Got<Whole<ChangeItem>> = decode(&item).unwrap();
    assert_eq!(
        changes.map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    // The rows again: the call that carries them reads them.
    let entries = vec![
        ("handle", Wire::Int(0)),
        ("args", encode(&(&closing(), b(50))).unwrap()),
        ("links", rows),
    ];
    let End::Answer(item) = call(&mut conn, "open-changes", entries) else {
        panic!("the changes are answered");
    };
    let changes: Got<Whole<ChangeItem>> = decode(&item).unwrap();
    assert_eq!(changes.expect("they read").items()[0].closing.len(), 1);
}

/// The open work asked by marks over the socket is the open tickets that
/// carry them and no others. The component asks its site through the gate
/// of the call (`Lie::Gated`), so a held ask is refused: one by a blocker
/// still is.
#[test]
fn the_open_work_by_marks_is_answered_over_the_socket() {
    probe_built();
    let running = || Mark::State(State::Running);
    let w = World::same_item()
        .ticket(1, |t| t.title("an epic").mark(Mark::Epic))
        .ticket(2, |t| t.title("running").mark(running()))
        .ticket(3, |t| t.title("both").mark(Mark::Epic).mark(running()))
        .ticket(4, |t| t.title("neither"))
        .ticket(5, |t| {
            t.title("a closed epic")
                .mark(Mark::Epic)
                .closed(CloseReason::Done)
        });
    let world = w.clone();
    let served = Served::start_with(&dir(), move |_| {
        Arc::new(probe::adapter(FakeSite::new(&world), probe::Lie::Gated))
    })
    .expect("the sockets bind");
    let site =
        AdapterSite::connect(served.dir(), Socket::Dispatch, Ok(None)).expect("the site connects");
    let mut h = site.board(&full(), C).expect("the board opens");
    let mut keys = |filter: Filter| {
        let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
        ask.filter = filter;
        h.open_work(&ask, b(50)).map(|o| {
            let items = o.items.into_items().into_iter();
            items
                .map(|(key, item)| item.map(|_| key).expect("each ticket reads"))
                .collect::<Vec<_>>()
        })
    };
    let carrying = |marks| Filter {
        carrying: marks,
        ..Filter::default()
    };
    assert_eq!(
        keys(carrying(vec![Mark::Epic])),
        Ok(vec![w.key(1), w.key(3)]),
        "the open tickets that carry the mark"
    );
    assert_eq!(
        keys(carrying(vec![Mark::Epic, running()])),
        Ok(vec![w.key(3)]),
        "the one that carries every mark"
    );
    assert_eq!(
        keys(Filter {
            carrying_any: vec![Mark::Epic, running()],
            ..Filter::default()
        }),
        Ok(vec![w.key(1), w.key(2), w.key(3)]),
        "those that carry any of the marks"
    );
    assert_eq!(
        keys(Filter {
            blocker: Some(w.key(1)),
            ..carrying(vec![Mark::Epic])
        }),
        Err(Outcome::Refused(Refusal::Invalid)),
        "no word carries a blocker, beside a mark or alone"
    );
}

/// The recent tickets and the count asked over the socket by a state and a
/// mark are answered, narrowed by both. The component asks its site
/// through the gate of the call (`Lie::Gated`), so a held ask is refused:
/// one by a blocker, a part or a mention, which the plugin passes over.
#[test]
fn the_searches_are_answered_by_what_the_plugin_narrows_over_the_socket() {
    probe_built();
    let w = World::same_item()
        .ticket(1, |t| t.title("an epic").mark(Mark::Epic))
        .ticket(2, |t| t.title("no epic"))
        .ticket(3, |t| {
            t.title("a closed epic")
                .mark(Mark::Epic)
                .closed(CloseReason::Done)
        });
    let world = w.clone();
    let served = Served::start_with(&dir(), move |_| {
        Arc::new(probe::adapter(FakeSite::new(&world), probe::Lie::Gated))
    })
    .expect("the sockets bind");
    let site =
        AdapterSite::connect(served.dir(), Socket::Dispatch, Ok(None)).expect("the site connects");
    let mut h = site.tickets(&full(), C).expect("the tickets open");
    let mut asked = |filter: &Filter| {
        let first = std::num::NonZeroU32::new(10).expect("a first");
        let recent = h.recent(filter, first).map(|took| {
            let items = took.items.into_iter();
            items.map(|t| t.key).collect::<Vec<_>>()
        });
        (recent, h.count(filter))
    };
    let open_epics = Filter {
        open: Some(true),
        carrying: vec![Mark::Epic],
        ..Filter::default()
    };
    assert_eq!(
        asked(&open_epics),
        (Ok(vec![w.key(1)]), Ok(1)),
        "the open ticket that carries the mark"
    );
    let held = [
        Filter {
            blocker: Some(w.key(1)),
            ..Filter::default()
        },
        Filter {
            part: Some(w.key(1)),
            ..Filter::default()
        },
        Filter {
            mention: Some(w.key(1)),
            ..open_epics
        },
    ];
    for filter in held {
        let refused = Outcome::Refused(Refusal::Invalid);
        assert_eq!(
            asked(&filter),
            (Err(refused.clone()), Err(refused)),
            "{filter:?} is held"
        );
    }
}

/// `w` served by the probe, one adapter for each connection, each handle's
/// bot id the desk's: the one the open in flight carried.
fn bot_on_the_desk(w: &World) -> Served {
    probe_built();
    let world = w.clone();
    Served::start_with(&dir(), move |desk| {
        let gives = probe::HostGives {
            bot: desk.bot(),
            ..probe::HostGives::new(desk.links())
        };
        let made = probe::made_linked(
            FakeSite::new(&world),
            probe::Lie::None,
            Arc::default(),
            probe::MEMORY,
            probe::Kind::Forward,
            gives,
        );
        Arc::new(made.expect("the probe answers the world"))
    })
    .expect("the sockets bind")
}

/// The kind of the author of ticket 1, read over a site that names `bot`.
fn author_kind(served: &Served, w: &World, bot: Option<u64>) -> AccountKind {
    let site = AdapterSite::connect_as(served.dir(), Socket::Dispatch, Ok(None), bot, None)
        .expect("the site connects");
    let mut h = site.tickets(&full(), C).expect("the tickets open");
    let ticket = h.ticket(&w.key(1), Depth::All, None).expect("it reads");
    ticket.digest.author.expect("the factory wrote it").kind
}

/// The bot id rides the open: a caller that names the factory's id reads
/// its account as ours, one that names none or another id reads a bot.
#[test]
fn the_bot_id_rides_the_open_frame() {
    let w = World::same_item().ticket(1, |t| t.title("ours"));
    let served = bot_on_the_desk(&w);
    let factory = tehas_ports::fake::FACTORY_ID;
    assert_eq!(author_kind(&served, &w, Some(factory)), AccountKind::Ours);
    assert_eq!(author_kind(&served, &w, None), AccountKind::Bot);
    assert_eq!(
        author_kind(&served, &w, Some(0)),
        AccountKind::Bot,
        "0 names none"
    );
    assert_eq!(
        author_kind(&served, &w, Some(factory + 1)),
        AccountKind::Bot
    );
}

/// A component that traps in its own names-in and page is an error at the
/// far client, never an empty answer: the reading keeps a trap apart from
/// a site that named nothing. The stub component traps in every site
/// method but `realms` and the handle makers.
#[test]
fn a_component_that_traps_in_its_readings_fails_the_far_client() {
    let w = World::same_item().ticket(1, |t| t.title("a ticket"));
    let adapter = probe::stub_realms(FakeSite::new(&w));
    let served = Served::start(&dir(), Arc::new(adapter)).expect("the sockets bind");
    let given = served.dir().display().to_string();
    let site = operator::site_with(
        &|name| (name == SOCK_DIR).then(|| given.clone()),
        Socket::Dispatch,
        Ok(None),
    );
    let trapped = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    assert_eq!(site.read_names("read ticket 1 here"), Err(trapped.clone()));
    assert_eq!(site.read_page(&SitePage::Project), Err(trapped));
}

/// The reads the world's minor 3.1.0 added to the tickets, the board, the
/// blueprints and the code host answer over the socket as the site does.
/// What a handle does not tell is the site's own word, not the host's
/// default for one that does not say.
#[test]
fn the_new_reads_are_answered_over_the_socket() {
    let w = World::same_item()
        .ticket(1, |t| t.title("the parent"))
        .ticket(2, |t| t.title("a part"))
        .project_label("won't fix")
        .project_label("")
        .untold_ours(&[Untold::Closes]);
    w.link_part(&w.key(1), &w.key(2), tehas_ports::fake::OPERATOR);
    let direct = FakeSite::new(&w);
    let served = Served::temp(Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let site = AdapterSite::connect(served.dir(), Socket::Dispatch, Ok(None)).expect("it connects");
    let keys = [w.key(2), w.key(77), w.key(1)];
    let mut far = site.tickets(&full(), C).expect("the tickets open");
    let mut near = direct.tickets(&full(), C).unwrap();
    let parts = far.parts_since(&keys);
    assert_eq!(parts, near.parts_since(&keys));
    assert!(matches!(&parts[0].1, Ok(p) if p.since.is_some() && p.by.is_some()));
    let labels = far.label_names(ALL_MAX);
    assert_eq!(labels, near.label_names(ALL_MAX));
    assert_eq!(labels.expect("the labels read").left_out.len(), 1);
    let ask = BoardAsk::new(Depth::All);
    let items = site
        .board(&full(), C)
        .expect("the board opens")
        .work_items(&keys, &ask);
    let mut near = direct.board(&full(), C).unwrap();
    assert!(items == near.work_items(&keys, &ask));
    assert!(items[0].1.is_ok());
    let b = site.blueprints(&full(), C).expect("the blueprints open");
    let c = site.code_host(&full(), C).expect("the code host opens");
    assert_eq!(b.untold(), [Untold::Closes]);
    assert_eq!(c.untold(), [Untold::Closes]);
}

/// `untold` over the socket, of a component that names one thing twice, and
/// of one that answers a row more than there are names: all counts as
/// untold, and the factory's own read is refused. Each name once is passed
/// on as it is.
#[test]
fn an_untold_that_breaks_its_rule_is_malformed_over_the_socket() {
    use Untold::{Closes, TextEdits, Unknown};
    probe_built();
    let no = tehas_ports::BlueprintNo::new(1).unwrap();
    let all = [TextEdits, Closes, Unknown];
    let malformed = Outcome::Unread(Unread::Malformed);
    let refused = Outcome::Refused(Refusal::Unsupported);
    let cases: [(&[Untold], Vec<Untold>, Outcome); 3] = [
        (&[Closes, Closes], Untold::unsaid(), malformed.clone()),
        (
            &[TextEdits, Closes, Unknown, TextEdits],
            Untold::unsaid(),
            malformed,
        ),
        (&all, all.to_vec(), refused),
    ];
    for (rows, said, end) in cases {
        let world = World::same_item().untold_ours(rows);
        let served = Served::start_with(&dir(), move |desk| {
            let made = probe::made_linked(
                FakeSite::new(&world),
                probe::Lie::None,
                Arc::default(),
                probe::MEMORY,
                probe::Kind::Forward,
                probe::HostGives::new(desk.links()),
            );
            Arc::new(made.expect("the component instantiates under this host"))
        })
        .expect("the sockets bind");
        let site =
            AdapterSite::connect(served.dir(), Socket::Dispatch, Ok(None)).expect("it connects");
        let mut b = site.blueprints(&full(), C).expect("the blueprints open");
        assert_eq!(b.untold(), said, "{rows:?}");
        let read = b.blueprint(no, Depth::Cut { notes: 0 });
        assert_eq!(read, Err(end), "{rows:?}");
    }
}

/// A process of many tests would keep the threads and the files of each host
/// it served, past the limits of a container.
#[test]
fn a_dropped_host_leaves_no_socket_open_and_no_thread_that_accepts() {
    let at = dir();
    let fake = Arc::new(FakeSite::new(&World::same_item()));
    let served = Served::start(&at, fake.clone()).expect("the sockets bind");
    assert!(Arc::strong_count(&fake) > 1, "the threads hold the site");
    drop(served);
    let begun = std::time::Instant::now();
    while Arc::strong_count(&fake) > 1 {
        assert!(begun.elapsed().as_secs() < 20, "a thread still accepts");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!at.exists());
}
