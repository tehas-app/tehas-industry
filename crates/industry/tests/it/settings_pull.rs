//! The host's settings pull, as its unit runs it: the `ExecStart` line of
//! `industry-pull.service` on a real git and this build's `industry`. A
//! change in the checkout that is the one that comes in stops no pull; any
//! other stops it as `git pull --ff-only` does, and stays as it was
//! (tehas-app/tehas-industry#3273). A merged commit whose settings the
//! check refuses never reaches the checkout: the last good one stays live,
//! and the refusal is kept for the loop (tehas-app/tehas-industry#3458).

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use provision::layout::Layout;

const FILE: &str = "factories/a/factory.toml";
const OTHER: &str = "factories/b/factory.toml";

/// `factory.toml` at `tag`, long enough that two changes far apart in it do
/// not touch.
fn factory(tag: &str) -> String {
    format!(
        "tag = \"{tag}\"\npool = \"main\"\nsize = \"small\"\n\n[limits]\npriority = \"normal\"\n"
    )
}

/// Where the settings are in the repository: the example's, which pass the
/// check. The other files of the tests stand beside them.
const SETTINGS: &str = "settings";

struct Host {
    root: testing::TestDir,
    checkout: PathBuf,
    line: String,
}

impl Host {
    /// A settings repository, a clone of it, and the host's checkout, both
    /// at the tag v1.
    fn new() -> Host {
        let root = testing::TestDir::new("industry-settings-pull");
        let l = Layout::under(&root);
        std::fs::create_dir_all(l.bin()).unwrap();
        symlink(env!("CARGO_BIN_EXE_industry"), l.bin().join("industry")).unwrap();
        let checkout = l.settings();
        std::fs::create_dir_all(checkout.parent().unwrap()).unwrap();
        let unit = provision::layout::units(&l, &checkout.join(SETTINGS), None)
            .into_iter()
            .find(|(name, _)| name == "industry-pull.service")
            .unwrap()
            .1;
        // As systemd reads the line: each $$ is a $ for the shell.
        let line = unit
            .lines()
            .find_map(|l| l.strip_prefix("ExecStart="))
            .unwrap()
            .replace("$$", "$");
        let h = Host {
            root,
            checkout,
            line,
        };
        let upstream = h.upstream();
        h.git(&h.root, &["init", "-q", "-b", "main", "upstream"]);
        testing::copy_example(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
            &upstream.join(SETTINGS),
            settings::adapter_cert_set,
        );
        for (file, text) in [
            (FILE, factory("v1")),
            (OTHER, factory("v1")),
            ("notes", "one\n".to_owned()),
        ] {
            write(&upstream, file, &text);
        }
        h.merge("the first settings");
        h.git(
            &h.root,
            &[
                "clone",
                "-q",
                &upstream.display().to_string(),
                &h.checkout.display().to_string(),
            ],
        );
        h
    }

    fn upstream(&self) -> PathBuf {
        self.root.join("upstream")
    }

