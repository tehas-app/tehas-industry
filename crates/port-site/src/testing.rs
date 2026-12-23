//! The test host: each given site behind real sockets in a folder of its
//! own, beside a rows file that names its repositories, so a test drives
//! a program over the same sockets a host's adapter answers (DS2, 3.10).
//! For dev-dependencies alone: no program builds this module, and no
//! test of a released binary binds a socket.

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use sha2::{Digest, Sha256};
use tehas_adapter_api::credential::CredentialHost;
use tehas_adapter_api::lend::{BotId, Desk, RENEW};
use tehas_adapter_api::serve::answer_credentials;
use tehas_ports::{
    Account, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites,
    GitRemote, Got, Identity, Mark, Marker, MeterRow, Named, ProjectName, Realm, Site, SitePage,
    TicketWrites, Tickets, WebLink,
};

use crate::sites::Sites;

/// Texts that quote `marker`, a comment as it is written, each with the
/// name of its case: in every shape of code a site may read as plain words.
/// None may be written out.
pub fn quoted(marker: &str) -> Vec<(&'static str, String)> {
    let words = marker
        .trim_start_matches("<!--")
        .trim_end_matches("-->")
        .trim();
    [
        ("bare", "M"),
        ("fence of backticks", "```\nM\n```\n"),
        ("fence of tildes", "~~~\nM\n~~~\n"),
        ("fence with a word", "```text\nM\n```\n"),
        ("fence left open", "```\nM"),
        ("fence, indented marker", "```\n    M\n```\n"),
        ("fence of tildes, tabbed marker", "~~~\n\tM\n~~~\n"),
        (
            "fence with CRLF, indented marker",
            "```\r\n    M\r\n```\r\n",
        ),
        ("fence with lone CR, indented marker", "```\r    M\r```\r"),
        ("fence, empty line, marker", "```\n\nM\n```\n"),
        ("fence, empty line, indented marker", "```\n\n    M\n```\n"),
        ("fence inside a longer fence", "````\n```\nM\n```\n````\n"),
        ("span", "see `M` there"),
        ("span of two signs", "see ``M`` there"),
        ("span after four spaces", "a note\n\n    `M`\n"),
        ("four spaces at the start", "    M"),
        ("paragraph, empty line, four spaces", "a note\n\n    M\n"),
        ("paragraph, empty line, tab", "a note\n\n\tM\n"),
        ("paragraph, empty line, spaces and tab", "a note\n\n  \tM\n"),
        ("indented with CRLF", "a note\r\n\r\n    M\r\n"),
        ("indented with lone CR", "a note\r\r    M\r"),
        ("later on an indented line", "a note\n\n    log: M\n"),
        ("list item, empty line, indented", "- an item\n\n    M\n"),
        ("list sign, then code", "-     M\n"),
        ("list sign on an indented line", "a note\n\n    - M\n"),
        ("quote sign, then code", ">     M\n"),
        ("quote sign on an indented line", "a note\n\n    > M\n"),
        ("quoted fence", "> ```\n> M\n> ```\n"),
        ("HTML block", "<pre>\n\n    M\n</pre>\n"),
        (
            "indented, words on the next line",
            "a note\n\n    <!--\n    W -->\n",
        ),
        (
            "indented, no space in the opening",
            "a note\n\n    <!--W-->\n",
        ),
        ("indented, never closed", "a note\n\n    <!-- W"),
        (
            "indented, signs after the words",
            "a note\n\n    <!-- W` ~ -->\n",
        ),
        (
            "indented after another comment",
            "a note\n\n    <!-- a --> M\n",
        ),
        (
            "indented inside another comment",
            "a note\n\n    <!-- <!-- W -->\n",
        ),
        (
            "a report that quotes a report",
            "Seen in the log.\n\n## Log\n\n```\n\n    M\n```\n\nTwice.\n",
        ),
    ]
    .into_iter()
    .map(|(name, text)| (name, text.replace('M', marker).replace('W', words)))
    .collect()
}

