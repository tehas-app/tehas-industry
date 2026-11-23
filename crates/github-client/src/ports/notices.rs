//! `Notices` as one fixed line on stderr per notice, in industry's words:
//! no supplier text, no account id, no token. A notice says once what
//! changed: the same notice is not said again in one program run until
//! something else was said of the same state. So an outage is said when it
//! starts and when it ends, however many handles and calls saw it, and a
//! new outage after a recovery is said again. A ledger that is down, a
//! token not dropped and a notice of a newer kind are said once a program.

use std::io::Write;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use tehas_ports::{Health, Holder, HostId, Notice, Notices, Passing, Pool, Whose};

/// What a program has said: the last line under each key.
#[derive(Debug, Default)]
pub(crate) struct Said(Vec<(Key, String)>);

/// What a line is said of. A change of state is keyed by the state it
/// changes; a notice about the ledger or the store by its kind alone.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Key {
    State(HostId, Whose),
    Once(HostId, &'static str),
}

/// The lines said by every sink of this program.
static PROGRAM: LazyLock<Arc<Mutex<Said>>> = LazyLock::new(Arc::default);

/// The sink: each notice's line, said once, to `out`.
pub(crate) struct StderrNotices {
    out: Mutex<Box<dyn Write + Send>>,
    said: Arc<Mutex<Said>>,
}

impl StderrNotices {
    /// The program's sink, to stderr. Every sink made this way shares what
    /// was said, so a notice is said once a program however many are made.
    pub(crate) fn program() -> StderrNotices {
        StderrNotices::to(Box::new(std::io::stderr()), PROGRAM.clone())
    }

    /// A sink that writes to `out` and keeps what it said in `said`.
    pub(crate) fn to(out: Box<dyn Write + Send>, said: Arc<Mutex<Said>>) -> StderrNotices {
        StderrNotices {
            out: Mutex::new(out),
            said,
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Notices for StderrNotices {
    fn notice(&self, n: Notice) {
        let (key, line) = say(&n);
        let mut said = lock(&self.said);
        match said.0.iter_mut().find(|(k, _)| *k == key) {
            Some((_, last)) if *last == line => return,
            Some((_, last)) => *last = line.clone(),
            None => said.0.push((key, line.clone())),
        }
        // Written while `said` is held, so two threads never both say it.
        // A sink that cannot write has nowhere else to say so.
        let _ = writeln!(lock(&self.out), "{line}");
    }
}

/// The key a notice is said under, and its line.
fn say(n: &Notice) -> (Key, String) {
    let host = name(&n.host);
    let state = || Key::State(n.host.clone(), n.whose.clone());
    let once = |kind| Key::Once(n.host.clone(), kind);
    let of = whose(&n.whose);
    let (key, what) = match n.what {
        Health::Unavailable(why) => (state(), format!("{of} is out: {}", passing(why))),
        Health::Spent { until, .. } => (
            state(),
            format!("{of} is spent until {}", clock(until.secs())),
        ),
        Health::SignedOut => (
            state(),
            format!("{of} is signed out: its credential is no longer good"),
        ),
        Health::Recovered => (state(), format!("{of} works again")),
        Health::LedgerDown => (
            once("ledger"),
            "the ledger cannot be read or written, so a change may be said twice".to_string(),
        ),
        Health::TokenNotDropped => (
            once("token"),
            "a refused token could not be dropped; another process may use it until it expires"
                .to_string(),
        ),
        _ => (
            once("unknown"),
            "a notice of a kind this copy does not know".to_string(),
        ),
    };
    (key, format!("github: {host}: {what}"))
}

/// The host as the adapter names it, with anything but plain printable
/// text as `?`, so a line stays one line.
fn name(host: &HostId) -> String {
    host.as_str()
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { '?' })
        .collect()
}

fn whose(w: &Whose) -> String {
    match w {
        Whose::Host => "the host".to_string(),
        Whose::Holder(h) => holder(h).to_string(),
        Whose::Pool(h, p) => format!("{}, {}", holder(h), pool(*p)),
    }
}

fn holder(h: &Holder) -> &'static str {
    match h {
        Holder::Ours(_) => "the factory's account",
        Holder::Person(_) => "a person's account",
        Holder::Anonymous(_) => "an anonymous caller",
    }
}

fn pool(p: Pool) -> &'static str {
    match p {
        Pool::Calls => "its calls",
        Pool::Priced => "its priced queries",
        Pool::Search => "its searches",
        Pool::Writes => "its writes",
        _ => "a budget this copy does not know",
    }
}

fn passing(why: Passing) -> &'static str {
    match why {
        Passing::Timeout => "calls time out",
        Passing::Unreachable => "it cannot be reached",
        Passing::Server => "it fails",
        Passing::Broken => "work it reports ended in error",
    }
}

