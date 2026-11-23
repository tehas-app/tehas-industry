//! The approval, as the laptop runs it around the ask.
//!
//! Before the ask the laptop writes the canonical plan bytes to the plan
//! file on the host. That write is the one thing that changes before a
//! person says yes. It reads the file back, signs the bytes it wrote and
//! checks the ticket against what it read, so a plan the host did not keep
//! as written is refused before anyone is asked about it. After the ask
//! the laptop sends no plan bytes: every later check reads the file on the
//! host.
//!
//! The key stays here. Commands get the plan bytes on standard input and
//! the host and file in their arguments, and nothing else.
//!
//! The parts of an approval are named through this module too: the plan
//! and its canonical bytes, the per-industry key and its file (`dir`,
//! `path`, `init`, `load`), the ticket (`sign`, `verify`) and its hex.

use std::path::Path;

use crate::Seconds;
use crate::run::Runner;
use crate::{keys, plan, ticket};

pub use crate::hex::{hex, unhex};
pub use crate::keys::{KEY_LEN, Key, Made, dir, init, load, path, repository};
pub use crate::plan::{FORMAT, Factory, Move, Plan, canonical};
pub use crate::ticket::{Refused, TICKET_LIFE, Ticket, sign, tag, verify};
use provision::layout::{Layout, USER};

/// A plan on the host and the ticket for it.
#[derive(Debug)]
pub struct Approval {
    pub industry: String,
    pub ticket: Ticket,
    /// The deadline the laptop computed when it showed the plan. The
    /// ticket's own `expires` is checked against it, never used for it.
    pub deadline: Seconds,
}

/// Where the laptop reaches the host, the way `ssh` takes it.
pub(crate) fn checked(target: &str) -> Result<&str, String> {
    if target.is_empty() || target.starts_with('-') || target.contains(char::is_whitespace) {
        return Err(format!("{target:?} is not a host to ssh to"));
    }
    Ok(target)
}

pub(crate) fn on_host(target: &str, args: &[&str]) -> Vec<String> {
    let mut a = vec![target.to_owned(), "sudo".to_owned(), "-u".to_owned()];
    a.push(USER.to_owned());
    a.extend(args.iter().map(|x| (*x).to_owned()));
    a
}

/// A command run as root on the host: `systemd-run` starts a system unit
/// only for root.
pub(crate) fn on_root(target: &str, args: &[String]) -> Vec<String> {
    let mut a = vec![target.to_owned(), "sudo".to_owned()];
    a.extend_from_slice(args);
    a
}

/// The plan file's bytes, as the host has them.
pub fn read_back(r: &dyn Runner, target: &str, layout: &Layout) -> Result<Vec<u8>, String> {
    let file = layout.plan_file().display().to_string();
    let out = r
        .ask("ssh", &on_host(checked(target)?, &["cat", &file]))
        .map_err(|e| format!("ssh: {e}"))?;
    if !out.ok() {
        return Err(format!("read {file} on {target}: {}", out.failure()));
    }
    Ok(out.stdout)
}

/// Before the ask: load the industry's key, write the plan's bytes to the
/// plan file on `target`, read them back, and sign them as shown at
/// `shown`. Refuses, naming the industry, when the host does not hold the
/// bytes the laptop wrote. A key that cannot be loaded stops it before any
/// command runs.
pub fn commit(
    r: &dyn Runner,
    target: &str,
    layout: &Layout,
    plan: &Plan,
    keys_dir: &Path,
    repo: Option<&Path>,
    shown: Seconds,
) -> Result<Approval, String> {
    let industry = &plan.industry;
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let target = checked(target)?;
    let key = keys::load(keys_dir, industry, repo)?;
    let bytes = plan::canonical(plan);
    let file = layout.plan_file().display().to_string();
    let out = r
        .input("ssh", &on_host(target, &["tee", &file]), &bytes)
        .map_err(|e| format!("ssh: {e}"))?;
    if !out.ok() {
        return Err(format!(
            "industry {industry}: write {file} on {target}: {}",
            out.failure()
        ));
    }
    let back = read_back(r, target, layout).map_err(|e| format!("industry {industry}: {e}"))?;
    let ticket = ticket::sign(&key, &bytes, shown);
    let deadline = ticket.expires;
    ticket::verify(&key, &back, &ticket, deadline, shown)
        .map_err(|e| format!("industry {industry}: {e}"))?;
    Ok(Approval {
        industry: industry.clone(),
        ticket,
        deadline,
    })
}

/// After the yes, and at any later step: whether `approval` still holds
/// for the plan file on `target` at `now`. Reads the file; sends nothing.
pub fn confirm(
    r: &dyn Runner,
    target: &str,
    layout: &Layout,
    key: &Key,
    approval: &Approval,
    now: Seconds,
) -> Result<(), String> {
    let industry = &approval.industry;
    let back = read_back(r, target, layout).map_err(|e| format!("industry {industry}: {e}"))?;
    ticket::verify(key, &back, &approval.ticket, approval.deadline, now)
        .map_err(|e| format!("industry {industry}: {e}"))
}
