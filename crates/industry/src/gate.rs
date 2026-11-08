//! `industry millwright-gate`: the one command the workshop's SSH key may run on
//! the host (spec `2026-10-29-millwright-chat.md`, "Changing: industry").
//! What the workshop asked for arrives as `SSH_ORIGINAL_COMMAND`, text the workshop
//! wrote, so it is matched whole against the few forms allowed and never
//! handed to a shell.

/// A request the gate allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gated {
    /// What `industry status --json` prints.
    Status,
    /// The gateway's token totals of one factory, apart from `Status` so
    /// that a problem with the records cannot touch the factories panel. The
    /// factory is asked for by name, and the answer is built from its
    /// settings alone: a verb that read the host's whole `[gateway]` could
    /// print a factory the caller was not asking about.
    Usage(String),
    /// The gateway's tokens of the last seconds, a line a second for as long
    /// as the workshop reads, at most `LIVE_FOR`.
    Live,
    Drain(String),
    Undrain(String),
    /// The factory's hold note, as `hold::shown` prints it.
    Hold(String),
    /// What `tehas api --json` prints, for its features.
    Api(String),
    /// What the factory's disk holds: free and total, and with `full` where
    /// the space went.
    Disk {
        name: String,
        full: bool,
    },
    /// The factory's own cleaner, which holds a cycle's lock and takes only
    /// what the host can make again.
    Clean {
        name: String,
        dry_run: bool,
    },
    /// The factory's finished cycles, read a whole window at a time and kept
    /// under its history in the archive, for the achievements panel. No options:
    /// tehas chooses the range from the cursor this command keeps.
    History(String),
    /// What the factory's `tehas status --json` prints, for the ticket
    /// page's progress line: where each running cycle and planning turn is.
    FactoryStatus(String),
    /// What the factory's `tehas history --json --issue <n>` prints: one
    /// ticket's cycles and planning turns, for the same line. It reads the
    /// factory's store and keeps nothing, unlike `History`.
    IssueHistory {
        name: String,
        issue: u64,
    },
}

/// The exit code of a refusal, apart from 78 (settings) and 64 (arguments),
/// so the workshop can tell a request the gate will never allow from one that
/// failed.
pub const REFUSED: u8 = 77;

/// The longest `live --json` runs, so a reader that went away without closing
/// cannot keep it going.
pub const LIVE_FOR: std::time::Duration = std::time::Duration::from_secs(3600);

/// The request in `command`: exactly `status --json`, `usage --json <p>`,
/// `live --json`, `factory drain <p>`, `factory undrain <p>`,
/// `factory hold <p>`, `factory api <p>`, `factory disk <p> [--full]`,
/// `factory clean <p> [--dry-run]`, `factory history <p>` (no options: tehas
/// chooses the range from the cursor this command keeps), `factory status
/// <p>` or `factory history <p> --issue <n>`, with `<n>` an issue number as
/// the ticket pages take one: digits, no leading zero, at most nine. Words
/// are split on single spaces, with `<p>` one of the workshop's factories.
/// Anything else is refused, with what was refused.
pub fn parse(command: &str, chat: &settings::Workshop) -> Result<Gated, String> {
    let words: Vec<&str> = command.split(' ').collect();
    let factory = |name: &str| {
        if chat.factories.iter().any(|f| f == name) {
            Ok(name.to_owned())
        } else {
            Err(format!(
                "refused {}: {name:?} is not a factory of [workshop]",
                shown(command)
            ))
        }
    };
    match words.as_slice() {
        ["status", "--json"] => Ok(Gated::Status),
        ["usage", "--json", p] => factory(p).map(Gated::Usage),
        ["live", "--json"] => Ok(Gated::Live),
        ["factory", "drain", p] => factory(p).map(Gated::Drain),
        ["factory", "undrain", p] => factory(p).map(Gated::Undrain),
        ["factory", "hold", p] => factory(p).map(Gated::Hold),
        ["factory", "api", p] => factory(p).map(Gated::Api),
        ["factory", "disk", p] => factory(p).map(|name| Gated::Disk { name, full: false }),
        ["factory", "disk", p, "--full"] => factory(p).map(|name| Gated::Disk { name, full: true }),
        ["factory", "clean", p] => factory(p).map(|name| Gated::Clean {
            name,
            dry_run: false,
        }),
        ["factory", "clean", p, "--dry-run"] => factory(p).map(|name| Gated::Clean {
            name,
            dry_run: true,
        }),
        ["factory", "history", p] => factory(p).map(Gated::History),
        ["factory", "status", p] => factory(p).map(Gated::FactoryStatus),
        ["factory", "history", p, "--issue", n] => {
            let name = factory(p)?;
            let issue = issue_number(n).ok_or_else(|| {
                format!("refused {}: {n:?} is not an issue number", shown(command))
            })?;
            Ok(Gated::IssueHistory { name, issue })
        }
        _ => Err(format!(
            "refused {}: only status --json, usage --json <project>, live --json, and factory drain, undrain, hold, api, disk [--full], clean [--dry-run], status, history or history --issue <n> of a project",
            shown(command)
        )),
    }
}

/// An issue number as the ticket pages take one: digits, no leading zero,
/// from 1 to [`factory_api::ISSUE_MAX`].
fn issue_number(s: &str) -> Option<u64> {
    let digits = (1..=9).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !digits || s.starts_with('0') {
        return None;
    }
    s.parse()
        .ok()
        .filter(|n| (1..=factory_api::ISSUE_MAX).contains(n))
}

/// The longest request shown in the log, so a long one cannot flood it.
const SHOWN: usize = 200;

/// `command` as the log shows it: quoted with its control characters escaped,
/// so a newline in it cannot forge a second log line, and cut to `SHOWN`.
pub fn shown(command: &str) -> String {
    let cut: String = command.chars().take(SHOWN).collect();
    let more = if cut.len() < command.len() { "..." } else { "" };
    format!("{cut:?}{more}")
}
