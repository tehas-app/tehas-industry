//! Industry's settings, read from the settings directory (spec, "What is kept, and
//! where"):
//!
//! `industry factory add`, `factory set` and `pool set` write into this
//! directory; the change is committed in the operator's settings repository.
//!
//! ```text
//! industry.toml                  the pools and the sizes
//! factories/<project>/
//!   factory.toml                 the factory's tag, pool, size and priority
//!   instance.env, models.json,   its tehas instance directory, as in tehas's
//!   settings.json (optional)     instances/<name>/
//! ```
//!
//! ```toml
//! # industry.toml
//! [github]
//! app_id = 123456        # the one GitHub App industry acts as, for every
//!                        # factory, the workshop, millwright and the engineer.
//!                        # Its key is the secret INDUSTRY_GITHUB_APP_KEY, the
//!                        # base64 of its .pem; the installation is looked up
//!                        # per repository. Required once a factory is named
//!
//! [backend]
//! kind = "incus"         # how factories' machines are reached; incus only, so far
//! user = "tehas"         # the factory's user on its machine
//! release_repo = "tehas-app/tehas"  # optional, this is the default: factories are
//!                        # installed from that repository's signed releases
//! platform = "git@github.com:janit/tehas.git"  # instead of release_repo: the
//!                        # development path, a checkout cloned here at the tag
//! image = "images:ubuntu/26.04"                # optional, this is the default
//!
//! [pool.main]
//! ceiling = 4            # the most cycles running at once in the pool
//! max_wait = 86400       # seconds; optional, this is the default
//! stuck_after = 1800     # seconds, a whole number of 30 s loop turns;
//!                        # optional, this is the default. A factory with
//!                        # room and issues in line that starts nothing for
//!                        # longer is reported stuck
//! servers = []           # the gateway's model servers, tried in order; empty
//!                        # until an operator fills them in. A factory on
//!                        # industry's models, the workshop, millwright and the
//!                        # concierge each need at least one. A server may say
//!                        # which models it takes, models = ["coder"]: a call
//!                        # for a model goes only to the servers that take it,
//!                        # and every model a factory or service of the pool
//!                        # runs on needs one. Unset, it takes every model
//!
//! [pool.main.budget]     # optional: none by default. What the pool may
//! tokens_per_day = 4000000 # spend on industry's models in a UTC day or in a
//!                        # calendar month, one of the two. A factory at it
//!                        # starts no new cycle (spec, "Limits, later")
//!
//! [alerts]               # optional; a factory's own [alerts] keys win
//! pause_after = "2h"     # optional, this is the default; or "off"
//! freeze_after = "90m"   # optional, this is the default; or "off"
//!
//! [size.small]
//! cpus = 4
//! memory_gib = 8
//! concurrency = 1        # the factory's TEHAS_MAX_CYCLES, set by industry
//!
//! [models]               # optional; needs [gateway]. The model of each pi-rukas
//! default = "qwen3.8-flash-next" # role, for every factory on industry's models:
//! developer = "coder"    # models of industry's models.json, each offered by
//!                        # one provider. Keys: default (PI_ENSEMBLE_SUBAGENT_*),
//!                        # developer, ops, explore, adversarial_developer and
//!                        # code_review_specialist (PI_ENSEMBLE_MODEL_<ROLE>
//!                        # and _PROVIDER_<ROLE>). Industry appends those lines
//!                        # to the instance.env it pushes, so the factory's own
//!                        # copy must not set them. Without default, the
//!                        # factory's instance.env names its subagent model
//!
//! # factories/<project>/factory.toml
//! tag = "v0.8.0"
//! pool = "main"
//! size = "small"
//! priority = "high"      # high, normal or low; optional, normal by default
//! wip = 4                # optional; the most cycles running and pull requests
//!                        # awaiting review at once, 1 to 100. Industry sends
//!                        # it as part of the factory's `tehas limit`. None
//!                        # by default: no cap of industry's own
//! public = true          # optional; the dashboard without the login (front)
//!
//! [budget]               # optional: none by default. What this factory may
//! tokens_per_day = 500000 # spend on industry's models in a UTC day or in a
//!                        # calendar month, one of the two. Both it and its
//!                        # pool's budget hold: at either it starts no new
//!                        # cycle (spec, "Limits, later")
//!
//! [alerts]               # optional: industry.toml's [alerts], or these defaults.
//! pause_after = "2h"     # taking no new work this long is the `paused` alert
//! freeze_after = "90m"   # work waiting and nothing moved this long is `frozen`,
//!                        # and one ticket holding this long is `held-by-one`.
//!                        # A span (1m to 30d, in s, m, h or d) or "off"
//!
//! [models]               # optional: industry.toml's [models], key by key.
//! code_review_specialist = "arex-2" # The same keys. A factory with its own
//!                        # models.json takes only these, from that file
//!
//! [machine]              # optional; what the image lacks, kept over a rebuild
//! packages = ["sqlite3"] # apt packages installed on the machine
//! ssh_keys = ["ssh-ed25519 AAAA... name"] # may log in as the factory's user:
//!                        # sshd, keys only, that user only. These public keys
//!                        # are all of its authorized_keys
//!
//! [remanufacture]        # optional; how `industry remanufacture count`
//! depth = 2              # splits the product into modules: a module is a
//!                        # directory this many levels deep, 1 to 6, 2 by
//!                        # default (crates/x, src)
//! ```
//!
//! The front proxy's part of `industry.toml` is optional for every other
//! command, and read by [`front`]:
//!
//! ```toml
//! [front]
//! domain = "example.org"         # dashboards at <project>.example.org
//! listen = "127.0.0.1:8400"      # plain HTTP; Caddy in front holds the certificates
//! ```
//!
//! The workshop's part is optional too: a millwright session per factory named
//! there, read by `industry-workshop`, which also serves the chat and the
//! landing page. Each factory it names needs
//! `millwright.env` (and, by the skill, `millwright.md`) in its directory. Its
//! MCP server is industry's to switch on: `TEHAS_MCP` is refused there, and
//! `TEHAS_MCP_KEYS` and `TEHAS_MCP_DASHBOARD_KEYS` in any factory. A
//! factory's `millwright.env` may set its schedule:
//! `MW_PASS_MINUTES` (1 to 120, wins over `pass_minutes` for that factory),
//! `MW_IMPROVE_HOURS` and `MW_TRIAGE_HOURS` (each 1 to 168), and
//! `MW_PASS_MAX_AGE`, the seconds after which the loop reports its
//! millwright stopped (from one pass interval to 86400; three intervals when
//! unset), and `MW_COMMAND_TIMEOUT`, the seconds one shell command of its
//! session may run before the workshop kills it (10 to 3600; 600 when
//! unset). Any other value is refused.
//!
//! ```toml
//! [workshop]
//! listen = "0.0.0.0:8490"
//! factories = ["acme-web"]       # the factories with a session
//! pass_minutes = 10              # optional, this is the default; 1 to 120
//! shift_hours = 8                # optional, this is the default; 1 to 24
//! shift_context_tokens = 56000   # optional, this is the default; 16000 up,
//!                                # below the model's contextWindow less 16384;
//!                                # that window must be at least 49491
//! model = "qwen3.8-flash-next"   # a model of industry's models.json
//! pool = "main"                  # the gateway pool its model calls go through
//! vision_model = "qwen3.8-vl"    # optional, a model of models.json whose input
//!                                # has "image": it reads images attached in the
//!                                # ticket chats; unset, OCR reads them alone
//! url = "http://industry.tehas"  # optional, the landing site as a browser
//!                                # reaches it: an origin named `industry`
//! tickets = "managed"            # optional, "labels" (the default) or
//!                                # "managed"; a factory's own wins
//! wizard = true                  # optional, false by default: the ticket
//!                                # wizard on each factory's dashboard; a
//!                                # factory's own wins
//! obeya = true                   # optional, false by default: Obeya, the
//!                                # factory's big room; a factory's own wins
//! terminal_chat = true           # optional, false by default, experimental:
//!                                # `tehas chat <n>` on a factory signs in
//!                                # and chats about its tickets
//!
//! [workshop.senders.work-session] # optional, a program that may message
//! factories = ["acme-web"]       # these sessions; each of [workshop]
//! ```
//!
//! A sender's key is a secret, [`sender_key_env`] of its name
//! (`INDUSTRY_WORKSHOP_SENDER_WORK_SESSION`), never a setting (spec
//! `2026-11-01-chat-messages.md`, "Senders").
//!
//! `[foreman]`, the name of `[workshop]` before the rename, is still read as
//! it, with a warning, in industry.toml and in a factory's `factory.toml`;
//! beside `[workshop]` it is refused. `[chat]`, the name before that, is
//! refused (`docs/plans/2026-11-07-workshop-rename.md`). Each
//! `INDUSTRY_WORKSHOP_*` secret falls back to its `INDUSTRY_FOREMAN_*` name
//! the same way ([`renamed_secret`]).
//!
//! Industry acts as the one app of `[github]`, so these are read and ignored,
//! each with a warning ([`obsolete`]): `[workshop]` and `[concierge]`
//! `app_id`, `installation` and `login`, `[millwright] login`, `[front]
//! client_id`, a factory's `TEHAS_GITHUB_APP_INSTALLATION`, `TEHAS_BOT_LOGIN`
//! and `TEHAS_MILLWRIGHT_LOGIN`, and the secrets of the per-role apps.
//!
//! A factory's `factory.toml` may hold `[workshop]` with `tickets`, `wizard`,
//! `obeya`, `milestones` and `retract_links` only, to set them for that
//! factory (specs `2026-11-05-ticket-state.md`, `2026-11-06-ticket-wizard.md`
//! and `2026-11-12-release-target.md`). `milestones` says who keeps the
//! milestones ("Who keeps the milestones": `"industry"`, `"hand"` or
//! `"none"`, by default industry's when the tickets are managed and none when
//! they are kept by labels; see [`Milestones`]). `retract_links`, true by
//! default, says whether the workshop retracts a "blocked by" link the App
//! wrote that no blocked marker names any more (spec
//! `2026-11-05-ticket-state.md`, "Relationships"). It may also hold
//! `[release]`, the files that carry its version and the line in each that
//! holds it (see [`Release`]). Without `[release]` the workshop shows no release
//! buttons.
//!
//! The ticket wizard's part is optional, and needed once the wizard is on for
//! any factory. It needs `[workshop]`, which holds the sign-ins it uses, and
//! the workshop then needs `INDUSTRY_WIZARD_KEY` in industry's secrets.
//!
//! ```toml
//! [wizard]
//! listen = "0.0.0.0:8492"
//! url = "http://wizard.tehas"    # an origin, not on any dashboard's host
//! model = "qwen3.8-flash-next"   # a model of industry's models.json
//! pool = "main"                  # the gateway pool of its model calls
//!
//! [wizard.limits]                # optional, each one; these are the defaults
//! messages_per_10_minutes = 20   # per person
//! drafts_per_person = 10
//! filed_per_person_per_day = 5
//! tokens_per_factory_per_day = 2000000
//! messages_per_draft = 80
//! tokens_per_draft = 200000
//! ```
//!
//! Obeya's part is optional too, and needed once Obeya is on for any factory
//! (tehas-obeya's spec `2026-11-18-obeya.md`). It is checked as the wizard's
//! is: it needs `[workshop]` and `[gateway]`, shares millwright's pool, and
//! the workshop then needs `INDUSTRY_OBEYA_KEY` in industry's secrets.
//!
//! ```toml
//! [obeya]
//! listen = "0.0.0.0:8493"
//! url = "http://obeya.tehas"     # an origin, not the wizard's
//! model = "qwen3.8-flash-next"   # a model of industry's models.json
//! pool = "main"                  # the gateway pool of its model calls
//! attachments = false            # optional, this is the default
//! memory = "local"               # optional, "local" (the default) or "vipune"
//!
//! [obeya.limits]                 # optional, each one; these are the defaults
//! messages_per_10_minutes = 30   # per person
//! tokens_per_person_per_day = 2000000
//!
//! [obeya.release]                # needed by industry obeya create
//! tag = "v0.1.0"                 # the release of tehas-obeya industry runs
//! key = "obeya-minisign.pub"     # its minisign public key, a file in this repository
//! ```
//!
//! Obeya is released from its own repository, signed with its own key.
//! `[obeya.release]` pins the tag and names the public key's file, a path
//! inside the settings repository with no `..`. Both are the owner's to
//! set: `deploy/README.md`, "Obeya", has the steps.
//!
//! The industrial engineer's part is optional too, and read by
//! `industry-engineer` (spec `2026-11-09-cycle-scoring.md`, "Settings").
//! Without it nothing is scored. It needs `[gateway]`, which its model calls
//! go through, and `[workshop]`, whose App reads the merged pull requests.
//! The two models must be models of industry's `models.json` and must
//! differ, the pool must have model servers, and each factory named must be
//! one of `factories/`. Leaving `factories` out means every factory. A
//! factory may not be named `engineer` while the section is there: that is
//! its caller's name at the gateway.
//!
//! ```toml
//! [engineer]
//! score_model = "arex-2"             # a model of industry's models.json
//! check_model = "qwen3.8-flash-next" # another model of it, not score_model
//! pool = "main"                      # the gateway pool of its model calls
//! factories = ["acme-web"]           # optional: every factory when unset
//!
//! [engineer.limits]                  # optional; this is the default
//! tokens_per_day = 2000000           # what scoring may spend in a UTC day
//! ```
//!
//! No factory may be named `chat`, `industry`, `concierge`, `gateway`, `wizard`
//! or `obeya`: those are the chat's, the landing page's, the concierge's, the
//! gateway's, the ticket wizard's and Obeya's names under the domain.
//!
//! The concierge's part is optional too: a customer service bot for anonymous
//! visitors, read by `concierge create`. Everything in it fails closed. A
//! factory it names need not be in `factories/`: one that is, called managed,
//! must have the same `repo` as its `TEHAS_REPO`, takes its `mcp_url` from
//! `TEHAS_DOMAIN` unless it names one, and leaves its MCP server to industry,
//! so `TEHAS_MCP` is refused there too. The URL made from the domain is plain
//! http, which carries a key only to a local name ([`safe_hosts`]): a factory
//! whose domain is public names an `https://` `mcp_url`.
//!
//! ```toml
//! [concierge]
//! listen = "0.0.0.0:8491"
//! url = "https://concierge.example.org" # an origin; a tailnet name works too
//! address_header = "cf-connecting-ip"   # the one header that says who is asking
//! label = "Ask the concierge"           # optional, this is the default
//! model = "qwen3.8-flash-next"          # a model of industry's models.json
//! pool = "main"                         # the gateway pool of its model calls
//!
//! [concierge.limits]                    # optional, each one; these are the defaults
//! tokens_per_day = 500000
//! conversations_per_day = 100
//! filed_per_day = 5
//! messages_per_conversation = 12
//!
//! [concierge.factory.acme-web]          # a factory of factories/
//! repo = "acme/web"
//! dashboard = "https://acme-web.example.org"
//! mcp_url = "https://acme-web.example.org/mcp"  # its domain is public
//!
//! [concierge.factory.acme-site]         # or one this industry does not run
//! repo = "acme/site"
//! dashboard = "https://acme.example.org"
//! mcp_url = "https://acme.example.org/mcp"
//! ```
//!
//! The archive's part is optional too, and read by nothing yet. `dir` is where
//! industry writes the export of `tehas export`: the directory a factory's
//! history is copied into (spec `2026-10-17-industry.md`, "Backends", the
//! `archive` row, and epic #244). The command that copies it is planned, not
//! yet one of `industry factory`'s list, and will be the only one to refuse a
//! file without `[archive]`. When the section is here, `dir` must be an
//! absolute path: nothing checks further than that, so a reader of part 2
//! canonicalises it and checks the directory itself.
//!
//! ```toml
//! [archive]
//! dir = "/var/lib/industry/archive"
//! ```
//!
//! The disk guard's part is optional too: what `industry disk guard` reads
//! the host's disk against. The guard watches the file system that holds the
//! Incus storage pool `pool` (`incus storage get <pool> source`), not `/`.
//! Each step has a fire line, an undo line below it and a free-bytes floor:
//! it fires when the disk is above its line or the free bytes fall under its
//! floor, whichever comes first, and stays on until the disk is at or under
//! its undo line and the floor has the same margin of free bytes again (the
//! undo line's points of the disk). Without the margin a cycle writing near a
//! line would switch the step on and off every minute. Every key is optional;
//! these are the defaults. The lines rise from prune to hold and the floors
//! fall, and an undo line at or above its fire line is refused. The pause
//! step and its keys `pause_above`, `pause_undo` and `pause_free_bytes` are
//! gone (#828): on a low disk the factory's own cycle stop acts, and the
//! guard cleans the factory after it. The keys still load, are ignored, and
//! each is said in a note.
//!
//! ```toml
//! [disk]
//! pool = "default"
//! prune_above = 75
//! prune_undo = 70
//! prune_free_bytes = 34359738368 # 32 GiB
//! hold_above = 85
//! hold_undo = 80
//! hold_free_bytes = 17179869184  # 16 GiB
//! ```
//!
//! The warehouse is optional too: `url` is where the archive job posts each
//! factory's analytics copy (spec `2026-10-17-industry.md`, "The analytics
//! copy"). The copies wait in the archive, so `[warehouse]` needs
//! `[archive]`. The key is a secret, `INDUSTRY_WAREHOUSE_ARCHIVE_KEY`, and is
//! never written here. Without the section the copies wait and `industry
//! status` says that nothing takes them.
//!
//! ```toml
//! [warehouse]
//! url = "http://192.0.2.1:7480"
//! ```
//!
//! The apps industry deploys are optional too, and read by nothing yet: the
//! deploy and rollback commands that use them are later parts of epic #415.
//! Each `[[app]]` names one app: its repository, the one factory whose
//! machine it deploys to, and `schema_floor`, the oldest store schema a
//! release of it may run against. The floor is required, with no default, as
//! a default would widen what a deploy accepts. Only a deploy or a rollback
//! compares it with what a factory runs; [`load`] checks its shape alone. The
//! name names the app's credential layer, so it is no factory's and none of
//! industry's own, and no two apps share a factory.
//! A malformed `[[app]]` does not stop the load: that app is left out and
//! each of its defects is a note, as every program loads these settings.
//!
//! ```toml
//! [[app]]
//! name = "billing"
//! repo = "acme/billing"  # the app's repository, not the factory's TEHAS_REPO
//! factory = "acme-web"   # a factory of factories/
//! schema_floor = 3       # a whole number, 0 or more
//! ```
//!
//! The night guard's part is optional too, and read by `industry-patrol`
//! (spec `2026-11-08-night-guard.md`, "Settings"). Without it every patrol
//! command stops. `targets` are the repositories a patrol may scan, each
//! `owner/name` and named once; any other is refused. A repository that is
//! a factory's `TEHAS_REPO` is that factory's product, and is refused too
//! until the factory's own `[patrol] product = true` allows it.
//! `toolchain` is a Rust toolchain's folder, whose `bin` holds `cargo` and
//! `rustc`, readable by the scan's sandbox user. The scan builds a Rust
//! target with it to see what our code reaches. Without it every Rust
//! candidate's reach is unknown, which counts as reached.
//!
//! ```toml
//! [patrol]
//! targets = ["acme/tools", "acme/web"]
//! toolchain = "/opt/rust"  # optional, an absolute path
//!
//! # factories/<project>/factory.toml
//! [patrol]
//! product = false        # optional, false by default
//! ```
//!
//! Anything else missing or malformed is refused, with every problem listed, so a
//! command stops before it touches a machine (AGENTS.md rule 2). So is a
//! secret in an instance directory (rule 5). The values of a factory's
//! `instance.env` are the factory's to check: this crate holds no copy of its
//! rules. `industry` reads the settings an instance must set from the pulled
//! release's rules, and `factory create` asks the console of the factory's
//! own release about each value before it pushes the file (#809, #1034).
//! `TEHAS_REPO` is the one setting every load requires, since industry
//! builds its own GitHub API paths from it.

pub mod atomic;
pub mod bridge;
pub mod deploy_gate;
pub mod envfile;
pub mod release_parse;
pub mod safe_hosts;

pub use atomic::write_atomic;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use decision::Priority;
use serde::{Deserialize, Serialize};

/// The pool's waiting limit when it sets none: a day.
pub const MAX_WAIT_DEFAULT: i64 = 86_400;

/// How long a factory may have room and issues in line and start nothing
/// before it is reported stuck, when the pool sets none: sixty loop turns.
pub const STUCK_AFTER_DEFAULT: i64 = 1_800;

/// The loop's turn, which `stuck_after` is counted in: a threshold between
/// two turns is one the loop cannot cross on a turn.
const TURN: i64 = 30;

/// What a factory or a pool may spend on industry's models before industry
/// stops starting its cycles (spec, "Limits, later"). `None` everywhere is
/// no budget: nothing is refused.
///
/// A budget of 0 is refused at load, as a ceiling of 0 is: it would hold a
/// factory the gateway cannot serve, so drain it instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    /// Tokens spent in the UTC day. `Some` only when this is the day budget.
    pub tokens_per_day: Option<u64>,
    /// Tokens spent in the UTC calendar month. `Some` only when this is the
    /// month budget.
    pub tokens_per_month: Option<u64>,
}

impl Budget {
    /// Neither span set: the budgets of a factory or a pool that has none.
    pub fn is_none(&self) -> bool {
        self.tokens_per_day.is_none() && self.tokens_per_month.is_none()
    }
}

/// What `budget` is malformed about, if anything: one of the two spans, and
/// the tokens it names more than 0. `where_` names it in the problem.
fn budget_problems(where_: &str, budget: &Budget) -> Vec<String> {
    let mut problems = Vec::new();
    match (budget.tokens_per_day, budget.tokens_per_month) {
        (None, None) => return problems,
        (Some(_), Some(_)) => problems.push(format!(
            "{where_}: budget sets both tokens_per_day and tokens_per_month; a budget is one of them"
        )),
        (Some(0), _) | (_, Some(0)) => problems.push(format!(
            "{where_}: budget of 0 tokens starts nothing; drain the factory instead"
        )),
        _ => {}
    }
    problems
}

/// When `pause_after` is not set: a factory that takes no new work for two
/// hours is paused too long (tehas-industry#470).
pub const PAUSE_AFTER_DEFAULT: i64 = 2 * 3600;
/// When `freeze_after` is not set: work that waits while nothing moves for
/// ninety minutes is frozen.
pub const FREEZE_AFTER_DEFAULT: i64 = 90 * 60;

/// `[alerts]`, in industry.toml and in a factory's factory.toml, whose keys
/// win: how long a factory may take no new work (`pause_after`) and how long
/// work may wait while nothing moves (`freeze_after`), in seconds. `None` is
/// `"off"`: that alert is never raised for the factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alerts {
    pub pause_after: Option<i64>,
    pub freeze_after: Option<i64>,
}

impl Default for Alerts {
    fn default() -> Self {
        Alerts {
            pause_after: Some(PAUSE_AFTER_DEFAULT),
            freeze_after: Some(FREEZE_AFTER_DEFAULT),
        }
    }
}

/// `[alerts]` as written: each key a span such as `"2h"` or `"90m"`, or
/// `"off"`.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AlertsFile {
    pause_after: Option<String>,
    freeze_after: Option<String>,
}

/// A span of `[alerts]`: `off`, or a whole number and one of `s`, `m`, `h`
/// and `d`, at least one minute and at most 30 days. `Some(None)` is off;
/// `None` is not a span.
pub fn alert_span(s: &str) -> Option<Option<i64>> {
    if s == "off" {
        return Some(None);
    }
    let unit = match s.chars().last()? {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86_400,
        _ => return None,
    };
    let digits = &s[..s.len() - 1];
    if digits.is_empty() || digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds = digits.parse::<i64>().ok()? * unit;
    (60..=30 * 86_400)
        .contains(&seconds)
        .then_some(Some(seconds))
}

/// `file`'s keys over `base`'s, each checked; a key that is not a span is a
/// problem, said under `at`.
fn alerts_of(
    at: &str,
    base: Alerts,
    file: Option<&AlertsFile>,
    problems: &mut Vec<String>,
) -> Alerts {
    let Some(file) = file else {
        return base;
    };
    let mut span = |key: &str, value: Option<&String>, fallback: Option<i64>| {
        match value {
        None => fallback,
        Some(v) => alert_span(v).unwrap_or_else(|| {
            problems.push(format!(
                "{at}: alerts {key} {v:?} is not off or a span such as \"90m\" or \"2h\" (1m to 30d)"
            ));
            fallback
        }),
    }
    };
    Alerts {
        pause_after: span("pause_after", file.pause_after.as_ref(), base.pause_after),
        freeze_after: span(
            "freeze_after",
            file.freeze_after.as_ref(),
            base.freeze_after,
        ),
    }
}

/// The files a factory's directory may hold. `sandbox.Dockerfile` is the
/// product's layer on tehas's sandbox image, which tehas builds from the
/// instance directory (tehas's `host/docs/new-project.md`).
pub const FACTORY_FILES: [&str; 5] = [
    "factory.toml",
    "instance.env",
    "models.json",
    "settings.json",
    "sandbox.Dockerfile",
];
/// The millwright skill's files beside a factory's: allowed in its
/// directory, never copied to its instance.
pub const MILLWRIGHT_FILES: [&str; 2] = ["millwright.env", "millwright.md"];
/// `models.json` is not among them: a factory without one gets industry's,
/// pointed at the model gateway.
const REQUIRED: [&str; 2] = ["factory.toml", "instance.env"];

/// Industry's own `models.json`, beside `industry.toml`: the models every
/// factory gets unless it has its own.
pub const MODELS: &str = "models.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub backend: Backend,
    pub pools: BTreeMap<String, Pool>,
    pub sizes: BTreeMap<String, Size>,
    pub factories: BTreeMap<String, Factory>,
    /// The model gateway, when industry runs one.
    pub gateway: Option<Gateway>,
    /// Millwright, when industry runs it.
    pub millwright: Option<Millwright>,
    /// The workshop, when industry runs it.
    pub workshop: Option<Workshop>,
    /// The concierge, when industry runs it.
    pub concierge: Option<Concierge>,
    /// The ticket wizard, when industry runs it.
    pub wizard: Option<Wizard>,
    /// Obeya, when industry runs it.
    pub obeya: Option<Obeya>,
    /// The industry MCP server, when industry runs it (docs/mcp.md).
    pub mcp: Option<McpOptions>,
    /// The people who call the gateway from their own machines, by name.
    pub developers: BTreeMap<String, Developer>,
    /// The archive's directory, when industry sets one.
    pub archive: Option<Archive>,
    /// Where the analytics copies go, when industry sets one.
    pub warehouse: Option<Warehouse>,
    /// The industries and factories industry-fleet drives, when set.
    pub fleet: Option<Fleet>,
    /// The apps industry deploys, by name.
    pub apps: BTreeMap<String, App>,
    /// The repositories whose skills industry installs beside its release's,
    /// in the order `[[skills]]` names them.
    pub skills: Vec<SkillRepo>,
    /// What the night guard may patrol, when industry runs it.
    pub patrol: Option<Patrol>,
    /// The industrial engineer, when industry runs it.
    pub engineer: Option<Engineer>,
    /// The disk guard's lines. Always there: what `[disk]` does not set is
    /// [`Disk::default`].
    pub disk: Disk,
    /// `[models]`: the model of each role for every factory on industry's
    /// models; a factory's own `[models]` wins key by key.
    pub models: RoleModels,
    /// The GitHub App industry acts as, when `[github]` is there.
    pub github: Option<Github>,
    /// The settings that are no longer used, by name, once each. They loaded
    /// and were ignored; `notes` says each, and [`obsolete`] adds the secrets.
    pub obsolete: Vec<String>,
    /// What loaded but should change, one per line: a setting under an old
    /// name, say. Each command that loads the settings says them.
    pub notes: Vec<String>,
    /// The factories refused for their own files, by name, with every
    /// problem found in them. Only [`load_each`] gives settings with any: a
    /// refused factory is in no other field but the lists of industry.toml
    /// that name it, and nothing acts on it.
    pub refused: Refused,
}

/// The factories refused for their own files: each name with its problems.
pub type Refused = BTreeMap<String, Vec<String>>;

impl Settings {
    /// The login factory `name` posts as: its own app's when its
    /// `factory.toml` has `[github]`, else `industry`, industry's app's.
    pub fn bot_of(&self, name: &str, industry: &str) -> String {
        self.factories
            .get(name)
            .and_then(|f| f.app.as_ref())
            .map_or_else(|| industry.to_owned(), FactoryGithub::login)
    }

    /// How `factory`'s tickets are kept: its own `[workshop] tickets`, else
    /// industry's, else by labels.
    pub fn tickets(&self, factory: &str) -> Tickets {
        self.factories
            .get(factory)
            .and_then(|f| f.tickets)
            .or_else(|| self.workshop.as_ref().map(|f| f.tickets))
            .unwrap_or_default()
    }

