//! What the words of a command that was cut say to do, done as a person would
//! do it: every way they name ends with the factory at one release, its
//! plugins on and not drained.
//!
//! The factory here has a state of its own: the release its link names, the
//! one its programs are of, and its limit. The installer and the update move
//! the link, the setup and the update move the programs, and each may be cut
//! between the two.

use super::*;
use std::collections::BTreeSet;

/// The machine's releases and the factory's limit, as they stand.
#[derive(Clone, Default)]
pub(super) struct State(pub(super) Arc<Mutex<Now>>);

#[derive(Debug, Default)]
pub(super) struct Now {
    pub(super) link: String,
    pub(super) programs: String,
    pub(super) drained: bool,
    /// The factory's own program answers nothing.
    pub(super) silent: bool,
    /// A release and a line of the `instance.env` that it refuses: while the
    /// machine holds the line, programs of that release answer nothing.
    pub(super) refuses: Option<(String, &'static str)>,
    /// The machine does not say where the link leads.
    pub(super) unread: bool,
    /// The next update or setup ends between the link and the programs.
    pub(super) halfway: bool,
    /// The newest release that is out; empty for the one it runs.
    pub(super) newest: String,
    /// The factory's `factory.toml` as it is committed in the checkout.
    committed: String,
}

/// The alphas that have the read interface and do not offer it yet. As the real ones do,
/// each of their commands that reads the settings ends with 78 where its switch is on.
const BUILDING: [&str; 4] = [
    "v2.4.0-alpha.1",
    "v2.4.0-alpha.2",
    "v2.4.0-alpha.3",
    "v2.4.0-alpha.4",
];

impl Now {
    fn builds_the_reads(&self, env: &str) -> bool {
        BUILDING.contains(&&*self.programs) && env.lines().any(|l| l == "TEHAS_READ_SERVER=on")
    }

    fn mute(&self, env: &str) -> bool {
        let refused =
            |(release, line): &(String, &str)| *release == self.programs && env.contains(line);
        self.silent || self.refuses.as_ref().is_some_and(refused) || self.builds_the_reads(env)
    }
}

impl State {
    fn at(link: &str, programs: &str) -> State {
        State(Arc::new(Mutex::new(Now {
            link: link.to_owned(),
            programs: programs.to_owned(),
            ..Now::default()
        })))
    }

    /// The factory's answer to `line`, asked from the host, with `env` as all
    /// its settings.
    pub(super) fn answers(&self, line: &str, env: &str) -> Option<Output> {
        let mut now = self.0.lock().unwrap();
        if let Some((_, asked)) = line.split_once("git -C ") {
            if asked.contains(" cat-file blob HEAD:./") {
                return Some(out(0, &now.committed, ""));
            }
            let (repo, file) = asked.split_once(" status --porcelain -- ")?;
            let is = std::fs::read_to_string(std::path::Path::new(repo).join(file)).unwrap();
            let changed = format!(" M {file}\n");
            let same = is == now.committed;
            return Some(out(0, if same { "" } else { &changed }, ""));
        }
        let asked = line.strip_prefix("tehas@a ")?;
        if now.mute(env) {
            return Some(out(78, "", "tehas: a setting is refused"));
        }
        Some(match asked {
            "api --json" => api(&now.programs),
            "limit --json" if now.drained => a_drain(),
            "limit --json" => no_limit(),
            "limit clear" => {
                now.drained = false;
                out(0, "", "")
            }
            "status --json" if now.newest.is_empty() => {
                versions(&now.programs, &now.programs, Some(false))
            }
            "status --json" => {
                let behind = now.programs != now.newest;
                versions(&now.programs, &now.newest, Some(behind))
            }
            _ if asked.starts_with("drain") => {
                now.drained = true;
                drain_answer(&[])
            }
            _ => return None,
        })
    }

    /// What the installer, the setup, the update and the questions of a
    /// command do on the machine.
    fn on(&self, f: &Fake) {
        let state = self.clone();
        f.port().guest(move |_, run, _, files| {
            let env = all_settings(files);
            let line = format!("{} {}", run.cmd.program(), run.cmd.args().join(" "));
            let mut now = state.0.lock().unwrap();
            if line == "readlink -- /home/tehas/tehas/current" {
                return Some(match now.link.as_str() {
                    _ if now.unread => ran(255, b""),
                    "" => ran(1, b""),
                    link => ran(0, format!("versions/{link}\n").as_bytes()),
                });
            }
            if line.contains("/install --version ") {
                let mut words = line.split_whitespace().skip_while(|w| *w != "--version");
                now.link = words.nth(1)?.to_owned();
                return Some(ran(0, b""));
            }
            if let Some((_, to)) = line.split_once("/bin/tehas update --to ") {
                if now.mute(&env) {
                    return Some(ran(78, b""));
                }
                now.link = to.to_owned();
                if std::mem::take(&mut now.halfway) {
                    return Some(ran(1, b""));
                }
                (now.programs, now.silent) = (to.to_owned(), false);
                return Some(ran(0, b""));
            }
            if line.contains("/current/bin/tehas setup") {
                // It puts the app's key that it is given in its place.
                let given = GuestPath::new(&format!("{APP_KEY}.setup")).unwrap();
                if let Some(key) = files.get(&given).cloned() {
                    files.insert(GuestPath::new(APP_KEY).unwrap(), key);
                }
                if std::mem::take(&mut now.halfway) {
                    return Some(ran(1, b""));
                }
                (now.programs, now.silent) = (now.link.clone(), false);
                return Some(ran(0, b""));
            }
            if run.cmd.program() == "mktemp"
                && let Some(made) = line.rsplit(' ').next()?.strip_suffix(".XXXXXXXXXX")
                && matches!(run.who, Who::Root)
                && line.contains("mktemp -d /")
                && !made.starts_with("/root/tehas-release")
            {
                return Some(ran(0, format!("{made}.k3Jd9QpX2a\n").as_bytes()));
            }
            drop(now);
            // The questions a create asks from within.
            let asked = line.split_once("/bin/tehas ")?.1;
            if !["api --json", "limit --json"].contains(&asked) {
                return None;
            }
            let said = state.answers(&format!("tehas@a {asked}"), &env)?;
            Some(ran(said.status.unwrap_or(1), &said.stdout))
        });
    }
}

/// One command of a person's.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Does {
    Create,
    Upgrade(String),
    /// The upgrade without `--tag`.
    Plain,
    /// What `factory.toml` says is merged, and the host has pulled it.
    Merge,
    Drain,
    /// Drained if it answers: one that does not is let be.
    DrainIfItAnswers,
    Undrain,
    Start,
    /// Sets the tag in the factory's `factory.toml`.
    Tag(String),
    /// An upgrade that is refused as the plugin's version has moved, which is
    /// then put right.
    Refused(String),
}

