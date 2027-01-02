//! The made-up host that a hop runs on, and the programs that run there: the
//! host's folder with its settings, secrets and stand-ins, the loop and the
//! workshop of a release or of this tree at work on it, and what a hop says.
//! Who opens the pages is in [`super::browser`], and what stands beside this
//! tree's workshop in [`super::units`].

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use factory_read::{Before, Record, RecordError, Writing};
use provision::layout::{release_is_new, top_folder};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use testing::{Port, fake_mcp, signal, until_said};

use super::browser::Browser;
use super::units::{self, Units};
use super::{copy, read, unpack};

pub(super) use testing::WITHIN;

/// The loop's file of what it holds of each pool and factory.
pub(super) const LOOP: &str = "loop.json";

/// The bridge's address of the made-up host: a multicast one, set aside for
/// examples (RFC 6676), so no machine has it. This tree's client takes plain
/// http to a loopback or a private address alone (`net::connect`), and so
/// refuses this one before it makes a socket. For a program that did not,
/// the kernel refuses the TCP connection before anything is sent. In the hops from
/// 2.2 and 2.3 a workshop with its sockets handed over has another in its place
/// ([`Host::address`]).
pub(super) const NOWHERE: &str = "233.252.0.1";

/// How long a workshop whose session is down may take to end by itself.
pub(super) const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// What a hop says, line by line, kept until it ends: hops run side by side,
/// and the lines of one stand together.
#[derive(Clone, Default)]
pub(super) struct Said(Arc<Mutex<String>>);

impl Said {
    pub(super) fn line(&self, line: &str) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.push_str(line);
        all.push('\n');
    }

    /// One thing that held.
    pub(super) fn ok(&self, what: &str) {
        self.line(&format!("ok   {what}"));
    }

    /// All of it so far.
    pub(super) fn all(&self) -> String {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.clone()
    }
}

/// The programs of a release, or of this tree.
#[derive(Clone)]
pub(super) struct Programs {
    pub(super) name: String,
    pub(super) industry: PathBuf,
    pub(super) workshop: PathBuf,
    pub(super) millwright: PathBuf,
    /// The Interface's program, which people ask. A release before 2.3 has
    /// none here: its workshop answers them itself.
    pub(super) interface: Option<PathBuf>,
    /// The file of each, as it was when they were laid down.
    files: BTreeMap<&'static str, Laid>,
}

/// Which file one is, and that nobody wrote into it: its device and number, its size
/// and when it was last written.
type Laid = (u64, u64, u64, (i64, i64));

/// The file at `path`, or the one that a link there leads to: a process's
/// `/proc/<pid>/exe` is one to the very file it was started from.
fn laid(path: &Path) -> Result<Laid, String> {
    use std::os::unix::fs::MetadataExt;
    let of = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((of.dev(), of.ino(), of.len(), (of.mtime(), of.mtime_nsec())))
}

const INDUSTRY: &str = "industry";
const WORKSHOP: &str = "industry-workshop";
pub(super) const MILLWRIGHT: &str = "industry-millwright";
const INTERFACE: &str = "industry-interface";

impl Programs {
    /// Those of `name` that `program` gives, and the Interface's program too where
    /// people ask `by_it`.
    fn new(
        name: &str,
        by_it: bool,
        program: impl Fn(&str) -> Result<PathBuf, String>,
    ) -> Result<Programs, String> {
        let mut p = Programs {
            name: name.to_owned(),
            industry: program(INDUSTRY)?,
            workshop: program(WORKSHOP)?,
            millwright: program(MILLWRIGHT)?,
            interface: by_it.then(|| program(INTERFACE)).transpose()?,
            files: BTreeMap::new(),
        };
        let all = [
            (INDUSTRY, Some(&p.industry)),
            (WORKSHOP, Some(&p.workshop)),
            (MILLWRIGHT, Some(&p.millwright)),
            (INTERFACE, p.interface.as_ref()),
        ];
        let all = all.into_iter().filter_map(|(name, at)| Some((name, at?)));
        p.files = all
            .map(|(name, at)| Ok((name, laid(at)?)))
            .collect::<Result<_, String>>()?;
        Ok(p)
    }

