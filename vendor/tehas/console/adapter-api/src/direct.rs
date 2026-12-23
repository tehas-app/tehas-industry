//! The lender of a caller on the direct path (spec 10.3, 10.4): it lends
//! what the caller's own lender lends and names the addresses of the
//! entry's hosts, so the host dials without looking anything up. The
//! host resolves nothing itself; this is where the names are asked of
//! the system's resolver, all at once. The site asks at each call, or
//! once for the handles and the call of a view with a deadline
//! (`names`). A name that has not answered by the call's bound is left
//! out, and the request the host holds to it fails as the service being
//! unavailable.

use std::net::IpAddr;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tehas_ports as p;

use crate::names::{self, Resolve, Resolved};
use crate::site::Lender;

/// The most time one call spends asking the resolver, whatever the
/// call's deadline leaves: the whole question waits no longer.
const RESOLVE_MAX: Duration = Duration::from_secs(5);

/// The port the names are asked at: the direct path dials 443 alone, so
/// the lookup takes the one a connection to it would have taken.
const HTTPS_PORT: u16 = 443;

/// The lender of a caller on the direct path, over the lender the
/// caller already has.
pub struct Direct {
    hosts: Vec<String>,
    inner: Option<Arc<dyn Lender>>,
    resolve: Resolve,
}

/// The direct lender: it lends what `inner` lends and names each of
/// `hosts`' addresses, asked of the system's resolver, all at once, at
/// most [`RESOLVE_MAX`] a question. A name that does not resolve is left
/// out. Every host goes with every call, since a hop may lead to a file
/// host of the entry.
pub fn direct(hosts: Vec<String>, inner: Option<Arc<dyn Lender>>) -> Arc<dyn Lender> {
    over(hosts, inner, names::system(HTTPS_PORT))
}

/// [`direct`] over the resolver `resolve`: a law gives its own.
pub fn over(
    hosts: Vec<String>,
    inner: Option<Arc<dyn Lender>>,
    resolve: Resolve,
) -> Arc<dyn Lender> {
    Arc::new(Direct {
        hosts,
        inner,
        resolve,
    })
}

/// The lender of a direct path caller over its entry read: `Ok(hosts)` wraps
/// `inner`, adding hosts and changing nothing else; `Err(why)` is said to `say`.
pub fn lender(
    hosts: Result<Vec<String>, String>,
    inner: Option<Arc<dyn Lender>>,
    say: &dyn Fn(&str),
) -> Option<Arc<dyn Lender>> {
    hosts
        .map(|hosts| direct(hosts, inner))
        .map_err(|why| say(&why))
        .ok()
}

impl Lender for Direct {
    fn lend(&self) -> Option<p::Token> {
        self.inner.as_ref().and_then(|inner| inner.lend())
    }

    fn person(&self, key: &p::PersonKey) -> Option<p::PersonToken> {
        self.inner.as_ref().and_then(|inner| inner.person(key))
    }

    fn scope(&self) -> Option<p::Scope> {
        self.inner.as_ref().and_then(|inner| inner.scope())
    }

    fn resolved(&self, within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
        self.ask(self.hosts.iter().collect(), within)
    }

    fn missing(&self, got: &Resolved, within: Option<Duration>) -> Resolved {
        let silent = |host: &&String| !got.iter().any(|(name, _)| name == *host);
        self.ask(self.hosts.iter().filter(silent).collect(), within)
    }
}

impl Direct {
    /// The addresses of `hosts`, in their order, those with none left out.
    fn ask(&self, hosts: Vec<&String>, within: Option<Duration>) -> Resolved {
        let left = within.unwrap_or(RESOLVE_MAX).min(RESOLVE_MAX);
        if left.is_zero() || hosts.is_empty() {
            return Vec::new();
        }
        // One question per host, all at once, each on a thread of its
        // own; the answers come in as they come, and a name with no
        // answer by the bound is left out. A thread that cannot be made
        // leaves its name out too.
        let (tx, rx) = mpsc::channel();
        for (at, host) in hosts.iter().enumerate() {
            let (tx, resolve) = (tx.clone(), self.resolve.clone());
            let host = host.to_string();
            let _ = std::thread::Builder::new().spawn(move || {
                let _ = tx.send((at, resolve(&host)));
            });
        }
        drop(tx);
        let until = Instant::now() + left;
        let mut got: Vec<(usize, Vec<IpAddr>)> = Vec::new();
        loop {
            let spare = until.saturating_duration_since(Instant::now());
            if spare.is_zero() {
                break;
            }
            match rx.recv_timeout(spare) {
                Ok(answered) => got.push(answered),
                Err(_) => break,
            }
        }
        got.sort_by_key(|(at, _)| *at);
        got.into_iter()
            .filter(|(_, addrs)| !addrs.is_empty())
            .map(|(at, addrs)| (hosts[at].clone(), addrs))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use tehas_ports::{At, Secret, Token};

    use super::*;

    /// A lender that lends a token and a scope, to be wrapped.
    struct Lending;

    impl Lender for Lending {
        fn lend(&self) -> Option<Token> {
            let until = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64 + 60)
                .unwrap_or(60);
            Some(Token::new(Secret::new("a-token"), At::new(until)))
        }
        fn scope(&self) -> Option<p::Scope> {
            Some(p::Scope::Read)
        }
        fn resolved(&self, _within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
            vec![(
                "inner.example".to_string(),
                vec!["93.184.216.34".parse().expect("an address")],
            )]
        }
    }

