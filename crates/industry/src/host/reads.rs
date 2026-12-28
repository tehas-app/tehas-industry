//! What root does for the factories' reads: round a `factory` command, whose
//! work itself runs as the industry user while the records are root's, and in
//! the `read` commands.

use std::path::Path;

use provision::create::{OnProject, Runner};
use provision::layout::Layout;
use provision::{Incus, MachineState, Target};
use service_containers::read::{self, But};

use super::cli::{say, want_project};

/// The command, as far as the reads go by it.
pub enum Reads {
    Nothing,
    /// The factory's machine is destroyed.
    Destroy(Machine),
    /// It moves to a release without the read interface.
    Back(Machine),
}

pub struct Machine {
    name: String,
    user: String,
    project: Option<String>,
}

impl Machine {
    fn on(&self) -> OnProject {
        OnProject::new(self.project.clone())
    }
}

/// The value of the flag `name` in `rest`.
fn flag<'a>(rest: &'a [String], name: &str) -> Option<&'a str> {
    let at = rest.iter().position(|word| word == name)?;
    rest.get(at + 1).map(String::as_str)
}

impl Reads {
    /// Before the command `rest`, after `factory`. An error stops it, with
    /// nothing changed. Settings that do not load are the command's to refuse.
    pub fn before(l: &Layout, dir: &Path, rest: &[String]) -> Result<Reads, String> {
        let (Some(op), Some(name)) = (rest.first(), rest.get(1)) else {
            return Ok(Reads::Nothing);
        };
        if !matches!(op.as_str(), "create" | "destroy" | "upgrade") {
            return Ok(Reads::Nothing);
        }
        let Ok(loaded) = provision::layout::load_settings(l, dir) else {
            return Ok(Reads::Nothing);
        };
        let s = &loaded.settings;
        let settings::Backend::Incus { user, .. } = &s.backend;
        let machine = Machine {
            name: name.clone(),
            user: user.clone(),
            project: want_project(flag(rest, "--project"), Some(s)),
        };
        // A factory that left the settings may still be destroyed.
        let factory = s.factories.get(name);
        match (op.as_str(), factory) {
            ("destroy", _) if settings::is_name(name) => Ok(Reads::Destroy(machine)),
            ("create", Some(_)) => {
                before_a_create(l, &machine)?;
                Ok(Reads::Nothing)
            }
            ("upgrade", Some(f)) => {
                let to = flag(rest, "--tag").unwrap_or(&f.tag);
                let leaves = provision::create::before_the_reads(to);
                if !leaves || !read::is_https(l, name) {
                    return Ok(Reads::Nothing);
                }
                // Its line goes first. The reads stop here, and are led to MCP
                // only once the factory itself says that it has moved.
                let but = But::Without(name);
                read::write_list(l, &machine.on().machines(), but, chrono::Utc::now())?
                    .iter()
                    .for_each(|line| say(line));
                Ok(Reads::Back(machine))
            }
            _ => Ok(Reads::Nothing),
        }
    }

    /// After it has ended, `well` or not.
    pub fn after(self, l: &Layout, well: bool) -> Result<(), String> {
        let (machine, back) = match self {
            Reads::Destroy(machine) if well => (machine, false),
            Reads::Back(machine) => (machine, true),
            Reads::Nothing | Reads::Destroy(_) => return Ok(()),
        };
        let (on, name) = (machine.on(), machine.name.as_str());
        let backend = Incus {
            user: machine.user.clone(),
            project: machine.project.clone(),
        };
        let said = alone(|| async {
            match back {
                true => read::moved_back(l, &on.machines(), &backend, name).await,
                false => read::gone(l, &on.machines(), name).await.map_err(|e| {
                    format!(
                        "{name} is destroyed, but the host still has how it was read: {e}. Run \
                         the same command again"
                    )
                }),
            }
        })?;
        said.iter().for_each(|line| say(line));
        Ok(())
    }
}

fn before_a_create(l: &Layout, machine: &Machine) -> Result<(), String> {
    let name = machine.name.as_str();
    let on = Target::of(name).map_err(|e| e.to_string())?;
    // Asked only where the answer counts.
    if read::is_https(l, name) && machine.on().machines().exists(&on) == Ok(false) {
        return Err(format!(
            "there is no machine of {name}, and the host has a record of how one was read over \
             HTTPS. Clear what is left of it first: sudo industry factory destroy {name} \
             --delete-disk, then run this again"
        ));
    }
    // Before there is a machine to read. It is nothing for a factory that ever
    // had a record, and what stops it stops no create: its reads stop, and the
    // doctor says so.
    read::first_records(l, [name])
        .iter()
        .for_each(|line| say(line));
    Ok(())
}

/// `work` to its end, on a runtime and a thread of its own: the caller is on a
/// runtime already, where no other can be run.
fn alone<T: Send, W: Future<Output = Result<T, String>>>(
    work: impl FnOnce() -> W + Send,
) -> Result<T, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    std::thread::scope(|s| {
        let done = s.spawn(move || runtime.block_on(work())).join();
        done.unwrap_or_else(|_| Err("the work ended early".to_owned()))
    })
}

/// `industry read leave`: takes the read interface out of this host. An upgrade
/// to a release without it runs this first, from the program that is in place.
pub fn leave(l: &Layout) -> Result<(), String> {
    let loaded = super::cli::host_settings(l)?.ok_or("init has not run on this host")?;
    let s = &loaded.settings;
    let settings::Backend::Incus { user, .. } = &s.backend;
    let project = want_project(None, Some(s));
    let backend = Incus {
        user: user.clone(),
        project: project.clone(),
    };
    let mark = factory_read::Mark::of_this_host();
    let workshop = match &s.workshop {
        Some(_) => Some(settings::bridge::bridge(s)?.0.into()),
        None => None,
    };
    alone(|| async {
        let on = OnProject::new(project);
        let machines = on.machines();
        let mut say = |line: &str| say(line);
        let mark = mark.as_ref();
        read::leave(&on, &machines, l, workshop, &backend, mark, &mut say).await
    })
}