/// A time as `HH:MM UTC`, as github-client's other hold lines say it.
fn clock(secs: i64) -> String {
    let day = secs.rem_euclid(86_400);
    format!("{:02}:{:02} UTC", day / 3600, (day % 3600) / 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports::{AccountId, At, HolderId, Realm, Word};

    /// A writer the test reads back.
    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Buffer {
        fn lines(&self) -> Vec<String> {
            String::from_utf8(lock(&self.0).clone())
                .unwrap()
                .lines()
                .map(str::to_string)
                .collect()
        }
    }

    fn sink() -> (StderrNotices, Buffer) {
        let out = Buffer::default();
        let s = StderrNotices::to(Box::new(out.clone()), Arc::default());
        (s, out)
    }

    fn host() -> HostId {
        HostId::new("github.com")
    }

    fn notice(whose: Whose, what: Health, at: i64) -> Notice {
        Notice::new(host(), whose, Realm::CodeHost, what, At::new(at))
    }

    fn ours() -> Holder {
        Holder::Ours(HolderId::new("123456"))
    }

    #[test]
    fn each_notice_is_one_fixed_line() {
        let (s, out) = sink();
        let person = Holder::Person(AccountId::new("octocat-4242"));
        let anon = Holder::Anonymous(HolderId::new("203.0.113.9"));
        let all = [
            (Whose::Host, Health::Unavailable(Passing::Timeout)),
            (Whose::Holder(ours()), Health::SignedOut),
            (
                Whose::Pool(ours(), Pool::Priced),
                Health::Spent {
                    pool: Pool::Priced,
                    until: At::new(3600 * 26 + 60 * 5),
                },
            ),
            (Whose::Holder(person), Health::SignedOut),
            (Whose::Pool(anon, Pool::Search), Health::Recovered),
            (Whose::Host, Health::LedgerDown),
            (Whose::Host, Health::TokenNotDropped),
            (Whose::Host, Health::Unknown(Word::Health)),
        ];
        for (whose, what) in all {
            s.notice(notice(whose, what, 1));
        }
        assert_eq!(
            out.lines(),
            [
                "github: github.com: the host is out: calls time out",
                "github: github.com: the factory's account is signed out: its credential is no longer good",
                "github: github.com: the factory's account, its priced queries is spent until 02:05 UTC",
                "github: github.com: a person's account is signed out: its credential is no longer good",
                "github: github.com: an anonymous caller, its searches works again",
                "github: github.com: the ledger cannot be read or written, so a change may be said twice",
                "github: github.com: a refused token could not be dropped; another process may use it until it expires",
                "github: github.com: a notice of a kind this copy does not know",
            ]
        );
        let text = out.lines().join("\n");
        for id in ["123456", "octocat-4242", "203.0.113.9"] {
            assert!(!text.contains(id), "a line names {id}");
        }
    }

    // The same notice, from many handles or calls, is said once; a change
    // after it is said, and so is the next outage after a recovery.
    #[test]
    fn a_notice_is_said_once_until_its_state_changes() {
        let (s, out) = sink();
        let out_now = || notice(Whose::Host, Health::Unavailable(Passing::Server), 5);
        s.notice(out_now());
        s.notice(out_now());
        s.notice(notice(Whose::Host, Health::Unavailable(Passing::Server), 9));
        s.notice(notice(Whose::Holder(ours()), Health::SignedOut, 9));
        s.notice(notice(Whose::Host, Health::Recovered, 10));
        s.notice(notice(Whose::Host, Health::Recovered, 11));
        s.notice(out_now());
        assert_eq!(
            out.lines(),
            [
                "github: github.com: the host is out: it fails",
                "github: github.com: the factory's account is signed out: its credential is no longer good",
                "github: github.com: the host works again",
                "github: github.com: the host is out: it fails",
            ]
        );
    }

    #[test]
    fn a_down_ledger_is_said_once_a_program() {
        let (s, out) = sink();
        for at in 0..3 {
            s.notice(notice(Whose::Host, Health::LedgerDown, at));
            s.notice(notice(
                Whose::Host,
                Health::Unavailable(Passing::Timeout),
                at,
            ));
            s.notice(notice(Whose::Host, Health::Recovered, at));
        }
        let down = out.lines().iter().filter(|l| l.contains("ledger")).count();
        assert_eq!(down, 1);
    }

    // Two sinks of one program share what was said.
    #[test]
    fn sinks_of_one_program_say_a_notice_once() {
        let out = Buffer::default();
        let said: Arc<Mutex<Said>> = Arc::default();
        let one = StderrNotices::to(Box::new(out.clone()), said.clone());
        let two = StderrNotices::to(Box::new(out.clone()), said);
        one.notice(notice(
            Whose::Host,
            Health::Unavailable(Passing::Unreachable),
            1,
        ));
        two.notice(notice(
            Whose::Host,
            Health::Unavailable(Passing::Unreachable),
            2,
        ));
        two.notice(notice(Whose::Host, Health::LedgerDown, 2));
        one.notice(notice(Whose::Host, Health::LedgerDown, 3));
        assert_eq!(out.lines().len(), 2, "{:?}", out.lines());
    }

    #[test]
    fn a_host_name_stays_one_line() {
        let (s, out) = sink();
        let n = Notice::new(
            HostId::new("bad\nhost"),
            Whose::Host,
            Realm::CodeHost,
            Health::Recovered,
            At::new(1),
        );
        s.notice(n);
        assert_eq!(out.lines(), ["github: bad?host: the host works again"]);
    }

    // Every sink made for the program keeps one record of what was said.
    #[test]
    fn the_programs_sinks_share_what_was_said() {
        let (one, two) = (StderrNotices::program(), StderrNotices::program());
        assert!(Arc::ptr_eq(&one.said, &two.said));
    }
}
