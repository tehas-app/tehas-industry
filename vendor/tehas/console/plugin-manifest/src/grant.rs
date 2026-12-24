//! The grants a plugin may ask for, and nothing else.
//!
//! The standard's §5 says it plainly (`tehas-standard` `std4/plugins.md:493-495`):
//! "A plugin **asks** by name in `asks`; a grant gives a value only on a
//! host. Names are `name` or `name:<value>`. A host refuses a name it does
//! not know." Its conformance rule (`:20-23`) reads a plain statement of what
//! a host does as a MUST, so refusing an unknown name is required, not
//! courteous: a manifest that asks `weather:` must fail here rather than
//! install and be granted nothing in silence.
//!
//! What a name *earns* is decided elsewhere. Nothing is granted from a
//! manifest (`docs/specs/2026-11-25-plugins-2.0.0-operator.md:841-848`): for
//! our own plugins the signed vetted entry is the grant, and for a
//! third-party plugin a person approves each destination by name. This module
//! only knows the words, so that a plugin's author learns the difference
//! before the host runs anything.
//!
//! The list is the standard's §5, common and admin-given, plus the two the
//! operator's own specs add. §5 `:228` says a host may add its own and lists
//! them in its spec; these are ours, and the provenance of every name is the
//! comment beside it. `view:<id>` and `skill:<id>` are host additions, not
//! §5 names: `docs/specs/2026-11-21-plugins-v2.md:65,68` and
//! `docs/specs/2026-11-21-plugins-v2-chats.md:49`. The standard lists
//! neither, which it is wrong about and has been told. `frame` is a host
//! addition too, as §5 and §12 let a host make: the floating spec's 6.5
//! (`docs/specs/2026-11-25-plugins-operator-floating.md`, revision 10,
//! decision 84). The manifest asks it bare; the pages are the admin's
//! `frame:<id>=<url>` words, which [`frame_page`] checks.
//!
//! A run with `ctx.viewer` runs with fewer words than it is granted
//! (floating 6.2): keep, record, issue and model words as 6.2 says, plus
//! the network words, because a run that holds the signed-in login sends
//! nothing out. [`withheld_from_viewer`] knows each withheld word and
//! [`viewer_run_words`] cuts them out of a grants line.

/// The most characters a parameterised name's value may hold.
const VALUE_MAX: usize = 64;

/// The names of `live:`, floating 5.5. Four, so a plugin's at most 4 asks
/// follow from each being asked once.
const LIVE: [&str; 4] = ["status", "running", "analytics", "plugins"];

/// The days of `clock:`, from `mon`.
pub(super) const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The most times of day a plugin's `clock:` words may name (floating 1.6),
/// and so the most one word may name: its grammar bounds the word, not
/// [`VALUE_MAX`].
pub(super) const CLOCK_TIMES_MAX: usize = 24;

/// The longest `every:` period, 720h, in minutes.
const EVERY_MAX: u64 = 720 * 60;

/// The names with no value on them, each §5's at the line noted.
const PLAIN: [&str; 19] = [
    "product",         // :217
    "history",         // :217
    "files",           // :217
    "cycles",          // :217
    "issues",          // :217
    "pages",           // :217
    "keep",            // :219, a private /state
    "model:images",    // :220-221, a name of its own, not a token count
    "feed:advisories", // :219, and named again below by its shape
    "industry:logs",   // :219
    "view",            // :221
    "menu",            // :221
    "record",          // :222
    "issue:draft",     // :222
    "issue:advisory",  // :235-239
    "net:", // :223, written so by the standard; in 2.1 only an adapter reaches the network (operator :872)
    "http", // :227, an adapter's alone; the manifest's kind decides
    "viewer:login", // :224-227
    "frame", // the host's own, floating 6.5: an outside page, which the admin names
];

/// The most pages one plugin's `frame:` words may give (floating 6.5).
const FRAME_PAGES: usize = 4;

/// The longest a `frame:` URL may be, in bytes (floating 6.5).
const FRAME_URL_MAX: usize = 512;

