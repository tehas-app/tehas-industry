//! The names the meter counts industry's callers under, one per consumer
//! and what it asks for: `program.what`. A consumer names its calls with
//! one of these as it moves onto the ports (plan I4), so a meter row says
//! who spent a budget without reading a call's path.

use tehas_ports::Caller;

/// The engineer's pass: merged changes, scores and findings.
pub const ENGINEER: Caller = Caller::new("engineer.pass");
/// The millwright's pass over a factory's queue and stopped runs.
pub const MILLWRIGHT: Caller = Caller::new("millwright.pass");
/// The millwright's `file-issue`: a finding searched for, filed or
/// commented on in the backlog, and a component's visibility.
pub const FILE_ISSUE: Caller = Caller::new("millwright.file-issue");
/// The millwright's release of a factory's product.
pub const MILLWRIGHT_RELEASE: Caller = Caller::new("millwright.release");
/// The workshop's sync of a factory's queue and the pass over its tickets'
/// fields. Public because the workshop's sync names its passes with it
/// (I4 slice 18).
pub const WORKSHOP_SYNC: Caller = Caller::new("workshop.sync");
/// The workshop's read of a factory's closed tickets for the achievements
/// panel (I4 slice 18).
pub const WORKSHOP_ACHIEVEMENTS: Caller = Caller::new("workshop.achievements");
/// The workshop's milestones: a factory's pass over its milestones, its
/// tags and its version bump, and a person's press on the Milestones view
/// or Obeya's releases. Public because the workshop names its passes and
/// presses with it (I4 slice 19).
pub const WORKSHOP_MILESTONES: Caller = Caller::new("workshop.milestones");
/// A workshop page a person opened, and what they pressed on it. Public
/// because the workshop's ticket pages name it (slice 17).
pub const WORKSHOP_PAGE: Caller = Caller::new("workshop.page");
/// A person's sign-in to the workshop. Public because the workshop's
/// sign-in names it (slice 20a).
pub const WORKSHOP_SIGN_IN: Caller = Caller::new("workshop.sign-in");
/// The tokens the workshop keeps for pi, the settings pull, the patrol and
/// the ticket wizard (slice 20a).
pub const WORKSHOP_TOKENS: Caller = Caller::new("workshop.tokens");
/// The ticket wizard's and Obeya's calls as a person: who they are to a
/// factory's repository, a ticket filed, withdrawn or changed, a filing's
/// parts and its problem mark, and who may answer the millwright. Public
/// because the workshop's wizard routes name it (I4 slice 20b).
pub const WORKSHOP_WIZARD: Caller = Caller::new("workshop.wizard");
/// A debug output filed as an issue by a person, in Obeya's repository, and
/// the ticket history read for it. Public because the workshop's report
/// route names it (I4 slice 20b).
pub const WORKSHOP_REPORT: Caller = Caller::new("workshop.report");
/// The ticket wizard, as its given token.
pub(crate) const WIZARD: Caller = Caller::new("wizard.ticket");
/// The concierge's gate and its tools' reads, anonymous.
pub(crate) const CONCIERGE: Caller = Caller::new("concierge.gate");
/// industry-loop's poll of the factories' queues and reviews. Public
/// because the loop names no adapter: main.rs hands it this name, so the
/// meter's rows keep one spelling.
pub const LOOP: Caller = Caller::new("industry-loop.poll");
/// industry's om intake: a field report found by its marker, filed, or
/// raised on the issue it was filed as. Public because `industry om` names
/// its passes with it (I4 slice 21).
pub const OM: Caller = Caller::new("industry.om");
/// A host command: a factory's creation, adoption or settings pull, an
/// upgrade's release read, a laptop's bootstrap. Public because the host's
/// commands name it (slice 22b).
pub const HOST: Caller = Caller::new("industry-host.command");

/// Every caller name, for the test that keeps them apart.
pub(crate) const ALL: &[Caller] = &[
    ENGINEER,
    MILLWRIGHT,
    FILE_ISSUE,
    MILLWRIGHT_RELEASE,
    WORKSHOP_SYNC,
    WORKSHOP_ACHIEVEMENTS,
    WORKSHOP_MILESTONES,
    WORKSHOP_PAGE,
    WORKSHOP_SIGN_IN,
    WORKSHOP_TOKENS,
    WORKSHOP_WIZARD,
    WORKSHOP_REPORT,
    WIZARD,
    CONCIERGE,
    LOOP,
    OM,
    HOST,
];
