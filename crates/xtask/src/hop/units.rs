//! What stands round the workshop of this tree, and of 2.3, on a host, for the hops
//! from 2.1, 2.2 and 2.3: the sockets that systemd hands over and the Interface's program, as
//! [`testing::Units`] makes them for the workshop's own tests too. Here is what
//! the made-up host of a hop has to say to that:
//! - The annexes' port answers the bridge's address, `[gateway] listen`. In the hops
//!   from 2.2 and 2.3 that is an address of this computer ([`address`]) for such a
//!   workshop, whose sandbox has the settings' file with it, and for nobody else.
//!   The browser asks there from the same address in the place of Caddy: what a
//!   real one takes off, adds or refuses is not in a hop. In the hop from 2.1 it
//!   stays the one that no machine has ([`super::host::NOWHERE`]), as that host has
//!   an annex, which the workshop asks at port 80 of this address; nobody asks at
//!   its annexes' port.
//!
//! Where there is no such sandbox or no such address the hop is not run, and says
//! so ([`sandbox`], [`sandbox_and_address`]).

use std::path::{Path, PathBuf};
use std::process::Command;

use testing::{ANSWERS, AS_ROOT, Sockets, lacks_sandbox};
use tokio::process::Child;

use super::host::{Host, NOWHERE, Programs};

pub(super) use testing::own_address as address;

/// The sockets of a host and the Interface's program beside them.
pub(super) struct Units {
    units: testing::Units,
    /// The settings' file as the workshop's sandbox has it, where it is another
    /// there: the file, its copy, and what was written into that.
    settings: Option<(PathBuf, PathBuf, String)>,
}

impl Units {
    /// The sockets of `host`, made anew: the program's, one for each factory's
    /// queue, the annexes' port and the people's address.
    pub(super) async fn new(host: &Host) -> Result<Units, String> {
        let run = host.dir.join("run");
        let mills = host.factories.iter().map(|f| workshop::mill_socket(f));
        let of = Sockets {
            program: workshop::PROGRAM_USER,
            mills: &mills.collect::<Vec<_>>(),
            others: &[],
            people: host.port.at(),
            annexes: host.door.at(),
        };
        let units = testing::Units::new(run.clone(), &of, |program| host.command(program)).await?;
        let settings = match host.address {
            Some(ip) => {
                let file = host.settings().join(settings::INDUSTRY_FILE);
                let text = super::read(&file)?.replace(NOWHERE, &ip.to_string());
                let copy = run.join(settings::INDUSTRY_FILE);
                std::fs::write(&copy, &text).map_err(|e| format!("{}: {e}", run.display()))?;
                Some((file, copy, text))
            }
            None => None,
        };
        Ok(Units { units, settings })
    }

    /// The workshop of `p` as systemd starts it with its sockets, its arguments
    /// still to come.
    pub(super) fn workshop(&self, host: &Host, p: &Programs) -> Command {
        let bind = self.settings.as_ref();
        let bind = bind.map(|(file, copy, _)| (copy.as_path(), file.as_path()));
        let mut c = self
            .units
            .workshop(bind.as_slice(), |program| host.command(program));
        c.args(testing::calls_answered(&AS_ROOT))
            .arg(&p.workshop)
            .env(port_site::sites::MILLS_ENV, host.factories.join(" "));
        c
    }

    /// Starts the program of `p`, which has the people's address from then on. One
    /// that runs goes on, as it does on a host whose workshop alone ended.
    pub(super) fn start_program(&mut self, host: &Host, p: &Programs) -> Result<(), String> {
        let program = p
            .interface
            .as_ref()
            .ok_or("a release has no such program")?;
        self.units
            .start_program(&[program], |program| host.command(program))
    }

    /// Waits until the program, where it was started just now, has the people's address.
    pub(super) async fn program_is_up(&mut self) -> Result<(), String> {
        self.units.program_is_up().await
    }

    /// Stops the program as systemd does, before the workshop it is a part of.
    pub(super) async fn stop_program(&mut self) -> Result<(), String> {
        self.units.stop_program().await.map(|_| ())
    }

    /// The workshop's own process.
    pub(super) fn workshop_pid(&self) -> Result<u32, String> {
        self.units.workshop_pid()
    }

    /// The Interface's program's own process.
    pub(super) fn program_pid(&self) -> Result<u32, String> {
        self.units.program_pid()
    }

    /// Kills the workshop, whose sandbox is `child`, with SIGKILL, and sees that it
    /// is gone.
    pub(super) async fn kill_workshop(&self, child: &mut Child) -> Result<(), String> {
        self.units.kill_workshop(child).await
    }

    /// Err when the workshop wrote into the settings' file that its sandbox has.
    pub(super) fn settings_are_as_given(&self) -> Result<(), String> {
        match &self.settings {
            Some((file, copy, text)) if super::read(copy)? != *text => {
                Err(format!("the workshop wrote into {}", file.display()))
            }
            _ => Ok(()),
        }
    }
}

/// Why the sandbox of the two programs cannot be had here, if it cannot, tried in
/// the new folder `run`.
pub(super) fn sandbox(run: &Path) -> Result<Option<String>, String> {
    lacks_sandbox(run, workshop::PROGRAM_USER)
}

/// [`sandbox`], and [`address`] too.
pub(super) fn sandbox_and_address(run: &Path) -> Result<Option<String>, String> {
    let lacks = sandbox(run)?;
    let none = "this machine has no address but loopback for the annexes' port";
    Ok(lacks.or_else(|| address().is_none().then(|| none.to_owned())))
}

/// What the workshop of `p` says once people are answered, by whoever has their
/// address.
pub(super) fn sign(p: &Programs) -> &'static str {
    match p.interface {
        Some(_) => ANSWERS,
        None => "industry-workshop: listening on ",
    }
}

/// The path of a call that Caddy sends to the annexes' port, by the rule of its
/// file (`split_site` of service-containers' names): an annex's door, and the
/// senders' messages and their answers.
pub(super) fn is_for_the_annexes(path: &str) -> bool {
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    match parts[..] {
        ["annex", name, _, ..] => !name.is_empty(),
        ["api", factory, "messages"] => !factory.is_empty(),
        ["api", factory, "messages", id] => !factory.is_empty() && !id.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page's own calls go to the people's address, also those whose path
    /// begins as a sender's.
    #[test]
    fn the_annexes_port_is_asked_for_the_annexes_and_the_senders_alone() {
        for path in [
            "/annex/obeya/serves",
            "/annex/obeya/",
            "/api/acme-web/messages",
            "/api/acme-web/messages/7",
            "/api/acme-web/messages?a=b",
        ] {
            assert!(is_for_the_annexes(path), "{path}");
        }
        for path in [
            "/",
            "/annex",
            "/annex/obeya",
            "/api/acme-web/lines?after=0",
            "/api/acme-web/messages/",
            "/api/acme-web/messages/7/x",
            "/api//messages",
            "/host/bridge.json",
            "/x?/annex/obeya/serves",
        ] {
            assert!(!is_for_the_annexes(path), "{path}");
        }
    }
}
