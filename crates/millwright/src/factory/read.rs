//! What the tehas adapter makes of the answers it reads: pure functions, no
//! process, clock or file. Each says what it reads and prints the lines the
//! adapter's callers read, word for word.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::DateTime;
use serde_json::Value;

/// A value as jq's string interpolation writes it: a string bare, null as
/// `null`, anything else as compact JSON.
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => number_text(n),
        other => other.to_string(),
    }
}

fn number_text(n: &serde_json::Number) -> String {
    match n.as_f64() {
        Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
        _ => n.to_string(),
    }
}

/// jq's truth: everything but null and false.
pub fn truthy(v: &Value) -> bool {
    !matches!(v, Value::Null | Value::Bool(false))
}

/// jq's `a // b`.
fn or<'a>(a: &'a Value, b: &'a Value) -> &'a Value {
    if truthy(a) { a } else { b }
}

fn f64_text(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

/// Seconds since the epoch of an ISO time as tehas and GitHub write it.
pub fn epoch(t: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(t).ok().map(|d| d.timestamp())
}

/// The sweep's first three lines from `tehas status --json`: health, free
/// and waiting. The object must carry `api`, or it is no status.
///
/// Free is the tightest room that is known: a full slice or an expired limit
/// starts nothing however many slots are free. No room (paused, or no poll
/// yet) is none. The slice's room counts the slot the refresh lane keeps
/// (`room.refreshes`), which a cycle cannot take.
pub fn status_lines(status: &Value) -> Result<Vec<String>, String> {
    if !truthy(&status["api"]) {
        return Err("no status from the factory".into());
    }
    let health = if truthy(&status["stale"]) {
        "health stale".to_owned()
    } else {
        let reasons: Vec<String> = match &status["reasons"] {
            Value::Array(r) => r.iter().map(text).collect(),
            _ => Vec::new(),
        };
        format!("health {} {}", text(&status["state"]), reasons.join("; "))
    };
    let room = &status["room"];
    let mut known = Vec::new();
    if let Some(c) = room["cycles"].as_f64() {
        known.push(c);
    }
    if let Some(s) = room["slice"].as_f64() {
        known.push(s - room["refreshes"].as_f64().unwrap_or(0.0));
    }
    if let Some(l) = room["limit"].as_f64() {
        known.push(l);
    }
    let free = known
        .into_iter()
        .reduce(f64::min)
        .map_or(0.0, |m| m.max(0.0));
    let waiting = or(&status["demand"]["waiting"], &Value::from(0)).clone();
    Ok([
        health,
        format!("free {}", f64_text(free)),
        format!("waiting {}", text(&waiting)),
    ]
    .into_iter()
    .map(|l| l.strip_suffix(' ').map(str::to_owned).unwrap_or(l))
    .collect())
}

/// The issues the dispatcher's last poll held with `skip` or `wait`, from
/// the tail of its log: the poll's lines are those within three minutes of
/// its newest one. Each issue once, in text order.
pub fn held(log: &str) -> Vec<String> {
    let lines: Vec<&str> = log.lines().collect();
    let Some(end) = lines
        .last()
        .and_then(|l| l.split_whitespace().next())
        .and_then(epoch)
    else {
        return Vec::new();
    };
    let mut held = BTreeSet::new();
    for line in lines.iter().rev() {
        let mut words = line.split_whitespace();
        let Some(s) = words.next().and_then(epoch) else {
            break;
        };
        if end - s > 180 {
            break;
        }
        let n = words.nth(1).unwrap_or("");
        let n = n.strip_prefix('#').unwrap_or(n);
        held.insert(n.strip_suffix(':').unwrap_or(n).to_owned());
    }
    held.into_iter().collect()
}

/// How many of the ready issues the dispatcher could start: not running,
/// not stopped, and not held by its last poll. `issues` is `gh issue list
/// --json number,labels`.
pub fn queued(issues: &Value, held: &[String]) -> Result<usize, String> {
    let list = issues.as_array().ok_or("the ready issues are not a list")?;
    Ok(list
        .iter()
        .filter(|i| {
            !labels(i)
                .iter()
                .any(|l| l == "tehas:running" || l == "needs-human-attention")
        })
        .filter(|i| !held.contains(&text(&i["number"])))
        .count())
}

fn labels(item: &Value) -> Vec<String> {
    let names = match &item["labels"] {
        Value::Array(l) => l,
        Value::Object(_) => match &item["labels"]["nodes"] {
            Value::Array(l) => l,
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    names.iter().map(|l| text(&l["name"])).collect()
}

/// The search for stopped issues, for [`stops`].
pub const STOPS_QUERY: &str = "
      query($q: String!) { search(query: $q, type: ISSUE, first: 50) { nodes { ... on Issue {
        number updatedAt
        closedByPullRequestsReferences(first: 1, includeClosedPrs: false) { totalCount }
        timelineItems(itemTypes: [LABELED_EVENT], last: 20) { nodes { ... on LabeledEvent {
          createdAt label { name } } } } } } } }";

/// `stopped <issue> <time>` for each stopped issue no open pull request
/// closes: the time is when the stop label last went on, or when the issue
/// was last updated where that is not in the answer.
pub fn stops(answer: &Value) -> Result<Vec<String>, String> {
    let nodes = answer["data"]["search"]["nodes"]
        .as_array()
        .ok_or("the answer has no search")?;
    Ok(nodes
        .iter()
        .filter(|i| {
            or(
                &i["closedByPullRequestsReferences"]["totalCount"],
                &Value::from(0),
            ) == 0
        })
        .map(|i| {
            let labelled = i["timelineItems"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["label"]["name"] == "needs-human-attention")
                .map(|e| &e["createdAt"])
                .next_back()
                .unwrap_or(&Value::Null);
            format!(
                "stopped {} {}",
                text(&i["number"]),
                text(or(labelled, &i["updatedAt"]))
            )
        })
        .collect())
}

/// The issues whose newest work run was a start the factory refused before
/// any step, from `tehas history --json`.
pub fn refused(history: &Value) -> HashSet<String> {
    let mut newest: HashMap<String, &Value> = HashMap::new();
    for c in cycles(history) {
        if c["kind"] == "work" {
            newest.insert(text(&c["issue"]), c);
        }
    }
    newest
        .into_iter()
        .filter(|(_, c)| c["outcome"] == "refused" && or(&c["step"], &Value::from("")) == "")
        .map(|(i, _)| i)
        .collect()
}

/// The stops with ` refused` after those [`refused`] names.
pub fn mark_refused(stops: &[String], refused: &HashSet<String>) -> Vec<String> {
    stops
        .iter()
        .map(|l| match l.split(' ').nth(1) {
            Some(n) if refused.contains(n) => format!("{l} refused"),
            _ => l.clone(),
        })
        .collect()
}

fn cycles(history: &Value) -> &[Value] {
    history["cycles"].as_array().map_or(&[], Vec::as_slice)
}

/// Each cycle of `tehas history --json`, one compact object a line. An
/// answer with no list of cycles is not a history.
pub fn cycle_lines(history: &Value) -> Result<Vec<String>, String> {
    let list = history["cycles"]
        .as_array()
        .ok_or("no cycles in the history")?;
    Ok(list.iter().map(Value::to_string).collect())
}

/// The disk probe's reading as the sweep's lines, at the floor given in
/// bytes. A file system both paths share is one line.
pub fn disk_lines(probe: &str, floor: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    probe
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let field = |i: usize| w.get(i).copied().unwrap_or("");
            (field(0) == "fs" && seen.insert(field(4).to_owned()))
                .then(|| format!("disk {} {} {} {floor}", field(4), field(2), field(3)))
        })
        .collect()
}

/// The merge read's three counts as the sweep's `merges` lines.
pub fn merge_counts(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter_map(|l| {
            let mut w = l.split(' ');
            let (word, n) = (w.next()?, w.next()?);
            (matches!(word, "waiting" | "merged" | "left")
                && !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit()))
            .then(|| format!("merges {word} {n}"))
        })
        .collect()
}

