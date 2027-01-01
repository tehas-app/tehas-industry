//! Whether the app's cycle token can push: the proof `tehas update` and
//! `install.sh --check` make before a factory starts work on a new version.
//!
//! A cycle's container pushes with the app's narrowed token, which
//! `tehasbot adapter-token --cycle` makes. A token that has never pushed can
//! still be refused, and then every start stops at the sandbox's push check.
//! So the update asks it once: a dry-run push from the product checkout to
//! the origin a cycle's tree is cloned with, to the branch the sandbox's own
//! check names. A dry run needs the same credentials a real push does and
//! creates nothing.
//!
//! The token reaches git by its environment through a credential helper of
//! this command's own, never on a command line. Every other helper is dropped,
//! so neither the host's gh nor a stored credential answers in its place.
//!
//! Nothing is proven on a host with no product checkout or no tehasbot: that
//! is no proof and no fault, and the callers print nothing for it.

use super::timed;
use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tehas_core::broken_off::{self, Said};
use tehas_core::call;
use tehas_core::git_call::{self, At};

/// One answer of tehasbot adapter-token.
const TOKEN_LIMIT: u32 = 60;
/// The dry-run push.
const PUSH_LIMIT: u32 = 60;
/// The ref the sandbox's push check names (tehas_core::sandbox::push_check).
const REFSPEC: &str = "HEAD:refs/heads/tehas-preflight";
/// The token is read from this variable by the helper below.
const TOKEN_VAR: &str = "GH_TOKEN";
/// git's credential helper for the proof: the token from the environment,
/// signed with the one word [`crate::github::GIT_ACCESS_TOKEN`], which the
/// mint keeps as `user` beside the token too
/// (tehas-app/tehas-factory#5087).
pub(crate) fn helper() -> String {
    format!(
        "credential.helper=!f() {{ test \"$1\" = get || exit 0; echo username={}; echo \"password=$GH_TOKEN\"; }}; f",
        crate::github::GIT_ACCESS_TOKEN
    )
}
/// The lines of what git or tehasbot said that a finding shows.
const SHOWN: usize = 3;
/// How the lines of tehasbot adapter-token begin. openssl and curl run under it, and timeout
/// before it.
const BOT_SAYS: &[&str] = &[
    "tehas: ",
    "tehas adapter-token: ",
    "tehasbot adapter-token: ",
];

/// What the proof found.
#[derive(Debug, PartialEq)]
pub(crate) enum Proof {
    /// The account the token acts as can push.
    Pushes(String),
    /// tehasbot made no cycle token; what it said.
    NoToken(Vec<String>),
    /// The account, and why the dry-run push gave no answer that says whether it can.
    Unproven(String, String),
    /// The account, and what git said when the dry-run push was refused.
    Refused(String, Vec<String>),
    /// The account, on a read-only instance: its cycle token may not push, so
    /// no push is asked of it.
    ReadOnly(String),
}

impl Proof {
    /// Whether a factory may start work on it: the token pushes, or the
    /// instance is read-only and its token is not meant to.
    pub fn starts(&self) -> bool {
        matches!(self, Proof::Pushes(_) | Proof::ReadOnly(_))
    }
}

/// How a program is run: its exit status, its standard output and its
/// standard error, apart, so a token on the one never reaches the other. An answer that may
/// not be whole is none, and Err says why.
pub(crate) trait Shell {
    fn run(&mut self, cmd: &mut Command) -> Result<(i32, String, Said), String>;
}

pub(crate) struct Real;

impl Shell for Real {
    fn run(&mut self, cmd: &mut Command) -> Result<(i32, String, Said), String> {
        let (rc, out, err) =
            call::answer_until_its_end(cmd.stdin(Stdio::null())).map_err(|e| e.to_string())?;
        Ok((rc, String::from_utf8_lossy(&out).into_owned(), err))
    }
}

fn tehasbot(home: &Path) -> PathBuf {
    home.join("bin/tehasbot")
}

