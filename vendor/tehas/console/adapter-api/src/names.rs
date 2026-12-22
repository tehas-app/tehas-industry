//! The addresses of names (spec 10.3, 10.4): who is asked for them, and
//! how long one answer serves.
//!
//! What they protect. The adapter host looks up no name. A call brings the
//! addresses of each name, the host judges them at every request, and it
//! dials an address of that same list: nothing is asked between the check
//! and the dial, so no changed answer gets in between. A name that came
//! with no address is not dialled, and its request fails unsent. None of
//! that is done here, and an answer kept here goes through all of it again
//! with each call it rides.
//!
//! How long. An answer serves one view of a site with a deadline: a program
//! that gives one call a time makes a view for it, opens its handles there
//! and makes the call, and each of those questions carries the addresses.
//! Asking at each of them spent the time of the call on the resolver. The
//! next view asks anew, so a name that moved is seen by the next call. A
//! view made of a view with a deadline takes the answer with it: a caller
//! asks the names on a view of the host's own bound, and the time it gives
//! the call on the view made of it is not spent on the resolver. An answer
//! is never older than [`KEPT`], and no other site or lender sees it.

use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::caller::SERVED_CALL_CAP;
use crate::site::Lender;

/// Names, each with the addresses it answered.
pub type Resolved = Vec<(String, Vec<IpAddr>)>;

/// Who is asked for the addresses of one name: the system's resolver on a
/// host, and a law's own in the laws. No address is no answer.
pub type Resolve = Arc<dyn Fn(&str) -> Vec<IpAddr> + Send + Sync>;

/// The longest one answer serves: the most the host works on one call.
pub const KEPT: Duration = SERVED_CALL_CAP;

/// The variable that names the tests' resolver: the one address every name
/// answers, and after a space the milliseconds each answer takes. Only a
/// build with debug assertions reads it, so no release and no lab build
/// does.
pub const TEST_RESOLVER: &str = "TEHAS_TEST_RESOLVER";

/// The system's resolver, asked for a connection to `port`: every address
/// it gives, in its order, and none when it fails.
pub fn system(port: u16) -> Resolve {
    #[cfg(debug_assertions)]
    if let Some(given) = std::env::var_os(TEST_RESOLVER) {
        return planted(&given.to_string_lossy());
    }
    Arc::new(move |name| {
        (name, port)
            .to_socket_addrs()
            .map(|addrs| addrs.map(|a| a.ip()).collect())
            .unwrap_or_default()
    })
}

/// The tests' resolver of `given`. One that does not read answers no name:
/// a test that names its resolver never asks the machine's.
#[cfg(debug_assertions)]
fn planted(given: &str) -> Resolve {
    let (at, wait) = given.split_once(' ').unwrap_or((given, "0"));
    let read = at.parse::<IpAddr>().ok().zip(wait.parse::<u64>().ok());
    Arc::new(move |_| {
        let Some((at, wait)) = read else {
            return Vec::new();
        };
        std::thread::sleep(Duration::from_millis(wait));
        vec![at]
    })
}

/// What asks for the addresses.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum For {
    /// The `open` of a handle, which the host answers with no request.
    Handle,
    /// A call, which may lead to a request.
    Call,
}

/// The answer one view keeps.
#[derive(Default)]
pub(crate) struct Names(Mutex<Option<Round>>);

/// One asking of the names: when it began, and what answered since.
#[derive(Clone)]
struct Round {
    began: Instant,
    got: Resolved,
}

impl Names {
    /// The answer of this view for a view made of it, while it serves.
    pub(crate) fn kept(&self) -> Names {
        let held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let round = held.as_ref().filter(|r| r.began.elapsed() < KEPT).cloned();
        Names(Mutex::new(round))
    }

