// serve-fake: the fake provider of the shell tests, served over the real
// caller sockets (docs/specs/2026-12-riphub-test-moves.md 3.7). It answers
// the ports from the fakes of tehas-ports, so a shell test proves the bash
// around a program while the program settles its reads on the operator's
// site as it does on a host. It is a program for tests alone: it is in no
// package, no install list and no unit, and the packed list of
// console/xtask/src/pack.rs names none of it.
//
// Usage:
//   serve_fake <world.json> <dir>   bind the five caller sockets in dir,
//                                   answer them from the world read from
//                                   the file, and when the caller's end of
//                                   standard input ends write asked.json
//                                   and writes.json into dir and stop
//
// The world file seeds the fake with the pieces a shell test asks for:
// "tickets" (numbered items with a title, a text, the marks they carry
// as the port names them, and, for a closed one, the reason), "changes"
// (numbered items with a title, which the items' question answers as
// changes), "faults" (each one a method of the tickets port, "what_is",
// "ticket", "marks" or "ensure_mark", answered with "server", "timed_out"
// or "unreachable") and "accounts" (each login with the user id the site
// gives it, or null for no account of that login; the record of ids reads
// those numbers through the identity port, as a host's plugin gives them).
// A number it names nowhere is no item, as a site answers a missing issue.
//
// The "cred" object answers the credential port, the three calls of the
// setup: "groups" names the logins an is-group call answers as groups,
// "app_id", "app_login" and "app_on" (the owners it is installed on) are
// the App's facts, and "made_id",
// "made_login" and "made_key" (with "made_client_id" and
// "made_client_secret" where the answer carries a client) are the answer
// of an app-made call. A call whose answer the file holds nowhere is
// refused as a host that knows no answer refuses it (tehas-app/
// tehas-factory#5240).
//
// The evidence: asked.json holds one line per call the fake was handed,
// its method named, the item it named where it named one, the actor it
// acted as, whether it went out, and what it would have written; it is
// what proves a read asked and a refusal asked nothing. writes.json holds
// the writes of the world, which a read-only law keeps empty. Beside
// them, when TEHAS_TEST_SERVE_CRED_FILE names a path, every call of the
// credential port is appended to that file the moment it is asked, its
// method's word alone (app, is-group, mint, signed-in, app-made) and
// never a value: it is what proves a spent address asked no made app
// (tehas-app/tehas-factory#5240).
//
// Exit statuses: 0 when both files are written; 64 for an argument that
// is not the two named paths; 1 when a file cannot be read or written,
// when the world names a method or a fault that is none of ours, or when
// the sockets cannot bind.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use tehas_ports::fake::{Call, FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{Actor, CloseReason, Item, Mark, Write};

/// A ticket as the world file seeds it.
#[derive(Deserialize)]
struct Ticket {
    /// Its title.
    title: String,
    /// Its text, as the site holds it.
    text: String,
    /// Why it is closed: "done". Absent means open.
    #[serde(default)]
    closed: Option<String>,
    /// The marks it carries, each as the port names it: {"type":"Act",
    /// "value":"Pause"}. Absent means the ticket carries none.
    #[serde(default)]
    marks: Vec<Mark>,
}

/// A change as the world file seeds it.
#[derive(Deserialize)]
struct Change {
    /// Its title.
    title: String,
}

/// One fault of the world file: a method of the tickets port answered
/// with a fault, in place of the world's own answer.
#[derive(Deserialize)]
struct FaultSpec {
    /// The method: "what_is" or "ticket".
    op: String,
    /// The fault: "server", "timed_out" or "unreachable", the three a
    /// read answers with its own words (console/src/start.rs not_read).
    fault: String,
}

