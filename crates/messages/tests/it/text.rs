//! What is written on the code host, and what it may not tell.

use messages::{
    Body, DoneWhen, FILED_MAX, Filing, Landed, News, Put, Refusal, Sender, State, Token,
    Visibility, Way, answer_text, names_private, request_text, request_title,
};
use tehas_ports::{CommitId, ProjectName, WebLink};
use ticket_text::{Home, TITLE_CHARS};

use crate::support::{factory, note, request, ticket};

const PUBLIC: Option<Visibility> = Some(Visibility::Public);
const PRIVATE: Option<Visibility> = Some(Visibility::Private);
const SIDES: [Option<Visibility>; 3] = [PUBLIC, PRIVATE, None];
const TOKEN: Token = Token(0xab);
const HOME: Home = Home {
    repo: "acme/port",
    host: "example.org",
    path: "acme/port",
};

fn put(text: &str) -> Put {
    let mut put = request(
        Sender::Millwright(factory("web")),
        &ticket("web", 1),
        "port",
    );
    put.body = Body::Request {
        text: text.into(),
        done: DoneWhen::Merged,
        express: false,
    };
    put
}

fn asking() -> WebLink {
    WebLink::new("https://example.org/acme/web/1").unwrap()
}

fn filed_as(
    text: &str,
    from: Option<Visibility>,
    to: Option<Visibility>,
) -> Result<Filing, Refusal> {
    let way = Way {
        from,
        to,
        asking: Some(&asking()),
        home: HOME,
        private: &private(),
    };
    request_text(&put(text), TOKEN, &way)
}

/// The look for a lost issue knows its title, whatever its text may tell.
#[test]
fn the_title_is_the_same_wherever_it_is_filed() {
    for text in [
        "# A flag for the port\nIt is 80 now.",
        "ping @some-one #5",
        " ",
    ] {
        let title = request_title(&put(text), &HOME);
        for (from, to) in SIDES.iter().flat_map(|f| SIDES.map(|t| (*f, t))) {
            assert_eq!(filed_as(text, from, to).ok().map(|f| f.title), title);
        }
    }
    assert_eq!(
        request_title(
            &note(Sender::Millwright(factory("web")), "port", "x"),
            &HOME
        ),
        None
    );
}

fn private() -> [ProjectName; 2] {
    [
        ProjectName::new("acme/secret-shop"),
        ProjectName::new("acme/x"),
    ]
}

#[test]
fn a_request_is_filed_as_quoted_data() {
    let text = "\n# A flag for the port\r\n\nIt is 80 now.\n\n```\nlet a = 1;\n```\n";
    let want = "Request rq-00000000000000ab\n\n\
                For https://example.org/acme/web/1\n\n\
                > # A flag for the port\n>\n> It is 80 now.\n>\n> ```\n> let a = 1;\n> ```";
    let filing = filed_as(text, PUBLIC, PUBLIC).unwrap();
    assert_eq!(filing.title, "A flag for the port");
    assert_eq!(filing.body, want);
    assert_eq!(filing.body.lines().next(), Some(TOKEN.line().as_str()));
}

#[test]
fn a_note_is_not_filed() {
    let note = note(Sender::Operator, "port", "the disk is at 99%");
    let way = Way {
        from: PUBLIC,
        to: PUBLIC,
        asking: None,
        home: HOME,
        private: &[],
    };
    assert_eq!(request_text(&note, TOKEN, &way), Err(Refusal::WrongBody));
}

/// Taken apart whole: a part that is added has to be thought of here.
#[test]
fn a_filing_has_no_label_and_no_parent() {
    let Filing { title: _, body } = filed_as("/label ~x\n@some-one #7", PUBLIC, PUBLIC).unwrap();
    // Nobody is told, and no line of the sender's stands outside the quote.
    assert!(body.contains("`@some-one`"), "{body}");
    let own = body
        .lines()
        .filter(|l| !l.starts_with('>') && !l.is_empty());
    assert_eq!(own.count(), 2, "{body}");
}