    /// Who keeps `factory`'s milestones: its own `[workshop] milestones`,
    /// else industry when its tickets are managed, as every managed factory
    /// had before the key, else none.
    pub fn milestones(&self, factory: &str) -> Milestones {
        milestones_on(self.factories.get(factory), self.tickets(factory))
    }

    /// Whether `factory`'s dashboard shows the ticket wizard: its own
    /// `[workshop] wizard`, else industry's, else not.
    pub fn wizard(&self, factory: &str) -> bool {
        wizard_on(self.factories.get(factory), self.workshop.as_ref())
    }

    /// Whether the workshop retracts a "blocked by" link the App wrote on
    /// `factory`'s tickets that no blocked marker names any more: its own
    /// `[workshop] retract_links`, else yes. Only the App's own links are
    /// ever retracted, so it is on unless a factory holds it off, such as
    /// until a person has looked at what `industry queue check` says of it.
    pub fn retract_links(&self, factory: &str) -> bool {
        self.factories
            .get(factory)
            .and_then(|f| f.retract_links)
            .unwrap_or(true)
    }

    /// Whether `factory` has Obeya: its own `[workshop] obeya`, else
    /// industry's, else not.
    pub fn obeya(&self, factory: &str) -> bool {
        obeya_on(self.factories.get(factory), self.workshop.as_ref())
    }

    /// The optional parts industry runs, by section name, in the order the
    /// settings hold them: what the landing page and `industry status` list.
    /// A section is on when it is present, whatever it holds: a `[gateway]`
    /// with no servers is still on. Developers are on when one is named.
    /// A section [`load`] refused gives no settings at all, so nothing here
    /// is ever reported off for being malformed.
    pub fn features(&self) -> Vec<&'static str> {
        [
            ("gateway", self.gateway.is_some()),
            ("millwright", self.millwright.is_some()),
            ("workshop", self.workshop.is_some()),
            ("concierge", self.concierge.is_some()),
            ("wizard", self.wizard.is_some()),
            ("obeya", self.obeya.is_some()),
            ("mcp", self.mcp.is_some()),
            ("developers", !self.developers.is_empty()),
            ("archive", self.archive.is_some()),
            ("engineer", self.engineer.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect()
    }
}

fn milestones_on(factory: Option<&Factory>, tickets: Tickets) -> Milestones {
    factory.and_then(|f| f.milestones).unwrap_or(match tickets {
        Tickets::Managed => Milestones::Industry,
        Tickets::Labels => Milestones::None,
    })
}

fn wizard_on(factory: Option<&Factory>, workshop: Option<&Workshop>) -> bool {
    factory
        .and_then(|f| f.wizard)
        .or_else(|| workshop.map(|f| f.wizard))
        .unwrap_or(false)
}

fn obeya_on(factory: Option<&Factory>, workshop: Option<&Workshop>) -> bool {
    factory
        .and_then(|f| f.obeya)
        .or_else(|| workshop.map(|f| f.obeya))
        .unwrap_or(false)
}

/// `[fleet]` in industry.toml: the industries industry-fleet drives, and the
/// factories of each, in one table per industry.
///
/// ```toml
/// [fleet]
/// [fleet.acme]                 # an industry, by name
/// factories = ["acme-web"]     # each one a project under factories/
/// tag = "v0.10.2"              # optional: the release the rollout moves to
/// ```
///
/// An industry is a name and nothing more: every factory of this settings
/// tree is under one `factories/`, so there is no directory to check an
/// industry against. Each factory is checked against `factories/`, and a
/// factory is under one industry only, since two rollouts of one factory are
/// what the rollout lock exists to prevent. An industry named twice is a toml
/// error, a table defined twice. Without the section nothing reads it and
/// nothing else changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fleet {
    /// The industries, by name. Never empty, or [`load`] refused the file.
    pub industries: BTreeMap<String, FleetIndustry>,
}

/// One industry of [`Fleet`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetIndustry {
    /// Its factories, in the order written. Never empty, each a project of
    /// `factories/`, and none under another industry.
    pub factories: Vec<String>,
    /// The release its rollout moves to, when set. [`is_tag`] accepts it.
    pub tag: Option<String>,
}

/// `[disk]` in industry.toml: the lines `industry disk guard` reads the
/// host's disk against. The module doc says what each means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    /// The Incus storage pool whose file system is watched.
    pub pool: String,
    /// Prune what the host can make again.
    pub prune: DiskLine,
    /// Start no new cycle.
    pub hold: DiskLine,
}

/// One step's lines: percent of the file system in use, and free bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskLine {
    /// The step fires above this percent in use.
    pub above: u8,
    /// Once on, the step stays on until the disk is at or under this.
    pub undo: u8,
    /// The step fires when fewer bytes than this are free.
    pub free_bytes: u64,
}

const GIB: u64 = 1024 * 1024 * 1024;

impl Default for Disk {
    fn default() -> Disk {
        Disk {
            pool: "default".to_owned(),
            prune: DiskLine {
                above: 75,
                undo: 70,
                free_bytes: 32 * GIB,
            },
            hold: DiskLine {
                above: 85,
                undo: 80,
                free_bytes: 16 * GIB,
            },
        }
    }
}

/// `[archive]` in industry.toml: where a factory's archive is copied. The
/// module doc says who reads it and what is checked of `dir`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    /// Where the export is written. Absolute, or [`load`] refused the file;
    /// nothing else is checked, so a reader canonicalises it and checks the
    /// directory.
    pub dir: PathBuf,
}

/// `[warehouse]` in industry.toml: where the archive job posts the analytics
/// copies. The module doc says what needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warehouse {
    /// The warehouse's base URL, `http://` or `https://`, with no trailing
    /// slash: the job adds `/v1/analytics/<project>`.
    pub url: String,
}

/// `[patrol]` in industry.toml: the repositories the night guard may scan.
/// The module doc says how a factory's product is kept out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patrol {
    /// Each `owner/name`, once, in the order written.
    pub targets: Vec<String>,
    /// The Rust toolchain the scan builds with, an absolute path.
    pub toolchain: Option<PathBuf>,
}

/// A person who calls industry's models from their own machine (spec
/// `2026-11-02-developer-callers.md`): `[[developer]]` in industry.toml.
/// What they use counts toward `project`, a factory of `factories/`.
///
/// ```toml
/// [[developer]]
/// name = "alice"
/// project = "acme-web"
/// pool = "main"
/// ```
///
/// Their key for the gateway is [`developer_key_env`] in industry's secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Developer {
    pub name: String,
    pub project: String,
    pub pool: String,
}

/// A repository whose skills industry installs beside its release's
/// (spec `2026-11-05-skills-repos.md`): `[[skills]]` in industry.toml.
///
/// ```toml
/// [[skills]]
/// repo = "acme/skills"
/// ref = "v1.2.0"       # a tag, or a full 40-character commit
/// path = "skills"      # optional: the directory that holds the skills
/// ```
///
/// `ref` pins what is installed. A branch name is refused here when it is
/// plainly one, and the install refuses any ref that is neither a full
/// commit nor a tag of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillRepo {
    /// `owner/name` on GitHub, any owner.
    pub repo: String,
    /// A tag, or a full 40-character commit.
    pub git_ref: String,
    /// The directory in the repository that holds the skills; the root when
    /// unset.
    pub path: Option<String>,
}

impl SkillRepo {
    /// Whether `ref` is a full commit rather than a tag.
    pub fn pinned_by_commit(&self) -> bool {
        is_commit(&self.git_ref)
    }
}

/// A full commit: 40 lowercase hexadecimal characters.
pub fn is_commit(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The file beside the skills that says which repository put which skills
/// there, at which commit: one line per repository, `<repo> <commit> <ref>
/// <skill>...`. `industry upgrade` writes it; `industry status`, the
/// workshop's install and the shift record read it.
pub const SKILL_REPOS_FILE: &str = "REPOS";

/// One line of [`SKILL_REPOS_FILE`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledSkillRepo {
    pub repo: String,
    /// The full commit installed.
    pub commit: String,
    /// The `ref` of `[[skills]]` it was installed from: a tag, or the commit.
    pub git_ref: String,
    /// The skills it put in place, each a directory of that name.
    pub skills: Vec<String>,
}

/// A skill's name as it may stand beside the release's: a directory name of
/// letters, digits, `-`, `_` and `.`, not starting with `.`, and none of the
/// files kept beside the skills.
pub fn is_skill_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && s != "COMMIT"
        && s != SKILL_REPOS_FILE
}

/// The repositories [`SKILL_REPOS_FILE`] names. A line that does not hold a
/// repository, a full commit and good skill names is dropped, so nothing
/// half read is ever reported or installed as a skills repository.
pub fn installed_skill_repos(text: &str) -> Vec<InstalledSkillRepo> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            let repo = words.next()?;
            let commit = words.next()?;
            let git_ref = words.next()?;
            let skills: Vec<String> = words.map(str::to_owned).collect();
            (is_repo(repo)
                && is_commit(commit)
                && skills_ref_problem(git_ref).is_none()
                && skills.iter().all(|s| is_skill_name(s)))
            .then(|| InstalledSkillRepo {
                repo: repo.to_owned(),
                commit: commit.to_owned(),
                git_ref: git_ref.to_owned(),
                skills,
            })
        })
        .collect()
}

/// [`SKILL_REPOS_FILE`]'s text for `repos`.
pub fn skill_repos_text(repos: &[InstalledSkillRepo]) -> String {
    let mut t = String::from(
        "# The skills from other repositories, written by industry upgrade:\n# <repo> <commit> <ref> <skill>...\n",
    );
    for r in repos {
        t.push_str(&r.repo);
        t.push(' ');
        t.push_str(&r.commit);
        t.push(' ');
        t.push_str(&r.git_ref);
        for s in &r.skills {
            t.push(' ');
            t.push_str(s);
        }
        t.push('\n');
    }
    t
}

/// An app industry deploys to one factory's machine: `[[app]]` in
/// industry.toml. The module doc says what is checked.
///
/// ```toml
/// [[app]]
/// name = "billing"
/// repo = "acme/billing"
/// factory = "acme-web"
/// schema_floor = 3
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// The app's own repository, `owner/name`.
    pub repo: String,
    /// The factory whose machine it deploys to.
    pub factory: String,
    /// The oldest store schema a release of it may run against. Only a
    /// deploy or a rollback compares it.
    pub schema_floor: u64,
}

/// Headers that belong to one connection, not to the message. The gateway,
/// the front and the workshop's relay each drop them rather than pass them on.
pub const HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// The gateway's name under the domain, `gateway.<domain>`, where people on
/// the tailnet reach it. No project or person may take it.
pub const GATEWAY_NAME: &str = "gateway";

/// The workshop's settings (spec `2026-10-29-millwright-chat.md`, "Settings";
/// the name is `docs/plans/2026-11-07-workshop-rename.md`): `[workshop]` in
/// industry.toml. Each factory named was checked for what a
/// session needs of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workshop {
    pub listen: std::net::SocketAddr,
    pub factories: Vec<String>,
    pub pass_minutes: u32,
    /// The longest a shift runs (spec `2026-10-30-chat-shifts.md`).
    pub shift_hours: u32,
    /// The context a shift may reach before it ends.
    pub shift_context_tokens: u64,
    pub model: String,
    pub pool: String,
    /// The model that reads an image attached in a ticket chat, through
    /// `pool`, when set. OCR reads it when this is unset or does not answer.
    pub vision_model: Option<String>,
    /// The landing site as a browser reaches it, when set: an origin whose
    /// first label is `industry`.
    pub url: Option<String>,
    /// What follows a factory's name in the first label of its host site,
    /// `<factory><host_label>.<suffix>`, where its ticket pages and their
    /// session are (spec `2026-11-08-host-bridge.md`, "The host site").
    /// Needed with `url` and workshop factories: a factory's own site holds
    /// no session, so its ticket pages have no other home.
    pub host_label: Option<String>,
    /// How every factory's tickets are kept unless it sets its own.
    pub tickets: Tickets,
    /// Whether every factory shows the ticket wizard unless it sets its own.
    pub wizard: bool,
    /// Whether every factory has Obeya unless it sets its own.
    pub obeya: bool,
    /// Whether a terminal on a factory may sign in and chat about its
    /// tickets (spec `2026-11-11-terminal-chat.md`). Experimental.
    pub terminal_chat: bool,
    /// The programs that may message a factory's session, by name.
    pub senders: BTreeMap<String, Sender>,
}

/// A program that may message a session with its own key (spec
/// `2026-11-01-chat-messages.md`, "Senders"): `[workshop.senders.<name>]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    /// The factories of `[workshop]` whose sessions it may reach.
    pub factories: Vec<String>,
}

/// The variable in the workshop's secrets that holds a sender's key.
pub const SENDER_KEY_PREFIX: &str = "INDUSTRY_WORKSHOP_SENDER_";

/// The variable that holds the key of the sender `name`. A sender's name
/// has no `_`, so two names never share a variable.
pub fn sender_key_env(name: &str) -> String {
    format!("{SENDER_KEY_PREFIX}{}", env_suffix(name))
}

/// [`SENDER_KEY_PREFIX`] before the rename.
pub const OLD_SENDER_KEY_PREFIX: &str = "INDUSTRY_FOREMAN_SENDER_";

/// The variable that held the key of the sender `name` before the rename,
/// read for one release (see [`renamed_secret`]).
pub fn old_sender_key_env(name: &str) -> String {
    format!("{OLD_SENDER_KEY_PREFIX}{}", env_suffix(name))
}

/// A sender's name: lowercase letters, digits and single `-` inside, at
/// most 32. It becomes a variable's name, so nothing else is taken.
pub fn is_sender_name(s: &str) -> bool {
    is_name(s) && s.len() <= 32 && !s.contains("--") && s.as_bytes()[0].is_ascii_lowercase()
}

/// How a factory's tickets are kept (spec `2026-11-05-ticket-state.md`):
/// by GitHub labels alone, as tehas keeps them, or managed by industry in
/// its own store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tickets {
    #[default]
    Labels,
    Managed,
}

/// Who keeps a factory's milestones, its releases: `[workshop] milestones`
/// in its `factory.toml` (spec `docs/specs/2026-11-12-release-target.md`,
/// "Who keeps the milestones").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Milestones {
    /// `"none"`: no releases. The queue reads no milestone; the factory is
    /// a queue.
    None,
    /// `"industry"`: industry keeps three open milestones, current, next
    /// and the backlog, and the queue works toward them in order. Needs
    /// tickets managed.
    Industry,
    /// `"hand"`: a person makes, titles and closes the milestones on
    /// GitHub. An open one counts when its title starts with a version, and
    /// ranks by it; one with none ranks after them. Industry writes no
    /// milestone.
    Hand,
}

fn milestones_of(at: &str, value: Option<&str>, problems: &mut Vec<String>) -> Option<Milestones> {
    match value? {
        "none" => Some(Milestones::None),
        "industry" => Some(Milestones::Industry),
        "hand" => Some(Milestones::Hand),
        v => {
            problems.push(format!(
                "{at}: workshop milestones {v:?} is not none, industry or hand; take it out to keep the default (industry when tickets are managed, else none)"
            ));
            None
        }
    }
}

fn tickets_of(at: &str, value: Option<&str>, problems: &mut Vec<String>) -> Option<Tickets> {
    match value? {
        "labels" => Some(Tickets::Labels),
        "managed" => Some(Tickets::Managed),
        v => {
            problems.push(format!(
                "{at}: workshop tickets {v:?} is not labels or managed"
            ));
            None
        }
    }
}

/// The pass's interval when `[workshop]` sets none.
pub const PASS_MINUTES_DEFAULT: u32 = 10;
/// The longest pass interval: past two hours a stopped run waits too long.
pub const PASS_MINUTES_MAX: u32 = 120;
/// The longest shift when `[workshop]` sets none, in hours.
pub const SHIFT_HOURS_DEFAULT: u32 = 8;
/// The most `shift_hours` may be.
pub const SHIFT_HOURS_MAX: u32 = 24;
/// The context that ends a shift when `[workshop]` sets none.
pub const SHIFT_CONTEXT_TOKENS_DEFAULT: u64 = 56000;
/// The least `shift_context_tokens` may be.
pub const SHIFT_CONTEXT_TOKENS_MIN: u64 = 16000;
/// pi's default `reserveTokens`. pi compacts once the context comes this close
/// to the window, so a shift must end before that.
pub const PI_RESERVE_TOKENS: u64 = 16384;
/// The least `contextWindow` of the workshop's model. A compaction leaves pi's
/// `keepRecentTokens`, 20000, and a summary of up to 0.8 of `reserveTokens`,
/// 13107. Below this that does not fit under pi's threshold, so compaction
/// frees nothing, pi sends `max_tokens` of 1, and no reply comes and no note
/// says why.
pub const PI_COMPACT_WINDOW_MIN: u64 = 20000 + 13107 + PI_RESERVE_TOKENS;
/// The longest interval of a slower job in the workshop, in hours.
pub const HOURS_MAX: u32 = 168;

/// How often the workshop asks a factory's millwright for each job. The pass
/// counts from its last start; the slower jobs fall on the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub pass_minutes: u32,
    pub improve_hours: u32,
    pub triage_hours: u32,
}

impl Default for Schedule {
    fn default() -> Schedule {
        Schedule {
            pass_minutes: PASS_MINUTES_DEFAULT,
            improve_hours: 3,
            triage_hours: 24,
        }
    }
}

/// One factory's `Schedule` from its `millwright.env`. `MW_PASS_MINUTES`
/// falls back to `pass_minutes` from `[workshop]`; the others to the
/// `Schedule` defaults. Unset or empty takes the fallback; anything else
/// must be a whole number in range, or it is refused. Both `industry
/// settings check` and `industry-workshop` read it here, so a typo fails the
/// check before it can stop the workshop.
pub fn schedule(
    name: &str,
    millwright_env: &str,
    pass_minutes: u32,
) -> Result<Schedule, Vec<String>> {
    let mut problems = Vec::new();
    let mut read = |var: &str, fallback: u32, max: u32| {
        let Some(v) = env_value(millwright_env, var).filter(|v| !v.is_empty()) else {
            return fallback;
        };
        let whole = (1..=3).contains(&v.len())
            && !v.starts_with('0')
            && v.bytes().all(|b| b.is_ascii_digit());
        match v
            .parse::<u32>()
            .ok()
            .filter(|n| whole && (1..=max).contains(n))
        {
            Some(n) => n,
            None => {
                problems.push(format!(
                    "factories/{name}/millwright.env: {var} {v:?} is not a whole number from 1 to {max}"
                ));
                fallback
            }
        }
    };
    let d = Schedule::default();
    let s = Schedule {
        pass_minutes: read("MW_PASS_MINUTES", pass_minutes, PASS_MINUTES_MAX),
        improve_hours: read("MW_IMPROVE_HOURS", d.improve_hours, HOURS_MAX),
        triage_hours: read("MW_TRIAGE_HOURS", d.triage_hours, HOURS_MAX),
    };
    if problems.is_empty() {
        Ok(s)
    } else {
        Err(problems)
    }
}

/// A pass this many intervals old says the millwright stopped, when
/// `MW_PASS_MAX_AGE` is not set.
pub const PASS_MAX_AGE_INTERVALS: u32 = 3;
/// The most `MW_PASS_MAX_AGE` may be, in seconds: a day.
pub const PASS_MAX_AGE_MAX: u32 = 86_400;

/// The age in seconds past which a factory's last millwright pass says its
/// millwright stopped (spec `2026-11-06-liveness.md`): `MW_PASS_MAX_AGE`
/// from its `millwright.env`, or [`PASS_MAX_AGE_INTERVALS`] of its own pass
/// interval. A value shorter than one interval would fail every factory
/// between two passes, so it is refused, as is anything not a whole number
/// up to [`PASS_MAX_AGE_MAX`].
pub fn pass_max_age(name: &str, millwright_env: &str, schedule: &Schedule) -> Result<u32, String> {
    let interval = schedule.pass_minutes * 60;
    let Some(v) = env_value(millwright_env, "MW_PASS_MAX_AGE").filter(|v| !v.is_empty()) else {
        return Ok(interval * PASS_MAX_AGE_INTERVALS);
    };
    let whole =
        (1..=5).contains(&v.len()) && !v.starts_with('0') && v.bytes().all(|b| b.is_ascii_digit());
    v.parse::<u32>()
        .ok()
        .filter(|n| whole && (interval..=PASS_MAX_AGE_MAX).contains(n))
        .ok_or_else(|| {
            format!(
                "factories/{name}/millwright.env: MW_PASS_MAX_AGE {v:?} is not a whole number of seconds from {interval}, the pass interval, to {PASS_MAX_AGE_MAX}"
            )
        })
}

/// The seconds one shell command of a millwright session may run, when
/// `MW_COMMAND_TIMEOUT` is not set.
pub const COMMAND_TIMEOUT_DEFAULT: u32 = 600;
/// The least and the most `MW_COMMAND_TIMEOUT` may be, in seconds.
pub const COMMAND_TIMEOUT_MIN: u32 = 10;
pub const COMMAND_TIMEOUT_MAX: u32 = 3600;

/// `MW_COMMAND_TIMEOUT` as written, or `None` when it is not a whole number
/// of seconds from [`COMMAND_TIMEOUT_MIN`] to [`COMMAND_TIMEOUT_MAX`]. The
/// workshop's shell reads it from its environment with this.
pub fn command_timeout_value(v: &str) -> Option<u32> {
    let whole =
        (1..=4).contains(&v.len()) && !v.starts_with('0') && v.bytes().all(|b| b.is_ascii_digit());
    v.parse::<u32>()
        .ok()
        .filter(|n| whole && (COMMAND_TIMEOUT_MIN..=COMMAND_TIMEOUT_MAX).contains(n))
}

/// The seconds one shell command of the factory's millwright session may
/// run before the workshop kills it and the session hears why:
/// `MW_COMMAND_TIMEOUT` from its `millwright.env`, or
/// [`COMMAND_TIMEOUT_DEFAULT`]. A command that never returns would otherwise
/// hold the pass, and the factory's queue, until a person kills it.
pub fn command_timeout(name: &str, millwright_env: &str) -> Result<u32, String> {
    let Some(v) = env_value(millwright_env, "MW_COMMAND_TIMEOUT").filter(|v| !v.is_empty()) else {
        return Ok(COMMAND_TIMEOUT_DEFAULT);
    };
    command_timeout_value(&v).ok_or_else(|| {
        format!(
            "factories/{name}/millwright.env: MW_COMMAND_TIMEOUT {v:?} is not a whole number of seconds from {COMMAND_TIMEOUT_MIN} to {COMMAND_TIMEOUT_MAX}"
        )
    })
}

/// The variable in industry's secrets that holds the workshop's App private key.
pub const WORKSHOP_APP_KEY: &str = "INDUSTRY_WORKSHOP_APP_KEY";

/// The variables in industry's secrets that hold the workshop's App's client id
/// and secret, for the GitHub sign-in (spec `2026-11-05-ticket-state.md`).
pub const WORKSHOP_CLIENT_ID: &str = "INDUSTRY_WORKSHOP_CLIENT_ID";
pub const WORKSHOP_CLIENT_SECRET: &str = "INDUSTRY_WORKSHOP_CLIENT_SECRET";
/// [`WORKSHOP_APP_KEY`]'s name before the rename, read for one release when
/// the new one is not set (docs/plans/2026-11-07-workshop-rename.md).
pub const OLD_APP_KEY: &str = "INDUSTRY_FOREMAN_APP_KEY";
/// [`WORKSHOP_CLIENT_ID`]'s and [`WORKSHOP_CLIENT_SECRET`]'s names before
/// the rename, read for one release as [`OLD_APP_KEY`] is.
pub const OLD_CLIENT_ID: &str = "INDUSTRY_FOREMAN_CLIENT_ID";
pub const OLD_CLIENT_SECRET: &str = "INDUSTRY_FOREMAN_CLIENT_SECRET";

/// What every workshop secret's name starts with.
pub const WORKSHOP_SECRET_PREFIX: &str = "INDUSTRY_WORKSHOP_";
/// What the same secrets' names started with before the rename.
pub const OLD_SECRET_PREFIX: &str = "INDUSTRY_FOREMAN_";
/// What the workshop's secrets' names started with in the chat era, before the
/// foreman rename. No release reads them any more.
pub const CHAT_ERA_SECRET_PREFIX: &str = "INDUSTRY_CHAT_";
/// The names of the workshop's Incus container, now and before the rename,
/// which no factory may take: a factory's machine is a container of its name.
pub const WORKSHOP_CONTAINERS: [&str; 2] = ["workshop", "foreman"];
/// What a host still under the chat-era names is told.
pub const CHAT_ERA_UPGRADE: &str = "upgrade to v0.13.1 first and finish its foreman migration \
     (deploy/README.md, \"From the chat to foreman\")";

/// The name a workshop secret had before the rename, for any
/// `INDUSTRY_WORKSHOP_*`: the app key, the client id and secret, the gate's
/// key, the listen address and each sender's key. None for any other name.
pub fn old_secret_name(name: &str) -> Option<String> {
    name.strip_prefix(WORKSHOP_SECRET_PREFIX)
        .filter(|rest| !rest.is_empty())
        .map(|rest| format!("{OLD_SECRET_PREFIX}{rest}"))
}

/// The problem with a secret under a chat-era name, None for any other.
/// A host that still holds one has not finished the foreman migration, and
/// this release no longer knows those names.
pub fn chat_era_secret(name: &str) -> Option<String> {
    name.starts_with(CHAT_ERA_SECRET_PREFIX)
        .then(|| format!("{name} is a chat-era name; {CHAT_ERA_UPGRADE}"))
}

/// A workshop secret read under its new name or its old one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renamed {
    /// The value, from whichever name holds it.
    pub value: Option<String>,
    /// What to say when the old name still holds it.
    pub note: Option<String>,
}

/// The value of the workshop secret `name`, given what its new name and its
/// old one ([`old_secret_name`]) hold. The old name is read for one release
/// with a note. Both set and different is refused: either could be the real
/// one, so a person decides.
pub fn renamed_secret(
    name: &str,
    new: Option<String>,
    old: Option<String>,
) -> Result<Renamed, String> {
    let Some(old_name) = old_secret_name(name) else {
        return Ok(Renamed {
            value: new,
            note: None,
        });
    };
    match (new, old) {
        (Some(n), Some(o)) if n != o => Err(format!(
            "{name} and {old_name} are both set and differ; {old_name} is its old name \
             (docs/plans/2026-11-07-workshop-rename.md): keep the right one under {name} \
             and take {old_name} out"
        )),
        (Some(n), Some(_)) => Ok(Renamed {
            value: Some(n),
            note: Some(format!(
                "{old_name} is {name}'s old name and holds the same; take it out \
                 (docs/plans/2026-11-07-workshop-rename.md)"
            )),
        }),
        (None, Some(o)) => Ok(Renamed {
            value: Some(o),
            note: Some(format!(
                "{old_name} is {name}'s old name; rename it \
                 (docs/plans/2026-11-07-workshop-rename.md)"
            )),
        }),
        (n, None) => Ok(Renamed {
            value: n,
            note: None,
        }),
    }
}

/// The concierge's settings (spec `2026-10-30-concierge.md`, "Settings"):
/// `[concierge]` in industry.toml. `concierge create` writes this struct as
/// the service's `config.json`, so it reads back as strictly as it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Concierge {
    pub listen: std::net::SocketAddr,
    /// How visitors reach it: an origin, see [`is_origin`].
    pub url: String,
    /// The one header that says who is asking.
    pub address_header: String,
    /// The panel's name on the dashboard.
    pub label: String,
    pub model: String,
    pub pool: String,
    pub limits: Limits,
    pub factories: BTreeMap<String, ConciergeFactory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConciergeFactory {
    /// `owner/name`.
    pub repo: String,
    /// The one origin that may frame its page: an origin, see [`is_origin`].
    pub dashboard: String,
    pub mcp_url: String,
    /// It is in `factories/`, so `factory create` gives it its key. For one
    /// that is not, a person does. No factory's panel is set by industry:
    /// `concierge create` prints the line a person runs for it.
    pub managed: bool,
}

/// What one factory's visitors may use in a UTC day, and in one conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub tokens_per_day: u64,
    pub conversations_per_day: u32,
    pub filed_per_day: u32,
    pub messages_per_conversation: u32,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            tokens_per_day: 500_000,
            conversations_per_day: 100,
            filed_per_day: 5,
            messages_per_conversation: 12,
        }
    }
}

/// The ticket wizard's settings (spec `2026-11-06-ticket-wizard.md`):
/// `[wizard]` in industry.toml.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wizard {
    pub listen: std::net::SocketAddr,
    /// How people's browsers reach it: an origin, see [`is_origin`].
    pub url: String,
    pub model: String,
    pub pool: String,
    pub limits: WizardLimits,
}

/// What the wizard lets one person, one draft and one factory use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WizardLimits {
    pub messages_per_10_minutes: u32,
    pub drafts_per_person: u32,
    pub filed_per_person_per_day: u32,
    pub tokens_per_factory_per_day: u64,
    pub messages_per_draft: u32,
    pub tokens_per_draft: u64,
}