/// The release `tag` on the fake code host, signed once in a test program.
fn give_release(f: &Fake, tag: &str) {
    type Files = Vec<(String, Vec<u8>)>;
    static MADE: Mutex<BTreeMap<String, Files>> = Mutex::new(BTreeMap::new());
    let mut made = MADE.lock().unwrap();
    let files = made
        .entry(tag.to_owned())
        .or_insert_with(|| common::signed_release(tag).0);
    give(f, tag, files);
}

/// A factory `a` with a plugin, at `from` as its link and its programs say,
/// with `toml` in its `factory.toml`; the code host has both releases. It runs
/// `behind` the gateway, or its settings have left it.
pub(super) fn factory(behind: bool, from: &str, to: &str, toml: &str) -> (Fake, Dirs, State) {
    let (f, mut d) = plugin_on_the_way_back(its_version_is_there());
    if behind {
        beside_a_listener(&mut d, Some("gw.example.org"));
        on_disk_upstream(&mut d);
        // An upgrade reads the pins from the disk, a create has these.
        let host = provision::layout::Layout::under(&d.root);
        let disk = provision::layout::load_settings(&host, &d.repo).unwrap();
        let pins = disk.settings.gateway.unwrap().adapter_server_spki;
        d.settings.gateway.as_mut().unwrap().adapter_server_spki = pins;
    }
    for tag in [from, to] {
        if tag != BACK_TO_TWO_ONE {
            give_release(&f, tag);
        }
    }
    let commit = "1".repeat(40);
    plugin_rows(&f, move |env| {
        let off = env.contains("TEHAS_PLUGINS_OFF=");
        (commit.clone(), if off { "off" } else { "ready" }, None)
    });
    let state = State::at(from, from);
    state.on(&f);
    *f.state.lock().unwrap() = Some(state.clone());
    set_tag(&mut d, toml);
    merge(&f, &d);
    (f, d, state)
}

pub(super) fn merge(f: &Fake, d: &Dirs) {
    let state = f.state.lock().unwrap().clone().unwrap();
    state.0.lock().unwrap().committed = d.factory();
}

/// `tag` in the factory's `factory.toml`.
pub(super) fn set_tag(d: &mut Dirs, tag: &str) {
    let was = d.factory();
    let line = was.lines().find(|l| l.starts_with("tag = ")).unwrap();
    let file = d.repo.join("factories/a/factory.toml");
    std::fs::write(file, was.replace(line, &format!("tag = \"{tag}\""))).unwrap();
    tag.clone_into(&mut d.settings.factories.get_mut("a").unwrap().tag);
}

fn tag_of(d: &Dirs) -> String {
    let toml = d.factory();
    let line = toml.lines().find(|l| l.starts_with("tag = ")).unwrap();
    line.split('"').nth(1).unwrap().to_owned()
}

/// `does`, as a person runs it: the exit and all that was said.
pub(super) async fn run(f: &Fake, d: &mut Dirs, does: &Does) -> (u8, String) {
    // The command reads the settings as they are on disk.
    let tag = tag_of(d);
    tag.clone_into(&mut d.settings.factories.get_mut("a").unwrap().tag);
    let mut said = Vec::new();
    let mut say = |l: &str| said.push(l.to_owned());
    let failed = |r: Result<(), String>| r.map_err(Stop::Failed);
    let r = match does {
        Does::Create => {
            let target = provision::lifecycle::Create {
                repo: &d.repo,
                secrets: &d.secrets,
                name: "a",
                industry_version: INDUSTRY_VERSION,
            };
            provision::lifecycle::create_factory(f, f, &d.settings, target, &mut say).await
        }
        Does::Upgrade(tag) => {
            let (r, lines) = run_tag(f, d, tag).await;
            said = lines;
            r
        }
        Does::Plain => {
            let (r, lines) = run_at(f, d, false, None).await;
            said = lines;
            r
        }
        Does::Refused(tag) => {
            let moved = "2".repeat(40);
            let moved = format!("{moved}\tHEAD\n{moved}\trefs/tags/v1.2.0\n");
            f.answer("sh -c ulimit ", &[out(0, &moved, "")]);
            let (r, lines) = run_tag(f, d, tag).await;
            f.answer("sh -c ulimit ", &[its_version_is_there()]);
            said = lines;
            r
        }
        Does::Merge => {
            merge(f, d);
            Ok(())
        }
        Does::Drain => failed(drain(f, f, "a", DRAIN_FOR, &mut say).await),
        Does::DrainIfItAnswers => {
            let _ = drain(f, f, "a", DRAIN_FOR, &mut say).await;
            Ok(())
        }
        Does::Undrain => failed(undrain_asked(f, f, "a", None, &mut say).await),
        Does::Start => failed(start(f, "a", &mut say)),
        Does::Tag(tag) => {
            set_tag(d, tag);
            merge(f, d);
            Ok(())
        }
    };
    let (code, e) = outcome(r);
    (code, format!("{}\n{e}", said.join("\n")))
}

/// The ways that `said` names after `last`, each the commands of one way, in
/// the order of the words.
fn ways(said: &str, last: &Does) -> Vec<Vec<Does>> {
    let mut all = named_ways(said, last);
    // `then this create again` names a create without its command: who reads
    // it does so between the drain and the undrain.
    let again = "then this create again";
    if said.contains(again) {
        let whole = said.replace(again, "then sudo industry factory create a");
        for way in named_ways(&whole, last) {
            if !all.contains(&way) {
                all.push(way);
            }
        }
    }
    all
}