/// The world a test seeds.
#[derive(Deserialize)]
struct Given {
    /// The tickets, by number.
    #[serde(default)]
    tickets: BTreeMap<u64, Ticket>,
    /// The changes, by number.
    #[serde(default)]
    changes: BTreeMap<u64, Change>,
    /// The faults to arm on the way to the fake; none when absent.
    #[serde(default)]
    faults: Vec<FaultSpec>,
    /// The accounts the site answers with: each login with the user id
    /// the site gives it, or null for no account of that login. A login
    /// the file names nowhere is the fake's own answer.
    #[serde(default)]
    accounts: BTreeMap<String, Option<u64>>,
    /// The answers of the credential port, the three calls of the setup.
    #[serde(default)]
    cred: Cred,
}

/// The credential answers of the world file (tehas-app/tehas-factory#5240).
#[derive(Deserialize, Default)]
#[serde(default)]
struct Cred {
    /// The logins an is-group call answers as groups.
    groups: Vec<String>,
    /// The App's own account, as the facts of an app call give it.
    app_id: Option<String>,
    app_login: Option<String>,
    /// The owners the App is installed on, as the facts of an app call
    /// give them: the setup's wait for the installation reads them.
    app_on: Vec<String>,
    /// The answer of an app-made call: the new app, its bot and its key,
    /// and the client where the answer carries one.
    made_id: Option<String>,
    made_login: Option<String>,
    made_key: Option<String>,
    made_client_id: Option<String>,
    made_client_secret: Option<String>,
}

/// The world file read and parsed, or the line naming what it is not.
fn read_world(path: &str) -> Result<Given, String> {
    let text = std::fs::read_to_string(path).map_err(|why| format!("{path}: {why}"))?;
    serde_json::from_str::<Given>(&text).map_err(|why| format!("{path}: {why}"))
}

/// The world the fake answers from, or the line naming the piece of the
/// file that is none of ours.
fn build(given: &Given) -> Result<World, String> {
    let mut world = World::new();
    for (n, ticket) in &given.tickets {
        let (title, text) = (ticket.title.clone(), ticket.text.clone());
        let reason = match ticket.closed.as_deref() {
            None => None,
            Some("done") => Some(()),
            Some(other) => return Err(format!("no such close reason: {other}")),
        };
        let marks = ticket.marks.clone();
        world = world.ticket(*n, move |spec| {
            let mut spec = spec.title(&title).text(&text);
            if let Some(()) = reason {
                spec = spec.closed(CloseReason::Done);
            }
            for mark in &marks {
                spec = spec.mark(mark.clone());
            }
            spec
        });
    }
    for (n, change) in &given.changes {
        let title = change.title.clone();
        world = world.change(*n, "main", move |spec| spec.title(&title));
    }
    Ok(world)
}

/// The fake of `world`, with the file's faults armed on the way to it.
fn site(given: &Given, world: &World) -> Result<Arc<Faulty<FakeSite>>, String> {
    let mut site = Faulty::new(FakeSite::new(world));
    for spec in &given.faults {
        let op = match spec.op.as_str() {
            "what_is" => TicketsOp::WhatIs,
            "ticket" => TicketsOp::Ticket,
            "marks" => TicketsOp::Marks,
            "ensure_mark" => TicketsOp::EnsureMark,
            other => return Err(format!("no such method: {other}")),
        };
        let fault = match spec.fault.as_str() {
            "server" => Fault::Server { applied: false },
            "timed_out" => Fault::TimeoutMaybe { applied: false },
            "unreachable" => Fault::Unreachable,
            other => return Err(format!("no such fault: {other}")),
        };
        site = site.on(Op::Tickets(op), fault);
    }
    Ok(Arc::new(site))
}

/// The credential desk of the served fake: it answers the three calls the
/// setup makes from the world file and refuses the rest as a host of no
/// upstream does (tehas-app/tehas-factory#5240).
struct ServedCred {
    world: Cred,
    /// Where to append each call's method word the moment it is asked;
    /// nothing when the run named no file (TEHAS_TEST_SERVE_CRED_FILE).
    called: Option<std::path::PathBuf>,
}

