//! GitHub as industry asks it from the laptop and from the gateway road:
//! the token `gh` is signed in with here, read by nothing else; and the
//! two credential calls of the road, `app` and `mint`, on the vendored
//! port whose answerer on a host is the adapter host of the release the
//! pin names. The command site, the App and the reach of the direct
//! reads are cut with the built-in client and return as a child host
//! (I-P17b).

use std::time::Duration;

use tehas_ports::{ALL_MAX, Actor, AppFacts, Mark, Minted, Outcome, Scope};

use crate::create::Runner;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

/// How long `gh auth token` may take to say this machine's token.
const AMBIENT_BOUND: Duration = Duration::from_secs(20);

/// The token `gh` is signed in with on this machine, for a program run as
/// the operator: it travels in a request's header like any other, never on
/// a command line. None when `gh` has no sign-in, so the reads go as a
/// stranger's, which a public repository answers.
pub fn ambient_token<R: Runner + ?Sized>(r: &R) -> Option<String> {
    let args = ["auth".to_owned(), "token".to_owned()];
    let out = r.ask_within("gh", &args, AMBIENT_BOUND).ok()?;
    if !out.ok() {
        return None;
    }
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (!token.is_empty()).then_some(token)
}

/// The kit word that says the factory's tehas loads the fifth line of
/// the adapter upstream's block beside its four; the login is the App's,
/// and the App's facts answer it here.
pub(crate) const LOGIN_WORD: &str = "adapter-upstream-login";

/// The permissions the gateway road needs of the App, each with its
/// level. The road refuses by name, before anything is made, when the
/// App's answer lacks one.
pub const ROAD_GRANTS: [(&str, &str); 3] = [
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
];

/// The scope the road's proof mints: the read of the moment, nothing
/// wider. A token that cannot be minted says the App may not act on the
/// project, and the command stops before it makes anything.
pub const ROAD_SCOPE: Scope = Scope::Read;

/// The operator's words for a refused credential call, from the kind of
/// the answer alone, never text of the site: down and spent take the
/// command's failure (exit 1), never the settings' 78.
pub(crate) fn road_words(what: &str, o: &Outcome) -> String {
    let why = match o {
        Outcome::Spent { until, .. } => {
            return format!(
                "{what}: the site's budget for this machine is spent until {}; nothing was touched, and ask again when it answers",
                until.secs()
            );
        }
        Outcome::Unavailable { .. } => "the site is down or does not answer in time",
        Outcome::SignedOut => {
            "the site will not take the App's assertion, or this machine's clock is off"
        }
        Outcome::Forbidden => "the App may not do what this road needs of it",
        Outcome::NotFound => "the site does not know it",
        Outcome::Unread(_) => "the site's answer could not be read whole",
        _ => "the site refused the call",
    };
    format!("{what}: {why}; nothing was touched")
}

/// The operator's words for a refused labels pass. The pass comes after
/// the machine was made or upgraded, so the road words' clause that
/// nothing was touched belongs to another moment: these name what stands
/// (the machine as the run left it) and the command that goes on (run the
/// command again, and the labels follow).
pub(crate) fn label_words(what: &str, o: &Outcome) -> String {
    let why = match o {
        Outcome::Spent { until, .. } => {
            return format!(
                "{what}: the site's budget for this machine is spent until {}; the machine stands as the run left it, and running the command again goes on with the labels",
                until.secs()
            );
        }
        Outcome::Unavailable { .. } => "the host of the row is down or does not answer in time",
        Outcome::SignedOut => {
            "the site will not take the App's assertion, or this machine's clock is off"
        }
        Outcome::Forbidden => "the App may not make the labels of this repository",
        Outcome::NotFound => "the site does not know it",
        Outcome::Unread(_) => "the site's answer could not be read whole",
        _ => "the site refused the call",
    };
    format!(
        "{what}: {why}; the machine stands as the run left it, and running the command again goes on with the labels"
    )
}

/// The facts of the App the road acts as, through the runner's port; the
/// pinned host signs from its own holder, so no program of provision
/// opens the App key. Err names the kind of the refusal.
pub fn app_facts<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<AppFacts, String> {
    let mut port = r.credentials(repo)?;
    port.app()
        .map_err(|o| road_words(&format!("the App of the gateway road on {repo}"), &o))
}

/// A token of the App for `repo` alone, under `scope` alone. The answer
/// carries the project's own id; provision records it nowhere.
pub fn mint_of<R: Runner + ?Sized>(r: &R, repo: &str, scope: Scope) -> Result<Minted, String> {
    let mut port = r.credentials(repo)?;
    port.mint(scope)
        .map_err(|o| road_words(&format!("a token of the App for {repo}"), &o))
}

/// The road's two calls, asked before the first write anywhere and
/// before any drain: the App's facts, then one token as the proof. Ok:
/// the App's login, the fifth line. Err says why nothing was made. The
/// labelers' names are not asked of the road: no call ever asked who
/// sets a label.
pub fn road_gate<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<String, String> {
    let facts = app_facts(r, repo)?;
    let login = facts.account.login.as_str();
    if !facts.here {
        let slug = login.strip_suffix("[bot]").unwrap_or(login);
        return Err(format!(
            "the App {login} is not installed on {repo}: install it at https://github.com/settings/apps/{slug}/installations, then run the command again"
        ));
    }
    let need = ROAD_GRANTS
        .iter()
        .map(|(perm, level)| format!("{perm} ({level})"))
        .collect::<Vec<_>>()
        .join(", ");
    let lacked: Vec<String> = ROAD_GRANTS
        .iter()
        .filter(|(need, level)| {
            !facts
                .grants
                .iter()
                .any(|(grant, at)| grant == need && at == level)
        })
        .map(|(perm, level)| format!("{perm} ({level})"))
        .collect();
    if !lacked.is_empty() {
        return Err(format!(
            "the App {login} lacks {} of {repo}: the road needs {}; nothing was made",
            lacked.join(", "),
            need
        ));
    }
    // One token of the read scope, used for nothing and gone with this
    // answer: where it cannot be minted the App may not act here.
    mint_of(r, repo, ROAD_SCOPE)?;
    Ok(login.to_owned())
}

