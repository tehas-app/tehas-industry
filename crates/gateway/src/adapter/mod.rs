//! The adapter listener (issue #1773, building): the factories' route to
//! their suppliers, "What an upstream must do" of tehas-factory's operator
//! spec (revision 14, part 10.4), in both its versions: a 2.1 factory
//! speaks version 1 and a 2.2 factory version 2, and the fixed table of
//! [`mint`] serves version 1 on the same code. It is a listener of its own,
//! apart from the pool listener, whose routes and answers it does not
//! touch, and every industry has it: where the settings name
//! `[gateway] adapter_listen`, `adapter_name` and the certificate files,
//! those are used; where they name none, it stands on the gateway's own
//! listen address at port 8481 under the name `adapter.industry.internal`
//! with the certificate industry makes itself, and with no `[gateway]` at
//! all it runs alone on the loopback address, the rows of the host itself
//! being its only clients. It takes mutual TLS alone
//! ([`tls`]): a connection is bound to the one factory whose
//! `adapter_spki` holds its client certificate's key, and to that
//! factory's one repository.
//!
//! The rows file root writes beside that certificate adds to the pins
//! without a restart ([`tls::LivePins`]): each row binds as
//! `industry:<id>` on its own repository, and each made pin of the file's
//! factory list binds as its factory, never as a row. A request looks at
//! the file's time again rather than trusting an earlier read; a client
//! that shows a key the last read did not see reads it again before it is
//! refused; a pin that is gone between the reads ends the connections it
//! stands for, and a file that does not read keeps the old rows and says
//! so. The settings' pins are read again when that file is another one,
//! and root writes it anew with every pull: a pin that is added to
//! `adapter_spki` or taken out of it counts from then on, with no restart.
//! The listener looks for that every few seconds too, with no connection
//! ([`tls::look`]). Settings that cannot be read keep the pins they gave
//! last and are read again after a pause. A pin the
//! settings and the file both claim stops the start.
//! A row speaks version 2 alone, and it is given no raw token but the
//! host's own `read`, the settings repository's files reads and, on the
//! host, those of a repository whose files the settings have it read now
//! ([`mint::Minter::may_raw`]). A pin alone serves no row of the workshop:
//! its project must be one the settings show now ([`shown`]), or its
//! repository one that a factory of the workshop names for the chat's verbs,
//! which is given the agent's word and `read` alone
//! ([`mint::Minter::held`]).
//!
//! A connection carries one request: keep alive is off. Its first line is
//! read before hyper reads it ([`first_line`]), so the gate sees a raw `#`
//! in the target that hyper's parser drops; a line too long or too slow is
//! refused with `400` and `Tehas-Upstream-Error: protocol`, and recorded.
//!
//! Each request goes through the whole gate ([`gate`]), in the version its
//! target names, and one that fails is answered with the status the gate
//! gives. An origin request that passes goes to its destination check
//! ([`destination`]): the origins of the vetted entry, or the factory's own
//! list, `adapter_origins`, where its settings still write one. `person`
//! and `adapter` reach only an origin whose `credential` is true, `none`
//! only one whose `credential` is false, and any other host, in every
//! class, is refused with `403` and `Tehas-Upstream-Error: destination`.
//! One `adapter` request more passes: the read of a file that is public at
//! the supplier, on an exact row of the entry ([`public_file`]). It leaves
//! as a request of `none` does, with no token.
//! A `none` or `person` request that passes is forwarded ([`forward`]),
//! and the supplier's answer, or the upstream's own failure, goes back. A
//! sink call — one whose `Tehas-Port-Method` names `download`, `archive`
//! or `fetch` — rides on as a stream: what the supplier produces goes to
//! the factory as it comes, not as stored pieces.
//!
//! The mint and the sign-in exchange are here again, on the credential
//! port's shape: the listener holds industry's App and its sign-in client
//! in the holder ([`holder`]), mints installation tokens ([`mint`]), signs
//! the App's token for one call at a time, and trades a sign-in's code
//! ([`signin`]). An `adapter` request is fenced by the reach, and not by a
//! route table of its own: its path must be an exact row of the reach of
//! the request's class, or lie on the root of the own project, and the
//! minted token is narrowed to the certificate's one repository. A
//! `person` request stands on the exact rows of its class, and from a row
//! of the workshop on that project's root too, as far as [`person`] opens
//! it, and from a factory's own certificate as far as [`session`] does. Without an App nothing is minted, without
//! a client no sign-in is made, and without the entry's reach nothing is
//! forwarded in the `adapter` class: each such route is answered `503` and
//! `not-served`. The one `POST` the class does take is to the persisted
//! document of the entry alone, and only the body the board ([`board`])
//! reads and judges lets it through: one released query of the entry,
//! held to the factory's own project, out byte for byte as it was read
//! with the factory's minted token. The listener answers its own `GET
//! /v2/app` for real: the App's own record and the installation of the
//! row's repository, signed by the App, and the App's bot account, asked
//! without a credential, say what the App is and how far it reaches, and
//! a suspension answers not-installed with its cause on the record line.
//! The answer names the release whose stored queries the board knows too.
//! The `open` class and the fetch route await the
//! entry reader and the credential host, and are answered `503` and
//! `not-served` too; their grammar is the gate's.
//!
//! Each request is one line of `adapter.jsonl` beside the records file:
//! the time, the factory, the class, the host, the path without its query,
//! `Tehas-Request-Id`, the supplier's request id when it answered with
//! one, and the status; of a person's request on a factory's certificate the
//! port method and the verb too, as the listener's own list words them, and on
//! a write of the chat where the visibility of the repository was said
//! ([`public_text`]). Never another header's value, a
//! credential, a token or a body. The records file and its lines are not
//! touched. A forwarded request whose factory closes its connection before
//! the answer is known still leaves its line, with the status
//! [`FACTORY_GONE`], since the supplier may have had it.
//!
//! The listener caps its connections (#2487) in rooms of their own: the
//! factories it binds from the settings hold [`CONNECTIONS_MAX`] open at
//! once, of which one factory holds
//! [`CONNECTIONS_PER_FACTORY_MAX`] at most, and the rows hold
//! [`ROWS_MAX`] at once, of which one row holds [`ROWS_PER_ROW_MAX`] at
//! most — neither pays for the other. The door ([`door`]) has both rooms'
//! number of places: past it a connection that has not finished its
//! handshake gives its place to the new one, and with none of those the new
//! one is closed before its bytes are read. Past a room or a share of one a
//! connection is closed after the handshake and before the first line,
//! without an answer. The record queue holds
//! [`RECORDS_QUEUE`] lines: a request whose line finds no room is refused
//! with a `503` and `Tehas-Upstream-Error: busy` rather than answered with
//! its line lost, so a refused request of that kind leaves no line of its
//! own. A request's room in the queue is taken before it is forwarded, and
//! its line fills it once the answer is known.
//!
//! The module is the binary's, not the library's: the library's public
//! modules, and so its surface, stay as they are while the feature is
//! building.

mod addr;
mod app;
mod board;
mod door;
mod first_line;
mod forward;
mod gate;
mod holder;
mod mint;
// The ledger of calls under way is whole and tested; its route is answered
// `not-served` until the credential host's socket client and the entry
// reader land. The module stands under tests until that day, so the
// compiler sees no production caller of it yet.
#[cfg(test)]
mod open;
mod person;
mod public_text;
mod session;
mod shown;
mod signin;
mod tls;

use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use chrono::{DateTime, SecondsFormat, Utc};
use http_body_util::{BodyExt, Full};
use hyper::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderMap, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use port_site::entry::{Origin, Released};
use serde::Serialize;
use tehas_ports::{Asked, Class as ReachClass, Exact, Fit as ReachFit, Reach as ReachTable};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use door::{Door, Place};
use forward::{Failure, Outgoing, Supplier};
use gate::{Class, Core, Permissions, Route, Version};
use holder::Holder;
use mint::{Minted, Minter, RowScope};
use shown::Shown;
use signin::Exchanger;
use tls::{Bound, LivePins, Pins};