/// park-evidence's "last runs": the newest three runs of the issue.
pub fn last_runs(history: &Value) -> Vec<String> {
    let list = cycles(history);
    list[list.len().saturating_sub(3)..]
        .iter()
        .map(|c| {
            format!(
                "{} {} step={} cap={} kind={} provider={}",
                text(&c["ended"]),
                text(&c["outcome"]),
                text(&c["step"]),
                text(or(&c["cap"], &Value::from("-"))),
                text(or(&c["failureKind"], &Value::from("-"))),
                text(&c["provider"])
            )
        })
        .collect()
}

/// When the issue's newest run ended, if the history says.
pub fn last_end(history: &Value) -> Option<String> {
    cycles(history)
        .last()
        .map(|c| &c["ended"])
        .filter(|e| truthy(e))
        .map(text)
}

/// The label changes a person made since `end`, from the issue's events (a
/// list of pages), then `none` or the line that says a person took
/// tehas:ready off. Only the last change of tehas:ready counts: off and on
/// again is a re-approval, not a hold.
pub fn label_changes(pages: &Value, end: &str) -> Vec<String> {
    let events = pages
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|p| p.as_array().into_iter().flatten());
    let mut lines = Vec::new();
    let mut last = String::new();
    for e in events {
        let event = text(&e["event"]);
        if event != "labeled" && event != "unlabeled" {
            continue;
        }
        let actor = e["actor"]["login"].as_str().unwrap_or("");
        if actor.ends_with("[bot]") || text(&e["created_at"]).as_str() <= end {
            continue;
        }
        let line = format!(
            "{} {event} {} by {}",
            text(&e["created_at"]),
            text(&e["label"]["name"]),
            text(&e["actor"]["login"])
        );
        if line.split_whitespace().nth(2) == Some("tehas:ready") {
            last.clone_from(&event);
        }
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push("none".into());
    }
    if last == "unlabeled" {
        lines
            .push("tehas:ready was taken off by a person: leave the issue out of the queue".into());
    }
    lines
}

