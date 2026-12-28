//! What root does for the factories' reads: round a `factory` command, whose
//! work itself runs as the industry user while the records are root's, and in
//! the `read` commands.

use std::path::Path;

use provision::create::{OnProject, Runner};
use provision::layout::Layout;
use provision::{Incus, MachineState, Target};
use service_containers::{
    ReadListBut as But, first_records, is_https, leave_reads, moved_back, reads_gone,
    write_read_list,
};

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
                if !leaves || !is_https(l, name) {
                    return Ok(Reads::Nothing);
                }
                // Its line goes first. The reads stop here, and are led to MCP
                // only once the factory itself says that it has moved.
                let but = But::Without(name);
                write_read_list(l, &machine.on().machines(), but, chrono::Utc::now())?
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
                true => moved_back(l, &on.machines(), &backend, name).await,
                false => reads_gone(l, &on.machines(), name).await.map_err(|e| {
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
    if is_https(l, name) && machine.on().machines().exists(&on) == Ok(false) {
        return Err(format!(
            "there is no machine of {name}, and the host has a record of how one was read over \
             HTTPS. Clear what is left of it first: sudo industry factory destroy {name} \
             --delete-disk, then run this again"
        ));
    }
    // Before there is a machine to read. It is nothing for a factory that ever
    // had a record, and what stops it stops no create: its reads stop, and the
    // doctor says so.
    first_records(l, [name]).iter().for_each(|line| say(line));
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
        leave_reads(&on, &machines, l, workshop, &backend, mark, &mut say).await
    })
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, Utc};
    use factory_read::{
        Cert, CertPin, HttpsRoad, KeyId, Keys, Pinned, Record, RecordError, Road, Writing,
    };

    use super::*;

    const NAME: &str = "acme-web";

    /// A host with the example's settings, whose factory runs a release without
    /// the read interface.
    fn host() -> (testing::TestDir, Layout) {
        let dir = testing::TestDir::new("industry-reads");
        std::fs::create_dir_all(dir.join("var/lib")).unwrap();
        let l = Layout::under(&dir);
        (dir, l)
    }

    fn settings() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example")
    }

    fn before(l: &Layout, line: &str) -> Reads {
        let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
        Reads::before(l, &settings(), &words).unwrap()
    }

    fn road(l: &Layout) -> Result<Road, RecordError> {
        Record::read(&l.read_records(), NAME, Utc::now()).map(|r| r.road().clone())
    }

    fn to_https(l: &Layout) {
        let id = |n: u8| KeyId::new(&format!("0000000{n}")).unwrap();
        let now = chrono::DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let cert = Cert {
            pin: CertPin::new(&"0a".repeat(32)).unwrap(),
            made: now,
            ends: now + TimeDelta::days(90),
            certificate: "made up".to_owned(),
        };
        let road = HttpsRoad {
            at: "192.0.2.1:8483".parse().unwrap(),
            pin: Pinned::take(&cert, now).ok(),
            waiting: None,
            keys: Keys {
                watch: id(1),
                console: id(2),
                session: id(3),
            },
            compared: now,
        };
        let held = Writing::take_now(&l.read_records(), NAME).unwrap();
        Record::https(NAME, road).write(&held, now).unwrap();
    }

    /// The first record is there before the work begins, and a second create
    /// writes none.
    #[test]
    fn a_create_gives_a_factory_its_first_record() {
        let (_dir, l) = host();
        assert!(matches!(before(&l, "create acme-web"), Reads::Nothing));
        assert_eq!(road(&l), Ok(Road::Mcp));
        std::fs::remove_file(l.read_records().join("acme-web.json")).unwrap();
        assert!(matches!(before(&l, "create acme-web"), Reads::Nothing));
        assert_eq!(road(&l), Err(RecordError::Missing));
        // Another word, and a factory of no settings, get none.
        let (_dir, l) = host();
        for line in [
            "drain acme-web",
            "create no-such",
            "status",
            "upgrade no-such",
        ] {
            assert!(matches!(before(&l, line), Reads::Nothing), "{line}");
        }
        assert!(!l.read_records().exists());
    }

    /// Only a move of a factory over HTTPS to a release without it takes its line
    /// away, and nothing has led its reads to MCP then.
    #[test]
    fn a_move_to_a_release_without_the_interface_takes_the_line_away_first() {
        let (_dir, l) = host();
        before(&l, "create acme-web");
        let back = "upgrade acme-web --tag v2.3.1";
        assert!(matches!(before(&l, back), Reads::Nothing));
        to_https(&l);
        let line = "acme-web.incus 192.0.2.21:8083\n";
        std::fs::write(l.read_factories(), line).unwrap();
        for stays in [
            "upgrade acme-web --tag v2.4.1",
            "upgrade acme-web --tag main",
        ] {
            assert!(matches!(before(&l, stays), Reads::Nothing), "{stays}");
            assert_eq!(std::fs::read_to_string(l.read_factories()).unwrap(), line);
        }
        // The tag of the file counts where none is given.
        for goes in [back, "upgrade acme-web"] {
            std::fs::write(l.read_factories(), line).unwrap();
            assert!(matches!(before(&l, goes), Reads::Back(_)), "{goes}");
            assert_eq!(std::fs::read_to_string(l.read_factories()).unwrap(), "");
            assert!(matches!(road(&l), Ok(Road::Https(_))), "{goes}");
        }
        assert!(matches!(
            before(&l, "destroy acme-web --delete-disk"),
            Reads::Destroy(_)
        ));
    }

    /// A destroy that did not go through forgets nothing.
    #[test]
    fn a_failed_destroy_leaves_the_record() {
        let (_dir, l) = host();
        before(&l, "create acme-web");
        let reads = before(&l, "destroy acme-web --delete-disk");
        reads.after(&l, false).unwrap();
        assert_eq!(road(&l), Ok(Road::Mcp));
        // One over MCP has nothing in the container and no line.
        before(&l, "destroy acme-web --delete-disk")
            .after(&l, true)
            .unwrap();
        assert_eq!(road(&l), Err(RecordError::Missing));
        before(&l, "create acme-web");
        assert_eq!(road(&l), Ok(Road::Mcp));
    }
}