/// The answer header naming an error of the gateway's own.
const UPSTREAM_ERROR: &str = "tehas-upstream-error";
/// The records of the adapter listener, beside the records file.
const RECORDS: &str = "adapter.jsonl";
/// How long a client has for its TLS handshake.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long a client has for a request's head.
const HEAD: Duration = Duration::from_secs(10);
/// The most factory connections the listener has open at once, in the
/// factories' own room.
const CONNECTIONS_MAX: usize = 48;
/// The most connections of one factory at once, so no single factory can
/// fill its room: as many as its adapter host serves callers at once.
const CONNECTIONS_PER_FACTORY_MAX: usize = 16;
/// The most row connections the listener has open at once, in the rows'
/// own room, apart from the factories'.
const ROWS_MAX: usize = 64;
/// The most connections of one row at once: as many as the adapter host
/// of the pinned tehas serves callers, each with a connection of its own
/// (16 from tehas v2.2.1, 8 before; tehas-app/tehas-factory#5719).
const ROWS_PER_ROW_MAX: usize = 16;
/// The most connections open at once, those in their handshake among them:
/// the two rooms' number together, so the rooms are what bind a served
/// connection.
const DOOR_MAX: usize = CONNECTIONS_MAX + ROWS_MAX;
// The model listener leaves the descriptors of this many free.
const _: () = assert!(DOOR_MAX == gateway::proxy::ADAPTER_DOOR);
// The listener's reading function and certificate pair, from their one
// place in the settings crate's view: the host reads the same words, and
// neither the gateway nor the host keeps a second table of defaults.
use settings::view::{LISTENER_CERT_KEY_PATH, LISTENER_CERT_PATH, listener_of};
/// The most record lines waiting for the writer: past it a new request is
/// refused, so a slow disk never answers a request whose line would be
/// lost.
const RECORDS_QUEUE: usize = 256;
/// The word of the `503` a request is refused with when the record queue
/// is full.
const BUSY: &str = "busy";

/// What the settings say of the adapter listener, with the defaults every
/// industry stands on where they say nothing.
pub(crate) struct Setup {
    listen: SocketAddr,
    cert: PathBuf,
    key: PathBuf,
    name: String,
    pins: Pins,
    /// The same bindings by factory name, for the rows file's made pins:
    /// a made pin binds as its factory, never as a row.
    by_factory: BTreeMap<String, Bound>,
    /// The rows file, where root writes it. The laws name a file of their
    /// own here.
    rows: Option<PathBuf>,
    app: Option<app::App>,
    client: Option<signin::Client>,
    /// What token asks are refused with when `[adapter]` stands without its key.
    key_missing: Option<Failure>,
    /// The reach the listener fences the forwarded classes by: the entry's,
    /// which the entry reader brings when the Setup is made. The product
    /// never stands without it; the laws fence with a table of their own,
    /// set here directly.
    table: Option<Arc<ReachTable>>,
    /// The entry's origins by host: the one place a request's host is
    /// matched to the origin id the rows name, and where a binding that
    /// holds no list of its own takes its hosts from. The reader brings
    /// it with the table; a host it does not name stands on no row.
    entry_origins: Option<Arc<BTreeMap<String, Origin>>>,
    /// The entry's released queries by name: the sha256 of each text.
    /// The reader brings them with the table; a listener without them
    /// serves the persisted document to no one.
    operations: Option<Arc<BTreeMap<String, String>>>,
    /// The release those queries are of and the checksum of its list, which
    /// the App answer names. None names neither.
    released: Option<Arc<Released>>,
    /// The settings repository, `owner/name`: its rows may mint the files
    /// reads. None where its checkout names none.
    settings_repo: Option<String>,
    /// What the settings folder says while the gateway runs: which projects
    /// the workshop's rows are served for, and of which repositories the
    /// host's rows may mint the files reads too ([`shown`]). Its folder also
    /// says which pins the factories have ([`tls::LivePins`]); without one the
    /// pins of the start are kept.
    shown: Shown,
}

impl Setup {
    /// The same setup, with the settings `loaded` from the folder `at`, which
    /// it runs with, and the settings repository its rows pull from.
    pub(crate) fn with_settings(
        self,
        loaded: &settings::Settings,
        at: &Path,
        settings_repo: Option<String>,
    ) -> Setup {
        Setup {
            shown: Shown::begun(at, loaded),
            settings_repo,
            ..self
        }
    }

    /// The adapter listener `settings` set up, with industry's App when
    /// `[adapter]` names it and `secret`, industry's secrets, holds its key
    /// ([`settings::GITHUB_APP_KEY`]), and the App's sign-in client when
    /// they hold its id and secret ([`client_of`]). Every industry has the
    /// listener: where the settings name `adapter_listen`, `adapter_name`
    /// and the certificate files, those are used; where they name none, it
    /// stands on the gateway's own listen address at `LISTENER_PORT` under
    /// `LISTENER_NAME` with the certificate industry makes itself, and
    /// with no `[gateway]` at all on `LISTENER_LOOPBACK`. A host whose listener
    /// settings name no listener is refused by no check for it. The
    /// settings check has refused a half of the three, and a pin two
    /// factories share. A key that is there and is not an App's key is an
    /// error, and so is a client's id without its secret or a secret
    /// without its id; with no key, or no `[adapter]`, nothing is minted,
    /// and with no client no sign-in is made.
    pub(crate) fn of(
        settings: &settings::Settings,
        secret: impl Fn(&str) -> Option<String>,
    ) -> Result<Setup, String> {
        Setup::reading(
            settings,
            secret,
            port_site::entry::SHIPPED_LIST,
            port_site::entry::SHIPPED_PIN,
            port_site::entry::SHIPPED_WORLD,
        )
    }

    /// A Setup planned from the three texts the entry reader reads: the
    /// product's [`of`] passes the shipped ones. An entry the reader
    /// refuses stops the listener with the reader's reason, and the
    /// listener never plans without the entry's table and origins; the
    /// laws name texts of their own, and may hand in a table of their own
    /// beside them.
    pub(crate) fn reading(
        settings: &settings::Settings,
        secret: impl Fn(&str) -> Option<String>,
        list: &str,
        pin: &str,
        world: &str,
    ) -> Result<Setup, String> {
        let vetted = port_site::entry::adapter(list, pin, world)
            .map_err(|why| format!("the adapter listener cannot plan without its entry: {why}"))?;
        let released = port_site::entry::released(pin)
            .map_err(|why| format!("the adapter listener cannot plan without its pin: {why}"))?;
        let entry_origins = origin_hosts(&vetted.origins);
        let g = settings.gateway.as_ref();
        let (name, port, address) = listener_of(settings);
        let address: IpAddr = address
            .parse()
            .map_err(|e| format!("industry.toml: gateway adapter_listen: {e}"))?;
        let listen = SocketAddr::new(address, port);
        let (cert, key) = match (
            g.and_then(|g| g.adapter_cert.clone()),
            g.and_then(|g| g.adapter_cert_key.clone()),
        ) {
            (Some(c), Some(k)) => (c, k),
            (None, None) => (
                PathBuf::from(LISTENER_CERT_PATH),
                PathBuf::from(LISTENER_CERT_KEY_PATH),
            ),
            // The settings check refuses this half; refusing it again fails
            // closed on a reader that did not.
            (Some(_), None) => {
                return Err("industry.toml: gateway adapter_cert_key is missing".to_owned());
            }
            (None, Some(_)) => {
                return Err("industry.toml: gateway adapter_cert is missing".to_owned());
            }
        };
        let app = app_of(settings.github, &secret)?;
        let url = settings.workshop.as_ref().and_then(|w| w.url.as_deref());
        let client = client_of(settings.github, &secret)?.map(|c| c.with_sites(url));
        let key_missing = match (settings.github, &app) {
            (Some(_), None) => Some(MISSING_KEY),
            _ => None,
        };
        let (pins, by_factory) = tls::given_by(settings);
        Ok(Setup {
            listen,
            cert,
            key,
            name,
            pins,
            by_factory,
            rows: Some(PathBuf::from(tls::ROWS_PATH)),
            app,
            client,
            key_missing,
            table: Some(Arc::new(vetted.reach)),
            entry_origins: Some(Arc::new(entry_origins)),
            operations: Some(Arc::new(vetted.operations)),
            released: Some(Arc::new(released)),
            settings_repo: None,
            shown: Shown::of(None),
        })
    }

    /// Ready to serve: the certificate and key read, the rows read once
    /// with the settings' pins, the TLS config made, the holder, the
    /// minter and the exchanger built, and the adapter records opened
    /// beside `records`. Each failure is a setting's or the rows file's,
    /// said with its path: a pin two places claim stops the start.
    pub(crate) fn ready(self, records: &Path) -> Result<Ready, String> {
        let (chain, key) = tls::read_identity(&self.cert, &self.key)?;
        let live = LivePins::new(self.pins, self.by_factory, self.rows)?;
        let live = Arc::new(live.with_settings(self.shown.root()));
        let config = tls::server_config(chain, key, Arc::clone(&live))?;
        if records.file_name().is_some_and(|n| n == RECORDS) {
            return Err(format!(
                "records: {} is the adapter listener's own records file; name the records file otherwise",
                records.display()
            ));
        }
        let records = records.with_file_name(RECORDS);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&records)
            .map_err(|e| format!("records: cannot open {}: {e}", records.display()))?;
        let supplier = Supplier::new()?;
        let holder = Arc::new(Holder::new(self.app, self.client));
        let api = api_host();
        Ok(Ready {
            listen: self.listen,
            name: self.name,
            live,
            tls: Arc::new(config),
            records,
            supplier: Arc::new(supplier),
            minter: Arc::new(
                Minter::new(Arc::clone(&holder), api).with_settings(self.settings_repo, self.shown),
            ),
            signin: Arc::new(Exchanger::new(Arc::clone(&holder), GITHUB_WEB, api)),
            key_missing: self.key_missing,
            table: self.table,
            entry_origins: self.entry_origins,
            operations: self.operations,
            released: self.released,
        })
    }
}

