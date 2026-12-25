//! The bridge between tehas's synchronous ports and industry's async
//! programs, as #1673 decided: a consumer reaches the ports only through
//! `pass::blocking(site, caller, |h| ..)`. It runs the closure on tokio's
//! blocking pool with `h`, the `Handles` of that site for that caller,
//! which makes the pass's handles. Each handle drives its requests through
//! the runtime its site holds, so no second runtime starts.

use std::sync::{Arc, Mutex, PoisonError};

use tehas_adapter_api::frame::MAX_FRAME;
use tehas_ports::{
    Actor, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites, Got, Identity,
    Named, Outcome, Passing, Sent, Site, SitePage, TicketWrites, Tickets, Unread, WebLink,
};

/// The outcome of an answer that names no bot account.
const MALFORMED: Outcome = Outcome::Unread(Unread::Malformed);

/// One pass of one caller over any `Site`, as a consumer outside this
/// crate holds it: what `blocking` gives the closure. Each handle is
/// the site's own, so it holds the deadline the site gives it.
pub struct Handles {
    site: Arc<dyn Site>,
    caller: Caller,
}

impl Handles {
    /// The caller the site counts this pass's requests under.
    pub fn caller(&self) -> Caller {
        self.caller
    }

    /// A code host handle for `by`.
    pub fn code_host(&self, by: &Actor) -> Got<Box<dyn CodeHost + Send>> {
        self.site.code_host(by, self.caller)
    }

    /// A code host writes handle for `by` (slice 16, the millwright's
    /// `titles`).
    pub fn code_host_writes(&self, by: &Actor) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.site.code_host_writes(by, self.caller)
    }

    /// A tickets handle for `by`.
    pub fn tickets(&self, by: &Actor) -> Got<Box<dyn Tickets + Send>> {
        self.site.tickets(by, self.caller)
    }

    /// A ticket writes handle for `by`.
    pub fn ticket_writes(&self, by: &Actor) -> Got<Box<dyn TicketWrites + Send>> {
        self.site.ticket_writes(by, self.caller)
    }

    /// A blueprints handle for `by`.
    pub fn blueprints(&self, by: &Actor) -> Got<Box<dyn Blueprints + Send>> {
        self.site.blueprints(by, self.caller)
    }

    /// A board handle for `by`.
    pub fn board(&self, by: &Actor) -> Got<Box<dyn Board + Send>> {
        self.site.board(by, self.caller)
    }

    /// An identity handle for `by`.
    pub fn identity(&self, by: &Actor) -> Got<Box<dyn Identity + Send>> {
        self.site.identity(by, self.caller)
    }

    /// A blueprint writes handle for `by`: the release tracker's edit
    /// (slice 15).
    pub fn blueprint_writes(&self, by: &Actor) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.site.blueprint_writes(by, self.caller)
    }

    /// The items `text` names, as the site reads them. Err: the reading
    /// failed, which is never "it names nothing".
    pub fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.site.read_names(text)
    }

    /// The address of `page`, as the site gives it. Err: the reading
    /// failed, which is never "it has none".
    pub fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.site.read_page(page)
    }
}

/// The callers of the passes that run now, one entry a pass.
static UNDER_WAY: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// A pass that runs, from its first line to its last, a panic included.
struct Begun(&'static str);

impl Begun {
    fn by(caller: Caller) -> Begun {
        let mut now = UNDER_WAY.lock().unwrap_or_else(PoisonError::into_inner);
        now.push(caller.as_str());
        Begun(caller.as_str())
    }
}

impl Drop for Begun {
    fn drop(&mut self) {
        let mut now = UNDER_WAY.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = now.iter().position(|c| *c == self.0) {
            now.swap_remove(at);
        }
    }
}

/// Whose passes run now, a name for each pass and in the names' order: what a
/// program that ends without waiting longer says it left unfinished.
pub fn under_way() -> Vec<&'static str> {
    let mut now = UNDER_WAY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    now.sort_unstable();
    now
}

/// One pass of `caller` on `site` for a consumer: runs `pass` on tokio's
/// blocking pool with the `Handles` of `site` for `caller`. The site is the
/// caller's: a program's own or a fake. A pass the runtime dropped before
/// it ended may have sent its requests: `Unavailable { Timeout, sent:
/// Maybe }`. A panic in `pass` goes on in the caller.
pub async fn blocking<T, F>(site: &Arc<dyn Site>, caller: Caller, pass: F) -> Got<T>
where
    T: Send + 'static,
    F: FnOnce(&Handles) -> Got<T> + Send + 'static,
{
    let h = Handles {
        site: Arc::clone(site),
        caller,
    };
    let ran = tokio::task::spawn_blocking(move || {
        let _begun = Begun::by(caller);
        pass(&h)
    })
    .await;
    match ran {
        Ok(got) => got,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        }),
    }
}

