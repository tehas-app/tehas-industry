//! Whose hold counts. A hold is a comment, so its author is asked for: it
//! counts from an account the factory takes work from, or one that may set
//! labels in the repository, which takes `tehas:ready` off as a hold does. Anybody else's is shown as it was said and holds
//! nothing. Where the right cannot be asked the hold counts until it can.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use port_site::callers::{WORKSHOP_MILESTONES, WORKSHOP_SYNC};
use port_site::pass::blocking;
use queue::login::same_login;
use queue::ticket;
use tehas_ports::{
    Account, Actor, Closer, Got, Identity, Login, Outcome, Refusal, Scope, Standing, TicketKey,
    Unread, WorkItem,
};

use crate::open_work::{QueueSite, number_of, outcome_says};
use crate::watch::SYNC_EVERY;
use crate::whose_text;

/// How long an answer is used again, in seconds.
const KEEP: i64 = 5 * 60;
/// How long an answer that could not be asked for again yet still says
/// whose text counts, in seconds: many who wait never make it unknown. As
/// long is an account waited for that the code host does not answer for,
/// while it answers for others: from then on its text does not count.
const TEXT_KEEP: i64 = 60 * 60;
/// The most accounts one sync asks about, the longest unasked first, so
/// accounts that cannot be read never keep the others from their turn. A hold
/// of one no sync has asked about yet counts.
pub const ASKED_MAX: usize = 20;

/// The most asks beside that may fail when a sync got no answer to its own:
/// they are for accounts answered before, then for the people of the list,
/// and tell whether the code host answers at all.
const TRIED_MAX: usize = 3;

/// What is known of one account.
#[derive(Clone, Copy, Default)]
struct Asked {
    /// When it was asked about last.
    at: i64,
    /// Its standing as last answered, and when.
    said: Option<(i64, Standing)>,
    /// [`Kept::up`] at the first ask without an answer since, and at the last.
    silent: Option<(i64, i64)>,
    /// The code host refused its login as none.
    refused: bool,
}

#[derive(Default)]
struct Kept {
    by: BTreeMap<String, Asked>,
    /// The seconds through which the code host answered, as the syncs that
    /// had to ask saw it: an outage or a spent budget adds none.
    up: i64,
    /// The last such sync, when it was answered.
    up_at: Option<i64>,
    /// Who closed each closed ticket asked about, with the time it closed.
    shut: BTreeMap<u64, (i64, Shut)>,
    /// How often each of those with no answer that read was asked about.
    tried: BTreeMap<u64, u32>,
}

/// What closed a ticket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shut {
    /// A merged change of this project, or a commit.
    Change,
    By(Account),
    /// The code host names nobody, or something that says nothing.
    Unsaid,
}

/// The most closed tickets one milestones pass asks the closer of. The rest
/// wait for the next pass.
pub const CLOSED_ASKED_MAX: usize = 20;

/// What closed each of `tickets`, given with the time it closed: one that is
/// not in the answer waits for the next pass. Each is asked about until an
/// answer reads, [`CLOSED_ASKED_MAX`] of them now, those asked about least
/// often first. None when the code host did not answer.
pub async fn closers(q: &QueueSite, tickets: &BTreeMap<u64, i64>) -> Option<BTreeMap<u64, Shut>> {
    let kept = || q.holders.0.lock().unwrap_or_else(PoisonError::into_inner);
    let due: Vec<TicketKey> = {
        let Kept { shut, tried, .. } = &mut *kept();
        shut.retain(|n, (at, _)| tickets.get(n) == Some(at));
        let waits = |n: &u64| tickets.contains_key(n) && !shut.contains_key(n);
        tried.retain(|n, _| waits(n));
        let mut due: Vec<u64> = tickets.keys().copied().filter(waits).collect();
        due.sort_by_key(|n| tried.get(n));
        let keys = due.into_iter().filter_map(std::num::NonZeroU64::new);
        let keys = keys.map(TicketKey::Number);
        keys.take(CLOSED_ASKED_MAX).collect()
    };
    let (mut failed, mut unread) = (None, None);
    if !due.is_empty() {
        let got = blocking(&q.site, WORKSHOP_MILESTONES, move |h| {
            Ok(h.tickets(&Actor::Ours(Scope::Read))?
                .several_with_closers(&due))
        });
        let got = got.await.unwrap_or_else(|o| {
            failed = Some(o);
            Vec::new()
        });
        for (key, got) in got {
            let shut = match got {
                Ok(c) if !c.merged.is_empty() => Shut::Change,
                Ok(c) => match c.closer {
                    Some(Closer::Account(a)) => Shut::By(a),
                    Some(Closer::Change { merged: true, .. } | Closer::Commit(_)) => Shut::Change,
                    // A change of another project is no word of this one's.
                    _ => Shut::Unsaid,
                },
                Err(Outcome::NotFound) => Shut::Unsaid,
                Err(o @ Outcome::Unread(_)) => {
                    let n = number_of(&key).unwrap_or_default();
                    if o != Outcome::Unread(Unread::Cut) {
                        *kept().tried.entry(n).or_default() += 1;
                        unread = Some(o);
                        continue;
                    }
                    // Nor will the next pass read it.
                    let what = format!("who closed #{n} is not known, so who opened it decides");
                    eprintln!("industry-workshop: {}", outcome_says(&what, &o));
                    Shut::Unsaid
                }
                Err(o) => {
                    failed = Some(o);
                    continue;
                }
            };
            if let Some((n, at)) = number_of(&key).and_then(|n| Some((n, *tickets.get(&n)?))) {
                kept().shut.insert(n, (at, shut));
            }
        }
    }
    if let Some(o) = unread {
        let what = "who closed some closed tickets could not be read, so they wait";
        eprintln!("industry-workshop: {}", outcome_says(what, &o));
    }
    if let Some(o) = failed {
        let what = "who closed the closed tickets could not be read, so no milestone changes";
        eprintln!("industry-workshop: {}", outcome_says(what, &o));
        return None;
    }
    let kept = kept();
    Some(kept.shut.iter().map(|(n, s)| (*n, s.1.clone())).collect())
}

