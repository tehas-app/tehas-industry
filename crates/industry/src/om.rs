//! Field reports from tehas-om: `industry om intake` reads a factory's
//! tehas-om outbox and files each draft on the factory's repository as the
//! industry's App. Spec `docs/specs/2026-11-21-om-intake.md`.
//!
//! Industry only reads the outbox. What it filed is kept in its own state,
//! so a draft is filed once, and a pending write is looked for by its
//! marker before it is tried again. Nothing it files carries a `tehas:`
//! label: a field report waits for a person's approval as every ticket does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The labels a field report carries, besides its priority's.
pub use queue::ticket::industry::OM as LABEL;
/// The longest body industry files, after the neutral pass.
pub const BODY_CHARS: usize = 16_000;
const FILE_MAX: u64 = 1024 * 1024;
const HEAD: &str = "Filed by tehas-om from the live product. Not approved work: a person approves it as any ticket.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Elevate,
}

/// The part of a tehas-om draft industry reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub kind: Kind,
    pub fingerprint: String,
    pub priority: String,
    pub title: String,
    pub body: String,
}

/// One outbox file's text as a draft, or why it is skipped.
pub fn parse(text: &str) -> Result<Draft, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if v.get("om").and_then(Value::as_u64) != Some(1) {
        return Err("not an om 1 draft".into());
    }
    let d = v.get("draft").ok_or("no draft")?;
    let s = |k: &str| d.get(k).and_then(Value::as_str).ok_or(format!("no {k}"));
    let kind = match s("action")? {
        "file" => Kind::File,
        "elevate" => Kind::Elevate,
        other => return Err(format!("action {other:?} is not file or elevate")),
    };
    let fingerprint = s("fingerprint")?.to_owned();
    if fingerprint.len() != 16
        || !fingerprint
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("fingerprint is not 16 lower-case hex".into());
    }
    let priority = s("priority")?.to_owned();
    if !["p1", "p2", "p3"].contains(&priority.as_str()) {
        return Err(format!("priority {priority:?} is not p1, p2 or p3"));
    }
    let title = s("title")?.trim().to_owned();
    if title.is_empty() {
        return Err("empty title".into());
    }
    Ok(Draft {
        kind,
        fingerprint,
        priority,
        title,
        body: s("body")?.to_owned(),
    })
}

/// The marker industry adds after the neutral pass.
pub fn marker(fingerprint: &str) -> String {
    format!("<!-- tehas-om fingerprint={fingerprint} -->")
}

/// The title and body as filed on `repo`: through the neutral pass, the
/// title cut to [`ticket_text::TITLE_CHARS`], the head line first and the
/// marker last. A body over [`BODY_CHARS`] after the pass is refused.
pub fn text(d: &Draft, repo: &str) -> Result<(String, String), String> {
    let title: String = ticket_text::neutral(&d.title, repo)
        .chars()
        .take(ticket_text::TITLE_CHARS)
        .collect();
    let body = ticket_text::neutral(&d.body, repo);
    if body.chars().count() > BODY_CHARS {
        return Err(format!("the body is over {BODY_CHARS} characters"));
    }
    let body = format!(
        "{HEAD}\n\n{}\n\n{}\n",
        body.trim_end(),
        marker(&d.fingerprint)
    );
    Ok((title.trim().to_owned(), body))
}

/// What industry keeps per factory: `<state>/om/<factory>.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The issue of each fingerprint filed.
    #[serde(default)]
    pub issues: BTreeMap<String, u64>,
    /// The digest of each outbox file filed, by file name.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Fingerprints with a write begun and not seen to end.
    #[serde(default)]
    pub pending: BTreeMap<String, String>,
}

pub fn state_path(state: &Path, factory: &str) -> PathBuf {
    state.join("om").join(format!("{factory}.json"))
}

pub fn load(path: &Path) -> Result<State, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Written whole, so a crash leaves the old state or the new.
pub fn save(path: &Path, s: &State) -> Result<(), String> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, json).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// One outbox file: its name, its digest and its text.
pub struct Entry {
    pub name: String,
    pub digest: String,
    pub text: String,
}