fn named_ways(said: &str, last: &Does) -> Vec<Vec<Does>> {
    let after = |words: &str| {
        let tag = said.split_once(words)?.1.split_whitespace().next()?;
        Some(tag.to_owned())
    };
    if let (Some(held), Some(back)) = (after(". First put "), after(" after that, set the tag to "))
    {
        let mut right = vec![
            Does::DrainIfItAnswers,
            Does::Tag(held),
            Does::Create,
            Does::Undrain,
        ];
        let stay = right.clone();
        right.extend([Does::Tag(back.clone()), Does::Upgrade(back)]);
        return vec![stay, right];
    }
    let mut named = Vec::new();
    for (at, _) in said.match_indices("industry factory ") {
        let mut words = said[at..].split_whitespace().skip(2);
        let verb = words.next().unwrap_or_default();
        let name = words.next().unwrap_or_default();
        if name.trim_matches(|c: char| !c.is_alphanumeric()) != "a" {
            continue;
        }
        let tag = match (name, words.next()) {
            ("a", Some("--tag")) => words.next().map(|t| {
                let t = t.trim_end_matches(|c: char| !c.is_alphanumeric());
                t.to_owned()
            }),
            _ => None,
        };
        let does = match (verb, tag) {
            ("create", _) => Does::Create,
            ("upgrade", Some(tag)) => Does::Upgrade(tag),
            ("upgrade", None) => Does::Plain,
            ("drain", _) => Does::Drain,
            ("undrain", _) => Does::Undrain,
            ("start", _) => Does::Start,
            _ => continue,
        };
        named.push(does);
    }
    let mut all: Vec<Vec<Does>> = Vec::new();
    let mut at = 0;
    while at < named.len() {
        // A drain is named for what comes after it, and an undrain after a
        // create ends that way.
        let mut way = vec![named[at].clone()];
        at += 1;
        while matches!(way.last(), Some(Does::Drain)) && at < named.len() {
            way.push(named[at].clone());
            at += 1;
        }
        if way.ends_with(&[Does::Create]) && named.get(at) == Some(&Does::Undrain) {
            way.push(Does::Undrain);
            at += 1;
        }
        if !all.contains(&way) {
            all.push(way);
        }
    }
    if let Some((_, stay)) = said.split_once("to stay, set the tag to ") {
        let tag = stay.split_whitespace().next().unwrap_or_default();
        all.push(vec![Does::Tag(tag.to_owned()), Does::Create]);
    }
    if said.contains("commit them or put them back first") {
        all.push(vec![Does::Merge, last.clone()]);
    }
    let again = ["the same command again", "un the command again"];
    if again.iter().any(|w| said.contains(w)) && !all.contains(&vec![last.clone()]) {
        all.push(vec![last.clone()]);
    }
    all
}

/// The ways of the sentences that promise an end: those that say what switches
/// the plugins on, and the undrain's of an install that did not finish.
fn promised(said: &str) -> Vec<Vec<Does>> {
    const SAYS: [&str; 3] = [
        "may be switched off",
        "did not finish: ",
        "what finishes it: ",
    ];
    let ends = |line: &str| {
        let at = SAYS.iter().filter_map(|w| line.find(w)).min()?;
        Some(ways(&line[at..], &Does::Undrain))
    };
    said.lines().filter_map(ends).flatten().collect()
}

/// Why a promised way did not end the upgrade to `asked`, or None. A drain that
/// was a person's from before, `persons`, may stand.
fn broken(
    (f, d, state): (&Fake, &Dirs, &State),
    (asked, persons): (&str, bool),
    code: u8,
    whole: Option<&Snap>,
) -> Option<String> {
    let at = |now: &Now| (now.link.clone(), now.programs.clone(), tag_of(d));
    let there = at(&state.0.lock().unwrap());
    let to = asked.to_owned();
    if code != 0 {
        return Some(format!("a promised way ends {code}"));
    }
    if there != (to.clone(), to.clone(), to) {
        return Some(format!("a promised way to {asked} ends at {there:?}"));
    }
    let is = snap(f, d, state);
    let differs = |whole: &Snap| {
        let keys: BTreeSet<&String> = whole.keys().chain(is.keys()).collect();
        let mut other = keys.into_iter().filter(|k| whole.get(*k) != is.get(*k));
        other.next().map(|k| {
            let (is, whole) = (is.get(k), whole.get(k));
            format!("{k} differs from an uncut run's: {is:?}, not {whole:?}")
        })
    };
    wrong(f, d, state)
        .filter(|why| !persons || why != "it is drained")
        .or_else(|| whole.and_then(differs))
}

/// All that a run leaves: the machine's files, the notes and the factory.
type Snap = BTreeMap<String, String>;

fn snap(f: &Fake, d: &Dirs, state: &State) -> Snap {
    let root = d.root.path().display().to_string();
    let files = f.port().files(&a());
    // A run that was cut leaves its work folder, whose name no other takes.
    let kept = |path: &str| !path.contains("/root/tehas-release");
    let files = files.iter().filter(|(p, _)| kept(&format!("{p:?}")));
    let files = files.map(|(path, bytes)| {
        let text = String::from_utf8_lossy(bytes).replace(&root, "ROOT");
        (format!("{path:?}"), text)
    });
    let mut all: Snap = files.collect();
    for note in [Note::Drain, Note::Install] {
        let says = format!("{:?}", f.port().note(&name(), note));
        all.insert(format!("{note:?}"), says);
    }
    let now = state.0.lock().unwrap();
    let factory = format!("{} {} {}", now.link, now.programs, now.drained);
    all.insert("the factory".to_owned(), factory);
    all.insert(
        "factory.toml".to_owned(),
        d.factory().replace(&root, "ROOT"),
    );
    all
}

/// Why the factory does not stand as it should at the end of a way, or None.
fn wrong(f: &Fake, d: &Dirs, state: &State) -> Option<String> {
    let now = state.0.lock().unwrap();
    let tag = tag_of(d);
    let mut why = Vec::new();
    // Let go before anything moved, it runs on at the release it had, though
    // the tag has been written.
    let begun = matches!(
        provision::install_read(f, "a"),
        Ok(Some(provision::Install::Begun(_)))
    );
    if now.link != now.programs || (begun && now.link != tag) {
        why.push(format!(
            "the link is {}, the programs are {}, the tag is {tag}",
            now.link, now.programs
        ));
    }
    if now.drained {
        why.push("it is drained".to_owned());
    }
    if now.mute(&machine_env(f)) {
        why.push("it answers nothing".to_owned());
    }
    drop(now);
    if machine_env(f).contains("TEHAS_PLUGINS_OFF=") {
        why.push("its plugins are off".to_owned());
    }
    if upgrade_marked(f, "a") != Ok(false) {
        why.push("the upgrade's mark is on it".to_owned());
    }
    (!why.is_empty()).then(|| why.join(", "))
}

/// The release that `does` is asked to go to, if it is an upgrade.
fn aim(does: &Does, d: &Dirs, state: &State) -> Option<String> {
    let now = state.0.lock().unwrap();
    match does {
        Does::Upgrade(tag) => Some(tag.clone()),
        Does::Plain if now.programs == tag_of(d) && !now.newest.is_empty() => {
            Some(now.newest.clone())
        }
        Does::Refused(tag) => Some(tag.clone()),
        Does::Plain => Some(tag_of(d)),
        _ => None,
    }
}

/// How many steps a way has at most behind one cut. A second cut has one more,
/// for what was cut again is done anew.
const DEEP: usize = 4;