/// What the code host said of each account that holds a ticket of one
/// repository and is not on the factory's list, wrote what makes an epic, or
/// wrote or closed a closed ticket. One not asked about for [`TEXT_KEEP`] is
/// forgotten. With it, when each open ticket was last asked for with all of
/// its notes to look for a hold, whatever came of it.
#[derive(Clone, Default)]
pub struct Holders(Arc<Mutex<Kept>>, Arc<Mutex<BTreeMap<u64, i64>>>);

impl Holders {
    pub(crate) fn tried(&self) -> MutexGuard<'_, BTreeMap<u64, i64>> {
        self.1.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whose hold counts, of the accounts asked about, in lower case, as a sync
/// read it at `at`. An account in neither set is not known, and its hold
/// counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Judged {
    pub at: i64,
    pub counted: BTreeSet<String>,
    pub strangers: BTreeSet<String>,
    /// The standing of each account that the code host said in the last
    /// [`TEXT_KEEP`] seconds, for whose text counts (`whose_text`).
    pub standings: BTreeMap<String, Standing>,
    /// The accounts with no such answer whose text does not count: their
    /// login was refused as none, or they were waited for in vain.
    pub silent: BTreeSet<String>,
}

fn lasts() -> i64 {
    KEEP + SYNC_EVERY.as_secs() as i64
}

impl Judged {
    /// It, while it may be used at `now`: an answer's time and one sync's,
    /// so while no sync succeeds every hold counts again.
    pub fn at(&self, now: i64) -> Option<&Judged> {
        (0..lasts()).contains(&(now - self.at)).then_some(self)
    }
}

/// How `login` stands to `who`'s project. A login with no account has no
/// standing.
pub fn standing_of(who: &mut dyn Identity, login: &str) -> Got<Standing> {
    let standing = match who.account_by_login(&Login::new(login)).map(|a| a.id) {
        Ok(Some(id)) => who.standing(&id),
        Ok(None) => return Ok(Standing::None),
        Err(o) => Err(o),
    };
    match standing {
        Err(Outcome::NotFound) => Ok(Standing::None),
        got => got,
    }
}

/// Whose hold on one of `items` counts, of the people not among `allowed`:
/// one the code host says may set labels, or did not answer about in the
/// last [`KEEP`] seconds. Those with no such answer are asked about.
pub async fn judge(
    q: &QueueSite,
    items: &[WorkItem],
    allowed: &BTreeSet<String>,
    now: i64,
) -> Judged {
    let texts = items.iter().flat_map(whose_text::accounts);
    let mut who: BTreeSet<String> = items.iter().flat_map(ticket::holders).collect();
    who.extend(texts.filter_map(|a| ticket::person(Some(a))));
    standings(q, who, allowed, now).await
}

