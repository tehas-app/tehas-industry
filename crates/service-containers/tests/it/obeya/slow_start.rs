//! `annex apply` of an annex that does not answer in the time the run waits.
//! The annex's program is a process of the test's own and its port one on
//! this machine's loopback, asked by the apply's own `curl`, which here asks
//! once and never again. Nothing sleeps: what happens meanwhile happens when
//! the run comes to a line the test names.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use provision::{Ended, GuestPath, Ran, Target};

use super::*;

const UNSANDBOXED: &str = "Name:\ttehas-obeya\nNoNewPrivs:\t0\nCapEff:\t0000000000000000\n\
                           CapBnd:\t0000000000000000\n";
/// A part of the line that waits for the answer.
const WAIT: &str = "sh -c test \"$(curl";
/// Where the annex is asked, as the settings have it.
const ASKED: &str = "http://192.0.2.252:8493/";
const SITE: &str = "http://obeya.tehas {";
const DROPS: &str = "find /etc/tehas-obeya/secrets";
const SEE: &str = "To see whether it answers, run curl -sS -m 5 -o /dev/null -w '%{http_code}\\n' \
                   http://192.0.2.252:8493/ on this host: any number but 000 is an answer";

fn starting() -> String {
    format!(
        "this command waits no longer for Obeya, which is still starting. People see no Obeya \
         yet; it opens by itself as soon as it answers. Do not run this again meanwhile: that \
         starts Obeya from the beginning. {SEE}"
    )
}

fn also(problems: &str) -> String {
    format!(
        "{problems}. And Obeya is still starting, so people see no Obeya yet. Do what is said \
         above, but run this again only once Obeya answers. {SEE}"
    )
}

/// The program that reaches a container is its adapter's to name: [`Slow::fails`]
/// puts `<program>` in its place.
const ENDED: &str = "Obeya ended before it answered. People have no Obeya now. Look at its log \
                     with sudo <program> exec obeya -- journalctl -u tehas-obeya.service, then run \
                     this again";

fn ended_off() -> String {
    ENDED.replace(
        "before it answered.",
        "before it answered, so it is turned off and does not start at boot.",
    )
}

/// What happens when the run comes to a line.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    /// The program ends, and systemd waits before it starts it again.
    Ends,
    /// The program ends and systemd has started it again.
    StartsAnew,
    /// The same, and the new process has the old one's number.
    StartsAnewWithItsNumber,
    /// The container says nothing of its unit any more.
    SaysNothing,
    /// The workshop's container is stopped.
    WorkshopStops,
}

/// The annex's unit, as systemd in its container has it.
struct Unit {
    child: Option<Child>,
    restarts: u32,
    status: &'static str,
    says: bool,
    workshop: bool,
    then: Vec<(&'static str, Then)>,
}

impl Unit {
    /// A process that stays until it is ended or the test is.
    fn begin(&mut self) {
        self.end();
        let mut cat = Command::new("cat");
        let cat = cat.stdin(Stdio::piped()).stdout(Stdio::null());
        self.child = Some(cat.spawn().unwrap());
    }

