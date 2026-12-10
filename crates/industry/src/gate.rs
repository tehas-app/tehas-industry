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
    /// What the factory's `tehas order --json` prints: the start order it
    /// holds.
    Order(String),
    /// The factory's `tehas order set --issues <issues> --only --reason
    /// <gate_client::ORDER_REASON> --json`: the queue's ranking (#1001). The
    /// gate adds `--only` and the reason itself, and no expiry, so a request
    /// names only the issues.
    OrderSet {
        name: String,
        issues: Vec<u64>,
    },
    /// The factory's `tehas order clear --json`.
    OrderClear(String),
    /// What the factory's `tehas plugin skills --chat <chat> --json`
    /// prints, with no skills for a factory without the feature or the
    /// command: what a chat host puts in its instructions.
    PluginSkills {
        name: String,
        chat: factory_api::ChatHost,
    },
    /// The factory's `tehas answer <issue> <choice> --by <login> --json`:
    /// a person's answer to the question an issue waits on, which the
    /// workshop names. The gate prints what tehas said as an
    /// `AnswerOutcome`.
    Answer {
        name: String,
        ask: factory_api::factory::AnswerAsk,
    },
    /// The factory's `tehas question <issue> --json`: the question an issue
    /// waits on and the choices it offers. The gate prints what tehas said
    /// as a `QuestionOutcome`.
    Question {
        name: String,
        issue: u64,
    },
    /// The same for an answer in words, `tehas answer <issue> --text -
    /// --by <login> --json`: the words come on the gate's standard input,
    /// never in the request, and go on to tehas's.
    AnswerWords {
        name: String,
        issue: u64,
        by: String,
    },
    /// The gate's `factory plugin-approve <p> <name> <commit>`: the
    /// person's code approval for that commit goes to the factory with
    /// the `dist/` hash and the account id of its code record, which the
    /// record holds and the request never names (spec
    /// `2026-12-07-plugin-page.md`, "What each factory runs"). The
    /// factory's approval command is the factory's and is still being
    /// built (tehas-factory#3301): the gate parses the word and refuses
    /// to run it until the vendored kit carries the command.
    PluginApprove {
        name: String,
        plugin: String,
        commit: String,
    },
}

/// Why the gate refuses `factory plugin-approve` to a factory whose
/// `tehas api --json` read as `api`. A factory without
/// [`factory_api::PLUGIN_FLEET`] is managed and takes no plugin approval
/// (spec `2026-12-07-plugin-page.md`, "What industry reads from a
/// factory"). One with it is refused all the same while the factory's
/// approval command is still being built (tehas-factory#3301): the gate
/// hands no approval over it cannot hand, and never passes one by.
pub fn plugin_approve_refused(api: &factory_api::Api) -> String {
    if !api.has(factory_api::PLUGIN_FLEET) {
        return format!(
            "the factory lacks {}, so it takes no plugin approval",
            factory_api::PLUGIN_FLEET
        );
    }
    "the factory's plugin approval command is still being built (tehas-factory#3301)".to_owned()
}

impl Gated {
    /// The factory the request names, None for one of the whole industry.
    pub fn factory(&self) -> Option<&str> {
        match self {
            Gated::Status | Gated::Live => None,
            Gated::Usage(n)
            | Gated::Drain(n)
            | Gated::Undrain(n)
            | Gated::Hold(n)
            | Gated::Api(n)
            | Gated::History(n)
            | Gated::FactoryStatus(n)
            | Gated::Order(n)
            | Gated::OrderClear(n)
            | Gated::Disk { name: n, .. }
            | Gated::Clean { name: n, .. }
            | Gated::IssueHistory { name: n, .. }
            | Gated::OrderSet { name: n, .. }
            | Gated::PluginSkills { name: n, .. }
            | Gated::Answer { name: n, .. }
            | Gated::Question { name: n, .. }
            | Gated::AnswerWords { name: n, .. }
            | Gated::PluginApprove { name: n, .. } => Some(n),
        }
    }