    /// Err names a program that is the same in `other`, byte for byte: nobody can
    /// then tell whose it is that runs.
    pub(super) fn differ_from(&self, other: &Programs) -> Result<(), String> {
        let each = [
            (INDUSTRY, &self.industry, &other.industry),
            (WORKSHOP, &self.workshop, &other.workshop),
            (MILLWRIGHT, &self.millwright, &other.millwright),
        ];
        let program = self.interface.as_ref().zip(other.interface.as_ref());
        let program = program.map(|(a, b)| (INTERFACE, a, b));
        let bytes = |at: &Path| std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()));
        for (name, a, b) in each.into_iter().chain(program) {
            if laid(a)?.2 == laid(b)?.2 && bytes(a)? == bytes(b)? {
                return Err(format!(
                    "the {name} of {} is that of {}, byte for byte",
                    self.name, other.name
                ));
            }
        }
        Ok(())
    }

    /// Those in the `tarball` of the release `tag`, unpacked into the new
    /// folder `into`, and the Interface's program too where people ask `by_it`.
    pub(super) fn unpacked(
        tag: &str,
        tarball: &[u8],
        into: &Path,
        by_it: bool,
    ) -> Result<Programs, String> {
        std::fs::create_dir(into).map_err(|e| format!("{tag}: {e}"))?;
        let folder = match release_is_new(tag) {
            true => format!("{}/bin/", top_folder(tag)),
            false => String::new(),
        };
        let program = |name: &str| {
            let to = into.join(name);
            unpack(tarball, &format!("{folder}{name}"), &to).map(|()| to)
        };
        Programs::new(tag, by_it, program)
    }
}

/// This tree's programs, built once however many hops ask for them.
#[derive(Default)]
pub(super) struct Tree(OnceLock<Result<Programs, String>>);

impl Tree {
    pub(super) fn programs(&self, root: &Path) -> Result<Programs, String> {
        self.0.get_or_init(|| built(root)).clone()
    }
}

/// This tree's programs, from the gate's own build of every test
/// ([`xtask::quick::BUILD`]), which makes them too: after the gate's tests
/// nothing is left to build.
fn built(root: &Path) -> Result<Programs, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(&cargo)
        .args(xtask::quick::BUILD)
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{cargo}: {e}"))?;
    if !out.status.success() {
        return Err("this tree does not build".into());
    }
    let said = String::from_utf8_lossy(&out.stdout);
    let program = |name: &str| {
        xtask::quick::program(&said, name).ok_or_else(|| format!("the build made no {name}"))
    };
    Programs::new("this tree", true, program)
}

/// A part the loop's `liveness.json` holds as failing, and since when.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(super) struct FailPart {
    #[serde(default)]
    pub(super) since: Value,
}

/// What the loop holds after a turn, that the next one goes on from.
#[derive(Debug)]
pub(super) struct Looped {
    pub(super) failing: BTreeMap<String, FailPart>,
    pub(super) counts: Counts,
}

/// What `loop.json` keeps of each factory's last answer, for as long as the
/// factory gives none.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(super) struct Counts {
    #[serde(default)]
    pub(super) running: Value,
    #[serde(default)]
    pub(super) installed: Value,
}

/// A file or a folder of the settings and the secrets: its mode, its owner
/// and group, when it was last changed in any way, and a file's hash.
pub(super) type Given = (u32, u32, u32, (i64, i64), String);

/// The parts `liveness.json` holds as failing.
#[derive(Deserialize)]
pub(super) struct Liveness {
    #[serde(default)]
    pub(super) failing: BTreeMap<String, FailPart>,
}

/// What `status --json` says of the loop's liveness.
#[derive(Deserialize)]
pub(super) struct StatusOut {
    #[serde(default)]
    pub(super) liveness: Vec<StatusLine>,
}

/// One line of it: a part, and since when it fails, as `status` says it.
#[derive(Deserialize)]
pub(super) struct StatusLine {
    #[serde(default)]
    pub(super) name: String,
    #[serde(rename = "failing_since", default)]
    pub(super) failing_since: Option<Value>,
}

