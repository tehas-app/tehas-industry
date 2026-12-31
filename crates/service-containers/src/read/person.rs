//! The commands of a person on the factories' reads: `industry read on`,
//! `first`, `learn`, `keys` and `confirm`. Each shows what it found, asks, and
//! only then changes anything. Cut off at any point, the same command goes on.
//!
//! No command here answers for a person, and none starts a factory's read server
//! where the factory says that its state may be an old one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use chrono::Utc;
use factory_api::factory::{ApiOutcome, Backend, Factory};
use factory_read::{
    Answer, Asked, Before, Did, FEATURE, Fault, Host, Mark, Opening, PORT, Passed, Port, PortWord,
    Record, RecordError, Road, SETTING, Stood, UNIT, Writing, takes,
};
use provision::create::{ASK_BOUND, MachineAct, Runner, Step, run_steps};
use provision::layout::{Layout, READ_FORWARD, READ_FORWARD_PORT, READ_PASS};
use provision::{Ended, GuestCommand, Machines, Run, Service, Target, UserName, Who};
use settings::Settings;
use tokio::time::{Instant, sleep};

use super::words::{
    By, NEXT, NO_MARK, THERE, anew, keys_left, line, long, may_pass, needs_nothing, once, quoted,
    restart, server_goes_on, steps_of_old, then_on, time, told,
};
use super::{But, ContainerKeys, folders, known, lock, put_known, recorded, step, write_list};
use crate::{fence, machine};

/// How a question is put: true for a yes. None where nobody can answer.
pub type Ask<'a> = Option<&'a mut (dyn FnMut(&str) -> bool + Send)>;

/// How long a server that was just started is waited for.
#[derive(Clone, Copy, Debug)]
pub struct Waits {
    /// Between two looks.
    pub step: Duration,
    /// Until a port answers.
    pub serves: Duration,
    /// Until the factory's state tells of the start: its poll writes it, once a
    /// minute.
    pub says: Duration,
}

impl Waits {
    pub const USUAL: Waits = Waits {
        step: Duration::from_secs(2),
        serves: Duration::from_secs(90),
        says: Duration::from_secs(100),
    };
}

/// The unit of a factory's read server, as systemd shows it.
struct Unit {
    state: String,
    /// It ended, and waits to be started again.
    is_down: bool,
    /// How often it was started again.
    restarts: String,
    /// The status that it ended with last.
    status: String,
}

/// The host and its factories, as these commands have them.
pub struct Commands<'a, R, M, B> {
    pub r: &'a R,
    pub machines: &'a M,
    pub backend: &'a B,
    pub l: &'a Layout,
    pub s: &'a Settings,
    pub mark: Option<&'a Mark>,
    pub waits: Waits,
}

/// Where a factory's read port is: for the host itself, and for the workshop.
struct Ways {
    host: SocketAddr,
    forward: SocketAddr,
}

/// How long the start of a read server may take: systemd's own minute and a half, and
/// room. A factory that holds its own up for longer keeps no other one waiting.
const START: Duration = Duration::from_secs(4 * 60);

/// Said of a read server that is active and takes no connection, or keeps none.
const DEAF: &str = "its read server runs, and its port does not answer";
/// The status of a read server that a new start does not mend.
const SETTINGS: &str = "78";
/// The status of a read server that could not do what a start does, as write to its disk.
const FAILED: &str = "1";

const NOBODY: &str = "nobody can answer here: run it at a terminal";

/// Err unless a person said yes to the certificate with the pin `pin`: here, or
/// before by `yes`. `stands` is what is true when they did not.
fn agreed(
    pin: &str,
    yes: Option<&str>,
    ask: &mut Ask<'_>,
    question: &str,
    stands: &str,
) -> Result<(), String> {
    if let Some(yes) = yes {
        return match yes == pin {
            true => Ok(()),
            false => Err(format!(
                "{stands}, as --yes names the pin {yes}, and the factory serves {pin}"
            )),
        };
    }
    let Some(ask) = ask else {
        return Err(format!(
            "{stands}, as {NOBODY}, or give the pin you say yes to with --yes"
        ));
    };
    match ask(question) {
        true => Ok(()),
        false => Err(format!("{stands}, as the answer was not yes")),
    }
}

