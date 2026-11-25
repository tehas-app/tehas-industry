//! `open_changes` reads each change's files and closing blueprints in the
//! list's own pages (the review of slice 13): what thirty open changes
//! cost, each way a page holds less of a part read apart for that change
//! alone and never as none, a change past the files' bound cut from its
//! page alone, the cut at the bound and at the same thousand changes as
//! the light list, a failed page read again light, and every answer the
//! same as the read apart of the same changes, which a page that gives no
//! parts makes.

use tehas_ports::{
    Author, Board, Bound, ChangeAsk, ChangeFilter, ChangeItem, ChangeNo, Outcome, Site as _, Unread,
};

use super::super::board::{HEAD_QUESTION, PARTS_PAGE, files_path, parts_fields};
use super::super::code_host::changes::{PAGE, PAGES_MAX, numbers_query, numbers_vars, pulls_ask};
use super::super::issue_reads::body;
use super::super::replay::{Heard, Step};
use super::super::wire::Fault;
use super::board::{bound, closing_q, parts_q, points_of, with, work};
use super::code_host_reads::{changes_q, page, pr, who};
use super::issues::{Issue, vars};
use super::reads::{Played, Q, Read, answer, every_failure, ok, played};

/// The viewer the fixture signs in as, by GitHub's id.
const ME: u64 = 101;

