//! While it is not known what a person may read, a press on a factory and one on
//! a name that is none are answered alike: the status, the headers, the words and
//! the time.

use std::fmt::Write as _;
use std::time::Instant;

use hyper::client::conn::http1::SendRequest;

use super::*;

/// A name that no factory has. As long as [`FACTORY`], so that no length differs.
const MADE_UP: &str = "no-such1";
/// How long a slow question of the code host takes: over a second.
const SLOW: Duration = Duration::from_millis(1300);

/// How a press finds the right of its person.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Right {
    /// A page asked for it a moment ago, and there is no word yet. None comes.
    Awaited,
    /// The question of a page failed at once, and so does the next.
    Doubt,
    /// The same, and each question takes its time.
    SlowDoubt,
    /// Nobody asked for it yet, and the question fails at once. The law holds for
    /// such a quick failure alone: after a slow one a factory is told later than a
    /// name that is none, and a plain GET tells the same.
    Unasked,
}

/// Why nobody can say what the person may read.
#[derive(Clone, Copy, Debug)]
enum Why {
    /// The code host does not answer in time.
    Late,
    /// It refuses the person the question.
    Refused,
    /// It finds no account of theirs.
    NoAccount,
    /// The workshop has no way to it for the factory.
    NotReached,
    /// The factory's repository has no name that can be asked for.
    NoName,
}

/// Every reason that asking again does not end.
const LASTING: [Why; 4] = [Why::Refused, Why::NoAccount, Why::NotReached, Why::NoName];

impl Why {
    /// Lets it be so in `r`, and names the factory it is so of. That is as long as
    /// [`MADE_UP`] too.
    fn begins(self, r: &Rig, persons: &PersonSite) -> &'static str {
        let only = |f: &str, repo: &str| {
            r.w.app.set_known(Known {
                factories: BTreeSet::from([f.to_owned()]),
                repos: BTreeMap::from([(f.to_owned(), repo.to_owned())]),
                endpoints: Vec::new(),
            });
        };
        match self {
            Why::Late => persons.facts_fail(Some(Fault::Timeout.outcome())),
            Why::Refused => persons.facts_fail(Some(Outcome::Forbidden)),
            Why::NoAccount => persons.me_fails(Some(Outcome::NotFound)),
            Why::NotReached => {
                only("acme-far", REPO);
                return "acme-far";
            }
            Why::NoName => only(FACTORY, "acme"),
        }
        FACTORY
    }
}

/// One press, on whichever name.
#[derive(Clone, Debug)]
struct Way {
    shape: String,
    n: &'static str,
    body: String,
}

/// Every press, as the router has them.
fn ways() -> Vec<Way> {
    let routes = crate::inside_calls::routes().into_iter();
    let presses = routes.filter(|(method, shape)| method == "POST" && shape.starts_with("/v1/f/"));
    let mut all = Vec::new();
    for (_, shape) in presses {
        let way = |n, body: String| Way {
            shape: shape.clone(),
            n,
            body,
        };
        all.push(way("9", good(&shape)));
        if shape.ends_with("/act") {
            all.push(way("9", press(20).text()));
            all.push(way("9", json!({"kind": "log", "text": " "}).to_string()));
            all.push(way("9", "no press".to_owned()));
            all.push(way("none", good(&shape)));
            all.push(way("none", press(20).text()));
        } else {
            all.push(way("9", "no press".to_owned()));
        }
    }
    all
}

/// What a press was answered.
#[derive(PartialEq)]
struct Told {
    status: u16,
    headers: BTreeMap<String, String>,
    words: String,
    after: Duration,
}

impl Told {
    /// The whole seconds that passed.
    fn seconds(&self) -> u64 {
        self.after.as_secs()
    }

    /// Whether it is the refusal of a press in doubt, which has one status, one
    /// kind and one sentence.
    fn is_the_one(&self) -> bool {
        let v: Value = serde_json::from_str(&self.words).unwrap_or_default();
        (self.status, kind(&v), &v["title"]) == (503, "unsure", &json!(IN_DOUBT))
    }
}

impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let v: Value = serde_json::from_str(&self.words).unwrap_or_default();
        let words = v["title"].as_str().unwrap_or(&self.words);
        let ms = self.after.as_millis();
        write!(f, "{} {} {words:?} {ms} ms", self.status, kind(&v))
    }
}