/// The newest park comment, its first 900 characters, or `none`.
pub fn park_comment(issue: &Value) -> String {
    issue["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .rfind(|c| {
            let b = c["body"].as_str().unwrap_or("");
            b.contains("pi-rukas:handoff") || b.contains("cycle stopped")
        })
        .map_or_else(
            || "none".to_owned(),
            |c| match &c["body"] {
                Value::String(b) => b.chars().take(900).collect(),
                _ => "none".to_owned(),
            },
        )
}

/// The first `tehas:blocked by=<n,...>` of a comment, as its numbers.
fn blocked_by(body: &str) -> Option<&str> {
    let at = body.find("tehas:blocked by=")? + "tehas:blocked by=".len();
    let rest = &body[at..];
    let len = rest
        .bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b',')
        .count();
    (len > 0).then(|| &rest[..len])
}

/// The blockers of the newest comment that names any, as the dispatcher
/// reads them.
fn marker(comments: &Value) -> Vec<String> {
    comments["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| blocked_by(c["body"].as_str().unwrap_or("")))
        .next_back()
        .map(|b| {
            b.split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The #n of a body's list items: lines that start with `- `, `* ` or
/// `1. `, after any blanks.
fn listed(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in body.split('\n') {
        let rest = line.trim_start();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let item = rest.starts_with("- ")
            || rest.starts_with("* ")
            || (digits > 0 && rest[digits..].starts_with(". "));
        if !item {
            continue;
        }
        let mut s = line;
        while let Some(at) = s.find('#') {
            s = &s[at + 1..];
            let len = s.bytes().take_while(u8::is_ascii_digit).count();
            if len > 0 {
                found.push(s[..len].to_owned());
            }
            s = &s[len..];
        }
    }
    found
}

/// The epic read for [`epic`].
pub const EPIC_QUERY: &str = "query($o: String!, $r: String!, $n: Int!) { repository(owner: $o, name: $r) { issue(number: $n) {
      title body subIssues(first: 50) { nodes { number } } comments(last: 100) { nodes { body } } } } }";

/// The epic's title and its parts in order: its sub-issues, else the issues
/// its own blocked marker names, else the #n of its body's list items. None
/// when the answer has no issue.
pub fn epic(answer: &Value) -> Option<(String, Vec<String>)> {
    let e = &answer["data"]["repository"]["issue"];
    let sub: Vec<String> = e["subIssues"]["nodes"]
        .as_array()?
        .iter()
        .map(|n| text(&n["number"]))
        .collect();
    let mark = marker(&e["comments"]);
    let list = listed(e["body"].as_str().unwrap_or(""));
    let parts = if !sub.is_empty() {
        sub
    } else if !mark.is_empty() {
        mark
    } else {
        list
    };
    let mut seen = HashSet::new();
    let parts = parts
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect();
    Some((text(&e["title"]), parts))
}

/// The read of the parts' states, labels and blockers.
pub fn parts_query(parts: &[String]) -> String {
    let mut q = String::from("query($o: String!, $r: String!) { repository(owner: $o, name: $r) {");
    for p in parts {
        q.push_str(&format!(
            " p{p}: issue(number: {p}) {{ number state title labels(first: 20) {{ nodes {{ name }} }}
        comments(last: 50) {{ nodes {{ body }} }}
        closedByPullRequestsReferences(first: 5, includeClosedPrs: false) {{ nodes {{ number }} }} }}"
        ));
    }
    q.push_str(" } }");
    q
}

