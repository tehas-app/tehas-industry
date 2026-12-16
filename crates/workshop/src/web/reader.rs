//! The workshop's read gate (tehas-app/tehas-industry#2943): a page or a
//! file of a factory follows that factory's repository, the way the Obeya
//! room's check does. A page of a public repository answers without a
//! sign-in at all. A page of a private repository keeps the sign-in gate,
//! and answers only a person who may read the repository. What GitHub
//! cannot tells refuses as well, so a page never answers on a guess. The
//! releases view and its JSON follow their repository too, by the owner's
//! ruling on the open question of the ticket.

use std::collections::BTreeSet;

use super::*;
use workshop_auth::Served;
use workshop_sync::obeya::NOT_A_READER;

/// The factories this workshop is on for, as the gate's [`ticket_acts::Env`]
/// sees them: the board's word, never Obeya's, since the pages stand
/// whether or not Obeya is on for a factory (#2943).
struct OnFor(BTreeSet<String>);

impl Served for OnFor {
    fn serves(&self, factory: &str) -> bool {
        self.0.contains(factory)
    }
    fn not_on(&self) -> &'static str {
        NOTHING_HERE
    }
}

/// The factory whose page or file `parts` is, when the read gate answers
/// it: the one owner of the rule's road, read by the gate's own table and
/// by the door's layer that asks [`App::page_gate`] (#2943). A path that
/// names no factory (the landing page, the whole chat, the usage file of
/// every factory, the room) is no one repository's page: the sign-in's
/// tail keeps it, as it keeps the sign-in's own arms. The machine roads
/// that name a factory hold their own doors before this is asked: the
/// millwright's queue arm, the senders' messages, health and the files the
/// pages load, Obeya's annex routes, and a factory site, which holds no
/// session at all (#816).
pub(super) fn page_factory(site: &Site, parts: &[&str]) -> Option<String> {
    let named = |f: &str| (!f.is_empty()).then(|| f.to_owned());
    match site {
        Site::Industry => match parts {
            ["factory", f] => named(f),
            [
                "factory",
                f,
                "milestones" | "milestones.json" | "releases" | "releases.json" | "usage.json"
                | "live",
            ] => named(f),
            ["f", f, "t", _] => named(f),
            ["chat", f] => named(f),
            ["api", f, "ticket", _, ..] => named(f),
            _ => None,
        },
        Site::Chat => match parts {
            [f, "ticket", _] => named(f),
            ["chat", f] => named(f),
            ["api", f, "ticket", _, ..] => named(f),
            ["api", f, "lines" | "events" | "queue" | "waits"] => named(f),
            _ => None,
        },
        Site::Host(f) => match parts {
            ["ticket", _] | ["api", "ticket", _, ..] => Some(f.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the door's gate may stand aside for this request because the
/// read gate answers it: a GET of a factory's page whose repository this
/// workshop knows (#2943). The gate's table steps aside for what the gate
/// truly answers, and for nothing else: a factory the workshop does not
/// know keeps the tail's sign-in gate, as it always did, so the rule can
/// never open a door the sign-in kept shut.
pub(super) fn answers_get(app: &App, site: &Site, parts: &[&str], method: &Method) -> bool {
    *method == Method::GET
        && page_factory(site, parts)
            .is_some_and(|f| lock(&app.board.known).repos.contains_key(f.as_str()))
}

impl App {
    /// The door's read gate (#2943), asked by the gate's layer once the
    /// gate's own table passed the request: the response when the page of
    /// the factory the path names must not answer, None when it may. A
    /// public repository answers anyone, with no sign-in; a private one
    /// answers a signed-in reader only, refused as Obeya's gate refuses.
    /// A person the door holds no session of keeps the gate's own answer:
    /// the sign-in's page, or the sign-in's answer of a call. The page of
    /// the repository never answers on a guess: with no word from GitHub
    /// the check fails closed, and the page stays shut.
    /// The parts it reads are those the door's layer holds before the
    /// first wait, given over as owned values: the gate's future carries
    /// the method, the path and the headers across the call to GitHub,
    /// never the body's handle.
    pub(super) async fn page_gate(
        &self,
        headers: HeaderMap,
        path: String,
        method: Method,
    ) -> Option<Response<Out>> {
        let path = path.as_str();
        let auth = self.auth.get()?;
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("");
        let site = self.site_of(host)?;
        // A factory site holds no session and an annex's view site is
        // answered before the gate: neither is read through this rule, as
        // neither ever passed the gate (#816, #2528).
        if matches!(site, Site::Factory(_) | Site::AnnexView(_)) {
            return None;
        }
        // The dispatcher's 400 of a path that is not plain keeps its
        // place before the rule, as before every exemption.
        if !plain_path(path) {
            return None;
        }
        // Obeya's routes hold their own read gate, at its annex door alone.
        if site == Site::Industry && obeya_door(path) {
            return None;
        }
        // The rule is about reading. A press keeps the sign-in's gate and
        // the standing of its own person, checked where it is taken.
        if method != Method::GET {
            return None;
        }
        let f = page_factory(&site, &site::segments(path))?;
        let f = f.as_str();
        let repos = lock(&self.board.known).repos.clone();
        if !repos.contains_key(f) {
            // No repository of the workshop's for that name: the arm
            // itself answers it, as it answers a name it has no factory
            // for.
            return None;
        }
        let on = OnFor(lock(&self.board.known).factories.clone());
        let env = ticket_acts::Env {
            kept: &self.obeya_kept,
            people: self.people(),
            store: &self.store,
            repos: &repos,
            sites: self.tickets.get().map(|t| &t.sites),
            access: &on,
            now: now(),
        };
        let here = self.tail_here(auth, &site);
        let cookie = headers.get(header::COOKIE).and_then(|c| c.to_str().ok());
        let Some(person) = here
            .as_deref()
            .and_then(|h| auth.person_at(h, cookie, now()))
        else {
            // Nobody is signed in: public stays public, and only GitHub's
            // own word of a public repository opens a page. With the word
            // of a private one, and with no word at all, the gate's own
            // answer stands as it did before the rule: the sign-in's page,
            // or the sign-in's answer of a call. No page of the repository
            // answers on a guess.
            return match ticket_acts::repo_public(&env, f).await {
                Ok(true) => None,
                Ok(false) | Err(_) => Some(
                    self.gate_tail(auth, &site, path, &headers)
                        .unwrap_or_else(not_found),
                ),
            };
        };
        // Signed in: the page answers the person who may read the
        // repository, and refuses one who may not as Obeya's gate refuses.
        // What GitHub cannot tell of the person is no page either: the
        // check fails closed, as the Obeya gate's does.
        match ticket_acts::can_read(&env, &person, f).await {
            Ok(true) => None,
            Ok(false) => Some(error(StatusCode::FORBIDDEN, NOT_A_READER)),
            Err(r) => {
                if r.signed_out {
                    auth.end_login(&person.login);
                }
                Some(replied(r.status, StatusCode::BAD_GATEWAY, &r.body))
            }
        }
    }
}
