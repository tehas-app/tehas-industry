//! What a factory holds for a person, as its status lists it, for one of the
//! factory's labellers.

use serde::Serialize;

use super::*;
use crate::console::clean_without;

/// How old a poll of the factory may be whose list is told, in seconds: past
/// that the factory calls its own status stale.
const TOLD_FOR: i64 = 600;
/// The most rows that are told.
const ROWS_MAX: usize = 200;
/// The most characters of a text that are read, and that are told.
const RAW_MAX: usize = 1000;
const TEXT_MAX: usize = 400;
/// What a reader of the repository is told who is not one of the labellers.
const FOR_LABELLERS: &str = "Only the factory's allowed labellers may ask this.";
const NOT_READ: &str = "What this factory holds for a person was not read.";
/// What is said in place of a list where the factory has no chat.
const WITH_A_CHAT: &str = "What waits for a person is shown for a factory with a chat.";

#[derive(Debug, PartialEq, Serialize)]
struct Row {
    issue: u64,
    why: String,
    text: String,
    clear: String,
    /// Whether the sentence in `clear` is not whole.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
}

/// The list, and the seconds since the poll it is of; or why there is none.
#[derive(Debug, PartialEq, Serialize)]
#[serde(untagged)]
enum Told {
    Read {
        held: Vec<Row>,
        /// How many rows are left out, where some are.
        #[serde(skip_serializing_if = "Option::is_none")]
        more: Option<usize>,
        age: i64,
    },
    None {
        held: (),
        said: &'static str,
    },
}

impl Told {
    fn none(said: &'static str) -> Told {
        Told::None { held: (), said }
    }
}

/// Whether `c` starts a terminal's sequence, or is one of the characters
/// U+0080 to U+009F, which are a terminal's too.
fn of_a_terminal(c: char) -> bool {
    matches!(c, '\u{1b}' | '\u{80}'..='\u{9f}')
}

/// `text` on one line, without what is not seen, cleaned as a console's text
/// is and cut; and whether it was cut. It is read up to [`RAW_MAX`] or to the
/// first character of a terminal, and of a text that goes on there the last
/// word that is read is left out, which may be a part of one.
fn line(text: &str) -> (String, bool) {
    let breaks = ['\r', '\n', '\t', '\u{2028}', '\u{2029}'];
    let most = text.char_indices().nth(RAW_MAX).map(|(at, _)| &text[..at]);
    let read = most.unwrap_or(text);
    let part = read.find(of_a_terminal).map(|at| &read[..at]).or(most);
    let read = part.unwrap_or(text).replace(breaks, " ");
    let mut shown = clean_without(&read, ticket_text::hidden);
    let mut part = part.is_some();
    if part {
        shown.truncate(shown.rfind(' ').unwrap_or(0));
    }
    // A character that is not seen may part a text or not. It is read both
    // ways, and what is told is always a beginning of both.
    if read.contains(|c: char| !c.is_control() && ticket_text::hidden(c)) {
        let apart = crate::console::clean(&read).replace(ticket_text::hidden, "");
        let both = shown.chars().zip(apart.chars());
        let same = both.take_while(|(a, b)| a == b).map(|(c, _)| c.len_utf8());
        let same = same.sum();
        if same < shown.len() {
            shown.truncate(shown[..same].rfind(' ').unwrap_or(0));
            part = true;
        }
    }
    let end = shown.char_indices().nth(TEXT_MAX).map(|(at, _)| at);
    let cut = part || end.is_some();
    if cut {
        shown.truncate(end.unwrap_or(shown.len()));
        shown.push('…');
    }
    (shown, cut)
}

impl Row {
    fn of(held: &factory_api::Held) -> Row {
        let (clear, cut) = line(&held.clear);
        Row {
            issue: held.issue.get(),
            why: line(&held.why).0,
            text: line(&held.text).0,
            clear,
            cut,
        }
    }
}