/// The product checkout the proof pushes from, when this host has one and the
/// tehasbot that makes the token: TEHAS_WORK_REPO, as the settings gave it.
pub(crate) fn product(home: &Path) -> Option<PathBuf> {
    let tree = PathBuf::from(env::var_os("TEHAS_WORK_REPO").filter(|t| !t.is_empty())?);
    let runs = tehas_core::file::runnable(&tehasbot(home));
    (runs && tree.join(".git").exists()).then_some(tree)
}

/// The last lines of what tehasbot is told to have said, with a line of its own when it
/// said nothing.
fn last(said: &Said, what: &str) -> Vec<String> {
    if said.silent() {
        return vec![format!("{what} said nothing")];
    }
    let said = said.told_as_ours(BOT_SAYS);
    let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(SHOWN)..]
        .iter()
        .map(|l| l.trim_end().to_string())
        .collect()
}

/// The dry-run push, with the token in its environment and no helper but this
/// command's.
fn push(tree: &Path, token: &str) -> Command {
    let mut git = git_call::by(|git| timed(PUSH_LIMIT, git), At::Checkout(tree));
    git.args(["-c", "credential.helper=", "-c", &helper()])
        .args(["push", "--dry-run", "origin", REFSPEC])
        .env(TOKEN_VAR, token)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_ASKPASS")
        .env_remove("SSH_ASKPASS")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS");
    git
}

/// The account the check names: the words after "acting as " on its
/// account line, when they are there.
fn check_account(said: &str) -> Option<String> {
    said.lines().find_map(|l| {
        l.split_once("acting as ")
            .map(|(_, who)| who.trim().to_string())
            .filter(|who| !who.is_empty())
    })
}

/// Make the cycle token and push with it once.
pub(crate) fn prove(home: &Path, tree: &Path, sh: &mut impl Shell) -> Proof {
    prove_of(
        home,
        tree,
        sh,
        tehas_core::read_only::on(),
        crate::github::names_upstream(),
    )
}

/// [`prove`] with the read-only setting and the path given, not read, so a
/// test asks for each without changing the process's environment. A
/// read-only instance's token is still made, and then not pushed with.
fn prove_of(
    home: &Path,
    tree: &Path,
    sh: &mut impl Shell,
    read_only: bool,
    upstream: bool,
) -> Proof {
    let bot = tehasbot(home);
    // The check is an App ask: with an upstream named it refuses with
    // 78, so nothing is asked of it and the account is named by the
    // path the token came along. It mints nothing and says who the app
    // acts as; a refused check says that too.
    let account = if upstream {
        "the cycle token through the upstream".to_string()
    } else {
        let check = sh.run(timed(TOKEN_LIMIT, &bot).args(["adapter-token", "--check"]));
        let account = check.ok().and_then(|(_, said, _)| check_account(&said));
        account.unwrap_or_else(|| "the app (its login could not be read)".to_string())
    };
    let made = sh.run(timed(TOKEN_LIMIT, &bot).args(["adapter-token", "--cycle"]));
    let (rc, token, said) = match made {
        Ok(made) => made,
        Err(why) => return Proof::NoToken(vec![why]),
    };
    let token = token.trim();
    if rc != 0 || token.is_empty() {
        let what = format!("tehasbot adapter-token --cycle (exit {rc})");
        return Proof::NoToken(last(&said, &what));
    }
    if read_only {
        return Proof::ReadOnly(account);
    }
    let (rc, _, err) = match sh.run(&mut push(tree, token)) {
        Ok(pushed) => pushed,
        Err(why) => return Proof::Unproven(account, why),
    };
    if rc == 0 {
        return Proof::Pushes(account);
    }
    let mut said = vec![err.told()];
    if rc == 124 || rc == 137 {
        said.retain(|told| told != broken_off::NOT_SHOWN);
        said.push(format!("the dry-run push gave no answer in {PUSH_LIMIT}s"));
    }
    Proof::Refused(account, said)
}