impl Default for WizardLimits {
    fn default() -> WizardLimits {
        WizardLimits {
            messages_per_10_minutes: 20,
            drafts_per_person: 10,
            filed_per_person_per_day: 5,
            tokens_per_factory_per_day: 2_000_000,
            messages_per_draft: 80,
            tokens_per_draft: 200_000,
        }
    }
}

/// The industrial engineer's settings (spec `2026-11-09-cycle-scoring.md`,
/// "Settings"): `[engineer]` in industry.toml.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engineer {
    /// The model that labels a cycle against a rubric.
    pub score_model: String,
    /// The model that checks the evidence of a label; never `score_model`.
    pub check_model: String,
    pub pool: String,
    /// The factories it scores, each one of `factories/`. Every factory
    /// when the section names none.
    pub factories: Vec<String>,
    pub limits: EngineerLimits,
}

/// What scoring may spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineerLimits {
    /// The tokens scoring may spend in a UTC day, both models together.
    pub tokens_per_day: u64,
}

impl Default for EngineerLimits {
    fn default() -> EngineerLimits {
        EngineerLimits {
            tokens_per_day: 2_000_000,
        }
    }
}

/// The industrial engineer's name as the gateway's caller. No project may
/// take it while `[engineer]` is set.
pub const ENGINEER: &str = "engineer";
/// The variable in industry's secrets that holds the engineer's gateway key.
pub const ENGINEER_GATEWAY_KEY: &str = "INDUSTRY_ENGINEER_GATEWAY_KEY";

/// The variable in industry's secrets that holds the key the wizard sends
/// the workshop with each request.
pub const WIZARD_KEY: &str = "INDUSTRY_WIZARD_KEY";

/// Obeya's settings (tehas-obeya's spec `2026-11-18-obeya.md`): `[obeya]`
/// in industry.toml. Industry writes it into Obeya's `config.json` as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Obeya {
    pub listen: std::net::SocketAddr,
    /// How people's browsers reach it: an origin, see [`is_origin`].
    pub url: String,
    pub model: String,
    pub pool: String,
    pub limits: ObeyaLimits,
    /// Whether a person may attach files to a message.
    #[serde(default)]
    pub attachments: bool,
    #[serde(default)]
    pub memory: ObeyaMemory,
    /// The release industry installs. Industry's alone: Obeya's
    /// `config.json` never carries it, so it is never serialized.
    #[serde(default, skip_serializing)]
    pub release: Option<ObeyaRelease>,
}

/// `[obeya.release]`: the tag of tehas-obeya industry runs, and the file in
/// the settings repository that holds the minisign public key its files are
/// signed with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObeyaRelease {
    pub tag: String,
    /// Relative to the settings repository.
    pub key: String,
}

/// What Obeya lets one person use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObeyaLimits {
    pub messages_per_10_minutes: u32,
    pub tokens_per_person_per_day: u64,
}

impl Default for ObeyaLimits {
    fn default() -> ObeyaLimits {
        ObeyaLimits {
            messages_per_10_minutes: 30,
            tokens_per_person_per_day: 2_000_000,
        }
    }
}

/// Where Obeya keeps each person's memory: its own store, or vipune with a
/// store root per person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObeyaMemory {
    #[default]
    Local,
    Vipune,
}

/// The variable in industry's secrets that holds the key Obeya sends the
/// workshop with each request.
pub const OBEYA_KEY: &str = "INDUSTRY_OBEYA_KEY";

/// The concierge's name as the gateway's caller and under the domain. No
/// project may take it.
pub const CONCIERGE: &str = "concierge";
/// The variable in industry's secrets that holds the concierge App's private key.
pub const CONCIERGE_APP_KEY: &str = "INDUSTRY_CONCIERGE_APP_KEY";
/// The label of the concierge's panel, in the line `concierge create`
/// prints, when `[concierge]` sets none.
pub const CONCIERGE_LABEL_DEFAULT: &str = "Ask the concierge";
/// The longest label `tehas panel set` takes.
const CONCIERGE_LABEL_MAX: usize = 24;

/// The industry MCP server (docs/mcp.md): the read-only endpoint that answers
/// for several factories at once, behind one caller key of its own.
///
/// ```toml
/// [mcp]
/// listen = "127.0.0.1:8492"              # the address and port it serves
/// key_env = "INDUSTRY_GATEWAY_KEY_MCP_CALLER"  # the variable holding the caller's key
/// factories = ["acme-web"]               # the factories that key may read
/// ```
///
/// The key is read like every other secret of `industry.toml`: a variable name,
/// and the value in industry's secrets. The key for each factory named stays
/// [`mcp_key_env`]'s, as it is for the chat, and a `[mcp] key_env` naming one
/// of those is refused: see [`is_mcp_key_env`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpOptions {
    pub listen: std::net::SocketAddr,
    pub key_env: String,
    pub factories: Vec<String>,
}

/// Millwright's settings (spec, "Millwright"): `[millwright]` in industry.toml,
/// and from each factory it decides for, what its `instance.env` says of
/// the millwright's grant.
///
/// ```toml
/// [millwright]
/// model = "qwen3.8-flash-next"    # a model of industry's models.json
/// pool = "main"                   # the gateway pool its model calls go through
/// tickets = "/srv/industry/archive/tickets.db"
/// factories = ["acme-web"]        # the factories it decides for
/// ```
///
/// Its token is `INDUSTRY_MILLWRIGHT_TOKEN` in industry's secrets, and its key
/// for the gateway `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Millwright {
    pub model: String,
    pub pool: String,
    pub tickets: PathBuf,
    pub factories: BTreeMap<String, Decides>,
}

/// What millwright needs of one factory, from its `instance.env`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decides {
    pub repo: String,
    pub control: u64,
    pub allowed: Vec<String>,
    /// `TEHAS_MILLWRIGHT_MAX_RETRIES`, 2 unless the instance says otherwise.
    pub max_starts: u32,
    /// `TEHAS_WORK_IMAGES` or `TEHAS_WORK_FILES` is 1, so a change reaches a cycle.
    pub gives_files: bool,
}

/// Millwright's name as the gateway's caller.
pub const MILLWRIGHT: &str = "millwright";
/// The variable in industry's secrets that holds millwright's GitHub token.
pub const MILLWRIGHT_TOKEN: &str = "INDUSTRY_MILLWRIGHT_TOKEN";

/// `[github]`: the one GitHub App industry acts as. Its private key is a
/// secret, [`GITHUB_APP_KEY`]; the installation is looked up per repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Github {
    pub app_id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GithubFile {
    app_id: u64,
}

/// The variable in industry's secrets that holds the app's private key, the
/// base64 of its `.pem` file.
pub const GITHUB_APP_KEY: &str = "INDUSTRY_GITHUB_APP_KEY";
/// The variables in industry's secrets that hold the app's client id and
/// secret, for the GitHub sign-in.
pub const GITHUB_CLIENT_ID: &str = "INDUSTRY_GITHUB_CLIENT_ID";
pub const GITHUB_CLIENT_SECRET: &str = "INDUSTRY_GITHUB_CLIENT_SECRET";
/// The old secret that held the app's ID. It stands in while `industry.toml`
/// has no `[github]`, and `workshop create` hands it to the workshop's
/// container then, so the workshop and the engineer find the ID as every
/// command does.
pub const GITHUB_APP_ID: &str = "INDUSTRY_GITHUB_APP_ID";
/// The variable in a factory's own secrets layer, `<factory>.env`, that
/// holds the private key of the factory's own app (`[github] app_id` in its
/// `factory.toml`), the base64 of its `.pem` file. Named `INDUSTRY_` so it is
/// never pushed to the factory as a token.
pub const FACTORY_APP_KEY: &str = "INDUSTRY_FACTORY_APP_KEY";

/// The variable in industry's secrets holding the warehouse's archive key,
/// which `[warehouse]` posts with.
pub const WAREHOUSE_ARCHIVE_KEY: &str = "INDUSTRY_WAREHOUSE_ARCHIVE_KEY";

/// The name of an app's deploy token in the app's own layer of the secrets.
pub const DEPLOY_TOKEN: &str = "INDUSTRY_DEPLOY_TOKEN";

/// The token a factory's cycles used before tehas v0.27.0, which refuses it:
/// `factory create` leaves it out of the factory's tokens.
pub const CYCLE_TOKEN: &str = "GH_CYCLE_TOKEN";

/// The names in industry's secrets that are no longer used. Each is read and
/// ignored, with a warning, except [`WORKSHOP_APP_KEY`], [`WORKSHOP_CLIENT_ID`]
/// and [`WORKSHOP_CLIENT_SECRET`], which stand in for their new names while
/// those are not set.
const OBSOLETE_SECRETS: [&str; 8] = [
    CYCLE_TOKEN,
    GITHUB_APP_ID,
    "INDUSTRY_GITHUB_APP_INSTALLATION",
    WORKSHOP_APP_KEY,
    WORKSHOP_CLIENT_ID,
    WORKSHOP_CLIENT_SECRET,
    CONCIERGE_APP_KEY,
    "INDUSTRY_OAUTH_CLIENT_SECRET",
];

fn obsolete_line(name: &str) -> String {
    format!("{name} is no longer used: industry acts as the app in [github]")
}

/// The warning for a secret that is no longer used, with how to take it out.
pub fn obsolete_secret_line(name: &str) -> String {
    format!(
        "{}; remove it with industry secrets unset {name}",
        obsolete_line(name)
    )
}

/// The warning for an old secret read in place of `new`, which is not set:
/// taking the old one out first would leave nothing to read.
pub fn standing_in_line(old: &str, new: &str) -> String {
    format!(
        "{}; read as {new} until {new} is set, then remove it with industry secrets unset {old}",
        obsolete_line(old)
    )
}

/// The new name an old secret stands in for while that name is not set, if
/// it stands in for one: the workshop's app key and client, and each
/// `INDUSTRY_FOREMAN_*` name for its `INDUSTRY_WORKSHOP_*` one.
fn stands_in_for(old: &str) -> Option<String> {
    match old {
        WORKSHOP_APP_KEY => Some(GITHUB_APP_KEY.to_owned()),
        WORKSHOP_CLIENT_ID => Some(GITHUB_CLIENT_ID.to_owned()),
        WORKSHOP_CLIENT_SECRET => Some(GITHUB_CLIENT_SECRET.to_owned()),
        _ => old
            .strip_prefix(OLD_SECRET_PREFIX)
            .filter(|rest| !rest.is_empty())
            .map(|rest| format!("{WORKSHOP_SECRET_PREFIX}{rest}")),
    }
}

/// The warnings about what is no longer used: `s`'s own settings, and the
/// names `secrets` (industry's shared layer as text) still holds, one line per
/// name however often it is set. `INDUSTRY_GITHUB_APP_ID` is used while
/// `[github]` is missing, where `industry github setup` keeps the ID until
/// the settings have it: its line says what to add.
pub fn obsolete(s: &Settings, secrets: &str) -> Vec<String> {
    let set = assignments(secrets);
    let is_set = |n: &str| set.iter().any(|(name, _)| name == n);
    let mut seen = BTreeSet::new();
    let mut removable: Vec<&str> = Vec::new();
    let mut out: Vec<String> = s
        .obsolete
        .iter()
        .filter(|n| seen.insert((*n).clone()))
        .map(|n| obsolete_line(n))
        .collect();
    for (name, _) in &set {
        let old = OBSOLETE_SECRETS.contains(&name.as_str()) || name.starts_with(OLD_SECRET_PREFIX);
        if !old || !seen.insert(name.clone()) {
            continue;
        }
        out.push(match (name.as_str(), s.github) {
            (GITHUB_APP_ID, None) => {
                let id = envfile::value_of(secrets, name).unwrap_or_default();
                format!(
                    "INDUSTRY_GITHUB_APP_ID stands in until industry.toml has [github] app_id: \
                     add [github] app_id = {} in a pull request",
                    id.trim()
                )
            }
            _ => match stands_in_for(name) {
                Some(new) if !is_set(&new) => standing_in_line(name, &new),
                _ => {
                    removable.push(name.as_str());
                    obsolete_secret_line(name)
                }
            },
        });
    }
    // One call takes them all out: it restarts the readers once, where a
    // call per name can hit systemd's start limit.
    if removable.len() > 1 {
        out.push(format!(
            "remove them in one call with industry secrets unset {}",
            removable.join(" ")
        ));
    }
    out
}

/// What `secrets` holds that industry refuses: every line the secrets
/// file's grammar does not take ([`envfile`]), then a token of a person or
/// of a per-role identity, where the app is the only identity.
pub fn refused_secrets(secrets: &str) -> Vec<String> {
    let mut out: Vec<String> = envfile::problems(secrets)
        .into_iter()
        .map(|p| format!("industry's secrets, {p}"))
        .collect();
    out.extend(refused_names(secrets));
    out
}

/// The names in `secrets` industry refuses whatever their lines look like:
/// [`refused_secrets`] without the grammar.
pub fn refused_names(secrets: &str) -> Vec<String> {
    assignments(secrets)
        .iter()
        .filter_map(|(name, _)| match name.as_str() {
            MILLWRIGHT_TOKEN => Some(format!(
                "{MILLWRIGHT_TOKEN} is refused: industry acts as the app in [github], never as a user; take it out"
            )),
            "GH_TOKEN" => Some(
                "GH_TOKEN is refused: industry acts as the app in [github], never as a user; take it out"
                    .to_owned(),
            ),
            _ => None,
        })
        .collect()
}

/// What load says of settings that need the app and have no `[github]`.
const NO_GITHUB_NOTE: &str = "industry.toml has no [github]: add [github] app_id (industry github setup); falling back to INDUSTRY_GITHUB_APP_ID";

/// What a command that acts as the app says when it has no app ID.
pub const NO_GITHUB: &str = "industry.toml has no [github]: industry acts as one GitHub App, and its app_id is the setting [github] app_id; run `industry github setup`";

/// The app's ID, found as every command finds it: `[github] app_id`, else
/// the old `INDUSTRY_GITHUB_APP_ID`, which `industry workshop create` puts
/// in `secrets` beside the key while the settings have no `[github]`.
/// Without either it is [`NO_GITHUB`]. Load has already said that the old
/// ID stands in. `secret` reads a secret's file, its mode checked.
pub fn app_id_in(
    s: &Settings,
    secrets: &Path,
    secret: impl FnOnce(&Path) -> Result<String, String>,
) -> Result<u64, String> {
    if let Some(g) = s.github {
        return Ok(g.app_id);
    }
    let file = secrets.join(GITHUB_APP_ID);
    if std::fs::symlink_metadata(&file).is_err() {
        return Err(NO_GITHUB.to_owned());
    }
    let text = secret(&file)?;
    text.parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("{}: not an app ID", file.display()))
}

/// The file in `secrets` the app's key is in: [`GITHUB_APP_KEY`],
/// else the workshop's old name when only that one is there, which is said
/// once (`warn`). With neither, the new name, so what is missing is named
/// as it should be set.
pub fn app_key_file(secrets: &Path, warn: impl FnOnce(&str)) -> &'static str {
    let here = |n: &str| std::fs::symlink_metadata(secrets.join(n)).is_ok();
    if !here(GITHUB_APP_KEY) && here(WORKSHOP_APP_KEY) {
        warn(&standing_in_line(WORKSHOP_APP_KEY, GITHUB_APP_KEY));
        return WORKSHOP_APP_KEY;
    }
    GITHUB_APP_KEY
}

/// The ID of the app industry acts as: `[github] app_id`, else the
/// `INDUSTRY_GITHUB_APP_ID` secret (in `secrets`, industry's shared layer as
/// text) an earlier industry kept, which [`obsolete`] then warns of; else
/// [`NO_GITHUB`]. The one place a command gets the ID.
pub fn app_id(s: &Settings, secrets: &str) -> Result<u64, String> {
    if let Some(g) = s.github {
        return Ok(g.app_id);
    }
    envfile::value_of(secrets, "INDUSTRY_GITHUB_APP_ID")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|id| *id > 0)
        .ok_or_else(|| NO_GITHUB.to_owned())
}

/// The app's private key from `secrets` (industry's shared layer as text):
/// [`GITHUB_APP_KEY`], else the workshop's old name for it, which [`obsolete`]
/// then warns of.
pub fn app_key(secrets: &str) -> Result<String, String> {
    [GITHUB_APP_KEY, WORKSHOP_APP_KEY]
        .iter()
        .find_map(|n| envfile::value_of(secrets, n).filter(|v| !v.trim().is_empty()))
        .ok_or_else(|| format!("{GITHUB_APP_KEY} is not in industry's secrets"))
}

/// The private key of a factory's own app from `secrets` (the factory's
/// tokens, its own layer over the shared one): [`FACTORY_APP_KEY`].
pub fn factory_app_key(secrets: &str, factory: &str) -> Result<String, String> {
    envfile::value_of(secrets, FACTORY_APP_KEY)
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| {
            format!(
                "{factory} has [github] app_id and {FACTORY_APP_KEY} is not in its secrets: \
                 sudo industry secrets set {FACTORY_APP_KEY} --factory {factory}"
            )
        })
}

/// The model gateway (spec, "The model gateway"): one endpoint per pool in
/// front of that pool's model servers. The real model tokens stay in
/// industry; each factory gets a key of its own for the gateway.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gateway {
    pub listen: std::net::SocketAddr,
    /// The gateway as the factories' machines reach it, without the pool.
    pub url: String,
    /// Where it appends what each request used. Optional: the gateway's
    /// `--records` names it on a host `init` made.
    pub records: Option<PathBuf>,
    /// Each pool's model servers, in the order they are tried. A pool's list
    /// may be empty.
    pub servers: BTreeMap<String, Vec<Server>>,
    /// Industry's `models.json`, as written.
    pub models: String,
    /// The same file read for its models, or `None` when it could not be
    /// read or is not that shape. Its own problem then says why, so the
    /// checks of a model in it add nothing.
    pub catalog: Option<Models>,
}

/// The part of a `models.json` that names its models: providers, each with
/// models that have an `id` and may have a `contextWindow`. Every other
/// field is pi's and is left alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Models {
    #[serde(default)]
    pub providers: BTreeMap<String, Provider>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Provider {
    #[serde(default)]
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Model {
    pub id: String,
    #[serde(rename = "contextWindow")]
    pub context_window: Option<u64>,
    /// What the model reads, as pi names it: "text", and "image" for one
    /// that sees images. Unset is text only.
    #[serde(default)]
    pub input: Vec<String>,
}

impl Models {
    /// The ids of the models, under every provider.
    pub fn ids(&self) -> Vec<String> {
        self.providers
            .values()
            .flat_map(|p| p.models.iter().map(|m| m.id.clone()))
            .collect()
    }

    /// Whether `id` is one of the models.
    pub fn has(&self, id: &str) -> bool {
        self.providers
            .values()
            .any(|p| p.models.iter().any(|m| m.id == id))
    }

    /// Whether `id` reads images under every provider that has it.
    pub fn sees_images(&self, id: &str) -> bool {
        let mut found = self
            .providers
            .values()
            .flat_map(|p| p.models.iter())
            .filter(|m| m.id == id)
            .peekable();
        found.peek().is_some() && found.all(|m| m.input.iter().any(|i| i == "image"))
    }

    /// The `contextWindow` of a model. An id under several providers gives
    /// the smallest, and `None` if any of them has none: the limit must hold
    /// whichever one pi uses.
    pub fn context_window(&self, id: &str) -> Option<u64> {
        self.providers
            .values()
            .flat_map(|p| p.models.iter())
            .filter(|m| m.id == id)
            .map(|m| m.context_window)
            .min()
            .flatten()
    }

    /// The providers that offer `id`, in their order.
    pub fn providers_of(&self, id: &str) -> Vec<&str> {
        self.providers
            .iter()
            .filter(|(_, p)| p.models.iter().any(|m| m.id == id))
            .map(|(name, _)| name.as_str())
            .collect()
    }
}

impl Gateway {
    /// The pool has a model server to send a call to.
    pub fn has_servers(&self, pool: &str) -> bool {
        self.servers.get(pool).is_some_and(|s| !s.is_empty())
    }

    /// A server of the pool takes calls for `model`. A pool without servers
    /// serves nothing; that is its own problem, said apart.
    pub fn serves(&self, pool: &str, model: &str) -> bool {
        self.servers
            .get(pool)
            .is_some_and(|s| s.iter().any(|s| s.serves(model)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub url: String,
    /// The variable in industry's secrets that holds its token, if it
    /// takes one.
    pub token_env: Option<String>,
    /// The models this server takes calls for. Unset, it takes every
    /// model, and the gateway tries it for each call in its turn.
    #[serde(default)]
    pub models: Option<Vec<String>>,
}

impl Server {
    /// Whether the gateway may send a call for `model` here.
    pub fn serves(&self, model: &str) -> bool {
        self.models
            .as_ref()
            .is_none_or(|m| m.iter().any(|m| m == model))
    }
}

/// The roles pi-rukas runs on a model of their own, as `[models]` names
/// them. Each is `PI_ENSEMBLE_MODEL_<ROLE>` upper cased.
pub const ROLES: [&str; 5] = [
    "developer",
    "ops",
    "explore",
    "adversarial_developer",
    "code_review_specialist",
];

/// The key of `[models]` for the model every role without its own runs on:
/// `PI_ENSEMBLE_SUBAGENT_MODEL`.
pub const DEFAULT_ROLE: &str = "default";

/// A `[models]` table, in `industry.toml` or a factory's `factory.toml`:
/// the model of each role, by its key ([`DEFAULT_ROLE`] or one of
/// [`ROLES`]). Industry writes the matching `PI_ENSEMBLE_*` lines into the
/// `instance.env` it pushes, each with the provider of `models.json` that
/// offers the model ([`RoleModels::env`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoleModels(pub BTreeMap<String, String>);

impl RoleModels {
    /// These, with `base`'s for each key these do not set.
    pub fn over(&self, base: &RoleModels) -> RoleModels {
        let mut out = base.0.clone();
        out.extend(self.0.iter().map(|(k, v)| (k.clone(), v.clone())));
        RoleModels(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The `instance.env` lines for these: `PI_ENSEMBLE_SUBAGENT_MODEL` and
    /// `_PROVIDER` for the default, `PI_ENSEMBLE_MODEL_<ROLE>` and
    /// `PI_ENSEMBLE_PROVIDER_<ROLE>` for a role. The provider is the one of
    /// `catalog` that offers the model; a model no provider or several
    /// offer is refused, since pi could not tell which one to call.
    pub fn env(&self, catalog: &Models) -> Result<Vec<(String, String)>, Vec<String>> {
        let mut lines = Vec::new();
        let mut problems = Vec::new();
        for (role, model) in &self.0 {
            let [m, p] = role_vars(role);
            match catalog.providers_of(model).as_slice() {
                [provider] => {
                    lines.push((m, model.clone()));
                    lines.push((p, (*provider).to_owned()));
                }
                [] => problems.push(format!(
                    "models {role} {model:?} is not a model of models.json"
                )),
                several => problems.push(format!(
                    "models {role} {model:?} is offered by providers {} of models.json; give each model one provider",
                    several.join(", ")
                )),
            }
        }
        if problems.is_empty() {
            Ok(lines)
        } else {
            Err(problems)
        }
    }

    /// The variables of `instance.env` these set, so the factory's own copy
    /// must not.
    pub fn vars(&self) -> Vec<String> {
        self.0.keys().flat_map(|r| role_vars(r)).collect()
    }
}

/// The model and provider variables of a `[models]` key.
fn role_vars(role: &str) -> [String; 2] {
    if role == DEFAULT_ROLE {
        [
            "PI_ENSEMBLE_SUBAGENT_MODEL".to_owned(),
            "PI_ENSEMBLE_SUBAGENT_PROVIDER".to_owned(),
        ]
    } else {
        let r = role.to_ascii_uppercase();
        [
            format!("PI_ENSEMBLE_MODEL_{r}"),
            format!("PI_ENSEMBLE_PROVIDER_{r}"),
        ]
    }
}

/// A `[models]` table as written, its keys and values checked.
fn role_models(
    at: &str,
    table: Option<BTreeMap<String, String>>,
    problems: &mut Vec<String>,
) -> RoleModels {
    let table = table.unwrap_or_default();
    for (role, model) in &table {
        if role != DEFAULT_ROLE && !ROLES.contains(&role.as_str()) {
            problems.push(format!(
                "{at}: models {role:?} is not a role; the keys are {DEFAULT_ROLE}, {}",
                ROLES.join(", ")
            ));
        }
        if !is_model(model) {
            problems.push(format!("{at}: models {role} {model:?} is not a model id"));
        }
    }
    RoleModels(table)
}

/// What every caller's key in industry's secrets is named with.
pub const GATEWAY_KEY_PREFIX: &str = "INDUSTRY_GATEWAY_KEY_";

/// The variable in industry's secrets holding factory `name`'s key for
/// the gateway.
pub fn gateway_key_env(name: &str) -> String {
    format!("{GATEWAY_KEY_PREFIX}{}", env_suffix(name))
}

/// The variable in industry's secrets holding person `name`'s key for the
/// gateway. `DEV_` keeps it apart from any factory's.
pub fn developer_key_env(name: &str) -> String {
    format!("{GATEWAY_KEY_PREFIX}DEV_{}", env_suffix(name))
}

/// What every key that reads a factory through industry's MCP is named with.
/// [`mcp_key_env`] starts with it; [`mcp_caller_key_env`] deliberately does
/// not, so one variable cannot both open the server and read a factory. A
/// `[mcp] key_env` naming one of these names is refused, because that field
/// holds the caller's key and not a factory's: see [`other_key_of`].
pub const MCP_KEY_PREFIX: &str = "INDUSTRY_MCP_KEY_";
/// The variable in industry's secrets holding the key for factory
/// `project`'s MCP server.
pub fn mcp_key_env(project: &str) -> String {
    format!("{MCP_KEY_PREFIX}{}", env_suffix(project))
}

/// The variable in industry's secrets holding the one key the industry MCP
/// server takes from its callers (docs/mcp.md). `GATEWAY_KEY_PREFIX` is what
/// every caller key of industry is named with, so a caller of this server is
/// named like a caller of the gateway. It is deliberately not a
/// [`MCP_KEY_PREFIX`] name — those hold a key that reads a factory, and one
/// variable must not both open this server and read a factory with it.
///
/// `industry init` does not generate it, and does not generate a factory's
/// [`mcp_key_env`] for a `[mcp]` section either: the keys that section names
/// are the ones `[workshop]` and `[concierge]` already generate for the factories
/// they read, and no release program starts this server yet (issue #112,
/// "Later parts"). An operator sets the caller's key by hand, as docs/mcp.md
/// says.
pub fn mcp_caller_key_env() -> String {
    format!("{GATEWAY_KEY_PREFIX}MCP_CALLER")
}

/// The variable in industry's secrets holding the concierge's dashboard key
/// for factory `project`'s MCP server.
pub fn concierge_mcp_key_env(project: &str) -> String {
    format!("{CONCIERGE_MCP_KEY_PREFIX}{}", env_suffix(project))
}

/// What every key the concierge reads a factory's MCP server with is named
/// with: see [`concierge_mcp_key_env`].
pub const CONCIERGE_MCP_KEY_PREFIX: &str = "INDUSTRY_CONCIERGE_MCP_KEY_";

fn env_suffix(name: &str) -> String {
    name.to_ascii_uppercase().replace('-', "_")
}

/// The gateway keys of industry's own callers, each with whose it is. A
/// factory whose [`gateway_key_env`] is one of these would be handed that
/// caller's key, and be that caller at the gateway.
fn own_gateway_keys() -> [(String, &'static str); 3] {
    [
        (gateway_key_env(MILLWRIGHT), "millwright and the workshop"),
        (gateway_key_env(CONCIERGE), "the concierge"),
        (mcp_caller_key_env(), "the industry MCP server's caller"),
    ]
}

/// Why a factory may not be named `name`, whatever else the settings hold;
/// None when it may. A name of industry's own is refused even while the
/// part it names is not set, so turning that part on later never meets a
/// factory that already holds its key. So is any name whose secret would be
/// one of industry's own (`mcp-caller`). A developer `alice` beside a
/// factory `dev-alice` is refused with the developer, in `load`.
pub fn reserved_factory_name(name: &str) -> Option<String> {
    if [
        CHAT_NAME,
        INDUSTRY_NAME,
        CONCIERGE,
        GATEWAY_NAME,
        WIZARD_NAME,
        OBEYA_NAME,
    ]
    .contains(&name)
    {
        return Some(format!(
            "{name}.<domain> is industry's own name; pick another project name"
        ));
    }
    if name == MILLWRIGHT {
        return Some(format!(
            "{MILLWRIGHT} is millwright's name at the gateway; pick another project name"
        ));
    }
    if name == ENGINEER {
        return Some(format!(
            "{ENGINEER} is the industrial engineer's name at the gateway; pick another project name"
        ));
    }
    let key = gateway_key_env(name);
    own_gateway_keys()
        .into_iter()
        .find(|(k, _)| *k == key)
        .map(|(k, who)| {
            format!("its gateway key would be {k}, the key of {who}; pick another project name")
        })
}

/// Every variable of industry's secrets that two of `owners` would share,
/// one line each. An owner is `(variable, who)`; the same who may hold a
/// variable more than once. Names that differ only in case or in `-` and
/// `_` fold to one variable, so this is the check that two names the
/// settings take are two secrets.
pub fn secret_clashes(owners: &[(String, String)]) -> Vec<String> {
    let mut first: BTreeMap<&str, &str> = BTreeMap::new();
    let mut out = Vec::new();
    for (var, who) in owners {
        match first.get(var.as_str()) {
            Some(had) if *had != who.as_str() => out.push(format!(
                "{var} would be the secret of {had} and of {who}; rename one of them"
            )),
            Some(_) => {}
            None => {
                first.insert(var, who);
            }
        }
    }
    out
}

/// What `secret_clashes` is asked of loaded settings: each factory's keys,
/// each developer's, and industry's own callers'.
fn secret_owners(
    factories: &BTreeMap<String, Factory>,
    developers: &BTreeMap<String, Developer>,
    concierge: Option<&Concierge>,
) -> Vec<(String, String)> {
    let mut owners: Vec<(String, String)> = own_gateway_keys()
        .into_iter()
        .map(|(k, who)| (k, who.to_owned()))
        .collect();
    for f in factories.keys() {
        let who = format!("factory {f}");
        owners.push((gateway_key_env(f), who.clone()));
        owners.push((mcp_key_env(f), who.clone()));
        owners.push((concierge_mcp_key_env(f), who));
    }
    for p in concierge.iter().flat_map(|c| c.factories.keys()) {
        owners.push((concierge_mcp_key_env(p), format!("factory {p}")));
    }
    for d in developers.keys() {
        owners.push((developer_key_env(d), format!("developer {d}")));
    }
    owners
}

/// A gateway key is at least this long, so it cannot be guessed.
pub const GATEWAY_KEY_MIN: usize = 32;

/// A caller's key of the industry MCP server is at least this long, and holds
/// only what one tehas MCP key may hold, so a key industry gives a caller is
/// one tehas would take from a file: see [`is_mcp_key`].
pub const MCP_KEY_MIN: usize = GATEWAY_KEY_MIN;

/// The settings of a factory's MCP server, which industry sets for a
/// factory in `[workshop]` or `[concierge]` (tehas `host/docs/mcp-server.md`,
/// "Switching it on").
pub const MCP_SETTINGS: [&str; 3] = ["TEHAS_MCP", "TEHAS_MCP_KEYS", "TEHAS_MCP_DASHBOARD_KEYS"];

/// Whether `key` is one tehas takes in `TEHAS_MCP_KEYS`: at least 32
/// characters of `A-Za-z0-9_-`. tehas stops the server on any other.
pub fn is_mcp_key(key: &str) -> bool {
    key.len() >= 32
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The variable a factory reads the key of model provider `provider` from:
/// `TEHAS_MODEL_KEY_<PROVIDER>`, as tehas names it (`tehas setup`, `lib/models.sh`).
pub fn model_key_env(provider: &str) -> String {
    format!(
        "TEHAS_MODEL_KEY_{}",
        provider.to_ascii_uppercase().replace('-', "_")
    )
}

impl Factory {
    /// It has a `models.json` of its own, so it does not go through the
    /// gateway by default.
    pub fn has_own_models(&self) -> bool {
        self.dir.join(MODELS).is_file()
    }
}

/// How industry reaches a factory's machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Backend {
    /// One Incus system container per factory, named after the project.
    Incus {
        user: String,
        /// The Incus image a new machine starts from.
        image: String,
        /// Where tehas comes from for a factory's machine.
        source: Source,
    },
}

/// Where tehas comes from when a factory is made or upgraded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A signed release of `repo` (`owner/name` on GitHub), at the factory's
    /// tag: its installer makes the machine a tehas host and `tehas setup`
    /// starts the factory; `tehas update --to` moves it. The default.
    Release { repo: String },
    /// The tehas platform repository, as git on this machine reaches it.
    /// Industry clones it at the tag and pushes the checkout in, then runs
    /// `bootstrap.sh` and `install.sh` there. For developing tehas; a
    /// release host has no checkout.
    Checkout { platform: String },
}

/// Where tehas's releases are unless the backend names another repository.
pub const RELEASE_REPO_DEFAULT: &str = "tehas-app/tehas";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    pub ceiling: u32,
    pub max_wait: i64,
    pub stuck_after: i64,
    /// What the pool may spend; [`Budget::is_none`] when it sets none.
    pub budget: Budget,
}

impl Pool {
    pub fn decision(&self) -> decision::Pool {
        decision::Pool {
            ceiling: self.ceiling,
            max_wait: self.max_wait,
            stuck_after: self.stuck_after,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub cpus: u32,
    pub memory_gib: u32,
    pub concurrency: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    pub name: String,
    /// Its tehas instance directory.
    pub dir: PathBuf,
    pub tag: String,
    pub pool: String,
    pub size: String,
    pub priority: Priority,
    /// Its `wip`: the most cycles running and pull requests awaiting review
    /// it may have at once. None sets no cap.
    pub wip: Option<u32>,
    pub machine: FactoryMachine,
    /// What the factory may spend, beside its pool's; [`Budget::is_none`]
    /// when it sets none.
    pub budget: Budget,
    /// Its own `[workshop] tickets`, which wins over industry's.
    pub tickets: Option<Tickets>,
    /// Its own `[workshop] wizard`, which wins over industry's.
    pub wizard: Option<bool>,
    /// Its own `[workshop] obeya`, which wins over industry's.
    pub obeya: Option<bool>,
    /// Its own `[workshop] milestones`. None: the default of
    /// [`Settings::milestones`].
    pub milestones: Option<Milestones>,
    /// How its releases are made, when it says (spec
    /// `2026-11-05-ticket-state.md`, "Milestones"). None: no release buttons.
    pub release: Option<Release>,
    /// Its alerts' settings: its own `[alerts]` keys over industry.toml's,
    /// over the defaults.
    pub alerts: Alerts,
    /// `TEHAS_REPO`, `owner/name`, for the alerts' links.
    pub repo: String,
    /// `TEHAS_DOMAIN`, where its dashboard is, when it sets one. Its shape
    /// is the factory's to check.
    pub domain: Option<String>,
    /// How `industry remanufacture count` splits its product into modules.
    pub remanufacture: Remanufacture,
    /// Its own `[patrol] product`: whether the night guard may scan its
    /// repository. False unless it says so.
    pub patrol_product: bool,
    /// Its `[workshop] retract_links`: see [`Settings::retract_links`].
    pub retract_links: Option<bool>,
    /// Its own `[models]`, which wins over industry's key by key.
    pub models: RoleModels,
    /// Its own `[github]`: the GitHub App it acts as in place of
    /// industry's, with its own installation and rate budget. Its key is
    /// [`FACTORY_APP_KEY`] in its own secrets layer. None: it acts as
    /// industry's app.
    pub app: Option<FactoryGithub>,
}

/// A factory's own `[github]`: its app's ID and slug. The slug is written
/// down, not looked up, because the hosts that need the factory's login
/// (the workshop's chat) hold no key of the factory's; `factory create`
/// checks it against GitHub's answer for the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryGithub {
    pub app_id: u64,
    pub slug: String,
}

impl FactoryGithub {
    /// The app's login as REST gives it, `<slug>[bot]`.
    pub fn login(&self) -> String {
        format!("{}[bot]", self.slug)
    }
}

/// The largest `wip` a factory may set.
pub const WIP_MAX: u32 = 100;

/// A factory's `[remanufacture]` (issue #658, part 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remanufacture {
    /// A module is a directory this many levels deep, or the directory of a
    /// file that sits less deep.
    pub depth: u8,
}

/// The deepest module directory a factory may set.
pub const REMANUFACTURE_DEPTH_MAX: u8 = 6;

impl Default for Remanufacture {
    /// Two levels: `crates/x` in a workspace, `src` in a single crate.
    fn default() -> Self {
        Self { depth: 2 }
    }
}

/// A factory's `[release]`: the files that carry the project's version, and
/// the one line in each that holds it.
///
/// ```toml
/// [release]
/// files = ["Cargo.toml"]
/// pattern = 'version = "{version}"'
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Paths in the repository, relative, without `..`.
    pub files: Vec<String>,
    /// One line, with `{version}` once where the version stands.
    pub pattern: String,
}

/// The most files a release changes.
pub const RELEASE_FILES_MAX: usize = 20;
/// The longest release pattern.
const RELEASE_PATTERN_MAX: usize = 200;

/// A path in a repository a release may write: relative, of plain parts, no
/// `.` or `..`, at most 200 bytes.
pub fn is_repo_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 200
        && p.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
}

fn release_of(at: &str, file: Option<ReleaseFile>, problems: &mut Vec<String>) -> Option<Release> {
    let file = file?;
    let mut ok = true;
    if file.files.is_empty() || file.files.len() > RELEASE_FILES_MAX {
        problems.push(format!(
            "{at}: release files must name 1 to {RELEASE_FILES_MAX} files"
        ));
        ok = false;
    }
    for f in file.files.iter().filter(|f| !is_repo_path(f)) {
        problems.push(format!(
            "{at}: release file {f:?} is not a relative path in the repository"
        ));
        ok = false;
    }
    let mut seen = BTreeSet::new();
    for f in file.files.iter().filter(|f| !seen.insert(f.as_str())) {
        problems.push(format!("{at}: release file {f:?} is named twice"));
        ok = false;
    }
    let p = &file.pattern;
    if p.matches("{version}").count() != 1
        || p.len() > RELEASE_PATTERN_MAX
        || p.chars().any(char::is_control)
    {
        problems.push(format!(
            "{at}: release pattern {p:?} must be one line of at most {RELEASE_PATTERN_MAX} bytes with {{version}} once"
        ));
        ok = false;
    }
    ok.then_some(Release {
        files: file.files,
        pattern: file.pattern,
    })
}

/// What a factory's `[machine]` adds to the image.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryMachine {
    /// apt packages.
    #[serde(default)]
    pub packages: Vec<String>,
    /// The public keys that may log in as the factory's user. Any at all
    /// makes the machine offer SSH.
    #[serde(default)]
    pub ssh_keys: Vec<String>,
}

/// Every problem found, one per line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problems(pub Vec<String>);

impl fmt::Display for Problems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("\n"))
    }
}