impl<R: Runner, M: Machines + Sync, B: Backend + Sync> Commands<'_, R, M, B> {
    fn records(&self) -> PathBuf {
        self.l.read_records()
    }

    fn factory(&self, name: &str) -> Result<&settings::Factory, String> {
        let named = self.s.factories.get(name);
        named.ok_or_else(|| format!("no factory {name} in the settings"))
    }

    fn user(&self) -> &str {
        let settings::Backend::Incus { user, .. } = &self.s.backend;
        user
    }

    fn keys(&self) -> ContainerKeys<'_, M> {
        ContainerKeys(self.machines)
    }

    fn host<'h>(
        &'h self,
        keys: &'h ContainerKeys<'h, M>,
    ) -> Result<Host<'h, B, ContainerKeys<'h, M>>, String> {
        let mark = self.mark.ok_or(NO_MARK)?;
        Ok(Host::new(&self.records(), self.backend, keys, mark.clone()))
    }

    fn told(&self, name: &str, fault: &Fault, by: By) -> String {
        // `confirm` asks for each factory, those that are read by MCP too.
        let is_mcp = || {
            Record::read(&self.records(), name, Utc::now())
                .is_ok_and(|record| *record.road() == Road::Mcp)
        };
        let by = match by == By::Confirm && is_mcp() {
            true => By::ConfirmMcp,
            false => by,
        };
        told(&self.records(), name, fault, by)
    }

    /// The end of each command here, however it ended: says that keys may be left at `name`,
    /// where none of the faults `shown` tells of one. At a release without the interface no
    /// key is good, and the pass and the doctor are silent too.
    fn says_left(&self, name: &str, shown: &[Fault], say: &mut impl FnMut(&str)) {
        if let Some(f) = self.s.factories.get(name)
            && !self.is_without(f)
            && let Some(left) = keys_left(&self.records(), name, shown)
        {
            say(&left);
        }
    }

    /// Whether `f` is read by MCP and its release has no read interface.
    fn is_without(&self, f: &settings::Factory) -> bool {
        provision::create::before_the_reads(&f.tag)
            && Record::read(&self.records(), &f.name, Utc::now())
                .is_ok_and(|record| *record.road() == Road::Mcp)
    }

    /// The factory's machine is at the address that the host itself reads at.
    fn at_home(&self, name: &str) -> Result<Option<SocketAddr>, String> {
        let on = Target::of(name).map_err(|e| e.to_string())?;
        let held = provision::address_held(self.machines, &on);
        let held = held.map_err(|e| format!("factory {name}: the host does not say {e}"))?;
        Ok(held.map(|at| SocketAddr::from((at, PORT))))
    }

    /// A command as the factory's user, who has units of their own.
    fn as_factory(&self, name: &str, words: &[&str]) -> Result<(Target, Run), String> {
        let on = Target::of(name).map_err(|e| e.to_string())?;
        let user = UserName::new(self.user()).map_err(|e| e.to_string())?;
        let ids = self.machines.ids(&on, &user).map_err(|e| e.to_string())?;
        let who = Who::User {
            name: user,
            session: Some(ids.uid),
        };
        let command = GuestCommand::new(words[0], &words[1..]).map_err(|e| e.to_string())?;
        Ok((on, Run::new(who, command, ASK_BOUND)))
    }

    /// `industry read on NAME`: leads the reads of a factory to HTTPS. Its record
    /// says MCP until the last step, so its readers read on as before whatever
    /// stops this.
    pub async fn on(
        &self,
        name: &str,
        yes: Option<&str>,
        ask: Ask<'_>,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let mut shown = Vec::new();
        let done = self.led(name, yes, ask, say, &mut shown).await;
        self.says_left(name, &shown, say);
        done
    }

    async fn led(
        &self,
        name: &str,
        yes: Option<&str>,
        mut ask: Ask<'_>,
        say: &mut impl FnMut(&str),
        shown: &mut Vec<Fault>,
    ) -> Result<(), String> {
        let f = self.factory(name)?;
        let again = format!("sudo industry read on {name}");
        if super::is_https(self.l, name) {
            say(&format!("factory {name} is read over HTTPS already"));
            return self.list(But::None, say);
        }
        let ways = self.look(name).await?;
        let keys = self.keys();
        let host = self.host(&keys)?;
        let (mut stands, mut is_started) = ("nothing was changed", false);
        let offer = match host.first_offer(name).await {
            // Its server never ran: it makes the first certificate itself.
            Err(Fault::NoCertificate) => {
                let what = format!(
                    "{name} has no certificate yet: its read server makes one when it starts for \
                     the first time"
                );
                let Some(ask) = ask.as_mut().filter(|_| yes.is_none()) else {
                    return Err(format!(
                        "{stands}: {what}, and there is no pin to say yes to before. Run it at a \
                         terminal, without --yes"
                    ));
                };
                say(&format!(
                    "{what}. It has no key either, so it answers nobody"
                ));
                if !ask(&format!("start the read server of {name}?")) {
                    return Err(format!("{stands}, as the answer was not yes"));
                }
                self.start(name, ways.host, By::On, say).await?;
                stands = "the read server runs and answers nobody, and nothing else was changed";
                is_started = true;
                host.first_offer(name).await
            }
            offer => offer,
        };
        let offer = offer.map_err(|e| self.told(name, &e, By::On))?;
        if !is_started && let Some(why) = self.may_be_old(name)? {
            let then = format!("{again} at a terminal, without --yes");
            self.is_as_it_was((name, why), yes, &mut ask, stands, &then, say)?;
        }
        let pin = offer.pin().as_str();
        say(&format!("{name} serves a certificate with the pin {pin}"));
        say(&format!(
            "it was made at {} and is good until {}",
            time(offer.made()),
            time(offer.ends())
        ));
        let question = format!(
            "read {name} over HTTPS from now on, where this certificate is shown, and never by \
             MCP when that fails?"
        );
        agreed(pin, yes, &mut ask, &question, stands)?;
        // The unit before any key: with a key made first, an hour that goes by
        // before the start would need a person's word to open the port.
        if !is_started {
            self.start(name, ways.host, By::On, say).await?;
        }
        let led = async {
            self.list(But::With(name), say)?;
            self.way_in(ways.forward, &again, say).await?;
            let of = asked(name, f, ways.host);
            let passed = host.begin_https(&of, &offer, ways.forward).await;
            // The first, and with it each key that may be left there by it.
            let mut faults = passed.faults.into_iter();
            shown.extend(faults.next());
            shown.extend(faults.filter(Fault::is_of_a_key_left));
            let lines: Vec<String> = shown.iter().map(|f| self.told(name, f, By::On)).collect();
            match lines.is_empty() {
                true => Ok(()),
                false => Err(once(lines).join("\n")),
            }
        };
        let led = led.await;
        // By the record as it is now. An hourly pass may have written the list
        // in between.
        let listed = self.list(But::None, say);
        led.map_err(|why| match super::is_https(self.l, name) {
            // The record stands, and it is not sure that it is on the disk.
            true => format!("{name} is read over HTTPS from now on. {why}"),
            false => format!("{name} is read by MCP as before. {why}"),
        })?;
        listed?;
        say(&format!("factory {name} is read over HTTPS from now on"));
        Ok(())
    }

    /// Err unless a person says that the state of `name` is no old one, which it may be
    /// for `why`. `stands` is what is true then, and `then` the command that goes on
    /// once the steps for an old state are done.
    fn is_as_it_was(
        &self,
        (name, why): (&str, &str),
        yes: Option<&str>,
        ask: &mut Ask<'_>,
        stands: &str,
        then: &str,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        say(&format!("{name}: {why}"));
        let question = format!(
            "is {name} as it was, and was its machine never restored, copied or on a release \
             before 2.4 since it had this certificate?"
        );
        // A pin says nothing of this, so --yes is no answer.
        let ask = ask.as_mut().filter(|_| yes.is_none());
        if ask.is_some_and(|ask| ask(&question)) {
            return Ok(());
        }
        let wrong = format!("{stands}, as its state may be an old one: {why}");
        let steps = steps_of_old(name, self.user());
        let next = format!("{steps}; then {then}. Where it is as it was, that command alone");
        Err(line(name, &wrong, &next))
    }

    /// Why the state of a factory that has a certificate may be an old one. Within its
    /// first hour the factory itself does not see that. Its read server must not run,
    /// and nobody may confirm it, before a person has said what it is.
    fn may_be_old(&self, name: &str) -> Result<Option<&'static str>, String> {
        if Record::was_led_back(&self.records(), name, Utc::now()) {
            return Ok(Some(
                "it was read over HTTPS until this host went back to an older release, and may \
                 have gone back too",
            ));
        }
        Ok((self.unit(name)?.state != "active")
            .then_some("it has had its certificate from before, and its read server does not run"))
    }

    fn list(&self, but: But<'_>, say: &mut impl FnMut(&str)) -> Result<(), String> {
        let said = write_list(self.l, self.machines, but, Utc::now())?;
        said.iter().for_each(|line| say(line));
        Ok(())
    }

    /// What must stand before a factory's first step to HTTPS. Nothing is
    /// changed.
    async fn look(&self, name: &str) -> Result<Ways, String> {
        let shown = self.s.workshop.as_ref().map_or(&[][..], |w| &w.factories);
        if !shown.iter().any(|f| f == name) {
            return Err(line(
                name,
                "nothing reads it by its read port, as it is not in [workshop] factories",
                "none is needed",
            ));
        }
        match Factory::new(self.backend, name).api_outcome().await {
            ApiOutcome::Named(api) if api.has(FEATURE) => {}
            ApiOutcome::Named(_) => {
                return Err(line(
                    name,
                    "the release that it runs has no read interface",
                    &format!("sudo industry factory upgrade {name}, to a release that has it"),
                ));
            }
            // The factory's words in it stand in quotes already.
            ApiOutcome::Silent(why) | ApiOutcome::Broken(why) => {
                let wrong = format!(
                    "it does not say which release it runs: {}",
                    redact::mask(&why)
                );
                let next =
                    format!("sudo industry factory start {name}, where its machine does not run");
                return Err(line(name, &wrong, &then_on(name, &next)));
            }
        }
        let (bridge, _) = settings::bridge::bridge(self.s)?;
        let host = match self.at_home(name)? {
            Some(at) if !is_taken(bridge, at) => at,
            Some(at) => {
                let wrong = format!(
                    "its machine is held to {}, which the settings give to another",
                    at.ip()
                );
                return Err(line(name, &wrong, &anew(name)));
            }
            None => {
                let wrong = "its machine is not held to one address";
                return Err(line(name, wrong, &anew(name)));
            }
        };
        if !self.is_set(name)? {
            return Err(line(name, &unset(), &anew(name)));
        }
        self.workshop_is_ready()?;
        Ok(Ways {
            host,
            forward: SocketAddr::from((bridge, READ_FORWARD_PORT)),
        })
    }

    /// Whether the factory's own settings switch its read server on. The file has
    /// its secrets, so it is looked at there and nothing of it comes out.
    fn is_set(&self, name: &str) -> Result<bool, String> {
        let file = format!("/home/{}/.config/tehas/env", self.user());
        // Each word that the factory takes for on.
        let want = format!("{SETTING}=(on|1)");
        let (on, run) = self.as_factory(name, &["grep", "-qxE", "--", &want, &file])?;
        let ran = self.machines.exec(&on, &run).map_err(|e| e.to_string())?;
        match ran.ended {
            Ended::Exit(0) => Ok(true),
            Ended::Exit(1) => Ok(false),
            _ => Err(format!(
                "factory {name}: whether its settings have {SETTING}=on could not be read"
            )),
        }
    }

    /// The workshop's part, which `workshop create` and `init` make.
    fn workshop_is_ready(&self) -> Result<(), String> {
        if !fence::runs(self.r) {
            return Err(format!(
                "the workshop's container does not run, and it is what reads the factories. \
                 {NEXT}sudo industry workshop create"
            ));
        }
        let problems = super::doctor::workshop_problems(self.r, self.machines, self.l);
        if let Some(problem) = problems.into_iter().next() {
            return Err(problem);
        }
        let there = |unit: &&str| self.l.units().join(unit).exists();
        match READ_PASS.iter().all(there) {
            true => Ok(()),
            false => Err(format!(
                "the units of the hourly pass are not on this host. {NEXT}sudo industry init \
                 --units-only"
            )),
        }
    }

    /// Starts the read server of `name` and waits until its port, `at`, takes a
    /// connection and keeps it. One that ends instead has the factory's own words on it. One
    /// that ran before is started by nothing here, so where it does not answer the step is
    /// the restart.
    async fn start(
        &self,
        name: &str,
        at: SocketAddr,
        by: By,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let began = Instant::now();
        let words = argv_owners::systemd_user_argv("enable", &["--now"], &[UNIT]);
        let (_, run) = self.as_factory(name, &words)?;
        let what = format!("start the read server of {name}");
        let start = Step::machine(&what, name, MachineAct::Exec(run)).within(START)?;
        run_steps(self.r, &[start], say).map_err(|why| redact::mask(&why))?;
        // A start that failed, by systemd's count of them, with its status.
        let mut fell: Option<(String, String)> = None;
        let ended = loop {
            if takes(at, self.waits.step).await {
                return Ok(());
            }
            let unit = self.unit(name)?;
            let runs = unit.state == "active";
            match unit.state.as_str() {
                "failed" | "inactive" => break Some(unit.status),
                // systemd starts it again after five seconds, for ever, and no start that
                // is still on its way is here. One fault may pass, such as a lock that is
                // held: the second is the end.
                "activating" if unit.is_down => match &fell {
                    Some((count, _)) if *count != unit.restarts => break Some(unit.status),
                    _ => fell = Some((unit.restarts, unit.status)),
                },
                _ => {}
            }
            if began.elapsed() > self.waits.serves {
                // One that runs by now did end once, and that is not why nobody answers. The
                // end is kept until here all the same: a server that lives for some seconds
                // before each end is seen running in between, and its second end counts.
                break fell.filter(|_| !runs).map(|(_, status)| status);
            }
            sleep(self.waits.step).await;
        };
        let again = by.waits_for(name);
        // What its files show has a step of its own, which the same command is not.
        let keys = self.keys();
        match self.host(&keys)?.hinders(name, Opening::Ended).await {
            // Another status is none that a broken file gives.
            Err(Fault::CertBroken) if ended.as_deref() != Some(SETTINGS) => {}
            Err(fault) if !may_pass(&fault) || fault == Fault::PortShut(PortWord::Clock) => {
                return Err(self.told(name, &fault, by));
            }
            _ => {}
        }
        if ended.is_some() && self.is_set(name) == Ok(false) {
            let next = format!("{}, then {again}", anew(name));
            return Err(line(name, &unset(), &next));
        }
        let (why, next) = match ended {
            Some(status) => {
                // A start writes to the factory's disk, and says 1 where it cannot. The
                // factory's own words may have nothing of it.
                let look = match status == FAILED {
                    true => format!("{THERE}: df -h, as its disk may be full; "),
                    false => String::new(),
                };
                (
                    format!("its read server ended with {status}"),
                    format!("{look}put that right, then {again}"),
                )
            }
            None => (DEAF.to_owned(), restart(Some(&again))),
        };
        let words = self.says(name, began).await;
        Err(line(name, &format!("{why}. {words}"), &next))
    }

    /// Whether the port of a read server that runs answers. The pass sends a person to
    /// `confirm` for one that does not, and there is nothing to confirm or to start.
    async fn answers(&self, name: &str) -> Result<(), String> {
        let Some(at) = self.at_home(name)? else {
            let wrong = "its machine is not held to one address";
            return Err(line(name, wrong, &anew(name)));
        };
        match takes(at, self.waits.step).await {
            true => Ok(()),
            false => Err(line(name, DEAF, &restart(None))),
        }
    }

    /// What systemd says of the factory's read server.
    fn unit(&self, name: &str) -> Result<Unit, String> {
        let ask = [
            "--property=ActiveState",
            "--property=SubState",
            "--property=NRestarts",
            "--property=ExecMainStatus",
        ];
        let words = argv_owners::systemd_user_argv("show", &ask, &[UNIT]);
        let (on, run) = self.as_factory(name, &words)?;
        let run = Run {
            keep: provision::Keep::UpTo(4096),
            ..run
        };
        let ran = self.machines.exec(&on, &run).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&ran.stdout).into_owned();
        let of = |key: &str| {
            let value = text.lines().find_map(|l| l.strip_prefix(key));
            value.map(|v| v.trim().to_owned())
        };
        let state = of("ActiveState=").filter(|_| ran.ended.ok());
        // Printed only as a number.
        let status = of("ExecMainStatus=").and_then(|s| s.parse::<i32>().ok());
        Ok(Unit {
            state: state.ok_or_else(|| format!("factory {name}: its units could not be asked"))?,
            // Behind it comes auto-restart-queued, for a moment: the same end, with the next
            // start counted already. Taken for down, it would be a second end.
            is_down: of("SubState=").as_deref() == Some("auto-restart"),
            restarts: of("NRestarts=").unwrap_or_default(),
            status: status.map_or("no status".to_owned(), |s| s.to_string()),
        })
    }

    /// The factory's words on what is wrong with it, from a look that it took
    /// after `began`.
    async fn says(&self, name: &str, began: Instant) -> String {
        let factory = Factory::new(self.backend, name);
        let mut last = Vec::new();
        loop {
            if let Ok(status) = factory.status_read_any().await {
                last = status.reasons;
                if Duration::from_secs(status.age) < began.elapsed() {
                    break;
                }
            }
            if began.elapsed() > self.waits.says {
                break;
            }
            sleep(self.waits.step).await;
        }
        match last.is_empty() {
            true => format!("The factory does not say why; the unit is {UNIT}, of its user"),
            false => {
                let words: Vec<String> = last.iter().take(5).map(|why| quoted(why)).collect();
                format!("The factory's words: {}", words.join(", "))
            }
        }
    }

    /// Starts the forwarder and the hourly pass, which stand on the host unread
    /// until a person's first yes, and sees that the workshop's container reaches
    /// the forwarder.
    async fn way_in(
        &self,
        at: SocketAddr,
        again: &str,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let read = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
        let on = |unit| argv_owners::systemd_argv("enable", &["--now"], unit);
        let steps = [
            step("systemd: read the units", &read),
            step("start the way to the read ports", &on(READ_FORWARD)),
            step("start the hourly pass over the reads", &on(READ_PASS[0])),
        ];
        run_steps(self.r, &steps, say)?;
        let (ip, port) = (at.ip().to_string(), at.port().to_string());
        let knock = [
            "timeout",
            "5",
            "bash",
            "-c",
            "exec 3<>\"/dev/tcp/$0/$1\"",
            &ip,
            &port,
        ];
        let knock = machine::root(&knock)?;
        let began = Instant::now();
        while !machine::holds(self.r, Service::Workshop, &knock) {
            if began.elapsed() > self.waits.serves {
                return Err(format!(
                    "the workshop's container does not reach {at}, where {READ_FORWARD} listens. \
                     {NEXT}look at journalctl -u {READ_FORWARD}, then {again}"
                ));
            }
            sleep(self.waits.step).await;
        }
        Ok(())
    }

    /// `industry read learn NAME`: a certificate that the record does not know,
    /// by a person's yes.
    pub async fn learn(
        &self,
        name: &str,
        yes: Option<&str>,
        ask: Ask<'_>,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let learned = self.learned(name, yes, ask, say).await;
        // It asks for no key and removes none.
        self.says_left(name, &[], say);
        learned
    }

    async fn learned(
        &self,
        name: &str,
        yes: Option<&str>,
        mut ask: Ask<'_>,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let f = self.factory(name)?;
        let keys_next = format!("sudo industry read keys {name}");
        let keys = self.keys();
        let host = self.host(&keys)?;
        let offer = host.offer(name).await;
        let offer = offer.map_err(|e| self.told(name, &e, By::Learn))?;
        if offer.is_held() {
            say(&line(
                name,
                "its record has the certificate that it serves, and no other",
                &format!("{keys_next}, where its readers do not read all the same"),
            ));
            return Ok(());
        }
        match offer.held() {
            [] => say(&format!(
                "the record of {name} trusts no certificate any more"
            )),
            held => held.iter().for_each(|pin| {
                say(&format!(
                    "the record of {name} has the pin {}, good until {}",
                    pin.pin().as_str(),
                    time(pin.ends())
                ));
            }),
        }
        say(&format!(
            "it agreed with the factory last at {}",
            time(offer.compared())
        ));
        let pin = offer.pin().as_str();
        say(&format!("the factory serves the pin {pin} now"));
        say(&format!(
            "that certificate was made at {} and is good until {}",
            time(offer.made()),
            time(offer.ends())
        ));
        say(
            "a factory gets another certificate by itself only through this host. Say yes only \
             when you know who made this one, and why",
        );
        let question = format!("trust this certificate of {name}, and no other?");
        agreed(pin, yes, &mut ask, &question, "nothing was changed")?;
        let Some(at) = self.at_home(name)? else {
            let wrong = "its machine is not held to one address, so nothing was changed";
            return Err(line(name, wrong, &anew(name)));
        };
        let passed = host.learn(&asked(name, f, at), &offer).await;
        self.did(name, &passed, say);
        // A key that was removed at the factory shows only when it is used, and
        // whoever made another certificate has mostly removed the keys too.
        if passed.did.contains(&Did::Compared) {
            say(&line(
                name,
                "its readers read again with the keys they have",
                &keys_next,
            ));
            return Ok(());
        }
        let Some(fault) = passed.faults.first() else {
            return Ok(());
        };
        let said = self.told(name, fault, By::Learn);
        if !passed
            .did
            .iter()
            .any(|did| matches!(did, Did::PinLearned(_)))
        {
            return Err(match said.contains(&keys_next) {
                true => said,
                false => format!("{said}, then {keys_next}"),
            });
        }
        let (wrong, next) = said.split_once(NEXT).unwrap_or((&said, ""));
        let then = match next.contains(&keys_next) {
            true => String::new(),
            false => format!(", then {keys_next}"),
        };
        Err(format!(
            "{wrong}The readers of {name} are stopped until its port has shown that certificate. \
             {NEXT}{next}{then}"
        ))
    }

    fn did(&self, name: &str, passed: &Passed, say: &mut impl FnMut(&str)) {
        for did in passed.did.iter().filter(|did| **did != Did::Compared) {
            say(&format!("factory {name}: {did}"));
        }
    }

    /// `industry read keys NAME`: a new key for each reader.
    pub async fn renew(&self, name: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
        let mut shown = Vec::new();
        let done = self.renewed(name, say, &mut shown).await;
        self.says_left(name, &shown, say);
        done
    }

    async fn renewed(
        &self,
        name: &str,
        say: &mut impl FnMut(&str),
        shown: &mut Vec<Fault>,
    ) -> Result<(), String> {
        let f = self.factory(name)?;
        let keys = self.keys();
        let host = self.host(&keys)?;
        let Some(at) = self.at_home(name)? else {
            let wrong = "its machine is not held to one address, so nothing was changed";
            return Err(line(name, wrong, &anew(name)));
        };
        let passed = host.renew_keys(&asked(name, f, at)).await;
        self.did(name, &passed, say);
        // A certificate that waits and that nobody here asked for hinders no reader.
        let (hints, faults): (Vec<&Fault>, Vec<&Fault>) =
            passed.faults.iter().partition(|fault| needs_nothing(fault));
        let told = |fault: &Fault| self.told(name, fault, By::Keys);
        hints.into_iter().for_each(|fault| say(&told(fault)));
        let faults = once(faults.into_iter().map(told).collect());
        shown.extend(passed.faults);
        match faults.is_empty() {
            true => {
                say(&format!(
                    "factory {name}: each of its readers has a new key and read with it"
                ));
                Ok(())
            }
            false => Err(faults.join("\n")),
        }
    }

    /// `industry read first NAME`: a record for a factory whose own was lost. It
    /// says MCP, which is a step back that a person alone takes.
    pub async fn first(
        &self,
        name: &str,
        ask: Ask<'_>,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let done = self.recorded_first(name, ask, say).await;
        self.says_left(name, &[], say);
        done
    }

    async fn recorded_first(
        &self,
        name: &str,
        ask: Ask<'_>,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        self.factory(name)?;
        let stands = "nothing was changed";
        let found = Record::read(&self.records(), name, Utc::now()).map(|r| r.road().clone());
        let names = known(self.l).map_err(|e| {
            format!(
                "{e}. {NEXT}move that file to another folder, then sudo industry read first {name}"
            )
        })?;
        let is_known = names.is_some();
        match &found {
            Ok(_) if is_known => {
                let road = if super::is_https(self.l, name) {
                    "HTTPS"
                } else {
                    "MCP"
                };
                say(&format!(
                    "factory {name} has a sound record, by which it is read by {road}"
                ));
                return Ok(());
            }
            Ok(_) | Err(RecordError::Missing) => {}
            Err(e) => return Err(self.told(name, &Fault::Record(e.clone()), By::First)),
        }
        if !is_known {
            say(&format!(
                "{} was lost: from it this host tells a factory that never had a record from one \
                 whose record was lost. It is written with each factory of the settings",
                self.l.read_known().display()
            ));
        }
        if found.is_err() {
            say(&format!(
                "factory {name} gets a record that says MCP: it is read as before 2.4, without \
                 HTTPS, until sudo industry read on {name}"
            ));
        }
        let Some(ask) = ask else {
            return Err(format!("{stands}, as {NOBODY}"));
        };
        if !ask(&format!("write that for {name}?")) {
            return Err(format!("{stands}, as the answer was not yes"));
        }
        let names = self.s.factories.keys().map(String::as_str);
        write_first(self.l, name, names).await?;
        self.list(But::None, say)?;
        say(&format!(
            "written for {name}. {}",
            server_goes_on("its read server")
        ));
        Ok(())
    }

    /// `industry read confirm`: each factory whose read port waits for a person,
    /// one question for each. Industry never answers it.
    pub async fn confirm(&self, ask: Ask<'_>, say: &mut impl FnMut(&str)) -> Result<(), String> {
        let mut shown = BTreeMap::new();
        let done = self.confirmed(ask, say, &mut shown).await;
        for name in self.s.factories.keys() {
            let shown = shown.get(name).map_or(&[][..], Vec::as_slice);
            self.says_left(name, shown, say);
        }
        done
    }

    /// Gives in `shown` the faults of each factory that have a line.
    async fn confirmed(
        &self,
        mut ask: Ask<'_>,
        say: &mut impl FnMut(&str),
        shown: &mut BTreeMap<String, Vec<Fault>>,
    ) -> Result<(), String> {
        let keys = self.keys();
        let host = self.host(&keys)?;
        let (mut left, mut waited) = (Vec::new(), false);
        for (name, f) in &self.s.factories {
            let is_mcp = Record::read(&self.records(), name, Utc::now())
                .is_ok_and(|record| *record.road() == Road::Mcp);
            if self.is_without(f) {
                continue;
            }
            let told = |fault| self.told(name, &fault, By::Confirm);
            let shown = shown.entry(name.clone()).or_default();
            let done = match host.port(name).await {
                Ok(Port::Stood(stood)) => {
                    waited = true;
                    // What a yes does not mend comes before the question.
                    match host.hinders(name, Opening::Confirm).await {
                        Ok(()) => match self.switched_off(name) {
                            Some(why) => Err(why),
                            None => self.stood(&host, f, stood, &mut ask, say, shown).await,
                        },
                        Err(fault) => Err(told(fault)),
                    }
                }
                // Nobody reads one over MCP at its read port.
                _ if is_mcp => continue,
                Ok(Port::Open) => match self.unit(name) {
                    Ok(unit) if unit.state != "active" => {
                        waited = true;
                        match host.hinders(name, Opening::Start).await {
                            Ok(()) => match self.switched_off(name) {
                                Some(why) => Err(why),
                                None => self.off(f, &mut ask, say, shown).await,
                            },
                            Err(fault) => Err(told(fault)),
                        }
                    }
                    Ok(_) => self.answers(name).await,
                    Err(why) => Err(why),
                },
                Ok(Port::WaitsForClock) => Err(told(Fault::PortShut(PortWord::Clock))),
                Ok(Port::Unknown) => Err(told(Fault::PortShut(PortWord::Unknown))),
                Err(fault) => Err(told(fault)),
            };
            left.extend(done.err());
        }
        if !waited && left.is_empty() {
            say("no factory's read port waits for an answer");
        }
        match left.is_empty() {
            true => Ok(()),
            false => Err(left.join("\n")),
        }
    }

    /// Why the read server of `name` is not to be started, where the factory's settings
    /// have it off. A start would enable its unit, which a person who switched reading off
    /// has disabled. Settings that cannot be read stop nothing: the start tells of them.
    fn switched_off(&self, name: &str) -> Option<String> {
        (self.is_set(name) == Ok(false)).then(|| {
            let wrong = format!(
                "{}, so nothing was started. Where reading was switched off on purpose, leave it so",
                unset()
            );
            line(name, &wrong, &format!("{}, then sudo industry read confirm", anew(name)))
        })
    }

    /// One factory that stood.
    async fn stood(
        &self,
        host: &Host<'_, B, ContainerKeys<'_, M>>,
        f: &settings::Factory,
        stood: Stood,
        ask: &mut Ask<'_>,
        say: &mut impl FnMut(&str),
        shown: &mut Vec<Fault>,
    ) -> Result<(), String> {
        let name = &f.name;
        let mut what = format!("factory {name}: its read port is shut, ");
        let since = stood.since().map(time);
        let _ = match (stood.word(), since, stood.stood_for()) {
            (_, Some(since), Some(span)) => write!(
                what,
                "as its read server stood from {since} on, for {}",
                long(span)
            ),
            (PortWord::Ahead, Some(since), None) => write!(
                what,
                "as the time that its read server wrote last, {since}, lies ahead"
            ),
            _ => write!(what, "and since when its read server stood is not known"),
        };
        say(&what);
        say(&format!(
            "if the machine of {name} was restored, copied or brought back from an older release, \
             keys that were removed work there again, and it is not to be opened by a yes"
        ));
        let Some(ask) = ask else {
            return Err(format!(
                "factory {name}: nothing was confirmed, as {NOBODY}"
            ));
        };
        let question = format!(
            "was the machine of {name} only switched off, and is its state the last one it had?"
        );
        if !ask(&question) {
            return Err(line(
                name,
                "nothing was confirmed, as the answer was not yes",
                &format!(
                    "where it was restored, copied or brought back, {}; then {}",
                    steps_of_old(name, self.user()),
                    match super::is_https(self.l, name) {
                        true => format!(
                            "sudo industry read confirm, which starts its read server, and sudo \
                             industry read learn {name}"
                        ),
                        // No confirm starts the server of one that is read by MCP and
                        // does not stand.
                        false =>
                            format!("sudo industry read on {name}, which starts its read server"),
                    }
                ),
            ));
        }
        let done = host.confirm(stood, Answer::OnlyOff).await;
        done.map_err(|e| self.told(name, &e, By::Confirm))?;
        self.up(f, say, shown).await
    }

    /// One factory whose port may open and whose read server does not run.
    async fn off(
        &self,
        f: &settings::Factory,
        ask: &mut Ask<'_>,
        say: &mut impl FnMut(&str),
        shown: &mut Vec<Fault>,
    ) -> Result<(), String> {
        let name = &f.name;
        say(&format!(
            "factory {name}: its read server does not run, and nothing keeps its port shut"
        ));
        if ask.is_none() {
            return Err(format!("factory {name}: nothing was started, as {NOBODY}"));
        }
        // Within the hour the factory itself does not see that its state is an old one.
        if let Some(why) = self.may_be_old(name)? {
            let then = "sudo industry read confirm";
            self.is_as_it_was((name, why), None, ask, "nothing was started", then, say)?;
        }
        let Some(ask) = ask else {
            return Ok(());
        };
        if !ask(&format!("start the read server of {name}?")) {
            return Err(format!(
                "factory {name}: nothing was started, as the answer was not yes"
            ));
        }
        self.up(f, say, shown).await
    }

    /// Starts the read server of `f` after a person's yes, and where it is read
    /// over HTTPS looks at once whether its readers read.
    async fn up(
        &self,
        f: &settings::Factory,
        say: &mut impl FnMut(&str),
        shown: &mut Vec<Fault>,
    ) -> Result<(), String> {
        let name = &f.name;
        let Some(at) = self.at_home(name)? else {
            let wrong = "its machine is not held to one address, so its read server is not started";
            return Err(line(name, wrong, &anew(name)));
        };
        // Once confirmed one of MCP stands no more, and only `read on` starts it.
        let by = match super::is_https(self.l, name) {
            true => By::Confirm,
            false => By::On,
        };
        self.start(name, at, by, say).await?;
        if !super::is_https(self.l, name) {
            say(&line(
                name,
                "its read server runs",
                &format!("sudo industry read on {name}"),
            ));
            return Ok(());
        }
        let keys = self.keys();
        let passed = self.host(&keys)?.pass(&asked(name, f, at)).await;
        self.did(name, &passed, say);
        // What passes by itself fails no command that did its work.
        let is_read = passed.did.contains(&Did::Compared);
        let wants = |fault: &&Fault| !is_read || !may_pass(fault);
        match passed.faults.iter().find(wants) {
            Some(fault) => {
                shown.push(fault.clone());
                Err(self.told(name, fault, By::Confirm))
            }
            None => {
                shown.extend(passed.faults.iter().cloned());
                let left = passed.faults.iter();
                left.for_each(|fault| say(&self.told(name, fault, By::Confirm)));
                say(&format!(
                    "factory {name}: its read server runs, and it was read"
                ));
                Ok(())
            }
        }
    }
}