/// The made-up host. The repository of each of its factories is
/// `acme/<factory>`.
pub(super) struct Host {
    pub(super) dir: PathBuf,
    /// The factories of its chat.
    pub(super) factories: Vec<String>,
    pub(super) said: Said,
    /// How many workshops were started on it.
    served: AtomicU32,
    /// The programs that ran here since [`Host::ran`] was last asked, each by the file
    /// it was started from.
    ran: Mutex<BTreeSet<(&'static str, Laid)>>,
    /// The stand-in pi of the sessions' own tests.
    pub(super) pi: PathBuf,
    /// The people's address.
    pub(super) port: Port,
    /// The address of this computer that is the bridge's for a workshop with its
    /// sockets handed over. None where [`NOWHERE`] stays it.
    pub(super) address: Option<Ipv4Addr>,
    /// The annexes' port of such a workshop, there.
    pub(super) door: Port,
    /// The gateway's and the annex's, where nobody answers.
    pub(super) silent: [Port; 2],
}

impl Host {
    /// The host's folders, settings, secrets and stand-ins under `dir`.
    /// `fixture` are its settings, `factories` those of its chat, and `mcp`
    /// where the made-up factory answers for each of them.
    pub(super) fn new(
        root: &Path,
        dir: &Path,
        fixture: &str,
        factories: &[&str],
        mcp: &str,
        said: &Said,
    ) -> Result<Host, String> {
        for d in [
            "bin", "home", "log", "tmp", "state", "secrets", "gateway", "archive", "tickets",
        ] {
            let d = dir.join(d);
            std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let toml = read(&root.join(fixture).join(settings::INDUSTRY_FILE))?;
        // The workshop asks an annex at port 80 of the bridge's address, where a
        // server of this computer may be.
        let address = match toml.contains("[annex.obeya]") {
            true => None,
            false => Some(units::address().ok_or("this machine has no address but loopback")?),
        };
        let host = Host {
            dir: dir.to_owned(),
            factories: factories.iter().map(|f| (*f).to_owned()).collect(),
            said: said.clone(),
            served: AtomicU32::new(0),
            ran: Mutex::default(),
            pi: root.join("crates/workshop-sessions/tests/fixtures/fake-pi"),
            port: Port::hold(),
            address,
            door: Port::hold_at(address.unwrap_or(Ipv4Addr::LOCALHOST)),
            silent: [Port::hold(), Port::hold()],
        };
        copy(&root.join(fixture), &host.settings())?;
        let toml = host.settings().join(settings::INDUSTRY_FILE);
        let mut text = read(&toml)?.replace("\"/hop/", &format!("\"{}/", dir.display()));
        let annex = text.contains("[annex.obeya]");
        for (port, to) in [
            ("8490", &host.port),
            ("8480", &host.silent[0]),
            ("8493", &host.silent[1]),
        ]
        .into_iter()
        .filter(|(port, _)| annex || *port != "8493")
        {
            let port = format!("127.0.0.1:{port}");
            if !text.contains(&port) {
                return Err(format!("{fixture}: no {port} to change"));
            }
            text = text.replace(&port, &to.at().to_string());
        }
        // The workshop asks an annex at port 80 of the address `[gateway]
        // listen` names, which no setting moves.
        let listen = format!("[gateway]\nlisten = \"{}\"", host.silent[0].at());
        if !text.contains(&listen) {
            return Err(format!("{fixture}: no {listen:?} to change"));
        }
        text = text.replace(&listen, &format!("[gateway]\nlisten = \"{NOWHERE}:8480\""));
        std::fs::write(&toml, text).map_err(|e| format!("{}: {e}", toml.display()))?;

        for f in factories {
            let env = host
                .settings()
                .join(format!("factories/{f}/millwright.env"));
            let text = format!("{}MW_MCP_URL={mcp}\n", read(&env)?);
            std::fs::write(&env, text).map_err(|e| format!("{}: {e}", env.display()))?;
            let key = format!("secrets/{}", settings::mcp_key_env(f));
            host.file(&key, fake_mcp::KEY, 0o600)?;
        }

        let pem = read(&root.join("crates/testing/fixtures/test-app-key.pem"))?;
        for (name, value) in [
            (settings::GITHUB_APP_KEY, pem.as_str()),
            (settings::GITHUB_CLIENT_ID, "client-id"),
            (settings::GITHUB_CLIENT_SECRET, "client-secret"),
            ("INDUSTRY_WORKSHOP_GATE_KEY", "not a real key"),
            ("INDUSTRY_ANNEX_OBEYA_KEY", "not-a-real-annex-key"),
            (
                "INDUSTRY_WORKSHOP_SENDER_WORK_SESSION",
                "not-a-real-sender-key",
            ),
        ] {
            host.file(&format!("secrets/{name}"), value, 0o600)?;
        }

        let at = |p: &str| dir.join(p).display().to_string();
        host.file("bin/incus", "#!/bin/sh\nexit 1\n", 0o755)?;
        // The gate: `factory api` answers as a factory with the start order,
        // `factory order` holds the issues it is sent and none once it is
        // cleared, and the status is
        // the one the program on the host gives, `bin/industry`.
        let api = |f: &&str| {
            let says = json!({"api": 1, "repo": format!("acme/{f}"), "features":
                ["status", "limit", "start-order", "host-message", "refresh-pr", "host-start",
                 "history", "mcp-dashboard-keys", "state-move", "clean", "disk", "cycle-writes",
                 "settings-rules", "status-previews", "answer", "question"]});
            format!("*' factory api {f}'*) echo '{says}' ;;\n")
        };
        let api: String = factories.iter().map(api).collect();
        host.file(
            "bin/ssh",
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n\
                 {api}\
                 *' factory order '*' clear'*) echo '{{\"api\":1,\"state\":\"none\"}}' ;;\n\
                 *' factory order '*)\n\
                 i=$(printf '%s' \"$*\" | sed -n 's/.*--issues \\([0-9,]*\\).*/\\1/p')\n\
                 echo '{{\"api\":1,\"state\":\"ok\",\"issues\":['\"$i\"'],\"only\":true,\
                 \"reason\":\"industry queue\"}}' ;;\n\
                 *' factory '*) exit 1 ;;\n\
                 *' status'*) exec '{}' status --json --repo '{}' --state '{}' ;;\n\
                 *) exit 1 ;;\nesac\n",
                at("bin/industry"),
                at("settings"),
                at("state/loop"),
            ),
            0o755,
        )?;
        Ok(host)
    }

