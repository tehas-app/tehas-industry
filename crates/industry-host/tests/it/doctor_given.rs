//! What `doctor` says of the secrets systemd gives each service, against a
//! fake systemd that names real files.

use std::path::PathBuf;

use industry_host::{check_run, doctor};
use provision::layout::Layout;

use crate::common::Host;
use crate::host_init::ready;

const ASKED: &str = "systemctl show --property=Id,FragmentPath,DropInPaths,NeedDaemonReload";
const GATEWAY: &str = "industry-gateway.service";
const LOOP: &str = "industry-loop.service";
/// What a container's generator writes, as far as it concerns secrets.
const EMPTIES: &str = "[Service]\nImportCredential=\nLoadCredential=\nLoadCredentialEncrypted=\n";
const UNKNOWN: &str = "whether systemd gives";

/// A host with industry's units, and systemd's answer for them so far.
struct Ground {
    root: testing::TestDir,
    l: Layout,
    h: Host,
    answer: String,
}

impl Ground {
    fn new() -> Ground {
        let (root, l, h) = ready();
        industry_host::write_units(&l, &l.settings(), None, &mut || Ok(())).unwrap();
        Ground {
            root,
            l,
            h,
            answer: String::new(),
        }
    }

    /// The drop-in `name` with `text`.
    fn drop_in(&self, name: &str, text: &str) -> String {
        let dir = self.root.join("service.d");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
        dir.join(name).display().to_string()
    }

    fn unit(&self, file: &str) -> PathBuf {
        self.l.units().join(file)
    }

    /// systemd has `unit` from `file`, with `drop_ins` in this order.
    fn has(&mut self, unit: &str, file: &str, drop_ins: &[&str], reload: &str) {
        let file = self.unit(file);
        self.answer.push_str(&format!(
            "Id={unit}\nFragmentPath={}\nDropInPaths={}\nNeedDaemonReload={reload}\n\n",
            file.display(),
            drop_ins.join(" ")
        ));
    }

    /// The gateway with `drop_ins`, and no other service installed.
    fn gateway(&mut self, drop_ins: &[&str]) {
        self.has(GATEWAY, GATEWAY, drop_ins, "no");
        self.not_installed(&[LOOP, "industry-om.service"]);
    }

    fn not_installed(&mut self, units: &[&str]) {
        for unit in units {
            self.answer.push_str(&format!(
                "Id={unit}\nFragmentPath=\nDropInPaths=\nNeedDaemonReload=no\n\n"
            ));
        }
    }

    /// What fails `doctor`, and what it says of the services' secrets.
    fn doctor(&self) -> (Vec<String>, Vec<String>) {
        self.h.answer(ASKED, 0, &self.answer);
        self.asks()
    }

    fn asks(&self) -> (Vec<String>, Vec<String>) {
        let s = settings::load(&self.l.settings()).unwrap();
        let mut said = Vec::new();
        let found = doctor(&self.h, &self.l, &s, &mut |t: &str| said.push(t.to_owned()));
        said.retain(|t| t.starts_with(UNKNOWN));
        (found.err().unwrap_or_default(), said)
    }
}

const NONE: [String; 0] = [];

#[test]
fn a_service_that_a_containers_drop_in_leaves_without_secrets_is_named() {
    let mut g = Ground::new();
    let by = g.drop_in("zzz-lxc-service.conf", EMPTIES);
    g.has(GATEWAY, GATEWAY, &[&by], "no");
    g.has(LOOP, LOOP, &[&by], "no");
    g.not_installed(&["industry-om.service"]);
    let of = |unit: &str| {
        format!(
            "{unit}: systemd gives it no secrets from industry.env, though its unit file names \
             them. The drop-in {by} takes them away: industry runs on a machine or a virtual \
             machine, not in a container"
        )
    };
    assert_eq!(g.doctor(), (vec![of(GATEWAY), of(LOOP)], vec![]));
    let calls = g.h.calls.borrow();
    let asked = calls.iter().filter(|c| c.starts_with(ASKED));
    assert_eq!(asked.count(), 1, "one question for all: {calls:#?}");
}

/// Of two that empty the list the later one is named, and one that gives the
/// layer again, or empties something else, is not.
#[test]
fn another_drop_in_is_named_with_the_way_to_mend_it() {
    let mut g = Ground::new();
    let first = g.drop_in("10-first.conf", EMPTIES);
    let by = g.drop_in("20-second.conf", "[Service]\nLoadCredentialEncrypted = \n");
    let last = g.drop_in("30-last.conf", "[Service]\nEnvironment=\n");
    g.gateway(&[&first, &by, &last]);
    let want = format!(
        "{GATEWAY}: systemd gives it no secrets from industry.env, though its unit file names \
         them. The drop-in {by} takes them away: take the lines LoadCredential= and \
         LoadCredentialEncrypted= with nothing after the = out of that file, then sudo systemctl \
         daemon-reload and sudo systemctl restart {GATEWAY}"
    );
    assert_eq!(g.doctor(), (vec![want], vec![]));
}

/// Both names fill one list, so an empty line of either empties it.
#[test]
fn a_drop_in_that_empties_the_other_name_alone_is_named() {
    let mut g = Ground::new();
    let by = g.drop_in("override.conf", "[Service]\nLoadCredential=\n");
    g.gateway(&[&by]);
    let (failed, said) = g.doctor();
    let [line] = failed.as_slice() else {
        panic!("one line: {failed:#?}");
    };
    let want = format!(
        "no secrets from industry.env, though its unit file names them. The drop-in {by} takes"
    );
    assert!(line.contains(&want), "{line}");
    assert_eq!(said, NONE);
}

