//! `tehas disk [--full] --json`, how full a factory's machine is and what
//! fills it (host/docs/api.md, "tehas disk", feature [`DISK`](crate::DISK)).
//! It replaces the probe industry and the millwright sent into the machine,
//! so no Docker call of industry's runs inside a factory (#828).
//!
//! [`Disk::lines`] is the one text both `industry factory disk` and the
//! millwright's `factory disk` print, a line a fact:
//!
//! ```text
//! fs <path> <free bytes> <total bytes> <mount>     the home and Docker's root
//! fs-other <path> <free bytes> <total bytes> <mount>   /tmp, the scratch disk
//! cut fs <path>: <why>                             a figure tehas could not read
//! place <bytes|-> <path>                           with --full, biggest first
//! cut place <path>: <bound>                        a walk that ran out of a bound
//! docker <line>                                    docker system df, as printed
//! cut docker system df                             the daemon did not answer
//! stopped <id> <image> [<command>]                 containers the daemon holds
//! stopped <n> more                                 beyond the fifty listed
//! cut stopped: <why>                               a tehas that does not name them
//! ```

use crate::{Error, V1};
use serde::Deserialize;

/// The arguments after `tehas` for `tehas disk [--full] --json`. Never
/// `--publish`, the one form of `tehas disk` that writes.
pub fn disk_args(full: bool) -> Vec<String> {
    let mut out = vec!["disk".to_owned()];
    if full {
        out.push("--full".to_owned());
    }
    out.push("--json".to_owned());
    out
}

/// One file system the factory cares about.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileSystem {
    /// Every watched path on it, the one that opened the entry first.
    pub(crate) paths: Vec<String>,
    #[serde(default)]
    pub(crate) mount: Option<String>,
    #[serde(default)]
    pub(crate) free_bytes: Option<u64>,
    #[serde(default)]
    pub(crate) total_bytes: Option<u64>,
    /// Why a figure is none. Every none figure has one.
    #[serde(default)]
    pub(crate) why: Option<String>,
}

/// One place of `full.places`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Place {
    pub(crate) path: String,
    #[serde(default)]
    pub(crate) bytes: Option<u64>,
    /// `whole`, or the bound the walk ran out of. tehas leaves `cut` out
    /// of a place whose walk finished, though its schema lists it as
    /// required. A word industry does not know is a bound too: anything but
    /// `whole` is a walk that did not finish.
    #[serde(default = "whole")]
    pub(crate) cut: String,
}

fn whole() -> String {
    "whole".to_owned()
}

/// `full.docker`: `docker system df` as the daemon printed it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct DockerDf {
    /// `read`, `none` or `unreadable`. A word industry does not know reads
    /// as `unreadable`: its lines are not shown.
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) lines: Vec<String>,
}

/// A container the daemon still holds back.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct StoppedContainer {
    pub(crate) id: String,
    pub(crate) image: String,
    #[serde(default)]
    pub(crate) command: Option<String>,
}

/// `full`, what fills the file systems.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiskFull {
    #[serde(default)]
    pub(crate) places: Vec<Place>,
    pub(crate) docker: DockerDf,
    /// How many containers the daemon holds back. None from a tehas that
    /// names them only with `--publish` (before tehas#1924).
    #[serde(default)]
    pub(crate) stopped_containers: Option<u64>,
    #[serde(default)]
    pub(crate) containers: Vec<StoppedContainer>,
}

/// `tehas disk [--full] --json`. Stricter than the rest of this crate, as
/// [`DiskCycles`](crate::DiskCycles) is: a figure that is none must say why,
/// and a cut or a state industry does not know reads as a reading that is
/// not whole, so it is never read as plenty of room.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    #[allow(dead_code)]
    api: V1,
    /// When the answer was made.
    #[serde(default, rename = "time")]
    pub(crate) generated_at: Option<String>,
    #[serde(default)]
    pub(crate) docker_root: Option<String>,
    pub(crate) filesystems: Vec<FileSystem>,
    #[serde(default)]
    pub(crate) full: Option<DiskFull>,
}