    pub(super) fn settings(&self) -> PathBuf {
        self.dir.join("settings")
    }

    pub(super) fn file(&self, name: &str, text: &str, mode: u32) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let path = self.dir.join(name);
        std::fs::write(&path, text)
            .and_then(|()| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// `program` as this host runs it: nothing of the caller's environment.
    pub(super) fn command(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("HOME", self.dir.join("home"))
            .env("TMPDIR", self.dir.join("tmp"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.join("bin").display()),
            )
            .current_dir(&self.dir)
            .stdin(Stdio::null());
        c
    }

    /// `industry <args>` of `p`: its exit, and all it said.
    pub(super) fn industry(&self, p: &Programs, args: &[&str]) -> Result<(i32, String), String> {
        let (code, answer, log) = self.industry_apart(p, args)?;
        Ok((code, format!("{answer}{log}")))
    }

    /// The same, its answer on stdout and its log on stderr apart: a program
    /// reads the first alone.
    pub(super) fn industry_apart(
        &self,
        p: &Programs,
        args: &[&str],
    ) -> Result<(i32, String, String), String> {
        let out = self
            .command(&p.industry)
            .args(args)
            .output()
            .map_err(|e| format!("{}: {e}", p.industry.display()))?;
        Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }

    /// The settings and the secrets as they are, with every folder of them.
    pub(super) fn given(&self) -> Result<BTreeMap<PathBuf, Given>, String> {
        use std::os::unix::fs::MetadataExt;
        let mut found = BTreeMap::new();
        let mut paths = vec![self.settings(), self.dir.join("secrets")];
        while let Some(path) = paths.pop() {
            let say = |e| format!("{}: {e}", path.display());
            let of = std::fs::symlink_metadata(&path).map_err(say)?;
            let hash = if of.is_dir() {
                for entry in std::fs::read_dir(&path).map_err(say)? {
                    paths.push(entry.map_err(say)?.path());
                }
                String::new()
            } else {
                hex(&std::fs::read(&path).map_err(say)?)
            };
            let changed = (of.ctime(), of.ctime_nsec());
            found.insert(path, (of.mode(), of.uid(), of.gid(), changed, hash));
        }
        Ok(found)
    }

    pub(super) fn at_work(&self, p: &Programs) -> Result<(), String> {
        let link = self.dir.join("bin/industry");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&p.industry, &link)
            .map_err(|e| format!("{}: {e}", link.display()))
    }

    /// The program `name` runs from the file at `path`.
    pub(super) fn runs(&self, name: &'static str, path: &Path) -> Result<(), String> {
        let file = laid(path)?;
        let mut ran = self.ran.lock().unwrap_or_else(PoisonError::into_inner);
        ran.insert((name, file));
        Ok(())
    }

    /// Each program of `p` ran since this was last asked, and none of another's:
    /// `other` are those that it took the place of. The programs do not say their
    /// version, or say the same one, so it is asked of the files: the workshop's and
    /// the Interface's program's by their running process, and that of the two that
    /// end by themselves as it is run.
    pub(super) fn ran(&self, p: &Programs, other: &Programs) -> Result<(), String> {
        let ran = std::mem::take(&mut *self.ran.lock().unwrap_or_else(PoisonError::into_inner));
        for (name, file) in &ran {
            if p.files.get(name) == Some(file) {
                continue;
            }
            let whose = match other.files.get(name) == Some(file) {
                true => format!("that of {}", other.name),
                false => format!("neither its own nor that of {}", other.name),
            };
            return Err(format!(
                "the {name} that ran in the place of the one of {} is {whose}",
                p.name
            ));
        }
        let ran: BTreeSet<&str> = ran.iter().map(|(name, _)| *name).collect();
        if let Some(name) = p.files.keys().find(|name| !ran.contains(*name)) {
            return Err(format!("the {name} of {} did not run", p.name));
        }
        let all: Vec<&str> = p.files.keys().copied().collect();
        self.said.ok(&format!(
            "each program that ran is the one of {}, by its file: {}",
            p.name,
            all.join(", ")
        ));
        Ok(())
    }

