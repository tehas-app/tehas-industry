//! Industry's settings, read from the settings directory (spec, "What is kept, and
//! where"):
//!
//! `industry factory add`, `factory set`, `pool set` and `plugin disable`
//! write into this directory; the change is committed in the operator's settings repository.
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
//! [adapter]
//! app_id = 123456        # the one GitHub App industry acts as, for every
//!                        # factory, the workshop and millwright.
//!                        # Its key is the secret INDUSTRY_GITHUB_APP_KEY, the
//!                        # base64 of its .pem; the installation is looked up
//!                        # per repository. Required once a factory is named
//!
//! [backend]
//! kind = "incus"         # how factories' machines are reached; incus only, so far
//! user = "tehas"         # the factory's user on its machine
//! # Optional, this is the default: factories are installed from that
//! # repository's signed releases.
//! release_repo = "tehas-app/tehas-factory"
//! platform = "git@github.com:acme/tehas.git"  # instead of release_repo: the
//!                        # development path, a checkout cloned here at the tag
//! image = "images:ubuntu/26.04"                # optional, this is the default
//! # project = "tehas-lab"  # optional: the Incus project the machines live
//!                        # in; unset, the client's own selection answers
//!
//! [pool.main]
//! ceiling = 4            # the most cycles running at once in the pool;
//!                        # optional: unset, the machine's CPUs less 2, at
//!                        # least 1, read each loop turn, so a resized
//!                        # machine takes more. Only one pool may leave it out
//! max_wait = 86400       # seconds; optional, this is the default
//! stuck_after = 1800     # seconds, a whole number of 30 s loop turns;
//!                        # optional, this is the default. A factory with
//!                        # room and issues in line that starts nothing for
//!                        # longer is reported stuck
//! servers = []           # the gateway's model servers, tried in order; empty
//!                        # until an operator fills them in. A factory on
//!                        # industry's models, the workshop and millwright
//!                        # each need at least one. A server may say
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
//! size = "small"         # or, in place of a size, the factory's own:
//! # cycles = 4           # cycles at once, 1 to 64: TEHAS_MAX_CYCLES and
//!                        # TEHAS_SLICE_CONTAINERS, set by industry
//! # cycle_memory = 6     # GiB each cycle's build gets; optional, 4. The
//!                        # machine gets a CPU a cycle (at least 2) and the
//!                        # memory tehas.slice's 75% needs for them all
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
//! public_text = true             # optional, false by default: the chat may
//!                                # write text on a public repository though
//!                                # another of the workshop is private
//! url = "http://industry.tehas"  # optional, the landing site as a browser
//!                                # reaches it: an origin named `industry`
//! tickets = "managed"            # optional, "labels" (the default) or
//!                                # "managed"; a factory's own wins
//! annexes = ["obeya"]           # optional, none by default: the annexes
//!                                # every factory is on, Obeya, the factory's
//!                                # big room, among them; a factory's own wins
//!
//! [workshop.senders.work-session] # optional, a program that may message
//! factories = ["acme-web"]       # these sessions; each of [workshop]
//! ```
//!
//! A sender's key is a secret, [`sender_key_env`] of its name
//! (`INDUSTRY_WORKSHOP_SENDER_WORK_SESSION`), never a setting (spec
//! `2026-11-01-chat-messages.md`, "Senders").
//!
//! A factory's `factory.toml` may hold `[workshop]` with `tickets`,
//! `annexes` and `milestones` only, to set them for that
//! factory (specs `2026-11-05-ticket-state.md` and
//! `2026-11-12-release-target.md`). `milestones` says who keeps the
//! milestones ("Who keeps the milestones": `"industry"`, `"hand"` or
//! `"none"`, by default industry's when the tickets are managed and none when
//! they are kept by labels; see [`Milestones`]). It may also hold
//! `[release]`, the files that carry its version and the line in each that
//! holds it (see [`Release`]), and `roll`, `"off"` by default or `"prepare"`:
//! whether industry opens the version bump of a finished release on its own
//! (see [`Roll`]). Without `[release]` the workshop shows no release buttons.
//!
//! The annexes are optional too: plants of ours that industry includes,
//! each an `[annex.<name>]` entry (epic #2155, [`view::annex`]). Obeya is
//! the one industry has its own entry for, and the one it runs (tehas-obeya's spec
//! `2026-11-18-obeya.md`). Its entry is needed once Obeya is on for any
//! factory: it needs `[workshop]` and `[gateway]`, shares millwright's pool,
//! and the workshop then needs its key in industry's secrets.
//!
//! ```toml
//! [annex.obeya]
//! url = "http://obeya.tehas"     # an origin, not on any dashboard's host
//! listen = "0.0.0.0:8493"        # where it listens in the container industry runs
//! grants = ["person", "tickets.read", "tickets.write", "releases.read",
//!           "releases.write", "events"]
//!                                # optional, none by default: what it may ask
//!
//! [annex.obeya.limits]           # optional, each one; these are the defaults
//! messages_per_10_minutes = 30   # per person
//! tokens_per_person_per_day = 2000000
//!
//! [annex.obeya.release]          # needed by industry annex apply
//! tag = "v2.0.0"                 # the release of tehas-obeya to run: one whose
//!                                # declaration fits this industry
//! key = "obeya-minisign.pub"     # its minisign public key, a file in this repository
//!
//! [annex.obeya.plant]            # Obeya's own settings, written into its config.json
//! model = "qwen3.8-flash-next"   # a model of industry's models.json
//! pool = "main"                  # the gateway pool of its model calls
//! attachments = false            # optional, this is the default
//! memory = "local"               # optional, "local" (the default); "vipune" is refused until an Obeya builds it
//!
//! [annex.sample]                 # an annex industry has no entry of its own for
//! repo = "example-org/sample"    # needed: owner/repo, where its releases are
//! program = "tehas-sample"       # optional: the program they hold; sample is the default, and
//!                                # tehas-sample or sample-<word> may be written
//! url = "http://sample.tehas"    # and the rest as Obeya's
//!
//! [annex.sample.plant]           # optional: its own settings, handed on unread, at most 16 KiB
//! depth = 3
//! ```
//!
//! An annex is registered by its `repo` (#3223); its folders,
//! unit, user and key follow from its name, which no project may share, nor
//! `<name>-view`. Industry does not run one yet (#3182): the settings check
//! and `industry annex apply` refuse it, and say so.
//!
//! Obeya is released from its own repository, signed with its own key.
//! `[annex.obeya.release]` pins the tag and names the public key's file, a
//! path inside the settings repository with no `..`. Both are the owner's
//! to set: `deploy/README.md`, "Obeya", has the steps. The settings check
//! refuses a tag below `v1.1.0-beta.1` with 78: an older Obeya does not
//! speak to industry 2.1's workshop.
//!
//! 2.0 wrote Obeya's part as `[obeya]` and its switch as `[workshop]
//! obeya`. 2.1 reads neither, and refuses a file that holds one, with
//! the sentence that says what to write (#2263).
//!
//! The sandbox's part is optional too, and building: a person's own
//! session on a factory's line (epic #1843), entered through the front
//! door at `sandbox.<domain>`. With the section there, every factory may
//! have one; a factory's own `[sandbox] enabled = false` turns it off for
//! that factory, and `enabled = true` where industry.toml has no
//! `[sandbox]` is refused. `idle` is a span as `[alerts]` writes one (1m
//! to 30d, in s, m, h or d), never `"off"`. Nothing reads the section yet:
//! the parts that let a person in come after it ([`view::Sandbox`]).
//!
//! ```toml
//! [sandbox]
//! idle = "8h"                    # optional, this is the default: no screen
//!                                # activity this long, saved and removed
//!
//! # factories/<project>/factory.toml
//! [sandbox]
//! enabled = false                # optional; true unless written
//! ```
//!
//! No factory may be named `chat`, `industry`, `gateway`, `obeya` or
//! `sandbox`: those are the chat's, the landing page's, the gateway's,
//! Obeya's and the sandbox's front door's names under the domain, `sandbox`
//! whether or not `[sandbox]` is there. Nor `concierge`: the 1.x
//! concierge's container and site may still hold that name. Nor `wizard`:
//! the 2.0 ticket wizard's container may still hold it.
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
//! guard cleans the factory after it. A 1.0.x tree that still holds them
//! loads, and the load says each is ignored.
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
//! A factory takes field reports from tehas-om when its own `[om]` names
//! the outbox tehas-om writes its drafts to, an absolute path that
//! `industry om intake` reads and never writes (spec
//! `2026-11-21-om-intake.md`). Any other key, or a relative path, is
//! refused.
//!
//! ```toml
//! # factories/<project>/factory.toml
//! [om]
//! outbox = "/var/lib/tehas-om/shop/outbox"
//! ```
//!
//! The plugins industry offers are its list, `[[plugin]]`, building
//! (spec `2026-12-07-plugin-page.md`, #1758): each names the plugin, its
//! repository, its pin and its ceiling, the most it may be granted. A
//! person's yes is in the entry too (#3232): `grants`, what they agreed to
//! for that commit, `version`, what the commit was then, and `factories`,
//! where the plugin is on. It reaches no other factory. The load reads
//! only the file and fetches nothing; a malformed entry is refused with its
//! place in the list and the key, never a value. Each entry holds the
//! address and the name the factory's own `plugins` rule takes at its load,
//! and none of the secret word names that rule refuses, so the check says
//! what the factory's load would say before anything is pushed. That rule,
//! like the `TEHAS_PLUGINS_MAX` one below at `plugins_max_value`, is held
//! here in words, cited to the factory's own: the rows of the vendored
//! kit's `api/settings-rules.json` carry a rule's name, its default and its
//! reason only, with no address shape, no secret word list and no count
//! grammar, so the shapes, the word list and the count rule stay in the
//! library, and its tests read the vendored rows for the rule names and
//! the default (#1760). A factory's
//! `instance.env` may not write `TEHAS_PLUGINS`, `TEHAS_PLUGINS_OFF`,
//! `TEHAS_PLUGIN_GRANTS_<NAME>` or `TEHAS_PLUGIN_ORIGINS_<NAME>`: the list
//! says what is on (#1760). A ceiling's
//! words have a grant word's shape, so none can run or quote anything in
//! the sourced `instance.env` they are to go into.
//!
//! ```toml
//! [[plugin]]
//! name = "review"                # a letter, then up to 11 letters or digits
//! repo = "https://github.com/tehas-app/tehas-plugin-review"
//! commit = "0123456789abcdef0123456789abcdef01234567" # the full commit
//! ceiling = "view menu history record keep model:2000000"
//! version = "1.2.3"              # optional: what the commit was at the yes
//! grants = "view menu model:1000000" # optional: what a person agreed to
//! factories = ["acme-web"]       # optional: where it is on, each by name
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

pub mod bridge;
/// Old public names kept for one release, written by the rename codemod
/// from its reviewed map: a reader meets an old name, answers with the new
/// one and says so until the release that stops reading it.
pub mod carry;
mod checkout;
mod edit;
pub mod envfile;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "set aside: the settings hold a person's yes (#3232)"
    )
)]
mod plugin_record;
mod rewrite;
pub mod secrets;
pub mod view;

#[cfg(test)]
mod tests;

pub use edit::{
    FactoryChange, adapter_cert_set, add, look, only_the_tag, plugin_off, plugin_put, plugin_words,
    pool_set, set,
};
pub use files::write_atomic;
pub use files::{Held, Locked, lock_as};
use rewrite::is_unused_secret;
pub use rewrite::{Change, Rewrite, copy, files_now, is_instance, rewrite, unused_secrets};
use secrets::is_industry_env;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use decision::Priority;
use net::safe_hosts::{self, is_server_url};
use queue::login::{is_app_slug, is_repo};
use queue::milestone::{Tag, is_tag};
use serde::{Deserialize, Serialize};

/// The pool's waiting limit when it sets none: a day.
pub(crate) const MAX_WAIT_DEFAULT: i64 = 86_400;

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
pub(crate) const PAUSE_AFTER_DEFAULT: i64 = 2 * 3600;
/// When `freeze_after` is not set: work that waits while nothing moves for
/// ninety minutes is frozen.
pub(crate) const FREEZE_AFTER_DEFAULT: i64 = 90 * 60;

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

/// `industry.toml` itself, named by the settings repository alone (R1,
/// settings-files): everyone else takes the file's name from here.
pub const INDUSTRY_FILE: &str = "industry.toml";

/// `factories/<name>/factory.toml`, as the settings repository names it.
pub fn factory_file(name: &str) -> String {
    format!("factories/{name}/factory.toml")
}

/// The files of a factory's directory that are tehas's instance:
/// [`FACTORY_FILES`] less `factory.toml`, which is industry's.
pub fn instance_files() -> impl Iterator<Item = &'static str> {
    FACTORY_FILES
        .into_iter()
        .filter(|file| *file != "factory.toml")
}

/// A factory's files the workshop reads when it starts, and whether the
/// factory may leave each out.
const WORKSHOP_FILES: &[(&str, bool)] = &[
    ("factory.toml", false),
    ("instance.env", false),
    ("millwright.env", true),
];

