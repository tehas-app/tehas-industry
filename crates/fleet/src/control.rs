//! The laptop's `unlock` and `status`: each one `ssh` to the industry's
//! host, running `industry fleet ...` there as the industry user, the same
//! `sudo -u industry` the approval reads the plan file with. Nothing here
//! needs root on the host, and nothing reads a credential: the host-side
//! command holds none.
//!
//! The host is reached by the industry's name, as `ssh` takes it.

use crate::approval::{checked, on_host};
use crate::lock;
use crate::run::{Output, Runner};
use crate::unlock;

/// What the host printed, and the code to exit with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub lines: Vec<String>,
    pub code: u8,
}

/// The `ssh` arguments that run `industry fleet <args>` on `industry`'s
/// host as the industry user.
pub fn host_command(industry: &str, args: &[&str]) -> Result<Vec<String>, String> {
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let target = checked(industry)?;
    let mut a = vec!["industry", "fleet"];
    a.extend_from_slice(args);
    Ok(on_host(target, &a))
}

fn lines(o: &Output) -> Vec<String> {
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Run one host-side form and hand back what it printed. A failed run is an
/// error naming the industry and why, except a held lock under `--force`,
/// which prints its lines and keeps its code.
fn remote(r: &dyn Runner, industry: &str, args: &[&str]) -> Result<Answer, String> {
    let a = host_command(industry, args)?;
    let out = r.ask("ssh", &a).map_err(|e| format!("ssh: {e}"))?;
    if out.ok() {
        return Ok(Answer {
            lines: lines(&out),
            code: 0,
        });
    }
    if out.status == Some(i32::from(lock::HELD)) && !out.stdout.is_empty() {
        return Ok(Answer {
            lines: lines(&out),
            code: lock::HELD,
        });
    }
    Err(format!(
        "industry {industry}: industry fleet {}: {}",
        args.join(" "),
        out.failure()
    ))
}

/// `industry-fleet unlock [--force] <industry>`: void the ticket on the
/// host and, with `force`, clear a lock a run that died left. No step is cut short.
pub fn unlock_on_host(r: &dyn Runner, industry: &str, force: bool) -> Result<Answer, String> {
    if force {
        remote(r, industry, &["unlock", "--force", industry])
    } else {
        remote(r, industry, &["unlock", industry])
    }
}

/// `industry-fleet status <industry>`: the unit and how to follow it, then
/// the ticket and the lock as the host reports them, each with the command
/// that resolves it.
pub fn status(r: &dyn Runner, industry: &str) -> Result<Answer, String> {
    let held = remote(r, industry, &["status", industry])?;
    let unit = crate::unit::unit_name(industry);
    // The host's name, then the systemctl words their owner writes.
    let a: Vec<String> = [checked(industry)?]
        .into_iter()
        .chain(argv_owners::systemd_argv("is-active", &[], &unit))
        .map(str::to_owned)
        .collect();
    // `is-active` exits non-zero for a unit that is not running, and says
    // which state it is in; only no answer at all is a failure.
    let out = r.ask("ssh", &a).map_err(|e| format!("ssh: {e}"))?;
    let state = lines(&out).into_iter().next().unwrap_or_default();
    let unit_line = match (out.status, state.as_str()) {
        (Some(0), _) => format!(
            "unit: {unit} is running. `ssh {industry} {}` follows it; `industry-fleet unlock {industry}` stops it before its next step",
            unlock::follow(industry)
        ),
        (Some(255), _) | (None, _) | (_, "") => {
            return Err(format!(
                "industry {industry}: systemctl is-active {unit}: {}",
                out.failure()
            ));
        }
        (_, s) => format!("unit: {unit} is not running ({s}); a new rollout can start it"),
    };
    let mut lines = vec![unit_line];
    lines.extend(held.lines);
    Ok(Answer { lines, code: 0 })
}