    fn run(&self, program: &str, dir: &Path, args: &[&str]) -> Output {
        Command::new(program)
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let mut words = vec!["-c", "user.name=Test", "-c", "user.email=test@example.org"];
        words.extend(args);
        let out = self.run("git", dir, &words);
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// What stands in the upstream's folder, merged.
    fn merge(&self, what: &str) {
        self.git(&self.upstream(), &["add", "-A"]);
        self.git(&self.upstream(), &["commit", "-qm", what]);
    }

    /// The unit's line, as systemd runs it: whether it ended 0, and what it
    /// printed.
    fn pull(&self) -> (bool, String) {
        let out = self.run("/bin/sh", &self.root, &["-c", &self.line]);
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn head(&self) -> String {
        self.git(&self.checkout, &["rev-parse", "HEAD"])
    }

    fn merged(&self) -> String {
        self.git(&self.upstream(), &["rev-parse", "HEAD"])
    }

    /// The change `git status` sees in the checkout.
    fn status(&self) -> String {
        self.git(&self.checkout, &["status", "--porcelain"])
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.checkout.join(file)).unwrap()
    }

    /// The pull goes through, the checkout is the upstream, and no change
    /// is left in it.
    fn arrives(&self) -> String {
        let (ok, said) = self.pull();
        assert!(ok, "{said}");
        assert_eq!(self.head(), self.merged());
        assert_eq!(self.status(), "");
        said
    }

    /// The pull is red, and HEAD, the index and every file are as before.
    fn stops(&self) -> String {
        let before = (self.head(), self.status(), self.staged());
        let (ok, said) = self.pull();
        assert!(!ok, "{said}");
        assert_eq!((self.head(), self.status(), self.staged()), before);
        said
    }

    fn staged(&self) -> String {
        self.git(&self.checkout, &["ls-files", "--stage"])
    }
}

fn write(dir: &Path, file: &str, text: &str) {
    let at = dir.join(file);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

#[test]
fn a_written_tag_that_is_merged_blocks_no_pull() {
    let h = Host::new();
    write(&h.checkout, FILE, &factory("v2"));
    write(&h.upstream(), FILE, &factory("v2"));
    write(&h.upstream(), "notes", "two\n");
    h.merge("a at v2");
    let said = h.arrives();
    assert!(said.contains(FILE), "the file passed over is named: {said}");
    assert_eq!(h.read("notes"), "two\n", "the rest of the merge arrives");
    // The next merges arrive as on any day.
    write(&h.upstream(), FILE, &factory("v3"));
    h.merge("a at v3");
    h.arrives();
    assert_eq!(h.read(FILE), factory("v3"));
}

#[test]
fn another_change_merged_to_the_same_file_still_stops_the_pull() {
    let more = factory("v2").replace("normal", "high");
    for (merged, what) in [
        (factory("v3"), "another tag"),
        (more, "the tag with another line beside it"),
    ] {
        let h = Host::new();
        write(&h.checkout, FILE, &factory("v2"));
        write(&h.upstream(), FILE, &merged);
        h.merge(what);
        let said = h.stops();
        assert!(said.contains("left as it is"), "{what}: {said}");
        let why = format!("{FILE} holds a change that is not the one that comes in");
        assert!(said.contains(&why), "{what}: {said}");
        assert_eq!(h.read(FILE), factory("v2"), "{what}");
    }
}

#[test]
fn a_tag_that_is_not_merged_stays_and_other_files_arrive() {
    let h = Host::new();
    write(&h.checkout, FILE, &factory("v2"));
    h.stays_pulled();
    write(&h.upstream(), OTHER, &factory("v9"));
    h.merge("b at v9");
    h.stays_pulled();
    assert_eq!(h.read(OTHER), factory("v9"));
    // Then its own merge arrives too.
    write(&h.upstream(), FILE, &factory("v2"));
    h.merge("a at v2");
    h.arrives();
}

impl Host {
    /// The pull is green and the written tag stands as the one change.
    fn stays_pulled(&self) {
        let (ok, said) = self.pull();
        assert!(ok, "{said}");
        assert_eq!(self.head(), self.merged());
        assert_eq!(self.read(FILE), factory("v2"));
        assert_eq!(self.status(), format!(" M {FILE}\n"));
    }
}

/// Every hand's change that is not the one that comes in, each beside a
/// file that is: the pull stops as a whole and moves nothing.
#[test]
fn nothing_a_person_wrote_is_lost() {
    type Hand = fn(&Host);
    let cases: [(&str, Hand); 7] = [
        ("the tag and one line more", |h| {
            write(&h.checkout, FILE, &(factory("v2") + "# mine\n"));
        }),
        ("something else staged, and the tag in the file", |h| {
            write(&h.checkout, FILE, &(factory("v1") + "# staged\n"));
            h.git(&h.checkout, &["add", FILE]);
            write(&h.checkout, FILE, &factory("v2"));
        }),
        ("a file mode", |h| {
            write(&h.checkout, FILE, &factory("v2"));
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(h.checkout.join(FILE), mode).unwrap();
        }),
        ("an untracked file that comes in otherwise", |h| {
            write(&h.checkout, FILE, &factory("v2"));
            write(&h.checkout, "new", "mine\n");
        }),
        ("another file changed", |h| {
            write(&h.checkout, FILE, &factory("v2"));
            write(&h.checkout, OTHER, &(factory("v1") + "# mine\n"));
        }),
        ("a link in the file's place", |h| {
            write(&h.root, "outside", &factory("v2"));
            std::fs::remove_file(h.checkout.join(FILE)).unwrap();
            symlink(h.root.join("outside"), h.checkout.join(FILE)).unwrap();
        }),
        ("a link in the place of the folder", |h| {
            write(&h.root, "outside/factory.toml", &factory("v2"));
            let folder = h.checkout.join("factories/a");
            std::fs::remove_dir_all(&folder).unwrap();
            symlink(h.root.join("outside"), &folder).unwrap();
        }),
    ];
    for (what, hand) in cases {
        let h = Host::new();
        hand(&h);
        let files = [FILE, OTHER, "new"].map(|f| std::fs::read(h.checkout.join(f)).ok());
        write(&h.upstream(), FILE, &factory("v2"));
        write(&h.upstream(), OTHER, &factory("v2"));
        write(&h.upstream(), "new", "theirs\n");
        h.merge(what);
        h.stops();
        let after = [FILE, OTHER, "new"].map(|f| std::fs::read(h.checkout.join(f)).ok());
        assert_eq!(after, files, "{what}");
    }
}

/// A new file that is not tracked, the same as the one that comes in: a
/// factory added on the host and merged from a clone.
#[test]
fn an_untracked_file_that_is_the_one_that_comes_in_blocks_no_pull() {
    let h = Host::new();
    write(&h.checkout, "factories/c/factory.toml", &factory("v1"));
    write(&h.upstream(), "factories/c/factory.toml", &factory("v1"));
    h.merge("c");
    h.arrives();
}

/// The same change staged by a person, or by a pull that was cut after it
/// staged it.
#[test]
fn a_staged_change_that_is_merged_blocks_no_pull() {
    let h = Host::new();
    write(&h.checkout, FILE, &factory("v2"));
    h.git(&h.checkout, &["add", FILE]);
    write(&h.upstream(), FILE, &factory("v2"));
    h.merge("a at v2");
    h.arrives();
}

/// A host whose pull has been stopped for days: several merges wait, one of
/// them a merge commit.
#[test]
fn a_checkout_blocked_for_several_merges_is_cleared() {
    let h = Host::new();
    let up = h.upstream();
    write(&h.checkout, FILE, &factory("v2"));
    h.git(&up, &["switch", "-qc", "tag"]);
    write(&up, FILE, &factory("v2"));
    h.merge("a at v2");
    h.git(&up, &["switch", "-q", "main"]);
    write(&up, "notes", "two\n");
    h.merge("notes");
    h.git(&up, &["merge", "-q", "--no-ff", "--no-edit", "tag"]);
    write(&up, OTHER, &factory("v5"));
    h.merge("b at v5");
    h.arrives();
}

/// Settings in a folder of their repository: the checkout is its top.
#[test]
fn settings_in_a_folder_of_the_repository_arrive() {
    let h = Host::new();
    let file = format!("industry/{FILE}");
    write(&h.upstream(), &file, &factory("v1"));
    h.merge("a folder");
    h.arrives();
    write(&h.checkout, &file, &factory("v2"));
    write(&h.upstream(), &file, &factory("v2"));
    h.merge("a at v2");
    h.arrives();
}

#[test]
fn a_checkout_on_no_branch_or_on_another_is_left_as_it_is() {
    for on in [&["switch", "-q", "--detach"][..], &["switch", "-qc", "x"]] {
        let h = Host::new();
        h.git(&h.checkout, on);
        write(&h.checkout, FILE, &factory("v2"));
        write(&h.upstream(), FILE, &factory("v2"));
        h.merge("a at v2");
        h.stops();
    }
    // A commit of the host's own: no fast-forward.
    let h = Host::new();
    write(&h.checkout, "notes", "mine\n");
    h.git(&h.checkout, &["commit", "-qam", "mine"]);
    write(&h.checkout, FILE, &factory("v2"));
    write(&h.upstream(), FILE, &factory("v2"));
    h.merge("a at v2");
    h.stops();
}

/// A pull that reaches no repository is red, with nothing to pass over.
#[test]
fn a_pull_that_reaches_no_repository_stays_red() {
    let h = Host::new();
    write(&h.checkout, FILE, &factory("v2"));
    std::fs::rename(h.upstream(), h.root.join("away")).unwrap();
    h.stops();
}

/// A file is compared as its bytes stand: one that only a conversion of git
/// makes the same is not the same, and no filter is run to find out.
#[test]
fn a_file_that_only_a_filter_makes_the_same_stops_the_pull() {
    let h = Host::new();
    write(&h.upstream(), ".gitattributes", "*.toml text\n");
    h.merge("attributes");
    h.arrives();
    let mine = factory("v2").replace('\n', "\r\n");
    write(&h.checkout, FILE, &mine);
    write(&h.upstream(), FILE, &factory("v2"));
    h.merge("a at v2");
    h.stops();
    assert_eq!(h.read(FILE), mine);
}

/// A merge, a cherry-pick, a revert, a rebase, a `git am` or a bisect of a
/// person is under way: nothing is staged into it.
#[test]
fn an_operation_that_is_under_way_is_left_alone() {
    type Begin = fn(&Host);
    let cases: [(&str, &str, Begin); 7] = [
        ("sequencer", "a cherry-pick or a revert", |h| {
            h.conflict(&["cherry-pick", "mine", "mine~1"]);
            // The first of the two is settled and committed.
            write(&h.checkout, "notes", "settled\n");
            h.git(&h.checkout, &["commit", "-qam", "settled"]);
            assert!(!h.checkout.join(".git/CHERRY_PICK_HEAD").exists());
        }),
        ("rebase-apply", "a rebase or git am", |h| {
            let patch = h.git(&h.checkout, &["format-patch", "-1", "--stdout", "mine"]);
            write(&h.root, "patch", &patch);
            h.conflict(&["am", &h.root.join("patch").display().to_string()]);
        }),
        ("MERGE_HEAD", "a merge", |h| {
            h.git(
                &h.checkout,
                &["merge", "-q", "--no-ff", "--no-commit", "mine"],
            );
        }),
        ("CHERRY_PICK_HEAD", "a cherry-pick", |h| {
            h.conflict(&["cherry-pick", "mine"])
        }),
        ("REVERT_HEAD", "a revert", |h| {
            h.git(&h.checkout, &["revert", "--no-commit", "HEAD"]);
        }),
        ("rebase-merge", "a rebase", |h| {
            h.conflict(&["rebase", "--onto", "main", "mine~1", "mine"])
        }),
        ("BISECT_LOG", "a bisect", |h| {
            h.git(&h.checkout, &["bisect", "start"]);
        }),
    ];
    for (mark, what, begin) in cases {
        let h = Host::new();
        write(&h.upstream(), "notes", "two\n");
        h.merge("notes");
        h.arrives();
        h.git(&h.checkout, &["switch", "-qc", "mine"]);
        for text in ["three\n", "four\n"] {
            write(&h.checkout, "notes", text);
            h.git(&h.checkout, &["commit", "-qam", text]);
        }
        h.git(&h.checkout, &["switch", "-q", "main"]);
        begin(&h);
        assert!(h.checkout.join(".git").join(mark).exists(), "{mark}");
        write(&h.checkout, FILE, &factory("v2"));
        write(&h.upstream(), FILE, &factory("v2"));
        h.merge("a at v2");
        let said = h.stops();
        assert!(said.contains(&format!("{what} is under way")), "{said}");
        assert_eq!(h.read(FILE), factory("v2"), "{what}");
    }
}

impl Host {
    /// A git command in the checkout that ends at a conflict.
    fn conflict(&self, args: &[&str]) {
        let mut words = vec!["-c", "user.name=Test", "-c", "user.email=test@example.org"];
        words.extend(args);
        let out = self.run("git", &self.checkout, &words);
        assert!(!out.status.success(), "{args:?}: {out:?}");
    }
}

/// The branch is locked, or a hook refuses it, once the index is written:
/// the words say what is staged, and the pull after that goes on.
#[test]
fn a_merge_that_git_refuses_says_what_is_staged() {
    let lock = |h: &Host| h.checkout.join(".git/refs/heads/main.lock");
    let hook = |h: &Host| h.checkout.join(".git/hooks/reference-transaction");
    for hooked in [false, true] {
        let h = Host::new();
        write(&h.checkout, FILE, &factory("v2"));
        write(&h.upstream(), FILE, &factory("v2"));
        h.merge("a at v2");
        let at = if hooked { hook(&h) } else { lock(&h) };
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        // The fetch's own refs pass; the branch does not move.
        let text = "#!/bin/sh\n[ \"$1\" = prepared ] || exit 0\n! grep -q ' refs/heads/main$'\n";
        std::fs::write(&at, if hooked { text } else { "" }).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        let before = h.head();
        let (ok, said) = h.pull();
        assert!(!ok, "{said}");
        assert_eq!(h.head(), before);
        assert_eq!(h.status(), format!("M  {FILE}\n"), "staged");
        assert!(!said.contains("left as it is"), "{said}");
        assert!(
            said.contains(&format!("Staged there now, as merged: {FILE}")),
            "{said}"
        );
        assert_eq!(h.read(FILE), factory("v2"));
        std::fs::remove_file(&at).unwrap();
        h.arrives();
    }
}

/// A checkout git refuses to read, as root meets it, is said in git's words,
/// which are not the same in each version.
#[test]
fn a_checkout_of_another_owner_is_refused_in_the_words_of_git() {
    let h = Host::new();
    let at = h.checkout.display().to_string();
    let asked = |program: &str, args: &[&str]| {
        let out = Command::new(program)
            .args(args)
            .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), said)
    };
    let (code, git) = asked("git", &["-C", &at, "rev-parse", "HEAD"]);
    if code == Some(0) {
        eprintln!("NOT RUN: this git reads the checkout of any owner");
        return;
    }
    let git = git.lines().next().unwrap();
    let state = h.root.join("state").display().to_string();
    let whole = ["--checkout", &at, "--repo", &at, "--state", &state];
    for args in [&["finish-pull"], &["pull"]] {
        let of = if args == &["pull"] {
            &whole[..]
        } else {
            &whole[..2]
        };
        let words = [&["settings"], &args[..], of].concat();
        let (code, said) = asked(env!("CARGO_BIN_EXE_industry"), &words);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains(git), "{git}: {said}");
        assert!(!said.contains("no commit"), "{said}");
    }
}