/// A service that a timer starts is not to be restarted by hand. The archive's,
/// which reads no secret, is not asked about.
#[test]
fn a_service_with_a_timer_has_its_secrets_at_its_next_run() {
    let mut g = Ground::new();
    let toml = g.l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        format!("{text}\n[archive]\ndir = \"/srv/archive\"\n"),
    )
    .unwrap();
    let by = g.drop_in("override.conf", EMPTIES);
    let timed = "industry-om.service";
    g.has(GATEWAY, GATEWAY, &[], "no");
    g.not_installed(&[LOOP]);
    g.has(timed, timed, &[&by], "no");
    let archive = "industry-archive@acme-web.service";
    g.has(archive, "industry-archive@.service", &[&by], "no");
    let (failed, _) = g.doctor();
    let of = |unit: &str| failed.iter().filter(|f| f.starts_with(unit)).count();
    assert_eq!((of(timed), of(archive)), (1, 0), "{failed:#?}");
    let line = failed.iter().find(|f| f.starts_with(timed)).unwrap();
    assert!(
        line.ends_with("then sudo systemctl daemon-reload, and its next run has them"),
        "{line}"
    );
}

#[test]
fn a_service_that_has_its_secrets_is_not_named() {
    let mut g = Ground::new();
    let empties = g.drop_in("zzz-lxc-service.conf", EMPTIES);
    let again = "[Service]\nLoadCredentialEncrypted=industry.env\n";
    let again = g.drop_in("zzzz-again.conf", again);
    let other = g.drop_in("limits.conf", "[Service]\nLimitNOFILE=9000\n");
    g.has(GATEWAY, GATEWAY, &[&empties, &again], "no");
    g.has(LOOP, LOOP, &[&other], "no");
    g.has("industry-om.service", "industry-om.service", &[], "no");
    assert_eq!(g.doctor(), (NONE.to_vec(), NONE.to_vec()));
}

/// The unit file on the host decides, and a service of industry's that reads
/// no secrets is not asked about.
#[test]
fn a_service_whose_unit_file_names_no_layer_is_not_named() {
    let mut g = Ground::new();
    let by = g.drop_in("zzz-lxc-service.conf", EMPTIES);
    std::fs::write(g.unit(LOOP), "[Service]\nExecStart=/bin/true\n").unwrap();
    g.has(GATEWAY, GATEWAY, &[], "no");
    g.has(LOOP, LOOP, &[&by], "no");
    g.not_installed(&["industry-om.service"]);
    for reads_none in ["industry-pull.service", "industry-disk.service"] {
        g.has(reads_none, reads_none, &[&by], "no");
    }
    assert_eq!(g.doctor(), (NONE.to_vec(), NONE.to_vec()));
}

/// It is no failure of the host's that systemd does not answer, or that it goes
/// by files that are not there any more as it read them.
#[test]
fn what_is_not_known_is_said_and_fails_nothing() {
    // A call that failed is not believed, whatever it printed.
    let mut g = Ground::new();
    let by = g.drop_in("zzz-lxc-service.conf", EMPTIES);
    g.gateway(&[&by]);
    for (code, text) in [(1, g.answer.as_str()), (1, ""), (0, "")] {
        g.h.answer(ASKED, code, text);
        let want = format!(
            "whether systemd gives industry's services their secrets is not known: it did not \
             answer (systemctl show {GATEWAY} {LOOP} industry-om.service)"
        );
        assert_eq!(g.asks(), (vec![], vec![want]));
    }
    let want = format!(
        "whether systemd gives {GATEWAY} its secrets is not known: a file of it changed since \
         systemd read it, or cannot be read (systemctl cat {GATEWAY}). Run sudo systemctl \
         daemon-reload, then sudo industry doctor"
    );
    let mut g = Ground::new();
    g.gateway(&["/nonexistent/service.d/gone.conf"]);
    assert_eq!(g.doctor(), (vec![], vec![want.clone()]));
    let mut g = Ground::new();
    let mended = g.drop_in("override.conf", "[Service]\n");
    g.has(GATEWAY, GATEWAY, &[&mended], "yes");
    g.not_installed(&[LOOP, "industry-om.service"]);
    assert_eq!(g.doctor(), (vec![], vec![want]));
}

/// The host was so before them, and a check that fails puts an upgrade back.
#[test]
fn the_check_init_and_upgrade_end_with_asks_nothing_of_it() {
    let mut g = Ground::new();
    let by = g.drop_in("zzz-lxc-service.conf", EMPTIES);
    g.gateway(&[&by]);
    g.h.answer(ASKED, 0, &g.answer);
    let s = settings::load(&g.l.settings()).unwrap();
    let mut said = Vec::new();
    check_run(&g.h, &g.l, &s, &mut |t: &str| said.push(t.to_owned())).unwrap();
    let words = said.join("\n");
    assert!(!words.contains("secrets from"), "{words}");
    assert!(!words.contains(UNKNOWN), "{words}");
    let calls = g.h.calls.borrow();
    assert!(!calls.iter().any(|c| c.starts_with(ASKED)), "{calls:#?}");
}