/// Industry's App, `github` with its key in `secret`
/// (read under both spellings by [`settings::AppSecret::Key`]): None without
/// either, an error for a key that is not an App's, said by its name alone.
fn app_of(
    github: Option<settings::AdapterApp>,
    secret: impl Fn(&str) -> Option<String>,
) -> Result<Option<app::App>, String> {
    let key = settings::app_secret_of(settings::AppSecret::Key, &secret);
    match (github, key) {
        (Some(github), Some(b64)) => app::App::from(github.app_id, &b64)
            .map(Some)
            .map_err(|e| format!("{}: {e}", settings::GITHUB_APP_KEY)),
        _ => Ok(None),
    }
}

/// The App's sign-in client, its id and its secret, from `secret`,
/// industry's secrets, beside the App's key and read the same way
/// ([`settings::AppSecret::ClientId`], [`settings::AppSecret::ClientSecret`]),
/// when `[adapter]` names the App:
/// None without `[adapter]` or without either; an error, said by the
/// missing secret's new name and never a value, with one and not the other.
fn client_of(
    github: Option<settings::AdapterApp>,
    secret: impl Fn(&str) -> Option<String>,
) -> Result<Option<signin::Client>, String> {
    let read = |which| settings::app_secret_of(which, &secret);
    let id = read(settings::AppSecret::ClientId);
    let client_secret = read(settings::AppSecret::ClientSecret);
    match (github, id, client_secret) {
        (None, ..) | (_, None, None) => Ok(None),
        (Some(_), Some(id), Some(client_secret)) => Ok(Some(signin::Client::new(
            id.trim().to_owned(),
            client_secret.trim().to_owned(),
        ))),
        (Some(_), None, Some(_)) => Err(format!(
            "{}: missing, beside {}",
            settings::ADAPTER_CLIENT_ID,
            settings::ADAPTER_CLIENT_SECRET
        )),
        (Some(_), Some(_), None) => Err(format!(
            "{}: missing, beside {}",
            settings::ADAPTER_CLIENT_SECRET,
            settings::ADAPTER_CLIENT_ID
        )),
    }
}

/// GitHub's web root, where its web flow trades a sign-in's code: the one
/// host `signin/exchange` reaches.
const GITHUB_WEB: &str = "https://github.com";

/// The host of GitHub's API, as the adapter's own naming writes its root:
/// the one host `adapter` attaches a token for and the mint asks.
fn api_host() -> &'static str {
    app::API.strip_prefix("https://").unwrap_or(app::API)
}

/// An adapter listener ready to serve.
pub(crate) struct Ready {
    pub(crate) listen: SocketAddr,
    /// The name the listener answers: the settings' `adapter_name`, or
    /// `LISTENER_NAME` where they name none.
    pub(crate) name: String,
    /// The pins served: the settings' with the rows file read again
    /// beneath them.
    pub(crate) live: Arc<LivePins>,
    tls: Arc<rustls::ServerConfig>,
    records: PathBuf,
    supplier: Arc<Supplier>,
    minter: Arc<Minter>,
    signin: Arc<Exchanger>,
    pub(crate) key_missing: Option<Failure>,
    table: Option<Arc<ReachTable>>,
    entry_origins: Option<Arc<BTreeMap<String, Origin>>>,
    operations: Option<Arc<BTreeMap<String, String>>>,
    released: Option<Arc<Released>>,
}

/// Serve the adapter listener on `listener` for ever. A failed accept is
/// said and the loop goes on, as the pool listener's does; it returns only
/// if the records writer is gone.
pub(crate) async fn serve(ready: Ready, listener: TcpListener) -> Result<(), String> {
    let (queue, rx) = Queue::channel();
    let writer = tokio::spawn(write(ready.records.clone(), rx));
    serve_with(ready, listener, Door::new(DOOR_MAX), queue, Some(writer)).await
}

/// The accept loop, with the places of `door`, over a queue whose receiver
/// the caller holds: None for no writer, which only the tests give.
async fn serve_with(
    ready: Ready,
    listener: TcpListener,
    door: Arc<Door>,
    queue: Queue,
    writer: Option<tokio::task::JoinHandle<()>>,
) -> Result<(), String> {
    let acceptor = TlsAcceptor::from(Arc::clone(&ready.tls));
    let limits = Arc::new(Limits::new());
    tokio::spawn(tls::look(Arc::clone(&ready.live)));
    loop {
        if writer.as_ref().is_some_and(|w| w.is_finished()) {
            return Err("adapter records writer stopped".to_owned());
        }
        let (tcp, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                eprintln!("adapter listener: accept: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        // With every place in use by a served connection the new one is
        // closed before any of its bytes are read.
        let Some(place) = door.enter(peer.ip()).await else {
            drop(tcp);
            continue;
        };
        let (acceptor, live, limits, queue) = (
            acceptor.clone(),
            Arc::clone(&ready.live),
            Arc::clone(&limits),
            queue.clone(),
        );
        let reach = Reach {
            supplier: Arc::clone(&ready.supplier),
            minter: Arc::clone(&ready.minter),
            signin: Arc::clone(&ready.signin),
            table: ready.table.clone(),
            key_missing: ready.key_missing,
            entry_origins: ready.entry_origins.clone(),
            operations: ready.operations.clone(),
            released: ready.released.clone(),
        };
        tokio::spawn(async move {
            connection(acceptor, &live, &limits, place, queue, reach, tcp).await
        });
    }
}

/// How a request reaches beyond the listener: the suppliers, the minter,
/// the exchanger, and the reach that fences the forwarded classes.
#[derive(Clone)]
struct Reach {
    supplier: Arc<Supplier>,
    minter: Arc<Minter>,
    signin: Arc<Exchanger>,
    table: Option<Arc<ReachTable>>,
    key_missing: Option<Failure>,
    entry_origins: Option<Arc<BTreeMap<String, Origin>>>,
    operations: Option<Arc<BTreeMap<String, String>>>,
    released: Option<Arc<Released>>,
}

/// The listener's caps on the connections that are known (#2487), beside
/// the door's on all of them: the two rooms they are gathered into — the
/// factories' and the rows', each whole and with one member's share, apart
/// from the other's. A permit lives as long as its connection task, so the
/// caps count open connections, not answered requests.
struct Limits {
    factory_room: Arc<Semaphore>,
    factories: Mutex<HashMap<String, Arc<Semaphore>>>,
    row_room: Arc<Semaphore>,
    rows: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Limits {
    fn new() -> Limits {
        Limits {
            factory_room: Arc::new(Semaphore::new(CONNECTIONS_MAX)),
            factories: Mutex::new(HashMap::new()),
            row_room: Arc::new(Semaphore::new(ROWS_MAX)),
            rows: Mutex::new(HashMap::new()),
        }
    }

    /// The room and the share of one factory, or None when either is full.
    fn enter_factory(&self, factory: &str) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
        let room = Arc::clone(&self.factory_room).try_acquire_owned().ok()?;
        let share = self.share(&self.factories, factory, CONNECTIONS_PER_FACTORY_MAX)?;
        Some((room, share))
    }

    /// The room and the share of one row, or None when either is full.
    fn enter_row(&self, row: &str) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
        let room = Arc::clone(&self.row_room).try_acquire_owned().ok()?;
        let share = self.share(&self.rows, row, ROWS_PER_ROW_MAX)?;
        Some((room, share))
    }

    /// A permit of one member's share. The map grows with the members the
    /// pins name, and no further.
    fn share(
        &self,
        map: &Mutex<HashMap<String, Arc<Semaphore>>>,
        name: &str,
        cap: usize,
    ) -> Option<OwnedSemaphorePermit> {
        let sem = {
            let mut map = map.lock().unwrap();
            Arc::clone(
                map.entry(name.to_owned())
                    .or_insert_with(|| Arc::new(Semaphore::new(cap))),
            )
        };
        Arc::clone(&sem).try_acquire_owned().ok()
    }
}

/// The record queue (#2487): bounded, so a writer that falls behind backs
/// the listener up to refusals rather than to lost lines. A request whose
/// line finds no room is refused with [`queue_full`] before it is
/// answered, so a line is only ever held by a request that was answered.
#[derive(Clone)]
struct Queue {
    tx: mpsc::Sender<Line>,
}

impl Queue {
    /// The queue with its bound, and the receiver for the writer.
    fn channel() -> (Queue, mpsc::Receiver<Line>) {
        let (tx, rx) = mpsc::channel(RECORDS_QUEUE);
        (Queue { tx }, rx)
    }

    /// Take `line`, or say it found no room.
    fn admit(&self, line: Line) -> bool {
        self.tx.try_send(line).is_ok()
    }

    /// Room for one line, held until the line is known, or None when the
    /// queue is full.
    fn reserve(&self) -> Option<mpsc::OwnedPermit<Line>> {
        self.tx.clone().try_reserve_owned().ok()
    }
}

/// One connection: its first byte, the rows looked at again, the handshake,
/// the binding to its factory or row, a room of its own, its first line,
/// then its one request over HTTP/1.1. A handshake that fails or takes too long ends it
/// with nothing answered, and so do a client gone before its first line
/// ends and a place asked back before the handshake is done. A first line
/// too long or too slow is answered `400` and recorded, without a request. A
/// pin that left the rows between the handshake and the request ends the
/// connection without an answer: it stands for nothing anymore.
async fn connection(
    acceptor: TlsAcceptor,
    live: &LivePins,
    limits: &Limits,
    place: Place,
    records: Queue,
    reach: Reach,
    tcp: TcpStream,
) {
    // `place` is an argument, so it is dropped after the socket, whichever
    // way this ends: the caps count open connections.
    let shaken = tokio::time::timeout(HANDSHAKE, handshake(&place, live, acceptor, tcp));
    let Some(Ok(Ok(stream))) = place.kept_after(shaken).await else {
        return;
    };
    // The verifier took the certificate by its pin, so it is bound; one
    // that is not is closed, never served.
    let Some(pin) = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .and_then(tls::spki_sha256)
    else {
        return;
    };
    let Some(bound) = live.bound(&pin) else {
        return;
    };
    // Past its room or its share a connection is closed after the
    // handshake and before its first line, without an answer; it
    // reconnects when one of its own connections ends.
    let Some(_room) = (match bound.row {
        true => limits.enter_row(&bound.factory),
        false => limits.enter_factory(&bound.factory),
    }) else {
        return;
    };
    let mut stream = stream;
    let first = match first_line::read(&mut stream, first_line::MAX, first_line::TIME).await {
        Ok(first) => first,
        Err(stop) => {
            let why = match stop {
                first_line::Stop::OverLong => "the request line is too long",
                first_line::Stop::Late => "the request line did not come in time",
                first_line::Stop::Gone => return,
            };
            first_line::refuse(&mut stream, why).await;
            // A refusal of the first line the queue cannot hold is said
            // to the client all the same; its line waits nowhere.
            records.admit(Line {
                time: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
                factory: bound.factory.clone(),
                class: None,
                host: None,
                path: None,
                request_id: None,
                supplier_request_id: None,
                status: StatusCode::BAD_REQUEST.as_u16(),
                cause: None,
                port_method: None,
                verb: None,
                visibility: None,
            });
            return;
        }
    };
    let raw_hash = first.raw_hash;
    // A pin that left the rows or the settings between the handshake and
    // here, or stands for another now, ends the connection: nothing is
    // forwarded and nothing answered.
    live.refresh();
    if live.bound(&pin).as_ref() != Some(&bound) {
        return;
    }
    let bound = Arc::new(bound);
    let service = service_fn(move |req: Request<hyper::body::Incoming>| {
        let (bound, reach, records) = (Arc::clone(&bound), reach.clone(), records.clone());
        async move { Ok::<_, Infallible>(handle(&bound, &reach, &records, req, raw_hash).await) }
    });
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD)
        .keep_alive(false)
        .max_buf_size(first_line::MAX)
        .serve_connection(
            TokioIo::new(first_line::Replay::new(first.bytes, stream)),
            service,
        )
        .await;
}