/// One pass of `caller` for a program that is not async, as a host command
/// or the fleet's laptop tool is: a runtime of its own, made for the pass,
/// the site `make` builds on it, and `pass` run as `blocking` runs it.
/// The runtime runs, and is dropped, on a thread of its own, so this may
/// be called from inside another runtime too. Err: no runtime could be
/// made, or `make` made no site: why. A panic in `pass` goes on in the
/// caller.
pub fn on_own_runtime<T, F>(
    make: impl FnOnce() -> Result<Arc<dyn Site>, String>,
    caller: Caller,
    pass: F,
) -> Result<Got<T>, String>
where
    T: Send + 'static,
    F: FnOnce(&Handles) -> Got<T> + Send + 'static,
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no runtime to reach the code host on: {e}"))?;
    let made = {
        let _in = rt.enter();
        make()
    };
    let site = match made {
        Ok(site) => site,
        Err(why) => {
            // Dropped where blocking is allowed, as below.
            let _ = std::thread::spawn(move || drop(rt)).join();
            return Err(why);
        }
    };
    let ran = std::thread::scope(|s| {
        s.spawn(move || {
            let got = rt.block_on(blocking(&site, caller, pass));
            drop(site);
            drop(rt);
            got
        })
        .join()
    });
    match ran {
        Ok(got) => Ok(got),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Runs `pass` on tokio's blocking pool as a pass, for a consumer that
/// holds its sites through tehas-ports alone and so cannot name `Handles`
/// (industry-loop, slice 13): its closure makes its handles from the sites
/// it holds. False when the runtime dropped the pass before it ended: what
/// it sent, if anything, is unknown. A panic in the closure goes on in the
/// caller.
pub async fn off_runtime(pass: Box<dyn FnOnce() + Send>) -> bool {
    let ran = tokio::task::spawn_blocking(pass).await;
    match ran {
        Ok(()) => true,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => false,
    }
}

/// The numeric id of the App's own account from a `me` answer: the id when
/// it is not 0 and `me.kind` is `Ours`, `Bot` or `Unknown`; None for
/// `Person`, for no id, for an id that is no number and for 0. The question
/// was asked as the App, so the answer is the App's own account unless the
/// site says it is a person: a real plugin cannot tell more of its own
/// account than `Unknown`, and a rule that asks for `Ours` here refuses
/// the App itself.
pub fn own_id(me: &tehas_ports::Account) -> Option<u64> {
    use tehas_ports::AccountKind;
    match me.kind {
        AccountKind::Ours | AccountKind::Bot | AccountKind::Unknown => me
            .id
            .as_ref()
            .and_then(|i| i.as_str().parse::<u64>().ok())
            .filter(|id| *id != 0),
        AccountKind::Person => None,
    }
}

/// The numeric id of the App's bot account, `<slug>[bot]`, and its login,
/// as `Identity::me` reads it on `site` as the factory's account (one pass
/// of `blocking` under `caller`): the id is what a program gives its sites
/// as `bot`, so an account is `AccountKind::Ours` by its type and id, never
/// its login; the login is what the workshop tells pi as its own, the word
/// GitHub says for the App. `Unread(Malformed)` when the answer names no
/// bot account of the App's.
pub async fn bot_id(site: &Arc<dyn Site>, caller: Caller) -> Got<(u64, String)> {
    bot_id_as(site, caller, Actor::Ours(tehas_ports::Scope::Read)).await
}

/// [`bot_id`], asked as `by`: a program whose passes act under another
/// scope of the App asks under that one.
pub async fn bot_id_as(site: &Arc<dyn Site>, caller: Caller, by: Actor) -> Got<(u64, String)> {
    let me = blocking(site, caller, move |h| h.identity(&by)?.me()).await?;
    match own_id(&me) {
        Some(id) => Ok((id, me.login.as_str().to_owned())),
        None => Err(MALFORMED),
    }
}

/// The longest text, in bytes, a site can be asked about: one frame to its
/// host, less room for the words around the text. A longer one never
/// reaches the host, whose silence would read as a marker.
pub const ASKABLE: usize = MAX_FRAME - 1024;

/// What a site says of a text that is about to be written out: the site
/// alone knows which words make a marker, so a program that files a text of
/// others asks it first (tehas-app/tehas-industry#2920).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marked {
    /// It holds no marker.
    No,
    /// It holds one of tehas's or industry's: never written out.
    Yes,
    /// The site cannot tell: not written out either (rule 2), and the text
    /// may be a plain one.
    Untold,
}