/// No kind of hook runs that a plain pull does not run. How often each
/// runs is held where the steps are, in industry-host's tests.
#[test]
fn no_hook_runs_that_a_pull_does_not_run() {
    let hooked = |local: bool| {
        let h = Host::new();
        let ran = h.root.join("ran");
        for hook in [
            "post-index-change",
            "post-merge",
            "post-checkout",
            "pre-commit",
        ] {
            let at = h.checkout.join(".git/hooks").join(hook);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, format!("#!/bin/sh\necho {hook} >>{}\n", ran.display())).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        if local {
            write(&h.checkout, FILE, &factory("v2"));
        }
        write(&h.upstream(), FILE, &factory("v2"));
        h.merge("a at v2");
        assert!(h.pull().0);
        let mut lines: Vec<String> = std::fs::read_to_string(&ran)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines.dedup();
        lines
    };
    assert_eq!(hooked(true), hooked(false));
}

/// Two pulls at once: whatever each answers, the checkout ends as the one
/// or the other leaves it, and one more pull is green.
#[test]
fn two_pulls_at_once_lose_nothing() {
    let h = Host::new();
    write(&h.checkout, FILE, &factory("v2"));
    write(&h.upstream(), FILE, &factory("v2"));
    h.merge("a at v2");
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| h.pull());
        }
    });
    assert_eq!(h.read(FILE), factory("v2"));
    h.arrives();
}