/// The handshake of `tcp`, which says at `place` that the client has begun.
/// The rows are read again then rather than trusted from an earlier read; a
/// client that sends nothing has no file looked at for it.
async fn handshake(
    place: &Place,
    live: &LivePins,
    acceptor: TlsAcceptor,
    tcp: TcpStream,
) -> std::io::Result<TlsStream<TcpStream>> {
    if tcp.peek(&mut [0]).await? == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    place.began();
    live.refresh();
    acceptor.accept(tcp).await
}

/// One record line of the adapter listener.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Line {
    time: String,
    factory: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    class: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    /// The path without its query.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    /// The supplier's request id, `X-GitHub-Request-Id`, when it answered
    /// with one.
    #[serde(skip_serializing_if = "Option::is_none")]
    supplier_request_id: Option<String>,
    status: u16,
    /// The cause the answer owes beside its state: GitHub's word of a
    /// suspended installation, when a suspension answered not-installed,
    /// [`public_text::CAUSE`] or [`public_text::COMMENT_CAUSE`].
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
    /// Of a person's request on a factory's own certificate: the port method,
    /// where one of the listener's two lists has it, and the verb, where the
    /// call stands. The words of the lists, never the request's.
    #[serde(skip_serializing_if = "Option::is_none")]
    port_method: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verb: Option<&'static str>,
    /// Where the visibility of the repository was said, on a write of the
    /// chat: [`public_text::MINT`], [`public_text::ASKED`] or
    /// [`public_text::UNKNOWN`].
    #[serde(skip_serializing_if = "Option::is_none")]
    visibility: Option<&'static str>,
}

/// A body of an answer: whole pieces, or a stream, so every way an answer
/// is made fits the one service type.
pub(crate) type BoxBody = http_body_util::combinators::BoxBody<Bytes, BoxError>;

/// The error a streamed body ends with, of the supplier's or the
/// upstream's own.
pub(crate) type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// A whole body as the one answer body type.
fn boxed_body<B>(body: B) -> BoxBody
where
    B: hyper::body::Body<Data = Bytes> + Send + Sync + 'static,
    B::Error: Into<BoxError>,
{
    body.map_err(Into::into).boxed()
}

/// The one place a forwarded class of the listener asks the minter for
/// the token of its request: the exact rows of the adapter and the board
/// of the persisted document both come here, and nowhere else asks. The
/// permission list of the one version and the scope word of the other
/// stand for the same call on the provider's wire.
async fn ask_token(
    reach: &Reach,
    supplier: &Supplier,
    (factory, repo): (&str, &str),
    deadline: DateTime<Utc>,
    asks: Asks,
) -> Result<mint::Lent, mint::Refused> {
    match asks {
        Asks::Permissions(permissions) => {
            reach
                .minter
                .adapter(supplier, (factory, repo), &permissions, deadline)
                .await
        }
        Asks::Scope(scope) => {
            reach
                .minter
                .adapter_scope(supplier, (factory, repo), &scope, deadline)
                .await
        }
    }
}