/// What `site` says of `text`. The port answers true for a marker and for
/// an answer that was lost alike; false is only ever a real answer. An empty
/// text holds no marker, so a site that answers true for it too cannot tell.
/// One that answers false can tell now, and may have lost its first answer:
/// it is asked about `text` once more.
///
/// One quoted in code counts too. The code host's plugin reads such a
/// marker as plain words from v2.0.1 on, but a report that quotes an older
/// one is still taken for it by a search of its text (`industry om
/// intake`), and a factory on an older tehas may still read it. So where
/// the site finds none, it is asked about the text's comment openings alone
/// ([`openings`]), which no code holds.
pub fn marked(site: &dyn Site, text: &str) -> Marked {
    told(|text| site.holds_marker(text), text)
}

/// [`marked`] over the port's one question.
fn told(holds: impl Fn(&str) -> bool, text: &str) -> Marked {
    let ask = |text: &str| {
        if !holds(text) {
            Marked::No
        } else if holds("") {
            Marked::Untold
        } else if holds(text) {
            Marked::Yes
        } else {
            Marked::No
        }
    };
    match ask(text) {
        Marked::No => match openings(text) {
            none if none.is_empty() => Marked::No,
            some => ask(&some),
        },
        said => said,
    }
}

/// Every comment opening of `text` with the first word after it, each at
/// the start of a line of its own: the site tells a marker by that word.
/// The word ends before a backtick or a tilde, so the lines hold no sign
/// and no indent that could make code of one. All else of the text is left
/// out: words of ours with no opening before them are not asked about here.
fn openings(text: &str) -> String {
    let mut out = String::new();
    for after in text.split(OPENING).skip(1) {
        let word = after
            .trim_start()
            .split(|c: char| c.is_whitespace() || c == '`' || c == '~')
            .next()
            .unwrap_or_default();
        if !word.is_empty() {
            out.push_str(OPENING);
            out.push_str(word);
            out.push('\n');
        }
    }
    out
}

