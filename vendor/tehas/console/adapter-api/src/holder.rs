//! The holder of the direct path's token (10.4), beside the direct lender:
//! it keeps one program's answer in its own memory and asks again only when
//! it must. The ask is handed in as a closure answering a whole [`Token`],
//! its secret with the true end the command kept beside it, or one refused
//! line: this holds nothing of who mints or on which row, and no end is
//! ever made here. A token stands kept [`TOKEN_HELD`] from its ask and is
//! lent while the command would still have answered with it. A refusal is
//! kept [`REFUSAL_HELD`], as a failed mint is, and its line is said once
//! by the `say` closure when the refusal comes; past the minute the next
//! lend asks the command again. The token never stands in an argument, an
//! environment, a log or Debug.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_ports::Token;

use crate::site::Lender;

/// How long an answer of the command stands, on the lender's clock, counted
/// from the moment it was asked.
pub const TOKEN_HELD: Duration = Duration::from_secs(300);

/// How long a refusal is kept, so a command that cannot give a token costs
/// each lend no round trip and its reason is said once; as Minted keeps a
/// failed mint.
pub const REFUSAL_HELD: Duration = Duration::from_secs(60);

/// The least a kept token must have on its own end to be lent: 600 seconds,
/// the floor the token command answers by, standing as `LEFT` in the cycle's
/// renewer (console/cycle/src/renew.rs) and read by the command beside the
/// kept token; the holder asks past it, as the desk could not ride lower.
pub const ANSWER_LEFT: Duration = Duration::from_secs(600);

/// The ask: the command's whole answer, or its own refused line.
pub type Ask = Box<dyn Fn() -> Result<Token, String> + Send + Sync>;

/// The say: one line of a refusal, said when the refusal comes.
pub type Say = Box<dyn Fn(&str) + Send + Sync>;

/// The lender's clock, for the laws to turn the holds without sleeping.
pub type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

/// The holder's lender: it lends what the holder keeps and says the refused
/// line once per refusal. `lend` takes nothing and says nothing before
/// asking.
pub fn lender(ask: Ask, say: Say, clock: Clock) -> Arc<dyn Lender> {
    Arc::new(TokenLender::new(ask, say, clock))
}

/// The holder: the closures it was handed and what it keeps. Its now is the
/// clock's alone, so nothing of the seam is public.
pub struct TokenLender {
    ask: Ask,
    say: Say,
    clock: Clock,
    held: Mutex<Held>,
}

impl TokenLender {
    pub(crate) fn new(ask: Ask, say: Say, clock: Clock) -> TokenLender {
        TokenLender {
            ask,
            say,
            clock,
            held: Mutex::new(Held::default()),
        }
    }
}

/// What the holder keeps: the token last asked and when, and when the last
/// refusal came.
#[derive(Default)]
struct Held {
    token: Option<(Token, Instant)>,
    refusal: Option<Instant>,
}

// The kept lines are secrets' homes: the lender prints as itself alone.
impl std::fmt::Debug for TokenLender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenLender").finish()
    }
}

/// Whether the token's own end still stands [`ANSWER_LEFT`] ahead.
fn clears_left(token: &Token) -> bool {
    let d = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = d.map_or(0, |d| d.as_secs() as i64);
    token.until.secs().saturating_sub(now) >= ANSWER_LEFT.as_secs() as i64
}