/// Does `first` on what `ready` makes, and then all that the words say, each
/// way in a run of its own, to its end. Gives how many ways end well and those
/// that do not, or None where the cut of `first` was not `met`. With `newer`, that
/// release came out after `first`. A promised way ends as `whole`, what an
/// uncut `first` leaves. No way is followed for more than `deep` steps.
async fn every_way(
    case: &str,
    deep: usize,
    seen: &mut BTreeSet<String>,
    (first, then): (&Does, &[Does]),
    ready: &impl Fn() -> (Fake, Dirs, State),
    met: impl Fn(&Fake, &State, u8) -> bool,
    (newer, whole): (Option<&str>, Option<&Snap>),
) -> Option<(usize, Vec<String>)> {
    let mut shut = Vec::new();
    let mut done = 0;
    // Each path is which of the named ways is taken at each step.
    let mut paths: Vec<Vec<usize>> = vec![Vec::new()];
    while let Some(path) = paths.pop() {
        common::drop_loaded();
        let (f, mut d, state) = ready();
        let persons = state.0.lock().unwrap().drained;
        let (mut asked, mut whole) = (aim(first, &d, &state), whole);
        let mut story = Vec::new();
        let mut last = first.clone();
        let (mut code, mut said) = run(&f, &mut d, first).await;
        if !met(&f, &state, code) {
            return None;
        }
        // The cause of the cut is gone.
        *f.cut_after.lock().unwrap() = None;
        f.interrupted.store(false, Ordering::Relaxed);
        {
            let mut now = state.0.lock().unwrap();
            (now.halfway, now.unread) = (false, false);
            if let Some(newer) = newer {
                newer.clone_into(&mut now.newest);
            }
        }
        story.push(format!("{first:?}: {code}: {said}"));
        for does in then {
            // A tag that a person sets is asked from then on, and what `first`
            // would have left is no measure any more.
            if let Does::Tag(tag) = does {
                (asked, whole) = (Some(tag.clone()), None);
            }
            (code, said) = run(&f, &mut d, does).await;
            last = match does {
                Does::Refused(tag) => Does::Upgrade(tag.clone()),
                _ => does.clone(),
            };
            story.push(format!("{does:?}: {code}: {}", said.trim()));
            // An undrain would let it work with the settings of the cut run.
            let off = machine_env(&f).contains("TEHAS_PLUGINS_OFF=");
            let undrains = ways(&said, &last).iter().any(|w| w[0] == Does::Undrain);
            if matches!(does, Does::Refused(_)) && off && undrains {
                let story = story.join("\n    ");
                shut.push(format!("{case}: names an undrain\n    {story}"));
            }
        }
        // A cut that leaves what another left, and names the same, is done.
        let left = {
            let now = state.0.lock().unwrap();
            let (env, record) = (machine_env(&f), provision::install_read(&f, "a"));
            let (mark, named) = (upgrade_marked(&f, "a"), ways(&said, &last));
            let tag = tag_of(&d);
            format!("{now:?} {env} {record:?} {mark:?} {named:?} {code} {tag}")
        };
        if path.is_empty() && !seen.insert(left) {
            return Some((0, shut));
        }
        let mut taken = path.iter();
        let mut tried: Vec<Vec<Does>> = Vec::new();
        'steps: loop {
            let mut named = ways(&said, &last);
            let stands = wrong(&f, &d, &state);
            // A command that did not end well is no end, however the factory
            // stands: what it names is done first.
            if stands.is_none() && (code == 0 || !tried.is_empty()) {
                done += 1;
                break;
            }
            let drained = state.0.lock().unwrap().drained;
            // Done, and it was drained before: the person lets it go.
            if code == 0 && drained && last != Does::Undrain {
                named = vec![vec![Does::Undrain]];
            }
            // The manual: a command that was cut is run again.
            let unnamed = named.is_empty();
            if code != 0 && named.is_empty() {
                named = vec![vec![last.clone()]];
            }
            // Nobody does a second time what has just led nowhere.
            named.retain(|way| !tried.contains(way));
            let Some(pick) = taken.next() else {
                if named.is_empty() || path.len() == deep {
                    shut.push(format!(
                        "{case}, by {path:?}: {}\n    {}",
                        stands.unwrap_or_default(),
                        story.join("\n    ")
                    ));
                } else {
                    for next in 0..named.len() {
                        let mut path = path.clone();
                        path.push(next);
                        paths.push(path);
                    }
                }
                break;
            };
            tried.push(named[*pick].clone());
            let may_refuse = said.contains("a create that refuses the tag names the way");
            let sure = promised(&said).contains(&named[*pick]);
            let mut cut_again = false;
            for does in &named[*pick] {
                // A promised way is held to what was asked before it.
                if !sure {
                    asked = aim(does, &d, &state).or(asked);
                }
                (code, said) = run(&f, &mut d, does).await;
                last = does.clone();
                story.push(format!("{does:?}: {code}: {}", said.trim()));
                // A second cut: a way that was cut itself has broken no promise,
                // and what it names, the same command too, is done anew.
                if code != 0 && said.contains("the disk is full") {
                    cut_again = true;
                    tried.clear();
                }
                let refused = said.contains("a create would install the older");
                let unnamed = unnamed || may_refuse;
                if *does == Does::Create && refused && !unnamed {
                    let story = story.join("\n    ");
                    shut.push(format!(
                        "{case}, by {path:?}: names a refused create\n    {story}"
                    ));
                    break 'steps;
                }
                if code != 0 {
                    break;
                }
            }
            // After an undrain it may be an upgrade whose own push silences the
            // program: that one stops as the first did, and its words go on.
            let silenced = matches!(last, Does::Upgrade(_))
                && state.0.lock().unwrap().mute(&machine_env(&f))
                && !promised(&said).is_empty();
            if let (true, false, Some(to)) = (sure, silenced || cut_again, &asked)
                && let Some(why) = broken((&f, &d, &state), (to, persons), code, whole)
            {
                let story = story.join("\n    ");
                shut.push(format!("{case}, by {path:?}: {why}\n    {story}"));
                break;
            }
        }
    }
    Some((done, shut))
}

/// How a run is cut.
#[derive(Clone, Copy, Debug)]
enum How {
    /// The interrupt meets the end of its nth call.
    After(usize),
    /// The interrupt ends the nth command on the machine.
    Ends(usize),
    /// Its nth call of the kind fails.
    Fails(Op, usize),
    /// That call fails, and the next of the kind after it too.
    Twice(Op, usize),
    /// The update, or the setup, ends between the link and the programs.
    Halfway,
}