    /// The addresses for one question of the view, asked of `keys` where
    /// the view has none yet. A name without an answer is never kept as
    /// answered: the next call asks for it again, and for it alone. The
    /// open of a handle takes what is there, so a name that stays silent
    /// is waited for twice in a view, not at each handle.
    ///
    /// The lock is held over the wait: a question beside this one takes
    /// its answer, and both end at the one deadline of the view, since
    /// `within`, the time that is left, is read once the lock is taken.
    pub(crate) fn of(
        &self,
        keys: &dyn Lender,
        what: For,
        within: impl Fn() -> Option<Duration>,
    ) -> Resolved {
        let mut held = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if held.as_ref().is_some_and(|r| r.began.elapsed() >= KEPT) {
            *held = None;
        }
        match held.as_mut() {
            None => {
                let began = Instant::now();
                let got = keys.resolved(within());
                held.insert(Round { began, got }).got.clone()
            }
            Some(round) => {
                if what == For::Call {
                    let more = keys.missing(&round.got, within());
                    round.got.extend(more);
                }
                round.got.clone()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports as p;

    /// A lender of two names whose answers a law scripts, one list for each
    /// question, and which keeps the names it was asked for.
    struct Scripted {
        answers: Mutex<Vec<Resolved>>,
        asked: Mutex<Vec<Vec<&'static str>>>,
    }

    const TWO: [&str; 2] = ["api.example", "files.example"];

    impl Scripted {
        fn of(answers: &[&[(&str, &str)]]) -> Scripted {
            Scripted {
                answers: Mutex::new(answers.iter().map(|a| list(a)).collect()),
                asked: Mutex::new(Vec::new()),
            }
        }
        fn ask(&self, names: Vec<&'static str>) -> Resolved {
            self.asked.lock().unwrap().push(names);
            self.answers.lock().unwrap().remove(0)
        }
        fn asked(&self) -> Vec<Vec<&'static str>> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl Lender for Scripted {
        fn lend(&self) -> Option<p::Token> {
            None
        }
        fn resolved(&self, _within: Option<Duration>) -> Resolved {
            self.ask(TWO.to_vec())
        }
        fn missing(&self, got: &Resolved, _within: Option<Duration>) -> Resolved {
            let names: Vec<_> = TWO
                .into_iter()
                .filter(|name| !got.iter().any(|(had, _)| had == name))
                .collect();
            if names.is_empty() {
                return Vec::new();
            }
            self.ask(names)
        }
    }

    fn list(of: &[(&str, &str)]) -> Resolved {
        of.iter()
            .map(|(name, at)| (name.to_string(), vec![at.parse().expect("an address")]))
            .collect()
    }

    const API: (&str, &str) = ("api.example", "192.0.2.1");
    const FILES: (&str, &str) = ("files.example", "192.0.2.2");

    /// An answer that names nothing is not kept as a good one: the handles
    /// go without, and the call asks again and carries what answers then.
    #[test]
    fn a_failed_answer_is_asked_again_by_the_call() {
        let keys = Scripted::of(&[&[], &[API, FILES]]);
        let names = Names::default();
        assert!(names.of(&keys, For::Handle, || None).is_empty());
        assert!(names.of(&keys, For::Handle, || None).is_empty());
        assert_eq!(names.of(&keys, For::Call, || None), list(&[API, FILES]));
        assert_eq!(names.of(&keys, For::Call, || None), list(&[API, FILES]));
        assert_eq!(keys.asked().len(), 2, "once for the handles, once more");
    }

    /// A name that stayed silent is asked for alone, and a silent one adds
    /// nothing to the list.
    #[test]
    fn a_silent_name_is_asked_again_alone() {
        let keys = Scripted::of(&[&[API], &[], &[FILES]]);
        let names = Names::default();
        assert_eq!(names.of(&keys, For::Handle, || None), list(&[API]));
        assert_eq!(names.of(&keys, For::Handle, || None), list(&[API]));
        assert_eq!(names.of(&keys, For::Call, || None), list(&[API]));
        assert_eq!(names.of(&keys, For::Call, || None), list(&[API, FILES]));
        let again = vec!["files.example"];
        assert_eq!(keys.asked(), [TWO.to_vec(), again.clone(), again]);
    }

    /// An answer past its time is thrown away whole and asked anew, so a
    /// view that lives long sees a name that moved.
    #[test]
    fn an_answer_past_its_time_is_asked_anew() {
        let moved = ("api.example", "192.0.2.9");
        let keys = Scripted::of(&[&[API, FILES], &[moved, FILES]]);
        let names = Names::default();
        assert_eq!(names.of(&keys, For::Call, || None), list(&[API, FILES]));
        let mut held = names.0.lock().unwrap();
        let round = held.as_mut().expect("the answer is kept");
        round.began = round.began.checked_sub(KEPT).expect("a clock that old");
        drop(held);
        assert_eq!(names.of(&keys, For::Handle, || None), list(&[moved, FILES]));
        assert_eq!(keys.asked().len(), 2);
    }

    /// The time that is left is read once the lock is taken, at the first
    /// question and at the one for a silent name: a question that waited for
    /// another one does not go on with the time it had before.
    #[test]
    fn the_time_left_is_read_under_the_lock() {
        let keys = Scripted::of(&[&[API], &[FILES]]);
        let names = Names::default();
        let read = std::cell::Cell::new(0);
        let within = || {
            assert!(names.0.try_lock().is_err(), "read before the lock");
            read.set(read.get() + 1);
            None
        };
        names.of(&keys, For::Handle, within);
        names.of(&keys, For::Call, within);
        assert_eq!((read.get(), keys.asked().len()), (2, 2));
    }

    /// Two lenders of the same names share nothing.
    #[test]
    fn two_lenders_share_no_answer() {
        let other = ("api.example", "192.0.2.9");
        let (one, two) = (Scripted::of(&[&[API]]), Scripted::of(&[&[other]]));
        let (of_one, of_two) = (Names::default(), Names::default());
        assert_eq!(of_one.of(&one, For::Handle, || None), list(&[API]));
        assert_eq!(of_two.of(&two, For::Handle, || None), list(&[other]));
        assert_eq!(of_one.of(&one, For::Handle, || None), list(&[API]));
    }

    /// The tests' resolver gives every name its one address, after its
    /// time, and one that does not read gives none.
    #[cfg(debug_assertions)]
    #[test]
    fn the_tests_resolver_answers_what_it_is_given() {
        let at: IpAddr = "192.0.2.1".parse().unwrap();
        assert_eq!(planted("192.0.2.1")("a.example"), [at]);
        let began = Instant::now();
        assert_eq!(planted("192.0.2.1 40")("a.example"), [at]);
        assert!(began.elapsed() >= Duration::from_millis(40));
        for wrong in ["", "none", "192.0.2.1 soon", "192.0.2.1  4"] {
            assert!(planted(wrong)("localhost").is_empty(), "{wrong:?}");
        }
    }
}