/// The outbox's `*.json` regular files of at most 1 MiB, by name. What is
/// skipped is named in `skipped`.
pub fn read_outbox(dir: &Path, skipped: &mut Vec<String>) -> Result<Vec<Entry>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") || name.starts_with('.') {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !meta.is_file() {
            skipped.push(format!("{name}: not a regular file"));
            continue;
        }
        if meta.len() > FILE_MAX {
            skipped.push(format!("{name}: over 1 MiB"));
            continue;
        }
        match std::fs::read_to_string(e.path()) {
            Ok(text) => out.push(Entry {
                digest: format!("{:x}", Sha256::digest(text.as_bytes())),
                name,
                text,
            }),
            Err(err) => skipped.push(format!("{name}: {err}")),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// What one draft asks of the tracker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Recorded already: nothing.
    Done,
    /// Open an issue.
    Open,
    /// Comment on issue `n` and add the priority label.
    Raise(u64),
}

/// Pure: what a draft needs, given what was filed. A `file` draft for a
/// fingerprint that has an issue is already filed; an `elevate` for one
/// with none opens it.
pub fn step(entry_digest: &str, entry_name: &str, d: &Draft, s: &State) -> Step {
    if s.files.get(entry_name).is_some_and(|x| x == entry_digest) {
        return Step::Done;
    }
    match (d.kind, s.issues.get(&d.fingerprint)) {
        (Kind::File, Some(_)) => Step::Done,
        (Kind::Elevate, Some(n)) => Step::Raise(*n),
        (_, None) => Step::Open,
    }
}

/// The tracker the drafts are filed on: GitHub as the App in production,
/// a record in tests.
#[allow(async_fn_in_trait)]
pub trait Tracker {
    /// The issue labelled [`LABEL`] whose body holds `marker`, if any.
    async fn find(&self, marker: &str) -> Result<Option<u64>, String>;
    async fn open(&self, title: &str, body: &str, labels: &[String]) -> Result<u64, String>;
    async fn raise(&self, issue: u64, comment: &str, labels: &[String]) -> Result<(), String>;
}

/// What one pass over a factory's outbox did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub opened: Vec<(String, u64)>,
    pub raised: Vec<(String, u64)>,
    pub problems: Vec<String>,
}

/// One pass: every new draft in `entries` to `tracker`, `state` updated as
/// each write ends. `now` stamps a pending write.
pub async fn intake<T: Tracker>(
    entries: &[Entry],
    repo: &str,
    state: &mut State,
    tracker: &T,
    now: &str,
    save_state: &mut dyn FnMut(&State) -> Result<(), String>,
) -> Report {
    let mut r = Report::default();
    for e in entries {
        let d = match parse(&e.text) {
            Ok(d) => d,
            Err(why) => {
                r.problems.push(format!("{}: skipped: {why}", e.name));
                continue;
            }
        };
        // A write begun on an earlier pass may have reached GitHub.
        if state.pending.contains_key(&d.fingerprint) && !state.issues.contains_key(&d.fingerprint)
        {
            match tracker.find(&marker(&d.fingerprint)).await {
                Ok(Some(n)) => {
                    state.issues.insert(d.fingerprint.clone(), n);
                    if d.kind == Kind::File {
                        state.files.insert(e.name.clone(), e.digest.clone());
                    }
                    state.pending.remove(&d.fingerprint);
                    if let Err(why) = save_state(state) {
                        r.problems.push(why);
                        return r;
                    }
                }
                Ok(None) => {}
                Err(why) => {
                    r.problems.push(format!("{}: {why}", e.name));
                    continue;
                }
            }
        }
        let s = step(&e.digest, &e.name, &d, state);
        if s == Step::Done {
            if !state.files.contains_key(&e.name) {
                state.files.insert(e.name.clone(), e.digest.clone());
                let _ = save_state(state);
            }
            continue;
        }
        let (title, body) = match text(&d, repo) {
            Ok(t) => t,
            Err(why) => {
                r.problems.push(format!("{}: skipped: {why}", e.name));
                continue;
            }
        };
        let labels = vec![LABEL.to_owned(), queue::ticket::industry::om(&d.priority)];
        state.pending.insert(d.fingerprint.clone(), now.to_owned());
        if let Err(why) = save_state(state) {
            r.problems.push(why);
            return r;
        }
        let done = match s {
            Step::Open => tracker.open(&title, &body, &labels).await.map(|n| {
                state.issues.insert(d.fingerprint.clone(), n);
                r.opened.push((d.fingerprint.clone(), n));
            }),
            Step::Raise(n) => tracker.raise(n, &body, &labels[1..]).await.map(|()| {
                r.raised.push((d.fingerprint.clone(), n));
            }),
            Step::Done => Ok(()),
        };
        match done {
            Ok(()) => {
                state.files.insert(e.name.clone(), e.digest.clone());
                state.pending.remove(&d.fingerprint);
            }
            // Pending stays: the next pass looks for the marker first.
            Err(why) => r.problems.push(format!("{}: {why}", e.name)),
        }
        if let Err(why) = save_state(state) {
            r.problems.push(why);
            return r;
        }
    }
    r
}