/// Every open blocked part's blockers, each once, in number order.
pub fn blockers(info: &Value) -> Vec<u64> {
    let mut found = BTreeSet::new();
    for part in info["data"]["repository"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        if part["state"] != "OPEN" || !labels(part).iter().any(|l| l == "tehas:blocked") {
            continue;
        }
        found.extend(
            marker(&part["comments"])
                .iter()
                .filter_map(|b| b.parse::<u64>().ok()),
        );
    }
    found.into_iter().collect()
}

/// The read of the blockers' states.
pub fn blockers_query(blockers: &[u64]) -> String {
    let mut q = String::from("query($o: String!, $r: String!) { repository(owner: $o, name: $r) {");
    for b in blockers {
        q.push_str(&format!(
            " b{b}: issueOrPullRequest(number: {b}) {{ ... on Issue {{ number state }} ... on PullRequest {{ number state }} }}"
        ));
    }
    q.push_str(" } }");
    q
}

/// Each blocker's state, by its number as text.
pub fn states(answer: &Value) -> Result<HashMap<String, String>, String> {
    let repo = answer["data"]["repository"]
        .as_object()
        .ok_or("the answer has no repository")?;
    Ok(repo
        .values()
        .filter(|v| !v.is_null())
        .map(|v| (text(&v["number"]), text(&v["state"])))
        .collect())
}

