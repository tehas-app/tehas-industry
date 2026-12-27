//! The adapter's front: `Site`, which makes one realm's handles, its
//! meter's line, `MeterRow`, and `Setup` and `Split`, one site or a site
//! for each role as one setup.

use std::sync::Arc;

use serde::Serialize;

use crate::{
    Account, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites,
    GitRemote, Got, Identity, Join, Links, Mark, Marker, Named, Outcome, Pool, PortName,
    ProjectName, Realm, Refusal, Runs, SitePage, TicketWrites, Tickets, WebLink,
};

/// One realm's supplier for one project. A port it does not serve answers
/// `Refused(Unsupported)` when its handle is asked for. Making a handle
/// can fail before any request: a person whose credential the keyring no
/// longer has, or a given token past its time, is `SignedOut`, and a write
/// handle asked as `Anonymous` is `Forbidden`.
pub trait Site: Send + Sync {
    /// The words of the one project this copy serves, named by the host
    /// before the first handle opens. A host that names none keeps every
    /// web word of the site answering unwired: an empty cite, no link,
    /// the reserved new ticket link, no file named in a text, and no row
    /// in the meter. A host names the project once; what it names a
    /// second time changes nothing, and the words are held as it gives
    /// them.
    fn configure_instance(&self, words: &InstanceWords) {
        let _ = words;
    }
    /// The realms this site serves: a code host serves all three where
    /// issues and tickets come from its own tracker.
    fn realms(&self) -> &[Realm];
    /// A tickets read handle.
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>>;
    /// A tickets write handle.
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>>;
    /// A blueprints read handle.
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>>;
    /// A blueprints write handle.
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>>;
    /// A code host read handle.
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>>;
    /// A code host write handle.
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>>;
    /// The identity of this site's realm.
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>>;
    /// The joined reads. A site that serves all three ports answers it with
    /// one question and owns its cost; a site that does not answers
    /// `refused` of `unsupported`.
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>>;
    /// A runs read handle: the runs of the code host's automation. There
    /// is no runs write handle. A site that does not serve runs answers
    /// `refused` of `unsupported`, before any request.
    fn runs(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Runs + Send>> {
        let _ = (by, caller);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// Calls and points by caller, port and pool, since the site was made.
    fn meter(&self) -> Vec<MeterRow>;
    /// A mark as this site spells it, for terminal, log and MCP text: no
    /// handle and no request, so a caller never writes the site's word
    /// itself. Every mark names a word but an unknown one, and any word
    /// this copy does not know, which name as `""`: they are never written.
    /// In a body, a cite of a mark names it as the site shows it there.
    fn mark_name(&self, mark: &Mark) -> String;
    /// The text a person types to make a marker on this site, for
    /// terminal, log and MCP text: no handle and no request, so a caller
    /// never writes the marker's syntax itself. Not quoted, unlike a cite
    /// of a marker in a body. An unknown, unreadable or bare marker, or one
    /// the adapter's table cannot write, names as `""`, and is never asked.
    /// The table cannot write: a `question` of an unknown kind; a number
    /// over 9 digits as a question's blueprint or turn, a ticket a block
    /// names, or the blueprint of a `park`, `finish`, `millwright` or
    /// `link`; a `declined` question id other than `0` that is not 1 to 19
    /// ASCII digits with no leading zero; a block of other than 1 to 20
    /// tickets named by number; a `ticket-of` or block that names a
    /// ticket of another project; or a project's own marker, which keeps
    /// the port's rule but which the table has no row for: it names as
    /// `""`, and a component without a text for it answers a write of one
    /// `refused` of `unsupported`. A `ticket-of` takes any ticket key of
    /// this project. A component that writes no marker
    /// answers an empty text for each.
    fn marker_text(&self, marker: &Marker) -> String {
        let _ = marker;
        String::new()
    }
    /// The items `text` names, in the order they stand: by whole address,
    /// or in this site's own short form. The text is read whole or not at
    /// all, and nothing of a named item is asked of the supplier: a name
    /// may name nothing. A text inside code names nothing.
    fn names_in(&self, text: &str) -> Vec<Named> {
        self.read_names(text).unwrap_or_default()
    }
    /// The items `text` names, as `names_in` gives them, with the truth
    /// of a failure beside them. An `Err` is the reading itself failing:
    /// a socket that broke, a component that trapped, a call cut. An
    /// `Ok`, even of an empty list, is the site's answer: the site named
    /// nothing.
    fn read_names(&self, text: &str) -> Got<Vec<Named>>;
    /// The project a git remote names on this site's host; None for a
    /// remote of any other host.
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        let _ = remote;
        None
    }
    /// The address of a page; None for a page the site has not, or a filter
    /// its page cannot say. Made from what the adapter is set to, never from
    /// an answer of the site or from a text. None where it cannot be made
    /// without a request: the adapter never sends one.
    fn page(&self, page: &SitePage) -> Option<WebLink> {
        self.read_page(page).unwrap_or(None)
    }
    /// The address of a page, as `page` gives it, with the truth of a
    /// failure beside it. An `Err` is the reading itself failing: a
    /// socket that broke, a component that trapped, a call cut. An
    /// `Ok`, even of a None, is the site's answer: the site has no such
    /// page.
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>>;
    /// Whether `text` holds a marker of ours in any form, so it may not
    /// be written out as it stands. True where the site cannot tell.
    fn holds_marker(&self, text: &str) -> bool {
        let _ = text;
        true
    }
    /// The address git records for this account's commits; None where the
    /// site has no rule for one.
    fn commit_email(&self, who: &Account) -> Option<String> {
        let _ = who;
        None
    }
    /// The same site, with the same meter, kept reads, tokens and
    /// sign-in, whose handles have a deadline: at or past `until`, every
    /// call answers `Unavailable { why: Timeout, sent: No }` without
    /// sending, and no retry, wait or page runs past it. A handle made
    /// before keeps its own deadline. A view of a view keeps the earlier
    /// of the two deadlines. Every call means every one: a token kept or
    /// given is not answered either. A caller that must stop by a time
    /// makes its handles from this view.
    fn until(&self, until: At) -> Arc<dyn Site>;
}

/// Forwards every method. A method added to `Site` after the freeze, with
/// its default body, is forwarded here too, or an `Arc` of a site that
/// answers it would answer the default.
impl<T: Site + ?Sized> Site for Arc<T> {
    fn realms(&self) -> &[Realm] {
        (**self).realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        (**self).tickets(by, caller)
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        (**self).ticket_writes(by, caller)
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        (**self).blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        (**self).blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        (**self).code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        (**self).code_host_writes(by, caller)
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        (**self).identity(by, caller)
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        (**self).board(by, caller)
    }
    fn runs(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Runs + Send>> {
        (**self).runs(by, caller)
    }
    fn meter(&self) -> Vec<MeterRow> {
        (**self).meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        (**self).mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        (**self).marker_text(marker)
    }
    fn names_in(&self, text: &str) -> Vec<Named> {
        (**self).names_in(text)
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        (**self).read_names(text)
    }
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        (**self).project_of(remote)
    }
    fn page(&self, page: &SitePage) -> Option<WebLink> {
        (**self).page(page)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        (**self).read_page(page)
    }
    fn holds_marker(&self, text: &str) -> bool {
        (**self).holds_marker(text)
    }
    fn commit_email(&self, who: &Account) -> Option<String> {
        (**self).commit_email(who)
    }
    fn configure_instance(&self, words: &InstanceWords) {
        (**self).configure_instance(words)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        (**self).until(until)
    }
}

/// What the host says of the one project this component serves. The
/// component builds its web words from these: the cite of an item, its
/// page, the page that files a ticket, the files a text links to on the
/// site's own store, and the meter. It holds them as the host gives
/// them, and reads no word of its own into one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct InstanceWords {
    /// The repository's owner, as the host spells it.
    pub owner: String,
    /// The repository's name, as the host spells it.
    pub name: String,
}

