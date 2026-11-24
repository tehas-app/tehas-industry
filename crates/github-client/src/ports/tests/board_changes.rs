//! `open_changes` reads each change's files and closing blueprints in the
//! list's own pages (the review of slice 13): what thirty open changes
//! cost, a change whose page holds less of a part read apart alone, a
//! change past the files' bound cut from its page alone, and every answer
//! the same as the read apart of the same changes, which a page that
//! gives no parts makes.

use tehas_ports::{
    Board, Bound, ChangeAsk, ChangeFilter, ChangeItem, ChangeNo, Outcome, Site as _, Unread,
};

use super::super::board::{PARTS_PAGE, files_path, parts_fields};
use super::super::code_host::changes::{PAGE, pulls_ask};
use super::super::replay::Step;
use super::board::{bound, closing_q, parts_q, points_of, with, work};
use super::code_host_reads::{page, pr};
use super::issues::Issue;
use super::reads::{Played, Q, Read, every_failure, ok, played};

/// An open change of the fixture: its number, the issues it closes (by
/// number and repository) with how many GitHub counts, and how many of
/// its files and closing issues its page holds and counts.
#[derive(Clone)]
struct Open {
    no: u64,
    closes: Vec<(u64, &'static str)>,
    files_count: Option<u64>,
    closing_held: usize,
    closing_count: Option<u64>,
}

impl Open {
    /// A change closing `closes`, its page holding the whole of each part.
    fn new(no: u64, closes: &[(u64, &'static str)]) -> Open {
        Open {
            no,
            closes: closes.to_vec(),
            files_count: Some(2),
            closing_held: closes.len(),
            closing_count: Some(closes.len() as u64),
        }
    }

    /// Its pull request as the list's page gives it, the parts asked
    /// beside it when `parts`.
    fn node(&self, parts: bool) -> String {
        let base = pr(self.no, "OPEN", &[], "null");
        let at = base
            .rfind(r#""closingIssuesReferences":"#)
            .expect("the closing issues are the node's last member");
        let closes: Vec<String> = self
            .closes
            .iter()
            .map(|(n, repo)| {
                let id = if *repo == "acme/web" { 4242 } else { 999 };
                format!(
                    r#"{{"number":{n},"repository":{{"databaseId":{id},"nameWithOwner":"{repo}"}}}}"#
                )
            })
            .collect();
        let node = format!(
            r#"{}"closingIssuesReferences":{{"totalCount":{},"nodes":[{}]}}}}"#,
            &base[..at],
            closes.len(),
            closes.join(",")
        );
        if !parts {
            return node;
        }
        let count = |c: Option<u64>| c.map_or("null".to_owned(), |c| c.to_string());
        let files: Vec<String> = self
            .files()
            .iter()
            .map(|(path, added, deleted)| {
                format!(r#"{{"path":"{path}","additions":{added},"deletions":{deleted}}}"#)
            })
            .collect();
        let closing: Vec<String> = self
            .closes
            .iter()
            .take(self.closing_held)
            .map(|(n, repo)| blueprint(*n, repo))
            .collect();
        with(
            &node,
            &format!(
                r#""files":{{"totalCount":{},"nodes":[{}]}},"closing":{{"totalCount":{},"nodes":[{}]}}"#,
                count(self.files_count),
                files.join(","),
                count(self.closing_count),
                closing.join(",")
            ),
        )
    }

    /// Its two files: path, lines added and deleted.
    fn files(&self) -> Vec<(String, u64, u64)> {
        vec![
            (format!("src/c{}.rs", self.no), self.no, 1),
            ("README.md".to_owned(), 1, 0),
        ]
    }

    /// Its files as one REST page gives them.
    fn files_step(&self) -> Step {
        let files: Vec<String> = self
            .files()
            .iter()
            .map(|(path, added, deleted)| {
                format!(r#"{{"filename":"{path}","additions":{added},"deletions":{deleted}}}"#)
            })
            .collect();
        Q::Get(files_path(
            "acme",
            "web",
            ChangeNo::new(self.no).expect("a change number"),
            1,
        ))
        .step(ok(&format!("[{}]", files.join(","))))
    }

    /// The blueprints of this project it closes, read apart; None when it
    /// closes none here, which asks nothing.
    fn closing_step(&self) -> Option<Step> {
        let here: Vec<u64> = self
            .closes
            .iter()
            .filter(|(_, repo)| *repo == "acme/web")
            .map(|(n, _)| *n)
            .collect();
        if here.is_empty() {
            return None;
        }
        let found: Vec<String> = here
            .iter()
            .enumerate()
            .map(|(i, n)| format!(r#""k{i}":{}"#, blueprint(*n, "acme/web")))
            .collect();
        Some(closing_q(&here).step(ok(&format!(
            r#"{{"data":{{"repository":{{{}}}}}}}"#,
            found.join(",")
        ))))
    }
}

/// Issue `n` of `repo` as GitHub answers it.
fn blueprint(n: u64, repo: &str) -> String {
    let mut issue = Issue::new(n);
    issue.repo = repo.to_owned();
    issue.json()
}

/// The list's pages of `changes` for `ask`, `PARTS_PAGE` a page, each
/// change with its parts when `parts`.
fn pages(ask: &ChangeAsk, changes: &[Open], parts: bool) -> Vec<Step> {
    let total = changes.len() as u64;
    let chunks: Vec<&[Open]> = changes.chunks(PARTS_PAGE).collect();
    let last = chunks.len() - 1;
    chunks
        .iter()
        .enumerate()
        .map(|(i, chunk)| {
            let after = (i > 0).then(|| format!("c{i}"));
            let next = (i < last).then(|| format!("c{}", i + 1));
            let nodes: Vec<String> = chunk.iter().map(|c| c.node(parts)).collect();
            parts_q(ask, after.as_deref()).step(ok(&page(total, next.as_deref(), &nodes, None)))
        })
        .collect()
}

/// The read apart of `changes`: pages that give no parts, then each
/// change's files and closing blueprints asked apart, in turn.
fn apart(ask: &ChangeAsk, changes: &[Open]) -> Vec<Step> {
    let mut steps = pages(ask, changes, false);
    for c in changes {
        if ask.files.is_some() {
            steps.push(c.files_step());
        }
        if ask.closing {
            steps.extend(c.closing_step());
        }
    }
    steps
}

/// Every request `p` sent, of every pool.
fn requests(p: &Played) -> u32 {
    p.site.meter().iter().map(|r| r.calls).sum()
}

/// `ask` of the board over `steps`, every step asked, and the requests
/// it sent.
fn read(ask: &ChangeAsk, steps: Vec<Step>) -> (Result<Vec<ChangeItem>, Outcome>, u32) {
    let p = played(steps);
    let got = work(&p)
        .open_changes(ask, bound(100))
        .map(|w| w.items().to_vec());
    p.all_asked();
    (got, requests(&p))
}

/// The consumer's ask: files, closing blueprints and siblings.
fn whole_ask() -> ChangeAsk {
    ChangeAsk {
        filter: ChangeFilter::default(),
        files: Bound::new(100),
        closing: true,
        siblings: Some(bound(5)),
        activity: None,
    }
}

/// Thirty open changes, each closing its own blueprint, the last two
/// closing #129 together.
fn thirty() -> Vec<Open> {
    (1..=30)
        .map(|no| match no {
            30 => Open::new(no, &[(129, "acme/web"), (130, "acme/web")]),
            _ => Open::new(no, &[(100 + no, "acme/web")]),
        })
        .collect()
}

#[test]
fn thirty_open_changes_cost_at_most_four_requests_and_answer_as_read_apart() {
    let ask = whole_ask();
    let changes = thirty();
    let (in_list, cost) = read(&ask, pages(&ask, &changes, true));
    let (read_apart, apart_cost) = read(&ask, apart(&ask, &changes));
    let in_list = in_list.expect("the changes");
    assert!(cost <= 4, "{cost} requests");
    assert_eq!(cost, 2, "two pages of 25");
    assert_eq!(apart_cost, 62, "two pages, then 30 files and 30 closers");
    assert_eq!(Ok(in_list.clone()), read_apart);
    assert_eq!(in_list.len(), 30);
    let last = &in_list[29];
    assert_eq!(last.closing.len(), 2);
    assert_eq!(last.files.as_ref().unwrap().items().len(), 2);
    assert_eq!(last.siblings.len(), 1, "29 closes #129 too");
}

#[test]
fn a_change_its_page_holds_less_of_has_that_part_read_apart_alone() {
    let ask = whole_ask();
    let mut one = Open::new(1, &[(101, "acme/web")]);
    // A missing count never reads as the whole: the files are read by REST.
    one.files_count = None;
    let six: Vec<(u64, &'static str)> = (201..=206).map(|n| (n, "acme/web")).collect();
    let mut two = Open::new(2, &six);
    // Six closing issues, the page holding its five.
    two.closing_held = 5;
    // Another project's issue is left out, as the read apart leaves it.
    let three = Open::new(3, &[(4, "acme/tools"), (103, "acme/web")]);
    let changes = vec![one.clone(), two.clone(), three];
    let mut steps = pages(&ask, &changes, true);
    steps.push(one.files_step());
    steps.extend(two.closing_step());
    let (in_list, cost) = read(&ask, steps);
    let (read_apart, apart_cost) = read(&ask, apart(&ask, &changes));
    assert_eq!(cost, 3, "the page, one's files, two's closers");
    assert_eq!(apart_cost, 7);
    let in_list = in_list.expect("the changes");
    assert_eq!(Ok(in_list.clone()), read_apart);
    assert_eq!(in_list[1].closing.len(), 6);
    let closing: Vec<u64> = in_list[2].closing.iter().map(|(b, _)| b.no.get()).collect();
    assert_eq!(closing, [103]);
}

#[test]
fn a_change_past_the_files_bound_is_cut_from_its_page_alone() {
    let ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: Bound::new(1),
        closing: false,
        siblings: None,
        activity: None,
    };
    assert!(parts_fields(ask.files, false).contains("files(first: 2)"));
    assert!(parts_fields(Bound::new(500), false).contains("files(first: 100)"));
    let changes = vec![Open::new(1, &[])];
    let cut = Err(Outcome::Unread(Unread::Cut));
    assert_eq!(read(&ask, pages(&ask, &changes, true)), (cut.clone(), 1));
    assert_eq!(read(&ask, apart(&ask, &changes)).0, cut);
}

#[test]
fn every_failure_of_the_page_with_its_parts_is_its_outcome() {
    fn run(p: &Played) -> Result<(), Outcome> {
        work(p).open_changes(&whole_ask(), bound(100)).map(|_| ())
    }
    let ask = whole_ask();
    let changes = vec![Open::new(1, &[(101, "acme/web")])];
    let steps = vec![(
        parts_q(&ask, None),
        ok(&page(1, None, &[changes[0].node(true)], None)),
    )];
    every_failure(&Read {
        name: "open_changes with each change's parts in its page",
        steps,
        run,
        unlike: Vec::new(),
    });
}

#[test]
fn a_page_of_25_with_its_parts_costs_4_points_where_one_of_100_costs_14() {
    let ask = whole_ask();
    let parts = parts_fields(ask.files, ask.closing);
    let points = |size: usize| {
        let (query, _) = pulls_ask("acme", "web", &ask.filter, size, &parts).expect("a question");
        points_of(&query).1
    };
    assert_eq!(points(PARTS_PAGE), 4, "a page of 25");
    assert_eq!(
        points(PAGE),
        14,
        "a page of 100: the closers' labels by the page"
    );
}