fn unset() -> String {
    format!("its settings do not have {SETTING}=on")
}

pub(super) fn asked<'a>(name: &'a str, f: &'a settings::Factory, at: SocketAddr) -> Asked<'a> {
    Asked {
        name,
        repo: &f.repo,
        at: Some(at),
    }
}

/// Whether the settings give the address of `at` to another machine.
fn is_taken(bridge: Ipv4Addr, at: SocketAddr) -> bool {
    matches!(at.ip(), std::net::IpAddr::V4(at) if settings::bridge::is_fixed(bridge, at))
}

/// Writes a record of MCP for `factory`, whose own is not there. Where the names
/// of those that ever had one were lost too, all of `settings` count as such: no
/// other factory's lost record is made anew by it.
async fn write_first<'a>(
    l: &Layout,
    factory: &str,
    settings: impl Iterator<Item = &'a str>,
) -> Result<(), String> {
    let folder = l.read_records();
    folders(l)?;
    let held = Writing::take(&folder, factory).await;
    let held = held.map_err(|e| told(&folder, factory, &Fault::Record(e), By::First))?;
    let _list = lock(l)?;
    let mut names = match known(l)? {
        Some(names) => names,
        None => settings.map(str::to_owned).chain(recorded(l)?).collect(),
    };
    names.insert(factory.to_owned());
    // The name first: cut off after it, the record is still one that was lost.
    put_known(l, &names)?;
    match Record::first_mcp(&held, Before::MayHaveKeys, Utc::now()) {
        Ok(()) | Err(RecordError::Stands) => Ok(()),
        Err(e) => Err(told(&folder, factory, &Fault::Record(e), By::First)),
    }
}