/// One request: its room in the record queue first, then its answer, its
/// own or the supplier's, then its line in that room. A request that finds
/// no room is refused, not answered with its line lost; a line the writer
/// cannot keep is lost with the writer, which the accept loop sees.
async fn handle(
    bound: &Bound,
    reach: &Reach,
    records: &Queue,
    req: Request<hyper::body::Incoming>,
    raw_hash: bool,
) -> Response<BoxBody> {
    let Some(room) = records.reserve() else {
        return queue_full().map(boxed_body);
    };
    let now = Utc::now();
    let (work, line) = match answer(bound, reach, &req, raw_hash, now) {
        Answer::Done(reply, line) => {
            room.send(line);
            return reply.map(boxed_body);
        }
        Answer::Work(work, line) => (work, line),
    };
    let mut held = Held {
        room: Some(room),
        line: Some(line),
    };
    let supplier = reach.supplier.as_ref();
    let reply = match work {
        Work::Forward(out) => forwarded(&mut held, supplier, out, req.into_body(), now).await,
        Work::Person(out, holds) => {
            let body = forward::bounded(
                out.deadline,
                now,
                forward::read_request_body(req.into_body(), &out.headers, supplier.request_max()),
            )
            .await;
            match body.and_then(|bytes| session::body_fits(holds, &bytes).map(|()| bytes)) {
                Err(refused) => refused.response().map(boxed_body),
                Ok(bytes) => {
                    forwarded(&mut held, supplier, out, Full::new(bytes), Utc::now()).await
                }
            }
        }
        Work::Adapter(mut out, asks) => {
            let chat = bound.workshop
                && matches!(&asks, Asks::Scope(word) if word == mint::AGENT_SCOPE)
                && !public_text::reads(&out);
            let credential = ask_token(
                reach,
                supplier,
                (&bound.factory, &bound.repo),
                out.deadline,
                asks,
            )
            .await;
            match credential {
                Ok(credential) => {
                    let deadline = out.deadline;
                    let shut = if chat {
                        let minter = &reach.minter;
                        let (shut, source) = minter
                            .shut(supplier, &bound.repo, &credential, deadline)
                            .await;
                        held.visibility(source);
                        shut
                    } else {
                        None
                    };
                    out.credential = Some(Box::new(credential));
                    // The mint took its time: the forward's bound starts now.
                    match shut {
                        None => {
                            forwarded(&mut held, supplier, out, req.into_body(), Utc::now()).await
                        }
                        Some(components) => {
                            let max = supplier.request_max();
                            let body =
                                forward::read_request_body(req.into_body(), &out.headers, max);
                            match forward::bounded(deadline, Utc::now(), body).await {
                                Ok(body) if public_text::marks(&out, &body, &components) => {
                                    let body = Full::new(body);
                                    forwarded(&mut held, supplier, out, body, Utc::now()).await
                                }
                                Ok(_) => {
                                    held.cause(public_text::CAUSE);
                                    public_text::SHUT.response().map(boxed_body)
                                }
                                Err(failure) => failure.response().map(boxed_body),
                            }
                        }
                    }
                }
                Err(refused) => {
                    held.supplier_request_id(refused.supplier_request_id);
                    refused.failure.response().map(boxed_body)
                }
            }
        }
        Work::Board(mut out, asks) => {
            // The entry speaks one kind of body, `identity` alone as its
            // encoding: pinned before a byte is read. The body then comes
            // whole under the same bound and the same checks as every
            // other request's — the forward's own bound over the shared
            // reader — and the judgment stands before the mint is asked:
            // a refused body mints nothing.
            let body = if board::speaks_json(&out.headers) {
                forward::bounded(
                    out.deadline,
                    Utc::now(),
                    forward::read_request_body(
                        req.into_body(),
                        &out.headers,
                        supplier.request_max(),
                    ),
                )
                .await
            } else {
                Err(board::REFUSED)
            };
            match body.and_then(|bytes| {
                board::read(&bytes, out.query.as_deref(), &bound.repo, reach).map(|()| bytes)
            }) {
                Err(refused) => refused.response().map(boxed_body),
                Ok(bytes) => {
                    let credential = ask_token(
                        reach,
                        supplier,
                        (&bound.factory, &bound.repo),
                        out.deadline,
                        asks,
                    )
                    .await;
                    match credential {
                        Ok(credential) => {
                            out.credential = Some(Box::new(credential));
                            // The mint took its time: the forward's bound starts now.
                            match forward::forward(supplier, out, Full::new(bytes), Utc::now())
                                .await
                            {
                                Ok(answered) => {
                                    held.supplier_request_id(answered.supplier_request_id);
                                    answered.response
                                }
                                Err(failure) => failure.response().map(boxed_body),
                            }
                        }
                        Err(refused) => {
                            held.supplier_request_id(refused.supplier_request_id);
                            refused.failure.response().map(boxed_body)
                        }
                    }
                }
            }
        }
        Work::Cycle(permissions, deadline) => {
            match reach
                .minter
                .cycle(supplier, &bound.repo, &permissions, deadline)
                .await
            {
                Ok(minted) => {
                    held.supplier_request_id(minted.supplier_request_id.clone());
                    cycle_answer(&minted).map(boxed_body)
                }
                Err(refused) => {
                    held.supplier_request_id(refused.supplier_request_id);
                    refused.failure.response().map(boxed_body)
                }
            }
        }
        Work::Mint(scope, deadline) => {
            match reach.minter.raw(supplier, bound, &scope, deadline).await {
                Ok(minted) => {
                    held.supplier_request_id(minted.supplier_request_id.clone());
                    mint_answer(&minted, &scope).map(boxed_body)
                }
                Err(refused) => {
                    held.supplier_request_id(refused.supplier_request_id);
                    refused.failure.response().map(boxed_body)
                }
            }
        }
        Work::Signin(version, deadline) => {
            let (head, body) = req.into_parts();
            let (reply, id) = reach
                .signin
                .exchange(&head.headers, body, deadline, now, version, supplier)
                .await;
            held.supplier_request_id(id);
            reply.map(boxed_body)
        }
        Work::App(deadline) => {
            match reach
                .minter
                .app_facts(supplier, &bound.factory, &bound.repo, deadline)
                .await
            {
                Ok(facts) => {
                    held.supplier_request_id(facts.supplier_request_id.clone());
                    if facts.suspended {
                        held.cause(mint::SUSPENDED);
                    }
                    app_answer(&facts, &bound.repo, reach.released.as_deref()).map(boxed_body)
                }
                Err(refused) => {
                    held.supplier_request_id(refused.supplier_request_id);
                    match refused.spent {
                        Some(until) => spent_answer(&until).map(boxed_body),
                        None => refused.failure.response().map(boxed_body),
                    }
                }
            }
        }
    };
    held.send(reply.status().as_u16());
    reply
}

/// The supplier's answer to `out`, or the upstream's failure, with the
/// supplier's request id put on its line. A sink call's answer rides on as
/// a stream; every other answer comes whole.
async fn forwarded<B>(
    held: &mut Held,
    supplier: &Supplier,
    out: Outgoing,
    body: B,
    now: DateTime<Utc>,
) -> Response<BoxBody>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<BoxError>,
{
    let answer = if out.sink {
        forward::forward_stream(supplier, out, body, now).await
    } else {
        forward::forward(supplier, out, body, now).await
    };
    match answer {
        Ok(answered) => {
            held.supplier_request_id(answered.supplier_request_id);
            answered.response
        }
        Err(failure) => failure.response().map(boxed_body),
    }
}

/// The answer of `mint/cycle`: exactly four keys, in this order, built
/// field by field and never GitHub's answer passed through (it carries
/// `repository_selection`, `installation` and more): `token` and
/// `expires_at` as GitHub wrote them, `permissions` as GitHub answered
/// them for the token (its `metadata: read` among them), and
/// `repositories` as one object of `id`, `name` and `full_name`, the
/// factory's repository as GitHub named it. As JSON, never to be kept by
/// a cache, with GitHub's request id.
fn cycle_answer(minted: &Minted) -> Response<Full<Bytes>> {
    let (id, name, full_name) = minted.repository();
    let mut repository = serde_json::Map::new();
    repository.insert("id".to_owned(), serde_json::json!(id));
    repository.insert("name".to_owned(), serde_json::json!(name));
    repository.insert("full_name".to_owned(), serde_json::json!(full_name));
    let mut body = serde_json::Map::new();
    body.insert("token".to_owned(), serde_json::json!(minted.token.value));
    body.insert(
        "expires_at".to_owned(),
        serde_json::json!(minted.token.expires_at),
    );
    body.insert(
        "permissions".to_owned(),
        serde_json::Value::Object(minted.permissions.clone()),
    );
    body.insert(
        "repositories".to_owned(),
        serde_json::Value::Array(vec![serde_json::Value::Object(repository)]),
    );
    let body = serde_json::Value::Object(body);
    json_answer(body.to_string(), minted.supplier_request_id.as_deref())
}

/// The answer of `POST /v2/mint/<scope>`: exactly four keys, in this
/// order: `token` and `expires_at` as GitHub wrote them, `scope` the one
/// asked, and `project` as one object of `id` and `name`: the id GitHub
/// gives the factory's repository, as text, and its name as `owner/name`.
/// The adapter host takes no other form of either. As JSON, never to be
/// kept by a cache, with GitHub's request id.
fn mint_answer(minted: &Minted, scope: &str) -> Response<Full<Bytes>> {
    let (id, _, full_name) = minted.repository();
    let mut project = serde_json::Map::new();
    project.insert("id".to_owned(), serde_json::json!(id.to_string()));
    project.insert("name".to_owned(), serde_json::json!(full_name));
    let mut body = serde_json::Map::new();
    body.insert("token".to_owned(), serde_json::json!(minted.token.value));
    body.insert(
        "expires_at".to_owned(),
        serde_json::json!(minted.token.expires_at),
    );
    body.insert("scope".to_owned(), serde_json::json!(scope));
    body.insert("project".to_owned(), serde_json::Value::Object(project));
    let body = serde_json::Value::Object(body);
    json_answer(body.to_string(), minted.supplier_request_id.as_deref())
}

/// The two words the App answer's `state` may hold, and no other.
const INSTALLED: &str = "installed";
/// The word for a row that holds no installed, unsuspended installation
/// of the App: a state, never a refusal.
const NOT_INSTALLED: &str = "not-installed";