fn cut(f: &Fake, state: &State, how: How) {
    match how {
        How::After(at) => *f.cut_after.lock().unwrap() = Some(at),
        How::Ends(at) => {
            let (cut, so_far) = (Arc::clone(&f.interrupted), AtomicUsize::new(0));
            f.port().guest(move |_, _, _, _| {
                let now = so_far.fetch_add(1, Ordering::Relaxed) + 1 == at;
                now.then(|| {
                    cut.store(true, Ordering::Relaxed);
                    ran(130, b"")
                })
            });
        }
        How::Fails(op, n) => {
            let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
            f.port().fail(op, Times::Nth(n), full);
        }
        How::Twice(op, n) => {
            for _ in 0..2 {
                let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
                f.port().fail(op, Times::Nth(n), full);
            }
        }
        How::Halfway => state.0.lock().unwrap().halfway = true,
    }
}

/// A kind of cut by its name, made for the nth place.
type Kind = (&'static str, fn(usize) -> How);

/// Which cuts of a run are made. Most cut it once; `push twice` fails the next
/// push after it too, which is in a command that the words name.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cuts {
    Every,
    /// After the first and the last call, and on both sides of the settings, of
    /// the update, of the installer and of the setup.
    Few,
}

/// The calls of an uncut `first` after which [`Cuts::Few`] cuts it.
async fn few(first: &Does, ready: &impl Fn() -> (Fake, Dirs, State)) -> BTreeSet<usize> {
    const SIDES: [&str; 4] = [
        "instance/instance.env",
        "/bin/tehas update --to ",
        "/install --version ",
        "/current/bin/tehas setup",
    ];
    let (f, mut d, _state) = ready();
    run(&f, &mut d, first).await;
    let calls = f.calls();
    let mut at = BTreeSet::from([1, calls.len()]);
    for side in SIDES {
        if let Some(before) = calls.iter().position(|c| c.contains(side)) {
            at.extend([before, before + 1]);
        }
    }
    at
}

/// Cuts `first` on what `ready` makes, does what a person has in mind `then`,
/// and follows the words.
async fn cut_and_follow(
    case: &str,
    cuts: Cuts,
    (first, then): (&Does, &[Does]),
    ready: impl Fn() -> (Fake, Dirs, State),
    newer: Option<&str>,
) {
    let mut seen = BTreeSet::new();
    let mut shut = Vec::new();
    let kinds: [Kind; 9] = [
        ("after", How::After),
        ("halfway", |_| How::Halfway),
        ("ends", How::Ends),
        ("exec", |n| How::Fails(Op::Exec, n - 1)),
        ("push", |n| How::Fails(Op::Push, n - 1)),
        ("put", |n| How::Fails(Op::Put, n - 1)),
        ("set note", |n| How::Fails(Op::SetNote, n - 1)),
        ("clear note", |n| How::Fails(Op::ClearNote, n - 1)),
        ("push twice", |n| How::Twice(Op::Push, n - 1)),
    ];
    let (kinds, few) = match cuts {
        Cuts::Every => (&kinds[..], None),
        Cuts::Few => (&kinds[..2], Some(few(first, &ready).await)),
    };
    let whole = {
        let (f, mut d, state) = ready();
        // What the running release refuses is not in its way here.
        state.0.lock().unwrap().refuses = None;
        let (code, said) = run(&f, &mut d, first).await;
        assert!(code == 0 || *first == Does::Create, "{case}: {said}");
        (code == 0).then(|| snap(&f, &d, &state))
    };
    for (kind, how) in kinds {
        for n in 1.. {
            if let (Some(few), "after") = (&few, *kind) {
                if few.last() < Some(&n) {
                    break;
                }
                if !few.contains(&n) {
                    continue;
                }
            }
            let how = how(n);
            let ready = || {
                let (f, d, state) = ready();
                cut(&f, &state, how);
                (f, d, state)
            };
            // The last of a kind meets no cut.
            let met = |f: &Fake, state: &State, code: u8| match how {
                How::After(at) => f.calls().len() >= at,
                How::Ends(_) => f.interrupted.load(Ordering::Relaxed),
                How::Fails(..) | How::Twice(..) => code != 0 || n < 40,
                How::Halfway => n == 1 && !state.0.lock().unwrap().halfway,
            };
            let case = format!("{case}, cut {kind} {n}");
            let deep = DEEP + usize::from(matches!(how, How::Twice(..)));
            let went = every_way(
                &case,
                deep,
                &mut seen,
                (first, then),
                &ready,
                met,
                (newer, whole.as_ref()),
            )
            .await;
            let Some((_, bad)) = went else {
                break;
            };
            shut.extend(bad);
            // Enough to say what is wrong.
            if shut.len() > 40 {
                all_open(&shut);
            }
        }
    }
    all_open(&shut);
}

fn all_open(shut: &[String]) {
    let shown: Vec<_> = shut.iter().take(3).cloned().collect();
    assert!(shut.is_empty(), "{}:\n{}", shut.len(), shown.join("\n\n"));
}

pub(super) const TWO_THREE: &str = "v2.3.0-alpha.3";
pub(super) const TWO_TWO: &str = "v2.2.2";

/// An upgrade that is cut, whose words are then followed.
async fn cut_upgrade(cuts: Cuts, behind: bool, from: &str, to: &str) {
    let ready = || factory(behind, from, to, from);
    let case = format!("{from} to {to}, behind the gateway {behind}");
    let first = Does::Upgrade(to.to_owned());
    cut_and_follow(&case, cuts, (&first, &[]), ready, None).await;
}

/// The same where a person had drained the factory before.
async fn cut_upgrade_under_a_drain(cuts: Cuts, from: &str, to: &str) {
    let ready = || {
        let (f, d, state) = factory(false, from, to, from);
        state.0.lock().unwrap().drained = true;
        (f, d, state)
    };
    let case = format!("{from} to {to}, drained by a person");
    let first = Does::Upgrade(to.to_owned());
    cut_and_follow(&case, cuts, (&first, &[]), ready, None).await;
}

/// An upgrade without `--tag` that is cut: up to the newest release, or back to
/// the one in `factory.toml`, which is `merged` or not. With `newer`, that
/// release comes out after the cut.
async fn cut_plain(
    cuts: Cuts,
    (from, to, back): (&str, &str, bool),
    merged: bool,
    newer: Option<&str>,
) {
    let ready = || {
        let (f, mut d, state) = factory(false, from, to, from);
        if let Some(newer) = newer {
            give_release(&f, newer);
        }
        state.0.lock().unwrap().newest = if back { from } else { to }.to_owned();
        if back {
            set_tag(&mut d, to);
        }
        if merged {
            merge(&f, &d);
        }
        (f, d, state)
    };
    let case = format!("plain, {from} to {to}, merged {merged}, then {newer:?}");
    cut_and_follow(&case, cuts, (&Does::Plain, &[]), ready, newer).await;
}