/// What the app has to be given for the token to push. `upstream` is
/// what [`crate::github::names_upstream`] says: with an upstream named
/// the cycle token comes from the adapter host and the `--check` ask
/// has no route, so those words name the path instead (#4421 G2b).
fn fix(repo: &str, upstream: bool) -> Vec<String> {
    if upstream {
        // The token is the upstream's mint: the words name the adapter
        // host as where it is made, and the App they speak of is the
        // upstream's own, installed where the upstream mints.
        return vec![
            format!("  The cycle token is minted through the adapter host, narrowed to {repo} with Contents and Pull requests write and Issues read."),
            format!("  The upstream mints it from its own app, installed where the upstream mints: install that app on {repo} with those permissions, under the account that owns {repo}, and accept the permissions it asks for; a ruleset must let it push tehas/ branches."),
            "  With an upstream named the cycle token is minted through the adapter host: tehasbot adapter-token --cycle answers it or says the cause, and --check asks the adapter's app alone and has no route through an upstream; then run tehas update --check again.".to_string(),
        ];
    }
    vec![
        format!("  The cycle token is that of the adapter's app, narrowed to {repo} with Contents and Pull requests write and Issues read."),
        format!("  Install the app on {repo} with those permissions, under the account that owns {repo}, and accept the permissions it asks for; a ruleset must let it push tehas/ branches."),
        "  tehasbot adapter-token --cycle --check says what the token reaches; then run tehas update --check again.".to_string(),
    ]
}

/// The report's lines for a proof: `Cycle token:` and a word, then why.
/// `upstream` names the path the cycle token is asked along.
pub(crate) fn lines(proof: &Proof, repo: &str, upstream: bool) -> Vec<String> {
    let mut lines = match proof {
        Proof::Pushes(account) => {
            return vec![format!("Cycle token:  OK ({account} can push to origin)")]
        }
        Proof::ReadOnly(account) => {
            return vec![format!(
                "Cycle token:  OK (read-only: {account} may not push, so no push was asked)"
            )]
        }
        Proof::Unproven(account, why) => {
            return vec![
                format!(
                "Cycle token:  NOT PROVEN (the dry-run push of {account} to origin gave no answer)"
            ),
                format!("    {why}"),
            ]
        }
        Proof::NoToken(said) => {
            let mut l = vec!["Cycle token:  CANNOT PUSH (the app made no cycle token)".to_string()];
            l.extend(said.iter().map(|s| format!("    {s}")));
            l
        }
        Proof::Refused(account, said) => {
            let mut l = vec![format!(
                "Cycle token:  CANNOT PUSH ({account} was refused a dry-run push to origin)"
            )];
            l.extend(said.iter().map(|s| format!("    {s}")));
            l
        }
    };
    lines.extend(fix(repo, upstream));
    lines
}