/// Texts with no marker, most of them with code, each with the name of its
/// case. The words of `marker` with no opening before them are none in
/// code. Each may be written out.
pub fn unmarked(marker: &str) -> Vec<(&'static str, String)> {
    let words = marker
        .trim_start_matches("<!--")
        .trim_end_matches("-->")
        .trim();
    [
        ("nothing", ""),
        ("plain words", "a plain note"),
        ("plain fence", "```\nlet x = 1;\n```\n"),
        ("plain span", "a `word` here"),
        (
            "plain indented code",
            "a note\n\n    let x = 1;\n\tlet y = 2;\n",
        ),
        ("plain comment", "<!-- a plain note -->"),
        (
            "plain comment in a fence",
            "```\n<!-- a plain note -->\n```\n",
        ),
        (
            "plain comment in indented code",
            "a note\n\n    <!-- a plain note -->\n",
        ),
        ("empty comment", "a note\n\n    <!---->\n    <!--"),
        ("words alone in a span", "write `W` there"),
        ("words alone in a fence", "```\nW\n```\n"),
        ("words alone in indented code", "a note\n\n    W\n"),
        (
            "words alone in code beside a comment",
            "<!-- a -->\n\nwrite `W` there\n",
        ),
        (
            "words after a plain comment in code",
            "```\n<!-- a --> W\n```\n",
        ),
    ]
    .into_iter()
    .map(|(name, text)| (name, text.replace('W', words)))
    .collect()
}

/// What a row's console answers the credential port with: the host's own
/// answer to `signed_in` and the rest, as a test hands it.
pub type Credential = Arc<dyn CredentialHost>;

/// A row's site as a real adapter serves it: whose the App's own account is
/// hangs on the id the caller names with each open. The fake site answers
/// its own account as the App's whoever asks, so a program that never gives
/// its sites the id reads right there and wrong on a host.
#[derive(Clone)]
pub struct ById {
    /// The id of the App's bot account.
    pub id: u64,
    /// Answers a caller that names `id`.
    pub named: Arc<dyn Site>,
    /// Answers every other caller.
    pub unnamed: Arc<dyn Site>,
}

/// The site one connection is answered from, made with its desk.
type Served = Arc<dyn Fn(&Desk) -> Arc<dyn Site> + Send + Sync>;

/// One `Site` per repository, served on the sockets of its row.
pub struct Hosts {
    /// The folder: its rows file and each row's sockets. Removed on drop.
    dir: PathBuf,
    /// The accept threads of each row's sockets; the sockets go with the
    /// folder when this guard goes.
    _threads: Vec<std::thread::JoinHandle<()>>,
}

impl Hosts {
    /// Serve each `(&str, site)` pair as the repository names it: a
    /// folder of its own, one served host per repository, and a rows
    /// file naming them all. The console answers no credential call.
    pub fn of(repos: &[(&str, Arc<dyn Site>)]) -> Hosts {
        Hosts::build(plain(repos), None)
    }

    /// As [`Hosts::of`], with the credential port of every row answered
    /// from `cred`: the row's own host trades a finished sign-in, as on a
    /// real host, where `signin/exchange` stands on the adapter listener
    /// alone (I-P15b). The rest of the calls are the served site's.
    pub fn with_credential(repos: &[(&str, Arc<dyn Site>)], cred: Credential) -> Hosts {
        Hosts::build(plain(repos), Some(cred))
    }

    /// As [`Hosts::of`], each row answered by the id its caller names
    /// ([`ById`]), and the credential port from `cred` where one is given.
    pub fn by_id(repos: &[(&str, ById)], cred: Option<Credential>) -> Hosts {
        let rows = repos.iter().map(|(repo, row)| {
            let row = row.clone();
            let served: Served = Arc::new(move |desk| {
                Arc::new(Told {
                    row: row.clone(),
                    bot: desk.bot(),
                })
            });
            (*repo, served)
        });
        Hosts::build(rows.collect(), cred)
    }

