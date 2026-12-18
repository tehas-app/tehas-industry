//! The lender of a caller on the direct path (spec 10.3, 10.4): it lends
//! what the caller's own lender lends and names the addresses of the
//! entry's hosts, so the host dials without looking anything up. The
//! host resolves nothing itself; this is where the names are asked,
//! once per call, of the system's resolver, all at once. A name that
//! has not answered by the call's bound is left out, and the request
//! the host holds to it fails as the service being unavailable.

use std::net::{IpAddr, ToSocketAddrs};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tehas_ports as p;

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
}

/// The direct lender: it lends what `inner` lends and names each of
/// `hosts`' addresses, asked of the system's resolver per call, all at
/// once, at most [`RESOLVE_MAX`] in all. A name that does not resolve
/// is left out. Every host goes with every call, since a hop may lead
/// to a file host of the entry.
pub fn direct(hosts: Vec<String>, inner: Option<Arc<dyn Lender>>) -> Arc<dyn Lender> {
    Arc::new(Direct { hosts, inner })
}

impl Lender for Direct {
    fn lend(&self) -> Option<p::Token> {
        self.inner.as_ref().and_then(|inner| inner.lend())
    }

    fn scope(&self) -> Option<p::Scope> {
        self.inner.as_ref().and_then(|inner| inner.scope())
    }

    fn resolved(&self, within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
        let left = within.unwrap_or(RESOLVE_MAX).min(RESOLVE_MAX);
        if left.is_zero() || self.hosts.is_empty() {
            return Vec::new();
        }
        // One question per host, all at once, each on a thread of its
        // own; the answers come in as they come, and a name with no
        // answer by the bound is left out. A thread that cannot be made
        // leaves its name out too.
        let (tx, rx) = mpsc::channel();
        for (at, host) in self.hosts.iter().enumerate() {
            let tx = tx.clone();
            let host = host.clone();
            let _ = std::thread::Builder::new().spawn(move || {
                let _ = tx.send((at, lookup(&host)));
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
            .map(|(at, addrs)| (self.hosts[at].clone(), addrs))
            .collect()
    }
}

/// The addresses one name answers at the port the direct path dials:
/// empty where the name resolves to nothing, and where it does not
/// resolve at all.
fn lookup(host: &str) -> Vec<IpAddr> {
    (host, HTTPS_PORT)
        .to_socket_addrs()
        .map(|addrs| addrs.map(|a| a.ip()).collect())
        .unwrap_or_default()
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
    /// others keep their answers.
    #[test]
    fn the_direct_lender_names_every_origin_of_the_entry() {
        let lender = direct(
            vec![
                "127.0.0.1".to_string(),
                "no-such-host.invalid".to_string(),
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