/// Whether `word` is a grant 2.0 knows. The reason says what a near miss
/// wanted, so `feed:` alone and `feed:mesh` do not come back the same.
pub fn check(word: &str) -> Result<(), String> {
    if PLAIN.contains(&word) {
        return Ok(());
    }
    let Some((front, value)) = word.split_once(':') else {
        return Err(not_a_grant());
    };
    if front == "frame" {
        return Err(
            "frame: a manifest asks frame bare; the pages are the admin's grant, frame:<id>=<url>"
                .to_string(),
        );
    }
    if value.is_empty() {
        return Err(format!(
            "{}: wants a value after the colon",
            super::shown(front, is_value(front))
        ));
    }
    if value.len() > VALUE_MAX && front != "clock" {
        return Err(format!(
            "{}: its value is over {VALUE_MAX} characters",
            super::shown(front, is_value(front))
        ));
    }
    match front {
        // :220. A token budget for one run.
        "model" if is_number(value) => Ok(()),
        // :221 and 6.3, and this reader's pairing of an entry to its id.
        // `skill:` and `view:` are the host's own, from its v2 specs.
        "action" | "tool" | "view" if super::is_action_id(value) => Ok(()),
        "skill" if super::is_skill_id(value) => Ok(()),
        // :218. Which feeds exist is the host's and the vetted entry's, so
        // only that the name is a word is checked here.
        "feed" if is_value(value) => Ok(()),
        // Floating 5.5: a closed list; a later minor may add a name.
        "live" if LIVE.contains(&value) => Ok(()),
        "live" => Err(format!(
            "live: {} is not one of {}",
            super::shown(value, is_value(value)),
            LIVE.join(", ")
        )),
        // :219.
        "industry" if is_value(value) => Ok(()),
        // Floating 1.6. The laws over all of a plugin's asks, one kind, four
        // words, 24 times a day and the floor with `model`, are the
        // manifest reader's.
        "every" => every(value).map(|_| ()),
        "clock" => clock(value).map(|_| ()),
        // :222 and :231. The policy an admin attaches to a gate
        // (`hook:before:<event>=<policy>`) is the grant's, never a
        // manifest's, so a `=` in an ask names nothing.
        "hook" if is_hook(value) => Ok(()),
        // :233.
        "phase" if super::is_action_id(value) => Ok(()),
        // :234.
        "answer" if is_value(value) => Ok(()),
        // :648, §14.
        "device" if is_value(value) => Ok(()),
        _ => Err(not_a_grant()),
    }
}

/// Why a word is not a grant. The list is not shown: it is the standard's
/// §5 and the host's own, and a plugin's author reads those, not a host's
/// error text.
fn not_a_grant() -> String {
    "is not a grant 2.0 knows, of the standard's §5 and the host's own list".to_string()
}

