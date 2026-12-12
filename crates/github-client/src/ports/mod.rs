//! tehas's ports, answered for GitHub: industry's GitHub adapter, grown here
//! in place of the raw calls (plan I4, the bridge decision of #1673).
//! What it answers is tehas-ports' types, never a status, a header or
//! GitHub's own words. A consumer outside the crate names only `blocking`
//! (over any `Site`) or `off_runtime`, the `Handles` a pass makes, its
//! caller's name, `app_site`, the site of a program that acts as the App
//! alone, `GhLogin`, the site of an operator's tool, `Program`, what a
//! program's sites share, and `text`'s items, the adapter's reading of its
//! own wire text, named here; the rest stays private.
//!
//! The foundation (I4, slice 2):
//! - `site`: `GitHub`, the `Site` of one project, its meter and the
//!   `Setup` it is wired into, alone or as the code host of a split.
//! - `bridge`: `blocking`, the one way an async caller reaches a handle,
//!   and `Pass`, which makes a pass's handles.
//! - `wire`: one request out, live, recorded or played back, bounded by
//!   the pass's deadline.
//! - `outcome`: GitHub's answers as `Outcome`.
//! - `pools`: which budgets a request draws on.
//! - `tokens`: `Tokens`, a `TokenStore` in memory.
//! - `keyring`: `Keyring`, people's credentials and given tokens.
//! - `identity`: the identity handle, with the factory's tokens.
//! - `replay`: the recorder and the player of the adapter's tests.
//! - `callers`: the names the meter counts callers under.
//! - `words`: the label of each of tehas's marks and how each marker is
//!   written (slice 1).
//!
//! Slice 3: `ledger`, the file `Ledger` of one trust domain; `notices`, its
//! one-line notices; `health`, the watch over both.
//!
//! Slice 7: `blocking` and `Handles` for a consumer.
//! Slice 4b: the code host reads a change whole and a filter of bodies,
//! through `app_site`, the adapter's own site.
//! Slice 9: `board`, the joined reads (`Board`) on slices 4 and 5's
//! handle and mappings, and `board_cache`, what it keeps between reads.
//! The routes: `Site::board` and a pass's `board` reach `Work` on the
//! site's one cache (`Shared::board_cache`), and the ticket and blueprint
//! writes (slice 8) reach `Items` telling that cache of each write.
//! Slice 10: `code_host_writes`, the code host's writes on slice 4's
//! handle, telling the same cache of each write; `Site::code_host_writes`
//! and a pass's reach it.
//! Slice 14: `deltas`, the tickets', blueprints' and changes' deltas from
//! a cursor of the adapter's own, for the millwright's index; `Handles`
//! gives a consumer the board, identity, blueprints and ticket writes.
//! Slice 13, the loop: `Program`, the ledger, notices and tokens one
//! program's sites share, each site keeping GitHub's health in that
//! ledger; `off_runtime`, the bridge for a consumer that holds its sites
//! through tehas-ports alone; and `LOOP`, its caller.
//!
//! Slice 7: `blocking` and `Handles` for a consumer.
//! Slice 4b answers `change` and a filter of bodies through the adapter's
//! site, and its interim reads went.
//! Slice 12: `search`, `Tickets::search`; `Actor::Operator` on a site
//! built by `operator_site`, the millwright's `file-issue`; and the
//! ticket writes and identity reached from `Handles`, which the
//! millwright's `file-issue` files through,
//! with `holds_marker` and `same_title` for their checks. The operator is
//! never ours: `AccountKind::Ours` is the App's bot account, by its type
//! and numeric id, and nothing the operator's credential reads or makes.
//!
//! Slice 16, the millwright's last verbs: `gh_login`, the operator's
//! credential as `gh` holds it (`GhLogin`, which builds `operator_site`),
//! moved here from the millwright's `Gh`; `CodeHost::activity` and
//! `open_changes`' activity, each change's timeline in one question; and
//! the operator's code host writes of a change's title, body and marks.
//! Slice 21: `Tickets::find_marked`, and `OM`, the caller of `industry om`,
//! which files field reports through the ticket writes; `handoff`, the
//! reading of pi-rukas's handoff marker, which is no port marker.
//!
//! Slice 22b: `command_site` and `on_own_runtime`, the site and the bridge
//! of a program that runs and exits (a host command, the fleet's laptop
//! tool), acting as the App, the operator or no one (`Reach`); the
//! operator's arm of the code host's writes, `open_change`, which slice
//! 23's preparation took back with the fleet's pull request; and the App's
//! setup (`crate::setup`), which is not a port.
//! Slice 20a, the workshop's sign-in and tokens: `SignInClient`, a site's
//! side of GitHub's web flow, which `Identity::sign_in_link` and
//! `signed_in` go through; `Program::person_site`; `WORKSHOP_SIGN_IN` and
//! `WORKSHOP_TOKENS`.
//!
//! Slice 17, the workshop's ticket page and press: `person_site`, the site
//! of a program that acts as the App and as its signed-in people, and
//! `People`, the keys their user tokens are held under; a pass's `board`
//! from `Handles`; and a person's or given credential GitHub refuses on
//! any port is dropped at once (`Handle::exchange`), so the next handle
//! for it answers `SignedOut` with no request.
//!
//! Slice 18, the workshop's queue: `Program::person_site` and
//! `Program::queue_site`, so a workshop's ticket pages and its sync share
//! one ledger, one set of notices and one board cache; `KeptReads`, the
//! sync's reuse of a kept read of the open work; the callers
//! `WORKSHOP_SYNC` and `WORKSHOP_ACHIEVEMENTS`; and `milestone_of`, the
//! adapter's reading of a 1.0 milestone number as a target.
//!
//! Slice 19, the workshop's milestones: `TicketWrites::set_target`
//! (`link_writes`); `target_of`, a milestone's number as its target, the
//! inverse of `milestone_of`; `WORKSHOP_MILESTONES`; and one cell for the
//! App's bot id per App in a `Program`, so every site of the program takes
//! the id as soon as any of them reads it.
//!
//! Slice 23: `text`, the adapter's reading and writing of its own wire
//! text (`mark_of`, `label_of`, `markers_of`, `read`, `blocked`, `write`),
//! for what still holds GitHub's text outside a port's read; it was the
//! crate's `legacy` module. Its items are named through `ports` (#1985).
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no production caller yet: the consumers move onto the ports later in I4"
    )
)]