#[test]
fn no_line_of_the_text_leaves_the_quote() {
    // Every character that some reader takes for the end of a line.
    let text = "a\rb\u{b}c\u{c}d\u{85}e\u{2028}f\u{2029}g\r\nh";
    let body = filed_as(text, PUBLIC, PUBLIC).unwrap().body;
    let quote = body.split_once("\n\n>").unwrap().1;
    for ends in ['\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'] {
        assert!(!quote.contains(ends), "{ends:?} in {quote:?}");
    }
    assert!(quote.lines().skip(1).all(|l| l.starts_with('>')), "{quote}");
}

#[test]
fn the_asking_ticket_is_named_only_where_it_tells_nothing() {
    for from in SIDES {
        for to in SIDES {
            let body = filed_as("a flag", from, to).unwrap().body;
            let named = body.contains(asking().as_str());
            let may = from == PUBLIC || to == PRIVATE;
            assert_eq!(named, may, "{from:?} {to:?}");
            assert_eq!(body.contains("Asked by another factory."), !may);
            assert!(!body.contains("web") || may, "{body}");
        }
    }
    // A ticket whose page nobody gave is not described in other words.
    let way = Way {
        from: PUBLIC,
        to: PUBLIC,
        asking: None,
        home: HOME,
        private: &[],
    };
    let body = request_text(&put("a flag"), TOKEN, &way).unwrap().body;
    assert!(body.contains("Asked by another factory."));
}

#[test]
fn a_title_is_the_first_line_and_not_too_long() {
    let long = "é".repeat(TITLE_CHARS + 30);
    for (text, title) in [
        ("a flag\nand more", "a flag"),
        ("  \n\n## a flag ##\n", "a flag ##"),
        ("> - a flag", "a flag"),
        (long.as_str(), &long[..TITLE_CHARS * 2]),
        // Only marks, or only what nobody sees.
        ("###\n---", "A request of another factory"),
        ("\u{200b}\nx", "x"),
    ] {
        let filing = filed_as(text, PUBLIC, PUBLIC).unwrap();
        assert_eq!(filing.title, title, "{text:?}");
    }
}

#[test]
fn a_public_text_names_no_private_repository() {
    for named in [
        "see acme/secret-shop",
        "see ACME/Secret-Shop#12",
        "https://example.org/acme/secret-shop/issues/3",
        "git@example.org:acme/secret-shop.git",
        // Joined only once it is shown, or read by a browser.
        "acme/secret-\u{200b}shop",
        "acme\\/secret-shop",
        "https://example.org/acme%2Fsecret-shop",
        "https://example.org/acme/%73ecret-shop",
        "acme/x.",
    ] {
        for (from, to) in [(PUBLIC, PUBLIC), (PRIVATE, PUBLIC), (PRIVATE, None)] {
            assert_eq!(
                filed_as(named, from, to),
                Err(Refusal::NamesPrivate),
                "{named:?}"
            );
        }
        assert!(names_private(named, &private()), "{named:?}");
        // Who reads a private one may know it.
        assert!(filed_as(named, PRIVATE, PRIVATE).is_ok(), "{named:?}");
    }
    for other in [
        "acme/secret-shopping",
        "acme/xy",
        "nacme/x",
        "x/acme",
        "secret",
    ] {
        assert!(!names_private(other, &private()), "{other}");
        assert!(filed_as(other, PUBLIC, PUBLIC).is_ok(), "{other}");
    }
}

#[test]
fn a_secret_is_found_in_the_finished_text_too() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let (head, tail) = token.split_at(9);
    for text in [token.clone(), format!("{head}\u{200b}{tail}")] {
        let got = filed_as(&text, PRIVATE, PRIVATE);
        assert_eq!(got, Err(Refusal::HoldsSecret), "{text:?}");
    }
}

#[test]
fn a_text_that_grows_too_long_is_refused() {
    let short = "a\n".repeat(7_000);
    assert!(filed_as(&short, PUBLIC, PUBLIC).is_ok());
    let grows = "<a ".repeat(FILED_MAX / 4);
    let got = filed_as(&grows, PUBLIC, PUBLIC);
    assert_eq!(got, Err(Refusal::TooLong(FILED_MAX)));
}