/// What opens a comment, and so a marker as it is written.
const OPENING: &str = "<!--";

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use tehas_ports::fake::{FACTORY, FakeSite, Fault, Faulty, IdentityOp, Op, World};
    use tehas_ports::{
        Account, AccountId, AccountKind, Actor, Caller, Got, Login, Outcome, Realm, Scope, Standing,
    };

    use super::{Handles, bot_id, off_runtime, on_own_runtime, own_id};
    use crate::pass::{blocking, under_way};

    /// The caller the tests count under.
    const C: Caller = Caller::new("port-site.test");

    /// A whole site, for reading.
    fn site() -> Arc<dyn tehas_ports::Site> {
        let world = World::new();
        Arc::new(FakeSite::new(&world))
    }

    /// A pass is under way from its first line to its last, a panic included,
    /// and then no more.
    #[tokio::test]
    async fn a_pass_is_under_way_while_it_runs_and_not_after() {
        const WHO: Caller = Caller::new("port-site.under-way");
        let runs = || under_way().contains(&WHO.as_str());
        assert!(!runs());
        let site = site();
        let ran = blocking(&site, WHO, move |_| Ok(under_way().contains(&WHO.as_str())));
        assert_eq!(ran.await.ok(), Some(true));
        assert!(!runs(), "it is over");
        let died = tokio::spawn(async move {
            blocking(&site, WHO, |_| -> Got<()> { panic!("a pass that dies") }).await
        });
        assert!(died.await.is_err());
        assert!(!runs(), "one that died is over too");
    }

    /// A pass runs on the blocking pool, not on the runtime's own thread:
    /// what it reaches there are the site's own handles, and an anonymous
    /// write is refused, as the site gives it.
    #[tokio::test(flavor = "current_thread")]
    async fn a_pass_runs_off_the_runtime_and_reaches_the_sites_handles() {
        let here = thread::current().id();
        let site = site();
        let answers = blocking(&site, C, move |h| {
            // The closure runs on a thread of the blocking pool, a
            // different one than the runtime thread that called.
            assert_ne!(
                thread::current().id(),
                here,
                "the pass is off the runtime's thread"
            );
            let ours = Actor::Ours(Scope::Full);
            assert!(h.tickets(&ours).is_ok());
            assert!(h.blueprints(&ours).is_ok());
            assert!(h.board(&ours).is_ok());
            assert!(h.ticket_writes(&ours).is_ok());
            assert!(h.blueprint_writes(&ours).is_ok());
            assert!(h.code_host_writes(&ours).is_ok());
            Ok((
                h.caller(),
                [
                    h.ticket_writes(&Actor::Anonymous).err(),
                    h.blueprint_writes(&Actor::Anonymous).err(),
                    h.code_host_writes(&Actor::Anonymous).err(),
                ],
            ))
        })
        .await
        .expect("the pass");
        assert_eq!(answers.0, C);
        for answer in answers.1 {
            assert_eq!(answer, Some(Outcome::Forbidden));
        }
    }

    /// A panic in the pass goes on in the caller.
    #[tokio::test]
    #[should_panic(expected = "the pass panicked")]
    async fn a_panicking_pass_goes_on_in_the_caller() {
        let site = site();
        let _ = blocking(&site, C, |_| -> Got<()> {
            panic!("the pass panicked");
        })
        .await;
    }

    /// `off_runtime` runs a consumer's pass on the blocking pool, a thread
    /// of its own, and says it ran.
    #[tokio::test(flavor = "current_thread")]
    async fn a_pass_off_the_runtime_says_it_ran() {
        let here = thread::current().id();
        let ran = Arc::new(AtomicBool::new(false));
        let told = Arc::clone(&ran);
        let done = off_runtime(Box::new(move || {
            assert_ne!(
                thread::current().id(),
                here,
                "the pass is off the runtime's thread"
            );
            told.store(true, Ordering::SeqCst);
        }))
        .await;
        assert!(done);
        assert!(ran.load(Ordering::SeqCst), "the pass ran");
    }

    /// One pass for a program that is not async: a runtime of its own, the
    /// site built on it, and the pass run as `blocking` runs it.
    #[test]
    fn a_pass_of_a_program_that_is_not_async_answers_on_a_runtime_of_its_own() {
        let world = World::new();
        let made: Arc<dyn tehas_ports::Site> = Arc::new(FakeSite::new(&world));
        on_own_runtime(
            || Ok(Arc::clone(&made) as Arc<dyn tehas_ports::Site>),
            C,
            |h: &Handles| h.tickets(&Actor::Ours(Scope::Read)).map(|_| ()),
        )
        .expect("the pass ran")
        .expect("the handle");
    }

    /// Err when `make` made no site: its why.
    #[test]
    fn a_pass_with_no_site_to_make_answers_its_why() {
        let e = on_own_runtime(
            || Err("no row names it".to_owned()),
            C,
            |_: &Handles| Ok(()),
        );
        assert_eq!(e, Err("no row names it".to_owned()));
    }

    /// The bot id is the id the site gives its own account, as a program
    /// gives it to its sites: the same `me` one pass of `blocking` reads.
    #[tokio::test]
    async fn a_bot_id_is_the_id_the_site_gives_its_own_account() {
        let site = site();
        let me = blocking(&site, C, |h| h.identity(&Actor::Ours(Scope::Read))?.me())
            .await
            .expect("me reads");
        let asked = me
            .id
            .as_ref()
            .and_then(|i| i.as_str().parse::<u64>().ok())
            .expect("the site's account names an id");
        assert_eq!(
            bot_id(&site, C).await,
            Ok((asked, me.login.as_str().to_owned()))
        );
    }

    /// `own_id` is the id of any account that is not a person: the site
    /// cannot always say the kind of its own account, and the question was
    /// asked as the App. None for a person, for no id, for an id that is
    /// no number and for 0.
    #[test]
    fn own_id_is_the_apps_id_whenever_the_account_is_not_a_person() {
        let account = |kind| {
            let mut a = Account::new(Realm::CodeHost, Login::new(FACTORY), kind);
            a.id = Some(AccountId::new("4242"));
            a
        };
        for kind in [AccountKind::Ours, AccountKind::Bot, AccountKind::Unknown] {
            assert_eq!(own_id(&account(kind)), Some(4242), "{kind:?}");
        }
        assert_eq!(own_id(&account(AccountKind::Person)), None, "a person");
        let mut no_id = account(AccountKind::Ours);
        no_id.id = None;
        assert_eq!(own_id(&no_id), None, "no id");
        let mut zero = account(AccountKind::Unknown);
        zero.id = Some(AccountId::new("0"));
        assert_eq!(own_id(&zero), None, "the id 0");
        let mut word = account(AccountKind::Bot);
        word.id = Some(AccountId::new("abc"));
        assert_eq!(own_id(&word), None, "an id that is no number");
    }

    /// A site whose `me` answers `Unknown` with the App's id and login, as
    /// the plugin does: the id and login read all the same, since the
    /// question was asked as the App. The answer is written by hand: no
    /// recording of the plugin's own `me` is in this repository.
    #[tokio::test]
    async fn a_bot_id_of_an_account_whose_kind_the_site_cannot_say_still_reads() {
        let world = World::new().with_account(FACTORY, AccountKind::Unknown, Standing::Write);
        let site: Arc<dyn tehas_ports::Site> = Arc::new(FakeSite::new(&world));
        assert_eq!(
            bot_id(&site, C).await,
            Ok((tehas_ports::fake::FACTORY_ID, FACTORY.to_owned()))
        );
    }

    /// A `me` the site cannot answer comes back as the site answered it,
    /// not as a malformed one: the pass does not hide the outcome.
    #[tokio::test]
    async fn a_bot_id_of_a_site_that_cannot_answer_comes_back_as_it_answered() {
        let world = World::new();
        let faulty: Arc<dyn tehas_ports::Site> = Arc::new(
            Faulty::new(FakeSite::new(&world)).on(Op::Identity(IdentityOp::Me), Fault::Unreachable),
        );
        let e = bot_id(&faulty, C).await;
        assert_eq!(
            e,
            Err(Outcome::Unavailable {
                why: tehas_ports::Passing::Unreachable,
                sent: tehas_ports::Sent::No,
            })
        );
    }

    /// A site as the code host's plugin reads a text from v2.0.1 on, its
    /// marker an opening and `note:`: one in fenced or indented code, or in
    /// a code span on one line, is plain words.
    #[cfg(feature = "testing")]
    fn blind_to_code(text: &str) -> bool {
        let mut fence: Option<&str> = None;
        let mut may_open = true;
        for line in text.split(['\n', '\r']) {
            let bare = line.trim_start_matches([' ', '\t']);
            let lead = &line[..line.len() - bare.len()];
            let indented = lead.contains('\t') || lead.len() >= 4;
            let sign = ["```", "~~~"].into_iter().find(|s| bare.starts_with(s));
            if let Some(open) = fence {
                if !indented && sign == Some(open) {
                    fence = None;
                }
                continue;
            }
            if bare.is_empty() {
                may_open = true;
                continue;
            }
            if !indented && sign.is_some() {
                fence = sign;
                continue;
            }
            if indented && may_open {
                continue;
            }
            may_open = false;
            let ours = |run: &str| {
                run.split("<!--")
                    .skip(1)
                    .any(|after| after.trim_start().starts_with("note:"))
            };
            if line.split('`').step_by(2).any(ours) {
                return true;
            }
        }
        false
    }

    /// Each quote of the table is told as a marker by a site that reads
    /// none in code, and each text that holds none is not. Every row that
    /// fails is named.
    #[cfg(feature = "testing")]
    #[test]
    fn a_marker_quoted_in_code_is_told_as_a_marker() {
        use crate::testing::{quoted, unmarked};
        let marker = "<!-- note:7 -->";
        let mut wrong = Vec::new();
        for (name, text) in quoted(marker) {
            if super::told(blind_to_code, &text) != super::Marked::Yes {
                wrong.push(name);
            }
        }
        for (name, text) in unmarked(marker) {
            if super::told(blind_to_code, &text) != super::Marked::No {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "told wrongly: {wrong:#?}");
    }

    /// A site whose word on the openings is lost cannot tell.
    #[test]
    fn an_answer_lost_at_the_second_question_is_untold() {
        let lost = |text: &str| !text.contains('`');
        assert_eq!(
            super::told(lost, "a `<!-- word -->`"),
            super::Marked::Untold
        );
    }

    /// Each answer over a host's own sockets: a marker, a plain text, the
    /// longest text that may be asked about, and a host that is gone.
    #[cfg(feature = "testing")]
    #[test]
    fn a_marker_a_plain_text_and_a_host_that_is_gone_are_told_apart() {
        let hosts =
            crate::testing::Hosts::of(&[("acme/web", Arc::new(FakeSite::new(&World::new())))]);
        let site = hosts.sites().site("acme/web").expect("the row is there");
        assert_eq!(super::marked(&site, "a note, Park(7)"), super::Marked::Yes);
        assert_eq!(super::marked(&site, "a plain note"), super::Marked::No);
        assert_eq!(
            super::marked(&site, &"a".repeat(super::ASKABLE)),
            super::Marked::No
        );
        let gone = hosts.sites().site("acme/web").expect("the row is there");
        drop(hosts);
        assert_eq!(super::marked(&gone, "a plain note"), super::Marked::Untold);
    }
}