/// The files of the settings `repo` the workshop reads when it starts, by
/// their path in it: `industry.toml` and, for each of `factories`, the
/// factory's `factory.toml`, `instance.env` and `millwright.env`. A file a
/// factory may leave out is named as missing; one that cannot be read stops
/// the caller.
pub fn workshop_files<'a>(
    repo: &Path,
    factories: impl IntoIterator<Item = (&'a str, &'a Path)>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let read = |path: &Path, optional: bool| match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if optional && e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    };
    let mut out = Vec::new();
    let industry = read(&repo.join("industry.toml"), false)?.unwrap_or_default();
    out.push(("industry.toml".to_owned(), industry));
    for (name, dir) in factories {
        for (file, optional) in WORKSHOP_FILES {
            let at = format!("factories/{name}/{file}");
            match read(&dir.join(file), *optional)? {
                Some(bytes) => out.push((at, bytes)),
                None => out.push((format!("{at} (none)"), Vec::new())),
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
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
    /// Obeya, when industry runs it: built by the load from its
    /// `[annex.obeya]` entry and the entry's plant table. Its two
    /// consumers, Obeya's container and the workshop, read it through
    /// [`view::Obeya`], and any other reader asks [`Settings::obeya_on`].
    /// Private: the view is the only way in.
    pub(crate) obeya: Option<view::ObeyaSection>,
    /// The registered annexes by name, as `[annex.<name>]` entries say
    /// (epic #2155 item 2). The annex module's view reads them.
    pub(crate) annexes: BTreeMap<String, view::annex::Annex>,
    /// The annexes industry knows, each with the data its recipe reads. An
    /// annex is in use only when an `[annex.<name>]` entry registers it.
    pub registry: view::annex::Registry,
    /// The people who call the gateway from their own machines, by name.
    pub developers: BTreeMap<String, Developer>,
    /// The archive's directory, when industry sets one.
    pub archive: Option<view::ArchiveSection>,
    /// Where the analytics copies go, when industry sets one.
    pub warehouse: Option<view::Warehouse>,
    /// `[fleet]`'s industries by name, when set. [`view::Fleet`] is the only
    /// way in.
    pub(crate) fleet: Option<BTreeMap<String, view::Industry>>,
    /// The repositories whose skills industry installs beside its release's,
    /// in the order `[[skills]]` names them.
    pub skills: Vec<SkillRepo>,
    /// The plugins industry offers, in the order `[[plugin]]` names them;
    /// [`plugin_list`] checked each at the load, and the push writes those
    /// that are on for a factory into its `instance.env`
    /// ([`Settings::plugin_lines`]).
    pub plugins: Vec<Plugin>,
    /// The disk guard's lines. Always there: what `[disk]` does not set is
    /// [`view::DiskSection::default`].
    pub disk: view::DiskSection,
    /// `[sandbox]`, when industry.toml has it. [`view::Sandbox`] is the
    /// only way to the section; a factory's own flag is
    /// [`Factory::sandbox`], which the view reads too.
    pub(crate) sandbox: Option<view::SandboxSection>,
    /// `[front]`: the domain the front proxy serves under and the address
    /// it binds, as this load read and checked them. The file is read for
    /// the front once, here; [`front`] is its only reader.
    pub(crate) front: Option<FrontSection>,
    /// `[models]`: the model of each role for every factory on industry's
    /// models; a factory's own `[models]` wins key by key.
    pub models: RoleModels,
    /// The GitHub App industry acts as, when `[adapter]` is there.
    pub github: Option<AdapterApp>,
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
    /// `factory.toml` has `[adapter]`, else `industry`, industry's app's.
    pub fn bot_of(&self, name: &str, industry: &str) -> String {
        self.factories
            .get(name)
            .and_then(|f| f.app.as_ref())
            .map_or_else(|| industry.to_owned(), FactoryAdapter::login)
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

    /// Whether `factory` may have a sandbox: industry.toml has
    /// `[sandbox]`, `factory` is one of the settings' factories, and its
    /// own `[sandbox] enabled` is not false.
    pub(crate) fn sandbox(&self, factory: &str) -> bool {
        self.sandbox.is_some()
            && self
                .factories
                .get(factory)
                .is_some_and(|f| f.sandbox != Some(false))
    }

    /// Whether industry runs Obeya: `[annex.obeya]` is there. The one answer to
    /// that question, for the feature list and for a reader that needs no
    /// more of Obeya's settings than that.
    pub fn obeya_on(&self) -> bool {
        self.obeya.is_some()
    }

    /// Whether `factory` has Obeya: its own `[workshop] annexes` name it,
    /// else industry's do, else not ([`view::annex::listed`]).
    pub fn obeya(&self, factory: &str) -> bool {
        view::annex::listed(self, factory)
            .iter()
            .any(|a| a == view::annex::NAME)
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
            (crate::view::annex::NAME, self.obeya_on()),
            ("developers", !self.developers.is_empty()),
            ("archive", self.archive.is_some()),
            ("om", self.factories.values().any(|f| f.om_outbox.is_some())),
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
    /// Whether the chat may write text on a public repository while another
    /// project, backlog or component of the workshop is private.
    pub public_text: bool,
    /// The landing site as a browser reaches it, when set: an origin whose
    /// first label is `industry`.
    pub url: Option<String>,
    /// How every factory's tickets are kept unless it sets its own.
    pub tickets: Tickets,
    /// Which annexes every factory is on unless it sets its own
    /// (epic #2155 item 2). Empty unless written.
    pub annexes: Vec<String>,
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
pub(crate) const SENDER_KEY_PREFIX: &str = "INDUSTRY_WORKSHOP_SENDER_";

/// The variable that holds the key of the sender `name`. A sender's name
/// has no `_`, so two names never share a variable.
pub fn sender_key_env(name: &str) -> String {
    format!("{SENDER_KEY_PREFIX}{}", env_suffix(name))
}

/// A sender's name: lowercase letters, digits and single `-` inside, at
/// most 32. It becomes a variable's name, so nothing else is taken.
pub(crate) fn is_sender_name(s: &str) -> bool {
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
pub(crate) const PASS_MINUTES_DEFAULT: u32 = 10;
/// The longest pass interval: past two hours a stopped run waits too long.
pub(crate) const PASS_MINUTES_MAX: u32 = 120;
/// The longest shift when `[workshop]` sets none, in hours.
pub const SHIFT_HOURS_DEFAULT: u32 = 8;
/// The most `shift_hours` may be.
pub(crate) const SHIFT_HOURS_MAX: u32 = 24;
/// The context that ends a shift when `[workshop]` sets none.
pub const SHIFT_CONTEXT_TOKENS_DEFAULT: u64 = 56000;
/// The least `shift_context_tokens` may be.
pub(crate) const SHIFT_CONTEXT_TOKENS_MIN: u64 = 16000;
/// pi's default `reserveTokens`. pi compacts once the context comes this close
/// to the window, so a shift must end before that.
pub(crate) const PI_RESERVE_TOKENS: u64 = 16384;
/// The least `contextWindow` of the workshop's model. A compaction leaves pi's
/// `keepRecentTokens`, 20000, and a summary of up to 0.8 of `reserveTokens`,
/// 13107. Below this that does not fit under pi's threshold, so compaction
/// frees nothing, pi sends `max_tokens` of 1, and no reply comes and no note
/// says why.
pub(crate) const PI_COMPACT_WINDOW_MIN: u64 = 20000 + 13107 + PI_RESERVE_TOKENS;
/// The longest interval of a slower job in the workshop, in hours.
pub(crate) const HOURS_MAX: u32 = 168;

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
/// wins over `[workshop]`'s `pass_minutes` for that factory, which is its
/// fallback; the others fall back to the `Schedule` defaults. Unset or
/// empty takes the fallback; anything else must be a whole number in
/// range, or it is refused. Both `industry settings check` and
/// `industry-workshop` read it here, so a typo fails the check before it
/// can stop the workshop.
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
pub(crate) const PASS_MAX_AGE_INTERVALS: u32 = 3;
/// The most `MW_PASS_MAX_AGE` may be, in seconds: a day.
pub(crate) const PASS_MAX_AGE_MAX: u32 = 86_400;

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

/// The workshop's Incus container, which no factory may take: a factory's
/// machine is a container of its name.
pub const WORKSHOP_CONTAINER: &str = "workshop";

/// The 1.x concierge's name, under the domain and of its container. No
/// project or developer may take it while a 1.x host may still hold it.
const CONCIERGE: &str = "concierge";

/// The 2.0 ticket wizard's name, of its container (#2745). No project may
/// take it while a host upgraded from 2.0 may still hold the container. Deprecated: this upgrade tolerance is for removal in v3.0.
const WIZARD: &str = "wizard";

/// Millwright's settings (spec, "Millwright"): `[millwright]` in industry.toml,
/// and from each factory it decides for, the repository and the allowed
/// labellers its `instance.env` names.
///
/// ```toml
/// [millwright]
/// model = "qwen3.8-flash-next"    # a model of industry's models.json
/// pool = "main"                   # the gateway pool its model calls go through
/// tickets = "/srv/industry/archive/tickets.db"
/// factories = ["acme-web"]        # the factories it decides for
/// ```
///
/// It acts as the app in `[adapter]`, and its key for the gateway is
/// `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`.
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
    pub allowed: Vec<String>,
}

/// Millwright's name as the gateway's caller.
pub const MILLWRIGHT: &str = "millwright";

/// `[adapter]`: the one GitHub App industry acts as. Its private key is a
/// secret, [`GITHUB_APP_KEY`]; the installation is looked up per repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterApp {
    pub app_id: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdapterFile {
    app_id: u64,
}

/// The variable in industry's secrets that holds the app's private key, the
/// base64 of its `.pem` file.
pub const GITHUB_APP_KEY: &str = "INDUSTRY_GITHUB_APP_KEY";
/// The variables in industry's secrets that hold the app's client id and
/// secret, for the GitHub sign-in.
pub const GITHUB_CLIENT_ID: &str = "INDUSTRY_GITHUB_CLIENT_ID";
pub const GITHUB_CLIENT_SECRET: &str = "INDUSTRY_GITHUB_CLIENT_SECRET";
/// The variable in a factory's own secrets layer, `<factory>.env`, that
/// holds the private key of the factory's own app (`[adapter] app_id` in its
/// `factory.toml`), the base64 of its `.pem` file. Named `INDUSTRY_` so it is
/// never pushed to the factory as a token.
pub const FACTORY_APP_KEY: &str = "INDUSTRY_FACTORY_APP_KEY";

/// The new spellings of the App's secret names. The old ones stand beside
/// them in [`APP_SECRET_PAIRS`]; `INDUSTRY_GITHUB_APP_KEY` is [`GITHUB_APP_KEY`],
/// `INDUSTRY_GITHUB_CLIENT_ID` is [`GITHUB_CLIENT_ID`] and
/// `INDUSTRY_GITHUB_CLIENT_SECRET` is [`GITHUB_CLIENT_SECRET`].
pub const ADAPTER_APP_ID: &str = "INDUSTRY_ADAPTER_APP_ID";
pub const ADAPTER_APP_KEY: &str = "INDUSTRY_ADAPTER_APP_KEY";
const ADAPTER_APP_INSTALLATION: &str = "INDUSTRY_ADAPTER_APP_INSTALLATION";
pub const ADAPTER_CLIENT_ID: &str = "INDUSTRY_ADAPTER_CLIENT_ID";
pub const ADAPTER_CLIENT_SECRET: &str = "INDUSTRY_ADAPTER_CLIENT_SECRET";

/// The owner-held App secrets: the old spelling of each name and its new
/// one, the five pairs in one place. The renaming is the owner's own hand,
/// not the codemod's: until that word and for one release after it, industry
/// reads both spellings and the new name wins. A different word of the owner
/// moves this table and nothing else. A pair nothing reads today still stands
/// here: a reader of it will find the pair, the notice and the removal date.
pub const APP_SECRET_PAIRS: [(&str, &str); 5] = [
    ("INDUSTRY_GITHUB_APP_ID", ADAPTER_APP_ID),
    (GITHUB_APP_KEY, ADAPTER_APP_KEY),
    ("INDUSTRY_GITHUB_APP_INSTALLATION", ADAPTER_APP_INSTALLATION),
    (GITHUB_CLIENT_ID, ADAPTER_CLIENT_ID),
    (GITHUB_CLIENT_SECRET, ADAPTER_CLIENT_SECRET),
];

/// Names that go without a new one, read with a notice until 2.3: (kind,
/// old). Beside [`APP_SECRET_PAIRS`] and the carry module's table: a name in
/// any of the three is read with a notice in 2.2 and read no more in 2.3.
/// A reader that meets one of these says the line of [`gone_notice`].
#[rustfmt::skip]
pub const GONE: &[(&str, &str)] = &[
    ("flag", "--github-api"),
    ("flag", "--github-web"),
];

/// The notice for a name that goes without a new one, if it stands in
/// [`GONE`]: the one line a reader prints or logs when it meets it. The
/// line names the old name, the release that reads it and the one that
/// stops, and never any value given with it.
pub fn gone_notice(kind: &str, old: &str) -> Option<String> {
    GONE.iter()
        .any(|(k, o)| *k == kind && *o == old)
        .then(|| {
            format!(
                "{kind} `{old}` is deprecated since {} and is not read from {}: the name goes without a new one",
                carry::DEPRECATED_IN,
                carry::REMOVED_IN
            )
        })
}

/// An owner-held App secret a reader asks for, one of [`APP_SECRET_PAIRS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSecret {
    /// The app's ID.
    Id,
    /// The app's private key.
    Key,
    /// The installation to mint under.
    Installation,
    /// The sign-in client's id.
    ClientId,
    /// The sign-in client's secret.
    ClientSecret,
}

impl AppSecret {
    /// Both spellings of the name, the new one first: a reader takes
    /// whichever is set, and the new name wins.
    pub fn names(self) -> [&'static str; 2] {
        let i = match self {
            AppSecret::Id => 0,
            AppSecret::Key => 1,
            AppSecret::Installation => 2,
            AppSecret::ClientId => 3,
            AppSecret::ClientSecret => 4,
        };
        let (old, new) = APP_SECRET_PAIRS[i];
        [new, old]
    }

    /// The one line the run says when a loader reads the pair's old
    /// spelling: the carry module's notice when it carries the name, and
    /// the carry's own words when it does not. The line names the
    /// variable, the name it became, the release that reads it and the
    /// one that stops, and never any value it holds.
    pub(crate) fn notice(self) -> String {
        let [new, old] = self.names();
        carry::notice("variable", old).unwrap_or_else(|| {
            format!(
                "variable `{old}` is deprecated since {} and is not read from {}: use `{new}`",
                carry::DEPRECATED_IN,
                carry::REMOVED_IN
            )
        })
    }
}

/// The old spellings whose notice this run has said: a loader that reads
/// an old name says the carry's notice once, whatever the number of reads,
/// so a person sees one notice per old name per run. True when this read
/// said it. The line names the variable, never a value.
pub(crate) fn secret_notice(which: AppSecret) -> bool {
    use std::collections::HashSet;
    use std::sync::{LazyLock, Mutex};
    static SAID: LazyLock<Mutex<HashSet<&'static str>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));
    let [_, old] = which.names();
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.insert(old) {
        return false;
    }
    bounded::tell(std::io::stderr(), &format!("{}\n", which.notice()));
    true
}

/// The value of an App secret read through `secret`, a reader closure over
/// a name: the new spelling's when it is set, else the old one's, a value
/// of spaces only being unset. Both names are read, the new first; when
/// the old spelling answers, the run says the carry's notice once per name.
pub fn app_secret_of(which: AppSecret, secret: impl Fn(&str) -> Option<String>) -> Option<String> {
    let [new, old] = which.names();
    let filled = |n: &str| secret(n).filter(|v| !v.trim().is_empty());
    let (got_new, got_old) = (filled(new), filled(old));
    if got_new.is_some() {
        return got_new;
    }
    let v = got_old?;
    // The old spelling answered: the run says the carry's notice for it,
    // once per name, naming the variable and never its value.
    secret_notice(which);
    Some(v)
}

/// The value of an App secret from the secrets text, through [`app_secret_of`].
pub fn app_secret(secrets: &str, which: AppSecret) -> Option<String> {
    app_secret_of(which, |n| envfile::value_of(secrets, n))
}

/// The value of an App secret kept as its own file under `dir`: the file of
/// the new name when it is there, else the old one's. A folder with neither
/// is a fresh host's: the error names the new file, the one 2.3 keeps.
pub fn app_secret_file(dir: &Path, which: AppSecret) -> Result<String, String> {
    let [new, old] = which.names();
    // The new name's file, when it stands, answers; a broken one there is a
    // failure, not a cue to take the old one. The old file answers while it
    // stands, as it has until the owner's hand renames it. A folder with
    // neither is a fresh host's: the refusal names the new spelling alone,
    // the one 2.3 keeps reading.
    if dir.join(new).exists() {
        secrets::secret(&dir.join(new))
    } else if dir.join(old).exists() {
        // The old name's file stands alone: the run says the carry's
        // notice for it, once per name, naming the variable.
        secret_notice(which);
        secrets::secret(&dir.join(old))
    } else {
        secrets::secret(&dir.join(new))
    }
}

/// The token a factory's cycles used before tehas v0.27.0, which refuses it.
/// `factory create` leaves it out of the factory's tokens, and
/// `industry upgrade` unsets it (the rewrite's unused secrets).
pub const CYCLE_TOKEN: &str = "GH_CYCLE_TOKEN";

/// What `secrets` holds that industry refuses: every line the secrets
/// file's grammar does not take ([`envfile`]), then a person's token, where
/// the app is the only identity.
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
        .filter(|(name, _)| name == "GH_TOKEN")
        .map(|_| {
            "GH_TOKEN is refused: industry acts as the app in [adapter], never as a user; take it out"
                .to_owned()
        })
        .collect()
}

/// What load says of settings that need the app and have no `[adapter]`.
const NO_ADAPTER_NOTE: &str = "industry.toml has no [adapter]: add [adapter] app_id in the settings repository and let the merge reach this host; until then nothing that acts as the app runs";

/// What a command that acts as the app says when it has no app ID.
const NO_ADAPTER: &str = "industry.toml has no [adapter]: industry acts as the adapter's app, and its app_id is the setting [adapter] app_id; add it in the settings repository and let the merge reach this host";

/// The settings file's table kept by the carry: read until 2.3 with the
/// notice the carry table owns. The load takes the new name; when a file
/// holds both tables the new name wins, and the notice still says the old
/// one should come out. The pair of fields stands beside each table the map
/// carries, and the notice's old name comes from the table itself.
fn carried_adapter<T>(file: &str, now: Option<T>, old: Option<T>) -> (Option<T>, Vec<String>) {
    let notes = old
        .is_some()
        .then(|| {
            carry::CARRY
                .iter()
                .find(|(kind, _, _)| *kind == "setting")
                .and_then(|(_, old_name, _)| carry::notice("setting", old_name))
                .map(|n| format!("{file}: {n}"))
        })
        .flatten()
        .into_iter()
        .collect();
    (now.or(old), notes)
}

/// The ID of the app industry acts as: `[adapter] app_id`, else
/// [`NO_ADAPTER`]. The one place every command and part gets the ID.
pub fn app_id(s: &Settings) -> Result<u64, String> {
    adapter_app_id(s.github)
}

/// [`app_id`] of `github`, the settings' `[adapter]`, for a view that keeps
/// it.
fn adapter_app_id(github: Option<AdapterApp>) -> Result<u64, String> {
    github
        .map(|g| g.app_id)
        .ok_or_else(|| NO_ADAPTER.to_owned())
}

/// The app's private key from `secrets` (industry's shared layer as text):
/// [`ADAPTER_APP_KEY`], else the old [`GITHUB_APP_KEY`]. A host with neither
/// is a fresh one: the refusal names the new spelling alone, the one 2.3
/// keeps reading.
pub fn app_key(secrets: &str) -> Result<String, String> {
    app_secret(secrets, AppSecret::Key)
        .ok_or_else(|| format!("{ADAPTER_APP_KEY} is not in industry's secrets"))
}

/// The private key of a factory's own app from `secrets` (the factory's
/// tokens, its own layer over the shared one): [`FACTORY_APP_KEY`].
pub fn factory_app_key(secrets: &str, factory: &str) -> Result<String, String> {
    envfile::value_of(secrets, FACTORY_APP_KEY)
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| {
            format!(
                "{factory} has [adapter] app_id and {FACTORY_APP_KEY} is not in its secrets: \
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
    /// `adapter_listen`: where the adapter listener takes the factories'
    /// mutual TLS (issue #1773, building). Every industry has the listener:
    /// None does not take it away, it stands on the gateway's own listen
    /// address at port 8481 with the name and the certificate industry
    /// makes. Set, [`Gateway::adapter_cert`] and [`Gateway::adapter_cert_key`]
    /// are too, which the load checks; a name without an address is refused
    /// as well.
    pub adapter_listen: Option<std::net::SocketAddr>,
    /// `adapter_cert`: the adapter listener's certificate chain, PEM, as
    /// this reader reads it: the named absolute path, or the named path
    /// inside the settings checkout joined to the checkout the load read.
    /// A name inside the checkout is the shape a certificate tracked in
    /// the settings repository is named by, so each reader finds it in
    /// its own clone.
    pub adapter_cert: Option<PathBuf>,
    /// `adapter_cert_key`: the absolute path of that certificate's private
    /// key, PEM. A path only: the key is never in the settings, and a
    /// relative name is refused, so no settings checkout can hold one.
    pub adapter_cert_key: Option<PathBuf>,
    /// `adapter_name`: the host name factories reach the adapter listener
    /// by, which [`Gateway::adapter_cert`] names; a factory refuses an
    /// address. Optional: the listener still stands, answering the name
    /// industry's own certificate is made for; without it no factory is
    /// given the listener ([`view::adapter_upstream`]).
    pub adapter_name: Option<String>,
    /// `adapter_cert_next`: the path of the certificate the listener moves
    /// to at its next rotation, PEM, of another key, named absolutely or
    /// inside the settings checkout and read as [`Gateway::adapter_cert`]
    /// is. It is read at load for its name, its key type and its pin, as
    /// `adapter_cert` is; the listener serves `adapter_cert`.
    pub adapter_cert_next: Option<PathBuf>,
    /// The sha256 of the listener's server keys, read at load from
    /// `adapter_cert` and then `adapter_cert_next`, the pins a factory
    /// holds. Empty without `adapter_name`.
    pub adapter_server_spki: Vec<[u8; 32]>,
}

/// The part of a `models.json` that names its models: providers, each with
/// models that have an `id` and may have a `contextWindow`. Every other
/// field is pi's and is left alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Models {
    #[serde(default)]
    pub(crate) providers: BTreeMap<String, Provider>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct Provider {
    #[serde(default)]
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Model {
    pub id: String,
    #[serde(rename = "contextWindow")]
    pub context_window: Option<u64>,
    /// What the model reads, as pi names it: "text", and "image" for one
    /// that sees images. Unset is text only. Industry decides nothing by it:
    /// it is held to its shape, a list of words, and passed on as written.
    #[serde(default)]
    pub input: Vec<String>,
}

impl Models {
    /// The ids of the models, under every provider.
    pub(crate) fn ids(&self) -> Vec<String> {
        self.providers
            .values()
            .flat_map(|p| p.models.iter().map(|m| m.id.clone()))
            .collect()
    }

    /// Whether `id` is one of the models.
    pub(crate) fn has(&self, id: &str) -> bool {
        self.providers
            .values()
            .any(|p| p.models.iter().any(|m| m.id == id))
    }

    /// The `contextWindow` of a model. An id under several providers gives
    /// the smallest, and `None` if any of them has none: the limit must hold
    /// whichever one pi uses.
    pub(crate) fn context_window(&self, id: &str) -> Option<u64> {
        self.providers
            .values()
            .flat_map(|p| p.models.iter())
            .filter(|m| m.id == id)
            .map(|m| m.context_window)
            .min()
            .flatten()
    }

    /// The providers that offer `id`, in their order.
    pub(crate) fn providers_of(&self, id: &str) -> Vec<&str> {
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
    pub(crate) fn serves(&self, pool: &str, model: &str) -> bool {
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
    pub(crate) fn serves(&self, model: &str) -> bool {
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
    pub(crate) fn over(&self, base: &RoleModels) -> RoleModels {
        let mut out = base.0.clone();
        out.extend(self.0.iter().map(|(k, v)| (k.clone(), v.clone())));
        RoleModels(out)
    }

    pub(crate) fn is_empty(&self) -> bool {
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
    pub(crate) fn vars(&self) -> Vec<String> {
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

/// What every key that reads a factory through industry's MCP is named with:
/// see [`mcp_key_env`].
const MCP_KEY_PREFIX: &str = "INDUSTRY_MCP_KEY_";
/// The variable in industry's secrets holding the key for factory
/// `project`'s MCP server.
pub fn mcp_key_env(project: &str) -> String {
    format!("{MCP_KEY_PREFIX}{}", env_suffix(project))
}

fn env_suffix(name: &str) -> String {
    name.to_ascii_uppercase().replace('-', "_")
}

/// The gateway keys of industry's own callers, each with whose it is. A
/// factory whose [`gateway_key_env`] is one of these would be handed that
/// caller's key, and be that caller at the gateway.
fn own_gateway_keys() -> [(String, &'static str); 1] {
    [(gateway_key_env(MILLWRIGHT), "millwright and the workshop")]
}

/// Why a factory may not be named `name`, whatever else the settings hold;
/// None when it may. A name of industry's own is refused even while the
/// part it names is not set, so turning that part on later never meets a
/// factory that already holds its key. So is any name whose gateway key
/// would be one of industry's own, or a name `industry upgrade` unsets
/// (`mcp-caller`): the upgrade would delete that factory's key. A developer
/// `alice` beside a factory `dev-alice` is refused with the developer, in
/// `load`. Each annex of the registry's view site, `<annex>-view`
/// ([`view::annex::VIEW_LABEL`]), is one of industry's own names (#2528).
pub fn reserved_factory_name(name: &str) -> Option<String> {
    if [
        CHAT_NAME,
        INDUSTRY_NAME,
        GATEWAY_NAME,
        view::annex::NAME,
        SANDBOX_NAME,
    ]
    .contains(&name)
        || view::annex::Registry::default()
            .iter()
            .any(|a| name.strip_prefix(a.name) == Some(view::annex::VIEW_LABEL))
    {
        return Some(format!(
            "{name}.<domain> is industry's own name; pick another project name"
        ));
    }
    if name == CONCIERGE {
        return Some(format!(
            "{CONCIERGE} was the 1.x concierge's name, and its container and site may still hold \
             it; pick another project name"
        ));
    }
    if name == WIZARD {
        return Some(format!(
            "{WIZARD} was the 2.0 ticket wizard's name, and its container may still hold it; \
             pick another project name"
        ));
    }
    if name == MILLWRIGHT {
        return Some(format!(
            "{MILLWRIGHT} is millwright's name at the gateway; pick another project name"
        ));
    }
    let key = gateway_key_env(name);
    if is_unused_secret(&key) {
        return Some(format!(
            "its gateway key would be {key}, a name industry upgrade unsets; pick another project name"
        ));
    }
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
pub(crate) fn secret_clashes(owners: &[(String, String)]) -> Vec<String> {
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
) -> Vec<(String, String)> {
    let mut owners: Vec<(String, String)> = own_gateway_keys()
        .into_iter()
        .map(|(k, who)| (k, who.to_owned()))
        .collect();
    for f in factories.keys() {
        let who = format!("factory {f}");
        owners.push((gateway_key_env(f), who.clone()));
        owners.push((mcp_key_env(f), who));
    }
    for d in developers.keys() {
        owners.push((developer_key_env(d), format!("developer {d}")));
    }
    owners
}

/// A gateway key is at least this long, so it cannot be guessed. The key
/// the workshop takes from Obeya is held to it too.
pub const GATEWAY_KEY_MIN: usize = 32;

/// Why `key` is no gateway key, None when it is one. It never says the key.
pub fn gateway_key_fault(key: &str) -> Option<String> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Some("is empty or has spaces".to_owned());
    }
    (key.len() < GATEWAY_KEY_MIN).then(|| format!("is shorter than {GATEWAY_KEY_MIN} characters"))
}

/// The settings of a factory's MCP server, which industry sets for a
/// factory in `[workshop]` (tehas `host/docs/mcp-server.md`,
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
        /// The Incus project industry's machines live in
        /// (`industry.toml`, `[backend] project`). None leaves the client
        /// on the project it selected: industry asks Incus no project.
        project: Option<String>,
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

/// tehas's own repository: where its signed releases and its source are.
/// The backend's `release_repo` unless it names another; the host's front
/// and xtask's pulls read it too, so the name is written once.
pub const RELEASE_REPO_DEFAULT: &str = "tehas-app/tehas-factory";

/// The name tehas's repository had before it was renamed. GitHub redirects
/// it until the name is used again, so a backend that names it is refused
/// rather than followed.
const RELEASE_REPO_RENAMED: &str = "tehas-app/tehas";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    /// The pool's own ceiling; `None` when it sets none and takes the
    /// machine's CPUs ([`Pool::decision`]).
    pub ceiling: Option<u32>,
    pub max_wait: i64,
    pub stuck_after: i64,
    /// What the pool may spend; [`Budget::is_none`] when it sets none.
    pub budget: Budget,
}

/// The CPUs a pool without a ceiling leaves to the machine itself.
const CEILING_HOST_CPUS: u32 = 2;

impl Pool {
    /// The ceiling on a machine with `cpus` CPUs: the pool's own, or the
    /// machine's CPUs less [`CEILING_HOST_CPUS`], at least 1.
    fn ceiling_on(&self, cpus: u32) -> u32 {
        self.ceiling
            .unwrap_or_else(|| cpus.saturating_sub(CEILING_HOST_CPUS).max(1))
    }

    /// The pool as the decision takes it, on a machine with `cpus` CPUs.
    pub fn decision(&self, cpus: u32) -> decision::Pool {
        decision::Pool {
            ceiling: self.ceiling_on(cpus),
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

/// A factory's `cycle_memory` when it names `cycles` alone: GiB for each
/// cycle's build.
const CYCLE_MEMORY_DEFAULT: u32 = 4;

/// The most `cycles` a factory may name, and the most `cycle_memory`: a
/// bound on a typo, far above any machine.
const CYCLES_MAX: u32 = 64;
const CYCLE_MEMORY_MAX: u32 = 256;

/// The fewest CPUs a factory's machine gets: tehas itself runs beside its
/// cycles.
const CYCLES_CPUS_MIN: u32 = 2;

/// The size `cycles` cycles of `gib` GiB each make. One CPU a cycle, at
/// least [`CYCLES_CPUS_MIN`]; memory such that tehas.slice, 75% of the
/// machine, holds `gib` for each of them, rounded up to a whole GiB; and
/// `cycles` for the concurrency, the factory's `TEHAS_MAX_CYCLES`.
pub(crate) fn cycles_size(cycles: u32, gib: u32) -> Result<Size, String> {
    if !(1..=CYCLES_MAX).contains(&cycles) {
        return Err(format!("cycles {cycles} is not 1 to {CYCLES_MAX}"));
    }
    if !(1..=CYCLE_MEMORY_MAX).contains(&gib) {
        return Err(format!(
            "cycle_memory {gib} is not 1 to {CYCLE_MEMORY_MAX} (GiB)"
        ));
    }
    Ok(Size {
        cpus: cycles.max(CYCLES_CPUS_MIN),
        memory_gib: (cycles * gib * 100).div_ceil(SLICE_PERCENT),
        concurrency: cycles,
    })
}

/// The share of a factory's machine tehas.slice may use: its
/// `MemoryMax=75%` (tehas `host/slice/tehas.slice`).
const SLICE_PERCENT: u32 = 75;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    pub name: String,
    /// Its tehas instance directory.
    pub dir: PathBuf,
    pub tag: String,
    pub pool: String,
    /// Its named `size`, or for a factory that names its `cycles`, those in
    /// words (`4 cycles of 6 GiB`), for the lines that name it.
    pub size: String,
    /// What its machine gets: its named size from industry.toml, or what its
    /// own `cycles` and `cycle_memory` make (see the module's docs).
    pub limits: Size,
    /// Its own `cycles`, when it names them in place of a size: industry then
    /// sets its `TEHAS_SLICE_CONTAINERS` to them too.
    pub cycles: Option<u32>,
    pub priority: Priority,
    /// Its `wip`: the most cycles running and pull requests awaiting review
    /// it may have at once. None sets no cap.
    pub wip: Option<u32>,
    /// Its `public`: whether the front proxy serves its dashboard without
    /// the login. Read once, like every other key of its factory.toml.
    pub public: bool,
    pub machine: FactoryMachine,
    /// What the factory may spend, beside its pool's; [`Budget::is_none`]
    /// when it sets none.
    pub budget: Budget,
    /// Its own `[workshop] tickets`, which wins over industry's.
    pub tickets: Option<Tickets>,
    /// Its own `[workshop] annexes`, which win over industry's.
    pub annexes: Option<Vec<String>>,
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
    /// Its own `[models]`, which wins over industry's key by key.
    pub models: RoleModels,
    /// Its own `[adapter]`: the GitHub App it acts as in place of
    /// industry's, with its own installation and rate budget. Its key is
    /// [`FACTORY_APP_KEY`] in its own secrets layer. None: it acts as
    /// industry's app.
    pub app: Option<FactoryAdapter>,
    /// Its `[om] outbox`: the absolute path of the tehas-om outbox whose
    /// drafts `industry om intake` files on its repository. None: it takes
    /// no field reports.
    pub om_outbox: Option<PathBuf>,
    /// Its own `[sandbox] enabled`. None and true are the same: on when
    /// industry.toml has `[sandbox]`. Public only so other crates' tests
    /// can build a `Factory` by its fields: a reader asks
    /// [`view::Sandbox`], which reads this flag with the section, never
    /// this field alone.
    pub sandbox: Option<bool>,
    /// Its `adapter_spki`: the sha256 of its client certificate's subject
    /// public key, the current one and during a rotation the next, which
    /// the gateway's adapter listener takes as this factory and its one
    /// [`Factory::repo`] (issue #1773, building). Empty: it has none, and
    /// the listener refuses every certificate as its.
    pub adapter_spki: Vec<[u8; 32]>,
    /// Its `adapter_client_cert`: the absolute path, on industry's host,
    /// of its client certificate for the adapter upstream, which the push
    /// puts on its machine (issue #2634, building). Its key's sha256 must
    /// be one of [`Factory::adapter_spki`]; the push checks the file
    /// ([`view::adapter_upstream`]). None: it has none to give.
    pub adapter_client_cert: Option<PathBuf>,
    /// Its `adapter_client_key`: the absolute path, on industry's host, of
    /// the private key of [`Factory::adapter_client_cert`], a file only its
    /// owner can read. Never decoded, and never quoted.
    pub adapter_client_key: Option<PathBuf>,
    /// Its `adapter_origins`, the interim list of the origins the adapter
    /// listener forwards its requests to (issue #1773, building), by host:
    /// each `https://<host>` and its `credential` flag. `person` reaches
    /// only a host whose flag is true, `none` only one whose flag is
    /// false. `None`, left out: the origins of the vetted entry. A list
    /// that is written is held to as it stands: an empty one refuses every
    /// request.
    pub adapter_origins: Option<BTreeMap<String, bool>>,
}

/// A factory's own `[adapter]`: its app's ID and slug. The slug is written
/// down, not looked up, because the hosts that need the factory's login
/// (the workshop's chat) hold no key of the factory's; `factory create`
/// checks it against GitHub's answer for the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryAdapter {
    pub app_id: u64,
    pub slug: String,
}

impl FactoryAdapter {
    /// The app's login as REST gives it, `<slug>[bot]`.
    pub fn login(&self) -> String {
        queue::login::bot_login(&self.slug)
    }
}

/// The largest `wip` a factory may set.
pub(crate) const WIP_MAX: u32 = 100;

/// A factory's `[release]`: the files that carry the project's version, and
/// the one line in each that holds it.
///
/// ```toml
/// [release]
/// files = ["Cargo.toml"]
/// pattern = 'version = "{version}"'
/// roll = "prepare"             # optional, "off" by default
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Paths in the repository, relative, without `..`.
    pub files: Vec<String>,
    /// One line, with `{version}` once where the version stands.
    pub pattern: String,
    /// Whether a finished release rolls forward on its own.
    pub roll: Roll,
}

/// `[release] roll`: whether industry opens the version bump of a finished
/// release on its own (spec `docs/specs/2026-11-12-release-target.md`,
/// "The release rolls on its own"). A person still merges every bump.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Roll {
    /// `"off"`, the default: a person presses Prepare and Release.
    #[default]
    Off,
    /// `"prepare"`: once every issue of a release is closed and in, industry
    /// opens its version bump as the App. A person presses Release, or
    /// merges it on GitHub.
    Prepare,
}

fn roll_of(at: &str, value: Option<&str>, problems: &mut Vec<String>) -> Option<Roll> {
    let Some(v) = value else {
        return Some(Roll::Off);
    };
    // The words are `Roll`'s, read through its `Deserialize`, so the type
    // is their one owner. A word it does not take gets this message, never
    // serde's.
    let word = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(v);
    match Roll::deserialize(word) {
        Ok(roll) => Some(roll),
        Err(_) => {
            problems.push(format!(
                "{at}: release roll {v:?} is not off or prepare; take it out to keep the default (off)"
            ));
            None
        }
    }
}

/// The most files a release changes.
pub(crate) const RELEASE_FILES_MAX: usize = 20;
/// The longest release pattern.
const RELEASE_PATTERN_MAX: usize = 200;

/// A path in a repository a release may write: relative, of plain parts, no
/// `.` or `..`, at most 200 bytes.
pub(crate) fn is_repo_path(p: &str) -> bool {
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
    let roll = roll_of(at, file.roll.as_deref(), problems);
    let roll = roll.filter(|_| ok)?;
    Some(Release {
        files: file.files,
        pattern: file.pattern,
        roll,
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

/// A key that 1.0 accepted and 2.0 removes: it loads, its value is never
/// read, and the load says it is ignored (owner, 2026-11-25: through 2.x a
/// removed setting is ignored, not refused). Its field is named `gone_<key>`
/// with the key as its serde name, so the names of the fields 2.0 removed
/// stay retired, and the surface generator leaves the field out. No code
/// reads the field, so each says so to the dead code lint. Each file
/// struct with such a field has a table of its keys beside it, which owns
/// their notes; serde cannot take a field's name from a const, so a unit
/// test holds each table to its struct's `Gone` fields.
type Gone = Option<serde::de::IgnoredAny>;

/// An ignored key, why, the end of its note after "since", and the tail
/// that says which older release may still read it. A key at the top of a
/// file is a table, so it is written as its release wrote its header.
type Ignored = (&'static str, &'static str, &'static str);

/// A file's tables of ignored keys, each by the section it is under.
type IgnoredIn = [(&'static str, &'static [Ignored])];

/// The end of the note of each key 2.0 removed: a 1.0.x host that shares
/// the settings repository may still read the key.
const IGNORED_TAIL: &str =
    "take it out of the settings repository once no host that shares it runs industry 1.0.x";

/// The end of the note of each key 2.1 removed: a 2.0.x host that shares
/// the settings repository may still read the key.
const IGNORED_TAIL_2_0: &str =
    "take it out of the settings repository once no host that shares it runs industry 2.0.x";

/// The end of the note of each key 2.3 removed: a 2.2.x host that shares
/// the settings repository may still read the key.
const IGNORED_TAIL_2_2: &str =
    "take it out of the settings repository once no host that shares it runs industry 2.2.x";

/// Why the ticket wizard's keys are ignored (#2745). Deprecated: this
/// upgrade tolerance for the 2.0 wizard's settings is for removal in v3.0,
/// when the keys are refused as unknown.
const WIZARD_WHY: &str = "2.1 has no ticket wizard";

/// industry.toml's tables of ignored keys, by the section each is under, in
/// the order of the file structs.
const INDUSTRY_IGNORED: [(&str, &[Ignored]); 3] = [
    ("", &INDUSTRY_FILE_GONE),
    ("disk", &DISK_FILE_GONE),
    ("workshop", &WORKSHOP_FILE_GONE),
];

/// A factory's factory.toml's tables of ignored keys, as
/// [`INDUSTRY_IGNORED`].
const FACTORY_IGNORED: [(&str, &[Ignored]); 2] = [
    ("", &FACTORY_FILE_GONE),
    ("workshop", &FACTORY_WORKSHOP_FILE_GONE),
];

/// The notes of the ignored keys `text` holds, one per key, whatever its
/// value: the load reads none of it. `file` names the file in each note.
/// `text` has parsed into its file struct already, so it is TOML.
fn ignored_notes(file: &str, text: &str, tables: &IgnoredIn) -> Vec<String> {
    let Ok(top) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    let mut notes = Vec::new();
    for (section, keys) in tables {
        let mut at = Some(&top);
        for part in section.split('.').filter(|p| !p.is_empty()) {
            at = at.and_then(|t| t.get(part)).and_then(|v| v.as_table());
        }
        let Some(at) = at else { continue };
        for (key, why, tail) in keys.iter() {
            let name = key.trim_matches(['[', ']']);
            if !at.contains_key(name) {
                continue;
            }
            let label = if section.is_empty() {
                (*key).to_owned()
            } else {
                format!("[{section}] {key}")
            };
            notes.push(format!("{file}: {label} is ignored, since {why}; {tail}"));
        }
    }
    notes
}

/// `IndustryFile`'s ignored keys.
const INDUSTRY_FILE_GONE: [Ignored; 6] = [
    ("[concierge]", "2.0 has no concierge", IGNORED_TAIL),
    (
        "[mcp]",
        "2.0 has no MCP server of industry's own; a secret its key_env named other than \
         INDUSTRY_GATEWAY_KEY_MCP_CALLER is unset by hand",
        IGNORED_TAIL,
    ),
    ("[[app]]", "industry deploys no apps", IGNORED_TAIL),
    ("[engineer]", "2.0 scores no cycles", IGNORED_TAIL),
    ("[patrol]", PATROL_WHY, IGNORED_TAIL),
    ("[wizard]", WIZARD_WHY, IGNORED_TAIL_2_0),
];

/// Why `[patrol]` is ignored, in industry.toml and in a factory.toml.
const PATROL_WHY: &str = "2.0 has no patrol";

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
    adapter: Option<AdapterFile>,
    /// The old table name, carried: read until 2.3 with a deprecation
    /// notice, whose words the carry table owns. `[adapter]` wins when a
    /// file holds both.
    #[serde(rename = "github", default)]
    github_carried: Option<AdapterFile>,
    /// The concierge's table, with its limits and factories.
    #[serde(rename = "concierge")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_concierge: Gone,
    /// The 2.0 ticket wizard's table, with its limits (#2745). Deprecated:
    /// ignored through 2.x, for removal in v3.0.
    #[serde(rename = "wizard")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_wizard: Gone,
    /// The annex registry, `[annex.<name>]` (epic #2155 item 2), keyed by
    /// the written name; `annex_registry` reads and checks it.
    #[serde(default)]
    #[serde(deserialize_with = "annex_files")]
    annex: BTreeMap<String, AnnexFile>,
    #[serde(rename = "developer", default)]
    developers: Vec<DeveloperFile>,
    archive: Option<ArchiveFile>,
    disk: Option<DiskFile>,
    warehouse: Option<WarehouseFile>,
    sandbox: Option<SandboxFile>,
    fleet: Option<FleetFile>,
    alerts: Option<AlertsFile>,
    models: Option<BTreeMap<String, String>>,
    #[serde(rename = "skills", default)]
    skills: Vec<SkillsFile>,
    /// The plugins industry offers, `[[plugin]]` (#1758); [`plugin_list`]
    /// checks them.
    #[serde(rename = "plugin", default)]
    plugins: Vec<PluginFile>,
    /// Industry's own MCP server's table (#1605).
    #[serde(rename = "mcp")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_mcp: Gone,
    /// Epic #415's apps, `[[app]]` or `app = []` (#1668).
    #[serde(rename = "app")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_app: Gone,
    /// The industrial engineer's cycle scoring, `[engineer]` with
    /// `[engineer.limits]`.
    #[serde(rename = "engineer")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_engineer: Gone,
    /// The night guard's patrol, `targets` and `toolchain`.
    #[serde(rename = "patrol")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_patrol: Gone,
}

/// One plugin industry offers, `[[plugin]]` as written (spec
/// `2026-12-07-plugin-page.md`, "The available list").
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginFile {
    name: String,
    repo: String,
    commit: String,
    ceiling: String,
    version: Option<String>,
    grants: Option<String>,
    #[serde(default)]
    factories: Vec<String>,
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

/// `[archive]` as written: only `dir`, whose absoluteness [`load`] checks.
/// The check itself lives in [`archive`], as every other section's do.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveFile {
    dir: PathBuf,
}

/// `[sandbox]` as written: its one key is optional, [`sandbox`] checks it.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SandboxFile {
    idle: Option<String>,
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
    /// The pause step's keys (#828, #1723).
    #[serde(rename = "pause_above")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_pause_above: Gone,
    #[serde(rename = "pause_undo")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_pause_undo: Gone,
    #[serde(rename = "pause_free_bytes")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_pause_free_bytes: Gone,
}

/// Why each pause key is ignored: the three share it.
const PAUSE_WHY: &str = "2.0 has no pause step and on a low disk the factory's own cycle stop acts";

/// `DiskFile`'s ignored keys.
const DISK_FILE_GONE: [Ignored; 3] = [
    ("pause_above", PAUSE_WHY, IGNORED_TAIL),
    ("pause_undo", PAUSE_WHY, IGNORED_TAIL),
    ("pause_free_bytes", PAUSE_WHY, IGNORED_TAIL),
];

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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkshopFile {
    listen: String,
    factories: Vec<String>,
    pass_minutes: Option<u32>,
    shift_hours: Option<u32>,
    shift_context_tokens: Option<u64>,
    model: String,
    pool: String,
    /// The model that read an image attached in a ticket chat, up to 2.2
    /// (#3129). Deprecated: ignored through 2.x, for removal in v3.0.
    #[serde(rename = "vision_model")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_vision_model: Gone,
    #[serde(default)]
    public_text: bool,
    url: Option<String>,
    tickets: Option<String>,
    /// The 2.0 ticket wizard's switch (#2745). Deprecated: ignored through
    /// 2.x, for removal in v3.0.
    #[serde(rename = "wizard")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_wizard: Gone,
    /// Which annexes every factory is on, unless it writes its own
    /// (epic #2155 item 2). Empty unless written.
    #[serde(default)]
    annexes: Vec<String>,
    #[serde(default)]
    senders: BTreeMap<String, SenderFile>,
    /// The host site's label end, fixed as `-host` (#1401, #1723).
    #[serde(rename = "host_label")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_host_label: Gone,
    /// The terminal chat experiment (#1671).
    #[serde(rename = "terminal_chat")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_terminal_chat: Gone,
}

/// `WorkshopFile`'s ignored keys.
const WORKSHOP_FILE_GONE: [Ignored; 4] = [
    (
        "host_label",
        "every factory's host site is <factory>-host.<suffix>",
        IGNORED_TAIL,
    ),
    (
        "terminal_chat",
        "2.0 has no terminal chat; where it was true, no terminal signs in to a factory's site \
         any more",
        IGNORED_TAIL,
    ),
    (
        "vision_model",
        "2.3 has no chat about a ticket",
        IGNORED_TAIL_2_2,
    ),
    ("wizard", WIZARD_WHY, IGNORED_TAIL_2_0),
];

/// The file shape of a limits table: every `[annex.<name>.limits]`
/// writes these fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsFile {
    messages_per_10_minutes: Option<u32>,
    tokens_per_person_per_day: Option<u64>,
}

/// One `[annex.<name>]` entry (epic #2155 item 2). The name is the map
/// key; `annex_registry` puts it through the annex module's word.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnexFile {
    /// Where the annex's releases are, which registers an annex industry's
    /// code does not name, and the program they hold where it is not the
    /// annex's name (#3223).
    repo: Option<String>,
    program: Option<String>,
    url: String,
    /// Where the plant listens in the container industry runs it in
    /// (#2263): any plant industry runs has one.
    listen: Option<String>,
    #[serde(default)]
    grants: Vec<String>,
    limits: Option<LimitsFile>,
    release: Option<AnnexReleaseFile>,
    /// The number of its address on the bridge (#3224).
    slot: Option<i64>,
    /// `[annex.<name>.plant]`, the plant's own settings (#2263).
    plant: Option<PlantFile>,
    /// The same table of an annex the settings register, as written.
    #[serde(skip)]
    own_plant: Option<toml::Table>,
}

/// An `[annex.<name>]` entry the code has no entry for: [`AnnexFile`]'s
/// keys, with a plant table industry does not read (#3223).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnAnnexFile {
    repo: Option<String>,
    program: Option<String>,
    url: String,
    listen: Option<String>,
    #[serde(default)]
    grants: Vec<String>,
    limits: Option<LimitsFile>,
    release: Option<AnnexReleaseFile>,
    slot: Option<i64>,
    plant: Option<toml::Table>,
}

/// The `[annex.<name>]` entries, each read by the shape its name calls for:
/// a built-in annex's plant table has a reader, another's is kept as it is.
fn annex_files<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<BTreeMap<String, AnnexFile>, D::Error> {
    struct Entries;
    impl<'de> serde::de::Visitor<'de> for Entries {
        type Value = BTreeMap<String, AnnexFile>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<BTreeMap<String, AnnexFile>, A::Error> {
            let mut out = BTreeMap::new();
            while let Some(name) = map.next_key::<String>()? {
                let entry = if view::annex::spec(&name).is_some() {
                    map.next_value::<AnnexFile>()?
                } else {
                    let a = map.next_value::<OwnAnnexFile>()?;
                    AnnexFile {
                        repo: a.repo,
                        program: a.program,
                        url: a.url,
                        listen: a.listen,
                        grants: a.grants,
                        limits: a.limits,
                        release: a.release,
                        slot: a.slot,
                        plant: None,
                        own_plant: a.plant,
                    }
                };
                out.insert(name, entry);
            }
            Ok(out)
        }
    }
    from.deserialize_map(Entries)
}

/// `[annex.<name>.plant]`: the settings a plant reads, which industry
/// writes for it (#2263). One checker per known annex reads them, and an
/// annex with none refuses the table: Obeya's is these four, written
/// into its `config.json`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlantFile {
    model: String,
    pool: String,
    attachments: Option<bool>,
    memory: Option<view::Memory>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnexReleaseFile {
    tag: String,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SenderFile {
    factories: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MillwrightFile {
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
    adapter_listen: Option<String>,
    adapter_cert: Option<PathBuf>,
    adapter_cert_key: Option<PathBuf>,
    adapter_name: Option<String>,
    adapter_cert_next: Option<PathBuf>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontFile {
    domain: String,
    listen: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackendFile {
    kind: String,
    user: String,
    platform: Option<String>,
    release_repo: Option<String>,
    image: Option<String>,
    project: Option<String>,
}

/// The image tehas's bootstrap.sh supports: Ubuntu 26.04.
pub const IMAGE_DEFAULT: &str = "images:ubuntu/26.04";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoolFile {
    ceiling: Option<u32>,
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
    size: Option<String>,
    cycles: Option<u32>,
    cycle_memory: Option<u32>,
    priority: Option<String>,
    wip: Option<u32>,
    public: Option<bool>,
    #[serde(default)]
    machine: FactoryMachine,
    budget: Option<BudgetFile>,
    workshop: Option<FactoryWorkshopFile>,
    release: Option<ReleaseFile>,
    alerts: Option<AlertsFile>,
    /// 2.2's `[remanufacture]`, `depth` (#3127). Deprecated: ignored
    /// through 2.x, for removal in v3.0.
    #[serde(rename = "remanufacture")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_remanufacture: Gone,
    /// The night guard's patrol of the factory's product, `product`.
    #[serde(rename = "patrol")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_patrol: Gone,
    models: Option<BTreeMap<String, String>>,
    adapter: Option<FactoryAdapterFile>,
    /// The old table name, carried: read until 2.3 with a deprecation
    /// notice, whose words the carry table owns. `[adapter]` wins when a
    /// file holds both.
    #[serde(rename = "github", default)]
    github_carried: Option<FactoryAdapterFile>,
    om: Option<FactoryOmFile>,
    sandbox: Option<FactorySandboxFile>,
    adapter_spki: Option<Vec<String>>,
    adapter_client_cert: Option<PathBuf>,
    adapter_client_key: Option<PathBuf>,
    adapter_origins: Option<Vec<AdapterOriginFile>>,
}

/// One entry of a factory's `adapter_origins` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdapterOriginFile {
    origin: String,
    credential: Option<bool>,
}

/// `FactoryFile`'s ignored keys.
const FACTORY_FILE_GONE: [Ignored; 2] = [
    ("[patrol]", PATROL_WHY, IGNORED_TAIL),
    (
        "[remanufacture]",
        "2.3 has no remanufacture",
        IGNORED_TAIL_2_2,
    ),
];

/// A factory's `[om]` as written: the tehas-om outbox its field reports
/// come from (spec `2026-11-21-om-intake.md`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryOmFile {
    outbox: PathBuf,
}

/// A factory's `[sandbox]` as written: whether a sandbox may be had on
/// it. Its idle span is industry's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactorySandboxFile {
    enabled: Option<bool>,
}

/// A factory's `[adapter]` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryAdapterFile {
    app_id: u64,
    slug: String,
}

/// A factory's `[release]` as written; [`release_of`] checks it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleaseFile {
    files: Vec<String>,
    pattern: String,
    roll: Option<String>,
}

/// A factory's `[workshop]`: only what a factory may set apart from industry.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryWorkshopFile {
    tickets: Option<String>,
    /// The 2.0 ticket wizard's switch (#2745). Deprecated: ignored through
    /// 2.x, for removal in v3.0.
    #[serde(rename = "wizard")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_wizard: Gone,
    /// Which annexes this factory is on, winning over industry's list
    /// (epic #2155 item 2).
    annexes: Option<Vec<String>>,
    milestones: Option<String>,
    /// The hold-off of the app's link retraction (#1622).
    #[serde(rename = "retract_links")]
    #[expect(dead_code, reason = "an ignored key: serde takes it, nothing reads it")]
    gone_retract_links: Gone,
}

/// `FactoryWorkshopFile`'s ignored keys.
const FACTORY_WORKSHOP_FILE_GONE: [Ignored; 2] = [
    (
        "retract_links",
        "the workshop always retracts a \"blocked by\" link its app wrote that no blocked marker \
         names; where it was false, those links are now retracted",
        IGNORED_TAIL,
    ),
    ("wizard", WIZARD_WHY, IGNORED_TAIL_2_0),
];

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
pub(crate) fn is_package(s: &str) -> bool {
    s.len() >= 2
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+.-".contains(&b))
}

/// One public key as `authorized_keys` takes it: a key type, its base64 and
/// perhaps a comment. Nothing before the type, so no `command=` or other
/// option, and a single line.
pub(crate) fn is_ssh_key(s: &str) -> bool {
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
pub(crate) fn is_user(s: &str) -> bool {
    s.len() <= 32
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Where git can clone the platform from: a URL or a path, never one that
/// carries a password (rule 5), and nothing git would read as an option.
pub(crate) fn is_platform(s: &str) -> bool {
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
pub(crate) fn env_is_readable(text: &str) -> bool {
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

/// Why the `instance.env` of a factory that names its `cycles` cannot
/// carry what it sets: industry sets `TEHAS_SLICE_CONTAINERS` to them.
pub(crate) fn slice_containers_in_env(text: &str) -> Vec<String> {
    assignments(text)
        .into_iter()
        .filter(|(name, _)| name == SLICE_CONTAINERS)
        .map(|_| {
            format!("{SLICE_CONTAINERS} is set by industry from the factory's cycles; take it out")
        })
        .collect()
}

/// The variable tehas splits tehas.slice's memory over: one share for each
/// sandbox running at once.
pub(crate) const SLICE_CONTAINERS: &str = "TEHAS_SLICE_CONTAINERS";

/// Why an `instance.env` cannot run at a size with `concurrency` cycles, if
/// it cannot. The size sets `TEHAS_MAX_CYCLES`, and tehas refuses it above 1
/// together with `TEHAS_CONCURRENCY` above 1.
pub(crate) fn concurrency_in_env(text: &str, concurrency: u32) -> Vec<String> {
    assignments(text)
        .into_iter()
        .filter_map(|(name, value)| match name.as_str() {
            "TEHAS_MAX_CYCLES" => Some(
                "TEHAS_MAX_CYCLES is set by the factory's size in industry.toml; take it out"
                    .to_owned(),
            ),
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
pub(crate) fn secrets_in_models(text: &str) -> Result<Vec<String>, String> {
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
pub(crate) fn credentials_in_settings(text: &str) -> Result<Vec<String>, String> {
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
pub(crate) fn credentials_in_models(text: &str) -> Result<Vec<String>, String> {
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

/// The problem of a value at `place` in `file` that looks like a secret. It
/// names where and the shape, never the value.
fn secret_value(file: &str, place: &str, shape: redact::Shape) -> String {
    format!(
        "{file}: {place} holds what looks like a secret ({shape:?}); secrets go in industry's secrets, never in the repository"
    )
}

/// Adds `place` to `found` once.
fn found_at(found: &mut Vec<(String, redact::Shape)>, place: String, shape: redact::Shape) {
    if !found.iter().any(|(p, _)| *p == place) {
        found.push((place, shape));
    }
}

/// The words that may stand beside an expansion in a span that looks
/// secret: an authorization's scheme, lower case.
const SCHEMES: [&str; 3] = ["bearer", "basic", "token"];

/// Whether a span that looks secret is read from elsewhere when the file
/// runs, such as `Bearer ${TEHAS_NAME}`: it holds an expansion, and with
/// each expansion taken out what is left is only quotes, spaces and
/// [`SCHEMES`]. Any other word left is the file's own, so the span counts.
/// An expansion is `$NAME` or `${NAME}` whose name redact does not take
/// for a secret: a token is made of a variable's letters.
fn is_expansion(span: &str) -> bool {
    let mut left = String::new();
    let mut expansions = 0;
    let mut rest = span;
    while let Some(at) = rest.find('$') {
        left.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (braced, inner) = match after.strip_prefix('{') {
            Some(inner) => (true, inner),
            None => (false, after),
        };
        let len = inner.len() - inner.trim_start_matches(is_variable_char).len();
        let name = &inner[..len];
        let tail = &inner[len..];
        let closed = if braced {
            tail.strip_prefix('}')
        } else {
            Some(tail)
        };
        match closed {
            Some(tail) if is_variable_name(name) && redact::holds_secret(name).is_none() => {
                expansions += 1;
                rest = tail;
            }
            _ => {
                left.push('$');
                rest = after;
            }
        }
    }
    left.push_str(rest);
    expansions > 0
        && left
            .split_whitespace()
            .map(|w| w.trim_matches(['"', '\'']))
            .filter(|w| !w.is_empty())
            .all(|w| SCHEMES.contains(&w.to_ascii_lowercase().as_str()))
}

/// Each default or alternative written in an expansion of `text`, the
/// `word` of `${NAME:-word}`, `${NAME=word}` and the like, up to the first
/// `}`. redact takes no token right after a `-`, so it reads each alone.
fn expansion_defaults(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices("${") {
        let inner = &text[at + 2..];
        let len = inner.len() - inner.trim_start_matches(is_variable_char).len();
        let op = &inner[len..];
        let op = op.strip_prefix(':').unwrap_or(op);
        if !op.starts_with(['-', '=', '+', '?']) {
            continue;
        }
        let start = text.len() - op.len() + 1;
        let end = text[start..]
            .find(['}', '\n'])
            .map_or(text.len(), |i| start + i);
        if start < end {
            found.push(start..end);
        }
    }
    found
}

/// Whether `c` can stand in a credential word: a letter, a digit or one of
/// `_-.+=~`. A `/` is left out, so a path after an expansion is read by
/// [`is_address_part`].
fn is_credential_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '=' | '~')
}

/// Whether `word`, written after an `@`, a `:` or a `/` that follows an
/// expansion, is a part of an address: a host name, a port or a path word.
/// Those are written in lower case, and a long run of letters and digits
/// mixed in one is a host's only with a dot (`db1.example`); a short run
/// between `-` or `_` (`redis-01`) is an address's. Anything else is a word
/// of the file, glued to the expansion.
fn is_address_part(word: &str) -> bool {
    !word.bytes().any(|b| b.is_ascii_uppercase())
        && (word.contains('.')
            || !word
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(is_long_mix))
}

/// Whether `run`, letters and digits only, mixes the two and is long enough
/// to read as a password rather than a path word (`v1`).
fn is_long_mix(run: &str) -> bool {
    run.len() >= ADDRESS_MIXED_MIN
        && run.bytes().any(|b| b.is_ascii_digit())
        && run.bytes().any(|b| b.is_ascii_alphabetic())
}

/// How long a run of letters and digits after an expansion's `@`, `:` or
/// `/` is before it reads as a password rather than a path word (`v1`).
const ADDRESS_MIXED_MIN: usize = 6;

/// Whether the `@` at `at` in `text` ends a URL's userinfo: a `scheme://`
/// stands before it, and nothing between them ends the userinfo first (a
/// `/`, `?`, `#` or `@`, a space or a quote). What follows that `@` is the
/// URL's host, port and path, by its grammar, and no word of the file.
fn ends_userinfo(text: &str, at: usize) -> bool {
    let before = &text[..at];
    let Some(sep) = before.rfind("://") else {
        return false;
    };
    let scheme = before[..sep]
        .rsplit(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
        .next()
        .unwrap_or_default();
    scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && !before[sep + 3..].contains(|c: char| {
            c.is_whitespace() || matches!(c, '/' | '?' | '#' | '@' | '"' | '\'' | '`')
        })
}

/// Where the span of `text` that redact ends at `end` stops for
/// [`is_expansion`]: past the `}` of an expansion redact cut, then on
/// through the characters a credential word holds, stepping over each
/// closed `$NAME` or `${NAME}` in the run, and over each `@`, `:` or `/`
/// with a word after it up to the last such word that is no
/// [`is_address_part`], stopping at an `@` that [`ends_userinfo`]. So a
/// word written straight after an expansion, or after two, counts, and so
/// does `@MadeUpPassw0rd`, while a URL's `@host`, `:5432` or `/path`, all
/// that follows its userinfo, and a closing quote do not.
fn span_end(text: &str, start: usize, end: usize) -> usize {
    let mut end = end;
    let span = &text[start..end];
    if let Some(open) = span.rfind("${")
        && !span[open..].contains('}')
        && let Some(close) = text[end..].find(['}', '\n'])
        && text[end + close..].starts_with('}')
    {
        end += close + 1;
    }
    loop {
        end = text[end..]
            .find(|c: char| !is_credential_char(c))
            .map_or(text.len(), |i| end + i);
        let mut at = end;
        let mut glued = None;
        while let Some(rest) = text[at..].strip_prefix(['@', ':', '/']) {
            if text[at..].starts_with('@') && ends_userinfo(text, at) {
                break;
            }
            let from = text.len() - rest.len();
            at = rest
                .find(|c: char| !is_credential_char(c))
                .map_or(text.len(), |i| from + i);
            if !is_address_part(&text[from..at]) {
                glued = Some(at);
            }
        }
        if let Some(glued) = glued {
            end = glued;
            continue;
        }
        let Some(after) = text[end..].strip_prefix('$') else {
            return end;
        };
        let (braced, inner) = match after.strip_prefix('{') {
            Some(inner) => (true, inner),
            None => (false, after),
        };
        let len = inner.len() - inner.trim_start_matches(is_variable_char).len();
        if len == 0 || (braced && !inner[len..].starts_with('}')) {
            return end;
        }
        end = text.len() - inner.len() + len + usize::from(braced);
    }
}

/// The spans of `text`, a file the shell sources or one value of it, that
/// look secret and are not read from elsewhere when it runs, in order. A
/// token's prefix inside a word (`NOTE=abc_ghp_...`) counts as redact's gate
/// counts it, though the mask's [`redact::find`] leaves it. Each span is
/// read on to [`span_end`] before [`is_expansion`] sees it.
fn secret_spans(text: &str) -> Vec<(redact::Shape, Range<usize>)> {
    let defaults = expansion_defaults(text).into_iter().flat_map(|d| {
        redact::find(&text[d.clone()])
            .into_iter()
            .map(move |(shape, r)| (shape, d.start + r.start..d.start + r.end))
    });
    let mut spans: Vec<(redact::Shape, Range<usize>)> = redact::find(text)
        .into_iter()
        .chain(defaults)
        .chain(redact::inside_words(text))
        .filter(|(_, r)| !is_expansion(&text[r.start..span_end(text, r.start, r.end)]))
        .collect();
    spans.sort_by_key(|(_, r)| r.start);
    spans
}

/// Whether a `#` before the end of `line` opens a comment: one at the
/// start of a word and outside quotes. A line that starts inside a quote
/// opened above reads wrong here, and then a span counts that might not.
fn is_commented(line: &str) -> bool {
    let mut quote = None;
    let mut word_start = true;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') | (None, '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '#') if word_start => return true,
            _ => {}
        }
        word_start = quote.is_none() && matches!(c, ' ' | '\t' | ';' | '&' | '|' | '(');
    }
    false
}

/// The places in a file the shell sources whose value looks like a secret:
/// the variable whose value holds it, or the line when no variable's does,
/// as in a comment. A variable that [`secrets_in_env`] refuses by its name
/// is left to it, so it is said once; a span outside that variable's value,
/// such as one in a comment after it, still counts here. Each value is read
/// as written and without its quotes, as the command it reaches gets it,
/// since a quote before `--password` hides the flag.
fn secret_values_in_env(text: &str) -> Vec<(String, redact::Shape)> {
    let named = secrets_in_env(text);
    let said = |name: &str| named.iter().any(|n| n == name);
    let set = assignments(text);
    let mut found = Vec::new();
    for (name, value) in &set {
        if said(name) {
            continue;
        }
        let value = unquoted(value);
        if let Some((shape, _)) = secret_spans(&value).into_iter().next() {
            found_at(&mut found, name.clone(), shape);
        }
    }
    for (shape, r) in secret_spans(text) {
        let line_start = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
        let before: Vec<(&str, &str)> = names_set_in(&text[line_start..r.start]).collect();
        // The `NAME=` before the span whose value, as the shell reads it,
        // holds the span, outside a comment. Two words never share a value,
        // so a second `NAME=` that seems to hold it stands inside the first
        // one's value, a copy of another line: the first from the left is
        // the assignment.
        let holder = before.into_iter().find_map(|(name, after)| {
            let value_at = r.start - after.len();
            let written = &text[value_at..];
            let holds = set.iter().any(|(n, v)| {
                n == name && written.starts_with(v.as_str()) && r.end <= value_at + v.len()
            });
            (holds && !is_commented(&text[line_start..value_at])).then_some(name)
        });
        let place = match holder {
            Some(name) if said(name) => continue,
            Some(name) => name.to_owned(),
            None => format!("line {}", text[..r.start].matches('\n').count() + 1),
        };
        found_at(&mut found, place, shape);
    }
    found
}

/// How a committed file is read for the value check.
#[derive(Clone, Copy)]
enum Kind {
    Toml,
    Json,
    Env,
}

/// A JSON or TOML document as the value check reads it: each key with each
/// value it was written with. serde_json keeps the last value of a key
/// written twice, and the file is committed as written, so every one is
/// kept here.
enum Written {
    Object(Vec<(String, Written)>),
    Array(Vec<Written>),
    String(String),
    Other,
}

impl<'de> Deserialize<'de> for Written {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Written, D::Error> {
        d.deserialize_any(WrittenVisitor)
    }
}

struct WrittenVisitor;

impl<'de> serde::de::Visitor<'de> for WrittenVisitor {
    type Value = Written;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON or TOML value")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Written, E> {
        Ok(Written::Other)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Written, E> {
        Ok(Written::Other)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Written, E> {
        Ok(Written::Other)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Written, E> {
        Ok(Written::Other)
    }

    fn visit_unit<E>(self) -> Result<Written, E> {
        Ok(Written::Other)
    }

    fn visit_str<E>(self, s: &str) -> Result<Written, E> {
        Ok(Written::String(s.to_owned()))
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Written, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Written::Array(items))
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Written, A::Error> {
        let mut fields = Vec::new();
        while let Some(field) = map.next_entry()? {
            fields.push(field);
        }
        Ok(Written::Object(fields))
    }
}

/// The problems of the values in `text`, the file `file` of the settings
/// repository, that look like a secret. TOML that does not parse has none
/// here: its own reader says why, masked ([`parse_error`]); TOML that parses
/// but cannot be walked is a problem here, so the check never skips it.
/// JSON that does not parse is a problem here, as industry's own
/// `models.json` has no other reader without a `[gateway]`.
fn secret_values(file: &str, text: &str, kind: Kind) -> Vec<String> {
    let mut found = Vec::new();
    let tree = match kind {
        Kind::Toml => match text.parse::<toml::Table>() {
            Ok(table) => match serde_json::to_value(table)
                .map_err(|e| e.to_string())
                .and_then(|v| Written::deserialize(&v).map_err(|e| e.to_string()))
            {
                Ok(tree) => Some(tree),
                Err(e) => return vec![parse_error(file, e)],
            },
            Err(_) => None,
        },
        Kind::Json => match serde_json::from_str::<Written>(text) {
            Ok(tree) => Some(tree),
            Err(e) => return vec![parse_error(file, e)],
        },
        Kind::Env => {
            found = secret_values_in_env(text);
            None
        }
    };
    // Each key and string of the tree, by the path [`credentials`] names it
    // with: a JSON file's in its order, a TOML file's by key. A key that
    // looks secret is named by where it stands, and is masked in the paths
    // under it, so the problem never holds it. A key written twice is read
    // at each value.
    let mut stack: Vec<(String, &Written)> = tree.iter().map(|v| (String::new(), v)).collect();
    while let Some((path, v)) = stack.pop() {
        let mut under = Vec::new();
        match v {
            Written::Object(fields) => {
                for (key, value) in fields {
                    let shape = redact::holds_secret(key);
                    let key = match shape {
                        Some(_) => redact::mask(key),
                        None => key.clone(),
                    };
                    let at = if path.is_empty() {
                        key
                    } else {
                        format!("{path}.{key}")
                    };
                    if let Some(shape) = shape {
                        let place = if path.is_empty() {
                            "a key at the top".to_owned()
                        } else {
                            format!("a key in {path}")
                        };
                        found_at(&mut found, place, shape);
                    }
                    under.push((at, value));
                }
            }
            Written::Array(items) => {
                under.extend(
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, item)| (format!("{path}[{i}]"), item)),
                );
            }
            Written::String(s) => {
                if let Some(shape) = redact::holds_secret(s) {
                    found_at(&mut found, path, shape);
                }
            }
            Written::Other => {}
        }
        stack.extend(under.into_iter().rev());
    }
    found
        .into_iter()
        .map(|(place, shape)| secret_value(file, &place, shape))
        .collect()
}

/// A parser's error about `file`, with what looks secret in it hidden: the
/// error quotes the line it stopped at. Only the error is masked, so the
/// file is named by its whole path even where a folder's name looks
/// secret. Every reader of a settings file says its parser's error
/// through this or [`masked`].
fn parse_error(file: &str, e: impl std::fmt::Display) -> String {
    format!("{file}: {}", masked(e))
}

/// A parser's error with what looks secret in it hidden, for a caller that
/// names the file itself.
fn masked(e: impl std::fmt::Display) -> String {
    redact::mask(&e.to_string())
}

/// The factories of the tree under `root`, by name and directory, in name
/// order, and what refuses the rest: the one reading of `factories/` that
/// [`load_each`] and [`rewrite`] share. An entry is a factory when it is a
/// directory (a link to one counts), its name is a project name and the
/// name is none of industry's own. A tree without `factories/` has none.
fn factory_dirs(root: &Path) -> (Vec<(String, PathBuf)>, Vec<String>) {
    let mut problems = Vec::new();
    let entries = match std::fs::read_dir(root.join("factories")) {
        Ok(e) => e.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    };
    let entries = entries.unwrap_or_else(|e| {
        problems.push(format!("factories: {e}"));
        Vec::new()
    });
    let mut named: Vec<(Result<String, String>, PathBuf)> = entries
        .iter()
        .map(|e| {
            let name = e.file_name();
            let lossy = name.to_string_lossy().into_owned();
            (name.into_string().map_err(|_| lossy), e.path())
        })
        .collect();
    named.sort();
    let mut dirs = Vec::new();
    for (name, path) in named {
        let shown = match &name {
            Ok(n) | Err(n) => n.clone(),
        };
        let at = format!("factories/{shown}");
        if !path.is_dir() {
            problems.push(format!("{at}: not a directory"));
            continue;
        }
        let name = match name {
            Ok(n) if is_name(&n) => n,
            _ => {
                problems.push(format!(
                    "{at}: not a project name (lowercase letters, digits and -)"
                ));
                continue;
            }
        };
        if let Some(why) = reserved_factory_name(&name) {
            problems.push(format!("{at}: {why}"));
            continue;
        }
        dirs.push((name, path));
    }
    (dirs, problems)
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
    // A value that looks secret stops the load before any check that would
    // print a value.
    let mut secrets = secret_values("industry.toml", &text, Kind::Toml);
    if let Ok(models) = std::fs::read_to_string(root.join(MODELS)) {
        secrets.extend(secret_values(MODELS, &models, Kind::Json));
    }
    if !secrets.is_empty() {
        return Err(Problems(secrets));
    }
    // 2.0's names for Obeya's settings stop the load before anything is
    // read, each with what to write in its place (#2263): none of them is
    // read, not even as a fallback. The factories are read for their own
    // sentences first, so one run names every 2.0 Obeya line of the tree
    // and an operator takes them all out before running the check again
    // (#2443). Only their sentences are taken from a factory: the rest of
    // its files are checked once industry.toml loads.
    let mut retired = view::annex::retired("industry.toml", &text, true);
    if !retired.is_empty() {
        let (dirs, _) = factory_dirs(root);
        for (name, dir) in dirs {
            if let Ok(raw) = std::fs::read_to_string(dir.join("factory.toml")) {
                retired.extend(view::annex::retired(
                    &format!("factories/{name}/factory.toml"),
                    &raw,
                    false,
                ));
            }
        }
        return Err(Problems(retired));
    }
    let file: IndustryFile = match toml::from_str(&text) {
        Ok(f) => f,
        Err(e) => return Err(Problems(vec![parse_error("industry.toml", e)])),
    };
    let ignored = ignored_notes("industry.toml", &text, &INDUSTRY_IGNORED);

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
                    } else if is_renamed(&repo) {
                        problems.push(format!(
                            "industry.toml: backend release_repo {repo:?} is tehas's old name; \
                             it is {RELEASE_REPO_DEFAULT:?} now"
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
            if let Some(p) = b.project.as_deref()
                && !is_name(p)
            {
                problems.push(format!(
                    "industry.toml: backend project {p:?} is not a name (lowercase letters, digits and -)"
                ));
            }
            source.map(|source| Backend::Incus {
                user: b.user,
                image,
                source,
                project: b.project,
            })
        }
    };

    let mut pools = BTreeMap::new();
    let mut servers = BTreeMap::new();
    if file.pool.len() > 1 {
        for (name, _) in file.pool.iter().filter(|(_, p)| p.ceiling.is_none()) {
            problems.push(format!(
                "industry.toml: pool {name}: no ceiling; with more than one pool each names its own, since the machine's CPUs are the default of one"
            ));
        }
    }
    for (name, p) in file.pool {
        if !is_name(&name) {
            problems.push(format!("industry.toml: pool {name:?} is not a name"));
        }
        if p.ceiling == Some(0) {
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

    let mut notes = ignored;
    let workshop_file = file.workshop;
    let (adapter, carried) = carried_adapter("industry.toml", file.adapter, file.github_carried);
    notes.extend(carried);
    let github = adapter.map(|g| {
        if g.app_id == 0 {
            problems.push("industry.toml: [adapter] app_id 0 is not an ID".to_owned());
        }
        AdapterApp { app_id: g.app_id }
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
    let (dirs, dir_problems) = factory_dirs(root);
    problems.extend(dir_problems);
    for (name, path) in dirs {
        let at = format!("factories/{name}");
        // A factory's machine is the Incus container of its name, so a
        // factory under that name would be taken for the workshop's.
        if workshop_file.is_some() && name == WORKSHOP_CONTAINER {
            problems.push(format!(
                "{at}: {name} is the workshop's container; pick another project name"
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
            plugins: file
                .plugins
                .iter()
                .filter(|p| p.factories.contains(&name))
                .count(),
        };
        match factory(&name, &at, &path, &given) {
            Ok((f, ignored)) => {
                notes.extend(ignored);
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

    adapter_pins_shared(&factories, &mut problems);
    if github.is_none()
        && (!factories.is_empty() || workshop_file.is_some() || file.millwright.is_some())
    {
        // Not a refusal: 1.0 loaded such settings, so 2.0 does too. A host
        // without an app waits for the pull request that
        // adds `[adapter]`, and each command that acts as the app asks for
        // it by [`app_id`].
        notes.push(NO_ADAPTER_NOTE.to_owned());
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
    let (registry, unregistered) = view::annex::Registry::of(&file.annex);
    problems.extend(unregistered);
    // A registered annex's container and view site are names on the host the
    // factories' are on, a refused factory's too. A built-in annex's are
    // refused where the factories are read.
    for name in factories.keys().chain(refused.keys()) {
        if let Some(a) = registry.holds(name) {
            problems.push(format!(
                "factories/{name}: {name}.<domain> is annex {}'s name; pick another project name",
                a.name
            ));
        }
        let site = format!("{name}{HOST_LABEL}");
        if registry.spec(&site).is_some() {
            problems.push(format!(
                "industry.toml: annex {site:?} is named as factory {name}'s host site; pick another"
            ));
        }
    }
    let (annexes, obeya) = annex_registry(
        &registry,
        file.annex,
        root,
        gateway.as_ref(),
        workshop_given,
        &mut problems,
    );
    // An annex only on someone's list, with no entry, is a typo rather
    // than a plant: refused, fail closed (epic #2155 item 2).
    for name in workshop
        .iter()
        .flat_map(|w| w.annexes.iter())
        .chain(factories.values().flat_map(|f| f.annexes.iter().flatten()))
    {
        if !annexes.contains_key(name.as_str()) {
            problems.push(format!(
                "industry.toml: annex {name:?} is listed for factories with no [annex.{name}] to register it"
            ));
        }
    }
    // Obeya uses millwright's gateway key, as the workshop does.
    if let (Some(o), Some(m)) = (&obeya, &millwright)
        && o.pool != m.pool
    {
        problems.push(format!(
            "industry.toml: annex {:?} pool {:?} is not millwright's pool {:?}; they share millwright's gateway key",
            view::annex::NAME,
            o.pool,
            m.pool
        ));
    }
    // Cookies go by host, whatever the port: on the landing site's host, a
    // or a dashboard's, Obeya's would mix with theirs, and Obeya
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
            .find(|other| origin_host(other) == host);
        if let Some(other) = taken {
            problems.push(format!(
                "industry.toml: annex {:?} url {:?} is on the host of {other:?}; Obeya needs a host of its own",
                view::annex::NAME,
                o.url
            ));
        }
    }
    problems.extend(shared_annex_hosts(
        &registry,
        &annexes,
        workshop.as_ref().and_then(|w| w.url.as_deref()),
        file.front.as_ref().map(|f| f.domain.as_str()),
    ));
    let archive = file.archive.and_then(|a| archive(a, &mut problems));
    let disk = disk(file.disk.unwrap_or_default(), &mut problems);
    let sandbox = match file.sandbox {
        Some(b) => Some(sandbox(b, &mut problems)),
        None => {
            for (name, f) in &factories {
                if f.sandbox == Some(true) {
                    problems.push(format!(
                        "factories/{name}: sandbox is on for {name}, and industry.toml has no [sandbox]"
                    ));
                }
            }
            None
        }
    };
    let warehouse = file
        .warehouse
        .and_then(|w| warehouse(w, archive.is_some(), &mut problems));
    let fleet = file
        .fleet
        .and_then(|f| fleet(f, &factories, &refused, &mut problems));

    if let Some(g) = &gateway {
        let obeya_model = format!("annex {:?} model", view::annex::NAME);
        let mut uses: Vec<(&str, &str, &str)> = Vec::new();
        if let Some(w) = &workshop {
            uses.push(("workshop model", &w.pool, &w.model));
        }
        if let Some(m) = &millwright {
            uses.push(("millwright model", &m.pool, &m.model));
        }
        if let Some(o) = &obeya {
            uses.push((&obeya_model, &o.pool, &o.model));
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
        warehouse.as_ref(),
        &factories,
    ));
    let developers = developers(file.developers, &pools, &factories, &refused, &mut problems);
    problems.extend(
        secret_clashes(&secret_owners(&factories, &developers))
            .into_iter()
            .map(|c| format!("industry's secrets: {c}")),
    );
    let skills = skill_repos(file.skills, &mut problems);
    plugin_list(
        &file.plugins,
        // A refused factory's refusal says why; its name is still one.
        |f| factories.contains_key(f) || refused.contains_key(f),
        &mut problems,
    );
    notes.extend(renamed_notes(backend.as_ref(), &factories, &skills));

    match backend {
        Some(backend) if problems.is_empty() => Ok(Settings {
            backend,
            pools,
            sizes: file.size,
            factories,
            gateway,
            millwright,
            workshop,
            obeya,
            annexes,
            registry,
            archive,
            warehouse,
            fleet,
            developers,
            skills,
            plugins: file
                .plugins
                .iter()
                .map(|p| Plugin {
                    name: p.name.clone(),
                    repo: p.repo.clone(),
                    commit: p.commit.clone(),
                    ceiling: p.ceiling.clone(),
                    version: p.version.clone(),
                    grants: p.grants.clone(),
                    factories: p.factories.clone(),
                })
                .collect(),
            disk,
            sandbox,
            front: file.front.map(|f| FrontSection {
                domain: f.domain,
                // Checked by front_problems: this arm builds with no problems.
                listen: f.listen.parse().expect("checked above"),
            }),
            github,
            models,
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

/// Whether `repo` is tehas's old repository name, in any case, as GitHub
/// reads it.
fn is_renamed(repo: &str) -> bool {
    repo.eq_ignore_ascii_case(RELEASE_REPO_RENAMED)
}

/// Whether a backend's `platform` is a clone of tehas's old repository
/// name: `git@github.com:<old>.git` or `https://github.com/<old>`.
fn platform_is_renamed(platform: &str) -> bool {
    let p = platform.trim_end_matches('/');
    let p = p.strip_suffix(".git").unwrap_or(p).to_ascii_lowercase();
    p.strip_suffix(RELEASE_REPO_RENAMED)
        .is_some_and(|rest| rest.ends_with(['/', ':']))
}

/// A note for each setting but `[backend] release_repo` that still names
/// tehas's old repository. Not a refusal, so a 1.0.x configuration still
/// loads; the note asks for the change, since GitHub's redirect ends once
/// the old name is used again.
fn renamed_notes(
    backend: Option<&Backend>,
    factories: &BTreeMap<String, Factory>,
    skills: &[SkillRepo],
) -> Vec<String> {
    let mut named: Vec<(String, &str)> = Vec::new();
    if let Some(Backend::Incus {
        source: Source::Checkout { platform },
        ..
    }) = backend
        && platform_is_renamed(platform)
    {
        named.push(("industry.toml: backend platform".to_owned(), platform));
    }
    let repos = factories
        .iter()
        .map(|(name, f)| {
            (
                format!("factories/{name}/instance.env: TEHAS_REPO"),
                f.repo.as_str(),
            )
        })
        .chain(
            skills
                .iter()
                .map(|s| ("industry.toml: skills repo".to_owned(), s.repo.as_str())),
        );
    named.extend(repos.filter(|(_, repo)| is_renamed(repo)));
    named
        .into_iter()
        .map(|(at, value)| {
            format!(
                "{at} {value:?} names tehas's old repository; it is {RELEASE_REPO_DEFAULT:?} \
                 now, and github.com redirects the old name only until it is used again"
            )
        })
        .collect()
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
pub(crate) fn skills_ref_problem(r: &str) -> Option<String> {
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
            problems.push(format!("{at}: repo is not owner/name"));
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

/// What is wrong with the plugins of `[[plugin]]`, each said with its
/// entry's place in the file and the key, never a value (spec
/// `2026-12-07-plugin-page.md`, "The available list"). The load reads only
/// the file: what the manifest at the pin asks is the check's before a
/// push, not the load's.
fn plugin_list(files: &[PluginFile], known: impl Fn(&str) -> bool, problems: &mut Vec<String>) {
    for (i, f) in files.iter().enumerate() {
        let at = format!("industry.toml: [[plugin]] entry {}", i + 1);
        if !is_plugin_name(&f.name) {
            problems.push(format!(
                "{at}: name is not a plugin name: a lower-case letter, then up to 11 lower-case letters or digits"
            ));
        } else if PLUGIN_SECRET_WORDS.contains(&f.name.as_str()) {
            problems.push(format!(
                "{at}: name is one of the words tehas-industry reads as a credential in a setting's name, so the factory would refuse the plugin's grants line; choose another name"
            ));
        } else if files[..i].iter().any(|g| g.name == f.name) {
            problems.push(format!(
                "{at}: name is an earlier entry's too; list each plugin once"
            ));
        }
        if !is_plugin_repo(&f.repo) {
            problems.push(format!(
                "{at}: repo is not an https:// address with no user, password, query or fragment"
            ));
        } else if !is_whole_path(&f.repo) {
            problems.push(format!(
                "{at}: repo has an empty, `.` or `..` part, so it may lead elsewhere than it reads; write the address without it"
            ));
        }
        if !is_commit(&f.commit) {
            problems.push(format!(
                "{at}: commit is not a full commit, 40 lower-case hex digits; a plugin is pinned to a commit, never a tag"
            ));
        }
        if !f.ceiling.is_empty() && !is_words(&f.ceiling) {
            problems.push(format!(
                "{at}: ceiling is not grant words separated by single spaces, each once, or empty for a plugin that asks for nothing"
            ));
        }
        if f.version.as_deref().is_some_and(|v| !is_plugin_version(v)) {
            problems.push(format!(
                "{at}: version is not a version: three numbers with dots between them, such as 1.2.3, and a pre-release part if any; write no v"
            ));
        }
        match f.grants.as_deref() {
            Some(g) if !is_grants(g) => problems.push(format!(
                "{at}: grants is not grant words separated by single spaces, each once, with at most one model: number, of 1 to 9 digits and no leading zero"
            )),
            // A malformed ceiling has its own problem above.
            Some(g)
                if !g.is_empty()
                    && (f.ceiling.is_empty() || is_words(&f.ceiling))
                    && !is_within(g, &f.ceiling) =>
            {
                problems.push(format!("{at}: grants asks more than the ceiling allows"));
            }
            None if !f.factories.is_empty() => problems.push(format!(
                "{at}: factories names a factory and the entry has no grants; write the words a person agreed to, or grants = \"\" where the plugin asks for none"
            )),
            _ => {}
        }
        for (n, name) in f.factories.iter().enumerate() {
            if f.factories[..n].contains(name) {
                problems.push(format!(
                    "{at}: factories entry {} is an earlier one's too; name each factory once",
                    n + 1
                ));
            } else if !known(name) {
                problems.push(format!(
                    "{at}: factories entry {} is not a factory of factories/",
                    n + 1
                ));
            }
        }
    }
}

/// One plugin industry offers, `[[plugin]]` as the load checked it (spec
/// `2026-12-07-plugin-page.md`, "The available list"): the plugin's name,
/// its repository, the commit it is pinned to, and its ceiling, the grant
/// words it may never be given more of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    /// A lower-case letter, then up to 11 lower-case letters or digits.
    pub name: String,
    /// `https://`, a host, and no user, password, query or fragment.
    pub repo: String,
    /// The full commit, 40 lower-case hex digits: a plugin is pinned to a
    /// commit, never a tag.
    pub commit: String,
    /// Grant words parted by single spaces, none twice. Empty for a plugin
    /// that asks for nothing: then it can be granted nothing.
    pub ceiling: String,
    /// The version `commit` was when a person said yes, with no `v`. None
    /// for a plugin pinned by commit alone.
    pub version: Option<String>,
    /// What a person agreed to for `commit`: grant words as in `ceiling`,
    /// none over it, and empty for a plugin that asks for none. None while
    /// nobody has.
    pub grants: Option<String>,
    /// The factories the plugin is on for, each by name; none by default.
    pub factories: Vec<String>,
}

/// What one factory's plugins do: which plugins the factory turns on, and
/// the grant words and the origins in force at each plugin's pin. The push
/// takes it from the `[[plugin]]` entries ([`Settings::plugin_state`]):
/// the settings hold a person's yes (#3232).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginState {
    /// The plugins the factory turns on, by name.
    pub on: std::collections::BTreeSet<String>,
    /// The words granted at each plugin's pin, by name. A plugin nobody
    /// granted anything has no entry.
    pub grants: std::collections::BTreeMap<String, Vec<String>>,
    /// The origins named for each plugin at its pin, by name. A plugin with
    /// none has no entry, and its line is
    /// not written: the factory's own rule holds (plugin spec v2, 5.1).
    pub origins: std::collections::BTreeMap<String, Vec<String>>,
}

/// Whether `name`, set in a factory's `instance.env`, is one of the plugin
/// lines that are not a factory's to set, as industry's list says what is on
/// (spec `2026-12-07-plugin-page.md`, "What each factory runs"):
/// `TEHAS_PLUGINS`, `TEHAS_PLUGINS_OFF`, `TEHAS_PLUGIN_GRANTS_<NAME>` and
/// `TEHAS_PLUGIN_ORIGINS_<NAME>`, as tehas's settings rules name them. The
/// push writes all but the second (`Settings::plugin_lines`); one by hand
/// has no person's yes in the settings, so it is refused.
fn is_plugin_line(name: &str) -> bool {
    ["TEHAS_PLUGINS", "TEHAS_PLUGINS_OFF"].contains(&name)
        || ["TEHAS_PLUGIN_GRANTS_", "TEHAS_PLUGIN_ORIGINS_"]
            .iter()
            .any(|p| name.strip_prefix(p).is_some_and(|n| !n.is_empty()))
}

/// The names of [`is_plugin_line`] that `text`, a factory's `instance.env`,
/// holds, each once: those the shell's reader finds set (#2029), and those
/// that stand anywhere in the text in a plain spelling, as the adapter's
/// names are looked for. A line that is a comment may name them.
fn plugin_lines_in(text: &str) -> BTreeSet<String> {
    let set: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    let plain = view::plain_text(&set.join("\n"));
    let named = plain.match_indices("TEHAS_PLUGIN").map(|(at, _)| {
        plain[at..]
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default()
            .to_owned()
    });
    let set = env_assignments(text).into_iter().map(|(name, _)| name);
    named
        .chain(set)
        .filter(|name| is_plugin_line(name))
        .collect()
}

/// Whether `s` is a plugin's name by the manifest's rule: a lower-case
/// letter, then up to 11 lower-case letters or digits
/// (`vendor/tehas/api/plugin-manifest.schema.json`).
fn is_plugin_name(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=12).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// The words a plugin may not be named after, the twelve the factory's
/// `plugins` rule refuses at its load: the factory takes each for a secret
/// in a setting's name, and a plugin's name is one part of its grants
/// setting's name, which the push writes. This is the factory's list, not
/// [`SECRET_WORDS`], which is industry's own uppercase one. Held here in
/// words as [`plugins_max_value`] holds the `count` rule: the vendored
/// kit's `plugins` row names the rule and gives its reason, and carries no
/// word list (#1760, the factory's own list at tehas-app/tehas-factory
/// f786af8f).
const PLUGIN_SECRET_WORDS: [&str; 12] = [
    "key",
    "keys",
    "token",
    "tokens",
    "secret",
    "secrets",
    "private",
    "privates",
    "password",
    "passwords",
    "passwd",
    "passwds",
];

/// Whether `s` is a plugin's repository as the factory's `plugins` rule
/// takes the address of an entry: `https://`, a host of letters, digits,
/// `.` and `-` with an optional numeric port, then a path of letters,
/// digits and `._~/-` and nothing else. No user, password, query or
/// fragment. Held here in words as [`plugins_max_value`] holds the `count`
/// rule: the vendored kit's `plugins` row names the rule and gives its
/// reason, and carries no address shape (#1760, the factory's `is_url` at
/// tehas-app/tehas-factory f786af8f).
fn is_plugin_repo(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (name, port) = host.split_once(':').unwrap_or((host, ""));
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && port.bytes().all(|b| b.is_ascii_digit())
        && (port.is_empty() == !host.contains(':'))
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._~/-".contains(&b))
}

/// Whether the path of `s`, a plugin's address, has a part and none that is
/// empty, `.` or `..`. git folds `.` and `..` away before it asks, so a
/// person would read another address than the one asked, and an empty part is
/// a second spelling of one. One slash at the end changes nothing, and
/// the factory takes it too.
fn is_whole_path(s: &str) -> bool {
    s.strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .map(|(_, path)| path.strip_suffix('/').unwrap_or(path))
        .is_some_and(|path| path.split('/').all(|p| !matches!(p, "" | "." | "..")))
}

/// Whether `s` is grant words parted by single spaces, one at the least and
/// none twice, as a ceiling has them. Which words the manifest at the pin asks is not the
/// load's to know, since the load fetches nothing.
fn is_words(s: &str) -> bool {
    let words: Vec<&str> = s.split(' ').collect();
    !s.is_empty()
        && words.iter().all(|w| is_grant_word(w))
        && words
            .iter()
            .enumerate()
            .all(|(i, w)| !words[..i].contains(w))
}

/// The number of a `model:<number>` word, as text; None for any other word.
fn model_number(w: &str) -> Option<&str> {
    w.strip_prefix("model:")
        .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

/// Whether `s` is grants as written: empty, for a plugin that asks for none,
/// or words as a ceiling has them, with at most one `model:<number>` and its
/// number as tehas writes one, 1 to 9 digits with no leading zero
/// (`vendor/tehas/api/plugin.schema.json`).
fn is_grants(s: &str) -> bool {
    let mut numbers = s.split(' ').filter_map(model_number);
    let number = numbers.next().is_none_or(|n| {
        n.len() <= 9 && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
    });
    s.is_empty() || is_words(s) && number && numbers.next().is_none()
}

/// Whether every word of `grants` is one of `ceiling`'s, or `model:` with a
/// number no larger than the ceiling's. No other word's number is compared:
/// a clock's says when, not how much.
fn is_within(grants: &str, ceiling: &str) -> bool {
    let model = |w: &str| model_number(w)?.parse::<u64>().ok();
    grants.split(' ').all(|g| {
        ceiling
            .split(' ')
            .any(|c| g == c || model(g).zip(model(c)).is_some_and(|(g, c)| g <= c))
    })
}

/// Whether `s` is a plugin's version as a person writes it: three numbers
/// parted by dots, none with a leading zero, then a pre-release part if any,
/// `-` and words of letters, digits and `-` parted by dots. The tag is `v`
/// and this.
fn is_plugin_version(s: &str) -> bool {
    let (core, pre) = s.split_once('-').map_or((s, None), |(c, p)| (c, Some(p)));
    let number = |n: &str| {
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && (n == "0" || !n.starts_with('0'))
    };
    let word = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    core.split('.').count() == 3
        && core.split('.').all(number)
        && pre.is_none_or(|p| p.split('.').all(word))
}

/// Whether `w` has a grant word's shape, as `tehas plugin review` prints
/// one: a lower-case letter, then lower-case letters, digits and `:`, `.`,
/// `,`, `@` or `-` (`view`, `model:2000000`, `hook:after:change.offered`,
/// `clock:mon-fri@06:00,07:30`). The words go into a sourced
/// `instance.env`, so no quote, `$`, `;` or other character the shell reads
/// may pass. Whether the word is one tehas knows is the review's to say.
fn is_grant_word(w: &str) -> bool {
    w.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && w.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b":.,@-".contains(&b))
}

/// The bound `TEHAS_PLUGINS_MAX` gives, read as tehas's load reads it: the
/// rule `count` takes digits and nothing else, no padding and no leading
/// zero, at most nine (tehas-factory#4436), and a value that does not parse
/// falls back to the row's default of 42. The reasons are the factory's
/// own, so `settings check` says of the setting what the factory's load
/// would say; the push path still asks the factory's console about the
/// value itself.
fn plugins_max_value(given: &str) -> Result<usize, String> {
    // tehas's load parses the value and falls back to the default, so an
    // empty line behaves as if the setting were not there.
    if given.is_empty() {
        return Ok(42);
    }
    if !given.bytes().all(|b| b.is_ascii_digit()) || given.starts_with('0') {
        return Err("expected a positive whole number".to_owned());
    }
    if given.len() > 9 {
        return Err("expected at most 9 digits".to_owned());
    }
    given
        .parse()
        .map_err(|_| "expected a positive whole number".to_owned())
}

/// Whether `s` is one word of the shape the shell takes inside a quoted
/// value: printable, with no space, quote, backtick, `$` or backslash.
/// The words of a plugin line go into a sourced `instance.env`, and
/// tehas refuses each of those characters in its own checks
/// (`vendor/tehas/api/settings-rules.json`, the token reason).
fn is_env_word(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"`$\\".contains(&b))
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

/// What industry.toml gives each factory it reads.
struct Given<'a> {
    pools: &'a BTreeMap<String, Pool>,
    sizes: &'a BTreeMap<String, Size>,
    alerts: Alerts,
    /// Industry's `[models]`.
    models: &'a RoleModels,
    /// Industry's `models.json`, read, when it could be.
    catalog: Option<&'a Models>,
    /// Industry's `[adapter]`.
    github: Option<AdapterApp>,
    /// How many plugins are on for the factory: its
    /// `TEHAS_PLUGINS_MAX` bounds what its push may carry.
    plugins: usize,
}

/// Factory `name`'s settings, with the notes of the keys its factory.toml
/// holds that 2.0 ignores.
fn factory(
    name: &str,
    at: &str,
    path: &Path,
    given: &Given<'_>,
) -> Result<(Factory, Vec<String>), Vec<String>> {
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

    // A value that looks secret stops the factory before any check that
    // would print a value.
    let committed = [
        ("factory.toml", Kind::Toml),
        ("instance.env", Kind::Env),
        ("millwright.env", Kind::Env),
        (MODELS, Kind::Json),
        ("settings.json", Kind::Json),
    ];
    for (f, kind) in committed {
        if present.iter().any(|p| p == f)
            && let Ok(t) = read(f)
        {
            problems.extend(secret_values(&format!("{at}/{f}"), &t, kind));
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }

    let env = text("instance.env", &mut problems);
    if let Some(env) = &env {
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
        for name in plugin_lines_in(env) {
            problems.push(format!(
                "{at}/instance.env: {name} is not a factory's to set: industry.toml's [[plugin]] entries say what is on; take it out"
            ));
        }
        // What is on is industry's to say, how much the factory's: tehas
        // loads `TEHAS_PLUGINS` only up to its own `TEHAS_PLUGINS_MAX`,
        // so the check refuses more before anything is pushed
        // and the cap comes as no surprise at the factory's load (spec
        // `2026-12-07-plugin-page.md`, "What each factory runs"). The
        // setting's shape is the factory's rule `count` as tehas's load
        // checks it (tehas-factory#4436), and its default the row's own
        // 42; a value the factory's load would refuse is refused here
        // too, so a push never starts a factory that cannot load.
        let bound = match env_value(env, "TEHAS_PLUGINS_MAX").as_deref() {
            None => Some((42, ", its default")),
            Some(given) => match plugins_max_value(given) {
                Ok(n) => Some((n, "")),
                Err(why) => {
                    problems.push(format!("{at}/instance.env: TEHAS_PLUGINS_MAX: {why}"));
                    None
                }
            },
        };
        if let Some((max, said)) = bound
            && given.plugins > max
        {
            problems.push(format!(
                "{at}/instance.env: industry.toml turns {} plugins on here, more than this factory's TEHAS_PLUGINS_MAX={max}{said}; take the factory out of some entries' factories or raise the setting",
                given.plugins
            ));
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
            Err(e) => problems.push(parse_error(&format!("{at}/{MODELS}"), e)),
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
            Err(e) => problems.push(parse_error(&format!("{at}/settings.json"), e)),
        }
    }

    let Some(raw) = text("factory.toml", &mut problems) else {
        return Err(problems);
    };
    // As industry.toml's: 2.0's Obeya switch is refused, never read (#2263).
    let retired = view::annex::retired(&format!("{at}/factory.toml"), &raw, false);
    if !retired.is_empty() {
        problems.extend(retired);
        return Err(problems);
    }
    let file: Option<FactoryFile> = toml::from_str(&raw)
        .map_err(|e| problems.push(parse_error(&format!("{at}/factory.toml"), e)))
        .ok();
    let Some(file) = file else {
        return Err(problems);
    };
    let mut ignored = ignored_notes(&format!("{at}/factory.toml"), &raw, &FACTORY_IGNORED);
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
    let (size_name, limits) = match (&file.size, file.cycles) {
        (Some(_), Some(_)) => {
            problems.push(format!(
                "{at}/factory.toml: size and cycles both: name one, a size of industry.toml or the factory's own cycles"
            ));
            (String::new(), None)
        }
        (None, None) => {
            problems.push(format!(
                "{at}/factory.toml: no size and no cycles: name one, a size of industry.toml or the factory's own cycles"
            ));
            (String::new(), None)
        }
        (Some(name), None) => {
            if file.cycle_memory.is_some() {
                problems.push(format!(
                    "{at}/factory.toml: cycle_memory goes with cycles, not with a size"
                ));
            }
            match sizes.get(name) {
                None => {
                    problems.push(format!(
                        "{at}/factory.toml: size {name:?} is not in industry.toml"
                    ));
                    (name.clone(), None)
                }
                Some(size) => (name.clone(), Some(*size)),
            }
        }
        (None, Some(cycles)) => {
            let gib = file.cycle_memory.unwrap_or(CYCLE_MEMORY_DEFAULT);
            match cycles_size(cycles, gib) {
                Ok(size) => (format!("{cycles} cycles of {gib} GiB"), Some(size)),
                Err(why) => {
                    problems.push(format!("{at}/factory.toml: {why}"));
                    (String::new(), None)
                }
            }
        }
    };
    for why in view::apps_in_env(env.as_deref().unwrap_or("")) {
        problems.push(format!("{at}/instance.env: {why}"));
    }
    for why in view::own_refused(env.as_deref().unwrap_or("")) {
        problems.push(format!("{at}/instance.env: {why}"));
    }
    if let Some(size) = &limits {
        let env = env.as_deref().unwrap_or("");
        for why in concurrency_in_env(env, size.concurrency) {
            problems.push(format!("{at}/instance.env: {why}"));
        }
        if file.cycles.is_some() {
            for why in slice_containers_in_env(env) {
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
    let own = file.workshop;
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
        // the loop, millwright and the workshop, so every load
        // needs one, not only factory create. Its shape is the factory's.
        if env_value(env, "TEHAS_REPO").is_none_or(|r| r.is_empty()) {
            problems.push(format!("{at}/instance.env: TEHAS_REPO is not set"));
        }
    }
    let env = env.unwrap_or_default();
    let repo = env_value(&env, "TEHAS_REPO").unwrap_or_default();
    let domain = env_value(&env, "TEHAS_DOMAIN").filter(|d| !d.is_empty());
    let (app_file, carried) = carried_adapter(
        &format!("{at}/factory.toml"),
        file.adapter,
        file.github_carried,
    );
    ignored.extend(carried);
    let app = app_file.map(|g| FactoryAdapter {
        app_id: g.app_id,
        slug: g.slug,
    });
    if let Some(g) = &app {
        let id = g.app_id;
        if id == 0 {
            problems.push(format!(
                "{at}/factory.toml: [adapter] app_id 0 is not an ID"
            ));
        } else if given.github.is_some_and(|i| i.app_id == id) {
            problems.push(format!(
                "{at}/factory.toml: [adapter] app_id {id} is industry's own app; take [adapter] out to act as it"
            ));
        }
        if !is_app_slug(&g.slug) {
            problems.push(format!(
                "{at}/factory.toml: [adapter] slug {:?} is not an app's slug: the name in https://github.com/apps/<slug>",
                g.slug
            ));
        }
    }
    let om_outbox = file.om.map(|o| o.outbox);
    if let Some(o) = om_outbox.as_ref().filter(|o| !o.is_absolute()) {
        problems.push(format!(
            "{at}/factory.toml: om outbox {:?} is not an absolute path",
            o
        ));
    }
    let adapter_spki = adapter_pins(at, file.adapter_spki, &mut problems);
    for (key, path) in [
        ("adapter_client_cert", &file.adapter_client_cert),
        ("adapter_client_key", &file.adapter_client_key),
    ] {
        if let Some(p) = path.as_ref().filter(|p| !p.is_absolute()) {
            problems.push(format!(
                "{at}/factory.toml: {key} {:?} is not an absolute path",
                p
            ));
        }
    }
    let adapter_origins = adapter_origins(at, file.adapter_origins, &mut problems);
    if !problems.is_empty() {
        return Err(problems);
    }
    let factory = Factory {
        name: name.to_owned(),
        dir: path.to_path_buf(),
        tag: file.tag,
        pool: file.pool,
        size: size_name,
        limits: limits.unwrap_or(Size {
            cpus: 0,
            memory_gib: 0,
            concurrency: 0,
        }),
        cycles: file.cycles,
        priority: prio,
        wip: file.wip,
        public: file.public.unwrap_or(false),
        machine: file.machine,
        budget,
        tickets,
        annexes: own.as_ref().and_then(|f| f.annexes.clone()),
        milestones,
        release,
        alerts,
        repo,
        domain,
        models: fmodels,
        app,
        om_outbox,
        sandbox: file.sandbox.and_then(|s| s.enabled),
        adapter_spki,
        adapter_client_cert: file.adapter_client_cert,
        adapter_client_key: file.adapter_client_key,
        adapter_origins,
    };
    Ok((factory, ignored))
}

/// The most pins a factory's `adapter_spki` holds: the current key and,
/// during a rotation, the next.
const ADAPTER_PINS_MAX: usize = 2;

/// A factory's `adapter_spki` as written, checked: each a sha256 in 64
/// lower-case hex digits, at most [`ADAPTER_PINS_MAX`], none twice. Left
/// out, none.
fn adapter_pins(at: &str, pins: Option<Vec<String>>, problems: &mut Vec<String>) -> Vec<[u8; 32]> {
    let Some(pins) = pins else {
        return Vec::new();
    };
    let file = format!("{at}/factory.toml");
    if pins.is_empty() {
        problems.push(format!(
            "{file}: adapter_spki is empty; leave it out for a factory with no client certificate"
        ));
    }
    if pins.len() > ADAPTER_PINS_MAX {
        problems.push(format!(
            "{file}: adapter_spki holds {} pins; at most {ADAPTER_PINS_MAX}, the current and the next",
            pins.len()
        ));
    }
    let mut out: Vec<[u8; 32]> = Vec::new();
    for pin in &pins {
        match sha256_hex(pin) {
            Some(d) if out.contains(&d) => {
                problems.push(format!("{file}: adapter_spki {pin:?} twice"));
            }
            Some(d) => out.push(d),
            None => problems.push(format!(
                "{file}: adapter_spki {pin:?} is not a sha256 in 64 lower-case hex digits"
            )),
        }
    }
    out
}

/// A factory's `adapter_origins` as written, checked, by host: each
/// origin `https://<host>` alone, with no path, query, user info or port,
/// its host a lower-case DNS name, none twice, each with its `credential`
/// flag written. Left out: `None`, and the listener takes the origins of
/// the vetted entry. Written and empty: the empty list, which closes the
/// factory.
fn adapter_origins(
    at: &str,
    origins: Option<Vec<AdapterOriginFile>>,
    problems: &mut Vec<String>,
) -> Option<BTreeMap<String, bool>> {
    let file = format!("{at}/factory.toml");
    let mut out = BTreeMap::new();
    for o in origins? {
        let origin = &o.origin;
        let Some(host) = origin.strip_prefix("https://") else {
            problems.push(format!("{file}: adapter_origins {origin:?} is not https"));
            continue;
        };
        if host.contains(['/', '?', '#', '@']) {
            problems.push(format!(
                "{file}: adapter_origins {origin:?} holds a path, a query or user info; write https://<host> alone"
            ));
            continue;
        }
        if !is_origin_host(host) {
            problems.push(format!(
                "{file}: adapter_origins {origin:?} is not a host name: a lower-case DNS name, no address and no port"
            ));
            continue;
        }
        let Some(credential) = o.credential else {
            problems.push(format!(
                "{file}: adapter_origins {origin:?} has no credential flag; write credential = true or false"
            ));
            continue;
        };
        if out.insert(host.to_owned(), credential).is_some() {
            problems.push(format!("{file}: adapter_origins {origin:?} twice"));
        }
    }
    Some(out)
}

/// A host the adapter listener takes in a request: a DNS name in lower
/// case, of two labels or more of letters, digits and inner hyphens, the
/// last not all digits. So no port, no user and no address literal.
fn is_origin_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|l| !l.bytes().all(|b| b.is_ascii_digit()))
}

/// A sha256 written as 64 lower-case hex digits.
fn sha256_hex(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 || !b.iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// Each pin names one factory: a certificate maps to one factory and its
/// one repository, so a pin two factories share is refused, said at the
/// later of the two by name.
fn adapter_pins_shared(factories: &BTreeMap<String, Factory>, problems: &mut Vec<String>) {
    let mut owner: BTreeMap<[u8; 32], &str> = BTreeMap::new();
    for (name, f) in factories {
        for pin in &f.adapter_spki {
            match owner.get(pin) {
                Some(first) => problems.push(format!(
                    "factories/{name}/factory.toml: adapter_spki {:?} is also factory {first}'s",
                    pin.iter().map(|b| format!("{b:02x}")).collect::<String>()
                )),
                None => {
                    owner.insert(*pin, name);
                }
            }
        }
    }
}

/// The roles of factory `f` on industry's models: its own `[models]` over
/// `industry`'s.
pub(crate) fn roles_of(f: &Factory, industry: &RoleModels) -> RoleModels {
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
    let set: BTreeMap<String, String> = env_assignments(&env).into_iter().collect();
    for (name, value) in set {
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
            serde_json::from_str::<Models>(&t)
                .map_err(|e| parse_error(&p.display().to_string(), e))?
        } else {
            self.gateway
                .as_ref()
                .and_then(|g| g.catalog.clone())
                .ok_or_else(|| format!("{}: no models.json to find [models] in", f.name))?
        };
        roles.env(&catalog).map_err(|p| p.join("; "))
    }

    /// What `factory`'s plugins do by the `[[plugin]]` entries (#3232): each
    /// that names it is on, with the entry's grants. A plugin that is off
    /// there gets no grants, and no entry names origins yet.
    pub fn plugin_state(&self, factory: &str) -> PluginState {
        let mut state = PluginState::default();
        for p in &self.plugins {
            if !p.factories.iter().any(|f| f == factory) {
                continue;
            }
            state.on.insert(p.name.clone());
            if let Some(grants) = &p.grants {
                let words = grants.split_whitespace().map(str::to_owned).collect();
                state.grants.insert(p.name.clone(), words);
            }
        }
        state
    }

    /// The `instance.env` lines industry adds for factory `f` from its
    /// `[[plugin]]` list and what is on there ([`PluginState`]), as the push
    /// writes them (spec `2026-12-07-plugin-page.md`, "What each factory
    /// runs"). A factory's settings name its own plugins, and with none on
    /// there is no line. `TEHAS_PLUGINS` is what is on, each entry
    /// `<name>=<url>@<commit>` one space apart (tehas's `plugins` rule);
    /// then, for each of them whose grants or origins `state` holds
    /// at its pin, the commit and the words, and the origins. With no
    /// origins the line is not written and the factory's own rule
    /// holds (plugin spec v2, 5.1). The values reach a file the shell
    /// sources, so a word that could run or quote something there is
    /// refused here, before anything is written, as the ceiling's words
    /// are at the load (#1760's build note).
    pub fn plugin_lines(
        &self,
        f: &Factory,
        state: &PluginState,
    ) -> Result<Vec<(String, String)>, String> {
        let at = format!("factory {}", f.name);
        let mut entries = Vec::new();
        let mut lines = Vec::new();
        for p in self.plugins.iter().filter(|p| state.on.contains(&p.name)) {
            for (what, v) in [("name", &p.name), ("repo", &p.repo), ("commit", &p.commit)] {
                if !is_env_word(v) {
                    return Err(format!(
                        "{at}: plugin {}: its {what} cannot be written to the sourced instance.env",
                        p.name
                    ));
                }
            }
            entries.push(format!("{}={}@{}", p.name, p.repo, p.commit));
            if let Some(words) = state.grants.get(&p.name) {
                for w in words {
                    if !is_grant_word(w) {
                        return Err(format!(
                            "{at}: plugin {}: a granted word is not a grant word, so it cannot be written to the sourced instance.env",
                            p.name
                        ));
                    }
                }
                let value = if words.is_empty() {
                    p.commit.clone()
                } else {
                    format!("{} {}", p.commit, words.join(" "))
                };
                lines.push((
                    format!("TEHAS_PLUGIN_GRANTS_{}", p.name.to_ascii_uppercase()),
                    value,
                ));
            }
            if let Some(origins) = state.origins.get(&p.name)
                && !origins.is_empty()
            {
                for o in origins {
                    if !is_env_word(o) {
                        return Err(format!(
                            "{at}: plugin {}: an origin is not one word of the shape the shell takes, so it cannot be written to the sourced instance.env",
                            p.name
                        ));
                    }
                }
                lines.push((
                    format!("TEHAS_PLUGIN_ORIGINS_{}", p.name.to_ascii_uppercase()),
                    origins.join(" "),
                ));
            }
        }
        if !entries.is_empty() {
            lines.insert(0, ("TEHAS_PLUGINS".to_owned(), entries.join(" ")));
        }
        Ok(lines)
    }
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
/// warehouse's, where the archive key goes; and the MCP URL of each factory
/// the workshop reads,
/// or whose `millwright.env` names one. A URL of the wrong shape was named
/// by its own section already, so it is not named twice.
fn key_url_problems(
    gateway: Option<&Gateway>,
    workshop: Option<&Workshop>,
    warehouse: Option<&view::Warehouse>,
    factories: &BTreeMap<String, Factory>,
) -> Vec<String> {
    let names = safe_hosts::Names::Under(safe_hosts::local_suffix(
        INDUSTRY_NAME,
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
    let read: BTreeSet<&str> = workshop
        .map(|w| w.factories.iter())
        .into_iter()
        .flatten()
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
    } else if let Some(var) = &server.token_env
        && is_unused_secret(var)
    {
        problems.push(format!(
            "industry.toml: pool {pool}: token_env {var:?} is a name industry upgrade unsets, \
             which 2.0 does not read; name another INDUSTRY_<NAME>"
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
                Err(e) => problems.push(parse_error(MODELS, e)),
            }
            if let Ok(found) = credentials_in_models(&text) {
                problems.extend(found.iter().map(|k| credential(MODELS, k)));
            }
            // Text that is not JSON was reported just above, by the secrets.
            let catalog = match serde_json::from_str::<Models>(&text) {
                Ok(m) => Some(m),
                Err(e) if e.is_data() => {
                    problems.push(parse_error(MODELS, e));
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
    let adapter_listen = adapter_listener(&g, problems);
    let adapter_server_spki = adapter_server(root, &g, adapter_listen, problems);
    // Each reader reads the certificates from the checkout it loaded: an
    // absolute path as it stands, a name inside the checkout beside
    // `root`. One certificate tracked in the settings repository thus
    // reads for the host and for a workshop's own clone alike, while the
    // key keeps an absolute host path no clone ever holds.
    let adapter_cert = g.adapter_cert.as_ref().and_then(|p| cert_read(root, p));
    let adapter_cert_next = g
        .adapter_cert_next
        .as_ref()
        .and_then(|p| cert_read(root, p));
    Some(Gateway {
        listen: listen.ok()?,
        url,
        records: g.records,
        servers,
        models,
        catalog,
        adapter_listen,
        adapter_cert,
        adapter_cert_key: g.adapter_cert_key,
        adapter_name: g.adapter_name,
        adapter_cert_next,
        adapter_server_spki,
    })
}

/// Whether an adapter certificate path names a file inside the settings
/// checkout: a relative path of one or more plain names, none of which
/// leaves the checkout. Such a name is the shape a certificate tracked in
/// the settings repository is named by, so every reader resolves it
/// against its own checkout.
fn in_checkout(p: &Path) -> bool {
    p.is_relative()
        && p.components().next().is_some()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// A configured adapter certificate path as `root`'s checkout reads it:
/// an absolute path as it stands, a name inside the checkout joined to
/// `root`, and nothing else. A path that leaves the checkout resolves to
/// nothing; its own check has already refused it.
fn cert_read(root: &Path, p: &Path) -> Option<PathBuf> {
    if p.is_absolute() {
        Some(p.to_path_buf())
    } else if in_checkout(p) {
        Some(root.join(p))
    } else {
        None
    }
}

/// `[gateway]`'s name for the adapter listener and its next certificate,
/// checked (#1773), and the pins a factory is given, read from the
/// certificates: `adapter_name` a host name of the shape a factory takes
/// (never an address), set only with `adapter_listen`, whose port a
/// factory takes; `adapter_cert_next` an absolute path or a name inside
/// the checkout, set only with `adapter_name`; each certificate read as
/// this reader's checkout sees it, an absolute path as it stands and a
/// name inside the checkout beside `root`, so one certificate tracked in
/// the settings repository reads for the host and for a workshop's own
/// clone alike; every CERTIFICATE section of each certificate file
/// reading, with no other section decoded, so the load never decodes a key
/// section; its first certificate of a key whose type, curve, RSA modulus
/// size and exponent the load takes for the listener, and naming the host
/// exactly in its subject alternative names, with no wildcard over it; and
/// the next of another key. Each is said at load, never at a factory's
/// first connection. How an RSA key was made the load cannot see, so a key
/// the listener still refuses, such as one of more than two primes, is
/// taken. For `adapter_cert` it is found when the gateway starts. The
/// gateway does not load the key of `adapter_cert_next` until it is moved
/// onto it as `adapter_cert`, so for the next certificate such a key is
/// found only then, after factories already hold its pin.
fn adapter_server(
    root: &Path,
    g: &GatewayFile,
    listen: Option<std::net::SocketAddr>,
    problems: &mut Vec<String>,
) -> Vec<[u8; 32]> {
    let next = g.adapter_cert_next.as_ref();
    if let Some(p) = next.filter(|p| !(p.is_absolute() || in_checkout(p))) {
        problems.push(format!(
            "industry.toml: gateway adapter_cert_next {p:?} is not an absolute path or a path inside the settings checkout"
        ));
    }
    let Some(name) = &g.adapter_name else {
        if next.is_some() {
            problems.push(
                "industry.toml: gateway adapter_cert_next is set without adapter_name".to_owned(),
            );
        }
        return Vec::new();
    };
    if g.adapter_listen.is_none() {
        problems
            .push("industry.toml: gateway adapter_name is set without adapter_listen".to_owned());
        return Vec::new();
    }
    if !view::is_host_name(name) {
        problems.push(format!(
            "industry.toml: gateway adapter_name {name:?} is not a host name a factory takes: lower case labels of letters, digits and inner hyphens, never an address"
        ));
        return Vec::new();
    }
    if let Some(a) = listen.filter(|a| a.port() == 0) {
        problems.push(format!(
            "industry.toml: gateway adapter_listen \"{a}\" has port 0, which a factory refuses"
        ));
    }
    let mut pins = Vec::new();
    let certs = [
        ("adapter_cert", g.adapter_cert.as_ref()),
        ("adapter_cert_next", next),
    ];
    for (key, path) in certs {
        let Some(path) = path else {
            continue;
        };
        let Some(read) = cert_read(root, path) else {
            continue;
        };
        match view::server_cert(&read, name) {
            Ok((_, view::ServerNames::Wildcard)) => problems.push(format!(
                "industry.toml: gateway {key} {path:?} holds a wildcard over {name}; a factory pins the listener by its exact name"
            )),
            Ok((_, view::ServerNames::None)) => problems.push(format!(
                "industry.toml: gateway {key} {path:?} does not name {name} in its subject alternative names"
            )),
            Ok((pin, view::ServerNames::Exact)) if pins.contains(&pin) => problems.push(format!(
                "industry.toml: gateway {key} {path:?} has the key of adapter_cert; the next certificate needs a key of its own"
            )),
            Ok((pin, view::ServerNames::Exact)) => pins.push(pin),
            Err(e) => problems.push(format!("industry.toml: gateway {key} {path:?}: {e}")),
        }
    }
    pins
}

/// `[gateway]`'s adapter listener keys, checked (issue #1773, building): an
/// address and port, with its certificate an absolute path or a name inside
/// the checkout and its key an absolute path, or none of the three. The
/// key's rule is stricter on purpose: the key is read by the host's
/// gateway alone, and never a name a clone could resolve, so no settings
/// checkout ever holds a private key.
fn adapter_listener(g: &GatewayFile, problems: &mut Vec<String>) -> Option<std::net::SocketAddr> {
    if let Some(p) = g
        .adapter_cert
        .as_ref()
        .filter(|p| !(p.is_absolute() || in_checkout(p)))
    {
        problems.push(format!(
            "industry.toml: gateway adapter_cert {p:?} is not an absolute path or a path inside the settings checkout"
        ));
    }
    if let Some(p) = g.adapter_cert_key.as_ref().filter(|p| !p.is_absolute()) {
        problems.push(format!(
            "industry.toml: gateway adapter_cert_key {p:?} is not an absolute path"
        ));
    }
    let both = g.adapter_cert.is_some() && g.adapter_cert_key.is_some();
    let Some(listen) = &g.adapter_listen else {
        if g.adapter_cert.is_some() || g.adapter_cert_key.is_some() {
            problems.push(
                "industry.toml: gateway adapter_cert and adapter_cert_key are set without adapter_listen"
                    .to_owned(),
            );
        }
        return None;
    };
    if !both {
        problems.push(
            "industry.toml: gateway adapter_listen needs adapter_cert and adapter_cert_key"
                .to_owned(),
        );
    }
    match listen.parse() {
        Ok(a) => Some(a),
        Err(_) => {
            problems.push(format!(
                "industry.toml: gateway adapter_listen {listen:?} is not an address and port"
            ));
            None
        }
    }
}

/// A model id, as industry's own settings name one.
pub(crate) fn is_model(s: &str) -> bool {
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
/// to `tehas setup` as an argument of its own, never through a shell. The
/// control number goes nowhere near setup: the milestones pass reads it as
/// an optional skip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    /// `TEHAS_REPO`, `owner/name`.
    pub repo: String,
    /// `TEHAS_CONTROL_ISSUE`, the issue no release takes: an optional skip
    /// for the milestones pass, read when present, never required.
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

/// What millwright needs of a factory, from its `instance.env`, or why it
/// cannot decide for it.
pub(crate) fn decides_in_env(text: &str) -> Result<Decides, Vec<String>> {
    let mut problems = Vec::new();
    let repo = env_value(text, "TEHAS_REPO").unwrap_or_default();
    if repo.is_empty() {
        problems.push("TEHAS_REPO is not set".to_owned());
    }
    let allowed: Vec<String> = env_value(text, "TEHAS_ALLOWED_LABELERS")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if allowed.is_empty() {
        problems.push("TEHAS_ALLOWED_LABELERS is empty; no person can approve work".to_owned());
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Decides { repo, allowed })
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
    if listen
        .as_ref()
        .is_ok_and(|l| l.port() == bridge::ANNEXES_PORT)
    {
        problems.push(format!(
            "industry.toml: workshop listen {:?}: port {} is kept for the annexes and the senders; use another",
            c.listen,
            bridge::ANNEXES_PORT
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
    if let Some(url) = &c.url {
        problems.extend(host_site_problems(url, &c.factories, factories));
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
        public_text: c.public_text,
        url: c.url,
        tickets,
        annexes: c.annexes,
        senders,
    })
}

/// What follows a factory's name in the first label of its host site,
/// `<factory>-host.<suffix>`, where its ticket pages and their session are
/// (spec `2026-11-08-host-bridge.md`, "The host site"). A factory's own site
/// holds no session, so its ticket pages have no other home. It is a sibling
/// of the factory's site, never a name under it.
pub const HOST_LABEL: &str = "-host";

/// What is wrong with the host sites of the factories of `[workshop]`, given
/// `[workshop] url` and every factory. The host site must be a site of its
/// own: a script on the factory's site or on a preview under it must not
/// reach its cookie (spec `2026-11-08-host-bridge.md`, "The host site").
fn host_site_problems(
    url: &str,
    workshop: &[String],
    factories: &BTreeMap<String, Factory>,
) -> Vec<String> {
    let mut out = Vec::new();
    if workshop.is_empty() {
        return out;
    }
    if !host_sites_apart(url) {
        out.push(format!(
            "industry.toml: workshop url {url:?} is http under a suffix of more than one label, \
             where a factory's site or a preview could set a cookie its host site takes; \
             use https, or a suffix of one label"
        ));
    }
    for f in workshop {
        let name = format!("{f}{HOST_LABEL}");
        if !is_name(&name) {
            out.push(format!(
                "industry.toml: {name:?}, the host site of {f:?}, is not a DNS label of at most 63; \
                 take a shorter factory name"
            ));
        }
        if factories.contains_key(&name) {
            out.push(format!(
                "industry.toml: {name:?}, the host site of {f:?}, is a factory's name; \
                 rename that factory"
            ));
        }
    }
    out
}

/// Whether a site named from `url` with a first label of its own is a site
/// apart from the factory's site and the previews under it, for cookies. On
/// https the host site's cookie has the `__Host-` prefix, which a browser
/// takes from that origin alone. On http there is no prefix, and only a
/// suffix of one label keeps a sibling from setting a cookie for the whole
/// suffix: browsers take an unknown one-label suffix as a public one.
pub(crate) fn host_sites_apart(url: &str) -> bool {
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
/// `<factory>-host` ([`HOST_LABEL`]). None when `url` has no first label `industry`.
pub fn host_origin(url: &str, factory: &str) -> Option<String> {
    dashboard_origin(url, &format!("{factory}{HOST_LABEL}"))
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

/// The archive's settings: `[archive]` in industry.toml, read by nothing until
/// the `archive` operation of spec `2026-10-17-industry.md` ("Backends") gets
/// its command. `dir` is the export's destination: `tehas export` runs into
/// it and the copy step lands there too. Only its absoluteness is checked here,
/// as `millwright tickets` is, so a reader of part 2 canonicalises the path and
/// checks the directory. Per spec "What is kept, and where", millwright's
/// `tickets.db` lives in the archive too.
fn archive(a: ArchiveFile, problems: &mut Vec<String>) -> Option<view::ArchiveSection> {
    let start = problems.len();
    if !a.dir.is_absolute() {
        problems.push(format!(
            "industry.toml: archive dir {:?} is not an absolute path",
            a.dir
        ));
    }
    (problems.len() == start).then_some(view::ArchiveSection { dir: a.dir })
}

/// `[sandbox]` checked: `idle` a span as `[alerts]` writes one, never
/// `off`, since a sandbox that is never removed holds its room for good.
fn sandbox(b: SandboxFile, problems: &mut Vec<String>) -> view::SandboxSection {
    let idle = match b.idle {
        None => view::SANDBOX_IDLE_DEFAULT,
        Some(v) => match alert_span(&v) {
            Some(Some(seconds)) => std::time::Duration::from_secs(seconds.unsigned_abs()),
            Some(None) => {
                problems.push(format!(
                    "industry.toml: sandbox idle {v:?} is refused: a sandbox is always saved and removed when idle, so write a span such as \"8h\" or \"90m\" (1m to 30d)"
                ));
                view::SANDBOX_IDLE_DEFAULT
            }
            None => {
                problems.push(format!(
                    "industry.toml: sandbox idle {v:?} is not a span such as \"8h\" or \"90m\" (1m to 30d)"
                ));
                view::SANDBOX_IDLE_DEFAULT
            }
        },
    };
    view::SandboxSection { idle }
}

/// The disk guard's lines: `[disk]` with [`view::DiskSection::default`] for what it does
/// not set. Each problem names the step, so the owner knows which line to move.
fn disk(d: DiskFile, problems: &mut Vec<String>) -> view::DiskSection {
    let def = view::DiskSection::default();
    let line =
        |above: Option<u8>, undo: Option<u8>, free: Option<u64>, def: view::Line| view::Line {
            above: above.unwrap_or(def.above),
            undo: undo.unwrap_or(def.undo),
            free_bytes: free.unwrap_or(def.free_bytes),
        };
    let out = view::DiskSection {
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

/// The warehouse's settings: `[warehouse]` in industry.toml. `url` is
/// checked as a model server's is ([`is_server_url`]: http(s), a host, no
/// user, query or space), so no key rides in it; a trailing slash is taken
/// off, so the path the job adds is never doubled. The copies wait in the
/// archive, so a warehouse without `[archive]` is refused rather than left
/// with nothing to post.
fn warehouse(
    w: WarehouseFile,
    archive: bool,
    problems: &mut Vec<String>,
) -> Option<view::Warehouse> {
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
    (problems.len() == start).then(|| view::Warehouse {
        url: url.to_owned(),
    })
}

/// `[fleet]`: see [`view::Fleet`]. Every problem of the section is listed, and the
/// section gives nothing back when it has one (AGENTS.md rule 2).
fn fleet(
    f: FleetFile,
    factories: &BTreeMap<String, Factory>,
    refused: &Refused,
    problems: &mut Vec<String>,
) -> Option<BTreeMap<String, view::Industry>> {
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
            let industry = view::Industry {
                factories: i.factories.unwrap_or_default(),
                tag: i.tag,
            };
            (name, industry)
        })
        .collect();
    Some(industries)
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

/// The annex registry (epic #2155 item 2): every `[annex.<name>]` entry,
/// checked as it is read. The name goes through the annex module's word;
/// the url must be an origin and the listen address an address and port;
/// every grant comes from the module's list; a pin holds a release tag and
/// a key that is a file in the settings repository; no limit is 0. A
/// plant's own table, `[annex.<name>.plant]`, is read by its annex's
/// checker: Obeya's is [`obeya`], which gives its section too. A bad entry
/// is refused with the whole load. The entry is still built when it is
/// otherwise well formed: the problems refuse the load, and one bad field
/// must not hide the rest.
fn annex_registry(
    registry: &view::annex::Registry,
    file: BTreeMap<String, AnnexFile>,
    root: &Path,
    gateway: Option<&Gateway>,
    workshop: bool,
    problems: &mut Vec<String>,
) -> (
    BTreeMap<String, view::annex::Annex>,
    Option<view::ObeyaSection>,
) {
    let mut out = BTreeMap::new();
    let mut obeya_section = None;
    let numbered = file
        .iter()
        .map(|(name, a)| (name.as_str(), (a.slot, a.release.is_some())))
        .collect();
    problems.extend(view::annex::slots_refused(&numbered));
    for (name, a) in file {
        if let Some(why) = registry.refused(&name) {
            // An entry with either key has its own sentence already.
            if a.repo.is_none() && a.program.is_none() {
                problems.push(format!("industry.toml: {why}"));
                if is_name(&name) {
                    problems.push(format!(
                        "industry.toml: {} with its repo, owner/repo, registers it",
                        view::annex::section(&name, None)
                    ));
                }
            }
            continue;
        }
        let start = problems.len();
        if !is_origin(&a.url) {
            problems.push(format!(
                "industry.toml: annex {name:?} url {:?} is not an origin: http(s), a host, a port if any, nothing after",
                a.url
            ));
        } else if has_default_port(&a.url) {
            problems.push(format!(
                "industry.toml: annex {name:?} url {:?} names its scheme's default port: leave the port out",
                a.url
            ));
        }
        let listen = a.listen.as_ref().and_then(|l| {
            let at = l
                .parse::<std::net::SocketAddr>()
                .ok()
                .filter(|a| a.port() != 0);
            if at.is_none() {
                problems.push(format!(
                    "industry.toml: annex {name:?} listen {l:?} is not an address and port"
                ));
            }
            at
        });
        for g in &a.grants {
            if !view::annex::GRANTS.contains(&g.as_str()) {
                problems.push(format!(
                    "industry.toml: annex {name:?} grant {g:?} is not one an annex may hold: {}",
                    view::annex::GRANTS.join(", ")
                ));
            }
        }
        let release = a.release.map(|r| {
            if !is_tag(&r.tag) || Tag::parse(&r.tag).is_none() {
                problems.push(format!(
                    "industry.toml: annex {name:?} release tag {:?} is not a release tag, vX.Y.Z",
                    r.tag
                ));
            }
            let inside = !r.key.is_empty()
                && Path::new(&r.key)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)));
            if !inside {
                problems.push(format!(
                    "industry.toml: annex {name:?} release key {:?} is not a path inside the settings repository",
                    r.key
                ));
            } else if !root.join(&r.key).is_file() {
                problems.push(format!(
                    "industry.toml: annex {name:?} release key {:?} is not a file in the settings repository",
                    r.key
                ));
            }
            view::annex::Release {
                tag: r.tag,
                key: r.key,
            }
        });
        let listen_written = a.listen.is_some();
        let limits = annex_limits(&name, a.limits, problems);
        let entry = view::annex::Annex {
            url: a.url,
            listen,
            grants: a.grants,
            release,
            limits,
            slot: a.slot.and_then(view::annex::slot),
            plant: a.own_plant,
        };
        // One checker per plant's own settings: the registry entry says
        // whose plant this annex is (#2527 A2). The table of an annex the
        // settings register is kept unread, up to its size (#3223).
        match registry.spec(&name).map(|s| s.plant) {
            Some(view::annex::Plant::Obeya) => {
                let section = obeya(&entry, listen_written, a.plant, gateway, workshop, problems);
                if problems.len() == start {
                    obeya_section = section;
                }
            }
            Some(view::annex::Plant::Own) => {
                if entry.release.is_some() && !listen_written {
                    problems.push(format!(
                        "industry.toml: {} needs listen, such as listen = \"0.0.0.0:8500\": where {name} listens in the container industry runs",
                        view::annex::section(&name, None)
                    ));
                }
                problems.extend(
                    entry
                        .plant
                        .as_ref()
                        .and_then(|p| view::annex::plant_too_large(&name, p)),
                );
            }
            None => {}
        }
        out.insert(name, entry);
    }
    (out, obeya_section)
}

/// Each annex the settings register whose url is on a host that is not its
/// own. Under the landing site's domain or the front's, `domains`, that is
/// the annex's own name alone: every other name there is a factory's, a
/// preview's or industry's, today or one day, and the proxy sends a name with
/// no site of its own to the machine it names. An annex can be named as none
/// of those ([`view::annex::Registry::of`]) but the sign-in's under the
/// front's, which is compared here. Where one domain lies in the other, the
/// inner one decides. Elsewhere it is any host but the landing site's and
/// another annex's. Cookies go by host, and what is asked
/// of one site would be answered by the other.
/// Obeya's own url is checked where its section is.
fn shared_annex_hosts(
    registry: &view::annex::Registry,
    annexes: &BTreeMap<String, view::annex::Annex>,
    landing: Option<&str>,
    front: Option<&str>,
) -> Vec<String> {
    let industry = landing
        .and_then(|l| dashboard_origin(l, INDUSTRY_NAME))
        .and_then(|l| origin_host(&l)?.split_once('.').map(|(_, d)| d.to_owned()));
    let domains = [industry.as_deref(), front];
    let login = front.map(|d| format!("https://{LOGIN_NAME}.{d}"));
    let mut out = Vec::new();
    for (name, a) in annexes {
        if registry.spec(name).map(|s| s.plant) != Some(view::annex::Plant::Own) {
            continue;
        }
        // A url with no host is refused where the entry is read.
        let Some(host) = origin_host(&a.url) else {
            continue;
        };
        let entry = format!("industry.toml: annex {name:?} url {:?}", a.url);
        // A browser reads a host whose last label is a number as an IPv4
        // address, and one address has many spellings. Each starts with a
        // digit, and no public domain's last label does.
        if host
            .rsplit('.')
            .next()
            .is_some_and(|l| l.starts_with(|c: char| c.is_ascii_digit()))
        {
            out.push(format!("{entry} is on an address; an annex needs a name"));
            continue;
        }
        let others = annexes
            .iter()
            .filter(|(other, _)| *other != name)
            .map(|(_, b)| b.url.as_str());
        if let Some(other) = landing
            .into_iter()
            .chain(login.as_deref())
            .chain(others)
            .find(|other| origin_host(other) == Some(host))
        {
            out.push(format!(
                "{entry} is on the host of {other:?}; an annex needs a host of its own"
            ));
            continue;
        }
        let under =
            |d: &&str| host == *d || host.strip_suffix(*d).is_some_and(|h| h.ends_with('.'));
        if let Some(d) = domains
            .into_iter()
            .flatten()
            .filter(under)
            .max_by_key(|d| d.len())
            && host != format!("{name}.{d}")
        {
            out.push(format!(
                "{entry} is not on {name}.{d}, its own name under {d}: the others there are industry's and its factories'"
            ));
        }
    }
    out
}

/// A `[annex.<name>.limits]` over the defaults: the two fields, each
/// at its default unless written, and neither 0, which lets no one in.
fn annex_limits(
    name: &str,
    l: Option<LimitsFile>,
    problems: &mut Vec<String>,
) -> view::annex::Limits {
    let d = view::annex::Limits::default();
    let Some(l) = l else { return d };
    let limits = view::annex::Limits {
        messages_per_10_minutes: l
            .messages_per_10_minutes
            .unwrap_or(d.messages_per_10_minutes),
        tokens_per_person_per_day: l
            .tokens_per_person_per_day
            .unwrap_or(d.tokens_per_person_per_day),
    };
    for (limit, zero) in [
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
                "industry.toml: annex {name:?} limit {limit} 0 lets no one in; take the annex off its lists instead"
            ));
        }
    }
    limits
}

/// Obeya's checker of the registry: its entry `a`, read already (a listen
/// address that does not parse is said there, `listen_written` is whether
/// one is written at all), and its plant table, checked here. Obeya runs in a
/// container industry makes, so its entry needs `listen` and its plant
/// table, a `[workshop]` that holds the sign-ins it uses and a
/// `[gateway]` its model calls go through; its pool has model servers, its model is in the catalog, and a
/// pin is no older than [`OBEYA_LOWEST`]. The section is what its
/// `config.json` is written from, as 2.0's `[obeya]` was.
fn obeya(
    a: &view::annex::Annex,
    listen_written: bool,
    plant: Option<PlantFile>,
    gateway: Option<&Gateway>,
    workshop: bool,
    problems: &mut Vec<String>,
) -> Option<view::ObeyaSection> {
    let name = view::annex::NAME;
    let entry = view::annex::section(name, None);
    if !workshop {
        problems.push(format!(
            "industry.toml: {entry} needs a [workshop]: the workshop holds the sign-ins it uses"
        ));
    }
    if gateway.is_none() {
        problems.push(format!(
            "industry.toml: {entry} needs a [gateway]: its model calls go through it"
        ));
    }
    if !listen_written {
        problems.push(format!(
            "industry.toml: {entry} needs listen: where Obeya listens in the container industry runs"
        ));
    }
    if let Some(r) = &a.release {
        obeya_floor(&r.tag, problems);
    }
    let Some(p) = plant else {
        problems.push(format!(
            "industry.toml: {entry} needs {}: the model and pool Obeya runs with",
            view::annex::section(name, Some(view::annex::PLANT))
        ));
        return None;
    };
    if let Some(g) = gateway {
        if !g.has_servers(&p.pool) {
            problems.push(format!(
                "industry.toml: annex {name:?} pool {:?} is not a pool with model servers",
                p.pool
            ));
        }
        if g.catalog.as_ref().is_some_and(|m| !m.has(&p.model)) {
            problems.push(format!(
                "industry.toml: annex {name:?} model {:?} is not a model in {MODELS}",
                p.model
            ));
        }
    }
    Some(view::ObeyaSection {
        listen: a.listen?,
        url: a.url.clone(),
        model: p.model,
        pool: p.pool,
        limits: a.limits,
        attachments: p.attachments.unwrap_or(false),
        memory: p.memory.unwrap_or_default(),
        release: a.release.clone(),
    })
}

/// The lowest release of tehas-obeya industry 2.1 runs, the Obeya kin of
/// `factory_api::LOWEST`: the first that asks at the annex door,
/// `/annex/obeya/...` with the annex key (tehas-obeya#473). An older Obeya
/// asks 2.0's routes with 2.0's key header, which the workshop answers no
/// more. `industry settings check` and `cargo xtask config-check` refuse an
/// `[annex.obeya.release]` tag below it with exit 78. Its releases are
/// tagged alpha, beta and rc only, so [`Tag`] orders every one of them.
const OBEYA_LOWEST: &str = "v1.1.0-beta.1";

/// Obeya's pin `tag` against [`OBEYA_LOWEST`]. A tag that is no release
/// tag at all is the registry's to refuse, so it says nothing here.
fn obeya_floor(tag: &str, problems: &mut Vec<String>) {
    // `is_tag` is the settings' shape test, which takes any prerelease
    // word; `Tag` is the order, which takes only the stages industry
    // releases. A floor that parses is a fact of this file's const, held
    // by the unit test in this crate's tests.
    if let (Some(t), Some(lowest), true) = (Tag::parse(tag), Tag::parse(OBEYA_LOWEST), is_tag(tag))
        && t < lowest
    {
        problems.push(format!(
            "industry.toml: {} tag {tag:?} is below {OBEYA_LOWEST}, the lowest \
             release of tehas-obeya industry 2.1 runs; set it to {OBEYA_LOWEST} or later",
            view::annex::section(view::annex::NAME, Some("release")),
        ));
    }
}

/// The name the sign-in service answers at, `login.<domain>`. No project
/// may take it.
pub(crate) const LOGIN_NAME: &str = "login";
/// The chat's name, `chat.<domain>`. No project may take it.
pub const CHAT_NAME: &str = "chat";
/// The landing page's name, `industry.<domain>`. No project may take it.
pub const INDUSTRY_NAME: &str = "industry";
/// The sandbox's front door, `sandbox.<domain>` (epic #1843). No project
/// may take it, whether or not `[sandbox]` is there.
pub(crate) const SANDBOX_NAME: &str = "sandbox";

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

/// `[front]` as [`load`] read and checked it: the domain the front proxy
/// serves under and the address it binds. Carried so the file is read for
/// the front once; [`front`] is the only reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrontSection {
    domain: String,
    listen: std::net::SocketAddr,
}

/// A domain as industry's front proxy serves one: lowercase labels, at least
/// two.
pub(crate) fn is_domain(s: &str) -> bool {
    s.len() <= 253 && s.split('.').count() >= 2 && s.split('.').all(is_name)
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
/// The one reader of the files tehas sources as shell, `instance.env` and
/// `millwright.env`; the secrets grammar is [`envfile`]'s.
pub fn env_value(text: &str, name: &str) -> Option<String> {
    env_assignments(text)
        .into_iter()
        .rfind(|(n, _)| n == name)
        .map(|(_, v)| v)
}

/// Every assignment an `instance.env` makes, in order, each value without
/// quotes as [`env_value`] gives it: the reader for a caller that needs all
/// of them. Read as the shell reads it, so a line of a here document sets
/// nothing, and a line can set two names.
pub fn env_assignments(text: &str) -> Vec<(String, String)> {
    assignments(text)
        .into_iter()
        .map(|(n, v)| {
            let v = v.trim_matches(['"', '\'']).to_owned();
            (n, v)
        })
        .collect()
}

/// Each line of `text`, a file the shell sources, with the names it sets
/// when it is a command of its own made of assignments alone, `export`
/// before them or not. A line inside a here document or a quote, one that
/// runs anything, and one that goes on to the next line set nothing here,
/// so a caller that drops the lines setting a name keeps the file whole.
pub(crate) fn env_lines(text: &str) -> Vec<(&str, Vec<String>)> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let names = assignment_line(line)
                .filter(|_| command_starts(&text[..start]))
                .unwrap_or_default();
            start += line.len();
            (line, names)
        })
        .collect()
}

/// The names `line` sets when, read alone, it is assignments and nothing
/// else.
fn assignment_line(line: &str) -> Option<Vec<String>> {
    let body = line.strip_suffix('\n').unwrap_or(line);
    if body.ends_with('\\') {
        return None;
    }
    let (tokens, whole) = shell_tokens(line);
    if !whole {
        return None;
    }
    let mut names = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::End => {}
            Token::Document(_) => return None,
            Token::Word(w) if i == 0 && w == "export" => {}
            Token::Word(w) => names.push(assignment(w)?.0.to_owned()),
        }
    }
    (!names.is_empty()).then_some(names)
}

/// Whether a command starts after `before`: every quote and here document in
/// it ended, and its last line does not go on.
fn command_starts(before: &str) -> bool {
    if before.ends_with("\\\n") {
        return false;
    }
    let (tokens, whole) = shell_tokens(before);
    whole && !matches!(tokens.last(), Some(Token::Word(_)))
}

/// Why a factory's `instance.env` cannot be served by the front proxy at
/// `domain`, if it cannot.
pub(crate) fn front_env_problems(text: &str, project: &str, domain: &str) -> Vec<String> {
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
    // dashboard on every address of the machine is sure to be reached. A
    // file that does not set it gets that value from industry's push
    // (`view::instance_env`), so only a value of the factory's own can miss.
    use view::{HOST_ADDR, HOST_ADDR_ANY};
    if let Some(a) = env_value(text, HOST_ADDR).filter(|a| a != HOST_ADDR_ANY) {
        problems.push(format!(
            "{HOST_ADDR} is {a:?}; set it to {HOST_ADDR_ANY} so the front proxy reaches the dashboard and the edge router"
        ));
    }
    problems
}

/// Read what the front proxy needs from the repository at `root`. The
/// `[front]` section and each factory's `public` flag come from the one
/// read [`load`] does, which checked them too; every other setting is
/// checked as it does.
pub fn front(root: &Path) -> Result<Front, Problems> {
    let settings = load(root)?;
    let Some(section) = settings.front else {
        return Err(Problems(vec!["industry.toml: no [front]".to_owned()]));
    };
    let mut problems = Vec::new();
    let mut factories = BTreeMap::new();
    for (name, factory) in &settings.factories {
        let at = format!("factories/{name}");
        if name == LOGIN_NAME {
            problems.push(format!(
                "{at}: {LOGIN_NAME}.{} is the sign-in service's name; pick another project name",
                section.domain
            ));
        }
        let env = std::fs::read_to_string(factory.dir.join("instance.env"))
            .map_err(|e| problems.push(format!("{at}/instance.env: {e}")))
            .unwrap_or_default();
        for p in front_env_problems(&env, name, &section.domain) {
            problems.push(format!("{at}/instance.env: {p}"));
        }
        factories.insert(
            name.clone(),
            Exposed {
                repo: env_value(&env, "TEHAS_REPO").unwrap_or_default(),
                public: factory.public,
            },
        );
    }
    if !problems.is_empty() {
        return Err(Problems(problems));
    }
    Ok(Front {
        listen: section.listen,
        domain: section.domain,
        factories,
    })
}
