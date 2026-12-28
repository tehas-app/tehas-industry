//! What is written on the code host: the issue of a request, and the comments
//! that tell what became of it. What a sender wrote stands quoted, as data,
//! and all other words are fixed.

use tehas_ports::{ProjectName, WebLink};
use ticket_text::{Home, TITLE_CHARS, hidden, neutral};

use crate::{Body, Put, Refusal, State, TextSum, Visibility, says};

/// The longest text that is filed, in characters. The site takes 65,536, and
/// making a text neutral and quoting it makes it longer.
pub const FILED_MAX: usize = 60_000;

/// The mark that releases a hold, as the queue's own hold names it.
const READY: &str = queue::fill!("{label::READY}");

/// The random word that finds a write again when its answer was lost. Each
/// write has its own, made with its row and never changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token(pub u64);

impl Token {
    /// The first line of what the write makes.
    pub fn line(self) -> String {
        format!("Request rq-{:016x}", self.0)
    }
}

/// An issue to file. It has a title and a body and nothing else: no label and
/// no parent, so nothing starts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filing {
    pub title: String,
    pub body: String,
}

impl Filing {
    /// The sum that a person presses for.
    pub fn sum(&self) -> TextSum {
        TextSum::of(&self.title, &self.body)
    }
}

/// Where a request goes, and what its text may tell there.
#[derive(Clone, Copy, Debug)]
pub struct Way<'a> {
    pub from: Option<Visibility>,
    pub to: Option<Visibility>,
    /// The page of the ticket that asks.
    pub asking: Option<&'a WebLink>,
    /// The project it is filed in.
    pub home: Home<'a>,
    /// Every repository that is private or not known.
    pub private: &'a [ProjectName],
}

/// The issue of the request `put`.
pub fn request_text(put: &Put, token: Token, way: &Way) -> Result<Filing, Refusal> {
    let Body::Request { text, .. } = &put.body else {
        return Err(Refusal::WrongBody);
    };
    let asked_by = match way.asking {
        // Its readers may know that ticket: everybody may, or they are as
        // few as it has.
        Some(link)
            if way.from == Some(Visibility::Public) || way.to == Some(Visibility::Private) =>
        {
            format!("For {}", link.as_str())
        }
        _ => "Asked by another factory.".to_owned(),
    };
    let clean = neutral(text, &way.home);
    let title = title(&clean);
    let body = format!("{}\n\n{asked_by}\n\n{}", token.line(), quoted(&clean));
    // As it was written and as it is sent: what nobody sees is gone by then,
    // and can have parted a word in two.
    if [text, &clean, &title]
        .into_iter()
        .any(|part| redact::holds_secret(part).is_some())
    {
        return Err(Refusal::HoldsSecret);
    }
    let open = way.to != Some(Visibility::Private);
    if open
        && [text, &clean]
            .into_iter()
            .any(|part| names_private(part, way.private))
    {
        return Err(Refusal::NamesPrivate);
    }
    if body.chars().count() > FILED_MAX {
        return Err(Refusal::TooLong(FILED_MAX));
    }
    Ok(Filing { title, body })
}

/// The title that a request is filed with, whoever can read it. It finds an
/// issue again whose first line was edited. None: it is no request.
pub fn request_title(put: &Put, home: &Home) -> Option<String> {
    match &put.body {
        Body::Request { text, .. } => Some(title(&neutral(text, home))),
        _ => None,
    }
}

/// Every line of `text` in a quote, without the empty ones around it. The
/// neutral pass left one kind of line end.
fn quoted(text: &str) -> String {
    let empty = |line: &&str| line.trim().is_empty();
    let lines: Vec<&str> = text.lines().skip_while(empty).collect();
    let end = lines
        .iter()
        .rposition(|line| !empty(line))
        .map_or(0, |i| i + 1);
    let quoted: Vec<String> = lines[..end]
        .iter()
        .map(|line| match line.trim_end() {
            "" => ">".to_owned(),
            _ => format!("> {line}"),
        })
        .collect();
    quoted.join("\n")
}

/// The first line that says something, without the marks before it.
fn title(text: &str) -> String {
    let marks = |c: char| c.is_whitespace() || "#>-*+".contains(c);
    text.lines()
        .map(|line| line.trim_start_matches(marks))
        .find(|line| line.chars().any(char::is_alphanumeric))
        .map(|line| line.chars().take(TITLE_CHARS).collect::<String>())
        .map_or_else(
            || "A request of another factory".to_owned(),
            |line| line.trim_end().to_owned(),
        )
}

