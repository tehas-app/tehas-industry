//! The `industry` command's parts: the host's commands, the gate, the
//! millwright's glue and the operator's tools. The loop is industry-loop's,
//! a factory's machine and the host's layout provision's, and the services'
//! containers service-containers'.

pub mod gate;
pub mod host;
pub mod millwright;
pub mod om;
/// The factory commands, as `industry factory <op>` names them. Lives here
/// rather than in `main.rs` so `host::cli` can take its host command set from
/// the same list (`host::cli::factory_ops`).
pub mod ops;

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

/// The workshop's container on Incus, as the loop's liveness check and line
/// read it: the container and its state directory are the host's names
/// (`service_containers::workshop`), which the loop does not depend on.
pub struct WorkshopProbe<'a>(pub &'a provision::backend::Incus);

impl industry_loop::liveness::Probe for WorkshopProbe<'_> {
    fn state(&self) -> &str {
        service_containers::workshop::STATE
    }

    async fn exec(&self, args: &[String]) -> io::Result<provision::backend::Output> {
        self.0
            .exec_in(service_containers::workshop::CONTAINER, args)
            .await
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