/// The answer of `GET /v2/app`: exactly five keys, in this order, built field
/// by field from the three look ups and never GitHub's answer passed through:
/// `repository` the row's own and nothing else, `account` the App's own id and
/// bot login, `grants` every permission the installation holds at the level
/// GitHub wrote it (an unknown level dropped its permission alone in the
/// reading), and `state` one of [`INSTALLED`] and [`NOT_INSTALLED`], and
/// `adapter` the release whose stored queries the listener serves and the
/// sha256 of its list, left out where the listener holds neither. No key, no
/// token and no other repository's name stands in it. As JSON, never to be
/// kept by a cache, with GitHub's request id of the installation's look up.
fn app_answer(
    facts: &mint::Facts,
    repo: &str,
    released: Option<&Released>,
) -> Response<Full<Bytes>> {
    let mut account = serde_json::Map::new();
    account.insert("id".to_owned(), serde_json::json!(facts.account_id));
    account.insert("login".to_owned(), serde_json::json!(facts.account_login));
    let mut body = serde_json::Map::new();
    body.insert("repository".to_owned(), serde_json::json!(repo));
    body.insert("account".to_owned(), serde_json::Value::Object(account));
    body.insert(
        "grants".to_owned(),
        serde_json::Value::Object(facts.grants.clone()),
    );
    let state = if facts.installed {
        INSTALLED
    } else {
        NOT_INSTALLED
    };
    body.insert("state".to_owned(), serde_json::json!(state));
    if let Some(released) = released {
        let mut adapter = serde_json::Map::new();
        adapter.insert("release".to_owned(), serde_json::json!(released.release));
        adapter.insert(
            "operations".to_owned(),
            serde_json::json!(released.operations),
        );
        body.insert("adapter".to_owned(), serde_json::Value::Object(adapter));
    }
    let body = serde_json::Value::Object(body);
    json_answer(body.to_string(), facts.supplier_request_id.as_deref())
}

/// The refusal GitHub's rate limit drew: `429`, the word `spent`, and one
/// JSON body of one key, the moment to come back.
fn spent_answer(until: &str) -> Response<Full<Bytes>> {
    let mut body = serde_json::Map::new();
    body.insert("until".to_owned(), serde_json::json!(until));
    let mut response = json_answer(serde_json::Value::Object(body).to_string(), None);
    *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
    response
        .headers_mut()
        .insert(UPSTREAM_ERROR, HeaderValue::from_static("spent"));
    response
}

/// One JSON answer of the listener's own: `application/json`, never to be
/// kept by a cache, with GitHub's request id when the mint or the exchange
/// had one.
fn json_answer(body: String, supplier_request_id: Option<&str>) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body)));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Some(id) = supplier_request_id.and_then(|id| HeaderValue::from_str(id).ok()) {
        headers.insert(forward::SUPPLIER_REQUEST_ID, id);
    }
    response
}

/// The status a line holds when the factory closed its connection before
/// the answer was known: the request may have reached the supplier, and
/// nothing went back.
const FACTORY_GONE: u16 = 499;

/// A forwarded request's line in its room. Sent with the answer's status,
/// or, when the request is dropped before that, the factory having closed
/// its connection, with [`FACTORY_GONE`]: a request that reached the
/// forward always leaves its one line.
struct Held {
    room: Option<mpsc::OwnedPermit<Line>>,
    line: Option<Line>,
}

impl Held {
    fn supplier_request_id(&mut self, id: Option<String>) {
        if let Some(line) = self.line.as_mut() {
            line.supplier_request_id = id;
        }
    }

    fn cause(&mut self, word: &'static str) {
        if let Some(line) = self.line.as_mut() {
            line.cause = Some(word);
        }
    }

    fn visibility(&mut self, word: &'static str) {
        if let Some(line) = self.line.as_mut() {
            line.visibility = Some(word);
        }
    }

    fn send(&mut self, status: u16) {
        if let (Some(room), Some(mut line)) = (self.room.take(), self.line.take()) {
            line.status = status;
            room.send(line);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.send(FACTORY_GONE);
    }
}

/// What a request comes to before any supplier is reached: answered here,
/// with its line, or work beyond the listener, with its line still to take
/// the status.
enum Answer {
    Done(Response<Full<Bytes>>, Line),
    Work(Work, Line),
}

/// The bound an `adapter` request carries: version 1's permission list, or
/// version 2's one scope word.
enum Asks {
    Permissions(Permissions),
    Scope(String),
}

/// The work of a request beyond the listener.
enum Work {
    /// `none` or `person`, or a public file: forward as it is.
    Forward(Outgoing),
    /// `person` on a factory's own certificate, a call whose body is held to
    /// its keys: read the body once, judge it, forward the bytes as read.
    Person(Outgoing, session::Holds),
    /// `adapter` to GitHub's API: mint, or take a kept token, then forward.
    Adapter(Outgoing, Asks),
    /// `adapter` `POST` to the entry's persisted document: read the body
    /// once and hold it to one released query of the entry on the
    /// factory's own project, mint, then forward the bytes as read.
    Board(Outgoing, Asks),
    /// `mint/cycle`: mint, and answer the token.
    Cycle(Permissions, DateTime<Utc>),
    /// `POST /v2/mint/<scope>`: mint raw, and answer the token.
    Mint(String, DateTime<Utc>),
    /// `signin/exchange`: check the body's form, then make the exchange.
    Signin(Version, DateTime<Utc>),
    /// `GET /v2/app`: the two look ups of GitHub's own, and the answer
    /// they make for the row.
    App(DateTime<Utc>),
}

impl Answer {
    /// The answer here, for the tests: None when it has work beyond.
    #[cfg(test)]
    fn done(self) -> Option<(Response<Full<Bytes>>, Line)> {
        match self {
            Answer::Done(reply, line) => Some((reply, line)),
            Answer::Work(..) => None,
        }
    }
}

/// The word of the `403` a host outside the factory's origins gets.
const DESTINATION: &str = "destination";

/// A host outside the factory's origins for its class, be they its own
/// list or the entry's.
const OUTSIDE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    DESTINATION,
    "the host is not one of the factory's origins for this class",
);
/// A route the listener does not serve, or cannot without an App, a client
/// or the entry's reach.
const NOT_SERVED: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    gate::NOT_SERVED,
    "not served: this route forwards nothing yet",
);
/// The cause when `[adapter]` names the App and its key is missing under both.
const MISSING_KEY: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    "missing-key",
    "INDUSTRY_ADAPTER_APP_KEY is missing from industry's secrets: the gateway holds no key of the adapter's app, so it mints nothing and every token ask stands still until the key is set",
);
/// A factory that acts as an App of its own: the listener holds no key of
/// it, so it mints nothing for it and makes no sign-in for it.
const OWN_APP: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    "own-app",
    "the factory acts as an adapter's app of its own, whose key the gateway does not hold",
);
/// An `adapter` request the reach refuses: no exact row of the factory's
/// class fits its method, its path on the factory's own repository, and
/// its keys. One text, true of each.
const REPOSITORY: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "repository",
    "the request is not an exact row of the reach of the factory's class, on the factory's own repository",
);

/// A version 1 request of a row. Version 1 is served for the factories of
/// 2.1 alone: it hands out a raw token and forwards `person` and `none`
/// without the reach, and no row ever spoke it.
const VERSION: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "version",
    "a row of the rows file speaks version 2 alone",
);

/// 10.4's destinations: `person` and `adapter` reach a host whose
/// `credential` is true, `none` one whose `credential` is false, and any
/// other host is refused. The hosts are the origins of the vetted entry.
/// A factory whose settings still write the interim `adapter_origins` is
/// held to that list alone, and one that writes it empty reaches nothing;
/// a row of the rows file has no settings, so the entry is its only list.
/// Without an entry and without a list nothing is reached.
fn destination(bound: &Bound, reach: &Reach, class: Class, host: &str) -> bool {
    let credential = match &bound.origins {
        None => origin(reach, host).map(|o| o.credential),
        Some(list) => list.get(host).copied(),
    };
    matches!(
        (class, credential),
        (Class::Person | Class::Adapter, Some(true)) | (Class::None, Some(false))
    )
}

/// The origin of the entry that `host` is, None for a host it does not
/// name and for a listener without an entry.
fn origin<'a>(reach: &'a Reach, host: &str) -> Option<&'a Origin> {
    reach.entry_origins.as_ref()?.get(host)
}

/// The most bytes of a store's signature a download carries, the adapter
/// host's own bound (tehas-app/tehas-factory#5526).
const SIGNED_QUERY: usize = 8 << 10;

/// Whether `out` follows the signed address of a file store: a download
/// of the `none` class, read from an origin the entry gives no
/// credential. Its query is the store's own signature, which no row
/// lists, and the adapter host carries it on the same terms
/// (tehas-app/tehas-factory#5526). The row is then held by its path
/// alone, and no credential rides the request.
fn signed_address(reach: &Reach, out: &Outgoing) -> bool {
    out.class == Class::None
        && out.sink
        && out.method == hyper::Method::GET
        && out.query.as_ref().is_some_and(|q| q.len() <= SIGNED_QUERY)
        && origin(reach, &out.host).is_some_and(|o| !o.credential)
}