/// What there is to tell on a ticket.
#[derive(Clone, Copy, Debug)]
pub enum News<'a> {
    /// On the asking ticket: the request came to this state.
    Came(&'a State),
    /// On the asking ticket: its issue was a duplicate, and it follows the
    /// other one.
    Follows,
    /// On the filed issue: the asking ticket needs it no longer.
    NotNeeded,
    /// It was taken and is not filed after all, and why. None: its ticket was
    /// closed, or is not there, before it could be.
    NotFiled(Option<&'a Refusal>),
}

/// The comment that tells `news`. None for a state that needs none. `issue`
/// is the filed one, and it is named only where that tells nobody of a
/// repository they cannot see.
pub fn answer_text(
    news: News,
    token: Token,
    asking: Option<Visibility>,
    asked: Option<Visibility>,
    issue: Option<&WebLink>,
) -> Option<String> {
    // Else it would tell the readers of a public ticket of a private
    // repository. One that is not known may be the worse.
    let may = asking == Some(Visibility::Private) || asked == Some(Visibility::Public);
    let mut links: Vec<&str> = issue.map(WebLink::as_str).into_iter().collect();
    let words = match news {
        News::Follows => {
            "The request goes on in another issue, as its first was a duplicate of it.".to_owned()
        }
        News::NotNeeded => {
            links.clear();
            "No longer needed by the sender.".to_owned()
        }
        News::NotFiled(why) => {
            links.clear();
            match why {
                Some(why) => format!("The request was not filed. {}", says(why, asking)),
                None => "The request was not filed, as this ticket was closed first.".to_owned(),
            }
        }
        News::Came(State::Sent) => "The request is open again.".to_owned(),
        News::Came(State::Done(landed)) => {
            let commit = if may {
                format!(", as {}", landed.commit.as_str())
            } else {
                String::new()
            };
            format!(
                "What this ticket asked for is merged{commit}. A person adds `{READY}` to go on."
            )
        }
        News::Came(State::Declined) => {
            "The other factory said no. A person decides how this ticket goes on.".to_owned()
        }
        News::Came(State::Answered { room }) => {
            links.extend(room.as_ref().map(WebLink::as_str));
            "The request ended without a change that was seen. \
             A person looks whether it is there already."
                .to_owned()
        }
        News::Came(State::Unreachable) => "The other factory takes no requests any more. \
             A person decides how this ticket goes on."
            .to_owned(),
        News::Came(
            State::WaitingApproval
            | State::Building
            | State::InReview
            | State::Merged(_)
            | State::Withdrawn,
        ) => return None,
    };
    let mut text = format!("{}\n\n{words}", token.line());
    if may && !links.is_empty() {
        text = format!("{text}\n\n{}", links.join("\n"));
    }
    Some(text)
}

/// Whether `text` names one of these repositories, by its full name or in a
/// link, whatever its case. It finds no private words: for those a person
/// reads the text.
pub fn names_private(text: &str, private: &[ProjectName]) -> bool {
    let text = as_read(text);
    let in_a_name = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    private.iter().any(|name| {
        let name = as_read(name.as_str());
        !name.is_empty()
            && text.match_indices(&name).any(|(at, _)| {
                let before = text[..at].chars().next_back();
                let after = text[at + name.len()..].chars().next();
                !before.is_some_and(in_a_name) && !after.is_some_and(in_a_name)
            })
    })
}

/// `text` as a reader or a browser has it: without what is hidden and the
/// backslashes, `%2F` as `/`, in lower case.
fn as_read(text: &str) -> String {
    let shown: String = text.chars().filter(|c| !hidden(*c) && *c != '\\').collect();
    let mut read = String::with_capacity(shown.len());
    let mut rest = shown.as_str();
    while let Some((before, after)) = rest.split_once('%') {
        read.push_str(before);
        let letter = after
            .get(..2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .filter(u8::is_ascii_graphic);
        match letter {
            Some(letter) => {
                read.push(char::from(letter));
                rest = &after[2..];
            }
            None => {
                read.push('%');
                rest = after;
            }
        }
    }
    read.push_str(rest);
    read.to_lowercase()
}
