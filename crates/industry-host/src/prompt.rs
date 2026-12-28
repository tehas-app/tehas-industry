//! How `init` asks a person: on the terminal, or not at all for a preseeded
//! run, which then says what it waits for instead.

use std::fmt;
use std::io::{BufRead, Write};

/// Why a question has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// There is no person to ask: a preseeded run. What it was to be asked.
    Nobody(String),
    /// The person gave none, and the question has no usual answer.
    Empty(String),
    /// The terminal could not be read.
    Unread(String),
}

impl fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoAnswer::Nobody(question) => write!(f, "needs an answer: {question}"),
            NoAnswer::Empty(question) => write!(f, "no answer: {question}"),
            NoAnswer::Unread(why) => f.write_str(why),
        }
    }
}

fn unread(e: std::io::Error) -> NoAnswer {
    NoAnswer::Unread(e.to_string())
}

pub trait Prompt {
    /// A plain answer; an empty one takes `default`.
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, NoAnswer>;
    /// A secret, not shown as it is typed.
    fn hidden(&mut self, question: &str) -> Result<String, NoAnswer>;
    /// Show `message` and wait until the person says to go on.
    fn wait(&mut self, message: &str) -> Result<(), NoAnswer>;
}

/// The terminal `init` runs on, which over `bootstrap` is the laptop's.
pub struct Terminal;

impl Prompt for Terminal {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, NoAnswer> {
        match default {
            Some(d) => eprint!("{question} [{d}]: "),
            None => eprint!("{question}: "),
        }
        let _ = std::io::stderr().flush();
        let mut answer = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut answer)
            .map_err(unread)?;
        let answer = answer.trim();
        match (answer.is_empty(), default) {
            (true, Some(d)) => Ok(d.to_owned()),
            (true, None) => Err(NoAnswer::Empty(question.to_owned())),
            (false, _) => Ok(answer.to_owned()),
        }
    }

    fn hidden(&mut self, question: &str) -> Result<String, NoAnswer> {
        let answer = rpassword::prompt_password(format!("{question}: ")).map_err(unread)?;
        let answer = answer.trim().to_owned();
        if answer.is_empty() {
            return Err(NoAnswer::Empty(question.to_owned()));
        }
        Ok(answer)
    }

    fn wait(&mut self, message: &str) -> Result<(), NoAnswer> {
        eprintln!("{message}");
        eprint!("Press Enter when it is done. ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(unread)?;
        Ok(())
    }
}

/// A preseeded run: every question is refused, so init records what it
/// waits for.
pub struct Never;

impl Prompt for Never {
    fn line(&mut self, question: &str, _: Option<&str>) -> Result<String, NoAnswer> {
        Err(NoAnswer::Nobody(question.to_owned()))
    }

    fn hidden(&mut self, question: &str) -> Result<String, NoAnswer> {
        Err(NoAnswer::Nobody(question.to_owned()))
    }

    fn wait(&mut self, message: &str) -> Result<(), NoAnswer> {
        Err(NoAnswer::Nobody(message.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run with nobody to ask says so by its outcome, and in the words it
    /// always had.
    #[test]
    fn a_run_with_nobody_to_ask_names_what_it_needs() {
        let nobody = |q: &str| NoAnswer::Nobody(q.to_owned());
        let e = Never.line("The app's ID", Some("9")).unwrap_err();
        assert_eq!(e, nobody("The app's ID"));
        assert_eq!(e.to_string(), "needs an answer: The app's ID");
        assert_eq!(Never.hidden("A key"), Err(nobody("A key")));
        assert_eq!(Never.wait("Add it"), Err(nobody("Add it")));
        let empty = NoAnswer::Empty("The app's ID".to_owned());
        assert_eq!(empty.to_string(), "no answer: The app's ID");
        let gone = unread(std::io::Error::other("gone"));
        assert_eq!(gone.to_string(), "gone");
    }
}