    /// One turn of `p`'s loop on the host's state, and what it then holds.
    pub(super) fn turn(&self, p: &Programs) -> Result<Looped, String> {
        let settings = self.settings().display().to_string();
        let state = self.dir.join("state/loop");
        let dir = state.display().to_string();
        self.runs(INDUSTRY, &p.industry)?;
        let (code, said) =
            self.industry(p, &["loop", "--once", "--repo", &settings, "--state", &dir])?;
        if code != 0 {
            return Err(format!("the loop of {} exits {code}:\n{said}", p.name));
        }
        // It starts afresh, and says so, on a liveness file it cannot read.
        if said.contains("starts afresh") {
            return Err(format!("the loop of {} lost its state:\n{said}", p.name));
        }
        let kept: Liveness = json_of(&read(&state.join("liveness.json"))?)?;
        Ok(Looped {
            failing: kept.failing,
            counts: json_of(&read(&state.join(LOOP))?)?,
        })
    }

    /// `status` of `p` on the state as it is, as a person and a program read
    /// it.
    pub(super) fn status(&self, p: &Programs) -> Result<StatusOut, String> {
        let settings = self.settings().display().to_string();
        let state = self.dir.join("state/loop").display().to_string();
        let mut args = factory_api::status_args(&settings, &state);
        let asked: Vec<&str> = args.iter().map(String::as_str).collect();
        let (code, said) = self.industry(p, &asked)?;
        if code != 0 {
            return Err(format!("status of {} exits {code}:\n{said}", p.name));
        }
        args.push("--json".to_owned());
        let asked: Vec<&str> = args.iter().map(String::as_str).collect();
        let (code, answer, log) = self.industry_apart(p, &asked)?;
        if code != 0 {
            return Err(format!(
                "status --json of {} exits {code}:\n{answer}{log}",
                p.name
            ));
        }
        json_of(&answer)
    }

    /// The loop of `old` writes its state: a factory that does not answer, so
    /// alerts and failures are in it, and what it last answered: a cycle that
    /// runs, and its version. No factory here answers a loop, so those two are
    /// written into its file for `factory`, and its next turn takes them and
    /// writes them.
    pub(super) fn loop_wrote(&self, old: &Programs, factory: &str) -> Result<Looped, String> {
        self.at_work(old)?;
        self.turn(old)?;
        let file = self.dir.join("state/loop").join(LOOP);
        let mut held: Value = json_of(&read(&file)?)?;
        held["running"][factory] = json!(1);
        held["installed"][factory] = json!("v2.0.0");
        std::fs::write(&file, held.to_string()).map_err(|e| format!("{}: {e}", file.display()))?;
        let looped = self.turn(old)?;
        if looped.failing.is_empty() {
            return Err(format!("the loop of {} held nothing as failing", old.name));
        }
        let Counts { running, installed } = &looped.counts;
        if running[factory] != 1 || installed[factory] != "v2.0.0" {
            return Err(format!(
                "the loop of {} keeps {:?}",
                old.name, looped.counts
            ));
        }
        Ok(looped)
    }

    /// `new` reads the loop's state: `status` says what the turn of `from`
    /// wrote, and a turn of its own goes on from it.
    pub(super) fn loop_read(
        &self,
        new: &Programs,
        from: &str,
        Looped { failing, counts }: &Looped,
    ) -> Result<(), String> {
        self.at_work(new)?;
        let status = self.status(new)?;
        let said: BTreeMap<String, String> = status
            .liveness
            .iter()
            .filter_map(|p| {
                p.failing_since
                    .as_ref()
                    .filter(|v| !v.is_null())
                    .map(|v| (p.name.clone(), v.to_string()))
            })
            .collect();
        if said != since(failing) {
            return Err(format!(
                "status reads {said:?} of {from}'s state, which holds {failing:?}"
            ));
        }
        self.said
            .ok(&format!("the loop's state of {from}: status reads it"));
        let now = self.turn(new)?;
        if since(&now.failing) != since(failing) || now.counts != *counts {
            return Err(format!(
                "a turn of the loop holds {now:?}, where {from}'s held {failing:?} and {counts:?}"
            ));
        }
        self.said.ok(&format!(
            "the loop's state of {from}: a turn of the loop goes on from it"
        ));
        Ok(())
    }

    /// The workshop of `p` at work on the host's state, asking the code host
    /// that `more`, arguments of its start, names. One since 2.3 has its sockets
    /// handed over, and the Interface's program beside it.
    pub(super) async fn serve(&self, p: &Programs, more: &[OsString]) -> Result<Served, String> {
        let units = match p.interface {
            Some(_) => Some(Units::new(self).await?),
            None => None,
        };
        self.serve_with(p, more, units).await
    }