/// An older `industry` under this unit's line, as between the two steps of
/// a way back: its pull is a plain one, and what git refuses stays refused.
#[test]
fn an_older_industry_still_pulls_with_this_line() {
    let h = Host::new();
    let bin = Layout::under(&h.root).bin().join("industry");
    std::fs::remove_file(&bin).unwrap();
    std::fs::write(&bin, "#!/bin/sh\nexit 64\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    write(&h.upstream(), OTHER, &factory("v2"));
    h.merge("b at v2");
    h.arrives();
    write(&h.checkout, FILE, &factory("v2"));
    write(&h.upstream(), FILE, &factory("v2"));
    h.merge("a at v2");
    h.stops();
}

impl Host {
    /// The refusal the pull keeps for the loop, None when it keeps none.
    fn refusal(&self) -> Option<wire::PullRefused> {
        let at = Layout::under(&self.root)
            .state("pull")
            .join(wire::PULL_REFUSED);
        let bytes = std::fs::read(at).ok()?;
        Some(serde_json::from_slice(&bytes).unwrap())
    }

    /// The settings' industry.toml in the upstream, with `line` added.
    fn add_to_industry_toml(&self, line: &str) {
        let at = self.upstream().join(SETTINGS).join("industry.toml");
        let text = std::fs::read_to_string(&at).unwrap();
        std::fs::write(at, format!("{text}\n{line}\n")).unwrap();
    }
}

/// A merged commit whose settings the check refuses never reaches the
/// checkout: the last good commit stays live, the pull ends 78 naming the
/// refused commit and every problem, and the refusal is kept for the loop.
/// The next good commit goes live and takes the refusal away.
#[test]
fn a_refused_commit_leaves_the_last_good_one_live() {
    let h = Host::new();
    h.arrives();
    let good = h.head().trim().to_owned();
    let factory = h
        .upstream()
        .join(SETTINGS)
        .join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&factory).unwrap();
    std::fs::write(&factory, format!("nor_this = 2\n{text}")).unwrap();
    h.merge("a key the settings do not know");
    let bad = h.merged().trim().to_owned();
    let before = (h.head(), h.status(), h.staged());
    let out = h.run("/bin/sh", &h.root, &["-c", &h.line]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{said}");
    assert_eq!((h.head(), h.status(), h.staged()), before, "{said}");
    assert_eq!(h.head().trim(), good);
    assert!(
        said.contains(&format!(
            "the settings at {bad} are refused, so the checkout stays at {good}"
        )),
        "{said}"
    );
    let refusal = h.refusal().expect("the refusal is kept");
    assert_eq!(
        (refusal.commit.as_str(), refusal.live.as_str()),
        (bad.as_str(), good.as_str())
    );
    assert!(
        refusal.problems.iter().any(|p| p.contains("nor_this")),
        "{refusal:?}"
    );
    // Every problem the check found, in its words, in the journal too.
    for line in refusal.problems.iter().flat_map(|p| p.lines()) {
        assert!(
            said.contains(&format!("industry:   {line}")),
            "{line}: {said}"
        );
    }
    assert!(refusal.why().contains("factories/acme-web/factory.toml"));
    // Pulled again, it is judged and refused again, and stays out. The
    // journal has its problems once: this run says one line.
    let said = h.stops();
    assert!(
        said.contains(&format!(
            "the settings at {bad} are still refused, with {} problems, so the checkout stays at {good}",
            refusal.problems.len()
        )),
        "{said}"
    );
    assert!(!said.contains("nor_this"), "{said}");
    assert_eq!(h.head().trim(), good);
    assert_eq!(h.refusal().unwrap().problems, refusal.problems);

    // The fix is merged: it goes live, with what came between.
    let text = std::fs::read_to_string(&factory).unwrap();
    std::fs::write(&factory, text.replace("nor_this = 2\n", "")).unwrap();
    write(&h.upstream(), "notes", "two\n");
    h.merge("the keys are gone, and a note");
    let said = h.arrives();
    assert!(said.contains("checked"), "{said}");
    assert_eq!(h.read("notes"), "two\n");
    assert_eq!(h.refusal(), None, "the refusal is taken away");
}

/// The command the unit runs never ends with 64, which the unit takes for
/// an industry without it, for arguments it does not take: the checkout is
/// left as it is, and the unit does not pull unchecked.
#[test]
fn a_pull_with_arguments_it_does_not_take_is_no_older_industry() {
    let h = Host::new();
    write(&h.upstream(), OTHER, &factory("v2"));
    h.merge("b at v2");
    let before = h.head();
    let checkout = h.checkout.display().to_string();
    let repo = h.checkout.join(SETTINGS).display().to_string();
    let state = h.root.join("state").display().to_string();
    for args in [
        vec![],
        vec!["--checkout", &checkout],
        vec!["--checkout", &checkout, "--repo", &repo, "--state"],
        vec![
            "--checkout",
            &checkout,
            "--repo",
            &repo,
            "--state",
            &state,
            "--more",
        ],
        vec![
            "--checkout",
            &checkout,
            "--checkout",
            &checkout,
            "--repo",
            &repo,
            "--state",
            &state,
        ],
        vec!["--nor-this", "x"],
    ] {
        let mut words = vec!["settings", "pull"];
        words.extend(&args);
        let out = h.run(env!("CARGO_BIN_EXE_industry"), &h.root, &words);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {said}");
        assert!(said.contains("usage: industry settings pull"), "{said}");
    }
    // The unit's own line, with a word too many: nothing is pulled.
    let line = h.line.replace(" --state ", " --nor-this x --state ");
    assert_ne!(line, h.line);
    let out = h.run("/bin/sh", &h.root, &["-c", &line]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(h.head(), before);
}

/// A good merged change to the settings goes live, and no refusal is kept.
#[test]
fn a_good_commit_goes_live() {
    let h = Host::new();
    h.add_to_industry_toml("# a comment the check passes");
    h.merge("a comment");
    let said = h.arrives();
    assert!(
        said.contains(&format!(
            "the settings checkout is at {}, checked",
            h.merged().trim()
        )),
        "{said}"
    );
    let live = std::fs::read_to_string(h.checkout.join(SETTINGS).join("industry.toml")).unwrap();
    assert!(live.contains("# a comment the check passes"));
    assert_eq!(h.refusal(), None);
}

/// A pull that was killed leaves its folder of the commit, and the check's
/// copy: the next pull takes away each that no run holds, and leaves no
/// folder of its own.
#[test]
fn a_killed_pull_leaves_nothing_for_long() {
    let h = Host::new();
    let tmp = h.root.join("tmp");
    let pid = (2..4_000_000u32)
        .rev()
        .find(|p| !Path::new(&format!("/proc/{p}")).exists())
        .unwrap();
    let left = [
        tmp.join(format!("industry-settings-pull-{pid}")),
        tmp.join(format!("industry-settings-check-{pid}")),
    ];
    for dir in &left {
        std::fs::create_dir_all(dir.join("commit")).unwrap();
    }
    h.add_to_industry_toml("# a comment the check passes");
    h.merge("a comment");
    let out = Command::new("/bin/sh")
        .args(["-c", &h.line])
        .current_dir(&h.root)
        .env("TMPDIR", &tmp)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let found: Vec<_> = std::fs::read_dir(&tmp)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(found.is_empty(), "{found:?}: {said}");
}

/// A plugin version whose repository does not answer refuses the commit
/// that brings it, and the refusal tells a person to check that commit, by
/// its full name and the settings' folder in the repository, not the live
/// checkout: that is still at the last good commit, which lacks the entry,
/// so a check of it says the settings are good and confirms nothing. Port
/// 1 of this machine takes no connection.
#[test]
fn a_plugin_nobody_answers_for_names_the_commit_to_check() {
    let h = Host::new();
    h.add_to_industry_toml(&format!(
        "[[plugin]]\nname = \"silent\"\nrepo = \"https://127.0.0.1:1/silent\"\nversion = \"1.2.0\"\ncommit = \"{}\"\nceiling = \"view\"",
        "1".repeat(40)
    ));
    h.merge("a plugin nobody answers for");
    let before = h.head();
    let (ok, said) = h.pull();
    assert!(!ok, "{said}");
    assert_eq!(h.head(), before);
    let refusal = h.refusal().expect(&said);
    let merged = h.merged();
    let hint = format!(
        "run `sudo industry settings check --repo DIR`, with DIR the folder {SETTINGS} in a clone \
         of the settings repository at the commit {} (the next settings pull checks that commit \
         again by itself) once its repository answers: ",
        merged.trim()
    );
    let line = refusal
        .problems
        .iter()
        .find(|p| p.starts_with("plugin silent: never confirmed to this host"))
        .expect(&said);
    assert!(line.contains(&hint), "{line}");
    let live = h.checkout.join(SETTINGS);
    assert!(
        !line.contains(&format!("--repo {}`", live.display())),
        "{line}"
    );
    assert!(said.contains(&hint), "{said}");
}

/// The check sees every file of the merged commit, as the checkout will
/// hold it.
#[test]
fn every_file_of_the_commit_is_checked() {
    let h = Host::new();
    h.arrives();
    let good = h.head();
    write(
        &h.upstream(),
        ".gitattributes",
        &format!(
            "{SETTINGS}/factories/acme-web export-ignore\n{SETTINGS}/factories/acme-web/** export-ignore\n{SETTINGS}/industry.toml export-subst\n"
        ),
    );
    let factory = h
        .upstream()
        .join(SETTINGS)
        .join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&factory).unwrap();
    std::fs::write(&factory, format!("nor_this = 2\n{text}")).unwrap();
    h.merge("attributes, and a key the settings do not know");
    let said = h.stops();
    assert_eq!(h.head(), good);
    let refusal = h.refusal().expect(&said);
    assert!(
        refusal.problems.iter().any(|p| p.contains("nor_this")),
        "{refusal:?}"
    );

    // Text that is no TOML as it is committed.
    std::fs::write(&factory, text).unwrap();
    h.add_to_industry_toml("$Format:#$nor_that = 1");
    h.merge("the key is gone, and a line that is no TOML");
    let said = h.stops();
    assert_eq!(h.head(), good);
    assert!(h.refusal().is_some(), "{said}");
    assert!(said.contains("industry.toml"), "{said}");
}

/// What stands in the live checkout, git's own folder left out: each path
/// with its bytes, a link with where it leads.
fn stands(at: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut folders = vec![at.to_owned()];
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let kind = path.symlink_metadata().unwrap();
            if path.ends_with(".git") {
                continue;
            } else if kind.is_dir() {
                folders.push(path);
            } else if kind.is_symlink() {
                let leads = std::fs::read_link(&path).unwrap();
                out.insert(path, leads.into_os_string().into_encoded_bytes());
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

/// The checkout's own settings and attributes, and those of the commit that
/// comes in, are met by the check as the checkout meets them.
#[test]
fn the_check_reads_the_bytes_that_go_live() {
    let wide = "*.toml text working-tree-encoding=UTF-16LE\n";
    type Hand = fn(&Host, &str);
    let cases: [(&str, Hand); 3] = [
        ("the attributes that come in", |h, wide| {
            // The upstream's own clone keeps its files as they are.
            let own = h.upstream().join(".git/info/attributes");
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            std::fs::write(own, "*.toml !working-tree-encoding\n").unwrap();
            write(&h.upstream(), ".gitattributes", wide);
        }),
        ("attributes of the checkout alone", |h, wide| {
            let own = h.checkout.join(".git/info/attributes");
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            std::fs::write(own, wide).unwrap();
        }),
        ("a filter of the checkout", |h, _| {
            let own = h.checkout.join(".git/info/attributes");
            std::fs::create_dir_all(own.parent().unwrap()).unwrap();
            std::fs::write(own, "*.toml filter=odd\n").unwrap();
            h.git(
                &h.checkout,
                &["config", "filter.odd.smudge", "cat; echo not toml"],
            );
        }),
    ];
    for (what, hand) in cases {
        let h = Host::new();
        write(&h.upstream(), ".gitattributes", "*.toml text\n");
        h.merge("attributes");
        h.arrives();
        let (good, before) = (h.head(), stands(&h.checkout));
        hand(&h, wide);
        h.add_to_industry_toml("# a comment the check passes");
        h.merge(what);
        let (ok, said) = h.pull();
        assert!(!ok, "{what}: {said}");
        assert_eq!(h.head(), good, "{what}: {said}");
        assert!(stands(&h.checkout) == before, "{what}: {said}");
        let refusal = h.refusal().expect(&said);
        let named = refusal.problems.iter().any(|p| p.contains("industry.toml"));
        assert!(named, "{what}: {refusal:?}");
    }
}

/// A filter that gives other bytes each time it runs: what goes live is what
/// the check read, and the filter is not asked again.
#[test]
fn a_checked_file_is_not_made_a_second_time() {
    let h = Host::new();
    let ran = h.root.join("ran");
    let own = h.checkout.join(".git/info/attributes");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(own, "industry.toml filter=once\n").unwrap();
    let once = format!(
        "sh -c 'cat; [ ! -e {0} ] || echo not toml; echo ran >>{0}'",
        ran.display()
    );
    h.git(&h.checkout, &["config", "filter.once.smudge", &once]);
    h.add_to_industry_toml("# a comment the check passes");
    h.merge("a comment");
    h.arrives();
    let text = |dir: &Path| std::fs::read(dir.join(SETTINGS).join("industry.toml")).unwrap();
    assert!(text(&h.checkout) == text(&h.upstream()));
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "ran\n");
}

/// A change of a person's that no commit touches is judged with the commit,
/// as the loop will read both.
#[test]
fn a_change_of_the_checkout_is_checked_with_the_commit() {
    let h = Host::new();
    let file = "settings/factories/acme-web/factory.toml";
    write(
        &h.checkout,
        file,
        &format!("nor_this = 2\n{}", h.read(file)),
    );
    write(&h.upstream(), "notes", "two\n");
    h.merge("notes");
    h.stops();
    let refusal = h.refusal().expect("refused");
    assert!(refusal.problems.iter().any(|p| p.contains("nor_this")));
}

/// A second pull while one is at work ends at once and touches nothing.
#[test]
fn a_second_pull_at_once_is_refused() {
    let h = Host::new();
    let own = h.checkout.join(".git/industry-settings-pull");
    std::fs::create_dir_all(&own).unwrap();
    write(&h.upstream(), "notes", "two\n");
    h.merge("notes");
    let held = settings::lock_as(&own, "lock").unwrap();
    let said = h.stops();
    assert!(said.contains("another settings pull is at work"), "{said}");
    drop(held);
    h.arrives();
}

/// Names that are no text and a file that the pull may not read stop
/// nothing where the settings do not read them. Among the settings such a
/// name is refused like any other, and the next good commit arrives.
#[test]
fn a_name_that_is_no_text_and_a_file_that_is_shut_stop_nothing() {
    use std::os::unix::ffi::OsStrExt;
    let odd = std::ffi::OsStr::from_bytes(b"caf\xe9");
    let h = Host::new();
    std::fs::write(
        h.checkout.join(std::ffi::OsStr::from_bytes(b"mine\xff")),
        "x",
    )
    .unwrap();
    write(&h.checkout, "private", "x");
    let shut = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(h.checkout.join("private"), shut).unwrap();
    std::fs::write(h.upstream().join(odd), "1\n").unwrap();
    h.merge("a name that is no text");
    let goes_live = || {
        let (ok, said) = h.pull();
        assert!(ok, "{said}");
        assert_eq!(h.head(), h.merged());
    };
    goes_live();
    assert_eq!(std::fs::read(h.checkout.join(odd)).unwrap(), b"1\n");
    std::fs::write(h.upstream().join(odd), "2\n").unwrap();
    h.merge("changed");
    goes_live();
    assert_eq!(std::fs::read(h.checkout.join(odd)).unwrap(), b"2\n");

    let among = h.upstream().join(SETTINGS).join("factories/acme-web");
    std::fs::write(among.join(odd), "3\n").unwrap();
    h.merge("one among the settings");
    h.stops();
    let refusal = h.refusal().expect("refused");
    assert!(
        refusal
            .problems
            .iter()
            .any(|p| p.contains("not a file a factory has"))
    );
    std::fs::remove_file(among.join(odd)).unwrap();
    h.merge("and away");
    goes_live();
    assert_eq!(h.refusal(), None);
}

/// A file of the settings that nobody touched, written in the second in
/// which git wrote its index, as each pull leaves them, and attributes that
/// the host's owner sets later: git reads such a file again, by the new
/// attributes, and takes it for changed. The pull does not.
#[test]
fn a_file_as_old_as_the_index_is_no_change_of_a_person() {
    let h = Host::new();
    let toml = h.checkout.join(SETTINGS).join("industry.toml");
    let second = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_750_000_000);
    let set = |at: &Path| {
        let file = std::fs::File::open(at).unwrap();
        file.set_modified(second).unwrap();
    };
    set(&toml);
    h.git(&h.checkout, &["update-index", "--refresh"]);
    set(&h.checkout.join(".git/index"));
    let own = h.checkout.join(".git/info/attributes");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "*.toml filter=odd\n").unwrap();
    for way in ["filter.odd.clean", "filter.odd.smudge"] {
        h.git(&h.checkout, &["config", way, "cat; echo not toml"]);
    }
    h.add_to_industry_toml("# a comment the check passes");
    h.merge("a change");
    // Its bytes are others now, so the check refuses it, and no hand is blamed.
    // No other git comes first: `git status` writes the index anew.
    let (ok, said) = h.pull();
    assert!(!ok && said.contains("are refused"), "{said}");
    std::fs::remove_file(&own).unwrap();
    h.arrives();
}