/// Whether `row` names a method of the credential exchange: its method
/// begins `credentials.`, and its path is the mint path. Such a row is
/// reached by an open call alone, of version 2, never by a forwarded
/// class.
fn credentials(row: &Exact) -> bool {
    row.methods.iter().any(|m| m.starts_with("credentials."))
}

/// The map from the hosts the requests carry to the entry's origins, each
/// with the id the rows name it by: the one place the two are matched.
/// The product's [`Setup::reading`] makes it for the listener, and the
/// laws that plan from a read entry ask it for their own.
pub(crate) fn origin_hosts(origins: &[Origin]) -> BTreeMap<String, Origin> {
    origins
        .iter()
        .map(|o| (o.host.clone(), o.clone()))
        .collect()
}

/// One request's question to the entry, handed whole: what its
/// certificate is bound to, its class of the reach, the port method it
/// says it is of, and the call it asks, with its method, host, path and
/// query.
struct ReachAsk<'a> {
    bound: &'a Bound,
    class: ReachClass,
    port_method: Option<&'a str>,
    method: &'a str,
    host: &'a str,
    path: &'a str,
    query: Option<&'a str>,
}

/// Whether the request `ask` puts, on the listener's `reach`, stands on
/// an admitted fit of the reach table of its class: an exact row — the
/// row's credential is the class (the reach's own `filled` holds that),
/// the instance fills the row on the factory's one repository, and no
/// row of a `credentials.*` method is reached except by an open call
/// ([`open`], version 2 alone) — or the root, which stands for the
/// factory's class, and for a person from a row of the workshop as far
/// as [`person`] opens it: `filled` gives the root without asking the
/// class, so the gateway asks it here, and none stands on no root. The
/// persisted fit stays as it was: the document answers the
/// row that names it, not this door. Several rows may share a path; the
/// gateway looks among those of the request's class and method alone.
/// Without the entry's reach nothing reaches: the listener is not
/// serving the class yet.
fn adapter_reaches(reach: &Reach, ask: &ReachAsk<'_>) -> bool {
    let Some(table) = reach.table.as_ref() else {
        return false;
    };
    // A row names its origin by the entry's id; the request carries the
    // host. The entry's list of origins is the one place the two are
    // matched, and a host it does not name stands on no row.
    let Some(origin) = origin(reach, ask.host) else {
        return false;
    };
    let asked = Asked {
        origin: origin.id.as_str(),
        method: ask.method,
        path: ask.path,
        query: ask.query,
    };
    table
        .filled(&ask.bound.repo, ask.class, &asked)
        .into_iter()
        .any(|fit| match fit {
            ReachFit::Exact(row) => !credentials(row),
            // The root says where a call may go and the token
            // says what it may do; the factory's token is made
            // for its one repository, its list fixed and no
            // administration in it, so the root opens to the
            // factory whole. A person's token is made for no one
            // project, so the root opens to it in part.
            ReachFit::Root => match ask.class {
                ReachClass::Factory => true,
                ReachClass::Person => person::opens(table, &origin.id, ask),
                _ => false,
            },
            _ => false,
        })
}

/// Whether the request `ask` puts is a label row of the entry's reach on the
/// repository of its certificate, the one whose path may hold an escaped
/// slash (tehas-app/tehas-factory#5752). The reach says it, by the root alone.
fn label_row(reach: &Reach, ask: &ReachAsk<'_>) -> bool {
    let (Some(table), Some(origin)) = (reach.table.as_ref(), origin(reach, ask.host)) else {
        return false;
    };
    let asked = Asked {
        origin: origin.id.as_str(),
        method: ask.method,
        path: ask.path,
        query: ask.query,
    };
    table
        .filled(&ask.bound.repo, ask.class, &asked)
        .contains(&ReachFit::Root)
}

/// Whether the request `ask` puts, with `headers`, reads a file that is
/// public at the supplier: a `GET` with no query and no body, on an exact
/// row the entry gives the factory's class, on an origin the entry gives no
/// credential and the factory may reach without one. The adapter host asks
/// it as the factory, whose token the row names; the gateway sends none
/// there, so the supplier answers as it answers anyone
/// (tehas-app/tehas-industry#3092).
fn public_file(reach: &Reach, ask: &ReachAsk<'_>, headers: &HeaderMap) -> bool {
    let (Some(table), Some(origin)) = (reach.table.as_ref(), origin(reach, ask.host)) else {
        return false;
    };
    let asked = Asked {
        origin: origin.id.as_str(),
        method: ask.method,
        path: ask.path,
        query: ask.query,
    };
    ask.method == "GET"
        && ask.query.is_none()
        && !gate::has_body(headers)
        && !origin.credential
        && destination(ask.bound, reach, Class::None, ask.host)
        && table
            .filled(&ask.bound.repo, ReachClass::Factory, &asked)
            .iter()
            .any(|fit| matches!(fit, ReachFit::Exact(row) if !credentials(row)))
}

/// The line of a request of `bound` at `now`: its route, as far as it was
/// read, and its request id.
fn line_of(
    bound: &Bound,
    now: DateTime<Utc>,
    route: Option<&Route>,
    request_id: Option<String>,
    status: u16,
) -> Line {
    let (class, host, path) = match route {
        Some(r @ Route::Origin { host, path, .. }) => {
            (Some(r.class_word()), Some(host.clone()), Some(path.clone()))
        }
        Some(r @ Route::Core(..)) => (Some(r.class_word()), None, None),
        None => (None, None, None),
    };
    Line {
        time: now.to_rfc3339_opts(SecondsFormat::Millis, true),
        factory: bound.factory.clone(),
        class,
        host,
        path,
        request_id,
        supplier_request_id: None,
        status,
        cause: None,
        port_method: None,
        verb: None,
        visibility: None,
    }
}