/// GitHub as the industry's App, on one repository.
pub struct Github<'a> {
    pub client: &'a github_client::Client,
    pub repo: &'a str,
}

impl Tracker for Github<'_> {
    async fn find(&self, marker: &str) -> Result<Option<u64>, String> {
        let issues = self
            .client
            .list(
                self.repo,
                &format!("/repos/{}/issues?labels={LABEL}&state=all", self.repo),
                "list the om issues",
            )
            .await?;
        Ok(issues.iter().find_map(|i| {
            let body = i.get("body").and_then(Value::as_str)?;
            body.contains(marker)
                .then(|| i.get("number").and_then(Value::as_u64))
                .flatten()
        }))
    }

    async fn open(&self, title: &str, body: &str, labels: &[String]) -> Result<u64, String> {
        let token = self.client.act_token(self.repo).await?;
        let answer = self
            .client
            .call(
                &token,
                github_client::Method::POST,
                &format!("/repos/{}/issues", self.repo),
                Some(serde_json::json!({ "title": title, "body": body, "labels": labels })),
                &[201],
                "open the issue",
            )
            .await?;
        let v: Value = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
        v.get("number")
            .and_then(Value::as_u64)
            .ok_or_else(|| "GitHub's answer has no issue number".to_owned())
    }

    async fn raise(&self, issue: u64, comment: &str, labels: &[String]) -> Result<(), String> {
        let token = self.client.act_token(self.repo).await?;
        let path = format!("/repos/{}/issues/{issue}", self.repo);
        self.client
            .call(
                &token,
                github_client::Method::POST,
                &format!("{path}/comments"),
                Some(serde_json::json!({ "body": comment })),
                &[201],
                "comment on the issue",
            )
            .await?;
        self.client
            .call(
                &token,
                github_client::Method::POST,
                &format!("{path}/labels"),
                Some(serde_json::json!({ "labels": labels })),
                &[200, 201],
                "label the issue",
            )
            .await?;
        Ok(())
    }
}

/// The lock one pass holds in `--state`.
pub const LOCK: &str = "om.lock";

/// Why a pass stopped before it touched GitHub.
#[derive(Debug)]
pub enum Stop {
    /// Settings or secrets: 78.
    Settings(String),
}