/// Every kind of change of a commit arrives as git would bring it: files and
/// folders that go and come, a link, a file that may be run, a file in a
/// folder's place and a folder in a file's.
#[test]
fn a_commit_arrives_as_git_brings_it() {
    let h = Host::new();
    let up = h.upstream();
    write(&up, "is-folder/deep/one", "1\n");
    write(&up, "is-file", "2\n");
    write(&up, "tool", "#!/bin/sh\n");
    symlink("notes", up.join("link")).unwrap();
    h.merge("one of each");
    h.arrives();
    std::fs::remove_dir_all(up.join("factories/b")).unwrap();
    std::fs::remove_dir_all(up.join("is-folder")).unwrap();
    std::fs::write(up.join("is-folder"), "a file now\n").unwrap();
    std::fs::remove_file(up.join("is-file")).unwrap();
    write(&up, "is-file/inside", "3\n");
    std::fs::remove_file(up.join("link")).unwrap();
    symlink("tool", up.join("link")).unwrap();
    let runs = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(up.join("tool"), runs).unwrap();
    write(&up, "new/deep/file with a space", "4\n");
    write(&h.checkout, "mine", "not tracked\n");
    h.merge("each is another");
    let (ok, said) = h.pull();
    assert!(ok, "{said}");
    assert_eq!(h.head(), h.merged());
    assert_eq!(h.status(), "?? mine\n");
    std::fs::remove_file(h.checkout.join("mine")).unwrap();
    let below = |top: &Path| -> Vec<_> {
        let all = stands(top).into_iter();
        all.map(|(p, b)| (p.strip_prefix(top).unwrap().to_owned(), b))
            .collect()
    };
    assert!(below(&h.checkout) == below(&up));
    assert!(!h.checkout.join("factories/b").exists());
}

/// A pull that was cut half way through its files: the next one goes on.
#[test]
fn a_pull_cut_among_its_files_goes_on() {
    let h = Host::new();
    let up = h.upstream();
    write(&up, FILE, &factory("v2"));
    write(&up, "notes", "two\n");
    std::fs::remove_file(up.join(OTHER)).unwrap();
    h.merge("a at v2, notes, no b");
    write(&h.checkout, FILE, &factory("v2"));
    std::fs::remove_file(h.checkout.join(OTHER)).unwrap();
    // The lock on the index that it held, whoever has its process id now.
    let lock = h.checkout.join(".git/index.lock");
    let own = h.checkout.join(".git/industry-settings-pull/held");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "").unwrap();
    std::fs::hard_link(&own, &lock).unwrap();
    h.arrives();
    assert!(!lock.exists());
    // One of git's own is left alone.
    write(&up, "notes", "three\n");
    h.merge("notes");
    std::fs::write(&lock, "").unwrap();
    let before = h.head();
    let (ok, said) = h.pull();
    assert!(!ok && said.contains("another git is at work"), "{said}");
    assert_eq!((h.head(), h.read("notes")), (before, "two\n".to_owned()));
    assert!(lock.exists());
}

/// A refusal's words can name any factory and quote its settings. The
/// host's owner reads them in `industry status`; what the loop keeps, which
/// the workshop shows and sends to the chat of every factory, and
/// `industry status --json`, which it asks, say only that the pull fails.
#[test]
fn only_the_host_reads_why_a_commit_is_refused() {
    let h = Host::new();
    let secret = "domain = \"secret.example.org\" of acme-hidden";
    let state = h.root.join("state/loop");
    std::fs::create_dir_all(&state).unwrap();
    let repo = h.checkout.join(SETTINGS);
    let (state, repo) = (state.to_str().unwrap(), repo.to_str().unwrap());
    let pull = h.root.join("state/pull");
    let whole = serde_json::to_string(&wire::PullRefused {
        commit: "0123456789abcdef".to_owned(),
        live: "fedcba9876543210".to_owned(),
        at: 1,
        problems: vec![format!("factories/acme-hidden/factory.toml: {secret}")],
    })
    .unwrap();
    // The loop asks each factory's machine: an incus of the test's refuses.
    let machine = "#!/bin/sh\necho 'Error: not allowed in this test' >&2\nexit 1\n";
    let (bin, _) = crate::gate::fake_bin_with(&h.root, machine);
    let industry = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(args)
            .current_dir(&h.root)
            .env("PATH", crate::gate::on_path(&bin))
            .output()
            .unwrap()
    };
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    // The second one does not read, and is no less quiet.
    for kept in [
        whole.clone(),
        whole.replace("\"at\": 1", "\"at\": \"acme-hidden\""),
    ] {
        std::fs::create_dir_all(&pull).unwrap();
        std::fs::write(pull.join(wire::PULL_REFUSED), &kept).unwrap();
        let turn = industry(&["loop", "--once", "--repo", repo, "--state", state]);
        let said = text(&turn.stderr) + &text(&turn.stdout);
        let status = ["status", "--state", state, "--repo", repo];
        let asked = industry(&[&status[..], &["--json"]].concat());
        let json = text(&asked.stdout);
        let failing: serde_json::Value = serde_json::from_str(&json).expect(&said);
        // Each place a word of it comes out at, all of them at once. The
        // alerts are what the chats are sent, the parts what the workshop's
        // status shows.
        let mut places = vec![
            ("the loop's log".to_owned(), said),
            ("the alerts".to_owned(), failing["alerts"].to_string()),
            ("the parts".to_owned(), failing["liveness"].to_string()),
            ("status --json".to_owned(), json),
        ];
        for entry in std::fs::read_dir(state).unwrap() {
            let at = entry.unwrap().path();
            if at.is_file() {
                places.push((at.display().to_string(), text(&std::fs::read(&at).unwrap())));
            }
        }
        let tells = |t: &str| {
            ["secret", "hidden", "0123456789ab"]
                .iter()
                .any(|w| t.contains(w))
        };
        places.retain(|(_, t)| tells(t));
        let told: Vec<&String> = places.iter().map(|(at, _)| at).collect();
        assert!(told.is_empty(), "{told:#?}");
        let alert = failing["alerts"][0]["text"].as_str().unwrap();
        assert!(alert.starts_with("settings pull: failing"), "{alert}");
        assert_eq!(failing["alerts"].as_array().unwrap().len(), 1);
        let part = &failing["liveness"].as_array().unwrap()[0];
        assert_eq!(part["name"], "settings pull");
        let host = text(&industry(&status).stdout);
        match kept == whole {
            true => assert!(host.contains(secret), "{host}"),
            false => assert!(host.contains("its refusal does not read"), "{host}"),
        }
    }
}

/// A person's change of a file that keeps its size, in the second in which
/// the file was written: it is a change all the same, and stays.
#[test]
fn a_change_in_the_same_second_is_a_change() {
    let h = Host::new();
    let second = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_750_000_000);
    let set = |after: u64| {
        let file = std::fs::File::open(h.checkout.join(FILE)).unwrap();
        file.set_modified(second + std::time::Duration::from_millis(after))
            .unwrap();
    };
    set(0);
    h.git(&h.checkout, &["update-index", "--refresh"]);
    write(&h.checkout, FILE, &factory("v2"));
    set(5);
    write(&h.upstream(), FILE, &factory("v3"));
    h.merge("a at v3");
    let (ok, said) = h.pull();
    assert!(!ok && said.contains("left as it is"), "{said}");
    assert_eq!(h.read(FILE), factory("v2"));
}