    /// [`Host::serve`] with the sockets that are there, and with the program that
    /// went on beside them, if one did.
    pub(super) async fn serve_with(
        &self,
        p: &Programs,
        more: &[OsString],
        mut units: Option<Units>,
    ) -> Result<Served, String> {
        let (mut child, log) = self.start(p, more, units.as_mut())?;
        until_said(&mut child, units::sign(p))
            .await
            .map_err(|said| format!("the workshop of {} did not start:\n{said}", p.name))?;
        if let Some(units) = &mut units {
            units.program_is_up().await?;
        }
        let exe = |pid: u32| PathBuf::from(format!("/proc/{pid}/exe"));
        let pid = match &units {
            Some(units) => {
                self.runs(INTERFACE, &exe(units.program_pid()?))?;
                units.workshop_pid()?
            }
            None => child.id().ok_or("the workshop ended by itself")?,
        };
        self.runs(WORKSHOP, &exe(pid))?;
        // The one that the workshop's gate asks.
        self.runs(INDUSTRY, &self.dir.join("bin/industry"))?;
        let logs = self.factories.iter().map(|f| log.join(f)).collect();
        Ok(Served {
            child,
            units,
            logs,
            said: self.said.clone(),
        })
    }

    /// The browser of a person who is at the pages of `p`.
    pub(super) fn browser(&self, p: &Programs) -> Browser {
        let mut browser = Browser::new(self.port.number());
        if p.interface.is_some() {
            browser.asks_the_program(self.door.at());
        }
        browser
    }

    /// What this tree's workshop is told of how each factory is read, once the
    /// host has it on record as an upgrade does. A release has no word for it.
    fn read_by(&self, p: &Programs) -> Result<Vec<OsString>, String> {
        // By their name, which for a release is its tag: from 2.3 on a release has
        // the Interface's program too.
        if p.name != "this tree" {
            return Ok(Vec::new());
        }
        let [records, keys] = ["records", "keys"].map(|d| self.dir.join("read").join(d));
        for d in [&records, &keys] {
            std::fs::create_dir_all(d)
                .and_then(|()| std::fs::set_permissions(d, PermissionsExt::from_mode(0o755)))
                .map_err(|e| format!("{}: {e}", d.display()))?;
        }
        for f in &self.factories {
            let held = Writing::take_now(&records, f).map_err(|e| format!("{f}: {e}"))?;
            match Record::first_mcp(&held, Before::NoKey, chrono::Utc::now()) {
                Ok(()) | Err(RecordError::Stands) => {}
                Err(e) => return Err(format!("{f}: {e}")),
            }
        }
        let told = [
            "--read-records".into(),
            records.into(),
            "--read-keys".into(),
            keys.into(),
        ];
        Ok(told.into())
    }

    /// The process of [`Host::serve_with`], just started, with the sockets of
    /// `units` where the workshop is handed any, and the folder in which each
    /// factory's stand-in pi has its log.
    pub(super) fn start(
        &self,
        p: &Programs,
        more: &[OsString],
        units: Option<&mut Units>,
    ) -> Result<(tokio::process::Child, PathBuf), String> {
        let mut c = match &units {
            Some(units) => units.workshop(self, p),
            None => self.command(&p.workshop),
        };
        let at = |d: &str| self.dir.join(d);
        // A log of its own: what the pi of another workshop did is not this
        // one's.
        let nth = self.served.fetch_add(1, Ordering::Relaxed);
        let log = at("log").join(nth.to_string());
        for f in &self.factories {
            let log = log.join(f);
            std::fs::create_dir_all(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        }
        self.file(
            "bin/pi",
            &format!(
                "#!/bin/sh\nFAKE_PI_LOG='{}'/\"$MW_FACTORY\" exec '{}' \"$@\"\n",
                log.display(),
                self.pi.display()
            ),
            0o755,
        )?;
        // The sign-in is read from --secrets, as a start that is not root
        // reads it: the one form both releases take without root.
        c.arg("serve")
            .arg("--repo")
            .arg(self.settings())
            .arg("--state")
            .arg(at("state/workshop"))
            .arg("--secrets")
            .arg(at("secrets"))
            .arg("--pi")
            .arg(at("bin/pi"))
            .args(self.read_by(p)?)
            .args(more)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let child = tokio::process::Command::from(c)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("{}: {e}", p.workshop.display()))?;
        if let Some(units) = units {
            units.start_program(self, p)?;
        }
        Ok((child, log))
    }

    /// The workshop's store.
    pub(super) fn store(&self) -> Result<rusqlite::Connection, String> {
        rusqlite::Connection::open(self.dir.join("state/workshop/chat.db"))
            .map_err(|e| format!("the workshop's store: {e}"))
    }