impl std::error::Error for Problems {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndustryFile {
    backend: Option<BackendFile>,
    #[serde(default)]
    pool: BTreeMap<String, PoolFile>,
    #[serde(default)]
    size: BTreeMap<String, Size>,
    front: Option<FrontFile>,
    gateway: Option<GatewayFile>,
    millwright: Option<MillwrightFile>,
    workshop: Option<WorkshopFile>,
    /// `[workshop]`'s name before the rename, read as it with a warning.
    /// `[chat]` at all is refused before this is read.
    foreman: Option<WorkshopFile>,
    github: Option<GithubFile>,
    concierge: Option<ConciergeFile>,
    wizard: Option<WizardFile>,
    obeya: Option<ObeyaFile>,
    mcp: Option<McpFile>,
    #[serde(rename = "developer", default)]
    developers: Vec<DeveloperFile>,
    archive: Option<ArchiveFile>,
    disk: Option<DiskFile>,
    warehouse: Option<WarehouseFile>,
    fleet: Option<FleetFile>,
    patrol: Option<PatrolFile>,
    engineer: Option<EngineerFile>,
    alerts: Option<AlertsFile>,
    models: Option<BTreeMap<String, String>>,
    /// Each `[[app]]` is read on its own by [`apps`], so an unknown key drops
    /// that app alone, not the whole file.
    #[serde(rename = "app", default)]
    apps: Vec<toml::Value>,
    #[serde(rename = "skills", default)]
    skills: Vec<SkillsFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillsFile {
    repo: String,
    #[serde(rename = "ref")]
    git_ref: String,
    path: Option<String>,
}

/// `[fleet]` as written: one table per industry, so any other key directly
/// under `[fleet]` fails to parse as one. [`fleet`] refuses the rest.
#[derive(Deserialize)]
#[serde(transparent)]
struct FleetFile {
    industries: BTreeMap<String, FleetIndustryFile>,
}

/// `[fleet.<industry>]` as written. Each key is optional so the table can say
/// what it is malformed about; [`fleet`] is what refuses one that is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FleetIndustryFile {
    factories: Option<Vec<String>>,
    tag: Option<String>,
}

/// `[mcp]` as written. Each key is optional so the section can say what it
/// is malformed about; [`mcp`] is what refuses a section that is.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpFile {
    listen: Option<String>,
    key_env: Option<String>,
    #[serde(default)]
    factories: Vec<String>,
}

/// `[archive]` as written: only `dir`, whose absoluteness [`load`] checks.
/// The check itself lives in [`archive`], as every other section's do.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveFile {
    dir: PathBuf,
}

/// `[disk]` as written. Every key is optional; [`disk`] fills in the rest
/// and checks the whole.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiskFile {
    pool: Option<String>,
    prune_above: Option<u8>,
    prune_undo: Option<u8>,
    prune_free_bytes: Option<u64>,
    hold_above: Option<u8>,
    hold_undo: Option<u8>,
    hold_free_bytes: Option<u64>,
    // The pause step's keys, gone in #828: read only to say they are no
    // longer used, so a host that still sets them loads.
    pause_above: Option<u8>,
    pause_undo: Option<u8>,
    pause_free_bytes: Option<u64>,
}

impl DiskFile {
    /// A note for each key of the gone pause step this `[disk]` still sets.
    fn gone(&self) -> Vec<String> {
        [
            ("pause_above", self.pause_above.is_some()),
            ("pause_undo", self.pause_undo.is_some()),
            ("pause_free_bytes", self.pause_free_bytes.is_some()),
        ]
        .into_iter()
        .filter(|(_, set)| *set)
        .map(|(key, _)| {
            format!(
                "industry.toml: disk {key} is no longer used: the pause step is gone, and on a \
                 low disk the factory's own cycle stop acts; take it out in a pull request"
            )
        })
        .collect()
    }
}

/// `[patrol]` as written: `targets` and `toolchain`, which [`patrol`]
/// checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatrolFile {
    targets: Vec<String>,
    toolchain: Option<String>,
}

/// A factory's `[patrol]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryPatrolFile {
    product: Option<bool>,
}

/// `[warehouse]` as written: only `url`, which [`warehouse`] checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WarehouseFile {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeveloperFile {
    name: String,
    project: String,
    pool: String,
}