    fn end(&mut self) {
        if let Some(mut child) = self.child.take() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// What happens at `line`, before it is answered.
    fn comes_to(&mut self, line: &str) {
        let now = |(part, _): &(&str, Then)| line.contains(part);
        let Some(at) = self.then.iter().position(now) else {
            return;
        };
        match self.then.remove(at).1 {
            Then::Ends => self.end(),
            Then::StartsAnew => {
                self.begin();
                self.restarts += 1;
            }
            Then::StartsAnewWithItsNumber => self.restarts += 1,
            Then::SaysNothing => self.says = false,
            Then::WorkshopStops => self.workshop = false,
        }
    }

    /// What the container answers `line` with, where it is about the unit.
    fn answers(&mut self, line: &str) -> Option<(i32, String)> {
        self.comes_to(line);
        if line.starts_with("exec workshop:") && !self.workshop {
            return Some((1, String::new()));
        }
        let of = line.strip_prefix("exec obeya: ")?;
        if of == "systemctl restart tehas-obeya.service" {
            self.begin();
            // What the program does at once, before anything is asked of it.
            self.comes_to("begun");
            return Some((0, String::new()));
        }
        if of == "systemctl disable --now tehas-obeya.service" {
            self.end();
            return Some((0, String::new()));
        }
        if of == "systemctl show -p MainPID -p NRestarts tehas-obeya.service" {
            let said = format!("MainPID={}\nNRestarts={}\n", self.pid(), self.restarts);
            return Some(if self.says {
                (0, said)
            } else {
                (1, String::new())
            });
        }
        if of == format!("sh -c {}", SPEC.status_sh) {
            return Some(match self.pid() {
                0 => (1, String::new()),
                _ => (0, self.status.to_owned()),
            });
        }
        None
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        self.end();
    }
}

/// A host with names whose annex is a program of the test's own.
struct Slow {
    f: Fake,
    w: World,
    unit: Arc<Mutex<Unit>>,
    /// Where the annex answers, once it does.
    port: SocketAddrV4,
}

/// The room's files of the release `version`, each release with bytes of its
/// own.
fn release_of(version: &str) -> Vec<u8> {
    plugin_tarball(&room_files(ANNEX, version))
}

fn slow_host(then: &[(&'static str, Then)]) -> Slow {
    let key = TestKey::new();
    let w = world();
    with_names(&w, "tehas");
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    slow_on(w, &key, TAG, VERSION, then)
}

/// A host on which the release `tag` of `version` does not answer in time.
fn slow_on(
    w: World,
    key: &TestKey,
    tag: &str,
    version: &str,
    then: &[(&'static str, Then)],
) -> Slow {
    let f = fake();
    fresh_made_at(&f, tag, key, &release_of(version));
    let unit = Arc::new(Mutex::new(Unit {
        child: None,
        restarts: 0,
        status: SANDBOXED,
        says: true,
        workshop: true,
        then: then.to_vec(),
    }));
    let of = Arc::clone(&unit);
    f.port().guest(move |t, run, _, _| {
        let line = common::fake::exec_text(t, run);
        let mut unit = of.lock().unwrap_or_else(PoisonError::into_inner);
        let (status, out) = unit.answers(&line)?;
        Some(Ran {
            ended: Ended::Exit(status),
            stdout: out.into_bytes(),
            said: String::new(),
        })
    });
    // An address of this test's alone, so no other test takes the port
    // between its choice and its use.
    let [_, _, a, b] = std::process::id().to_be_bytes();
    let own = Ipv4Addr::new(127, 77, a, b.max(1));
    let free = TcpListener::bind((own, 0)).unwrap();
    let port = SocketAddrV4::new(own, free.local_addr().unwrap().port());
    drop(free);
    let of = Arc::clone(&unit);
    f.host_runs(move |line| {
        let mut unit = of.lock().unwrap_or_else(PoisonError::into_inner);
        unit.comes_to(line);
        let script = line
            .strip_prefix("sh -c ")
            .filter(|_| line.starts_with(WAIT))?;
        assert!(
            script.contains(" --retry 0 ") && script.contains(ASKED),
            "{script}"
        );
        let script = script.replace(ASKED, &format!("http://{port}/"));
        let ran = Command::new("sh").args(["-c", &script]).output().unwrap();
        Some(ran.status.code().unwrap())
    });
    Slow { f, w, unit, port }
}

impl Slow {
    /// The apply, which asks the annex once.
    fn apply(&self) -> (Vec<String>, Result<(), Stop>) {
        clone_pulled(&self.f, &self.w);
        let mut said = Vec::new();
        let pair = AnnexPair {
            industry_version: INDUSTRY_VERSION,
            served_apis: SERVED,
            plugin_list: &[],
            answer_retries: 0,
        };
        let w = &self.w;
        let got = annex_create(
            &self.f,
            &w.l,
            &w.loaded(),
            &w.secrets,
            pair,
            SPEC,
            &mut |l| {
                said.push(l.to_owned());
            },
        );
        (said, got)
    }

    /// The last words of an apply that ends as failed.
    fn fails(&self) -> String {
        match self.apply() {
            (_, Err(Stop::Failed(e))) => match e.split_once(" with sudo ") {
                Some((before, line)) => {
                    let (program, after) = line.split_once(' ').unwrap();
                    assert!(!program.is_empty(), "{e}");
                    format!("{before} with sudo <program> {after}")
                }
                None => e,
            },
            other => panic!("not ended as failed: {other:?}"),
        }
    }

    fn caddyfile(&self) -> String {
        std::fs::read_to_string(self.w.l.root.join("etc/caddy/Caddyfile")).unwrap_or_default()
    }

    /// The set of the view that was pushed into the workshop, and swapped in.
    fn view(&self) -> Option<serde_json::Value> {
        let swapped = self.swap_at().is_some();
        let new = format!("{ANNEX_VIEWS}/.obeya.new/obeya/vouched.json");
        let pushed = self.f.port().pushed();
        let set = pushed
            .iter()
            .find(|(t, p, _)| {
                *t == Target::Service(Service::Workshop) && *p == GuestPath::new(&new).unwrap()
            })
            .map(|(_, _, bytes)| serde_json::from_slice(bytes).unwrap());
        assert_eq!(swapped, set.is_some(), "{:#?}", self.f.ran());
        set
    }

    fn swap_at(&self) -> Option<usize> {
        self.at(&format!("{ANNEX_VIEWS} obeya obeya{ANNEX_VIEW_SET}"))
    }

    fn at(&self, part: &str) -> Option<usize> {
        self.f.ran().iter().position(|l| l.contains(part))
    }

    /// Nothing hangs on a program that does not run: no view, no name, no
    /// secret taken away, and nothing recorded.
    fn nothing_went_on(&self, case: &str) {
        assert!(self.view().is_none(), "{case}");
        assert!(!self.caddyfile().contains(SITE), "{case}");
        assert_eq!(self.at(DROPS), None, "{case}");
        assert!(self.f.input_of("tehas-obeya.applied").is_none(), "{case}");
    }

    /// The status of an answer of the annex's port, as the last words say to
    /// ask for it.
    fn asked_by_hand(&self) -> String {
        let curl = SEE
            .split_once("run ")
            .and_then(|(_, after)| after.split_once(" on this host"))
            .unwrap()
            .0
            .replace(ASKED, &format!("http://{}/", self.port));
        let out = Command::new("sh").args(["-c", &curl]).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    }
}

/// An annex that answers after the wait: its names and its view are in when
/// the command ends, which says so and ends as failed, and then the room
/// answers with nothing more done to the host.
#[test]
fn an_annex_that_answers_late_has_its_names_and_its_view_already() {
    let s = slow_host(&[]);
    assert_eq!(s.fails(), starting());
    assert_eq!(s.view().expect("a view")["tag"], TAG);
    assert!(s.caddyfile().contains(SITE), "{}", s.caddyfile());
    let pulled = s.at("systemctl start industry-workshop-pull.service");
    assert!(s.at(WAIT) < s.at(DROPS) && s.at(DROPS) < s.swap_at());
    assert!(s.swap_at() < pulled, "{:#?}", s.f.ran());
    let lines = s.f.every_line().len();
    assert_eq!(s.asked_by_hand(), "000\n");

    let room = TcpListener::bind(s.port).unwrap();
    let answers = std::thread::spawn(move || {
        let (mut person, _) = room.accept().unwrap();
        let mut asked = [0; 1024];
        assert!(person.read(&mut asked).unwrap() > 0);
        let room = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        person.write_all(room).unwrap();
    });
    assert_eq!(s.asked_by_hand(), "200\n");
    answers.join().unwrap();
    assert_eq!(s.f.every_line().len(), lines);
}

/// An annex that never answers and stays running: the same, its unit is left
/// on, and nothing is recorded as applied, so the next apply starts it anew.
#[test]
fn an_annex_that_never_answers_is_started_anew_by_the_next_apply() {
    let s = slow_host(&[]);
    for _ in 0..2 {
        assert_eq!(s.fails(), starting());
        assert!(s.f.input_of("tehas-obeya.applied").is_none());
        assert_ne!(s.unit.lock().unwrap().pid(), 0);
    }
    assert!(s.view().is_some());
    let restarts = s.f.ran();
    let restarts = restarts
        .iter()
        .filter(|l| l.contains("systemctl restart tehas-obeya"));
    assert_eq!(restarts.count(), 2);
    assert_eq!(s.at("systemctl disable"), None);
}

/// The host keeps which key the annex was started with, by a sum of it: also
/// where it does not answer yet, and where its program ended, as no process is
/// left with another.
#[test]
fn the_host_keeps_which_key_an_annex_started_with() {
    let record = |s: &Slow| std::fs::read_to_string(s.w.l.root.join("etc/industry/obeya-key"));
    let s = slow_host(&[]);
    s.fails();
    let kept = record(&s).expect("it runs with its key");
    let key = settings::view::annex::ANNEX_OBEYA_KEY;
    let secrets = std::fs::read_to_string(s.w.secrets.join("industry.env")).unwrap();
    let key = settings::envfile::value_of(&secrets, key).unwrap();
    let sum = format!("{}\n", sha256_hex(format!("annex/{key}").as_bytes()));
    assert_eq!(kept, sum);
    let s = slow_host(&[("begun", Then::Ends)]);
    s.fails();
    let kept = std::fs::metadata(s.w.l.root.join("etc/industry/obeya-key")).unwrap();
    assert_eq!(kept.permissions().mode() & 0o777, 0o600);
    assert_eq!(record(&s).expect("it was started with its key"), sum);
}

/// Of the secrets, those the settings still name stay.
#[test]
fn a_slow_start_takes_away_only_the_secrets_the_settings_dropped() {
    let s = slow_host(&[]);
    s.fails();
    let ran = s.f.ran();
    let kept = "exec obeya: find /etc/tehas-obeya/secrets -mindepth 1 -maxdepth 1 \
                ! -name INDUSTRY_GATEWAY_KEY_MILLWRIGHT -delete";
    assert_eq!(ran[s.at(DROPS).unwrap()], kept);
}

/// A program that has ended gets nothing, whenever it did and whether systemd
/// has started it again since: another process is not the one that was
/// waited for.
#[test]
fn an_annex_that_ended_gets_no_view_and_no_names() {
    for then in [
        ("begun", Then::Ends),
        (WAIT, Then::Ends),
        (WAIT, Then::StartsAnew),
        (WAIT, Then::StartsAnewWithItsNumber),
    ] {
        let s = slow_host(&[then]);
        let case = format!("{then:?}");
        // With no process there is none under its sandbox, and the unit goes
        // off, as at any start that ends so.
        let off = then.1 == Then::Ends;
        let words = if off { ended_off() } else { ENDED.to_owned() };
        assert_eq!(s.fails(), words, "{case}");
        s.nothing_went_on(&case);
        let turned = s.at("systemctl disable --now tehas-obeya.service");
        assert_eq!(turned.is_some(), off, "{case}");
    }
}

/// The same is asked again before the names and before the view, and once
/// more before the last words.
#[test]
fn an_annex_that_ends_later_gets_nothing_from_there_on() {
    for again in [Then::Ends, Then::StartsAnew] {
        let s = slow_host(&[(DROPS, again)]);
        assert_eq!(s.fails(), ENDED, "{again:?}");
        assert!(!s.caddyfile().contains(SITE), "{again:?}");
        assert!(s.view().is_none(), "{again:?}");

        let s = slow_host(&[("caddy", again)]);
        assert_eq!(s.fails(), ENDED, "{again:?}");
        assert!(s.caddyfile().contains(SITE), "{again:?}");
        assert!(s.view().is_none(), "{again:?}");

        let s = slow_host(&[("industry-workshop-pull.service", again)]);
        assert_eq!(s.fails(), ENDED, "{again:?}");
        assert!(s.view().is_some(), "{again:?}");
    }
}

/// A container that does not say what became of the program is not taken for
/// one that runs it.
#[test]
fn an_annex_whose_container_says_nothing_gets_no_view() {
    for at in ["begun", WAIT] {
        let s = slow_host(&[(at, Then::SaysNothing)]);
        let words = ENDED.replace(
            "Obeya ended before it answered",
            "Obeya did not answer, and its container does not say whether it still runs",
        );
        assert_eq!(s.fails(), words, "{at}");
        s.nothing_went_on(at);
    }
}

/// A slow program outside its sandbox is stopped, as one that answers is.
#[test]
fn a_slow_annex_outside_its_sandbox_gets_no_view() {
    let s = slow_host(&[]);
    s.unit.lock().unwrap().status = UNSANDBOXED;
    assert_eq!(s.fails(), SPEC.no_sandbox_words);
    s.nothing_went_on("no sandbox");
    assert_eq!(s.unit.lock().unwrap().pid(), 0);
}

/// The workshop stopped while the annex starts slowly: both are said, and
/// nothing is pushed.
#[test]
fn a_workshop_that_stops_during_a_slow_start_is_named() {
    let s = slow_host(&[(WAIT, Then::WorkshopStops)]);
    let e = s.fails();
    let first = "the workshop is not running, so Obeya's view copy is not in it: start the \
                 workshop, then run this again; the workshop could not be asked which factories \
                 it serves Obeya for (";
    assert!(e.starts_with(first), "{e}");
    assert!(
        e.ends_with(&also("so whether Obeya is in their menus is not known")),
        "{e}"
    );
    assert!(s.view().is_none());
}

/// What else is wrong is said with a slow start: a clone that pins another
/// tag, and a push that fails.
#[test]
fn what_else_is_wrong_is_said_with_a_slow_start() {
    let s = slow_host(&[]);
    clone_pins(&s.f, &s.w, "v1.0.0");
    let other = format!(
        "the workshop's settings clone pins v1.0.0, not {TAG}: its view site serves nothing \
         until it pins {TAG}"
    );
    assert_eq!(s.fails(), also(&other));

    let s = slow_host(&[]);
    s.f.fail("chown -R root:root -- ");
    let e = s.fails();
    assert!(e.starts_with("keep obeya's view copy root's: "), "{e}");
    assert!(e.ends_with(&also("")), "{e}");
}

/// A slow start on the way back to an earlier release: the view that goes in
/// is that release's, not the one of the release the host leaves.
#[test]
fn a_slow_start_on_the_way_back_has_the_earlier_releases_view() {
    let key = TestKey::new();
    let w = world();
    with_names(&w, "tehas");
    std::fs::write(w.repo.join("obeya-minisign.pub"), key.public_text()).unwrap();
    w.industry_toml(&format!("tag = \"{TAG}\""), "tag = \"v1.2.0\"");
    let later = fake();
    fresh_made_at(&later, "v1.2.0", &key, &release_of("1.2"));
    run(&later, &w).unwrap_or_else(|e| panic!("{e:?}"));

    w.industry_toml("tag = \"v1.2.0\"", "tag = \"v1.1.0\"");
    let s = slow_on(w, &key, "v1.1.0", "1.1", &[]);
    assert_eq!(s.fails(), starting());
    let set = s.view().expect("a view");
    assert_eq!(
        (&set["tag"], &set["annex_release"]),
        (&json!("v1.1.0"), &json!("1.1"))
    );
    let index = room_files(ANNEX, "1.1").pop().unwrap().1;
    assert_eq!(set["plugins"][0]["package_sha256"], sha256_hex(&index));
}
