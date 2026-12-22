//! The decision of who may enter a factory's sandbox. Deny by default:
//! [`Entry::In`] is written once, on the one path where every condition
//! holds, and every other path is [`Entry::Out`] with its reason.

use std::fmt;

use queue::login::is_login;
use tehas_ports::{AccountKind, Standing};

/// The least standing on a factory's product repository that enters:
/// write, so maintain and admin enter too, and triage, read and none stay
/// out (the owner, 2026-11-26: "should have write").
pub const LEAST: Standing = Standing::Write;

/// What GitHub said of a login on the factory's product repository, asked
/// at this connection as the factory's acting App, with reads only
/// ([`crate::ask`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The account the login names now: its login as GitHub folds it, its
    /// kind, and its standing on the product repository.
    Read {
        login: String,
        kind: AccountKind,
        standing: Standing,
    },
    /// GitHub has no account of that login, or no longer had one when
    /// its standing was asked.
    NoAccount,
    /// No answer to read: GitHub failed, refused, was not reached in time,
    /// or answered what cannot be read whole.
    Unread,
}

/// Whether a login enters.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Entry {
    In,
    Out(Why),
}

/// Why a login stays out. Its `Display` is the line for the industry's log;
/// [`Why::told`] is what the person reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The login given is not a GitHub login.
    NotALogin,
    /// The factory has no sandbox: industry.toml has no `[sandbox]`, no
    /// factory has that name, or its own `[sandbox] enabled` is false.
    Closed,
    /// GitHub has no account of that login.
    NoAccount,
    /// GitHub's answer could not be read.
    Unread,
    /// GitHub answered for another account than the login asked about.
    NotTheLogin,
    /// The account is not a person's: an App's, the factory's own, or one
    /// GitHub does not say.
    NotAPerson,
    /// The account's standing on the product repository, below [`LEAST`].
    Below(Standing),
}

impl Why {
    /// What the person is told. The same line for every reason but a
    /// missing answer, so a refusal does not say whether a factory exists,
    /// has its sandbox on, or what GitHub holds of an account; the log
    /// line does.
    pub fn told(self) -> &'static str {
        match self {
            Why::Unread => {
                "the code host did not answer whether you may enter; try again in a minute"
            }
            _ => {
                "you may not enter this sandbox: it takes write permission on the factory's product repository"
            }
        }
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::NotALogin => f.write_str("the login given is not a valid login"),
            Why::Closed => f.write_str(
                "the factory has no sandbox: industry.toml has no [sandbox], no factory has that name, or its own [sandbox] enabled is false",
            ),
            Why::NoAccount => f.write_str("no account has that login"),
            Why::Unread => f.write_str("the code host's answer could not be read, so no one enters"),
            Why::NotTheLogin => {
                f.write_str("the code host's answer was for another account than the login given")
            }
            Why::NotAPerson => f.write_str("the account is not a person's"),
            Why::Below(standing) => write!(
                f,
                "the code host says the account may {} on the factory's product repository, and write is the least that enters",
                may(*standing)
            ),
        }
    }
}

/// A standing as the log says what it allows.
fn may(standing: Standing) -> &'static str {
    match standing {
        Standing::None => "do nothing",
        Standing::Read => "read",
        Standing::Triage => "triage",
        Standing::Write => "write",
        Standing::Maintain => "maintain",
        Standing::Admin => "administer",
    }
}

/// Why `login` stays out of `factory`'s sandbox before GitHub is asked, or
/// None when only GitHub's answer can say. `open` is every factory whose
/// sandbox is on (settings' `view::Sandbox::factories`; empty without
/// `[sandbox]`), matched as written. The front door asks GitHub only when
/// this is None, so text that is no login never reaches it.
pub fn before_asking(login: &str, factory: &str, open: &[String]) -> Option<Why> {
    if !is_login(login) {
        return Some(Why::NotALogin);
    }
    if !open.iter().any(|f| f == factory) {
        return Some(Why::Closed);
    }
    None
}

/// Whether `login` enters `factory`'s sandbox, by `answer`, GitHub's at
/// this connection. In only when [`before_asking`] says nothing and the
/// answer is for the login's own account, a person's, at [`LEAST`] or
/// above; out, with the first reason in that order, otherwise.
pub fn enter(login: &str, factory: &str, open: &[String], answer: &Answer) -> Entry {
    if let Some(why) = before_asking(login, factory, open) {
        return Entry::Out(why);
    }
    match answer {
        Answer::Read {
            login: theirs,
            kind: AccountKind::Person,
            standing,
        } if theirs.eq_ignore_ascii_case(login) && *standing >= LEAST => Entry::In,
        Answer::Read {
            login: theirs,
            kind,
            standing,
        } => Entry::Out(if !theirs.eq_ignore_ascii_case(login) {
            Why::NotTheLogin
        } else if *kind != AccountKind::Person {
            Why::NotAPerson
        } else {
            Why::Below(*standing)
        }),
        Answer::NoAccount => Entry::Out(Why::NoAccount),
        Answer::Unread => Entry::Out(Why::Unread),
    }
}