/// A repository in the repository: the pull brings the name of its state, and
/// leaves what a person has there, as git does. An empty one can become a
/// folder of files.
#[test]
fn a_repository_in_the_checkout_is_left_as_it_is() {
    let h = Host::new();
    let up = h.upstream();
    let sub = h.root.join("sub");
    h.git(&h.root, &["init", "-q", "-b", "main", "sub"]);
    let next = |text: &str| {
        write(&sub, "x", text);
        h.git(&sub, &["add", "-A"]);
        h.git(&sub, &["commit", "-qm", text]);
    };
    let file = ["-c", "protocol.file.allow=always"];
    let sub_git = |dir: &Path, args: &[&str]| h.git(dir, &[&file, args].concat());
    next("1\n");
    let from = sub.display().to_string();
    for name in ["mod", "empty"] {
        sub_git(&up, &["submodule", "--quiet", "add", &from, name]);
    }
    h.merge("two of them");
    h.arrives();
    sub_git(
        &h.checkout,
        &["submodule", "--quiet", "update", "--init", "mod"],
    );
    write(&h.checkout, "mod/mine", "a person's\n");
    next("2\n");
    sub_git(&up.join("mod"), &["pull", "-q"]);
    h.git(&up, &["rm", "-q", "-f", "empty"]);
    write(&up, "empty/file", "now\n");
    h.merge("another state of one, files for the other");
    let (ok, said) = h.pull();
    assert!(ok, "{said}");
    assert_eq!(h.head(), h.merged());
    assert_eq!(h.read("mod/x"), "1\n");
    assert_eq!(h.read("mod/mine"), "a person's\n");
    assert_eq!(h.read("empty/file"), "now\n");
    h.git(&up, &["rm", "-q", "-f", "mod"]);
    h.merge("and away");
    let (ok, said) = h.pull();
    assert!(ok, "{said}");
    assert_eq!(h.head(), h.merged());
    assert_eq!(h.read("mod/mine"), "a person's\n");
}

/// Files among the settings, beside them and outside them.
const WEB: &str = "settings/factories/acme-web/instance.env";
const TOML: &str = "settings/industry.toml";

fn add(at: &Path, text: &str) {
    let old = std::fs::read_to_string(at).unwrap();
    std::fs::write(at, old + text).unwrap();
}

impl Host {
    /// The loop's own reading of the settings finds nothing wrong.
    fn loads(&self, when: &str) {
        let l = Layout::under(&self.root);
        let s = provision::layout::load_settings_each(&l, &self.checkout.join(SETTINGS))
            .unwrap_or_else(|e| panic!("{when}: {e}"));
        let refused = &s.settings.refused;
        assert!(refused.is_empty(), "{when}: {refused:?}");
    }

    fn unmerged(&self) -> String {
        self.git(&self.checkout, &["ls-files", "--unmerged"])
    }
}

/// Git leaves conflicts in the index with no other mark of what a person is
/// at: after `git stash pop`, `cherry-pick --no-commit`, `apply --3way` and
/// `switch -m`. What the person made of the file is kept while a commit that
/// touches others comes in, and it is no hindrance once it is settled.
#[test]
fn a_conflict_that_a_person_has_not_settled_is_left_alone() {
    type Begin = fn(&Host, &str);
    let pop: Begin = |h, _| h.conflict(&["stash", "pop"]);
    let cases: [(&str, &str, Begin); 7] = [
        ("stash pop", WEB, pop),
        ("stash pop", TOML, pop),
        ("stash pop", "notes", pop),
        ("stash pop", FILE, pop),
        ("cherry-pick --no-commit", WEB, |h, _| {
            h.conflict(&["cherry-pick", "--no-commit", "mine"]);
        }),
        ("apply --3way", WEB, |h, _| {
            let patch = h.git(&h.checkout, &["diff", "--full-index", "mine~1", "mine"]);
            write(&h.root, "patch", &patch);
            let patch = h.root.join("patch").display().to_string();
            h.conflict(&["apply", "--3way", &patch]);
        }),
        ("switch -m", WEB, |h, file| {
            h.git(&h.checkout, &["switch", "-q", "--detach", "mine~1"]);
            add(&h.checkout.join(file), "# mine\n");
            // It ends with 0 or 1, by the version of git.
            h.run("git", &h.checkout, &["switch", "-m", "main"]);
        }),
    ];
    let (mut lost, mut unsaid) = (Vec::new(), Vec::new());
    for (how, file, begin) in cases {
        let h = Host::new();
        let (c, up) = (&h.checkout, h.upstream());
        let at = c.join(file);
        h.git(c, &["switch", "-qc", "mine"]);
        add(&at, "# mine\n");
        h.git(c, &["commit", "-qam", "mine"]);
        h.git(c, &["switch", "-q", "main"]);
        add(&at, "# mine\n");
        h.git(c, &["stash", "-q"]);
        add(&up.join(file), "# merged\n");
        h.merge("a line in the same place");
        h.arrives();
        begin(&h, file);
        // Settled by hand, and `git add` not said yet.
        let mine = std::fs::read_to_string(up.join(file)).unwrap() + "# settled by hand\n";
        std::fs::write(&at, &mine).unwrap();
        assert!(h.unmerged().contains(file), "{how}: no conflict");
        for mark in ["MERGE_HEAD", "CHERRY_PICK_HEAD"] {
            assert!(!c.join(".git").join(mark).exists(), "{how}: {mark}");
        }
        write(&up, "other", "x\n");
        h.merge("another file");
        let before = (h.head(), h.unmerged(), h.status());
        let (ok, said) = h.pull();
        if h.read(file) != mine || (h.head(), h.unmerged(), h.status()) != before {
            lost.push(format!("{how}, {file}: {ok} {said}"));
            continue;
        }
        if ok || !said.contains(file) || !said.contains("git add") {
            unsaid.push(format!("{how}, {file}: {ok} {said}"));
            continue;
        }
        h.git(c, &["add", file]);
        let (ok, said) = h.pull();
        assert!(ok && h.head() == h.merged(), "{how}: {said}");
        assert_eq!(h.read(file), mine, "{how}");
    }
    assert!(lost.is_empty(), "a person's work is gone: {lost:#?}");
    assert!(unsaid.is_empty(), "{unsaid:#?}");
}

/// What a person has beside the commit stays as it was: in the files, in the
/// index with its marks, and in what git keeps for the next commit.
#[test]
fn what_a_person_has_beside_the_commit_stays() {
    type Hand = fn(&Host);
    let cases: [(&str, Hand); 13] = [
        ("a new file, staged", |h| {
            write(&h.checkout, "mine", "m\n");
            h.git(&h.checkout, &["add", "mine"]);
        }),
        ("a new file, meant to be added", |h| {
            write(&h.checkout, "mine", "m\n");
            h.git(&h.checkout, &["add", "-N", "mine"]);
        }),
        ("a file taken out of the index", |h| {
            h.git(&h.checkout, &["rm", "-q", "--cached", FILE]);
        }),
        ("a file taken out", |h| {
            h.git(&h.checkout, &["rm", "-q", FILE]);
        }),
        ("a file of another name", |h| {
            h.git(&h.checkout, &["mv", FILE, "factories/a/moved"]);
        }),
        ("a change staged, and another one", |h| {
            add(&h.checkout.join(FILE), "# staged\n");
            h.git(&h.checkout, &["add", FILE]);
            add(&h.checkout.join(FILE), "# not staged\n");
        }),
        ("a file assumed unchanged", |h| {
            h.git(&h.checkout, &["update-index", "--assume-unchanged", FILE]);
            add(&h.checkout.join(FILE), "# mine\n");
        }),
        ("a file git skips", |h| {
            h.git(&h.checkout, &["update-index", "--skip-worktree", FILE]);
            add(&h.checkout.join(FILE), "# mine\n");
        }),
        ("an index in two files", |h| {
            h.git(&h.checkout, &["update-index", "--split-index"]);
            add(&h.checkout.join(FILE), "# mine\n");
        }),
        ("an ignored file in a folder that goes", |h| {
            write(&h.checkout, ".git/info/exclude", "*.log\n");
            write(&h.checkout, "factories/b/x.log", "log\n");
        }),
        ("a name with a line end", |h| {
            write(&h.checkout, "line\nend", "m\n");
        }),
        ("a pipe, and an empty folder", |h| {
            let pipe = h.checkout.join("settings/pipe");
            let made = Command::new("mkfifo").arg(pipe).status();
            assert!(made.unwrap().success());
            std::fs::create_dir_all(h.checkout.join("factories/b/empty")).unwrap();
        }),
        ("a branch merged as one change, not committed", |h| {
            h.git(&h.checkout, &["switch", "-qc", "mine"]);
            write(&h.checkout, "mine", "m\n");
            h.git(&h.checkout, &["add", "mine"]);
            h.git(&h.checkout, &["commit", "-qm", "the words of mine"]);
            h.git(&h.checkout, &["switch", "-q", "main"]);
            h.git(&h.checkout, &["merge", "-q", "--squash", "mine"]);
        }),
    ];
    for (what, hand) in cases {
        let h = Host::new();
        // A stash is there all along.
        add(&h.checkout.join("notes"), "stashed\n");
        h.git(&h.checkout, &["stash", "-q"]);
        hand(&h);
        let look = || {
            let files = ["mine", FILE, "factories/a/moved", "line\nend"];
            let files = files.map(|f| std::fs::read(h.checkout.join(f)).ok());
            let log = std::fs::read(h.checkout.join("factories/b/x.log")).ok();
            let words = std::fs::read(h.checkout.join(".git/SQUASH_MSG")).ok();
            let ask = |args: &[&str]| h.git(&h.checkout, args);
            let index = ask(&["ls-files", "-v", "--", ".", ":!factories/b"]);
            let status = ask(&["status", "--porcelain", "--untracked-files=all"]);
            (files, log, words, index, status, ask(&["stash", "list"]))
        };
        let before = look();
        std::fs::remove_dir_all(h.upstream().join("factories/b")).unwrap();
        write(&h.upstream(), "notes", "two\n");
        h.merge("a folder goes, a file is another");
        let (ok, said) = h.pull();
        assert!(ok && h.head() == h.merged(), "{what}: {said}");
        assert_eq!(h.read("notes"), "two\n", "{what}");
        assert_eq!(look(), before, "{what}");
    }
}

