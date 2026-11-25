//! The deck reads what the millwright's tool prints: `mw-mem ask open`, run
//! for real, read back by the chat's own reader. Here, beside the workshop,
//! because it runs millwright, which the sessions do not depend on.

use workshop_sessions::ask::{deck, parse_row};

/// A stamp as `ask open` prints it: to the minute, which is what the tool
/// keeps, so the tests say what the deck really receives.
const NOW: &str = "2026-11-04T13:33";

/// GitHub for the deck's own test: every issue it is asked about is open, so
/// every ask is live and the rows are the tool's whole output.
struct AllOpen;

impl millwright::mem::subject::Subjects for AllOpen {
    fn subjects(&self, _repo: &str, numbers: &[u64]) -> millwright::mem::subject::Read {
        numbers
            .iter()
            .map(|n| {
                let open = millwright::mem::subject::Subject {
                    pull: false,
                    is: millwright::mem::subject::Is::Open,
                    // 2026-11-04T00:00:00Z.
                    updated: tehas_ports::At::new(1_793_750_400),
                    marks: Vec::new(),
                };
                (*n, Ok(open))
            })
            .collect()
    }
}

/// Whether `tool` is an executable file in a directory on PATH.
/// The row the deck reads is the row the millwright's tool prints. Both
/// sides are checked here: the tool's own output (`mw-mem ask`, which runs
/// `industry-millwright mem ask`), and the chat's reading of it, so neither
/// can drift from the other with a fixture to agree with.
#[test]
fn what_ask_open_prints_is_what_the_deck_reads() {
    let scratch = testing::TestDir::new("chat-ask");
    let home = scratch.join("home");
    let db = home.join("m.db");
    let settings = millwright::mem::Settings::read(|k| match k {
        "MW_INDUSTRY" => Some("i1".into()),
        "MW_FACTORY" => Some("f1".into()),
        "MW_MEMORY" => Some(db.display().to_string()),
        "MW_REPO" => Some("o/r".into()),
        _ => None,
    })
    .unwrap();
    let mem = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        millwright::mem::run(&args, &settings, &AllOpen, &mut std::io::sink())
    };
    let run = |args: &[&str]| -> String {
        mem(args).unwrap_or_else(|stop| panic!("mw-mem {args:?}: {}", stop.why))
    };
    run(&[
        "ask",
        "add",
        "1260",
        "Read and merge, or restart?",
        "Read and merge | Restart with raised build memory | Leave it",
    ]);
    run(&["ask", "add", "1207", "Name the findings backlog."]);

    let first = run(&["ask", "open", "--all"]);
    let rows: Vec<&str> = first.lines().collect();
    assert_eq!(rows.len(), 2, "{first}");
    let a = parse_row(rows[0]).expect("ask open's first row reads");
    assert_eq!((a.id, a.issue), (Some(1), Some(1260)));
    assert_eq!(
        a.options,
        vec![
            "Read and merge",
            "Restart with raised build memory",
            "Leave it"
        ]
    );
    let b = parse_row(rows[1]).expect("ask open's second row reads");
    assert_eq!((b.id, b.issue), (Some(2), Some(1207)));
    assert_eq!(b.options, Vec::<String>::new());

    // What the tool stores is what the row carries: the time is minute
    // precision, and an ask's issue is its own, so the page can name and link
    // the wait from the row alone.
    assert!(a.at.as_deref().is_some_and(|t| t.len() == 16), "{:?}", a.at);

    // The deck shows both, and after an answer the tool stops printing the
    // row, which is what takes the buttons away.
    let (rows, broken) = deck(&[a, b], &[], NOW);
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 2);
    run(&["ask", "answer", "1", "Read and merge"]);
    assert_eq!(run(&["ask", "open", "--all"]).lines().count(), 1);

    // A question or a choice is refused when it holds the field separator,
    // because the row of such an ask cannot be read back.
    assert_eq!(
        mem(&["ask", "add", "7", "a\tb?", "x"]).unwrap_err().code,
        64
    );
}