impl Rig {
    /// A connection, once it stands.
    async fn line(&self) -> SendRequest<Full<Bytes>> {
        let mut line = line_on(UnixStream::connect(&self.w.socket).await.unwrap()).await;
        line.ready().await.unwrap();
        line
    }

    /// `way` as `login` presses it on `name`.
    async fn press_on(&self, login: &str, way: &Way, name: &str) -> Told {
        self.press_by(self.line().await, login, way, name).await
    }

    /// The same over `line`, which stands. The time is that of the press alone.
    async fn press_by(
        &self,
        line: SendRequest<Full<Bytes>>,
        login: &str,
        way: &Way,
        name: &str,
    ) -> Told {
        let path = way.shape.replace("{f}", name).replace("{n}", way.n);
        let body = Full::new(Bytes::from(way.body.clone()));
        let headers = [
            ("x-industry-person", self.handle(login)),
            ("x-industry-viewer", WINDOW),
        ];
        let began = Instant::now();
        let got = send_on(line, ("POST", "ui.sock", &path), &headers, body).await;
        let status = got.status().as_u16();
        let headers = got.headers().iter();
        let headers = headers.filter(|(k, _)| *k != "date");
        let headers = headers.map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_owned()));
        let headers = headers.collect();
        let words = got.into_body().collect().await.unwrap().to_bytes();
        Told {
            status,
            headers,
            words: String::from_utf8_lossy(&words).into_owned(),
            after: began.elapsed(),
        }
    }

    /// A page of `login`, which asks what they may read.
    async fn page(&self, login: &str) {
        self.w.call_as(self.handle(login), "GET", "/v1/known").await;
    }
}

/// What `way` is answered on a factory, or on [`MADE_UP`] where `made_up`, by the
/// workshop `rig`, where the right is `right` for this reason.
async fn asked(rig: (Rig, PersonSite), way: Way, made_up: bool, right: Right, why: Why) -> Told {
    let (r, persons) = rig;
    let real = why.begins(&r, &persons);
    let name = if made_up { MADE_UP } else { real };
    if matches!(right, Right::Awaited | Right::SlowDoubt) {
        persons.takes(SLOW);
    }
    let r = Arc::new(r);
    // It stands before the question begins that the press waits for, so that the way
    // there takes nothing of that time.
    let line = r.line().await;
    match right {
        Right::Unasked => {}
        Right::Doubt | Right::SlowDoubt => r.page(PERSON).await,
        Right::Awaited => {
            let page = Arc::clone(&r);
            tokio::spawn(async move { page.page(PERSON).await });
            let began = Instant::now();
            while persons.facts_asked() == 0 {
                assert!(began.elapsed() < SOON, "nothing was asked");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }
    let before = r.all();
    let told = r.press_by(line, PERSON, &way, name).await;
    assert_eq!(r.all(), before, "{way:?} {name} {right:?}");
    told
}

/// Every way to find a right that is not known.
const EVERY: [Right; 4] = [
    Right::Awaited,
    Right::Doubt,
    Right::SlowDoubt,
    Right::Unasked,
];

/// Every press, on a factory and on a made-up name, wherever the
/// right is not known.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_in_doubt_does_not_tell_whether_there_is_such_a_factory() {
    alike(&EVERY.map(|right| (Why::Late, right))).await;
}

/// The same where the code host refuses the person the question.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_of_a_refused_person_does_not_tell_it_either() {
    alike(&EVERY.map(|right| (Why::Refused, right))).await;
}

/// The same for every other reason that asking again does not end. Nothing is
/// awaited there: the answer is found without the repository.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_in_a_doubt_that_lasts_does_not_tell_it_either() {
    let whys = LASTING.into_iter().filter(|w| !matches!(w, Why::Refused));
    let all = whys.flat_map(|why| [(why, Right::Doubt), (why, Right::Unasked)]);
    alike(&all.collect::<Vec<_>>()).await;
}