/// tehas's labels: name, colour, text and the port's word, a tab
/// between. The vendored copy is the one owner, so a label tehas adds,
/// renames or drops reaches industry with the next pull.
const LABELS: &str = include_str!("../../../vendor/tehas/host/labels.tsv");

/// One row of tehas's label table: the label and the mark it is.
#[derive(Clone, PartialEq, Debug)]
pub struct LabelRow {
    /// The label's name, as the board reads it.
    pub name: String,
    /// The mark it is.
    pub mark: Mark,
}

/// The rows of tehas's own vendored table: every row must read.
pub fn label_rows() -> Result<Vec<LabelRow>, String> {
    label_rows_at(LABELS)
}

/// The table's rows, read from `table`: every line that is no comment
/// and no blank must give a name and the port's word as a mark the
/// ports know. A row that cannot be read ends the pass with its name:
/// it is not skipped, for a label silently gone from the table is a
/// label the board never sees. Production reads the vendored table
/// through [`label_rows`]; a law drives this over the whole table and
/// over rows that cannot read.
pub fn label_rows_at(table: &str) -> Result<Vec<LabelRow>, String> {
    let mut rows = Vec::new();
    for (at, line) in table.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let [name, _colour, _about, word] = cols[..] else {
            return Err(format!(
                "line {at}, the row of {:?}, does not read: it holds {} columns, not the four of the table",
                cols.first().copied().unwrap_or(""),
                cols.len()
            ));
        };
        if name.is_empty() {
            return Err(format!("line {at}, the row of {line:?}, names no label"));
        }
        let mark = port_word(word).ok_or_else(|| {
            format!(
                "line {at}, the row of {name:?}, names the word {word:?}, which this copy of the ports does not know"
            )
        })?;
        rows.push(LabelRow {
            name: (*name).to_owned(),
            mark,
        });
    }
    Ok(rows)
}

/// A mark from the port's word in the labels' table, `Act::Approve` or
/// `Mark::Epic`, read by `Mark`'s own Deserialize. A word this copy of
/// the ports does not know is no word.
fn port_word(word: &str) -> Option<Mark> {
    let (group, name) = word.split_once("::")?;
    let shape = match group {
        "Mark" => serde_json::json!({ "type": name }),
        _ => serde_json::json!({ "type": group, "value": name }),
    };
    let mark: Mark = serde_json::from_value(shape).ok()?;
    let unknown = matches!(
        mark,
        Mark::Unknown
            | Mark::Project(_)
            | Mark::Act(tehas_ports::Act::Unknown)
            | Mark::State(tehas_ports::State::Unknown)
            | Mark::Choice(tehas_ports::Choice::Unknown)
    );
    (!unknown).then_some(mark)
}

/// The word a held mark is known by, for the read back: a project's own
/// mark by its name, every other mark by the label of its table row,
/// and `""` for a mark no label is, which no row name equals.
fn held_name(mark: &Mark, rows: &[LabelRow]) -> String {
    match mark {
        Mark::Project(name) => name.as_str().to_owned(),
        _ => rows
            .iter()
            .find(|row| row.mark == *mark)
            .map(|row| row.name.to_owned())
            .unwrap_or_default(),
    }
}

/// Make every label of tehas's table on the factory's repository `repo`,
/// and read the repository's marks back through the same site: Ok when
/// the read holds every row of the table. The pass runs on the row's
/// socket as industry's own agent: `prepare` under `Actor::Ours(Agent)`
/// makes or puts back only what differs, so a second run on a
/// repository that has them sends nothing, and it keeps the case the
/// project's label has. The read back compares a row's name ignoring
/// ASCII case, as the site compares label names: a repository that
/// spells a row differently holds that row. Err: a named cause that
/// says labels, names the repository and gives the why, the site's own
/// when the write failed and the labels it lacks when the read does not
/// hold a row. Called only on the create and the upgrade of an upstream
/// factory, which is given no App key and could not make them itself.
pub fn prepare_labels<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<(), String> {
    let what = format!("the labels of {repo}");
    // The table is read before the pass opens: a row that cannot be
    // read ends it with its name, and nothing is half made.
    let rows = label_rows().map_err(|e| format!("{what}: {e}"))?;
    let missing = port_site::pass::on_own_runtime(
        || r.labels_site(repo),
        port_site::callers::HOST,
        move |h| -> tehas_ports::Got<Vec<String>> {
            let mut w = h.ticket_writes(&Actor::Ours(Scope::Agent))?;
            w.prepare().map_err(|u| u.why)?;
            let held = w.marks(ALL_MAX)?;
            let have: Vec<String> = held
                .items()
                .iter()
                .map(|m| held_name(&m.mark, &rows))
                .collect();
            Ok(rows
                .iter()
                .filter(|row| {
                    !have
                        .iter()
                        .any(|have| have.eq_ignore_ascii_case(row.name.as_str()))
                })
                .map(|row| row.name.clone())
                .collect())
        },
    )
    .map_err(|e| format!("{what}: {e}"))?
    .map_err(|o| label_words(&what, &o))?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{what}: the read of the repository's labels holds no {}",
        missing.join(", ")
    ))
}