    /// What an order request asks of the factory. None for another request.
    pub fn order_ask(&self) -> Option<factory_api::factory::OrderAsk> {
        match self {
            Gated::Order(_) => Some(factory_api::factory::OrderAsk::Show),
            Gated::OrderClear(_) => Some(factory_api::factory::OrderAsk::Clear),
            Gated::OrderSet { issues, .. } => {
                Some(factory_api::factory::OrderAsk::Set(factory_api::OrderSet {
                    issues: issues.clone(),
                    only: true,
                    for_seconds: None,
                    reason: Some(gate_client::ORDER_REASON.to_owned()),
                }))
            }
            _ => None,
        }
    }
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
/// <p>`, `factory history <p> --issue <n>`, `factory order <p>`, `factory
/// order <p> clear`, `factory order <p> --issues <list> --only`, `factory
/// plugin-skills <p> --chat <c>` or `factory plugin-approve <p> <name>
/// <commit>` or `factory answer <p> <n> <choice> --by
/// <login>`, `factory answer <p> <n> --text - --by <login>` (the words on
/// standard input), `factory question <p> <n>`, with `<c>` one of obeya, wizard and assistant, `<choice>` a
/// word of `factory_api::factory::Choice`, `<n>` an issue number as the ticket pages take one: digits, no
/// leading zero, at most nine, and `<list>` distinct such numbers joined by commas, at most
/// `factory_api::ORDER_MAX`, or the empty word for the empty list. Words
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
        _ if command == gate_client::STATUS => Ok(Gated::Status),
        ["usage", "--json", p] => factory(p).map(Gated::Usage),
        _ if command == gate_client::LIVE => Ok(Gated::Live),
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
        ["factory", "order", p] => factory(p).map(Gated::Order),
        ["factory", "order", p, "clear"] => factory(p).map(Gated::OrderClear),
        ["factory", "order", p, "--issues", list, "--only"] => {
            let name = factory(p)?;
            let issues = factory_api::issue_list(list).ok_or_else(|| {
                format!(
                    "refused {}: {list:?} is not a list of issues",
                    shown(command)
                )
            })?;
            Ok(Gated::OrderSet { name, issues })
        }
        ["factory", "plugin-skills", p, "--chat", c] => {
            let name = factory(p)?;
            let chat = factory_api::ChatHost::from_word(c).ok_or_else(|| {
                format!(
                    "refused {}: {c:?} is not obeya, wizard or assistant",
                    shown(command)
                )
            })?;
            Ok(Gated::PluginSkills { name, chat })
        }
        ["factory", "plugin-approve", p, plugin, commit] => {
            let name = factory(p)?;
            let refused = |what: &str| format!("refused {}: {what}", shown(command));
            if !is_plugin_word(plugin) {
                return Err(refused(&format!(
                    "{plugin:?} is not a plugin name: a lower-case letter, then up to 11 lower-case letters or digits"
                )));
            }
            if !is_commit_word(commit) {
                return Err(refused(&format!(
                    "{commit:?} is not a full commit, 40 lower-case hex digits"
                )));
            }
            Ok(Gated::PluginApprove {
                name,
                plugin: (*plugin).to_owned(),
                commit: (*commit).to_owned(),
            })
        }
        ["factory", "answer", p, n, choice, "--by", by] => {
            let name = factory(p)?;
            let refused = |what: &str| format!("refused {}: {what}", shown(command));
            let issue =
                issue_number(n).ok_or_else(|| refused(&format!("{n:?} is not an issue number")))?;
            let choice = factory_api::factory::Choice::from_word(choice).ok_or_else(|| {
                refused(&format!("{choice:?} is not a choice tehas answer takes"))
            })?;
            let ask = factory_api::factory::AnswerAsk::new(issue, choice, by)
                .ok_or_else(|| refused(&format!("{by:?} is not an account name")))?;
            Ok(Gated::Answer { name, ask })
        }
        ["factory", "question", p, n] => {
            let name = factory(p)?;
            let issue = issue_number(n).ok_or_else(|| {
                format!("refused {}: {n:?} is not an issue number", shown(command))
            })?;
            Ok(Gated::Question { name, issue })
        }
        ["factory", "answer", p, n, "--text", "-", "--by", by] => {
            let name = factory(p)?;
            let refused = |what: &str| format!("refused {}: {what}", shown(command));
            let issue =
                issue_number(n).ok_or_else(|| refused(&format!("{n:?} is not an issue number")))?;
            // The words are read later; any will do to check the rest.
            let probe = factory_api::factory::Choice::Text("words".to_owned());
            factory_api::factory::AnswerAsk::new(issue, probe, by)
                .ok_or_else(|| refused(&format!("{by:?} is not an account name")))?;
            Ok(Gated::AnswerWords {
                name,
                issue,
                by: (*by).to_owned(),
            })
        }
        _ => Err(format!(
            "refused {}: only status --json, usage --json <project>, live --json, and factory drain, undrain, hold, api, disk [--full], clean [--dry-run], status, history, history --issue <n>, order, order clear, order --issues <list> --only, plugin-skills --chat <chat>, plugin-approve <name> <commit>, answer <n> <choice> --by <login>, answer <n> --text - --by <login> or question <n> of a project",
            shown(command)
        )),
    }
}

/// A plugin's name as the manifest takes one: a lower-case letter, then
/// up to 11 lower-case letters or digits
/// (`vendor/tehas/api/plugin-manifest.schema.json`).
fn is_plugin_word(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=12).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// A full commit, as a plugin's pin is written: 40 lower-case hex digits,
/// never a tag.
fn is_commit_word(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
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
