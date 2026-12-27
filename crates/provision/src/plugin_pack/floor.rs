//! [`Floor`] on a real host: the code host, asked by industry's own git, and
//! the factory's machine.

use std::path::Path;
use std::time::Duration;

use factory_api::PluginStand;

use super::finish::{Floor, Lines};
use super::take;
use queue::login::project_at;

use super::{Lent, pack};
use crate::create::{self, Ids, Machine, Runner};
use crate::incus::factory::{read_api, read_stands};

/// The feature word of a factory whose `tehas plugin take` there is.
const TAKES: &str = "plugin-take";

pub(crate) struct Host<'a, R, E> {
    pub(crate) r: &'a R,
    pub(crate) m: &'a Machine<'a>,
    pub(crate) ids: Ids,
    /// Where the code host of the adapter's app keeps its repositories.
    pub(crate) root: Option<&'a str>,
    /// The release the factory runs now.
    pub(crate) tag: &'a str,
    /// The factory's whole settings with these lines for its plugins.
    pub(crate) env: E,
    /// A file of this run's own, for what `env` gives.
    pub(crate) file: &'a Path,
    pub(crate) say: &'a mut dyn FnMut(&str),
}

impl<R: Runner, E: Fn(&[(String, String)]) -> Result<String, String>> Host<'_, R, E> {
    fn lines_step(&self, lines: &Lines) -> Result<create::Step, String> {
        std::fs::write(self.file, (self.env)(lines)?)
            .map_err(|e| format!("{}: {e}", self.file.display()))?;
        create::push_env(self.m, self.file)
    }
}