/// One part's line: where it is, what it waits for, and its title.
pub fn part_line(info: &Value, part: &str, states: &HashMap<String, String>) -> String {
    let i = &info["data"]["repository"][format!("p{part}")];
    if i.is_null() {
        return format!("#{part} not found");
    }
    let l = labels(i);
    let has = |name: &str| l.iter().any(|x| x == name);
    let blockers = if has("tehas:blocked") {
        marker(&i["comments"])
    } else {
        Vec::new()
    };
    let open: Vec<&String> = blockers
        .iter()
        .filter(|b| {
            let s = states.get(*b).map_or("OPEN", String::as_str);
            !s.contains("CLOSED") && !s.contains("MERGED")
        })
        .collect();
    let closing = i["closedByPullRequestsReferences"]["nodes"]
        .as_array()
        .and_then(|n| n.first());
    let closed = i["state"] == "CLOSED";
    let place = if closed {
        "done".to_owned()
    } else if let Some(pr) = closing {
        format!("review #{}", text(&pr["number"]))
    } else if has("tehas:running") {
        "running".into()
    } else if has("needs-human-attention") {
        "parked".into()
    } else if !has("tehas:ready") {
        "not queued".into()
    } else if !open.is_empty() {
        let named: Vec<String> = open
            .iter()
            .map(|b| {
                let s = states.get(*b).map_or("open", String::as_str);
                format!("#{b} ({})", s.to_ascii_lowercase())
            })
            .collect();
        format!("waits {}", named.join(", "))
    } else {
        "can start".into()
    };
    let next = if has("tehas:next") && !closed {
        " [next]"
    } else {
        ""
    };
    let title = match &i["title"] {
        Value::String(t) => t.chars().take(60).collect(),
        other => text(other),
    };
    format!("#{part} {place}{next}  {title}")
}

/// The chain's last line: the parts that run or can start. The list ends
/// with a blank, as the adapter has always printed it.
pub fn head_line(lines: &[String]) -> String {
    let head: String = lines
        .iter()
        .filter(|l| {
            let mut w = l.splitn(2, ' ');
            let first = w.next().unwrap_or("");
            let rest = w.next().unwrap_or("");
            first.len() > 1
                && first.starts_with('#')
                && first[1..].bytes().all(|b| b.is_ascii_digit())
                && (rest.starts_with("running") || rest.starts_with("can start"))
        })
        .map(|l| format!("{} ", l.split(' ').next().unwrap_or("")))
        .collect();
    if head.is_empty() {
        "head: none: every open part waits, is parked or is not queued".into()
    } else {
        format!("head: {head}")
    }
}

/// What follow keeps of the factory's log lines: the lines a person would
/// act on, each once, and again only when it changes; errors always, since
/// one that repeats on consecutive polls is the signal.
#[derive(Default)]
pub struct Follow {
    seen: HashSet<String>,
}

impl Follow {
    /// The line to print, if any.
    pub fn take(&mut self, line: &str) -> Option<String> {
        if line.is_empty() || line.contains("lane keeps") || line.starts_with("==>") {
            return None;
        }
        let wanted = [
            "start #",
            "done #",
            "park",
            "conflict",
            "refresh of",
            "ERROR",
            "WARN",
            "failed",
        ];
        if !wanted.iter().any(|w| line.contains(w)) {
            return None;
        }
        if !line.contains("ERROR") && !line.contains("failed") {
            let rest = line.split_once(' ').map_or(line, |(_, r)| r);
            if !self.seen.insert(rest.to_owned()) {
                return None;
            }
        }
        Some(line.to_owned())
    }
}

/// The time a printed line carries, which follow keeps as its mark.
pub fn line_time(line: &str) -> Option<&str> {
    let b = line.as_bytes();
    let dated =
        b.len() >= 5 && &b[..2] == b"20" && b[2..4].iter().all(u8::is_ascii_digit) && b[4] == b'-';
    dated.then(|| line.split(' ').next().unwrap_or(line))
}

/// The mark as a time to replay from: the first 32 bytes, only what a time
/// is written with, so nothing else reaches the factory's shell.
pub fn mark_time(raw: &[u8]) -> String {
    raw.iter()
        .take(32)
        .map(|&b| b as char)
        .filter(|c| c.is_ascii_digit() || matches!(c, 'T' | 'Z' | ':' | '-'))
        .collect()
}