    /// The direct lender lends what it is given and says nothing of its
    /// own: with no lender under it, it lends nothing and names no scope.
    #[test]
    fn the_direct_lender_lends_what_it_is_given() {
        let with = direct(Vec::new(), Some(Arc::new(Lending)));
        assert!(with.lend().is_some(), "the token comes through");
        assert_eq!(
            with.scope(),
            Some(p::Scope::Read),
            "the scope comes through"
        );
        let bare = direct(Vec::new(), None);
        assert!(bare.lend().is_none(), "nothing lends of its own");
        assert_eq!(bare.scope(), None);
    }

    /// Every host of the entry is named with every call, each with the
    /// addresses it answers at the port the direct path dials, in the
    /// entry's order. A name that does not resolve is left out; the
    /// others keep their answers. The name that does not resolve holds a
    /// NUL, which the system's resolver refuses before it asks anyone, so
    /// the law asks the machine's resolver nothing.
    #[test]
    fn the_direct_lender_names_every_origin_of_the_entry() {
        let lender = direct(
            vec![
                "127.0.0.1".to_string(),
                "no-such-host\0.invalid".to_string(),
                "192.0.2.7".to_string(),
            ],
            None,
        );
        let named = lender.resolved(Some(Duration::from_secs(2)));
        let names: Vec<&str> = named.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["127.0.0.1", "192.0.2.7"],
            "every host that answers is named, in the entry's order, and the name that does not resolve is left out"
        );
        assert_eq!(
            named[0].1,
            vec!["127.0.0.1".parse::<IpAddr>().expect("an address")]
        );
        assert_eq!(
            named[1].1,
            vec!["192.0.2.7".parse::<IpAddr>().expect("an address")]
        );
    }

    /// The composition of a direct path caller over its entry read:
    /// hosts wrap the inner lender and change nothing else, it lends
    /// what the inner one lent and keeps its scope; an Err is said in
    /// its own line and lends nothing, so no caller dials nameless.
    #[test]
    fn the_direct_lender_wraps_the_entry_read_over_the_inner_lender() {
        let said: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let keys = lender(
            Ok(vec!["127.0.0.1".to_string()]),
            Some(Arc::new(Lending)),
            &|why| said.lock().unwrap().push(why.to_string()),
        )
        .expect("hosts of an entry make a lender");
        assert!(
            keys.lend().is_some(),
            "the wrapped lender lends what the inner one lent"
        );
        assert_eq!(keys.scope(), Some(p::Scope::Read), "and keeps its scope");
        assert_eq!(
            keys.resolved(Some(Duration::from_secs(2))),
            vec![(
                "127.0.0.1".to_string(),
                vec!["127.0.0.1".parse::<IpAddr>().expect("an address")]
            )],
            "the call names the hosts it was given"
        );
        assert!(
            said.lock().unwrap().is_empty(),
            "a read that took says nothing"
        );
        let none = lender(Err("the entry names no origin".to_string()), None, &|why| {
            said.lock().unwrap().push(why.to_string())
        });
        assert!(none.is_none(), "an entry of no hosts is no lender");
        assert_eq!(
            said.lock().unwrap().as_slice(),
            ["the entry names no origin"],
            "its own line is said"
        );
    }

    /// The names an earlier answer lacks are asked, and those alone.
    #[test]
    fn the_direct_lender_asks_again_for_what_is_missing_alone() {
        let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
        let at: IpAddr = "192.0.2.7".parse().expect("an address");
        let resolve: Resolve = {
            let asked = asked.clone();
            Arc::new(move |name| {
                asked.lock().unwrap().push(name.to_string());
                vec![at]
            })
        };
        let hosts = ["a.example", "b.example"].map(str::to_string).to_vec();
        let keys = over(hosts, None, resolve);
        let got = vec![("a.example".to_string(), vec![at])];
        let more = keys.missing(&got, None);
        assert_eq!(more, vec![("b.example".to_string(), vec![at])]);
        assert_eq!(*asked.lock().unwrap(), ["b.example"]);
        assert!(keys.missing(&[got, more].concat(), None).is_empty());
        assert_eq!(asked.lock().unwrap().len(), 1, "nothing lacks, none asked");
    }

    /// A call past its time asks nothing: the lender waits no longer
    /// than the call leaves it, and answers with nothing at all.
    #[test]
    fn the_question_waits_no_longer_than_the_call_leaves() {
        let lender = direct(vec!["127.0.0.1".to_string()], None);
        assert!(
            lender.resolved(Some(Duration::ZERO)).is_empty(),
            "no time left, no question asked"
        );
        let named = lender.resolved(Some(Duration::from_millis(500)));
        assert_eq!(named.len(), 1, "a call with time left is answered");
        assert!(
            lender.resolved(None).len() == 1,
            "a call of no deadline of its own is answered too"
        );
        let none = direct(Vec::new(), None);
        assert!(none.resolved(None).is_empty(), "no hosts, no names");
    }
}