/// A create at `tag` that is cut, of a drained factory at `runs`.
async fn cut_create(cuts: Cuts, behind: bool, runs: &str, tag: &str) {
    for stopped in [false, true] {
        let ready = || {
            let (f, d, state) = factory(behind, runs, tag, tag);
            state.0.lock().unwrap().drained = true;
            if stopped {
                f.at(Presence::Stopped);
            }
            (f, d, state)
        };
        let case = format!("create at {tag} on {runs}, stopped {stopped}, behind {behind}");
        cut_and_follow(&case, cuts, (&Does::Create, &[]), ready, None).await;
    }
}

/// The upgrade is cut and its tag taken back, or never committed: the create at
/// the tag from before ends it, or names what does.
async fn cut_and_tag_taken_back(cuts: Cuts, from: &str, to: &str) {
    let ready = || factory(false, from, to, from);
    let case = format!("{from} to {to}, its tag taken back");
    let then = [Does::Tag(from.to_owned()), Does::Create];
    let first = Does::Upgrade(to.to_owned());
    cut_and_follow(&case, cuts, (&first, &then), ready, None).await;
}

/// A way back to before 2.2 is cut, and the run to another tag after it is
/// refused before it changes anything. Behind the gateway there is no such way
/// back to cut: the older release is refused there.
async fn cut_way_back_then_refused(cuts: Cuts) {
    for to in ["v2.2.1", TWO_TWO] {
        let ready = || {
            let (f, d, state) = factory(false, TWO_TWO, BACK_TO_TWO_ONE, TWO_TWO);
            give_release(&f, to);
            (f, d, state)
        };
        let case = format!("back to {BACK_TO_TWO_ONE}, then {to} refused");
        let first = Does::Upgrade(BACK_TO_TWO_ONE.to_owned());
        let then = [Does::Refused(to.to_owned())];
        cut_and_follow(&case, cuts, (&first, &then), ready, None).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_refusal_after_a_cut_way_back_is_ended_by_what_it_names() {
    cut_way_back_then_refused(Cuts::Few).await;
}

/// Back to the line before, with a value taken out of the settings that the
/// older release refuses and the machine still has.
async fn cut_way_back_over_a_refused_value(cuts: Cuts) {
    const NEW_VALUE: &str = "TEHAS_CONTROL_ISSUE_TITLE=x";
    let ready = || {
        let (f, d, state) = factory(false, TWO_THREE, TWO_TWO, TWO_THREE);
        state.0.lock().unwrap().refuses = Some((TWO_TWO.to_owned(), NEW_VALUE));
        runs_on(&f, &format!("{}{NEW_VALUE}\n", upstream_block()));
        (f, d, state)
    };
    let first = Does::Upgrade(TWO_TWO.to_owned());
    cut_and_follow(
        "back over a refused value",
        cuts,
        (&first, &[]),
        ready,
        None,
    )
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_way_up_cut_anywhere_is_ended_by_what_it_names() {
    cut_upgrade(Cuts::Every, false, TWO_TWO, TWO_THREE).await;
}

#[tokio::test(start_paused = true)]
async fn a_way_back_to_the_line_before_cut_anywhere_is_ended_by_what_it_names() {
    cut_upgrade(Cuts::Every, false, TWO_THREE, TWO_TWO).await;
}

#[tokio::test(start_paused = true)]
async fn a_way_back_within_a_line_cut_anywhere_is_ended_by_what_it_names() {
    cut_upgrade(Cuts::Every, false, TWO_TWO, "v2.2.1").await;
}

/// The releases are compared as numbers: 2.31 is past 2.30, and 2.10 past 2.9.
#[tokio::test(start_paused = true)]
async fn a_way_back_over_two_digits_cut_anywhere_is_ended_by_what_it_names() {
    cut_upgrade(Cuts::Every, false, "v2.31.0", "v2.30.0").await;
}

#[tokio::test(start_paused = true)]
async fn a_way_back_from_two_digits_to_one_cut_anywhere_is_ended_by_what_it_names() {
    cut_upgrade(Cuts::Every, false, "v2.10.0", "v2.9.0").await;
}

#[tokio::test(start_paused = true)]
async fn an_upgrade_without_a_tag_cut_anywhere_is_ended_by_what_it_names() {
    cut_plain(Cuts::Every, (TWO_TWO, TWO_THREE, false), true, None).await;
}

/// The roads without `--tag`.
async fn plain_roads(cuts: Cuts) {
    cut_plain(cuts, ("v2.30.0", "v2.31.0", false), true, Some("v2.32.0")).await;
    for merged in [true, false] {
        cut_plain(cuts, (TWO_THREE, TWO_TWO, true), merged, None).await;
        cut_plain(cuts, (TWO_TWO, BACK_TO_TWO_ONE, true), merged, None).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_road_without_a_tag_cut_beside_its_steps_is_ended_by_what_it_names() {
    plain_roads(Cuts::Few).await;
}

/// The settings hold a line that the release on the machine refuses, and the
/// upgrade pushes it: from then on that release's program answers nothing.
async fn cut_way_up_over_a_new_line(cuts: Cuts, behind: bool, from: &str, to: &str) {
    const NEW_LINE: &str = "TEHAS_CONTROL_ISSUE_TITLE=x";
    for first in [Does::Upgrade(to.to_owned()), Does::Plain] {
        let ready = || {
            let (f, d, state) = factory(behind, from, to, from);
            factory_sets(&d, Some(NEW_LINE));
            {
                let mut now = state.0.lock().unwrap();
                now.refuses = Some((from.to_owned(), NEW_LINE));
                to.clone_into(&mut now.newest);
            }
            (f, d, state)
        };
        let case = format!("{from} to {to} with a new line, behind the gateway {behind}");
        cut_and_follow(&case, cuts, (&first, &[]), ready, None).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_way_up_over_a_new_line_cut_beside_its_steps_is_ended_by_what_it_names() {
    cut_way_up_over_a_new_line(Cuts::Few, false, TWO_TWO, TWO_THREE).await;
    cut_way_up_over_a_new_line(Cuts::Few, true, TWO_TWO, TWO_THREE).await;
    cut_way_up_over_a_new_line(Cuts::Few, false, "v2.2.1", TWO_TWO).await;
}

/// What is named on the way up and on the way back, also where the program
/// answers nothing.
#[tokio::test(start_paused = true)]
async fn the_words_name_a_create_on_the_way_up_and_the_upgrade_on_the_way_back() {
    const OFF: &str =
        "the plugins of a may be switched off, and an undrain does not switch them on: ";
    const CREATE: &str = "sudo industry factory create a does, and sudo industry factory \
                          undrain a then ends the drain";
    for (from, to) in [("v2.30.0", "v2.31.0"), ("v2.31.0", "v2.30.0")] {
        let (f, mut d, state) = factory(false, from, to, from);
        state.0.lock().unwrap().halfway = true;
        let (code, said) = run(&f, &mut d, &Does::Upgrade(to.to_owned())).await;
        assert_eq!(code, 1, "{said}");
        let back = format!("sudo industry factory upgrade a --tag {to} does");
        let on = if to == "v2.30.0" { &back } else { CREATE };
        assert!(said.ends_with(&format!("{OFF}{on}")), "{said}");
        let on = format!("to go on with {to}, run sudo industry factory upgrade a --tag {to}:");
        assert_eq!(said.contains(&on), to == "v2.30.0", "{said}");
        state.0.lock().unwrap().silent = true;
        let (_, said) = run(&f, &mut d, &Does::Undrain).await;
        let refused = "; a create that refuses the tag names the way";
        assert!(said.contains(&format!("{CREATE}{refused}")), "{said}");
        let (_, said) = run(&f, &mut d, &Does::Upgrade(to.to_owned())).await;
        let ends = "sudo industry factory undrain a then ends the drain that an upgrade left";
        assert!(said.contains(&format!("{ends}{refused}")), "{said}");
    }
}

/// The drain that a cut upgrade left is no person's: cut again, the next one
/// names what ends it.
#[tokio::test(start_paused = true)]
async fn an_upgrade_that_is_cut_twice_still_names_the_end_of_its_drain() {
    let (f, mut d, state) = factory(false, TWO_TWO, TWO_THREE, TWO_TWO);
    for time in ["first", "second"] {
        {
            let mut now = state.0.lock().unwrap();
            now.halfway = true;
            assert_eq!(now.drained, time == "second");
        }
        let (code, said) = run(&f, &mut d, &Does::Upgrade(TWO_THREE.to_owned())).await;
        assert_eq!(code, 1, "{time}: {said}");
        let on = "sudo industry factory create a does, and sudo industry factory undrain a \
                  then ends the drain";
        assert!(said.ends_with(on), "{time}: {said}");
    }
}

/// A drain that a person placed before the upgrade is that person's to end:
/// the words name no undrain for it, and the create leaves it.
#[tokio::test(start_paused = true)]
async fn the_words_leave_a_persons_drain_to_the_person() {
    let (f, mut d, state) = factory(false, TWO_TWO, TWO_THREE, TWO_TWO);
    {
        let mut now = state.0.lock().unwrap();
        (now.halfway, now.drained) = (true, true);
    }
    let (code, said) = run(&f, &mut d, &Does::Upgrade(TWO_THREE.to_owned())).await;
    assert_eq!(code, 1, "{said}");
    let on = "sudo industry factory create a does; the drain was there before, and it stays \
              until you end it";
    assert!(said.ends_with(on), "{said}");
    assert!(!said.contains("factory undrain"), "{said}");
    state.0.lock().unwrap().halfway = false;
    assert_eq!(run(&f, &mut d, &Does::Create).await.0, 0);
    let now = state.0.lock().unwrap();
    assert!(now.drained && now.programs == TWO_THREE, "{now:?}");
}

/// Before 2.2 the factory is left drained for the way back to go on, and that
/// run is named with its tag where none was typed.
#[tokio::test(start_paused = true)]
async fn a_way_back_before_two_two_is_named_with_its_tag() {
    let tag = format!("sudo industry factory upgrade a --tag {BACK_TO_TWO_ONE}");
    let same = "the same command again".to_owned();
    for (first, on) in [
        (Does::Plain, tag),
        (Does::Upgrade(BACK_TO_TWO_ONE.to_owned()), same),
    ] {
        let (f, mut d, state) = factory(false, TWO_TWO, BACK_TO_TWO_ONE, BACK_TO_TWO_ONE);
        state.0.lock().unwrap().halfway = true;
        let (code, said) = run(&f, &mut d, &first).await;
        assert_eq!(code, 1, "{said}");
        let says = format!("leave it drained, and run {on} once the cause is gone; the plugins");
        assert!(said.contains(&says), "{said}");
    }
}

/// The tag alone may wait for its merge. Any other change is its author's, and
/// one of the tag to another release too.
#[tokio::test(start_paused = true)]
async fn an_upgrade_goes_on_over_its_own_tag_and_no_other_change() {
    let other = format!("{TWO_THREE}.1");
    let tag = |t: &str| format!("tag = \"{t}\"");
    for (is, code) in [
        (tag(TWO_THREE), 0),
        (tag(&other), 78),
        (format!("{}\n# mine", tag(TWO_THREE)), 78),
        (format!("{}\npriority = \"low\"", tag(TWO_THREE)), 78),
        (format!("{}\n# mine", tag(TWO_TWO)), 78),
        (format!("{} # mine", tag(TWO_THREE)), 78),
        (format!("[x]\n{}", tag(TWO_THREE)), 78),
    ] {
        let (f, mut d, state) = factory(false, TWO_TWO, TWO_THREE, TWO_TWO);
        let file = d.repo.join("factories/a/factory.toml");
        let now = d.factory().replace(&tag(TWO_TWO), &is);
        std::fs::write(&file, &now).unwrap();
        let (ends, said) = run(&f, &mut d, &Does::Upgrade(TWO_THREE.to_owned())).await;
        assert_eq!(ends, code, "{is}: {said}");
        assert_eq!(d.factory(), now, "{is}");
        let at = state.0.lock().unwrap().programs.clone();
        assert_eq!(at == TWO_THREE, code == 0, "{is}");
    }
}

/// Every other road.
async fn other_roads(cuts: Cuts) {
    cut_upgrade(cuts, true, TWO_TWO, TWO_THREE).await;
    cut_upgrade(cuts, true, TWO_THREE, TWO_TWO).await;
    cut_way_back_over_a_refused_value(cuts).await;
    cut_upgrade(cuts, false, "v2.2.1", TWO_TWO).await;
    cut_upgrade(cuts, false, BACK_TO_TWO_ONE, TWO_TWO).await;
    cut_upgrade(cuts, false, TWO_TWO, BACK_TO_TWO_ONE).await;
    cut_upgrade(cuts, false, TWO_THREE, BACK_TO_TWO_ONE).await;
}

/// A create that is cut, and one after a cut upgrade.
async fn creates(cuts: Cuts) {
    cut_and_tag_taken_back(cuts, TWO_TWO, TWO_THREE).await;
    cut_and_tag_taken_back(cuts, TWO_THREE, TWO_TWO).await;
    cut_create(cuts, false, TWO_THREE, TWO_THREE).await;
    cut_create(cuts, true, TWO_TWO, TWO_TWO).await;
    cut_create(cuts, false, "v2.2.1", TWO_TWO).await;
    cut_create(cuts, true, TWO_TWO, TWO_THREE).await;
}

#[tokio::test(start_paused = true)]
async fn every_other_road_cut_beside_its_steps_is_ended_by_what_it_names() {
    other_roads(Cuts::Few).await;
}

#[tokio::test(start_paused = true)]
async fn a_create_cut_beside_its_steps_is_ended_by_what_it_names() {
    creates(Cuts::Few).await;
}

/// The roads of a factory that a person had drained.
async fn drained_roads(cuts: Cuts) {
    for (from, to) in [
        (TWO_TWO, TWO_THREE),
        (TWO_THREE, TWO_TWO),
        (TWO_TWO, "v2.2.1"),
        (TWO_TWO, BACK_TO_TWO_ONE),
    ] {
        cut_upgrade_under_a_drain(cuts, from, to).await;
    }
}

#[tokio::test(start_paused = true)]
async fn an_upgrade_of_a_drained_factory_cut_beside_its_steps_is_ended_by_what_it_names() {
    drained_roads(Cuts::Few).await;
}

/// How a machine answers at the first command.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Answers {
    All,
    /// Its factory's program answers nothing until it is set up again.
    NoProgram,
    /// It does not say where the link leads, until the first command ended.
    NoLink,
}

/// The link, the programs and the settings at the older or the newer release
/// in every mix, the factory drained or not: whatever a person runs first, the
/// words lead to an end, also where the program answers nothing.
async fn every_mix(pairs: &[(&str, &str)]) {
    let mut shut = Vec::new();
    for &(old, new) in pairs {
        for answers in [Answers::All, Answers::NoProgram, Answers::NoLink] {
            for mix in 0..16 {
                let pick = |bit: usize| if mix & bit == 0 { old } else { new };
                let (link, programs, toml) = (pick(1), pick(2), pick(4));
                let drained = mix & 8 != 0;
                for first in [Does::Create, Does::Upgrade(toml.to_owned())] {
                    let ready = || {
                        let (f, d, state) = factory(false, old, new, toml);
                        {
                            let mut now = state.0.lock().unwrap();
                            (now.link, now.programs) = (link.to_owned(), programs.to_owned());
                            now.drained = drained;
                            now.silent = answers == Answers::NoProgram;
                            now.unread = answers == Answers::NoLink;
                        }
                        (f, d, state)
                    };
                    let case = format!(
                        "link {link}, programs {programs}, tag {toml}, drained {drained}, {answers:?}"
                    );
                    let (_, bad) = every_way(
                        &case,
                        DEEP,
                        &mut BTreeSet::new(),
                        (&first, &[]),
                        &ready,
                        |_, _, _| true,
                        (None, None),
                    )
                    .await
                    .unwrap();
                    shut.extend(bad);
                }
            }
        }
    }
    all_open(&shut);
}

#[tokio::test(start_paused = true)]
async fn whatever_the_machine_and_the_settings_say_a_way_is_open() {
    every_mix(&[(TWO_TWO, TWO_THREE)]).await;
}

/// The whole replay. `scripts/ignored-tests.sh` runs it before a beta, a candidate
/// and a final; run it by hand after a change of what a create or an upgrade says.
/// A second cut is made too, as [`Cuts`] says.
#[tokio::test(start_paused = true)]
#[ignore = "minutes long: cargo test -p provision --features fakes --test it -- --ignored lifecycle::ways"]
async fn every_other_road_cut_anywhere_is_ended_by_what_it_names() {
    other_roads(Cuts::Every).await;
    plain_roads(Cuts::Every).await;
    cut_way_back_then_refused(Cuts::Every).await;
}

/// The same of a factory that a person had drained.
#[tokio::test(start_paused = true)]
#[ignore = "minutes long: cargo test -p provision --features fakes --test it -- --ignored lifecycle::ways"]
async fn an_upgrade_of_a_drained_factory_cut_anywhere_is_ended_by_what_it_names() {
    drained_roads(Cuts::Every).await;
}

/// The same of the creates.
#[tokio::test(start_paused = true)]
#[ignore = "minutes long: cargo test -p provision --features fakes --test it -- --ignored lifecycle::ways"]
async fn a_create_cut_anywhere_is_ended_by_what_it_names() {
    creates(Cuts::Every).await;
}

/// The same of the other releases.
#[tokio::test(start_paused = true)]
#[ignore = "minutes long: cargo test -p provision --features fakes --test it -- --ignored lifecycle::ways"]
async fn whatever_other_releases_the_machine_and_the_settings_say_a_way_is_open() {
    every_mix(&[("v2.2.1", TWO_TWO), (BACK_TO_TWO_ONE, TWO_TWO)]).await;
}

/// The disk stays full over every command that the words name, and is freed
/// at last: each that writes says the disk in its last line, and the last one
/// then ends it.
#[tokio::test(start_paused = true)]
async fn a_disk_that_stays_full_is_the_last_word_of_each_command() {
    // Back up to the release before: the other way round a create is refused
    // before it writes anything, and names the upgrade.
    let (from, to) = (TWO_THREE, TWO_TWO);
    common::drop_loaded();
    let (f, mut d, state) = factory(false, from, to, from);
    let (code, said) = run(&f, &mut d, &Does::Upgrade(to.to_owned())).await;
    assert_eq!(code, 0, "{said}");
    run(&f, &mut d, &Does::Tag(from.to_owned())).await;
    let finish = Does::Upgrade(from.to_owned());
    for does in [
        &Does::Create,
        &Does::Create,
        &Does::Drain,
        &Does::Create,
        &Does::Undrain,
        &finish,
    ] {
        let pushes = !matches!(does, Does::Drain | Does::Undrain);
        if pushes {
            let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
            f.port().fail(Op::Push, Times::Nth(0), full);
        }
        let (code, said) = run(&f, &mut d, does).await;
        let last = said.trim_end().lines().last().unwrap_or_default();
        assert!(
            !pushes || code != 0 && last.contains("the disk is full"),
            "{does:?}: {code}: {said}"
        );
    }
    // The disk is freed, and the last command is run again.
    let (code, said) = run(&f, &mut d, &finish).await;
    assert_eq!(code, 0, "{said}");
    let left = wrong(&f, &d, &state);
    assert!(
        left.is_none() || left.as_deref() == Some("it is drained"),
        "{left:?}: {said}"
    );
    if left.is_some() {
        let (code, said) = run(&f, &mut d, &Does::Undrain).await;
        assert_eq!((code, wrong(&f, &d, &state)), (0, None), "{said}");
    }
}