impl Disk {
    /// What `tehas disk [--full] --json` printed, read from the bytes it
    /// gave, `shown` naming the command in the reason: for a caller that
    /// runs the read itself and holds only the bytes.
    pub fn read(shown: &str, stdout: &[u8]) -> Result<Self, String> {
        crate::read_answer(shown, stdout, Disk::parse)
    }

    pub fn parse(json: &str) -> Result<Self, Error> {
        let d: Disk = serde_json::from_str(json)?;
        let refuse = |why: String| Err(Error::Json(serde::de::Error::custom(why)));
        if d.filesystems.is_empty() {
            return refuse("the answer names no file system".to_owned());
        }
        for fs in &d.filesystems {
            let Some(first) = fs.paths.first() else {
                return refuse("a file system names no path".to_owned());
            };
            let unknown = fs.free_bytes.is_none() || fs.total_bytes.is_none();
            if unknown && fs.why.as_deref().is_none_or(|w| w.trim().is_empty()) {
                return refuse(format!("{first}: a figure is null and says no why"));
            }
        }
        if let Some(full) = &d.full {
            if let Some(p) = full.places.iter().find(|p| p.cut.trim().is_empty()) {
                return refuse(format!("{}: a cut with no word", p.path));
            }
            if full.docker.state.trim().is_empty() {
                return refuse("a docker state with no word".to_owned());
            }
        }
        Ok(d)
    }

    /// Whether `fs` holds what a factory's work fills: the instance's home,
    /// which tehas asks for first, or Docker's root. `/tmp` and the scratch
    /// disk are smaller by design, so a floor meant for the work does not
    /// apply to them.
    pub(crate) fn holds_work(&self, fs: &FileSystem) -> bool {
        let home = self.filesystems.first().and_then(|f| f.paths.first());
        fs.paths
            .iter()
            .any(|p| Some(p) == home || Some(p) == self.docker_root.as_ref())
    }

    /// The reading as the lines this module's header names.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        for fs in &self.filesystems {
            let word = if self.holds_work(fs) {
                "fs"
            } else {
                "fs-other"
            };
            for path in &fs.paths {
                match (fs.free_bytes, fs.total_bytes) {
                    (Some(free), Some(total)) => {
                        let mount = fs.mount.as_deref().unwrap_or("-");
                        out.push(format!("{word} {path} {free} {total} {mount}"));
                    }
                    _ => out.push(format!(
                        "cut fs {path}: {}",
                        fs.why.as_deref().unwrap_or("")
                    )),
                }
            }
        }
        let Some(full) = &self.full else {
            return out;
        };
        for p in &full.places {
            let bytes = p.bytes.map_or("-".to_owned(), |b| b.to_string());
            out.push(format!("place {bytes} {}", p.path));
            if p.cut != "whole" {
                out.push(format!("cut place {}: {}", p.path, p.cut));
            }
        }
        match full.docker.state.as_str() {
            "read" => out.extend(full.docker.lines.iter().map(|l| {
                format!(
                    "docker {}",
                    l.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            })),
            "none" => {}
            // `unreadable`, or a state industry does not know: either way
            // the lines are not a reading to show.
            _ => out.push("cut docker system df".to_owned()),
        }
        match full.stopped_containers {
            Some(n) => {
                for c in &full.containers {
                    let mut line = format!("stopped {} {}", c.id, c.image);
                    if let Some(cmd) = &c.command {
                        line.push(' ');
                        line.push_str(cmd);
                    }
                    out.push(line);
                }
                let listed = full.containers.len() as u64;
                if n > listed {
                    out.push(format!("stopped {} more", n - listed));
                }
            }
            None => out.push(
                "cut stopped: this tehas names the stopped containers only with --publish"
                    .to_owned(),
            ),
        }
        out
    }
}