mod blueprint_writes;
mod blueprints;
mod edit_writes;
// `Tickets::filed_by`: a person's issues since a time (I4 slice 20b).
mod filed_by;
mod link_writes;
// The board and the cache of its reads (slice 9).
mod board;
mod board_cache;
mod bridge;
mod callers;
mod code_host;
// The code host's writes (slice 10).
mod code_host_writes;
// The three deltas: tickets, blueprints and changes since a cursor (slice
// 14).
mod deltas;
mod gh_login;
// pi-rukas's handoff marker, read as industry's own (slice 21).
mod handoff;
mod identity;
mod issue_reads;
// `Tickets::kinds`: the project's issue types (#1736).
mod keyring;
mod kinds;
// The reader of markers; text's 1.0 project markers read through it
// (slice 5b).
pub(crate) mod marker_text;
// The writer of markers, the reader's inverse, and the writes of the
// tickets and blueprints ports (slice 8).
mod marker_write;
mod outcome;
mod person_tokens;
mod pools;
mod replay;
// The REST and GraphQL shapes the write and read modules share (IND-B65).
mod rest_shapes;
// `Tickets::search` (slice 12).
mod search;
mod site;
mod ticket_writes;
mod tickets;
mod tokens;
mod wire;
// The adapter's reading and writing of its own wire text, for what holds
// GitHub's text outside a port's read (I4 slice 23, from `legacy`); its
// readers name its items through `ports` (#1985).
mod text;
// `text` reads labels and the blocked marker's word through it (slice 6).
pub(crate) mod words;
// The ledger, its health and its notices, wired into every site a
// `Program` builds (slice 13).
mod health;
mod ledger;
mod notices;

#[cfg(test)]
mod tests;

pub(crate) use wire::Fault;

