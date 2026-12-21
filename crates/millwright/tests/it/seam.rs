//! The rig of the laws that drive `industry-millwright` over the seam's
//! test host: the sites are served by a `port_site::testing::Hosts`, and
//! the child starts on the rows file that host names, through a wrapper
//! on a PATH or the hidden `--adapter-rows` argument its `args` give.

use std::path::Path;
use std::sync::Arc;

use port_site::testing::Hosts;
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, World};

/// A fake site of `world`, with each listed method answered by a fault of
/// the port's fake instead of the world's answer.
pub fn faulty(world: &World, faults: &[(Op, Fault)]) -> Arc<Faulty<FakeSite>> {
    let mut site = Faulty::new(FakeSite::new(world));
    for (op, fault) in faults {
        site = site.on(*op, *fault);
    }
    Arc::new(site)
}

/// Point the wrapper `industry-millwright` of `bin_dir` at this host's
/// rows file: a script that takes the binary from that PATH starts it on
/// these sites. A folder that held the real binary as a link holds the
/// wrapper now, so the link goes first.
pub fn point(bin_dir: &Path, hosts: &Hosts) {
    let wrapper = bin_dir.join("industry-millwright");
    if wrapper
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        std::fs::remove_file(&wrapper).unwrap();
    }
    testing::write_exe(
        &wrapper,
        &format!(
            "#!/bin/sh\nexec {} \"$@\" --adapter-rows '{}'\n",
            env!("CARGO_BIN_EXE_industry-millwright"),
            hosts.rows_path().display()
        ),
    );
}