/// A value of lower-case letters, digits and `._-`.
fn is_value(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// A token count, as `model:<tokens>` wants.
fn is_number(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Whether a run with `ctx.viewer` is withheld `word` (floating 6.2):
/// `keep`, `record`, any `issue:*` and any `model:` word, both the budget
/// and `model:images`, so nothing that could hold the login is kept,
/// filed, recorded or sent to a model; and `http` and any `net:` word,
/// because a run that holds the signed-in login sends nothing out. A word
/// that only looks near, like `keeps`, bare `model` or `network`, is not
/// withheld.
pub fn withheld_from_viewer(word: &str) -> bool {
    matches!(word, "keep" | "record" | "http")
        || word.starts_with("issue:")
        || word.starts_with("model:")
        || word.starts_with("net:")
}

/// The words of a viewer run's grants line: `words` without the withheld,
/// in their order (floating 6.2).
pub fn viewer_run_words(words: &[String]) -> Vec<String> {
    words
        .iter()
        .filter(|w| !withheld_from_viewer(w))
        .cloned()
        .collect()
}

/// Whether `word` is a token budget, `model:<tokens>`: the ask the 1h floor
/// of `every:` follows.
pub fn is_model_budget(word: &str) -> bool {
    word.strip_prefix("model:").is_some_and(is_number)
}

/// A schedule word, read: `every:` in minutes, or `clock:` as a set of days
/// (bit 0 `mon` to bit 6 `sun`) and minutes of the day.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Schedule {
    Every(u32),
    Clock { days: u8, times: Vec<u16> },
}

/// The schedule `word` asks, or `None` when it is not a well formed
/// `every:` or `clock:` word.
pub(super) fn schedule(word: &str) -> Option<Schedule> {
    match word.split_once(':')? {
        ("every", v) => every(v).ok().map(Schedule::Every),
        ("clock", v) => clock(v)
            .ok()
            .map(|(days, times)| Schedule::Clock { days, times }),
        _ => None,
    }
}

/// `<n>m` or `<n>h`, 1m to 720h, in its largest whole unit. The minutes.
fn every(v: &str) -> Result<u32, String> {
    let split = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    let (n, unit) = v.split_at(split);
    if n.is_empty() {
        return Err("every: expected <n>m or <n>h, such as every:5m".to_string());
    }
    if unit.is_empty() {
        let n = super::shown(v, true);
        return Err(format!("every: {n} has no unit, and means every:{n}h"));
    }
    let per = match unit {
        "m" => 1,
        "h" => 60,
        _ => {
            return Err(format!(
                "every: the unit is m or h, not {}",
                super::shown(unit, false)
            ))
        }
    };
    let minutes = n.parse::<u64>().ok().and_then(|n| n.checked_mul(per));
    let minutes = match minutes {
        Some(0) => return Err("every: the period is at least 1m".to_string()),
        Some(m) if m <= EVERY_MAX => m,
        _ => return Err("every: the period is at most 720h".to_string()),
    };
    let one = if minutes % 60 == 0 {
        format!("{}h", minutes / 60)
    } else {
        format!("{minutes}m")
    };
    if one != v {
        return Err(format!(
            "every: {} is written every:{one}",
            super::shown(v, true)
        ));
    }
    Ok(minutes as u32)
}

/// `<days>@<times>`: the days as bits, and the times as minutes of the day.
fn clock(v: &str) -> Result<(u8, Vec<u16>), String> {
    let Some((days, times)) = v.split_once('@') else {
        return Err("clock: expected <days>@<times>, such as clock:mon-fri@06:00".to_string());
    };
    let mut set = 0u8;
    if days == "daily" {
        set = 0x7f;
    } else {
        for item in days.split(',') {
            let (a, b) = match item.split_once('-') {
                Some((a, b)) => (day(a), day(b)),
                None => (day(item), day(item)),
            };
            let (Some(a), Some(b)) = (a, b) else {
                return Err(format!(
                    "clock: {} is not daily, a day of mon to sun or a range of them",
                    super::shown(item, false)
                ));
            };
            if item.contains('-') && a >= b {
                return Err(format!(
                    "clock: the range {} does not run forward",
                    super::shown(item, true)
                ));
            }
            for (d, name) in DAYS.iter().enumerate().take(b + 1).skip(a) {
                if set & (1 << d) != 0 {
                    return Err(format!("clock: {name} is named twice"));
                }
                set |= 1 << d;
            }
        }
    }
    let mut minutes = Vec::new();
    if times.split(',').count() > CLOCK_TIMES_MAX {
        return Err(format!(
            "clock: at most {CLOCK_TIMES_MAX} times, the most a day may hold"
        ));
    }
    for t in times.split(',') {
        let m = time(t).ok_or_else(|| {
            format!(
                "clock: {} is not a time of 00:00 to 23:59",
                super::shown(t, is_hh_mm(t))
            )
        })?;
        if minutes.contains(&m) {
            return Err(format!("clock: {} is named twice", super::shown(t, true)));
        }
        minutes.push(m);
    }
    Ok((set, minutes))
}

fn day(s: &str) -> Option<usize> {
    DAYS.iter().position(|d| *d == s)
}

/// Two digits, a colon and two digits: a time's shape, in range or not.
fn is_hh_mm(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() == 5 && b[2] == b':' && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
}

/// `HH:MM`, 24-hour, as minutes of the day.
fn time(t: &str) -> Option<u16> {
    let (h, m) = t.split_once(':')?;
    let two = |s: &str| (s.len() == 2 && is_number(s)).then(|| s.parse::<u16>().ok())?;
    let (h, m) = (two(h)?, two(m)?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// `<when>:<event>`, as `hook:` wants. Which points exist is part 5's list
/// and the gate's knowledge, so only the shape is here.
fn is_hook(s: &str) -> bool {
    match s.split_once(':') {
        Some((when, event)) => is_value(when) && is_value(event),
        None => false,
    }
}

/// An outside page an admin grants: `frame:<id>=<url>` (floating 6.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePage {
    /// The menu label and the route's last part, `/_outside/<id>`.
    pub id: String,
    pub url: String,
    /// Scheme, host and port as a browser writes them, the port as its number
    /// and left out when it is 443: what the wrapper's `frame-src` names.
    pub origin: String,
}

/// The `frame:` words of a grants line, each checked by [`frame_page`], at
/// most four and each id once. Other words are not this checker's.
pub fn frame_pages(words: &[&str], domain: &str) -> Result<Vec<FramePage>, String> {
    let mut out: Vec<FramePage> = Vec::new();
    for word in words.iter().filter(|w| w.starts_with("frame:")) {
        let page = frame_page(word, domain)?;
        if out.iter().any(|p| p.id == page.id) {
            return Err(format!(
                "frame:{} is granted twice",
                super::shown(&page.id, true)
            ));
        }
        out.push(page);
    }
    if out.len() > FRAME_PAGES {
        return Err(format!("frame: at most {FRAME_PAGES} pages"));
    }
    Ok(out)
}

/// One admin `frame:<id>=<url>` word, by floating 6.5's rules. `domain` is
/// `TEHAS_DOMAIN`, compared as a name: one trailing dot and its case do not
/// count, and an empty one refuses every page. Where 6.5 leaves a choice
/// open this takes the narrower one: printable ASCII only, lower-case
/// `https://`, no backslash and no quote, backtick, `<` or `>`, and every
/// name under `localhost` refused with it.
pub fn frame_page(word: &str, domain: &str) -> Result<FramePage, String> {
    let Some((id, url)) = word
        .strip_prefix("frame:")
        .and_then(|rest| rest.split_once('='))
    else {
        return Err(format!(
            "{}: expected frame:<id>=<url>",
            super::shown(word, false)
        ));
    };
    if !super::is_action_id(id) {
        return Err(format!(
            "{}: the id is 1 to 16 characters of a-z and -",
            super::shown(word, false)
        ));
    }
    let origin = frame_origin(url, domain)
        .map_err(|why| format!("frame:{}: {why}", super::shown(id, true)))?;
    Ok(FramePage {
        id: id.to_string(),
        url: url.to_string(),
        origin,
    })
}

/// The origin of a `frame:` URL, or why the URL is refused.
fn frame_origin(url: &str, domain: &str) -> Result<String, String> {
    if url.len() > FRAME_URL_MAX {
        return Err(format!("the URL is at most {FRAME_URL_MAX} bytes"));
    }
    if !url.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
        return Err(
            "the URL is printable ASCII, with no space, control character or \\".to_string(),
        );
    }
    if url.bytes().any(|b| b"\"'<>`".contains(&b)) {
        return Err(
            "the URL holds no quote, backtick, < or >, which an attribute could end at".to_string(),
        );
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("the URL starts https://".to_string());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err("the URL names no user or password".to_string());
    }
    // `::1` splits at its first colon into an empty host and a port of
    // `:1`: a second colon is an IPv6 literal without its brackets.
    if authority.starts_with('[') || authority.matches(':').count() > 1 {
        return Err("the host is a name, not a literal IP".to_string());
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let port = match port {
        None => None,
        Some(p) => match p.parse::<u16>() {
            Ok(n) if n > 0 && p.bytes().all(|b| b.is_ascii_digit()) => Some(n),
            _ => return Err("the port is a number from 1 to 65535".to_string()),
        },
    };
    if !is_a_label_name(host) {
        return Err("the host is a lower-case ASCII A-label name with no trailing dot".to_string());
    }
    if is_ip_like(host) {
        return Err("the host is a name, not a literal IP".to_string());
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Err("the host is not localhost".to_string());
    }
    let domain = domain
        .strip_suffix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase();
    if domain.is_empty() {
        return Err("TEHAS_DOMAIN is not set, and the host is compared with it".to_string());
    }
    if host == domain
        || host.ends_with(&format!(".{domain}"))
        || domain.ends_with(&format!(".{host}"))
    {
        return Err(
            "the host is not TEHAS_DOMAIN, a name under it or a name it sits under".to_string(),
        );
    }
    // As a browser writes the origin: the port as its number, and none
    // when it is https's own.
    Ok(match port {
        Some(n) if n != 443 => format!("https://{host}:{n}"),
        _ => format!("https://{host}"),
    })
}

/// Labels of a-z, 0-9 and `-`, 1 to 63 each and not starting or ending
/// with `-`, at most 253 in all.
fn is_a_label_name(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// A browser reads a host whose last label is a number as IPv4, `0x7f.1`
/// as much as `127.0.0.1`.
fn is_ip_like(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or_default();
    let hex = last
        .strip_prefix("0x")
        .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
    hex || last.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::{
        check, frame_page, frame_pages, is_model_budget, schedule, viewer_run_words,
        withheld_from_viewer, Schedule, PLAIN,
    };

    fn ok(word: &str) {
        assert_eq!(check(word), Ok(()), "{word}");
    }

    fn refused(word: &str) -> String {
        match check(word) {
            Ok(()) => panic!("{word} was accepted"),
            Err(why) => why,
        }
    }

    /// Every name of the list is accepted. The list is the reader's whole
    /// knowledge of what a plugin may ask, so it is checked in full rather
    /// than by samples.
    #[test]
    fn every_name_of_the_list_is_a_grant() {
        for word in PLAIN {
            ok(word);
        }
        for word in [
            "model:2000",
            "action:refresh",
            "tool:find",
            "view:energy",
            "skill:grill",
            "feed:mesh",
            "feed:host",
            "live:status",
            "every:1m",
            "clock:daily@06:00",
            "clock:mon-fri@06:00",
            "hook:after:change.offered",
            "hook:before:change.offered",
            "phase:review",
            "answer:review",
            "device:camera",
        ] {
            ok(word);
        }
    }

    /// A name the list does not hold is refused. `feed` with no colon and
    /// `viewer` with no `:login` are the two a plugin's author is likeliest
    /// to write, so they are named here and not left to the general case.
    #[test]
    fn a_name_the_host_does_not_know_is_refused() {
        for word in [
            "weather",
            "wheather",
            "feed",
            "viewer",
            "gate:verify",
            "needs:specs",
        ] {
            assert!(
                refused(word).starts_with("is not a grant"),
                "{word}: {}",
                refused(word)
            );
        }
    }

    /// The near miss that matters: a parameterised name with nothing on it.
    /// `feed:notes` is a grant and `feed:` is not, so a manifest cannot ask
    /// its way to every feed by naming the front alone. The counter-assertion
    /// is in the same test: the bare front is refused where the named feed is
    /// accepted.
    #[test]
    fn a_parameterised_name_needs_its_value() {
        for front in [
            "feed", "live", "every", "model", "action", "skill", "view", "clock",
        ] {
            let bare = format!("{front}:");
            assert!(
                refused(&bare).starts_with(&format!("{front}: wants a value")),
                "{bare}: {}",
                refused(&bare)
            );
        }
        ok("feed:notes");
        ok("model:1000");
        ok("skill:notes");
        ok("skill:make-a-longer-name-2");
    }

    /// The value of each parameterised name keeps to its shape, so a stray
    /// word does not become a grant by landing after a colon.
    #[test]
    fn a_parameterised_name_wants_its_value_of_the_right_shape() {
        let not = [
            "model:many",
            "action:Refresh",
            "skill:grill/me",
            "skill:a_b",
            "skill:greet2-",
            "feed:MEsh",
            "phase:1",
        ];
        for word in not {
            assert!(
                refused(word).starts_with("is not a grant"),
                "{word}: {}",
                refused(word)
            );
        }
        let long = format!("every:{}1", "1".repeat(super::VALUE_MAX));
        assert!(refused(&long).starts_with("every: its value"));
    }

    /// A gate's policy belongs to the admin's grant, not to a manifest, and a
    /// point needs both its sides.
    #[test]
    fn a_hook_names_its_point_and_not_its_policy() {
        ok("hook:before:change.offered");
        for word in [
            "hook:before:change.offered=hold",
            "hook:after",
            "hook::change.offered",
            "hook:after:",
        ] {
            assert!(
                refused(word).starts_with("is not a grant"),
                "{word}: {}",
                refused(word)
            );
        }
    }

    /// The two host additions, which the standard omits and the registry
    /// depends on: without them a skills-only plugin asks nothing the host
    /// knows, and a view of its own cannot be asked for at all.
    #[test]
    fn the_host_adds_its_own_names() {
        ok("skill:course");
        ok("skill:levels");
        ok("view:host");
        for word in ["skills:course", "views:host"] {
            assert!(refused(word).starts_with("is not a grant"), "{word}");
        }
    }

    fn refused_for(word: &str, field: &str) -> String {
        let why = refused(word);
        assert!(why.starts_with(&format!("{field}: ")), "{word}: {why}");
        why
    }

    /// Floating 5.5: the names are a closed list of four, and a near miss
    /// such as `live:cycles` is refused naming the field.
    #[test]
    fn live_names_are_the_closed_list() {
        for word in [
            "live:status",
            "live:running",
            "live:analytics",
            "live:plugins",
        ] {
            ok(word);
        }
        for word in [
            "live:cycles",
            "live:Status",
            "live:status.json",
            "live:queue",
        ] {
            refused_for(word, "live");
        }
    }

    /// Floating 1.6: the period runs from 1m to 720h.
    #[test]
    fn every_runs_from_1m_to_720h() {
        for word in [
            "every:1m",
            "every:59m",
            "every:90m",
            "every:1h",
            "every:720h",
        ] {
            ok(word);
        }
        assert!(refused_for("every:0m", "every").contains("at least 1m"));
        assert!(refused_for("every:0h", "every").contains("at least 1m"));
        assert!(refused_for("every:721h", "every").contains("at most 720h"));
        assert!(refused_for("every:43201m", "every").contains("at most 720h"));
        let huge = format!("every:{}h", "9".repeat(40));
        assert!(refused_for(&huge, "every").contains("at most 720h"));
    }

    /// Floating 1.6: the unit is m or h, and a bare number is refused with
    /// the word it meant.
    #[test]
    fn every_takes_minutes_or_hours() {
        assert!(refused_for("every:30s", "every").contains("m or h"));
        assert!(refused_for("every:1d", "every").contains("m or h"));
        assert!(refused_for("every:6", "every").contains("every:6h"));
        assert!(refused_for("every:m", "every").contains("every:5m"));
        assert!(refused_for("every:-1m", "every").contains("every:5m"));
    }

    /// Floating 1.6: one schedule has one spelling, its largest whole unit.
    #[test]
    fn every_is_written_in_its_largest_whole_unit() {
        assert!(refused_for("every:60m", "every").contains("every:1h"));
        assert!(refused_for("every:120m", "every").contains("every:2h"));
        assert!(refused_for("every:05m", "every").contains("every:5m"));
        assert!(refused_for("every:01h", "every").contains("every:1h"));
        ok("every:90m");
        ok("every:2h");
    }

    /// Floating 1.6: days are `daily`, or a list of `mon` to `sun` and
    /// forward ranges of them, each day named once.
    #[test]
    fn clock_days_are_daily_or_a_list_of_mon_to_sun() {
        for word in [
            "clock:daily@06:00",
            "clock:mon@06:00",
            "clock:mon-fri@06:00",
            "clock:mon,wed,fri@06:00",
            "clock:mon-wed,sat-sun@06:00",
        ] {
            ok(word);
        }
        for word in [
            "clock:tue-mon@06:00",
            "clock:mon-mon@06:00",
            "clock:monday@06:00",
            "clock:daily,mon@06:00",
            "clock:mon,mon@06:00",
            "clock:mon-fri,wed@06:00",
            "clock:mon,@06:00",
            "clock:@06:00",
            "clock:Mon@06:00",
        ] {
            refused_for(word, "clock");
        }
    }

    /// Floating 1.6: times are 24-hour `HH:MM` from 00:00 to 23:59, with no
    /// seconds, each named once.
    #[test]
    fn clock_times_are_hh_mm_from_00_00_to_23_59() {
        ok("clock:daily@00:00");
        ok("clock:daily@23:59");
        ok("clock:daily@06:00,18:00");
        for word in [
            "clock:daily@24:00",
            "clock:daily@12:60",
            "clock:daily@6:00",
            "clock:daily@06:00:00",
            "clock:daily@0600",
            "clock:daily@06:00,06:00",
            "clock:daily@06:00,",
            "clock:daily@",
            "clock:daily",
            "clock:06:00",
        ] {
            refused_for(word, "clock");
        }
    }

    /// A `clock:` word is bounded by its grammar, at most 24 times, not by
    /// the 64 characters of other values: 24 runs a day fit in one word.
    #[test]
    fn a_clock_word_holds_up_to_24_times() {
        let times = |n: usize| {
            (0..n)
                .map(|h| format!("{:02}:{:02}", h % 24, h / 24))
                .collect::<Vec<_>>()
                .join(",")
        };
        let day = format!("clock:daily@{}", times(24));
        assert!(day.len() > 64 + "clock:".len());
        ok(&day);
        assert_eq!(
            refused(&format!("clock:daily@{}", times(25))),
            "clock: at most 24 times, the most a day may hold"
        );
        assert!(refused(&format!("model:{}", "1".repeat(65))).contains("over 64 characters"));
    }

    /// The typed reading the manifest's laws count with.
    #[test]
    fn a_schedule_word_reads_as_its_schedule() {
        assert_eq!(schedule("every:90m"), Some(Schedule::Every(90)));
        assert_eq!(schedule("every:2h"), Some(Schedule::Every(120)));
        assert_eq!(
            schedule("clock:mon-wed,sun@18:00,06:30"),
            Some(Schedule::Clock {
                days: 0b100_0111,
                times: vec![1080, 390]
            })
        );
        assert_eq!(schedule("every:60m"), None);
        assert_eq!(schedule("product"), None);
        assert!(is_model_budget("model:1000"));
        assert!(!is_model_budget("model:images"));
        assert!(!is_model_budget("product"));
    }

    /// `frame` is asked bare. The pages are the admin's, so a manifest that
    /// names one, or a URL, is refused with that reason (floating 6.5).
    #[test]
    fn frame_is_asked_bare() {
        ok("frame");
        for word in [
            "frame:support",
            "frame:support=https://chat.example/tehas",
            "frame:",
        ] {
            assert!(
                refused(word).starts_with("frame: a manifest asks frame bare"),
                "{word}: {}",
                refused(word)
            );
        }
        assert!(refused("frames").starts_with("is not a grant"));
    }

    const DOMAIN: &str = "tehas.example.org";

    fn page_refused(word: &str) -> String {
        match frame_page(word, DOMAIN) {
            Ok(p) => panic!("{word} was accepted as {p:?}"),
            Err(why) => why,
        }
    }

    /// The admin's word: an id and an https URL, read into its parts.
    #[test]
    fn a_frame_page_reads_its_id_and_origin() {
        let p = frame_page("frame:support=https://chat.example/tehas", DOMAIN).unwrap();
        assert_eq!(p.id, "support");
        assert_eq!(p.url, "https://chat.example/tehas");
        assert_eq!(p.origin, "https://chat.example");
        let p = frame_page("frame:help-desk=https://intra:8443/q?a=b#c", DOMAIN).unwrap();
        assert_eq!(p.origin, "https://intra:8443");
        // The origin as a browser writes it: the port as its number, and
        // none for 443.
        let p = frame_page("frame:a=https://intra:08443/", DOMAIN).unwrap();
        assert_eq!(p.origin, "https://intra:8443");
        assert_eq!(p.url, "https://intra:08443/");
        let p = frame_page("frame:a=https://chat.example:443/x", DOMAIN).unwrap();
        assert_eq!(p.origin, "https://chat.example");
        let p = frame_page("frame:x=https://xn--bcher-kva.example", DOMAIN).unwrap();
        assert_eq!(p.origin, "https://xn--bcher-kva.example");
        // The other names of the same site are allowed; only the dashboard's
        // own name, its children and its parents are refused.
        ok_page("frame:a=https://chat.example.org/");
        ok_page("frame:a=https://tehas.example.org.evil/");
    }

    fn ok_page(word: &str) {
        if let Err(why) = frame_page(word, DOMAIN) {
            panic!("{word}: {why}");
        }
    }

    /// The id is a-z and -, 1 to 16 characters.
    #[test]
    fn a_frame_id_keeps_its_shape() {
        ok_page(&format!("frame:{}=https://chat.example/", "a".repeat(16)));
        for word in [
            "frame:=https://chat.example/",
            "frame:Support=https://chat.example/",
            "frame:chat2=https://chat.example/",
            "frame:chat_a=https://chat.example/",
            &format!("frame:{}=https://chat.example/", "a".repeat(17)),
        ] {
            assert!(page_refused(word).contains("the id is 1 to 16"), "{word}");
        }
        for word in ["frame:support", "support=https://chat.example/", "frame"] {
            assert!(page_refused(word).contains("frame:<id>=<url>"), "{word}");
        }
    }

    /// The URL is https only, at most 512 bytes, with no space, control
    /// character, user or password.
    #[test]
    fn a_frame_url_is_https_and_plain() {
        let long = format!("frame:a=https://chat.example/{}", "p".repeat(512 - 21));
        assert_eq!(long.len() - "frame:a=".len(), 512);
        ok_page(&long);
        let over = format!("{long}p");
        assert!(page_refused(&over).contains("at most 512 bytes"));
        for word in [
            "frame:a=http://chat.example/",
            "frame:a=HTTPS://chat.example/",
            "frame:a=//chat.example/",
            "frame:a=chat.example",
        ] {
            assert!(page_refused(word).contains("https://"), "{word}");
        }
        for word in [
            "frame:a=https://chat.example/a b",
            "frame:a=https://chat.example/a\tb",
            "frame:a=https://chat.example/\u{7f}",
            "frame:a=https://chat.example/\\x",
            "frame:a=https://chat.example/\u{e9}",
            // An IDN comes as punycode.
            "frame:a=https://b\u{fc}cher.example/",
        ] {
            assert!(page_refused(word).contains("printable ASCII"), "{word}");
        }
        for word in [
            "frame:a=https://me@chat.example/",
            "frame:a=https://me:pw@chat.example/",
            "frame:a=https://:pw@chat.example/",
        ] {
            assert!(page_refused(word).contains("user or password"), "{word}");
        }
        for word in [
            "frame:a=https://chat.example/\"onload=\"x",
            "frame:a=https://chat.example/'x",
            "frame:a=https://chat.example/?q=<x>",
            "frame:a=https://chat.example/#`x`",
        ] {
            assert!(page_refused(word).contains("no quote, backtick"), "{word}");
        }
    }

    /// The host is a lower-case A-label name: no IP, no localhost, no
    /// trailing dot, a port only of digits.
    #[test]
    fn a_frame_host_is_a_name() {
        for word in [
            "frame:a=https://127.0.0.1/",
            "frame:a=https://192.0.2.1:8443/",
            "frame:a=https://0x7f.1/",
            "frame:a=https://chat.1/",
            "frame:a=https://[::1]/",
            "frame:a=https://[2001:db8::1]:443/",
            "frame:a=https://::1/",
            "frame:a=https://::1:8443/",
            "frame:a=https://2001:db8::1/",
        ] {
            assert!(page_refused(word).contains("literal IP"), "{word}");
        }
        for word in [
            "frame:a=https://localhost/",
            "frame:a=https://localhost:3000/",
            "frame:a=https://app.localhost/",
        ] {
            assert!(page_refused(word).contains("localhost"), "{word}");
        }
        for word in [
            "frame:a=https://chat.example./",
            "frame:a=https://Chat.example/",
            "frame:a=https://chat..example/",
            "frame:a=https://-chat.example/",
            "frame:a=https://chat-.example/",
            "frame:a=https://chat_a.example/",
            "frame:a=https:///path",
            &format!("frame:a=https://{}.example/", "a".repeat(64)),
        ] {
            assert!(page_refused(word).contains("A-label"), "{word}");
        }
        for word in [
            "frame:a=https://chat.example:/",
            "frame:a=https://chat.example:0/",
            "frame:a=https://chat.example:65536/",
            "frame:a=https://chat.example:44a/",
        ] {
            assert!(page_refused(word).contains("port"), "{word}");
        }
        ok_page("frame:a=https://chat.example:65535");
        ok_page(&format!("frame:a=https://{}.example/", "a".repeat(63)));
    }

    /// The host is never the dashboard's name, a name under it or one it
    /// sits under.
    #[test]
    fn a_frame_host_is_not_the_dashboards() {
        for word in [
            "frame:a=https://tehas.example.org/",
            "frame:a=https://plugin-panels.tehas.example.org/",
            "frame:a=https://example.org/",
            "frame:a=https://org/",
        ] {
            assert!(page_refused(word).contains("TEHAS_DOMAIN"), "{word}");
        }
        // The domain is compared as a name, whatever its case and a
        // trailing dot, and with none set no page is granted.
        assert!(frame_page("frame:a=https://example.org/", "Tehas.Example.Org").is_err());
        for domain in ["tehas.example.org.", "Tehas.Example.Org."] {
            let why = frame_page("frame:a=https://tehas.example.org/", domain).unwrap_err();
            assert!(why.contains("TEHAS_DOMAIN"), "{domain}: {why}");
        }
        for domain in ["", "."] {
            let why = frame_page("frame:a=https://anything.example/", domain).unwrap_err();
            assert!(why.contains("TEHAS_DOMAIN is not set"), "{domain:?}: {why}");
        }
    }

    /// At most 4 pages, each id once. Words of other grants pass by.
    #[test]
    fn a_grants_line_gives_at_most_four_pages() {
        let words = [
            "menu",
            "frame:a=https://a.example/",
            "frame:b=https://b.example/",
            "frame:c=https://c.example/",
            "frame:d=https://d.example/",
        ];
        let pages = frame_pages(&words, DOMAIN).unwrap();
        assert_eq!(
            pages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c", "d"]
        );
        let mut five = words.to_vec();
        five.push("frame:e=https://e.example/");
        assert_eq!(
            frame_pages(&five, DOMAIN).unwrap_err(),
            "frame: at most 4 pages"
        );
        let twice = ["frame:a=https://a.example/", "frame:a=https://b.example/"];
        assert_eq!(
            frame_pages(&twice, DOMAIN).unwrap_err(),
            "frame:a is granted twice"
        );
        assert!(frame_pages(&["menu", "view"], DOMAIN).unwrap().is_empty());
        assert!(frame_pages(&["frame:a=http://a.example/"], DOMAIN).is_err());
    }

    /// A word of 100000 characters, or one holding ESC and U+202E, gives a
    /// reason under 200 characters with neither raw.
    #[test]
    fn a_long_or_hostile_word_is_shown_cut_and_quoted() {
        let long = "a".repeat(100_000);
        let hostile = "a\u{1b}[2J\u{202e}b";
        let mut bad = Vec::new();
        for t in [long.as_str(), hostile] {
            let mut words = vec![
                format!("{t}:"),
                format!("{t}:{}", "a".repeat(70)),
                format!("clock:{t}@06:00"),
                format!("clock:daily@{t}"),
            ];
            // Over 64 characters these two are refused without the value.
            if t == hostile {
                words.extend([format!("every:5{t}"), format!("live:{t}")]);
            }
            for word in words {
                let why = refused(&word);
                let n = why.chars().count();
                if n >= 200 || why.contains(['\u{1b}', '\u{202e}']) || !why.contains('"') {
                    bad.push(format!(
                        "{n}: {}",
                        why.chars().take(80).collect::<String>().escape_debug()
                    ));
                }
            }
        }
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// `every:` copies a value with no unit twice, and both copies print
    /// the same way, cut alike when long; a control character in the
    /// value is shown escaped.
    #[test]
    fn every_copies_its_value_the_same_way_twice() {
        let mut got = Vec::new();
        for n in [6, 48, 64] {
            let v = "9".repeat(n);
            let why = check(&format!("every:{v}")).unwrap_err();
            let copies: Vec<&str> = why
                .strip_prefix("every: ")
                .and_then(|r| r.split_once(" has no unit, and means every:"))
                .map(|(a, b)| vec![a, b.strip_suffix('h').unwrap_or(b)])
                .unwrap_or_default();
            if copies.len() != 2 || copies[0] != copies[1] || copies[0].chars().count() > 50 {
                got.push(format!("{n}: {why}"));
            }
        }
        for word in ["every:9\u{1b}", "every:9\u{1b}h", "every:\u{1b}9"] {
            let why = check(word).unwrap_err();
            if why.contains('\u{1b}') {
                got.push(why.escape_debug().to_string());
            }
        }
        assert!(got.is_empty(), "{got:#?}");
    }

    /// A run with `ctx.viewer` runs without `keep`, `record`, `issue:*`,
    /// `model` and the network words (floating 6.2). Each is withheld by
    /// its whole word.
    #[test]
    fn the_words_a_viewer_run_withholds() {
        for word in [
            "keep",
            "record",
            "issue:draft",
            "issue:advisory",
            "issue:anything",
            "model:2000",
            "model:1",
            "model:images",
            "http",
            "net:",
            "net:github",
        ] {
            assert!(withheld_from_viewer(word), "{word}");
        }
        // The counter-assertions: the grant itself, words of other parts
        // of the list, and words that only look near, are not withheld.
        for word in [
            "viewer:login",
            "product",
            "view",
            "view:energy",
            "action:hello",
            "feed:notes",
            "history",
            "menu",
            "keeps",
            "recorder",
            "issues",
            "model",
            "models:1",
            "live:status",
            "frame",
            "answer:review",
            "phase:build",
            "hook:before:merge=hold",
            "device:camera",
            "network",
        ] {
            assert!(!withheld_from_viewer(word), "{word}");
        }
    }

    /// A viewer run's words are the granted ones without the withheld,
    /// in their order.
    #[test]
    fn a_viewer_run_keeps_the_other_words_in_order() {
        let words: Vec<String> = [
            "keep",
            "viewer:login",
            "model:2000",
            "product",
            "issue:draft",
            "http",
            "view",
            "record",
            "action:hello",
            "model:images",
            "net:",
            "feed:notes",
            "net:github",
            "issue:advisory",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            viewer_run_words(&words),
            [
                "viewer:login",
                "product",
                "view",
                "action:hello",
                "feed:notes"
            ]
        );
        assert!(viewer_run_words(&[]).is_empty());
        let none = ["keep".to_string(), "record".to_string()];
        assert!(viewer_run_words(&none).is_empty());
    }
}