/// One line of the meter.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[non_exhaustive]
pub struct MeterRow {
    /// Who made the calls.
    pub caller: Caller,
    /// The port they were to.
    pub port: PortName,
    /// The budget they drew on.
    pub pool: Pool,
    /// How many calls.
    pub calls: u32,
    /// How many points the site counted for them.
    pub points: u32,
}

new!(
    MeterRow {
        caller: Caller,
        port: PortName,
        pool: Pool
    },
    calls,
    points
);

/// A setup: one site, or a site for each role. The one thing a program's
/// wiring hands its callers.
pub enum Setup {
    /// One site serves every port.
    One(Arc<dyn Site>),
    /// A site for each role.
    Split(Split),
}

/// A site for each role as one setup, and the links between their items.
/// A site that serves several roles is named for each.
pub struct Split {
    /// The site of the code host realm.
    pub code_host: Arc<dyn Site>,
    /// The site of the issues realm: blueprints.
    pub issues: Arc<dyn Site>,
    /// The site of the ticket realm.
    pub tickets: Arc<dyn Site>,
    /// Which blueprints each ticket has.
    pub links: Arc<dyn Links>,
}

impl Setup {
    fn site_of(&self, realm: Realm) -> &dyn Site {
        match (self, realm) {
            (Setup::One(site), _) => site.as_ref(),
            (Setup::Split(split), Realm::CodeHost) => split.code_host.as_ref(),
            (Setup::Split(split), Realm::Issues) => split.issues.as_ref(),
            (Setup::Split(split), Realm::Tickets) => split.tickets.as_ref(),
        }
    }