/// An open change of the fixture: its number, author and the issues it
/// closes (by number and repository), and how much of its files and
/// closing issues its page holds and counts.
#[derive(Clone)]
struct Open {
    no: u64,
    author: String,
    closes: Vec<(u64, &'static str)>,
    files: usize,
    files_held: usize,
    files_count: Option<u64>,
    null_file: bool,
    closing_held: usize,
    closing_count: Option<u64>,
    null_closer: bool,
    page_closes: Option<Vec<(u64, &'static str)>>,
}

impl Open {
    /// A change closing `closes`, two files, its page holding the whole
    /// of each part.
    fn new(no: u64, closes: &[(u64, &'static str)]) -> Open {
        Open {
            no,
            author: "null".to_owned(),
            closes: closes.to_vec(),
            files: 2,
            files_held: 2,
            files_count: Some(2),
            null_file: false,
            closing_held: closes.len(),
            closing_count: Some(closes.len() as u64),
            null_closer: false,
            page_closes: None,
        }
    }

    /// Its pull request as the list's page gives it, the parts asked
    /// beside it when `parts`.
    fn node(&self, parts: bool) -> String {
        let base = pr(self.no, "OPEN", &[], &self.author);
        let at = base
            .rfind(r#""closingIssuesReferences":"#)
            .expect("the closing issues are the node's last member");
        let closes: Vec<String> = self
            .closes
            .iter()
            .map(|(n, repo)| {
                format!(
                    r#"{{"number":{n},"repository":{{"databaseId":{},"nameWithOwner":"{repo}"}}}}"#,
                    repo_id(repo)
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
        let mut files: Vec<String> = self
            .files()
            .iter()
            .take(self.files_held)
            .map(|(path, added, deleted)| {
                format!(r#"{{"path":"{path}","additions":{added},"deletions":{deleted}}}"#)
            })
            .collect();
        if self.null_file {
            files.push("null".to_owned());
        }
        let mut closing: Vec<String> = self
            .page_closes
            .as_ref()
            .unwrap_or(&self.closes)
            .iter()
            .take(self.closing_held)
            .map(|(n, repo)| blueprint(*n, repo))
            .collect();
        if self.null_closer {
            closing.push("null".to_owned());
        }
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

    /// Its files: path, lines added and deleted.
    fn files(&self) -> Vec<(String, u64, u64)> {
        (0..self.files)
            .map(|i| match i {
                0 => (format!("src/c{}.rs", self.no), self.no, 1),
                1 => ("README.md".to_owned(), 1, 0),
                i => (format!("src/f{i}.rs"), 1, 0),
            })
            .collect()
    }

    /// Its files as REST page `n` gives them, a hundred a page.
    fn files_page(&self, n: usize) -> Step {
        let files: Vec<String> = self
            .files()
            .iter()
            .skip((n - 1) * 100)
            .take(100)
            .map(|(path, added, deleted)| {
                format!(r#"{{"filename":"{path}","additions":{added},"deletions":{deleted}}}"#)
            })
            .collect();
        Q::Get(files_path(
            "acme",
            "web",
            ChangeNo::new(self.no).expect("a change number"),
            u32::try_from(n).expect("a page number"),
        ))
        .step(ok(&format!("[{}]", files.join(","))))
    }

    /// Its files read apart: one REST page.
    fn files_step(&self) -> Step {
        self.files_page(1)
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

/// The fixture repository's GitHub id.
fn repo_id(repo: &str) -> u64 {
    if repo == "acme/web" { 4242 } else { 999 }
}

/// Issue `n` of `repo` as GitHub answers it, its repository's id with it.
fn blueprint(n: u64, repo: &str) -> String {
    let mut issue = Issue::new(n);
    issue.repo = repo.to_owned();
    issue.json().replacen(
        &format!(r#""repository":{{"nameWithOwner":"{repo}"}}"#),
        &format!(
            r#""repository":{{"databaseId":{},"nameWithOwner":"{repo}"}}"#,
            repo_id(repo)
        ),
        1,
    )
}

/// The list's pages of `listed` for `ask`, `PARTS_PAGE` a page, each
/// change with its parts when `parts`; then, for siblings of a filter
/// that is not every open change, the light list of every open change.
fn listing(ask: &ChangeAsk, listed: &[Open], parts: bool) -> Vec<Step> {
    let total = listed.len() as u64;
    let viewer = matches!(ask.filter.author, Some(Author::Me)).then_some(ME);
    let chunks: Vec<&[Open]> = listed.chunks(PARTS_PAGE).collect();
    let last = chunks.len() - 1;
    let mut steps: Vec<Step> = chunks
        .iter()
        .enumerate()
        .map(|(i, chunk)| {
            let after = (i > 0).then(|| format!("c{i}"));
            let next = (i < last).then(|| format!("c{}", i + 1));
            let nodes: Vec<String> = chunk.iter().map(|c| c.node(parts)).collect();
            parts_q(ask, after.as_deref()).step(ok(&page(total, next.as_deref(), &nodes, viewer)))
        })
        .collect();
    steps.extend(open_list(ask, listed));
    steps
}

/// The light list of every open change that siblings of a filter other
/// than every open change read.
fn open_list(ask: &ChangeAsk, listed: &[Open]) -> Option<Step> {
    if ask.siblings.is_none() || ask.filter == ChangeFilter::default() {
        return None;
    }
    let nodes: Vec<String> = listed.iter().map(|c| c.node(false)).collect();
    Some(changes_q(&ChangeFilter::default(), None).step(ok(&page(
        listed.len() as u64,
        None,
        &nodes,
        None,
    ))))
}

/// Each of `taken`'s parts asked apart, in turn.
fn each_apart(ask: &ChangeAsk, taken: &[Open]) -> Vec<Step> {
    let mut steps = Vec::new();
    for c in taken {
        if ask.files.is_some() {
            steps.push(c.files_step());
        }
        if ask.closing {
            steps.extend(c.closing_step());
        }
    }
    steps
}

/// The read apart of `listed`, of which the filter takes `taken`: pages
/// that give no parts, then each change's parts asked apart.
fn apart_of(ask: &ChangeAsk, listed: &[Open], taken: &[Open]) -> Vec<Step> {
    let mut steps = listing(ask, listed, false);
    steps.extend(each_apart(ask, taken));
    steps
}

/// `apart_of` where the filter takes every change listed.
fn apart(ask: &ChangeAsk, changes: &[Open]) -> Vec<Step> {
    apart_of(ask, changes, changes)
}

/// Every request `p` sent, of every pool.
fn requests(p: &Played) -> u32 {
    p.site.meter().iter().map(|r| r.calls).sum()
}

type Answer = (Result<Vec<ChangeItem>, Outcome>, u32);

/// `ask` of the board within `within` over `steps`, every step asked, and
/// the requests it sent.
fn read_within(ask: &ChangeAsk, steps: Vec<Step>, within: Bound) -> Answer {
    let p = played(steps);
    let got = work(&p)
        .open_changes(ask, within)
        .map(|w| w.items().to_vec());
    p.all_asked();
    (got, requests(&p))
}

/// `read_within` a bound of a hundred.
fn read(ask: &ChangeAsk, steps: Vec<Step>) -> Answer {
    read_within(ask, steps, bound(100))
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
    let (in_list, cost) = read(&ask, listing(&ask, &changes, true));
    let (read_apart, apart_cost) = read(&ask, apart(&ask, &changes));
    let in_list = in_list.expect("the changes");
    assert_eq!(cost, 2, "at most four: two pages of 25");
    assert_eq!(apart_cost, 62, "two pages, then 30 files and 30 closers");
    assert_eq!(Ok(in_list.clone()), read_apart);
    assert_eq!(in_list.len(), 30);
    let last = &in_list[29];
    assert_eq!(last.closing.len(), 2);
    assert_eq!(last.files.as_ref().unwrap().items().len(), 2);
    assert_eq!(last.siblings.len(), 1, "29 closes #129 too");
}

/// What a review round of industry's loop costs on the board (I4 slice
/// 13): its ask, files to 100 and what each closes with no siblings, over
/// 30 open changes each closing an issue of the project, is the list's two
/// pages of 25 with their parts. The loop's GraphQL read before slice 13
/// took 2 too; read apart, it would be 62.
#[test]
fn the_loops_open_changes_of_thirty_cost_two_requests() {
    let ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: Bound::new(100),
        closing: true,
        siblings: None,
        activity: None,
    };
    let changes = thirty();
    let (got, cost) = read(&ask, listing(&ask, &changes, true));
    let (_, apart_cost) = read(&ask, apart(&ask, &changes));
    let got = got.expect("the changes");
    assert_eq!(cost, 2, "two pages of 25, with their parts");
    assert_eq!(apart_cost, 62, "two pages, then 30 files and 30 closers");
    assert_eq!(got.len(), 30);
    assert!(
        got.iter()
            .all(|i| !i.closing.is_empty() && i.files.is_some())
    );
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
    // Another repository's issue is left out, as the read apart leaves it.
    let three = Open::new(3, &[(4, "acme/tools"), (103, "acme/web")]);
    let changes = vec![one.clone(), two.clone(), three];
    let mut steps = listing(&ask, &changes, true);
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

/// Which part of a change a page holds less of.
#[derive(Clone, Copy, Debug)]
enum Short {
    Files,
    Closing,
}

/// How a case shapes the fixture's change.
type Shape = fn(&mut Open);

#[test]
fn each_way_a_page_holds_less_of_a_part_reads_it_apart_never_as_none() {
    let ask = whole_ask();
    let cases: Vec<(&str, Short, Shape)> = vec![
        ("a files count past its one node", Short::Files, |c| {
            c.files_held = 1;
        }),
        ("no files count", Short::Files, |c| c.files_count = None),
        ("a null file", Short::Files, |c| {
            c.null_file = true;
            c.files_count = Some(3);
        }),
        ("a null closer", Short::Closing, |c| {
            c.null_closer = true;
            c.closing_count = Some(2);
        }),
        ("no closing count", Short::Closing, |c| {
            c.closing_count = None;
        }),
        ("closers the digest does not name", Short::Closing, |c| {
            c.page_closes = Some(vec![(999, "acme/web")]);
        }),
        (
            "a closer of this repository counted elsewhere",
            Short::Closing,
            |c| {
                c.page_closes = Some(vec![(101, "acme/tools")]);
            },
        ),
    ];
    for (name, short, shape) in cases {
        let mut one = Open::new(1, &[(101, "acme/web")]);
        shape(&mut one);
        let changes = vec![one.clone()];
        let mut steps = listing(&ask, &changes, true);
        match short {
            Short::Files => steps.push(one.files_step()),
            Short::Closing => steps.extend(one.closing_step()),
        }
        let (in_list, cost) = read(&ask, steps);
        let (read_apart, _) = read(&ask, apart(&ask, &changes));
        assert_eq!(cost, 2, "{name}: the page and the {short:?} read apart");
        let in_list = in_list.unwrap_or_else(|o| panic!("{name}: {o:?}"));
        assert_eq!(Ok(in_list.clone()), read_apart, "{name}");
        assert_eq!(in_list[0].closing.len(), 1, "{name}: never none");
        assert_eq!(
            in_list[0].files.as_ref().unwrap().items().len(),
            2,
            "{name}: never none"
        );
    }
}

#[test]
fn a_filter_of_numbers_reads_every_part_apart() {
    let mut ask = whole_ask();
    ask.filter.numbers = vec![ChangeNo::new(1).unwrap()];
    ask.siblings = None;
    let one = Open::new(1, &[(101, "acme/web")]);
    let numbers = Q::Ask(body(
        &numbers_query(1, false),
        &numbers_vars("acme", "web", &[ChangeNo::new(1).unwrap()]),
    ))
    .step(ok(&format!(
        r#"{{"data":{{"repository":{{"databaseId":4242,"k0":{}}}}}}}"#,
        one.node(false)
    )));
    let mut steps = vec![numbers];
    steps.extend(each_apart(&ask, std::slice::from_ref(&one)));
    let (got, cost) = read(&ask, steps);
    let got = got.expect("the change");
    assert_eq!(cost, 3, "the numbers, then its files and closers apart");
    assert_eq!(got[0].files.as_ref().unwrap().items().len(), 2);
    assert_eq!(got[0].closing.len(), 1);
}

#[test]
fn my_changes_with_siblings_read_the_light_open_list_beside_their_pages() {
    let mut ask = whole_ask();
    ask.filter.author = Some(Author::Me);
    let mut mine = Open::new(1, &[(101, "acme/web")]);
    mine.author = who("User", "Octo-Person", ME);
    let mut theirs = Open::new(2, &[(101, "acme/web")]);
    theirs.author = who("User", "Someone", 202);
    let listed = vec![mine.clone(), theirs];
    let (in_list, cost) = read(&ask, listing(&ask, &listed, true));
    let (read_apart, apart_cost) = read(&ask, apart_of(&ask, &listed, &[mine]));
    assert_eq!(cost, 2, "my page with its parts, and the open list");
    assert_eq!(apart_cost, 4);
    let in_list = in_list.expect("my changes");
    assert_eq!(Ok(in_list.clone()), read_apart);
    assert_eq!(in_list.len(), 1, "only mine");
    let siblings: Vec<u64> = in_list[0].siblings.iter().map(|c| c.no.get()).collect();
    assert_eq!(siblings, [2]);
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
    let changes = vec![Open::new(1, &[])];
    let cut = Err(Outcome::Unread(Unread::Cut));
    assert_eq!(read(&ask, listing(&ask, &changes, true)), (cut.clone(), 1));
    assert_eq!(read(&ask, apart(&ask, &changes)).0, cut);
}

#[test]
fn past_the_bound_the_pages_with_parts_are_cut_as_the_light_list_is() {
    let ask = whole_ask();
    let changes: Vec<Open> = (1..=3).map(|no| Open::new(no, &[])).collect();
    let cut = Err(Outcome::Unread(Unread::Cut));
    assert_eq!(
        read_within(&ask, listing(&ask, &changes, true), bound(2)),
        (cut.clone(), 1)
    );
    let light = ChangeAsk {
        files: None,
        closing: false,
        siblings: None,
        ..whole_ask()
    };
    let nodes: Vec<String> = changes.iter().map(|c| c.node(false)).collect();
    let steps =
        vec![changes_q(&ChangeFilter::default(), None).step(ok(&page(3, None, &nodes, None)))];
    assert_eq!(read_within(&light, steps, bound(2)), (cut, 1));
}

/// `pages` pages of `size` open changes each, every one saying more come,
/// as `q` asks them.
fn endless(size: usize, pages: usize, q: impl Fn(Option<&str>) -> Q) -> Vec<Step> {
    (0..pages)
        .map(|i| {
            let after = (i > 0).then(|| format!("c{i}"));
            let nodes: Vec<String> = (1..=size)
                .map(|k| Open::new((i * size + k) as u64, &[]).node(false))
                .collect();
            let next = format!("c{}", i + 1);
            q(after.as_deref()).step(ok(&page(5000, Some(&next), &nodes, None)))
        })
        .collect()
}

#[test]
fn the_pages_with_parts_stop_at_the_same_thousand_changes_as_the_light_list() {
    let ask = whole_ask();
    let heavy = (PAGES_MAX as usize * PAGE) / PARTS_PAGE;
    assert_eq!(heavy * PARTS_PAGE, 1000);
    let steps = endless(PARTS_PAGE, heavy, |after| parts_q(&ask, after));
    let cut = Err(Outcome::Unread(Unread::Cut));
    assert_eq!(
        read_within(&ask, steps, bound(5000)),
        (cut.clone(), heavy as u32)
    );
    let light = ChangeAsk {
        files: None,
        closing: false,
        siblings: None,
        ..whole_ask()
    };
    let steps = endless(PAGE, PAGES_MAX as usize, |after| {
        changes_q(&ChangeFilter::default(), after)
    });
    assert_eq!(read_within(&light, steps, bound(5000)), (cut, PAGES_MAX));
}

#[test]
fn a_page_with_parts_that_fails_passing_is_read_again_light_and_nothing_kept() {
    let ask = whole_ask();
    let changes = vec![Open::new(1, &[(101, "acme/web")]), Open::new(2, &[])];
    let (want, _) = read(&ask, apart(&ask, &changes));
    let want = want.expect("the read apart");
    let null_files = {
        let node = changes[0].node(true).replacen(
            r#""files":{"totalCount":2"#,
            r#""files":null,"was":{"totalCount":2"#,
            1,
        );
        let body = page(2, None, &[node, changes[1].node(true)], None);
        format!(
            r#"{},"errors":[{{"path":["repository","pullRequests","nodes",0,"files"],"message":"Something went wrong while executing your query."}}]}}"#,
            &body[..body.len() - 1]
        )
    };
    let failures: Vec<(&str, Heard)> = vec![
        ("502", answer(502, "<html>bad gateway</html>")),
        ("late", Heard::Fault(Fault::Late)),
        (
            "resource limits",
            ok(
                r#"{"data":null,"errors":[{"type":"RESOURCE_LIMITS_EXCEEDED","message":"Resource limits for this query exceeded."}]}"#,
            ),
        ),
        ("files null with its error", ok(&null_files)),
        ("malformed", ok(r#"{"half an answer":"#)),
    ];
    for (name, failure) in failures {
        let mut steps = vec![parts_q(&ask, None).step(failure)];
        let nodes: Vec<String> = changes.iter().map(|c| c.node(false)).collect();
        steps
            .push(changes_q(&ChangeFilter::default(), None).step(ok(&page(2, None, &nodes, None))));
        steps.extend(each_apart(&ask, &changes));
        // The next read asks the pages with parts again: nothing was kept.
        steps.extend(listing(&ask, &changes, true));
        let p = played(steps);
        let mut w = work(&p);
        let got = w.open_changes(&ask, bound(100)).map(|w| w.items().to_vec());
        assert_eq!(got.as_ref(), Ok(&want), "{name}");
        let light = requests(&p);
        assert_eq!(light, 5, "{name}: the failed page, the light list, 3 parts");
        let again = w.open_changes(&ask, bound(100)).map(|w| w.items().to_vec());
        assert_eq!(again, Ok(want.clone()), "{name}: read again");
        assert_eq!(requests(&p), light + 1, "{name}: nothing kept");
        p.all_asked();
    }
}

#[test]
fn every_failure_of_the_page_with_its_parts_is_its_outcome() {
    fn run(p: &Played) -> Result<(), Outcome> {
        work(p).open_changes(&whole_ask(), bound(100)).map(|_| ())
    }
    let ask = whole_ask();
    let changes = [Open::new(1, &[(101, "acme/web")])];
    let steps = vec![(
        parts_q(&ask, None),
        ok(&page(1, None, &[changes[0].node(true)], None)),
    )];
    every_failure(&Read {
        name: "open_changes with each change's parts in its page",
        steps,
        run,
        // Read again light, as the test above shows.
        unlike: vec![(0, "502"), (0, "late"), (0, "malformed")],
    });
}

// ----- slice 9's fixtures, with their parts and without -----

/// The answer of `ask` over `with_parts` and over `without`, which must be
/// the same.
fn alike(name: &str, ask: &ChangeAsk, with_parts: Vec<Step>, without: Vec<Step>) {
    let (a, _) = read(ask, with_parts);
    let (b, _) = read(ask, without);
    assert_eq!(a, b, "{name}");
}

#[test]
fn every_open_changes_fixture_answers_alike_with_its_parts_and_without() {
    let closing_ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: true,
        siblings: Some(bound(5)),
        activity: None,
    };
    // open_changes_give_what_each_closes_by_one_question_of_several: #1
    // closes #7.
    let seven = Open::new(1, &[(7, "acme/web")]);
    let one = std::slice::from_ref(&seven);
    alike(
        "what each closes",
        &closing_ask,
        listing(&closing_ask, one, true),
        apart(&closing_ask, one),
    );
    // a_closed_blueprint_not_found_is_left_out_and_any_other_error_fails:
    // GitHub never puts a closer it cannot find in the page, so the page
    // holds less and #7 is asked apart, each answer alike.
    let mut short = seven.clone();
    short.null_closer = true;
    short.closing_count = Some(2);
    for (name, closing) in [
        (
            "not found",
            r#"{"data":{"repository":{"k0":null}},"errors":[{"type":"NOT_FOUND","path":["repository","k0"],"message":"gone"}]}"#,
        ),
        (
            "a null no error names",
            r#"{"data":{"repository":{"k0":null}}}"#,
        ),
        (
            "forbidden",
            r#"{"data":{"repository":{"k0":null}},"errors":[{"type":"FORBIDDEN","path":["repository","k0"],"message":"no"}]}"#,
        ),
    ] {
        let mut with_parts = listing(&closing_ask, std::slice::from_ref(&short), true);
        with_parts.push(closing_q(&[7]).step(ok(closing)));
        let mut without = listing(&closing_ask, one, false);
        without.push(closing_q(&[7]).step(ok(closing)));
        alike(name, &closing_ask, with_parts, without);
    }
    // The file tests of board_cache: two files of #1, read whole in the
    // page and by REST alike.
    let files_ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: Bound::new(100),
        closing: false,
        siblings: None,
        activity: None,
    };
    let two = Open::new(1, &[]);
    let one = std::slice::from_ref(&two);
    alike(
        "two files",
        &files_ask,
        listing(&files_ask, one, true),
        apart(&files_ask, one),
    );
    // files_over_two_pages_read_the_head_again_and_a_moved_head_is_
    // inconsistent: 102 files, the page holding a hundred, so they are
    // read by REST as before.
    let mut many_ask = files_ask.clone();
    many_ask.files = Bound::new(200);
    let mut many = Open::new(1, &[]);
    many.files = 102;
    many.files_held = 100;
    many.files_count = Some(102);
    for head in [
        "2222222222222222222222222222222222222222",
        "9999999999999999999999999999999999999999",
    ] {
        let rest = || {
            vec![
                many.files_page(1),
                many.files_page(2),
                Q::Ask(body(HEAD_QUESTION, &vars(Some(1), None))).step(ok(&format!(
                    r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{head}"}}}}}}}}"#
                ))),
            ]
        };
        let mut with_parts = listing(&many_ask, std::slice::from_ref(&many), true);
        with_parts.extend(rest());
        let mut without = listing(&many_ask, std::slice::from_ref(&many), false);
        without.extend(rest());
        alike(head, &many_ask, with_parts, without);
    }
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