impl Lender for TokenLender {
    fn lend(&self) -> Option<Token> {
        let now = (self.clock)();
        {
            let held = self.held.lock().unwrap();
            if let Some((token, asked)) = &held.token {
                if now.saturating_duration_since(*asked) < TOKEN_HELD && clears_left(token) {
                    return Some(token.clone());
                }
            }
            if held
                .refusal
                .is_some_and(|at| now.saturating_duration_since(at) < REFUSAL_HELD)
            {
                return None;
            }
        }
        // An answer under the floor could not ride: ask once more, then hold.
        let mut answer = (self.ask)();
        if matches!(answer, Ok(ref token) if !clears_left(token)) {
            answer = (self.ask)();
        }
        match answer {
            Ok(token) => {
                let mut held = self.held.lock().unwrap();
                held.token = Some((token.clone(), now));
                held.refusal = None;
                Some(token)
            }
            Err(why) => {
                let mut held = self.held.lock().unwrap();
                held.token = None;
                held.refusal = Some(now);
                (self.say)(&why);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lend::{Desk, RENEW};
    use crate::words::{Keys, Stamp};
    use std::sync::atomic::{AtomicU64, Ordering};
    use tehas_ports::{At, Secret};

    fn whole(secret: &str) -> Token {
        Token::new(Secret::new(secret), At::new(4_000_000_000))
    }

    fn epoch() -> i64 {
        let d = SystemTime::now().duration_since(UNIX_EPOCH);
        d.map_or(0, |d| d.as_secs() as i64)
    }

    /// The law's world: a clock the law turns, the asks the command saw
    /// and the lines it said.
    #[derive(Default)]
    struct Law {
        at: Arc<AtomicU64>,
        asks: Arc<AtomicU64>,
        said: Arc<Mutex<Vec<String>>>,
    }

    impl Law {
        /// Turn the clock, without sleeping.
        fn to(&self, secs: u64) {
            self.at.store(secs * 1_000_000, Ordering::Relaxed);
        }

        fn hand(
            &self,
            answer: impl Fn() -> Result<Token, String> + Send + Sync + 'static,
        ) -> TokenLender {
            let (asks, said, at) = (self.asks.clone(), self.said.clone(), self.at.clone());
            TokenLender::new(
                Box::new(move || {
                    asks.fetch_add(1, Ordering::Relaxed);
                    answer()
                }),
                Box::new(move |why| said.lock().unwrap().push(why.to_string())),
                Box::new(move || {
                    Instant::now() + Duration::from_micros(at.load(Ordering::Relaxed))
                }),
            )
        }

        fn asked(&self) -> u64 {
            self.asks.load(Ordering::Relaxed)
        }

        fn ride(&self, keys: &TokenLender) -> Option<Token> {
            let desk = Desk::new(RENEW);
            let lent = keys.lend().map(|t| (0, t));
            desk.open(1, lent, None, None, Stamp::default(), None);
            let mut gate = desk.clone();
            gate.factory("tickets.list", Instant::now() + Duration::from_secs(5))
        }
    }

    #[test]
    fn many_lends_ask_the_command_once_and_the_turned_hold_a_second() {
        let law = Law::default();
        let keys = law.hand(|| Ok(whole("ghs_law_line")));
        for _ in 0..10 {
            let got = keys.lend().expect("the kept token answers the lend");
            assert_eq!(got.secret.expose(), "ghs_law_line");
        }
        law.to(TOKEN_HELD.as_secs() - 1);
        assert!(keys.lend().is_some());
        assert_eq!(law.asked(), 1, "ten lends, one command");
        law.to(TOKEN_HELD.as_secs() + 1);
        assert!(keys.lend().is_some(), "past the hold a second ask comes");
        assert_eq!(law.asked(), 2, "and it is the second command");
    }

    #[test]
    fn the_kept_token_rides_right_after_the_ask_and_at_the_edge_of_the_hold() {
        let law = Law::default();
        let keys = law.hand(|| Ok(whole("ghs_ride")));
        for _ in 0..2 {
            let rode = law.ride(&keys).expect("the desk takes the kept token");
            assert_eq!(rode.secret.expose(), "ghs_ride", "the call rides");
            law.to(TOKEN_HELD.as_secs() - 1);
        }
        assert_eq!(law.asked(), 1, "one ask, and the desk asked no renewal");
    }

    #[test]
    fn an_answer_near_its_end_is_asked_fresh_and_the_new_token_rides() {
        let law = Law::default();
        let asks = law.asks.clone();
        let keys = law.hand(move || {
            let first = asks.load(Ordering::Relaxed) == 1;
            let word = if first { "ghs_near_end" } else { "ghs_fresh" };
            let left = if first { 599 } else { 3_600 };
            Ok(Token::new(Secret::new(word), At::new(epoch() + left)))
        });
        let rode = law.ride(&keys).expect("the fresh token rides");
        assert_eq!(rode.secret.expose(), "ghs_fresh", "the second answer rode");
        assert_eq!(law.asked(), 2, "the near-end one was asked past");
    }

    #[test]
    fn a_refusal_lends_nothing_over_the_desk_and_is_asked_again_after_a_minute() {
        let law = Law::default();
        let keys = law.hand(|| Err("the key is gone".to_string()));
        assert!(law.ride(&keys).is_none(), "the desk sends nothing");
        assert_eq!(law.said.lock().unwrap().len(), 1, "its one line said");
        for _ in 0..7 {
            assert!(keys.lend().is_none(), "a refusal lends nothing");
        }
        assert_eq!(law.asked(), 1, "the held refusal asks no more");
        law.to(REFUSAL_HELD.as_secs() - 1);
        assert!(keys.lend().is_none());
        assert_eq!(law.asked(), 1, "before the minute nothing asks");
        law.to(REFUSAL_HELD.as_secs() + 1);
        assert!(keys.lend().is_none());
        assert_eq!(law.asked(), 2, "past the minute the command is asked again");
    }

    #[test]
    fn the_refused_line_is_said_once() {
        let law = Law::default();
        let keys = law.hand(|| Err("the key is gone".to_string()));
        for _ in 0..6 {
            assert!(keys.lend().is_none());
        }
        assert_eq!(
            law.said.lock().unwrap().as_slice(),
            ["the key is gone"],
            "its own line, once, while the refusal stands"
        );
        law.to(REFUSAL_HELD.as_secs() + 1);
        assert!(keys.lend().is_none());
        assert_eq!(
            law.said.lock().unwrap().len(),
            2,
            "a fresh refusal is said once too"
        );
    }

    #[test]
    fn the_holder_keeps_no_token_byte_in_its_debug() {
        let keys = Law::default().hand(|| Ok(whole("ghs_law_line")));
        assert!(keys.lend().is_some());
        let said = format!("{keys:?}");
        assert!(
            !said.contains("ghs_law_line"),
            "the token prints never: {said}"
        );
    }
}