/// The agent images the host still has, `<ISO time> <tag>`, from `docker
/// images --format "{{.Tag}} {{.CreatedAt}}"`.
pub fn image_eras(images: &str) -> Vec<String> {
    images
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let tag = *w.first()?;
            let b = tag.as_bytes();
            let ok = b.len() == 11
                && b[..6].iter().all(u8::is_ascii_digit)
                && b[6] == b'-'
                && b[7..].iter().all(u8::is_ascii_digit);
            ok.then(|| {
                format!(
                    "{}T{}Z {tag}",
                    w.get(1).copied().unwrap_or(""),
                    w.get(2).copied().unwrap_or("")
                )
            })
        })
        .collect()
}

/// jq's order of values, for grouping.
fn jq_order(a: &Value, b: &Value) -> std::cmp::Ordering {
    fn rank(v: &Value) -> u8 {
        match v {
            Value::Null => 0,
            Value::Bool(false) => 1,
            Value::Bool(true) => 2,
            Value::Number(_) => 3,
            Value::String(_) => 4,
            Value::Array(_) => 5,
            Value::Object(_) => 6,
        }
    }
    rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (Value::Number(x), Value::Number(y)) => x
            .as_f64()
            .partial_cmp(&y.as_f64())
            .unwrap_or(std::cmp::Ordering::Equal),
        (Value::String(x), Value::String(y)) => x.cmp(y),
        _ => a.to_string().cmp(&b.to_string()),
    })
}

/// Run outcomes grouped by the agent image in use when each run started:
/// the runs, those with a pull request, the median minutes and the caps.
/// `eras` are `<ISO time> <tag>` lines in order. An interrupted run, or one
/// the factory refused for a setting, is left out of the counts.
pub fn eras_report(work: &[Value], eras: &[String]) -> Result<Vec<String>, String> {
    let bounds: Vec<(i64, &str)> = eras
        .iter()
        .filter_map(|l| {
            let (t, name) = l.split_once(' ')?;
            Some((epoch(t)?, name))
        })
        .collect();
    let mut groups: Vec<(String, Vec<(&Value, i64)>)> = Vec::new();
    for c in work {
        let time = |k: &str| {
            c[k].as_str()
                .and_then(epoch)
                .ok_or_else(|| format!("a run's {k} time does not read: {}", text(&c[k])))
        };
        let (started, ended) = (time("started")?, time("ended")?);
        let era = bounds
            .iter()
            .rfind(|(t, _)| *t <= started)
            .map_or("before the first known image", |(_, n)| n)
            .to_owned();
        let mins = ((ended - started) as f64 / 60.0).floor() as i64;
        match groups.iter_mut().find(|(e, _)| *e == era) {
            Some((_, g)) => g.push((c, mins)),
            None => groups.push((era, vec![(c, mins)])),
        }
    }
    groups.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (era, runs) in groups {
        let r: Vec<&(&Value, i64)> = runs
            .iter()
            .filter(|(c, _)| c["status"] != 78 && c["outcome"] != "interrupted")
            .collect();
        let prs = r.iter().filter(|(c, _)| truthy(&c["pr"])).count();
        let mut mins: Vec<i64> = r.iter().map(|(_, m)| *m).collect();
        mins.sort_unstable();
        let median = mins
            .get(mins.len() / 2)
            .map_or_else(|| "-".to_owned(), i64::to_string);
        let mut caps: Vec<Value> = r
            .iter()
            .map(|(c, _)| or(&c["cap"], &Value::from("-")).clone())
            .collect();
        caps.sort_by(jq_order);
        let mut counted: Vec<(Value, usize)> = Vec::new();
        for cap in caps {
            match counted.last_mut() {
                Some((v, n)) if *v == cap => *n += 1,
                _ => counted.push((cap, 1)),
            }
        }
        let caps: Vec<String> = counted
            .iter()
            .map(|(v, n)| format!("{}={n}", text(v)))
            .collect();
        out.push(format!(
            "== {era}: {} runs, {prs} PRs, median {median} min",
            r.len()
        ));
        out.push(format!("   caps: {}", caps.join(" ")));
    }
    Ok(out)
}