/// The product repository the fix names.
pub(crate) fn repo() -> String {
    env::var("TEHAS_REPO")
        .ok()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "the product repository".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use tehas_core::git_pins::PINS;

    /// The answers a test gives, in order, and the calls it was asked.
    #[derive(Default)]
    struct Fake {
        answers: VecDeque<Result<(i32, String, Said), String>>,
        asked: Vec<(Vec<String>, Option<String>)>,
    }

    impl Fake {
        fn answering(answers: &[(i32, &str, &str)]) -> Fake {
            Fake {
                answers: answers
                    .iter()
                    .map(|(rc, o, e)| {
                        let said = Said::of(format!("{e}\n").as_bytes(), true);
                        Ok((*rc, o.to_string(), said))
                    })
                    .collect(),
                ..Fake::default()
            }
        }
    }

    impl Shell for Fake {
        fn run(&mut self, cmd: &mut Command) -> Result<(i32, String, Said), String> {
            let words = std::iter::once(cmd.get_program())
                .chain(cmd.get_args())
                .map(|w| w.to_string_lossy().into_owned())
                .collect();
            let token = cmd
                .get_envs()
                .find(|(k, _)| *k == TOKEN_VAR)
                .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));
            self.asked.push((words, token));
            self.answers.pop_front().unwrap_or(Err("no answer".into()))
        }
    }

    /// What a good check answers.
    const CHECKED: &str = "app 9, installation 77, acting as acme-factory[bot]\n";

    #[test]
    fn a_read_only_instance_makes_its_token_and_asks_no_push() {
        let mut sh = Fake::answering(&[(0, CHECKED, ""), (0, "ghs_cycle\n", "")]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, true, false);
        assert_eq!(got, Proof::ReadOnly("acme-factory[bot]".into()));
        assert!(got.starts());
        assert_eq!(sh.asked.len(), 2, "{:?}", sh.asked);
        assert!(sh
            .asked
            .iter()
            .all(|(words, _)| !words.contains(&"push".to_string())));
        assert_eq!(
            lines(&got, "acme/widget", false),
            ["Cycle token:  OK (read-only: acme-factory[bot] may not push, so no push was asked)"]
        );
    }

    #[test]
    fn a_read_only_instance_with_no_token_is_still_a_fault() {
        let mut sh = Fake::answering(&[(0, CHECKED, ""), (1, "", "tehas: no key\n")]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, true, false);
        assert!(matches!(got, Proof::NoToken(_)), "{got:?}");
        assert!(!got.starts());
    }

    const PUSH_403: &str = "remote: Write access to repository not granted.\nfatal: unable to access 'https://github.com/acme/widget.git/': The requested URL returned error: 403";

    #[test]
    fn the_cycle_token_is_made_then_pushed_with_by_its_environment_alone() {
        let mut sh = Fake::answering(&[
            (0, CHECKED, ""),
            (0, "ghs_cycle\n", ""),
            (
                0,
                "",
                "To https://github.com/acme/widget.git\n * [new branch] HEAD -> tehas-preflight",
            ),
        ]);
        // git is asked for its version there.
        let d = tehas_core::testdir::TestDir::new("push-words");
        let got = prove_of(Path::new("/h"), d.path(), &mut sh, false, false);
        assert_eq!(got, Proof::Pushes("acme-factory[bot]".into()));
        assert!(got.starts());
        let calls: Vec<&[String]> = sh.asked.iter().map(|(w, _)| &w[4..]).collect();
        assert_eq!(calls[0], ["/h/bin/tehasbot", "adapter-token", "--check"]);
        assert_eq!(calls[1], ["/h/bin/tehasbot", "adapter-token", "--cycle"]);
        let (at, helper) = (d.path().display().to_string(), helper());
        let front = ["git", "-C", &at];
        let words = [
            "-c",
            "credential.helper=",
            "-c",
            &helper,
            "push",
            "--dry-run",
            "origin",
            REFSPEC,
        ];
        assert!(calls[2].starts_with(&front.map(String::from)));
        assert!(calls[2].ends_with(&words.map(String::from)));
        let pins = &calls[2][front.len()..calls[2].len() - words.len()];
        assert_eq!(pins[..PINS.len()], *PINS);
        // Each call is bounded, and the token is in no word, only in git's
        // environment.
        for (words, _) in &sh.asked {
            assert_eq!(words[0], "timeout");
            assert!(!words.iter().any(|w| w.contains("ghs_cycle")));
        }
        assert_eq!(sh.asked[2].1.as_deref(), Some("ghs_cycle"));
        assert_eq!(sh.asked[0].1, None);
    }

    /// The one push of a host with the token in its environment: the checkout's
    /// pre-push gets neither, and the answer is what it was.
    #[test]
    fn the_push_check_runs_no_hook_of_the_checkout_and_still_answers() {
        let d = tehas_core::testdir::TestDir::new("push-hook");
        let (home, tree, ran) = (d.join("home"), d.join("tree"), d.join("ran"));
        let git = |args: &[&str]| {
            tehas_core::testing::git()
                .arg("-C")
                .arg(d.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(git(&["init", "-q", "--bare", "origin.git"]));
        assert!(git(&["clone", "-q", "origin.git", "tree"]));
        let empty = ["-C", "tree", "commit", "-q", "--allow-empty", "-m", "one"];
        assert!(git(&empty));
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let bot = "#!/bin/sh\n[ \"$2\" = --cycle ] && echo ghs_cycle || echo 'acting as bot'\n";
        tehas_core::testing::write_exe(tehasbot(&home), bot).unwrap();
        let hook = format!(
            "#!/bin/sh\necho \"${{{TOKEN_VAR}}}\" >'{}'\n",
            ran.display()
        );
        std::fs::create_dir_all(tree.join(".git/hooks")).unwrap();
        tehas_core::testing::write_exe(tree.join(".git/hooks/pre-push"), hook).unwrap();
        // git itself runs it.
        assert!(git(&[
            "-C",
            "tree",
            "push",
            "-q",
            "--dry-run",
            "origin",
            REFSPEC
        ]));
        assert!(ran.exists(), "the fixture's hook does not run");
        std::fs::remove_file(&ran).unwrap();

        let proof = || prove_of(&home, &tree, &mut Real, false, false);
        assert_eq!(proof(), Proof::Pushes("bot".into()));
        assert!(!ran.exists(), "the checkout's hook ran");
        std::fs::remove_dir_all(d.join("origin.git")).unwrap();
        let refused = proof();
        assert!(
            matches!(&refused, Proof::Refused(who, said) if who == "bot" && !said.is_empty()),
            "{refused:?}"
        );
    }

    /// A program that one of the calls left running holds nobody up. One that holds the
    /// words leaves the answer whole; one that holds the answer makes it no token.
    #[test]
    fn a_program_left_running_is_not_waited_for_and_its_answer_is_no_token() {
        let d = tehas_core::testdir::TestDir::new("push-left");
        let (home, tree) = (d.join("home"), d.join("tree"));
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let made = |left: &str| {
            let bot = format!(
                "#!/bin/sh\n[ \"$2\" = --cycle ] || exec echo 'acting as bot'\n{left}\necho ghs_cycle\n"
            );
            tehas_core::testing::write_exe(tehasbot(&home), bot).unwrap();
            prove_of(&home, &tree, &mut Real, true, false)
        };
        let begun = std::time::Instant::now();
        assert_eq!(made("sleep 90 >/dev/null &"), Proof::ReadOnly("bot".into()));
        let held = made("sleep 90 2>/dev/null &");
        assert!(
            matches!(&held, Proof::NoToken(said) if said[0].contains("may not be whole")),
            "{held:?}"
        );
        let took = begun.elapsed();
        assert!(took < std::time::Duration::from_secs(60), "{took:?}");
    }

    /// openssl runs under tehasbot and timeout before it, and both write where it writes.
    #[test]
    fn what_another_program_says_under_tehasbot_is_not_shown() {
        let said = "Could not find private key from /h/madeUp01\n\
                    tehas: the adapter's app is not installed on a/b\n\
                    timeout: failed to execute madeUp02";
        let mut sh = Fake::answering(&[(0, CHECKED, ""), (1, "", said)]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false);
        let ours = "tehas: the adapter's app is not installed on a/b";
        let want = [ours, broken_off::NOT_SHOWN].map(String::from).to_vec();
        assert_eq!(got, Proof::NoToken(want));
    }

    /// A push that ended well while another program holds its answer was not refused: no app
    /// is said to lack a right.
    #[test]
    fn a_push_whose_answer_is_held_is_not_proven_and_not_refused() {
        let mut sh = Fake::answering(&[(0, CHECKED, ""), (0, "ghs_cycle", "")]);
        sh.answers.push_back(Err(call::HELD.to_string()));
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false);
        assert!(!got.starts(), "{got:?}");
        let lines = lines(&got, "a/b", false);
        let account = "Cycle token:  NOT PROVEN (the dry-run push of acme-factory[bot] to origin gave no answer)";
        assert_eq!(lines, [account.to_string(), format!("    {}", call::HELD)]);
    }

    #[test]
    fn the_helper_answers_only_a_get_with_the_token_of_its_environment() {
        let built = helper();
        let script = built.strip_prefix("credential.helper=!").unwrap();
        // git runs the helper as `<script> <verb>` in a shell.
        let run = |verb: &str| {
            let out = Command::new("sh")
                .args(["-c", &format!("{script} {verb}")])
                .env(TOKEN_VAR, "ghs_x")
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        // The name it answers is the one constant the mint names with too.
        assert_eq!(
            run("get"),
            format!(
                "username={}\npassword=ghs_x\n",
                crate::github::GIT_ACCESS_TOKEN
            )
        );
        assert_eq!(run("store"), "");
        assert_eq!(run("erase"), "");
    }

    #[test]
    fn a_refused_push_names_the_account_and_the_faults_that_git_named() {
        let mut sh =
            Fake::answering(&[(0, CHECKED, ""), (0, "ghs_cycle", ""), (128, "", PUSH_403)]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false);
        let Proof::Refused(account, said) = &got else {
            panic!("{got:?}");
        };
        assert_eq!(account, "acme-factory[bot]");
        let named = "returned error: 403, access to repository not granted (rest hidden)";
        assert_eq!(said[..], [named]);
        assert!(!got.starts());
        let lines = lines(&got, "acme/widget", false);
        assert_eq!(
            lines[0],
            "Cycle token:  CANNOT PUSH (acme-factory[bot] was refused a dry-run push to origin)"
        );
        assert_eq!(lines[1], format!("    {named}"));
        assert!(lines
            .iter()
            .any(|l| l.contains("Install the app on acme/widget")));
        assert!(lines.last().unwrap().contains("tehas update --check"));
    }

    #[test]
    fn a_token_that_git_echoes_is_not_shown() {
        let mut sh = Fake::answering(&[
            (0, "a[bot]", ""),
            (0, "ghs_cycle", ""),
            (
                128,
                "",
                "fatal: https://x-access-token:ghs_abcdefghijklmnopqrstuvwxyz0123456789@github.com/a/b denied",
            ),
        ]);
        let Proof::Refused(_, said) =
            prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false)
        else {
            panic!("not refused");
        };
        assert_eq!(said[..], [broken_off::NOT_SHOWN]);
    }

    #[test]
    fn no_cycle_token_is_said_with_tehasbots_words_and_nothing_is_pushed() {
        let mut sh = Fake::answering(&[
            (0, "a[bot]", ""),
            (
                1,
                "",
                "tehas: the code host's answer for the app's token held no token and expiry\n",
            ),
        ]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false);
        assert_eq!(
            got,
            Proof::NoToken(vec![
                "tehas: the code host's answer for the app's token held no token and expiry".into()
            ])
        );
        assert_eq!(sh.asked.len(), 2);
        assert_eq!(
            lines(&got, "a/b", false)[..2],
            [
                "Cycle token:  CANNOT PUSH (the app made no cycle token)".to_string(),
                "    tehas: the code host's answer for the app's token held no token and expiry"
                    .into()
            ]
        );
        // A token program that exits 0 with nothing is no token either.
        let mut sh = Fake::answering(&[(1, "", ""), (0, "\n", "")]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false);
        assert_eq!(
            got,
            Proof::NoToken(vec![
                "tehasbot adapter-token --cycle (exit 0) said nothing".into()
            ])
        );
    }

    #[test]
    fn a_push_that_never_answers_is_refused_with_the_wait_and_an_unread_login_is_said() {
        let mut sh = Fake::answering(&[(1, "", ""), (0, "ghs_cycle", ""), (124, "", "")]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, false);
        assert_eq!(
            got,
            Proof::Refused(
                "the app (its login could not be read)".into(),
                vec![format!("the dry-run push gave no answer in {PUSH_LIMIT}s")]
            )
        );
    }

    #[test]
    fn the_upstream_proof_names_the_cycle_token_and_asks_no_login() {
        // With an upstream named the check ask refuses with 78, so the
        // proof asks nothing of it: the account is the cycle token
        // through the upstream, and no line says a login could not be
        // read. A good dry-run push: two asks, the token and the push.
        let mut sh = Fake::answering(&[(0, "ghs_cycle\n", ""), (0, "", "ok")]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, true);
        assert_eq!(
            got,
            Proof::Pushes("the cycle token through the upstream".into())
        );
        assert!(got.starts());
        assert_eq!(sh.asked.len(), 2, "{:?}", sh.asked);
        assert!(
            sh.asked.iter().all(|(words, _)| {
                !words.contains(&"--login".to_string()) && !words.contains(&"--check".to_string())
            }),
            "the proof asked the login on the upstream path: {:?}",
            sh.asked
        );
        assert_eq!(
            lines(&got, "acme/widget", true),
            ["Cycle token:  OK (the cycle token through the upstream can push to origin)"]
        );
        // A refused push names the same account and no unread login.
        let mut sh = Fake::answering(&[(0, "ghs_cycle", ""), (128, "", PUSH_403)]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, false, true);
        let Proof::Refused(account, _) = &got else {
            panic!("{got:?}");
        };
        assert_eq!(account, "the cycle token through the upstream");
        let said = lines(&got, "acme/widget", true);
        assert!(
            said.iter()
                .all(|l| !l.contains("its login could not be read")),
            "{said:?}"
        );
        // Read-only, no push is asked and still no login ask.
        let mut sh = Fake::answering(&[(0, "ghs_cycle\n", "")]);
        let got = prove_of(Path::new("/h"), Path::new("/t"), &mut sh, true, true);
        assert_eq!(
            got,
            Proof::ReadOnly("the cycle token through the upstream".into())
        );
        assert!(sh.asked.iter().all(|(words, _)| {
            !words.contains(&"--login".to_string()) && !words.contains(&"--check".to_string())
        }));
    }

    #[test]
    fn a_push_is_ok_in_one_line() {
        assert_eq!(
            lines(&Proof::Pushes("a[bot]".into()), "a/b", false),
            ["Cycle token:  OK (a[bot] can push to origin)"]
        );
    }

    #[test]
    fn the_fix_words_name_the_path_the_token_is_asked_along() {
        let refused = Proof::NoToken(vec!["no token".into()]);

        // The direct path: the old words, the App's own check ask.
        let direct = lines(&refused, "acme/widget", false);
        assert!(
            direct
                .iter()
                .any(|l| l.contains("tehasbot adapter-token --cycle --check")),
            "{direct:?}"
        );
        assert!(direct.iter().all(|l| !l.contains("upstream")), "{direct:?}");

        // The upstream path: the words say where the cycle token comes
        // from and what to run there, and no line asks anyone to run the
        // `--check` ask along the upstream.
        let up = lines(&refused, "acme/widget", true);
        assert!(
            up.iter()
                .any(|l| l.contains("minted through the adapter host")
                    && l.contains("tehasbot adapter-token --cycle")),
            "{up:?}"
        );
        assert!(
            up.iter().all(|l| !l.contains("--cycle --check")),
            "the fix must not send anyone to --check on the upstream path: {up:?}"
        );
        assert!(
            up.last().unwrap().contains("tehas update --check"),
            "the words still end by sending the person to tehas update --check: {up:?}"
        );
        // The token is the upstream's mint: no line calls it the App's
        // own, and the install line names the App that stands at the
        // upstream, installed where the upstream mints.
        assert!(
            up.iter().all(|l| !l.contains("that of the adapter's app")),
            "the upstream words call the token the App's: {up:?}"
        );
        assert!(
            up.iter().any(
                |l| l.contains("The cycle token is minted through the adapter host")
                    && l.contains("narrowed to acme/widget")
            ),
            "the first line must name the upstream as where the token is minted: {up:?}"
        );
        assert!(
            up.iter()
                .any(|l| l.contains("install that app on acme/widget")
                    && l.contains("where the upstream mints")),
            "the install line must name the upstream's App: {up:?}"
        );
    }
}