/// `industry om intake`: one pass over every factory with `[om]`. True when
/// every draft read was filed or already filed.
pub async fn once(
    s: &settings::Settings,
    repo: &Path,
    state: &Path,
    secrets: &Path,
    say: &mut dyn FnMut(&str),
) -> Result<bool, Stop> {
    let factories: Vec<_> = s
        .factories
        .values()
        .filter_map(|f| f.om_outbox.as_ref().map(|o| (f, o)))
        .collect();
    if factories.is_empty() {
        say("no factory has [om]; nothing to read");
        return Ok(true);
    }
    let shared = provision::create::shared_tokens(secrets, repo).map_err(Stop::Settings)?;
    let id = settings::app_id(s, &shared).map_err(Stop::Settings)?;
    let app = github_client::App::from(id, &settings::app_key(&shared).map_err(Stop::Settings)?)
        .map_err(Stop::Settings)?;
    let client = github_client::Client::new(provision::github::AGENT, app);
    let mut clean = true;
    for (f, outbox) in factories {
        if f.app.is_some() {
            // Its own App's key is in its own layer; v1 files as industry's only.
            say(&format!(
                "{}: has its own [github] app; field reports are filed as industry's App only, skipped",
                f.name
            ));
            clean = false;
            continue;
        }
        let mut skipped = Vec::new();
        let entries = match read_outbox(outbox, &mut skipped) {
            Ok(e) => e,
            Err(why) => {
                say(&format!("{}: {why}", f.name));
                clean = false;
                continue;
            }
        };
        for why in &skipped {
            say(&format!("{}: {why}", f.name));
        }
        let path = state_path(state, &f.name);
        let mut st = match load(&path) {
            Ok(st) => st,
            Err(why) => {
                say(&format!("{}: {why}", f.name));
                clean = false;
                continue;
            }
        };
        let gh = Github {
            client: &client,
            repo: &f.repo,
        };
        let now = chrono::Utc::now().to_rfc3339();
        let mut save_state = |st: &State| save(&path, st);
        let r = intake(&entries, &f.repo, &mut st, &gh, &now, &mut save_state).await;
        for (fp, n) in &r.opened {
            say(&format!("{}: filed {fp} as #{n}", f.name));
        }
        for (fp, n) in &r.raised {
            say(&format!("{}: elevated {fp} on #{n}", f.name));
        }
        for p in &r.problems {
            say(&format!("{}: {p}", f.name));
        }
        clean &= r.problems.is_empty() && skipped.is_empty();
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn draft(action: &str, fp: &str, prio: &str) -> String {
        serde_json::json!({"om": 1, "draft": {
            "action": action, "fingerprint": fp, "priority": prio, "alert": false,
            "title": "shop: TimeoutError in charge", "body": "## What the live product shows\n\n- Kind: `TimeoutError`\n",
            "signal": {}, "analysis": {}
        }})
        .to_string()
    }

    fn entry(name: &str, text: String) -> Entry {
        Entry {
            name: name.into(),
            digest: format!("{:x}", Sha256::digest(text.as_bytes())),
            text,
        }
    }

    #[derive(Default)]
    struct Record {
        next: RefCell<u64>,
        opened: RefCell<Vec<(String, String, Vec<String>)>>,
        raised: RefCell<Vec<(u64, Vec<String>)>>,
        found: Option<u64>,
        fail_open: bool,
    }

    impl Tracker for Record {
        async fn find(&self, _marker: &str) -> Result<Option<u64>, String> {
            Ok(self.found)
        }
        async fn open(&self, title: &str, body: &str, labels: &[String]) -> Result<u64, String> {
            if self.fail_open {
                return Err("GitHub answered 502 to open the issue".into());
            }
            *self.next.borrow_mut() += 1;
            self.opened
                .borrow_mut()
                .push((title.into(), body.into(), labels.to_vec()));
            Ok(100 + *self.next.borrow())
        }
        async fn raise(&self, issue: u64, _c: &str, labels: &[String]) -> Result<(), String> {
            self.raised.borrow_mut().push((issue, labels.to_vec()));
            Ok(())
        }
    }

    fn pass(entries: &[Entry], state: &mut State, t: &Record) -> Report {
        let mut save = |_: &State| Ok(());
        futures_util::FutureExt::now_or_never(intake(entries, "o/shop", state, t, "now", &mut save))
            .expect("the record never waits")
    }

    const FP: &str = "55e9e1dd33558317";

    #[test]
    fn a_tehas_om_body_keeps_its_fence_and_loses_its_own_mentions() {
        let body = "## Where it surfaces in the source\n\nRead at `v1.4.2`.\n\n```\n>17 | raise TimeoutError(@someone)\n```\n\nPing @someone, see #12.\n\n<!-- tehas-om fingerprint=55e9e1dd33558317 -->\n";
        let d = Draft {
            kind: Kind::File,
            fingerprint: FP.into(),
            priority: "p3".into(),
            title: "shop: TimeoutError in charge".into(),
            body: body.into(),
        };
        let (_, out) = text(&d, "o/shop").unwrap();
        // The fence is code: kept as written.
        assert!(
            out.contains("```\n>17 | raise TimeoutError(@someone)\n```"),
            "{out}"
        );
        // Outside it, a mention does not reach a person.
        assert!(!out.contains("Ping @someone"), "{out}");
        // Industry's own marker, once, at the end.
        assert_eq!(out.matches(&marker(FP)).count(), 1, "{out}");
        assert!(out.trim_end().ends_with(&marker(FP)));
    }

    #[test]
    fn parse_refuses_what_is_not_a_draft() {
        assert!(parse(&draft("file", FP, "p3")).is_ok());
        assert!(parse(&draft("close", FP, "p3")).is_err());
        assert!(parse(&draft("file", "ZZ", "p3")).is_err());
        assert!(parse(&draft("file", FP, "p0")).is_err());
        assert!(parse(r#"{"om":2,"draft":{}}"#).is_err());
    }

    #[test]
    fn the_filed_text_has_the_head_the_labels_and_the_marker_and_no_tehas_label() {
        let mut st = State::default();
        let t = Record::default();
        let r = pass(
            &[entry("a-file.json", draft("file", FP, "p1"))],
            &mut st,
            &t,
        );
        assert_eq!(r.opened, vec![(FP.into(), 101)]);
        let (title, body, labels) = t.opened.borrow()[0].clone();
        assert_eq!(title, "shop: TimeoutError in charge");
        assert!(body.starts_with("Filed by tehas-om"));
        assert!(body.trim_end().ends_with(&marker(FP)));
        assert_eq!(labels, vec!["om".to_string(), "om:p1".to_string()]);
        assert!(labels.iter().all(|l| !l.starts_with("tehas:")));
    }

    #[test]
    fn filed_once_and_elevated_on_the_same_issue() {
        let mut st = State::default();
        let t = Record::default();
        let file = entry(&format!("{FP}-file.json"), draft("file", FP, "p3"));
        pass(std::slice::from_ref(&file), &mut st, &t);
        let again = pass(std::slice::from_ref(&file), &mut st, &t);
        assert!(again.opened.is_empty() && t.opened.borrow().len() == 1);
        let up = entry(&format!("{FP}-elevate.json"), draft("elevate", FP, "p2"));
        let r = pass(&[file, up], &mut st, &t);
        assert_eq!(r.raised, vec![(FP.into(), 101)]);
        assert_eq!(t.raised.borrow()[0].1, vec!["om:p2".to_string()]);
        // A new version of the elevate file is a new elevation.
        let up2 = entry(&format!("{FP}-elevate.json"), draft("elevate", FP, "p1"));
        assert_eq!(pass(&[up2], &mut st, &t).raised.len(), 1);
    }

    #[test]
    fn an_elevation_with_no_issue_opens_one() {
        let mut st = State::default();
        let t = Record::default();
        let r = pass(&[entry("x.json", draft("elevate", FP, "p2"))], &mut st, &t);
        assert_eq!(r.opened.len(), 1);
    }

    #[test]
    fn a_failed_write_stays_pending_and_is_found_by_its_marker() {
        let mut st = State::default();
        let failing = Record {
            fail_open: true,
            ..Record::default()
        };
        let e = entry("a.json", draft("file", FP, "p3"));
        let r = pass(std::slice::from_ref(&e), &mut st, &failing);
        assert_eq!(r.problems.len(), 1);
        assert!(st.pending.contains_key(FP));
        // It reached GitHub after all: found, not filed again.
        let found = Record {
            found: Some(7),
            ..Record::default()
        };
        let r = pass(&[e], &mut st, &found);
        assert!(r.opened.is_empty() && found.opened.borrow().is_empty());
        assert_eq!(st.issues.get(FP), Some(&7));
        assert!(st.pending.is_empty());
    }

    #[test]
    fn a_bad_file_is_skipped_and_the_rest_filed() {
        let mut st = State::default();
        let t = Record::default();
        let r = pass(
            &[
                entry("a.json", "{".into()),
                entry("b.json", draft("file", FP, "p3")),
            ],
            &mut st,
            &t,
        );
        assert_eq!((r.problems.len(), r.opened.len()), (1, 1));
    }

    #[test]
    fn outbox_reads_regular_json_files_only() {
        let d = std::env::temp_dir().join(format!("om-outbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub.json")).unwrap();
        std::fs::write(d.join("b.json"), draft("file", FP, "p3")).unwrap();
        std::fs::write(d.join(".tmp.json"), "x").unwrap();
        std::fs::write(d.join("note.txt"), "x").unwrap();
        let mut skipped = Vec::new();
        let e = read_outbox(&d, &mut skipped).unwrap();
        assert_eq!(
            e.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["b.json"]
        );
        assert_eq!(skipped.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