/// What `status`, read at `at`, says at `now`.
fn told(status: &factory_api::Status, at: i64, now: i64) -> Option<Told> {
    let held = status.held.as_ref().filter(|_| !status.stale)?;
    let since = now.checked_sub(at).filter(|s| *s >= 0)?;
    let age = i64::try_from(status.age).ok()?.checked_add(since)?;
    (age <= TOLD_FOR).then(|| Told::Read {
        held: held.iter().take(ROWS_MAX).map(Row::of).collect(),
        more: held.len().checked_sub(ROWS_MAX).filter(|more| *more > 0),
        age,
    })
}

impl App {
    /// What `f` holds for a person, as `person` is told it who may read its
    /// repository: one of its allowed labellers is, and the read gate lets
    /// nobody else ask of a factory without a chat. The status is read as for a
    /// ticket's page.
    pub(crate) async fn held_json(&self, f: &str, person: &auth::Person) -> Response<Out> {
        let told = match self.tickets.get().and_then(|t| t.setups.get(f)) {
            Some(setup) if !setup.is_labeller(&person.login) => {
                return error(StatusCode::FORBIDDEN, FOR_LABELLERS);
            }
            Some(_) => {
                let by = By::person(person.counted_as());
                let told = self.held_now(&by, f).await;
                told.unwrap_or(Told::none(NOT_READ))
            }
            None => Told::none(WITH_A_CHAT),
        };
        json_answer(StatusCode::OK, &json!(told))
    }