/// What the code host says of `who`, in lower case, but for those among
/// `allowed`, as [`judge`] asks it.
pub async fn standings(
    q: &QueueSite,
    mut who: BTreeSet<String>,
    allowed: &BTreeSet<String>,
    now: i64,
) -> Judged {
    who.retain(|l| !allowed.iter().any(|a| same_login(a, l)));
    let kept = || q.holders.0.lock().unwrap_or_else(PoisonError::into_inner);
    let within = |t: i64, keep: i64| (0..keep).contains(&(now - t));
    let fresh = |t: i64| within(t, KEEP);
    let mut due: Vec<(Option<i64>, String)> = {
        let mut kept = kept();
        kept.by
            .retain(|l, a| who.contains(l) || within(a.at, TEXT_KEEP));
        let said = |l: &String| kept.by.get(l).and_then(|a| a.said);
        let answered = |l: &String| said(l).is_some_and(|(t, _)| fresh(t));
        let asked = |l: String| (kept.by.get(&l).map(|a| a.at), l);
        let due = who.into_iter().filter(|l| !answered(l));
        due.map(asked).collect()
    };
    due.sort();
    due.truncate(ASKED_MAX);
    if !due.is_empty() {
        let due: Vec<String> = due.into_iter().map(|(_, l)| l).collect();
        let first = due[0].clone();
        let sure = |a: &Asked| a.said.is_some_and(|(_, s)| s > Standing::None);
        let others: Vec<String> = {
            let kept = kept();
            let known = kept.by.iter().filter(|(l, a)| sure(a) && !due.contains(l));
            let known = known.map(|(l, _)| l).take(TRIED_MAX);
            // A program has no standing to be asked for.
            let people = allowed.iter().filter(|l| !l.ends_with("[bot]"));
            known.chain(people).take(ASKED_MAX).cloned().collect()
        };
        let got = blocking(&q.site, WORKSHOP_SYNC, move |h| {
            let mut who = h.identity(&Actor::Ours(Scope::Read))?;
            let (mut out, mut spent) = (Vec::new(), false);
            for l in due {
                let got = standing_of(&mut *who, &l);
                // A spent budget answers none of the rest either.
                spent = matches!(got, Err(Outcome::Spent { .. }));
                out.push((got, l));
                if spent {
                    break;
                }
            }
            // An account with no standing may be one that is not there: that
            // answer says nothing of the ask for a standing.
            let sure = |got: &Got<Standing>| matches!(got, Ok(s) if *s > Standing::None);
            let up = if spent || out.iter().any(|(got, _)| sure(got)) {
                Some(!spent)
            } else if out.iter().any(|(got, _)| got.is_err()) {
                let mut failed = 0;
                let mut tried = others.iter().map_while(|l| {
                    let got = standing_of(&mut *who, l);
                    failed += usize::from(got.is_err());
                    (failed < TRIED_MAX).then_some(got)
                });
                Some(tried.any(|got| sure(&got)))
            } else {
                // Each was answered, and none is a sign: the wait goes on.
                None
            };
            Ok((out, up))
        })
        .await;
        let (got, up) = got.unwrap_or_else(|o| (vec![(Err(o), first)], Some(false)));
        let mut kept = kept();
        if let Some(up) = up {
            let since = kept.up_at.map_or(0, |t| (now - t).clamp(0, lasts()));
            kept.up += if up { since } else { 0 };
            kept.up_at = up.then_some(now);
        }
        let up = kept.up;
        for (answer, l) in got {
            let a = kept.by.entry(l.clone()).or_default();
            a.at = now;
            match answer {
                Ok(s) => (a.said, a.silent, a.refused) = (Some((now, s)), None, false),
                Err(o) => {
                    a.silent = Some((a.silent.map_or(up, |s| s.0), up));
                    a.refused = o == Outcome::Refused(Refusal::Invalid);
                    let what = format!("what {l} may do could not be read, so its hold counts");
                    eprintln!("industry-workshop: {}", outcome_says(&what, &o));
                }
            }
        }
    }
    let mut judged = Judged {
        at: now,
        ..Judged::default()
    };
    for (l, a) in &kept().by {
        let waited = a.silent.is_some_and(|(from, to)| to - from >= TEXT_KEEP);
        if let Some((_, s)) = a.said.filter(|(t, _)| within(*t, TEXT_KEEP)) {
            judged.standings.insert(l.clone(), s);
        } else if a.refused || waited {
            judged.silent.insert(l.clone());
        }
        match a.said.filter(|(t, _)| fresh(*t)) {
            Some((_, s)) if s < Standing::Triage => judged.strangers.insert(l.clone()),
            Some(_) => judged.counted.insert(l.clone()),
            None => false,
        };
    }
    judged
}
