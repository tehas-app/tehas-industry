//! `Site::until` on GitHub: a view whose handles stop at its deadline, past
//! which every call answers a timeout that was never sent, a kept or given
//! token too; and health's law of that deadline, run against the view.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tehas_ports::fake::NoticeLog;
use tehas_ports::laws::{self, health::Wiring};
use tehas_ports::{
    Act, Actor, At, BlueprintNo, BoardAsk, Bound, Covers, Depth, HostId, Mark, Outcome, Passing,
    PersonKey, Realm, Scope, Secret, Sent, Site, SiteId, TicketKey, Token, TokenStore,
};
use testing::TestDir;

use super::super::bridge::blocking;
use super::super::ledger::FileLedger;
use super::super::site::{self, GitHub};
use super::{C, REPO, rig, sent};

fn timeout() -> Outcome {
    Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    }
}

/// A time of the site's clock, `secs` from now.
fn from_now(secs: i64) -> At {
    At::new(net::now() + secs)
}

/// What `view`'s identity handle for `by` answers for a token of
/// `Scope::Read`, asked inside a pass of the site itself.
async fn token_of_view(site: &Arc<GitHub>, view: Arc<dyn Site>, by: Actor) -> Result<(), Outcome> {
    blocking(site, C, move |_| {
        view.identity(&by, C)?.token(Scope::Read).map(|_| ())
    })
    .await
}