    fn build(repos: Vec<(&str, Served)>, cred: Option<Credential>) -> Hosts {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ih-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // No group or other may write the folder: the sockets refuse it
        // otherwise, whatever the umask.
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
            .create(&dir)
            .expect("the host folder is made");
        let mut threads = Vec::new();
        let mut rows = Vec::with_capacity(repos.len());
        for (repo, site) in repos {
            let id = row_id(repo);
            let sock = dir.join(&id).join("sock");
            std::fs::create_dir_all(&sock).expect("the row's folder");
            std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o700))
                .expect("the row's folder is closed");
            // Each socket of the row answered on its own threads, as the
            // adapter host's accept loop does: one connection, one
            // thread, one desk. The socket's own table decides what it
            // serves; a credential answer goes on the sockets whose
            // table holds the port, as the host's does.
            let bound = tehas_adapter_api::sockets::bind(&sock)
                .expect("the row's sockets bind")
                .into_bound();
            for (socket, listener) in bound {
                let site = Arc::clone(&site);
                let cred = cred.clone();
                threads.push(std::thread::spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let site = Arc::clone(&site);
                        let cred = cred.clone();
                        std::thread::spawn(move || {
                            let desk = Desk::new(RENEW);
                            answer_credentials(
                                stream,
                                socket,
                                site(&desk).as_ref(),
                                &desk,
                                None,
                                cred.as_deref(),
                            );
                        });
                    }
                }));
            }
            rows.push(format!(
                r#"{{"id": "{id}", "place": "host", "repository": "{repo}", "spki": []}}"#
            ));
        }
        std::fs::write(
            dir.join("rows.json"),
            format!(r#"{{"api": 1, "rows": [{}]}}"#, rows.join(", ")),
        )
        .expect("the rows file is written");
        Hosts {
            dir,
            _threads: threads,
        }
    }

    /// The sites of a program aimed at this folder: the rows file here
    /// and the sockets here.
    pub fn sites(&self) -> Sites {
        Sites::at(self.rows_path(), &self.dir).expect("the rows file this host wrote reads")
    }

    /// What a program under test is started with: `--adapter-rows` and
    /// this host's rows file.
    pub fn args(&self) -> Vec<OsString> {
        vec![
            OsString::from("--adapter-rows"),
            self.rows_path().into_os_string(),
        ]
    }

    /// Where the rows file stands.
    pub fn rows_path(&self) -> PathBuf {
        self.dir.join("rows.json")
    }
}

impl Drop for Hosts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Each site served whoever asks.
fn plain<'a>(repos: &[(&'a str, Arc<dyn Site>)]) -> Vec<(&'a str, Served)> {
    let served = |site: &Arc<dyn Site>| -> Served {
        let site = Arc::clone(site);
        Arc::new(move |_| Arc::clone(&site))
    };
    repos
        .iter()
        .map(|(repo, site)| (*repo, served(site)))
        .collect()
}

/// A [`ById`] on one connection: each open is answered by the id the call
/// in flight carries, as the adapter's own shim reads it.
struct Told {
    row: ById,
    bot: Arc<dyn BotId>,
}

impl Told {
    fn site(&self) -> &dyn Site {
        match self.bot.bot_id() {
            Some(id) if id.get() == self.row.id => self.row.named.as_ref(),
            _ => self.row.unnamed.as_ref(),
        }
    }
}

impl Site for Told {
    fn realms(&self) -> &[Realm] {
        self.site().realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.site().tickets(by, caller)
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.site().ticket_writes(by, caller)
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.site().blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.site().blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.site().code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.site().code_host_writes(by, caller)
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.site().identity(by, caller)
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.site().board(by, caller)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.site().meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.site().mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.site().marker_text(marker)
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.site().read_names(text)
    }
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        self.site().project_of(remote)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.site().read_page(page)
    }
    fn holds_marker(&self, text: &str) -> bool {
        self.site().holds_marker(text)
    }
    fn commit_email(&self, who: &Account) -> Option<String> {
        self.site().commit_email(who)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        self.site().until(until)
    }
}