#[test]
fn the_sum_is_of_the_text_that_is_filed() {
    let one = filed_as("a flag", PUBLIC, PUBLIC).unwrap();
    assert_eq!(one.sum(), filed_as("a flag", PUBLIC, PUBLIC).unwrap().sum());
    assert_ne!(
        one.sum(),
        filed_as("a flag", PRIVATE, PUBLIC).unwrap().sum()
    );
    assert_ne!(
        one.sum(),
        filed_as("a flag.", PUBLIC, PUBLIC).unwrap().sum()
    );
}

fn issue() -> WebLink {
    WebLink::new("https://example.org/acme/port/5").unwrap()
}

fn done() -> State {
    State::Done(Landed {
        commit: CommitId::new("abcdef1").unwrap(),
        tag: None,
    })
}

fn room() -> State {
    State::Answered {
        room: Some(WebLink::new("https://example.org/rooms/7").unwrap()),
    }
}

fn told(news: News, asking: Option<Visibility>, asked: Option<Visibility>) -> Option<String> {
    answer_text(news, TOKEN, asking, asked, Some(&issue()))
}

#[test]
fn an_answer_to_a_public_ticket_names_no_private_issue() {
    for asking in SIDES {
        for asked in SIDES {
            for state in [
                State::Sent,
                done(),
                State::Declined,
                room(),
                State::Unreachable,
            ] {
                let text = told(News::Came(&state), asking, asked).unwrap();
                let may = asking == PRIVATE || asked == PUBLIC;
                let named = text.contains("example.org") || text.contains("abcdef1");
                assert_eq!(named, may, "{asking:?} {asked:?}: {text}");
            }
            // On the filed issue, which knows of no asking ticket.
            let text = told(News::NotNeeded, asking, asked).unwrap();
            assert!(!text.contains("example.org"), "{text}");
        }
    }
}

#[test]
fn each_news_has_its_words() {
    let came = |state: &State| told(News::Came(state), PUBLIC, PUBLIC);
    let line = "Request rq-00000000000000ab\n\n";
    let see = "\n\nhttps://example.org/acme/port/5";
    let text = |words: &str| Some(format!("{line}{words}{see}"));
    assert_eq!(
        came(&done()),
        text(
            "What this ticket asked for is merged, as abcdef1. \
             A person adds `tehas:ready` to go on."
        )
    );
    assert_eq!(
        came(&State::Declined),
        text("The other factory said no. A person decides how this ticket goes on.")
    );
    let ended = "The request ended without a change that was seen. \
                 A person looks whether it is there already.";
    assert_eq!(came(&State::Answered { room: None }), text(ended));
    assert_eq!(
        came(&room()),
        Some(format!("{line}{ended}{see}\nhttps://example.org/rooms/7"))
    );
    assert_eq!(
        came(&State::Unreachable),
        text(
            "The other factory takes no requests any more. A person decides how this ticket goes on."
        )
    );
    assert_eq!(came(&State::Sent), text("The request is open again."));
    assert_eq!(
        told(News::Follows, PUBLIC, PUBLIC),
        text("The request goes on in another issue, as its first was a duplicate of it.")
    );
    assert_eq!(
        told(News::NotNeeded, PUBLIC, PUBLIC),
        Some(format!("{line}No longer needed by the sender."))
    );
    // These pass by, or are told on the other ticket.
    for state in [
        State::WaitingApproval,
        State::Building,
        State::InReview,
        State::Merged(CommitId::new("abcdef1").unwrap()),
        State::Withdrawn,
    ] {
        assert_eq!(came(&state), None, "{state:?}");
    }
}

/// The queue owns the word.
#[test]
fn the_mark_that_releases_a_hold_is_the_queues() {
    let done = done();
    let text = told(News::Came(&done), PUBLIC, PUBLIC).unwrap();
    let mark = text.split('`').nth(1).unwrap();
    let (hold, _) = queue::ticket::hold("industry", "it waits", &[]);
    assert!(hold.contains(&format!("Add `{mark}` again")), "{hold}");
}
