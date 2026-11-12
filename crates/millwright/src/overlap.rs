//! Overlap: which running cycles, readied issues and open pull requests
//! change the files an issue names, so the millwright queues the issue
//! behind them instead of readying it into a conflict. It reads only GitHub;
//! the rules are pure functions here. The paths an issue names are read by
//! the queue's one rule, [`queue::paths`], which the workshop's queue holds
//! by too.

pub use queue::paths::{meets, path, paths, shared};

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
    pub pulls: Vec<Pull>,
}

/// An open issue ahead of the one checked, with its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub number: u64,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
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
