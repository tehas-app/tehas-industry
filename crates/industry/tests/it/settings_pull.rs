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
        assert!(said.contains("would be overwritten"), "{what}: {said}");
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

/// A merge, a cherry-pick, a revert, a rebase or a bisect of a person is
/// under way: nothing is staged into it.
#[test]
fn an_operation_that_is_under_way_is_left_alone() {
    type Begin = fn(&Host);
    let cases: [(&str, &str, Begin); 5] = [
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

/// A checkout git refuses to read, as root meets it, is said in git's words.
#[test]
fn a_checkout_of_another_owner_is_refused_in_the_words_of_git() {
    let h = Host::new();
    let out = Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["settings", "finish-pull", "--checkout"])
        .arg(&h.checkout)
        .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(said.contains("dubious ownership"), "{said}");
    assert!(!said.contains("no commit"), "{said}");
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