/// `schema_floor` is read as any value, so a missing or wrong one is a
/// defect of its app, listed with its others, not a parse error.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AppFile {
    name: String,
    repo: String,
    factory: String,
    schema_floor: Option<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkshopFile {
    listen: String,
    factories: Vec<String>,
    pass_minutes: Option<u32>,
    shift_hours: Option<u32>,
    shift_context_tokens: Option<u64>,
    // Read and ignored, each with a warning (see `obsolete`).
    app_id: Option<toml::Value>,
    installation: Option<toml::Value>,
    login: Option<toml::Value>,
    model: String,
    pool: String,
    vision_model: Option<String>,
    url: Option<String>,
    host_label: Option<String>,
    tickets: Option<String>,
    wizard: Option<bool>,
    obeya: Option<bool>,
    terminal_chat: Option<bool>,
    #[serde(default)]
    senders: BTreeMap<String, SenderFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WizardFile {
    listen: String,
    url: String,
    model: String,
    pool: String,
    limits: Option<WizardLimitsFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObeyaFile {
    listen: String,
    url: String,
    model: String,
    pool: String,
    limits: Option<ObeyaLimitsFile>,
    attachments: Option<bool>,
    memory: Option<ObeyaMemory>,
    release: Option<ObeyaReleaseFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObeyaReleaseFile {
    tag: String,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObeyaLimitsFile {
    messages_per_10_minutes: Option<u32>,
    tokens_per_person_per_day: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineerFile {
    score_model: String,
    check_model: String,
    pool: String,
    factories: Option<Vec<String>>,
    limits: Option<EngineerLimitsFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EngineerLimitsFile {
    tokens_per_day: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WizardLimitsFile {
    messages_per_10_minutes: Option<u32>,
    drafts_per_person: Option<u32>,
    filed_per_person_per_day: Option<u32>,
    tokens_per_factory_per_day: Option<u64>,
    messages_per_draft: Option<u32>,
    tokens_per_draft: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SenderFile {
    factories: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConciergeFile {
    listen: String,
    url: String,
    address_header: String,
    label: Option<String>,
    model: String,
    pool: String,
    // Read and ignored, each with a warning (see `obsolete`).
    app_id: Option<toml::Value>,
    installation: Option<toml::Value>,
    login: Option<toml::Value>,
    limits: Option<LimitsFile>,
    #[serde(default)]
    factory: BTreeMap<String, ConciergeFactoryFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsFile {
    tokens_per_day: Option<u64>,
    conversations_per_day: Option<u32>,
    filed_per_day: Option<u32>,
    messages_per_conversation: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConciergeFactoryFile {
    repo: String,
    dashboard: String,
    mcp_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MillwrightFile {
    login: Option<toml::Value>,
    model: String,
    pool: String,
    tickets: PathBuf,
    factories: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GatewayFile {
    listen: String,
    url: String,
    records: Option<PathBuf>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontFile {
    domain: String,
    listen: String,
    client_id: Option<toml::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackendFile {
    kind: String,
    user: String,
    platform: Option<String>,
    release_repo: Option<String>,
    image: Option<String>,
}

/// The image tehas's bootstrap.sh supports: Ubuntu 26.04.
pub const IMAGE_DEFAULT: &str = "images:ubuntu/26.04";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoolFile {
    ceiling: u32,
    max_wait: Option<i64>,
    stuck_after: Option<i64>,
    #[serde(default)]
    servers: Vec<Server>,
    budget: Option<BudgetFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryFile {
    tag: String,
    pool: String,
    size: String,
    priority: Option<String>,
    wip: Option<u32>,
    public: Option<bool>,
    #[serde(default)]
    machine: FactoryMachine,
    budget: Option<BudgetFile>,
    workshop: Option<FactoryWorkshopFile>,
    /// `[workshop]`'s old name, read as it with a warning.
    foreman: Option<FactoryWorkshopFile>,
    release: Option<ReleaseFile>,
    alerts: Option<AlertsFile>,
    remanufacture: Option<RemanufactureFile>,
    patrol: Option<FactoryPatrolFile>,
    models: Option<BTreeMap<String, String>>,
    github: Option<FactoryGithubFile>,
}

/// A factory's `[github]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryGithubFile {
    app_id: u64,
    slug: String,
}

/// A factory's `[remanufacture]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemanufactureFile {
    depth: Option<u8>,
}

/// A factory's `[release]` as written; [`release_of`] checks it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleaseFile {
    files: Vec<String>,
    pattern: String,
}

/// A factory's `[workshop]`: only what a factory may set apart from industry.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryWorkshopFile {
    tickets: Option<String>,
    wizard: Option<bool>,
    obeya: Option<bool>,
    milestones: Option<String>,
    retract_links: Option<bool>,
}

/// A `[budget]` table, in a pool or in a factory. Both keys are optional so
/// that a good table can say what it is malformed about; the pair is
/// checked by [`budget_problems`], which is what keeps `0` out.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetFile {
    tokens_per_day: Option<u64>,
    tokens_per_month: Option<u64>,
}

impl BudgetFile {
    fn budget(self) -> Budget {
        Budget {
            tokens_per_day: self.tokens_per_day,
            tokens_per_month: self.tokens_per_month,
        }
    }
}

/// A Debian package name. Each goes on apt-get's command line, so nothing it
/// could read as an option.
pub fn is_package(s: &str) -> bool {
    s.len() >= 2
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+.-".contains(&b))
}

/// One public key as `authorized_keys` takes it: a key type, its base64 and
/// perhaps a comment. Nothing before the type, so no `command=` or other
/// option, and a single line.
pub fn is_ssh_key(s: &str) -> bool {
    const TYPES: [&str; 7] = [
        "ssh-ed25519",
        "ssh-rsa",
        "ecdsa-sha2-nistp256",
        "ecdsa-sha2-nistp384",
        "ecdsa-sha2-nistp521",
        "sk-ssh-ed25519@openssh.com",
        "sk-ecdsa-sha2-nistp256@openssh.com",
    ];
    if s.chars().any(char::is_control) {
        return false;
    }
    let mut fields = s.split(' ');
    let (Some(kind), Some(key)) = (fields.next(), fields.next()) else {
        return false;
    };
    TYPES.contains(&kind)
        && !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
}

/// A name that can be a DNS label: the project's name is its dashboard's
/// (`<project>.<domain>`).
pub fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// A plain account name, as tehas's bootstrap.sh takes one. It goes into a
/// command line, so nothing else is taken.
pub fn is_user(s: &str) -> bool {
    s.len() <= 32
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Where git can clone the platform from: a URL or a path, never one that
/// carries a password (rule 5), and nothing git would read as an option.
pub fn is_platform(s: &str) -> bool {
    if s.is_empty() || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    match s.split_once("://") {
        Some((_, rest)) => {
            let authority = rest.split('/').next().unwrap_or("");
            !authority.contains('@')
                || authority
                    .split('@')
                    .next()
                    .is_some_and(|u| !u.contains(':'))
        }
        None => true,
    }
}

/// A release tag: `vX.Y.Z`, with an optional `-pre.release` part.
pub fn is_tag(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('v') else {
        return false;
    };
    let (version, pre) = match rest.split_once('-') {
        Some((v, p)) => (v, Some(p)),
        None => (rest, None),
    };
    let numbers: Vec<&str> = version.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && pre.is_none_or(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        })
}

fn priority(s: &str) -> Option<Priority> {
    match s {
        "high" => Some(Priority::High),
        "normal" => Some(Priority::Normal),
        "low" => Some(Priority::Low),
        _ => None,
    }
}

/// Words that mark a variable as a secret. Secrets go in the factory's
/// `~/.config/tehas/env`, which industry writes from its own secrets.
const SECRET_WORDS: [&str; 9] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "PRIVATE",
    "KEY",
    "SECRETS",
    "PASSWORDS",
    "KEYS",
];

fn is_variable_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_variable_name(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(is_variable_char)
}

/// What a file the shell sources reads as.
enum Token {
    /// A word as written, quotes kept. A `$(...)` stays in its word, and its
    /// own words come as tokens too.
    Word(String),
    /// The text of a here document. No word of it is a setting, but a
    /// command in it can make one.
    Document(String),
    /// The end of a command.
    End,
}

const UNREADABLE: &str = "cannot be read: a quote, an expansion or a here document does not end";

/// How deep quotes and expansions may nest before the reader gives up.
const NESTING: usize = 64;

/// Reads a file the shell sources. An `instance.env` is run, not parsed, so
/// it can hold any shell, and this does not stop at `NAME=value` lines. It
/// follows the shell's words and nothing of what they do.
struct ShellReader {
    chars: Vec<char>,
    at: usize,
    tokens: Vec<Token>,
    /// Here documents opened on this line: the end line and whether tabs
    /// before a line are dropped.
    documents: Vec<(String, bool)>,
    nesting: usize,
    /// Cleared when something does not end, as then the rest of the file is
    /// not known to be what it was read as.
    whole: bool,
}

impl ShellReader {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.at += 1;
        Some(c)
    }

    fn raw(&self, from: usize) -> String {
        self.chars[from..self.at].iter().collect()
    }

    /// The text since `from` with continued lines joined.
    fn joined(&self, from: usize) -> String {
        self.raw(from).replace("\\\n", "")
    }

    fn word(&mut self, word: &mut String) {
        if !word.is_empty() {
            self.tokens.push(Token::Word(std::mem::take(word)));
        }
    }

    fn end(&mut self, word: &mut String) {
        self.word(word);
        self.tokens.push(Token::End);
    }

    /// The commands up to the end of the file or, `nested`, of a `$(`.
    fn commands(&mut self, nested: bool) {
        let mut word = String::new();
        let mut parens = 0;
        let mut backticks = false;
        while let Some(c) = self.next() {
            let from = self.at - 1;
            match c {
                '\\' => match self.next() {
                    None | Some('\n') => {}
                    Some(next) => word.extend([c, next]),
                },
                '\'' => {
                    self.single(word.ends_with('$'));
                    word.push_str(&self.raw(from));
                }
                '"' => {
                    self.double();
                    word.push_str(&self.joined(from));
                }
                '$' if matches!(self.peek(0), Some('(' | '{' | '[')) => {
                    self.dollar(false);
                    word.push_str(&self.joined(from));
                }
                '[' if is_variable_name(&word) && self.subscript() => {
                    word.push_str(&self.joined(from));
                }
                '(' if word.is_empty() && self.arithmetic() => {
                    word.push_str(&self.joined(from));
                }
                '#' if word.is_empty() => {
                    while self
                        .peek(0)
                        .is_some_and(|q| q != '\n' && !(backticks && q == '`'))
                    {
                        self.at += 1;
                    }
                }
                '\n' => {
                    self.end(&mut word);
                    self.document_bodies();
                }
                // Not `is_whitespace`: the shell parts words on these and
                // nothing else, so a no-break space is part of a word.
                ' ' | '\t' | '>' => self.word(&mut word),
                '<' => {
                    self.word(&mut word);
                    match (self.peek(0), self.peek(1)) {
                        (Some('<'), Some('<')) => self.at += 2,
                        (Some('<'), _) => {
                            self.at += 1;
                            self.document_opens();
                        }
                        _ => {}
                    }
                }
                ';' | '&' | '|' => self.end(&mut word),
                '`' => {
                    self.end(&mut word);
                    backticks = !backticks;
                }
                '(' => {
                    self.end(&mut word);
                    parens += 1;
                }
                ')' => {
                    self.end(&mut word);
                    if parens == 0 && nested {
                        return;
                    }
                    parens = (parens - 1).max(0);
                }
                _ => word.push(c),
            }
        }
        self.word(&mut word);
        self.document_bodies();
        if nested || backticks {
            self.whole = false;
        }
    }

    /// Past the end of a quote already opened. Only `$'...'` lets a
    /// backslash hide a quote.
    fn single(&mut self, escapes: bool) {
        while let Some(q) = self.next() {
            match q {
                '\'' => return,
                '\\' if escapes => self.at += 1,
                _ => {}
            }
        }
        self.whole = false;
    }

    fn double(&mut self) {
        while let Some(q) = self.next() {
            match q {
                '"' => return,
                '\\' => self.at += 1,
                '`' => self.backticks(),
                '$' if matches!(self.peek(0), Some('(' | '{' | '[')) => self.dollar(true),
                _ => {}
            }
        }
        self.whole = false;
    }

    fn backticks(&mut self) {
        while let Some(q) = self.next() {
            match q {
                '`' => return,
                '\\' => self.at += 1,
                _ => {}
            }
        }
        self.whole = false;
    }

    /// Past the end of the `$(`, `$((`, `${` or `$[` that is next. Every
    /// nesting comes through here.
    fn dollar(&mut self, quoted: bool) {
        if self.nesting == NESTING {
            self.at = self.chars.len();
            self.whole = false;
            return;
        }
        self.nesting += 1;
        match self.next() {
            Some('{') => self.expansion(quoted),
            Some('[') => {
                if self.chars[self.at..].contains(&']') {
                    self.at += self.chars[self.at..]
                        .iter()
                        .take_while(|c| **c != ']')
                        .count()
                        + 1;
                } else {
                    self.at = self.chars.len();
                    self.whole = false;
                }
            }
            _ => {
                if !self.arithmetic() {
                    self.commands(true);
                }
            }
        }
        self.nesting -= 1;
    }

    /// Past the `}` of a `${`. Inside double quotes an apostrophe is a letter.
    fn expansion(&mut self, quoted: bool) {
        while let Some(q) = self.next() {
            match q {
                '}' => return,
                '\\' => self.at += 1,
                '\'' if !quoted => self.single(false),
                '"' => self.double(),
                '`' => self.backticks(),
                '$' if matches!(self.peek(0), Some('(' | '{' | '[')) => self.dollar(quoted),
                _ => {}
            }
        }
        self.whole = false;
    }

    /// With the first `(` read: past a `((...))`, if that is what is next. In
    /// one a `#` opens no comment and `<<` no here document.
    fn arithmetic(&mut self) -> bool {
        if self.peek(0) != Some('(') {
            return false;
        }
        let mut parens = 0;
        for at in self.at + 1..self.chars.len() {
            match self.chars[at] {
                '(' => parens += 1,
                ')' if parens > 0 => parens -= 1,
                ')' if self.chars.get(at + 1) == Some(&')') => {
                    self.at = at + 2;
                    return true;
                }
                ')' => return false,
                _ => {}
            }
        }
        false
    }

    /// With the `[` after a name read: past `[...]`, if an assignment comes
    /// after it. A space in a subscript does not end the word.
    fn subscript(&mut self) -> bool {
        for at in self.at..self.chars.len() {
            match self.chars[at] {
                '\n' => return false,
                ']' if self.chars.get(at + 1) == Some(&'=')
                    || self.chars[at + 1..].starts_with(&['+', '=']) =>
                {
                    self.at = at + 1;
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// With `<<` read: the end line of a here document, to read on the next
    /// line. Quotes in it say how the text is read, and are not part of it.
    fn document_opens(&mut self) {
        let tabs = self.peek(0) == Some('-');
        if tabs {
            self.at += 1;
        }
        while matches!(self.peek(0), Some(' ' | '\t')) {
            self.at += 1;
        }
        let mut end = String::new();
        while let Some(c) = self.peek(0) {
            if " \t\n;&|()<>".contains(c) {
                break;
            }
            self.at += 1;
            match c {
                '\\' => end.extend(self.next()),
                '\'' | '"' => {
                    while let Some(q) = self.next().filter(|q| *q != c) {
                        end.push(q);
                    }
                }
                _ => end.push(c),
            }
        }
        self.documents.push((end, tabs));
    }

    fn document_bodies(&mut self) {
        for (end, tabs) in std::mem::take(&mut self.documents) {
            let mut body = String::new();
            loop {
                if self.at >= self.chars.len() {
                    self.whole = false;
                    break;
                }
                let from = self.at;
                while self.next().is_some_and(|c| c != '\n') {}
                let line = self.raw(from);
                let line = line.strip_suffix('\n').unwrap_or(&line);
                let seen = if tabs {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if seen == end {
                    break;
                }
                body.push_str(line);
                body.push('\n');
            }
            self.tokens.push(Token::Document(body));
        }
    }
}

/// The tokens of a file the shell sources, and whether every quote,
/// expansion and here document in it ended.
fn shell_tokens(text: &str) -> (Vec<Token>, bool) {
    let mut reader = ShellReader {
        chars: text.chars().collect(),
        at: 0,
        tokens: Vec::new(),
        documents: Vec::new(),
        nesting: 0,
        whole: true,
    };
    reader.commands(false);
    (reader.tokens, reader.whole)
}

/// Whether a file the shell sources could be followed to its end. If it
/// could not, what the other checks saw in it says nothing.
pub fn env_is_readable(text: &str) -> bool {
    shell_tokens(text).1
}

/// The variable a word sets and the value it gives, as written. An element
/// of an array sets its variable.
fn assignment(word: &str) -> Option<(&str, &str)> {
    let end = word.find(|c| !is_variable_char(c))?;
    let (name, rest) = word.split_at(end);
    let rest = match rest.strip_prefix('[') {
        Some(inner) => inner
            .match_indices(']')
            .map(|(at, _)| &inner[at + 1..])
            .find(|r| r.starts_with('=') || r.starts_with("+="))?,
        None => rest,
    };
    let value = rest.strip_prefix("+=").or_else(|| rest.strip_prefix('='))?;
    is_variable_name(name).then_some((name, value))
}

/// The variables a file the shell sources sets, each with its value as
/// written.
fn assignments(text: &str) -> Vec<(String, String)> {
    shell_tokens(text)
        .0
        .iter()
        .filter_map(|t| match t {
            Token::Word(word) => assignment(word),
            _ => None,
        })
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .collect()
}

/// `head` without a `[...]` at its end.
fn without_subscript(head: &str) -> &str {
    if !head.ends_with(']') {
        return head;
    }
    let mut depth = 0;
    for (at, c) in head.char_indices().rev() {
        match c {
            ']' => depth += 1,
            '[' => {
                depth -= 1;
                if depth == 0 {
                    return &head[..at];
                }
            }
            _ => {}
        }
    }
    head
}

/// Each `NAME=` anywhere in `text`, also inside a quote, with what follows
/// it. `eval "A=b"` sets a variable no word shows, and `${A:=b}` is written
/// with a colon.
fn names_set_in(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.match_indices('=').filter_map(|(at, _)| {
        let head = without_subscript(text[..at].trim_end_matches(['+', ':']));
        let start = head.trim_end_matches(is_variable_char).len();
        let name = &head[start..];
        (!name.is_empty()).then_some((name, &text[at + 1..]))
    })
}

/// Whether a variable given `value` holds a secret. `TOKENS` is the one word
/// that is also a count, as in `PI_RESERVE_TOKENS=16384`.
fn looks_secret(name: &str, value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    name.split('_').any(|part| {
        let part = part.to_ascii_uppercase();
        SECRET_WORDS.contains(&part.as_str())
            || (part == "TOKENS" && !value.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// A word with its quotes gone, as the command it reaches gets it. In
/// `$'...'` a line end or a tab is two letters as written.
fn unquoted(word: &str) -> String {
    let ansi = word.contains("$'");
    let mut out = String::new();
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {}
            '$' if matches!(chars.peek(), Some('\'' | '"')) => {}
            '\\' => match chars.next() {
                Some('n') if ansi => out.push('\n'),
                Some('t') if ansi => out.push('\t'),
                Some(next) => out.push(next),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}

/// What a word without its quotes may name, for a command that takes a name:
/// `NAME`, `NAME[0]`, `R=NAME` for a reference, or `-vNAME`, as `-a`, `-p` and
/// `-v` are the options that take one.
fn name_given(word: &str) -> &str {
    let word = assignment(word).map_or(word, |(_, value)| value);
    let name = match word.strip_prefix('-') {
        Some(options) => options.split_once(['a', 'p', 'v']).map_or("", |(_, n)| n),
        None => word,
    };
    name.split('[').next().unwrap_or("")
}

/// The commands that set a variable they name without a `=`, and those that
/// take `R=NAME`.
const NAMING_COMMANDS: [&str; 11] = [
    "read",
    "printf",
    "mapfile",
    "readarray",
    "getopts",
    "wait",
    "for",
    "select",
    "declare",
    "typeset",
    "local",
];

fn secrets_in(text: &str, depth: usize, found: &mut Vec<String>) {
    let mut naming = false;
    for token in shell_tokens(text).0 {
        let (word, read_again) = match &token {
            Token::End => {
                naming = false;
                continue;
            }
            Token::Word(word) => (word, false),
            Token::Document(body) => (body, true),
        };
        let plain = unquoted(word);
        naming = (naming && plain != "in") || NAMING_COMMANDS.contains(&plain.as_str());
        let set = names_set_in(&plain)
            .filter(|(name, value)| looks_secret(name, value))
            .map(|(name, _)| name);
        // `TOKENS` under a command that takes a name is no count.
        let name = name_given(&plain);
        let given = is_variable_name(name)
            && if naming {
                looks_secret(name, "x")
            } else {
                name.bytes().all(|b| !b.is_ascii_lowercase()) && looks_secret(name, "")
            };
        for name in set.chain(given.then_some(name)) {
            if !found.iter().any(|f| f == name) {
                found.push(name.to_owned());
            }
        }
        // A string can be `eval`'s, so a command in it counts. Without its
        // quotes it is shorter, so this ends.
        if (read_again || plain != *word) && depth < NESTING {
            secrets_in(&plain, depth + 1, found);
        }
    }
}

/// The secrets a file the shell sources sets, by variable name. It errs
/// towards too many: `read NAME` and `printf -v NAME` set one by a bare word,
/// so a bare upper case name counts, in a string too, and so does a value
/// that is one. In lower case it takes a command that sets a name. A name
/// put together when the file runs cannot be read here.
pub fn secrets_in_env(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    secrets_in(text, 0, &mut found);
    found
}

/// Why an `instance.env` cannot run at a size with `concurrency` cycles, if
/// it cannot. The size sets `TEHAS_TICKET_CONCURRENCY`, or `TEHAS_MAX_CYCLES`
/// from tehas v0.31.0, and tehas refuses it above 1 together with
/// `TEHAS_CONCURRENCY` above 1.
pub fn concurrency_in_env(text: &str, concurrency: u32) -> Vec<String> {
    assignments(text)
        .into_iter()
        .filter_map(|(name, value)| match name.as_str() {
            n @ ("TEHAS_TICKET_CONCURRENCY" | "TEHAS_MAX_CYCLES") => Some(format!(
                "{n} is set by the factory's size in industry.toml; take it out"
            )),
            "TEHAS_CONCURRENCY" if concurrency > 1 && value.trim_matches(['"', '\'']) != "1" => {
                Some(format!(
                    "TEHAS_CONCURRENCY is {value} and the size runs {concurrency} cycles; tehas takes only one of them above 1"
                ))
            }
            _ => None,
        })
        .collect()
}

/// Whether `k` names a key rather than being one: `$TEHAS_MODEL_KEY_<NAME>`
/// or `${TEHAS_MODEL_KEY_<NAME>}`.
fn is_model_key(k: &str) -> bool {
    let Some(k) = k.strip_prefix('$') else {
        return false;
    };
    let k = k.trim_start_matches('$');
    let k = k
        .strip_prefix('{')
        .and_then(|k| k.strip_suffix('}'))
        .unwrap_or(k);
    k.strip_prefix("TEHAS_MODEL_KEY_").is_some_and(|n| {
        !n.is_empty()
            && n.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// The providers in `models.json` whose `apiKey` or `backupApiKey` could
/// be a key itself: anything but `$TEHAS_MODEL_KEY_<NAME>` or a short
/// lowercase word such as `unused`.
pub fn secrets_in_models(text: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let Some(providers) = v.get("providers").and_then(|p| p.as_object()) else {
        return Ok(Vec::new());
    };
    let word = |k: &str| (1..=16).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_lowercase());
    let mut out = Vec::new();
    for (name, p) in providers {
        for field in ["apiKey", "backupApiKey"] {
            match p.get(field) {
                None => {}
                Some(serde_json::Value::String(k)) if is_model_key(k) || word(k) => {}
                Some(_) => out.push(format!("{name}.{field}")),
            }
        }
    }
    Ok(out)
}

/// The ends of a JSON key whose value is a credential, lower case. A number
/// or a boolean under one is not: `maxTokens`, `authHeader`.
const CREDENTIAL_KEYS: [&str; 13] = [
    "token",
    "tokens",
    "secret",
    "secrets",
    "password",
    "passwd",
    "key",
    "keys",
    "auth",
    "authorization",
    "credential",
    "credentials",
    "headers",
];

/// Whether a string carries a credential itself, whatever its key: a URL
/// with a user or with a secret in its query, or an `Authorization` value.
fn carries_credential(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("bearer ") || lower.starts_with("basic ") {
        return true;
    }
    let Some((_, rest)) = s.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let user = authority.rsplit_once('@').map(|(user, _)| user);
    // `git@` is how every ssh remote is written, and holds nothing.
    user.is_some_and(|u| u != "git")
        || names_set_in(rest).any(|(name, value)| looks_secret(name, value))
}

/// Each place under `v` that holds a credential, by its path. The path is
/// all the caller may print: the value is the secret.
fn credentials(v: &serde_json::Value, path: &str, out: &mut Vec<String>) {
    use serde_json::Value;
    match v {
        Value::Object(fields) => {
            for (key, value) in fields {
                let at = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                let filled = match value {
                    Value::String(s) => !s.is_empty() && !is_model_key(s),
                    Value::Object(o) => !o.is_empty(),
                    Value::Array(a) => !a.is_empty(),
                    _ => false,
                };
                let key = key.to_ascii_lowercase();
                if filled && CREDENTIAL_KEYS.iter().any(|end| key.ends_with(end)) {
                    out.push(at);
                } else {
                    credentials(value, &at, out);
                }
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                credentials(item, &format!("{path}[{i}]"), out);
            }
        }
        Value::String(s) if carries_credential(s) => out.push(path.to_owned()),
        _ => {}
    }
}

/// The places in a `settings.json` that hold a credential.
pub fn credentials_in_settings(text: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    credentials(&v, "", &mut out);
    out.sort();
    Ok(out)
}

/// The places in a `models.json` that hold a credential, leaving the
/// provider's `apiKey` and `backupApiKey` to [`secrets_in_models`]. `create`
/// puts a `baseUrl` on `tehas setup`'s command line, so a provider's URLs
/// follow [`is_server_url`].
pub fn credentials_in_models(text: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    credentials(&v, "", &mut out);
    let Some(providers) = v.get("providers").and_then(|p| p.as_object()) else {
        return Ok(out);
    };
    for (name, p) in providers {
        out.retain(|at| {
            at != &format!("providers.{name}.apiKey")
                && at != &format!("providers.{name}.backupApiKey")
        });
        for field in ["baseUrl", "backupBaseUrl"] {
            let at = format!("providers.{name}.{field}");
            let bad = p
                .get(field)
                .is_some_and(|u| !u.as_str().is_some_and(is_server_url));
            if bad && !out.contains(&at) {
                out.push(at);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The problem of a credential at `place` in `file`. It names where, never
/// what.
fn credential(file: &str, place: &str) -> String {
    format!(
        "{file}: {place} may hold a credential or a URL with a user or a query; secrets go in industry's secrets, never in the repository"
    )
}

/// The refusal of industry.toml's chat-era name for `[workshop]`, None when
/// there is none. `[chat]` is two renames back and no longer read; `[foreman]`
/// is read as `[workshop]`, with a warning.
fn old_workshop_tables(table: &toml::Table) -> Option<String> {
    if table.contains_key("chat") {
        Some(format!(
            "industry.toml: [chat] is [workshop]'s chat-era name and is no longer read; {CHAT_ERA_UPGRADE}"
        ))
    } else if table.contains_key("foreman") && table.contains_key("workshop") {
        Some(
            "industry.toml: both [workshop] and [foreman]; [foreman] is [workshop]'s old name, keep only [workshop]"
                .to_owned(),
        )
    } else {
        None
    }
}

/// Read the settings under `root`, the repository's top. Any problem,
/// industry's or one factory's, refuses them all: for the commands that
/// check, deploy or change the industry. See [`load_each`].
pub fn load(root: &Path) -> Result<Settings, Problems> {
    let s = load_each(root)?;
    if s.refused.is_empty() {
        return Ok(s);
    }
    Err(Problems(s.refused.into_values().flatten().collect()))
}

/// Read the settings under `root`, refusing a factory whose own files have a
/// problem and keeping the rest. A problem in a factory's directory (a file
/// it may not hold, a malformed `factory.toml` or `instance.env`, models no
/// server serves) puts that factory in [`Settings::refused`]; a section of
/// industry.toml that names it skips it, so the refusal is said once, of the
/// file at fault. A problem of industry.toml, of a section's use of a
/// factory, or of a factory's directory name is industry's, and refuses
/// everything, as [`load`] does.
pub fn load_each(root: &Path) -> Result<Settings, Problems> {
    let mut problems = Vec::new();
    let mut refused = Refused::new();

    let industry = root.join("industry.toml");
    let text = match std::fs::read_to_string(&industry) {
        Ok(text) => text,
        Err(e) => return Err(Problems(vec![format!("industry.toml: {e}")])),
    };
    // Checked on the bare table, so that what the old tables hold cannot
    // hide the refusal behind a parse error.
    if let Ok(table) = text.parse::<toml::Table>()
        && let Some(why) = old_workshop_tables(&table)
    {
        return Err(Problems(vec![why]));
    }
    let file: IndustryFile = match toml::from_str(&text) {
        Ok(f) => f,
        Err(e) => return Err(Problems(vec![format!("industry.toml: {e}")])),
    };

    let backend = match file.backend {
        None => {
            problems.push("industry.toml: no [backend]".to_owned());
            None
        }
        Some(b) => {
            if b.kind != "incus" {
                problems.push(format!(
                    "industry.toml: backend kind {:?} is not incus",
                    b.kind
                ));
            }
            if !is_user(&b.user) {
                problems.push(format!(
                    "industry.toml: backend user {:?} is not a plain account name",
                    b.user
                ));
            }
            let source = match (b.platform, b.release_repo) {
                (Some(_), Some(_)) => {
                    problems.push(
                        "industry.toml: backend names both platform and release_repo; factories come from one of them"
                            .to_owned(),
                    );
                    None
                }
                (Some(platform), None) => {
                    if !is_platform(&platform) {
                        problems.push(format!(
                            "industry.toml: backend platform {platform:?} is not a git URL or path without a password"
                        ));
                    }
                    Some(Source::Checkout { platform })
                }
                (None, repo) => {
                    let repo = repo.unwrap_or_else(|| RELEASE_REPO_DEFAULT.to_owned());
                    if !is_repo(&repo) {
                        problems.push(format!(
                            "industry.toml: backend release_repo {repo:?} is not owner/name"
                        ));
                    }
                    Some(Source::Release { repo })
                }
            };
            let image = b.image.unwrap_or_else(|| IMAGE_DEFAULT.to_owned());
            if image.is_empty() || image.starts_with('-') || image.chars().any(char::is_whitespace)
            {
                problems.push(format!(
                    "industry.toml: backend image {image:?} is not an image name"
                ));
            }
            source.map(|source| Backend::Incus {
                user: b.user,
                image,
                source,
            })
        }
    };

    let mut pools = BTreeMap::new();
    let mut servers = BTreeMap::new();
    for (name, p) in file.pool {
        if !is_name(&name) {
            problems.push(format!("industry.toml: pool {name:?} is not a name"));
        }
        if p.ceiling == 0 {
            problems.push(format!(
                "industry.toml: pool {name}: ceiling 0 starts nothing; drain the factories instead"
            ));
        }
        let max_wait = p.max_wait.unwrap_or(MAX_WAIT_DEFAULT);
        if max_wait < 1 {
            problems.push(format!(
                "industry.toml: pool {name}: max_wait must be at least 1 second"
            ));
        }
        let stuck_after = p.stuck_after.unwrap_or(STUCK_AFTER_DEFAULT);
        if stuck_after < TURN || stuck_after % TURN != 0 {
            problems.push(format!(
                "industry.toml: pool {name}: stuck_after must be a whole number of {TURN} s loop turns"
            ));
        }
        for server in &p.servers {
            problems.extend(server_problems(&name, server));
        }
        let budget = p.budget.map(|b| b.budget()).unwrap_or_default();
        problems.extend(budget_problems(
            &format!("industry.toml: pool {name}:"),
            &budget,
        ));
        servers.insert(name.clone(), p.servers);
        pools.insert(
            name,
            Pool {
                ceiling: p.ceiling,
                max_wait,
                stuck_after,
                budget,
            },
        );
    }
    for (name, s) in &file.size {
        if !is_name(name) {
            problems.push(format!("industry.toml: size {name:?} is not a name"));
        }
        if s.cpus == 0 || s.memory_gib == 0 || s.concurrency == 0 {
            problems.push(format!(
                "industry.toml: size {name}: cpus, memory_gib and concurrency must be at least 1"
            ));
        }
    }

    if let Some(f) = &file.front {
        problems.extend(front_problems(f));
    }
    let gateway = match file.gateway {
        Some(g) => gateway(root, g, servers, &mut problems),
        None => {
            if servers.values().any(|s| !s.is_empty()) {
                problems.push(
                    "industry.toml: pools name model servers and there is no [gateway] to serve them"
                        .to_owned(),
                );
            }
            None
        }
    };

    let mut notes = Vec::new();
    let mut obsolete = Vec::new();
    if file.foreman.is_some() {
        obsolete.push("[foreman]".to_owned());
    }
    // [foreman] is [workshop]'s old name, read as it; both is refused above.
    let workshop_file = file.workshop.or(file.foreman);
    if let Some(w) = &workshop_file {
        for (name, set) in [
            ("[workshop] app_id", w.app_id.is_some()),
            ("[workshop] installation", w.installation.is_some()),
            ("[workshop] login", w.login.is_some()),
        ] {
            if set {
                obsolete.push(name.to_owned());
            }
        }
    }
    if let Some(c) = &file.concierge {
        for (name, set) in [
            ("[concierge] app_id", c.app_id.is_some()),
            ("[concierge] installation", c.installation.is_some()),
            ("[concierge] login", c.login.is_some()),
        ] {
            if set {
                obsolete.push(name.to_owned());
            }
        }
    }
    if file.millwright.as_ref().is_some_and(|m| m.login.is_some()) {
        obsolete.push("[millwright] login".to_owned());
    }
    if file.front.as_ref().is_some_and(|f| f.client_id.is_some()) {
        obsolete.push("[front] client_id".to_owned());
    }
    let github = file.github.map(|g| {
        if g.app_id == 0 {
            problems.push("industry.toml: github app_id 0 is not an ID".to_owned());
        }
        Github { app_id: g.app_id }
    });
    let alerts = alerts_of(
        "industry.toml",
        Alerts::default(),
        file.alerts.as_ref(),
        &mut problems,
    );
    let models = role_models("industry.toml", file.models, &mut problems);
    if !models.is_empty() {
        match gateway.as_ref().map(|g| g.catalog.as_ref()) {
            None => problems.push(
                "industry.toml: [models] names models of industry's models.json, and there is no [gateway] to serve them"
                    .to_owned(),
            ),
            // Its own problem says why it could not be read.
            Some(None) => {}
            Some(Some(catalog)) => {
                if let Err(p) = models.env(catalog) {
                    problems.extend(p.into_iter().map(|p| format!("industry.toml: {p}")));
                }
            }
        }
    }

    let mut factories = BTreeMap::new();
    let dir = root.join("factories");
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    };
    let entries = match entries {
        Ok(e) => e,
        Err(e) => {
            problems.push(format!("factories: {e}"));
            Vec::new()
        }
    };
    let mut names: Vec<(String, PathBuf)> = entries
        .iter()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    names.sort();
    for (name, path) in names {
        let at = format!("factories/{name}");
        if !path.is_dir() {
            problems.push(format!("{at}: not a directory"));
            continue;
        }
        if !is_name(&name) {
            problems.push(format!(
                "{at}: not a project name (lowercase letters, digits and -)"
            ));
            continue;
        }
        if let Some(why) = reserved_factory_name(&name) {
            problems.push(format!("{at}: {why}"));
            continue;
        }
        // A factory's machine is the Incus container of its name, so a
        // factory under one of these would be taken for the workshop's.
        if workshop_file.is_some() && WORKSHOP_CONTAINERS.contains(&name.as_str()) {
            problems.push(format!(
                "{at}: {name} is the workshop's container, or its name before the rename; \
                 pick another project name"
            ));
            continue;
        }
        let given = Given {
            pools: &pools,
            sizes: &file.size,
            alerts,
            models: &models,
            catalog: gateway.as_ref().and_then(|g| g.catalog.as_ref()),
            github,
        };
        match factory(&name, &at, &path, &given, &mut obsolete) {
            Ok(f) => {
                let mut own = Vec::new();
                if gateway.is_none() && !f.has_own_models() {
                    own.push(format!(
                        "{at}/{MODELS}: missing, and industry.toml has no [gateway] to give the factory industry's"
                    ));
                }
                if let Some(g) = &gateway
                    && !f.has_own_models()
                    && g.has_servers(&f.pool)
                {
                    for (var, model) in factory_models_in(&f, &models) {
                        if !g.serves(&f.pool, &model) {
                            own.push(format!(
                                "{at}: {var} {model:?} is served by no server of pool {}; add it to a server's models in industry.toml",
                                f.pool
                            ));
                        }
                    }
                }
                if own.is_empty() {
                    factories.insert(name, f);
                } else {
                    refused.insert(name, own);
                }
            }
            Err(p) => {
                refused.insert(name, p);
            }
        }
    }

    if github.is_none()
        && (!factories.is_empty()
            || workshop_file.is_some()
            || file.millwright.is_some()
            || file.engineer.is_some())
    {
        // Not a refusal: an industry that has not yet got `[github]` (the
        // old binaries refuse the table, so it cannot be added before the
        // upgrade) is upgraded, and each command that acts as the app asks
        // for it by [`app_id`].
        notes.push(NO_GITHUB_NOTE.to_owned());
    }
    let millwright = file
        .millwright
        .and_then(|b| millwright(b, gateway.as_ref(), &factories, &refused, &mut problems));
    let workshop_given = workshop_file.is_some();
    let workshop = workshop_file
        .and_then(|c| workshop(c, gateway.as_ref(), &factories, &refused, &mut problems));
    // One gateway key is one caller on one pool, so a workshop pool unlike
    // millwright's would load and then be ignored.
    if let (Some(c), Some(m)) = (&workshop, &millwright)
        && c.pool != m.pool
    {
        problems.push(format!(
            "industry.toml: workshop pool {:?} is not millwright's pool {:?}; they share millwright's gateway key",
            c.pool, m.pool
        ));
    }
    // Industry keeps milestones only where it keeps the tickets: the
    // milestones pass runs for managed factories alone.
    for (name, f) in &factories {
        let tickets = f
            .tickets
            .or_else(|| workshop.as_ref().map(|w| w.tickets))
            .unwrap_or_default();
        if f.milestones == Some(Milestones::Industry) && tickets != Tickets::Managed {
            problems.push(format!(
                "factories/{name}/factory.toml: workshop milestones \"industry\" needs workshop tickets \"managed\"; set tickets = \"managed\", or milestones = \"hand\" or \"none\""
            ));
        }
    }
    let concierge = file
        .concierge
        .and_then(|c| concierge(c, gateway.as_ref(), &factories, &refused, &mut problems));
    let wizard = match file.wizard {
        Some(w) => wizard(w, gateway.as_ref(), workshop_given, &mut problems),
        None => {
            for name in factories.keys() {
                if wizard_on(factories.get(name), workshop.as_ref()) {
                    problems.push(format!(
                        "factories/{name}: workshop wizard is on for {name}, and industry.toml has no [wizard]"
                    ));
                }
            }
            None
        }
    };
    // The wizard uses millwright's gateway key, as the workshop does.
    if let (Some(w), Some(m)) = (&wizard, &millwright)
        && w.pool != m.pool
    {
        problems.push(format!(
            "industry.toml: wizard pool {:?} is not millwright's pool {:?}; they share millwright's gateway key",
            w.pool, m.pool
        ));
    }
    let obeya = match file.obeya {
        Some(o) => obeya(o, root, gateway.as_ref(), workshop_given, &mut problems),
        None => {
            for name in factories.keys() {
                if obeya_on(factories.get(name), workshop.as_ref()) {
                    problems.push(format!(
                        "factories/{name}: workshop obeya is on for {name}, and industry.toml has no [obeya]"
                    ));
                }
            }
            None
        }
    };
    // Obeya uses millwright's gateway key, as the wizard does.
    if let (Some(o), Some(m)) = (&obeya, &millwright)
        && o.pool != m.pool
    {
        problems.push(format!(
            "industry.toml: obeya pool {:?} is not millwright's pool {:?}; they share millwright's gateway key",
            o.pool, m.pool
        ));
    }
    // The sign-in hands a code to one origin, and each origin is one program's.
    if let (Some(o), Some(w)) = (&obeya, &wizard)
        && o.url == w.url
    {
        problems.push(format!(
            "industry.toml: obeya url {:?} is the wizard's; each needs its own",
            o.url
        ));
    }
    // Cookies go by host, whatever the port: on the landing site's host, a
    // dashboard's or the wizard's, Obeya's would mix with theirs, and Obeya
    // refuses a dashboard on its own host.
    if let Some(o) = &obeya {
        let landing = workshop.as_ref().and_then(|w| w.url.as_deref());
        let host = origin_host(&o.url);
        let taken = landing
            .map(str::to_owned)
            .into_iter()
            .chain(
                factories
                    .keys()
                    .filter_map(|f| landing.and_then(|l| dashboard_origin(l, f))),
            )
            .chain(wizard.as_ref().map(|w| w.url.clone()))
            .find(|other| origin_host(other) == host);
        if let Some(other) = taken {
            problems.push(format!(
                "industry.toml: obeya url {:?} is on the host of {other:?}; Obeya needs a host of its own",
                o.url
            ));
        }
    }
    let token_envs: Vec<&str> = gateway
        .iter()
        .flat_map(|g| g.servers.values().flatten())
        .filter_map(|s| s.token_env.as_deref())
        .collect();
    let mcp = file
        .mcp
        .and_then(|m| mcp(m, &factories, &token_envs, &refused, &mut problems));
    let archive = file.archive.and_then(|a| archive(a, &mut problems));
    let disk_file = file.disk.unwrap_or_default();
    notes.extend(disk_file.gone());
    let disk = disk(disk_file, &mut problems);
    let warehouse = file
        .warehouse
        .and_then(|w| warehouse(w, archive.is_some(), &mut problems));
    let fleet = file
        .fleet
        .and_then(|f| fleet(f, &factories, &refused, &mut problems));
    let patrol = file.patrol.and_then(|p| patrol(p, &mut problems));
    let engineer = file.engineer.and_then(|e| {
        engineer(
            e,
            gateway.as_ref(),
            workshop_given,
            &factories,
            &refused,
            &mut problems,
        )
    });

    if let Some(g) = &gateway {
        let mut uses: Vec<(&str, &str, &str)> = Vec::new();
        if let Some(w) = &workshop {
            uses.push(("workshop model", &w.pool, &w.model));
            if let Some(v) = &w.vision_model {
                uses.push(("workshop vision_model", &w.pool, v));
            }
        }
        if let Some(m) = &millwright {
            uses.push(("millwright model", &m.pool, &m.model));
        }
        if let Some(w) = &wizard {
            uses.push(("wizard model", &w.pool, &w.model));
        }
        if let Some(o) = &obeya {
            uses.push(("obeya model", &o.pool, &o.model));
        }
        if let Some(c) = &concierge {
            uses.push(("concierge model", &c.pool, &c.model));
        }
        if let Some(e) = &engineer {
            uses.push(("engineer score_model", &e.pool, &e.score_model));
            uses.push(("engineer check_model", &e.pool, &e.check_model));
        }
        for (what, pool, model) in uses {
            if g.has_servers(pool) && !g.serves(pool, model) {
                problems.push(format!(
                    "industry.toml: {what} {model:?} is served by no server of pool {pool}; add it to a server's models"
                ));
            }
        }
    }
    problems.extend(key_url_problems(
        gateway.as_ref(),
        workshop.as_ref(),
        concierge.as_ref(),
        warehouse.as_ref(),
        engineer.as_ref(),
        &factories,
    ));
    let developers = developers(file.developers, &pools, &factories, &refused, &mut problems);
    problems.extend(
        secret_clashes(&secret_owners(&factories, &developers, concierge.as_ref()))
            .into_iter()
            .map(|c| format!("industry's secrets: {c}")),
    );
    let apps = apps(file.apps, &factories, &refused, &mut notes);
    let skills = skill_repos(file.skills, &mut problems);
    let mut seen = BTreeSet::new();
    obsolete.retain(|n| seen.insert(n.clone()));
    notes.extend(obsolete.iter().map(|n| obsolete_line(n)));

    match backend {
        Some(backend) if problems.is_empty() => Ok(Settings {
            backend,
            pools,
            sizes: file.size,
            factories,
            gateway,
            millwright,
            workshop,
            concierge,
            wizard,
            obeya,
            mcp,
            archive,
            warehouse,
            fleet,
            developers,
            apps,
            skills,
            patrol,
            engineer,
            disk,
            github,
            models,
            obsolete,
            notes,
            refused,
        }),
        _ => {
            // Industry's problems refuse everything, and with them every
            // factory's own is said.
            problems.extend(refused.into_values().flatten());
            Err(Problems(problems))
        }
    }
}

/// Names that are a branch in nearly every repository, refused as a `ref`
/// before any install asks GitHub.
const BRANCH_NAMES: [&str; 6] = ["main", "master", "trunk", "develop", "development", "HEAD"];

/// Whether `r` may be a tag: a git ref name's characters, no `..`, `@{`, or
/// leading `-`, `/` or `.`, and not a branch's full name.
fn may_be_tag(r: &str) -> bool {
    !r.is_empty()
        && r.len() <= 200
        && !r.starts_with(['-', '/', '.'])
        && !r.ends_with(['/', '.'])
        && !r.contains("..")
        && !r.contains("//")
        && !r.starts_with("refs/")
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/+".contains(&b))
}

/// What is wrong with `r` as a `[[skills]]` ref, or None for a full commit
/// or a name that may be a tag. Whether it is a tag is the install's to ask.
pub fn skills_ref_problem(r: &str) -> Option<String> {
    let hex = !r.is_empty() && r.bytes().all(|b| b.is_ascii_hexdigit());
    if is_commit(r) {
        None
    } else if BRANCH_NAMES.contains(&r) || r.starts_with("refs/heads/") {
        Some(format!(
            "ref {r:?} is a branch; pin a tag or a full 40-character commit, \
             so the same settings install the same skills"
        ))
    } else if hex {
        Some(format!(
            "ref {r:?} is not a full commit; give all 40 lowercase characters, or a tag"
        ))
    } else if !may_be_tag(r) {
        Some(format!(
            "ref {r:?} is neither a tag nor a full 40-character commit"
        ))
    } else {
        None
    }
}

/// The repositories of `[[skills]]`, each checked: a repository once, its
/// `ref` a tag or a full commit, its `path` a plain relative path.
fn skill_repos(files: Vec<SkillsFile>, problems: &mut Vec<String>) -> Vec<SkillRepo> {
    let mut out: Vec<SkillRepo> = Vec::new();
    for f in files {
        let at = format!("industry.toml: skills {:?}", f.repo);
        let mut ok = true;
        if !is_repo(&f.repo) {
            problems.push(format!("{at}: repo is not owner/name on GitHub"));
            ok = false;
        } else if out.iter().any(|r| r.repo.eq_ignore_ascii_case(&f.repo)) {
            problems.push(format!("{at}: twice; one [[skills]] per repository"));
            ok = false;
        }
        if let Some(p) = skills_ref_problem(&f.git_ref) {
            problems.push(format!("{at}: {p}"));
            ok = false;
        }
        if let Some(p) = &f.path
            && !is_repo_path(p)
        {
            problems.push(format!(
                "{at}: path {p:?} is not a plain relative path in the repository"
            ));
            ok = false;
        }
        if ok {
            out.push(SkillRepo {
                repo: f.repo,
                git_ref: f.git_ref,
                path: f.path,
            });
        }
    }
    out
}

/// The people of `[[developer]]`, each checked. A name says one thing in a
/// record's `caller`, so it may be no factory's and none of industry's own.
fn developers(
    files: Vec<DeveloperFile>,
    pools: &BTreeMap<String, Pool>,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> BTreeMap<String, Developer> {
    // A refused factory's name is still taken.
    let taken = |n: &str| factories.contains_key(n) || refused.contains_key(n);
    let mut out = BTreeMap::new();
    for d in files {
        let at = format!("industry.toml: developer {:?}", d.name);
        let mut ok = true;
        if !is_name(&d.name) {
            problems.push(format!(
                "{at}: not a name (lowercase letters, digits and -)"
            ));
            ok = false;
        } else if out.contains_key(&d.name) {
            problems.push(format!("{at}: twice"));
            ok = false;
        } else if taken(&d.name) {
            problems.push(format!("{at}: a factory's name; pick another"));
            ok = false;
        } else if taken(&format!("dev-{}", d.name)) {
            problems.push(format!(
                "{at}: its key would be factory dev-{}'s; pick another",
                d.name
            ));
            ok = false;
        } else if [
            MILLWRIGHT,
            CONCIERGE,
            CHAT_NAME,
            INDUSTRY_NAME,
            GATEWAY_NAME,
        ]
        .contains(&d.name.as_str())
        {
            problems.push(format!("{at}: one of industry's own names; pick another"));
            ok = false;
        }
        if refused.contains_key(&d.project) {
            // The factory's refusal says why; its developer gets no key.
            ok = false;
        } else if !factories.contains_key(&d.project) {
            problems.push(format!(
                "{at}: project {:?} is not a factory of factories/",
                d.project
            ));
            ok = false;
        }
        if !pools.contains_key(&d.pool) {
            problems.push(format!("{at}: no pool {:?}", d.pool));
            ok = false;
        }
        if ok {
            out.insert(
                d.name.clone(),
                Developer {
                    name: d.name,
                    project: d.project,
                    pool: d.pool,
                },
            );
        }
    }
    out
}

/// The apps of `[[app]]`, each checked. A name names the app's credential
/// layer, so it may be no factory's and none of industry's own; a factory
/// takes one app.
///
/// A refused app is left out and each of its defects goes to `notes`, not to
/// the problems that stop [`load`]: every program loads these settings, the
/// loop and the gateway among them, and nothing reads an app yet. The deploy
/// command refuses an app that is not here on its own.
fn apps(
    values: Vec<toml::Value>,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    notes: &mut Vec<String>,
) -> BTreeMap<String, App> {
    let mut out = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut taken: BTreeMap<String, String> = BTreeMap::new();
    for v in values {
        let named = v
            .get("name")
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let a: AppFile = match v.try_into() {
            Ok(a) => a,
            Err(e) => {
                let at = match named {
                    Some(n) => format!("industry.toml: app {n:?}"),
                    None => "industry.toml: app".to_owned(),
                };
                notes.push(format!("{at}: {}", e.message()));
                continue;
            }
        };
        let at = format!("industry.toml: app {:?}", a.name);
        let mut ok = true;
        if !is_name(&a.name) {
            notes.push(format!(
                "{at}: not a name (lowercase letters, digits and -)"
            ));
            ok = false;
        } else if !seen.insert(a.name.clone()) {
            notes.push(format!("{at}: twice"));
            ok = false;
        } else if factories.contains_key(&a.name) || refused.contains_key(&a.name) {
            notes.push(format!("{at}: factory {:?}'s name; pick another", a.name));
            ok = false;
        } else if [
            MILLWRIGHT,
            CONCIERGE,
            CHAT_NAME,
            INDUSTRY_NAME,
            GATEWAY_NAME,
        ]
        .contains(&a.name.as_str())
        {
            notes.push(format!(
                "{at}: {:?} is one of industry's own names; pick another",
                a.name
            ));
            ok = false;
        }
        if !is_repo(&a.repo) {
            notes.push(format!("{at}: repo {:?} is not owner/name", a.repo));
            ok = false;
        }
        if refused.contains_key(&a.factory) {
            ok = false;
        } else if !factories.contains_key(&a.factory) {
            notes.push(format!(
                "{at}: factory {:?} is not a factory of factories/",
                a.factory
            ));
            ok = false;
        } else if let Some(other) = taken.get(&a.factory) {
            notes.push(format!(
                "{at}: factory {:?} is app {other:?}'s already; a factory takes one app",
                a.factory
            ));
            ok = false;
        } else {
            taken.insert(a.factory.clone(), a.name.clone());
        }
        let floor = match &a.schema_floor {
            None => {
                notes.push(format!(
                    "{at}: no schema_floor; it has no default, so set it"
                ));
                None
            }
            Some(toml::Value::Integer(n)) if *n >= 0 => Some(*n as u64),
            Some(v) => {
                notes.push(format!(
                    "{at}: schema_floor {v} is not a whole number of 0 or more"
                ));
                None
            }
        };
        if let (true, Some(schema_floor)) = (ok, floor) {
            out.insert(
                a.name.clone(),
                App {
                    name: a.name,
                    repo: a.repo,
                    factory: a.factory,
                    schema_floor,
                },
            );
        }
    }
    out
}

/// What industry.toml gives each factory it reads.
struct Given<'a> {
    pools: &'a BTreeMap<String, Pool>,
    sizes: &'a BTreeMap<String, Size>,
    alerts: Alerts,
    /// Industry's `[models]`.
    models: &'a RoleModels,
    /// Industry's `models.json`, read, when it could be.
    catalog: Option<&'a Models>,
    /// Industry's `[github]`.
    github: Option<Github>,
}

fn factory(
    name: &str,
    at: &str,
    path: &Path,
    given: &Given<'_>,
    obsolete: &mut Vec<String>,
) -> Result<Factory, Vec<String>> {
    let (pools, sizes, industry_alerts) = (given.pools, given.sizes, given.alerts);
    let mut problems = Vec::new();
    let mut present = Vec::new();
    match std::fs::read_dir(path) {
        Ok(entries) => {
            for e in entries.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if !FACTORY_FILES.contains(&n.as_str()) && !MILLWRIGHT_FILES.contains(&n.as_str()) {
                    problems.push(format!("{at}/{n}: not a file a factory has"));
                } else if !e.path().is_file() {
                    problems.push(format!("{at}/{n}: not a file"));
                }
                present.push(n);
            }
        }
        Err(e) => return Err(vec![format!("{at}: {e}")]),
    }
    for f in REQUIRED {
        if !present.iter().any(|p| p == f) {
            problems.push(format!("{at}/{f}: missing"));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let read =
        |f: &str| std::fs::read_to_string(path.join(f)).map_err(|e| format!("{at}/{f}: {e}"));
    let text = |f: &str, problems: &mut Vec<String>| match read(f) {
        Ok(t) => Some(t),
        Err(e) => {
            problems.push(e);
            None
        }
    };

    let env = text("instance.env", &mut problems);
    if let Some(env) = &env {
        for name in OBSOLETE_INSTANCE {
            if assignments(env).iter().any(|(n, _)| n == name) {
                obsolete.push((*name).to_owned());
            }
        }
        if !env_is_readable(env) {
            problems.push(format!("{at}/instance.env: {UNREADABLE}"));
        }
        for name in secrets_in_env(env) {
            problems.push(if MCP_SETTINGS.contains(&name.as_str()) {
                format!(
                    "{at}/instance.env: {name} is set; industry sets it in the factory's ~/.config/tehas/env, take it out"
                )
            } else {
                format!(
                    "{at}/instance.env: {name} looks like a secret; secrets go in industry's secrets, never in the repository"
                )
            });
        }
    }
    // millwright.env is read by the skill, not copied to the factory, but it
    // is still in the repository, so the same rule holds.
    if present.iter().any(|p| p == "millwright.env")
        && let Some(mw) = text("millwright.env", &mut problems)
    {
        if !env_is_readable(&mw) {
            problems.push(format!("{at}/millwright.env: {UNREADABLE}"));
        }
        for name in secrets_in_env(&mw) {
            problems.push(format!(
                "{at}/millwright.env: {name} looks like a secret; secrets go in industry's secrets, never in the repository"
            ));
        }
    }
    let own_models = present.iter().any(|p| p == MODELS);
    let own_text = own_models.then(|| text(MODELS, &mut problems)).flatten();
    if let Some(models) = own_text.as_deref() {
        match secrets_in_models(models) {
            Ok(keys) => {
                for k in keys {
                    problems.push(format!(
                        "{at}/models.json: {k} must be $TEHAS_MODEL_KEY_<NAME> or a placeholder word"
                    ));
                }
            }
            Err(e) => problems.push(format!("{at}/models.json: {e}")),
        }
        if let Ok(found) = credentials_in_models(models) {
            problems.extend(
                found
                    .iter()
                    .map(|k| credential(&format!("{at}/{MODELS}"), k)),
            );
        }
    }
    if present.iter().any(|p| p == "settings.json")
        && let Some(s) = text("settings.json", &mut problems)
    {
        match credentials_in_settings(&s) {
            Ok(found) => problems.extend(
                found
                    .iter()
                    .map(|k| credential(&format!("{at}/settings.json"), k)),
            ),
            Err(e) => problems.push(format!("{at}/settings.json: {e}")),
        }
    }

    let file: Option<FactoryFile> = text("factory.toml", &mut problems).and_then(|t| {
        toml::from_str(&t)
            .map_err(|e| problems.push(format!("{at}/factory.toml: {e}")))
            .ok()
    });
    let Some(file) = file else {
        return Err(problems);
    };
    if !is_tag(&file.tag) {
        problems.push(format!(
            "{at}/factory.toml: tag {:?} is not a release tag (vX.Y.Z)",
            file.tag
        ));
    }
    if !pools.contains_key(&file.pool) {
        problems.push(format!(
            "{at}/factory.toml: pool {:?} is not in industry.toml",
            file.pool
        ));
    }
    match sizes.get(&file.size) {
        None => problems.push(format!(
            "{at}/factory.toml: size {:?} is not in industry.toml",
            file.size
        )),
        Some(size) => {
            for why in concurrency_in_env(env.as_deref().unwrap_or(""), size.concurrency) {
                problems.push(format!("{at}/instance.env: {why}"));
            }
        }
    }
    let prio = match file.priority.as_deref() {
        None => Priority::Normal,
        Some(p) => priority(p).unwrap_or_else(|| {
            problems.push(format!(
                "{at}/factory.toml: priority {p:?} is not high, normal or low"
            ));
            Priority::Normal
        }),
    };
    if let Some(n) = file.wip.filter(|n| !(1..=WIP_MAX).contains(n)) {
        problems.push(format!("{at}/factory.toml: wip {n} is not 1 to {WIP_MAX}"));
    }
    for p in file.machine.packages.iter().filter(|p| !is_package(p)) {
        problems.push(format!("{at}/factory.toml: {p:?} is not a package name"));
    }
    for k in file.machine.ssh_keys.iter().filter(|k| !is_ssh_key(k)) {
        problems.push(format!("{at}/factory.toml: {k:?} is not one public key"));
    }
    let budget = file.budget.map(|b| b.budget()).unwrap_or_default();
    problems.extend(budget_problems(&format!("{at}/factory.toml:"), &budget));
    if file.foreman.is_some() {
        obsolete.push("[foreman]".to_owned());
    }
    if file.workshop.is_some() && file.foreman.is_some() {
        problems.push(format!(
            "{at}/factory.toml: both [workshop] and [foreman]; [foreman] is [workshop]'s old name, keep only [workshop]"
        ));
    }
    let own = file.workshop.or(file.foreman);
    let tickets = tickets_of(
        &format!("{at}/factory.toml"),
        own.as_ref().and_then(|f| f.tickets.as_deref()),
        &mut problems,
    );
    let milestones = milestones_of(
        &format!("{at}/factory.toml"),
        own.as_ref().and_then(|f| f.milestones.as_deref()),
        &mut problems,
    );
    let release = release_of(&format!("{at}/factory.toml"), file.release, &mut problems);
    let alerts = alerts_of(
        &format!("{at}/factory.toml"),
        industry_alerts,
        file.alerts.as_ref(),
        &mut problems,
    );
    let fmodels = role_models(&format!("{at}/factory.toml"), file.models, &mut problems);
    // A factory with a models.json of its own does not take industry's
    // [models]: those are models of industry's file, which it does not use.
    let (roles, catalog, whose) = match &own_text {
        Some(t) => (
            fmodels.clone(),
            serde_json::from_str::<Models>(t).ok(),
            format!("{at}/{MODELS}"),
        ),
        None => (
            fmodels.over(given.models),
            given.catalog.cloned(),
            MODELS.to_owned(),
        ),
    };
    // A catalog that could not be read has its own problem saying why.
    if let Some(c) = &catalog
        && let Err(p) = roles.env(c)
    {
        problems.extend(p.into_iter().map(|p| format!("{at}: {p} ({whose})")));
    }
    if let Some(env) = &env {
        for var in roles.vars() {
            if env_value(env, &var).is_some() {
                problems.push(format!(
                    "{at}/instance.env: {var} is set by [models]; take it out"
                ));
            }
        }
        // Industry builds its own GitHub API paths from the repository, for
        // the loop, millwright, the workshop and the concierge, so every load
        // needs one, not only factory create. Its shape is the factory's.
        if env_value(env, "TEHAS_REPO").is_none_or(|r| r.is_empty()) {
            problems.push(format!("{at}/instance.env: TEHAS_REPO is not set"));
        }
    }
    let env = env.unwrap_or_default();
    let repo = env_value(&env, "TEHAS_REPO").unwrap_or_default();
    let domain = env_value(&env, "TEHAS_DOMAIN").filter(|d| !d.is_empty());
    let remanufacture = match file.remanufacture.and_then(|r| r.depth) {
        None => Remanufacture::default(),
        Some(depth) if (1..=REMANUFACTURE_DEPTH_MAX).contains(&depth) => Remanufacture { depth },
        Some(depth) => {
            problems.push(format!(
                "{at}/factory.toml: remanufacture depth {depth} is not 1 to {REMANUFACTURE_DEPTH_MAX}"
            ));
            Remanufacture::default()
        }
    };
    let app = file.github.map(|g| FactoryGithub {
        app_id: g.app_id,
        slug: g.slug,
    });
    if let Some(g) = &app {
        let id = g.app_id;
        if id == 0 {
            problems.push(format!("{at}/factory.toml: github app_id 0 is not an ID"));
        } else if given.github.is_some_and(|i| i.app_id == id) {
            problems.push(format!(
                "{at}/factory.toml: github app_id {id} is industry's own app; take [github] out to act as it"
            ));
        }
        if !is_login(&g.slug) {
            problems.push(format!(
                "{at}/factory.toml: github slug {:?} is not an app's slug: the name in https://github.com/apps/<slug>",
                g.slug
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Factory {
        name: name.to_owned(),
        dir: path.to_path_buf(),
        tag: file.tag,
        pool: file.pool,
        size: file.size,
        priority: prio,
        wip: file.wip,
        machine: file.machine,
        budget,
        tickets,
        wizard: own.as_ref().and_then(|f| f.wizard),
        obeya: own.as_ref().and_then(|f| f.obeya),
        milestones,
        release,
        alerts,
        repo,
        domain,
        remanufacture,
        patrol_product: file.patrol.and_then(|p| p.product).unwrap_or(false),
        retract_links: own.as_ref().and_then(|f| f.retract_links),
        models: fmodels,
        app,
    })
}

/// `text` with `lines` after it, as `instance.env` is pushed: tehas
/// sources the file as shell, so a later line wins.
pub fn with_lines(text: &str, lines: &[(String, String)]) -> String {
    let mut out = text.to_owned();
    if lines.is_empty() {
        return out;
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("# Set by industry from [models].\n");
    for (k, v) in lines {
        out.push_str(&format!("{k}={v}\n"));
    }
    out
}

/// The roles of factory `f` on industry's models: its own `[models]` over
/// `industry`'s.
pub fn roles_of(f: &Factory, industry: &RoleModels) -> RoleModels {
    if f.has_own_models() {
        f.models.clone()
    } else {
        f.models.over(industry)
    }
}

/// Every model factory `f` runs on, by the variable that names it: what
/// `[models]` gives it, and the model variables its `instance.env` sets
/// for the rest.
fn factory_models_in(f: &Factory, industry: &RoleModels) -> Vec<(String, String)> {
    let roles = roles_of(f, industry);
    let mut out: Vec<(String, String)> = roles
        .0
        .iter()
        .map(|(r, m)| (role_vars(r)[0].clone(), m.clone()))
        .collect();
    let env = std::fs::read_to_string(f.dir.join("instance.env")).unwrap_or_default();
    for (name, value) in envfile::parse(&env) {
        let model_var = name == "PI_ENSEMBLE_SUBAGENT_MODEL"
            || name
                .strip_prefix("PI_ENSEMBLE_MODEL_")
                .is_some_and(|r| ROLES.iter().any(|x| x.to_ascii_uppercase() == r));
        if model_var && !value.is_empty() && !out.iter().any(|(n, _)| *n == name) {
            out.push((name, value));
        }
    }
    out
}

impl Settings {
    /// The `instance.env` lines industry adds for factory `f` from
    /// `[models]`, with each model's provider in the `models.json` it uses.
    pub fn model_lines(&self, f: &Factory) -> Result<Vec<(String, String)>, String> {
        let roles = roles_of(f, &self.models);
        if roles.is_empty() {
            return Ok(Vec::new());
        }
        let catalog = if f.has_own_models() {
            let p = f.dir.join(MODELS);
            let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            serde_json::from_str::<Models>(&t).map_err(|e| format!("{}: {e}", p.display()))?
        } else {
            self.gateway
                .as_ref()
                .and_then(|g| g.catalog.clone())
                .ok_or_else(|| format!("{}: no models.json to find [models] in", f.name))?
        };
        roles.env(&catalog).map_err(|p| p.join("; "))
    }
}

/// A model server's URL: http(s), with a host, and no user or query, so no
/// token rides in it.
pub fn is_server_url(s: &str) -> bool {
    let Some(rest) = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    !authority.is_empty()
        && !authority.contains('@')
        && !s.contains('?')
        && !s.contains('#')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The URL of factory `name`'s MCP server as industry reads it: `MW_MCP_URL`
/// of its `millwright.env` when that sets one, else `http://<domain>/mcp`,
/// where tehas serves `/mcp` on its dashboard's name (`TEHAS_DOMAIN`). None
/// with neither.
pub fn factory_mcp_url(millwright_env: &str, domain: Option<&str>) -> Option<String> {
    env_value(millwright_env, "MW_MCP_URL")
        .filter(|u| !u.is_empty())
        .or_else(|| {
            domain
                .filter(|d| is_domain(d))
                .map(|d| format!("http://{d}/mcp"))
        })
}

/// Every URL of the settings that a key or a token is sent to, each held to
/// [`safe_hosts::problem`] with the landing site's suffix: the gateway's,
/// where every caller's key goes; each model server's that has a token; the
/// warehouse's, where the archive key goes; each concierge factory's MCP
/// URL; and the MCP URL of each factory the workshop or the engineer reads,
/// or whose `millwright.env` names one. A URL of the wrong shape was named
/// by its own section already, so it is not named twice.
fn key_url_problems(
    gateway: Option<&Gateway>,
    workshop: Option<&Workshop>,
    concierge: Option<&Concierge>,
    warehouse: Option<&Warehouse>,
    engineer: Option<&Engineer>,
    factories: &BTreeMap<String, Factory>,
) -> Vec<String> {
    let names = safe_hosts::Names::Under(safe_hosts::local_suffix(
        workshop.and_then(|w| w.url.as_deref()),
    ));
    let mut out = Vec::new();
    let mut check = |at: String, url: &str| {
        if is_server_url(url)
            && let Some(p) = safe_hosts::problem(url, names)
        {
            out.push(format!("{at}: {p}"));
        }
    };
    if let Some(g) = gateway {
        check("industry.toml: gateway url".to_owned(), &g.url);
        for (pool, servers) in &g.servers {
            for s in servers.iter().filter(|s| s.token_env.is_some()) {
                check(format!("industry.toml: pool {pool}: server"), &s.url);
            }
        }
    }
    if let Some(w) = warehouse {
        check("industry.toml: warehouse url".to_owned(), &w.url);
    }
    if let Some(c) = concierge {
        for (name, f) in &c.factories {
            check(
                format!(
                    "industry.toml: concierge factory {name}: mcp_url (given, or made from TEHAS_DOMAIN)"
                ),
                &f.mcp_url,
            );
        }
    }
    let read: BTreeSet<&str> = workshop
        .map(|w| w.factories.iter())
        .into_iter()
        .flatten()
        .chain(engineer.map(|e| e.factories.iter()).into_iter().flatten())
        .map(String::as_str)
        .collect();
    for (name, f) in factories {
        let env = std::fs::read_to_string(f.dir.join("millwright.env")).unwrap_or_default();
        let given = env_value(&env, "MW_MCP_URL").is_some_and(|u| !u.is_empty());
        if !given && !read.contains(name.as_str()) {
            continue;
        }
        if let Some(url) = factory_mcp_url(&env, f.domain.as_deref()) {
            check(
                format!(
                    "factories/{name}: the MCP URL (MW_MCP_URL in millwright.env, else http://<TEHAS_DOMAIN>/mcp)"
                ),
                &url,
            );
        }
    }
    out
}

/// What a factory's `instance.env` set for the app of its own, before the
/// industry had one. Each is read and ignored, with a warning.
pub const OBSOLETE_INSTANCE: [&str; 3] = [
    "TEHAS_GITHUB_APP_INSTALLATION",
    "TEHAS_BOT_LOGIN",
    "TEHAS_MILLWRIGHT_LOGIN",
];

/// A variable in industry's secrets: `INDUSTRY_` and upper case. Nothing
/// named so is ever pushed to a factory.
pub fn is_industry_env(s: &str) -> bool {
    s.strip_prefix("INDUSTRY_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

fn server_problems(pool: &str, server: &Server) -> Vec<String> {
    let mut problems = Vec::new();
    if !is_server_url(&server.url) {
        problems.push(format!(
            "industry.toml: pool {pool}: server {:?} is not an http(s) URL without a user or a query",
            server.url
        ));
    }
    if let Some(var) = &server.token_env
        && !is_industry_env(var)
    {
        problems.push(format!(
            "industry.toml: pool {pool}: token_env {var:?} must be INDUSTRY_<NAME>, a variable in industry's secrets"
        ));
    }
    match &server.models {
        Some(m) if m.is_empty() => problems.push(format!(
            "industry.toml: pool {pool}: server {:?} has models = [], so it takes no call; leave models out to send it every model",
            server.url
        )),
        Some(m) => {
            for id in m.iter().filter(|id| !is_model(id)) {
                problems.push(format!(
                    "industry.toml: pool {pool}: server {:?}: {id:?} is not a model id",
                    server.url
                ));
            }
        }
        None => {}
    }
    problems
}

fn gateway(
    root: &Path,
    g: GatewayFile,
    servers: BTreeMap<String, Vec<Server>>,
    problems: &mut Vec<String>,
) -> Option<Gateway> {
    let listen = g.listen.parse::<std::net::SocketAddr>();
    if listen.is_err() {
        problems.push(format!(
            "industry.toml: gateway listen {:?} is not an address and port",
            g.listen
        ));
    }
    let url = g.url.trim_end_matches('/').to_owned();
    if !is_server_url(&url) {
        problems.push(format!(
            "industry.toml: gateway url {:?} is not an http(s) URL without a user or a query",
            g.url
        ));
    }
    let (models, catalog) = match std::fs::read_to_string(root.join(MODELS)) {
        Ok(text) => {
            match secrets_in_models(&text) {
                Ok(keys) => {
                    for k in keys {
                        problems.push(format!(
                            "{MODELS}: {k} must be $TEHAS_MODEL_KEY_<NAME> or a placeholder word"
                        ));
                    }
                }
                Err(e) => problems.push(format!("{MODELS}: {e}")),
            }
            if let Ok(found) = credentials_in_models(&text) {
                problems.extend(found.iter().map(|k| credential(MODELS, k)));
            }
            // Text that is not JSON was reported just above, by the secrets.
            let catalog = match serde_json::from_str::<Models>(&text) {
                Ok(m) => Some(m),
                Err(e) if e.is_data() => {
                    problems.push(format!("{MODELS}: {e}"));
                    None
                }
                Err(_) => None,
            };
            if catalog.as_ref().is_some_and(|m| m.providers.is_empty()) {
                problems.push(format!("{MODELS}: no providers"));
            }
            if let Some(c) = &catalog {
                for (pool, list) in &servers {
                    for s in list {
                        for id in s.models.iter().flatten().filter(|id| !c.has(id)) {
                            problems.push(format!(
                                "industry.toml: pool {pool}: server {:?} names {id:?}, which is not a model of {MODELS}",
                                s.url
                            ));
                        }
                    }
                }
            }
            (text, catalog)
        }
        Err(e) => {
            problems.push(format!(
                "{MODELS}: {e}; with a [gateway], industry's models.json is the factories' default"
            ));
            (String::new(), None)
        }
    };
    Some(Gateway {
        listen: listen.ok()?,
        url,
        records: g.records,
        servers,
        models,
        catalog,
    })
}

/// A model id, as industry's own settings name one.
pub fn is_model(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || b == b'.'
                || b == b'_'
                || b == b':'
                || b == b'/'
                || b == b'-'
        })
}

/// What `tehas setup` is given, read from a factory's `instance.env`.
/// Industry checks none of the values: the factory's own console refuses a
/// value it would not take before `tehas setup` runs (#809), and each goes
/// to `tehas setup` as an argument of its own, never through a shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    /// `TEHAS_REPO`, `owner/name`.
    pub repo: String,
    /// `TEHAS_CONTROL_ISSUE`.
    pub control: String,
    /// `TEHAS_ALLOWED_LABELERS`, the logins whose labels start work.
    pub labellers: Vec<String>,
    /// `PI_ENSEMBLE_SUBAGENT_PROVIDER`, a provider of the factory's `models.json`.
    pub provider: String,
    /// `PI_ENSEMBLE_SUBAGENT_MODEL`, a model that provider offers.
    pub model: String,
}

/// What `tehas setup` is given, from an `instance.env`. A setting it leaves
/// out is empty.
pub fn instance_in_env(text: &str) -> Instance {
    let value = |name| env_value(text, name).unwrap_or_default();
    Instance {
        repo: value("TEHAS_REPO"),
        control: value("TEHAS_CONTROL_ISSUE"),
        labellers: value("TEHAS_ALLOWED_LABELERS")
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
        provider: value("PI_ENSEMBLE_SUBAGENT_PROVIDER"),
        model: value("PI_ENSEMBLE_SUBAGENT_MODEL"),
    }
}

/// A GitHub login: letters, digits and single hyphens, up to 39.
pub fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
}

/// What millwright needs of a factory, from its `instance.env`, or why it
/// cannot decide for it.
pub fn decides_in_env(text: &str) -> Result<Decides, Vec<String>> {
    let mut problems = Vec::new();
    let repo = env_value(text, "TEHAS_REPO").unwrap_or_default();
    if repo.is_empty() {
        problems.push("TEHAS_REPO is not set".to_owned());
    }
    let control = env_value(text, "TEHAS_CONTROL_ISSUE").and_then(|v| v.parse::<u64>().ok());
    if control.is_none_or(|n| n == 0) {
        problems.push("TEHAS_CONTROL_ISSUE is not an issue number".to_owned());
    }
    let allowed: Vec<String> = env_value(text, "TEHAS_ALLOWED_LABELERS")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if allowed.is_empty() {
        problems.push("TEHAS_ALLOWED_LABELERS is empty; no person can approve work".to_owned());
    }
    for key in ["LOGIN", "MAX_RETRIES", "MAX_PLAN_ANSWERS"] {
        if env_value(text, &format!("TEHAS_FIXER_{key}")).is_some() {
            problems.push(format!(
                "TEHAS_FIXER_{key} is no longer read; rename it TEHAS_MILLWRIGHT_{key}"
            ));
        }
    }
    let max_starts = match env_value(text, "TEHAS_MILLWRIGHT_MAX_RETRIES") {
        None => 2,
        Some(v) => v.parse().unwrap_or_else(|_| {
            problems.push(format!(
                "TEHAS_MILLWRIGHT_MAX_RETRIES {v:?} is not a number"
            ));
            0
        }),
    };
    let on = |name: &str| env_value(text, name).is_some_and(|v| v == "1");
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Decides {
        repo,
        control: control.unwrap_or_default(),
        allowed,
        max_starts,
        gives_files: on("TEHAS_WORK_IMAGES") || on("TEHAS_WORK_FILES"),
    })
}

fn workshop(
    c: WorkshopFile,
    gateway: Option<&Gateway>,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<Workshop> {
    let start = problems.len();
    let listen = c.listen.parse::<std::net::SocketAddr>();
    if listen.is_err() {
        problems.push(format!(
            "industry.toml: workshop listen {:?} is not an address and port",
            c.listen
        ));
    }
    let pass_minutes = c.pass_minutes.unwrap_or(PASS_MINUTES_DEFAULT);
    if !(1..=PASS_MINUTES_MAX).contains(&pass_minutes) {
        problems.push(format!(
            "industry.toml: workshop pass_minutes {pass_minutes} is not 1 to {PASS_MINUTES_MAX}"
        ));
    }
    let shift_hours = c.shift_hours.unwrap_or(SHIFT_HOURS_DEFAULT);
    if !(1..=SHIFT_HOURS_MAX).contains(&shift_hours) {
        problems.push(format!(
            "industry.toml: workshop shift_hours {shift_hours} is not 1 to {SHIFT_HOURS_MAX}"
        ));
    }
    let shift_context_tokens = c
        .shift_context_tokens
        .unwrap_or(SHIFT_CONTEXT_TOKENS_DEFAULT);
    if shift_context_tokens < SHIFT_CONTEXT_TOKENS_MIN {
        problems.push(format!(
            "industry.toml: workshop shift_context_tokens {shift_context_tokens} is below {SHIFT_CONTEXT_TOKENS_MIN}"
        ));
    }
    if let Some(url) = &c.url
        && !(is_origin(url) && dashboard_origin(url, INDUSTRY_NAME).is_some())
    {
        problems.push(format!(
            "industry.toml: workshop url {url:?} is not an origin whose first label is \
             {INDUSTRY_NAME}: http(s), a host, a port if any, nothing after"
        ));
    }
    match gateway {
        None => problems.push(
            "industry.toml: [workshop] needs a [gateway]: its model calls go through it".to_owned(),
        ),
        Some(g) => {
            if !g.has_servers(&c.pool) {
                problems.push(format!(
                    "industry.toml: workshop pool {:?} is not a pool with model servers",
                    c.pool
                ));
            }
            if let (Some(v), Some(m)) = (&c.vision_model, &g.catalog) {
                if !m.has(v) {
                    problems.push(format!(
                        "industry.toml: workshop vision_model {v:?} is not a model in {MODELS}"
                    ));
                } else if !m.sees_images(v) {
                    problems.push(format!(
                        "industry.toml: workshop vision_model {v:?} has no \"image\" in its input in {MODELS}"
                    ));
                }
            }
            // Without a catalog, models.json's own problem is the only one.
            match &g.catalog {
                None => {}
                Some(m) if !m.has(&c.model) => problems.push(format!(
                    "industry.toml: workshop model {:?} is not a model in {MODELS}",
                    c.model
                )),
                Some(m) => match m.context_window(&c.model) {
                    None => problems.push(format!(
                        "industry.toml: workshop model {:?} has no contextWindow in {MODELS}",
                        c.model
                    )),
                    Some(window) => {
                        if window < PI_COMPACT_WINDOW_MIN {
                            problems.push(format!(
                                "industry.toml: workshop model {:?}'s contextWindow {window} is below {PI_COMPACT_WINDOW_MIN}: pi could not make room in it",
                                c.model
                            ));
                        }
                        let limit = window.saturating_sub(PI_RESERVE_TOKENS);
                        if shift_context_tokens >= limit {
                            problems.push(format!(
                                "industry.toml: workshop shift_context_tokens {shift_context_tokens} is not below {limit}, {:?}'s contextWindow {window} less {PI_RESERVE_TOKENS}: pi would compact first",
                                c.model
                            ));
                        }
                    }
                },
            }
        }
    }
    if c.factories.is_empty() {
        problems.push("industry.toml: workshop factories is empty".to_owned());
    }
    for (i, name) in c.factories.iter().enumerate() {
        if c.factories[..i].contains(name) {
            problems.push(format!(
                "industry.toml: workshop factory {name:?} is named twice"
            ));
            continue;
        }
        let Some(f) = factories.get(name) else {
            if !refused.contains_key(name) {
                problems.push(format!(
                    "industry.toml: workshop factory {name:?} is not in factories/"
                ));
            }
            continue;
        };
        let at = format!("factories/{name}");
        match std::fs::read_to_string(f.dir.join("millwright.env")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => problems.push(format!(
                "{at}/millwright.env: missing; the workshop's session reads the factory's settings from it"
            )),
            Err(e) => problems.push(format!("{at}/millwright.env: {e}")),
            Ok(text) => match schedule(name, &text, pass_minutes) {
                Ok(s) => {
                    if let Err(p) = pass_max_age(name, &text, &s) {
                        problems.push(p);
                    }
                    if let Err(p) = command_timeout(name, &text) {
                        problems.push(p);
                    }
                }
                Err(p) => problems.extend(p),
            },
        }
        match std::fs::read_to_string(f.dir.join("instance.env")) {
            Err(e) => problems.push(format!("{at}/instance.env: {e}")),
            Ok(text) => {
                for name in MCP_SETTINGS {
                    if assignments(&text).iter().any(|(n, _)| n == name) {
                        problems.push(format!(
                            "{at}/instance.env: {name} is set; industry sets it in the factory's ~/.config/tehas/env for the workshop, take it out"
                        ));
                    }
                }
            }
        }
    }
    if c.host_label.is_none() && c.url.is_some() && !c.factories.is_empty() {
        problems.push(
            "industry.toml: [workshop] host_label is needed: ticket pages live on <factory><host_label>.<suffix>; add host_label = \"-host\" and run sudo industry workshop create"
                .to_owned(),
        );
    }
    if let Some(label) = &c.host_label {
        problems.extend(host_label_problems(
            label,
            c.url.as_deref(),
            &c.factories,
            factories,
        ));
    }
    let tickets = tickets_of("industry.toml", c.tickets.as_deref(), problems).unwrap_or_default();
    let senders = senders(c.senders, &c.factories, problems);
    if problems.len() != start {
        return None;
    }
    Some(Workshop {
        listen: listen.ok()?,
        factories: c.factories,
        pass_minutes,
        shift_hours,
        shift_context_tokens,
        model: c.model,
        pool: c.pool,
        vision_model: c.vision_model,
        url: c.url,
        host_label: c.host_label,
        tickets,
        wizard: c.wizard.unwrap_or(false),
        obeya: c.obeya.unwrap_or(false),
        terminal_chat: c.terminal_chat.unwrap_or(false),
        senders,
    })
}

/// What is wrong with `[workshop] host_label`, given `[workshop] url`, the
/// factories of `[workshop]` and every factory. The host site must be a site
/// of its own: a script on the factory's site or on a preview under it must
/// not reach its cookie (spec `2026-11-08-host-bridge.md`, "The host site").
fn host_label_problems(
    label: &str,
    url: Option<&str>,
    workshop: &[String],
    factories: &BTreeMap<String, Factory>,
) -> Vec<String> {
    let at = format!("industry.toml: workshop host_label {label:?}");
    if !is_host_label(label) {
        return vec![format!(
            "{at} is not a label's end: a - and then lowercase letters, digits and -, \
             ending in a letter or a digit"
        )];
    }
    let Some(url) = url else {
        return vec![format!(
            "{at} needs workshop url: the host sites are named from it"
        )];
    };
    let mut out = Vec::new();
    if !host_sites_apart(url) {
        out.push(format!(
            "{at}: workshop url {url:?} is http under a suffix of more than one label, \
             where a factory's site or a preview could set a cookie the host site takes; \
             use https, or a suffix of one label"
        ));
    }
    for f in workshop {
        let name = format!("{f}{label}");
        if !is_name(&name) {
            out.push(format!(
                "{at}: {name:?}, the host site of {f:?}, is not a DNS label of at most 63"
            ));
        }
        if factories.contains_key(&name) {
            out.push(format!(
                "{at}: {name:?}, the host site of {f:?}, is a factory's name; \
                 pick another host_label"
            ));
        }
    }
    out
}

/// A `[workshop] host_label`: `-` and then lowercase letters, digits and
/// `-`, ending in a letter or a digit, so a factory's name and it are one
/// DNS label, and the host site is a sibling of the factory's site, never a
/// name under it.
pub fn is_host_label(s: &str) -> bool {
    s.len() >= 2 && s.starts_with('-') && is_name(&s[1..])
}

/// Whether a site named from `url` with a first label of its own is a site
/// apart from the factory's site and the previews under it, for cookies. On
/// https the host site's cookie has the `__Host-` prefix, which a browser
/// takes from that origin alone. On http there is no prefix, and only a
/// suffix of one label keeps a sibling from setting a cookie for the whole
/// suffix: browsers take an unknown one-label suffix as a public one.
pub fn host_sites_apart(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url
        .strip_prefix("http://")
        .and_then(|r| r.strip_prefix(INDUSTRY_NAME))
        .and_then(|r| r.strip_prefix('.'))
    else {
        return false;
    };
    let suffix = rest.split(':').next().unwrap_or("");
    !suffix.is_empty() && !suffix.contains('.')
}

/// Where `factory`'s host site is: [`dashboard_origin`] of
/// `<factory><label>`. None when `url` has no first label `industry`.
pub fn host_origin(url: &str, factory: &str, label: &str) -> Option<String> {
    dashboard_origin(url, &format!("{factory}{label}"))
}

/// `[workshop.senders]`, each checked: a name that can be a variable's, and
/// one or more factories, each a factory of `[workshop]`, none twice.
fn senders(
    file: BTreeMap<String, SenderFile>,
    workshop: &[String],
    problems: &mut Vec<String>,
) -> BTreeMap<String, Sender> {
    let mut out = BTreeMap::new();
    for (name, s) in file {
        let at = format!("industry.toml: workshop sender {name:?}");
        let start = problems.len();
        if !is_sender_name(&name) {
            problems.push(format!(
                "{at} is not a sender's name: lowercase letters, digits and single - inside, a letter first, at most 32"
            ));
        }
        if s.factories.is_empty() {
            problems.push(format!("{at}: factories is empty"));
        }
        for (i, f) in s.factories.iter().enumerate() {
            if s.factories[..i].contains(f) {
                problems.push(format!("{at}: factory {f:?} is named twice"));
            } else if !workshop.contains(f) {
                problems.push(format!(
                    "{at}: factory {f:?} is not one of [workshop] factories"
                ));
            }
        }
        if problems.len() == start {
            out.insert(
                name,
                Sender {
                    factories: s.factories,
                },
            );
        }
    }
    out
}

fn millwright(
    b: MillwrightFile,
    gateway: Option<&Gateway>,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<Millwright> {
    let start = problems.len();
    match gateway {
        None => problems.push(
            "industry.toml: [millwright] needs a [gateway]: its model calls go through it"
                .to_owned(),
        ),
        Some(g) => {
            if !g.has_servers(&b.pool) {
                problems.push(format!(
                    "industry.toml: millwright pool {:?} is not a pool with model servers",
                    b.pool
                ));
            }
            if g.catalog.as_ref().is_some_and(|m| !m.has(&b.model)) {
                problems.push(format!(
                    "industry.toml: millwright model {:?} is not a model in {MODELS}",
                    b.model
                ));
            }
        }
    }
    if !b.tickets.is_absolute() {
        problems.push(format!(
            "industry.toml: millwright tickets {:?} is not an absolute path",
            b.tickets
        ));
    }
    if b.factories.is_empty() {
        problems.push("industry.toml: millwright factories is empty".to_owned());
    }
    let mut decides = BTreeMap::new();
    for name in &b.factories {
        let Some(f) = factories.get(name) else {
            if !refused.contains_key(name) {
                problems.push(format!(
                    "industry.toml: millwright factory {name:?} is not in factories/"
                ));
            }
            continue;
        };
        let at = format!("factories/{name}/instance.env");
        match std::fs::read_to_string(f.dir.join("instance.env")) {
            Err(e) => problems.push(format!("{at}: {e}")),
            Ok(text) => match decides_in_env(&text) {
                Ok(d) => {
                    decides.insert(name.clone(), d);
                }
                Err(p) => problems.extend(p.into_iter().map(|p| format!("{at}: {p}"))),
            },
        }
    }
    (problems.len() == start).then_some(Millwright {
        model: b.model,
        pool: b.pool,
        tickets: b.tickets,
        factories: decides,
    })
}

/// `[mcp]`: the industry MCP server's own settings (docs/mcp.md). Three keys,
/// each required, and all three checked before the section gives anything
/// back: the listen address parses and has a port of its own, `key_env` names
/// a variable of industry's secrets that is not one of the server's own key
/// names, and every factory named is one of `factories/` (AGENTS.md rule 2).
/// The key's value is read by the server, not here: it never appears in a
/// problem, a log line or a command line (rule 5).
fn mcp(
    m: McpFile,
    factories: &BTreeMap<String, Factory>,
    token_envs: &[&str],
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<McpOptions> {
    let start = problems.len();
    let listen = match &m.listen {
        Some(text) => match text
            .parse::<std::net::SocketAddr>()
            .ok()
            .filter(|a| a.port() != 0)
        {
            Some(a) => Some(a),
            None => {
                problems.push(format!(
                    "industry.toml: mcp listen {text:?} is not an address with a port of its own"
                ));
                None
            }
        },
        None => {
            problems.push(
                "industry.toml: [mcp] needs listen: the address and port it serves".to_owned(),
            );
            None
        }
    };
    let key_env = match &m.key_env {
        Some(var) if !is_industry_env(var) => {
            problems.push(format!(
                "industry.toml: mcp key_env {var:?} is not a variable of industry's secrets: INDUSTRY_ and upper case; use {}",
                mcp_caller_key_env()
            ));
            None
        }
        Some(var) => match other_key_of(
            var,
            // A refused factory's key is still its own.
            factories.keys().chain(refused.keys()).map(String::as_str),
            token_envs.iter().copied(),
        ) {
            None => Some(var.clone()),
            Some(held) => {
                problems.push(format!(
                    "industry.toml: mcp key_env {var:?} holds {held}, and the caller's key must be a key of its own; use {}",
                    mcp_caller_key_env()
                ));
                None
            }
        },
        None => {
            problems.push(
                "industry.toml: [mcp] needs key_env: the variable that holds the caller's key"
                    .to_owned(),
            );
            None
        }
    };
    if m.factories.is_empty() {
        problems.push(
            "industry.toml: mcp factories is empty; name the factories the key may read".to_owned(),
        );
    }
    for (i, name) in m.factories.iter().enumerate() {
        if m.factories[..i].contains(name) {
            problems.push(format!(
                "industry.toml: mcp factory {name:?} is named twice"
            ));
            continue;
        }
        if !factories.contains_key(name) && !refused.contains_key(name) {
            problems.push(format!(
                "industry.toml: mcp factory {name:?} is not in factories/"
            ));
        }
    }
    if problems.len() != start {
        return None;
    }
    Some(McpOptions {
        listen: listen?,
        key_env: key_env?,
        factories: m.factories,
    })
}

/// The archive's settings: `[archive]` in industry.toml, read by nothing until
/// the `archive` operation of spec `2026-10-17-industry.md` ("Backends") gets
/// its command. `dir` is the export's destination: `tehas export` runs into
/// it and the copy step lands there too. Only its absoluteness is checked here,
/// as `millwright tickets` is, so a reader of part 2 canonicalises the path and
/// checks the directory. Per spec "What is kept, and where", millwright's
/// `tickets.db` lives in the archive too.
fn archive(a: ArchiveFile, problems: &mut Vec<String>) -> Option<Archive> {
    let start = problems.len();
    if !a.dir.is_absolute() {
        problems.push(format!(
            "industry.toml: archive dir {:?} is not an absolute path",
            a.dir
        ));
    }
    (problems.len() == start).then_some(Archive { dir: a.dir })
}

/// The disk guard's lines: `[disk]` with [`Disk::default`] for what it does
/// not set. Each problem names the step, so the owner knows which line to move.
fn disk(d: DiskFile, problems: &mut Vec<String>) -> Disk {
    let def = Disk::default();
    let line = |above: Option<u8>, undo: Option<u8>, free: Option<u64>, def: DiskLine| DiskLine {
        above: above.unwrap_or(def.above),
        undo: undo.unwrap_or(def.undo),
        free_bytes: free.unwrap_or(def.free_bytes),
    };
    let out = Disk {
        pool: d.pool.unwrap_or(def.pool),
        prune: line(d.prune_above, d.prune_undo, d.prune_free_bytes, def.prune),
        hold: line(d.hold_above, d.hold_undo, d.hold_free_bytes, def.hold),
    };
    // The pool's name reaches `incus storage get` as an argument.
    if !is_name(&out.pool) {
        problems.push(format!(
            "industry.toml: disk pool {:?} is not a storage pool name",
            out.pool
        ));
    }
    let steps = [("prune", out.prune), ("hold", out.hold)];
    for (step, l) in steps {
        // 100 is a line no disk is above, so the step would never fire.
        if !(1..=99).contains(&l.above) {
            problems.push(format!(
                "industry.toml: disk {step}_above {} is not a percent between 1 and 99",
                l.above
            ));
        }
        if l.undo >= l.above {
            problems.push(format!(
                "industry.toml: disk {step}_undo {} is not below {step}_above {}: the {step} step would switch on and off at the line",
                l.undo, l.above
            ));
        }
        if l.free_bytes == 0 {
            problems.push(format!(
                "industry.toml: disk {step}_free_bytes is 0: the {step} step would wait for a full disk"
            ));
        }
    }
    for pair in steps.windows(2) {
        let ((a, la), (b, lb)) = (pair[0], pair[1]);
        if la.above >= lb.above {
            problems.push(format!(
                "industry.toml: disk {a}_above {} is not below {b}_above {}: the {a} step comes first",
                la.above, lb.above
            ));
        }
        if la.free_bytes <= lb.free_bytes {
            problems.push(format!(
                "industry.toml: disk {a}_free_bytes {} is not above {b}_free_bytes {}: the {a} step comes first",
                la.free_bytes, lb.free_bytes
            ));
        }
    }
    out
}

/// The night guard's targets: `[patrol]` in industry.toml. A name that is
/// not `owner/name`, or one named twice, is refused, as is an empty list:
/// a patrol with nothing to scan is a setting left half written. A
/// toolchain that is not an absolute path is refused too.
fn patrol(p: PatrolFile, problems: &mut Vec<String>) -> Option<Patrol> {
    let start = problems.len();
    if p.targets.is_empty() {
        problems.push(
            "industry.toml: patrol targets is empty; name the repositories a patrol may scan"
                .to_owned(),
        );
    }
    let mut seen = BTreeSet::new();
    for t in &p.targets {
        if !is_repo(t) {
            problems.push(format!(
                "industry.toml: patrol target {t:?} is not owner/name"
            ));
        } else if !seen.insert(t.as_str()) {
            problems.push(format!("industry.toml: patrol target {t:?} is named twice"));
        }
    }
    let toolchain = p.toolchain.map(PathBuf::from);
    if let Some(t) = &toolchain
        && (!t.is_absolute() || t.as_os_str().as_encoded_bytes().contains(&b':'))
    {
        problems.push(format!(
            "industry.toml: patrol toolchain {:?} is not an absolute path without :",
            t.display().to_string()
        ));
    }
    (problems.len() == start).then_some(Patrol {
        targets: p.targets,
        toolchain,
    })
}

/// The warehouse's settings: `[warehouse]` in industry.toml. `url` is
/// checked as a model server's is ([`is_server_url`]: http(s), a host, no
/// user, query or space), so no key rides in it; a trailing slash is taken
/// off, so the path the job adds is never doubled. The copies wait in the
/// archive, so a warehouse without `[archive]` is refused rather than left
/// with nothing to post.
fn warehouse(w: WarehouseFile, archive: bool, problems: &mut Vec<String>) -> Option<Warehouse> {
    let start = problems.len();
    let url = w.url.trim_end_matches('/');
    if !is_server_url(url) {
        problems.push(format!(
            "industry.toml: warehouse url {:?} is not an http(s) URL without a user or a query",
            w.url
        ));
    }
    if !archive {
        problems.push(
            "industry.toml: [warehouse] needs [archive]: the analytics copies wait there"
                .to_owned(),
        );
    }
    (problems.len() == start).then(|| Warehouse {
        url: url.to_owned(),
    })
}

/// `[fleet]`: see [`Fleet`]. Every problem of the section is listed, and the
/// section gives nothing back when it has one (AGENTS.md rule 2).
fn fleet(
    f: FleetFile,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<Fleet> {
    let start = problems.len();
    if f.industries.is_empty() {
        problems.push(
            "industry.toml: fleet industries is empty; name the industries industry-fleet drives"
                .to_owned(),
        );
    }
    // Which industry each factory was first named under.
    let mut under: BTreeMap<&str, &str> = BTreeMap::new();
    for (industry, i) in &f.industries {
        if !is_name(industry) {
            problems.push(format!(
                "industry.toml: fleet industry {industry:?} is not a name (lowercase letters, digits and -)"
            ));
        }
        match &i.factories {
            None => problems.push(format!(
                "industry.toml: fleet industry {industry:?} needs factories: the factories industry-fleet drives there"
            )),
            Some(list) if list.is_empty() => problems.push(format!(
                "industry.toml: fleet industry {industry:?} factories is empty; name the factories industry-fleet drives there"
            )),
            Some(list) => {
                for name in list {
                    if !is_name(name) {
                        problems.push(format!(
                            "industry.toml: fleet factory {name:?} is not a name (lowercase letters, digits and -)"
                        ));
                        continue;
                    }
                    if let Some(first) = under.get(name.as_str()) {
                        problems.push(if first == industry {
                            format!(
                                "industry.toml: fleet factory {name:?} is named twice under {industry:?}"
                            )
                        } else {
                            format!(
                                "industry.toml: fleet factory {name:?} is named twice, under {first:?} and {industry:?}"
                            )
                        });
                        continue;
                    }
                    under.insert(name, industry);
                    if !factories.contains_key(name) && !refused.contains_key(name) {
                        problems.push(format!(
                            "industry.toml: fleet factory {name:?} is not in factories/"
                        ));
                    }
                }
            }
        }
        if let Some(tag) = &i.tag
            && !is_tag(tag)
        {
            problems.push(format!(
                "industry.toml: fleet industry {industry:?} tag {tag:?} is not a release tag (vX.Y.Z)"
            ));
        }
    }
    if problems.len() != start {
        return None;
    }
    let industries = f
        .industries
        .into_iter()
        .map(|(name, i)| {
            let industry = FleetIndustry {
                factories: i.factories.unwrap_or_default(),
                tag: i.tag,
            };
            (name, industry)
        })
        .collect();
    Some(Fleet { industries })
}

/// Whether `var` holds the key of one tehas factory's MCP server: the name
/// [`mcp_key_env`] gives a factory, and any name of the same
/// [`MCP_KEY_PREFIX`] shape. One of the families [`other_key_of`] keeps out
/// of `[mcp] key_env`.
pub fn is_mcp_key_env(var: &str) -> bool {
    var.strip_prefix(MCP_KEY_PREFIX).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    })
}

/// What `var` already holds when it is a variable industry gives another
/// key, or None when it may hold the industry MCP server's caller key.
///
/// One variable must never both open that server and read a factory, or
/// open anything else: whoever is handed its value would hold both. The
/// rule asks the names industry makes, not a shape: every name of
/// [`MCP_KEY_PREFIX`] (a factory's MCP key), of
/// [`CONCIERGE_MCP_KEY_PREFIX`] (the concierge's), of [`GATEWAY_KEY_PREFIX`]
/// but [`mcp_caller_key_env`] itself (a gateway caller's), the workshop's
/// secrets, the fixed names of the apps, the wizard, Obeya, the engineer,
/// millwright, the warehouse and the deploy token, and those no longer
/// used, each `token_env` of a model server, and the gateway key
/// of each factory in `factories`, which a factory named `mcp-caller` would
/// share with the caller.
pub fn other_key_of<'a>(
    var: &str,
    factories: impl IntoIterator<Item = &'a str>,
    token_envs: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    const FIXED: [&str; 15] = [
        GITHUB_APP_KEY,
        GITHUB_CLIENT_ID,
        GITHUB_CLIENT_SECRET,
        GITHUB_APP_ID,
        FACTORY_APP_KEY,
        CONCIERGE_APP_KEY,
        MILLWRIGHT_TOKEN,
        ENGINEER_GATEWAY_KEY,
        WIZARD_KEY,
        OBEYA_KEY,
        WORKSHOP_APP_KEY,
        WORKSHOP_CLIENT_ID,
        WORKSHOP_CLIENT_SECRET,
        WAREHOUSE_ARCHIVE_KEY,
        DEPLOY_TOKEN,
    ];
    if is_mcp_key_env(var) {
        return Some("a factory's MCP key".to_owned());
    }
    if var.starts_with(CONCIERGE_MCP_KEY_PREFIX) {
        return Some("the concierge's key for a factory's MCP server".to_owned());
    }
    if let Some(f) = factories.into_iter().find(|f| gateway_key_env(f) == var) {
        return Some(format!("factory {f}'s gateway key"));
    }
    if var.starts_with(GATEWAY_KEY_PREFIX) && var != mcp_caller_key_env() {
        return Some("a caller's key of the gateway".to_owned());
    }
    if [
        WORKSHOP_SECRET_PREFIX,
        OLD_SECRET_PREFIX,
        CHAT_ERA_SECRET_PREFIX,
    ]
    .iter()
    .any(|p| var.starts_with(p))
    {
        return Some("a secret of the workshop".to_owned());
    }
    if FIXED.contains(&var) || OBSOLETE_SECRETS.contains(&var) {
        return Some("a key of industry's own".to_owned());
    }
    if token_envs.into_iter().any(|t| t == var) {
        return Some("a model server's token".to_owned());
    }
    None
}

/// Whether two GitHub logins are one account: GitHub's logins do not care for
/// case, and an App is `<slug>[bot]` in REST and `<slug>` in GraphQL. This is
/// the one copy of the rule; every crate that compares logins asks it.
pub fn same_login(a: &str, b: &str) -> bool {
    login_slug(a).eq_ignore_ascii_case(login_slug(b))
}

/// A login without the App's `[bot]`, which REST adds and GraphQL leaves off.
/// A person's login has no such suffix and comes back as it was.
pub fn login_slug(login: &str) -> &str {
    login.strip_suffix("[bot]").unwrap_or(login)
}

/// The fold of a login: lower case, without the App's `[bot]`. Two logins are
/// [`same_login`] exactly when their folds are equal, so a fold can stand for
/// the account where only `=` is at hand, such as in SQL.
pub fn login_fold(login: &str) -> String {
    login_slug(login).to_ascii_lowercase()
}

/// The host of an origin, see [`is_origin`]: without its scheme and port.
fn origin_host(s: &str) -> Option<&str> {
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))?;
    match rest.split_once(':') {
        Some((host, port)) => {
            let whole = !port.starts_with('0') && port.bytes().all(|b| b.is_ascii_digit());
            (whole && port.parse::<u16>().is_ok()).then_some(host)
        }
        None => Some(rest),
    }
}

/// An origin as a browser writes it: `http` or `https`, a host of lowercase
/// labels, and a port if any. No path, query, user, wildcard or trailing
/// slash, so it can go in a `frame-ancestors` header as it is. An IPv6
/// literal is refused too: nothing here needs one.
pub fn is_origin(s: &str) -> bool {
    origin_host(s).is_some_and(|h| h.len() <= 253 && h.split('.').all(is_name))
}

/// Whether origin `s` names its scheme's own port: `:80` on http, `:443`
/// on https. An origin has no IPv6 literal and no leading zero in a port.
fn has_default_port(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once("://") else {
        return false;
    };
    matches!(
        (scheme, rest.rsplit_once(':').map(|(_, p)| p)),
        ("http", Some("80")) | ("https", Some("443"))
    )
}

/// Where `factory`'s dashboard is if it is where `init` puts it: `url`, the
/// `[workshop]` one, with its first label `industry` replaced by the factory's
/// name. None when `url` has no such first label.
pub fn dashboard_origin(url: &str, factory: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let rest = rest.strip_prefix(INDUSTRY_NAME)?;
    (rest.is_empty() || rest.starts_with(['.', ':'])).then(|| format!("{scheme}://{factory}{rest}"))
}

/// One pool as a person points a tool at it: the base URL on the tailnet
/// and the models there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub pool: String,
    pub url: String,
    pub models: Vec<String>,
}

/// The endpoints the landing page lists (spec
/// `2026-11-02-developer-callers.md`, "The endpoint list"): each pool with a
/// server, at `[workshop] url` with `industry` replaced by `gateway`. None
/// without `[workshop] url` or without a person to call it, since then no name
/// answers there.
pub fn endpoints(s: &Settings) -> Vec<Endpoint> {
    let (Some(url), Some(g)) = (
        s.workshop.as_ref().and_then(|c| c.url.as_deref()),
        &s.gateway,
    ) else {
        return Vec::new();
    };
    if s.developers.is_empty() {
        return Vec::new();
    }
    let Some(origin) = dashboard_origin(url, GATEWAY_NAME) else {
        return Vec::new();
    };
    let models = g.catalog.as_ref().map(Models::ids).unwrap_or_default();
    g.servers
        .iter()
        .filter(|(_, servers)| !servers.is_empty())
        .map(|(pool, _)| Endpoint {
            pool: pool.clone(),
            url: format!("{origin}/{pool}/v1"),
            models: models.clone(),
        })
        .collect()
}

/// A header's name, in any case. Nothing that could end the name early.
pub fn is_header_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// A label `tehas panel set` takes as it is: one line of 1 to 24 characters.
/// It goes on that command's line, so it is nothing tehas would read as an
/// option.
pub fn is_label(s: &str) -> bool {
    (1..=CONCIERGE_LABEL_MAX).contains(&s.chars().count())
        && !s.chars().any(char::is_control)
        && s.trim() == s
        && !s.starts_with('-')
}

fn wizard(
    w: WizardFile,
    gateway: Option<&Gateway>,
    workshop: bool,
    problems: &mut Vec<String>,
) -> Option<Wizard> {
    let start = problems.len();
    if !workshop {
        problems.push(
            "industry.toml: [wizard] needs a [workshop]: the workshop holds the sign-ins it uses"
                .to_owned(),
        );
    }
    let listen = w
        .listen
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|a| a.port() != 0);
    if listen.is_none() {
        problems.push(format!(
            "industry.toml: wizard listen {:?} is not an address and port",
            w.listen
        ));
    }
    if !is_origin(&w.url) {
        problems.push(format!(
            "industry.toml: wizard url {:?} is not an origin: http(s), a host, a port if any, nothing after",
            w.url
        ));
    } else if has_default_port(&w.url) {
        // The browser leaves a default port out of `location.origin`, so
        // the page's origin would not be the one written here.
        problems.push(format!(
            "industry.toml: wizard url {:?} names its scheme's default port: leave the port out",
            w.url
        ));
    }
    match gateway {
        None => problems.push(
            "industry.toml: [wizard] needs a [gateway]: its model calls go through it".to_owned(),
        ),
        Some(g) => {
            if !g.has_servers(&w.pool) {
                problems.push(format!(
                    "industry.toml: wizard pool {:?} is not a pool with model servers",
                    w.pool
                ));
            }
            if g.catalog.as_ref().is_some_and(|m| !m.has(&w.model)) {
                problems.push(format!(
                    "industry.toml: wizard model {:?} is not a model in {MODELS}",
                    w.model
                ));
            }
        }
    }
    let limits = wizard_limits(w.limits, problems);
    if problems.len() != start {
        return None;
    }
    Some(Wizard {
        listen: listen?,
        url: w.url,
        model: w.model,
        pool: w.pool,
        limits,
    })
}

/// `[obeya]`, checked as [`wizard`] checks `[wizard]`.
fn obeya(
    o: ObeyaFile,
    root: &Path,
    gateway: Option<&Gateway>,
    workshop: bool,
    problems: &mut Vec<String>,
) -> Option<Obeya> {
    let start = problems.len();
    if !workshop {
        problems.push(
            "industry.toml: [obeya] needs a [workshop]: the workshop holds the sign-ins it uses"
                .to_owned(),
        );
    }
    let listen = o
        .listen
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|a| a.port() != 0);
    if listen.is_none() {
        problems.push(format!(
            "industry.toml: obeya listen {:?} is not an address and port",
            o.listen
        ));
    }
    if !is_origin(&o.url) {
        problems.push(format!(
            "industry.toml: obeya url {:?} is not an origin: http(s), a host, a port if any, nothing after",
            o.url
        ));
    } else if has_default_port(&o.url) {
        problems.push(format!(
            "industry.toml: obeya url {:?} names its scheme's default port: leave the port out",
            o.url
        ));
    }
    match gateway {
        None => problems.push(
            "industry.toml: [obeya] needs a [gateway]: its model calls go through it".to_owned(),
        ),
        Some(g) => {
            if !g.has_servers(&o.pool) {
                problems.push(format!(
                    "industry.toml: obeya pool {:?} is not a pool with model servers",
                    o.pool
                ));
            }
            if g.catalog.as_ref().is_some_and(|m| !m.has(&o.model)) {
                problems.push(format!(
                    "industry.toml: obeya model {:?} is not a model in {MODELS}",
                    o.model
                ));
            }
        }
    }
    let limits = obeya_limits(o.limits, problems);
    let release = o.release.map(|r| obeya_release(r, root, problems));
    if problems.len() != start {
        return None;
    }
    Some(Obeya {
        listen: listen?,
        url: o.url,
        model: o.model,
        pool: o.pool,
        limits,
        attachments: o.attachments.unwrap_or(false),
        memory: o.memory.unwrap_or_default(),
        release,
    })
}

/// `[obeya.release]`: a release tag, and a key file that is in the settings
/// repository and there. Whether it holds a key is for `obeya create`, which
/// reads it.
fn obeya_release(r: ObeyaReleaseFile, root: &Path, problems: &mut Vec<String>) -> ObeyaRelease {
    if !is_tag(&r.tag) {
        problems.push(format!(
            "industry.toml: obeya release tag {:?} is not a release tag, vX.Y.Z",
            r.tag
        ));
    }
    let inside = !r.key.is_empty()
        && Path::new(&r.key)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !inside {
        problems.push(format!(
            "industry.toml: obeya release key {:?} is not a path inside the settings repository",
            r.key
        ));
    } else if !root.join(&r.key).is_file() {
        problems.push(format!(
            "industry.toml: obeya release key {:?} is not a file in the settings repository",
            r.key
        ));
    }
    ObeyaRelease {
        tag: r.tag,
        key: r.key,
    }
}

fn obeya_limits(l: Option<ObeyaLimitsFile>, problems: &mut Vec<String>) -> ObeyaLimits {
    let d = ObeyaLimits::default();
    let Some(l) = l else { return d };
    let limits = ObeyaLimits {
        messages_per_10_minutes: l
            .messages_per_10_minutes
            .unwrap_or(d.messages_per_10_minutes),
        tokens_per_person_per_day: l
            .tokens_per_person_per_day
            .unwrap_or(d.tokens_per_person_per_day),
    };
    for (name, zero) in [
        (
            "messages_per_10_minutes",
            limits.messages_per_10_minutes == 0,
        ),
        (
            "tokens_per_person_per_day",
            limits.tokens_per_person_per_day == 0,
        ),
    ] {
        if zero {
            problems.push(format!(
                "industry.toml: obeya limit {name} 0 lets no one in; turn Obeya off instead"
            ));
        }
    }
    limits
}

fn engineer(
    e: EngineerFile,
    gateway: Option<&Gateway>,
    workshop: bool,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<Engineer> {
    let start = problems.len();
    if !workshop {
        problems.push(
            "industry.toml: [engineer] needs a [workshop]: its App reads the merged pull requests"
                .to_owned(),
        );
    }
    match gateway {
        None => problems.push(
            "industry.toml: [engineer] needs a [gateway]: its model calls go through it".to_owned(),
        ),
        Some(g) => {
            if !g.has_servers(&e.pool) {
                problems.push(format!(
                    "industry.toml: engineer pool {:?} is not a pool with model servers",
                    e.pool
                ));
            }
            for (key, model) in [
                ("score_model", &e.score_model),
                ("check_model", &e.check_model),
            ] {
                if g.catalog.as_ref().is_some_and(|m| !m.has(model)) {
                    problems.push(format!(
                        "industry.toml: engineer {key} {model:?} is not a model in {MODELS}"
                    ));
                }
            }
        }
    }
    if e.score_model == e.check_model {
        problems.push(format!(
            "industry.toml: engineer check_model is score_model {:?}; a model that checks its own scores is the lenient check, name another",
            e.score_model
        ));
    }
    let names = match e.factories {
        None => factories.keys().cloned().collect(),
        Some(names) => {
            if names.is_empty() {
                problems.push(
                    "industry.toml: engineer factories is empty and scores nothing; leave it out for every factory, or take [engineer] out"
                        .to_owned(),
                );
            }
            let mut seen = BTreeSet::new();
            for name in &names {
                if !seen.insert(name.as_str()) {
                    problems.push(format!(
                        "industry.toml: engineer factories names {name:?} twice"
                    ));
                } else if !factories.contains_key(name) && !refused.contains_key(name) {
                    problems.push(format!(
                        "industry.toml: engineer factory {name:?} is not a factory of factories/"
                    ));
                }
            }
            names
        }
    };
    let d = EngineerLimits::default();
    let limits = EngineerLimits {
        tokens_per_day: e
            .limits
            .and_then(|l| l.tokens_per_day)
            .unwrap_or(d.tokens_per_day),
    };
    if limits.tokens_per_day == 0 {
        problems.push(
            "industry.toml: engineer limit tokens_per_day 0 scores nothing; take [engineer] out instead"
                .to_owned(),
        );
    }
    if problems.len() != start {
        return None;
    }
    Some(Engineer {
        score_model: e.score_model,
        check_model: e.check_model,
        pool: e.pool,
        factories: names,
        limits,
    })
}

fn wizard_limits(l: Option<WizardLimitsFile>, problems: &mut Vec<String>) -> WizardLimits {
    let d = WizardLimits::default();
    let Some(l) = l else { return d };
    let limits = WizardLimits {
        messages_per_10_minutes: l
            .messages_per_10_minutes
            .unwrap_or(d.messages_per_10_minutes),
        drafts_per_person: l.drafts_per_person.unwrap_or(d.drafts_per_person),
        filed_per_person_per_day: l
            .filed_per_person_per_day
            .unwrap_or(d.filed_per_person_per_day),
        tokens_per_factory_per_day: l
            .tokens_per_factory_per_day
            .unwrap_or(d.tokens_per_factory_per_day),
        messages_per_draft: l.messages_per_draft.unwrap_or(d.messages_per_draft),
        tokens_per_draft: l.tokens_per_draft.unwrap_or(d.tokens_per_draft),
    };
    for (name, zero) in [
        (
            "messages_per_10_minutes",
            limits.messages_per_10_minutes == 0,
        ),
        ("drafts_per_person", limits.drafts_per_person == 0),
        (
            "filed_per_person_per_day",
            limits.filed_per_person_per_day == 0,
        ),
        (
            "tokens_per_factory_per_day",
            limits.tokens_per_factory_per_day == 0,
        ),
        ("messages_per_draft", limits.messages_per_draft == 0),
        ("tokens_per_draft", limits.tokens_per_draft == 0),
    ] {
        if zero {
            problems.push(format!(
                "industry.toml: wizard limit {name} 0 lets no one in; turn the wizard off instead"
            ));
        }
    }
    limits
}

fn concierge_limits(l: Option<LimitsFile>, problems: &mut Vec<String>) -> Limits {
    let d = Limits::default();
    let Some(l) = l else { return d };
    let limits = Limits {
        tokens_per_day: l.tokens_per_day.unwrap_or(d.tokens_per_day),
        conversations_per_day: l.conversations_per_day.unwrap_or(d.conversations_per_day),
        filed_per_day: l.filed_per_day.unwrap_or(d.filed_per_day),
        messages_per_conversation: l
            .messages_per_conversation
            .unwrap_or(d.messages_per_conversation),
    };
    for (name, zero) in [
        ("tokens_per_day", limits.tokens_per_day == 0),
        ("conversations_per_day", limits.conversations_per_day == 0),
        ("filed_per_day", limits.filed_per_day == 0),
        (
            "messages_per_conversation",
            limits.messages_per_conversation == 0,
        ),
    ] {
        if zero {
            problems.push(format!(
                "industry.toml: concierge limit {name} 0 lets no one in; stop the concierge instead"
            ));
        }
    }
    limits
}

/// What `[concierge]` requires of a factory of `factories/`, from its
/// `instance.env`. Gives the `mcp_url` its `TEHAS_DOMAIN` makes, which it
/// needs unless `[concierge]` gave one (`has_mcp_url`).
fn concierge_managed(
    name: &str,
    repo: &str,
    url: &str,
    has_mcp_url: bool,
    env: &str,
    problems: &mut Vec<String>,
) -> Option<String> {
    let at = format!("factories/{name}/instance.env");
    let have = env_value(env, "TEHAS_REPO").unwrap_or_default();
    if have != repo {
        problems.push(format!(
            "{at}: TEHAS_REPO is {have:?}; [concierge] says {repo:?}, and they must be one repository"
        ));
    }
    for var in MCP_SETTINGS {
        if assignments(env).iter().any(|(n, _)| n == var) {
            problems.push(format!(
                "{at}: {var} is set; industry sets it in the factory's ~/.config/tehas/env for the concierge, take it out"
            ));
        }
    }
    let Some(domain) = env_value(env, "TEHAS_DOMAIN") else {
        if !has_mcp_url {
            problems.push(format!(
                "{at}: TEHAS_DOMAIN is not set, and [concierge] gives no mcp_url"
            ));
        }
        return None;
    };
    // The domain's shape is the factory's to check; the address industry
    // makes of it is industry's.
    let mcp_url = format!("http://{domain}/mcp");
    if !is_server_url(&mcp_url) || domain.contains('/') {
        problems.push(format!(
            "{at}: TEHAS_DOMAIN {domain:?} does not make an address http://<domain>/mcp"
        ));
        return None;
    }
    if origin_host(url) == Some(domain.as_str()) {
        problems.push(format!(
            "{at}: TEHAS_DOMAIN is the concierge's own host; tehas frames a panel only on another origin"
        ));
    }
    Some(mcp_url)
}

fn concierge(
    c: ConciergeFile,
    gateway: Option<&Gateway>,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<Concierge> {
    let start = problems.len();
    let listen = c
        .listen
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|a| a.port() != 0);
    if listen.is_none() {
        problems.push(format!(
            "industry.toml: concierge listen {:?} is not an address and port",
            c.listen
        ));
    }
    if !is_origin(&c.url) {
        problems.push(format!(
            "industry.toml: concierge url {:?} is not an origin: http(s), a host, a port if any, nothing after",
            c.url
        ));
    }
    if !is_header_name(&c.address_header) {
        problems.push(format!(
            "industry.toml: concierge address_header {:?} is not a header's name",
            c.address_header
        ));
    }
    let label = c
        .label
        .unwrap_or_else(|| CONCIERGE_LABEL_DEFAULT.to_owned());
    if !is_label(&label) {
        problems.push(format!(
            "industry.toml: concierge label {label:?} is not one line of 1 to {CONCIERGE_LABEL_MAX} characters"
        ));
    }
    match gateway {
        None => problems.push(
            "industry.toml: [concierge] needs a [gateway]: its model calls go through it"
                .to_owned(),
        ),
        Some(g) => {
            if !g.has_servers(&c.pool) {
                problems.push(format!(
                    "industry.toml: concierge pool {:?} is not a pool with model servers",
                    c.pool
                ));
            }
            if g.catalog.as_ref().is_some_and(|m| !m.has(&c.model)) {
                problems.push(format!(
                    "industry.toml: concierge model {:?} is not a model in {MODELS}",
                    c.model
                ));
            }
        }
    }
    if c.factory.is_empty() {
        problems.push(
            "industry.toml: [concierge] names no factory; add a [concierge.factory.<project>]"
                .to_owned(),
        );
    }
    let mut named = BTreeMap::new();
    for (name, f) in c.factory {
        let at = format!("industry.toml: concierge factory {name}");
        if !is_name(&name) {
            problems.push(format!("{at}: not a name"));
        }
        if name == CONCIERGE {
            problems.push(format!(
                "{at}: {CONCIERGE} is the service's own name; pick another"
            ));
        }
        if !is_repo(&f.repo) {
            problems.push(format!("{at}: repo {:?} is not owner/name", f.repo));
        }
        if !is_origin(&f.dashboard) {
            problems.push(format!(
                "{at}: dashboard {:?} is not an origin: http(s), a host, a port if any, nothing after",
                f.dashboard
            ));
        } else if origin_host(&f.dashboard) == origin_host(&c.url) {
            problems.push(format!(
                "{at}: dashboard is on the concierge's own host; tehas frames a panel only on another origin"
            ));
        }
        let managed = factories.get(&name);
        let env = managed.and_then(|m| {
            let path = m.dir.join("instance.env");
            std::fs::read_to_string(path)
                .map_err(|e| problems.push(format!("factories/{name}/instance.env: {e}")))
                .ok()
        });
        let default = env.as_deref().and_then(|env| {
            let given = f.mcp_url.is_some();
            concierge_managed(&name, &f.repo, &c.url, given, env, problems)
        });
        let mcp_url = match (f.mcp_url, default) {
            (Some(url), _) if is_server_url(&url) => url,
            (Some(url), _) => {
                problems.push(format!(
                    "{at}: mcp_url {url:?} is not an http(s) URL without a user or a query"
                ));
                continue;
            }
            (None, Some(url)) => url,
            // concierge_managed said why, or the factory's refusal does.
            (None, None) if managed.is_some() || refused.contains_key(&name) => continue,
            (None, None) => {
                problems.push(format!("{at}: not in factories/, so it needs an mcp_url"));
                continue;
            }
        };
        named.insert(
            name,
            ConciergeFactory {
                repo: f.repo,
                dashboard: f.dashboard,
                mcp_url,
                managed: managed.is_some(),
            },
        );
    }
    let limits = concierge_limits(c.limits, problems);
    if problems.len() != start {
        return None;
    }
    Some(Concierge {
        listen: listen?,
        url: c.url,
        address_header: c.address_header,
        label,
        model: c.model,
        pool: c.pool,
        limits,
        factories: named,
    })
}

/// The name the sign-in service answers at, `login.<domain>`. No project
/// may take it.
pub const LOGIN_NAME: &str = "login";
/// The chat's name, `chat.<domain>`. No project may take it.
pub const CHAT_NAME: &str = "chat";
/// The workshop's name in what the settings say of its login.
pub const WORKSHOP: &str = "workshop";
/// The landing page's name, `industry.<domain>`. No project may take it.
pub const INDUSTRY_NAME: &str = "industry";
/// The ticket wizard's name, `wizard.<domain>`, and its container's. No
/// project may take it.
pub const WIZARD_NAME: &str = "wizard";
/// Obeya's name, `obeya.<domain>`, and its container's. No project may take
/// it.
pub const OBEYA_NAME: &str = "obeya";

/// What the front proxy needs: industry.toml's `[front]` and, per factory,
/// its repository and whether its dashboard is public.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Front {
    pub domain: String,
    pub listen: std::net::SocketAddr,
    pub factories: BTreeMap<String, Exposed>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exposed {
    /// `owner/name`, from the factory's `TEHAS_REPO`: who may read it gets in.
    pub repo: String,
    pub public: bool,
}

/// A domain as industry's front proxy serves one: lowercase labels, at least
/// two.
pub fn is_domain(s: &str) -> bool {
    s.len() <= 253 && s.split('.').count() >= 2 && s.split('.').all(is_name)
}

/// A GitHub OAuth app's client id: letters, digits and dots.
pub fn is_client_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
}

/// `owner/name` on GitHub, as industry's own settings name a repository.
pub fn is_repo(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    s.split_once('/').is_some_and(|(o, n)| ok(o) && ok(n))
}

fn front_problems(f: &FrontFile) -> Vec<String> {
    let mut problems = Vec::new();
    if !is_domain(&f.domain) {
        problems.push(format!(
            "industry.toml: front domain {:?} is not a domain such as example.org",
            f.domain
        ));
    }
    if f.listen.parse::<std::net::SocketAddr>().is_err() {
        problems.push(format!(
            "industry.toml: front listen {:?} is not an address and port",
            f.listen
        ));
    }
    problems
}

/// The largest range `MW_RESERVED` may hold, as the skill's `mw-env.sh`
/// allows: a typo should fail, not reserve millions.
const RESERVED_RANGE_MAX: u64 = 10_000;

fn reserved_number(w: &str) -> Option<u64> {
    let ok =
        (1..=9).contains(&w.len()) && !w.starts_with('0') && w.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| w.parse().ok()).flatten()
}

/// `MW_RESERVED` expanded: numbers and ranges `a-b`, space separated, read
/// as the skill's `mw_reserved_expand` reads them.
pub fn reserved(words: &str) -> Result<BTreeSet<u64>, String> {
    let mut out = BTreeSet::new();
    for w in words.split_whitespace() {
        if let Some(n) = reserved_number(w) {
            out.insert(n);
            continue;
        }
        let range = w
            .split_once('-')
            .and_then(|(a, b)| Some((reserved_number(a)?, reserved_number(b)?)))
            .filter(|(a, b)| a <= b && b - a < RESERVED_RANGE_MAX);
        match range {
            Some((a, b)) => out.extend(a..=b),
            None => return Err(format!("MW_RESERVED: {w:?} is not a number or a range a-b")),
        }
    }
    Ok(out)
}

/// The value an `instance.env` gives `name`, without quotes, if it sets it.
pub fn env_value(text: &str, name: &str) -> Option<String> {
    assignments(text)
        .into_iter()
        .rfind(|(n, _)| n == name)
        .map(|(_, v)| v.trim_matches(['"', '\'']).to_owned())
}

/// Why a factory's `instance.env` cannot be served by the front proxy at
/// `domain`, if it cannot.
pub fn front_env_problems(text: &str, project: &str, domain: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if env_value(text, "TEHAS_REPO").is_none_or(|r| r.is_empty()) {
        problems.push("TEHAS_REPO is not set; the login checks who may read it".into());
    }
    let want = format!("{project}.{domain}");
    match env_value(text, "TEHAS_DOMAIN") {
        Some(d) if d == want => {}
        Some(d) => problems.push(format!(
            "TEHAS_DOMAIN is {d:?}; the front proxy serves this factory at {want:?}"
        )),
        None => problems.push(format!(
            "TEHAS_DOMAIN is not set; the front proxy serves this factory at {want:?}"
        )),
    }
    // The machine's address is Incus's to give, and may change; only a
    // dashboard on every address of the machine is sure to be reached.
    match env_value(text, "TEHAS_HOST_ADDR") {
        Some(a) if a == "0.0.0.0" => {}
        Some(a) => problems.push(format!(
            "TEHAS_HOST_ADDR is {a:?}; set it to 0.0.0.0 so the front proxy reaches the dashboard and the edge router"
        )),
        None => problems.push(
            "TEHAS_HOST_ADDR is not set; set it to 0.0.0.0 so the front proxy reaches the dashboard and the edge router"
                .into(),
        ),
    }
    problems
}

/// Read what the front proxy needs from the repository at `root`. Every
/// other setting is checked too, as [`load`] does.
pub fn front(root: &Path) -> Result<Front, Problems> {
    let settings = load(root);
    let mut problems = match &settings {
        Ok(_) => Vec::new(),
        Err(p) => p.0.clone(),
    };
    let file: Option<IndustryFile> = std::fs::read_to_string(root.join("industry.toml"))
        .ok()
        .and_then(|t| toml::from_str(&t).ok());
    let Some(f) = file.and_then(|f| f.front) else {
        problems.push("industry.toml: no [front]".to_owned());
        return Err(Problems(problems));
    };
    let Ok(settings) = settings else {
        return Err(Problems(problems));
    };
    let mut factories = BTreeMap::new();
    for (name, factory) in &settings.factories {
        let at = format!("factories/{name}");
        if name == LOGIN_NAME {
            problems.push(format!(
                "{at}: {LOGIN_NAME}.{} is the sign-in service's name; pick another project name",
                f.domain
            ));
        }
        let env = std::fs::read_to_string(factory.dir.join("instance.env"))
            .map_err(|e| problems.push(format!("{at}/instance.env: {e}")))
            .unwrap_or_default();
        for p in front_env_problems(&env, name, &f.domain) {
            problems.push(format!("{at}/instance.env: {p}"));
        }
        let public = std::fs::read_to_string(factory.dir.join("factory.toml"))
            .ok()
            .and_then(|t| toml::from_str::<FactoryFile>(&t).ok())
            .and_then(|t| t.public)
            .unwrap_or(false);
        factories.insert(
            name.clone(),
            Exposed {
                repo: env_value(&env, "TEHAS_REPO").unwrap_or_default(),
                public,
            },
        );
    }
    if !problems.is_empty() {
        return Err(Problems(problems));
    }
    Ok(Front {
        listen: f.listen.parse().expect("checked by load"),
        domain: f.domain,
        factories,
    })
}