/// A checkout that leaves folders out goes on leaving them out, and has them
/// as merged when it takes them in again.
#[test]
fn a_checkout_that_leaves_folders_out_stays_so() {
    let h = Host::new();
    let sparse = |args: &[&str]| h.git(&h.checkout, &[&["sparse-checkout"], args].concat());
    sparse(&["set", "--no-cone", "/*", "!/factories/"]);
    let list = sparse(&["list"]);
    write(&h.upstream(), FILE, &factory("v2"));
    write(&h.upstream(), "factories/c/factory.toml", &factory("v1"));
    std::fs::remove_dir_all(h.upstream().join("factories/b")).unwrap();
    write(&h.upstream(), "notes", "two\n");
    h.merge("some of it left out here");
    h.arrives();
    assert_eq!(h.read("notes"), "two\n");
    assert!(!h.checkout.join("factories").exists());
    assert_eq!(sparse(&["list"]), list);
    sparse(&["disable"]);
    assert_eq!(h.status(), "");
    assert_eq!(h.read(FILE), factory("v2"));
}

/// The followed branch is gone from the repository, or has another name
/// there: each pull is red and says what to do, and a refusal that stands is
/// kept. The branch can come back, and another one can be followed.
#[test]
fn a_followed_branch_that_is_gone_is_said() {
    let h = Host::new();
    let up = h.upstream();
    h.arrives();
    h.git(&up, &["branch", "-m", "main", "trunk"]);
    let said = h.stops();
    assert!(said.contains("the branch main"), "{said}");
    h.git(&up, &["branch", "-m", "trunk", "main"]);

    h.add_to_industry_toml("nor_this = 2");
    h.merge("a key the settings do not know");
    h.stops();
    let refusal = h.refusal().expect("refused");
    h.git(&up, &["branch", "-m", "main", "trunk"]);
    for _ in 0..2 {
        let said = h.stops();
        assert!(said.contains("the branch main"), "{said}");
        assert!(said.contains("--set-upstream-to=origin/"), "{said}");
        assert_eq!(h.refusal().as_ref(), Some(&refusal), "{said}");
    }
    let text = std::fs::read_to_string(up.join(TOML)).unwrap();
    std::fs::write(up.join(TOML), text.replace("nor_this = 2\n", "")).unwrap();
    h.merge("the key is gone");
    // The step that it says.
    h.git(&h.checkout, &["fetch", "-q", "origin"]);
    let follow = |b: &str| h.git(&h.checkout, &["branch", "-q", "--set-upstream-to", b]);
    follow("origin/trunk");
    h.arrives();
    assert_eq!(h.refusal(), None);

    // Gone, forgotten here too, and back again.
    h.git(&up, &["branch", "-m", "trunk", "main"]);
    h.git(&h.checkout, &["fetch", "-q", "--prune", "origin"]);
    let said = h.stops();
    assert!(said.contains("the branch trunk"), "{said}");
    h.git(&up, &["branch", "-m", "main", "trunk"]);
    write(&up, "notes", "back\n");
    h.merge("back");
    h.arrives();
}

/// What is read after the fetch is what was fetched, wherever the remote's
/// settings put it, and of the branch that is followed.
#[test]
fn the_branch_that_is_followed_is_the_one_that_comes() {
    type Hand = fn(&Host);
    let cases: [(&str, Hand); 6] = [
        ("a fetch that forgets what is gone", |h| {
            h.git(&h.checkout, &["config", "fetch.prune", "true"]);
        }),
        ("a branch of another name", |h| {
            h.git(&h.upstream(), &["switch", "-qc", "trunk"]);
            h.git(&h.checkout, &["fetch", "-q"]);
            let follow = ["branch", "-q", "--set-upstream-to", "origin/trunk"];
            h.git(&h.checkout, &follow);
        }),
        ("a refspec of the remote's own", |h| {
            let to = "+refs/heads/*:refs/remotes/theirs/*";
            h.git(&h.checkout, &["config", "remote.origin.fetch", to]);
        }),
        ("one branch alone", |h| {
            let to = "+refs/heads/main:refs/remotes/origin/main";
            h.git(&h.checkout, &["config", "remote.origin.fetch", to]);
        }),
        ("a tag of the branch's name", |h| {
            h.git(&h.upstream(), &["tag", "main"]);
        }),
        ("no history", |h| {
            write(&h.upstream(), "notes", "more\n");
            h.merge("more");
            std::fs::remove_dir_all(&h.checkout).unwrap();
            let url = format!("file://{}", h.upstream().display());
            let at = h.checkout.display().to_string();
            h.git(&h.root, &["clone", "-q", "--depth", "1", &url, &at]);
        }),
    ];
    for (what, hand) in cases {
        let h = Host::new();
        hand(&h);
        for text in ["two\n", "three\n"] {
            write(&h.upstream(), "notes", text);
            h.merge(what);
            let (ok, said) = h.pull();
            assert!(ok, "{what}: {said}");
            assert_eq!(
                (h.head(), h.status()),
                (h.merged(), String::new()),
                "{what}"
            );
        }
    }
    // One that the remote's settings do not keep is an error, as with git.
    let h = Host::new();
    h.git(&h.upstream(), &["branch", "other"]);
    let to = "+refs/heads/other:refs/remotes/origin/other";
    h.git(&h.checkout, &["config", "remote.origin.fetch", to]);
    let said = h.stops();
    assert!(said.contains("not stored as a remote-tracking"), "{said}");
}

/// The repository's history was written anew: the pull says how a person takes
/// the checkout back to where the two part, and then goes on by itself.
#[test]
fn a_history_written_anew_says_what_to_do() {
    let h = Host::new();
    write(&h.upstream(), "notes", "two\n");
    h.merge("two");
    h.arrives();
    write(&h.upstream(), "notes", "another two\n");
    let anew = ["commit", "-qa", "--amend", "-m", "another two"];
    h.git(&h.upstream(), &anew);
    let said = h.stops();
    let step = "git reset --keep $(git merge-base HEAD @{upstream})";
    assert!(said.contains(step), "{said}");
    let done = h.run("sh", &h.checkout, &["-c", step]);
    assert!(done.status.success(), "{done:?}");
    h.arrives();
}

/// A git that was killed leaves its lock on a branch: the pull names the
/// file to remove, the settings load meanwhile, and then it goes on.
#[test]
fn a_lock_on_a_branch_is_named_with_what_to_do() {
    for lock in ["HEAD", "refs/heads/main", "refs/remotes/origin/main"] {
        let h = Host::new();
        add(&h.upstream().join(WEB), "# two\n");
        h.merge("two");
        let at = h.checkout.join(format!(".git/{lock}.lock"));
        std::fs::write(&at, "").unwrap();
        for _ in 0..2 {
            let (ok, said) = h.pull();
            assert!(!ok, "{lock}: {said}");
            assert!(said.contains(&format!("{lock}.lock")), "{lock}: {said}");
            assert!(said.contains("remove"), "{lock}: {said}");
            h.loads(lock);
        }
        std::fs::remove_file(&at).unwrap();
        h.arrives();
    }
}