impl tehas_adapter_api::credential::CredentialHost for ServedCred {
    fn credential(
        &self,
        _socket: tehas_adapter_api::sockets::Socket,
        method: tehas_adapter_api::credential::Method,
        args: &tehas_adapter_api::credential::Args,
        _for_project: Option<&str>,
        _at: Option<tehas_ports::At>,
        _desk: &tehas_adapter_api::lend::Desk,
    ) -> Result<tehas_adapter_api::frame::Item, tehas_ports::Outcome> {
        use tehas_adapter_api::credential::Method;
        // The call is evidence the moment it is asked, refused answers
        // included: the word of its method alone, never a value.
        if let Some(path) = &self.called {
            use std::io::Write;
            let line = format!("{}\n", method.word());
            let wrote = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut file| file.write_all(line.as_bytes()));
            if let Err(why) = wrote {
                eprintln!("serve-fake: {}: {why}", path.display());
            }
        }
        let w = &self.world;
        match method {
            Method::App => match (&w.app_id, &w.app_login) {
                (Some(id), Some(login)) => {
                    let mut account = tehas_ports::Account::new(
                        tehas_ports::Realm::CodeHost,
                        tehas_ports::Login::new(login),
                        tehas_ports::AccountKind::Bot,
                    );
                    account.id = Some(tehas_ports::AccountId::new(id.clone()));
                    let on = w.app_on.iter().map(tehas_ports::Login::new).collect();
                    let mut facts = tehas_ports::AppFacts::new(account, Vec::new(), on);
                    facts.here = true;
                    Ok(tehas_adapter_api::credential::end_app(&facts))
                }
                _ => Err(tehas_ports::Outcome::NotFound),
            },
            Method::IsGroup => Ok(tehas_adapter_api::frame::Item::Bool(
                args.name
                    .as_deref()
                    .is_some_and(|n| w.groups.iter().any(|g| g == n)),
            )),
            Method::AppMade => match (&w.made_id, &w.made_login, &w.made_key) {
                (Some(id), Some(login), Some(key)) => {
                    let mut made = tehas_ports::AppMade::new(
                        id.clone(),
                        tehas_ports::Login::new(login),
                        tehas_ports::Secret::new(key.clone()),
                    );
                    made.client = match (&w.made_client_id, &w.made_client_secret) {
                        (Some(id), Some(secret)) => Some(tehas_ports::Client::new(
                            id.clone(),
                            tehas_ports::Secret::new(secret.clone()),
                        )),
                        _ => None,
                    };
                    Ok(tehas_adapter_api::credential::end_app_made(&made))
                }
                _ => Err(tehas_ports::Outcome::NotFound),
            },
            _ => Err(tehas_ports::Outcome::Forbidden),
        }
    }
}

/// The identity of the served fake: the fake's own, save that a login the
/// world gave an id answers account-by-login with that number, as a host's
/// plugin answers the provider's user ids. A login the world gave null is
/// no account; one the world names nowhere is the fake's own answer. The
/// record of ids reads through here, so the install settles those reads on
/// the served child as it does on a host.
struct ServedIdentity {
    inner: Box<dyn tehas_ports::Identity + Send>,
    accounts: Arc<BTreeMap<String, Option<u64>>>,
}

impl tehas_ports::Reports for ServedIdentity {
    fn take_reports(&mut self) -> tehas_ports::Got<Vec<tehas_ports::Report>> {
        self.inner.take_reports()
    }
}

impl tehas_ports::Identity for ServedIdentity {
    fn me(&mut self) -> tehas_ports::Got<tehas_ports::Account> {
        self.inner.me()
    }

    fn standing(
        &mut self,
        who: &tehas_ports::AccountId,
    ) -> tehas_ports::Got<tehas_ports::Standing> {
        self.inner.standing(who)
    }

