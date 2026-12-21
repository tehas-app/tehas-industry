//! Overlap: which running cycles, readied issues and open pull requests
//! change the files an issue names, so the millwright queues the issue
//! behind them instead of readying it into a conflict. It reads only GitHub,
//! through tehas's ports as the operator ([`line`], I4 slice 16); the rules
//! are pure functions here. The paths an issue names are read by the
//! queue's one rule, [`queue::paths`], which the workshop's queue holds by
//! too.

use std::num::NonZeroU32;
use std::sync::Arc;

pub use queue::{meets, paths, shared};
use tehas_ports::{
    Act, BlueprintNo, BoardAsk, Bound, ChangeAsk, ChangeFilter, Depth, Filter, Mark, PortName, Ref,
    Site, State,
};

use crate::pulls::open_on_cut;
use crate::site::{self, OPERATOR, Said};

/// The most running and readied issues together, and the most open pull
/// requests, [`line`] reads: past it the line is not read whole, so it is
/// not read at all.
pub const LINE_MAX: u32 = 200;

/// The most files of one open pull request [`line`] reads, GitHub's own
/// most for a pull request's list: one past it fails the read.
pub const FILES_MAX: u32 = 3000;

/// What GitHub says of the line, as [`overlap`] needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// The body of the issue that may be readied.
    pub body: String,
    /// Open issues labelled `tehas:running`.
    pub running: Vec<Running>,
    /// Open issues labelled `tehas:ready`: queued, and may start beside
    /// the issue once it is readied too.
    pub ready: Vec<Running>,
    /// Open pull requests.
    pub pulls: Vec<Change>,
}

/// An open issue ahead of the one checked, with its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub number: u64,
    pub body: String,
}

/// An open pull request, with what it changes and closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub number: u64,
    /// The changed files.
    pub files: Vec<String>,
    /// The issues it closes.
    pub closes: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Running,
    Ready,
    Pull,
}

/// A running cycle, a readied issue or an open pull request whose paths
/// meet the issue's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub number: u64,
    pub shared: Vec<String>,
}

impl Found {
    /// One line of `industry-millwright overlap`.
    pub fn line(&self) -> String {
        let kind = match self.kind {
            Kind::Running => "running",
            Kind::Ready => "ready",
            Kind::Pull => "pull",
        };
        format!("{kind} #{} {}", self.number, self.shared.join(" "))
    }
}

/// Each running cycle, readied issue and open pull request whose paths
/// meet those `issue`'s body names. An issue's paths are its body's and the
/// changed files of the open pull requests that close it; those pull
/// requests are not listed again. An issue both running and ready is listed
/// as running. The issue itself and the pull requests that close it are
/// left out: they are its own work, not the change ahead.
pub fn overlap(issue: u64, line: &Line) -> Vec<Found> {
    let ours = paths(&line.body);
    if ours.is_empty() {
        return Vec::new();
    }
    let is_running = |n: u64| line.running.iter().any(|r| r.number == n);
    let ahead: Vec<(Kind, &Running)> = line
        .running
        .iter()
        .map(|r| (Kind::Running, r))
        .chain(
            line.ready
                .iter()
                .filter(|r| !is_running(r.number))
                .map(|r| (Kind::Ready, r)),
        )
        .filter(|(_, r)| r.number != issue)
        .collect();
    let mut found = Vec::new();
    for (kind, r) in &ahead {
        let mut theirs = paths(&r.body);
        for p in line.pulls.iter().filter(|p| p.closes.contains(&r.number)) {
            theirs.extend(p.files.iter().cloned());
        }
        let shared = shared(&ours, &theirs);
        if !shared.is_empty() {
            found.push(Found {
                kind: *kind,
                number: r.number,
                shared,
            });
        }
    }
    for p in &line.pulls {
        let taken =
            p.closes.contains(&issue) || ahead.iter().any(|(_, r)| p.closes.contains(&r.number));
        if taken {
            continue;
        }
        let shared = shared(&ours, &p.files);
        if !shared.is_empty() {
            found.push(Found {
                kind: Kind::Pull,
                number: p.number,
                shared,
            });
        }
    }
    found
}