// What a consumer outside this crate names (I4 slice 7): the one way into
// the ports, the handles a pass makes, the
// consumers' callers, and the site of a program that acts as the App.
pub use board::KeptReads;
pub use bridge::{Handles, blocking_on as blocking, off_runtime, on_own_runtime, prepare_labels};
pub use callers::{
    FILE_ISSUE, HOST, LOOP, MILLWRIGHT, MILLWRIGHT_RELEASE, OM, WORKSHOP_ACHIEVEMENTS,
    WORKSHOP_MILESTONES, WORKSHOP_PAGE, WORKSHOP_REPORT, WORKSHOP_SIGN_IN, WORKSHOP_SYNC,
    WORKSHOP_TOKENS, WORKSHOP_WIZARD,
};
pub use deltas::{Of as DeltaOf, resume_cursor};
pub use gh_login::{GhLogin, api_root, gh_files};
pub use handoff::{Handoff, handoff, names_handoff};
pub use ledger::WAIT as LEDGER_WAIT;
pub use person_tokens::{
    DeviceClient, DeviceCode, Fresh, Kept, PersonTokens, Polled, RENEW_LEFT, TokenFault, due,
    person_tokens,
};
pub use site::{People, Program, Reach, SignInClient, app_site, command_site, person_site};
pub use text::{blocked, label_of, mark_of, markers_of, read, write};

/// The most a page of GitHub's REST lists asks for.
pub(crate) const REST_PAGE: u32 = 100;

/// The query of page `page` of a REST list, `per` a page.
pub(crate) fn per_page(per: u32, page: u32) -> String {
    format!("?per_page={per}&page={page}")
}

/// Whether `text` may not go into a ticket's text or a note as it stands:
/// it holds a marker of tehas's or industry's, in any form, which the
/// adapter writes alone (`marker_write::foreign_text`). A consumer asks
/// it before any request, so such a text is refused with nothing sent.
pub fn holds_marker(text: &str) -> bool {
    marker_write::foreign_text(text)
}

/// The numeric id of the App's bot account, `<slug>[bot]`, as
/// `Identity::me` reads it on `site` as the factory's account (one pass of
/// `blocking` under `caller`): what a program gives its sites as `bot`, so
/// an account is `AccountKind::Ours` by its type and id, never its login.
/// `Unread(Malformed)` when the answer names no bot account of the App's.
pub async fn bot_id(
    site: &std::sync::Arc<dyn tehas_ports::Site>,
    caller: tehas_ports::Caller,
) -> tehas_ports::Got<u64> {
    use self::issue_reads::MALFORMED;
    use tehas_ports::{AccountKind, Actor, Scope};
    let me = blocking(site, caller, |h| {
        h.identity(&Actor::Ours(Scope::Read))?.me()
    })
    .await?;
    let id = me
        .id
        .as_ref()
        .and_then(|i| i.as_str().parse::<u64>().ok())
        .filter(|id| *id != 0);
    match (me.kind, id) {
        (AccountKind::Ours, Some(id)) => Ok(id),
        _ => Err(MALFORMED),
    }
}

/// The number of the milestone a target names on GitHub, where a target is
/// a milestone and its id that number (`link_writes`): for a 1.0 store,
/// and the milestones' pass, which still keep milestones by number, so the
/// consumer never parses a target's id itself. None for an id that is no
/// such number.
pub fn milestone_of(target: &tehas_ports::TargetId) -> Option<u64> {
    let text = target.as_str();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// The target a milestone's number names on GitHub: the inverse of
/// [`milestone_of`], for a consumer that holds only the number (a 1.0
/// store, a request body), so it never writes a target's id itself. A
/// number GitHub never gives (0) names a target no read answers, so a write
/// to it is `NotFound`.
pub fn target_of(number: u64) -> tehas_ports::TargetId {
    tehas_ports::TargetId::new(number.to_string())
}

/// Whether a title GitHub answered is the title sent, as the adapter's
/// writes compare them (`link_writes::same_text`).
pub fn same_title(answered: &str, sent: &str) -> bool {
    link_writes::same_text(answered, sent)
}