    fn account_by_login(
        &mut self,
        login: &tehas_ports::Login,
    ) -> tehas_ports::Got<tehas_ports::Account> {
        match self.accounts.get(login.as_str()) {
            Some(Some(id)) => {
                let mut account = tehas_ports::Account::new(
                    tehas_ports::Realm::CodeHost,
                    login.clone(),
                    tehas_ports::AccountKind::Person,
                );
                account.id = Some(tehas_ports::AccountId::new(id.to_string()));
                Ok(account)
            }
            Some(None) => Err(tehas_ports::Outcome::NotFound),
            None => self.inner.account_by_login(login),
        }
    }

    fn assignable(&mut self, who: &tehas_ports::AccountId) -> tehas_ports::Got<bool> {
        self.inner.assignable(who)
    }
}

/// The site the fake serves: the world's fake, with its identity read
/// through the accounts the world named. Every other read is the fake's
/// own answer, and every call the same one the fake records.
struct ServedSite {
    inner: Arc<dyn tehas_ports::Site>,
    accounts: Arc<BTreeMap<String, Option<u64>>>,
}

impl tehas_ports::Site for ServedSite {
    fn configure_instance(&self, words: &tehas_ports::InstanceWords) {
        self.inner.configure_instance(words);
    }

    fn realms(&self) -> &[tehas_ports::Realm] {
        self.inner.realms()
    }

    fn tickets(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Tickets + Send>> {
        self.inner.tickets(by, caller)
    }

    fn ticket_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::TicketWrites + Send>> {
        self.inner.ticket_writes(by, caller)
    }

    fn blueprints(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Blueprints + Send>> {
        self.inner.blueprints(by, caller)
    }

    fn blueprint_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, caller)
    }