/// Presses all there is for each of `cases`, and holds the two names against each
/// other and both against the one refusal of a press in doubt.
async fn alike(cases: &[(Why, Right)]) {
    testing::needs_files(4096);
    let mut wrong = String::new();
    for &(why, right) in cases {
        // Every workshop is up before the first press: the start of one takes its
        // time from the presses on the others, and that would be measured.
        let rig = || tokio::spawn(rig_of_readers());
        let starting = ways().into_iter().map(|way| (way, rig(), rig()));
        let mut up = Vec::new();
        for (way, real, made_up) in starting.collect::<Vec<_>>() {
            up.push((way, real.await.unwrap(), made_up.await.unwrap()));
        }
        let pairs = up.into_iter().map(|(way, real, made_up)| {
            let real = tokio::spawn(asked(real, way.clone(), false, right, why));
            let made_up = tokio::spawn(asked(made_up, way.clone(), true, right, why));
            (way, real, made_up)
        });
        for (way, real, made_up) in pairs.collect::<Vec<_>>() {
            let (real, made_up) = (real.await.unwrap(), made_up.await.unwrap());
            let mut parts = Vec::new();
            for (part, differs) in [
                ("status", real.status != made_up.status),
                ("headers", real.headers != made_up.headers),
                ("words", real.words != made_up.words),
                ("time", real.seconds() != made_up.seconds()),
                // What is no press is told that, on any name.
                ("the one refusal", real.status != 400 && !real.is_the_one()),
            ] {
                if differs {
                    parts.push(part);
                }
            }
            let Way { shape, n, body } = &way;
            let body: String = body.chars().take(24).collect();
            let line = format!("{why:?}, {right:?}, {shape} {n} {body}: {real} | {made_up}");
            println!("{line}: {}", parts.join(", "));
            if !parts.is_empty() {
                writeln!(wrong, "{line}: {}", parts.join(", ")).unwrap();
            }
            // A code host that fails sooner or later is not heard in the time.
            let whole = real.after >= Duration::from_secs(1);
            let names = [FACTORY, REPO, MADE_UP, "acme-far"];
            let named = names.map(|name| real.words.contains(name));
            if !whole || named != [false; 4] {
                writeln!(wrong, "{line}: after a second {whole}, named {named:?}").unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

/// Good presses, one of each kind.
fn good_ways() -> impl Iterator<Item = Way> {
    let good = |way: &Way| way.n == "9" && way.body == self::good(&way.shape);
    ways().into_iter().filter(move |way| good(way))
}

/// A yes that comes lets the press by as soon as it is here, and a no is told as
/// one. A name that is none has its own answer then: once the word came for a
/// press that waited, and at once for the next. For none of its presses is the
/// code host asked anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_right_that_is_known_is_answered_as_such() {
    let one = |way: Way, may: bool| async move {
        let (r, persons) = rig_of_readers().await;
        persons.hide(!may);
        persons.takes(SLOW);
        let r = Arc::new(r);
        let lines = (r.line().await, r.line().await);
        let page = {
            let r = Arc::clone(&r);
            tokio::spawn(async move { r.page(PERSON).await })
        };
        while persons.facts_asked() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // The one under way takes as long as it was to.
        persons.takes(Duration::ZERO);
        let what = format!("{way:?}, may: {may}");
        let presses = tokio::join!(
            r.press_by(lines.0, PERSON, &way, FACTORY),
            r.press_by(lines.1, PERSON, &way, MADE_UP),
        );
        page.await.unwrap();
        let asked = persons.facts_asked();
        let again = r.press_on(PERSON, &way, MADE_UP).await;
        assert_eq!(
            persons.facts_asked(),
            asked,
            "{what}: a question for no name"
        );
        for (told, status) in [
            (&presses.0, if may { 200 } else { 403 }),
            (&presses.1, 404),
            (&again, 404),
        ] {
            assert_eq!(told.status, status, "{what}: {told}");
            assert!(told.after < Duration::from_millis(1900), "{what}: {told}");
        }
        assert!(presses.1.after > Duration::from_secs(1), "{what}");
        assert!(again.after < Duration::from_millis(900), "{what}: {again}");
    };
    let all = good_ways().flat_map(|way| [(way.clone(), true), (way, false)]);
    let all: Vec<_> = all.map(|(way, may)| tokio::spawn(one(way, may))).collect();
    for one in all {
        one.await.unwrap();
    }
}

/// In doubt too a press on a name that is none asks the code host nothing.
#[tokio::test]
async fn a_made_up_name_costs_no_question() {
    let (r, persons) = rig_of_readers().await;
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    for asked in [0, 1] {
        let way = good_ways().next().unwrap();
        let told = r.press_on(PERSON, &way, MADE_UP).await;
        assert!(told.is_the_one(), "{told}");
        assert_eq!(persons.facts_asked(), asked);
        r.page(PERSON).await;
    }
}

/// The refusal does not say how the question failed: the repository of one
/// factory may fail in another way than that of the next.
#[tokio::test]
async fn a_press_in_doubt_does_not_say_what_failed() {
    let (r, persons) = rig_of_readers().await;
    let way = good_ways().next().unwrap();
    let mut told = Vec::new();
    for o in [
        Fault::Timeout.outcome(),
        Outcome::Forbidden,
        Outcome::Conflict(Lost::Changed),
        Outcome::Refused(Refusal::Invalid),
    ] {
        persons.facts_fail(Some(o));
        for name in [FACTORY, MADE_UP] {
            let one = r.press_on(PERSON, &way, name).await;
            told.push((one.status, one.headers, one.words, one.after.as_secs()));
        }
    }
    told.dedup();
    assert_eq!(told.len(), 1, "{told:?}");
}

/// The program's reads say why nobody can tell what a person may read. A press by
/// the same person is told the one refusal, whether the repository is private or
/// open to anybody, and does nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_does_not_say_why_where_a_read_does() {
    let one = |way: Way, why: Why, public: bool| async move {
        let (r, persons) = rig_of_readers().await;
        let f = why.begins(&r, &persons);
        if public {
            let site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
            let sites = BTreeMap::from([(f.to_owned(), site)]);
            r.w.app.read_public_words(&sites).await;
        }
        let what = format!("{why:?}, public: {public}, {way:?}");
        let path = format!("/v1/f/{f}/lines");
        let (status, _, body) = r.w.call_as(r.handle(PERSON), "GET", &path).await;
        let read: Value = serde_json::from_slice(&body).unwrap();
        let want = match why {
            Why::Late => (
                503,
                "unsure",
                "GitHub was asked to read the repository: GitHub could not be reached",
            ),
            Why::Refused => (
                403,
                "forbidden",
                "GitHub does not let you read the repository",
            ),
            Why::NotReached => (
                503,
                "unavailable",
                "the workshop does not reach GitHub for this factory",
            ),
            Why::NoAccount => (
                503,
                "no-way-to-tell",
                "GitHub finds no account for your sign-in",
            ),
            Why::NoName => (503, "no-way-to-tell", "There is nothing here by that name."),
        };
        let got = (status, kind(&read), read["title"].as_str().unwrap());
        assert_eq!(got, want, "{what}");
        let before = r.all();
        let told = r.press_on(PERSON, &way, f).await;
        assert!(told.is_the_one(), "{what}: {told}");
        // The right to a ticket is asked for again once the body is here.
        let twice = way.shape.ends_with("/act");
        assert_eq!(told.seconds(), if twice { 2 } else { 1 }, "{what}: {told}");
        assert_eq!(r.all(), before, "{what}");
    };
    for why in [Why::Late].into_iter().chain(LASTING) {
        let all = good_ways().flat_map(|way| [(way.clone(), false), (way, true)]);
        let all = all.map(|(way, public)| tokio::spawn(one(way, why, public)));
        for one in all.collect::<Vec<_>>() {
            one.await.unwrap();
        }
    }
}

/// While one right is in doubt, a factory whose right is known is pressed as
/// ever, and one without a chat says to who is not on its list that there is
/// nothing: a no that is known.
#[tokio::test]
async fn a_doubt_holds_up_no_press_whose_right_is_known() {
    const KNOWN: &str = "acme-api";
    const CHATLESS: &str = "acme-cli";
    let mut persons = None;
    let r = rig_with(PERSON, false, &[FACTORY, KNOWN], |site| {
        let site = PersonSite::new(Arc::new(site));
        persons.insert(site).site()
    })
    .await;
    let mut known = Known {
        factories: BTreeSet::from([FACTORY, KNOWN, CHATLESS].map(str::to_owned)),
        ..no_repository()
    };
    for f in [FACTORY, KNOWN] {
        known.repos.insert(f.to_owned(), REPO.to_owned());
    }
    r.w.app.set_known(known);
    let persons = persons.unwrap();
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    r.page(PERSON).await;
    let way = good_ways().find(|w| w.shape.ends_with("/act")).unwrap();
    for (name, status) in [(KNOWN, 200), (CHATLESS, 404)] {
        let told = r.press_on(PERSON, &way, name).await;
        assert_eq!(told.status, status, "{name}: {told}");
        assert!(told.after < Duration::from_millis(900), "{name}: {told}");
    }
    let told = r.press_on(PERSON, &way, FACTORY).await;
    assert!(told.is_the_one(), "{told}");
}

/// Who is not signed in is told so at once, on whichever name.
#[tokio::test]
async fn a_press_of_nobody_waits_for_nothing() {
    let (mut r, persons) = rig_of_readers().await;
    persons.facts_fail(Some(Fault::Timeout.outcome()));
    r.page(PERSON).await;
    r.people.insert("nobody", "made-up".to_owned());
    for way in good_ways() {
        let [real, made_up] = [FACTORY, MADE_UP].map(|name| r.press_on("nobody", &way, name));
        let (real, made_up) = (real.await, made_up.await);
        assert_eq!((real.status, made_up.status), (401, 401), "{way:?}");
        assert!(real.words.contains("signed-out"), "{way:?}: {real}");
        assert_eq!(real.words, made_up.words, "{way:?}");
        let slowest = real.after.max(made_up.after);
        assert!(slowest < Duration::from_millis(900), "{way:?}");
    }
}

/// A note for the logbook of ticket 9.
fn note_of(text: &str) -> Way {
    Way {
        shape: "/v1/f/{f}/ticket/{n}/act".to_owned(),
        n: "9",
        body: json!({"kind": "log", "text": text}).to_string(),
    }
}

/// Notes in doubt on one ticket do not wait one behind the other: each is told as
/// soon as one alone, on a ticket that is there and on one that is not, also where
/// each question takes its time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notes_in_doubt_do_not_wait_for_each_other() {
    let notes = ["One.", "Two.", "Three.", "Four."].map(note_of);
    for (takes, seconds) in [(Duration::ZERO, 2), (SLOW, 4)] {
        for name in [FACTORY, MADE_UP] {
            let (r, persons) = rig_of_readers().await;
            persons.facts_fail(Some(Fault::Timeout.outcome()));
            persons.takes(takes);
            r.page(PERSON).await;
            let [a, b, c, d] = notes.each_ref().map(|way| r.press_on(PERSON, way, name));
            let told = tokio::join!(a, b, c, d);
            for told in [told.0, told.1, told.2, told.3] {
                let (status, after) = (told.status, told.seconds());
                assert_eq!((status, after), (503, seconds), "{name}: {told}");
            }
        }
    }
}

/// Who signs out while a press waits is told that they are not signed in, on
/// whichever name, whatever the code host says in the end. A note waits a second
/// time once its body is here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_out_during_the_wait_is_told_on_any_name() {
    let one = |way: Way, name: &'static str, no: bool, after: Duration| async move {
        let (r, persons) = rig_of_readers().await;
        match no {
            true => persons.hide(true),
            false => persons.facts_fail(Some(Fault::Timeout.outcome())),
        }
        persons.takes(SLOW);
        let r = Arc::new(r);
        let page = Arc::clone(&r);
        tokio::spawn(async move { page.page(PERSON).await });
        while persons.facts_asked() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let what = format!("{way:?} {name}, no: {no}, after {after:?}");
        let before = r.all();
        let press = {
            let r = Arc::clone(&r);
            tokio::spawn(async move { r.press_on(PERSON, &way, name).await })
        };
        tokio::time::sleep(after).await;
        assert!(!press.is_finished(), "{what}: it waits");
        r.w.app.people().end(r.handle(PERSON));
        let told = press.await.unwrap();
        assert_eq!(told.status, 401, "{what}: {told}");
        assert!(told.words.contains("signed-out"), "{what}: {told}");
        assert_eq!(r.all(), before, "{what}");
        (told.status, told.headers, told.words)
    };
    let soon = Duration::from_millis(300);
    let mut cases: Vec<_> = good_ways()
        .flat_map(|way| [(way.clone(), false, soon), (way, true, soon)])
        .collect();
    cases.push((note_of("One."), false, soon));
    cases.push((note_of("One."), false, Duration::from_millis(2500)));
    let all = cases.into_iter().map(|(way, no, after)| {
        let real = tokio::spawn(one(way.clone(), FACTORY, no, after));
        (real, tokio::spawn(one(way, MADE_UP, no, after)))
    });
    for (real, made_up) in all.collect::<Vec<_>>() {
        assert!(real.await.unwrap() == made_up.await.unwrap());
    }
}