    /// The list of `f`'s status, or None where it was not read.
    async fn held_now(&self, by: &By, f: &str) -> Option<Told> {
        self.floor_status(by, f).await.ok()?.read()?;
        // What was read is kept, with the time it is of.
        let (at, status) = lock(&self.board.floor_read).status.get(f).cloned()?;
        told(&status?, at, now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What of `text` is shown.
    fn line(text: &str) -> String {
        super::line(text).0
    }

    fn status(age: u64, stale: bool) -> factory_api::Status {
        let status = json!({
            "api": 1, "time": "2026-11-18T12:00:00Z", "age": age, "stale": stale,
            "state": "pass", "reasons": [], "paused": {"local": false},
            "limit": {"state": "none"}, "running": [], "held": [],
        });
        factory_api::Status::parse(&status.to_string()).unwrap()
    }

    /// The age is of the poll, and a list is told until it is ten minutes old
    /// by the factory's word, by its age or by the time it was kept.
    #[test]
    fn a_list_is_told_for_ten_minutes() {
        let at = 1_000_000;
        let said = |age, stale, now| {
            let told = told(&status(age, stale), at, now);
            serde_json::to_value(told.unwrap_or(Told::none(NOT_READ))).unwrap()
        };
        let read = |age: i64| json!({"held": [], "age": age});
        let unread = json!({"held": null, "said": NOT_READ});
        assert_eq!(said(5, false, at), read(5));
        assert_eq!(said(5, false, at + 30), read(35));
        assert_eq!(said(300, false, at + 300), read(600));
        assert_eq!(said(300, false, at + 301), unread, "together");
        assert_eq!(said(0, false, at + 601), unread, "kept too long");
        assert_eq!(said(601, false, at), unread, "polled too long ago");
        assert_eq!(said(5, true, at), unread, "the factory says so");
        assert_eq!(said(5, false, at - 1), unread, "the clock was set back");
        assert_eq!(said(u64::MAX, false, at), unread, "no such age");
    }

    /// A text is one line of plain characters, and whole up to its cut.
    #[test]
    fn a_text_is_one_line_and_is_cut() {
        assert_eq!(line("a\r\nb\tc\rd\u{2028}e"), "a  b c d e");
        assert_eq!(line("\u{7}red \u{8}bell"), "red bell");
        assert_eq!(line("tehas  update <x> &"), "tehas  update <x> &");
        let whole = "\u{e4}".repeat(TEXT_MAX);
        assert_eq!(line(&whole), whole);
        assert_eq!(line(&format!("{whole}b")), format!("{whole}…"));
    }

    /// What looks secret is hidden in each shape there is, also where the cut
    /// falls into it or a break stands beside it.
    #[test]
    fn a_text_has_no_secret() {
        let far = "a ".repeat((TEXT_MAX - 12) / 2);
        for sample in redact::secret_samples() {
            let (secret, value) = (&sample.text, &sample.value);
            let begins: String = value.chars().take(10).collect();
            for text in [
                secret.clone(),
                format!("it says\n{secret}\nand more"),
                format!("{far}{secret}"),
            ] {
                let shown = line(&text);
                assert!(!sample.shows_in(&shown), "{:?}: {shown}", sample.shape);
                assert!(!shown.contains(&begins), "{:?}: {shown}", sample.shape);
            }
        }
    }

    /// A character that is not seen is taken out and hides no token: inside
    /// it the text ends before the token, as it has beside or inside a colour's
    /// sequence, and between a word and it the token is hidden.
    #[test]
    fn what_is_not_seen_is_taken_out_and_hides_no_token() {
        let prefix = redact::host_prefixes().next().unwrap();
        let token = format!("{prefix}{}", "MadeUp0Tok3n".repeat(3));
        let (head, tail) = token.split_at(10);
        for c in [
            '\u{200b}',
            '\u{2060}',
            '\u{ad}',
            '\u{202e}',
            '\u{feff}',
            '\u{e0041}',
        ] {
            assert_eq!(line(&format!("to{c}day")), "today", "{c:?}");
            let inside = line(&format!("it says {head}{c}{tail} and more"));
            assert_eq!(inside, "it says…", "{c:?} inside");
            let between = line(&format!("word{c}{token} and more"));
            assert_eq!(between, "word[hidden] and more", "{c:?} between");
            for between in [
                format!("{c}\u{1b}[31m"),
                format!("\u{1b}[31m{c}"),
                format!("\u{1b}[3{c}1m"),
                format!("\u{1b}{c}[31m"),
            ] {
                let shown = line(&format!("word{between}{token} and more"));
                assert_eq!(shown, "…", "{between:?}");
            }
        }
    }

    /// What the console hides of a text is hidden here, also where a character
    /// that is not seen or a break stands in a sequence before it.
    #[test]
    fn what_the_console_hides_is_hidden() {
        let value = "MadeUp0Tok3n".repeat(3);
        let tokens = redact::host_prefixes().map(|prefix| format!("{prefix}{value}"));
        let secrets: Vec<_> = tokens
            .chain(["TOKEN=", "--token ", "\"password\": "].map(|name| format!("{name}{value}")))
            .collect();
        for secret in &secrets {
            for opening in [
                "\u{1b}",
                "\u{1b}(",
                "\u{1b}[",
                "\u{1b}[3",
                "\u{9b}",
                "\u{1b}]a\u{1b}",
                "\u{1b}Pa\u{7}\u{1b}",
            ] {
                for between in [
                    "\u{200b}",
                    "\u{202e}",
                    "\u{200b}\u{ad}",
                    "\n",
                    "\r",
                    "\t",
                    "\u{2028}",
                ] {
                    let raw = format!("it says {opening}{between}{secret}");
                    if !crate::console::clean(&raw).contains(&value[..20]) {
                        let shown = line(&raw);
                        assert!(!shown.contains(&value[..20]), "{raw:?}: {shown}");
                    }
                }
            }
            // Inside the secret too, where the console does not read it whole.
            let (head, tail) = secret.split_at(secret.len() - 30);
            let raw = format!("it says \u{1b}\u{200b}{head}\u{200b}{tail}");
            let shown = line(&raw);
            assert!(
                !shown.contains(&value[value.len() - 20..]),
                "{raw:?}: {shown}"
            );
            // A secret that a carriage return overwrites on a console.
            let (head, tail) = secret.split_at(3);
            let raw = format!("it says {head}\u{85}{tail}\rmore");
            let shown = line(&raw);
            assert!(!shown.contains(&value[..20]), "{raw:?}: {shown}");
            // A control string that opens in one reading alone.
            let raw = format!("it says \u{1b}\u{200b}\u{1b}P7{secret}");
            let shown = line(&raw);
            assert!(!shown.contains(&value[..20]), "{raw:?}: {shown}");
        }
        // A token with dots in it is not shown by what stands beside it once a
        // character is taken out.
        for secret in &secrets {
            let (head, tail) = secret.split_at(secret.len() - 30);
            let raw = format!("it says {}\u{200b}{head}.{tail}", secrets[0]);
            if !crate::console::clean(&raw).contains(tail) {
                assert!(!line(&raw).contains(tail), "{raw:?}: {}", line(&raw));
            }
        }
        let samples = redact::secret_samples().into_iter();
        for sample in samples.filter(|s| s.shape == redact::Shape::Jwt) {
            let raw = format!("it says {}\u{200b}..x", sample.value);
            if !sample.shows_in(&crate::console::clean(&raw)) {
                assert!(!sample.shows_in(&line(&raw)), "{raw:?}: {}", line(&raw));
            }
            // Nor does what stands before it.
            let (_, end) = sample.value.split_once('.').unwrap();
            for secret in &secrets {
                for raw in [
                    format!("it says {}\u{200b}{secret}{}", secrets[0], sample.value),
                    format!("it says {}\u{200b}{secret}..x", sample.value),
                    format!(
                        "it says {}\u{200b}{}..{}",
                        sample.value,
                        &secret[..9],
                        &secret[9..]
                    ),
                ] {
                    if !crate::console::clean(&raw).contains(end) {
                        assert!(!line(&raw).contains(end), "{raw:?}: {}", line(&raw));
                    }
                }
            }
        }
    }

    /// What reads as a secret with a character that is not seen in its place is
    /// not told where it reads as none without it.
    #[test]
    fn a_text_ends_where_its_two_readings_part() {
        let value = "Zq7Kd2Wm9Xv4".repeat(3);
        let samples = redact::secret_samples();
        let model = samples.iter().find(|s| s.shape == redact::Shape::ModelKey);
        let model = &model.unwrap().value[..3];
        let long = "w".repeat(70);
        let ends = |at: &str, c: &str| format!("-----{at}{c} PRIVATE KEY-----");
        let mut told = Vec::new();
        for c in ["\u{200b}", "\u{fe0f}\u{ad}"] {
            for raw in [
                format!("{model}{value}{c}@openssh.com"),
                format!("TOKEN:{c}//{value}"),
                format!("TOKEN:{c}:{value}"),
                format!("http://{c}TOKEN={value}"),
                format!("--token {c}-{value}"),
                format!("a-{c}--token {value}"),
                format!("Bearer {c}{}", &value[..6]),
                format!("{long}{c}_Bearer {value}"),
                format!("{long}{c}_--token {value}"),
                format!("{} a {} {value}", ends("BEGIN", ""), ends("END", c)),
            ] {
                let shown = line(&format!("it says {raw} now"));
                if shown.contains(&value[..6]) {
                    told.push(shown);
                }
                let row = json!({"issue": 7, "why": "parked", "text": "a", "clear": raw});
                if json!(told_of([row]))["held"][0]["cut"] != json!(true) {
                    told.push(format!("not cut: {raw:?}"));
                }
            }
        }
        // Also in a text that ends early for another reason.
        for behind in ["\u{1b}[0m".to_owned(), "a ".repeat(RAW_MAX)] {
            let shown = line(&format!("it says TOKEN:\u{200b}//{value} now {behind}"));
            if shown != "it says…" {
                told.push(shown);
            }
        }
        assert!(told.is_empty(), "{}: {told:#?}", told.len());
    }

    /// An ordinary text is told whole, whatever is not seen in it.
    #[test]
    fn an_ordinary_text_is_told_whole() {
        let token = format!(
            "{}{}",
            redact::host_prefixes().next().unwrap(),
            "MadeUp0Tok3n".repeat(3)
        );
        for (raw, shown) in [
            (
                "\u{26a0}\u{fe0f} see src/a.rs, v1.2.3 and https://example.org/a.b".to_owned(),
                "\u{26a0} see src/a.rs, v1.2.3 and https://example.org/a.b",
            ),
            (
                "Sil\u{ad}ben\u{ad}trennung im Text".to_owned(),
                "Silbentrennung im Text",
            ),
            (
                "Tarkista \u{2714}\u{fe0f} ja jatka: käyttöoikeus puuttuu".to_owned(),
                "Tarkista \u{2714} ja jatka: käyttöoikeus puuttuu",
            ),
            (
                "Größe prüfen \u{2714}\u{fe0f}, dann `a.b.toml` öffnen".to_owned(),
                "Größe prüfen \u{2714}, dann `a.b.toml` öffnen",
            ),
            (
                format!("\u{26a0}\u{fe0f} {token}.txt is a file"),
                "\u{26a0} [hidden].txt is a file",
            ),
            (
                "edit the body,\u{200b} or reply to the park comment with the word of one of its \u{2060}retries".to_owned(),
                "edit the body, or reply to the park comment with the word of one of its retries",
            ),
            (
                "its last cycle parked on `gate` \u{26a0}\u{fe0f} and the body has not changed since".to_owned(),
                "its last cycle parked on `gate` \u{26a0} and the body has not changed since",
            ),
            (
                "لطفاً تنظیمات را بررسی کنید، نمی\u{200c}توانم ادامه دهم".to_owned(),
                "لطفاً تنظیمات را بررسی کنید، نمیتوانم ادامه دهم",
            ),
            (
                "नया क्\u{200d}षेत्र जाँचें और उत्तर दें: `a.b.toml` देखें।".to_owned(),
                "नया क्षेत्र जाँचें और उत्तर दें: `a.b.toml` देखें।",
            ),
            (
                "נא לבדוק את ההגדרות\u{200f}, ואז להשיב לתגובה".to_owned(),
                "נא לבדוק את ההגדרות, ואז להשיב לתגובה",
            ),
        ] {
            let row = json!({"issue": 7, "why": "parked", "text": "a", "clear": raw});
            let want = json!([{"issue": 7, "why": "parked", "text": "a", "clear": shown}]);
            assert_eq!(json!(told_of([row]))["held"], want, "{raw:?}");
        }
    }

    /// A text ends before the first character of a terminal, without its last
    /// word, so that no part of a word is told that goes on there.
    #[test]
    fn a_text_ends_before_a_terminals_characters() {
        let prefix = redact::host_prefixes().next().unwrap();
        let token = format!("{prefix}{}", "MadeUp0Tok3n".repeat(3));
        let (head, tail) = token.split_at(30);
        for c in ["\u{1b}[31m", "\u{1b}]", "\u{85}", "\u{90}", "\u{9b}31m"] {
            assert_eq!(
                line(&format!("all is {c}red\u{1b}[0m now")),
                "all is…",
                "{c:?}"
            );
            assert_eq!(line(&format!("all is{c} red")), "all…", "{c:?}");
            assert_eq!(line(&format!("{c}red")), "…", "{c:?}");
            let long = "a ".repeat(RAW_MAX);
            assert_eq!(line(&format!("all is {c}{long}")), "all is…", "{c:?}");
            assert_eq!(
                line(&format!("it says {head}{c}{tail}")),
                "it says…",
                "{c:?}"
            );
        }
    }

    /// Of a long text the first 1000 characters are read, and their end shows
    /// no first half of a secret.
    #[test]
    fn a_long_text_ends_before_a_secret_that_was_cut() {
        // What is not seen takes the room, so the end of what is read is told.
        let unseen = |n: usize| "\u{200b}".repeat(n);
        // The label of a key block is no secret by itself.
        let secrets = redact::secret_samples().into_iter();
        for sample in secrets.filter(|s| !s.value.contains(" PRIVATE KEY")) {
            let (text, value) = (&sample.text, &sample.value);
            let begins: String = value.chars().take(8).collect();
            let from = text[..text.find(value.as_str()).unwrap()].chars().count();
            for read in 8..=value.chars().count().min(60) {
                let fill = unseen(RAW_MAX - 5 - from - read);
                let shown = line(&format!("said {fill}{text}{}", unseen(RAW_MAX)));
                assert!(
                    !shown.contains(&begins),
                    "{:?} {read}: {shown}",
                    sample.shape
                );
                assert!(shown.ends_with('…'), "{shown}");
            }
        }
        let long = format!("one two {}", unseen(RAW_MAX - 10));
        assert_eq!(line(&format!("{long}th")), "one two th", "read whole");
        assert_eq!(line(&format!("{long}three")), "one two…");
    }

    /// What is told of a status with these rows.
    fn told_of(rows: impl Serialize) -> Told {
        let mut status = status(5, false);
        status.held = serde_json::from_value(json!(rows)).unwrap();
        told(&status, 0, 0).unwrap()
    }

    /// Two hundred rows are told, and how many more there are.
    #[test]
    fn rows_that_are_left_out_are_counted() {
        let rows = |n: usize| -> Vec<Value> {
            let row = |i| json!({"issue": i, "why": "parked", "text": "a", "clear": "b"});
            (1..=n).map(row).collect()
        };
        for all in [30, 200] {
            let want = json!({"held": rows(all), "age": 5});
            assert_eq!(json!(told_of(rows(all))), want);
        }
        let want = json!({"held": rows(200), "more": 1, "age": 5});
        assert_eq!(json!(told_of(rows(201))), want);
    }

    /// A row says where its `clear` was cut, at either bound, and says nothing
    /// of a whole one or of a cut `text`.
    #[test]
    fn a_row_says_that_its_clear_was_cut() {
        let long = "a".repeat(TEXT_MAX + 1);
        let unseen = "\u{200b}".repeat(RAW_MAX);
        for (text, clear, cut) in [
            ("a", &*long, true),
            ("a", &*format!("run {unseen}this"), true),
            ("a", "run this…", false),
            ("a", &long[1..], false),
            (&*long, "run this", false),
        ] {
            let row = json!({"issue": 7, "why": "parked", "text": text, "clear": clear});
            let told = json!(told_of([row]));
            let want = cut.then(|| json!(true));
            assert_eq!(told["held"][0].get("cut"), want.as_ref(), "{told}");
        }
    }

    /// A row says that its `clear` ends before a character of a terminal, and
    /// says nothing of a break or a tab in it, or of what its `text` had.
    #[test]
    fn a_row_says_that_its_clear_had_characters_of_a_terminal() {
        for (raw, shown, cut) in [
            ("run \u{1b}]this and that", "run…", true),
            ("run \u{1b}[31mthis\u{1b}[0m", "run…", true),
            ("run \u{90}this", "run…", true),
            ("run \u{9b}31mthis", "run…", true),
            ("run\nthis", "run this", false),
            ("run\r\nthis", "run  this", false),
            ("run\tthis", "run this", false),
        ] {
            let row = |text: &str, clear: &str| json!({"issue": 7, "why": "parked", "text": text, "clear": clear});
            let mut want = row("a", shown);
            if cut {
                want["cut"] = json!(true);
            }
            let told = json!(told_of([row("a", raw), row(raw, "a")]));
            assert_eq!(told["held"], json!([want, row(shown, "a")]), "{raw:?}");
        }
    }
}