    fn code_host(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHost + Send>> {
        self.inner.code_host(by, caller)
    }

    fn code_host_writes(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::CodeHostWrites + Send>> {
        self.inner.code_host_writes(by, caller)
    }

    fn identity(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Identity + Send>> {
        Ok(Box::new(ServedIdentity {
            inner: self.inner.identity(by, caller)?,
            accounts: Arc::clone(&self.accounts),
        }))
    }

    fn board(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Board + Send>> {
        self.inner.board(by, caller)
    }

    fn runs(
        &self,
        by: &tehas_ports::Actor,
        caller: tehas_ports::Caller,
    ) -> tehas_ports::Got<Box<dyn tehas_ports::Runs + Send>> {
        self.inner.runs(by, caller)
    }

    fn meter(&self) -> Vec<tehas_ports::MeterRow> {
        self.inner.meter()
    }

    fn mark_name(&self, mark: &Mark) -> String {
        self.inner.mark_name(mark)
    }

    fn marker_text(&self, marker: &tehas_ports::Marker) -> String {
        self.inner.marker_text(marker)
    }

    fn read_names(&self, text: &str) -> tehas_ports::Got<Vec<tehas_ports::Named>> {
        self.inner.read_names(text)
    }

    fn project_of(&self, remote: &tehas_ports::GitRemote) -> Option<tehas_ports::ProjectName> {
        self.inner.project_of(remote)
    }

    fn read_page(
        &self,
        page: &tehas_ports::SitePage,
    ) -> tehas_ports::Got<Option<tehas_ports::WebLink>> {
        self.inner.read_page(page)
    }

    fn holds_marker(&self, text: &str) -> bool {
        self.inner.holds_marker(text)
    }

    fn commit_email(&self, who: &tehas_ports::Account) -> Option<String> {
        self.inner.commit_email(who)
    }

    fn until(&self, until: tehas_ports::At) -> Arc<dyn tehas_ports::Site> {
        Arc::new(ServedSite {
            inner: self.inner.until(until),
            accounts: Arc::clone(&self.accounts),
        })
    }
}

/// The method of a call, as asked.json names it: the port, lower case,
/// the method, as its enum names it: "tickets:WhatIs".
fn said(op: &Op) -> String {
    let given = serde_json::to_value(op).expect("a method is a word");
    match &given {
        Value::Object(one) => match one.iter().next() {
            Some((port, Value::String(method))) => format!("{}:{method}", port.to_lowercase()),
            _ => given.to_string(),
        },
        _ => given.to_string(),
    }
}

/// What a call was: its method, its item, its actor, its going out, and
/// the write it carried, as the fakes give each.
#[derive(Serialize)]
struct Asked<'a> {
    op: String,
    item: &'a Option<Item>,
    by: &'a Actor,
    sent: bool,
    write: &'a Option<Write>,
}

impl<'a> From<&'a Call> for Asked<'a> {
    fn from(call: &'a Call) -> Self {
        Asked {
            op: said(&call.op),
            item: &call.item,
            by: &call.by,
            sent: call.sent,
            write: &call.write,
        }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().collect();
    if words.len() != 3 {
        eprintln!("usage: serve_fake <world.json> <dir>");
        return ExitCode::from(64);
    }
    let given = match read_world(&words[1]) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("serve-fake: {why}");
            return ExitCode::from(1);
        }
    };
    let world = match build(&given) {
        Ok(world) => world,
        Err(why) => {
            eprintln!("serve-fake: {why}");
            return ExitCode::from(1);
        }
    };
    let site = match site(&given, &world) {
        Ok(site) => site,
        Err(why) => {
            eprintln!("serve-fake: {why}");
            return ExitCode::from(1);
        }
    };
    let dir = Path::new(&words[2]);
    let served_site: Arc<dyn tehas_ports::Site> = Arc::new(ServedSite {
        inner: Arc::clone(&site) as Arc<dyn tehas_ports::Site>,
        accounts: Arc::new(given.accounts.clone()),
    });
    // The credential desk of the world stands beside the site on every
    // socket, so the setup's child can ask it as a host does.
    let cred = Arc::new(ServedCred {
        world: given.cred,
        called: std::env::var_os("TEHAS_TEST_SERVE_CRED_FILE").map(std::path::PathBuf::from),
    });
    let bound = match tehas_adapter_api::sockets::bind(dir) {
        Ok(bound) => bound,
        Err(why) => {
            eprintln!("serve-fake: {}: {why}", dir.display());
            return ExitCode::from(1);
        }
    };
    for (socket, listener) in bound.into_bound() {
        let site = Arc::clone(&served_site);
        let cred = Arc::clone(&cred);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let desk = tehas_adapter_api::lend::Desk::new(tehas_adapter_api::lend::RENEW);
                tehas_adapter_api::serve::answer_credentials(
                    stream,
                    socket,
                    site.as_ref(),
                    &desk,
                    None,
                    Some(cred.as_ref()),
                );
            }
        });
    }
    // The sockets stand: the suite may start its programs against them.
    if let Err(why) = std::fs::write(dir.join("ready"), "ready\n") {
        eprintln!("serve-fake: {}: {why}", dir.display());
        return ExitCode::from(1);
    }
    // Hold until the caller ends the run: the evidence is of the whole
    // case, so it is written when its standard input ends.
    let mut given_away = Vec::new();
    if let Err(why) = std::io::stdin().read_to_end(&mut given_away) {
        eprintln!("serve-fake: standard input: {why}");
        return ExitCode::from(1);
    }
    let calls = site.asked();
    let asked: Vec<Asked> = calls.iter().map(Asked::from).collect();
    let evidence = [
        ("asked.json", serde_json::to_vec_pretty(&asked)),
        ("writes.json", serde_json::to_vec_pretty(&world.wrote())),
    ];
    for (name, bytes) in evidence {
        let bytes = bytes.expect("evidence writes itself");
        if let Err(why) = std::fs::write(dir.join(name), bytes) {
            eprintln!("serve-fake: {}: {why}", dir.display());
            return ExitCode::from(1);
        }
    }
    // The threads hold the sockets open to the end of the process: the
    // evidence files outlive the serving here, and the suite clears the
    // directory with its scratch.
    ExitCode::SUCCESS
}