/// The answer to `req` from the factory `bound`, at `now`, and its record:
/// its own, or the work beyond the listener. `raw_hash`: the request line
/// as sent held a `#`.
fn answer<B>(
    bound: &Bound,
    reach: &Reach,
    req: &Request<B>,
    raw_hash: bool,
    now: DateTime<Utc>,
) -> Answer {
    let label = |class: Class, host: &str, path: &str, query: Option<&str>| {
        let class = match class {
            Class::Adapter => ReachClass::Factory,
            Class::Person => ReachClass::Person,
            Class::None | Class::Open => return false,
        };
        let ask = ReachAsk {
            bound,
            port_method: None,
            class,
            method: req.method().as_str(),
            host,
            path,
            query,
        };
        label_row(reach, &ask)
    };
    let p = match gate::gate(
        req.method(),
        req.uri(),
        raw_hash,
        req.headers(),
        now,
        &label,
    ) {
        Ok(p) => p,
        Err(r) => {
            let failure = Failure {
                status: r.status,
                word: r.upstream_error,
                why: r.why,
            };
            let line = line_of(
                bound,
                now,
                r.route.as_deref(),
                r.request_id,
                r.status.as_u16(),
            );
            return Answer::Done(failure.response(), line);
        }
    };
    let line = |status: u16| {
        line_of(
            bound,
            now,
            Some(&p.route),
            Some(p.request_id.clone()),
            status,
        )
    };
    let refuse = |f: Failure| Answer::Done(f.response(), line(f.status.as_u16()));
    let keyless = || match reach.key_missing {
        Some(failure) => refuse(failure),
        None => refuse(NOT_SERVED),
    };
    if bound.row && p.route.version() == Version::One {
        return refuse(VERSION);
    }
    // Before any road is looked at, so none opens to it, for a scope or as a
    // person. The row's class is read once, from one reading of the settings,
    // so a pull that lands meanwhile cannot leave it between two classes.
    let files = matches!(&p.route, Route::Core(_, Core::MintScope(s)) if s == mint::FILES_SCOPE);
    match reach.minter.held(bound) {
        // The host asks of its own App why it was given no token.
        RowScope::Files if !bound.workshop && matches!(&p.route, Route::Core(_, Core::App)) => {}
        RowScope::Files if !files => {
            return refuse(if bound.workshop {
                mint::FILES_ALONE
            } else {
                mint::PLUGIN_ALONE
            });
        }
        // A row of the chat's verbs alone: the adapter's class, asking one of
        // its words, and no other road, no person, no raw mint.
        RowScope::Agent => {
            let adapter = matches!(
                &p.route,
                Route::Origin {
                    class: Class::Adapter,
                    ..
                }
            );
            let word = p.scope.as_deref();
            if !adapter || !word.is_some_and(|w| mint::AGENT_ALONE_SCOPES.contains(&w)) {
                return refuse(mint::AGENT_ALONE);
            }
        }
        RowScope::Files | RowScope::Open => {}
    }
    let port_method = req
        .headers()
        .get(gate::PORT_METHOD)
        .and_then(|v| v.to_str().ok());
    match &p.route {
        Route::Origin {
            version,
            class,
            host,
            path,
            query,
        } => {
            // The open class is the credential host's way back for a row
            // of a call under way; its call begins when the credential
            // host's socket client and the entry reader land, and its
            // request id is the table of [`open`] to keep until then.
            if *class == Class::Open {
                return refuse(NOT_SERVED);
            }
            let public = (*version, *class) == (Version::Two, Class::Adapter)
                && public_file(
                    reach,
                    &ReachAsk {
                        bound,
                        port_method,
                        class: ReachClass::Factory,
                        method: req.method().as_str(),
                        host: host.as_str(),
                        path: path.as_str(),
                        query: query.as_deref(),
                    },
                    req.headers(),
                );
            if !public && !destination(bound, reach, *class, host) {
                return refuse(OUTSIDE);
            }
            let out = Outgoing {
                // A public file leaves in the class that carries no
                // credential, so none can ride it.
                class: if public { Class::None } else { *class },
                credential: None,
                host: host.clone(),
                path: path.clone(),
                query: query.clone(),
                method: req.method().clone(),
                headers: req.headers().clone(),
                deadline: p.deadline,
                sink: forward::is_sink(req.headers()),
            };
            if public {
                return Answer::Work(Work::Forward(out), line(0));
            }
            // A person's token on a factory's own certificate: a list of its
            // own. Version 1 is as ever, and a row is held below.
            if (*version, *class) == (Version::Two, Class::Person) && !bound.row {
                let (Some(table), Some(origin)) = (reach.table.as_ref(), origin(reach, host))
                else {
                    return refuse(NOT_SERVED);
                };
                let asked = Asked {
                    origin: origin.id.as_str(),
                    method: req.method().as_str(),
                    path: path.as_str(),
                    query: query.as_deref(),
                };
                let judged = session::judge(table, &bound.repo, port_method, &asked, req.headers());
                let kept = |status: u16, verb: Option<&'static str>| Line {
                    port_method: judged.method,
                    verb,
                    ..line(status)
                };
                return match judged.call {
                    Err(why) => Answer::Done(why.response(), kept(why.status.as_u16(), None)),
                    Ok(stands) => {
                        let work = match stands.holds {
                            session::Holds::Texts(_) => Work::Person(out, stands.holds),
                            session::Holds::Nothing | session::Holds::Json => Work::Forward(out),
                        };
                        Answer::Work(work, kept(0, Some(stands.verb)))
                    }
                };
            }
            match (class, &p.permissions, &p.scope) {
                // Version 1 asks no row of a factory held to its own list, as
                // ever; hosts that come from the entry come with its rows.
                (Class::Person, _, _) | (Class::None, _, _)
                    if (*version == Version::One && bound.origins.is_some())
                        || adapter_reaches(
                            reach,
                            &ReachAsk {
                                bound,
                                port_method,
                                class: if *class == Class::Person {
                                    ReachClass::Person
                                } else {
                                    ReachClass::None
                                },
                                method: req.method().as_str(),
                                host: host.as_str(),
                                path: path.as_str(),
                                query: query.as_deref().filter(|_| !signed_address(reach, &out)),
                            },
                        ) =>
                {
                    Answer::Work(Work::Forward(out), line(0))
                }
                (Class::Person | Class::None, ..) => refuse(NOT_SERVED),
                // The open class was answered above; this arm keeps the
                // match whole.
                (Class::Open, ..) => refuse(NOT_SERVED),
                (Class::Adapter, _, _) if bound.own_app => refuse(OWN_APP),
                (Class::Adapter, Some(permissions), _)
                    if *version == Version::One
                        && reach.minter.mints()
                        && host == reach.minter.api() =>
                {
                    if adapter_reaches(
                        reach,
                        &ReachAsk {
                            bound,
                            port_method,
                            class: ReachClass::Factory,
                            method: req.method().as_str(),
                            host: host.as_str(),
                            path: path.as_str(),
                            query: query.as_deref(),
                        },
                    ) {
                        Answer::Work(
                            Work::Adapter(out, Asks::Permissions(permissions.clone())),
                            line(0),
                        )
                    } else {
                        refuse(REPOSITORY)
                    }
                }
                // Ahead of both roads that mint for a scope word, the stored
                // query's and the paths'.
                (Class::Adapter, _, Some(scope)) if !reach.minter.may_ask(bound, scope) => {
                    refuse(mint::SCOPE)
                }
                // Before a token is minted, and whatever the settings lift.
                (Class::Adapter, _, Some(scope))
                    if scope == mint::AGENT_SCOPE
                        && public_text::on_a_comment(req.method(), path) =>
                {
                    let mut line = line(public_text::COMMENT.status.as_u16());
                    line.cause = Some(public_text::COMMENT_CAUSE);
                    Answer::Done(public_text::COMMENT.response(), line)
                }
                (Class::Adapter, _, Some(scope))
                    if *version == Version::Two
                        && reach.minter.mints()
                        && host == reach.minter.api()
                        && board::stands(reach, req.method(), host, path) =>
                {
                    // The persisted document of the entry, on the api
                    // host alone: the body is the whole of the question
                    // and the board reads and judges it.
                    Answer::Work(Work::Board(out, Asks::Scope(scope.clone())), line(0))
                }
                (Class::Adapter, _, Some(scope))
                    if *version == Version::Two
                        && reach.minter.mints()
                        && host == reach.minter.api() =>
                {
                    if adapter_reaches(
                        reach,
                        &ReachAsk {
                            bound,
                            port_method,
                            class: ReachClass::Factory,
                            method: req.method().as_str(),
                            host: host.as_str(),
                            path: path.as_str(),
                            query: query.as_deref(),
                        },
                    ) {
                        Answer::Work(Work::Adapter(out, Asks::Scope(scope.clone())), line(0))
                    } else {
                        refuse(REPOSITORY)
                    }
                }
                (Class::Adapter, ..) => keyless(),
            }
        }
        Route::Core(version, core)
            if bound.own_app
                && matches!(
                    core,
                    Core::MintCycle | Core::MintScope(..) | Core::Signin | Core::App
                ) =>
        {
            refuse(OWN_APP)
        }
        Route::Core(Version::One, Core::MintCycle) => match &p.permissions {
            Some(permissions) if reach.minter.mints() => {
                Answer::Work(Work::Cycle(permissions.clone(), p.deadline), line(0))
            }
            _ => keyless(),
        },
        // Asked before the mint, so a refusal takes no minute of a scope.
        Route::Core(Version::Two, Core::MintScope(scope))
            if bound.row && !reach.minter.may_raw(bound, scope) =>
        {
            refuse(mint::SCOPE)
        }
        Route::Core(Version::Two, Core::MintScope(scope)) if reach.minter.mints() => {
            Answer::Work(Work::Mint(scope.clone(), p.deadline), line(0))
        }
        Route::Core(Version::Two, Core::MintScope(..)) => keyless(),
        Route::Core(Version::Two, Core::App) if reach.minter.mints() => {
            Answer::Work(Work::App(p.deadline), line(0))
        }
        Route::Core(Version::Two, Core::App) => keyless(),
        Route::Core(version, Core::Signin) => {
            Answer::Work(Work::Signin(*version, p.deadline), line(0))
        }
        // The fetch route: the entry reader brings it, as it brings the
        // open class and its rows.
        Route::Core(..) => refuse(NOT_SERVED),
    }
}

/// The answer when the record queue is full: a `503` of the upstream's
/// own, named `busy`. The request is refused rather than answered with its
/// line lost.
fn queue_full() -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from("the record queue is full\n")));
    *response.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    headers.insert(UPSTREAM_ERROR, HeaderValue::from_static(BUSY));
    response
}

/// Append each line to `path`, opening it again after a failure. A failure
/// is said once until a line is written again.
async fn write(path: PathBuf, mut lines: mpsc::Receiver<Line>) {
    let mut file = None;
    let mut failing = false;
    while let Some(line) = lines.recv().await {
        let Ok(mut text) = serde_json::to_string(&line) else {
            continue;
        };
        text.push('\n');
        if file.is_none() {
            file = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .await
                .ok();
        }
        let written = match file.as_mut() {
            Some(f) => f.write_all(text.as_bytes()).await.is_ok(),
            None => false,
        };
        if written {
            failing = false;
        } else {
            file = None;
            if !failing {
                eprintln!("adapter records: cannot write {}", path.display());
            }
            failing = true;
        }
    }
}

#[cfg(test)]
mod tests;
