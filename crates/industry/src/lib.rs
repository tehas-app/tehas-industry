//! The `industry` command's parts: the host's commands, the gate, the
//! millwright's glue and the operator's tools. The loop is industry-loop's,
//! a factory's machine and the host's layout provision's, and the services'
//! containers service-containers'.

pub mod gate;
pub mod host;
pub mod millwright;
pub mod om;

use std::io;

/// This program's version; its release is `v<version>`. The binary's
/// crate's, so it is the release's: the host, provision and the services
/// are given it, since their own crates are 0.1.0.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// This program's release tag, as `industry version` prints it: how a
/// laptop asks a host which release it runs.
pub fn tag() -> String {
    format!("v{}", version())
}

/// The one tehas-obeya release this program runs: the pin of the pair.
/// Private APIs may break within 2.x (tehas-standard std4, contracts,
/// "Public and private"), so the pair is exact: `annex apply` and its
/// bring-up-to-date stop on a `[annex.obeya.release]` tag other than this
/// (tehas-industry#2105). It reads a refusal's sentence from the
/// problem's `title` alone (tehas-annex-obeya#565), so the workshop's
/// refusals carry no `error` beside it (#2187), and it is the first that
/// reads the millwright's ask beside the title of a comment's 409
/// (tehas-annex-obeya#578); it asks at the annex door, `/annex/obeya/...`
/// with the annex key; the settings' floor stays v1.1.0-beta.1. The
/// end-to-end repository's manifest records the sets.
pub const COMPATIBLE_OBEYA: &str = "v2.0.0-alpha.3";

/// The served APIs and the version of each (docs/specs/2026-12-01-ui-layer.md,
/// section 11.3): `wire`'s table, read from `api/versions.toml` at build
/// time, so the workshop that serves `/annex/obeya/*` and this program say
/// the same versions. An annex release is checked against it (#2105).
pub use wire::SERVED_APIS;

/// The workshop's container on Incus, as the loop's liveness check and line
/// read it: the container and its state directory are the host's names
/// (`service_containers::workshop`), which the loop does not depend on.
pub struct WorkshopProbe<'a>(pub &'a provision::Incus);

impl industry_loop::Probe for WorkshopProbe<'_> {
    fn state(&self) -> &str {
        service_containers::workshop::STATE
    }

    async fn exec(&self, args: &[String]) -> io::Result<provision::Output> {
        self.0
            .exec_in(service_containers::workshop::CONTAINER, args)
            .await
    }
}

/// A `--project` value, checked as `[backend] project` is: a name
/// (lowercase letters, digits and `-`), or the command stops before it
/// asks the host anything. None passes through as none.
pub fn check_project(value: Option<&str>) -> Result<Option<String>, String> {
    match value {
        Some(v) if !settings::is_name(v) => Err(format!(
            "--project {v:?} is not a name (lowercase letters, digits and -)"
        )),
        Some(v) => Ok(Some(v.to_owned())),
        None => Ok(None),
    }
}

/// Where industry's secrets are: the `--secrets` directory, or else the
/// credentials systemd loaded for the unit (`CREDENTIALS_DIRECTORY`), each
/// a file named as the layer it holds. None when neither is there.
pub fn secrets_dir(
    flag: Option<std::path::PathBuf>,
    env: impl Fn(&str) -> Option<String>,
) -> Option<std::path::PathBuf> {
    flag.or_else(|| env("CREDENTIALS_DIRECTORY").map(std::path::PathBuf::from))
}