    /// The rows of the store that no page asked here draws: each shift of the
    /// session, by its start, and each step of a ticket's history.
    pub(super) fn rows(&self) -> Result<BTreeSet<String>, String> {
        let read = || -> Result<BTreeSet<String>, rusqlite::Error> {
            let said = |e: String| rusqlite::Error::InvalidPath(e.into());
            let db = self.store().map_err(said)?;
            let mut rows = db.prepare(
                "SELECT 'shift ' || id || ' of ' || factory || ' from ' || started FROM shifts
                 UNION ALL
                 SELECT 'history of ' || factory || ' #' || issue || ' at ' || at || ': '
                     || before || ', ' || after || ', ' || source || ', ' || what
                 FROM ticket_history",
            )?;
            rows.query_map([], |r| r.get(0))?.collect()
        };
        read().map_err(|e| format!("the workshop's store: {e}"))
    }
}

/// A running workshop, killed when dropped.
pub(super) struct Served {
    pub(super) child: tokio::process::Child,
    /// The sockets it was handed, and the Interface's program.
    units: Option<Units>,
    /// Where each factory's stand-in pi says what became of each of its
    /// starts in this workshop.
    pub(super) logs: Vec<PathBuf>,
    said: Said,
}

impl Served {
    /// Waits until the log of each session says `is`.
    pub(super) async fn until(
        &self,
        p: &Programs,
        what: &str,
        is: impl Fn(&Path) -> bool,
    ) -> Result<(), String> {
        let come = async {
            while !self.logs.iter().all(|log| is(log)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(WITHIN, come)
            .await
            .map_err(|_| format!("the workshop of {} did not {what} its session", p.name))
    }

    /// Lets the stand-in pi of each factory answer what it holds back until it is
    /// told to go on.
    pub(super) fn goes_on(&self) -> Result<(), String> {
        for log in &self.logs {
            let go = log.join("go");
            std::fs::write(&go, "").map_err(|e| format!("{}: {e}", go.display()))?;
        }
        Ok(())
    }

    /// Takes back [`Served::goes_on`].
    pub(super) fn holds_back(&self) -> Result<(), String> {
        for log in &self.logs {
            let go = log.join("go");
            match std::fs::remove_file(&go) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", go.display()));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Kills it with SIGKILL once the session of each factory has `text`, which
    /// its pi holds back the answer to, and waits until those have ended. Its
    /// sockets and the Interface's program go on, and are given back.
    pub(super) async fn killed_at(
        mut self,
        p: &Programs,
        text: &'static str,
    ) -> Result<Option<Units>, String> {
        let has = |log: &Path| {
            let n = std::fs::read_to_string(log.join("starts")).unwrap_or_default();
            let records = std::fs::read_to_string(log.join(format!("records-{}", n.trim())));
            records.is_ok_and(|r| r.contains(text))
        };
        self.until(p, "give the message to", has).await?;
        self.kill(p).await?;
        self.goes_on()?;
        // Nobody reads what it says any more, so it may end by that and not in
        // order.
        let ended = |log: &Path| {
            let n = std::fs::read_to_string(log.join("starts")).unwrap_or_default();
            let pid = std::fs::read_to_string(log.join(format!("pid-{}", n.trim())));
            pid.is_ok_and(|pid| !Path::new("/proc").join(pid.trim()).exists())
        };
        self.until(p, "end", ended).await?;
        if let Some(units) = &self.units {
            units.settings_are_as_given()?;
        }
        Ok(self.units)
    }

    /// Kills the workshop's own process with SIGKILL.
    async fn kill(&mut self, p: &Programs) -> Result<(), String> {
        if let Some(units) = &self.units {
            return units.kill_workshop(&mut self.child).await;
        }
        let killed = self.child.kill().await;
        killed.map_err(|e| format!("the workshop of {}: {e}", p.name))
    }

    /// Stops it as systemd does, the Interface's program first, so it ends its
    /// session and its writes: with SIGTERM, and with SIGKILL once its session is
    /// down and it goes on. It may then measure `/tmp`, which is the computer's
    /// own, so how long that takes says nothing of a hop
    /// (tehas-app/tehas-industry#3176). Its sockets stay, and are given back.
    pub(super) async fn stop(mut self, p: &Programs) -> Result<Option<Units>, String> {
        // Its session starts after it listens.
        self.until(p, "start", session_started).await?;
        if let Some(units) = &mut self.units {
            units.stop_program().await?;
        }
        let pid = match &self.units {
            Some(units) => units.workshop_pid()?,
            None => self.child.id().ok_or("the workshop ended by itself")?,
        };
        signal("TERM", pid)?;
        self.until(p, "end", session_is_down).await?;
        let ended = match tokio::time::timeout(ENDS_WITHIN, self.child.wait()).await {
            Ok(Ok(s)) if s.success() => Ok(()),
            Ok(Ok(s)) => Err(format!("the workshop of {} ended with {s}", p.name)),
            Ok(Err(e)) => Err(format!("the workshop of {}: {e}", p.name)),
            Err(_) => {
                self.said.line(&format!(
                    "     the workshop of {} is killed: its session is down and it goes on",
                    p.name
                ));
                self.kill(p).await
            }
        };
        ended?;
        if let Some(units) = &self.units {
            units.settings_are_as_given()?;
        }
        Ok(self.units)
    }
}

pub(super) fn json_of<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("not JSON, {e}: {text}"))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// The lines of `now` that `before` does not have.
pub(super) fn new_lines<'a>(before: &str, now: &'a str) -> Vec<&'a str> {
    let had: BTreeSet<&str> = before.lines().collect();
    now.lines().filter(|l| !had.contains(l)).collect()
}

/// Each failing part of `liveness.json`, by name, with since when.
pub(super) fn since(failing: &BTreeMap<String, FailPart>) -> BTreeMap<String, String> {
    failing
        .iter()
        .map(|(name, f)| (name.clone(), f.since.to_string()))
        .collect()
}

/// Whether a pi was started, by what the stand-in writes to `log`.
pub(super) fn session_started(log: &Path) -> bool {
    log.join("starts").exists()
}

/// Whether the last pi that was started has ended in order, by what the
/// stand-in writes to `log`: the number of its starts, and `eof-<n>` once
/// the start `n` found its input closed. A pi that was killed never does.
pub(super) fn session_is_down(log: &Path) -> bool {
    let starts = std::fs::read_to_string(log.join("starts")).unwrap_or_default();
    log.join(format!("eof-{}", starts.trim())).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session is down when its last pi ended in order: not before one was
    /// started, and not by the end of an earlier one.
    #[test]
    fn a_session_is_down_when_its_last_pi_ended_in_order() {
        let d = testing::TestDir::new("hop-session");
        assert!(!session_is_down(d.path()) && !session_started(d.path()));
        std::fs::write(d.path().join("starts"), "1\n").unwrap();
        assert!(session_started(d.path()));
        assert!(!session_is_down(d.path()));
        std::fs::write(d.path().join("eof-1"), "eof\n").unwrap();
        assert!(session_is_down(d.path()));
        std::fs::write(d.path().join("starts"), "2\n").unwrap();
        assert!(!session_is_down(d.path()));
    }

    /// A program is told by its file: another's in its place, one that was written
    /// into, one that did not run, and two that are the same are each named.
    #[test]
    fn a_program_that_is_not_the_one_that_has_to_run_is_named() {
        let d = testing::TestDir::new("hop-ran");
        let laid_down = |name: &str| {
            let dir = d.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            Programs::new(name, true, |program| {
                let at = dir.join(program);
                std::fs::write(&at, format!("{program} {name}")).unwrap();
                Ok(at)
            })
            .unwrap()
        };
        let (old, new) = (laid_down("old"), laid_down("new"));
        let host = Host {
            dir: d.path().to_owned(),
            factories: Vec::new(),
            said: Said::default(),
            served: AtomicU32::new(0),
            ran: Mutex::default(),
            pi: PathBuf::new(),
            port: Port::hold(),
            address: None,
            door: Port::hold(),
            silent: [Port::hold(), Port::hold()],
        };
        let run = |workshop: &Path| {
            host.runs(INDUSTRY, &new.industry).unwrap();
            host.runs(WORKSHOP, workshop).unwrap();
            host.runs(MILLWRIGHT, &new.millwright).unwrap();
            host.runs(INTERFACE, new.interface.as_ref().unwrap())
                .unwrap();
            host.ran(&new, &old)
        };
        assert_eq!(run(&new.workshop), Ok(()));
        let why = "the industry-workshop that ran in the place of the one of new is that of old";
        assert_eq!(run(&old.workshop).unwrap_err(), why);
        assert!(
            host.ran(&new, &old)
                .unwrap_err()
                .contains("industry of new did not run")
        );

        new.differ_from(&old).unwrap();
        std::fs::copy(&old.workshop, &new.workshop).unwrap();
        let why = "the industry-workshop of new is that of old, byte for byte";
        assert_eq!(new.differ_from(&old).unwrap_err(), why);
        assert!(run(&new.workshop).unwrap_err().contains("neither its own"));
    }

    #[test]
    fn only_a_line_that_was_not_said_before_is_new() {
        let before = "industry: a note\nindustry: the settings are good\n";
        assert!(new_lines(before, "industry: the settings are good\n").is_empty());
        assert_eq!(
            new_lines(before, "industry: unknown field `x`\n"),
            ["industry: unknown field `x`"]
        );
    }
}