impl<R: Runner, E: Fn(&[(String, String)]) -> Result<String, String>> Floor for Host<'_, R, E> {
    fn code(&mut self, p: &settings::Plugin) -> Result<Option<Vec<u8>>, String> {
        let Some(root) = self.root else {
            return Ok(None);
        };
        // On another host the adapter's app has no say: the factory fetches
        // it as anybody would, or says why it can't.
        let Some(project) = project_at(root, &p.repo) else {
            return Ok(None);
        };
        // The gateway gives this token once a minute for a repository, and
        // the factory before this one in a row of them may have had it. No
        // other refusal is cured by a minute.
        let token = self.r.hidden_files(project).or_else(|e| {
            if !e.is_busy() {
                return Err(e);
            }
            (self.say)(&format!(
                "ask for the code of plugin {} again in a minute",
                p.name
            ));
            self.r.pause(Duration::from_secs(61));
            self.r.hidden_files(project)
        });
        let token = token.map_err(|e| e.to_string())?;
        let Some(token) = token else {
            return Ok(None);
        };
        if !read_api(self.r, self.m, self.ids)?.has(TAKES) {
            return Err(format!(
                "its repository is not public, and tehas {} cannot be handed its code: \
                 upgrade the factory to a release whose `tehas api` has the word {TAKES}",
                self.tag
            ));
        }
        (self.say)(&format!("fetch the code of plugin {}", p.name));
        let lent = Lent::new(root, token.secret.expose())?;
        // The check before the push had no token to ask for its tag with.
        crate::plugin_pins::hold_lent(self.r, p, &lent, &mut *self.say)?;
        let pack = pack(self.r, &p.repo, &p.commit, &lent)?;
        let bytes = std::fs::read(&pack.file).map_err(|e| format!("its pack: {e}"))?;
        Ok(Some(bytes))
    }

    fn write(&mut self, lines: &Lines) -> Result<(), String> {
        let step = self.lines_step(lines)?;
        create::run_steps(self.r, &[step], &mut self.say)
    }

    fn put_back(&mut self, lines: &Lines) -> Result<(), String> {
        let step = self.lines_step(lines)?;
        Ok(create::finish_steps(self.r, &[step], &mut self.say)?)
    }

    fn take(&mut self, p: &settings::Plugin, pack: &[u8]) -> Result<(), String> {
        (self.say)(&format!("hand the code of plugin {} over", p.name));
        let which = (p.name.as_str(), p.commit.as_str());
        take::hand_over(
            &p.name,
            self.m.name,
            || take::send(self.r, self.m, self.ids, which, pack),
            |time: Duration| self.r.pause(time),
        )
    }

    fn update(&mut self) -> Result<(), String> {
        create::update_at(self.r, self.m, self.ids, self.tag, &mut self.say)
    }

    fn stands(&mut self) -> Result<Vec<PluginStand>, String> {
        read_stands(self.r, self.m, self.ids)
    }

    fn say(&mut self, line: &str) {
        (self.say)(line);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::io;

    use factory_api::RunningPlugin;

    use super::super::finish::finish;
    use super::super::settle::tests::{A, OLD, REPO, runs, with};
    use super::*;
    use crate::Output;
    use crate::plugin_at::tests::{Moved, Repo};

    /// What one factory was asked to do, in order.
    #[derive(Debug, PartialEq)]
    enum Did {
        Paused,
        /// The settings pushed name the plugin at this commit.
        Named(String),
        /// A pack of this commit was handed over.
        Took(String),
        Updated,
    }

    /// A code host that hides the repository, over the real git, and a
    /// factory.
    struct Both {
        git: Moved,
        records: testing::TestDir,
        file: std::path::PathBuf,
        /// The exit of `tehas plugin take`.
        takes: i32,
        /// Whether its `tehas api` has the word for it.
        can: bool,
        /// How often the token is refused before it is given.
        busy: Cell<u32>,
        /// No token is given, whatever is waited.
        down: bool,
        did: RefCell<Vec<Did>>,
        /// Whether the command is interrupted, and whether a hand-over does it.
        cut: Cell<bool>,
        cuts: bool,
        /// Whether the first push of the settings does.
        cuts_write: bool,
    }

    fn out(status: i32, stdout: &str) -> Output {
        Output {
            status: Some(status),
            stdout: stdout.as_bytes().to_vec(),
            stderr: String::new(),
            stderr_bytes: 0,
        }
    }

    impl Both {
        fn commit_named(&self) -> String {
            let env = std::fs::read_to_string(&self.file).unwrap();
            env.split_once('@')
                .map(|(_, rest)| rest[..40].to_owned())
                .unwrap_or_default()
        }
    }

    impl Runner for Both {
        fn plugin_records(&self) -> std::path::PathBuf {
            self.records.to_path_buf()
        }
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }
        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }
        fn hidden_files(
            &self,
            repo: &str,
        ) -> Result<Option<tehas_ports::Token>, crate::releases::Unanswered> {
            assert_eq!(repo, "acme/notes");
            if self.down {
                return Err("the gateway is down".to_owned().into());
            }
            if self.busy.get() > 0 {
                self.busy.set(self.busy.get() - 1);
                return Err(crate::releases::Unanswered::busy());
            }
            Ok(Some(tehas_ports::Token::new(
                tehas_ports::Secret::new("not-a-live-token"),
                tehas_ports::At::new(0),
            )))
        }
        fn interrupted(&self) -> bool {
            self.cut.get()
        }
        fn pause(&self, _: Duration) {
            self.did.borrow_mut().push(Did::Paused);
        }
        fn ask_git(
            &self,
            program: &str,
            args: &[String],
            env: &[(String, String)],
            cap: usize,
            bound: Duration,
        ) -> io::Result<Output> {
            self.git.ask_git(program, args, env, cap, bound)
        }
        fn ask(&self, _: &str, args: &[String]) -> io::Result<Output> {
            let line = args.join(" ");
            if line.contains("api --json") {
                let sample = include_str!("../../../../vendor/tehas/api/api.sample.json");
                let mut api: serde_json::Value = serde_json::from_str(sample).unwrap();
                let words = api["features"].as_array_mut().unwrap();
                words.retain(|w| w != TAKES);
                if self.can {
                    words.push(TAKES.into());
                }
                return Ok(out(0, &api.to_string()));
            }
            if line.contains("plugin --json") {
                let row = serde_json::json!({"api": 1, "plugins": [
                    {"name": "notes", "kind": "plugin", "state": "ready"},
                ]});
                return Ok(out(0, &row.to_string()));
            }
            self.run("", args)
        }
        fn run(&self, _: &str, args: &[String]) -> io::Result<Output> {
            let line = args.join(" ");
            if line.contains("tehas update") {
                self.did.borrow_mut().push(Did::Updated);
            } else if line.contains("instance.env") {
                let named = Did::Named(self.commit_named());
                self.did.borrow_mut().push(named);
                if self.cuts_write && !self.cut.replace(true) {
                    return Ok(out(130, ""));
                }
            }
            Ok(out(0, ""))
        }
        fn input_within(
            &self,
            _: &str,
            args: &[String],
            stdin: &[u8],
            _: Duration,
        ) -> io::Result<Output> {
            assert!(stdin.starts_with(b"PACK"));
            let commit = args.last().unwrap().clone();
            self.did.borrow_mut().push(Did::Took(commit));
            self.cut.set(self.cuts);
            Ok(out(self.takes, ""))
        }
    }

    /// The end of a push to a factory that runs `running`, for the plugin
    /// notes at `commit` as version 1.2.0.
    fn pushed(both: &Both, commit: &str, running: &[RunningPlugin]) -> Result<(), String> {
        pushed_after(both, commit, running, false)
    }

    /// [`pushed`], `updated` when the factory was moved to another release.
    fn pushed_after(
        both: &Both,
        commit: &str,
        running: &[RunningPlugin],
        updated: bool,
    ) -> Result<(), String> {
        let mut s = with("view");
        s.plugins[0].commit = commit.to_owned();
        let m = Machine {
            name: A,
            user: "tehas",
            image: "",
            cpus: 1,
            memory_gib: 1,
        };
        let env = |lines: &[(String, String)]| {
            let all: Vec<&str> = lines.iter().map(|(_, value)| value.as_str()).collect();
            Ok(all.join("\n"))
        };
        let mut host = Host {
            r: both,
            m: &m,
            ids: Ids {
                uid: 1000,
                gid: 1000,
            },
            root: Some("https://example.org/"),
            tag: "v2.31.0",
            env,
            file: &both.file,
            say: &mut |_| {},
        };
        finish(&mut host, &s, &s.factories[A], running, updated)
    }

    /// A repository with its version 1.2.0 tagged, and that commit.
    fn hidden(name: &str) -> (Repo, String, Both) {
        let repo = Repo::new(name);
        repo.write("tehas-plugin.json", b"{}\n");
        let commit = repo.commit();
        repo.git(&["tag", "v1.2.0"]);
        let records = testing::TestDir::new(name);
        let both = Both {
            git: repo.runner(),
            file: records.join("instance.env"),
            records,
            takes: 0,
            can: true,
            busy: Cell::new(0),
            down: false,
            did: RefCell::default(),
            cut: Cell::new(false),
            cuts: false,
            cuts_write: false,
        };
        (repo, commit, both)
    }

    #[test]
    fn a_hidden_plugin_is_fetched_with_the_token_and_handed_to_its_factory() {
        let (_repo, commit, both) = hidden("plugin-floor-takes");
        assert_eq!(pushed(&both, &commit, &[]), Ok(()));
        let want = [Did::Named(commit.clone()), Did::Took(commit), Did::Updated];
        assert_eq!(both.did.into_inner(), want);
    }

    #[test]
    fn a_token_that_another_push_just_had_is_asked_for_once_more() {
        let (_repo, commit, mut both) = hidden("plugin-floor-busy");
        both.busy = Cell::new(1);
        assert_eq!(pushed(&both, &commit, &[]), Ok(()));
        assert_eq!(both.did.borrow()[0], Did::Paused);
        both.busy = Cell::new(2);
        assert!(pushed(&both, &commit, &[]).unwrap_err().contains("busy"));
        // Nothing else is cured by a minute.
        let (_repo, commit, mut both) = hidden("plugin-floor-down");
        both.down = true;
        assert!(pushed(&both, &commit, &[]).unwrap_err().contains("is down"));
        assert!(!both.did.borrow().contains(&Did::Paused));
    }

    #[test]
    fn what_ran_is_named_again_before_the_update_when_the_factory_refuses() {
        let (_repo, commit, mut both) = hidden("plugin-floor-refuses");
        both.takes = 3;
        let why = pushed(&both, &commit, &[runs(REPO, &["view"])]).unwrap_err();
        assert!(why.contains("refused it"), "{why}");
        let want = [
            Did::Named(commit.clone()),
            Did::Took(commit),
            Did::Named(OLD.to_owned()),
            Did::Updated,
        ];
        assert_eq!(both.did.into_inner(), want);
    }

    #[test]
    fn an_interrupt_at_the_hand_over_leaves_no_line_without_code() {
        let (_repo, commit, mut both) = hidden("plugin-floor-cut");
        both.takes = 130;
        both.cuts = true;
        pushed(&both, &commit, &[runs(REPO, &["view"])]).unwrap_err();
        let want = [
            Did::Named(commit.clone()),
            Did::Took(commit),
            Did::Named(OLD.to_owned()),
        ];
        assert_eq!(both.did.into_inner()[..3], want);
    }

    /// The push may have reached the machine though its command was ended.
    #[test]
    fn an_interrupt_at_the_push_of_the_lines_puts_them_back() {
        let (_repo, commit, mut both) = hidden("plugin-floor-cut-push");
        both.cuts_write = true;
        pushed(&both, &commit, &[runs(REPO, &["view"])]).unwrap_err();
        let want = [Did::Named(commit), Did::Named(OLD.to_owned())];
        assert_eq!(both.did.into_inner(), want);
        // After a move its plugins are off, and stay so.
        let (_repo, commit, mut both) = hidden("plugin-floor-cut-move");
        both.cuts_write = true;
        pushed_after(&both, &commit, &[runs(REPO, &["view"])], true).unwrap_err();
        assert_eq!(both.commit_named(), OLD);
        let lines = std::fs::read_to_string(&both.file).unwrap();
        assert_eq!(lines.lines().last(), Some("notes"), "{lines}");
    }

    /// Neither a factory that cannot take it nor a commit that is not its
    /// version's gets as far as the hand-over.
    #[test]
    fn code_that_must_not_go_is_not_handed_over() {
        let (_repo, commit, mut both) = hidden("plugin-floor-not");
        both.can = false;
        let why = pushed(&both, &commit, &[]).unwrap_err();
        assert!(why.contains(TAKES), "{why}");
        both.can = true;
        let why = pushed(&both, OLD, &[]).unwrap_err();
        assert!(why.contains("its version 1.2.0 is at"), "{why}");
        let took = |d: &Did| matches!(d, Did::Took(_));
        assert!(!both.did.borrow().iter().any(took), "{:?}", both.did);
    }
}