/// Notes take the places of their login, as long as they wait:
/// the next is refused at once, somebody else's press goes on, and a call that goes
/// away gives its place back, while the right is asked for the first time and when
/// it is asked again for the body.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notes_take_the_places_of_their_login() {
    for (name, second) in [
        (FACTORY, false),
        (FACTORY, true),
        (MADE_UP, false),
        (MADE_UP, true),
    ] {
        let what = format!("{name}, second question: {second}");
        let (r, persons) = rig_of_readers().await;
        let r = Arc::new(r);
        // The right of the other is known.
        r.page(PERSON).await;
        persons.facts_fail(Some(Fault::Timeout.outcome()));
        let mut held = (!second).then(|| persons.hold());
        let page = || {
            let r = Arc::clone(&r);
            tokio::spawn(async move { r.page(READER).await })
        };
        page();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let press = |n: usize| {
            let r = Arc::clone(&r);
            let way = note_of(&format!("Note {n}."));
            tokio::spawn(async move { r.press_on(READER, &way, name).await })
        };
        let waiting: Vec<_> = (0..16).map(press).collect();
        if second {
            // The first question failed at once, and is told after a second.
            tokio::time::sleep(Duration::from_millis(600)).await;
            held = Some(persons.hold());
            page();
            tokio::time::sleep(Duration::from_millis(900)).await;
        } else {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        assert!(waiting.iter().all(|one| !one.is_finished()), "{what}");
        let next = press(16).await.unwrap();
        assert_eq!((next.status, next.seconds()), (503, 0), "{what}: {next}");
        let other = r.press_on(PERSON, &note_of("Another."), FACTORY).await;
        assert_eq!(other.status, 200, "{what}: {other}");
        assert!(other.after < Duration::from_millis(900), "{what}: {other}");
        for one in &waiting {
            one.abort();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let more: Vec<_> = (20..36).map(press).collect();
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(
            more.iter().all(|one| !one.is_finished()),
            "{what}: no place"
        );
        drop(held);
        for one in more {
            assert_eq!(one.await.unwrap().status, 503, "{what}");
        }
    }
}

/// Somebody who presses many names at once takes no place from others: a few
/// wait, and the rest is refused at once, by the same words and whether there is
/// such a factory or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn presses_on_made_up_names_leave_others_their_places() {
    let (r, persons) = rig_of_readers().await;
    let way = good_ways().find(|w| w.shape.ends_with("/say")).unwrap();
    // The right of the other is known, and the reader's is not found out.
    r.page(PERSON).await;
    let r = Arc::new(r);
    let held = persons.hold();
    let page = Arc::clone(&r);
    tokio::spawn(async move { page.page(READER).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let press = |n: usize| {
        let (r, way) = (Arc::clone(&r), way.clone());
        tokio::spawn(async move {
            let name = if n == 0 { FACTORY } else { MADE_UP };
            r.press_on(READER, &way, name).await
        })
    };
    let mut waiting = Vec::new();
    for n in 0..400 {
        waiting.push(press(n + 1));
        // The accept loop takes them one by one.
        if n % 20 == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    // The rest is refused at once; a busy machine takes longer to say so to all.
    let began = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        waiting.retain(|one| !one.is_finished());
        if waiting.len() <= 16 || began.elapsed() > Duration::from_secs(10) {
            break;
        }
    }
    assert!((1..=16).contains(&waiting.len()), "{} wait", waiting.len());
    // Neither name is told by being refused at once.
    let (real, made_up) = (press(0).await.unwrap(), press(1).await.unwrap());
    assert!(real.is_the_one(), "{real}");
    assert_eq!(real.words, made_up.words);
    assert_eq!((real.seconds(), made_up.seconds()), (0, 0));
    let others = r.press_on(PERSON, &way, FACTORY).await;
    assert_eq!(others.status, 200, "{others}");
    assert!(others.after < Duration::from_millis(900), "{others}");
    drop(held);
    for one in waiting {
        assert_eq!(one.await.unwrap().status, 404);
    }
}
