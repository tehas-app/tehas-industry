//! The fake host for the fleet tests: `testing::fake_host` on fleet's own
//! `Runner`, and the checks only the fleet tests need.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;

use fleet::{Output, Runner};
use github_client::ports::Reach;
use provision::layout::Layout;
use settings::secrets::hex;
use tehas_ports::Site;
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, World};
use testing::fake_host::{self, Reply};

#[derive(Default)]
pub struct Host {
    host: fake_host::Host,
    /// The code host the laptop reads releases from and opens its pull
    /// request on: tehas's fake site over a `World` per repository (I4
    /// slice 22c). GitHub itself is an address nothing listens on, so no
    /// test reaches the real one.
    pub code: Code,
}

/// One `World` per repository, the faults a test sets, and who each site
/// was made to act as.
#[derive(Default)]
pub struct Code {
    pub worlds: RefCell<BTreeMap<String, World>>,
    faults: RefCell<Vec<(String, Op, Fault)>>,
    reaches: RefCell<Vec<(String, &'static str)>>,
}

impl Code {
    /// `repo`'s world, made on first ask.
    pub fn world(&self, repo: &str) -> World {
        self.worlds
            .borrow_mut()
            .entry(repo.to_owned())
            .or_insert_with(|| World::new().named(repo))
            .clone()
    }

    /// Every later call of `op` on `repo` answers `fault`.
    pub fn fail(&self, repo: &str, op: Op, fault: Fault) {
        self.faults.borrow_mut().push((repo.to_owned(), op, fault));
    }

    /// Who each site was made to act as, by repository, in order.
    pub fn reaches(&self) -> Vec<(String, &'static str)> {
        self.reaches.borrow().clone()
    }

    /// The site of `repo` acting as `reach`, kept as made.
    fn site(&self, repo: &str, reach: &Reach) -> Arc<dyn Site> {
        let kind = match reach {
            Reach::App(_) => "app",
            Reach::Operator(_) => "operator",
            Reach::Anonymous => "anonymous",
        };
        self.reaches.borrow_mut().push((repo.to_owned(), kind));
        let site = FakeSite::new(&self.world(repo));
        let faults: Vec<(Op, Fault)> = self
            .faults
            .borrow()
            .iter()
            .filter(|(r, _, _)| r == repo)
            .map(|(_, op, f)| (*op, *f))
            .collect();
        if faults.is_empty() {
            return Arc::new(site);
        }
        let mut faulty = Faulty::new(site);
        for (op, fault) in faults {
            faulty = faulty.on(op, fault);
        }
        Arc::new(faulty)
    }
}

impl Deref for Host {
    type Target = fake_host::Host;

    fn deref(&self) -> &fake_host::Host {
        &self.host
    }
}

impl Host {
    /// Fails the test when any command, argument, standard input or
    /// environment value the host was given holds `key`, raw or as hex.
    pub fn assert_never_given(&self, key: &[u8]) {
        let text = hex(key);
        let holds = |b: &[u8]| {
            b.windows(key.len()).any(|w| w == key)
                || b.windows(text.len()).any(|w| w == text.as_bytes())
        };
        for c in self.calls.borrow().iter() {
            assert!(!holds(c.as_bytes()), "a command holds the key: {c}");
        }
        for (p, args) in self.argvs.borrow().iter() {
            for a in std::iter::once(p).chain(args) {
                assert!(!holds(a.as_bytes()), "an argument holds the key: {a}");
            }
        }
        for (l, stdin) in self.inputs.borrow().iter() {
            assert!(!holds(stdin), "the standard input of {l} holds the key");
        }
        for (l, env) in self.envs.borrow().iter() {
            for (k, v) in env {
                assert!(!holds(v.as_bytes()), "{k} for {l} holds the key");
            }
        }
    }
}

fn out(reply: Reply) -> io::Result<Output> {
    Ok(Output {
        status: Some(reply.status),
        stderr: if reply.ok() {
            String::new()
        } else {
            "failed".to_owned()
        },
        stdout: reply.stdout,
    })
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        out(self.call_input(program, args, stdin))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn github_api(&self) -> String {
        "http://127.0.0.1:9".to_owned()
    }

    fn code_host_site(&self, repo: &str, reach: Reach) -> Result<Arc<dyn Site>, String> {
        Ok(self.code.site(repo, &reach))
    }
}

/// The host as the fleet sees it from the laptop.
pub const TARGET: &str = "admin@tehas-host";

/// The system layout: the plan file's path on a real host. The fake keeps
/// files in memory, so nothing is written there.
pub fn host() -> Layout {
    Layout::system()
}

/// A key directory in `dir` holding `industry`'s key with these bytes, at
/// 0600.
pub fn key_in(dir: &Path, industry: &str, bytes: &[u8]) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let keys = dir.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    let file = fleet::approval::key_file(&keys, industry);
    std::fs::write(&file, bytes).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    keys
}
