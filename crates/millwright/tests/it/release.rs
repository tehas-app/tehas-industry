//! `skills/millwright/scripts/release`, the release tracker, run as the skill
//! runs it: the script loads the factory's settings and hands the verb to
//! `industry-millwright release`. A fake GitHub keeps each issue's body and
//! title in files and answers each part's state from `<n>.json`; `mw-mem`
//! logs what it is asked to remember.

use crate::github_reach;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use testing::fake_http::{Answer, Fake, Seen};
use testing::{TestDir, write_exe};

const PART: &str = r#"{"data":{"repository":{"issueOrPullRequest":{"__typename":"Issue","state":"OPEN","title":"t","labels":{"nodes":[]},"closedByPullRequestsReferences":{"nodes":[]},"subIssues":{"nodes":[]}}}}}"#;

/// What the fake GitHub answers, its state in the files of `rel`. Each
/// request is logged to `gh.log` as `METHOD path`, and a search with its
/// query too.
fn github(rel: &Path, a: &Seen) -> Answer {
    let log = |line: String| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(rel.join("gh.log"))
            .unwrap();
        writeln!(f, "{line}").unwrap();
    };
    log(a.line());
    if rel.join("fail").exists() {
        return Answer::new(502, r#"{"message":"Bad Gateway"}"#);
    }
    // A file's text, with one trailing newline taken off.
    let text = |f: String| {
        let t = std::fs::read_to_string(rel.join(f)).unwrap_or_default();
        t.strip_suffix('\n').map(str::to_owned).unwrap_or(t)
    };
    let body: Value = serde_json::from_str(&a.body).unwrap_or_default();
    if a.path == "/graphql" {
        if let Some(q) = body["variables"]["q"].as_str() {
            log(format!("search {q}"));
            return Answer::new(
                200,
                r#"{"data":{"search":{"pageInfo":{"hasNextPage":false},"nodes":[
                {"number":31,"title":"fix a","closingIssuesReferences":{"nodes":[{"number":21}]}},
                {"number":32,"title":"chore b","closingIssuesReferences":{"nodes":[]}},
                {"number":33,"title":"part of the epic","closingIssuesReferences":{"nodes":[{"number":40}]}}]}}}"#,
            );
        }
        let query = body["query"].as_str().unwrap_or("");
        if query.contains("refs(refPrefix") {
            return Answer::new(
                200,
                std::fs::read_to_string(rel.join("newest.json")).unwrap_or_default(),
            );
        }
        if let Some(t) = body["variables"]["tag"].as_str() {
            log(format!(
                "tag {t} {}",
                body["variables"]["ref"].as_str().unwrap_or("")
            ));
            return Answer::new(
                200,
                std::fs::read_to_string(rel.join("tag.json")).unwrap_or_default(),
            );
        }
        let n = body["variables"]["n"].as_u64().unwrap_or(0);
        return Answer::new(
            200,
            std::fs::read_to_string(rel.join(format!("{n}.json")))
                .unwrap_or_else(|_| PART.to_owned()),
        );
    }
    if let Some(n) = a.path.strip_prefix("/repos/o/r/issues/") {
        if a.method == "PATCH" {
            if let Some(b) = body["body"].as_str() {
                std::fs::write(rel.join(format!("body.{n}")), b).unwrap();
            }
            if let Some(t) = body["title"].as_str() {
                std::fs::write(rel.join(format!("title.{n}")), format!("{t}\n")).unwrap();
            }
            return Answer::new(200, "{}");
        }
        return Answer::new(
            200,
            json!({"title": text(format!("title.{n}")), "body": text(format!("body.{n}"))})
                .to_string(),
        );
    }
    if a.path == "/repos/o/r/releases" {
        return Answer::new(
            200,
            r#"[{"tag_name":"v1.3.0-rc.1","prerelease":true},{"tag_name":"v1.2.0","prerelease":false}]"#,
        );
    }
    if a.path.starts_with("/repos/o/r/releases/tags/") {
        return Answer::new(200, r#"{"published_at":"2026-01-01T00:00:00Z"}"#);
    }
    Answer::new(404, r#"{"message":"Not Found"}"#)
}

struct Skill {
    dir: TestDir,
    fake: Fake,
}

impl Skill {
    fn new(name: &str) -> Skill {
        let dir = TestDir::new(&format!("industry-millwright-release-{name}"));
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts");
        for f in ["release", "mw-env.sh"] {
            let body = std::fs::read_to_string(src.join(f)).unwrap();
            write_exe(&dir.join("skill/scripts").join(f), &body);
        }
        write_exe(
            &dir.join("skill/scripts/mw-mem"),
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >>\"$(dirname \"$0\")/../../rel/mem.log\"\necho 1\n",
        );
        write_exe(&dir.join("skill/adapters/tehas/factory.sh"), "#!/bin/sh\n");
        github_reach::gh_on_path(&dir.join("bin"));
        std::fs::create_dir_all(dir.join("rel")).unwrap();
        let rel = dir.join("rel");
        let fake = testing::fake_http::start_with(move |a| github(&rel, a));
        let conf = dir.join("home/.config/millwright");
        std::fs::create_dir_all(&conf).unwrap();
        std::fs::write(
            conf.join("f1.env"),
            "MW_INDUSTRY=i1\nMW_FACTORY=f1\nMW_ADAPTER=tehas\nMW_REPO=o/r\n",
        )
        .unwrap();
        Skill { dir, fake }
    }

    fn rel(&self, f: &str) -> PathBuf {
        self.dir.join("rel").join(f)
    }

    fn put(&self, f: &str, text: &str) {
        std::fs::write(self.rel(f), text).unwrap();
    }

    fn read(&self, f: &str) -> String {
        std::fs::read_to_string(self.rel(f)).unwrap_or_default()
    }

    /// One part's state as GitHub's GraphQL gives it.
    fn issue(&self, n: u64, state: &str, labels: &str, subs: &str) {
        self.put(
            &format!("{n}.json"),
            &format!(
                "{{\"data\":{{\"repository\":{{\"issueOrPullRequest\":{{\"__typename\":\"Issue\",\
                 \"state\":\"{state}\",\"title\":\"t{n}\",\"labels\":{{\"nodes\":[{labels}]}},\
                 \"closedByPullRequestsReferences\":{{\"nodes\":[]}},\"subIssues\":{{\"nodes\":[{subs}]}}}}}}}}}}"
            ),
        );
    }

    fn run_as(&self, factory: &str, args: &[&str]) -> Output {
        let bin = Path::new(env!("CARGO_BIN_EXE_industry-millwright"))
            .parent()
            .unwrap()
            .to_owned();
        Command::new(self.dir.join("skill/scripts/release"))
            .args(args)
            .env_clear()
            .env("HOME", self.dir.join("home"))
            .env("MW_FACTORY", factory)
            .env("MW_GITHUB_API", &self.fake.url)
            .env(
                "PATH",
                format!(
                    "{}:{}:/usr/bin:/bin",
                    self.dir.join("bin").display(),
                    bin.display()
                ),
            )
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_as("f1", args)
    }

    /// A body's lines from the one starting with `from`, up to the end.
    fn section(&self, f: &str, from: &str) -> String {
        let body = self.read(f);
        match body.find(&format!("\n{from}")) {
            Some(i) => body[i + 1..].to_owned(),
            None => String::new(),
        }
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    chrono::DateTime::from_timestamp(i64::try_from(secs).unwrap(), 0)
        .unwrap()
        .format("%Y-%m-%d")
        .to_string()
}

/// The patch tracker #100 of test.sh, with its parts' states.
fn patch(s: &Skill) {
    s.put("title.100", "v1.2.1 fixes\n");
    s.put(
        "body.100",
        "## Parts\n\n1. [ ] the first: #21. #22 depends on it.\n2. [x] the second: #23\n\n## Done when\n\n- tagged\n",
    );
    s.issue(21, "CLOSED", "", "");
    s.issue(23, "OPEN", r#"{"name":"tehas:running"}"#, "");
    s.issue(25, "OPEN", r#"{"name":"tehas:ready"}"#, "");
    s.issue(40, "OPEN", "", r#"{"number":41,"state":"OPEN"}"#);
    s.put("title.25", "t25\n");
    s.put("title.40", "t40\n");
}

#[test]
fn show_names_each_part_by_its_first_number_and_what_ships_untracked() {
    let s = Skill::new("show");
    patch(&s);
    let o = s.run(&["show", "100"]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert_eq!(
        stdout(&o),
        "release   #100 v1.2.1 fixes (patch)\n\
         part      21 done t21\n\
         part      23 running t23\n\
         untracked #32 (closes -) chore b\n\
         untracked #33 (closes 40) part of the epic\n\
         since     v1.2.0 (2026-01-01T00:00:00Z)\n\
         tag       not yet: 1 of 2 parts open\n"
    );
    assert!(
        s.read("gh.log")
            .contains("search repo:o/r is:pr is:merged merged:>=2026-01-01T00:00:00Z"),
        "{}",
        s.read("gh.log")
    );
}

#[test]
fn show_says_ready_once_every_part_is_done_and_takes_since() {
    let s = Skill::new("ready");
    patch(&s);
    s.issue(23, "CLOSED", "", "");
    let o = s.run(&["show", "100", "--since", "v1.1.0"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(
        out.ends_with("tag       ready: every part is done\n"),
        "{out}"
    );
    assert!(
        out.contains("since     v1.1.0 (2026-01-01T00:00:00Z)\n"),
        "{out}"
    );
    assert!(!s.read("gh.log").contains("/releases?"));
}

#[test]
fn the_part_states_read_from_github() {
    let s = Skill::new("states");
    s.put("title.110", "v1.4.0 minor\n");
    s.put(
        "body.110",
        "## Parts\n\n- [ ] #1\n- [ ] #2\n- [ ] #3\n- [ ] #4\n- [ ] #5\n- [ ] #6\n- [ ] #7\n- [ ] #8\n\n## Moved out\n\n- #9: later\n",
    );
    let pr = |n: u64, state: &str, draft: bool| {
        s.put(
            &format!("{n}.json"),
            &format!(
                "{{\"data\":{{\"repository\":{{\"issueOrPullRequest\":{{\"__typename\":\"PullRequest\",\
                 \"state\":\"{state}\",\"isDraft\":{draft},\"title\":\"p{n}\"}}}}}}}}"
            ),
        );
    };
    pr(1, "MERGED", false);
    pr(2, "CLOSED", false);
    pr(3, "OPEN", true);
    s.put(
        "4.json",
        r#"{"data":{"repository":{"issueOrPullRequest":{"__typename":"Issue","state":"OPEN","title":"t4","labels":{"nodes":[]},"closedByPullRequestsReferences":{"nodes":[{"number":50,"isDraft":true}]},"subIssues":{"nodes":[]}}}}}"#,
    );
    s.issue(
        5,
        "OPEN",
        "",
        r#"{"number":51,"state":"OPEN"},{"number":52,"state":"CLOSED"}"#,
    );
    s.issue(6, "OPEN", r#"{"name":"needs-human-attention"}"#, "");
    s.issue(7, "OPEN", r#"{"name":"tehas:blocked"}"#, "");
    s.put(
        "8.json",
        r#"{"data":{"repository":{"issueOrPullRequest":null}}}"#,
    );
    let o = s.run(&["show", "110"]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    let parts: Vec<String> = stdout(&o)
        .lines()
        .filter(|l| l.starts_with("part") || l.starts_with("moved-out"))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        parts,
        [
            "part      1 done p1",
            "part      2 closed-unmerged p2",
            "part      3 draft-pr p3",
            "part      4 in-review:#50(draft) t4",
            "part      5 epic:1-of-2-open t5",
            "part      6 stopped t6",
            "part      7 blocked t7",
            "part      8 missing -",
            "moved-out #9",
        ]
    );
}

#[test]
fn take_drop_and_tick_edit_only_parts_and_moved_out() {
    let s = Skill::new("edit");
    patch(&s);

    let o = s.run(&["take", "100", "40", "an epic"]);
    assert_eq!(
        o.status.code(),
        Some(64),
        "take refuses an epic without --epic"
    );
    let o = s.run(&["take", "100", "40", "an epic", "--epic"]);
    assert_eq!(o.status.code(), Some(64), "a patch takes no epic at all");

    let o = s.run(&["take", "100", "25", "an urgent fix"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(stdout(&o), "took #25 into #100\n");
    assert_eq!(
        s.read("body.100"),
        "## Parts\n\n1. [ ] the first: #21. #22 depends on it.\n2. [x] the second: #23\n- [ ] #25 t25\n\n## Done when\n\n- tagged\n",
        "take adds the part after the last one"
    );
    let o = s.run(&["take", "100", "25", "again"]);
    assert_eq!(stdout(&o), "#25 is already a part\n");
    assert_eq!(o.status.code(), Some(0));

    let o = s.run(&["drop", "100", "23", "needs a schema change"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(stdout(&o), "moved #23 out of #100\n");
    assert_eq!(
        s.section("body.100", "## Moved out"),
        format!(
            "## Moved out\n\n- #23: needs a schema change ({})\n",
            today()
        ),
        "drop moves the part to Moved out with its reason"
    );
    assert!(!s.read("body.100").contains("the second"));
    let o = s.run(&["drop", "100", "23", "twice"]);
    assert_eq!(o.status.code(), Some(64), "a part dropped is no longer one");

    s.put("title.23", "t23\n");
    let o = s.run(&["take", "100", "23", "the schema change was dropped"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(!s.section("body.100", "## Moved out").contains("#23"));
    assert!(s.read("body.100").contains("\n- [ ] #23 t23\n"));

    let o = s.run(&["tick", "100"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(stdout(&o), "ticked: 21\n");
    assert!(s.read("body.100").contains("\n1. [x] the first"));
    let o = s.run(&["tick", "100"]);
    assert_eq!(stdout(&o), "nothing to tick\n");

    assert_eq!(
        s.read("mem.log"),
        "act 25 release-take #100: an urgent fix\n\
         act 23 release-drop #100: needs a schema change\n\
         act 23 release-take #100: the schema change was dropped\n"
    );
}

#[test]
fn a_major_is_the_owners_and_a_minor_takes_an_epic() {
    let s = Skill::new("kinds");
    patch(&s);
    s.put("title.101", "v2.0.0 the big one\n");
    s.put("body.101", "");
    let o = s.run(&["take", "101", "25", "x"]);
    assert_eq!(o.status.code(), Some(64));
    assert!(stderr(&o).contains("#101 is a major release: the owner decides what is in it"));
    let o = s.run(&["drop", "101", "25", "x"]);
    assert_eq!(o.status.code(), Some(64));

    s.put("title.102", "v1.3.0 minor\n");
    s.put("body.102", "## Parts\n");
    let o = s.run(&["take", "102", "40", "the epic", "--epic"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(s.read("body.102"), "## Parts\n\n- [ ] #40 t40\n");

    s.put("title.104", "no version\n");
    s.put("body.104", "");
    let o = s.run(&["take", "104", "25", "x"]);
    assert_eq!(o.status.code(), Some(64));
    assert!(stderr(&o).contains("#104 is a none release"));

    // A tracker with no Parts section gets one at the end.
    s.put("title.105", "v1.5.0 minor\n");
    s.put("body.105", "The plan.\n");
    let o = s.run(&["take", "105", "25", "x"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(
        s.read("body.105"),
        "The plan.\n\n## Parts\n\n- [ ] #25 t25\n"
    );
}

#[test]
fn shipped_moves_the_done_parts_and_renames_the_tracker() {
    let s = Skill::new("shipped");
    patch(&s);
    s.put("title.103", "v1.2.4 fixes\n");
    s.put(
        "body.103",
        "## Parts\n\n1. [ ] done one #21\n2. [ ] open one #25\n\n## Done when\n\n- tagged\n",
    );
    let o = s.run(&["shipped", "103", "v1.2.4", "v1.2.5"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(
        stdout(&o),
        "#103: done parts under Shipped in v1.2.4; renamed to v1.2.5\n"
    );
    assert_eq!(
        s.read("body.103"),
        "## Parts\n\n2. [ ] open one #25\n\n## Shipped in v1.2.4\n\n- [x] done one #21\n\n## Done when\n\n- tagged\n"
    );
    assert_eq!(s.read("title.103"), "v1.2.5 fixes\n");
    assert_eq!(
        s.read("mem.log"),
        "act 103 release-shipped v1.2.4 shipped; tracker is now v1.2.5\n"
    );

    let o = s.run(&["shipped", "103", "v1.2", "v1.2.5"]);
    assert_eq!(o.status.code(), Some(64), "a tag that is no version");
}

#[test]
fn bad_usage_and_missing_settings_stop_before_github() {
    let s = Skill::new("usage");
    patch(&s);
    for args in [
        &[][..],
        &["show"][..],
        &["show", "x"][..],
        &["show", "012"][..],
        &["take", "100", "25"][..],
        &["take", "100", "025", "why"][..],
        &["nope", "100"][..],
        &["show", "100", "--since"][..],
    ] {
        let o = s.run(args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
    }
    assert_eq!(s.read("gh.log"), "", "no bad call reached gh");

    let o = s.run_as("nope", &["show", "100"]);
    assert_eq!(o.status.code(), Some(78), "{}", stderr(&o));
    assert_eq!(s.read("gh.log"), "", "missing settings reach no gh");
}

#[test]
fn a_github_call_that_fails_exits_1_and_writes_nothing() {
    let s = Skill::new("fail");
    patch(&s);
    s.put("fail", "");
    for args in [
        &["show", "100"][..],
        &["take", "100", "25", "x"][..],
        &["drop", "100", "23", "x"][..],
        &["tick", "100"][..],
        &["shipped", "100", "v1.2.1", "v1.2.2"][..],
    ] {
        let o = s.run(args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
    }
    assert_eq!(s.read("mem.log"), "");
}

#[test]
fn without_industry_millwright_on_path_it_stops_with_78() {
    let s = Skill::new("nobin");
    patch(&s);
    let o = Command::new(s.dir.join("skill/scripts/release"))
        .args(["show", "100"])
        .env_clear()
        .env("HOME", s.dir.join("home"))
        .env("MW_FACTORY", "f1")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", s.dir.join("bin").display()),
        )
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(78), "{}", stderr(&o));
    assert!(stderr(&o).contains("release needs industry-millwright on PATH"));
    assert_eq!(s.read("gh.log"), "");
}

/// `tag.json` for an annotated tag made at `tagged`, with `release` as
/// GitHub's GraphQL gives it (`null`, or an object).
fn tagged(s: &Skill, tagged: &str, release: &str) {
    s.put(
        "tag.json",
        &format!(
            "{{\"data\":{{\"repository\":{{\"ref\":{{\"name\":\"v0.9.0\",\"target\":             {{\"__typename\":\"Tag\",\"tagger\":{{\"date\":\"{tagged}\"}}}}}},\"release\":{release}}}}}}}"
        ),
    );
}

fn minutes_ago(m: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::minutes(m))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

#[test]
fn a_tag_whose_release_is_published_says_when() {
    let s = Skill::new("tag-published");
    tagged(
        &s,
        &minutes_ago(30),
        r#"{"isDraft":false,"publishedAt":"2026-11-05T10:20:56Z"}"#,
    );
    let o = s.run(&["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert_eq!(
        stdout(&o),
        "tag       published v0.9.0 at 2026-11-05T10:20:56Z\n"
    );
    assert!(s.read("gh.log").contains("tag v0.9.0 refs/tags/v0.9.0"));
}

/// The window of #1206: a tag minutes old with no release is pending, not
/// a finding.
#[test]
fn a_young_tag_with_no_release_is_pending() {
    let s = Skill::new("tag-pending");
    tagged(&s, &minutes_ago(4), "null");
    let o = s.run(&["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(
        out.starts_with("tag       pending v0.9.0: tagged 4 min old"),
        "{out}"
    );
    assert!(
        out.contains("(stuck after 60 min)"),
        "the bound is said: {out}"
    );
}

#[test]
fn an_old_tag_with_no_release_is_stuck() {
    let s = Skill::new("tag-stuck");
    tagged(&s, &minutes_ago(95), "null");
    let o = s.run(&["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(
        stdout(&o).starts_with("tag       stuck v0.9.0: tagged 95 min old"),
        "{}",
        stdout(&o)
    );
    let o = s.run(&["tag", "v0.9.0", "--stuck-after", "120"]);
    assert_eq!(o.status.code(), Some(0), "a longer bound: {}", stdout(&o));
    assert!(
        stdout(&o).contains("(stuck after 120 min)"),
        "{}",
        stdout(&o)
    );
}

#[test]
fn a_draft_is_no_release() {
    let s = Skill::new("tag-draft");
    tagged(
        &s,
        &minutes_ago(95),
        r#"{"isDraft":true,"publishedAt":null}"#,
    );
    let o = s.run(&["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(stdout(&o).contains("a draft is there"), "{}", stdout(&o));
}

/// A failed read is neither pending nor stuck.
#[test]
fn a_tag_github_does_not_answer_for_is_not_read() {
    let s = Skill::new("tag-unread");
    s.put("fail", "");
    let o = s.run(&["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(2), "{}", stdout(&o));
    let out = stdout(&o);
    assert!(out.starts_with("tag       not-read "), "{out}");
    assert!(!out.contains("pending") && !out.contains("stuck"), "{out}");
}

#[test]
fn a_tag_that_is_not_there_is_not_read() {
    let s = Skill::new("tag-missing");
    s.put(
        "tag.json",
        r#"{"data":{"repository":{"ref":null,"release":null}}}"#,
    );
    let o = s.run(&["tag", "v9.9.9"]);
    assert_eq!(o.status.code(), Some(2), "{}", stdout(&o));
    assert!(stdout(&o).contains("has no tag v9.9.9"), "{}", stdout(&o));
}

#[test]
fn with_no_tag_named_the_newest_is_read() {
    let s = Skill::new("tag-newest");
    s.put(
        "newest.json",
        r#"{"data":{"repository":{"refs":{"nodes":[{"name":"v0.9.0"}]}}}}"#,
    );
    tagged(&s, &minutes_ago(4), "null");
    let o = s.run(&["tag"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(s.read("gh.log").contains("tag v0.9.0 refs/tags/v0.9.0"));
    assert!(stdout(&o).contains("pending v0.9.0"), "{}", stdout(&o));
}

#[test]
fn a_bound_that_is_not_minutes_stops_before_any_read() {
    let s = Skill::new("tag-bound");
    for bad in ["0", "-5", "+5", "an hour", ""] {
        let o = s.run(&["tag", "v0.9.0", "--stuck-after", bad]);
        assert_eq!(o.status.code(), Some(64), "{bad:?}");
    }
    assert!(!s.read("gh.log").contains("tag v0.9.0"), "nothing was read");
}

/// The reading alone, with no clock: the bound is where pending turns stuck.
#[test]
fn the_bound_is_where_a_pending_tag_turns_stuck() {
    use millwright::release::{TagFacts, TagState, tag_reading};
    let facts = Ok(TagFacts {
        name: "v1.0.0".to_owned(),
        tagged_at: 1_000_000,
        lightweight: true,
        release: None,
    });
    let at = |minutes: i64| tag_reading(&facts, 1_000_000 + minutes * 60, 60);
    assert_eq!(at(59).0, TagState::Pending);
    assert_eq!(at(60).0, TagState::Stuck);
    assert!(at(5).1.contains("its commit is 5 min old"), "{}", at(5).1);
    assert_eq!(
        tag_reading(&Err("GitHub could not be reached".to_owned()), 0, 60),
        (
            TagState::NotRead,
            "not-read GitHub could not be reached".to_owned()
        )
    );
}

/// An answer with the tag and no release field is not read as no release.
#[test]
fn an_answer_without_the_release_is_not_read() {
    let s = Skill::new("tag-no-release-field");
    s.put(
        "tag.json",
        &format!(
            "{{\"data\":{{\"repository\":{{\"ref\":{{\"name\":\"v0.9.0\",\"target\":{{\"__typename\":\"Tag\",\"tagger\":{{\"date\":\"{}\"}}}}}}}}}}}}",
            minutes_ago(95)
        ),
    );
    let o = s.run(&["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(2), "{}", stdout(&o));
    let out = stdout(&o);
    assert!(out.starts_with("tag       not-read "), "{out}");
    assert!(!out.contains("stuck"), "{out}");
}