#[tokio::test]
async fn past_the_deadline_a_kept_token_is_not_answered() {
    let r = rig(|_| {});
    let kept = Token::new(Secret::new("ghs_keptinthestore"), from_now(3600));
    r.tokens
        .keep(&Covers::Site(SiteId::new(REPO)), Scope::Read, &kept);
    let past = r.site.until(from_now(0));
    let answer = token_of_view(&r.site, past, Actor::Ours(Scope::Full)).await;
    assert_eq!(answer, Err(timeout()));
    // The site itself still answers it, from the store.
    let site: Arc<dyn Site> = r.site.clone();
    let answer = token_of_view(&r.site, site, Actor::Ours(Scope::Full)).await;
    assert_eq!(answer, Ok(()));
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn past_the_deadline_a_given_token_is_not_answered() {
    let r = rig(|_| {});
    let given = Token::new(Secret::new("ghs_givenbythewizard"), from_now(3600));
    r.keyring.give(PersonKey::new("wizard"), given, Scope::Read);
    let past = r.site.until(from_now(-5));
    let answer = token_of_view(&r.site, past, Actor::Given(PersonKey::new("wizard"))).await;
    assert_eq!(answer, Err(timeout()));
    assert_eq!(r.requests(), 0);
    assert_eq!(r.told(), 0, "a timeout signs nobody out");
}

#[tokio::test]
async fn past_the_deadline_every_identity_call_times_out_with_no_request() {
    let r = rig(|_| {});
    let view = r.site.until(from_now(0));
    let answers = blocking(&r.site, C, move |_| {
        let mut h = view.identity(&Actor::Ours(Scope::Full), C)?;
        Ok([
            h.me().map(|_| ()),
            h.token(Scope::Full).map(|_| ()),
            h.token_over(Scope::Read, &[super::project(REPO)])
                .map(|_| ()),
            h.account_by_login(&tehas_ports::Login::new("someone"))
                .map(|_| ()),
        ])
    })
    .await
    .expect("the handle");
    for answer in answers {
        assert_eq!(answer, Err(timeout()));
    }
    assert_eq!(r.requests(), 0);
    assert!(r.site.meter().is_empty());
}

#[tokio::test]
async fn a_view_before_its_deadline_answers_and_shares_the_meter() {
    let r = rig(|_| {});
    let view = r.site.until(from_now(3600));
    let answer = token_of_view(&r.site, view, Actor::Ours(Scope::Full)).await;
    assert_eq!(answer, Ok(()));
    assert_eq!(r.fake.mints(), 1);
    assert!(
        !r.site.meter().is_empty(),
        "the view counts in the site's meter"
    );
}

#[tokio::test]
async fn a_views_deadline_never_falls_after_until() {
    let r = rig(|_| {});
    let until = from_now(1);
    // `until` is a whole second of the clock, so it is at most a second
    // from now: the deadline, read below the second, is no later.
    let latest = Instant::now() + Duration::from_secs(1);
    assert!(r.site.until_at(until).deadline() <= latest);
}

#[tokio::test]
async fn a_far_until_answers_as_the_site_itself() {
    let r = rig(|_| {});
    let far = r.site.until_at(At::new(i64::MAX));
    assert!(far.deadline() <= r.site.deadline());
    let answer = token_of_view(&r.site, far, Actor::Ours(Scope::Full)).await;
    assert_eq!(answer, Ok(()));
}

#[tokio::test]
async fn a_view_of_a_view_keeps_the_earlier_deadline() {
    let r = rig(|_| {});
    let later_then_past = r.site.until(from_now(3600)).until(from_now(-5));
    let past_then_later = r.site.until(from_now(-5)).until(from_now(3600));
    for view in [later_then_past, past_then_later] {
        let answer = token_of_view(&r.site, view, Actor::Ours(Scope::Full)).await;
        assert_eq!(answer, Err(timeout()));
    }
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_handle_made_before_the_view_keeps_its_own_deadline() {
    let r = rig(|_| {});
    let site = Arc::clone(&r.site);
    let (before, after) = blocking(&r.site, C, move |_| {
        let mut before = site.identity(&Actor::Ours(Scope::Full), C)?;
        let view = site.until(from_now(0));
        let mut after = view.identity(&Actor::Ours(Scope::Full), C)?;
        Ok((
            before.token(Scope::Read).map(|_| ()),
            after.token(Scope::Read).map(|_| ()),
        ))
    })
    .await
    .expect("both handles");
    assert_eq!(before, Ok(()));
    assert_eq!(after, Err(timeout()));
    assert_eq!(r.fake.mints(), 1);
}

#[tokio::test]
async fn a_pass_over_a_view_stops_at_its_deadline() {
    let r = rig(|_| {});
    let view = r.site.until_at(from_now(0));
    let answer = blocking(&view, C, |h| {
        h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Read)
    })
    .await;
    assert_eq!(answer.map(|_| ()), Err(timeout()));
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_setup_past_its_deadline_times_out_on_every_site() {
    let r = rig(|_| {});
    let one = site::setup(Arc::clone(&r.site)).until(from_now(0));
    let answer = blocking(&r.site, C, move |_| {
        one.identity(Realm::CodeHost, &Actor::Ours(Scope::Full), C)?
            .token(Scope::Read)
            .map(|_| ())
    })
    .await;
    assert_eq!(answer, Err(timeout()));

    let code_host = rig(|o| o.realms = vec![Realm::CodeHost]);
    let tickets: Arc<dyn Site> = r.site.clone();
    let links = Arc::new(tehas_ports::SameItem);
    let split = site::split(Arc::clone(&code_host.site), tickets, links)
        .expect("a split setup")
        .until(from_now(0));
    let answer = blocking(&code_host.site, C, move |_| {
        split
            .identity(Realm::CodeHost, &Actor::Ours(Scope::Full), C)?
            .token(Scope::Read)
            .map(|_| ())
    })
    .await;
    assert_eq!(answer, Err(timeout()));
    assert_eq!(r.requests() + code_host.requests(), 0);
}

/// The code host's handle, reached from the site and from a pass, stops at
/// their deadline with no request; before it, both reach the same reads.
#[tokio::test]
async fn the_code_host_is_reached_from_the_site_and_a_pass_under_their_deadline() {
    let r = rig(|_| {});
    let view = r.site.until(from_now(0));
    let from_site = blocking(&r.site, C, move |_| {
        view.code_host(&Actor::Ours(Scope::Full), C)?
            .facts()
            .map(|_| ())
    })
    .await;
    assert_eq!(from_site, Err(timeout()));
    let past = r.site.until_at(from_now(0));
    let from_pass = blocking(&past, C, |h| {
        h.code_host(&Actor::Anonymous)?.facts().map(|_| ())
    })
    .await;
    assert_eq!(from_pass, Err(timeout()));
    assert_eq!(r.requests(), 0);
    assert!(r.site.meter().is_empty());

    // Before the deadline, both routes read: one request each.
    let facts = || super::reads::Q::Get(super::REPO_PATH.to_owned());
    let sample = include_str!("samples/repo.json");
    let p = super::reads::played(vec![
        facts().step(super::reads::ok(sample)),
        facts().step(super::reads::ok(sample)),
    ]);
    let site = Arc::clone(&p.site);
    let names = blocking(&p.site, C, move |h| {
        let by_site = site.code_host(&Actor::Ours(Scope::Full), C)?.facts()?;
        let by_pass = h.code_host(&Actor::Ours(Scope::Full))?.facts()?;
        Ok((by_site.name, by_pass.name))
    })
    .await
    .expect("both reads");
    assert_eq!(names.0, names.1);
    p.all_asked();
}

/// The tickets and blueprints handles, reached from the site and from a
/// pass, stop at their deadline with no request.
#[tokio::test]
async fn tickets_and_blueprints_are_reached_from_the_site_and_a_pass_under_their_deadline() {
    let r = rig(|_| {});
    let key = TicketKey::Number(std::num::NonZeroU64::MIN);
    let no = BlueprintNo::new(1).expect("a number");
    let view = r.site.until(from_now(0));
    let (k, at) = (key.clone(), Depth::Cut { notes: 0 });
    let from_site = blocking(&r.site, C, move |_| {
        let by = Actor::Ours(Scope::Full);
        Ok([
            view.tickets(&by, C)?.ticket(&k, at, None).map(|_| ()),
            view.blueprints(&by, C)?.blueprint(no, at).map(|_| ()),
        ])
    })
    .await
    .expect("both handles");
    let past = r.site.until_at(from_now(0));
    let from_pass = blocking(&past, C, move |h| {
        let by = Actor::Anonymous;
        Ok([
            h.tickets(&by)?.ticket(&key, at, None).map(|_| ()),
            h.blueprints(&by)?.blueprint(no, at).map(|_| ()),
        ])
    })
    .await
    .expect("both handles");
    for answer in from_site.into_iter().chain(from_pass) {
        assert_eq!(answer, Err(timeout()));
    }
    assert_eq!(r.requests(), 0);
    assert!(r.site.meter().is_empty());
}

/// The board and the ticket and blueprint writes, reached from the site
/// and from a pass, stop at their deadline with nothing sent: a write's
/// read before it and the write alike.
#[tokio::test]
async fn the_board_and_the_writes_are_reached_from_the_site_and_a_pass_under_their_deadline() {
    let r = rig(|_| {});
    let key = TicketKey::Number(std::num::NonZeroU64::MIN);
    let no = BlueprintNo::new(1).expect("a number");
    let approve = Mark::Act(Act::Approve);
    let ask = BoardAsk::new(Depth::Cut { notes: 0 });
    let bound = Bound::new(10).expect("a bound");
    let view = r.site.until(from_now(0));
    let (k, a, m, b) = (key.clone(), ask.clone(), approve.clone(), bound);
    let from_site = blocking(&r.site, C, move |_| {
        let by = Actor::Ours(Scope::Full);
        Ok([
            view.board(&by, C)?.open_work(&a, b).map(|_| ()),
            view.ticket_writes(&by, C)?.mark(&k, &m),
            view.blueprint_writes(&by, C)?
                .comment(no, "a note", &[])
                .map(|_| ()),
        ])
    })
    .await
    .expect("every handle");
    let past = r.site.until_at(from_now(0));
    let from_pass = blocking(&past, C, move |h| {
        let by = Actor::Ours(Scope::Full);
        Ok([
            h.board(&by)?.open_work(&ask, bound).map(|_| ()),
            h.ticket_writes(&by)?.mark(&key, &approve),
            h.blueprint_writes(&by)?
                .comment(no, "a note", &[])
                .map(|_| ()),
        ])
    })
    .await
    .expect("every handle");
    for answer in from_site.into_iter().chain(from_pass) {
        assert_eq!(answer, Err(timeout()));
    }
    assert_eq!(r.requests(), 0);
    assert!(r.site.meter().is_empty());
}

/// Health's law of the deadline against GitHub's view: a ticket read past
/// the deadline sends nothing and answers `Timeout` with nothing sent, and
/// the handle made before the view reads the fake's ticket. Only those
/// deadline claims bind here. `GitHub` is not wired to a `health::Watch`
/// yet, so the site never writes this ledger or tells this sink, and the
/// law's health claims (no `Unavailable` told, the host healthy) pass
/// whatever the site does. They bind once `Watch` is wired into `GitHub`
/// with this ledger and sink.
#[tokio::test]
async fn health_past_the_deadline_raises_no_unavailable() {
    let r = rig(|_| {});
    let ticket = super::issues::one(super::issues::Issue::new(1).json());
    r.fake.with(|mut s| {
        s.pages = vec![serde_json::from_str(&ticket).expect("a ticket answer")];
        s
    });
    let dir = TestDir::new("gh-until-law");
    let ledger = Arc::new(FileLedger::new(
        dir.path(),
        Arc::new(|| At::new(net::now())),
    ));
    let sink = Arc::new(NoticeLog::new());
    let site = Arc::clone(&r.site);
    let fake = Arc::clone(&r.fake);
    let law = blocking(&r.site, C, move |_| {
        let host = HostId::new("github.com");
        let requests = || sent(&fake);
        Ok(laws::health::past_the_deadline_raises_no_unavailable(
            &*site,
            &Actor::Ours(Scope::Full),
            &TicketKey::Number(std::num::NonZeroU64::MIN),
            from_now(0),
            Wiring {
                ledger: ledger.as_ref(),
                sink: sink.as_ref(),
                host: &host,
                requests: &requests,
            },
        ))
    })
    .await
    .expect("the pass");
    assert_eq!(law, Ok(()));
    assert!(r.requests() > 0, "the handle made before the view read");
}