    /// A tickets read handle, from the site of the ticket realm.
    pub fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.site_of(Realm::Tickets).tickets(by, caller)
    }

    /// A tickets write handle, from the site of the ticket realm.
    pub fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.site_of(Realm::Tickets).ticket_writes(by, caller)
    }

    /// A blueprints read handle, from the site of the issues realm.
    pub fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.site_of(Realm::Issues).blueprints(by, caller)
    }

    /// A blueprints write handle, from the site of the issues realm.
    pub fn blueprint_writes(
        &self,
        by: &Actor,
        caller: Caller,
    ) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.site_of(Realm::Issues).blueprint_writes(by, caller)
    }

    /// A code host read handle, from the code host's site.
    pub fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.site_of(Realm::CodeHost).code_host(by, caller)
    }

    /// A code host write handle, from the code host's site.
    pub fn code_host_writes(
        &self,
        by: &Actor,
        caller: Caller,
    ) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.site_of(Realm::CodeHost).code_host_writes(by, caller)
    }

    /// A runs read handle, from the code host's site.
    pub fn runs(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Runs + Send>> {
        self.site_of(Realm::CodeHost).runs(by, caller)
    }

    /// The identity of a realm, from that realm's site. A realm the site
    /// does not serve is `Refused(Unsupported)`.
    pub fn identity(
        &self,
        realm: Realm,
        by: &Actor,
        caller: Caller,
    ) -> Got<Box<dyn Identity + Send>> {
        let site = self.site_of(realm);
        if !site.realms().contains(&realm) {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        site.identity(by, caller)
    }

    /// A mark as the site of `realm` spells it: a ticket's marks are the
    /// ticket realm's words, a change's the code host's.
    pub fn mark_name(&self, realm: Realm, mark: &Mark) -> String {
        self.site_of(realm).mark_name(mark)
    }

    /// A marker as the site of `realm` writes it, by `Site::marker_text`.
    pub fn marker_text(&self, realm: Realm, marker: &Marker) -> String {
        self.site_of(realm).marker_text(marker)
    }

    /// The same setup, every site of it seen through `Site::until`: each
    /// handle it makes answers `Unavailable { why: Timeout, sent: No }` at
    /// or past `until`, without sending.
    pub fn until(&self, until: At) -> Setup {
        match self {
            Setup::One(site) => Setup::One(site.until(until)),
            Setup::Split(split) => Setup::Split(Split {
                code_host: split.code_host.until(until),
                issues: split.issues.until(until),
                tickets: split.tickets.until(until),
                links: Arc::clone(&split.links),
            }),
        }
    }

    /// `One`: the site's own board. `Split`: a `Join` over the handles of
    /// each role's site.
    pub fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        match self {
            Setup::One(site) => site.board(by, caller),
            Setup::Split(split) => Ok(Box::new(Join {
                tickets: split.tickets.tickets(by, caller)?,
                blueprints: split.issues.blueprints(by, caller)?,
                code_host: split.code_host.code_host(by, caller)?,
                links: Arc::clone(&split.links),
            })),
        }
    }
}

/// What one reading of the site said of one whole address. The port reads
/// a text whole or not at all and answers the same empty list for a failed
/// reading as for a text that names nothing, so the reading's maker keeps
/// the two apart for its callers where it can: a reading that named
/// nothing of a text that holds addresses is `Unread`, never a no item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkRead {
    /// The site read the text and named the item the address stands for.
    Named(Named),
    /// The address names no item the site reads back: it is no whole
    /// address at all, or the site read the text whole and named nothing
    /// of it. A no item, judged.
    NoItem,
    /// The site's reading of the text came back with nothing to say for
    /// any address of it and may have failed: the address is not judged
    /// as filed anywhere, and the next ask in the poll asks the site
    /// again. Nothing of it is cached.
    Unread,
}

/// What one reading of the site says of a list of whole addresses, in
/// their order: the addresses asked as one text, each judged by where the
/// reading put its name. A closing slash is no word of the address. An
/// address that is no whole address answers `NoItem` with no reading
/// asked; a reading that failed answers `Unread` for every address it
/// owed, and is never kept as the site naming nothing.
pub fn read_links(site: &dyn Site, urls: &[String]) -> Vec<LinkRead> {
    let parts: Vec<Option<String>> = urls
        .iter()
        .map(|u| {
            WebLink::new(u.trim_end_matches('/'))
                .ok()
                .map(|l| l.as_str().to_string())
        })
        .collect();
    let joined = parts
        .iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<&str>>()
        .join("\n");
    let names = if joined.is_empty() {
        Ok(Vec::new())
    } else {
        site.read_names(&joined)
    };
    // The reading itself failing is no answer of a site that named
    // nothing: the addresses it owed stay unread for the next ask.
    let names = match names {
        Ok(names) => names,
        Err(_) => {
            return parts
                .iter()
                .map(|p| match p {
                    Some(_) => LinkRead::Unread,
                    None => LinkRead::NoItem,
                })
                .collect();
        }
    };
    let mut out = Vec::new();
    let mut at = 0usize;
    for part in parts {
        let Some(text) = part else {
            out.push(LinkRead::NoItem);
            continue;
        };
        let len = text.len();
        let hit = names
            .iter()
            .find(|n| n.at as usize == at && usize::try_from(n.len).is_ok_and(|l| l == len));
        out.push(hit.map_or(LinkRead::NoItem, |n| LinkRead::Named(n.clone())));
        at += len + 1;
    }
    out
}