/// The exit code of `industry-millwright overlap` for the issue's `line`
/// and what [`overlap`] `found` in it: 0 no overlap, 1 an overlap, and 3
/// when the issue names no paths, since nothing was compared. A caller
/// that goes by the code alone must not take "nothing compared" for "no
/// overlap" (rule 2).
pub fn exit(line: &Line, found: &[Found]) -> u8 {
    if paths(&line.body).is_empty() {
        3
    } else if found.is_empty() {
        0
    } else {
        1
    }
}

fn bound(n: u32) -> Bound {
    Bound::from(NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN))
}

/// What [`overlap`] reads, as the operator: the issue's body
/// (`Blueprints::blueprint`), the open issues carrying `tehas:running` or
/// `tehas:ready` with their bodies (`Board::open_work`), and the open pull
/// requests with their files and what they close
/// (`Board::open_changes`). An issue that is not there is an error, as is
/// a line too long to read whole, an item of it that does not read, or a
/// pull request past [`FILES_MAX`] files. A cut of a busy project goes on
/// in smaller asks ([`open_on_cut`]) or answers a counting line.
pub async fn line(site: &Arc<dyn Site>, said: &Said, issue: u64) -> Result<Line, String> {
    let no = BlueprintNo::new(issue).ok_or_else(|| format!("#{issue} is no issue number"))?;
    let running = Mark::State(State::Running);
    let ready = Mark::Act(Act::Approve);
    let (r, y) = (running.clone(), ready.clone());
    let changes_ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: Some(bound(FILES_MAX)),
        closing: false,
        siblings: None,
        activity: None,
    };
    let (body, work, changes) = site::pass(site, said, move |h| {
        let mut reports = Vec::new();
        let got = (|| {
            let mut b = h.blueprints(&OPERATOR)?;
            let body = b.blueprint(no, Depth::Cut { notes: 0 }).map(|b| b.body);
            reports.extend(site::taken(PortName::Blueprints, &mut *b));
            let body = body?;
            let mut board = h.board(&OPERATOR)?;
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.filter = Filter {
                carrying_any: vec![r, y],
                ..Filter::default()
            };
            let work = board.open_work(&ask, bound(LINE_MAX));
            let (changes, code_reports) = open_on_cut(
                board.as_mut(),
                h,
                changes_ask,
                bound(LINE_MAX),
                ("the open pull requests", "called free of overlap"),
            );
            reports.extend(code_reports);
            reports.extend(site::taken(PortName::Board, &mut *board));
            let work = work?;
            Ok((body, work, changes))
        })();
        (got, reports)
    })
    .await
    .map_err(|o| site::failed(&format!("#{issue}"), &o))?;
    let changes = changes?;
    let (mut running_list, mut ready_list) = (Vec::new(), Vec::new());
    for (key, item) in work.items.into_items() {
        let item = item.map_err(|o| site::failed(&format!("issue {key:?}"), &o))?;
        let Some(n) = item.ticket.digest.key.same_item() else {
            continue;
        };
        let body = item
            .blueprints
            .iter()
            .find(|b| b.no == n)
            .map_or_else(|| item.ticket.text.clone(), |b| b.body.clone());
        let r = Running {
            number: n.get(),
            body,
        };
        let marks = &item.ticket.digest.marks;
        if marks.contains(&ready) {
            ready_list.push(r.clone());
        }
        if marks.contains(&running) {
            running_list.push(r);
        }
    }
    let pulls = changes
        .into_iter()
        .map(|c| Change {
            number: c.change.no.get(),
            files: c
                .files
                .map(|f| {
                    f.into_items()
                        .into_iter()
                        .map(|f| f.path.as_str().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            closes: c
                .change
                .closes
                .iter()
                .filter_map(|r| match r {
                    Ref::Here(n) => Some(n.get()),
                    _ => None,
                })
                .collect(),
        })
        .collect();
    Ok(Line {
        body,
        running: running_list,
        ready: ready_list,
        pulls,
    })
}
