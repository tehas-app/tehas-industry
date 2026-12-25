//! Where a sign-in's code is traded: on a thread of its own, so that a
//! trade that waits takes none of the pool the passes to the code host run
//! on. How many there are is the sign-in's own bound
//! ([`workshop_auth::TRADES_MAX`], and [`workshop_auth::TRADES_EACH`] for
//! one address).

use std::sync::Arc;
use std::time::{Duration, Instant};

use tehas_ports::{Outcome, SignInCode, WebLink};
use workshop_auth::{Person, Trade};

use super::CredentialOpener;

/// What `work` answers, run on a thread of its own that holds `place` until
/// `work` ends, also when nobody waits for it any more. None when it ended
/// in a panic or no thread was to be had.
async fn run<T: Send + 'static>(
    place: impl Send + 'static,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (answer, answered) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("sign-in".to_owned())
        .spawn(move || {
            let got = work();
            // Given back first: whoever reads the answer finds it free.
            drop(place);
            let _ = answer.send(got);
        })
        .ok()?;
    answered.await.ok()
}

/// How long the look at the adapter is waited for.
const LOOK_WAIT: Duration = Duration::from_secs(2);
/// How long what a look saw is used again.
const LOOK_KEEP: Duration = Duration::from_secs(5);

/// Why a trade gave nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoTrade {
    /// The code host refused the code.
    Refused,
    /// Nobody answered for the code host.
    Silent,
    /// The answer names no account that can be used.
    Odd,
}

/// Trades `code`, which came back to `back`, for its person, on the port
/// `opener` opens. The log gets why there is none, in words without the code.
pub(super) async fn person(
    place: Trade,
    opener: Arc<dyn CredentialOpener>,
    code: String,
    back: String,
) -> Result<Person, NoTrade> {
    let traded = run(place, move || traded(&*opener, code, back)).await;
    let traded = traded.unwrap_or_else(|| Err((NoTrade::Silent, "the trade broke off".into())));
    traded.map_err(|(kind, why)| {
        eprintln!("industry-workshop: the sign-in's row: {why}");
        kind
    })
}

fn traded(
    opener: &dyn CredentialOpener,
    code: String,
    back: String,
) -> Result<Person, (NoTrade, String)> {
    let odd = |why: &str| (NoTrade::Odd, why.to_owned());
    // One connection, one instance of the port, the vendored caller's own
    // deadline on the call.
    let mut port = opener.open().map_err(|why| (NoTrade::Silent, why))?;
    let back = WebLink::new(back).map_err(|_| odd("the way back is no link"))?;
    let traded = port.signed_in(&SignInCode::new(code), &back);
    let traded = traded.map_err(|why| {
        let kind = match why {
            Outcome::Forbidden => NoTrade::Refused,
            _ => NoTrade::Silent,
        };
        (kind, why.line().to_owned())
    })?;
    let login = traded.account.login.as_str().to_owned();
    if !queue::login::is_login(&login) {
        return Err(odd("the answer of who signed in has no login"));
    }
    // The account the person carries, as the lender lends it, and the token
    // with its true end: nothing of them is kept or said beyond the person.
    let account = traded.account.id.filter(|id| !id.as_str().is_empty());
    let account = account.ok_or_else(|| odd("the answer of who signed in has no account id"))?;
    let token = traded.token.secret.expose().to_owned();
    let ends = traded.token.until.secs();
    let account = account.as_str().to_owned();
    Ok(Person::signed_in(login, account, token, ends))
}

/// How the home row stands to a sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeRow {
    /// Its adapter takes a call.
    Takes,
    /// Its adapter does not take one now, as while its host starts.
    Starting,
    /// There is none, since the workshop has no factory.
    None,
}

/// The last look at the home row, for all who ask, with when that was.
#[derive(Default)]
pub(super) struct Look(Arc<tokio::sync::Mutex<Option<(Instant, HomeRow)>>>);

impl Look {
    /// How the row stands, by a look not older than [`LOOK_KEEP`]. With no
    /// answer within [`LOOK_WAIT`] it is starting. The look has a thread of
    /// its own, like a trade.
    pub(super) async fn at(&self, opener: Arc<dyn CredentialOpener>) -> HomeRow {
        let asked = async {
            let mut seen = Arc::clone(&self.0).lock_owned().await;
            if let Some((at, row)) = *seen
                && at.elapsed() < LOOK_KEEP
            {
                return row;
            }
            // The lock goes along, so a look that hangs stays the only one.
            let looked = run((), move || {
                let row = opener.home_row();
                *seen = Some((Instant::now(), row));
                row
            });
            looked.await.unwrap_or(HomeRow::Starting)
        };
        let asked = tokio::time::timeout(LOOK_WAIT, asked).await;
        asked.unwrap_or(HomeRow::Starting)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc;

    use super::*;

    /// Answers each look with the next row, once `gate` lets it.
    struct Rows {
        rows: Mutex<Vec<HomeRow>>,
        gate: Option<Mutex<mpsc::Receiver<()>>>,
    }

    impl CredentialOpener for Rows {
        fn open(&self) -> Result<Box<dyn tehas_ports::Credentials>, String> {
            Err("no trade here".to_owned())
        }

        fn home_row(&self) -> HomeRow {
            if let Some(gate) = &self.gate {
                let _ = gate.lock().unwrap().recv();
            }
            self.rows.lock().unwrap().pop().expect("no look more")
        }
    }

    /// A look is used again for five seconds, and then another is made.
    #[tokio::test]
    async fn a_look_is_kept_for_its_time() {
        let look = Look::default();
        let rows = Mutex::new(vec![HomeRow::Takes, HomeRow::Starting]);
        let rows = Arc::new(Rows { rows, gate: None });
        let at = async || look.at(rows.clone()).await;
        assert_eq!(at().await, HomeRow::Starting);
        for (seconds, row) in [(4, HomeRow::Starting), (5, HomeRow::Takes)] {
            let then = Instant::now().checked_sub(Duration::from_secs(seconds));
            let then = then.expect("a machine that has run a while");
            *look.0.lock().await = Some((then, HomeRow::Starting));
            assert_eq!(at().await, row, "after {seconds} s");
        }
    }

    /// A look that hangs is waited for two seconds, and stays the only one.
    #[tokio::test]
    async fn a_look_that_hangs_is_the_only_one() {
        let look = Look::default();
        let (open, gate) = mpsc::channel::<()>();
        let rows = Arc::new(Rows {
            rows: Mutex::new(vec![HomeRow::Takes]),
            gate: Some(Mutex::new(gate)),
        });
        let began = Instant::now();
        let both = tokio::join!(look.at(rows.clone()), look.at(rows.clone()));
        assert_eq!(both, (HomeRow::Starting, HomeRow::Starting));
        assert!(
            began.elapsed() < Duration::from_secs(4),
            "about two seconds"
        );
        drop(open);
        assert_eq!(look.at(rows).await, HomeRow::Takes, "it came after all");
    }
}