/// The row id of a repository: eight lower case hex digits, the start of
/// the sha256 of `host/<owner>/<name>`, lower case. The test host is the
/// rows' writer here, so it names each row's folder by the same rule the
/// settings' one gives.
fn row_id(repo: &str) -> String {
    let mut sum = Sha256::new();
    sum.update(format!("host/{}", repo.to_lowercase()).as_bytes());
    sum.finalize()
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::{
        Account, AccountId, AccountKind, Actor, GitRemote, Login, Realm, Scope, Site,
    };

    use super::Hosts;
    use crate::callers;
    use crate::pass;

    /// The row id is the eight lower case hex digits the rows rule gives.
    #[test]
    fn the_row_id_is_the_rows_rule() {
        let folder = Hosts::of(&[("acme/web", fake_site())]);
        let file = std::fs::read_to_string(folder.rows_path()).expect("the file");
        assert!(file.starts_with(r#"{"api": 1, "rows": [{"id": "#), "{file}");
        assert!(file.contains(r#""repository": "acme/web""#), "{file}");
        let id: String = file
            .chars()
            .skip(file.find("\"id\": \"").unwrap() + 7)
            .take_while(|c| *c != '"')
            .collect();
        assert_eq!(id.len(), 8, "{id}");
        assert!(
            id.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }

    /// A fake site of a world of its own.
    fn fake_site() -> Arc<dyn Site> {
        Arc::new(FakeSite::new(&World::new()))
    }

    /// A program under test is started with the adapter rows file option.
    #[test]
    fn the_args_name_the_rows_file() {
        let folder = Hosts::of(&[("acme/web", fake_site())]);
        let args = folder.args();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "--adapter-rows");
        assert_eq!(args[1], folder.rows_path().into_os_string());
    }

    /// A pass over a served site reaches the fake through real sockets:
    /// the reads go on the MCP's and the writes on the console's, and a
    /// write asked as a reading scope is forbidden by the socket's port
    /// set, not by the fake.
    #[test]
    fn a_pass_over_the_host_reaches_the_served_fake() {
        let folder = Hosts::of(&[("acme/web", fake_site()), ("acme/api", fake_site())]);
        let sites = folder.sites();
        assert_eq!(
            sites.repositories(),
            vec!["acme/web".to_string(), "acme/api".to_string()]
        );
        // Any case finds the row.
        let site = sites.site("Acme/Web").expect("the row is there");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the runtime");
        rt.block_on(pass::blocking(&site, callers::MILLWRIGHT, |h| {
            let ours = Actor::Ours(Scope::Read);
            assert!(h.tickets(&ours).is_ok(), "the reading socket serves reads");
            let full = Actor::Ours(Scope::Full);
            assert!(h.ticket_writes(&full).is_ok(), "the console serves writes");
            let read = Actor::Ours(Scope::Read);
            assert!(
                h.ticket_writes(&read).is_err(),
                "the reading socket does not serve writes"
            );
            Ok(())
        }))
        .expect("the pass ran");
        rt.block_on(pass::blocking(
            &sites.site("acme/api").expect("the row"),
            callers::HOST,
            |h| h.tickets(&Actor::Ours(Scope::Read)).map(|_| ()),
        ))
        .expect("the second row is served too");
    }

    /// The realms the served host names stand, and the first words of the
    /// host are kept: the same answer comes back from the same sites,
    /// and the bot id is held for the connections made after it.
    #[test]
    fn the_host_words_are_kept_and_the_bot_is_held() {
        let folder = Hosts::of(&[("acme/web", fake_site())]);
        let sites = folder.sites();
        sites.bot(7);
        let site = sites.site("acme/web").expect("the row is there");
        assert!(
            !site.realms().is_empty(),
            "the served host names its realms"
        );
        let mark = tehas_ports::Mark::State(tehas_ports::State::Running);
        let word = site.mark_name(&mark);
        assert!(!word.is_empty(), "the served host gives the word");
        assert_eq!(site.mark_name(&mark), word, "the first answer is kept");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the runtime");
        rt.block_on(pass::blocking(&site, callers::MILLWRIGHT, |h| {
            h.tickets(&Actor::Ours(Scope::Read)).map(|_| ())
        }))
        .expect("the pass ran under the bot id");
    }

    /// The marker question reaches the host from the kept site and from a
    /// pass alike: a marked text is known and a plain one is let through.
    /// With its host gone each answers true, the port's word for a site
    /// that cannot tell.
    #[test]
    fn the_marker_question_is_the_hosts_and_a_host_that_is_gone_refuses() {
        let folder = Hosts::of(&[("acme/web", fake_site())]);
        let sites = folder.sites();
        let site = sites.site("acme/web").expect("the row is there");
        let pass = site.until(tehas_ports::At::new(i64::MAX));
        for (who, s) in [("the site", &site), ("its pass", &pass)] {
            assert!(!s.holds_marker("a plain note"), "{who} lets it through");
            assert!(s.holds_marker("a note, Park(7)"), "{who} knows a marker");
        }
        let gone = Hosts::of(&[("acme/web", fake_site())]);
        let site = gone.sites().site("acme/web").expect("the row is there");
        let pass = site.until(tehas_ports::At::new(i64::MAX));
        drop(gone);
        assert!(site.holds_marker("a plain note"), "no host, no word");
        assert!(pass.holds_marker("a plain note"), "nor from its pass");
        let (ours, who) = asked_of(&World::new());
        for s in [&site, &pass] {
            assert_eq!(s.project_of(&ours), None, "no host, no project");
            assert_eq!(s.commit_email(&who), None, "nor an address");
        }
    }

    /// What the fake site of `world` knows: its own remote and an account.
    fn asked_of(world: &World) -> (GitRemote, Account) {
        let remote = format!("https://fake.test/{}.git", world.project().as_str());
        let mut who = Account::new(Realm::CodeHost, Login::new("jules"), AccountKind::Person);
        who.id = Some(AccountId::new("7"));
        (GitRemote::new(remote).expect("a remote"), who)
    }

    /// A remote's project and an account's commit address are the host's
    /// own words, from the kept site and from a pass alike.
    #[test]
    fn a_remotes_project_and_a_commit_address_are_the_hosts() {
        let world = World::new();
        let (ours, who) = asked_of(&world);
        let other = GitRemote::new("https://fake.test/some/other.git").expect("a remote");
        let folder = Hosts::of(&[("acme/web", Arc::new(FakeSite::new(&world)))]);
        let site = folder.sites().site("acme/web").expect("the row is there");
        let pass = site.until(tehas_ports::At::new(i64::MAX));
        for (from, s) in [("the site", &site), ("its pass", &pass)] {
            assert_eq!(s.project_of(&ours), Some(world.project()), "{from}");
            assert_eq!(s.project_of(&other), None, "{from}");
            assert_eq!(
                s.commit_email(&who).as_deref(),
                Some("jules@fake.test"),
                "{from}"
            );
        }
    }

    /// The kept site serves every question of the process, so a question
    /// asked after the first one's time is answered as the first one was.
    /// No word of a marker is kept, so each ask here reaches the host.
    #[test]
    fn a_question_after_the_first_ones_time_is_still_answered() {
        let folder = Hosts::of(&[("acme/web", fake_site())]);
        let second = std::time::Duration::from_secs(1);
        let site = folder
            .sites()
            .site_of_passes("acme/web", second)
            .expect("the row is there");
        assert!(!site.holds_marker("a plain note"), "the first is answered");
        // Past the second the first question had, whatever part of a
        // second the clock stood at.
        std::thread::sleep(2 * second);
        assert!(!site.holds_marker("a plain note"), "and one after it");
    }
}