/// A folder goes that holds one which this user cannot empty: what cannot be
/// deleted is told once, with its place, and stops no later pull. It is gone
/// with the first pull that can delete it.
#[test]
fn a_folder_that_cannot_be_deleted_stops_no_later_pull() {
    let h = Host::new();
    let up = h.upstream();
    write(&up, "gone/sub/one", "1\n");
    h.merge("a folder");
    h.arrives();
    let shut = |at: &Path, mode| {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    shut(&h.checkout.join("gone/sub"), 0o555);
    if std::fs::write(h.checkout.join("gone/sub/two"), "").is_ok() {
        eprintln!("NOT RUN: this user writes in every folder");
        return;
    }
    std::fs::remove_dir_all(up.join("gone")).unwrap();
    h.merge("it goes");
    let left = h.checkout.join(".git/industry-settings-pull/left");
    let place = left.display().to_string();
    let first = h.pull();
    let mut later = Vec::new();
    for n in 0..3 {
        write(&up, "notes", &format!("{n}\n"));
        write(&up, &format!("folder/{n}/file"), "x\n");
        let _ = std::fs::remove_dir_all(up.join(format!("folder/{}", n - 1)));
        h.merge("more");
        later.push((h.pull(), h.head() == h.merged()));
    }
    let kept = std::fs::read_dir(&left).map_or(0, Iterator::count);
    for old in ["left/0/0/sub", "old/0/sub"] {
        let at = h.checkout.join(".git/industry-settings-pull").join(old);
        if at.exists() {
            shut(&at, 0o755);
        }
    }
    assert!(first.0 && first.1.contains(&place), "{first:?}");
    for ((ok, said), at_merged) in later {
        assert!(ok && at_merged, "{said}");
        assert!(!said.contains(&place), "said again: {said}");
    }
    assert_eq!(kept, 1);
    h.arrives();
    assert!(!left.exists());
}

/// The folder that goes may not be written itself, so it cannot be moved: the
/// error names it as it stands in the checkout, the settings stay the last good
/// ones, and all arrives once it may be written.
#[test]
fn a_folder_that_cannot_be_moved_is_named_where_it_stands() {
    let h = Host::new();
    let up = h.upstream();
    write(&up, "gone/one", "1\n");
    h.merge("a folder");
    h.arrives();
    let at = h.checkout.join("gone");
    let shut = |mode| std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
    shut(0o555);
    if std::fs::write(at.join("two"), "").is_ok() {
        eprintln!("NOT RUN: this user writes in every folder");
        return;
    }
    std::fs::remove_dir_all(up.join("gone")).unwrap();
    add(&up.join(WEB), "# two\n");
    h.merge("it goes");
    let before = (h.head(), h.read(WEB), h.status());
    for _ in 0..2 {
        let (ok, said) = h.pull();
        let now = (h.head(), h.read(WEB), h.status());
        let there = at.join("one").exists();
        if ok || !said.contains(&format!("{} cannot be moved away", at.display())) {
            shut(0o755);
            panic!("{ok} {said}");
        }
        assert!(there && now == before, "{now:?}");
        h.loads("a folder that cannot be moved");
    }
    shut(0o755);
    h.arrives();
    assert!(!at.exists());
}

/// A pull is cut, a person takes git's lock away by hand, and a `git stash pop`
/// ends in a conflict: the next pull does not go on over it, and does once it
/// is settled.
#[test]
fn a_cut_pull_does_not_go_on_over_a_conflict() {
    let real = Command::new("sh").args(["-c", "command -v git"]).output();
    let real = String::from_utf8(real.unwrap().stdout).unwrap();
    for (cut, file) in [
        ("--refresh", FILE),
        ("--refresh", WEB),
        ("update-ref", FILE),
        ("update-ref", WEB),
    ] {
        let h = Host::new();
        let c = &h.checkout;
        add(&c.join(file), "# mine\n");
        h.git(c, &["stash", "-q"]);
        add(&h.upstream().join(file), "# merged\n");
        h.merge("the same place");
        h.arrives();
        write(&h.upstream(), "other", "two\n");
        h.merge("another file");
        let dir = h.root.join("stand-in");
        write(
            &dir,
            "git",
            &format!(
                "#!/bin/sh\ncase \"$*\" in *'{cut}'*) kill -9 $PPID; exit 1;; esac\nexec {} \"$@\"\n",
                real.trim()
            ),
        );
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(dir.join("git"), mode).unwrap();
        let path = std::env::var("PATH").unwrap();
        let line = format!("PATH={}:{path}; {}", dir.display(), h.line);
        let out = h.run("/bin/sh", &h.root, &["-c", &line]);
        assert_eq!(out.status.code(), Some(137), "{cut}: {out:?}");
        std::fs::remove_file(c.join(".git/index.lock")).unwrap();
        h.conflict(&["stash", "pop"]);
        let mine = h.read(file) + "# settled by hand\n";
        write(c, file, &mine);
        let before = (h.head(), h.unmerged());
        let (ok, said) = h.pull();
        let now = (h.read(file), h.head(), h.unmerged());
        assert!(
            !ok && said.contains("git add"),
            "{cut}, {file}: {ok} {said}"
        );
        assert_eq!(now, (mine.clone(), before.0, before.1), "{cut}, {file}");
        h.git(c, &["add", file]);
        let (ok, said) = h.pull();
        assert!(ok && h.head() == h.merged(), "{cut}, {file}: {said}");
        assert_eq!((h.read(file), h.read("other")), (mine, "two\n".to_owned()));
    }
}

/// What a commit may bring that is no plain file of the settings: it goes live
/// or is refused, the loop loads the settings, and the next good commit
/// arrives.
#[test]
fn whatever_a_commit_brings_the_next_good_one_arrives() {
    type Hand = fn(&Host, &Path);
    let cases: [(&str, bool, Hand); 9] = [
        ("a link that leads out", true, |_, up| {
            symlink("/etc/hostname", up.join("out")).unwrap();
        }),
        ("such a link among the settings", false, |_, up| {
            symlink("/etc/hostname", up.join("settings/out")).unwrap();
        }),
        ("a link for the factories' folder", false, |_, up| {
            std::fs::rename(up.join("settings/factories"), up.join("moved")).unwrap();
            symlink("../moved", up.join("settings/factories")).unwrap();
        }),
        ("the name of another repository's commit", true, |h, up| {
            let entry = format!("160000,{},sub", h.merged().trim());
            h.git(up, &["update-index", "--add", "--cacheinfo", &entry]);
            h.git(up, &["commit", "-qm", "sub"]);
            std::fs::create_dir(up.join("sub")).unwrap();
        }),
        ("settings that may be run", true, |_, up| {
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(up.join(WEB), mode).unwrap();
        }),
        ("attributes for line ends and names", true, |_, up| {
            let text = "*.env text eol=crlf\n*.toml ident filter=nothing\n";
            write(up, ".gitattributes", text);
            add(&up.join(WEB), "# two\n");
        }),
        ("a file that ignores every other", true, |h, up| {
            write(up, "notes", "two\n");
            write(up, ".gitignore", "*\n");
            h.git(up, &["add", "-f", ".gitignore"]);
        }),
        (
            "two names that differ in one letter's case",
            true,
            |_, up| {
                write(up, "Notes", "N\n");
                write(up, "factories/A/factory.toml", "N\n");
            },
        ),
        ("a name that the check's rewrite drops", true, |_, up| {
            add(&up.join(WEB), "TEHAS_FIXER_LOGIN=x\n");
        }),
    ];
    for (what, goes_live, hand) in cases {
        let h = Host::new();
        let (first, up) = (h.merged(), h.upstream());
        hand(&h, &up);
        if h.merged() == first {
            h.merge(what);
        }
        let (ok, said) = h.pull();
        assert_eq!(ok, goes_live, "{what}: {said}");
        assert_eq!(h.head() == h.merged(), goes_live, "{what}: {said}");
        assert_eq!(h.status(), "", "{what}");
        h.loads(what);
        h.git(&up, &["revert", "--no-edit", "HEAD"]);
        write(&up, "last", "good\n");
        h.git(&up, &["add", "-f", "last"]);
        h.git(&up, &["commit", "-qm", "good again"]);
        let (ok, said) = h.pull();
        assert!(ok && h.head() == h.merged(), "{what}: {said}");
        h.loads(what);
    }
}

/// Killed at each time that it runs git, before and after git did its part,
/// and git itself killed there: the settings load as the loop loads them, and
/// the next pull reaches the merged commit.
#[test]
fn a_kill_at_any_run_of_git_leaves_settings_that_load() {
    let real = Command::new("sh").args(["-c", "command -v git"]).output();
    let real = String::from_utf8(real.unwrap().stdout).unwrap();
    let real = real.trim();
    let killed = |how: &str, n: usize| -> bool {
        let h = Host::new();
        let up = h.upstream();
        add(&up.join(WEB), "# two\n");
        let all = up.join("settings/factories");
        testing::copy_tree(&all.join("acme-web"), &all.join("acme-new"));
        std::fs::remove_dir_all(up.join("factories/b")).unwrap();
        write(&up, "notes", "two\n");
        h.merge("two");
        let act = match how {
            "before" => "kill -9 $PPID; exit 1".to_owned(),
            "after" => format!("{real} \"$@\"; kill -9 $PPID; exit 1"),
            "git, before" => "kill -9 $$".to_owned(),
            _ => format!("{real} \"$@\"; kill -9 $$"),
        };
        let at = h.root.display();
        write(
            &h.root,
            "stand-in/git",
            &format!(
                "#!/bin/sh\nn=$(($(cat {at}/count 2>/dev/null || echo 0) + 1))\necho $n >{at}/count\n\
                 if [ $n = {n} ]; then echo \"$*\" >{at}/met; {act}; fi\nexec {real} \"$@\"\n"
            ),
        );
        let stand_in = h.root.join("stand-in");
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(stand_in.join("git"), mode).unwrap();
        let path = std::env::var("PATH").unwrap();
        let line = format!("PATH={}:{path}; {}", stand_in.display(), h.line);
        h.run("/bin/sh", &h.root, &["-c", &line]);
        let Ok(met) = std::fs::read_to_string(h.root.join("met")) else {
            return false;
        };
        let when = format!("{how} {n}: {met}");
        h.loads(&when);
        let (ok, said) = h.pull();
        assert!(ok && h.head() == h.merged(), "{when}: {said}");
        assert_eq!(h.status(), "", "{when}");
        h.loads(&when);
        true
    };
    std::thread::scope(|s| {
        for how in ["before", "after", "git, before", "git, after"] {
            let killed = &killed;
            s.spawn(move || {
                let runs = (1..).take_while(|n| killed(how, *n)).count();
                assert!(runs > 20, "{how}: {runs} runs of git");
            });
        }
    });
}
